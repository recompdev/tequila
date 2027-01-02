//! Everything together, against small web servers on this PC. No test asks
//! anything of the real web.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
};

use super::{layout::tests::zip, *};
use crate::mods::pe::sample;

// ------------------------------------------------------------ a mock server --

#[derive(Clone)]
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// The connection ends after so many bytes of the body.
    breaks_after: Option<usize>,
    /// It sends the first byte, and then nothing for a long time.
    falls_silent: bool,
}

fn answer(kind: &str, body: impl Into<Vec<u8>>) -> Answer {
    Answer {
        status: 200,
        headers: vec![("Content-Type".into(), kind.into())],
        body: body.into(),
        breaks_after: None,
        falls_silent: false,
    }
}

fn html(body: &str) -> Answer {
    answer("text/html; charset=utf-8", body)
}

fn json(body: &str) -> Answer {
    answer("application/json", body)
}

fn file(body: &[u8]) -> Answer {
    answer("application/octet-stream", body)
}

fn status(status: u16, body: &str) -> Answer {
    Answer {
        status,
        ..html(body)
    }
}

impl Answer {
    fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Path, `User-Agent`, `Range` and `Accept` of a request.
type Asked = (String, String, Option<String>, String);

struct Server {
    url: String,
    pages: Arc<Mutex<BTreeMap<String, Answer>>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Server {
    fn start(pages: &[(&str, Answer)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Server {
            url,
            pages: Arc::default(),
            asked: Arc::default(),
        };
        for (path, answer) in pages {
            server.put(path, answer.clone());
        }
        let (pages, asked) = (server.pages.clone(), server.asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (pages, asked) = (pages.clone(), asked.clone());
                std::thread::spawn(move || {
                    let _ = serve(&stream, &pages, &asked);
                });
            }
        });
        server
    }

    /// `{url}` in a text stands for the server's own address.
    fn put(&self, path: &str, mut answer: Answer) {
        if let Ok(text) = std::str::from_utf8(&answer.body)
            && text.contains("{url}")
        {
            answer.body = text.replace("{url}", &self.url).into_bytes();
        }
        self.pages.lock().unwrap().insert(path.into(), answer);
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    fn asked(&self, path: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(own, ..)| own == path).count()
    }
}

fn serve(
    stream: &TcpStream,
    pages: &Mutex<BTreeMap<String, Answer>>,
    asked: &Mutex<Vec<Asked>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
    let (mut agent, mut range, mut accept) = (String::new(), None, String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? <= 2 {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "user-agent" => agent = value.trim().to_owned(),
            "range" => range = Some(value.trim().to_owned()),
            "accept" => accept = value.trim().to_owned(),
            _ => {}
        }
    }
    let mut answer = pages
        .lock()
        .unwrap()
        .get(&path)
        .cloned()
        .unwrap_or_else(|| status(404, "none"));
    let from = range
        .as_deref()
        .and_then(|range| range.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok())
        .filter(|_| answer.status == 200);
    asked.lock().unwrap().push((path, agent, range, accept));
    if let Some(from) = from {
        let from: usize = from;
        answer.status = 206;
        answer.body.drain(..from);
        answer.breaks_after = None;
    }
    let mut stream = stream;
    let mut head = format!(
        "HTTP/1.1 {} X\r\nConnection: close\r\nContent-Length: {}\r\n",
        answer.status,
        answer.body.len()
    );
    for (name, value) in &answer.headers {
        head += &format!("{name}: {value}\r\n");
    }
    stream.write_all((head + "\r\n").as_bytes())?;
    if answer.falls_silent {
        stream.write_all(&answer.body[..1])?;
        stream.flush()?;
        std::thread::sleep(Duration::from_secs(6));
    }
    let end = answer.breaks_after.unwrap_or(answer.body.len());
    stream.write_all(&answer.body[..end])
}

// ------------------------------------------------------ a launcher to try in --

struct Bench {
    tmp: tempfile::TempDir,
    sources: Sources,
    places: Places,
    downloads: PathBuf,
    stages: RefCell<Vec<Stage>>,
    opened: RefCell<Vec<String>>,
}

impl Bench {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("tequila");
        let downloads = tmp.path().join("Downloads");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&downloads).unwrap();
        Bench {
            sources: Sources {
                path: tmp.path().join("marketplace-sources.json"),
                cache: Cache::new(tmp.path().join("marketplace-cache")),
                regional: String::new(),
                in_region: false,
            },
            places: Places {
                root,
                manifest: tmp.path().join("marketplace-installed.json"),
            },
            downloads,
            stages: RefCell::default(),
            opened: RefCell::default(),
            tmp,
        }
    }

    fn try_add(&self, url: &str) -> Result<SourceView> {
        let wanted = Wanted {
            url: url.into(),
            ..Wanted::default()
        };
        self.sources.add(&http_for(url)?, &wanted)
    }

    fn add(&self, url: &str) -> SourceView {
        self.try_add(url).unwrap()
    }

    fn sync(&self, view: &SourceView, more: bool) -> SourceView {
        let http = http_for(&view.config.url).unwrap();
        self.sources.sync(&http, &view.config.id, more).unwrap()
    }

    fn browse(&self, query: BrowseQuery) -> BrowseResult {
        browse(&self.sources, &query).unwrap()
    }

    fn titles(&self, query: BrowseQuery) -> Vec<String> {
        let found = self.browse(query).mods;
        found.into_iter().map(|item| item.title).collect()
    }

    fn key(&self, title: &str) -> ModKey {
        let all = self.browse(BrowseQuery::default()).mods;
        all.into_iter().find(|item| item.title == title).unwrap().key
    }

    fn detail(&self, title: &str) -> StoredMod {
        let key = self.key(title);
        let source = self.sources.get(&key.source).unwrap();
        read_or_known(&self.sources, &http_for(&source.url).unwrap(), &key, true).unwrap()
    }

    fn zip(&self, name: &str, entries: &[(&str, &[u8])]) -> (Vec<u8>, String) {
        let path = zip(&self.tmp.path().join(name), entries);
        let hash = transfer::hash_file(&path).unwrap();
        (fs::read(path).unwrap(), hash)
    }

    /// `saved` stands for the player at the browser.
    fn install(&self, key: &ModKey, wish: Wish, saved: &dyn Fn()) -> Result<InstallReport> {
        let _turn = mods::tests::turn();
        let source = self.sources.get(&key.source)?;
        let outside = Outside {
            http: Arc::new(http_for(&source.url)?),
            downloads: &self.downloads,
            open_page: &|url| {
                self.opened.borrow_mut().push(url.to_owned());
                saved();
                Ok(())
            },
            report: &|stage, _, _, _| {
                let mut stages = self.stages.borrow_mut();
                if stages.last() != Some(&stage) {
                    stages.push(stage);
                }
            },
        };
        install_mod(&self.sources, &self.places, key, &wish, &outside)
    }

    fn updates(&self) -> UpdateCheck {
        check_updates(&self.sources, &http_for, &self.places).unwrap()
    }

    /// The time in which nothing is asked again is over.
    fn later(&self, view: &SourceView) {
        self.sources
            .cache
            .update(&view.config.id, |index| {
                index.tried_at = Some(1);
                index.synced_at = index.synced_at.map(|_| 1);
                for own in &mut index.mods {
                    own.page_read_at = own.page_read_at.map(|_| 1);
                }
            })
            .unwrap();
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        fs::read(self.places.root.join(rel)).unwrap()
    }

    /// Files in the folder of tequila.exe.
    fn installed_files(&self) -> usize {
        fn count(folder: &Path) -> usize {
            fs::read_dir(folder)
                .unwrap()
                .flatten()
                .map(|entry| match entry.path().is_dir() {
                    true => count(&entry.path()),
                    false => 1,
                })
                .sum()
        }
        count(&self.places.root)
    }
}

fn never() {
    panic!("the browser was opened")
}

fn find_text(text: &str) -> BrowseQuery {
    BrowseQuery {
        query: text.into(),
        ..BrowseQuery::default()
    }
}

// --------------------------------------------------------------- the sources --

