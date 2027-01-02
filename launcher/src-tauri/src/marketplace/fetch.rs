//! How the launcher asks a source the player added: under its own name, one
//! request after the other, and only what the site's robots.txt lets programs
//! read. A site that answers with a challenge or asks for fewer requests is left
//! alone; nothing here tries to get past either.

use std::{
    collections::HashMap,
    fmt,
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use reqwest::{
    StatusCode, Url,
    blocking::{Client, Response},
    dns::{Addrs, Name, Resolve, Resolving},
    header::{self, HeaderMap},
    redirect::Policy,
};

use tauri::async_runtime;

use super::{cache::now as unix_now, robots::Robots, types::HealthStatus};

const USER_AGENT: &str = concat!("TequilaLauncher/", env!("CARGO_PKG_VERSION"));
const GITHUB_API: &str = "https://api.github.com";

const MOST_PAGE: u64 = 16 * 1024 * 1024;
const MOST_IMAGE: u64 = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
const MOST_REDIRECTS: usize = 5;
/// Between two pages of the same site, unless its robots.txt wants more.
const PAUSE: Duration = Duration::from_millis(700);
/// The longest a site is left alone, whatever it asks, in seconds.
pub const LONGEST_WAIT: u64 = 3600;
const ROBOTS_AGE: Duration = Duration::from_secs(3600);
/// Pictures that load at the same time, as a browser does.
const PICTURES_AT_ONCE: usize = 4;

/// Why a site gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Challenge,
    Robots,
    /// Until when, in seconds since 1970.
    RateLimited(Option<u64>),
    /// A page came where a file was asked for.
    Gate,
    Status(u16),
    Network(String),
    /// Not an address the launcher asks.
    Address(String),
    /// It answered, but there is nothing in it that is understood.
    Format(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Challenge => {
                write!(f, "The site asks for a check that only a browser can pass")
            }
            FetchError::Robots => write!(
                f,
                "The site's robots.txt asks programs not to read this page"
            ),
            FetchError::RateLimited(_) => write!(
                f,
                "The site asked for fewer requests. Try again in a few minutes"
            ),
            FetchError::Gate => write!(f, "The site gives this file only to people on its page"),
            FetchError::Status(404 | 410) => write!(f, "The site has no such page"),
            FetchError::Status(code) => write!(f, "The site answered with an error ({code})"),
            FetchError::Network(why) => write!(f, "The site could not be reached: {why}"),
            FetchError::Address(why) => write!(f, "{why}"),
            FetchError::Format(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for FetchError {}

impl FetchError {
    pub fn status(&self) -> HealthStatus {
        match self {
            FetchError::Challenge | FetchError::Gate => HealthStatus::Challenge,
            FetchError::Robots => HealthStatus::Robots,
            FetchError::RateLimited(_) => HealthStatus::RateLimited,
            _ => HealthStatus::Error,
        }
    }

    /// A person in a browser may get what a program did not.
    pub fn wants_a_person(&self) -> bool {
        matches!(
            self,
            FetchError::Challenge
                | FetchError::Robots
                | FetchError::Gate
                | FetchError::Status(401 | 403)
        )
    }
}

// --------------------------------------------------------------- addresses --

/// This PC or the network it is in.
fn is_local(url: &Url) -> bool {
    match url.host() {
        // (`localhost.` is the same name, written out in full.)
        Some(url::Host::Domain(name)) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(ip)) => is_local_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => is_local_ip(IpAddr::V6(ip)),
        None => false,
    }
}

fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            // 0.0.0.0/8 is this network, 100.64.0.0/10 the provider's own (CGNAT).
            a == 0
                || (a == 100 && b & 0xC0 == 64)
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ipv4_inside(ip).is_some_and(|ip| is_local_ip(IpAddr::V4(ip)))
        }
    }
}

/// The IPv4 address an IPv6 one leads to: mapped (`::ffff:0:0/96`), by NAT64
/// (`64:ff9b::/96`) or by 6to4 (`2002::/16`).
fn ipv4_inside(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let from = |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
    match ip.segments() {
        [0x64, 0xFF9B, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..] => Some(from(high, low)),
        _ => ip.to_ipv4_mapped(),
    }
}

const INTO_OWN_NETWORK: &str = "The source points into your own network";

