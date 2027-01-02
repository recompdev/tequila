//! The sources the player added, in `marketplace-sources.json` beside the
//! launcher's settings. There are none until then: Tequila comes with no source
//! and suggests none, but for one of a community that reads Chinese. That one is
//! put in once ([`Sources::offer_regional`]) when the launcher is in Chinese, and
//! in any other language it is as if it were not there: nothing asks it anything.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::{
    adapters::{self, Found, Listing},
    cache::{Cache, Index, now, write_json},
    fetch::{FetchError, Http, LONGEST_WAIT, source_url},
    types::{
        DefaultSourcesReport, Format, HealthStatus, ProbeResult, SourceConfig, SourceView,
        StoredMod, is_short_hash, short_hash,
    },
};

const VERSION: u32 = 1;
/// A source is asked again after this.
pub const FRESH: u64 = 15 * 60;
/// GitHub takes 60 requests an hour without a sign-in, so what it gave is kept longer.
pub const GITHUB_FRESH: u64 = 3 * 3600;
/// The lists that are read at once.
const PAGES: usize = 3;
/// A source that was read to its end is read that far again after this; until
/// then only its first lists are, where new mods are.
const WHOLE: u64 = 24 * 3600;
/// More mods of a source than this are not kept.
const MOST_MODS: usize = 20_000;

/// Optional preset source addresses, stored masked so they are only materialized
/// on explicit player action.
const DEFAULT_SOURCE_PRESETS: &[&[u8]] = &[
    &[
        0x32, 0xf3, 0xc0, 0x91, 0x7d, 0x01, 0x47, 0xba, 0xa5, 0x9b, 0x7d, 0x7f, 0x5b, 0xce, 0xbf,
        0x99, 0x59, 0x79, 0xe2, 0xc3, 0xf1,
    ],
    &[
        0x32, 0xf3, 0xc0, 0x91, 0x7d, 0x01, 0x47, 0xba, 0xae, 0x86, 0x7e, 0x2c, 0x04, 0xd7, 0xa9,
        0x9e, 0x43, 0x23, 0xfd, 0x9f, 0xb0, 0x6e, 0x4c, 0x4a, 0xf4, 0xd6, 0x80, 0x7c, 0x35, 0x5c,
        0xc7, 0xb9, 0x9b, 0x0a, 0x62, 0xae,
    ],
];

/// The catalog given where the launcher is in Chinese.
const REGIONAL_PRESET: &[u8] = &[
    0x32, 0xf3, 0xc0, 0x91, 0x7d, 0x01, 0x47, 0xba, 0xb4, 0x9d, 0x79, 0x26, 0x18, 0xc6, 0xfe,
    0x9e, 0x44, 0x78, 0xe5, 0xc1, 0xb7, 0x24, 0x4c, 0x00, 0xe3, 0xca, 0x85, 0x75, 0x27, 0x5c,
    0xcd, 0xa2, 0x9e, 0x54, 0x7a, 0xeb, 0xdd, 0xb4, 0x66,
];

/// What it calls itself.
pub const REGIONAL_NAME: &str = "Vre+中文社区QQ群 978436895";

/// Of the title between the two parts of its longer old name.
const REGIONAL_TITLE: &str = "ea3b5e4dcab3c1d8";

/// Whether `name` is one it had by itself before: "Vre+", or that with the players' community it called itself.
fn was_regional_name(name: &str) -> bool {
    name == "Vre+"
        || name
            .strip_prefix("Vre+ / ")
            .and_then(|rest| rest.strip_suffix(" 中文玩家社区"))
            .is_some_and(|title| short_hash(title) == REGIONAL_TITLE)
}

pub fn regional_source_url() -> String {
    decode_preset(REGIONAL_PRESET).unwrap_or_default()
}

fn decode_preset(bytes: &[u8]) -> Option<String> {
    let raw: Vec<u8> = bytes
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ ((0x5Au16 + (i as u16).wrapping_mul(0x2D)) as u8))
        .collect();
    String::from_utf8(raw).ok()
}

pub fn default_source_urls() -> Vec<String> {
    DEFAULT_SOURCE_PRESETS
        .iter()
        .filter_map(|preset| decode_preset(preset))
        .collect()
}