#[test]
fn a_new_launcher_has_no_source_and_no_mod() {
    let bench = Bench::new();
    assert!(bench.sources.views().unwrap().is_empty());
    let all = bench.browse(BrowseQuery::default());
    assert!(all.mods.is_empty() && all.sources.is_empty() && !all.has_more);
    assert!(all.categories.is_empty() && all.tags.is_empty());
    assert!(!bench.sources.path.exists(), "looking writes nothing");
}

/// The Marketplace names no mod site, no game and no loader made for one: not in
/// its code, not in its texts. A new address has to be put here on purpose.
#[test]
fn no_mod_site_and_no_game_is_named_anywhere() {
    fn walk(folder: &Path, all: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, all);
            } else {
                all.push(path);
            }
        }
    }
    let allowed = [
        // Interfaces of the web, and addresses that belong to nobody (RFC 2606).
        "api.github.com", "github.com", "www.github.com", "api.w.org", "json-schema.org",
        "example.com", "mods.example.com", "check.example", "evil.example", "rest.example",
        "other.example", "purl.org", "search.yahoo.com", "www.w3.org", "127.0.0.1", "localhost",
        "192.168.1.1", "10.0.0.1", "169.254.169.254", "[",
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![
        root.join("src/marketplace.rs"),
        root.join("../MOD-CATALOG.md"),
        root.join("../mod-catalog.schema.json"),
    ];
    walk(&root.join("src/marketplace"), &mut files);
    walk(&root.join("../src/marketplace"), &mut files);
    assert!(files.len() > 15);
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        // (In two parts, or this file would name them itself.)
        for (a, b) in [
            ("gt", "a"), ("grand ", "theft"), ("rock", "star"), ("vice", "hook"), ("vi", "se"),
            ("script", "hook"), ("kero", "sene"), (".r", "pf"),
        ] {
            let word = format!("{a}{b}");
            let own = text.to_lowercase();
            let named = own.match_indices(&word).any(|(at, _)| {
                !own[..at].ends_with(char::is_alphabetic)
                    && !own[at + word.len()..].starts_with(char::is_alphabetic)
            });
            assert!(!named, "{} names {word}", path.display());
        }
        for scheme in ["https://", "http://"] {
            for (at, _) in text.match_indices(scheme) {
                let host: String = text[at + scheme.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || ".-".contains(*c))
                    .collect();
                let known = host.is_empty()
                    || host.trim_end_matches('.').is_empty()
                    || allowed.contains(&host.as_str())
                    || host == "name";
                assert!(known, "{} names {host}", path.display());
            }
        }
    }
}

const TWO: &str = r#"{"name":"Two mods","mods":[
  {"id":"camp","title":"Beach Camp","author":"Ann","categories":["Scripts"],"tags":["tent"],"updated_at":"2026-12-01","version":"1.0"},
  {"id":"drive","title":"Night Drive","author":"Bob","categories":["Cars","scripts"],"updated_at":"2026-12-02"}]}"#;

