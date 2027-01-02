use std::{
    cmp::Ordering,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::{
    StatusCode, Url,
    blocking::{Client, Response},
    header::{CONTENT_RANGE, RANGE},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tempfile::NamedTempFile;
use zip::ZipArchive;

use crate::{config::Config, native, notes_cache::NotesCache, process, runtimes::file_error, version_switch};

/// Asked first, and the only one unless the player turned on "Allow dev updates".
pub const OFFICIAL_REPO: &str = "recompdev/tequila";
/// Dev and release-candidate builds. An update comes from here only with "Allow dev updates" on (opt-in). The
/// version menu lists them for everybody, and installs the one the player picks there ([`dev_builds_open`]).
pub const DEV_REPO: &str = "Ememas07/tequila";

/// A build made with `TEQUILA_UPDATE_REPO` knows that repository alone.
const PINNED_REPO: Option<&str> = option_env!("TEQUILA_UPDATE_REPO");

pub const REPO: &str = match PINNED_REPO {
    Some(r) => r,
    None => OFFICIAL_REPO,
};

/// Where releases are published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Source {
    repo: &'static str,
    /// What the player is told the update comes from.
    name: &'static str,
    /// GitHub's `/releases/latest` leaves pre-releases out: with them, the list of releases is read.
    prereleases: bool,
}

const MAIN: Source = Source { repo: REPO, name: "GitHub", prereleases: false };
const DEV: Source = Source { repo: DEV_REPO, name: "GitHub (Ememas07/tequila)", prereleases: true };

impl Source {
    fn api(self) -> String {
        let releases = format!("https://api.github.com/repos/{}/releases", self.repo);
        if self.prereleases {
            format!("{releases}?per_page=15")
        } else {
            format!("{releases}/latest")
        }
    }

    fn latest_page(self) -> String {
        format!("https://github.com/{}/releases/latest", self.repo)
    }

    fn releases_api(self) -> String {
        format!("https://api.github.com/repos/{}/releases?per_page=20", self.repo)
    }
}

pub const ASSET_NAME: &str = "tequila-win64.zip";
pub const CHECKSUMS_NAME: &str = "SHA256SUMS.txt";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const MAX_RELEASE_ZIP: u64 = 256 * 1024 * 1024;
const MAX_RELEASE_MEMBER: u64 = 128 * 1024 * 1024;
const MAX_RELEASE_EXTRACTED: u64 = 512 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: u64 = 64 * 1024;
const MAX_RELEASES_API_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_name: String,
    pub release_url: String,
    pub notes: String,
    pub asset_url: Option<String>,
    pub asset_size: Option<u64>,
    pub checksums_url: Option<String>,
    /// [`Source::name`] of the release.
    pub source: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub stage: String,
    pub message: String,
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEntry {
    pub tag: String,
    pub version: String,
    pub name: String,
    pub published_at: String,
    pub prerelease: bool,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksums_url: String,
    pub source: String,
    pub is_current: bool,
    /// Newer than this build.
    pub is_newer: bool,
    /// A release candidate or another version before a full one, by its tag: the dev repository publishes its
    /// release candidates as full releases, so `prerelease` does not tell.
    pub candidate: bool,
}

/// GitHub gives `null` for a release without a name or a text.
fn null_as_empty<'de, D: serde::Deserializer<'de>>(value: D) -> std::result::Result<String, D::Error> {
    Ok(Option::deserialize(value)?.unwrap_or_default())
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GitHubRelease {
    tag_name: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    name: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    published_at: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

impl GitHubRelease {
    fn asset(&self, name: &str) -> Option<&GitHubAsset> {
        self.assets.iter().find(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// An experimental test build: a pre-release on GitHub whose tag or name says so (`v0.8.3-rc1.exp`, `rc4-exp`,
    /// "(Experimental Test Build)"). Release candidates are published as full releases and are not these.
    fn experimental(&self) -> bool {
        self.prerelease && (experimental_tag(&self.tag_name) || self.name.to_ascii_lowercase().contains("experimental"))
    }
}

/// Whether a tag's pre-release parts include `exp` (`0.8.3-rc1.exp`, `0.8.2-rc4-exp`, `0.9.0-exp.2`).
fn experimental_tag(tag: &str) -> bool {
    let tag = tag.trim().trim_start_matches(['v', 'V']);
    tag.split_once('-').is_some_and(|(_, pre)| {
        pre.split(['.', '-']).any(|part| part.trim_end_matches(|c: char| c.is_ascii_digit()).eq_ignore_ascii_case("exp"))
    })
}

/// `TEQUILA_EXPERIMENTAL_UPDATES=1`: also offer the dev repository's experimental test builds. Without it they are
/// left out, because `0.8.3-rc1.exp` sorts above `0.8.3-rc1` and would otherwise replace the release candidate on
/// every launcher that allows dev updates.
fn experimental_updates_allowed() -> bool {
    std::env::var("TEQUILA_EXPERIMENTAL_UPDATES").is_ok_and(|v| v.trim() == "1")
}

#[derive(Clone, Serialize, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: String,
}

impl SemVer {
    /// A version before a full one, such as a release candidate.
    pub(crate) fn is_pre(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_pre(&self.pre, &other.pre),
            })
    }
}

/// The parts after the `-` one by one, numbers as numbers: `marc.4` is before `marc.10`, and `rc2` before `rc10`
/// (which plain semver, comparing letters, has the other way round).
fn compare_pre(a: &str, b: &str) -> Ordering {
    fn key(part: &str) -> (&str, Option<u64>) {
        let word = part.trim_end_matches(|c: char| c.is_ascii_digit());
        match part[word.len()..].parse() {
            Ok(number) => (word, Some(number)),
            Err(_) => (part, None),
        }
    }
    // A number alone has no word, which sorts it before every part that has one, as semver does.
    a.split('.').map(key).cmp(b.split('.').map(key))
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let (core, pre) = match stripped.split_once('-') {
        Some((c, p)) => (c, p.to_owned()),
        None => (stripped, String::new()),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

// Read the stamp without running the configured executable. Development
// builds have no unique release ID and must not authorize an automatic repair.
pub(crate) fn installed_build_id(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_RELEASE_MEMBER {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_RELEASE_MEMBER + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 != meta.len() || !bytes.starts_with(b"MZ") {
        return None;
    }
    let mut stamp = None;
    for (offset, _) in bytes.iter().enumerate().filter(|(_, b)| **b == b'T') {
        let Some(id) = bytes[offset..]
            .strip_prefix(b"TEQUILA-BUILD-ID:")
            .and_then(|t| t.get(..28))
        else {
            continue;
        };
        if id[..12].iter().all(u8::is_ascii_hexdigit)
            && id[12] == b'-'
            && id[13..27].iter().all(u8::is_ascii_digit)
            && id[27] == b';'
        {
            if stamp.is_some_and(|previous| previous != id) {
                return None;
            }
            stamp = Some(id);
        }
    }
    Some(std::str::from_utf8(&stamp?[..27]).ok()?.to_owned())
}

fn parse_checksum(contents: &str, filename: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next().unwrap_or("").trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && (name.eq_ignore_ascii_case(filename)
                || Path::new(name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(filename)))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn allowed_update_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    matches!(
        parsed.host_str(),
        Some(
            "api.github.com"
                | "github.com"
                | "objects.githubusercontent.com"
                | "release-assets.githubusercontent.com"
                | "uploads.github.com"
                | "git.gtahub.st"
        )
    )
}

/// Verifies `url` is a canonical GitHub release download URL for the given `source`, `tag`, and `asset_name`.
fn trusted_release_asset_url(source: Source, tag: &str, asset_name: &str, url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let expected = format!("/{}/releases/download/{tag}/{asset_name}", source.repo);
    parsed.path().eq_ignore_ascii_case(&expected)
}

fn http_client(timeout: Duration) -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 || !allowed_update_url(attempt.url().as_str()) {
                attempt.error("Unexpected updater redirect")
            } else {
                attempt.follow()
            }
        }))
        .user_agent(format!("TEQUILA-Launcher/{CURRENT_VERSION}"))
        .build()
        .context("Creating HTTP client for updater")
}

/// Remove any `.old` / `.new` launcher artifact left behind by a previous self-update.
pub fn cleanup_old_launcher() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old = append_suffix(&exe, ".old");
    if old.is_file() {
        let _ = fs::remove_file(&old);
    }
    let staged = append_suffix(&exe, ".new");
    if staged.is_file() {
        let _ = fs::remove_file(&staged);
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// The release to offer: the official one if it is newer than this build, else, only where the player allowed it, a
/// newer one from [`DEV_REPO`].
pub fn check(allow_dev_updates: bool) -> Result<UpdateInfo> {
    if REPO.is_empty() {
        return Ok(UpdateInfo {
            current_version: CURRENT_VERSION.to_owned(),
            latest_version: CURRENT_VERSION.to_owned(),
            update_available: false,
            release_name: format!("TEQUILA v{CURRENT_VERSION}"),
            release_url: "https://github.com/recompdev/tequila".to_owned(),
            notes: "Standalone Tequila community build (auto-update repository not configured).".to_owned(),
            asset_url: None,
            asset_size: None,
            checksums_url: None,
            source: "Local".to_owned(),
        });
    }
    let info = check_sources(allow_dev_updates && PINNED_REPO.is_none(), check_source)?;
    *lock(&OFFERED) = info.update_available.then(|| PublishedNotes {
        tag: info.latest_version.clone(),
        body: info.notes.clone(),
        url: info.release_url.clone(),
        published_at: String::new(),
    });
    Ok(info)
}

fn check_sources(
    allow_dev_updates: bool,
    mut fetch: impl FnMut(Source) -> Result<UpdateInfo>,
) -> Result<UpdateInfo> {
    let main = fetch(MAIN);
    if !allow_dev_updates || main.as_ref().is_ok_and(|info| info.update_available) {
        return main;
    }
    match fetch(DEV) {
        Ok(dev) if dev.update_available => Ok(dev),
        Ok(dev) => match main {
            Ok(m)
                if is_newer(&m.latest_version, &dev.latest_version)
                    && !dev.notes.trim().is_empty() =>
            {
                Ok(dev)
            }
            other => other,
        },
        Err(error) => {
            eprintln!("updater: {} could not be checked: {error:#}", DEV.repo);
            main
        }
    }
}

fn check_source(source: Source) -> Result<UpdateInfo> {
    let client = http_client(Duration::from_secs(20))?;
    let response = client
        .get(source.api())
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .with_context(|| format!("Checking {} for TEQUILA updates", source.name))?;
    // Follow /latest without fetching the release HTML or spending another API request.
    check_response(source, response, || {
        client.head(source.latest_page()).send()
    })
}

// Only accept one version segment from the configured repository. Never splice
// arbitrary redirect paths, credentials or query strings into download URLs.
fn github_release_tag<'a>(repo: &str, url: &'a Url) -> Option<&'a str> {
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    let (prefix, tag) = path.rsplit_once("/releases/tag/")?;
    if !prefix.strip_prefix('/')?.eq_ignore_ascii_case(repo)
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || tag.ends_with('-')
    {
        return None;
    }
    parse_semver(tag)?;
    Some(tag)
}

// Adapted from VK v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
// Pin both downloads to the same tag. The normal SHA-256 check is mandatory
// even when the REST API could not supply asset metadata.
fn github_page_info(source: Source, page: Response) -> Result<UpdateInfo> {
    ensure!(
        page.status().is_success(),
        "GitHub releases page returned HTTP {}",
        page.status()
    );
    let tag = github_release_tag(source.repo, page.url())
        .context("GitHub did not redirect to a valid release tag for this repository")?;
    let version = tag.trim_start_matches(['v', 'V']);
    let releases = format!("https://github.com/{}/releases", source.repo);
    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_owned(),
        latest_version: version.to_owned(),
        update_available: is_newer(CURRENT_VERSION, version) && (!experimental_tag(tag) || experimental_updates_allowed()),
        release_name: tag.to_owned(),
        release_url: format!("{releases}/tag/{tag}"),
        notes: String::new(),
        asset_url: Some(format!("{releases}/download/{tag}/{ASSET_NAME}")),
        asset_size: None,
        checksums_url: Some(format!("{releases}/download/{tag}/{CHECKSUMS_NAME}")),
        source: source.name.to_owned(),
    })
}

fn check_response(
    source: Source,
    response: Response,
    latest_page: impl FnOnce() -> reqwest::Result<Response>,
) -> Result<UpdateInfo> {
    let name = source.name;
    let status = response.status();
    if !status.is_success() {
        if matches!(
            status,
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
        ) || response
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0")
        {
            return latest_page()
                .context("Resolving the latest GitHub release")
                .and_then(|page| github_page_info(source, page))
                .map_err(|e| {
                    anyhow!("{name} API returned HTTP {status}. Release fallback failed: {e:#}")
                });
        }
        bail!("{name} returned HTTP {status}");
    }
    let body = response
        .text()
        .with_context(|| format!("Reading the {name} release response"))?;
    let release = if source.prereleases {
        serde_json::from_str(&body).map(|list| newest_release(list, experimental_updates_allowed()))
    } else {
        serde_json::from_str(&body).map(Some)
    }
    .with_context(|| format!("Parsing the {name} release metadata"))?
    .with_context(|| format!("{name} has no release with {ASSET_NAME} and {CHECKSUMS_NAME}"))?;
    Ok(release_info(source, release, CURRENT_VERSION))
}

/// The highest version of a list, pre-releases included, among those an update could be installed from; experimental
/// test builds only with `experimental`.
fn newest_release(releases: Vec<GitHubRelease>, experimental: bool) -> Option<GitHubRelease> {
    releases
        .into_iter()
        .filter(|r| !r.draft && r.asset(ASSET_NAME).is_some() && r.asset(CHECKSUMS_NAME).is_some())
        .filter(|r| experimental || !r.experimental())
        .filter_map(|r| Some((parse_semver(&r.tag_name)?, r)))
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, release)| release)
}

fn filter_releases(
    source: Source,
    releases: Vec<GitHubRelease>,
    current: &str,
    experimental: bool,
) -> Vec<ReleaseEntry> {
    let current_ver = parse_semver(current);
    releases
        .into_iter()
        .filter(|r| !r.draft && (experimental || !r.experimental()))
        .filter_map(|r| {
            let parsed = parse_semver(&r.tag_name).filter(|version| !version_switch::too_old(version))?;
            let asset = r.asset(ASSET_NAME)?;
            let checksums = r.asset(CHECKSUMS_NAME)?;
            let asset_url = asset.browser_download_url.clone();
            let asset_size = asset.size;
            let checksums_url = checksums.browser_download_url.clone();
            if !trusted_release_asset_url(source, &r.tag_name, ASSET_NAME, &asset_url)
                || !trusted_release_asset_url(source, &r.tag_name, CHECKSUMS_NAME, &checksums_url)
            {
                return None;
            }
            let version = r.tag_name.trim().trim_start_matches(['v', 'V']).to_owned();
            let is_newer = current_ver.as_ref().is_some_and(|cur| &parsed > cur);
            let is_current = current_ver.as_ref().is_some_and(|cur| cur == &parsed)
                || version.eq_ignore_ascii_case(current.trim().trim_start_matches(['v', 'V']));
            let name = if r.name.trim().is_empty() {
                r.tag_name.clone()
            } else {
                r.name
            };
            Some(ReleaseEntry {
                tag: r.tag_name,
                version,
                name,
                published_at: r.published_at,
                prerelease: r.prerelease,
                asset_url,
                asset_size,
                checksums_url,
                source: source.name.to_owned(),
                is_current,
                is_newer,
                candidate: !parsed.pre.is_empty(),
            })
        })
        .collect()
}

fn merge_release_entries(entries: Vec<ReleaseEntry>) -> Vec<ReleaseEntry> {
    let mut keyed: Vec<(SemVer, usize, ReleaseEntry)> = Vec::new();
    for (order, entry) in entries.into_iter().enumerate() {
        let Some(ver) = parse_semver(&entry.tag) else {
            continue;
        };
        if keyed.iter().any(|(existing, _, _)| existing == &ver) {
            continue;
        }
        keyed.push((ver, order, entry));
    }
    keyed.sort_by(|(a, a_ord, _), (b, b_ord, _)| b.cmp(a).then_with(|| a_ord.cmp(b_ord)));
    keyed.into_iter().map(|(_, _, entry)| entry).collect()
}

fn fetch_github_releases(source: Source, timeout: Duration) -> Result<Vec<GitHubRelease>> {
    let client = http_client(timeout)?;
    let response = client
        .get(source.releases_api())
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .with_context(|| format!("Fetching TEQUILA releases from {}", source.name))?;
    read_github_releases(source, response)
}

/// GitHub gives no more answers for now.
#[derive(Debug)]
struct Limited {
    name: &'static str,
    status: StatusCode,
    /// When it does again, in seconds since 1970, or 0 where it did not say.
    until: u64,
}

impl std::fmt::Display for Limited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} API rate limit reached (HTTP {}) — try again in a few minutes", self.name, self.status)
    }
}

impl std::error::Error for Limited {}

fn read_github_releases(source: Source, response: Response) -> Result<Vec<GitHubRelease>> {
    let status = response.status();
    if !status.is_success() {
        if matches!(status, StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS)
            || response
                .headers()
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0")
        {
            let number = |name: &str| response.headers().get(name)?.to_str().ok()?.trim().parse::<u64>().ok();
            let wait = number("retry-after").map(|secs| crate::game_state::now_unix_secs().saturating_add(secs));
            let until = wait.or_else(|| number("x-ratelimit-reset")).unwrap_or(0);
            return Err(Limited { name: source.name, status, until }.into());
        }
        bail!("{} returned HTTP {status}", source.name);
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_RELEASES_API_BYTES)
    {
        bail!("{} release list exceeded size limit", source.name);
    }
    let mut body_bytes = Vec::new();
    response
        .take(MAX_RELEASES_API_BYTES + 1)
        .read_to_end(&mut body_bytes)
        .with_context(|| format!("Reading {} release list", source.name))?;
    ensure!(
        body_bytes.len() as u64 <= MAX_RELEASES_API_BYTES,
        "{} release list exceeded size limit",
        source.name
    );
    serde_json::from_slice(&body_bytes)
        .with_context(|| format!("Parsing {} release list", source.name))
}

/// What a release says of itself, for the Release notes page (release_notes.rs).
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PublishedNotes {
    pub tag: String,
    pub body: String,
    pub url: String,
    pub published_at: String,
}

/// There is what is kept or came with the launcher instead: a GitHub that is this slow is as good as none.
const NOTES_TIMEOUT: Duration = Duration::from_secs(8);