fn normalized_url_key(url: &str) -> String {
    url.trim_end_matches('/').to_ascii_lowercase()
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    sources: Vec<SourceConfig>,
    /// The regional source was given once, or the player had it: it is not given again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    regional_offered: bool,
}

#[derive(Clone)]
pub struct Sources {
    pub path: PathBuf,
    pub cache: Cache,
    /// The address of the regional source.
    pub regional: String,
    /// The launcher is in a language that source is for.
    pub in_region: bool,
}

fn changing() -> MutexGuard<'static, ()> {
    static CHANGING: Mutex<()> = Mutex::new(());
    CHANGING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the player fills in.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub url: String,
    /// Empty: what the source calls itself.
    pub name: String,
    /// None: found out.
    pub format: Option<Format>,
}

impl Sources {
    pub fn list(&self) -> Result<Vec<SourceConfig>> {
        let mut sources = read(&self.path)?.sources;
        sources.retain(|source| self.in_region || !source.regional);
        Ok(sources)
    }

    /// Whether this is the regional source's catalog, whoever added it.
    fn is_regional(&self, source: &SourceConfig) -> bool {
        let key = normalized_url_key(&self.regional);
        [&source.url, &source.endpoint].into_iter().any(|url| normalized_url_key(url) == key)
    }

    /// Puts the regional source in, once and only in its language. This asks the
    /// source nothing: it is read as any other when the Marketplace is opened. One
    /// that the player has already, switched off or has removed is left at that.
    pub fn offer_regional(&self) -> Result<()> {
        if !self.in_region || read(&self.path)?.regional_offered {
            return Ok(());
        }
        let url = source_url(&self.regional)?;
        self.change_saved(|saved| {
            if saved.regional_offered {
                return Ok(());
            }
            saved.regional_offered = true;
            if !saved.sources.iter().any(|source| self.is_regional(source)) {
                saved.sources.push(SourceConfig {
                    id: short_hash(&format!("{url} {}", now())),
                    name: REGIONAL_NAME.into(),
                    url: url.to_string(),
                    enabled: true,
                    format: Format::Catalog,
                    endpoint: url.to_string(),
                    added_at: now(),
                    regional: true,
                });
            }
            Ok(())
        })
    }

    /// The regional source's old names give way to the new one, whoever added it; one the player chose stays. Whether there was one.
    pub fn rename_regional(&self) -> Result<bool> {
        let old = |source: &SourceConfig| self.is_regional(source) && was_regional_name(&source.name);
        if !read(&self.path)?.sources.iter().any(old) {
            return Ok(false);
        }
        self.change(|sources| {
            for source in sources.iter_mut().filter(|source| old(source)) {
                source.name = REGIONAL_NAME.into();
            }
            Ok(())
        })?;
        Ok(true)
    }

    pub fn get(&self, id: &str) -> Result<SourceConfig> {
        self.list()?
            .into_iter()
            .find(|source| source.id == id)
            .context("This source is no longer there")
    }

    fn change(&self, change: impl FnOnce(&mut Vec<SourceConfig>) -> Result<()>) -> Result<()> {
        self.change_saved(|saved| change(&mut saved.sources))
    }

    fn change_saved(&self, change: impl FnOnce(&mut Saved) -> Result<()>) -> Result<()> {
        let _held = changing();
        let mut saved = read(&self.path)?;
        change(&mut saved)?;
        write_json(&self.path, &saved)
    }

    pub fn view(&self, config: SourceConfig) -> SourceView {
        let index = self.cache.index(&config.id);
        let now = now();
        // (A clock set back must not keep a list for ever.)
        let within = |at: Option<u64>, age: u64| at.is_some_and(|at| at <= now && now - at < age);
        let keep = if config.format == Format::Github { GITHUB_FRESH } else { FRESH };
        let retry_at = index.retry_at.filter(|&at| at > now && at - now <= LONGEST_WAIT);
        // (A try that failed only puts off the next one: it does not make the list new.)
        let put_off = match index.retry_at {
            Some(_) => retry_at.is_some(),
            None => within(index.tried_at, FRESH),
        };
        SourceView {
            status: index.status,
            message: index.message.clone(),
            synced_at: index.synced_at,
            count: index.mods.len(),
            has_more: index.next.is_some(),
            stale: config.enabled && !(within(index.synced_at, keep) || put_off),
            retry_at,
            config,
        }
    }