/// A name whose every address is in the player's own network.
#[derive(Debug)]
struct OwnNetwork;

impl fmt::Display for OwnNetwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(INTO_OWN_NETWORK)
    }
}

impl std::error::Error for OwnNetwork {}

/// What of a name's addresses may be asked.
fn reachable(found: Vec<SocketAddr>, allow_local: bool) -> Result<Vec<SocketAddr>, OwnNetwork> {
    let had_some = !found.is_empty();
    let kept: Vec<_> = found
        .into_iter()
        .filter(|at| allow_local || !is_local_ip(at.ip()))
        .collect();
    if had_some && kept.is_empty() { Err(OwnNetwork) } else { Ok(kept) }
}

/// Looks names up for the client, which connects to these addresses and no
/// others: a name that is checked and then leads elsewhere gets nowhere.
struct Names {
    allow_local: bool,
}

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_local = self.allow_local;
        Box::pin(async move {
            let look_up = move || (name.as_str(), 0).to_socket_addrs().map(Vec::from_iter);
            let found = async_runtime::spawn_blocking(look_up).await??;
            Ok(Box::new(reachable(found, allow_local)?.into_iter()) as Addrs)
        })
    }
}

/// A source's address as the player typed it.
pub fn source_url(text: &str) -> Result<Url, FetchError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(FetchError::Address("Enter the address of a source".into()));
    }
    let full = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let mut url = Url::parse(&full)
        .map_err(|_| FetchError::Address(format!("{text} is not a web address")))?;
    url.set_fragment(None);
    let http = Http::for_url(&url)?;
    http.check(&url)?;
    let has_name = match url.host() {
        Some(url::Host::Domain(name)) => name.contains('.') || is_local(&url),
        Some(_) => true,
        None => false,
    };
    if !has_name {
        return Err(FetchError::Address(format!("{text} is not a web address")));
    }
    Ok(url)
}

// ------------------------------------------------------------------ asking --

/// A page, where it was found in the end, and what its head said.
#[derive(Debug)]
pub struct Page {
    pub url: Url,
    pub body: String,
    /// WordPress says so how many lists there are.
    pub total_pages: Option<u32>,
}

/// A file that begins to arrive.
pub struct Opened {
    pub reader: Response,
    /// Of the whole file.
    pub total: Option<u64>,
    /// It goes on where it was asked to, not from the start.
    pub resumed: bool,
}

pub struct Http {
    client: Client,
    files: Client,
    /// A source on this PC may use plain http, and name others like it. No other
    /// source can make the launcher ask something in the player's own network.
    local: bool,
    github_api: String,
}