/// The update that is offered, with the text the check for updates got anyway.
static OFFERED: Mutex<Option<PublishedNotes>> = Mutex::new(None);
/// What each repository last gave.
static NOTES: Mutex<NotesCache> = Mutex::new(NotesCache::new());
/// Held while GitHub is asked: who comes meanwhile waits for that answer and does not ask for the same.
static ASKING: Mutex<()> = Mutex::new(());

/// Says once, at the start, where the notes are kept.
pub fn open_notes_cache(file: PathBuf) {
    *lock(&NOTES) = NotesCache::open(file);
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The notes of the update that is offered. Asks nothing of the internet.
pub(crate) fn offered_notes() -> Option<PublishedNotes> {
    lock(&OFFERED).clone()
}

/// How far the releases may be looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// In what is here already.
    Kept,
    /// Also on GitHub, if it was not asked lately.
    Online,
    /// The same because the player asks for it: after it failed, or if the answer is not from just now.
    Again,
}

impl Look {
    /// `online`: GitHub may be asked. `again`: the player asks for it.
    pub(crate) fn new(online: bool, again: bool) -> Self {
        match (online, again) {
            (false, _) => Self::Kept,
            (true, false) => Self::Online,
            (true, true) => Self::Again,
        }
    }
}

/// [`ask_due`] for real.
fn ask_github(sources: &[Source], look: Look) {
    if look != Look::Kept {
        let _one = lock(&ASKING);
        ask_due(sources, look, crate::game_state::now_unix_secs(), &NOTES, |s| fetch_github_releases(s, NOTES_TIMEOUT));
    }
}

/// The texts of the recent releases, and whether nothing is missing of what was asked for. `dev_builds`: also of the
/// dev repository's release candidates, never of its experimental test builds unless those are allowed.
pub(crate) fn published_notes(dev_builds: bool, look: Look) -> (Vec<PublishedNotes>, bool) {
    if REPO.is_empty() {
        return (Vec::new(), true);
    }
    let sources = sources(dev_builds);
    ask_github(&sources, look);
    let cache = lock(&NOTES);
    (kept_notes(&sources, &cache, experimental_updates_allowed()), look == Look::Kept || !sources.iter().any(|s| cache.failed(s.repo)))
}

fn sources(dev_builds: bool) -> Vec<Source> {
    [Some(MAIN), (dev_builds && PINNED_REPO.is_none()).then_some(DEV)].into_iter().flatten().collect()
}

fn kept_notes(sources: &[Source], cache: &NotesCache, experimental: bool) -> Vec<PublishedNotes> {
    let kept = sources.iter().flat_map(|s| cache.releases(s.repo)).filter(|r| !r.draft && (experimental || !r.experimental()));
    kept.cloned()
        .map(|r| PublishedNotes { tag: r.tag_name, body: r.body, url: r.html_url, published_at: r.published_at })
        .collect()
}

/// Asks those of `sources` that were not asked lately, at the same time, so that a slow one holds the answer up once
/// and not twice.
fn ask_due(
    sources: &[Source],
    look: Look,
    now: u64,
    cache: &Mutex<NotesCache>,
    fetch: impl Fn(Source) -> Result<Vec<GitHubRelease>> + Sync,
) {
    let due: Vec<Source> = {
        let cache = lock(cache);
        let asks = |s: &Source| look != Look::Kept && cache.is_due(s.repo, now, look == Look::Again);
        sources.iter().copied().filter(asks).collect()
    };
    let answers: Vec<_> = std::thread::scope(|scope| {
        let fetch = &fetch;
        let asked: Vec<_> = due.iter().map(|&source| scope.spawn(move || fetch(source))).collect();
        asked.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(anyhow!("the request broke off")))).collect()
    });
    let mut cache = lock(cache);
    for (source, answer) in due.iter().zip(answers) {
        if let Err(error) = &answer {
            eprintln!("releases: {} could not be asked: {error:#}", source.repo);
        }
        let until = answer.as_ref().err().and_then(|error| error.downcast_ref::<Limited>()).map(|limit| limit.until);
        cache.keep(source.repo, now, answer.ok());
        if let Some(until) = until {
            cache.limited(source.repo, until);
        }
    }
    if !due.is_empty()
        && let Err(error) = cache.save()
    {
        eprintln!("releases: they could not be kept: {error:#}");
    }
}

/// Whether a release `tag` may come from [`DEV_REPO`]: with "Allow dev updates" on, or because the player picked that
/// one version in the version menu. The menu never opens the experimental test builds.
fn dev_builds_open(tag: &str, allow_dev_updates: bool, from_menu: bool) -> bool {
    allow_dev_updates || (from_menu && (!experimental_tag(tag) || experimental_updates_allowed()))
}

/// The versions to choose from.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseList {
    releases: Vec<ReleaseEntry>,
    /// False: GitHub did not answer, so newer ones may be missing.
    complete: bool,
}

/// Lists recent verifiable releases from `recompdev/tequila` (and `Ememas07/tequila` when dev updates are allowed, or
/// for the version menu) that include both `tequila-win64.zip` and `SHA256SUMS.txt`. Without an answer from GitHub
/// these are the ones it gave last, and the `known` ones.
pub(crate) fn list_releases(
    allow_dev_updates: bool,
    for_menu: bool,
    look: Look,
    known: impl FnOnce() -> Vec<KnownRelease>,
) -> ReleaseList {
    if REPO.is_empty() {
        return ReleaseList { complete: true, ..ReleaseList::default() };
    }
    let sources = sources(allow_dev_updates || for_menu);
    // (Each on its own line: asking and `known` read what is kept as well.)
    let look = look_past(&sources, look, &lock(&NOTES), offered_notes().as_ref());
    ask_github(&sources, look);
    let known = if lock(&NOTES).failed(MAIN.repo) { known() } else { Vec::new() };
    listed(&sources, &lock(&NOTES), known, CURRENT_VERSION, experimental_updates_allowed())
}

/// A list without the update that is offered is an old one, however short a time ago it came.
fn look_past(sources: &[Source], look: Look, cache: &NotesCache, offered: Option<&PublishedNotes>) -> Look {
    let version = |tag: &str| tag.trim_start_matches(['v', 'V']).to_owned();
    let misses = |offered: &PublishedNotes| {
        let mut listed = sources.iter().flat_map(|s| cache.releases(s.repo));
        !sources.iter().any(|s| cache.failed(s.repo)) && listed.all(|r| version(&r.tag_name) != version(&offered.tag))
    };
    if look == Look::Online && offered.is_some_and(misses) { Look::Again } else { look }
}

/// A release this launcher knows of without GitHub's list (release_notes.rs).
pub(crate) struct KnownRelease {
    pub date: String,
    pub files: ReleaseFiles,
}

fn listed(sources: &[Source], cache: &NotesCache, known: Vec<KnownRelease>, current: &str, experimental: bool) -> ReleaseList {
    let mut entries: Vec<ReleaseEntry> = Vec::new();
    for &source in sources {
        entries.extend(filter_releases(source, cache.releases(source.repo).to_vec(), current, experimental));
    }
    // As GitHub would give them, so that they go through the same checks.
    for KnownRelease { date, files } in known {
        let Some(source) = sources.iter().find(|source| source.name == files.source) else { continue };
        let asset = |name: &str, url| GitHubAsset { name: name.to_owned(), browser_download_url: url, size: 0 };
        let release = GitHubRelease {
            tag_name: files.tag,
            name: String::new(),
            body: String::new(),
            html_url: String::new(),
            published_at: date,
            draft: false,
            prerelease: false,
            assets: vec![asset(ASSET_NAME, files.asset_url), asset(CHECKSUMS_NAME, files.checksums_url)],
        };
        entries.extend(filter_releases(*source, vec![release], current, experimental));
    }
    // (Without the dev repository there are no candidates, and nothing else is missing.)
    ReleaseList { releases: merge_release_entries(entries), complete: !cache.failed(MAIN.repo) }
}

fn validate_release_request(
    tag: &str,
    asset_url: &str,
    checksums_url: &str,
    allow_dev_updates: bool,
) -> Result<(String, Source)> {
    let tag = tag.trim();
    ensure!(
        !tag.is_empty()
            && tag.len() <= 64
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
        "Invalid release tag"
    );
    let version = parse_semver(tag).context("Unsupported release tag format")?;
    ensure!(
        !version_switch::too_old(&version),
        "TEQUILA {tag} is too old to change to from here: the oldest is v{}",
        version_switch::OLDEST
    );
    ensure!(
        allowed_update_url(asset_url),
        "Refusing download from an unknown host"
    );
    ensure!(
        allowed_update_url(checksums_url),
        "Refusing checksums from an unknown host"
    );
    let mut allowed_sources = vec![MAIN];
    if allow_dev_updates && PINNED_REPO.is_none() {
        allowed_sources.push(DEV);
    }
    let matched_source = allowed_sources
        .into_iter()
        .find(|&source| {
            trusted_release_asset_url(source, tag, ASSET_NAME, asset_url)
                && trusted_release_asset_url(source, tag, CHECKSUMS_NAME, checksums_url)
        })
        .context("Refusing release download outside trusted TEQUILA repositories or mismatched tag/checksum URLs")?;
    Ok((tag.trim_start_matches(['v', 'V']).to_owned(), matched_source))
}

/// Where the files of a release lie, for [`install_release`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFiles {
    tag: String,
    asset_url: String,
    checksums_url: String,
    source: String,
}

#[cfg(test)]
impl ReleaseFiles {
    pub(crate) fn tag(&self) -> &str {
        &self.tag
    }
}

/// The files of the release whose page is `page`, if it can be installed from here. Asks nothing of the internet: a
/// release without them says so when they are downloaded.
pub(crate) fn release_files(page: &str, allow_dev_updates: bool) -> Option<ReleaseFiles> {
    let page = Url::parse(page).ok()?;
    let source = [Some(MAIN), (allow_dev_updates && PINNED_REPO.is_none()).then_some(DEV)]
        .into_iter()
        .flatten()
        .find(|source| github_release_tag(source.repo, &page).is_some())?;
    let tag = github_release_tag(source.repo, &page)?;
    let file = |name| format!("https://github.com/{}/releases/download/{tag}/{name}", source.repo);
    let files = ReleaseFiles {
        tag: tag.to_owned(),
        asset_url: file(ASSET_NAME),
        checksums_url: file(CHECKSUMS_NAME),
        source: source.name.to_owned(),
    };
    validate_release_request(tag, &files.asset_url, &files.checksums_url, allow_dev_updates).ok()?;
    Some(files)
}

fn release_info(source: Source, release: GitHubRelease, current: &str) -> UpdateInfo {
    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let asset = release.asset(ASSET_NAME);
    let checksums = release.asset(CHECKSUMS_NAME);
    let update_available = is_newer(current, &latest_version) && asset.is_some();

    UpdateInfo {
        current_version: current.to_owned(),
        latest_version,
        update_available,
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        asset_size: asset.map(|a| a.size),
        checksums_url: checksums.map(|a| a.browser_download_url.clone()),
        release_name: if release.name.trim().is_empty() {
            release.tag_name
        } else {
            release.name
        },
        release_url: if release.html_url.is_empty() {
            source.latest_page()
        } else {
            release.html_url
        },
        notes: release.body,
        source: source.name.to_owned(),
    }
}

fn emit_progress(app: &AppHandle, stage: &str, message: impl Into<String>, bytes: u64, total: Option<u64>) {
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: stage.to_owned(),
            message: message.into(),
            bytes,
            total,
        },
    );
}

/// So many failures one after the other end a download.
const DOWNLOAD_TRIES: u32 = 5;
/// After this much more has come, the connection counts as a good one again.
const DOWNLOAD_STEP: u64 = 1024 * 1024;

/// Downloads `url` into `to`. A connection that breaks off or stalls is taken up again where it ended.
/// `known`: the size, where it is known. `pause`: how long to wait after so many failures. `tell` gets what there is,
/// how much there will be, and whether that was a failure. Returns the size and the SHA-256.
fn download(
    client: &Client,
    url: &str,
    to: &mut File,
    known: Option<u64>,
    pause: impl Fn(u32) -> Duration,
    mut tell: impl FnMut(u64, Option<u64>, bool),
) -> Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = known;
    let (mut downloaded, mut failures, mut good_from) = (0u64, 0, 0);
    loop {
        // None: all of it is here. Else what went wrong, if another try can help.
        let failure = 'try_once: {
            let mut request = client.get(url);
            if downloaded > 0 {
                request = request.header(RANGE, format!("bytes={downloaded}-"));
            }
            let mut response = match request.send() {
                Ok(response) => response,
                Err(error) if error.is_redirect() => return Err(error).context("Downloading tequila-win64.zip"),
                Err(error) => break 'try_once Some(anyhow!(error)),
            };
            let status = response.status();
            if status.is_server_error() || matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT) {
                break 'try_once Some(anyhow!("HTTP {status}"));
            }
            ensure!(status.is_success(), "Update download returned HTTP {status}");
            let goes_on = status == StatusCode::PARTIAL_CONTENT
                && response
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|range| range.to_str().ok())
                    .is_some_and(|range| range.starts_with(&format!("bytes {downloaded}-")));
            if !goes_on {
                ensure!(status != StatusCode::PARTIAL_CONTENT, "The download went on at another place than asked for");
                // The whole file again, from its beginning.
                (downloaded, good_from) = (0, 0);
                hasher = Sha256::new();
                to.set_len(0)?;
                to.seek(SeekFrom::Start(0))?;
            }
            total = response.content_length().map(|rest| downloaded + rest).or(total);
            if let Some(len) = total {
                ensure!(len <= MAX_RELEASE_ZIP, "Update archive exceeds size limit");
            }
            loop {
                let n = match response.read(&mut buffer) {
                    Ok(0) if total.is_some_and(|total| downloaded < total) => {
                        break 'try_once Some(anyhow!("The connection was closed early"));
                    }
                    Ok(0) => break 'try_once None,
                    Ok(n) => n,
                    Err(error) => break 'try_once Some(anyhow!(error)),
                };
                downloaded += n as u64;
                ensure!(downloaded <= MAX_RELEASE_ZIP, "Update archive exceeded size limit");
                hasher.update(&buffer[..n]);
                to.write_all(&buffer[..n]).context("Writing update archive")?;
                if downloaded - good_from >= DOWNLOAD_STEP {
                    (failures, good_from) = (0, downloaded);
                }
                tell(downloaded, total, false);
            }
        };
        let Some(error) = failure else { break };
        failures += 1;
        if failures >= DOWNLOAD_TRIES {
            return Err(error).context("The download broke off. Nothing was changed. Check the connection and try again");
        }
        eprintln!("updater: the download broke off at {downloaded} bytes: {error:#}");
        tell(downloaded, total, true);
        std::thread::sleep(pause(failures));
    }
    to.flush().context("Writing update archive")?;
    Ok((downloaded, format!("{:x}", hasher.finalize())))
}

/// There is no such release.
#[derive(Debug)]
struct NotThere;

impl std::fmt::Display for NotThere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SHA256SUMS.txt download returned HTTP {}", StatusCode::NOT_FOUND)
    }
}

impl std::error::Error for NotThere {}

/// `tell` gets the stage, a text for the player, the bytes so far and how many there are.
fn download_verified_zip(
    tell: &dyn Fn(&str, String, u64, Option<u64>),
    client: &Client,
    info: &UpdateInfo,
    dir: &Path,
) -> Result<NamedTempFile> {
    let asset_url = info
        .asset_url
        .as_deref()
        .context("Release is missing tequila-win64.zip")?;
    ensure!(
        allowed_update_url(asset_url),
        "Refusing download from an unknown host"
    );

    let checksums_url = info
        .checksums_url
        .as_deref()
        .context("Release is missing SHA256SUMS.txt — cannot verify update integrity")?;
    ensure!(
        allowed_update_url(checksums_url),
        "Refusing checksums from an unknown host"
    );

    tell(
        "checking",
        format!("Fetching checksums for v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let sums_resp = client
        .get(checksums_url)
        .send()
        .context("GitHub could not be reached. Nothing was changed. Downloading SHA256SUMS.txt")?;
    if sums_resp.status() == StatusCode::NOT_FOUND {
        bail!(NotThere);
    }
    ensure!(
        sums_resp.status().is_success(),
        "SHA256SUMS.txt download returned HTTP {}",
        sums_resp.status()
    );
    if sums_resp
        .content_length()
        .is_some_and(|len| len > MAX_CHECKSUMS_BYTES)
    {
        bail!("SHA256SUMS.txt exceeds size limit");
    }
    let mut sums_bytes = Vec::new();
    sums_resp
        .take(MAX_CHECKSUMS_BYTES + 1)
        .read_to_end(&mut sums_bytes)
        .context("Reading SHA256SUMS.txt")?;
    ensure!(
        sums_bytes.len() as u64 <= MAX_CHECKSUMS_BYTES,
        "SHA256SUMS.txt exceeded size limit"
    );
    let sums_text = String::from_utf8(sums_bytes).context("SHA256SUMS.txt is not valid UTF-8")?;
    let expected_hash = parse_checksum(&sums_text, ASSET_NAME)
        .with_context(|| format!("SHA256SUMS.txt did not contain a SHA-256 entry for {ASSET_NAME}"))?;

    tell(
        "downloading",
        format!("Downloading TEQUILA v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let mut temp = tempfile::Builder::new()
        .prefix(UNFINISHED)
        .tempfile_in(dir)
        .or_else(|_| NamedTempFile::new())
        .context("Creating temporary download file")?;
    let mut last_emit = Instant::now();
    let (downloaded, actual_hash) = download(
        client,
        asset_url,
        temp.as_file_mut(),
        info.asset_size,
        |failures| Duration::from_secs(1 << failures.min(4)),
        |downloaded, total, again| {
            if again || last_emit.elapsed() >= Duration::from_millis(100) {
                let message = match again {
                    true => "The connection was lost. Trying again…".to_owned(),
                    false => format!("Downloading TEQUILA v{}…", info.latest_version),
                };
                tell("downloading", message, downloaded, total);
                last_emit = Instant::now();
            }
        },
    )?;
    let total = Some(downloaded);
    temp.as_file_mut().seek(SeekFrom::Start(0))?;

    tell(
        "verifying",
        "Verifying SHA-256 checksum…".to_owned(),
        downloaded,
        total,
    );
    ensure!(
        actual_hash.eq_ignore_ascii_case(&expected_hash),
        "SHA-256 mismatch for {ASSET_NAME}: expected {expected_hash}, got {actual_hash}"
    );

    Ok(temp)
}

// Restrict shader-pack extraction to an explicit safe allowlist of current and
// planned plain-text declaration extensions (never a denylist that could miss
// shell-handled formats like .msc/.sct/.msix). apply_archive also requires
// a nonempty, matching DXIL in the same ZIP.
fn update_shader_name(name: &str) -> bool {
    let Some(ext) = crate::pcsetup::shader_extension(name) else {
        return false;
    };
    !name.bytes().any(|b| b.is_ascii_uppercase())
        && matches!(
            ext,
            "dxil"
                | "views"
                | "interface"
                | "cbvs"
                | "srvs"
                | "tsrvs"
                | "tuavs"
                | "uavs"
                | "samplers"
                | "roots"
                | "bindings"
                | "meta"
                | "manifest"
                | "json"
                | "toml"
                | "txt"
                | "cfg"
        )
}

/// Relative path allowed to be extracted from a TEQUILA release archive.
/// Never touches `data/`, `cache/`, runtime DLL folders, `launcher-config.json`, or game files. Of
/// `native/`, only the release's own files: what a start made there from the game (`render.pack` and
/// its like) stays, and `tequila.exe` makes it again where a new version asks for that.
fn allowed_release_entry(raw: &str) -> Option<PathBuf> {
    if raw.contains('\0') {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.ends_with('/') {
        return None;
    }
    let path = Path::new(trimmed);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_str()?;
                if s.contains(':') {
                    return None;
                }
                clean.push(part);
            }
            _ => return None,
        }
    }
    let mut iter = clean.components();
    let first = iter.next()?.as_os_str().to_str()?;
    let second = iter.next();
    match (first, second) {
        (
            "tequila.exe" | "tequila-launcher.exe" | "LICENSE" | "ATTRIBUTION.md" | "README.md"
            | "CHANGELOG.md",
            None,
        ) => Some(clean),
        ("shader-replace", Some(file)) => {
            let name = file.as_os_str().to_str()?;
            let name = if crate::pcsetup::SHADER_SUBDIRS.contains(&name) {
                iter.next()?.as_os_str().to_str()?
            } else {
                name
            };
            (iter.next().is_none() && update_shader_name(name)).then_some(clean)
        }
        ("scripts" | "licenses" | "docs", Some(_)) => Some(clean),
        // The mod host is a release file the game starts without, so it is not in `SHIPPED`.
        ("native", Some(_)) => (crate::native::SHIPPED.contains(&trimmed)
            || crate::native::OPTIONAL_SHIPPED.contains(&trimmed)
            || trimmed == "native/tequila-modhost.dll")
            .then_some(clean),
        ("tools", Some(_)) => (trimmed == "tools/tequila-modtool.exe").then_some(clean),
        ("benchmark", Some(_)) => crate::runtimes::benchmark_hash(trimmed).map(|_| clean),
        _ => None,
    }
}

/// Refuses to traverse or overwrite any symlink or Windows reparse point (junction) inside `root`.
fn ensure_no_symlink_components(root: &Path, rel: &Path) -> Result<()> {
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => cur.push(part),
            _ => bail!("Invalid relative update path {}", rel.display()),
        }
        let meta = match fs::symlink_metadata(&cur) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("Checking {}", cur.display()));
            }
        };
        if meta.file_type().is_symlink() {
            bail!("Refusing to extract through symbolic link {}", cur.display());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                bail!("Refusing to extract through linked path {}", cur.display());
            }
        }
    }
    Ok(())
}

