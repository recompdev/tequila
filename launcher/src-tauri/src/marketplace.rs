//! The Marketplace page's commands. It has no source and no mod of its own: the
//! player adds sources by their address (`sources.rs`), each is read by its
//! format (`adapters/`) under the site's rules (`fetch.rs`, `robots.rs`), and
//! what it lists is kept here (`cache.rs`), where all browsing happens. A mod's
//! file arrives (`transfer.rs`), is looked through (`layout.rs`) and installed
//! (`installer.rs`).

mod adapters;
mod cache;
mod fetch;
pub(crate) mod installer;
mod layout;
use mods::library::market;
mod robots;
mod sources;
mod text;
mod transfer;
pub mod types;

use std::{
    cmp::Ordering,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, ensure};
use cache::{Cache, now};
use fetch::{FetchError, Http, source_url};
use sources::{Sources, Wanted, find};
use tauri::{AppHandle, Emitter, Manager, State, async_runtime, http};
use text::compare_versions;
use transfer::{Arrived, Cancelled, Job, Watch};
use types::*;

use crate::{Launcher, Reply, config::Config, mods, process, reply};

/// Refuses a change while Tequila Mod Tool is bisecting: the mods it has moved
/// aside would be taken for removed ones and dropped from `marketplace-installed.json`.
fn ensure_no_bisect(root: &Path) -> Result<()> {
    ensure!(
        !mods::library::bisect_damaged(root),
        "ModLibrary/bisect.json is damaged or unreadable. Repair or delete it before changing Marketplace mods."
    );
    ensure!(
        !mods::library::bisect_active(root),
        "A bisect is running in Tequila Mod Tool. Finish or stop it before changing Marketplace mods."
    );
    Ok(())
}

const PROGRESS: &str = "marketplace:download-progress";
pub const PICTURES: &str = "market-img";
const PER_PAGE: usize = 24;
const MOST_FACETS: usize = 40;
/// A mod's own page is read again after this.
const PAGE_AGE: u64 = 6 * 3600;

// ------------------------------------------------------------------ browsing --

/// Looks through what is kept of the sources. This asks no site anything.
fn browse(sources: &Sources, query: &BrowseQuery) -> Result<BrowseResult> {
    let views = sources.views()?;
    let words: Vec<String> = query
        .query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let has = |list: &[String], wanted: &Option<String>| {
        wanted
            .as_ref()
            .is_none_or(|wanted| list.iter().any(|name| name.eq_ignore_ascii_case(wanted)))
    };
    let (mut categories, mut tags) = (Facets::default(), Facets::default());
    let mut found: Vec<MarketplaceMod> = Vec::new();
    let mut has_downloads = false;
    let wanted = views.iter().filter(|view| view.config.enabled).filter(|view| {
        let id = Some(&view.config.id);
        query.source.is_none() || query.source.as_ref() == id
    });
    for view in wanted {
        let index = sources.cache.index(&view.config.id);
        for own in &index.mods {
            let item = &own.item;
            categories.add(&item.categories);
            tags.add(&item.tags);
            has_downloads |= item.downloads.is_some_and(|count| count > 0);
            if !has(&item.categories, &query.category) || !has(&item.tags, &query.tag) {
                continue;
            }
            let text = [&item.title, &item.author, &item.summary]
                .into_iter()
                .chain(&item.categories)
                .chain(&item.tags)
                .map(|text| text.to_lowercase())
                .collect::<Vec<_>>()
                .join(" ");
            if words.iter().all(|word| text.contains(word.as_str())) {
                let mut item = item.clone();
                if let Some(kind) = market::Kind::source(&view.config) {
                    item.file_size_bytes = own.files.iter().find(|f| kind.version(f).is_some()).and_then(|f| f.size_bytes);
                }
                item.picture_on_page = picture_on_page(own);
                found.push(item);
            }
        }
    }
    let first = |item: &MarketplaceMod| query.sort == Sort::First && query.first.contains(&item.key);
    // (Stable: without a date, a source's own order stays.)
    found.sort_by(|a, b| match query.sort {
        Sort::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
        Sort::Downloads => b
            .downloads
            .cmp(&a.downloads)
            .then_with(|| b.updated_at.cmp(&a.updated_at)),
        Sort::Newest | Sort::First => first(b)
            .cmp(&first(a))
            .then_with(|| b.updated_at.cmp(&a.updated_at)),
    });
    let total = found.len();
    let shown = query.page.max(1).saturating_mul(PER_PAGE);
    found.truncate(shown);
    Ok(BrowseResult {
        has_more: total > shown,
        mods: found,
        total,
        categories: categories.list(),
        tags: tags.list(),
        has_downloads,
        sources: views,
    })
}

