use std::{
    cmp::Ordering,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::{
    StatusCode, Url,
    blocking::{Client, Response},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tempfile::NamedTempFile;
use zip::ZipArchive;

use crate::{config::Config, process};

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
pub const LINUX_LAUNCHER_ASSET: &str = "tequila-launcher-linux-x86_64";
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linux_launcher_url: Option<String>,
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

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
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

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: String,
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

fn parse_semver(raw: &str) -> Option<SemVer> {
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
            linux_launcher_url: None,
            source: "Local".to_owned(),
        });
    }
    check_sources(allow_dev_updates && PINNED_REPO.is_none(), check_source)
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
        linux_launcher_url: None,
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
            let parsed = parse_semver(&r.tag_name)?;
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

fn fetch_releases_for(source: Source) -> Result<Vec<ReleaseEntry>> {
    let client = http_client(Duration::from_secs(20))?;
    let response = client
        .get(source.releases_api())
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .with_context(|| format!("Fetching TEQUILA releases from {}", source.name))?;
    let status = response.status();
    if !status.is_success() {
        if matches!(status, StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS)
            || response
                .headers()
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0")
        {
            bail!(
                "{} API rate limit reached (HTTP {status}) — try again in a few minutes",
                source.name
            );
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
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&body_bytes)
        .with_context(|| format!("Parsing {} release list", source.name))?;
    Ok(filter_releases(
        source,
        releases,
        CURRENT_VERSION,
        experimental_updates_allowed(),
    ))
}

/// Whether a release `tag` may come from [`DEV_REPO`]: with "Allow dev updates" on, or because the player picked that
/// one version in the version menu. The menu never opens the experimental test builds.
fn dev_builds_open(tag: &str, allow_dev_updates: bool, from_menu: bool) -> bool {
    allow_dev_updates || (from_menu && (!experimental_tag(tag) || experimental_updates_allowed()))
}

/// Lists recent verifiable releases from `recompdev/tequila` (and `Ememas07/tequila` when dev updates are allowed, or
/// for the version menu) that include both `tequila-win64.zip` and `SHA256SUMS.txt`.
pub fn list_releases(allow_dev_updates: bool, for_menu: bool) -> Result<Vec<ReleaseEntry>> {
    if REPO.is_empty() {
        return Ok(Vec::new());
    }
    list_sources((allow_dev_updates || for_menu) && PINNED_REPO.is_none(), fetch_releases_for)
}

fn list_sources(
    dev_builds: bool,
    mut fetch: impl FnMut(Source) -> Result<Vec<ReleaseEntry>>,
) -> Result<Vec<ReleaseEntry>> {
    let main_res = fetch(MAIN);
    let mut combined = Vec::new();
    let main_err = match main_res {
        Ok(list) => {
            combined.extend(list);
            None
        }
        Err(err) => Some(err),
    };
    if dev_builds {
        match fetch(DEV) {
            Ok(list) => combined.extend(list),
            Err(err) => {
                eprintln!("updater: {} releases could not be listed: {err:#}", DEV.repo);
            }
        }
    }
    if combined.is_empty()
        && let Some(err) = main_err
    {
        return Err(err);
    }
    Ok(merge_release_entries(combined))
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
    ensure!(parse_semver(tag).is_some(), "Unsupported release tag format");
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

fn release_info(source: Source, release: GitHubRelease, current: &str) -> UpdateInfo {
    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let asset = release.asset(ASSET_NAME);
    let checksums = release.asset(CHECKSUMS_NAME);
    let linux_launcher = release.asset(LINUX_LAUNCHER_ASSET);
    let update_available = is_newer(current, &latest_version) && asset.is_some();

    UpdateInfo {
        current_version: current.to_owned(),
        latest_version,
        update_available,
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        asset_size: asset.map(|a| a.size),
        checksums_url: checksums.map(|a| a.browser_download_url.clone()),
        linux_launcher_url: linux_launcher.map(|a| a.browser_download_url.clone()),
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

fn download_verified_zip(
    app: &AppHandle,
    client: &Client,
    info: &UpdateInfo,
    dir: &Path,
) -> Result<(NamedTempFile, String)> {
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

    emit_progress(
        app,
        "checking",
        format!("Fetching checksums for v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let sums_resp = client
        .get(checksums_url)
        .send()
        .context("Downloading SHA256SUMS.txt")?;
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

    emit_progress(
        app,
        "downloading",
        format!("Downloading TEQUILA v{}…", info.latest_version),
        0,
        info.asset_size,
    );
    let mut response = client
        .get(asset_url)
        .send()
        .context("Downloading tequila-win64.zip")?;
    ensure!(
        response.status().is_success(),
        "Update download returned HTTP {}",
        response.status()
    );
    let total = response.content_length().or(info.asset_size);
    if let Some(len) = total {
        ensure!(len <= MAX_RELEASE_ZIP, "Update archive exceeds size limit");
    }

    let mut temp = NamedTempFile::new_in(dir)
        .or_else(|_| NamedTempFile::new())
        .context("Creating temporary download file")?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();
    loop {
        let n = response
            .read(&mut buffer)
            .context("Reading update archive")?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        ensure!(
            downloaded <= MAX_RELEASE_ZIP,
            "Update archive exceeded size limit"
        );
        hasher.update(&buffer[..n]);
        temp.write_all(&buffer[..n])
            .context("Writing update archive")?;
        if last_emit.elapsed() >= Duration::from_millis(100) {
            emit_progress(
                app,
                "downloading",
                format!("Downloading TEQUILA v{}…", info.latest_version),
                downloaded,
                total,
            );
            last_emit = Instant::now();
        }
    }
    temp.flush().context("Flushing update archive")?;
    temp.as_file_mut().seek(SeekFrom::Start(0))?;

    emit_progress(
        app,
        "verifying",
        "Verifying SHA-256 checksum…",
        downloaded,
        total,
    );
    let actual_hash = format!("{:x}", hasher.finalize());
    ensure!(
        actual_hash.eq_ignore_ascii_case(&expected_hash),
        "SHA-256 mismatch for {ASSET_NAME}: expected {expected_hash}, got {actual_hash}"
    );

    Ok((temp, sums_text))
}

#[cfg(not(windows))]
fn download_verified_linux_launcher(
    app: &AppHandle,
    client: &Client,
    info: &UpdateInfo,
    sums_text: &str,
) -> Result<Option<Vec<u8>>> {
    let Some(url) = info.linux_launcher_url.as_deref() else {
        return Ok(None);
    };
    let Some(expected_hash) = parse_checksum(sums_text, LINUX_LAUNCHER_ASSET) else {
        return Ok(None);
    };
    ensure!(
        allowed_update_url(url),
        "Refusing Linux launcher download from an unknown host"
    );
    emit_progress(
        app,
        "downloading",
        format!("Downloading Linux launcher v{}…", info.latest_version),
        0,
        None,
    );
    let mut response = client
        .get(url)
        .send()
        .context("Downloading Linux launcher binary")?;
    ensure!(
        response.status().is_success(),
        "Linux launcher download returned HTTP {}",
        response.status()
    );
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(MAX_RELEASE_MEMBER + 1)
        .read_to_end(&mut bytes)
        .context("Reading Linux launcher binary")?;
    ensure!(
        bytes.len() as u64 <= MAX_RELEASE_MEMBER,
        "Linux launcher binary exceeds size limit"
    );
    ensure!(
        bytes.starts_with(b"\x7fELF"),
        "Downloaded Linux launcher is not a valid ELF binary"
    );
    let actual_hash = sha_hex(&bytes);
    ensure!(
        actual_hash.eq_ignore_ascii_case(&expected_hash),
        "SHA-256 mismatch for {LINUX_LAUNCHER_ASSET}: expected {expected_hash}, got {actual_hash}"
    );
    Ok(Some(bytes))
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
        ("native", Some(_)) => crate::native::SHIPPED.contains(&trimmed).then_some(clean),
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

fn write_atomic_file(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .context("Missing destination parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("Creating folder {}", parent.display()))?;
    let mut temp = NamedTempFile::new_in(parent)
        .with_context(|| format!("Creating temp file in {}", parent.display()))?;
    temp.write_all(bytes)
        .with_context(|| format!("Writing {}", dest.display()))?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    match temp.persist(dest) {
        Ok(_) => Ok(()),
        Err(err) => {
            // On Windows `persist` fails if destination is read-only or locked; try explicit replace.
            let file = err.file;
            if dest.exists() {
                fs::remove_file(dest).with_context(|| {
                    format!(
                        "Could not replace {} — close TEQUILA / the game before updating",
                        dest.display()
                    )
                })?;
            }
            file.persist(dest)
                .map(|_| ())
                .map_err(|e| anyhow!("Replacing {}: {}", dest.display(), e.error))
        }
    }
}

// Keep the previous package until the new launcher actually starts.
// Publish the rollback directory with one rename, before the first live write.
const JOURNAL: &str = ".tequila-rollback";
#[derive(Serialize, Deserialize)]
struct Journal {
    launcher_sha: String,
    // Backups use indices, never paths from the ZIP.
    files: Vec<(PathBuf, Option<String>)>,
}

fn install_lock(root: &Path) -> Result<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false)
        .open(root.join(".tequila-install.lock"))?;
    file.try_lock().context("Another TEQUILA installation is running")?;
    Ok(file)
}

fn sha_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn plan_rollback(root: &Path, launcher_sha: &str, paths: &[PathBuf]) -> Result<()> {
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
    fs::rename(temp.path(), root.join(JOURNAL))?;
    Ok(())
}

fn recover(root: &Path, launched: Option<&Path>) -> Result<()> {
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
                    && path != Path::new("tequila-launcher.exe")
                    && path != Path::new("tequila-launcher"),
                "Unexpected rollback destination"
            );
            let dest = root.join(path);
            if let Some(expected) = old {
                let bytes = fs::read(dir.join(i.to_string()))?;
                ensure!(&format!("{:x}", Sha256::digest(&bytes)) == expected, "Damaged update backup");
                if fs::read(&dest).ok().as_ref() != Some(&bytes) {
                    write_atomic_file(&dest, &bytes)?;
                }
            } else if dest.try_exists()? {
                fs::remove_file(dest)?;
            }
        }
    }
    // A second interruption during cleanup can only leave an inert temp dir.
    let retired = tempfile::Builder::new().prefix(".tequila-done-").tempdir_in(root)?;
    fs::rename(dir, retired.path().join("completed"))?;
    Ok(())
}

pub fn recover_installation() -> Result<()> {
    let exe = std::env::current_exe()?;
    let root = exe.parent().context("Missing install directory")?;
    if root.join(JOURNAL).try_exists()? {
        let _lock = install_lock(root)?;
        recover(root, Some(&exe)).context("Restoring an interrupted TEQUILA update")?;
    }
    Ok(())
}
fn self_replace_executable(current_exe: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = current_exe
        .parent()
        .context("Current launcher path has no parent directory")?;
    let staged = append_suffix(current_exe, ".new");
    let backup = append_suffix(current_exe, ".old");

    {
        let mut f = File::create(&staged)
            .with_context(|| format!("Staging {}", staged.display()))?;
        f.write_all(new_bytes)
            .with_context(|| format!("Writing {}", staged.display()))?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("Marking {} executable", staged.display()))?;
    }

    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }

    // Windows allows renaming a running executable on the same volume.
    fs::rename(current_exe, &backup).with_context(|| {
        format!(
            "Backing up running launcher in {} before replacement",
            parent.display()
        )
    })?;

    if let Err(err) = fs::rename(&staged, current_exe) {
        let _ = fs::rename(&backup, current_exe);
        let _ = fs::remove_file(&staged);
        return Err(err).with_context(|| format!("Installing updated {}", current_exe.display()));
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

/// Extract validated payload entries from `archive_file` into `install_dir`.
/// Returns any new launcher bytes separately so the caller can perform
/// self-replacement only after every non-launcher file (including `tequila.exe`) succeeds.
#[cfg_attr(not(windows), allow(dead_code))]
fn apply_archive(archive_file: File, install_dir: &Path) -> Result<(Option<Vec<u8>>, bool)> {
    apply_archive_inner(archive_file, install_dir, None, true)
}

fn apply_archive_inner(
    archive_file: File,
    install_dir: &Path,
    override_launcher: Option<Vec<u8>>,
    extract_windows_launcher: bool,
) -> Result<(Option<Vec<u8>>, bool)> {
    ensure!(!install_dir.join(JOURNAL).try_exists()?, "Restart TEQUILA to recover the previous update");
    let mut archive = ZipArchive::new(archive_file).context("Opening downloaded ZIP archive")?;
    let mut entries: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen_members = std::collections::HashSet::new();
    let mut total_extracted: u64 = 0;
    let mut launcher_bytes: Option<Vec<u8>> = override_launcher;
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
        if rel == Path::new("tequila-launcher.exe") {
            if extract_windows_launcher && launcher_bytes.is_none() {
                launcher_bytes = Some(bytes);
            }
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

    // The journal names the launcher that must start for the update to count: the new
    // one, or the running one when the archive carries none.
    let launcher_sha = match &launcher_bytes {
        Some(bytes) => sha_hex(bytes),
        None => sha_hex(&fs::read(std::env::current_exe()?)?),
    };
    plan_rollback(install_dir, &launcher_sha, &destinations)?;
    for (rel, bytes) in entries {
        ensure_no_symlink_components(install_dir, &rel)?;
        write_atomic_file(&install_dir.join(rel), &bytes)?;
    }
    for rel in &destinations[retained..] {
        fs::remove_file(install_dir.join(rel))?;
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
        linux_launcher_url: Some(format!(
            "https://github.com/{}/releases/download/{tag}/{LINUX_LAUNCHER_ASSET}",
            source.repo
        )),
        source: source.name.to_owned(),
    };
    install_verified_info(app, base, core_exe, info)
}

fn install_verified_info(
    app: &AppHandle,
    base: &Path,
    core_exe: &Path,
    info: UpdateInfo,
) -> Result<UpdateInfo> {
    let current_exe = std::env::current_exe().context("Locating current launcher executable")?;
    let install_dir = if !core_exe.as_os_str().is_empty() {
        core_exe
            .parent()
            .map(Path::to_owned)
            .or_else(|| current_exe.parent().map(Path::to_owned))
            .context("Could not determine TEQUILA install directory")?
    } else {
        current_exe
            .parent()
            .map(Path::to_owned)
            .context("Could not determine TEQUILA install directory")?
    };

    let client = http_client(Duration::from_secs(300))?;
    let (temp, _sums_text) = download_verified_zip(app, &client, &info, &install_dir)?;
    #[cfg(not(windows))]
    let linux_launcher = download_verified_linux_launcher(app, &client, &info, &_sums_text)?;
    #[cfg(windows)]
    let linux_launcher: Option<Vec<u8>> = None;

    emit_progress(
        app,
        "installing",
        format!("Installing TEQUILA v{}…", info.latest_version),
        0,
        None,
    );
    let archive_file = temp.reopen().context("Reopening downloaded update archive")?;
    let lock = install_lock(&install_dir)?;
    ensure!(!install_dir.join(JOURNAL).try_exists()?, "Restart to finish the previous update");
    let applied = apply_archive_inner(archive_file, &install_dir, linux_launcher, cfg!(windows))
        .and_then(|(launcher_bytes, installed)| {
            if let Some(new_launcher) = &launcher_bytes {
                self_replace_executable(&current_exe, new_launcher)?;
            }
            Ok((launcher_bytes, installed))
        });
    let (launcher_bytes, installed_tequila_exe) = match applied {
        Ok(done) => done,
        Err(error) => {
            if let Err(rec_err) = recover(&install_dir, None) {
                return Err(anyhow!(
                    "Update failed ({error:#}); automatic rollback also failed ({rec_err:#}) — restart TEQUILA to recover"
                ));
            }
            return Err(error);
        }
    };
    drop(temp);
    drop(lock);

    if installed_tequila_exe {
        if let Ok(mut cfg) = Config::load(base) {
            if crate::config::migrate_core_exe(&mut cfg.paths, Some(&install_dir)) {
                let _ = cfg.save(base);
            }
        }
    }

    let mut relaunch_target = current_exe.clone();
    if let Some(new_launcher) = launcher_bytes {
        #[cfg(windows)]
        let canonical_name = "tequila-launcher.exe";
        #[cfg(not(windows))]
        let canonical_name = "tequila-launcher";
        let canonical_launcher = install_dir.join(canonical_name);
        if canonical_launcher != current_exe
            && write_atomic_file(&canonical_launcher, &new_launcher).is_ok()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&canonical_launcher, fs::Permissions::from_mode(0o755));
            }
            relaunch_target = canonical_launcher;
        }
    }

    emit_progress(
        app,
        "restarting",
        format!("Installed TEQUILA v{} — restarting…", info.latest_version),
        0,
        None,
    );

    process::command(&relaunch_target)
        .spawn()
        .with_context(|| format!("Relaunching {}", relaunch_target.display()))?;
    app.exit(0);
    Ok(info)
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

    /// A package as scripts/build-release.ps1 made it, over an older install: everything in it arrives, what it no longer
    /// has goes, and what is the player's stays. TEQUILA_TEST_ZIP names the package.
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
        assert!(arrived > 400, "{arrived}");
        assert!(retired.iter().all(|name| !root.join(name).exists()));
        assert!(mine.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        recover(root, None).unwrap();
        assert!(retired.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
        assert!(shipped.iter().all(|name| fs::read(root.join(name)).unwrap() == b"old"));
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
    fn linux_archive_extraction_skips_windows_launcher_and_accepts_linux_override() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("release.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("tequila.exe", opts).unwrap();
            zw.write_all(b"CORE-V2").unwrap();
            zw.start_file("tequila-launcher.exe", opts).unwrap();
            zw.write_all(b"WIN-LAUNCHER").unwrap();
            zw.finish().unwrap();
        }

        // Without a Linux launcher asset, the Windows launcher PE is skipped while tequila.exe updates.
        let (launcher, installed) =
            apply_archive_inner(File::open(&zip_path).unwrap(), dir.path(), None, false).unwrap();
        assert!(installed);
        assert!(launcher.is_none());
        assert_eq!(fs::read(dir.path().join("tequila.exe")).unwrap(), b"CORE-V2");

        // Clear journal, then verify a verified Linux ELF override is returned instead of the Windows PE.
        fs::remove_dir_all(dir.path().join(JOURNAL)).unwrap();
        let fake_elf = b"\x7fELF-linux-launcher".to_vec();
        let (launcher, installed) =
            apply_archive_inner(File::open(&zip_path).unwrap(), dir.path(), Some(fake_elf.clone()), false)
                .unwrap();
        assert!(installed);
        assert_eq!(launcher.as_deref(), Some(fake_elf.as_slice()));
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

    #[test]
    fn only_the_menu_lists_dev_builds_without_dev_updates() {
        let entries = |source, tags: &[&str]| {
            let raw = tags.iter().map(|tag| release(source, tag)).collect::<Vec<_>>();
            filter_releases(source, serde_json::from_value(raw.into()).unwrap(), "1.0.0", false)
        };
        let listed = |dev_builds: bool, main_up: bool, dev_up: bool| {
            let mut asked = Vec::new();
            let list = list_sources(dev_builds, |source| {
                asked.push(source.repo);
                match (source == MAIN, main_up, dev_up) {
                    (true, true, _) => Ok(entries(MAIN, &["v1.0.0"])),
                    (false, _, true) => Ok(entries(DEV, &["v1.0.1-rc2"])),
                    _ => bail!("offline"),
                }
            });
            (list.map(|list| list.into_iter().map(|r| r.tag).collect::<Vec<_>>()).ok(), asked)
        };
        let tags = |tags: &[&str]| Some(tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>());
        assert_eq!(listed(false, true, true), (tags(&["v1.0.0"]), vec![MAIN.repo]));
        assert_eq!(listed(true, true, true), (tags(&["v1.0.1-rc2", "v1.0.0"]), vec![MAIN.repo, DEV.repo]));
        // One of the two is enough; without both it is an error and not an empty list.
        assert_eq!(listed(true, true, false).0, tags(&["v1.0.0"]));
        assert_eq!(listed(true, false, true).0, tags(&["v1.0.1-rc2"]));
        assert_eq!(listed(true, false, false).0, None);
        assert_eq!(listed(false, false, true), (None, vec![MAIN.repo]));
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