/// How the name of a file begins that is still being written.
const UNFINISHED: &str = ".tequila-new-";

/// Removes what an installation that was cut short had begun to write into `dir`.
fn remove_unfinished(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(UNFINISHED) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// At the start: downloads and copies of a while ago that a sudden end left in the folder. (Another launcher may be
/// at work on newer ones.)
fn sweep(root: &Path, now: SystemTime) {
    const LEFT_OVER: Duration = Duration::from_secs(60 * 60);
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let ours = [UNFINISHED, ".tequila-backup-", ".tequila-done-"]
            .iter()
            .any(|start| name.to_string_lossy().starts_with(start));
        let changed = entry.metadata().and_then(|meta| meta.modified()).ok();
        if ours && changed.is_some_and(|at| now.duration_since(at).is_ok_and(|age| age > LEFT_OVER)) {
            let _ = match entry.path().is_dir() {
                true => fs::remove_dir_all(entry.path()),
                false => fs::remove_file(entry.path()),
            };
        }
    }
}

pub(crate) fn write_atomic_file(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .context("Missing destination parent directory")?;
    fs::create_dir_all(parent)
        .map_err(file_error(parent))
        .context("Creating a folder")?;
    let mut temp = tempfile::Builder::new()
        .prefix(UNFINISHED)
        .tempfile_in(parent)
        .map_err(file_error(parent))
        .context("Creating a temp file")?;
    temp.write_all(bytes)
        .map_err(file_error(dest))
        .context("Writing a file")?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    match temp.persist(dest) {
        Ok(_) => Ok(()),
        Err(err) => {
            // On Windows `persist` fails if destination is read-only or locked; try explicit replace.
            let file = err.file;
            if dest.exists() {
                fs::remove_file(dest)
                    .map_err(file_error(dest))
                    .context("Could not replace a file — close TEQUILA, the Mod Tool and the game before updating")?;
            }
            file.persist(dest)
                .map(|_| ())
                .map_err(|e| file_error(dest)(e.error))
                .context("Replacing a file")
        }
    }
}

// Keep the previous package until the new launcher actually starts.
// Publish the rollback directory with one rename, before the first live write.
pub(crate) const JOURNAL: &str = ".tequila-rollback";
#[derive(Serialize, Deserialize)]
struct Journal {
    launcher_sha: String,
    // Backups use indices, never paths from the ZIP.
    files: Vec<(PathBuf, Option<String>)>,
}

pub(crate) fn install_lock(root: &Path) -> Result<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false)
        .open(root.join(".tequila-install.lock"))?;
    file.try_lock().context("Another TEQUILA installation is running")?;
    Ok(file)
}

pub(crate) fn sha_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn plan_rollback(root: &Path, launcher_sha: &str, paths: &[PathBuf]) -> Result<()> {
    let temp = tempfile::Builder::new().prefix(".tequila-backup-").tempdir_in(root)?;
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for path in paths {
        ensure!(seen.insert(path.as_os_str().to_ascii_lowercase()), "Duplicate update destination");
        ensure_no_symlink_components(root, path)?;
        let dest = root.join(path);
        let original = if dest.try_exists()? {
            let bytes = fs::read(&dest)?;
            let mut copy = File::create(temp.path().join(files.len().to_string()))?;
            copy.write_all(&bytes)?;
            copy.sync_all()?;
            Some(format!("{:x}", Sha256::digest(&bytes)))
        } else {
            None
        };
        files.push((path.clone(), original));
    }
    let journal = Journal { launcher_sha: launcher_sha.to_owned(), files };
    let mut manifest = File::create(temp.path().join("index.json"))?;
    serde_json::to_writer(&mut manifest, &journal)?;
    manifest.sync_all()?;
    drop(manifest);
    let journal_dir = root.join(JOURNAL);
    fs::rename(temp.path(), &journal_dir).map_err(file_error(&journal_dir))?;
    Ok(())
}

/// What is wrong with the journal for good: another try would not find it otherwise. Nothing if it can be used, or if
/// only reading it failed for now.
fn journal_damage(root: &Path) -> Result<Option<String>> {
    let missing = |error: &std::io::Error| matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory);
    let dir = root.join(JOURNAL);
    let index = match fs::read(dir.join("index.json")) {
        Ok(index) => index,
        Err(error) if missing(&error) => return Ok(Some("its index is missing".into())),
        Err(error) => return Err(error.into()),
    };
    let Ok(info) = serde_json::from_slice::<Journal>(&index) else { return Ok(Some("its index does not read".into())) };
    for (i, (path, old)) in info.files.iter().enumerate() {
        let Some(expected) = old else { continue };
        let kept = match fs::read(dir.join(i.to_string())) {
            Ok(bytes) => sha_hex(&bytes) == *expected,
            Err(error) if missing(&error) => false,
            Err(error) => return Err(error.into()),
        };
        // (One that is in its place already needs no copy.)
        if !kept && !fs::read(root.join(path)).is_ok_and(|there| sha_hex(&there) == *expected) {
            return Ok(Some(format!("the copy of {} is missing or damaged", path.display())));
        }
    }
    Ok(None)
}

/// [`recover`] at the start. A journal that cannot be used would keep the launcher from ever opening: it is put away
/// then, and this says so to the player.
pub(crate) fn recover_or_give_up(root: &Path, launched: Option<&Path>) -> Result<Option<String>> {
    let Err(error) = recover(root, launched) else { return Ok(None) };
    let Ok(Some(damage)) = journal_damage(root) else { return Err(error) };
    let journal = root.join(JOURNAL);
    eprintln!("updater: the interrupted update cannot be undone, {damage}");
    let away = tempfile::Builder::new().prefix(".tequila-done-").tempdir_in(root)?;
    fs::rename(&journal, away.path().join("damaged")).context("Putting a damaged update backup away")?;
    Ok(Some(not_undone(&damage)))
}

fn not_undone(damage: &str) -> String {
    format!(
        "An interrupted update could not be undone: {damage}. Files of two versions may be mixed. \
         Install a version again from the version menu, or unpack the download over this folder."
    )
}

pub(crate) fn recover(root: &Path, launched: Option<&Path>) -> Result<()> {
    let dir = root.join(JOURNAL);
    if !dir.try_exists()? { return Ok(()); }
    let info: Journal = serde_json::from_slice(&fs::read(dir.join("index.json"))?)?;
    let committed = match launched {
        Some(exe) => dir.join("complete").is_file() && format!("{:x}", Sha256::digest(fs::read(exe)?)) == info.launcher_sha,
        None => false,
    };
    if !committed {
        for (i, (path, old)) in info.files.iter().enumerate().rev() {
            let checked = allowed_release_entry(path.to_str().context("Invalid update path")?);
            // The journal also covers nested retired variants and pack markers.
            let retired = path.strip_prefix("shader-replace").is_ok_and(|inner| {
                inner
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
                    && inner
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|name| {
                            name == ".shader-pack-version"
                                || update_shader_name(&name.to_ascii_lowercase())
                        })
            });
            ensure!(
                (checked.as_ref() == Some(path) || retired)
                    && path != Path::new("tequila-launcher.exe"),
                "Unexpected rollback destination"
            );
            let dest = root.join(path);
            if let Some(expected) = old {
                if fs::read(&dest).is_ok_and(|there| sha_hex(&there) == *expected) {
                    continue;
                }
                let bytes = fs::read(dir.join(i.to_string()))?;
                ensure!(&format!("{:x}", Sha256::digest(&bytes)) == expected, "Damaged update backup");
                write_atomic_file(&dest, &bytes)?;
            } else if dest.try_exists()? {
                fs::remove_file(dest)?;
            }
        }
        for dir in info.files.iter().filter_map(|(path, _)| path.parent()).collect::<std::collections::BTreeSet<_>>() {
            remove_unfinished(&root.join(dir));
        }
    }
    // A second interruption during cleanup can only leave an inert temp dir.
    let retired = tempfile::Builder::new().prefix(".tequila-done-").tempdir_in(root)?;
    fs::rename(dir, retired.path().join("completed"))?;
    Ok(())
}

/// What the player has to know of an update that was cut short.
static RECOVERY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn recovery_notice() -> Option<String> {
    let is_mixed = || std::env::args_os().any(|arg| arg == version_switch::MIXED_ARG);
    RECOVERY.get().cloned().or_else(|| is_mixed().then(|| not_undone("a copy is missing or damaged")))
}

pub fn recover_installation() -> Result<()> {
    let exe = std::env::current_exe()?;
    let root = exe.parent().context("Missing install directory")?;
    let has_second = version_switch::has_previous_of(root, &exe);
    if root.join(JOURNAL).try_exists()? {
        let _lock = install_lock(root)?;
        let told = recover_or_give_up(root, Some(&exe)).context("Restoring an interrupted TEQUILA update")?;
        // (With a second copy of these files, what becomes of that counts.)
        told.filter(|_| !has_second).map(|told| RECOVERY.set(told));
    }
    sweep(root, SystemTime::now());
    let told = version_switch::settle(root, &exe)?;
    told.map(|told| RECOVERY.set(told));
    Ok(())
}

/// Two windows of this launcher would change the same settings in the words of two versions, and the program of the
/// one that stays open cannot be replaced.
fn ensure_one_window(current_exe: &Path) -> Result<()> {
    ensure!(!native::runs_twice(current_exe), "Another TEQUILA launcher is running. Close its window, or end it in the Task Manager, and try again");
    Ok(())
}
fn is_written(path: &Path, bytes: &[u8]) -> bool {
    fs::read(path).is_ok_and(|there| there == bytes)
}

/// A virus scanner may hold a program that was just written for a moment.
fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..10 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    fs::rename(from, to)
}

fn self_replace_executable(current_exe: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = current_exe
        .parent()
        .context("Current launcher path has no parent directory")?;
    let staged = append_suffix(current_exe, ".new");
    let backup = append_suffix(current_exe, ".old");

    {
        let mut f = File::create(&staged)
            .map_err(file_error(&staged))
            .context("Staging the new launcher")?;
        f.write_all(new_bytes)
            .map_err(file_error(&staged))
            .context("Writing the new launcher")?;
        f.sync_all()?;
    }
    if !is_written(&staged, new_bytes) {
        let _ = fs::remove_file(&staged);
        bail!("{} was not written as it came", staged.display());
    }

    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }

    // With a second name for the running program, Windows lets the new one take the first in one step: there is a
    // launcher at every moment, also if the PC goes off now.
    if fs::hard_link(current_exe, &backup).is_ok() {
        if rename_patiently(&staged, current_exe).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&backup);
    }

    // Where files cannot have two names (exFAT), in two steps: a running executable can be renamed.
    fs::rename(current_exe, &backup)
        .map_err(file_error(current_exe))
        .with_context(|| {
            format!(
                "Backing up running launcher in {} before replacement",
                parent.display()
            )
        })?;

    if let Err(err) = rename_patiently(&staged, current_exe) {
        let _ = rename_patiently(&backup, current_exe);
        let _ = fs::remove_file(&staged);
        return Err(file_error(current_exe)(err)).context("Installing the updated launcher");
    }

    Ok(())
}

// Walk only the packaged trees. Retired shaders use the same rollback
// journal as overwritten files. Never follow a symlink or junction.
fn collect_retired_shaders(
    root: &Path,
    relative: &Path,
    incoming: &std::collections::HashSet<std::ffi::OsString>,
    destinations: &mut Vec<PathBuf>,
) -> Result<()> {
    let dir = root.join("shader-replace").join(relative);
    let metadata = match fs::symlink_metadata(&dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            metadata.file_attributes() & 0x400 == 0,
            "Linked shader directory {}",
            dir.display()
        );
    }
    ensure!(
        metadata.is_dir(),
        "Invalid shader directory {}",
        dir.display()
    );
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let rel = relative.join(&name);
        let kind = entry.file_type()?;
        if (relative.as_os_str().is_empty()
            && crate::pcsetup::SHADER_SUBDIRS
                .iter()
                .any(|d| name.eq_ignore_ascii_case(d)))
            || (!relative.as_os_str().is_empty() && kind.is_dir())
        {
            collect_retired_shaders(root, &rel, incoming, destinations)?;
        } else if kind.is_file()
            && name.to_str().is_some_and(|n| {
                update_shader_name(&n.to_ascii_lowercase()) || n == ".shader-pack-version"
            })
            && !incoming.contains(&rel.as_os_str().to_ascii_lowercase())
        {
            destinations.push(Path::new("shader-replace").join(rel));
        }
    }
    Ok(())
}

/// Whether another program keeps `path` from being replaced.
fn is_in_use(path: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    cfg!(windows)
        && File::options()
            .write(true)
            .open(path)
            .is_err_and(|error| matches!(error.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION)))
}

/// Extract validated payload entries from `archive_file` into `install_dir`.
/// Returns any new `tequila-launcher.exe` bytes separately so the caller can perform
/// self-replacement only after every non-launcher file (including `tequila.exe`) succeeds.
fn apply_archive(archive_file: File, install_dir: &Path) -> Result<(Option<Vec<u8>>, bool)> {
    ensure!(!install_dir.join(JOURNAL).try_exists()?, "Restart TEQUILA to recover the previous update");
    let mut archive = ZipArchive::new(archive_file).context("Opening downloaded ZIP archive")?;
    let mut entries: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen_members = std::collections::HashSet::new();
    let mut total_extracted: u64 = 0;
    let mut launcher_bytes: Option<Vec<u8>> = None;
    let mut installed_tequila_exe = false;

    for i in 0..archive.len() {
        let mut member = archive.by_index(i).context("Reading ZIP entry")?;
        ensure!(
            !member.is_symlink(),
            "Archive contains unsupported symlink entry {}",
            member.name()
        );
        if member.is_dir() {
            continue;
        }
        let Some(rel) = allowed_release_entry(member.name()) else {
            // 0.5.1: a later release's new shader-replace/ folder is skipped, never the whole
            // update: 0.4.3 refused 0.5.0 that way for shader-replace/raw/. Nothing outside the
            // allow-list is written either way.
            if member.name().replace('\\', "/").trim_start_matches("./").starts_with("shader-replace/") {
                eprintln!("updater: skipping shader pack entry {} this launcher does not know", member.name());
            }
            continue;
        };
        ensure!(
            seen_members.insert(rel.as_os_str().to_ascii_lowercase()),
            "Duplicate archive member {}",
            rel.display()
        );
        ensure!(
            member.size() <= MAX_RELEASE_MEMBER,
            "Archive member {} exceeds size limit",
            rel.display()
        );
        let mut bytes = Vec::with_capacity(member.size().min(MAX_RELEASE_MEMBER) as usize);
        member
            .by_ref()
            .take(MAX_RELEASE_MEMBER + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("Extracting {}", rel.display()))?;
        ensure!(
            bytes.len() as u64 <= MAX_RELEASE_MEMBER,
            "Archive member {} exceeded size limit",
            rel.display()
        );
        total_extracted = total_extracted.saturating_add(bytes.len() as u64);
        ensure!(
            total_extracted <= MAX_RELEASE_EXTRACTED,
            "Release archive total extracted size exceeded limit"
        );
        if rel.starts_with("benchmark") {
            let name = rel.to_string_lossy().replace('\\', "/");
            let hash = crate::runtimes::benchmark_hash(&name).context("Unknown VIrage file")?;
            ensure!(format!("{:x}", Sha256::digest(&bytes)) == hash, "Invalid VIrage file {name}");
            // An existing benchmark may have custom routes or settings. Do not mix it with a new one.
            ensure_no_symlink_components(install_dir, &rel)?;
            if install_dir.join("benchmark/VIrage.asi").is_file() || install_dir.join(&rel).try_exists()? {
                continue;
            }
        }
        if rel == Path::new("tequila-launcher.exe") {
            launcher_bytes = Some(bytes);
        } else {
            if rel == Path::new("tequila.exe") {
                installed_tequila_exe = true;
            }
            entries.push((rel, bytes));
        }
    }

    ensure!(
        !entries.is_empty() || launcher_bytes.is_some(),
        "Downloaded release archive contained no TEQUILA files"
    );

    // Replace tequila.exe first so if an external game process holds a lock we abort cleanly
    // before touching shader-replace/ or the launcher executable.
    // The native version's files come next, for the same reason.
    entries.sort_by_key(|(rel, _)| match rel {
        rel if rel == Path::new("tequila.exe") => 0,
        rel if rel.starts_with(crate::native::FOLDER) => 1,
        _ => 2,
    });

    // Track shipped shader-replace/ files so retired .dxil/.views files left over from
    // older releases are pruned once the new release is written.
    let mut new_shader_files = std::collections::HashSet::new();
    let mut destinations = Vec::new();
    for (rel, bytes) in &entries {
        destinations.push(rel.clone());
        if let Ok(inner) = rel.strip_prefix("shader-replace") {
            ensure!(!bytes.is_empty(), "Empty shader file {}", inner.display());
            new_shader_files.insert(inner.as_os_str().to_ascii_lowercase());
        }
    }
    let retained = destinations.len();
    if !new_shader_files.is_empty() {
        for name in &new_shader_files {
            let dxil = Path::new(name).file_name().context("Missing shader name")?;
            ensure!(
                new_shader_files.contains(Path::new(dxil).with_extension("dxil").as_os_str()),
                "Orphaned shader file {}",
                Path::new(name).display()
            );
        }
        collect_retired_shaders(
            install_dir,
            Path::new(""),
            &new_shader_files,
            &mut destinations,
        )?;
    }

    // Found out now, nothing has to be undone.
    if let Some(name) = destinations.iter().find(|rel| is_in_use(&install_dir.join(rel))) {
        bail!("{} is in use. Close the game and other programs that use it, and try again", name.display());
    }

    // The journal names the launcher that must start for the update to count: the new
    // one, or the running one when the archive carries none.
    let launcher_sha = match &launcher_bytes {
        Some(bytes) => sha_hex(bytes),
        None => sha_hex(&fs::read(std::env::current_exe()?)?),
    };
    plan_rollback(install_dir, &launcher_sha, &destinations)?;
    for (rel, bytes) in &entries {
        ensure_no_symlink_components(install_dir, rel)?;
        write_atomic_file(&install_dir.join(rel), bytes)?;
    }
    for rel in &destinations[retained..] {
        let retired = install_dir.join(rel);
        fs::remove_file(&retired).map_err(file_error(&retired))?;
    }
    // Read once more from the folder: a scanner may have taken a file away, or the disk not have kept it.
    for (rel, bytes) in &entries {
        ensure!(is_written(&install_dir.join(rel), bytes), "{} is not as the release has it", rel.display());
    }
    File::create(install_dir.join(JOURNAL).join("complete"))?.sync_all()?;
    Ok((launcher_bytes, installed_tequila_exe))
}

