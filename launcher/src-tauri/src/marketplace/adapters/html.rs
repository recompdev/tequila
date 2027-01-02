//! Web pages that list mods, of any site: read by what such pages have in
//! common, not by how one of them is made.
//!
//! A list is found in what the page says of itself (Schema.org as JSON-LD), and
//! in what it shows: boxes of the same kind that each lead to a page of their
//! own. A page that only links to files is a list of those files.
//!
//! A download that needs a button, a check or an account is not worked out. It
//! is left to the player, and the file is known later by the name and the
//! SHA-256 the page tells.

use std::collections::{HashMap, HashSet};

use ego_tree::NodeId;
use reqwest::Url;
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use super::{Listing, nothing, web_url};
use crate::marketplace::{
    fetch::{FetchError, Page},
    text::{
        describe, file_at, file_name_of, is_mod_file, parse_day, parse_size, percent_decoded, plain,
        sha256_in, shorten, split_version, words,
    },
    types::{Delivery, ModFile, ModKey, StoredMod, short_hash},
};

const PAGE_PARTS: &[&str] = &["nav", "header", "footer", "aside", "form"];
/// How far above a link its box can be.
const LEVELS: usize = 7;
const FEWEST_BOXES: usize = 3;
/// What an address calls the number of a page. (`p` is a post of WordPress, `pagenum` is of its JetEngine lists.)
const PAGE_NAMES: &[&str] = &["page", "paged", "pg", "pagenum"];
/// The same as a part of the path, before the number: `/page/2/`, and `/pagenum/2/` of JetEngine's filters.
const PATH_PAGE_NAMES: &[&str] = &["page", "pagenum"];
const MOST_TEXT: usize = 200_000;

/// Every selector here is a constant, and the tests run each of them.
fn css(selector: &str) -> Selector {
    Selector::parse(selector).expect("a selector of this file")
}

fn text(element: ElementRef) -> String {
    let mut all = String::new();
    for part in element.text() {
        all.push_str(part);
        all.push(' ');
    }
    words(&all)
}

fn one(within: ElementRef, selector: &str) -> Option<String> {
    within
        .select(&css(selector))
        .map(text)
        .find(|text| !text.is_empty())
}

fn base_of(html: &Html, url: &Url) -> Url {
    html.select(&css("base[href]"))
        .next()
        .and_then(|base| url.join(base.attr("href")?).ok())
        .unwrap_or_else(|| url.clone())
}

fn link_of(base: &Url, element: ElementRef) -> Option<Url> {
    Url::parse(&web_url(base, element.attr("href")?)?).ok()
}

// ---------------------------------------------------- what a page points to --

#[derive(Default)]
pub struct Alternates {
    pub catalogs: Vec<String>,
    pub feeds: Vec<String>,
    /// The root of WordPress' REST interface.
    pub wordpress: Option<String>,
}

pub fn alternates(page: &Page) -> Alternates {
    let html = Html::parse_document(&page.body);
    let base = base_of(&html, &page.url);
    let mut found = Alternates::default();
    for link in html.select(&css("link[href][rel]")) {
        let Some(url) = link_of(&base, link).map(String::from) else {
            continue;
        };
        let kind = link.attr("type").unwrap_or_default().to_ascii_lowercase();
        let rel = link.attr("rel").unwrap_or_default().to_ascii_lowercase();
        // (The one word that names WordPress' interface; it is no address to ask.)
        if rel == "https://api.w.org/" {
            found.wordpress = Some(url);
        } else if !rel.split_whitespace().any(|word| word == "alternate") {
            continue;
        } else if kind == "application/json" {
            found.catalogs.push(url);
        } else if kind == "application/rss+xml" || kind == "application/atom+xml" {
            found.feeds.push(url);
        }
    }
    found
}

// -------------------------------------------------------- Schema.org (JSON) --

