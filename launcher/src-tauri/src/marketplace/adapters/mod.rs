//! Reads a source by what it is written in. No adapter knows a site: each knows
//! a format, and takes whatever address the player gave.

pub mod catalog;
pub mod feed;
pub mod github;
pub mod html;
pub mod wordpress;

use std::collections::HashSet;

use reqwest::Url;
use serde_json::Value;

use super::{
    fetch::{FetchError, Http, Page},
    text::sort_files,
    types::{Format, StoredMod},
};

/// One list of a source.
#[derive(Debug, Default)]
pub struct Listing {
    pub mods: Vec<StoredMod>,
    /// Where the next one is.
    pub next: Option<String>,
    /// It holds all there is: what is not in it is gone.
    pub complete: bool,
    /// What the source calls itself.
    pub name: Option<String>,
}

/// What an address turned out to be.
#[derive(Debug)]
pub struct Found {
    pub format: Format,
    pub endpoint: String,
    pub listing: Listing,
}

/// Reads the list at `url`, which is one of `format`.
pub fn read(
    http: &Http,
    source: &str,
    format: Format,
    url: &str,
    known: Option<&StoredMod>,
) -> Result<Listing, FetchError> {
    let listing = match format {
        Format::Github => github::read(http, source, url, known)?,
        Format::Catalog => catalog::parse(source, &http.page(url)?)?,
        Format::Wordpress => wordpress::parse(source, &http.page(url)?)?,
        Format::Feed => feed::parse(source, &http.page(url)?)?,
        Format::Html => html::parse_list(source, &http.page(url)?)?,
    };
    Ok(tidy(listing))
}

/// Finds out how a source is written, and reads its first list. With `wanted`
/// only that format will do.
pub fn probe(
    http: &Http,
    source: &str,
    url: &str,
    wanted: Option<Format>,
) -> Result<Found, FetchError> {
    let found = |format, endpoint: &str, listing| {
        Ok(Found {
            format,
            endpoint: endpoint.to_owned(),
            listing: tidy(listing),
        })
    };
    let may = |format| wanted.is_none_or(|wanted| wanted == format);
    if may(Format::Github)
        && let Some(endpoint) = github::endpoint(http, url)
    {
        let listing = github::read(http, source, &endpoint, None)?;
        return found(Format::Github, &endpoint, listing);
    }

    let page = http.page(url)?;
    let here = page.url.as_str().to_owned();
    let start = page.body.trim_start_matches('\u{feff}').trim_start();
    if start.starts_with(['{', '[']) {
        if may(Format::Wordpress) && wordpress::looks_like(start) {
            return found(Format::Wordpress, &here, wordpress::parse(source, &page)?);
        }
        if may(Format::Catalog) {
            return found(Format::Catalog, &here, catalog::parse(source, &page)?);
        }
        return Err(nothing());
    }
    if may(Format::Feed) && feed::looks_like(start) {
        return found(Format::Feed, &here, feed::parse(source, &page)?);
    }

    // A web page. What it says of itself comes first, then what can be seen.
    let links = html::alternates(&page);
    if may(Format::Catalog) {
        for link in links.catalogs.iter().take(3) {
            if let Ok(page) = http.page(link)
                && let Ok(listing) = catalog::parse(source, &page)
            {
                return found(Format::Catalog, link, listing);
            }
        }
    }
    let list = html::parse_list(source, &page);
    // The front page of a site often shows news. A page further in was chosen for its list.
    let is_front = page.url.path().trim_matches('/').is_empty() && page.url.query().is_none();
    let good = list
        .as_ref()
        .is_ok_and(|list| !is_front || html::describes_mods(&page) || !list.mods[0].has_page);
    if may(Format::Html) && (good || wanted.is_some()) {
        return found(Format::Html, &here, list?);
    }
    if may(Format::Wordpress)
        && let Some(root) = &links.wordpress
    {
        let endpoint = wordpress::endpoint(root);
        if let Ok(page) = http.page(&endpoint)
            && let Ok(listing) = wordpress::parse(source, &page)
        {
            return found(Format::Wordpress, &endpoint, listing);
        }
    }
    if may(Format::Feed) {
        for link in links.feeds.iter().take(2) {
            if let Ok(page) = http.page(link)
                && let Ok(listing) = feed::parse(source, &page)
            {
                // A feed has only the newest, often without pictures. Where the page
                // lists the same mods, it is the page that goes on to all of them.
                if may(Format::Html)
                    && let Ok(list) = &list
                    && shares_mods(list, &listing)
                    && (list.next.is_some() || list.mods.len() >= listing.mods.len())
                {
                    break;
                }
                return found(Format::Feed, link, listing);
            }
        }
    }
    match list {
        Ok(list) if may(Format::Html) => found(Format::Html, &here, list),
        Err(error @ FetchError::Challenge) => Err(error),
        _ => Err(nothing()),
    }
}