/// Download, SHA-256 verify, extract, self-replace, and relaunch TEQUILA from the release [`check`] offers.
pub fn install_and_restart(
    app: &AppHandle,
    base: &Path,
    core_exe: &Path,
    allow_dev_updates: bool,
) -> Result<UpdateInfo> {
    let info = check(allow_dev_updates)?;
    if !info.update_available {
        bail!("TEQUILA v{} is already up to date", info.current_version);
    }
    install_verified_info(app, base, core_exe, info)
}

/// Download, SHA-256 verify, extract, self-replace, and relaunch TEQUILA to a specific selected release tag.
/// `from_menu`: the player picked it in the version menu ([`dev_builds_open`]).
#[allow(clippy::too_many_arguments)]
pub fn install_release(
    app: &AppHandle,
    base: &Path,
    core_exe: &Path,
    tag: String,
    asset_url: String,
    checksums_url: String,
    allow_dev_updates: bool,
    from_menu: bool,
) -> Result<UpdateInfo> {
    let dev_builds = dev_builds_open(&tag, allow_dev_updates, from_menu);
    let (version, source) = validate_release_request(&tag, &asset_url, &checksums_url, dev_builds)?;
    let info = UpdateInfo {
        current_version: CURRENT_VERSION.to_owned(),
        latest_version: version,
        update_available: true,
        release_name: tag.clone(),
        release_url: format!("https://github.com/{}/releases/tag/{tag}", source.repo),
        notes: String::new(),
        asset_url: Some(asset_url),
        asset_size: None,
        checksums_url: Some(checksums_url),
        source: source.name.to_owned(),
    };
    install_verified_info(app, base, core_exe, info)
}

/// The folder of the release: where the game's `tequila.exe` is, else this launcher's.
fn install_folder(core_exe: &Path, current_exe: &Path) -> Result<PathBuf> {
    [core_exe, current_exe]
        .into_iter()
        .filter(|exe| !exe.as_os_str().is_empty())
        .find_map(|exe| exe.parent().map(Path::to_owned))
        .context("Could not determine TEQUILA install directory")
}

fn install_verified_info(
    app: &AppHandle,
    base: &Path,
    core_exe: &Path,
    info: UpdateInfo,
) -> Result<UpdateInfo> {
    let current_exe = std::env::current_exe().context("Locating current launcher executable")?;
    let install_dir = install_folder(core_exe, &current_exe)?;

    ensure_one_window(&current_exe)?;
    ensure_ready(&install_dir)?;
    version_switch::ensure_settings(base, &info.latest_version)?;
    // (For one read, not for the whole download.)
    let client = http_client(Duration::from_secs(30))?;
    let tell = |stage: &str, message: String, bytes, total| emit_progress(app, stage, message, bytes, total);
    let temp = download_verified_zip(&tell, &client, &info, &install_dir)?;

    emit_progress(
        app,
        "installing",
        format!("Installing TEQUILA v{}…", info.latest_version),
        0,
        None,
    );
    let archive_file = temp.reopen().context("Reopening downloaded update archive")?;
    // (Mostly over by now: the download took its time.)
    version_switch::wait_for_watch(&install_dir, version_switch::LONGEST)?;
    ensure_one_window(&current_exe)?;
    let relaunch_target = install_archive(archive_file, &install_dir, &current_exe, base, &info.latest_version)?;
    drop(temp);

    emit_progress(
        app,
        "restarting",
        format!("Installed TEQUILA v{} — restarting…", info.latest_version),
        0,
        None,
    );

    let replaced = append_suffix(&current_exe, ".old");
    if let Err(error) =
        version_switch::start_watched(&replaced, &current_exe, &install_dir, &relaunch_target, base, &info.latest_version)
    {
        eprintln!("updater: {error:#}");
        process::command(&relaunch_target)
            .spawn()
            .with_context(|| format!("Relaunching {}", relaunch_target.display()))?;
    }
    app.exit(0);
    Ok(info)
}

/// Files of this release that launchers up to 1.1.0 leave out when they install it: they do not know them yet.
const LEFT_OUT: [&str; 4] = [
    "native/dstorage.dll",
    "native/dstoragecore.dll",
    "native/tequila-modhost.dll",
    "tools/tequila-modtool.exe",
];
/// In the release's folder: the version whose files were all looked at. What is missing after that was taken away by
/// the player or a virus scanner, and is not downloaded at every start.
const LOOKED_AT: &str = ".tequila-files-checked";

/// The release this launcher came from. 2.0.0-legacy has a tag that no launcher reads as a version.
fn own_tag(version: &str) -> String {
    let prefix = if version.ends_with("-legacy") { "manual-" } else { "v" };
    format!("{prefix}{version}")
}

fn lacks_files(root: &Path) -> bool {
    // (Not in a developer's build folder.)
    ["tequila.exe", "native/tequila_native.dll"].iter().all(|name| root.join(name).is_file())
        && LEFT_OUT.iter().any(|name| !root.join(name).exists())
        && !fs::read_to_string(root.join(LOOKED_AT)).is_ok_and(|version| version == CURRENT_VERSION)
}

/// The ZIP of the release this launcher came from.
fn download_own_release(dir: &Path) -> Result<NamedTempFile> {
    let client = http_client(Duration::from_secs(30))?;
    let tag = own_tag(CURRENT_VERSION);
    let mut result = Err(anyhow!(NotThere));
    // A release candidate is only in the other repository. Whatever comes has to be this very build, see `add_left_out`.
    for source in sources(true) {
        let asset = |name: &str| format!("https://github.com/{}/releases/download/{tag}/{name}", source.repo);
        let info = UpdateInfo {
            current_version: CURRENT_VERSION.to_owned(),
            latest_version: CURRENT_VERSION.to_owned(),
            update_available: false,
            release_name: tag.clone(),
            release_url: format!("https://github.com/{}/releases/tag/{tag}", source.repo),
            notes: String::new(),
            asset_url: Some(asset(ASSET_NAME)),
            asset_size: None,
            checksums_url: Some(asset(CHECKSUMS_NAME)),
            source: source.name.to_owned(),
        };
        result = download_verified_zip(&|_, _, _, _| {}, &client, &info, dir);
        if !result.as_ref().is_err_and(|error| error.is::<NotThere>()) {
            break;
        }
    }
    result
}

/// Adds the files of this release that the launcher before left out. Nothing that is there is changed. Returns whether
/// files were added.
pub fn complete_release(core_exe: &Path) -> Result<bool> {
    let root = install_folder(core_exe, &std::env::current_exe().context("Locating current launcher executable")?)?;
    if !lacks_files(&root) {
        return Ok(false);
    }
    ensure_ready(&root)?;
    let zip = download_own_release(&root)?;
    // The launcher before may still take this version back.
    version_switch::wait_for_watch(&root, version_switch::LONGEST)?;
    let added = add_left_out(zip.reopen().context("Reopening the downloaded release")?, &root)?;
    write_atomic_file(&root.join(LOOKED_AT), CURRENT_VERSION.as_bytes())?;
    Ok(added)
}

fn add_left_out(archive: File, root: &Path) -> Result<bool> {
    let _lock = install_lock(root)?;
    ensure!(!root.join(JOURNAL).try_exists()?, "Restart to finish the previous update");
    let mut archive = ZipArchive::new(archive).context("Opening downloaded ZIP archive")?;
    let read = |member: &mut zip::read::ZipFile<'_, File>| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        member.take(MAX_RELEASE_MEMBER + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_RELEASE_MEMBER, "Archive member exceeded size limit");
        Ok(bytes)
    };
    // The same version can have been built twice: files of another build are not mixed in.
    let game = read(&mut archive.by_name("tequila.exe").context("The release has no tequila.exe")?)?;
    if fs::read(root.join("tequila.exe"))? != game {
        eprintln!("updater: the installed tequila.exe is not the released one, so its missing files are not added");
        return Ok(false);
    }
    drop(game);
    // An existing benchmark may have custom routes or settings. Do not mix it with a new one.
    let benchmark = !root.join("benchmark/VIrage.asi").exists();
    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).context("Reading ZIP entry")?;
        let Some(rel) = allowed_release_entry(member.name()) else { continue };
        let name = rel.to_string_lossy().replace('\\', "/");
        if !LEFT_OUT.contains(&name.as_str()) && !(benchmark && rel.starts_with("benchmark")) {
            continue;
        }
        ensure!(!member.is_symlink(), "Archive contains unsupported symlink entry {name}");
        ensure_no_symlink_components(root, &rel)?;
        if root.join(&rel).try_exists()? {
            continue;
        }
        let bytes = read(&mut member).with_context(|| format!("Extracting {name}"))?;
        if rel.starts_with("benchmark") {
            ensure!(crate::runtimes::benchmark_hash(&name) == Some(sha_hex(&bytes).as_str()), "Invalid VIrage file {name}");
        }
        files.push((rel, bytes));
    }
    // Last the ones that are looked for at the next start, should this be cut short.
    files.sort_by_key(|(rel, _)| !rel.starts_with("benchmark"));
    for (rel, bytes) in &files {
        write_atomic_file(&root.join(rel), bytes)?;
    }
    Ok(!files.is_empty())
}

/// The ZIP, what is in it and the copies of what it replaces: about 500 MB for 1.0.0.
const INSTALL_ROOM: u64 = 768 * 1024 * 1024;

/// What would end an installation is found out before the download.
fn ensure_ready(install_dir: &Path) -> Result<()> {
    ensure!(!install_dir.join(JOURNAL).try_exists()?, "Restart to finish the previous update");
    NamedTempFile::new_in(install_dir)
        .with_context(|| format!("TEQUILA cannot write to its folder {}", install_dir.display()))?;
    ensure_room(install_dir, native::free(install_dir))
}

/// `free`: None where it is not known. Then a full disk shows while writing, and is undone.
fn ensure_room(install_dir: &Path, free: Option<u64>) -> Result<()> {
    if let Some(free) = free.filter(|free| *free < INSTALL_ROOM) {
        bail!(
            "Not enough free space in {}: {} MB are needed, {} MB are free",
            install_dir.display(),
            INSTALL_ROOM >> 20,
            free >> 20
        );
    }
    Ok(())
}

/// A release has both programs. One without them was not packed right, and is not begun with.
fn ensure_whole_package(archive: &File) -> Result<()> {
    let archive = ZipArchive::new(archive.try_clone()?).context("Opening downloaded ZIP archive")?;
    for name in ["tequila.exe", "tequila-launcher.exe"] {
        ensure!(archive.index_for_name(name).is_some(), "The release has no {name}");
    }
    Ok(())
}