#[test]
fn a_source_is_added_kept_changed_and_removed() {
    let server = Server::start(&[("/a.json", json(TWO)), ("/b.json", json(r#"{"mods":[{"id":1,"title":"Other"}]}"#))]);
    let bench = Bench::new();
    let url = server.at("/a.json");

    // Tried first, which adds nothing.
    let wanted = Wanted {
        url: url.clone(),
        ..Wanted::default()
    };
    let tried = sources::probe(&http_for(&url).unwrap(), &wanted).unwrap();
    assert_eq!((tried.format, tried.count), (Format::Catalog, 2));
    assert_eq!(tried.name, "Two mods");
    assert_eq!(tried.sample, ["Beach Camp", "Night Drive"]);
    assert!(bench.sources.list().unwrap().is_empty());

    let view = bench.add(&url);
    assert_eq!(view.config.name, "Two mods");
    assert_eq!((view.count, view.status, view.stale), (2, HealthStatus::Ok, false));
    assert!(!view.has_more);
    // Another start of the launcher finds it.
    let again = bench.sources.clone();
    assert_eq!(again.views().unwrap(), std::slice::from_ref(&view));
    let twice = bench.try_add(&format!(" {url}#top ")).unwrap_err();
    assert!(twice.to_string().contains("there already"));

    // Switched off, its mods are not shown.
    let id = view.config.id.clone();
    bench.sources.set_enabled(&id, false).unwrap();
    assert!(bench.browse(BrowseQuery::default()).mods.is_empty());
    assert_eq!(bench.sources.views().unwrap()[0].count, 2);
    bench.sources.set_enabled(&id, true).unwrap();

    let edit = |url: &str, name: &str| {
        let wanted = Wanted {
            url: url.into(),
            name: name.into(),
            format: None,
        };
        bench.sources.edit(&http_for(url).unwrap(), &id, &wanted)
    };
    let asked = server.asked("/a.json");
    let view = edit(&url, "  My  mods ").unwrap();
    assert_eq!(view.config.name, "My mods");
    assert_eq!(server.asked("/a.json"), asked, "a new name asks nothing");
    let view = edit(&server.at("/b.json"), "My mods").unwrap();
    assert_eq!(view.config.id, id);
    assert_eq!(bench.titles(BrowseQuery::default()), ["Other"]);
    assert!(edit(&server.at("/gone"), "").is_err());
    assert_eq!(bench.sources.get(&id).unwrap().url, server.at("/b.json"));

    bench.sources.remove(&id).unwrap();
    assert!(bench.sources.views().unwrap().is_empty());
    assert!(bench.browse(BrowseQuery::default()).mods.is_empty());
}

#[test]
fn what_is_no_source_is_not_added() {
    let server = Server::start(&[
        ("/empty", html("<h1>Hello</h1>")),
        ("/bad.json", json("{\"mods\":")),
        ("/error", status(500, "")),
    ]);
    let bench = Bench::new();
    for (path, why) in [
        ("/empty", "No mods were found"),
        ("/bad.json", "no valid JSON"),
        ("/error", "(500)"),
        ("/none", "no such page"),
    ] {
        let error = bench.try_add(&server.at(path)).unwrap_err().to_string();
        assert!(error.contains(why), "{path}: {error}");
    }
    assert!(bench.try_add("nonsense").is_err());
    assert!(bench.sources.list().unwrap().is_empty());
    fs::write(&bench.sources.path, r#"{"version":1,"sources":[{"id":"../x","url":"","name":"","enabled":true,"format":"feed","endpoint":"","addedAt":0}]}"#).unwrap();
    assert!(bench.sources.views().is_err());
}

#[test]
fn the_launcher_says_who_it_is_and_follows_robots_txt() {
    let server = Server::start(&[
        ("/robots.txt", answer("text/plain", "User-agent: *\nDisallow: /private\n")),
        ("/private.json", json(TWO)),
        ("/a.json", json(TWO)),
    ]);
    let bench = Bench::new();
    let error = bench.try_add(&server.at("/private.json")).unwrap_err();
    assert!(error.to_string().contains("robots.txt"));
    assert_eq!(server.asked("/private.json"), 0);
    bench.add(&server.at("/a.json"));
    assert_eq!(server.asked("/robots.txt"), 1, "asked once an hour");
    let asked = server.asked.lock().unwrap();
    assert!(asked.iter().all(|(_, agent, ..)| agent.starts_with("TequilaLauncher/")));
    drop(asked);

    // A site in trouble may have rules.
    let server = Server::start(&[("/robots.txt", status(503, "")), ("/a.json", json(TWO))]);
    assert!(bench.try_add(&server.at("/a.json")).is_err());
    assert_eq!(server.asked("/a.json"), 0);
}

#[test]
fn a_site_that_wants_a_person_is_left_alone() {
    let moment = "<html><head><title>Just a moment...</title></head></html>";
    let server = Server::start(&[("/a.json", json(TWO))]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/a.json"));
    server.put("/a.json", status(403, moment));
    let view = bench.sync(&view, false);
    assert_eq!(view.status, HealthStatus::Challenge);
    assert!(view.message.unwrap().contains("only a browser"));
    // What it had stays to be seen.
    assert_eq!(bench.titles(BrowseQuery::default()).len(), 2);
    assert_eq!(view.count, 2);
    // It is not even asked again for some time.
    let asked = server.asked("/a.json");
    let view = bench.sync(&bench.sources.views().unwrap()[0], false);
    assert_eq!(view.status, HealthStatus::RateLimited);
    assert_eq!(server.asked("/a.json"), asked);

    let server = Server::start(&[
        ("/", html(r#"<p>Check</p><div class="h-captcha" data-sitekey="1"></div>"#)),
        ("/slow", status(429, "").header("Retry-After", "120")),
    ]);
    let error = bench.try_add(&server.at("/")).unwrap_err().to_string();
    assert!(error.contains("only a browser"), "{error}");
    let error = bench.try_add(&server.at("/slow")).unwrap_err().to_string();
    assert!(error.contains("fewer requests"), "{error}");
}

#[test]
fn one_source_that_fails_leaves_the_others() {
    let (good, bad) = (Server::start(&[("/a.json", json(TWO))]), Server::start(&[("/b.json", json(r#"{"mods":[{"id":1,"title":"Other"}]}"#))]));
    let bench = Bench::new();
    bench.add(&good.at("/a.json"));
    let view = bench.add(&bad.at("/b.json"));
    bad.put("/b.json", status(500, ""));
    assert_eq!(bench.sync(&view, false).status, HealthStatus::Error);
    assert_eq!(bench.titles(BrowseQuery::default()).len(), 3);
}

// ---------------------------------------------------------------- browsing --

#[test]
fn mods_of_all_sources_are_searched_sorted_and_filtered() {
    let one = Server::start(&[("/a.json", json(TWO))]);
    let two = Server::start(&[("/a.json", json(r#"{"name":"More","mods":[{"id":"x","title":"a boat","summary":"For the night.","updated_at":"2026-12-03","tags":["Tent"]}]}"#))]);
    let bench = Bench::new();
    let first = bench.add(&one.at("/a.json"));
    bench.add(&two.at("/a.json"));
    let q = BrowseQuery::default;
    assert_eq!(bench.titles(q()), ["a boat", "Night Drive", "Beach Camp"]);
    assert_eq!(bench.titles(BrowseQuery { sort: Sort::Name, ..q() }), ["a boat", "Beach Camp", "Night Drive"]);
    let camp = bench.key("Beach Camp");
    assert_eq!(
        bench.titles(BrowseQuery { sort: Sort::First, first: vec![camp], ..q() }),
        ["Beach Camp", "a boat", "Night Drive"]
    );
    assert_eq!(bench.titles(find_text("NIGHT")), ["a boat", "Night Drive"]);
    assert_eq!(bench.titles(find_text("bob drive")), ["Night Drive"]);
    assert_eq!(bench.titles(find_text("cars")), ["Night Drive"]);
    assert!(bench.titles(find_text("nothing")).is_empty());
    let source = Some(first.config.id);
    assert_eq!(bench.titles(BrowseQuery { source, ..q() }).len(), 2);
    assert_eq!(bench.titles(BrowseQuery { category: Some("Scripts".into()), ..q() }).len(), 2);
    assert_eq!(bench.titles(BrowseQuery { tag: Some("tent".into()), ..q() }).len(), 2);
    let all = bench.browse(q());
    assert_eq!(all.categories[0], Facet { name: "Scripts".into(), count: 2 });
    assert_eq!(all.tags, [Facet { name: "tent".into(), count: 2 }]);
}

#[test]
fn a_long_catalog_is_read_in_parts() {
    let part = |n: usize, next: &str| {
        let mods: Vec<String> = (0..10).map(|m| format!(r#"{{"id":"{n}-{m}","title":"Mod {n}-{m}"}}"#)).collect();
        json(&format!(r#"{{"mods":[{}]{next}}}"#, mods.join(",")))
    };
    let pages: Vec<(String, Answer)> = (1..=5)
        .map(|n| {
            let next = if n < 5 { format!(r#","next":"/{}.json""#, n + 1) } else { String::new() };
            (format!("/{n}.json"), part(n, &next))
        })
        .collect();
    let pages: Vec<(&str, Answer)> = pages.iter().map(|(path, page)| (path.as_str(), page.clone())).collect();
    let server = Server::start(&pages);
    let bench = Bench::new();
    let view = bench.add(&server.at("/1.json"));
    assert_eq!((view.count, view.has_more), (10, true));
    let view = bench.sync(&view, true);
    assert_eq!((view.count, view.has_more), (40, true));
    let view = bench.sync(&view, true);
    assert_eq!((view.count, view.has_more), (50, false));
    // Read again from the start, it does not forget how far it was.
    let view = bench.sync(&view, false);
    assert_eq!((view.count, view.has_more), (50, false), "it was read to its end just now");
    // A day later it is again, or a mod that is new in the middle would never be seen.
    let id = &view.config.id;
    bench.sources.cache.update(id, |index| index.whole_at = Some(1)).unwrap();
    assert!(bench.sync(&view, false).has_more);
    let shown = bench.browse(BrowseQuery::default());
    assert_eq!((shown.mods.len(), shown.total, shown.has_more), (24, 50, true));
    let shown = bench.browse(BrowseQuery { page: 3, ..BrowseQuery::default() });
    assert_eq!((shown.mods.len(), shown.has_more), (50, false));
}

#[test]
fn a_mod_that_left_a_whole_catalog_is_gone() {
    let server = Server::start(&[("/a.json", json(TWO))]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/a.json"));
    server.put("/a.json", json(r#"{"mods":[{"id":"drive","title":"Night Drive II"}]}"#));
    bench.sync(&view, false);
    assert_eq!(bench.titles(BrowseQuery::default()), ["Night Drive II"]);
}

// ----------------------------------------------------------------- formats --

#[test]
fn a_page_leads_to_its_catalog() {
    let server = Server::start(&[
        ("/", html(r#"<link rel="alternate" type="application/json" href="/other.json"><link rel="alternate" type="application/json" href="/mods/catalog.json"><h1>Mods</h1>"#)),
        ("/other.json", json(r#"{"id":5}"#)),
        ("/mods/catalog.json", json(TWO)),
    ]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/"));
    assert_eq!(view.config.format, Format::Catalog);
    assert_eq!(view.config.url, server.at("/"));
    assert_eq!(view.config.endpoint, server.at("/mods/catalog.json"));
}

const POSTS: &str = r#"[{"id":7,"link":"{url}/camp/","modified_gmt":"2026-12-20T10:00:00","title":{"rendered":"Camp 1.1"},
  "content":{"rendered":"<p>A tent <a href=\"/files/camp-1.1.zip\">here</a></p>"}}]"#;

#[test]
fn a_site_with_an_interface_or_a_feed_is_read_through_it() {
    let front = r#"<link rel="https://api.w.org/" href="{url}/wp-json/"><link rel="alternate" type="application/rss+xml" href="/feed/"><p>Welcome to the site</p>"#;
    let feed = r#"<rss version="2.0"><channel><title>Feed of mods</title><item><title>Camp</title><link>{url}/camp</link>
      <enclosure url="{url}/camp.zip" length="5" type="application/zip"/></item></channel></rss>"#;
    let posts = "/wp-json/wp/v2/posts?per_page=50&_embed=1";
    let server = Server::start(&[("/", html(front)), (posts, json(POSTS)), ("/feed/", answer("application/rss+xml", feed))]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/"));
    assert_eq!(view.config.format, Format::Wordpress);
    assert_eq!(bench.detail("Camp 1.1").files[0].name, "camp-1.1.zip");
    bench.sources.remove(&view.config.id).unwrap();

    // The player can want the other one.
    let wanted = Wanted {
        url: server.at("/"),
        name: "Feed".into(),
        format: Some(Format::Feed),
    };
    let view = bench.sources.add(&http_for(&server.url).unwrap(), &wanted).unwrap();
    assert_eq!((view.config.format, view.config.name.as_str()), (Format::Feed, "Feed"));
    assert_eq!(bench.titles(BrowseQuery::default()), ["Camp"]);
    // An older entry that left the feed is still known.
    server.put("/feed/", answer("application/rss+xml", feed.replace("Camp", "Boat").replace("/camp", "/boat")));
    bench.sync(&view, false);
    assert_eq!(bench.titles(BrowseQuery { sort: Sort::Name, ..BrowseQuery::default() }), ["Boat", "Camp"]);
}

#[test]
fn a_repository_is_one_mod_with_its_releases() {
    let hash = "ab".repeat(32);
    let releases = format!(
        r#"[{{"tag_name":"v2.0-beta","prerelease":true,"published_at":"2026-12-22T00:00:00Z","assets":[{{"url":"{{url}}/a/3","name":"Camp-2.0.zip","size":3}}]}},
        {{"tag_name":"v1.1","published_at":"2026-12-20T00:00:00Z","body":"The fire gives light.","assets":[
          {{"url":"{{url}}/a/1","name":"Camp-Lite-1.1.zip","size":5,"digest":"sha256:{hash}","download_count":7}},
          {{"url":"{{url}}/a/2","name":"SHA256SUMS.txt","size":5}}]}},
        {{"tag_name":"v1.0","published_at":"2026-12-01T00:00:00Z","assets":[{{"url":"{{url}}/a/0","name":"Camp-Lite-1.0.zip","size":4,"download_count":2}}]}}]"#
    );
    let server = Server::start(&[
        ("/repos/someone/camp", json(r#"{"name":"camp","html_url":"https://github.com/someone/camp","description":"A tent","owner":{"login":"someone"},"topics":["tent"],"license":{"spdx_id":"MIT"}}"#)),
        ("/repos/someone/camp/releases?per_page=30", json(&releases)),
    ]);
    let http = Http::for_source(&server.url).unwrap().with_github_at(server.url.clone());
    let bench = Bench::new();
    let wanted = Wanted {
        url: "https://github.com/someone/camp/releases".into(),
        ..Wanted::default()
    };
    let view = bench.sources.add(&http, &wanted).unwrap();
    assert_eq!((view.config.format, view.config.name.as_str()), (Format::Github, "camp"));
    let index = bench.sources.cache.index(&view.config.id);
    let own = &index.mods[0];
    assert_eq!(own.item.downloads, Some(9));
    assert_eq!(own.item.version.as_deref(), Some("1.1"));
    assert_eq!(own.item.license.as_deref(), Some("MIT"));
    let files: Vec<_> = own.files.iter().map(|file| (file.variant.as_str(), file.latest)).collect();
    assert_eq!(files, [("Camp-Lite", true), ("Camp-Lite", false)], "no trial version");
    assert_eq!(own.files[0].sha256, Some(hash));
    assert_eq!(own.history[0].notes_html, "<p>The fire gives light.</p>");
}

const ABOUT: &str = "/repos/someone/camp";
const LIST: &str = "/repos/someone/camp/releases?per_page=30";

/// A repository with one release, added from a stand-in for GitHub.
fn repository() -> (Server, Http, Bench, SourceView) {
    let releases = r#"[{"tag_name":"v1.0","published_at":"2026-12-01T00:00:00Z","assets":[{"url":"{url}/a/0","name":"Camp.zip","size":4}]}]"#;
    let server = Server::start(&[
        (ABOUT, json(r#"{"name":"camp","html_url":"https://github.com/someone/camp","description":"A tent","owner":{"login":"someone"},"topics":["tent"],"license":{"spdx_id":"MIT"}}"#)),
        (LIST, json(releases)),
    ]);
    let http = Http::for_source(&server.url).unwrap().with_github_at(server.url.clone());
    let bench = Bench::new();
    let wanted = Wanted {
        url: "https://github.com/someone/camp".into(),
        ..Wanted::default()
    };
    let view = bench.sources.add(&http, &wanted).unwrap();
    (server, http, bench, view)
}

#[test]
fn a_repository_is_asked_less_often_and_a_failed_try_does_not_make_it_new() {
    let (server, http, bench, view) = repository();
    let id = &view.config.id;
    let read_before = |seconds: u64| {
        bench.sources.cache.update(id, |index| {
            index.synced_at = Some(cache::now() - seconds);
            index.tried_at = index.synced_at;
        })
    };
    let stale = || bench.sources.views().unwrap()[0].stale;
    read_before(sources::FRESH + 60).unwrap();
    assert!(!stale());
    read_before(sources::GITHUB_FRESH + 60).unwrap();
    assert!(stale());

    server.put(LIST, status(500, ""));
    bench.sources.sync(&http, id, false).unwrap();
    assert!(!stale(), "not asked again at once");
    bench
        .sources
        .cache
        .update(id, |index| index.tried_at = Some(cache::now() - sources::FRESH - 60))
        .unwrap();
    assert!(stale(), "but long before a list that was read");
}

#[test]
fn what_a_repository_says_of_itself_is_asked_once_a_day() {
    let (server, http, bench, view) = repository();
    let id = &view.config.id;
    let before = bench.sources.cache.index(id).mods[0].clone();
    bench.sources.sync(&http, id, false).unwrap();
    assert_eq!((server.asked(ABOUT), server.asked(LIST)), (1, 2));
    assert_eq!(bench.sources.cache.index(id).mods[0], before);

    bench.later(&view);
    bench.sources.sync(&http, id, false).unwrap();
    assert_eq!((server.asked(ABOUT), server.asked(LIST)), (2, 3));
}

#[test]
fn a_repository_out_of_requests_waits_for_the_time_github_names() {
    let (server, http, bench, view) = repository();
    let reset = cache::now() + 1800;
    server.put(
        LIST,
        status(403, "{}")
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", &reset.to_string()),
    );
    let after = bench.sources.sync(&http, &view.config.id, false).unwrap();
    assert_eq!((after.status, after.count), (HealthStatus::RateLimited, 1));
    assert!(after.retry_at.is_some_and(|at| at.abs_diff(reset) <= 2), "{:?}", after.retry_at);

    // A launcher started anew knows it from the index alone.
    let (server, http, bench, view) = repository();
    let id = &view.config.id;
    let waits_until = |at: u64| {
        bench.sources.cache.update(id, |index| {
            index.synced_at = Some(1);
            index.tried_at = Some(cache::now());
            index.status = HealthStatus::RateLimited;
            index.retry_at = Some(at);
        })
    };
    waits_until(cache::now() + 600).unwrap();
    assert!(!bench.sources.views().unwrap()[0].stale);
    bench.sources.sync(&http, id, false).unwrap();
    assert_eq!(server.asked(LIST), 1);

    waits_until(cache::now() - 1).unwrap();
    assert!(bench.sources.views().unwrap()[0].stale);
    let after = bench.sources.sync(&http, id, false).unwrap();
    assert_eq!((after.status, after.retry_at, server.asked(LIST)), (HealthStatus::Ok, None, 2));
}

// ------------------------------------------------------ from list to removal --

fn listing(version: &str) -> Answer {
    let cards: String = ["camp", "boat", "fire"]
        .iter()
        .map(|name| format!(r#"<article class="mod"><img src="/img/{name}.png"><h2><a href="/mod/{name}">The {name}</a></h2><p>About {name}</p><span class="version">v{version}</span></article>"#))
        .collect();
    html(&format!("<title>Some mods</title><main>{cards}</main>"))
}

#[test]
fn a_web_page_of_mods_from_list_to_removal() {
    let bench = Bench::new();
    let dll = sample::dll(&[]);
    let (old, old_hash) = bench.zip("1.zip", &[("Camp.asi", &dll), ("scripts/camp.luau", b"v1"), ("readme.txt", b"x")]);
    let (new, new_hash) = bench.zip("2.zip", &[("Camp.asi", &dll), ("scripts/camp.luau", b"v2")]);
    let page = |version: &str, hash: &str| {
        html(&format!(
            r#"<meta property="og:title" content="x"><main><h1>The camp v{version}</h1><p>Put up a tent anywhere on the long coast.</p>
            <p><a href="/files/camp-{version}.zip">Get it</a> SHA-256: {hash}</p></main>"#
        ))
    };
    let server = Server::start(&[
        ("/mods", listing("1.0")),
        ("/mod/camp", page("1.0", &old_hash)),
        ("/files/camp-1.0.zip", file(&old)),
        ("/files/camp-1.1.zip", file(&new)),
    ]);
    let view = bench.add(&server.at("/mods"));
    assert_eq!((view.config.format, view.count), (Format::Html, 3));
    assert_eq!(view.config.name, "Some mods");
    let key = bench.key("The camp");
    let own = bench.detail("The camp");
    assert_eq!(own.files.len(), 1);
    assert_eq!(own.files[0].sha256.as_ref(), Some(&old_hash));
    assert!(own.description_html.contains("Put up a tent"));

    let done = bench.install(&key, Wish::default(), &never).unwrap();
    let installed = done.installed.unwrap();
    assert_eq!(installed.version.as_deref(), Some("1.0"));
    assert_eq!(installed.source_name, "Some mods");
    assert_eq!(installed.files, ["mods/Camp.asi", "scripts/camp.luau"]);
    assert_eq!(bench.read("scripts/camp.luau"), b"v1");
    assert_eq!(
        *bench.stages.borrow(),
        [Stage::Resolving, Stage::Downloading, Stage::Extracting, Stage::Installing]
    );
    assert_eq!(fs::read_dir(bench.sources.cache.files()).unwrap().count(), 0);
    assert!(bench.updates().updates.is_empty());

    // The site has a newer one.
    server.put("/mods", listing("1.1"));
    server.put("/mod/camp", page("1.1", &new_hash));
    bench.later(&view);
    let check = bench.updates();
    assert!(check.failed.is_empty());
    let update = &check.updates[0];
    assert_eq!((&update.key, update.version.as_deref()), (&key, Some("1.1")));
    installer::set_enabled(&bench.places, &key, false).unwrap();
    let wish = Wish {
        file_id: Some(update.file_id.clone()),
        ..Wish::default()
    };
    let done = bench.install(&key, wish, &never).unwrap();
    assert!(!done.installed.unwrap().enabled, "it stays switched off");
    installer::set_enabled(&bench.places, &key, true).unwrap();
    assert_eq!(bench.read("scripts/camp.luau"), b"v2");
    assert!(bench.updates().updates.is_empty());

    // Without its source it stays, and can be removed.
    bench.sources.remove(&view.config.id).unwrap();
    assert!(bench.updates().updates.is_empty());
    assert_eq!(installer::list(&bench.places).unwrap().len(), 1);
    installer::uninstall(&bench.places, &key).unwrap();
    assert_eq!(bench.installed_files(), 0);
}

#[test]
fn a_file_behind_a_button_is_known_once_the_player_saved_it() {
    let bench = Bench::new();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
    let server = Server::start(&[
        ("/mods", listing("1.0")),
        ("/mod/camp", html(&format!(r##"<main><h1>The camp</h1><div><b>camp_full.zip</b> <i title="{hash}"></i> <a href="#">Download</a></div><div class="cf-turnstile"></div></main>"##))),
    ]);
    bench.add(&server.at("/mods"));
    let key = bench.key("The camp");
    // Something is there already: a question, and the file is not asked for again.
    fs::create_dir_all(bench.places.root.join("scripts")).unwrap();
    fs::write(bench.places.root.join("scripts/camp.luau"), b"mine").unwrap();
    let saved = bench.downloads.join("any name.zip");
    let report = bench
        .install(&key, Wish::default(), &|| fs::write(&saved, &made).unwrap())
        .unwrap();
    assert_eq!(report.conflicts[0].path, "scripts/camp.luau");
    assert_eq!(*bench.opened.borrow(), [server.at("/mod/camp")]);
    assert!(bench.stages.borrow().contains(&Stage::Waiting));
    fs::remove_file(&saved).unwrap();
    let wish = Wish {
        file_id: Some(report.file_id),
        overwrite: true,
        ..Wish::default()
    };
    assert!(bench.install(&key, wish, &never).unwrap().installed.is_some());
    assert_eq!(bench.read("scripts/camp.luau"), b"v1");
    assert_eq!(bench.read("mods/removed/camp.luau"), b"mine");
}

#[test]
fn a_file_that_nothing_is_known_of_is_the_players_word() {
    let bench = Bench::new();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
    let server = Server::start(&[("/mods", listing("1.0")), ("/mod/camp", html("<main><h1>The camp</h1><button>Download</button></main>"))]);
    bench.add(&server.at("/mods"));
    let key = bench.key("The camp");
    let saved = bench.downloads.join("camp.zip");
    let report = bench
        .install(&key, Wish::default(), &|| fs::write(&saved, &made).unwrap())
        .unwrap();
    assert!(report.installed.is_none());
    let candidate = report.candidate.unwrap();
    assert_eq!((candidate.name.as_str(), candidate.sha256), ("camp.zip", hash));
    assert_eq!(bench.installed_files(), 0);
    let wish = Wish {
        file_id: Some(report.file_id),
        path: Some(candidate.path),
        overwrite: false,
    };
    let done = bench.install(&key, wish, &never).unwrap();
    assert!(done.installed.is_some());
    assert!(done.notes.iter().any(|note| note.contains("no SHA-256")));
}

/// A catalog with one mod, whose file is at `/camp.zip`.
fn one_mod(hash: &str) -> Answer {
    json(&format!(
        r#"{{"mods":[{{"id":"camp","title":"Camp","homepage":"/camp","version":"1.0","download_url":"/camp.zip","sha256":"{hash}"}}]}}"#
    ))
}

#[test]
fn a_download_that_a_site_refuses_goes_to_the_browser() {
    let refusals = [
        ("a page", html("<h1>Log in to download</h1>"), "User-agent: *\n"),
        ("a check", status(403, "<title>Just a moment...</title>"), ""),
        ("no entry", status(401, ""), ""),
        ("robots.txt", file(b"never sent"), "User-agent: *\nDisallow: /*.zip$\n"),
    ];
    for (what, refusal, robots) in refusals {
        let bench = Bench::new();
        let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
        let server = Server::start(&[
            ("/robots.txt", answer("text/plain", robots)),
            ("/a.json", one_mod(&hash)),
            ("/camp.zip", refusal),
        ]);
        bench.add(&server.at("/a.json"));
        let saved = bench.downloads.join("camp.zip");
        let done = bench
            .install(&bench.key("Camp"), Wish::default(), &|| fs::write(&saved, &made).unwrap())
            .unwrap();
        assert!(done.installed.is_some(), "{what}");
        assert_eq!(*bench.opened.borrow(), [server.at("/camp")], "{what}");
        if what == "robots.txt" {
            assert_eq!(server.asked("/camp.zip"), 0);
        }
    }
}

#[test]
fn githubs_interface_is_asked_for_the_file_alone() {
    let server = Server::start(&[("/api/assets/1", file(b"zip")), ("/camp.zip", file(b"zip"))]);
    let http = Http::for_source(&server.url)
        .unwrap()
        .with_github_at(server.at("/api"));
    for (path, accept) in [
        ("/api/assets/1", "application/octet-stream"),
        ("/camp.zip", "application/octet-stream, */*;q=0.8"),
    ] {
        http.open(&server.at(path), 0).unwrap();
        let asked = server.asked.lock().unwrap();
        let sent = asked.iter().find(|(own, ..)| own == path).unwrap();
        assert_eq!(sent.3, accept, "{path}");
    }
}

#[test]
fn a_download_that_breaks_off_goes_on() {
    let bench = Bench::new();
    let content: Vec<u8> = (0..400_000u32).map(|n| (n * 7 % 251) as u8).collect();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", &content)]);
    let broken = Answer {
        breaks_after: Some(made.len() / 2),
        ..file(&made)
    };
    let server = Server::start(&[("/a.json", one_mod(&hash)), ("/camp.zip", broken)]);
    bench.add(&server.at("/a.json"));
    let done = bench.install(&bench.key("Camp"), Wish::default(), &never).unwrap();
    assert!(done.installed.is_some());
    assert_eq!(bench.read("scripts/camp.luau"), content);
    let asked = server.asked.lock().unwrap();
    let ranges: Vec<_> = asked
        .iter()
        .filter(|(path, ..)| path == "/camp.zip")
        .map(|(_, _, range, _)| range.clone())
        .collect();
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0], None);
    assert!(ranges[1].as_ref().unwrap().starts_with("bytes="));
}

#[test]
fn a_wrong_or_unsafe_file_changes_nothing() {
    let bench = Bench::new();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
    let (evil, evil_hash) = bench.zip("evil.zip", &[("../../evil.asi", b"x"), ("scripts/a.luau", b"x")]);
    let server = Server::start(&[("/a.json", one_mod(&evil_hash)), ("/camp.zip", file(&made))]);
    let view = bench.add(&server.at("/a.json"));
    let refusal = || {
        let error = bench.install(&bench.key("Camp"), Wish::default(), &never).unwrap_err();
        format!("{error:#}")
    };
    assert!(refusal().contains("SHA-256"));
    server.put("/camp.zip", file(&evil));
    assert!(refusal().contains("not safe"));
    server.put("/camp.zip", status(404, ""));
    assert!(refusal().contains("no such page") || refusal().contains("not safe"));
    server.put("/a.json", one_mod(&hash));
    bench.sync(&view, false);
    assert!(refusal().contains("no such page"));
    assert_eq!(bench.installed_files(), 0);
    assert!(!bench.tmp.path().join("evil.asi").exists());
}

#[test]
fn cancel_does_not_wait_for_a_silent_site() {
    let bench = Bench::new();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
    let silent = Answer {
        falls_silent: true,
        ..file(&made)
    };
    let server = Server::start(&[("/a.json", one_mod(&hash)), ("/camp.zip", silent)]);
    bench.add(&server.at("/a.json"));
    let key = bench.key("Camp");
    let (own, asked) = (key.clone(), server.asked.clone());
    let player = std::thread::spawn(move || {
        while !asked.lock().unwrap().iter().any(|(path, ..)| path == "/camp.zip") {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(transfer::cancel(&own));
        std::time::Instant::now()
    });
    let error = bench.install(&key, Wish::default(), &never).unwrap_err();
    assert!(error.is::<Cancelled>(), "{error:#}");
    assert!(player.join().unwrap().elapsed() < Duration::from_secs(3));
    assert_eq!(fs::read_dir(bench.sources.cache.files()).unwrap().count(), 0);
}

// ---------------------------------------------------------------- pictures --

/// A card as many sites write it: with classes of its own, and a picture that
/// comes late.
fn late_card(n: usize) -> String {
    format!(
        r#"<article class="mod post-{n} category-{}"><a href="/mod/{n}"><img src="/img/placeholder.svg" data-src="/img/{n}.jpg?w=300,h=200"></a><h2><a href="/mod/{n}">Mod {n}</a></h2></article>"#,
        n % 5
    )
}

#[test]
fn all_pages_of_a_site_are_read_with_their_pictures() {
    let (all, per_page) = (82, 11);
    let last = usize::div_ceil(all, per_page);
    let pages: Vec<(String, Answer)> = (1..=last)
        .map(|n| {
            let cards: String = ((n - 1) * per_page + 1..=(n * per_page).min(all)).map(late_card).collect();
            let links: String = [1, n - 1, n, n + 1, last]
                .iter()
                .filter(|to| (1..=last).contains(*to))
                .map(|to| format!(r#"<a href="/mods?page={to}">{to}</a> "#))
                .collect();
            let path = if n == 1 { "/mods".to_owned() } else { format!("/mods?page={n}") };
            (path, html(&format!("<main><div>{cards}</div><p>{links}</p></main>")))
        })
        .collect();
    let pages: Vec<(&str, Answer)> = pages.iter().map(|(path, page)| (path.as_str(), page.clone())).collect();
    let server = Server::start(&pages);
    let bench = Bench::new();
    let mut view = bench.add(&server.at("/mods"));
    assert_eq!((view.count, view.has_more), (11, true));
    // As the page of the launcher goes on by itself.
    let mut rounds = 0;
    while view.has_more {
        view = bench.sync(&view, true);
        rounds += 1;
        assert!(rounds < 10 && view.status == HealthStatus::Ok);
    }
    assert_eq!(view.count, all);
    assert!((2..=last).all(|n| server.asked(&format!("/mods?page={n}")) == 1));
    let index = bench.sources.cache.index(&view.config.id);
    let has_picture = |own: &StoredMod| own.thumbnail.as_ref().is_some_and(|url| url.contains(".jpg"));
    assert!(index.mods.iter().all(has_picture));
    let shown = bench.browse(BrowseQuery { page: 9, ..BrowseQuery::default() }).mods;
    assert_eq!(shown.len(), all);
    assert!(shown.iter().all(|item| item.pictures == 1 && !item.picture_on_page));
}

#[test]
fn a_site_that_repeats_its_list_is_not_read_for_ever() {
    let cards: String = (1..5).map(late_card).collect();
    let page = html(&format!("<main>{cards}<button>Load more</button></main>"));
    let paths = ["/mods", "/mods?page=2", "/mods?page=3", "/mods?page=4"];
    let server = Server::start(&paths.map(|path| (path, page.clone())));
    let bench = Bench::new();
    let view = bench.add(&server.at("/mods"));
    assert!(view.has_more);
    let view = bench.sync(&view, true);
    assert_eq!((view.count, view.has_more, view.status), (4, false, HealthStatus::Ok));
    assert_eq!(server.asked("/mods?page=4"), 0);
}

#[test]
fn a_front_page_goes_further_than_its_feed() {
    let entries: String = (1..=3)
        .map(|n| format!("<item><title>Mod {n}</title><link>{{url}}/mod/{n}</link></item>"))
        .collect();
    let feed = format!(r#"<rss version="2.0"><channel><title>New</title>{entries}</channel></rss>"#);
    let feed = answer("application/rss+xml", feed);
    let link = r#"<link rel="alternate" type="application/rss+xml" href="/feed">"#;
    let cards: String = (1..=6).map(late_card).collect();
    let front = |cards: &str| html(&format!("{link}<main>{cards}</main>"));
    let server = Server::start(&[("/", front(&cards)), ("/feed", feed.clone())]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/"));
    assert_eq!((view.config.format, view.count), (Format::Html, 6));
    // Where the front page is about something else, the feed is still the list.
    let server = Server::start(&[("/", front(&cards.replace("/mod/", "/news/"))), ("/feed", feed)]);
    assert_eq!(bench.add(&server.at("/")).config.format, Format::Feed);
}

#[test]
fn a_list_without_pictures_has_those_of_the_mods_pages() {
    let png = b"\x89PNG\r\n\x1a\nrest";
    let cards: String = ["camp", "boat", "fire"]
        .iter()
        .map(|name| format!(r#"<li><h2><a href="/mod/{name}">The {name}</a></h2></li>"#))
        .collect();
    let camp = r#"<meta property="og:image" content="/camp.png"><main><h1>The camp</h1></main>"#;
    let server = Server::start(&[
        ("/mods", html(&format!("<main><ul>{cards}</ul></main>"))),
        ("/mod/camp", html(camp)),
        ("/mod/boat", html("<main><h1>The boat</h1></main>")),
        ("/camp.png", answer("image/png", *png)),
    ]);
    let bench = Bench::new();
    let view = bench.add(&server.at("/mods"));
    let item = |title: &str| {
        let all = bench.browse(BrowseQuery::default()).mods;
        all.into_iter().find(|item| item.title == title).unwrap()
    };
    let get = |title: &str| picture(&bench.sources, &http_for, &format!("/{}-t", item(title).key));
    assert!(item("The camp").picture_on_page && item("The camp").pictures == 0);
    assert_eq!(server.asked("/mod/camp"), 0, "only when it is looked at");
    // Nobody opened the mod.
    assert_eq!(get("The camp"), Some((png.to_vec(), "image/png")));
    assert!(!item("The camp").picture_on_page && item("The camp").pictures == 1);
    // Read again, the list still has none, and the picture stays.
    bench.sync(&view, false);
    assert!(get("The camp").is_some());
    assert_eq!((server.asked("/mod/camp"), server.asked("/camp.png")), (1, 1));
    // Pages without a picture, or that are not there, are not asked again and again.
    for (title, path) in [("The boat", "/mod/boat"), ("The fire", "/mod/fire")] {
        assert!(get(title).is_none() && get(title).is_none());
        assert_eq!(server.asked(path), 1, "{title}");
    }
}

#[test]
fn pictures_come_through_the_launcher_and_are_kept() {
    let png = b"\x89PNG\r\n\x1a\nrest";
    let server = Server::start(&[
        ("/a.json", json(r#"{"mods":[{"id":"camp","title":"Camp","thumbnails":["t.png"],"screenshots":["1.png","2.svg"]},
          {"id":"x","title":"Private","adult":true,"thumbnails":["t.png"]}]}"#)),
        ("/t.png", answer("image/png", *png)),
        ("/1.png", answer("text/html", *png)),
        ("/2.svg", answer("image/svg+xml", "<svg onload='x()'/>")),
    ]);
    let bench = Bench::new();
    bench.add(&server.at("/a.json"));
    let get = |path: &str| picture(&bench.sources, &http_for, path);
    let camp = bench.key("Camp");
    assert_eq!(get(&format!("/{camp}-t")), Some((png.to_vec(), "image/png")));
    assert_eq!(get(&format!("/{camp}-t")), Some((png.to_vec(), "image/png")));
    assert_eq!(server.asked("/t.png"), 1);
    assert!(get(&format!("/{camp}-0")).is_some());
    assert!(get(&format!("/{camp}-1")).is_none(), "no documents");
    assert!(get(&format!("/{}-t", bench.key("Private"))).is_none());
    for bad in ["/", "/x-t", "/../../a-0", &format!("/{camp}-9"), &format!("/{camp}-http://127.0.0.1/")] {
        assert!(get(bad).is_none(), "{bad}");
    }
}

// ------------------------------------------------------------ for the page --

/// `src/marketplace/types.ts` reads these names.
#[test]
fn the_page_gets_the_names_it_reads() {
    let keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys.join(" ")
    };
    let server = Server::start(&[("/a.json", one_mod(&"ab".repeat(32)))]);
    let bench = Bench::new();
    bench.add(&server.at("/a.json"));
    let json = serde_json::to_value(bench.browse(BrowseQuery::default())).unwrap();
    assert_eq!(keys(&json), "categories hasDownloads hasMore mods sources tags total");
    let item = "adult author categories downloads fileSizeBytes key license pageUrl pictureOnPage pictures rating summary tags title updatedAt version";
    assert_eq!(keys(&json["mods"][0]), item);
    assert_eq!(
        keys(&json["sources"][0]),
        "addedAt count enabled endpoint format hasMore id message name retryAt stale status syncedAt url"
    );
    assert_eq!(json["sources"][0]["status"], "ok");
    let detail = detail_of(bench.detail("Camp"), "Example".into());
    let json = serde_json::to_value(detail).unwrap();
    assert_eq!(json["sourceName"], "Example");
    assert_eq!(json["files"][0]["delivery"]["kind"], "direct");
    assert_eq!(
        keys(&json["files"][0]),
        "date delivery id latest name sha256 sizeBytes variant version"
    );
    let query: BrowseQuery = serde_json::from_str(
        r#"{"query":"a","source":null,"category":"Cars","tag":null,"sort":"first","first":["0123456789abcdef-0123456789abcdef"],"page":2}"#,
    )
    .unwrap();
    assert_eq!((query.sort, query.page, query.first.len()), (Sort::First, 2, 1));
    for bad in ["x-y", "0123456789abcdef-../..", "0123456789abcdef"] {
        assert!(bad.parse::<ModKey>().is_err(), "{bad}");
    }
}

#[test]
fn one_source_that_cannot_be_asked_leaves_the_other_updates() {
    let bench = Bench::new();
    let page = |name: &str, version: &str| {
        html(&format!(r#"<main><h1>The {name} v{version}</h1><p>Something for the long coast.</p><p><a href="/files/{name}-{version}.zip">Get it</a></p></main>"#))
    };
    let start = |name: &str| {
        let (made, _) = bench.zip(&format!("{name}.zip"), &[(&format!("scripts/{name}.luau"), name.as_bytes())]);
        let server = Server::start(&[
            ("/mods", listing("1.0")),
            (&format!("/mod/{name}"), page(name, "1.0")),
            (&format!("/files/{name}-1.0.zip"), file(&made)),
        ]);
        let view = bench.add(&server.at("/mods"));
        let title = format!("The {name}");
        let all = bench.browse(BrowseQuery::default()).mods;
        let own = all.into_iter().find(|item| item.title == title && item.key.source == view.config.id);
        let key = own.unwrap().key;
        assert!(bench.install(&key, Wish::default(), &never).unwrap().installed.is_some());
        server.put("/mods", listing("1.1"));
        server.put(&format!("/mod/{name}"), page(name, "1.1"));
        bench.later(&view);
        (server, view, key)
    };
    let (_camp_server, camp, camp_key) = start("camp");
    let (_boat_server, boat, boat_key) = start("boat");
    // Whichever of the two comes first.
    for (broken, title, other) in [(&camp, "The camp", &boat_key), (&boat, "The boat", &camp_key)] {
        let http = |url: &str| if url == broken.config.url { anyhow::bail!("no") } else { http_for(url) };
        let check = check_updates(&bench.sources, &http, &bench.places).unwrap();
        assert_eq!(check.failed, [title]);
        let found: Vec<_> = check.updates.iter().map(|update| &update.key).collect();
        assert_eq!(found, [other]);
    }
}

#[test]
fn default_source_presets_decode_to_valid_https_urls() {
    let urls = sources::default_source_urls();
    assert_eq!(urls.len(), 2);
    for raw in &urls {
        let parsed = reqwest::Url::parse(raw).expect("preset must be a valid URL");
        assert_eq!(parsed.scheme(), "https");
        let host = parsed.host_str().expect("preset must have a host");
        assert!(host.contains('.'));
    }
    assert_ne!(urls[0], urls[1]);
}

#[test]
fn add_presets_adds_skips_duplicates_and_keeps_going_on_error() {
    let bench = Bench::new();
    let first = Server::start(&[("/mods", listing("1.0"))]);
    let second = Server::start(&[("/mods/", listing("2.0"))]);
    let broken = Server::start(&[("/broken", status(500, "down"))]);

    let urls = vec![
        first.at("/mods"),
        broken.at("/broken"),
        second.at("/mods/"),
    ];
    let report = bench.sources.add_presets(&urls, http_for).unwrap();
    assert_eq!(report.added.len(), 2);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.errors.len(), 1);
    assert_eq!(bench.sources.list().unwrap().len(), 2);

    // Repeating (even with/without trailing slash) skips already-added sources.
    let repeat_urls = vec![
        first.at("/mods/"),
        second.at("/mods"),
        broken.at("/broken"),
    ];
    let second_report = bench.sources.add_presets(&repeat_urls, http_for).unwrap();
    assert!(second_report.added.is_empty());
    assert_eq!(second_report.skipped, 2);
    assert_eq!(second_report.errors.len(), 1);
    assert_eq!(bench.sources.list().unwrap().len(), 2);
}

#[test]
fn the_regional_source_is_one_for_chinese_alone() {
    assert!(["zh-CN", "zh-TW"].into_iter().all(in_chinese));
    assert!(!["", "auto", "zh", "en", "ja", "ko", "vi", "pt-BR"].into_iter().any(in_chinese));
    let url = source_url(&sources::regional_source_url()).unwrap();
    assert_eq!((url.scheme(), url.path().ends_with("/mods.json")), ("https", true));
    assert!(!sources::default_source_urls().contains(&url.to_string()));
}

/// A launcher in Chinese or not, with the server's catalog as the regional one.
fn in_language(bench: &Bench, server: &Server, chinese: bool) -> Sources {
    let sources = Sources { regional: server.at("/r.json"), in_region: chinese, ..bench.sources.clone() };
    sources.offer_regional().unwrap();
    sources
}

#[test]
fn the_regional_source_is_there_in_its_language_and_asked_in_no_other() {
    let server = Server::start(&[("/r.json", json(TWO))]);
    let bench = Bench::new();
    assert!(in_language(&bench, &server, false).views().unwrap().is_empty());
    assert!(!bench.sources.path.exists(), "in another language nothing is written");

    let chinese = in_language(&bench, &server, true);
    let views = chinese.views().unwrap();
    assert_eq!(views.len(), 1);
    assert!(views[0].config.enabled && views[0].stale && views[0].count == 0);
    assert_eq!(server.asked("/r.json"), 0, "it is read as the others are, not when it is put in");
    let id = views[0].config.id.clone();
    assert_eq!(chinese.sync(&http_for(&server.at("/r.json")).unwrap(), &id, false).unwrap().count, 2);
    let asked = server.asked("/r.json");
    let key: ModKey = browse(&chinese, &BrowseQuery::default()).unwrap().mods[0].key.clone();

    // In another language nothing leads to it, though it was read before.
    let other = in_language(&bench, &server, false);
    let all = browse(&other, &BrowseQuery::default()).unwrap();
    assert!(all.mods.is_empty() && all.sources.is_empty());
    assert!(other.get(&id).is_err());
    assert!(other.sync(&http_for(&server.at("/r.json")).unwrap(), &id, false).is_err());
    assert!(picture(&other, &|_| panic!("asked"), &format!("/{key}-t")).is_none());
    assert_eq!(server.asked("/r.json"), asked);

    // Back again it is the same one, with what it had, and no second one.
    let back = in_language(&bench, &server, true).views().unwrap();
    assert_eq!((back.len(), back[0].config.id.as_str(), back[0].count), (1, id.as_str(), 2));
}

#[test]
fn updates_ask_the_regional_source_in_its_language_only() {
    let bench = Bench::new();
    let (made, hash) = bench.zip("made.zip", &[("scripts/camp.luau", b"v1")]);
    let server = Server::start(&[
        ("/r.json", json(&format!(r#"{{"mods":[{{"id":"camp","title":"Camp","version":"1.0","download_url":"/c.zip","sha256":"{hash}"}}]}}"#))),
        ("/c.zip", file(&made)),
    ]);
    let mut bench = bench;
    bench.sources = in_language(&bench, &server, true);
    let own = bench.sources.views().unwrap().remove(0);
    bench.sync(&own, false);
    assert!(installer::entries(&bench.places).unwrap().is_empty(), "nothing is installed by itself");
    assert_eq!(server.asked("/c.zip"), 0);
    let key = bench.key("Camp");
    bench.install(&key, Wish::default(), &|| ()).unwrap();
    let other = in_language(&bench, &server, false);
    let check = check_updates(&other, &|_| panic!("asked"), &bench.places).unwrap();
    assert!(check.updates.is_empty() && check.failed.is_empty());
    assert_eq!(installer::entries(&bench.places).unwrap().len(), 1, "what is installed stays");
    assert!(check_updates(&bench.sources, &http_for, &bench.places).unwrap().failed.is_empty());
}

#[test]
fn the_regional_source_stays_off_or_gone() {
    let server = Server::start(&[("/r.json", json(TWO))]);
    let bench = Bench::new();
    let first = in_language(&bench, &server, true);
    let id = first.views().unwrap()[0].config.id.clone();
    first.set_enabled(&id, false).unwrap();
    for chinese in [true, false, true] {
        let now = in_language(&bench, &server, chinese).views().unwrap();
        assert_eq!(now.len(), usize::from(chinese));
        assert!(now.iter().all(|own| !own.config.enabled && !own.stale));
    }
    first.remove(&id).unwrap();
    for chinese in [true, false, true] {
        assert!(in_language(&bench, &server, chinese).views().unwrap().is_empty());
    }
    // The player may still add it, and then it is as any other.
    bench.add(&server.at("/r.json"));
    assert_eq!(in_language(&bench, &server, false).views().unwrap().len(), 1);
}

#[test]
fn one_the_player_added_is_theirs_in_every_language() {
    let page = r#"<link rel="alternate" type="application/json" href="/r.json"><main></main>"#;
    let server = Server::start(&[("/r.json", json(TWO)), ("/", html(page)), ("/other.json", json(TWO))]);
    // By its address or by the site's, before it would have been given.
    for path in ["/r.json", "/"] {
        let bench = Bench::new();
        let own = bench.add(&server.at(path));
        bench.add(&server.at("/other.json"));
        for chinese in [true, false] {
            let now = in_language(&bench, &server, chinese).views().unwrap();
            assert_eq!(now.len(), 2);
            assert_eq!(now[0].config, own.config);
        }
        // Removed in another language, it is not given afterwards.
        in_language(&bench, &server, false).remove(&own.config.id).unwrap();
        assert_eq!(in_language(&bench, &server, true).views().unwrap().len(), 1);

        // Removed before it ever was in Chinese.
        let bench = Bench::new();
        let own = bench.add(&server.at(path));
        in_language(&bench, &server, false).remove(&own.config.id).unwrap();
        assert!(in_language(&bench, &server, true).views().unwrap().is_empty());
    }
    // Given first and added by hand afterwards, in Chinese and out of it.
    for path in ["/r.json", "/"] {
        let bench = Bench::new();
        let chinese = in_language(&bench, &server, true);
        let id = chinese.views().unwrap()[0].config.id.clone();
        let wanted = Wanted { url: server.at(path), ..Wanted::default() };
        let http = http_for(&wanted.url).unwrap();
        assert!(chinese.add(&http, &wanted).unwrap_err().to_string().contains("there already"));
        let own = in_language(&bench, &server, false).add(&http, &wanted).unwrap();
        assert!(path == "/" || own.config.id == id, "what was installed from it stays its own");
        for region in [false, true] {
            assert_eq!(in_language(&bench, &server, region).views().unwrap().len(), 1);
        }
    }
}

#[test]
#[ignore = "asks the real regional source"]
fn the_real_regional_source_is_read() {
    let mut bench = Bench::new();
    bench.sources.regional = sources::regional_source_url();
    bench.sources.in_region = true;
    bench.sources.offer_regional().unwrap();
    let own = bench.sources.views().unwrap().remove(0);
    let read = bench.sync(&own, false);
    assert_eq!((read.status, read.message), (HealthStatus::Ok, None));
    let index = bench.sources.cache.index(&own.config.id);
    println!("{} mods", read.count);
    assert!(read.count > 100);
    assert!(index.mods.iter().all(|own| own.files.iter().all(|file| file.sha256.is_some())));
    assert!(index.mods.iter().all(|own| own.files.iter().all(|file| matches!(file.delivery, Delivery::Page { .. }))));
}

#[test]
fn the_most_downloaded_come_first_and_uncounted_ones_last() {
    let server = Server::start(&[
        ("/a.json", json(r#"{"mods":[{"id":1,"title":"None","updated_at":"2026-12-05"},{"id":2,"title":"Few","downloads":3},{"id":3,"title":"Many","downloads":40}]}"#)),
        ("/b.json", json(r#"{"mods":[{"id":1,"title":"Zero","downloads":0}]}"#)),
    ]);
    let query = || BrowseQuery { sort: Sort::Downloads, ..BrowseQuery::default() };
    let bench = Bench::new();
    bench.add(&server.at("/b.json"));
    assert!(!bench.browse(query()).has_downloads, "zeros alone say nothing");
    bench.add(&server.at("/a.json"));
    assert!(bench.browse(query()).has_downloads);
    assert_eq!(bench.titles(query()), ["Many", "Few", "Zero", "None"]);
}

#[test]
fn old_names_of_the_regional_source_give_way_and_chosen_ones_stay() {
    let server = Server::start(&[("/r.json", json(TWO)), ("/other.json", json(TWO))]);
    let long = concat!("Vre+ / G", "TA VI 中文玩家社区").to_string();
    for (name, renamed) in [("Vre+", true), (long.as_str(), true), ("Vre+ / My 中文玩家社区", false), ("My mods", false)] {
        let bench = Bench::new();
        let own = in_language(&bench, &server, true);
        let mut wanted = Wanted { url: server.at("/r.json"), name: name.into(), format: None };
        let id = own.views().unwrap()[0].config.id.clone();
        assert_eq!(own.views().unwrap()[0].config.name, sources::REGIONAL_NAME);
        own.edit(&http_for(&wanted.url).unwrap(), &id, &wanted).unwrap();
        // Another source of that name is the player's.
        wanted.url = server.at("/other.json");
        own.add(&http_for(&wanted.url).unwrap(), &wanted).unwrap();
        assert_eq!(own.rename_regional().unwrap(), renamed);
        assert!(!own.rename_regional().unwrap(), "once");
        let names: Vec<String> = own.views().unwrap().into_iter().map(|own| own.config.name).collect();
        assert_eq!(names, [if renamed { sources::REGIONAL_NAME } else { name }, name]);
    }
}