    pub fn views(&self) -> Result<Vec<SourceView>> {
        Ok(self
            .list()?
            .into_iter()
            .map(|source| self.view(source))
            .collect())
    }

    /// Adds a source after reading its first list, so that one that is of no use
    /// never gets in.
    pub fn add(&self, http: &Http, wanted: &Wanted) -> Result<SourceView> {
        let url = source_url(&wanted.url)?;
        self.is_new(url.as_str(), None)?;
        // (The regional one, out of its language: added by hand it is the player's own, and what was installed from it stays its own.)
        let given = read(&self.path)?.sources.into_iter().find(|source| source.regional);
        let taken_over = given.as_ref().filter(|source| source.url == url.as_str());
        let id = taken_over.map_or_else(|| short_hash(&format!("{url} {}", now())), |source| source.id.clone());
        let found = adapters::probe(http, &id, url.as_str(), wanted.format)?;
        if let Some(there) = given.filter(|source| self.in_region && source.endpoint == found.endpoint) {
            bail!("This address is there already, as {}", there.name);
        }
        let config = SourceConfig {
            name: name_for(&wanted.name, &found, &url),
            id,
            url: url.into(),
            enabled: true,
            format: found.format,
            endpoint: found.endpoint,
            added_at: now(),
            regional: false,
        };
        self.take_in(&config.id, vec![found.listing], true)?;
        self.change(|sources| {
            sources.retain(|source| !source.regional || source.endpoint != config.endpoint);
            sources.push(config.clone());
            Ok(())
        })?;
        Ok(self.view(config))
    }

    /// Adds a batch of preset source URLs, skipping any already configured and
    /// recording per-source errors so a single unreachable site does not block
    /// the rest.
    pub fn add_presets<F>(&self, urls: &[String], http_for: F) -> Result<DefaultSourcesReport>
    where
        F: Fn(&str) -> Result<Http>,
    {
        let mut existing: HashSet<String> = self
            .list()?
            .into_iter()
            .map(|source| normalized_url_key(&source.url))
            .collect();
        let mut report = DefaultSourcesReport::default();
        for raw in urls {
            let url = match source_url(raw) {
                Ok(url) => url,
                Err(error) => {
                    report.errors.push(error.to_string());
                    continue;
                }
            };
            let key = normalized_url_key(url.as_str());
            if existing.contains(&key) {
                report.skipped += 1;
                continue;
            }
            let added = http_for(url.as_str()).and_then(|http| {
                self.add(
                    &http,
                    &Wanted {
                        url: url.as_str().to_owned(),
                        name: String::new(),
                        format: None,
                    },
                )
            });
            match added {
                Ok(view) => {
                    existing.insert(normalized_url_key(&view.config.url));
                    report.added.push(view);
                }
                Err(error) => report.errors.push(error.to_string()),
            }
        }
        Ok(report)
    }

    /// A new address is read like a new source. The source stays the same one,
    /// so what was installed from it stays its own.
    pub fn edit(&self, http: &Http, id: &str, wanted: &Wanted) -> Result<SourceView> {
        let mut config = self.get(id)?;
        let url = source_url(&wanted.url)?;
        self.is_new(url.as_str(), Some(id))?;
        let moved = url.as_str() != config.url
            || wanted.format.is_some_and(|format| format != config.format);
        if moved {
            let found = adapters::probe(http, id, url.as_str(), wanted.format)?;
            config.name = name_for(&wanted.name, &found, &url);
            config.format = found.format;
            config.endpoint = found.endpoint;
            config.url = url.into();
            config.regional = false;
            self.cache.remove(id);
            self.take_in(id, vec![found.listing], true)?;
        } else if !wanted.name.trim().is_empty() {
            config.name = short_name(&wanted.name);
        }
        self.replace(config.clone())?;
        Ok(self.view(config))
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let mut config = self.get(id)?;
        config.enabled = enabled;
        self.replace(config)
    }

    fn replace(&self, config: SourceConfig) -> Result<()> {
        self.change(|sources| {
            let old = sources
                .iter_mut()
                .find(|source| source.id == config.id)
                .context("This source is no longer there")?;
            *old = config;
            Ok(())
        })
    }