impl Http {
    fn new(local: bool) -> Result<Self, FetchError> {
        let build = |timeout: Option<Duration>| {
            Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(10))
                .timeout(timeout)
                // (Each step of a redirect is checked like the first.)
                .redirect(Policy::none())
                .dns_resolver(Arc::new(Names { allow_local: local }))
                .build()
                .map_err(|error| FetchError::Network(error.to_string()))
        };
        Ok(Http {
            client: build(Some(TIMEOUT))?,
            files: build(None)?,
            local,
            github_api: GITHUB_API.to_owned(),
        })
    }

    /// For a source with this address.
    pub fn for_url(url: &Url) -> Result<Self, FetchError> {
        Self::new(is_local(url))
    }

    pub fn for_source(url: &str) -> Result<Self, FetchError> {
        let url = Url::parse(url).map_err(|error| FetchError::Address(error.to_string()))?;
        Self::for_url(&url)
    }

    #[cfg(test)]
    pub fn with_github_at(mut self, url: String) -> Self {
        self.github_api = url;
        self
    }

    pub fn github_api(&self) -> &str {
        &self.github_api
    }

    fn check(&self, url: &Url) -> Result<(), FetchError> {
        let bad = |why: &str| Err(FetchError::Address(why.to_owned()));
        if !url.username().is_empty() || url.password().is_some() {
            return bad("An address with a password in it is not used");
        }
        let local = is_local(url);
        match url.scheme() {
            _ if local && !self.local => bad(INTO_OWN_NETWORK),
            "https" => Ok(()),
            "http" if local => Ok(()),
            "http" => bad("The address must start with https://"),
            _ => bad("This is not a web address"),
        }
    }

    pub fn page(&self, url: &str) -> Result<Page, FetchError> {
        let accept = "text/html, application/json, application/xml;q=0.9, */*;q=0.8";
        let (url, response) = self.ask(&self.client, url, &[(header::ACCEPT, accept)], true)?;
        let total_pages = response
            .headers()
            .get("x-wp-totalpages")
            .and_then(|value| value.to_str().ok()?.parse().ok());
        let body = read_all(response, MOST_PAGE)?;
        let body = String::from_utf8_lossy(&body).into_owned();
        Ok(Page {
            url,
            body,
            total_pages,
        })
    }

    /// A picture and its type, known by its first bytes.
    pub fn picture(&self, url: &str) -> Result<(Vec<u8>, &'static str), FetchError> {
        static LOADING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
        struct Turn;
        impl Drop for Turn {
            fn drop(&mut self) {
                *held(&LOADING.0) -= 1;
                LOADING.1.notify_one();
            }
        }
        let mut loading = LOADING
            .1
            .wait_while(held(&LOADING.0), |loading| *loading >= PICTURES_AT_ONCE)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *loading += 1;
        drop(loading);
        let _turn = Turn;
        let accept = "image/avif, image/webp, image/*;q=0.8";
        // (Old pages still write http; a browser asks for such a picture by https too.)
        let secure = secure_address(url);
        let url = secure.as_deref().unwrap_or(url);
        let (_, response) = self.ask(&self.client, url, &[(header::ACCEPT, accept)], false)?;
        let bytes = read_all(response, MOST_IMAGE)?;
        let kind = picture_type(&bytes)
            .ok_or_else(|| FetchError::Format("This is not a picture".into()))?;
        Ok((bytes, kind))
    }

    /// Starts a download, at `from` if the site can.
    pub fn open(&self, url: &str, from: u64) -> Result<Opened, FetchError> {
        let range = format!("bytes={from}-");
        // (Offered anything else too, GitHub answers with the asset's description.)
        let accept = if url.starts_with(&self.github_api) {
            "application/octet-stream"
        } else {
            "application/octet-stream, */*;q=0.8"
        };
        let mut head = vec![(header::ACCEPT, accept)];
        if from > 0 {
            head.push((header::RANGE, &range));
        }
        let (_, response) = self.ask(&self.files, url, &head, true)?;
        let html = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.to_ascii_lowercase().starts_with("text/html"));
        if html {
            return Err(FetchError::Gate);
        }
        let resumed = from > 0 && response.status() == StatusCode::PARTIAL_CONTENT;
        let rest = response.content_length();
        Ok(Opened {
            total: rest.map(|rest| if resumed { from + rest } else { rest }),
            resumed,
            reader: response,
        })
    }

    /// Asks, and follows where it is sent, by the same rules each time.
    fn ask(
        &self,
        client: &Client,
        url: &str,
        head: &[(header::HeaderName, &str)],
        paced: bool,
    ) -> Result<(Url, Response), FetchError> {
        let mut url = Url::parse(url)
            .map_err(|_| FetchError::Address(format!("{url} is not a web address")))?;
        for _ in 0..=MOST_REDIRECTS {
            self.check(&url)?;
            // (GitHub's interface is made for programs; robots.txt is about pages.)
            let is_api = url.as_str().starts_with(&self.github_api);
            let pause = if is_api {
                PAUSE
            } else {
                let robots = self.robots(&url)?;
                if !robots.allows(&url) {
                    return Err(FetchError::Robots);
                }
                robots.pause().unwrap_or(PAUSE).max(PAUSE)
            };
            let host = host_of(&url);
            let pause = match (paced, is_local(&url)) {
                (true, false) => pause,
                _ => Duration::ZERO,
            };
            take_turn(&host, pause)?;
            let mut request = client.get(url.clone()).header(header::ACCEPT_LANGUAGE, "en");
            for (name, value) in head {
                request = request.header(name, *value);
            }
            let response = request.send().map_err(network)?;
            if response.status().is_redirection() {
                let next = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|place| url.join(place).ok())
                    .ok_or(FetchError::Status(response.status().as_u16()))?;
                url = next;
                continue;
            }
            return match self.judge(response) {
                Err(error) => {
                    if let (FetchError::Challenge | FetchError::RateLimited(_), wait) = &error {
                        leave_alone(&host, *wait);
                    }
                    Err(error.0)
                }
                Ok(response) => Ok((url, response)),
            };
        }
        Err(FetchError::Network("it is sent in circles".into()))
    }

    /// What an answer is. An error comes with how long to leave the site alone.
    fn judge(&self, response: Response) -> Result<Response, (FetchError, Duration)> {
        let status = response.status();
        if status.is_success() && head_of(response.headers(), "cf-mitigated").is_none() {
            return Ok(response);
        }
        let headers = response.headers().clone();
        let now = unix_now();
        let wait = wait_of(&headers, now).clamp(60, LONGEST_WAIT);
        let body = read_all(response, 64 * 1024).unwrap_or_default();
        let error = match kind_of(status, &headers, &String::from_utf8_lossy(&body)) {
            FetchError::RateLimited(_) => FetchError::RateLimited(Some(now + wait)),
            error => error,
        };
        Err((error, Duration::from_secs(wait)))
    }

    /// The rules of the site `url` is on, asked for once an hour.
    fn robots(&self, url: &Url) -> Result<Arc<Robots>, FetchError> {
        type Known = HashMap<String, (Instant, Arc<Robots>)>;
        static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
        let origin = url.origin().ascii_serialization();
        if let Some((at, robots)) = held(&KNOWN).get_or_insert_default().get(&origin)
            && at.elapsed() < ROBOTS_AGE
        {
            return Ok(robots.clone());
        }
        let mut place = Url::parse(&format!("{origin}/robots.txt"))
            .map_err(|error| FetchError::Address(error.to_string()))?;
        let mut robots = Robots::default();
        for _ in 0..=MOST_REDIRECTS {
            self.check(&place)?;
            let response = self.client.get(place.clone()).send().map_err(network)?;
            let status = response.status();
            let next = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|to| place.join(to).ok());
            if status.is_redirection()
                && let Some(next) = next
            {
                place = next;
                continue;
            }
            // (RFC 9309: a site with trouble may have rules; one without the file has none.)
            if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
                return Err(FetchError::Status(status.as_u16()));
            }
            if status.is_success() {
                let text = read_all(response, 512 * 1024).unwrap_or_default();
                robots = Robots::parse(&String::from_utf8_lossy(&text));
            }
            break;
        }
        let robots = Arc::new(robots);
        held(&KNOWN)
            .get_or_insert_default()
            .insert(origin, (Instant::now(), robots.clone()));
        Ok(robots)
    }
}