/// Names that mods have in common, and how many do.
#[derive(Default)]
struct Facets(HashMap<String, Facet>);

impl Facets {
    fn add(&mut self, names: &[String]) {
        for name in names {
            self.0
                .entry(name.to_lowercase())
                .or_insert_with(|| Facet {
                    name: name.clone(),
                    count: 0,
                })
                .count += 1;
        }
    }

    fn list(self) -> Vec<Facet> {
        let mut all: Vec<Facet> = self.0.into_values().collect();
        all.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        all.truncate(MOST_FACETS);
        all
    }
}

/// A mod with what its own page tells, which is read when it is time to.
fn read_mod(sources: &Sources, http: &Http, key: &ModKey, refresh: bool) -> Result<StoredMod> {
    let index = sources.cache.index(&key.source);
    let mut own = find(&index, &key.id)
        .context("This mod is no longer in the list of its source")?
        .clone();
    if let Some(kind) = market::Kind::source(&sources.get(&key.source)?) {
        own.files.retain(|file| kind.version(file).is_some());
        for file in &mut own.files {
            file.variant.clear();
        }
        own.item.file_size_bytes = None;
        adapters::finish(&mut own);
    }
    let page = own.item.page_url.clone().filter(|_| own.has_page);
    let Some(url) = page else { return Ok(own) };
    let fresh = own
        .page_read_at
        .is_some_and(|at| at <= now() && now() - at < PAGE_AGE);
    if fresh && !refresh {
        return Ok(own);
    }
    let page = http.page(&url)?;
    adapters::html::read_detail(&mut own, &page)?;
    adapters::finish(&mut own);
    own.page_read_at = Some(now());
    sources.cache.update(&key.source, |index| {
        if let Some(old) = index
            .mods
            .iter_mut()
            .find(|old| old.item.key.id == key.id)
        {
            old.clone_from(&own);
        }
    })?;
    Ok(own)
}

/// What is known already is better than nothing. A page only for people still
/// leads to the player's own download.
fn read_or_known(sources: &Sources, http: &Http, key: &ModKey, refresh: bool) -> Result<StoredMod> {
    let error = match read_mod(sources, http, key, refresh) {
        Ok(own) => return Ok(own),
        Err(error) => error,
    };
    let index = sources.cache.index(&key.source);
    let Some(own) = find(&index, &key.id) else {
        return Err(error);
    };
    let person = error
        .downcast_ref::<FetchError>()
        .is_some_and(FetchError::wants_a_person);
    let mut own = own.clone();
    if own.files.is_empty() && person {
        own.files = own
            .item
            .page_url
            .iter()
            .map(|url| ModFile {
                delivery: Delivery::Page { url: url.clone() },
                latest: true,
                ..text::file_at(url, String::new())
            })
            .collect();
    }
    if own.page_read_at.is_none() && own.files.is_empty() {
        return Err(error);
    }
    Ok(own)
}

fn detail_of(own: StoredMod, source_name: String) -> ModDetail {
    ModDetail {
        requirements: own.requirements,
        item: own.item,
        source_name,
        description_html: own.description_html,
        files: own.files,
        history: own.history,
    }
}