/// Whether most mods of `other` are in `one` too.
fn shares_mods(one: &Listing, other: &Listing) -> bool {
    let known: HashSet<&str> = one.mods.iter().map(|own| own.item.key.id.as_str()).collect();
    let shared = other.mods.iter().filter(|own| known.contains(own.item.key.id.as_str()));
    shared.count() * 2 > other.mods.len()
}

pub fn nothing() -> FetchError {
    FetchError::Format(
        "No mods were found at this address. Try the page that lists them, a feed or a catalog"
            .into(),
    )
}

/// The same for all: no mod twice, files in order, counts that are right.
fn tidy(mut listing: Listing) -> Listing {
    let mut seen = HashSet::new();
    listing
        .mods
        .retain(|own| seen.insert(own.item.key.id.clone()));
    for own in &mut listing.mods {
        finish(own);
    }
    listing
}

pub fn finish(own: &mut StoredMod) {
    sort_files(&mut own.files);
    let item = &mut own.item;
    if let Some(newest) = own.files.first() {
        item.version = item.version.take().or_else(|| newest.version.clone());
        item.file_size_bytes = item.file_size_bytes.or(newest.size_bytes);
        item.updated_at = item.updated_at.take().or_else(|| newest.date.clone());
    }
    if own.screenshots.is_empty() {
        own.screenshots.extend(own.thumbnail.clone());
    }
    if own.thumbnail.is_none() {
        own.thumbnail = own.screenshots.first().cloned();
    }
    own.screenshots.truncate(24);
    item.pictures = own.screenshots.len();
    for list in [&mut item.categories, &mut item.tags] {
        let mut seen = HashSet::new();
        list.retain(|name| !name.is_empty() && seen.insert(name.to_lowercase()));
        list.truncate(12);
    }
}

// ----------------------------------------------------------- reading JSON --

/// The first of `names` that holds a text or a number.
fn json_text(value: &Value, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        let text = match value.get(name)? {
            Value::String(text) => text.trim().to_owned(),
            Value::Number(number) => number.to_string(),
            _ => return None,
        };
        (!text.is_empty()).then_some(text)
    })
}

fn json_number(value: &Value, names: &[&str]) -> Option<f64> {
    names.iter().find_map(|name| match value.get(name)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    })
}

/// Texts of a list, or the one that stands in its place.
fn json_texts(value: &Value, names: &[&str]) -> Vec<String> {
    let of = |value: &Value| match value {
        Value::String(text) => Some(text.trim().to_owned()),
        Value::Object(_) => json_text(value, &["url", "name", "src"]),
        _ => None,
    };
    names
        .iter()
        .find_map(|name| value.get(name))
        .map(|found| match found {
            Value::Array(all) => all.iter().filter_map(of).collect(),
            one => of(one).into_iter().collect(),
        })
        .unwrap_or_default()
}

/// An address of the web, from one that may be relative to `base`.
fn web_url(base: &Url, text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.starts_with('#') {
        return None;
    }
    let mut url = base.join(text).ok()?;
    url.set_fragment(None);
    matches!(url.scheme(), "https" | "http").then(|| url.into())
}

fn parse_json(page: &Page) -> Result<Value, FetchError> {
    serde_json::from_str(page.body.trim_start_matches('\u{feff}'))
        .map_err(|error| FetchError::Format(format!("This is no valid JSON: {error}")))
}