/// The https address in place of an http one, but not on this PC.
fn secure_address(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let local = Url::parse(url).is_ok_and(|url| is_local(&url));
    (!local).then(|| format!("https://{rest}"))
}

fn network(error: reqwest::Error) -> FetchError {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&error);
    while let Some(why) = cause {
        if why.is::<OwnNetwork>() {
            return FetchError::Address(INTO_OWN_NETWORK.into());
        }
        cause = why.source();
    }
    FetchError::Network(if error.is_timeout() {
        "it took too long".into()
    } else if error.is_connect() {
        "there is no connection".into()
    } else {
        error.without_url().to_string()
    })
}

fn head_of(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_owned)
}

fn read_all(response: Response, most: u64) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    response
        .take(most + 1)
        .read_to_end(&mut body)
        .map_err(|error| FetchError::Network(error.to_string()))?;
    if body.len() as u64 > most {
        return Err(FetchError::Format("The answer is too large".into()));
    }
    Ok(body)
}

/// How long the site asks to be left alone, in seconds: what it says, or until
/// GitHub counts the requests anew.
fn wait_of(headers: &HeaderMap, now: u64) -> u64 {
    let number = |name| head_of(headers, name)?.trim().parse::<u64>().ok();
    if let Some(wait) = number("retry-after") {
        return wait;
    }
    match (number("x-ratelimit-remaining"), number("x-ratelimit-reset")) {
        (Some(0), Some(reset)) => reset.saturating_sub(now),
        _ => 300,
    }
}