// ------------------------------------------------------------------- updates --

/// The newer file of the same kind as the installed one.
fn update_of(entry: &installer::Entry, own: &StoredMod) -> Option<ModUpdate> {
    let mut latest = own.files.iter().filter(|file| file.latest);
    let same_kind = own
        .files
        .iter()
        .find(|file| file.latest && file.variant.eq_ignore_ascii_case(&entry.variant));
    let file = match same_kind {
        Some(file) => file,
        // The mod names its files another way now: clear only when there is one.
        None => latest.next().filter(|_| latest.next().is_none())?,
    };
    if file.id == entry.file_id || file.sha256.as_ref() == Some(&entry.archive_sha256) {
        // (Behind one button, always the same, the version tells.)
        let renewed = file.sha256.is_none()
            && matches!((&file.version, &entry.version), (Some(new), Some(old)) if new != old);
        if !renewed {
            return None;
        }
    }
    let newer = match (&file.version, &entry.version) {
        (Some(new), Some(old)) if new != old => compare_versions(new, old) == Ordering::Greater,
        _ => file.date > entry.file_date,
    };
    newer.then(|| ModUpdate {
        key: entry.key.clone(),
        version: file.version.clone(),
        file_id: file.id.clone(),
    })
}

/// Mods from a source that is gone or switched off stay as they are.
fn check_updates(sources: &Sources, http: &dyn Fn(&str) -> Result<Http>, places: &Places) -> Result<UpdateCheck> {
    let mut check = UpdateCheck::default();
    let all = sources.list()?;
    for source in all.iter().filter(|s| s.enabled) {
        let Some(kind) = market::Kind::source(source) else { continue };
        let Some(have) = kind.installed(&places.root, source)? else { continue };
        let read = || -> Result<StoredMod> {
            let http = http(&source.url)?;
            if sources.view(source.clone()).stale {
                sources.sync(&http, &source.id, false)?;
            }
            read_mod(sources, &http, &have.key, false)
        };
        match read() {
            Ok(own) => check.updates.extend(kind.update(&have, &own.files)),
            Err(_) => check.failed.push(have.title),
        }
    }
    for entry in installer::entries(places)? {
        let Some(source) = all
            .iter()
            .find(|source| source.id == entry.key.source && source.enabled)
        else {
            continue;
        };
        let read = || -> Result<StoredMod> {
            let http = http(&source.url)?;
            if sources.view(source.clone()).stale {
                sources.sync(&http, &source.id, false)?;
            }
            Ok(read_mod(sources, &http, &entry.key, false)?)
        };
        // (One that cannot be read is named, and the others are still looked at.)
        match read() {
            Ok(own) => check.updates.extend(update_of(&entry, &own)),
            Err(_) => check.failed.push(entry.title().to_owned()),
        }
    }
    Ok(check)
}

// ---------------------------------------------------------------- installing --

/// What an install needs of the launcher; the tests bring their own.
struct Outside<'a> {
    http: Arc<Http>,
    downloads: &'a Path,
    open_page: &'a dyn Fn(&str) -> Result<()>,
    report: &'a dyn Fn(Stage, u64, Option<u64>, u64),
}

#[derive(Clone, Default)]
struct Wish {
    /// Which of the mod's files; without it, the only newest one.
    file_id: Option<String>,
    /// The file is here already.
    path: Option<PathBuf>,
    overwrite: bool,
}

