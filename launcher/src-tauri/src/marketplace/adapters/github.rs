//! A GitHub repository as a source: it is one mod, and its releases are the
//! versions. Read through GitHub's documented interface.

use reqwest::Url;
use serde::Deserialize;

use super::Listing;
use crate::marketplace::{
    cache::now,
    fetch::{FetchError, Http},
    text::{describe, file_at, is_mod_file, parse_day, plain, shorten, split_version},
    types::{Change, ModKey, StoredMod},
};

const RELEASES: &str = "releases?per_page=30";
/// What a repository says of itself changes seldom: it is asked once a day, its releases each time.
const ABOUT_AGE: u64 = 24 * 3600;

#[derive(Deserialize)]
struct Repository {
    name: String,
    html_url: String,
    description: Option<String>,
    owner: Owner,
    #[serde(default)]
    topics: Vec<String>,
    license: Option<License>,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct License {
    spdx_id: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    /// Its address in the interface, which gives the file itself.
    url: String,
    name: String,
    size: u64,
    /// `sha256:<hex>`; older ones have none.
    digest: Option<String>,
    #[serde(default)]
    download_count: u64,
}

/// The interface's address for a repository, from any page of it.
pub fn endpoint(http: &Http, url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let api = Url::parse(http.github_api()).ok()?;
    let mut parts = url.path_segments()?.filter(|part| !part.is_empty());
    if url.origin() == api.origin() {
        // (…/repos/owner/name/releases)
        parts.find(|part| *part == "repos")?;
    } else if !matches!(url.host_str()?, "github.com" | "www.github.com") {
        return None;
    }
    let (owner, name) = (parts.next()?, parts.next()?);
    let name = name.strip_suffix(".git").unwrap_or(name);
    let good = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (good(owner) && good(name)).then(|| format!("{}/repos/{owner}/{name}", http.github_api()))
}

fn understood(error: serde_json::Error) -> FetchError {
    FetchError::Format(format!("GitHub's answer was not understood: {error}"))
}

/// The mod without its releases: read now, or still as `known` has it.
fn about(
    http: &Http,
    source: &str,
    endpoint: &str,
    known: Option<&StoredMod>,
) -> Result<StoredMod, FetchError> {
    // (The key is the repository's, whatever it is called later.)
    let key = ModKey::new(source, "repository");
    let recent = known.filter(|own| {
        own.page_read_at
            .is_some_and(|at| at <= now() && now() - at < ABOUT_AGE)
    });
    if let Some(before) = recent {
        let mut own = StoredMod::new(key, before.item.title.clone());
        own.item.author.clone_from(&before.item.author);
        own.item.summary.clone_from(&before.item.summary);
        own.item.tags.clone_from(&before.item.tags);
        own.item.page_url.clone_from(&before.item.page_url);
        own.item.license.clone_from(&before.item.license);
        own.description_html.clone_from(&before.description_html);
        own.page_read_at = before.page_read_at;
        return Ok(own);
    }
    let about = http.page(endpoint)?;
    let about: Repository = serde_json::from_str(&about.body).map_err(understood)?;
    let mut own = StoredMod::new(key, about.name);
    let text = about.description.unwrap_or_default();
    own.item.author = about.owner.login;
    own.item.summary = shorten(&plain(&text), 240);
    own.item.tags = about.topics;
    own.item.page_url = Some(about.html_url);
    own.item.license = about
        .license
        .and_then(|license| license.spdx_id)
        .filter(|id| id != "NOASSERTION");
    own.description_html = describe(&text);
    own.page_read_at = Some(now());
    Ok(own)
}

pub fn read(
    http: &Http,
    source: &str,
    endpoint: &str,
    known: Option<&StoredMod>,
) -> Result<Listing, FetchError> {
    let mut own = about(http, source, endpoint, known)?;
    let releases = http.page(&format!("{endpoint}/{RELEASES}"))?;
    let releases: Vec<Release> = serde_json::from_str(&releases.body).map_err(understood)?;

    let mut downloads = 0;
    let has_final = releases
        .iter()
        .any(|release| !release.prerelease && !release.assets.is_empty());
    for release in releases.into_iter().filter(|release| !release.draft) {
        let version = split_version(&release.tag_name)
            .0
            .unwrap_or_else(|| release.tag_name.clone());
        let date = release.published_at.as_deref().and_then(parse_day);
        downloads += release
            .assets
            .iter()
            .map(|asset| asset.download_count)
            .sum::<u64>();
        // (A trial version is not an update for those who have a finished one.)
        if !(release.prerelease && has_final) {
            for asset in release.assets {
                if !is_mod_file(&asset.name) {
                    continue;
                }
                let mut file = file_at(&asset.url, asset.name);
                file.version = Some(version.clone());
                file.date.clone_from(&date);
                file.size_bytes = Some(asset.size);
                file.sha256 = asset
                    .digest
                    .as_deref()
                    .and_then(|digest| digest.strip_prefix("sha256:"))
                    .map(str::to_ascii_lowercase);
                own.files.push(file);
            }
        }
        let notes_html = describe(&release.body.unwrap_or_default());
        if !notes_html.is_empty() {
            own.history.push(Change {
                version,
                date,
                notes_html,
            });
        }
    }
    if own.files.is_empty() {
        return Err(FetchError::Format(
            "The releases of this repository hold no mod files (.zip, .7z, .asi, .dll or .luau)"
                .into(),
        ));
    }
    own.item.downloads = Some(downloads);
    let name = own.item.title.clone();
    Ok(Listing {
        mods: vec![own],
        next: None,
        complete: true,
        name: Some(name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_page_of_a_repository_leads_to_it() {
        let http = Http::for_source("https://github.com/").unwrap();
        let is = |url: &str, path: Option<&str>| {
            let expected = path.map(|path| format!("https://api.github.com/repos/{path}"));
            assert_eq!(endpoint(&http, url), expected, "{url}");
        };
        is("https://github.com/someone/camp", Some("someone/camp"));
        is("https://github.com/someone/camp.git", Some("someone/camp"));
        is("https://github.com/someone/camp/releases/tag/v1", Some("someone/camp"));
        is("https://api.github.com/repos/someone/camp/releases", Some("someone/camp"));
        is("https://github.com/someone", None);
        is("https://github.com/someone/..", None);
        is("https://example.com/someone/camp", None);
        is("https://api.github.com/users/someone", None);
    }
}