/// What an answer that is not the page is, by its status and its first words.
fn kind_of(status: StatusCode, headers: &HeaderMap, body: &str) -> FetchError {
    let signs = [
        "<title>Just a moment",
        "cf-turnstile",
        "/cdn-cgi/challenge-platform/",
        "g-recaptcha",
        "h-captcha",
        "captcha-delivery",
    ];
    if head_of(headers, "cf-mitigated").is_some() || signs.iter().any(|sign| body.contains(sign)) {
        return FetchError::Challenge;
    }
    match status {
        StatusCode::TOO_MANY_REQUESTS => FetchError::RateLimited(None),
        // (GitHub's way to say it.)
        StatusCode::FORBIDDEN
            if head_of(headers, "x-ratelimit-remaining").as_deref() == Some("0") =>
        {
            FetchError::RateLimited(None)
        }
        status => FetchError::Status(status.as_u16()),
    }
}

/// (Not SVG: that is a document, which can do more than show a picture.)
pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    let brand = bytes.get(4..12).unwrap_or_default();
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ if brand == b"ftypavif" || brand == b"ftypavis" => Some("image/avif"),
        _ => None,
    }
}

// ------------------------------------------------------------------- turns --

/// Per site: when the next request may start.
static NEXT: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn host_of(url: &Url) -> String {
    let port = url.port_or_known_default().unwrap_or_default();
    format!("{}:{port}", url.host_str().unwrap_or_default())
}

/// Waits for this request's turn. A longer wait, which the site asked for, is an
/// error instead.
fn take_turn(host: &str, pause: Duration) -> Result<(), FetchError> {
    let wait = {
        let mut next = held(&NEXT);
        let now = Instant::now();
        let next = next
            .get_or_insert_default()
            .entry(host.to_owned())
            .or_insert(now);
        let at = (*next).max(now);
        if at - now > TIMEOUT {
            let until = unix_now() + (at - now).as_secs();
            return Err(FetchError::RateLimited(Some(until)));
        }
        *next = at + pause;
        at - now
    };
    thread::sleep(wait);
    Ok(())
}