fn install_mod(
    sources: &Sources,
    places: &Places,
    key: &ModKey,
    wish: &Wish,
    outside: &Outside,
) -> Result<InstallReport> {
    let cache = &sources.cache;
    let job = Job::start(key)?;
    let report = |stage| (outside.report)(stage, 0, None, 0);
    report(Stage::Resolving);
    let source = sources.get(&key.source)?;
    let own = read_or_known(sources, &outside.http, key, false)?;
    let wanted = match &wish.file_id {
        Some(id) => own
            .files
            .iter()
            .find(|file| file.id == *id)
            .context("The mod no longer has this file. Open it again to see its files")?,
        None => {
            let mut latest = own.files.iter().filter(|file| file.latest);
            let only = latest.next().context("The mod's page lists no file")?;
            ensure!(latest.next().is_none(), "Choose one of the mod's files");
            only
        }
    };
    job.check()?;

    let mut file = wanted.clone();
    let mut arrived = match &wish.path {
        Some(path) => {
            file = transfer::identify(path, wanted, &own.files)?;
            Some(keep(cache, path, &file)?)
        }
        None => kept(cache, wanted),
    };
    if arrived.is_none()
        && let Delivery::Direct { url } = &wanted.delivery
    {
        let target = cache.files().join(format!("{}.{}", wanted.id, ending_of(&wanted.name)));
        (outside.report)(Stage::Downloading, 0, wanted.size_bytes, 0);
        let sha256 = wanted.sha256.as_deref();
        let mut tell = |done, total: Option<u64>, speed| {
            (outside.report)(Stage::Downloading, done, total.or(wanted.size_bytes), speed);
        };
        match transfer::download(&job, &outside.http, url, sha256, &target, &mut tell) {
            Ok(_) => arrived = Some(target),
            // The site wants a person for it after all.
            Err(error)
                if error
                    .downcast_ref::<FetchError>()
                    .is_some_and(FetchError::wants_a_person) => {}
            Err(error) => return Err(error),
        }
    }
    let archive = match arrived {
        Some(archive) => archive,
        None => {
            // (Some clocks and drives are a little behind.)
            let since = SystemTime::now() - Duration::from_secs(5);
            let mut watch = Watch::new(outside.downloads, wanted, &own.files, since);
            let first = watch.look()?;
            let found = match first {
                Some(found) => found,
                None => {
                    let page = match (&own.item.page_url, &wanted.delivery) {
                        (_, Delivery::Page { url }) => url,
                        (Some(url), _) => url,
                        (None, Delivery::Direct { url }) => url,
                    };
                    (outside.open_page)(page)?;
                    report(Stage::Waiting);
                    watch.wait(&job)?
                }
            };
            match found {
                Arrived::File(path, found) => {
                    file = found;
                    keep(cache, &path, &file)?
                }
                Arrived::Unknown(candidate) => {
                    return Ok(InstallReport {
                        candidate: Some(candidate),
                        file_id: wanted.id.clone(),
                        ..InstallReport::default()
                    });
                }
            }
        }
    };

    job.check()?;
    report(Stage::Extracting);
    let name = if file.name.is_empty() {
        own.item.title.clone()
    } else {
        file.name.clone()
    };
    if let Some(kind) = market::Kind::source(&source) {
        ensure!(source.enabled && *key == ModKey::new(&source.id, "repository"), "Source changed");
        let _held = mods::hold_changes();
        job.check()?;
        report(Stage::Installing);
        ensure_no_bisect(&places.root)?;
        let done = kind.install(&places.root, &source, &file, &archive, wish.overwrite)?;
        if done.installed.is_some() {
            let _ = fs::remove_file(&archive);
        }
        return Ok(done);
    }
    let unpacked = layout::unpack(&archive, &name)?;
    let new = installer::New {
        own: &own,
        source_name: &source.name,
        file: &file,
        archive_sha256: transfer::hash_file(&archive)?,
        now: now(),
    };
    job.check()?;
    report(Stage::Installing);
    let mut done = {
        let _held = mods::hold_changes();
        // (One may have started while the file arrived.)
        ensure_no_bisect(&places.root)?;
        installer::install(places, &new, &unpacked, wish.overwrite)?
    };
    // After a question about conflicts the file is needed once more.
    if done.installed.is_some() {
        let _ = fs::remove_file(&archive);
        if file.sha256.is_none() {
            done.notes.push(
                "Its source gives no SHA-256, so the file could not be checked against it.".into(),
            );
        }
    }
    Ok(done)
}