/// The things a page describes, with their kind.
fn described(html: &Html) -> Vec<(String, Value)> {
    fn walk(value: &Value, depth: usize, all: &mut Vec<(String, Value)>) {
        if depth == 0 {
            return;
        }
        match value {
            Value::Array(list) => list.iter().for_each(|one| walk(one, depth - 1, all)),
            Value::Object(map) => {
                let kind = match map.get("@type") {
                    Some(Value::String(kind)) => kind.clone(),
                    Some(Value::Array(kinds)) => kinds
                        .first()
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    _ => String::new(),
                };
                if kind == "BreadcrumbList" {
                    return;
                }
                if !kind.is_empty() {
                    all.push((kind, value.clone()));
                }
                for (name, inner) in map {
                    // (Whom and what a thing belongs to is no thing of the list.)
                    let other = ["author", "publisher", "provider", "offers", "isPartOf", "image"];
                    if !other.contains(&name.as_str()) {
                        walk(inner, depth - 1, all);
                    }
                }
            }
            _ => {}
        }
    }
    let mut all = Vec::new();
    for script in html.select(&css(r#"script[type="application/ld+json"]"#)) {
        let json: String = script.text().collect();
        if let Ok(value) = serde_json::from_str(&json) {
            walk(&value, 8, &mut all);
        }
    }
    all
}

fn is_software(kind: &str) -> bool {
    kind.ends_with("Application") || ["SoftwareSourceCode", "DataDownload"].contains(&kind)
}

/// A text, or the name or address of the thing in its place.
fn ld_text(value: &Value, names: &[&str]) -> Option<String> {
    fn of(value: &Value) -> Option<String> {
        match value {
            Value::String(text) => Some(plain(text)).filter(|text| !text.is_empty()),
            Value::Number(number) => Some(number.to_string()),
            Value::Array(all) => all.iter().find_map(of),
            Value::Object(map) => ["name", "url", "@value", "contentUrl", "@id"]
                .iter()
                .find_map(|name| of(map.get(*name)?)),
            _ => None,
        }
    }
    names.iter().find_map(|name| of(value.get(name)?))
}

/// The picture Schema.org gives: an address, or a thing that has one. (Its name
/// is no address.)
fn ld_picture(value: &Value, base: &Url) -> Option<String> {
    fn of(value: &Value, base: &Url) -> Option<String> {
        match value {
            Value::String(url) => picture_at(base, url),
            Value::Array(all) => all.iter().find_map(|one| of(one, base)),
            Value::Object(map) => ["contentUrl", "url", "thumbnailUrl", "@id"]
                .iter()
                .find_map(|name| of(map.get(*name)?, base)),
            _ => None,
        }
    }
    ["thumbnailUrl", "image"]
        .iter()
        .find_map(|name| of(value.get(name)?, base))
}

/// Fills in what Schema.org says of a mod.
fn fill_from_ld(own: &mut StoredMod, base: &Url, value: &Value) {
    let item = &mut own.item;
    if let Some(author) = ld_text(value, &["author", "creator"]) {
        item.author = author;
    }
    let version = ld_text(value, &["softwareVersion", "version"]);
    item.version = version.or(item.version.take());
    let day = ld_text(value, &["dateModified", "datePublished", "uploadDate"]);
    item.updated_at = day.and_then(|t| parse_day(&t)).or(item.updated_at.take());
    let size = ld_text(value, &["fileSize", "contentSize"]);
    item.file_size_bytes = size.and_then(|t| parse_size(&t)).or(item.file_size_bytes);
    item.license = ld_text(value, &["license"]).or(item.license.take());
    if let Some(needs) = ld_text(value, &["softwareRequirements"]) {
        own.requirements = vec![shorten(&needs, 120)];
    }
    if let Some(rating) = value.get("aggregateRating") {
        let number = |name: &str| ld_text(rating, &[name]).and_then(|text| text.parse::<f32>().ok());
        let best = number("bestRating").filter(|best| *best > 0.0).unwrap_or(5.0);
        item.rating = number("ratingValue").map(|value| (value / best * 10.0).clamp(0.0, 10.0));
    }
    if let Some(text) = ld_text(value, &["description"]) {
        item.summary = shorten(&text, 240);
    }
    // ("Game / Mods / Scripts": the last says the most.)
    let category = ld_text(value, &["applicationSubCategory", "category", "genre"]);
    if let Some(category) = category
        .as_deref()
        .and_then(|text| text.rsplit(['/', '>']).next())
    {
        item.categories.push(category.trim().to_owned());
    }
    if let Some(words) = ld_text(value, &["keywords"]) {
        item.tags.extend(words.split(',').map(|word| word.trim().to_owned()));
    }
    if own.thumbnail.is_none() {
        own.thumbnail = ld_picture(value, base);
    }
    if let Some(url) = ld_text(value, &["downloadUrl", "contentUrl"])
        .and_then(|url| Url::parse(&web_url(base, &url)?).ok())
        && let Some(name) = file_name_of(&url)
    {
        let mut file = file_at(url.as_str(), name);
        file.version = file.version.or_else(|| own.item.version.clone());
        file.sha256 = ld_text(value, &["sha256"]).and_then(|text| sha256_in(&text));
        own.files.push(file);
    }
}

/// Whether the page itself says that it lists software.
pub fn describes_mods(page: &Page) -> bool {
    let html = Html::parse_document(&page.body);
    let kinds = described(&html);
    kinds.iter().filter(|(kind, _)| is_software(kind)).count() > 1
}

// ------------------------------------------------------------------- lists --

pub fn parse_list(source: &str, page: &Page) -> Result<Listing, FetchError> {
    let html = Html::parse_document(&page.body);
    let base = base_of(&html, &page.url);
    // (The last page of a list may have a single mod left.)
    let fewest = if is_later_page(&page.url) { 1 } else { FEWEST_BOXES };
    let mut boxes = boxes(source, &html, &base, fewest);

    let mut mods = Vec::new();
    let mut described = described(&html);
    let software = described.iter().any(|(kind, _)| is_software(kind));
    described.retain(|(kind, _)| {
        if software {
            is_software(kind)
        } else {
            ["Product", "CreativeWork", "Article", "BlogPosting"].contains(&kind.as_str())
        }
    });
    let mut same_kind = false;
    if described.len() > 1 {
        for (_, value) in &described {
            let Some(title) = ld_text(value, &["name", "headline"]) else {
                continue;
            };
            let urls = ["url", "downloadUrl", "mainEntityOfPage", "@id"];
            let page_url = urls
                .iter()
                .filter_map(|name| Url::parse(&web_url(&base, &ld_text(value, &[name])?)?).ok())
                .find(|url| file_name_of(url).is_none() && *url != page.url);
            let native = page_url.as_ref().map_or(title.clone(), Url::to_string);
            // What the same mod's box shows is the ground; what the page says is exact.
            let at = boxes.iter().position(|own| {
                own.item.page_url.is_some() && own.item.page_url == page_url.as_ref().map(Url::to_string)
            });
            let mut own = match at {
                Some(at) => {
                    same_kind = true;
                    boxes.remove(at)
                }
                None => StoredMod::new(ModKey::new(source, &native), title.clone()),
            };
            own.item.title = title;
            fill_from_ld(&mut own, &base, value);
            own.has_page = page_url.is_some();
            own.item.page_url = page_url.map(String::from);
            if own.has_page || !own.files.is_empty() {
                mods.push(own);
            }
        }
    }
    // Boxes like those of the described mods are mods too: a page often describes
    // only some of what it shows.
    if same_kind {
        mods.append(&mut boxes);
    }
    // (Rows that mostly lead to files are a folder of them.)
    let pages = boxes.iter().filter(|own| own.has_page).count();
    if mods.is_empty() && pages * 2 > boxes.len() {
        mods = boxes;
    }
    if mods.is_empty() {
        mods = lone_files(source, &html, &base);
    }
    if mods.is_empty() {
        return Err(if gated(&html) {
            FetchError::Challenge
        } else {
            nothing()
        });
    }
    let next = next_page(&html, &base, &page.url);
    Ok(Listing {
        mods,
        complete: next.is_none() && page.url.query().is_none() && !is_later_page(&page.url),
        next,
        name: site_name(&html),
    })
}

fn site_name(html: &Html) -> Option<String> {
    let named = html
        .select(&css(r#"meta[property="og:site_name"][content]"#))
        .next()
        .and_then(|meta| meta.attr("content"))
        .map(words);
    named
        .or_else(|| one(html.root_element(), "title"))
        .filter(|name| !name.is_empty())
        .map(|name| shorten(&name, 60))
}

/// In the page's own parts (menu, foot), not in what it is about. The header of
/// an article is about it.
fn is_page_part(element: ElementRef) -> bool {
    for above in element.ancestors().filter_map(ElementRef::wrap) {
        let name = above.value().name();
        if name == "article" || name == "main" {
            return false;
        }
        if PAGE_PARTS.contains(&name) || above.attr("role") == Some("navigation") {
            return true;
        }
    }
    false
}

/// An address that leads to one thing, not to a list, a person or the front.
fn leads_to_one(url: &Url, base: &Url) -> bool {
    let lists = [
        "tag", "tags", "category", "categories", "author", "user", "users", "login", "register",
        "page", "search", "feed", "members", "profile",
    ];
    let path = url.path().trim_matches('/');
    url.host_str() == base.host_str()
        && (!path.is_empty() || url.query().is_some())
        && url.path() != base.path()
        && !path.split('/').any(|part| lists.contains(&part))
}

/// The boxes that look alike and each lead to a page of their own.
fn boxes(source: &str, html: &Html, base: &Url, fewest: usize) -> Vec<StoredMod> {
    // What is above each link, by how it looks: `div.card`. And by where it is:
    // boxes side by side are alike, also when each has classes of its own, such as
    // its category or its number.
    let mut alike: HashMap<(bool, String), Vec<(NodeId, usize)>> = HashMap::new();
    let mut seen = HashSet::new();
    for link in html.select(&css("a[href]")) {
        let good = link_of(base, link).is_some_and(|url| leads_to_one(&url, base));
        if !good || is_page_part(link) {
            continue;
        }
        let above = link.ancestors().filter_map(ElementRef::wrap);
        for (level, element) in std::iter::once(link).chain(above).take(LEVELS).enumerate() {
            let value = element.value();
            if matches!(value.name(), "body" | "html" | "main") {
                break;
            }
            if !seen.insert(element.id()) {
                continue;
            }
            if let Some(parent) = element.parent() {
                let place = format!("{:?} {}", parent.id(), value.name());
                alike.entry((true, place)).or_default().push((element.id(), level));
            }
            let mut classes: Vec<&str> = value.classes().collect();
            classes.sort_unstable();
            classes.truncate(3);
            if classes.is_empty() && !matches!(value.name(), "article" | "li" | "tr") {
                continue;
            }
            let look = format!("{}.{}", value.name(), classes.join("."));
            alike.entry((false, look)).or_default().push((element.id(), level));
        }
    }

    let mut best: (usize, usize, Vec<StoredMod>) = (0, 0, Vec::new());
    let mut looks: Vec<_> = alike.into_iter().collect();
    looks.sort_by(|a, b| a.0.cmp(&b.0));
    // (An element is in two groups, and is read once.)
    let mut parsed: HashMap<NodeId, Option<(StoredMod, usize)>> = HashMap::new();
    for ((by_place, _), elements) in looks {
        if elements.len() < fewest {
            continue;
        }
        let level = elements.iter().map(|(_, level)| *level).max().unwrap_or(0);
        let mut found: Vec<(StoredMod, usize)> = elements
            .iter()
            .filter_map(|(id, _)| {
                let read = || parse_box(source, ElementRef::wrap(html.tree.get(*id)?)?, base);
                parsed.entry(*id).or_insert_with(read).clone()
            })
            .collect();
        // (Beside the mods there may be a bare link, which is none of them. Fewer
        // than usual have to look like mods, or any link would do.)
        let rich = found.iter().filter(|(_, value)| *value > 1).count();
        if fewest < FEWEST_BOXES || (by_place && rich * 2 > found.len()) {
            found.retain(|(_, value)| *value > 1);
        }
        let mut urls = HashSet::new();
        let mut worth = 0;
        let mods: Vec<StoredMod> = found
            .into_iter()
            .filter_map(|(own, value)| {
                urls.insert(own.item.page_url.clone()).then(|| worth += value)?;
                Some(own)
            })
            .collect();
        // (Of two that hold the same, the outer one has more in it.)
        if mods.len() >= fewest && (worth, level) > (best.0, best.1) {
            best = (worth, level, mods);
        }
    }
    best.2
}

/// One box, and how much it looks like that of a mod.
fn parse_box(source: &str, element: ElementRef, base: &Url) -> Option<(StoredMod, usize)> {
    let links: Vec<(ElementRef, Url)> = std::iter::once(element)
        .filter(|own| own.value().name() == "a")
        .chain(element.select(&css("a[href]")))
        .filter_map(|link| Some((link, link_of(base, link)?)))
        .filter(|(_, url)| leads_to_one(url, base))
        .collect();
    let heading = element
        .select(&css("h1, h2, h3, h4, h5, h6, [itemprop=name]"))
        .find(|heading| !text(*heading).is_empty());
    let inside = |outer: ElementRef, inner: ElementRef| {
        outer.id() == inner.id() || inner.ancestors().any(|above| above.id() == outer.id())
    };
    let (title, url) = match heading {
        Some(heading) => {
            let own = links
                .iter()
                .find(|(link, _)| inside(heading, *link) || inside(*link, heading));
            (text(heading), &own.or(links.first())?.1)
        }
        None => {
            let (link, url) = links
                .iter()
                .max_by_key(|(link, _)| text(*link).chars().count())?;
            let title = Some(text(*link))
                .filter(|title| title.chars().count() > 2)
                .or_else(|| link.attr("title").map(words))
                .or_else(|| {
                    let picture = link.select(&css("img[alt]")).next()?;
                    picture.attr("alt").map(words)
                })?;
            (title, url)
        }
    };
    if !(2..=200).contains(&title.chars().count()) {
        return None;
    }
    let has_heading = heading.is_some();
    let mut own = StoredMod::new(ModKey::new(source, url.as_str()), title);
    own.thumbnail = pictures(element, base).into_iter().next();
    let worth = 1 + 2 * usize::from(has_heading) + 2 * usize::from(own.thumbnail.is_some());
    if let Some(name) = file_name_of(url) {
        own.files.push(file_at(url.as_str(), name));
    } else {
        own.has_page = true;
    }
    let item = &mut own.item;
    item.version = one(element, r#"[itemprop="softwareVersion"], [class*="version"]"#)
        .and_then(|text| split_version(&text).0)
        .or_else(|| split_version(&item.title).0);
    item.author = one(
        element,
        r#"[rel~="author"], [itemprop="author"], [class*="author"]"#,
    )
    .map(|name| name.trim_start_matches("by ").trim_start_matches("By ").to_owned())
    .filter(|name| name.chars().count() <= 60)
    .unwrap_or_default();
    item.updated_at = day_in(element);
    item.file_size_bytes =
        one(element, r#"[itemprop="fileSize"], [class*="size"]"#).and_then(|text| parse_size(&text));
    item.categories = element
        .select(&css(r#"[rel~="category"], [class*="categor"] a"#))
        .map(text)
        .collect();
    item.tags = element.select(&css(r#"[rel="tag"]"#)).map(text).collect();
    item.summary = one(
        element,
        r#"[itemprop="description"], [class*="desc"], [class*="excerpt"], [class*="summary"], p"#,
    )
    .filter(|summary| *summary != item.title)
    .map(|summary| shorten(&summary, 240))
    .unwrap_or_default();
    item.page_url = Some(url.to_string());
    Some((own, worth))
}

fn day_in(element: ElementRef) -> Option<String> {
    element
        .select(&css("time"))
        .find_map(|time| parse_day(time.attr("datetime").unwrap_or(&text(time))))
}

/// A page that is only links to files, such as the index of a folder.
fn lone_files(source: &str, html: &Html, base: &Url) -> Vec<StoredMod> {
    files_in(html.root_element(), base)
        .into_iter()
        .map(|file| {
            let title = Some(file.variant.replace(['-', '_'], " "))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| file.name.clone());
            // (All versions of a file are one mod.)
            let mut own = StoredMod::new(ModKey::new(source, &title), title);
            own.item.page_url = Some(base.to_string());
            own.files.push(file);
            own
        })
        .fold(Vec::<StoredMod>::new(), |mut mods, own| {
            match mods.iter_mut().find(|other| other.item.key == own.item.key) {
                Some(other) => other.files.extend(own.files),
                None => mods.push(own),
            }
            mods
        })
}

/// The number of a page of a list, as `?page=2`, `/page/2/`, `/pagenum/2/` or `/page-2`.
fn page_number(url: &Url) -> Option<u32> {
    let asked = url
        .query_pairs()
        .find(|(name, _)| PAGE_NAMES.contains(&name.as_ref()))
        .and_then(|(_, value)| value.parse().ok());
    let parts: Vec<&str> = url.path().split('/').collect();
    asked
        .or_else(|| {
            let mut pairs = parts.windows(2).filter(|pair| PATH_PAGE_NAMES.contains(&pair[0]));
            pairs.find_map(|pair| pair[1].parse().ok())
        })
        .or_else(|| parts.iter().find_map(|part| part.strip_prefix("page-")?.parse().ok()))
}

/// The path of a list without the number of its page. (Decoded: the same list is linked with `%3A`, `%3a` and `:`.)
fn list_path(url: &Url) -> String {
    let mut path = String::new();
    let mut parts = url.path().split('/').filter(|part| !part.is_empty()).peekable();
    let is_number = |text: &str| text.parse::<u32>().is_ok();
    while let Some(part) = parts.next() {
        if PATH_PAGE_NAMES.contains(&part) && parts.peek().is_some_and(|next| is_number(next)) {
            parts.next();
        } else if !part.strip_prefix("page-").is_some_and(is_number) {
            path.push('/');
            path.push_str(&percent_decoded(part));
        }
    }
    path
}

/// The address of another page of a list whose path says the number, or would say it.
fn with_page_in_path(here: &Url, number: u32) -> Option<Url> {
    if here.query_pairs().any(|(name, _)| PAGE_NAMES.contains(&name.as_ref())) {
        return None;
    }
    let mut parts: Vec<String> = here.path().split('/').map(str::to_owned).collect();
    let named = parts
        .windows(2)
        .position(|pair| PATH_PAGE_NAMES.contains(&pair[0].as_str()) && pair[1].parse::<u32>().is_ok());
    if let Some(at) = named {
        parts[at + 1] = number.to_string();
    } else if parts.iter().any(|part| part == "jsf") {
        // JetEngine's filters in the path: its first page has no number.
        while parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        parts.extend(["pagenum".to_owned(), number.to_string(), String::new()]);
    } else {
        return None;
    }
    let mut url = here.clone();
    url.set_path(&parts.join("/"));
    Some(url)
}

fn is_later_page(url: &Url) -> bool {
    page_number(url).is_some_and(|number| number > 1)
}

fn next_page(html: &Html, base: &Url, here: &Url) -> Option<String> {
    let own_number = page_number(here);
    // (Never back: a list would be read in circles.)
    let good = |url: &Url| {
        url.host_str() == here.host_str()
            && url != here
            && page_number(url).is_none_or(|number| number > own_number.unwrap_or(1))
    };
    let own_path = list_path(here);
    let marked: Vec<Url> = html
        .select(&css(r#"link[rel="next"][href], a[rel~="next"][href], a.next[href], .next a[href]"#))
        .filter_map(|link| link_of(base, link))
        .filter(good)
        .collect();
    if let Some(url) = marked.iter().find(|url| list_path(url) == own_path) {
        return Some(url.to_string());
    }
    let label_of = |element: ElementRef| {
        Some(text(element))
            .filter(|label| !label.is_empty())
            .or_else(|| element.attr("aria-label").map(words))
            .or_else(|| element.attr("title").map(words))
            .unwrap_or_default()
            .to_lowercase()
    };
    let all: Vec<(String, Url)> = html
        .select(&css("a[href]"))
        .filter_map(|link| Some((label_of(link), link_of(base, link)?)))
        .filter(|(_, url)| url.host_str() == here.host_str())
        .collect();
    let numbers: Vec<(u32, &Url)> = all
        .iter()
        .filter_map(|(label, url)| Some((label.parse().ok()?, url)))
        .filter(|(number, _)| (1..10_000).contains(number))
        .collect();
    let has = |number: u32| numbers.iter().any(|(own, _)| *own == number);
    let current = own_number
        .or_else(|| {
            html.select(&css("[aria-current], .current, .active, .is-active, .selected"))
                .find_map(|own| text(own).parse().ok())
        })
        // (With every number a link, an address without a question is the first page.)
        .or_else(|| (has(1) && here.query().is_none()).then_some(1))
        // "1 2 3": the one that is no link.
        .or_else(|| (1..10_000).find(|number| !has(*number)))
        .unwrap_or(1);
    let after = current.saturating_add(1);

    // An address that says its number is surer than what stands on the link.
    let same_list = all
        .iter()
        .find(|(_, url)| page_number(url) == Some(after) && list_path(url) == own_path);
    if let Some((_, url)) = same_list {
        return Some(url.to_string());
    }
    // (Only now: WordPress marks the next page of its own list, without the order and the filters of the one shown.
    // After the last page of a list of JetEngine it would go on in that other one.)
    let in_filters = here.path().contains("/pagenum/");
    if let Some(url) = marked.first().filter(|_| !in_filters) {
        return Some(url.to_string());
    }
    let arrows = [
        "next", "next page", "go to next page", "next →", "next »", "next ›", "›", "»", "→", ">",
        "load more", "show more", "more mods", "older posts",
    ];
    let arrow = all
        .iter()
        .find(|(label, url)| arrows.contains(&label.as_str()) && good(url));
    if let Some((_, url)) = arrow {
        return Some(url.to_string());
    }
    if let Some((_, url)) = numbers.iter().find(|(number, url)| *number == after && good(url)) {
        return Some(url.to_string());
    }

    // Buttons without an address: the name this address has for it is tried, else
    // the usual one. A site that does not know it gives the same list again, and
    // there the reading ends.
    let no_address = |to: &str| to.trim().starts_with('#') || to.trim().starts_with("javascript:");
    let more = html
        .select(&css("button, [role=button], a"))
        .filter(|own| own.attr("href").is_none_or(no_address))
        .filter(|own| own.attr("disabled").is_none() && own.attr("aria-disabled") != Some("true"))
        .map(label_of)
        .any(|label| {
            ["load more", "show more", "more mods", "next page", "go to next page"]
                .contains(&label.as_str())
                || label.parse() == Ok(after)
        });
    more.then(|| {
        if let Some(url) = with_page_in_path(here, after) {
            return url.into();
        }
        let kept: Vec<(String, String)> = here
            .query_pairs()
            .filter(|(name, _)| !PAGE_NAMES.contains(&name.as_ref()))
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        let name = here
            .query_pairs()
            .find_map(|(name, _)| PAGE_NAMES.iter().find(|own| **own == name).copied())
            .unwrap_or("page");
        let mut url = here.clone();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(kept)
            .append_pair(name, &after.to_string());
        url.into()
    })
}

// ------------------------------------------------------------- one mod's page --

/// Files and pictures in a part of a page.
pub struct Part {
    pub files: Vec<ModFile>,
    pub pictures: Vec<String>,
}

pub fn parse_part(base: &Url, html: &str) -> Part {
    let html = Html::parse_fragment(html);
    Part {
        files: files_in(html.root_element(), base),
        pictures: pictures(html.root_element(), base),
    }
}

/// Adds what a mod's own page tells to what the list told.
pub fn read_detail(own: &mut StoredMod, page: &Page) -> Result<(), FetchError> {
    let html = Html::parse_document(&page.body);
    let base = base_of(&html, &page.url);
    let root = html.root_element();
    let own_text = without_other_articles(&html);
    let own_root = own_text.root_element();
    let meta = |name: &str| {
        let selector = format!(r#"meta[property="{name}"][content], meta[name="{name}"][content]"#);
        let meta = html.select(&css(&selector)).next()?;
        Some(words(meta.attr("content")?)).filter(|text| !text.is_empty())
    };

    let described = described(&html);
    let node = described
        .iter()
        .find(|(kind, _)| is_software(kind))
        .or_else(|| {
            let kinds = ["Product", "CreativeWork", "Article", "BlogPosting", "NewsArticle"];
            described.iter().find(|(kind, _)| kinds.contains(&kind.as_str()))
        });
    let (categories, tags) = (own.item.categories.clone(), own.item.tags.clone());
    own.files.clear();
    if let Some((_, value)) = node {
        fill_from_ld(own, &base, value);
    }
    if !categories.is_empty() {
        own.item.categories = categories;
    }
    own.item.tags.extend(tags);

    // What the page is about: its text, its pictures and its files.
    let about = [
        r#"[itemprop="description"]"#,
        "article",
        "main",
        r#"[class*="content"]"#,
        "body",
    ]
    .iter()
    .find_map(|selector| {
        own_root
            .select(&css(selector))
            .filter(|part| !is_page_part(*part))
            .max_by_key(|part| text(*part).len())
            .filter(|part| text(*part).len() > 40)
    });
    if let Some(about) = about {
        let inner = about.inner_html();
        let short = inner.get(..MOST_TEXT).unwrap_or(&inner);
        own.description_html = describe(&format!("<div>{short}</div>"));
    } else if let Some(text) = meta("og:description").or_else(|| meta("description")) {
        own.description_html = describe(&text);
    }
    let main = own_root
        .select(&css("main, article"))
        .max_by_key(|part| text(*part).len())
        .unwrap_or(own_root);
    let found = pictures(main, &base);
    if !found.is_empty() {
        own.screenshots = found;
    }
    let shared = meta("og:image").or_else(|| meta("twitter:image"));
    if let Some(url) = shared.and_then(|url| web_url(&base, &url)) {
        if own.thumbnail.is_none() {
            own.thumbnail = Some(url.clone());
        }
        if own.screenshots.is_empty() {
            own.screenshots.push(url);
        }
    }

    let item = &mut own.item;
    if item.author.is_empty() {
        item.author = meta("author")
            .or_else(|| one(main, r#"[rel~="author"], [itemprop="author"]"#))
            .filter(|name| name.chars().count() <= 60)
            .unwrap_or_default();
    }
    if item.summary.is_empty() {
        let text = meta("og:description").or_else(|| meta("description"));
        item.summary = shorten(&text.unwrap_or_else(|| plain(&own.description_html)), 240);
    }
    if item.license.is_none() {
        item.license = one(root, r#"[rel~="license"]"#);
    }
    let day = meta("article:modified_time").and_then(|text| parse_day(&text));
    item.updated_at = day.or_else(|| day_in(main)).or(item.updated_at.take());
    let version = one(main, r#"[itemprop="softwareVersion"]"#)
        .or_else(|| one(root, "h1"))
        .and_then(|text| split_version(&text).0);

    for file in files_in(root, &base) {
        if !own.files.iter().any(|other| other.id == file.id) {
            own.files.push(file);
        }
    }
    if own.files.is_empty() {
        own.files = files_behind(&html, page.url.as_str());
    }
    for file in &mut own.files {
        file.version = file.version.take().or_else(|| version.clone());
        // Of one file, the page's hash can only be its own. (With more of them nobody knows which.)
        if file.sha256.is_none() && file.name.is_empty() {
            file.sha256 = only_sha256_in(&page.body);
        }
    }
    own.item.version = version.or(own.item.version.take());
    Ok(())
}

/// The page without the articles that are not about its mod: beside the one with
/// the title, or the title itself, they are cards of other mods or comments.
fn without_other_articles(html: &Html) -> Html {
    let mut own = html.clone();
    let titled = |part: ElementRef| part.select(&css("h1")).next().is_some();
    let articles: Vec<ElementRef> = html.select(&css("article")).collect();
    let known = articles.iter().any(|article| titled(*article))
        || articles.len() > 1 && html.select(&css("main")).any(titled);
    if known {
        let inside = |article: &ElementRef| {
            let above = article.ancestors().filter_map(ElementRef::wrap);
            above.filter(|above| above.value().name() == "article").any(titled)
        };
        for other in articles.iter().filter(|article| !titled(**article) && !inside(article)) {
            if let Some(mut node) = own.tree.get_mut(other.id()) {
                node.detach();
            }
        }
    }
    own
}

/// The SHA-256 of a text that has one, however often.
fn only_sha256_in(text: &str) -> Option<String> {
    let text = text.to_ascii_lowercase();
    let hash = sha256_in(&text)?;
    sha256_in(&text.replace(&hash, " ")).is_none().then_some(hash)
}

/// The links to files in a part of a page, with the size and the SHA-256 that
/// stand beside them.
fn files_in(part: ElementRef, base: &Url) -> Vec<ModFile> {
    let mut files: Vec<ModFile> = Vec::new();
    for link in part.select(&css("a[href]")) {
        let Some(url) = link_of(base, link) else {
            continue;
        };
        let named = link
            .attr("download")
            .map(str::trim)
            .filter(|name| is_mod_file(name))
            .map(str::to_owned);
        let Some(name) = file_name_of(&url).or(named) else {
            continue;
        };
        if files.iter().any(|file| file.id == short_hash(url.as_str())) {
            continue;
        }
        let mut file = file_at(url.as_str(), name);
        let row = row_of(link, &|row| {
            row.select(&css("a[href]"))
                .filter_map(|other| file_name_of(&link_of(base, other)?).map(|_| other.attr("href")))
                .collect::<HashSet<_>>()
                .len()
                <= 1
        });
        fill_from_row(&mut file, row);
        files.push(file);
    }
    files
}

/// The largest box around `element` that is still about it alone.
fn row_of<'a>(element: ElementRef<'a>, alone: &dyn Fn(ElementRef<'a>) -> bool) -> ElementRef<'a> {
    element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .take(6)
        .take_while(|above| !matches!(above.value().name(), "body" | "main" | "article"))
        .take_while(|above| alone(*above))
        .last()
        .unwrap_or(element)
}

fn fill_from_row(file: &mut ModFile, row: ElementRef) {
    file.sha256 = sha256_in(&row.html());
    let (size, rest) = split_sizes(&text(row).replace(&file.name, " "));
    if file.version.is_none() {
        file.version = split_version(&rest).0;
    }
    file.size_bytes = size;
    file.date = day_in(row);
}

/// The first size in `text` ("512.5 KiB", "12MB"), and the text without any: a
/// size is no version.
fn split_sizes(text: &str) -> (Option<u64>, String) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let size_of = |words: &[&str]| parse_size(words.join(" ").trim_matches(['(', ')', '[', ']', ',']));
    let (mut size, mut rest, mut at) = (None, Vec::new(), 0);
    while at < words.len() {
        let found = [2, 1].into_iter().find_map(|many| Some((many, size_of(words.get(at..at + many)?)?)));
        if let Some((many, bytes)) = found {
            size = size.or(Some(bytes));
            at += many;
        } else {
            rest.push(words[at]);
            at += 1;
        }
    }
    (size, rest.join(" "))
}

/// The files of a page that gives them only through a button, a check or an
/// account: known by the names it shows, or one without a name. Of several names
/// only those with a button or a hash of their own are files to choose from. The
/// others are what is in the download, and all of them lead to this one page.
fn files_behind(html: &Html, page: &str) -> Vec<ModFile> {
    let behind = |name: String, native: &str| ModFile {
        id: short_hash(native),
        delivery: Delivery::Page {
            url: page.to_owned(),
        },
        ..file_at("", name)
    };
    let mut files: Vec<ModFile> = Vec::new();
    let mut offered = HashSet::new();
    let names = |element: ElementRef| -> Vec<String> {
        element
            .text()
            .map(words)
            .filter(|text| text.len() < 160 && is_mod_file(text))
            .collect()
    };
    for node in html.root_element().descendants() {
        let Some(own) = node.value().as_text().map(|text| words(text)) else {
            continue;
        };
        if own.len() >= 160 || !is_mod_file(&own) || files.iter().any(|file| file.name == own) {
            continue;
        }
        let Some(around) = node.parent().and_then(ElementRef::wrap) else {
            continue;
        };
        let mut file = behind(own.clone(), &own);
        let row = row_of(around, &|row| names(row).iter().all(|name| *name == own));
        fill_from_row(&mut file, row);
        if file.sha256.is_some() || offers_download(row) {
            offered.insert(file.id.clone());
        }
        files.push(file);
    }
    if files.len() > 1 {
        files.retain(|file| offered.contains(&file.id));
        if files.is_empty() {
            files.push(behind(String::new(), page));
        }
    }
    if files.is_empty() && (gated(html) || offers_download(html.root_element())) {
        files.push(behind(String::new(), page));
    }
    files
}

/// The page has a check for people on it.
fn gated(html: &Html) -> bool {
    let signs = concat!(
        ".cf-turnstile, .g-recaptcha, .h-captcha, [data-sitekey], ",
        r#"iframe[src*="captcha"], iframe[src*="challenges."]"#
    );
    html.select(&css(signs)).next().is_some()
}

fn offers_download(part: ElementRef) -> bool {
    let words = [
        "download", "télécharger", "descargar", "herunterladen", "scarica", "baixar", "pobierz",
        "скачать", "indir", "下载", "下載", "ダウンロード", "다운로드", "تحميل", "تنزيل",
    ];
    part.select(&css("a, button, input[type=submit]")).any(|button| {
        let label = format!("{} {}", text(button), button.attr("value").unwrap_or_default());
        let label = label.to_lowercase();
        label.chars().count() < 80 && words.iter().any(|word| label.contains(word))
    })
}

/// The largest picture of a `srcset`. An address in it may have commas of its
/// own; only one at its end, or after its size, ends it.
fn largest_of(set: &str) -> Option<&str> {
    let between = |c: char| c.is_whitespace() || c == ',';
    let mut best: Option<(f32, &str)> = None;
    let mut rest = set.trim_start_matches(between);
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        let url = word.trim_end_matches(',');
        let (size, after) = if url.len() < word.len() {
            ("", after)
        } else {
            after.split_once(',').unwrap_or((after, ""))
        };
        let size = size.trim().trim_end_matches(['w', 'x', 'h']).parse().unwrap_or(1.0);
        if best.is_none_or(|(most, _)| size > most) {
            best = Some((size, url));
        }
        rest = after.trim_start_matches(between);
    }
    best.map(|(_, url)| url)
}

/// An address of a picture that can be shown and is one of the mod's: no
/// drawing (SVG), no icon and nothing that only holds the place of another.
fn picture_at(base: &Url, address: &str) -> Option<String> {
    let url = Url::parse(&web_url(base, address)?).ok()?;
    let path = url.path().to_ascii_lowercase();
    let file = path.rsplit('/').next().unwrap_or_default();
    let stem = file.split('.').next().unwrap_or_default();
    let icons = ["avatar", "avatars", "gravatar", "logo", "icon", "icons", "emoji", "spinner"];
    let is_icon = path
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| icons.contains(&word));
    let holds_place = file.contains("placeholder")
        || ["blank", "spacer", "pixel", "transparent", "loading", "loader", "lazy"].contains(&stem);
    let gravatar = url.host_str().is_some_and(|host| host.contains("gravatar"));
    let good = !is_icon && !holds_place && !gravatar && !file.ends_with(".svg");
    good.then(|| url.into())
}

/// Where an `img` has its picture. (Those that come late have their address
/// elsewhere at first, and something else in its place.)
fn picture_of(image: ElementRef, base: &Url) -> Option<String> {
    let late = ["data-src", "data-lazy-src", "data-lazy", "data-original"]
        .iter()
        .filter_map(|name| image.attr(name))
        // (`data-lazy="true"` is no address.)
        .filter(|value| value.contains(['/', '.']));
    let late_sets = ["data-srcset", "data-lazy-srcset"]
        .iter()
        .filter_map(|name| largest_of(image.attr(name)?));
    let sources: Vec<&str> = image
        .parent()
        .and_then(ElementRef::wrap)
        .filter(|parent| parent.value().name() == "picture")
        .into_iter()
        .flat_map(|picture| picture.children().filter_map(ElementRef::wrap))
        .map(|own| own.value())
        .filter(|own| own.name() == "source")
        .filter_map(|own| largest_of(own.attr("data-srcset").or(own.attr("srcset"))?))
        .collect();
    late.chain(late_sets)
        .chain(image.attr("src"))
        .chain(image.attr("srcset").and_then(largest_of))
        .chain(sources)
        .find_map(|address| picture_at(base, address))
}

/// Pictures that are no `img`: behind a box, or for browsers without scripts.
fn other_pictures(part: ElementRef, base: &Url) -> Vec<String> {
    let mut found = Vec::new();
    let behind = "[data-bg], [data-background], [data-background-image], [style*=background]";
    for own in std::iter::once(part).chain(part.select(&css(behind))) {
        let late = ["data-bg", "data-background", "data-background-image"]
            .iter()
            .find_map(|name| own.attr(name));
        let style = own.attr("style").filter(|style| style.contains("background"));
        let Some(value) = late.or(style) else {
            continue;
        };
        let address = match value.split_once("url(") {
            Some((_, rest)) => rest.split(')').next().unwrap_or_default(),
            None if late.is_some() && value.contains(['/', '.']) => value,
            None => continue,
        };
        found.extend(picture_at(base, address.trim().trim_matches(['"', '\''])));
    }
    for own in part.select(&css("noscript")) {
        let inner: String = own.text().collect();
        let inner = Html::parse_fragment(&inner);
        let images = inner.select(&css("img")).filter_map(|image| picture_of(image, base)).collect::<Vec<_>>();
        found.extend(images);
    }
    found
}

/// The pictures of a part of a page, without its icons.
fn pictures(part: ElementRef, base: &Url) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for image in part.select(&css("img")) {
        let small = ["width", "height"].iter().any(|side| {
            let size: Option<f32> = image.attr(side).and_then(|size| size.parse().ok());
            size.is_some_and(|size| size < 90.0)
        });
        let look = image.attr("class").unwrap_or_default().to_lowercase();
        let no_picture = ["avatar", "logo", "icon", "emoji", "gravatar", "pixel", "spinner"];
        if small || no_picture.iter().any(|word| look.contains(word)) {
            continue;
        }
        if let Some(url) = picture_of(image, base)
            && !found.contains(&url)
        {
            found.push(url);
        }
    }
    if found.is_empty() {
        found = other_pictures(part, base);
    }
    // A link around a small picture leads to the large one.
    for link in part.select(&css("a[href]")) {
        let Some(url) = link_of(base, link) else {
            continue;
        };
        let path = url.path().to_ascii_lowercase();
        let ends = [".png", ".jpg", ".jpeg", ".webp", ".avif", ".gif"];
        if !ends.iter().any(|end| path.ends_with(end)) {
            continue;
        }
        let small = link
            .select(&css("img"))
            .find_map(|image| picture_of(image, base));
        let large = url.to_string();
        if let Some(at) = small.and_then(|small| found.iter().position(|own| *own == small)) {
            found[at] = large;
        }
    }
    let mut seen = HashSet::new();
    found.retain(|url| seen.insert(url.clone()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marketplace::adapters::finish;

    const SOURCE: &str = "0123456789abcdef";

    fn page(url: &str, body: &str) -> Page {
        Page {
            url: Url::parse(url).unwrap(),
            body: body.into(),
            total_pages: None,
        }
    }

    fn list(body: &str) -> Result<Listing, FetchError> {
        parse_list(SOURCE, &page("https://example.com/mods/", body))
    }

    fn cards(count: usize) -> String {
        (1..=count)
            .map(|n| {
                format!(
                    r#"<div class="cell"><article class="card new"><a href="/mods/{n}-camp"><img data-src="/img/{n}.webp" src="data:x"></a>
                    <header><h3><a href="/mods/{n}-camp">Camp {n} v1.{n}</a></h3></header><span class="card-author">By Someone {n}</span>
                    <time datetime="2026-12-0{n}T10:00:00Z">x</time><p>Tent number {n}.</p>
                    <a href="/category/scripts" rel="category tag">Scripts</a><span class="file-size">1{n} KB</span></article></div>"#
                )
            })
            .collect()
    }

    #[test]
    fn boxes_that_look_alike_are_mods() {
        let html = format!(
            r#"<title>Mods of Example</title><header><a href="/a" class="m">A</a><a href="/b" class="m">B</a><a href="/c" class="m">C</a><a href="/d" class="m">D</a></header>
            <main>{}<nav><span>1</span><a href="/mods/page/2/">2</a><a href="/mods/page/3/">3</a></nav></main>
            <footer><li><a href="/x">X</a></li><li><a href="/y">Y</a></li><li><a href="/z">Z</a></li><li><a href="/w">W</a></li></footer>"#,
            cards(3)
        );
        let list = list(&html).unwrap();
        assert_eq!(list.name.as_deref(), Some("Mods of Example"));
        assert_eq!(list.mods.len(), 3);
        let own = &list.mods[1];
        assert_eq!(own.item.title, "Camp 2 v1.2");
        assert_eq!(own.item.version.as_deref(), Some("1.2"));
        assert_eq!(own.item.author, "Someone 2");
        assert_eq!(own.item.updated_at.as_deref(), Some("2026-12-02"));
        assert_eq!(own.item.summary, "Tent number 2.");
        assert_eq!(own.item.categories, ["Scripts"]);
        assert_eq!(own.item.file_size_bytes, Some(12 * 1024));
        assert_eq!(
            own.item.page_url.as_deref(),
            Some("https://example.com/mods/2-camp")
        );
        assert_eq!(own.thumbnail.as_deref(), Some("https://example.com/img/2.webp"));
        assert!(own.has_page);
        assert_eq!(list.next.as_deref(), Some("https://example.com/mods/page/2/"));
        assert!(!list.complete);
    }

    #[test]
    fn what_a_page_says_of_itself_is_exact() {
        let html = format!(
            r#"<script type="application/ld+json">{{"@type":"CollectionPage","hasPart":[
            {{"@type":"SoftwareApplication","name":"Camp 1","url":"/mods/1-camp","softwareVersion":"3.0","softwareRequirements":"A script loader","fileSize":"2048 Bytes",
              "author":{{"@type":"Person","name":"Exact"}},"applicationSubCategory":"Mods / Weapons","aggregateRating":{{"ratingValue":"4","bestRating":"5"}}}},
            {{"@type":"SoftwareApplication","name":"Hidden","downloadUrl":"/files/hidden-2.0.zip"}}]}}</script>
            <main>{}</main><link rel="next" href="?page=2">"#,
            cards(4)
        );
        let list = list(&html).unwrap();
        // The two that are described, and the three others that are shown.
        assert_eq!(list.mods.len(), 5);
        let own = &list.mods[0];
        assert_eq!(own.item.title, "Camp 1");
        assert_eq!(own.item.version.as_deref(), Some("3.0"));
        assert_eq!(own.item.author, "Exact");
        assert_eq!(own.requirements, ["A script loader"]);
        assert_eq!(own.item.rating, Some(8.0));
        assert_eq!(own.item.file_size_bytes, Some(2048));
        assert!(own.item.categories.contains(&"Weapons".to_owned()));
        // The picture is from its box.
        assert!(own.thumbnail.is_some());
        assert_eq!(list.mods[1].files[0].version.as_deref(), Some("2.0"));
        assert_eq!(list.next.as_deref(), Some("https://example.com/mods/?page=2"));
    }

    #[test]
    fn cards_with_classes_of_their_own_are_all_found_with_their_pictures() {
        // As WordPress writes them: each has its number and its category.
        let kinds = ["cars", "cars", "maps", "cars", "scripts", "maps", "tools"];
        let cards: String = (0..14)
            .map(|n| {
                format!(
                    r#"<article class="category-{} hentry post-{n} type-mod"><img src="data:x" data-lazy-src="/img/{n}.jpg"><h2 class="entry-title"><a href="/mods/m{n}">Mod {n}</a></h2></article>"#,
                    kinds[n % 7]
                )
            })
            .collect();
        let rules = r#"<article><a href="/rules">Rules</a></article>"#;
        let list = list(&format!(r#"<main><div class="grid">{cards}{rules}</div></main>"#)).unwrap();
        assert_eq!(list.mods.len(), 14);
        assert!(list.mods.iter().all(|own| own.thumbnail.is_some()));
    }

    #[test]
    fn the_next_page_is_found_however_it_is_linked() {
        let list = "https://example.com/mods";
        let at = |n: u32| format!("{list}?page={n}");
        let link = |n: u32| format!(r#"<a href="/mods?page={n}">{n}</a>"#);
        let is = |here: &str, body: &str, next: Option<String>| {
            let url = Url::parse(here).unwrap();
            let found = next_page(&Html::parse_document(body), &url, &url);
            assert_eq!(found, next, "{here}: {body}");
        };
        // Every number is a link, also that of the page itself.
        let all: String = (1..=7).map(link).collect();
        is(list, &all, Some(at(2)));
        is(&at(6), &all, Some(at(7)));
        is(&at(7), &all, None);
        // Numbers are left out.
        let some = format!("{}…{}<b>5</b>{}…{}", link(1), link(4), link(6), link(9));
        is(&at(5), &some, Some(at(6)));
        // The arrow to the last page is not the next one.
        is(list, r#"<a href="?page=9">»</a><a href="?page=2">2</a>"#, Some(at(2)));
        // Only pictures, only a way back.
        is(list, r#"<a href="?page=2" aria-label="Next page"><svg></svg></a>"#, Some(at(2)));
        is(&at(7), r#"<a class="next" href="?page=1">Start</a><a href="?page=6">6</a>"#, None);
        // The address counts mods, not pages.
        let skip = r#"<a href="?skip=0">1</a><b class="active">2</b><a href="?skip=24">3</a>"#;
        is("https://example.com/mods?skip=12", skip, Some(format!("{list}?skip=24")));
        let last = r#"<a href="?skip=0">1</a><a href="?skip=12">2</a><b>3</b>"#;
        is("https://example.com/mods?skip=24", last, None);
        // Paths, and other lists on the same page.
        let paths = r#"<a href="/news/page/3/">3</a><a href="/mods/page/3/">3</a>"#;
        let third = "https://example.com/mods/page/3/".to_owned();
        is("https://example.com/mods/page/2/", paths, Some(third));
        // Buttons without an address.
        let more = "<button>Load more</button>";
        is("https://example.com/mods?sort=new", more, Some(format!("{list}?sort=new&page=2")));
        let buttons = "<button>1</button><button>2</button><button>3</button>";
        is(&at(2), buttons, Some(at(3)));
        is(&at(3), buttons, None);
        is(list, "<button disabled>Load more</button><button>Next</button>", None);
        // A list of JetEngine, by its links and by buttons.
        let jet = |n: u32| format!("{list}?jsf=jet-engine%3Aarchive&pagenum={n}");
        let links = format!(r#"<a href="{}">1</a><a href="{}">2</a><a href="{}">3</a>"#, jet(1), jet(2), jet(3));
        is(list, &links, Some(jet(2)));
        is(&jet(2), &links, Some(jet(3)));
        is(&jet(3), &links, None);
        is(&jet(2), buttons, Some(jet(3)));
        is(&jet(3), buttons, None);
        is(&format!("{list}?paged=2"), buttons, Some(format!("{list}?paged=3")));
        is("https://example.com/mods/page/2/", buttons, Some("https://example.com/mods/page/3/".to_owned()));
    }

    #[test]
    fn a_list_of_jetengine_with_its_filters_in_the_path_is_read_on() {
        let list = "https://example.com/de/mods/jsf/jet-engine%3aarchive/sort/orderby%3adate%3border%3adesc/";
        let at = |n: u32| format!("{list}pagenum/{n}/");
        let next = |here: &str, body: &str| {
            let url = Url::parse(here).unwrap();
            next_page(&Html::parse_document(body), &url, &url)
        };
        // WordPress marks the next page of its own list, which has another order.
        let wordpress = |n: u32| format!(r#"<link rel="next" href="https://example.com/de/mods/page/{n}/">"#);
        let links: String = (1..=3).map(|n| format!(r#"<a href="{}">{n}</a>"#, at(n))).collect();
        assert_eq!(next(list, &(wordpress(2) + &links)), Some(at(2)));
        assert_eq!(next(&at(2), &(wordpress(3) + &links)), Some(at(3)));
        assert_eq!(next(&at(3), &links), None);
        assert_eq!(next(&at(3), &(wordpress(4) + &links)), None);
        // The same list, with its signs written in another way.
        let plain = at(2).replace("%3a", ":").replace("%3b", ";");
        let found = next(list, &(wordpress(2) + &format!(r#"<a href="{plain}">2</a>"#))).unwrap();
        assert!(found.ends_with("/pagenum/2/"), "{found}");
        // Never back, also by an arrow.
        assert_eq!(next(&at(3), &format!(r#"<a class="next" href="{}">Next</a>"#, at(2))), None);
        // Buttons without an address.
        let buttons = "<button>1</button><button>2</button><button>3</button>";
        assert_eq!(next(list, buttons), Some(at(2)));
        assert_eq!(next(&at(2), buttons), Some(at(3)));
        assert_eq!(next(&at(3), buttons), None);
        // Without links of its own, what WordPress marks is still followed.
        assert_eq!(next("https://example.com/de/mods/", &wordpress(2)).as_deref(), Some("https://example.com/de/mods/page/2/"));
        assert!(is_later_page(&Url::parse(&at(67)).unwrap()));
    }

    #[test]
    fn the_last_page_may_have_one_mod() {
        let card = r#"<main><article class="card"><h3><a href="/mods/last">Last</a></h3></article><p class="x"><a href="/rules">Rules</a></p></main>"#;
        let read = |url: &str| parse_list(SOURCE, &page(url, card));
        let list = read("https://example.com/mods?page=7").unwrap();
        assert_eq!(list.mods.len(), 1);
        assert_eq!(list.mods[0].item.title, "Last");
        assert!(list.next.is_none() && !list.complete);
        assert!(read("https://example.com/mods").is_err());
    }

    #[test]
    fn pictures_that_come_late_are_found() {
        let base = Url::parse("https://example.com/mods/").unwrap();
        let found = |html: &str| parse_part(&base, html).pictures;
        for (html, picture) in [
            (r#"<img src="/loading-spinner.gif" data-src="../a.jpg">"#, "/a.jpg"),
            (r#"<img src="/img/pixel.gif" data-lazy-src="/a.jpg">"#, "/a.jpg"),
            (r#"<img src="/a.jpg" data-lazy="true">"#, "/a.jpg"),
            (r#"<img src="/placeholder.png" data-srcset="/s.jpg 300w, /l.jpg 900w, /m.jpg 600w">"#, "/l.jpg"),
            (r#"<img src="/drawing.svg" srcset="/one.webp, /two.webp 2x,">"#, "/two.webp"),
            // Addresses with commas.
            (r#"<img srcset="/w=300,q=75/a.jpg 300w, /w=900,q=75/a.jpg 900w">"#, "/w=900,q=75/a.jpg"),
            (r#"<picture><source data-srcset="/a.avif 1x"><img src="data:image/gif;base64,x"></picture>"#, "/a.avif"),
            (r#"<div style="color:red;background-image:url('/a.jpg')"></div>"#, "/a.jpg"),
            (r#"<div data-bg="/a.jpg"></div>"#, "/a.jpg"),
            (r#"<img src="data:x"><noscript><img src="/a.jpg"></noscript>"#, "/a.jpg"),
            // A mod's name is no icon.
            (r#"<img src="/silicon-coast.jpg">"#, "/silicon-coast.jpg"),
        ] {
            assert_eq!(found(html), [format!("https://example.com{picture}")], "{html}");
        }
        let none = r#"<img src="/img/icon.png"><img src="/placeholder.png"><img class="site-logo" src="/x.png">"#;
        assert!(found(none).is_empty());
    }

    #[test]
    fn a_described_picture_is_its_address_not_its_name() {
        let json = r#"{"image":[{"@type":"ImageObject","name":"View","url":"/a.jpg"}]}"#;
        let value: Value = serde_json::from_str(json).unwrap();
        let base = Url::parse("https://example.com/").unwrap();
        assert_eq!(ld_picture(&value, &base).as_deref(), Some("https://example.com/a.jpg"));
    }

    #[test]
    fn a_folder_of_files_is_a_list() {
        let hash = "ab".repeat(32);
        let html = format!(
            r#"<h1>Index of /mods</h1><pre><a href="../">..</a></pre><table>
            <tr><td><a href="camp-1.0.zip">camp-1.0.zip</a></td><td>12 KB</td></tr>
            <tr><td><a href="camp-1.1.zip">camp-1.1.zip</a></td><td>13 KB</td><td>{hash}</td></tr>
            <tr><td><a href="drive.asi">drive.asi</a></td></tr><tr><td><a href="notes.txt">notes</a></td></tr></table>"#
        );
        let mut list = list(&html).unwrap();
        list.mods.iter_mut().for_each(finish);
        let camp = list.mods.iter().find(|own| own.item.title == "camp").unwrap();
        assert_eq!(camp.item.version.as_deref(), Some("1.1"));
        assert_eq!(camp.files.len(), 2);
        assert_eq!(camp.files[0].sha256, Some(hash));
        assert_eq!(camp.files[0].size_bytes, Some(13 * 1024));
        assert_eq!(camp.files[1].sha256, None);
        assert!(list.mods.iter().any(|own| own.files[0].name == "drive.asi"));
    }

    #[test]
    fn a_page_without_mods_says_so() {
        assert!(matches!(list("<p>Hello</p>"), Err(FetchError::Format(_))));
        assert!(matches!(list(""), Err(FetchError::Format(_))));
        let check = r#"<p>Are you human?</p><div class="cf-turnstile" data-sitekey="x"></div>"#;
        assert!(matches!(list(check), Err(FetchError::Challenge)));
        // Cut anywhere, a page gives less and never fails otherwise.
        let whole = cards(4);
        for cut in (0..whole.len()).step_by(37) {
            let _ = list(&whole[..cut]);
        }
    }

    fn detail(body: &str) -> StoredMod {
        let mut own = StoredMod::new(ModKey::new(SOURCE, "x"), "Camp".into());
        own.item.categories = vec!["Scripts".into()];
        read_detail(&mut own, &page("https://example.com/mods/1-camp", body)).unwrap();
        finish(&mut own);
        own
    }

    #[test]
    fn a_mods_page_has_its_files_and_text() {
        let hash = "cd".repeat(32);
        let own = detail(&format!(
            r#"<meta property="og:image" content="/og.png"><meta property="article:modified_time" content="2026-12-20T00:00:00Z">
            <nav><p>Menu that is long enough to be taken for a text of the page by mistake</p></nav>
            <main><h1>Camp v2.1</h1><p>Put up a tent anywhere on the coast, and sleep.</p><script>bad()</script>
            <a href="/img/big.png"><img src="/img/small.png"></a><img src="/avatar/1.png"><img src="/i.png" width="16">
            <ul class="files"><li>Full, 2 MB <a href="/get/camp-2.1-full.zip">Get</a> <a href="https://check.example/file/{hash}">report</a></li>
            <li>Lite <a href="/get/camp-2.1-lite.7z">Get</a></li></ul></main>"#
        ));
        assert_eq!(own.item.version.as_deref(), Some("2.1"));
        assert_eq!(own.item.updated_at.as_deref(), Some("2026-12-20"));
        assert_eq!(own.item.categories, ["Scripts"]);
        assert!(own.description_html.contains("Put up a tent"));
        assert!(!own.description_html.contains("bad()") && !own.description_html.contains("Menu"));
        assert_eq!(own.screenshots, ["https://example.com/img/big.png"]);
        assert_eq!(own.files.len(), 2);
        let full = own.files.iter().find(|file| file.name.contains("full")).unwrap();
        assert_eq!(full.sha256, Some(hash));
        assert_eq!(full.size_bytes, Some(2 * 1024 * 1024));
        assert_eq!(full.variant, "camp full");
        let lite = own.files.iter().find(|file| file.name.contains("lite")).unwrap();
        assert_eq!(lite.sha256, None);
        assert!(own.files.iter().all(|file| file.latest));
    }

    #[test]
    fn a_download_behind_a_button_is_left_to_the_player() {
        let (one, two) = ("ab".repeat(32), "cd".repeat(32));
        let own = detail(&format!(
            r##"<main><h1>Camp</h1><ul><li><div><b>1.1 Full</b></div><span>camp_full.zip</span><i data-x="{one}"></i><a href="#">Download</a></li>
            <li><span>camp_lite.zip</span><i data-x="{two}"></i><a href="#">Download</a></li></ul><div class="g-recaptcha"></div></main>"##
        ));
        assert_eq!(own.files.len(), 2);
        let full = own.files.iter().find(|file| file.name == "camp_full.zip").unwrap();
        assert_eq!(full.sha256, Some(one));
        assert_eq!(full.version.as_deref(), Some("1.1"));
        let page = "https://example.com/mods/1-camp";
        assert_eq!(full.delivery, Delivery::Page { url: page.into() });

        // One without a name, but the page tells its hash.
        let own = detail(&format!("<main>SHA-256 {two} <button>Télécharger</button></main>"));
        assert_eq!(own.files.len(), 1);
        assert_eq!(own.files[0].name, "");
        assert_eq!(own.files[0].sha256, Some(two));
        // And a page that offers nothing.
        assert!(detail("<main>Only words about a tent</main>").files.is_empty());
    }

    /// The rows of an archive's contents, as a page shows them.
    fn contents() -> String {
        let rows = [
            ("leonida_collectibles_addon.asi", "512.5 KiB"),
            ("main.luau", "219.1 KiB"),
            ("ui.luau", "182.3KiB"),
            ("small.lua", "740 B"),
        ];
        rows.map(|(name, size)| format!("<li><span>{name}</span><span>{size}</span></li>")).concat()
    }

    #[test]
    fn what_is_in_an_archive_is_not_a_choice_of_files() {
        let page = "https://example.com/mods/1-camp";
        let contents = contents();
        // The page has one button for the whole of it.
        let own = detail(&format!(
            "<main><h1>Camp (v1.4.0)</h1><button>Download</button><ul>{contents}</ul></main>"
        ));
        assert_eq!(own.files.len(), 1);
        let file = &own.files[0];
        assert_eq!((file.name.as_str(), file.version.as_deref()), ("", Some("1.4.0")));
        assert_eq!((file.size_bytes, &file.sha256), (None, &None));
        assert_eq!(file.delivery, Delivery::Page { url: page.into() });

        // The archive with its own button or hash is the choice, by its name.
        let hash = "ab".repeat(32);
        for own_sign in [format!("<code>{hash}</code>"), "<a href='#'>Download</a>".into()] {
            let own = detail(&format!(
                "<main><h1>Camp (v1.4.0)</h1><div><b>Camp.zip</b><i>2.3 MiB</i>{own_sign}</div><ul>{contents}</ul></main>"
            ));
            assert_eq!(own.files.len(), 1, "{own_sign}");
            let file = &own.files[0];
            assert_eq!((file.name.as_str(), file.version.as_deref()), ("Camp.zip", Some("1.4.0")));
            assert_eq!(file.size_bytes, Some(2_411_724));
        }

        // Of several hashes nobody knows which is the download's.
        let other = "cd".repeat(32);
        let own = detail(&format!("<main>{hash} {other} <button>Download</button><ul>{contents}</ul></main>"));
        assert_eq!((own.files.len(), &own.files[0].sha256), (1, &None));
    }

    #[test]
    fn a_size_is_not_a_version() {
        assert_eq!(split_sizes("512.5 KiB"), (Some(524_800), String::new()));
        assert_eq!(split_sizes("Full 1.2 (2.5MB), 3.5 GB"), (Some(2_621_440), "Full 1.2".into()));
        assert_eq!(split_sizes("v1.1 Full"), (None, "v1.1 Full".into()));
        // Of a file with a link of its own too.
        let own = detail(
            r#"<main><h1>Camp</h1><ul><li>219.1 KiB <a href="/get/full.zip">Get</a></li>
            <li>1.3, 2.5 MB <a href="/get/lite.zip">Get</a></li></ul></main>"#,
        );
        let of = |name: &str| own.files.iter().find(|file| file.name == name).unwrap();
        assert_eq!((of("full.zip").version.as_deref(), of("full.zip").size_bytes), (None, Some(224_358)));
        assert_eq!((of("lite.zip").version.as_deref(), of("lite.zip").size_bytes), (Some("1.3"), Some(2_621_440)));
    }

    #[test]
    fn the_text_of_another_mod_is_not_this_ones() {
        let other = "<article><h3>Garage</h3><a rel='author'>Someone else</a><p>Garage keeps every car you own, with far more words than the page's own mod has.</p></article>";
        let words = "Find what is hidden all over Leonida.";
        for own in [
            format!("<main><article><h1>Camp v1.4.0</h1><p>{words}</p></article>{other}</main>"),
            format!("<main><h1>Camp v1.4.0</h1><p>{words}</p>{other}{other}</main>"),
        ] {
            let own = detail(&own);
            assert!(own.description_html.contains(words), "{}", own.description_html);
            assert!(!own.description_html.contains("every car"), "{}", own.description_html);
            assert_eq!((own.item.author.as_str(), own.item.version.as_deref()), ("", Some("1.4.0")));
        }
        // Without a title to go by, or with one article under it, the text is where it was.
        for own in [
            format!("<h2>Camp</h2><article><p>Short words</p></article>{other}"),
            format!("<main><h1>Camp</h1>{other}</main>"),
        ] {
            assert!(detail(&own).description_html.contains("every car"));
        }
    }

    #[test]
    fn a_page_tells_where_else_to_look() {
        let found = alternates(&page(
            "https://example.com/",
            r#"<link rel="alternate" type="application/json" href="/mods.json"><link rel="alternate" type="application/rss+xml" href="/feed">
            <link rel="https://api.w.org/" href="/wp-json/"><link rel="stylesheet" href="/a.css">"#,
        ));
        assert_eq!(found.catalogs, ["https://example.com/mods.json"]);
        assert_eq!(found.feeds, ["https://example.com/feed"]);
        assert_eq!(found.wordpress.as_deref(), Some("https://example.com/wp-json/"));
    }
}