fn leave_alone(host: &str, time: Duration) {
    held(&NEXT)
        .get_or_insert_default()
        .insert(host.to_owned(), Instant::now() + time);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_a_web_address() {
        let ok = |text: &str| source_url(text).unwrap().to_string();
        assert_eq!(ok("mods.example.com/list"), "https://mods.example.com/list");
        assert_eq!(ok(" https://example.com/a.json#x "), "https://example.com/a.json");
        assert_eq!(ok("http://127.0.0.1:8080/"), "http://127.0.0.1:8080/");
        assert_eq!(ok("http://localhost:1/a"), "http://localhost:1/a");
        for bad in [
            "",
            "mods",
            "http://example.com/",
            "ftp://example.com/",
            "file:///C:/Windows",
            "javascript:alert(1)",
            "https://name:word@example.com/",
            "https://",
        ] {
            assert!(source_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn no_site_can_reach_into_the_players_network() {
        let http = Http::for_source("https://example.com/").unwrap();
        for bad in [
            "http://127.0.0.1/",
            "https://127.0.0.1/",
            "https://localhost/",
            "https://192.168.1.1/",
            "https://10.0.0.1/",
            "https://169.254.169.254/",
            "https://[::1]/",
            "https://[::ffff:127.0.0.1]/",
            "https://[fd00::1]/",
            "https://[64:ff9b::7f00:1]/",
        ] {
            let error = http.page(bad).unwrap_err();
            assert!(matches!(error, FetchError::Address(_)), "{bad}: {error}");
        }
        for host in ["localhost.", "100.64.0.1", "0.1.2.3", "255.255.255.255"] {
            let error = http.page(&format!("https://{host}/")).unwrap_err();
            assert_eq!(error, FetchError::Address(INTO_OWN_NETWORK.into()), "{host}");
        }
    }

    #[test]
    fn local_addresses_are_known_in_every_form() {
        let local = |ip: &str| is_local_ip(ip.parse().unwrap());
        for ip in [
            "0.0.0.0",
            "0.1.2.3",
            "0.255.255.255",
            "10.0.0.1",
            "100.64.0.0",
            "100.127.255.255",
            "127.8.8.8",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "64:ff9b::192.168.1.1",
            "64:ff9b::100.64.0.1",
            "2002:7f00:1::1",
            "2002:c0a8:101::",
        ] {
            assert!(local(ip), "{ip}");
        }
        for ip in [
            "1.0.0.1",
            "8.8.8.8",
            "100.63.255.255",
            "100.128.0.0",
            "172.32.0.1",
            "255.255.255.254",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::8.8.8.8",
            "2002:808:808::1",
        ] {
            assert!(!local(ip), "{ip}");
        }
    }

    #[test]
    fn local_names_are_known_with_and_without_the_last_dot() {
        let local = |host: &str| is_local(&Url::parse(&format!("https://{host}/")).unwrap());
        for host in ["localhost", "LOCALHOST.", "a.localhost", "a.localhost.:8080"] {
            assert!(local(host), "{host}");
        }
        for host in ["example.com.", "localhost.example.com", "notlocalhost"] {
            assert!(!local(host), "{host}");
        }
    }

    #[test]
    fn a_name_that_leads_into_the_players_network_is_not_connected_to() {
        let at = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 0);
        let mixed = vec![at("127.0.0.1"), at("8.8.8.8"), at("::1")];
        assert_eq!(reachable(mixed.clone(), false).unwrap(), [at("8.8.8.8")]);
        assert_eq!(reachable(mixed.clone(), true).unwrap(), mixed);
        assert!(reachable(vec![at("192.168.1.1")], false).is_err());
        assert!(reachable(Vec::new(), false).unwrap().is_empty());

        // The client itself, past the check of the address: `localhost` stands for any such name.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://localhost:{}/", listener.local_addr().unwrap().port());
        let http = Http::new(false).unwrap();
        for client in [&http.client, &http.files] {
            let error = network(client.get(&url).send().unwrap_err());
            assert_eq!(error, FetchError::Address(INTO_OWN_NETWORK.into()));
        }
    }

    #[test]
    fn answers_are_told_apart() {
        let none = HeaderMap::new();
        let kind = |status: u16, headers: &HeaderMap, body: &str| {
            kind_of(StatusCode::from_u16(status).unwrap(), headers, body)
        };
        let moment = "<html><head><title>Just a moment...</title>";
        assert_eq!(kind(403, &none, moment), FetchError::Challenge);
        assert_eq!(kind(429, &none, ""), FetchError::RateLimited(None));
        assert_eq!(kind(403, &none, "no"), FetchError::Status(403));
        let mut spent = HeaderMap::new();
        spent.insert("x-ratelimit-remaining", "0".parse().unwrap());
        assert_eq!(kind(403, &spent, "{}"), FetchError::RateLimited(None));
        let mut mitigated = HeaderMap::new();
        mitigated.insert("cf-mitigated", "challenge".parse().unwrap());
        assert_eq!(kind(200, &mitigated, ""), FetchError::Challenge);
    }

    #[test]
    fn the_wait_is_the_one_the_site_names() {
        let wait = |names: &[(&'static str, &str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in names {
                headers.insert(*name, value.parse().unwrap());
            }
            wait_of(&headers, 1000)
        };
        let spent = ("x-ratelimit-remaining", "0");
        assert_eq!(wait(&[]), 300);
        assert_eq!(wait(&[("retry-after", "120"), spent, ("x-ratelimit-reset", "4000")]), 120);
        assert_eq!(wait(&[spent, ("x-ratelimit-reset", "2800")]), 1800);
        assert_eq!(wait(&[("x-ratelimit-remaining", "7"), ("x-ratelimit-reset", "2800")]), 300);
    }

    #[test]
    fn a_site_that_asked_for_rest_is_not_asked_again() {
        leave_alone("rest.example:443", Duration::from_secs(60));
        let pause = Duration::ZERO;
        let turn = |host: &str| take_turn(host, pause);
        assert!(matches!(turn("rest.example:443"), Err(FetchError::RateLimited(Some(_)))));
        assert_eq!(turn("other.example:443"), Ok(()));
    }

    #[test]
    fn a_picture_is_asked_for_by_https() {
        let secure = secure_address("http://example.com/a.png");
        assert_eq!(secure.as_deref(), Some("https://example.com/a.png"));
        assert_eq!(secure_address("https://example.com/a.png"), None);
        assert_eq!(secure_address("http://127.0.0.1/a.png"), None);
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        assert_eq!(picture_type(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_type(b"\0\0\0\x20ftypavif"), Some("image/avif"));
        assert_eq!(picture_type(b"<svg onload='x()'>"), None);
        assert_eq!(picture_type(b""), None);
    }
}