/// What a file ends with says what it is.
fn ending_of(name: &str) -> String {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let ending: String = ending
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    if ending.is_empty() {
        "bin".into()
    } else {
        ending.to_lowercase()
    }
}

/// A download that waits for the player's answer. Only one that can be told by
/// its hash is used again.
fn kept(cache: &Cache, file: &ModFile) -> Option<PathBuf> {
    let sha256 = file.sha256.as_ref()?;
    [&file.id, sha256]
        .into_iter()
        .map(|name| cache.files().join(format!("{name}.{}", ending_of(&file.name))))
        .find(|path| path.is_file() && transfer::hash_file(path).is_ok_and(|hash| hash == *sha256))
}

/// Copies a file of the player's here. What is checked and unpacked is the copy,
/// so nothing changes it in between.
fn keep(cache: &Cache, path: &Path, file: &ModFile) -> Result<PathBuf> {
    let folder = cache.files();
    fs::create_dir_all(&folder)?;
    let copy = tempfile::Builder::new()
        .prefix("copy-")
        .tempfile_in(&folder)?
        .into_temp_path();
    fs::copy(path, &copy).with_context(|| format!("Copying {}", path.display()))?;
    let hash = transfer::hash_file(&copy)?;
    ensure!(
        file.sha256.as_ref().is_none_or(|sha256| *sha256 == hash),
        "{} changed while it was read. Try again",
        path.display()
    );
    let place = folder.join(format!("{hash}.{}", ending_of(&file.name)));
    copy.persist(&place).context("Keeping the file")?;
    Ok(place)
}

// ------------------------------------------------------------------ pictures --

/// A list without pictures: the mod's own page may have one.
fn picture_on_page(own: &StoredMod) -> bool {
    own.thumbnail.is_none() && own.has_page && own.page_read_at.is_none() && !own.item.adult
}

/// A mod whose list gave no picture, with what its own page tells. The cards that
/// can be seen ask for it, one after the other, so that a click on a mod never
/// waits behind all of them. A page that failed is left alone for a time.
fn page_for_picture(sources: &Sources, http: &dyn Fn(&str) -> Result<Http>, key: &ModKey) -> Option<StoredMod> {
    static FAILED: Mutex<Option<HashMap<ModKey, Instant>>> = Mutex::new(None);
    const REST: Duration = Duration::from_secs(600);
    let mut failed = FAILED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let failed = failed.get_or_insert_default();
    if failed.get(key).is_some_and(|at| at.elapsed() < REST) {
        return None;
    }
    // (Its page may have been read while this waited, or its source removed.)
    let read = || -> Result<StoredMod> {
        let source = sources.get(&key.source)?;
        read_mod(sources, &http(&source.url)?, key, false)
    };
    let own = read().ok();
    if own.is_none() {
        failed.insert(key.clone(), Instant::now());
    }
    own
}

/// The picture at `/<source>-<mod>-<number>` ("t": the small one), from the
/// cache or from its source. The page can ask for no other address.
fn picture(sources: &Sources, http: &dyn Fn(&str) -> Result<Http>, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let (key, number) = path.trim_start_matches('/').rsplit_once('-')?;
    let key: ModKey = key.parse().ok()?;
    let index = sources.cache.index(&key.source);
    let mut own = find(&index, &key.id).filter(|own| !own.item.adult)?.clone();
    if number == "t" && picture_on_page(&own) {
        own = page_for_picture(sources, http, &key)?;
    }
    let url = match number {
        "t" => own.thumbnail.as_ref()?,
        number => own.screenshots.get(number.parse::<usize>().ok()?)?,
    };
    if let Some(bytes) = sources.cache.picture(url) {
        let kind = fetch::picture_type(&bytes)?;
        return Some((bytes, kind));
    }
    let source = sources.get(&key.source).ok()?;
    let (bytes, kind) = http(&source.url).ok()?.picture(url).ok()?;
    let _ = sources.cache.keep_picture(url, &bytes);
    Some((bytes, kind))
}