/// Installs `archive` over the release in `install_dir`, whose launcher is this program at `current_exe`, or changes
/// nothing. Returns the launcher to start.
fn install_archive(
    archive: File,
    install_dir: &Path,
    current_exe: &Path,
    base: &Path,
    version: &str,
) -> Result<PathBuf> {
    ensure_whole_package(&archive)?;
    let _lock = install_lock(install_dir)?;
    ensure!(!install_dir.join(JOURNAL).try_exists()?, "Restart to finish the previous update");
    // The launcher that is started is the one in the release's folder. This one may run from another.
    let launcher = install_dir.join("tequila-launcher.exe");
    let is_there = matches!((fs::canonicalize(&launcher), fs::canonicalize(current_exe)), (Ok(a), Ok(b)) if a == b);
    let before = if is_there { None } else { fs::read(&launcher).ok() };

    let left = std::cell::Cell::new(false);
    let applied = apply_archive(archive, install_dir).and_then(|(launcher_bytes, _)| {
        let new_launcher = launcher_bytes.context("The release has no tequila-launcher.exe")?;
        if let Ok(mut cfg) = Config::load(base)
            && crate::config::migrate_core_exe(&mut cfg.paths, Some(install_dir))
        {
            let _ = cfg.save(base);
        }
        version_switch::keep_previous(install_dir, current_exe)?;
        left.set(true);
        version_switch::leave(base, version)?;
        if !is_there {
            write_atomic_file(&launcher, &new_launcher)?;
        }
        // Last of all: from here on the new launcher finishes the journal.
        self_replace_executable(current_exe, &new_launcher)
    });
    let Err(error) = applied else { return Ok(launcher) };
    if left.get() {
        version_switch::undo_leave(base);
    }
    let undone = recover(install_dir, None).and_then(|()| match (is_there, before) {
        (true, _) => Ok(()),
        (false, Some(bytes)) => write_atomic_file(&launcher, &bytes),
        (false, None) if launcher.is_file() => Ok(fs::remove_file(&launcher)?),
        (false, None) => Ok(()),
    });
    match undone.and_then(|()| version_switch::settle(install_dir, current_exe)) {
        Ok(_) => Err(error),
        Err(undone) => Err(anyhow!(
            "Update failed ({error:#}); automatic rollback also failed ({undone:#}) — restart TEQUILA to recover"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::ResponseBuilderExt;
    use tauri::http;
    use zip::write::SimpleFileOptions;


    #[test]
    fn shader_variant_folders_are_allowed() {
        for sub in ["nvidia-od", "raw"] {
            let entry = format!("shader-replace/{sub}/0123456789abcdef.compute.dxil");
            assert!(allowed_release_entry(&entry).is_some(), "{entry}");
        }
        assert!(allowed_release_entry("shader-replace/other/0123456789abcdef.compute.dxil").is_none());
        assert!(allowed_release_entry("shader-replace/raw/x/0123456789abcdef.compute.dxil").is_none());
    }
    #[test]
    fn notes_come_from_the_dev_repository_only_when_asked_for() {
        let release = |tag: &str, draft: bool, prerelease: bool| serde_json::json!({
            "tag_name": tag, "name": null, "body": null, "html_url": "", "published_at": "", "draft": draft, "prerelease": prerelease,
        });
        let collect = |dev_builds: bool, experimental: bool, main_up: bool| {
            let asked = std::sync::atomic::AtomicUsize::new(0);
            let (sources, cache) = (sources(dev_builds), Mutex::default());
            ask_due(&sources, Look::Online, 1, &cache, |source| {
                asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let list = match source == MAIN {
                    true if !main_up => bail!("offline"),
                    true => serde_json::json!([release("v1.0.0", false, false), release("v2.0.0", true, false)]),
                    false => serde_json::json!([release("v1.0.1-rc1", false, false), release("v1.0.1-rc1.exp", false, true)]),
                };
                Ok(serde_json::from_value(list).unwrap())
            });
            let cache = lock(&cache);
            let (notes, complete) = (kept_notes(&sources, &cache, experimental), !sources.iter().any(|s| cache.failed(s.repo)));
            (notes.into_iter().map(|n| n.tag).collect::<Vec<_>>().join(" "), complete, asked.into_inner())
        };
        assert_eq!(collect(false, false, true), ("v1.0.0".to_owned(), true, 1));
        assert_eq!(collect(true, false, true), ("v1.0.0 v1.0.1-rc1".to_owned(), true, 2));
        assert_eq!(collect(true, true, true), ("v1.0.0 v1.0.1-rc1 v1.0.1-rc1.exp".to_owned(), true, 2));
        // One of the two is shown, and it is said that something is missing.
        assert_eq!(collect(true, false, false), ("v1.0.1-rc1".to_owned(), false, 2));
        assert_eq!(collect(false, false, false), (String::new(), false, 1));
    }

    #[test]
    fn a_release_list_that_is_no_list_is_an_error_and_ends_in_time() {
        // One answer, then nothing more while the connection stays open.
        let ask = |answer: String| {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}/", server.local_addr().unwrap());
            let (done, wait) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                let _ = stream.read(&mut [0; 4096]);
                stream.write_all(answer.as_bytes()).unwrap();
                let _ = wait.recv();
            });
            let client = Client::builder().no_proxy().timeout(Duration::from_millis(500)).build().unwrap();
            let started = Instant::now();
            let list = client.get(address).send().map_err(Into::into).and_then(|r| read_github_releases(MAIN, r));
            drop(done);
            thread.join().unwrap();
            assert!(started.elapsed() < Duration::from_secs(5));
            list.map(|list| list.len())
        };
        let whole = |status: &str, body: &str| format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        assert_eq!(ask(whole("200 OK", r#"[{"tag_name":"v1.0.0","body":null}]"#)).unwrap(), 1);
        for answer in [
            whole("500 Internal Server Error", "[]"),
            whole("503 Service Unavailable", "<html>Unicorn!</html>"),
            whole("403 rate limit exceeded", "{}"),
            whole("429 Too Many Requests", "{}"),
            whole("200 OK", "<html>Sign in to this Wi-Fi</html>"),
            whole("200 OK", r#"{"message":"no list"}"#),
            whole("200 OK", ""),
            // The text stops in the middle, and no answer at all.
            "HTTP/1.1 200 OK\r\nContent-Length: 900\r\n\r\n[{\"tag_name\":".to_owned(),
            String::new(),
        ] {
            assert!(ask(answer.clone()).is_err(), "{answer}");
        }
        // When it answers again is taken from what GitHub says.
        let until = |head: &str| {
            let error = ask(format!("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n{head}\r\n")).unwrap_err();
            error.downcast_ref::<Limited>().unwrap().until
        };
        assert_eq!(until("x-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1798742234\r\n"), 1_798_742_234);
        assert_eq!((until(""), until("x-ratelimit-reset: soon\r\n")), (0, 0));
        let now = crate::game_state::now_unix_secs();
        assert!((now + 90..now + 100).contains(&until("retry-after: 90\r\nx-ratelimit-reset: 1\r\n")));
    }

    #[test]
    fn notes_that_came_once_stay_and_github_is_not_asked_each_time() {
        let cache = Mutex::default();
        let collect = |look: Look, now: u64, up: bool| {
            let asked = std::sync::atomic::AtomicUsize::new(0);
            let sources = [MAIN, DEV];
            ask_due(&sources, look, now, &cache, |source| {
                asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                match (up, source == MAIN) {
                    (true, main) => {
                        let tag = if main { "v1.0.0" } else { "v1.0.1-rc1" };
                        Ok(serde_json::from_value(serde_json::json!([{ "tag_name": tag, "published_at": null }])).unwrap())
                    }
                    (false, true) => bail!("offline"),
                    (false, false) => panic!("a request that breaks off"),
                }
            });
            let cache = lock(&cache);
            let tags: Vec<_> = kept_notes(&sources, &cache, false).into_iter().map(|n| n.tag).collect();
            (tags.join(" "), !cache.failed(MAIN.repo) && !cache.failed(DEV.repo), asked.into_inner())
        };
        let both = || "v1.0.0 v1.0.1-rc1".to_owned();
        assert_eq!(collect(Look::Kept, 1000, true), (String::new(), true, 0));
        assert_eq!(collect(Look::Online, 1000, false), (String::new(), false, 2));
        assert_eq!(collect(Look::Online, 1001, true), (String::new(), false, 0));
        assert_eq!(collect(Look::Again, 1002, true), (both(), true, 2));
        assert_eq!(collect(Look::Online, 1003, true), (both(), true, 0));
        assert_eq!(collect(Look::Again, 1003, true), (both(), true, 0));
        assert_eq!(collect(Look::Again, 1100, true), (both(), true, 2));
        assert_eq!(collect(Look::Online, 90_000, false), (both(), false, 2));
        assert_eq!(collect(Look::Kept, 90_001, false), (both(), false, 0));
    }

    #[test]
    fn latest_redirect_extracts_the_original_version_segment() {
        for (suffix, tag) in [
            ("v0.4.4", "v0.4.4"),
            ("V1.2.3-rc.1/", "V1.2.3-rc.1"),
            ("1.2.3?ref=latest#notes", "1.2.3"),
        ] {
            let url = Url::parse(&format!(
                "https://github.com/Owner/Port/releases/tag/{suffix}"
            ))
            .unwrap();
            assert_eq!(github_release_tag("owner/port", &url), Some(tag));
        }
    }

    #[test]
    fn latest_redirect_rejects_wrong_origin_repo_and_unsafe_tags() {
        for raw in [
            "http://github.com/o/p/releases/tag/v1",
            "https://github.com.evil.example/o/p/releases/tag/v1",
            "https://evil@github.com/o/p/releases/tag/v1",
            "https://github.com:8443/o/p/releases/tag/v1",
            "https://github.com/other/p/releases/tag/v1",
            "https://github.com/o/p2/releases/tag/v1",
            "https://github.com/o/p/releases/latest",
            "https://github.com/o/p/releases/tag/",
            "https://github.com/o/p/releases/tag/nightly",
            "https://github.com/o/p/releases/tag/v1.2.3-/file",
            "https://github.com/o/p/releases/tag/v1.2.3-rc%2Ffile",
            "https://github.com/o/p/releases/tag/v1.2.3-rc%5Cfile",
            "https://github.com/o/p/releases/tag/v1.2.3-",
        ] {
            assert_eq!(
                github_release_tag("o/p", &Url::parse(raw).unwrap()),
                None,
                "{raw}"
            );
        }
    }

    fn page_response(status: u16, path: &str) -> Response {
        http::Response::builder()
            .status(status)
            .url(Url::parse(&format!("https://github.com/{REPO}/releases/{path}")).unwrap())
            .body("")
            .unwrap()
            .into()
    }

    #[test]
    fn github_rate_limit_pins_both_downloads_to_the_redirect_tag() {
        for status in [403, 429, 503] {
            let mut api = http::Response::builder().status(status);
            if status == 503 {
                api = api.header("x-ratelimit-remaining", "0");
            }
            let info = check_response(MAIN, api.body("limited").unwrap().into(), || {
                Ok(page_response(200, "tag/v99.1.2?ref=latest"))
            })
            .unwrap();
            let base = format!("https://github.com/{REPO}/releases");
            assert!(info.update_available);
            assert_eq!(info.latest_version, "99.1.2");
            assert_eq!(info.release_name, "v99.1.2");
            assert_eq!(info.release_url, format!("{base}/tag/v99.1.2"));
            assert_eq!(
                info.asset_url.unwrap(),
                format!("{base}/download/v99.1.2/tequila-win64.zip")
            );
            assert_eq!(
                info.checksums_url.unwrap(),
                format!("{base}/download/v99.1.2/SHA256SUMS.txt")
            );
            assert_eq!(info.asset_size, None);
            assert_eq!(info.source, MAIN.name);
        }
        for version in ["0.0.0", CURRENT_VERSION] {
            let page = page_response(200, &format!("tag/v{version}"));
            assert!(!github_page_info(MAIN, page).unwrap().update_available);
        }
    }

    #[test]
    fn github_fallback_reports_both_failures() {
        for (page, expected) in [
            (page_response(404, "tag/v1"), "404"),
            (page_response(200, "latest"), "valid release tag"),
        ] {
            let api = http::Response::builder().status(403).body("").unwrap();
            let err = check_response(MAIN, api.into(), || Ok(page)).unwrap_err();
            let message = err.to_string();
            assert!(
                message.contains("403") && message.contains(expected),
                "{message}"
            );
        }
    }

    #[test]
    fn github_preserves_successful_metadata_and_unrelated_errors() {
        let no_page = || panic!("unexpected release fallback");
        let body = r#"{"tag_name":"v99.1.2","body":"notes","assets":[
            {"name":"tequila-win64.zip","browser_download_url":"https://github.com/zip","size":42}
        ]}"#;
        // The final request in the quota is still a successful API response.
        let api = http::Response::builder()
            .header("x-ratelimit-remaining", "0")
            .body(body)
            .unwrap();
        let info = check_response(MAIN, api.into(), no_page).unwrap();
        assert_eq!(info.notes, "notes");
        assert_eq!(info.asset_size, Some(42));
        assert_eq!(info.asset_url.as_deref(), Some("https://github.com/zip"));
        assert!(info.checksums_url.is_none());
        for status in [200, 401, 404, 500, 503] {
            let api = http::Response::builder()
                .status(status)
                .body("invalid")
                .unwrap();
            assert!(check_response(MAIN, api.into(), no_page).is_err());
        }
    }

    #[test]
    fn semver_ordering_handles_v_prefix_and_prereleases() {
        assert!(is_newer("0.1.1", "0.2.0"));
        assert!(is_newer("0.1.1", "v0.2.0"));
        assert!(is_newer("0.2.9", "0.2.10"));
        assert!(is_newer("0.7.2-marc.9", "0.7.2-marc.10"));
        assert!(is_newer("0.7.2-marc.10", "0.7.2"));
        assert!(is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer("0.2.0", "not-a-version"));
    }

    #[test]
    fn release_candidates_are_ordered_by_number_with_and_without_a_dot() {
        let order = [
            "0.8.0", "0.8.1-1", "0.8.1-beta9", "0.8.1-rc", "0.8.1-rc.1", "0.8.1-rc.9", "0.8.1-rc.10", "0.8.1-rc1",
            "0.8.1-rc1.1", "0.8.1-rc2", "0.8.1-rc3", "0.8.1-rc10", "0.8.1", "0.8.2-rc1",
        ];
        for (i, a) in order.iter().enumerate() {
            for (j, b) in order.iter().enumerate() {
                assert_eq!(is_newer(a, b), i < j, "{a} -> {b}");
            }
        }
    }

    fn release(source: Source, tag: &str) -> serde_json::Value {
        let file = |name| serde_json::json!({
            "name": name, "size": 42,
            "browser_download_url": format!("https://github.com/{}/releases/download/{tag}/{name}", source.repo),
        });
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": tag.contains('-'), "assets": [file(ASSET_NAME), file(CHECKSUMS_NAME)],
        })
    }

    fn newest_tag(list: &[serde_json::Value]) -> Option<String> {
        newest_release(serde_json::from_value(list.into()).unwrap(), false).map(|r| r.tag_name)
    }

    /// A check by version `current`: what it offers, and the repositories it asked.
    fn offered(current: &str, allow: bool, official: &str, dev: &[&str]) -> (UpdateInfo, Vec<&'static str>) {
        let mut asked = Vec::new();
        let info = check_sources(allow, |source| {
            asked.push(source.repo);
            let found = if source == MAIN {
                serde_json::from_value(release(source, official))?
            } else {
                let list = dev.iter().map(|tag| release(source, tag)).collect::<Vec<_>>();
                newest_release(serde_json::from_value(list.into())?, false).context("none")?
            };
            Ok(release_info(source, found, current))
        })
        .unwrap();
        (info, asked)
    }

    #[test]
    fn the_dev_repository_is_never_asked_unless_allowed() {
        assert_eq!((MAIN.repo, DEV.repo), (REPO, "Ememas07/tequila"));
        let (info, asked) = offered("0.8.0", false, "v0.8.0", &["v0.8.1-rc1"]);
        assert!(!info.update_available);
        assert_eq!(asked, [MAIN.repo]);
        // Not even when the official one cannot be reached.
        let mut asked = Vec::new();
        assert!(check_sources(false, |source| { asked.push(source.repo); bail!("offline") }).is_err());
        assert_eq!(asked, [MAIN.repo]);
    }

    #[test]
    fn dev_updates_come_after_official_ones() {
        for (current, official, dev, version, source) in [
            ("0.8.0", "v0.8.0", &["v0.8.1-rc1"][..], "0.8.1-rc1", DEV),
            ("0.8.1-rc1", "v0.8.0", &["v0.8.1-rc1", "v0.8.1-rc2"], "0.8.1-rc2", DEV),
            ("0.8.1-rc2", "v0.8.0", &["v0.8.1-rc10", "v0.8.1-rc9", "v0.8.1-rc2"], "0.8.1-rc10", DEV),
            ("0.8.1-rc2", "v0.8.1", &["v0.8.1-rc3"], "0.8.1", MAIN),
            // Also over a higher one: that is offered once the official one is installed.
            ("0.8.0", "v0.8.1", &["v0.8.2-rc1"], "0.8.1", MAIN),
            ("0.8.1", "v0.8.1", &["v0.8.2-rc1"], "0.8.2-rc1", DEV),
        ] {
            let (info, asked) = offered(current, true, official, dev);
            assert!(info.update_available, "{current}");
            assert_eq!((info.latest_version.as_str(), info.source.as_str()), (version, source.name), "{current}");
            assert_eq!(asked.contains(&DEV.repo), source == DEV, "{current}");
            let base = format!("https://github.com/{}/releases/download/v{version}", source.repo);
            assert_eq!(info.asset_url.unwrap(), format!("{base}/{ASSET_NAME}"));
            assert_eq!(info.checksums_url.unwrap(), format!("{base}/{CHECKSUMS_NAME}"));
        }
        for (current, dev) in [("0.8.1", &["v0.8.1-rc3"][..]), ("0.8.1", &["v0.7.3-marc.4"]), ("0.8.2-rc2", &["v0.8.2-rc2"])] {
            let (info, _) = offered(current, true, "v0.8.1", dev);
            assert!(!info.update_available && info.source == MAIN.name, "{current}");
        }
    }

    #[test]
    fn prerelease_notes_from_dev_are_shown_when_already_on_rc() {
        let info = check_sources(true, |source| {
            let mut rel = if source == MAIN {
                release(source, "v1.0.1")
            } else {
                release(source, "v1.1.0-rc1")
            };
            rel["body"] = if source == MAIN {
                "Stable 1.0.1 notes".into()
            } else {
                "RC1 changelog notes".into()
            };
            Ok(release_info(source, serde_json::from_value(rel)?, "1.1.0-rc1"))
        })
        .unwrap();
        assert!(!info.update_available);
        assert_eq!(info.latest_version, "1.1.0-rc1");
        assert_eq!(info.notes, "RC1 changelog notes");
        assert_eq!(info.source, DEV.name);
    }

    #[test]
    fn a_failed_check_of_one_repository_leaves_the_other() {
        let info = |source, tag: &str| {
            release_info(source, serde_json::from_value(release(source, tag)).unwrap(), "0.8.0")
        };
        let dev_down = check_sources(true, |s| if s == MAIN { Ok(info(s, "v0.8.0")) } else { bail!("limited") });
        assert_eq!(dev_down.unwrap().source, MAIN.name);
        let main_down = |tag| check_sources(true, move |s| if s == DEV { Ok(info(s, tag)) } else { bail!("limited") });
        assert_eq!(main_down("v0.8.1-rc1").unwrap().latest_version, "0.8.1-rc1");
        // Nobody knows whether there is an official update: not "up to date".
        assert!(main_down("v0.8.0").is_err());
    }

    #[test]
    fn the_newest_release_is_a_published_one_with_both_files() {
        let good = |tag| release(DEV, tag);
        let mut draft = good("v0.8.1-rc9");
        draft["draft"] = true.into();
        let mut no_zip = good("v0.8.1-rc8");
        no_zip["assets"].as_array_mut().unwrap().remove(0);
        let mut no_sums = good("v0.8.1-rc7");
        no_sums["assets"].as_array_mut().unwrap().remove(1);
        let unusable = [draft, no_zip, no_sums, good("nightly")];
        assert_eq!(newest_tag(&unusable), None);
        let mut list = unusable.to_vec();
        list.extend(["v0.8.1-rc1", "v0.8.1-rc2", "v0.7.3-marc.4"].map(good));
        assert_eq!(newest_tag(&list).as_deref(), Some("v0.8.1-rc2"));
        assert_eq!(newest_tag(&[good("v0.8.1-rc3"), good("v0.8.1")]).as_deref(), Some("v0.8.1"));
    }

    /// As the dev repository publishes them: release candidates as full releases, test builds as pre-releases.
    fn experimental_build(tag: &str) -> serde_json::Value {
        let mut build = release(DEV, tag);
        build["prerelease"] = true.into();
        build["name"] = format!("Tequila {tag} (Experimental Test Build)").into();
        build
    }

    #[test]
    fn experimental_test_builds_are_not_offered_over_release_candidates() {
        let mut rc1 = release(DEV, "v0.8.3-rc1");
        rc1["prerelease"] = false.into();
        let exp = experimental_build("v0.8.3-rc1.exp");
        // v0.8.3-rc1.exp sorts above v0.8.3-rc1, so without the filter every rc1 launcher replaced it.
        assert!(is_newer("0.8.3-rc1", "0.8.3-rc1.exp"));
        let list = [exp.clone(), rc1.clone(), experimental_build("rc4-exp"), release(DEV, "v0.8.2-rc5")];
        assert_eq!(newest_tag(&list).as_deref(), Some("v0.8.3-rc1"));
        let all = newest_release(serde_json::from_value(serde_json::Value::from(list.to_vec())).unwrap(), true);
        assert_eq!(all.map(|r| r.tag_name).as_deref(), Some("v0.8.3-rc1.exp"));
        // Already on the test build: nothing older is offered, and the next release candidate is.
        let found = |list: Vec<serde_json::Value>| newest_release(serde_json::from_value(list.into()).unwrap(), false).unwrap();
        assert!(!release_info(DEV, found(vec![exp.clone(), rc1.clone()]), "0.8.3-rc1.exp").update_available);
        let mut rc2 = release(DEV, "v0.8.3-rc2");
        rc2["prerelease"] = false.into();
        let info = release_info(DEV, found(vec![exp, rc1, rc2]), "0.8.3-rc1.exp");
        assert!(info.update_available);
        assert_eq!(info.latest_version, "0.8.3-rc2");
    }

    #[test]
    fn only_tagged_or_named_pre_releases_are_experimental() {
        for tag in ["v0.8.3-rc1.exp", "rc4-exp", "v0.8.2-rc4-exp", "v0.9.0-exp.2", "v0.9.0-EXP1"] {
            assert!(experimental_tag(tag), "{tag}");
        }
        for tag in ["v0.8.3-rc1", "v0.8.3", "v0.7.3-marc.4", "v0.9.0-expanded", "v0.9.0-rc1.export"] {
            assert!(!experimental_tag(tag), "{tag}");
        }
        let parse = |v: serde_json::Value| serde_json::from_value::<GitHubRelease>(v).unwrap();
        assert!(parse(experimental_build("v0.8.3-rc1.exp")).experimental());
        // A full release is never left out, whatever its tag; nor a pre-release that does not say it is a test build.
        let mut full = experimental_build("v0.8.3-rc1.exp");
        full["prerelease"] = false.into();
        assert!(!parse(full).experimental());
        let mut plain = release(DEV, "v0.8.3-rc2");
        plain["prerelease"] = true.into();
        assert!(!parse(plain).experimental());
    }

    #[test]
    fn dev_releases_are_read_from_the_list_and_fall_back_when_limited() {
        assert_eq!(DEV.api(), "https://api.github.com/repos/Ememas07/tequila/releases?per_page=15");
        assert!(MAIN.api().ends_with("/releases/latest"));
        let respond = |status: u16, body: String| -> Response {
            http::Response::builder().status(status).body(body).unwrap().into()
        };
        let list = serde_json::json!([release(DEV, "v99.0.0-rc2"), release(DEV, "v99.0.0-rc10")]).to_string();
        let info = check_response(DEV, respond(200, list), || panic!("unexpected release fallback")).unwrap();
        assert!(info.update_available);
        assert_eq!(info.latest_version, "99.0.0-rc10");
        assert!(check_response(DEV, respond(200, "[]".into()), || panic!("unexpected release fallback")).is_err());

        let page = |repo: &str| -> Response {
            let url = Url::parse(&format!("https://github.com/{repo}/releases/tag/v99.0.0")).unwrap();
            http::Response::builder().url(url).body("").unwrap().into()
        };
        let info = check_response(DEV, respond(403, String::new()), || Ok(page(DEV.repo))).unwrap();
        assert_eq!(
            info.asset_url.unwrap(),
            "https://github.com/Ememas07/tequila/releases/download/v99.0.0/tequila-win64.zip"
        );
        // Each repository's redirect has to stay in it.
        for (source, other) in [(DEV, OFFICIAL_REPO), (MAIN, DEV_REPO)] {
            assert!(check_response(source, respond(403, String::new()), || Ok(page(other))).is_err());
        }
    }

    // Run the exact updater replacement/launch path in a disposable directory.
    // A child running from the installed name replaces its own mapped image,
    // then launches the new one to process the committed journal.
    #[test]
    #[cfg(windows)]
    fn live_self_replace_and_relaunch() {
        const NAME: &str = "updater::tests::live_self_replace_and_relaunch";
        let exe = std::env::current_exe().unwrap();
        if exe.file_name().is_some_and(|n| n == "tequila-launcher.exe")
            && exe.parent().unwrap().file_name().is_some_and(|n| n.to_string_lossy().starts_with("tequila-test-"))
        {
            let root = exe.parent().unwrap();
            if root.join(JOURNAL).exists() {
                recover_installation().unwrap();
                assert!(!root.join(JOURNAL).exists());
                assert_eq!(fs::read(root.join("tequila.exe")).unwrap(), b"new core");
                fs::write(root.join("restarted"), b"ok").unwrap();
                return;
            }
            let mut bytes = fs::read(&exe).unwrap();
            // Harmless PE overlay distinguishes the two process images.
            bytes.extend_from_slice(b"TEQUILA test fixture");
            let lock = install_lock(root).unwrap();
            plan_rollback(root, &sha_hex(&bytes), &[PathBuf::from("tequila.exe")]).unwrap();
            write_atomic_file(&root.join("tequila.exe"), b"new core").unwrap();
            fs::write(root.join(JOURNAL).join("complete"), b"").unwrap();
            self_replace_executable(&exe, &bytes).unwrap();
            drop(lock);
            assert!(process::command(&exe).args(["--exact", NAME]).status().unwrap().success());
            return;
        }
        let temp = tempfile::Builder::new().prefix("tequila-test-").tempdir().unwrap();
        let target = temp.path().join("tequila-launcher.exe");
        fs::copy(exe, &target).unwrap();
        fs::write(temp.path().join("tequila.exe"), b"old core").unwrap();
        assert!(process::command(&target).args(["--exact", NAME]).status().unwrap().success());
        assert_eq!(fs::read(temp.path().join("restarted")).unwrap(), b"ok");
        assert!(append_suffix(&target, ".old").is_file());
    }

    #[test]
    fn recovery_is_repeatable_and_keeps_the_active_release_coherent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let core = root.join("tequila.exe");
        let launcher = root.join("tequila-launcher.exe");
        let added = root.join("README.md");
        fs::write(&core, b"original").unwrap();
        fs::write(&launcher, b"old launcher").unwrap();
        let paths = vec![PathBuf::from("tequila.exe"), PathBuf::from("README.md")];
        plan_rollback(root, &sha_hex(b"next"), &paths).unwrap();
        fs::write(&core, b"incomplete").unwrap();
        fs::write(&added, b"partial").unwrap();
        recover(root, Some(&launcher)).unwrap();
        recover(root, Some(&launcher)).unwrap();
        assert_eq!(fs::read(&core).unwrap(), b"original");
        assert!(!added.exists());
        plan_rollback(root, &sha_hex(b"next"), &paths).unwrap();
        fs::write(&core, b"complete").unwrap();
        fs::write(root.join(JOURNAL).join("complete"), b"").unwrap();
        fs::write(&launcher, b"next").unwrap();
        recover(root, Some(&launcher)).unwrap();
        assert_eq!(fs::read(&core).unwrap(), b"complete");
        assert!(!root.join(JOURNAL).exists());
        let _lock = install_lock(root).unwrap();
        assert!(install_lock(root).is_err());
    }

    /// A server for one file, which answers each request as `answer` says, given its number and what it asks for.
    fn serve(answer: impl Fn(usize, Option<usize>, &mut std::net::TcpStream) + Send + 'static) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/file.zip", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (number, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                let from = request.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok());
                answer(number, from, &mut stream);
            }
        });
        address
    }

    fn send(stream: &mut std::net::TcpStream, head: &str, length: usize, body: &[u8]) {
        let head = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
    }

    fn some_file() -> Vec<u8> {
        (0..300_000_u32).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn fetched(url: &str) -> (Result<(u64, String)>, Vec<u8>, u32) {
        let mut file = tempfile::tempfile().unwrap();
        let mut failures = 0;
        let client = http_client(Duration::from_millis(700)).unwrap();
        let result = download(&client, url, &mut file, None, |_| Duration::ZERO, |_, _, again| failures += u32::from(again));
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_to_end(&mut bytes).unwrap();
        (result, bytes, failures)
    }

    #[test]
    fn a_download_goes_on_where_the_connection_broke_off() {
        let url = serve(|number, from, stream| {
            let all = some_file();
            let rest = &all[from.unwrap_or(0)..];
            let range = format!("206 Partial Content\r\nContent-Range: bytes {}-{}/{}", from.unwrap_or(0), all.len() - 1, all.len());
            match number {
                0 => send(stream, "200 OK", all.len(), &all[..100_000]),
                1 => send(stream, "503 Service Unavailable", 0, b""),
                // It stalls, for longer than is waited.
                2 => {
                    send(stream, &range, rest.len(), &rest[..50_000]);
                    std::thread::sleep(Duration::from_millis(1000));
                }
                _ => send(stream, &range, rest.len(), rest),
            }
        });
        let (result, bytes, failures) = fetched(&url);
        assert_eq!(result.unwrap(), (300_000, sha_hex(&some_file())));
        assert!(bytes == some_file());
        assert_eq!(failures, 3);
    }

    #[test]
    fn a_download_starts_anew_where_the_server_has_no_ranges() {
        let url = serve(|number, _, stream| {
            let all = some_file();
            send(stream, "200 OK", all.len(), if number == 0 { &all[..200_000] } else { &all });
        });
        let (result, bytes, _) = fetched(&url);
        assert_eq!(result.unwrap(), (300_000, sha_hex(&some_file())));
        assert!(bytes == some_file());
    }

    #[test]
    fn a_download_that_cannot_succeed_ends() {
        let dead = serve(|_, _, stream| send(stream, "200 OK", 1000, b""));
        let (result, _, failures) = fetched(&dead);
        assert!(format!("{:#}", result.unwrap_err()).contains("Nothing was changed"));
        assert_eq!(failures, DOWNLOAD_TRIES - 1);
        // There is no such release: asked once.
        let missing = serve(|_, _, stream| send(stream, "404 Not Found", 0, b""));
        let (result, _, failures) = fetched(&missing);
        assert!(result.unwrap_err().to_string().contains("404") && failures == 0);
        let elsewhere = serve(|number, _, stream| match number {
            0 => send(stream, "200 OK", 300_000, &some_file()[..100_000]),
            _ => send(stream, "206 Partial Content\r\nContent-Range: bytes 5-299999/300000", 299_995, &some_file()[5..]),
        });
        assert!(fetched(&elsewhere).0.unwrap_err().to_string().contains("another place"));
        let huge = serve(|_, _, stream| send(stream, "200 OK", MAX_RELEASE_ZIP as usize + 1, b"PK"));
        assert!(fetched(&huge).0.unwrap_err().to_string().contains("size limit"));
    }

    #[test]
    fn the_files_of_a_release_are_known_from_its_page() {
        let page = |repo: &str, tag: &str| format!("https://github.com/{repo}/releases/tag/{tag}");
        let files = release_files(&page("recompdev/tequila", "v0.8.2"), false).unwrap();
        assert_eq!(files.tag, "v0.8.2");
        assert_eq!(files.asset_url, "https://github.com/recompdev/tequila/releases/download/v0.8.2/tequila-win64.zip");
        assert_eq!(files.checksums_url, "https://github.com/recompdev/tequila/releases/download/v0.8.2/SHA256SUMS.txt");
        assert!(release_files(&page("Ememas07/tequila", "v1.0.1-rc2"), true).is_some());
        for (page, allow) in [
            (page("Ememas07/tequila", "v1.0.1-rc2"), false),
            (page("recompdev/tequila", "v0.6.0"), true),
            (page("someone/tequila", "v0.8.2"), true),
            (page("recompdev/tequila", "v0.8.2?x=1").replace("github.com", "github.com.evil.example"), true),
            (String::new(), true),
        ] {
            assert_eq!(release_files(&page, allow), None, "{page}");
        }
    }

    /// A release of `version`, as a ZIP and as the files it installs.
    fn package(version: &str) -> (File, Vec<(String, Vec<u8>)>) {
        let mut files: Vec<(String, Vec<u8>)> = ["tequila.exe", "tequila-launcher.exe", "LICENSE"]
            .into_iter()
            .chain(native::SHIPPED)
            .map(|name| (name.to_owned(), format!("{name} {version}").repeat(3000).into_bytes()))
            .collect();
        // Some shaders are in every release, and some in this one alone.
        for n in 0..30 {
            files.push((format!("shader-replace/{n:016x}.pixel.dxil"), format!("{version} {n}").into_bytes()));
            let own = version.bytes().map(usize::from).sum::<usize>() * 100 + n;
            files.push((format!("shader-replace/{own:016x}.compute.dxil"), b"own".to_vec()));
        }
        let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        for (name, bytes) in &files {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        files.sort();
        (zip.finish().unwrap(), files)
    }

    /// What is in the folder of a release, without what is the player's or the updater's own.
    fn installed_files(root: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let name = entry.path().strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
                if entry.path().is_dir() && !name.starts_with('.') && name != "base" {
                    walk(root, &entry.path(), found);
                } else if entry.path().is_file() && !name.starts_with('.') && !name.ends_with(".old") && !name.ends_with(".new") {
                    found.push((name, fs::read(entry.path()).unwrap()));
                }
            }
        }
        let mut found = Vec::new();
        walk(root, root, &mut found);
        found.sort();
        found
    }

    /// Installs a release into a folder, as the launcher at `launcher` would.
    fn install(root: &Path, zip: &File, version: &str) -> Result<PathBuf> {
        fs::create_dir_all(root.join("base")).unwrap();
        install_archive(zip.try_clone().unwrap(), root, &root.join("tequila-launcher.exe"), &root.join("base"), version)
    }

    /// What the launcher in the folder does first when it is started.
    fn start(root: &Path) {
        let launcher = root.join("tequila-launcher.exe");
        recover(root, Some(&launcher)).unwrap();
        version_switch::settle(root, &launcher).unwrap();
        assert!(!root.join(JOURNAL).exists());
    }

    fn fresh(version: &str) -> (tempfile::TempDir, Vec<(String, Vec<u8>)>) {
        let dir = tempfile::tempdir().unwrap();
        let files = package(version).1;
        for (name, bytes) in &files {
            write_atomic_file(&dir.path().join(name), bytes).unwrap();
        }
        (dir, files)
    }

    #[test]
    fn jumps_between_releases_leave_each_as_if_it_were_new() {
        let (dir, files) = fresh("1.0.0");
        let root = dir.path();
        assert!(installed_files(root) == files);
        for version in ["0.7.0", "1.0.0", "0.8.2", "0.8.0", "999.0.0", "0.7.2", "0.7.1"] {
            let (zip, files) = package(version);
            assert_eq!(install(root, &zip, version).unwrap(), root.join("tequila-launcher.exe"));
            start(root);
            assert!(installed_files(root) == files, "{version}");
            assert!(!version_switch::is_watched(root));
        }
        assert!(fs::read_dir(root).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".tequila-") || e.path().is_file()));
    }

    #[test]
    fn a_release_that_cannot_be_installed_changes_nothing() {
        let (dir, files) = fresh("1.0.0");
        let root = dir.path();
        let whole = package("0.8.2").0;
        let unchanged = |what: &str| {
            start(root);
            assert!(installed_files(root) == files, "{what}");
        };

        // Cut off, or without one of the programs.
        let mut cut = tempfile::tempfile().unwrap();
        let mut bytes = Vec::new();
        let mut reader = whole.try_clone().unwrap();
        reader.seek(SeekFrom::Start(0)).unwrap();
        reader.read_to_end(&mut bytes).unwrap();
        cut.write_all(&bytes[..bytes.len() / 2]).unwrap();
        assert!(install(root, &cut, "0.8.2").is_err());
        unchanged("cut off");
        for missing in ["tequila.exe", "tequila-launcher.exe"] {
            let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
            for name in ["tequila.exe", "tequila-launcher.exe"].into_iter().filter(|n| *n != missing) {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"MZ").unwrap();
            }
            let error = install(root, &zip.finish().unwrap(), "0.8.2").unwrap_err();
            assert!(error.to_string().contains(missing));
            unchanged(missing);
        }

        // A file another program has open, found out before the first write.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let held = File::options().read(true).share_mode(1).open(root.join("native/tequila_native.dll")).unwrap();
            let error = install(root, &whole, "0.8.2").unwrap_err();
            assert!(error.to_string().contains("is in use"), "{error:#}");
            assert!(!root.join(JOURNAL).exists());
            drop(held);
            unchanged("in use");
            // The launcher itself, which comes last.
            let held = File::options().read(true).share_mode(1).open(root.join("tequila-launcher.exe")).unwrap();
            assert!(install(root, &whole, "0.8.2").is_err());
            drop(held);
            unchanged("launcher in use");
        }
        // The settings cannot be kept: a file lies where their folder should be.
        fs::remove_dir_all(root.join("base/version-switch")).unwrap();
        fs::write(root.join("base/version-switch"), b"").unwrap();
        fs::write(root.join("base/launcher-config.json"), b"{}").unwrap();
        assert!(install(root, &whole, "0.8.2").is_err());
        unchanged("settings");
        fs::remove_file(root.join("base/version-switch")).unwrap();
        install(root, &whole, "0.8.2").unwrap();
        start(root);
        assert!(installed_files(root) == package("0.8.2").1);
    }

    /// The process that installs is ended at any moment, as when the PC goes off. After the next start the folder has
    /// the one release or the other, whole. With `TEQUILA_RELEASES` (folders named by tag with the ZIP of each), real ones.
    #[test]
    fn an_installation_can_be_cut_short_at_any_moment() {
        const NAME: &str = "updater::tests::an_installation_can_be_cut_short_at_any_moment";
        if let Some(root) = std::env::var_os("TEQUILA_CUT_ROOT") {
            let root = PathBuf::from(root);
            let zip = File::open(root.join(".next.zip")).unwrap();
            install(&root, &zip, &std::env::var("TEQUILA_CUT_VERSION").unwrap()).unwrap();
            return;
        }
        let real = std::env::var_os("TEQUILA_RELEASES").map(PathBuf::from);
        let release = |version: &str| match &real {
            None => package(version),
            Some(folder) => {
                let zip = folder.join(format!("v{version}")).join(ASSET_NAME);
                let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
                let mut files = Vec::new();
                for i in 0..archive.len() {
                    let mut member = archive.by_index(i).unwrap();
                    let mut bytes = Vec::new();
                    member.read_to_end(&mut bytes).unwrap();
                    files.push((member.name().to_owned(), bytes));
                }
                files.sort();
                (File::open(zip).unwrap(), files)
            }
        };
        let releases: Vec<_> = ["0.7.2", "1.1.0"].into_iter().map(|version| (version, release(version))).collect();
        // (Texts of licences only the newer one has may stay.)
        let same = |now: &[(String, Vec<u8>)], files: &[(String, Vec<u8>)]| {
            now.iter().filter(|f| files.contains(f)).count() == files.len()
                && now.iter().all(|f| files.contains(f) || f.0.starts_with("licenses/"))
        };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        install_first(root, &releases[1].1.1);
        let run = |version: &str| {
            let mut child = process::command(std::env::current_exe().unwrap());
            child.args(["--exact", NAME]).env("TEQUILA_CUT_ROOT", root).env("TEQUILA_CUT_VERSION", version);
            child.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            child.spawn().unwrap()
        };
        // How long a whole one takes.
        let (mut at, mut results) = (1, [0; 2]);
        let mut whole = Duration::ZERO;
        let rounds = if real.is_some() { 40 } else { 25 };
        for round in 0..rounds {
            let next = 1 - at;
            let (version, (zip, files)) = &releases[next];
            let mut copy = File::create(root.join(".next.zip")).unwrap();
            let mut zip = zip.try_clone().unwrap();
            zip.seek(SeekFrom::Start(0)).unwrap();
            std::io::copy(&mut zip, &mut copy).unwrap();
            drop(copy);
            let mut child = run(version);
            let since = Instant::now();
            if round < 2 {
                assert!(child.wait().unwrap().success());
                whole = since.elapsed();
            } else {
                std::thread::sleep(whole.mul_f64(f64::from(round - 1) / f64::from(rounds - 2)));
                let _ = child.kill();
                child.wait().unwrap();
            }
            assert!(root.join("tequila-launcher.exe").is_file(), "there is a launcher at every moment");
            start(root);
            let now = installed_files(root);
            if same(&now, files) {
                at = next;
                results[0] += 1;
            } else {
                let old = &releases[at].1.1;
                let odd = || now.iter().filter(|f| !old.contains(f)).map(|f| &f.0).collect::<Vec<_>>();
                assert!(same(&now, old), "mixed after round {round}: {:?}", odd());
                results[1] += 1;
            }
        }
        println!("{} went through, {} were undone; a whole one takes {whole:?}", results[0], results[1]);
        assert!(results[0] >= 2 && results[1] >= 1);
    }

    #[test]
    fn what_would_end_an_installation_is_found_out_before_the_download() {
        let (dir, _) = fresh("1.0.0");
        let root = dir.path();
        ensure_ready(root).unwrap();
        assert!(ensure_room(root, Some(INSTALL_ROOM)).is_ok() && ensure_room(root, None).is_ok());
        let error = ensure_room(root, Some(100 << 20)).unwrap_err().to_string();
        assert!(error.contains("768 MB are needed, 100 MB are free"), "{error}");
        assert!(ensure_ready(&root.join("none")).is_err());
        fs::create_dir(root.join(JOURNAL)).unwrap();
        assert!(ensure_ready(root).unwrap_err().to_string().contains("previous update"));
        assert_eq!(fs::read_dir(root).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".t")).count(), 1);
    }

    #[test]
    fn what_a_sudden_end_left_behind_is_swept_up_later() {
        let dir = tempfile::tempdir().unwrap();
        let there = |name: &str| dir.path().join(name).exists();
        for name in [".tequila-backup-a", ".tequila-done-a", "mods"] {
            fs::create_dir(dir.path().join(name)).unwrap();
            fs::write(dir.path().join(name).join("0"), b"copy").unwrap();
        }
        for name in [".tequila-new-a", ".tequila-install.lock", "tequila.exe"] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        sweep(dir.path(), SystemTime::now());
        assert!(there(".tequila-backup-a") && there(".tequila-new-a"));
        sweep(dir.path(), SystemTime::now() + Duration::from_secs(2 * 60 * 60));
        assert!(!there(".tequila-backup-a") && !there(".tequila-done-a") && !there(".tequila-new-a"));
        assert!(there("mods/0") && there(".tequila-install.lock") && there("tequila.exe"));
    }

    fn install_first(root: &Path, files: &[(String, Vec<u8>)]) {
        for (name, bytes) in files {
            write_atomic_file(&root.join(name), bytes).unwrap();
        }
    }

    #[test]
    #[ignore = "needs the published releases (TEQUILA_RELEASES)"]
    fn every_published_release_replaces_every_other() {
        let folder = PathBuf::from(std::env::var_os("TEQUILA_RELEASES").expect("TEQUILA_RELEASES"));
        let versions = ["0.7.0", "0.7.1", "0.7.2", "0.8.0", "0.8.1", "0.8.2", "1.0.0", "1.1.0"];
        let digests = |files: Vec<(String, Vec<u8>)>| -> std::collections::BTreeMap<String, String> {
            files.into_iter().map(|(name, bytes)| (name, sha_hex(&bytes))).collect()
        };
        let releases = versions.map(|version| {
            let zip = folder.join(format!("v{version}")).join(ASSET_NAME);
            let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
            let mut files = Vec::new();
            for i in 0..archive.len() {
                let mut member = archive.by_index(i).unwrap();
                let mut bytes = Vec::new();
                member.read_to_end(&mut bytes).unwrap();
                files.push((member.name().to_owned(), bytes));
            }
            (zip, digests(files))
        });
        // Each version against those after it, in a folder of its own.
        let pairs = &|a: usize| {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            fs::write(root.join("tequila-launcher.exe"), b"MZ").unwrap();
            let (mut last, mut jumps) = (None, 0);
            let mut go = |to: usize| {
                install(root, &File::open(&releases[to].0).unwrap(), versions[to]).unwrap();
                start(root);
                let mut now = digests(installed_files(root));
                now.retain(|name, sha| releases[to].1.get(name) == Some(sha) || !name.starts_with("licenses/"));
                assert_eq!(now, releases[to].1, "{last:?} -> {}", versions[to]);
                let ids = ["tequila.exe", "tequila-launcher.exe"].map(|name| installed_build_id(&root.join(name)));
                assert!(ids[0].is_some() && ids[0] == ids[1]);
                last = Some(versions[to]);
                jumps += 1;
            };
            for b in a + 1..versions.len() {
                go(a);
                go(b);
            }
            jumps
        };
        let jumps: i32 = std::thread::scope(|scope| {
            let running: Vec<_> = (0..versions.len()).map(|a| scope.spawn(move || pairs(a))).collect();
            running.into_iter().map(|t| t.join().unwrap()).sum()
        });
        println!("{jumps} installations");
    }

    #[test]
    fn parses_sha256sums_lines() {
        let hash = "6d8e088e9e26c112fccf49f4655b974637f537947412da59fe8942ec71a720ae";
        let text = format!("# release sums\n{hash}  tequila-win64.zip\n");
        assert_eq!(parse_checksum(&text, ASSET_NAME).as_deref(), Some(hash));
        let star = format!("{} *dist/tequila-win64.zip\n", hash.to_uppercase());
        assert_eq!(parse_checksum(&star, ASSET_NAME).as_deref(), Some(hash));
        assert_eq!(parse_checksum("badhash  tequila-win64.zip", ASSET_NAME), None);
    }

    #[test]
    fn release_stamps_reject_mixed_or_development_binaries() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("tequila.exe");
        let id = "123456abcdef-20261216000000";
        fs::write(&exe, format!("MZ...TEQUILA-BUILD-ID:{id};")).unwrap();
        assert_eq!(installed_build_id(&exe).as_deref(), Some(id));
        fs::write(
            &exe,
            format!("MZ...TEQUILA-BUILD-ID:{id};TEQUILA-BUILD-ID:000000abcdef-20261216000000;"),
        )
        .unwrap();
        assert_eq!(installed_build_id(&exe), None);
        fs::write(&exe, "MZ...TEQUILA-BUILD-ID:0.2.0-dev;").unwrap();
        assert_eq!(installed_build_id(&exe), None);
    }

    #[test]
    fn orphaned_sidecars_abort_before_the_update_is_published() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("tequila.exe"), b"original").unwrap();
        let zip = root.join("partial.zip");
        let mut archive = zip::ZipWriter::new(File::create(&zip).unwrap());
        archive
            .start_file("tequila.exe", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"replacement").unwrap();
        archive
            .start_file(
                "shader-replace/0123456789abcdef.compute.tuavs",
                SimpleFileOptions::default(),
            )
            .unwrap();
        archive.write_all(b"declaration").unwrap();
        drop(archive.finish().unwrap());
        let error = apply_archive(File::open(zip).unwrap(), root).unwrap_err();
        assert!(error.to_string().contains("Orphaned shader file"));
        assert_eq!(fs::read(root.join("tequila.exe")).unwrap(), b"original");
        assert!(!root.join(JOURNAL).exists());
    }

    #[test]
    fn shader_update_prunes_retired_variants_and_rolls_back_all_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("shader-replace");
        fs::create_dir_all(dir.join("nvidia-od/old")).unwrap();
        let stale = [
            "123456789abcdef0.compute.cbvs",
            "nvidia-od/123456789abcdef0.compute.dxil",
            "nvidia-od/old/123456789abcdef0.compute.views",
            ".shader-pack-version",
        ];
        for name in stale {
            fs::write(dir.join(name), b"old").unwrap();
        }
        fs::write(dir.join("notes.txt"), b"keep").unwrap();
        let zip = root.join("release.zip");
        let mut archive = zip::ZipWriter::new(File::create(&zip).unwrap());
        let stem = "191ecaed66eea3b1.compute";
        for ext in [
            "dxil",
            "cbvs",
            "srvs",
            "tsrvs",
            "tuavs",
            "views",
            "interface",
        ] {
            archive
                .start_file(
                    format!("shader-replace/{stem}.{ext}"),
                    SimpleFileOptions::default(),
                )
                .unwrap();
            archive.write_all(b"new").unwrap();
        }
        archive
            .start_file(
                format!("shader-replace/nvidia-od/{stem}.dxil"),
                SimpleFileOptions::default(),
            )
            .unwrap();
        archive.write_all(b"variant").unwrap();
        drop(archive.finish().unwrap());
        apply_archive(File::open(zip).unwrap(), root).unwrap();
        for name in stale {
            assert!(!dir.join(name).exists());
        }
        assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"keep");
        assert_eq!(
            fs::read(dir.join(format!("nvidia-od/{stem}.dxil"))).unwrap(),
            b"variant"
        );
        recover(root, None).unwrap();
        for name in stale {
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"old");
        }
        assert!(!dir.join(format!("nvidia-od/{stem}.dxil")).exists());
    }

    #[test]
    fn a_release_finds_its_own_files() {
        assert_eq!(own_tag("2.0.0"), "v2.0.0");
        assert_eq!(own_tag("2.0.0-rc2"), "v2.0.0-rc2");
        assert_eq!(own_tag("2.0.0-legacy"), "manual-2.0.0-legacy");
        for name in LEFT_OUT {
            assert!(allowed_release_entry(name).is_some(), "{name}");
        }
    }

    /// An install as a launcher before 2.0 leaves it, and the ZIP of its release.
    fn cut_install(root: &Path, game: &[u8], extra: &[(&str, &[u8])]) -> File {
        for (name, bytes) in [("tequila.exe", &b"game"[..]), ("native/tequila_native.dll", b"native"), ("native/dstorage.dll", b"the player's")] {
            write_atomic_file(&root.join(name), bytes).unwrap();
        }
        let mut file = tempfile::tempfile().unwrap();
        let mut zip = zip::ZipWriter::new(&mut file);
        let shipped = LEFT_OUT.map(|name| (name, &b"new"[..]));
        for (name, bytes) in shipped.into_iter().chain([("tequila.exe", game), ("README.md", b"new"), ("native/other.dll", b"new")]).chain(extra.iter().copied()) {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file
    }

    #[test]
    fn files_the_old_launcher_left_out_are_added() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(!lacks_files(root), "no release here");
        let zip = cut_install(root, b"game", &[]);
        assert!(lacks_files(root));
        assert!(add_left_out(zip, root).unwrap());
        assert_eq!(fs::read(root.join("native/dstorage.dll")).unwrap(), b"the player's", "what is there stays");
        for name in &LEFT_OUT[1..] {
            assert_eq!(fs::read(root.join(name)).unwrap(), b"new", "{name}");
        }
        for name in ["README.md", "native/other.dll"] {
            assert!(!root.join(name).exists(), "{name}");
        }
        assert!(!lacks_files(root));
    }

    #[test]
    fn files_of_another_build_are_not_added() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(!add_left_out(cut_install(root, b"another build", &[]), root).unwrap());
        assert!(!root.join("tools").exists() && !root.join("native/tequila-modhost.dll").exists());
        // Looked at once: not downloaded again at the next start, but again for the next version.
        fs::write(root.join(LOOKED_AT), CURRENT_VERSION).unwrap();
        assert!(!lacks_files(root));
        fs::write(root.join(LOOKED_AT), "1.9.0").unwrap();
        assert!(lacks_files(root));
    }

    #[test]
    fn only_the_pinned_benchmark_is_added() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let zip = cut_install(root, b"game", &[("benchmark/VIrage.ini", b"something else")]);
        assert!(add_left_out(zip, root).is_err());
        assert!(!root.join("benchmark").exists() && !root.join("tools").exists());
        // The player's own benchmark is not looked at.
        write_atomic_file(&root.join("benchmark/VIrage.asi"), b"custom").unwrap();
        let zip = cut_install(root, b"game", &[("benchmark/VIrage.ini", b"something else")]);
        assert!(add_left_out(zip, root).unwrap());
        assert!(!root.join("benchmark/VIrage.ini").exists());
    }

    /// The package of this version, after an update by a launcher before 2.0. TEQUILA_TEST_ZIP names the package.
    #[test]
    #[ignore = "needs a built package"]
    fn a_built_package_is_completed() {
        let zip = std::env::var_os("TEQUILA_TEST_ZIP").expect("TEQUILA_TEST_ZIP");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (mut expected, mut cut) = (Vec::new(), Vec::new());
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        for i in 0..archive.len() {
            let mut member = archive.by_index(i).unwrap();
            let (name, mut bytes) = (member.name().to_owned(), Vec::new());
            member.read_to_end(&mut bytes).unwrap();
            if LEFT_OUT.contains(&name.as_str()) || name.starts_with("benchmark/") {
                cut.push(name.clone());
            } else {
                write_atomic_file(&root.join(&name), &bytes).unwrap();
            }
            expected.push((name, bytes));
        }
        assert!(lacks_files(root));
        assert!(add_left_out(File::open(&zip).unwrap(), root).unwrap());
        assert!(!lacks_files(root));
        for (name, bytes) in &expected {
            assert!(fs::read(root.join(name)).is_ok_and(|there| there == *bytes), "{name}");
        }
        println!("added {cut:?}");
        assert!(LEFT_OUT.iter().all(|name| cut.iter().any(|there| there == name)));
    }

    /// Install a Native-only package over an older install, then roll back. The player's files and
    /// the old shader pack stay intact. TEQUILA_TEST_ZIP names the package.
    #[test]
    #[ignore = "needs a built package"]
    fn a_built_package_updates_an_older_install() {
        let zip = std::env::var_os("TEQUILA_TEST_ZIP").expect("TEQUILA_TEST_ZIP");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let put = |name: &str, bytes: &[u8]| {
            fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            fs::write(root.join(name), bytes).unwrap();
        };
        let mine = ["native/render.pack", "native/render.pack.from", "native/tequila.exe", "native/prepared.txt", "mods/some.dll", "dlss/nvngx_dlss.dll", "ultrawide/uw-options.ini", "bindings.ini"];
        let retired = ["dxil", "cbvs", "srvs", "tsrvs"].map(|ext| format!("shader-replace/7e39ed4b99383eeb.pixel.{ext}"));
        let shipped = crate::native::SHIPPED;
        for name in mine.into_iter().chain(retired.iter().map(String::as_str)).chain(shipped).chain(["tequila.exe"]) {
            put(name, b"old");
        }
        let (launcher, installed) = apply_archive(File::open(&zip).unwrap(), root).unwrap();
        assert!(installed && launcher.is_some_and(|bytes| bytes.starts_with(b"MZ")));
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        let (mut arrived, mut left_out) = (0, Vec::new());
        for i in 0..archive.len() {
            let mut member = archive.by_index(i).unwrap();
            let (name, mut bytes) = (member.name().to_owned(), Vec::new());
            member.read_to_end(&mut bytes).unwrap();
            if fs::read(root.join(&name)).is_ok_and(|there| there == bytes) { arrived += 1 } else { left_out.push(name) }
        }
        assert_eq!(left_out, ["tequila-launcher.exe"], "(that one is replaced on its own)");
        assert_eq!(arrived + 1, archive.len());
        // Check the actual payload instead of counting the hundreds of Classic shader files it replaced.
        assert!(!archive.file_names().any(|name| name.starts_with("shader-replace/")));
        for name in shipped.into_iter().chain(["tequila.exe", "native/tequila-modhost.dll", "tools/tequila-modtool.exe", "ATTRIBUTION.md"]) {
            assert!(archive.by_name(name).is_ok_and(|entry| entry.size() > 0), "missing or empty {name}");
        }
        assert!(retired.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        assert!(mine.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        recover(root, None).unwrap();
        assert!(retired.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        assert!(shipped.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        if archive.by_name("benchmark/VIrage.asi").is_ok() {
            assert!(!root.join("benchmark/VIrage.asi").exists());
            put("benchmark/VIrage.asi", b"custom build");
            put("benchmark/VIrage.ini", b"custom settings");
            put("benchmark/VIrage/results/run_01.txt", b"result");
            apply_archive(File::open(&zip).unwrap(), root).unwrap();
            assert_eq!(fs::read(root.join("benchmark/VIrage.asi")).unwrap(), b"custom build");
            assert_eq!(fs::read(root.join("benchmark/VIrage.ini")).unwrap(), b"custom settings");
            assert_eq!(fs::read(root.join("benchmark/VIrage/results/run_01.txt")).unwrap(), b"result");
            assert!(!root.join("benchmark/routes/city_60s.flight").exists());
            recover(root, None).unwrap();
        }
    }

    #[test]
    fn benchmark_updates_only_accept_the_pinned_runtime() {
        for name in ["benchmark/VIrage.asi", "benchmark/VIrage.ini", "benchmark/LICENSE", "benchmark/routes/city_60s.flight"] {
            assert!(allowed_release_entry(name).is_some(), "{name}");
        }
        for name in ["benchmark/Other.asi", "benchmark/results/run.txt", "benchmark/routes/other.flight", "benchmark/../VIrage.ini"] {
            assert!(allowed_release_entry(name).is_none(), "{name}");
        }
        let dir = tempfile::tempdir().unwrap();
        let file = tempfile::tempfile().unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("benchmark/VIrage.asi", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"unexpected").unwrap();
        let err = apply_archive(zip.finish().unwrap(), dir.path()).unwrap_err();
        assert!(err.to_string().contains("Invalid VIrage file"), "{err}");
        assert!(!dir.path().join("benchmark").exists());
    }

    #[test]
    fn archive_extraction_updates_release_files_and_preserves_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let save_file = data_dir.join("settings.ini");
        fs::write(&save_file, b"heat_haze=off\n").unwrap();

        let native = dir.path().join("native");
        fs::create_dir_all(&native).unwrap();
        for made in ["render.pack", "render.pipelines", "tequila.exe"] {
            fs::write(native.join(made), b"MADE").unwrap();
        }
        fs::write(native.join("tequila_native.dll"), b"OLD").unwrap();

        let zip_path = dir.path().join("release.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("tequila.exe", opts).unwrap();
            zw.write_all(b"NEW-TEQUILA-CORE").unwrap();
            zw.start_file("tequila-launcher.exe", opts).unwrap();
            zw.write_all(b"NEW-LAUNCHER").unwrap();
            zw.start_file("shader-replace/0123456789abcdef.pixel.dxil", opts)
                .unwrap();
            zw.write_all(b"SHADER").unwrap();
            for name in crate::native::SHIPPED {
                zw.start_file(name, opts).unwrap();
                zw.write_all(b"NEW-NATIVE").unwrap();
            }
            // What a native start makes on the player's PC is never a release's to bring.
            for name in ["native/render.pack", "native/tequila.exe", "native/D3D12/other.dll", "native/x/tequila_native.dll"] {
                zw.start_file(name, opts).unwrap();
                zw.write_all(b"OVERWRITE").unwrap();
            }
            // Disallowed entries (traversal and user data) must be ignored.
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"NOPE").unwrap();
            zw.start_file("data/settings.ini", opts).unwrap();
            zw.write_all(b"OVERWRITE").unwrap();
            zw.finish().unwrap();
        }

        let (launcher, installed_tequila) =
            apply_archive(File::open(&zip_path).unwrap(), dir.path()).unwrap();
        assert!(installed_tequila);
        assert_eq!(launcher.as_deref(), Some(b"NEW-LAUNCHER".as_slice()));
        assert_eq!(fs::read(dir.path().join("tequila.exe")).unwrap(), b"NEW-TEQUILA-CORE");
        assert_eq!(
            fs::read(dir.path().join("shader-replace/0123456789abcdef.pixel.dxil")).unwrap(),
            b"SHADER"
        );
        for name in crate::native::SHIPPED {
            assert_eq!(fs::read(dir.path().join(name)).unwrap(), b"NEW-NATIVE", "{name}");
        }
        for made in ["render.pack", "render.pipelines", "tequila.exe"] {
            assert_eq!(fs::read(native.join(made)).unwrap(), b"MADE", "{made}");
        }
        assert!(!native.join("D3D12/other.dll").exists() && !native.join("x").exists());
        // User data untouched!
        assert_eq!(fs::read(&save_file).unwrap(), b"heat_haze=off\n");
        assert!(!dir.path().parent().unwrap().join("escape.txt").exists());
    }

    #[test]
    fn only_the_shipped_mod_tool_and_mod_host_are_allowed() {
        for entry in ["tools/tequila-modtool.exe", "native/tequila-modhost.dll"] {
            assert!(allowed_release_entry(entry).is_some(), "{entry}");
        }
        for entry in ["tools/evil.exe", "tools/x/tequila-modtool.exe", "native/tequila_modhost.dll"] {
            assert!(allowed_release_entry(entry).is_none(), "{entry}");
        }
    }

    #[test]
    fn allowed_github_hosts_rejects_untrusted_urls() {
        assert!(allowed_update_url(
            "https://github.com/recompdev/tequila/releases/download/v0.2.0/tequila-win64.zip"
        ));
        assert!(allowed_update_url(
            "https://github.com/Ememas07/tequila/releases/download/v0.8.1-rc1/tequila-win64.zip"
        ));
        assert!(allowed_update_url(
            "https://objects.githubusercontent.com/abc/tequila-win64.zip"
        ));
        assert!(!allowed_update_url("http://github.com/recompdev/tequila"));
        assert!(allowed_update_url(
            "https://git.gtahub.st/attachments/0b5a598c-ceb8-453a-b96b-795148bcf850"
        ));
        assert!(!allowed_update_url("https://git.gtahub.st.evil.example/x.zip"));
        assert!(!allowed_update_url("https://evil.example.com/tequila-win64.zip"));
    }

    #[test]
    fn release_list_filters_incomplete_untrusted_and_deduplicates() {
        let mut no_zip = release(MAIN, "v0.7.9");
        no_zip["assets"].as_array_mut().unwrap().remove(0);
        let mut no_sums = release(MAIN, "v0.7.8");
        no_sums["assets"].as_array_mut().unwrap().remove(1);
        let mut draft = release(MAIN, "v0.8.2");
        draft["draft"] = true.into();
        let mut evil = release(MAIN, "v0.7.7");
        evil["assets"][0]["browser_download_url"] = "https://evil.example.com/tequila-win64.zip".into();

        let main_raw: Vec<GitHubRelease> = serde_json::from_value(serde_json::json!([
            release(MAIN, "v0.8.0"),
            release(MAIN, "v0.8.1"),
            no_zip,
            no_sums,
            draft,
            evil,
        ]))
        .unwrap();
        let dev_raw: Vec<GitHubRelease> = serde_json::from_value(serde_json::json!([
            release(DEV, "v0.8.1"),
            release(DEV, "v0.8.2-rc1"),
            experimental_build("v0.8.2-rc1.exp"),
        ]))
        .unwrap();

        let mut entries = filter_releases(MAIN, main_raw, "0.8.1", false);
        entries.extend(filter_releases(DEV, dev_raw, "0.8.1", false));
        let merged = merge_release_entries(entries);
        assert_eq!(
            merged.iter().map(|r| (r.version.as_str(), r.source.as_str(), r.is_current)).collect::<Vec<_>>(),
            vec![
                ("0.8.2-rc1", DEV.name, false),
                ("0.8.1", MAIN.name, true),
                ("0.8.0", MAIN.name, false),
            ]
        );
    }

    #[test]
    fn release_list_tells_candidates_and_what_is_newer() {
        // As published: a release candidate that GitHub calls a full release.
        let mut rc = release(DEV, "v1.0.1-rc2");
        rc["prerelease"] = false.into();
        let list = |current: &str| {
            let raw = serde_json::json!([rc.clone(), release(DEV, "v1.0.1-rc1"), release(MAIN, "v1.0.0"), release(MAIN, "v0.8.2")]);
            let raw: Vec<GitHubRelease> = serde_json::from_value(raw).unwrap();
            let (dev, main) = raw.into_iter().partition(|r| r.tag_name.contains('-'));
            let mut entries = filter_releases(MAIN, main, current, false);
            entries.extend(filter_releases(DEV, dev, current, false));
            merge_release_entries(entries).iter().map(|r| (r.candidate, r.is_newer, r.is_current)).collect::<Vec<_>>()
        };
        assert_eq!(list("1.0.0"), [(true, true, false), (true, true, false), (false, false, true), (false, false, false)]);
        assert_eq!(list("1.0.1-rc2"), [(true, false, true), (true, false, false), (false, false, false), (false, false, false)]);
        // A build of our own, which is not in the list.
        assert_eq!(list("0.9.0"), [(true, true, false), (true, true, false), (false, true, false), (false, false, false)]);
    }

    /// What `source` answers with `tags`.
    fn answer(source: Source, tags: &[&str]) -> Vec<GitHubRelease> {
        serde_json::from_value(tags.iter().map(|tag| release(source, tag)).collect::<Vec<_>>().into()).unwrap()
    }

    fn tags_of(list: &ReleaseList) -> String {
        list.releases.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn only_the_menu_lists_dev_builds_without_dev_updates() {
        let listing = |dev_builds: bool, main_up: bool, dev_up: bool| {
            let cache = Mutex::default();
            let sources = sources(dev_builds);
            ask_due(&sources, Look::Online, 1000, &cache, |source| match (source == MAIN, main_up, dev_up) {
                (true, true, _) => Ok(answer(MAIN, &["v1.0.0"])),
                (false, _, true) => Ok(answer(DEV, &["v1.0.1-rc2"])),
                _ => bail!("offline"),
            });
            let list = listed(&sources, &lock(&cache), Vec::new(), "1.0.0", false);
            (tags_of(&list), list.complete)
        };
        let is = |tags: &str, complete: bool| (tags.to_owned(), complete);
        assert_eq!(listing(false, true, true), is("v1.0.0", true));
        assert_eq!(listing(true, true, true), is("v1.0.1-rc2 v1.0.0", true));
        assert_eq!(listing(true, true, false), is("v1.0.0", true));
        assert_eq!(listing(true, false, true), is("v1.0.1-rc2", false));
        assert_eq!(listing(true, false, false), is("", false));
    }

    #[test]
    fn versions_are_listed_without_an_answer_from_github() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("release-notes.json");
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let known = || {
            let file = |name: &str| format!("https://github.com/{REPO}/releases/download/v0.8.0/{name}");
            let files = |tag: &str, source: Source| ReleaseFiles {
                tag: tag.into(),
                asset_url: file(ASSET_NAME),
                checksums_url: file(CHECKSUMS_NAME),
                source: source.name.into(),
            };
            // (The second one's addresses are not its own, and the third one's repository was not asked for.)
            [files("v0.8.0", MAIN), files("v0.8.1", MAIN), files("v0.8.0", DEV)].map(|files| KnownRelease { date: "2026-12-28".into(), files }).into()
        };
        // Each time as if the launcher had been started again.
        let start = |look: Look, now: u64, reply: Option<&[&str]>, current: &str| {
            let cache = Mutex::new(NotesCache::open(file.clone()));
            ask_due(&[MAIN], look, now, &cache, |source| {
                asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                reply.map(|tags| answer(source, tags)).context("limited")
            });
            let cache = lock(&cache);
            let known = if cache.failed(MAIN.repo) { known() } else { Vec::new() };
            let list = listed(&[MAIN], &cache, known, current, false);
            (tags_of(&list), list.complete, asked.swap(0, std::sync::atomic::Ordering::Relaxed), list)
        };
        // Limited from the first start on: the versions this launcher knows.
        let (tags, complete, count, list) = start(Look::Online, 1000, None, "1.0.0");
        assert_eq!((tags.as_str(), complete, count), ("v0.8.0", false, 1));
        assert_eq!((list.releases[0].published_at.as_str(), list.releases[0].is_newer), ("2026-12-28", false));
        // One answer, and it is good for all starts of half an hour and for the time GitHub is away after that.
        assert_eq!(start(Look::Again, 1010, Some(&["v1.0.0", "v0.8.2"]), "1.0.0").2, 1);
        for (now, count, complete) in [(1011, 0, true), (2800, 0, true), (2811, 1, false), (2900, 0, false), (9000, 1, false)] {
            let (tags, came, times, list) = start(Look::Online, now, None, "0.8.2");
            let expected = if complete { "v1.0.0 v0.8.2" } else { "v1.0.0 v0.8.2 v0.8.0" };
            assert_eq!((tags.as_str(), came, times), (expected, complete, count), "{now}");
            // What is newer or installed is of the version that asks, not of the one that kept the list.
            assert!(list.releases[0].is_newer && list.releases[1].is_current);
            let entry = &list.releases[0];
            assert!(validate_release_request(&entry.tag, &entry.asset_url, &entry.checksums_url, false).is_ok());
        }
        // A list that was changed on the disk has no other addresses.
        let text = fs::read_to_string(&file).unwrap().replace(&format!("{REPO}/releases/download/v1.0.0"), "someone/else/releases/download/v1.0.0");
        fs::write(&file, text).unwrap();
        assert_eq!(start(Look::Kept, 9001, None, "0.8.2").0, "v0.8.2 v0.8.0");
        fs::write(&file, "{ damaged").unwrap();
        assert_eq!(start(Look::Online, 9002, None, "0.8.2").0, "v0.8.0");
    }

    #[test]
    fn a_list_without_the_offered_update_is_asked_for_again() {
        let mut cache = NotesCache::new();
        let offered = |tag: &str| PublishedNotes { tag: tag.into(), body: String::new(), url: String::new(), published_at: String::new() };
        let mut check = |failed: bool, look: Look, tag: Option<&str>| {
            cache.keep(MAIN.repo, 1000, Some(answer(MAIN, &["v1.0.0"])));
            if failed {
                cache.keep(MAIN.repo, 1001, None);
            }
            look_past(&[MAIN], look, &cache, tag.map(offered).as_ref()) == Look::Again
        };
        assert!(check(false, Look::Online, Some("1.1.0")));
        assert!(!check(false, Look::Online, Some("1.0.0")) && !check(false, Look::Online, None));
        assert!(!check(false, Look::Kept, Some("1.1.0")));
        // (Without an answer the pause counts.)
        assert!(!check(true, Look::Online, Some("1.1.0")));
    }

    #[test]
    fn the_menu_opens_the_dev_repository_for_the_picked_version_only() {
        let request = |repo: &str, tag: &str, allow: bool, from_menu: bool| {
            let base = format!("https://github.com/{repo}/releases/download/{tag}");
            let (zip, sums) = (format!("{base}/{ASSET_NAME}"), format!("{base}/{CHECKSUMS_NAME}"));
            validate_release_request(tag, &zip, &sums, dev_builds_open(tag, allow, from_menu)).map(|(_, source)| source)
        };
        assert!(request(DEV_REPO, "v1.0.1-rc2", false, false).is_err());
        assert_eq!(request(DEV_REPO, "v1.0.1-rc2", false, true).unwrap(), DEV);
        assert_eq!(request(MAIN.repo, "v1.0.0", false, true).unwrap(), MAIN);
        // The addresses are checked as strictly as before, and test builds stay out.
        assert!(request("attacker/tequila", "v1.0.1-rc2", false, true).is_err());
        for tag in ["v0.8.3-rc1.exp", "v0.8.2-rc4-exp"] {
            assert!(request(DEV_REPO, tag, false, true).is_err(), "{tag}");
        }
    }

    #[test]
    fn allowed_update_url_rejects_userinfo_ports_and_non_https() {
        assert!(!allowed_update_url("https://evil@github.com/recompdev/tequila/releases/download/v0.8.0/tequila-win64.zip"));
        assert!(!allowed_update_url("https://user:pass@github.com/recompdev/tequila/releases/download/v0.8.0/tequila-win64.zip"));
        assert!(!allowed_update_url("https://github.com:8443/recompdev/tequila/releases/download/v0.8.0/tequila-win64.zip"));
        assert!(!allowed_update_url("ftp://github.com/recompdev/tequila/releases/download/v0.8.0/tequila-win64.zip"));
        assert!(!allowed_update_url("not-a-url"));
    }

    #[test]
    fn install_release_validates_tags_and_hosts() {
        let zip = "https://github.com/recompdev/tequila/releases/download/v0.8.0/tequila-win64.zip";
        let sums = "https://github.com/recompdev/tequila/releases/download/v0.8.0/SHA256SUMS.txt";
        let (ver, src) = validate_release_request("v0.8.0", zip, sums, false).unwrap();
        assert_eq!((ver.as_str(), src), ("0.8.0", MAIN));

        // Dev repository is accepted only when dev updates are allowed.
        let dev_zip = "https://github.com/Ememas07/tequila/releases/download/v0.9.0-rc1/tequila-win64.zip";
        let dev_sums = "https://github.com/Ememas07/tequila/releases/download/v0.9.0-rc1/SHA256SUMS.txt";
        assert!(validate_release_request("v0.9.0-rc1", dev_zip, dev_sums, false).is_err());
        let (dev_ver, dev_src) = validate_release_request("v0.9.0-rc1", dev_zip, dev_sums, true).unwrap();
        assert_eq!((dev_ver.as_str(), dev_src), ("0.9.0-rc1", DEV));

        // Untrusted GitHub repositories, mismatched tags/repos, wrong filenames, query strings, and bad tags must be rejected.
        let evil_zip = "https://github.com/attacker/evil/releases/download/v0.8.0/tequila-win64.zip";
        let evil_sums = "https://github.com/attacker/evil/releases/download/v0.8.0/SHA256SUMS.txt";
        assert!(validate_release_request("v0.8.0", evil_zip, evil_sums, true).is_err());
        assert!(validate_release_request("v0.8.0", zip, dev_sums, true).is_err());
        assert!(validate_release_request("v0.8.1", zip, sums, true).is_err());
        assert!(validate_release_request("v0.8.0", &format!("{zip}?token=1"), sums, true).is_err());
        assert!(validate_release_request("v0.8.0", zip, "https://github.com/recompdev/tequila/releases/download/v0.8.0/other.txt", true).is_err());
        assert!(validate_release_request("", zip, sums, true).is_err());
        assert!(validate_release_request("v0.8.0/../../bad", zip, sums, true).is_err());
        assert!(validate_release_request("not-semver", zip, sums, true).is_err());
        assert!(validate_release_request("v0.8.0", "https://evil.example/tequila-win64.zip", sums, true).is_err());
        assert!(validate_release_request("v0.8.0", zip, "http://github.com/recompdev/tequila/releases/download/v0.8.0/SHA256SUMS.txt", true).is_err());
    }

    #[test]
    fn apply_archive_rejects_symlinks_duplicate_launcher_and_unsafe_paths() {
        for bad in [
            "../tequila.exe",
            "..\\tequila.exe",
            "/tequila.exe",
            "C:tequila.exe",
            "C:\\tequila.exe",
            "tequila.exe\0.txt",
            "shader-replace/../tequila.exe",
        ] {
            assert!(allowed_release_entry(bad).is_none(), "{bad} must be rejected");
        }

        // Symlink inside archive must fail extraction cleanly before any write or journal is created.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("tequila.exe"), b"ORIGINAL").unwrap();
        let symlink_zip = root.join("symlink.zip");
        {
            let f = File::create(&symlink_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("tequila.exe", SimpleFileOptions::default()).unwrap();
            zw.write_all(b"NEW").unwrap();
            zw.add_symlink("README.md", "../escape.txt", SimpleFileOptions::default()).unwrap();
            zw.finish().unwrap();
        }
        let err = apply_archive(File::open(&symlink_zip).unwrap(), root).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err:#}");
        assert_eq!(fs::read(root.join("tequila.exe")).unwrap(), b"ORIGINAL");
        assert!(!root.join(JOURNAL).exists());

        // Duplicate tequila-launcher.exe entry (including ./ prefix) must be rejected.
        let dup_zip = root.join("dup.zip");
        {
            let f = File::create(&dup_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("tequila-launcher.exe", opts).unwrap();
            zw.write_all(b"ONE").unwrap();
            zw.start_file("./tequila-launcher.exe", opts).unwrap();
            zw.write_all(b"TWO").unwrap();
            zw.finish().unwrap();
        }
        let dup_err = apply_archive(File::open(&dup_zip).unwrap(), root).unwrap_err();
        assert!(dup_err.to_string().contains("Duplicate archive member"), "{dup_err:#}");
        assert!(!root.join(JOURNAL).exists());
    }

    #[test]
    fn parse_checksum_cannot_be_bypassed_by_missing_or_malformed_hashes() {
        assert_eq!(parse_checksum("", ASSET_NAME), None);
        assert_eq!(parse_checksum("# comment only\n", ASSET_NAME), None);
        assert_eq!(
            parse_checksum("6d8e088e9e26c112fccf49f4655b974637f537947412da59fe8942ec71a720ae  other.zip\n", ASSET_NAME),
            None
        );
        assert_eq!(
            parse_checksum("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz  tequila-win64.zip\n", ASSET_NAME),
            None
        );
        assert_eq!(
            parse_checksum("6d8e088e9e26c112fccf49f4655b974637f537947412da59fe8942ec71a720a  tequila-win64.zip\n", ASSET_NAME),
            None
        );
    }

    #[test]
    fn ensure_no_symlink_components_rejects_parent_traversal_and_accepts_normal_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(ensure_no_symlink_components(root, Path::new("tequila.exe")).is_ok());
        assert!(ensure_no_symlink_components(root, Path::new("shader-replace/a.dxil")).is_ok());
        assert!(ensure_no_symlink_components(root, Path::new("../escape.txt")).is_err());
        assert!(ensure_no_symlink_components(root, Path::new("docs/../../escape.txt")).is_err());
    }

    /// Network: `cargo test -- --ignored github_release_is_usable`.
    #[test]
    #[ignore]
    fn github_release_is_usable() {
        let client = http_client(Duration::from_secs(20)).unwrap();
        for source in [MAIN, DEV] {
            let limited = http::Response::builder().status(403).body("").unwrap();
            let fallback = check_response(source, limited.into(), || {
                client.head(source.latest_page()).send()
            })
            .expect("GitHub release redirect");
            for url in [&fallback.asset_url, &fallback.checksums_url] {
                let response = client.head(url.as_deref().unwrap()).send().unwrap();
                assert!(response.status().is_success(), "{}", response.status());
            }
            for info in [
                fallback,
                check_source(source).expect("GitHub release check"),
            ] {
                assert_eq!(info.source, source.name);
                assert!(info.asset_url.as_deref().is_some_and(allowed_update_url));
                assert!(
                    info.checksums_url
                        .as_deref()
                        .is_some_and(allowed_update_url)
                );
                println!(
                    "{} latest v{} {:?}",
                    source.repo, info.latest_version, info.asset_url
                );
            }
        }
    }
}