    /// Forgets a source and what it gave. What is installed stays.
    pub fn remove(&self, id: &str) -> Result<()> {
        self.change_saved(|saved| {
            saved.regional_offered |= saved.sources.iter().any(|source| source.id == id && self.is_regional(source));
            saved.sources.retain(|source| source.id != id);
            Ok(())
        })?;
        self.cache.remove(id);
        Ok(())
    }

    fn is_new(&self, url: &str, but: Option<&str>) -> Result<()> {
        let there = self
            .list()?
            .into_iter()
            .find(|source| source.url == url && Some(source.id.as_str()) != but);
        if let Some(there) = there {
            bail!("This address is there already, as {}", there.name);
        }
        Ok(())
    }

    /// Reads a source again from the start, or goes on where it stopped. What
    /// went wrong is kept with the source, not given back.
    pub fn sync(&self, http: &Http, id: &str, more: bool) -> Result<SourceView> {
        let config = self.get(id)?;
        // (It said when it takes requests again: until then it is not asked, also after a restart.)
        if self.view(config.clone()).retry_at.is_some() {
            return Ok(self.view(config));
        }
        let known = match config.format {
            Format::Github => self.cache.index(id).mods.first().cloned(),
            _ => None,
        };
        let start = if more {
            match self.cache.index(id).next.clone() {
                Some(next) => next,
                None => return Ok(self.view(config)),
            }
        } else {
            config.endpoint.clone()
        };
        let mut lists: Vec<Listing> = Vec::new();
        let mut next = Some(start);
        let mut read = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut failed = None;
        while let Some(url) = next.take() {
            if lists.len() >= PAGES || read.contains(&url) {
                break;
            }
            match adapters::read(http, id, config.format, &url, known.as_ref()) {
                Ok(list) => {
                    // The same mods once more: the site has no such page and
                    // shows another one in its place.
                    let mut new = 0;
                    for own in &list.mods {
                        new += usize::from(seen.insert(own.item.key.id.clone()));
                    }
                    if new == 0
                        && let Some(last) = lists.last_mut()
                    {
                        last.next = None;
                        break;
                    }
                    next.clone_from(&list.next);
                    lists.push(list);
                }
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
            read.push(url);
        }
        match failed {
            // (Half of what was wanted is no failure; the rest can be had later.)
            Some(error) if lists.is_empty() => self.cache.update(id, |index| {
                index.tried_at = Some(now());
                index.retry_at = match error {
                    FetchError::RateLimited(until) => until,
                    _ => None,
                };
                index.status = error.status();
                index.message = Some(error.to_string());
                // The end of the pages is not always marked.
                if more && matches!(error, FetchError::Format(_) | FetchError::Status(400 | 404)) {
                    index.next = None;
                    index.whole_at = index.tried_at;
                    index.status = HealthStatus::Ok;
                    index.message = None;
                }
            })?,
            _ => self.take_in(id, lists, !more)?,
        }
        // (Removed while it was read.)
        if self.get(id).is_err() {
            self.cache.remove(id);
        }
        Ok(self.view(config))
    }

    /// Puts lists into a source's index.
    fn take_in(&self, id: &str, lists: Vec<Listing>, from_start: bool) -> Result<()> {
        let complete = from_start && lists.first().is_some_and(|list| list.complete);
        let next = lists.last().and_then(|list| list.next.clone());
        let last: Vec<String> = lists
            .last()
            .into_iter()
            .flat_map(|list| &list.mods)
            .map(|own| own.item.key.id.clone())
            .collect();
        let mods: Vec<StoredMod> = lists.into_iter().flat_map(|list| list.mods).collect();
        self.cache.update(id, |index| {
            let mut old: HashMap<String, StoredMod> = std::mem::take(&mut index.mods)
                .into_iter()
                .map(|own| (own.item.key.id.clone(), own))
                .collect();
            let order: Vec<String> = mods.iter().map(|own| own.item.key.id.clone()).collect();
            let had_more = !old.is_empty();
            let meets_known = last.iter().any(|id| old.contains_key(id));
            for own in mods {
                let own = match old.remove(&own.item.key.id) {
                    Some(before) => with_page_of(own, before),
                    None => own,
                };
                old.insert(own.item.key.id.clone(), own);
            }
            let first: Vec<StoredMod> = order.iter().filter_map(|id| old.remove(id)).collect();
            let mut rest: Vec<StoredMod> = if complete {
                Vec::new()
            } else {
                old.into_values().collect()
            };
            rest.sort_by(|a, b| a.item.key.cmp(&b.item.key));
            index.mods = if from_start {
                first.into_iter().chain(rest).collect()
            } else {
                rest.into_iter().chain(first).collect()
            };
            index.mods.truncate(MOST_MODS);
            let now = now();
            let whole = meets_known
                && index.whole_at.is_some_and(|at| at <= now && now - at < WHOLE);
            // (Read again from the start, it goes on where it had come to.)
            if !from_start || !had_more || complete || (index.next.is_none() && !whole) {
                index.next = next;
                if index.next.is_none() {
                    index.whole_at = Some(now);
                }
            }
            index.synced_at = Some(now);
            index.tried_at = index.synced_at;
            index.retry_at = None;
            index.status = HealthStatus::Ok;
            index.message = None;
        })
    }
}

/// A list tells less than a mod's own page. What that told stays, unless the
/// mod has changed since.
fn with_page_of(mut new: StoredMod, before: StoredMod) -> StoredMod {
    if !new.has_page || before.page_read_at.is_none() {
        return new;
    }
    let same = (new.item.updated_at.is_none() || new.item.updated_at <= before.item.updated_at)
        && (new.item.version.is_none() || new.item.version == before.item.version);
    new.page_read_at = before.page_read_at.filter(|_| same);
    new.files = before.files;
    new.description_html = before.description_html;
    new.history = before.history;
    new.requirements = before.requirements;
    new.thumbnail = new.thumbnail.or(before.thumbnail);
    if !before.screenshots.is_empty() {
        new.screenshots = before.screenshots;
        new.item.pictures = new.screenshots.len();
    }
    let (item, old) = (&mut new.item, before.item);
    item.version = item.version.take().or(old.version);
    item.updated_at = item.updated_at.take().or(old.updated_at);
    item.license = item.license.take().or(old.license);
    item.file_size_bytes = item.file_size_bytes.or(old.file_size_bytes);
    if item.author.is_empty() {
        item.author = old.author;
    }
    if item.summary.is_empty() {
        item.summary = old.summary;
    }
    new
}

fn read(path: &Path) -> Result<Saved> {
    let bytes = match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Saved { version: VERSION, sources: Vec::new(), regional_offered: false });
        }
        bytes => bytes.context("Reading marketplace-sources.json")?,
    };
    let saved: Saved = serde_json::from_slice(&bytes)
        .context("marketplace-sources.json is damaged. Rename it to start a new one")?;
    ensure!(
        saved.version == VERSION,
        "marketplace-sources.json was written by another version of the launcher"
    );
    // (The id names files. Anyone can edit this one.)
    ensure!(
        saved.sources.iter().all(|source| is_short_hash(&source.id)),
        "marketplace-sources.json is damaged. Rename it to start a new one"
    );
    Ok(saved)
}

fn short_name(name: &str) -> String {
    super::text::shorten(&super::text::words(name), 60)
}

fn name_for(wanted: &str, found: &Found, url: &reqwest::Url) -> String {
    let own = found.listing.name.as_deref().unwrap_or_default();
    [wanted, own, url.host_str().unwrap_or("Source")]
        .into_iter()
        .map(short_name)
        .find(|name| !name.is_empty())
        .unwrap_or_default()
}

/// Reads a source without adding it.
pub fn probe(http: &Http, wanted: &Wanted) -> Result<ProbeResult> {
    let url = source_url(&wanted.url)?;
    let found = adapters::probe(http, &short_hash("probe"), url.as_str(), wanted.format)?;
    Ok(ProbeResult {
        name: name_for(&wanted.name, &found, &url),
        url: url.into(),
        format: found.format,
        count: found.listing.mods.len(),
        has_more: found.listing.next.is_some(),
        sample: found
            .listing
            .mods
            .iter()
            .take(5)
            .map(|own| own.item.title.clone())
            .collect(),
    })
}

/// Its index has the mod.
pub fn find<'a>(index: &'a Index, id: &str) -> Option<&'a StoredMod> {
    index.mods.iter().find(|own| own.item.key.id == id)
}