/// Answers `market-img:` for the page.
pub fn answer_picture(app: &AppHandle, request: &http::Request<Vec<u8>>, answer: tauri::UriSchemeResponder) {
    let sources = app.state::<Launcher>().market_sources();
    let path = request.uri().path().to_owned();
    async_runtime::spawn_blocking(move || {
        let response = http::Response::builder();
        let response = match picture(&sources, &http_for, &path) {
            Some((bytes, kind)) => response
                .header(http::header::CONTENT_TYPE, kind)
                .header(http::header::CACHE_CONTROL, "max-age=86400")
                .header("x-content-type-options", "nosniff")
                .body(bytes),
            None => response
                .status(http::StatusCode::NOT_FOUND)
                .body(Vec::new()),
        };
        if let Ok(response) = response {
            answer.respond(response);
        }
    });
}

// ------------------------------------------------------------------ commands --

fn http_for(url: &str) -> Result<Http> {
    Ok(Http::for_source(url)?)
}

impl Launcher {
    fn market_sources(&self) -> Sources {
        Sources {
            path: self.base.join("marketplace-sources.json"),
            cache: Cache::new(self.base.join("marketplace-cache")),
            regional: sources::regional_source_url(),
            in_region: self.market_in_chinese.load(Relaxed),
        }
    }

    fn market_places(&self, config: &Config) -> Result<Places> {
        Ok(Places {
            root: process::runtime_dir(&config.paths.larp_exe)?,
            manifest: self.base.join("marketplace-installed.json"),
        })
    }
}

/// Runs beside the window, which stays usable.
async fn off_thread<T: Send + 'static>(
    action: impl FnOnce() -> Result<T> + Send + 'static,
) -> Reply<T> {
    async_runtime::spawn_blocking(move || reply(action()))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn open_in_explorer(argument: impl AsRef<std::ffi::OsStr>) -> Result<()> {
    let explorer = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .context("The Windows folder could not be located")?
        .join("explorer.exe");
    process::command(explorer)
        .arg(argument)
        .spawn()
        .context("Opening Windows Explorer")?;
    Ok(())
}

/// Opens an address in the browser. It is written anew from its parts: Explorer
/// would run anything else it is given.
fn open_in_browser(url: &str) -> Result<()> {
    open_in_explorer(source_url(url)?.as_str())
}

/// The regional source is for a launcher in Chinese.
fn in_chinese(language: &str) -> bool {
    matches!(language, "zh-CN" | "zh-TW")
}

/// The page says which language the launcher is shown in, before it asks for
/// anything else and at each change. Until then it counts as another one. Whether
/// the sources may be others now.
#[tauri::command]
pub async fn marketplace_use_language(state: State<'_, Launcher>, language: String) -> Reply<bool> {
    let chinese = in_chinese(&language);
    let changed = state.market_in_chinese.swap(chinese, Relaxed) != chinese;
    let sources = state.market_sources();
    off_thread(move || {
        let renamed = sources.rename_regional()?;
        sources.offer_regional()?;
        Ok(changed || renamed)
    })
    .await
}

#[tauri::command]
pub async fn marketplace_list_sources(state: State<'_, Launcher>) -> Reply<Vec<SourceView>> {
    let sources = state.market_sources();
    off_thread(move || sources.views()).await
}

/// Tries a source without adding it.
#[tauri::command]
pub async fn marketplace_probe_source(url: String, name: String, format: Option<Format>) -> Reply<ProbeResult> {
    off_thread(move || {
        let http = Http::for_url(&source_url(&url)?)?;
        sources::probe(&http, &Wanted { url, name, format })
    })
    .await
}

#[tauri::command]
pub async fn marketplace_add_source(
    state: State<'_, Launcher>,
    url: String,
    name: String,
    format: Option<Format>,
) -> Reply<SourceView> {
    let sources = state.market_sources();
    off_thread(move || {
        let http = Http::for_url(&source_url(&url)?)?;
        sources.add(&http, &Wanted { url, name, format })
    })
    .await
}

#[tauri::command]
pub async fn marketplace_add_default_sources(
    state: State<'_, Launcher>,
) -> Reply<DefaultSourcesReport> {
    let sources = state.market_sources();
    off_thread(move || {
        let urls = sources::default_source_urls();
        sources.add_presets(&urls, |url| Ok(Http::for_url(&source_url(url)?)?))
    })
    .await
}

#[tauri::command]
pub async fn marketplace_edit_source(
    state: State<'_, Launcher>,
    id: String,
    url: String,
    name: String,
    format: Option<Format>,
) -> Reply<SourceView> {
    let sources = state.market_sources();
    off_thread(move || {
        let http = Http::for_url(&source_url(&url)?)?;
        sources.edit(&http, &id, &Wanted { url, name, format })
    })
    .await
}

#[tauri::command]
pub async fn marketplace_enable_source(
    state: State<'_, Launcher>,
    id: String,
    enabled: bool,
) -> Reply<Vec<SourceView>> {
    let sources = state.market_sources();
    off_thread(move || {
        sources.set_enabled(&id, enabled)?;
        sources.views()
    })
    .await
}

#[tauri::command]
pub async fn marketplace_remove_source(state: State<'_, Launcher>, id: String) -> Reply<Vec<SourceView>> {
    let sources = state.market_sources();
    off_thread(move || {
        sources.remove(&id)?;
        sources.views()
    })
    .await
}

/// Reads a source again, or with `more` its next lists.
#[tauri::command]
pub async fn marketplace_sync_source(state: State<'_, Launcher>, id: String, more: bool) -> Reply<SourceView> {
    let sources = state.market_sources();
    off_thread(move || {
        let http = http_for(&sources.get(&id)?.url)?;
        sources.sync(&http, &id, more)
    })
    .await
}

#[tauri::command]
pub async fn marketplace_browse(state: State<'_, Launcher>, query: BrowseQuery) -> Reply<BrowseResult> {
    let sources = state.market_sources();
    off_thread(move || browse(&sources, &query)).await
}

#[tauri::command]
pub async fn marketplace_mod_detail(state: State<'_, Launcher>, key: ModKey, refresh: bool) -> Reply<ModDetail> {
    let sources = state.market_sources();
    off_thread(move || {
        let source = sources.get(&key.source)?;
        let own = read_or_known(&sources, &http_for(&source.url)?, &key, refresh)?;
        Ok(detail_of(own, source.name))
    })
    .await
}

/// Installs or updates a mod. It takes as long as the player needs to save the
/// file where the launcher cannot; `marketplace_cancel_download` ends it.
#[tauri::command]
pub async fn marketplace_install(
    app: AppHandle,
    state: State<'_, Launcher>,
    config: Config,
    key: ModKey,
    file_id: Option<String>,
    path: Option<PathBuf>,
    overwrite: bool,
) -> Reply<InstallReport> {
    let sources = state.market_sources();
    let places = state.market_places(&config);
    off_thread(move || {
        let report = |stage, downloaded_bytes, total_bytes, speed_bps| {
            let _ = app.emit(
                PROGRESS,
                DownloadProgress {
                    mod_key: key.clone(),
                    stage,
                    downloaded_bytes,
                    total_bytes,
                    speed_bps,
                },
            );
        };
        let result = (|| {
            let downloads = app
                .path()
                .download_dir()
                .context("The Downloads folder could not be located")?;
            let places = places?;
            ensure_no_bisect(&places.root)?;
            install_mod(
                &sources,
                &places,
                &key,
                &Wish {
                    file_id,
                    path,
                    overwrite,
                },
                &Outside {
                    http: Arc::new(http_for(&sources.get(&key.source)?.url)?),
                    downloads: &downloads,
                    open_page: &open_in_browser,
                    report: &report,
                },
            )
        })();
        match &result {
            Ok(done) if done.installed.is_some() => report(Stage::Done, 0, None, 0),
            // (It waits for the player's answer.)
            Ok(_) => {}
            Err(error) if error.is::<Cancelled>() => report(Stage::Cancelled, 0, None, 0),
            Err(_) => report(Stage::Error, 0, None, 0),
        }
        result
    })
    .await
}

#[tauri::command]
pub fn marketplace_cancel_download(key: ModKey) -> bool {
    transfer::cancel(&key)
}

fn linked_list(places: &Places, sources: &Sources) -> Result<Vec<InstalledMarketplaceMod>> {
    let mut list = installer::list(places)?;
    for source in sources.list()?.iter().filter(|s| s.enabled) {
        if let Some(kind) = market::Kind::source(source)
            && let Some(item) = kind.installed(&places.root, source)?
            && !list.iter().any(|other| other.key == item.key)
        {
            list.push(item);
        }
    }
    Ok(list)
}

#[tauri::command]
pub async fn marketplace_list_installed(
    state: State<'_, Launcher>,
    config: Config,
) -> Reply<Vec<InstalledMarketplaceMod>> {
    let places = state.market_places(&config);
    let sources = state.market_sources();
    off_thread(move || linked_list(&places?, &sources)).await
}

#[tauri::command]
pub async fn marketplace_uninstall(
    state: State<'_, Launcher>,
    config: Config,
    key: ModKey,
) -> Reply<Vec<InstalledMarketplaceMod>> {
    let sources = state.market_sources();
    let places = state.market_places(&config);
    off_thread(move || {
        let places = places?;
        // (Not while its new version arrives.)
        let _job = Job::start(&key)?;
        let _held = mods::hold_changes();
        ensure_no_bisect(&places.root)?;
        installer::uninstall(&places, &key)?;
        linked_list(&places, &sources)
    })
    .await
}

#[tauri::command]
pub async fn marketplace_toggle_mod(
    state: State<'_, Launcher>,
    config: Config,
    key: ModKey,
    enabled: bool,
) -> Reply<Vec<InstalledMarketplaceMod>> {
    let sources = state.market_sources();
    let places = state.market_places(&config);
    off_thread(move || {
        let places = places?;
        let _held = mods::hold_changes();
        ensure_no_bisect(&places.root)?;
        installer::set_enabled(&places, &key, enabled)?;
        linked_list(&places, &sources)
    })
    .await
}

#[tauri::command]
pub async fn marketplace_check_updates(state: State<'_, Launcher>, config: Config) -> Reply<UpdateCheck> {
    let sources = state.market_sources();
    let places = state.market_places(&config);
    off_thread(move || {
        sources.cache.prune();
        check_updates(&sources, &http_for, &places?)
    })
    .await
}

/// Opens a mod's page in the browser.
#[tauri::command]
pub async fn marketplace_open_page(state: State<'_, Launcher>, key: ModKey) -> Reply<()> {
    let sources = state.market_sources();
    off_thread(move || {
        let index = sources.cache.index(&key.source);
        let url = find(&index, &key.id)
            .and_then(|own| own.item.page_url.as_deref())
            .context("This mod has no page of its own")?;
        open_in_browser(url)
    })
    .await
}

/// Shows an installed mod's first file in its folder.
#[tauri::command]
pub async fn marketplace_open_folder(state: State<'_, Launcher>, config: Config, key: ModKey) -> Reply<()> {
    let places = state.market_places(&config);
    off_thread(move || {
        let file = installer::first_file(&places?, &key)?;
        process::show_in_folder(&file)
    })
    .await
}

#[cfg(test)]
mod tests;
