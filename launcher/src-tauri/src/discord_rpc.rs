//! Pure-Rust Discord Rich Presence IPC client and background presence service.
//!
//! Talks directly to Discord's local IPC named pipe (`\\.\pipe\discord-ipc-0..9`)
//! with no extra crate dependencies. Resolves the Discord Application ID in order:
//! 1. Local override in `launcher-config.json` (`discord.clientId`)
//! 2. Build-time default via `TEQUILA_DISCORD_APP_ID`
//! 3. Server-side HTTPS JSON config (`discord.configUrl`, build-time
//!    `TEQUILA_DISCORD_CONFIG_URL`, or the repository's `discord-rpc.json`),
//!    cached locally in `<base>/discord-rpc-cache.json` for offline launches.
//! 4. Hardcoded built-in fallback (`DEFAULT_APP_ID`).

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use crate::{
    config::DiscordRpc as DiscordConfig,
    foreground,
    game_state::{self, GameSnapshot, RegionTable, ScreenState},
    playtime, process, updater,
};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// The same while a game runs: what Discord shows of it changes slowly, and the processor is the game's.
const PLAY_INTERVAL: Duration = Duration::from_secs(5);
const RECONNECT_BACKOFF: Duration = Duration::from_secs(8);
const REMOTE_REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);
const REMOTE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REMOTE_CONFIG_BYTES: u64 = 64 * 1024;
const DEFAULT_APP_ID: &str = "1584837218353283114";
const DEFAULT_LARGE_IMAGE: &str = "gta6";
const DEFAULT_LARGE_TEXT: &str = "Tequila";

const BUILD_APP_ID: Option<&str> = option_env!("TEQUILA_DISCORD_APP_ID");
const BUILD_CONFIG_URL: Option<&str> = option_env!("TEQUILA_DISCORD_CONFIG_URL");

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
struct RemoteConfig {
    client_id: String,
    large_image: Option<String>,
    large_text: Option<String>,
}

fn is_valid_app_id(id: &str) -> bool {
    let id = id.trim();
    (10..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

fn default_remote_url() -> String {
    if let Some(url) = BUILD_CONFIG_URL.map(str::trim).filter(|u| !u.is_empty()) {
        return url.to_owned();
    }
    format!(
        "https://raw.githubusercontent.com/{}/main/discord-rpc.json",
        updater::REPO
    )
}

fn effective_remote_url(config: &DiscordConfig) -> String {
    let custom = config.config_url.trim();
    if !custom.is_empty() {
        custom.to_owned()
    } else {
        default_remote_url()
    }
}

fn parse_remote_config(bytes: &[u8]) -> Option<RemoteConfig> {
    let mut cfg: RemoteConfig = serde_json::from_slice(bytes).ok()?;
    cfg.client_id = cfg.client_id.trim().to_owned();
    if !cfg.client_id.is_empty() && !is_valid_app_id(&cfg.client_id) {
        return None;
    }
    cfg.large_image = cfg
        .large_image
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 64);
    cfg.large_text = cfg
        .large_text
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 128);
    Some(cfg)
}

fn fetch_remote_config(url: &str) -> Option<RemoteConfig> {
    if !url.starts_with("https://") {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(REMOTE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .ok()?;
    let resp = client.get(url).send().ok()?.error_for_status().ok()?;
    if resp.content_length().is_some_and(|len| len > MAX_REMOTE_CONFIG_BYTES) {
        return None;
    }
    let mut bytes = Vec::new();
    resp.take(MAX_REMOTE_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_REMOTE_CONFIG_BYTES {
        return None;
    }
    parse_remote_config(&bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedApp {
    client_id: String,
    source: &'static str,
    large_image: String,
    large_text: String,
}

fn resolve_app(config: &DiscordConfig, remote: Option<&RemoteConfig>) -> Option<ResolvedApp> {
    let large_image = remote
        .and_then(|r| r.large_image.clone())
        .unwrap_or_else(|| DEFAULT_LARGE_IMAGE.to_owned());
    let large_text = remote
        .and_then(|r| r.large_text.clone())
        .unwrap_or_else(|| DEFAULT_LARGE_TEXT.to_owned());

    let local = config.client_id.trim();
    if !local.is_empty() && is_valid_app_id(local) {
        return Some(ResolvedApp {
            client_id: local.to_owned(),
            source: "custom",
            large_image,
            large_text,
        });
    }
    if let Some(build_id) = BUILD_APP_ID.map(str::trim).filter(|id| is_valid_app_id(id)) {
        return Some(ResolvedApp {
            client_id: build_id.to_owned(),
            source: "built-in",
            large_image,
            large_text,
        });
    }
    if let Some(remote_id) = remote
        .map(|r| r.client_id.trim())
        .filter(|id| is_valid_app_id(id))
    {
        return Some(ResolvedApp {
            client_id: remote_id.to_owned(),
            source: "server",
            large_image,
            large_text,
        });
    }
    if is_valid_app_id(DEFAULT_APP_ID) {
        return Some(ResolvedApp {
            client_id: DEFAULT_APP_ID.to_owned(),
            source: "built-in",
            large_image,
            large_text,
        });
    }
    None
}

struct RemoteConfigCache {
    path: PathBuf,
    url: String,
    cached: Option<RemoteConfig>,
    last_attempt: Option<Instant>,
}

impl RemoteConfigCache {
    fn new(base: &Path, url: String) -> Self {
        let path = base.join("discord-rpc-cache.json");
        let cached = fs::read(&path).ok().and_then(|b| parse_remote_config(&b));
        Self {
            path,
            url,
            cached,
            last_attempt: None,
        }
    }

    fn refresh_if_due(&mut self, url: &str) {
        if self.url != url {
            self.url = url.to_owned();
            self.last_attempt = None;
        }
        let due = self
            .last_attempt
            .is_none_or(|t| t.elapsed() >= REMOTE_REFRESH_INTERVAL);
        if !due {
            return;
        }
        self.last_attempt = Some(Instant::now());
        if let Some(cfg) = fetch_remote_config(&self.url) {
            self.cached = Some(cfg.clone());
            if let Ok(bytes) = serde_json::to_vec_pretty(&cfg) {
                let _ = fs::write(&self.path, bytes);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcStatus {
    pub state: &'static str,
    pub message: String,
    pub app_id_source: Option<&'static str>,
    pub details: Option<String>,
    pub activity_state: Option<String>,
    pub started_at: Option<u64>,
    pub game_running: bool,
    pub telemetry_available: bool,
    pub on_mission: bool,
    pub coords: Option<[i32; 3]>,
    pub region: Option<String>,
    pub travel: Option<String>,
    pub regions_file: String,
}

impl RpcStatus {
    fn disabled(regions_file: String) -> Self {
        Self {
            state: "disabled",
            message: "Disabled".into(),
            app_id_source: None,
            details: None,
            activity_state: None,
            started_at: None,
            game_running: false,
            telemetry_available: false,
            on_mission: false,
            coords: None,
            region: None,
            travel: None,
            regions_file,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PresencePayload {
    details: String,
    state: String,
    started_at: u64,
    pid: u32,
}

impl PresencePayload {
    fn to_activity_json(&self, large_image: &str, large_text: &str) -> Value {
        json!({
            "type": 0,
            "details": truncate_discord(&self.details),
            "state": truncate_discord(&self.state),
            "timestamps": {
                "start": self.started_at,
            },
            "assets": {
                "large_image": large_image,
                "large_text": truncate_discord(large_text),
            }
        })
    }
}

fn format_playtime_for_discord(total_seconds: u64) -> Option<String> {
    if total_seconds < 60 {
        return None;
    }
    let total_minutes = total_seconds / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    Some(match (hours, minutes) {
        (0, m) => format!("{m}m played"),
        (h, 0) => format!("{h}h played"),
        (h, m) => format!("{h}h {m}m played"),
    })
}

fn compose_large_text(base: &str, show_playtime: bool, total_seconds: u64) -> String {
    if !show_playtime {
        return truncate_discord(base);
    }
    let Some(played) = format_playtime_for_discord(total_seconds) else {
        return truncate_discord(base);
    };
    let trimmed = base.trim();
    if trimmed.is_empty() {
        truncate_discord(&played)
    } else {
        truncate_discord(&format!("{trimmed} · {played}"))
    }
}

fn truncate_discord(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= 128 {
        return trimmed.to_owned();
    }
    let mut out = String::new();
    for ch in trimmed.chars() {
        if out.len() + ch.len_utf8() > 125 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn location_label(snap: &GameSnapshot) -> Option<String> {
    match (snap.region.as_deref(), snap.parent_region.as_deref()) {
        (Some(sub), Some(parent)) if !sub.eq_ignore_ascii_case(parent) => {
            Some(format!("{sub} ({parent})"))
        }
        (Some(sub), _) => Some(sub.to_owned()),
        (None, Some(parent)) => Some(parent.to_owned()),
        (None, None) => None,
    }
}

fn build_game_presence(snap: &GameSnapshot, show_activity: bool) -> PresencePayload {
    let pid = snap.pid;
    let started_at = snap.started_at;
    if !show_activity || !snap.telemetry_available {
        return PresencePayload {
            details: "Playing".into(),
            state: "In game".into(),
            started_at,
            pid,
        };
    }

    let loc = location_label(snap);
    let travel = snap.travel.label();
    let (details, state) = match snap.screen {
        ScreenState::Frontend => ("Title screen".into(), "Tequila".into()),
        ScreenState::Loading => ("Loading…".into(), "Tequila".into()),
        ScreenState::Shop => (
            "Browsing a shop".into(),
            loc.unwrap_or_else(|| "Leonida".into()),
        ),
        ScreenState::Paused => {
            let details = if snap.on_mission {
                "Paused · In a mission".into()
            } else {
                "Paused".into()
            };
            (details, loc.unwrap_or_else(|| "Tequila".into()))
        }
        ScreenState::MapOrMenu => {
            let details = if snap.on_mission {
                "Checking map · In a mission".into()
            } else {
                "Checking the map".into()
            };
            (details, loc.unwrap_or_else(|| "Leonida".into()))
        }
        ScreenState::Cutscene => {
            let details = if snap.on_mission {
                "In a mission · Cutscene".into()
            } else {
                "Watching a cutscene".into()
            };
            (details, loc.unwrap_or_else(|| "Tequila".into()))
        }
        ScreenState::InWorld => {
            if snap.on_mission {
                let details = match &snap.region {
                    Some(area) => format!("In a mission · {area}"),
                    None => "In a mission".into(),
                };
                let state = match snap.parent_region.as_deref() {
                    Some(parent)
                        if snap.region.as_deref().is_none_or(|r| !r.eq_ignore_ascii_case(parent)) =>
                    {
                        format!("{travel} · {parent}")
                    }
                    _ => travel.into(),
                };
                (details, state)
            } else {
                let details = match &snap.region {
                    Some(area) => format!("Exploring {area}"),
                    None => "Exploring Leonida".into(),
                };
                let state = match snap.parent_region.as_deref() {
                    Some(parent)
                        if snap.region.as_deref().is_none_or(|r| !r.eq_ignore_ascii_case(parent)) =>
                    {
                        format!("{travel} · {parent}")
                    }
                    _ => travel.into(),
                };
                (details, state)
            }
        }
    };

    PresencePayload {
        details,
        state,
        started_at,
        pid,
    }
}

fn build_launcher_presence(
    launcher_started_at: u64,
    active_job: Option<(process::Kind, u64)>,
) -> PresencePayload {
    let pid = std::process::id();
    match active_job {
        Some((process::Kind::Shaders, started_at)) => PresencePayload {
            details: "Preparing shaders".into(),
            state: "Tequila Launcher".into(),
            started_at,
            pid,
        },
        Some((process::Kind::PrebuildFastStream, started_at)) => PresencePayload {
            details: "Preparing textures".into(),
            state: "Tequila Launcher".into(),
            started_at,
            pid,
        },
        Some((process::Kind::Profile, started_at)) => PresencePayload {
            details: "Configuring GPU profile".into(),
            state: "Tequila Launcher".into(),
            started_at,
            pid,
        },
        _ => PresencePayload {
            details: "In Launcher".into(),
            state: "Ready to play".into(),
            started_at: launcher_started_at,
            pid,
        },
    }
}

struct Shared {
    config: DiscordConfig,
    active_job: Option<(process::Kind, u64)>,
    child_pid: Option<u32>,
    shutdown: bool,
    status: RpcStatus,
    /// What the page was last told.
    told: RpcStatus,
    /// Counts what the loop is woken for, so that it misses nothing that comes while it is at work.
    changes: u64,
}

impl Shared {
    fn new(config: DiscordConfig, status: RpcStatus) -> Self {
        let told = status.clone();
        Self { config, active_job: None, child_pid: None, shutdown: false, status, told, changes: 0 }
    }
}

#[derive(Clone)]
pub struct DiscordRpcService {
    inner: Arc<(Mutex<Shared>, Condvar)>,
}

impl DiscordRpcService {
    pub fn start(
        app: AppHandle,
        base: PathBuf,
        initial: DiscordConfig,
        playtime: playtime::Tracker,
    ) -> Self {
        let regions_file = base.join("discord-regions.json").display().to_string();
        let launcher_started_at = game_state::now_unix_secs();
        let initial_status = RpcStatus {
            state: "starting",
            message: "Starting Discord RPC…".into(),
            app_id_source: None,
            details: None,
            activity_state: None,
            started_at: Some(launcher_started_at),
            game_running: false,
            telemetry_available: false,
            on_mission: false,
            coords: None,
            region: None,
            travel: None,
            regions_file: regions_file.clone(),
        };
        let inner = Arc::new((Mutex::new(Shared::new(initial, initial_status)), Condvar::new()));
        let worker_inner = Arc::clone(&inner);
        thread::Builder::new()
            .name("tequila-discord-rpc".into())
            .spawn(move || run_loop(app, base, regions_file, launcher_started_at, playtime, worker_inner))
            .ok();
        Self { inner }
    }

    #[cfg(test)]
    pub fn inert() -> Self {
        let mut shared = Shared::new(DiscordConfig::default(), RpcStatus::disabled(String::new()));
        shared.shutdown = true;
        Self { inner: Arc::new((Mutex::new(shared), Condvar::new())) }
    }

    fn change(&self, change: impl FnOnce(&mut Shared)) {
        let (lock, cv) = &*self.inner;
        let mut shared = lock.lock().unwrap();
        change(&mut shared);
        shared.changes += 1;
        cv.notify_all();
    }

    pub fn update_config(&self, config: DiscordConfig) {
        self.change(|shared| shared.config = config);
    }

    pub fn set_process_state(&self, kind: Option<process::Kind>, pid: Option<u32>) {
        self.change(|shared| {
            shared.active_job = kind.map(|k| (k, game_state::now_unix_secs()));
            shared.child_pid = pid.filter(|_| kind == Some(process::Kind::Play));
        });
    }

    pub fn status(&self) -> RpcStatus {
        self.inner.0.lock().unwrap().status.clone()
    }

    pub fn shutdown(&self) {
        self.change(|shared| shared.shutdown = true);
    }
}

/// Whether the page is told of `now` after `told`. During play something of it changes at every look: where nobody sees
/// the page, only the start and the end of a game and Discord's coming and going count.
fn worth_telling(told: &RpcStatus, now: &RpcStatus, seen: bool) -> bool {
    if seen || !now.game_running {
        return told != now;
    }
    (told.game_running, told.state) != (now.game_running, now.state)
}

fn emit_status(app: &AppHandle, inner: &(Mutex<Shared>, Condvar), status: RpcStatus) {
    let mut shared = inner.0.lock().unwrap();
    shared.status = status.clone();
    if worth_telling(&shared.told, &status, foreground::is_ours()) {
        shared.told = status.clone();
        drop(shared);
        let _ = app.emit("discord-rpc-status", &status);
    }
}

fn run_loop(
    app: AppHandle,
    base: PathBuf,
    regions_file: String,
    launcher_started_at: u64,
    playtime: playtime::Tracker,
    inner: Arc<(Mutex<Shared>, Condvar)>,
) {
    let mut regions = RegionTable::new(&base);
    let initial_url = {
        let shared = inner.0.lock().unwrap();
        effective_remote_url(&shared.config)
    };
    let mut remote_cache = RemoteConfigCache::new(&base, initial_url);
    let mut client: Option<ipc::Client> = None;
    let mut connected_client_id = String::new();
    let mut last_payload: Option<(PresencePayload, String, String)> = None;
    let mut last_connect_attempt: Option<Instant> = None;
    let mut nonce: u64 = 1;

    loop {
        let (config, active_job, child_pid, shutdown, seen) = {
            let shared = inner.0.lock().unwrap();
            (
                shared.config.clone(),
                shared.active_job,
                shared.child_pid,
                shared.shutdown,
                shared.changes,
            )
        };

        if shutdown {
            if let Some(mut c) = client.take() {
                let _ = c.clear_activity(std::process::id(), &mut nonce);
                c.close();
            }
            break;
        }

        // Switched off, nothing is looked at: not Discord, and not the game.
        if !config.enabled {
            if let Some(mut c) = client.take() {
                let _ = c.clear_activity(std::process::id(), &mut nonce);
                c.close();
            }
            connected_client_id.clear();
            last_payload = None;
            emit_status(&app, &inner, RpcStatus::disabled(regions_file.clone()));
            wait_or_wake(&inner, seen, None);
            continue;
        }

        let snap = if config.show_activity {
            regions.reload_if_changed();
            game_state::sample(child_pid, Some(&regions))
        } else {
            game_state::sample(child_pid, None)
        };
        let interval = Some(if snap.is_some() { PLAY_INTERVAL } else { POLL_INTERVAL });
        let payload = match &snap {
            Some(s) => build_game_presence(s, config.show_activity),
            None => build_launcher_presence(launcher_started_at, active_job),
        };

        let coords = snap
            .as_ref()
            .and_then(|s| s.coords)
            .map(|[x, y, z]| [x.round() as i32, y.round() as i32, z.round() as i32]);

        let needs_remote = config.client_id.trim().is_empty()
            && BUILD_APP_ID.is_none_or(|id| !is_valid_app_id(id));
        // (What was fetched before has to do while a game runs.)
        if needs_remote && snap.is_none() {
            let url = effective_remote_url(&config);
            remote_cache.refresh_if_due(&url);
        }
        let resolved = resolve_app(&config, remote_cache.cached.as_ref());
        let app_id_source = resolved.as_ref().map(|r| r.source);

        let (conn_state, conn_message) = if let Some(resolved_app) = resolved {
            let client_id = resolved_app.client_id;
            if client.is_some() && connected_client_id != client_id {
                if let Some(mut c) = client.take() {
                    let _ = c.clear_activity(std::process::id(), &mut nonce);
                    c.close();
                }
                connected_client_id.clear();
                last_payload = None;
            }

            if client.is_none() {
                let ready_to_retry = last_connect_attempt
                    .is_none_or(|t| t.elapsed() >= RECONNECT_BACKOFF);
                if ready_to_retry {
                    last_connect_attempt = Some(Instant::now());
                    match ipc::Client::connect(&client_id) {
                        Ok(c) => {
                            connected_client_id = client_id.clone();
                            client = Some(c);
                            last_payload = None;
                        }
                        Err(reason) => {
                            emit_status(
                                &app,
                                &inner,
                                RpcStatus {
                                    state: "waiting",
                                    message: reason,
                                    app_id_source,
                                    details: Some(payload.details.clone()),
                                    activity_state: Some(payload.state.clone()),
                                    started_at: Some(payload.started_at),
                                    game_running: snap.is_some(),
                                    telemetry_available: snap
                                        .as_ref()
                                        .is_some_and(|s| s.telemetry_available),
                                    on_mission: snap.as_ref().is_some_and(|s| s.on_mission),
                                    coords,
                                    region: snap.as_ref().and_then(|s| s.region.clone()),
                                    travel: snap
                                        .as_ref()
                                        .map(|s| s.travel.label().to_owned()),
                                    regions_file: regions_file.clone(),
                                },
                            );
                            wait_or_wake(&inner, seen, interval);
                            continue;
                        }
                    }
                }
            }

            if let Some(c) = client.as_mut() {
                match c.poll_incoming() {
                    Ok(()) => {
                        let total_seconds = if config.show_playtime {
                            playtime.snapshot().total_seconds
                        } else {
                            0
                        };
                        let large_text = compose_large_text(
                            &resolved_app.large_text,
                            config.show_playtime,
                            total_seconds,
                        );
                        let key = (
                            payload.clone(),
                            resolved_app.large_image.clone(),
                            large_text.clone(),
                        );
                        if last_payload.as_ref() != Some(&key) {
                            match c.set_activity(
                                &payload,
                                &resolved_app.large_image,
                                &large_text,
                                &mut nonce,
                            ) {
                                Ok(()) => {
                                    last_payload = Some(key);
                                    ("connected", format!("Connected to Discord ({})", resolved_app.source))
                                }
                                Err(err) => {
                                    client = None;
                                    connected_client_id.clear();
                                    last_payload = None;
                                    last_connect_attempt = Some(Instant::now());
                                    ("waiting", format!("Discord disconnected: {err}"))
                                }
                            }
                        } else {
                            ("connected", format!("Connected to Discord ({})", resolved_app.source))
                        }
                    }
                    Err(err) => {
                        client = None;
                        connected_client_id.clear();
                        last_payload = None;
                        last_connect_attempt = Some(Instant::now());
                        ("waiting", format!("Discord disconnected: {err}"))
                    }
                }
            } else {
                ("waiting", "Waiting for Discord…".to_owned())
            }
        } else {
            if let Some(mut c) = client.take() {
                let _ = c.clear_activity(std::process::id(), &mut nonce);
                c.close();
            }
            connected_client_id.clear();
            last_payload = None;
            (
                "needs-app-id",
                "No Discord Application ID configured yet (server or custom override)".to_owned(),
            )
        };

        emit_status(
            &app,
            &inner,
            RpcStatus {
                state: conn_state,
                message: conn_message,
                app_id_source,
                details: Some(payload.details),
                activity_state: Some(payload.state),
                started_at: Some(payload.started_at),
                game_running: snap.is_some(),
                telemetry_available: snap.as_ref().is_some_and(|s| s.telemetry_available),
                on_mission: snap.as_ref().is_some_and(|s| s.on_mission),
                coords,
                region: snap.as_ref().and_then(|s| s.region.clone()),
                travel: snap.map(|s| s.travel.label().to_owned()),
                regions_file: regions_file.clone(),
            },
        );

        wait_or_wake(&inner, seen, interval);
    }
}

/// Waits until something has changed since `seen`, for `timeout` at the most.
fn wait_or_wake(inner: &(Mutex<Shared>, Condvar), seen: u64, timeout: Option<Duration>) {
    let (lock, cv) = inner;
    let guard = lock.lock().unwrap();
    let same = |shared: &mut Shared| shared.changes == seen;
    match timeout {
        Some(timeout) => drop(cv.wait_timeout_while(guard, timeout, same)),
        None => drop(cv.wait_while(guard, same)),
    }
}

pub fn encode_frame(op: u32, payload: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[cfg(windows)]
mod ipc {
    use std::{
        ffi::c_void,
        os::windows::ffi::OsStrExt,
        path::Path,
        thread,
        time::{Duration, Instant},
    };

    use serde_json::{Value, json};

    use super::{PresencePayload, encode_frame};

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE_VALUE: isize = -1;

    const OP_HANDSHAKE: u32 = 0;
    const OP_FRAME: u32 = 1;
    const OP_CLOSE: u32 = 2;
    const OP_PING: u32 = 3;
    const OP_PONG: u32 = 4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            creation: u32,
            flags: u32,
            template: isize,
        ) -> isize;
        fn ReadFile(
            file: isize,
            buf: *mut c_void,
            len: u32,
            read: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            file: isize,
            buf: *const c_void,
            len: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn PeekNamedPipe(
            pipe: isize,
            buf: *mut c_void,
            buf_size: u32,
            bytes_read: *mut u32,
            total_avail: *mut u32,
            left: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    pub struct Client {
        handle: isize,
    }

    impl Drop for Client {
        fn drop(&mut self) {
            if self.handle != 0 && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    impl Client {
        pub fn connect(client_id: &str) -> Result<Self, String> {
            let mut last_err = "Discord desktop app not running".to_owned();
            for slot in 0..10 {
                let pipe_name = format!(r"\\.\pipe\discord-ipc-{slot}");
                let wide: Vec<u16> = Path::new(&pipe_name)
                    .as_os_str()
                    .encode_wide()
                    .chain(Some(0))
                    .collect();
                let handle = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        0,
                        0,
                    )
                };
                if handle == INVALID_HANDLE_VALUE || handle == 0 {
                    continue;
                }
                let mut client = Self { handle };
                match client.handshake(client_id) {
                    Ok(()) => return Ok(client),
                    Err(err) => last_err = err,
                }
            }
            Err(last_err)
        }

        fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
            let mut offset = 0usize;
            while offset < bytes.len() {
                let chunk = (bytes.len() - offset).min(u32::MAX as usize) as u32;
                let mut written = 0u32;
                let ok = unsafe {
                    WriteFile(
                        self.handle,
                        bytes[offset..].as_ptr().cast(),
                        chunk,
                        &mut written,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 || written == 0 {
                    return Err("pipe write failed".into());
                }
                offset += written as usize;
            }
            Ok(())
        }

        fn available(&self) -> Result<u32, String> {
            let mut avail = 0u32;
            let ok = unsafe {
                PeekNamedPipe(
                    self.handle,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut avail,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err("pipe closed".into());
            }
            Ok(avail)
        }

        fn read_exact(&mut self, buf: &mut [u8], deadline: Instant) -> Result<(), String> {
            let mut offset = 0usize;
            while offset < buf.len() {
                let avail = self.available()?;
                if avail == 0 {
                    if Instant::now() >= deadline {
                        return Err("timed out waiting for Discord".into());
                    }
                    thread::sleep(Duration::from_millis(15));
                    continue;
                }
                let want = (buf.len() - offset).min(avail as usize) as u32;
                let mut read = 0u32;
                let ok = unsafe {
                    ReadFile(
                        self.handle,
                        buf[offset..].as_mut_ptr().cast(),
                        want,
                        &mut read,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 || read == 0 {
                    return Err("pipe read failed".into());
                }
                offset += read as usize;
            }
            Ok(())
        }

        fn read_frame(&mut self, deadline: Instant) -> Result<(u32, Value), String> {
            let mut header = [0u8; 8];
            self.read_exact(&mut header, deadline)?;
            let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if len > 1024 * 1024 {
                return Err("oversized frame from Discord".into());
            }
            let mut body = vec![0u8; len];
            if len > 0 {
                self.read_exact(&mut body, deadline)?;
            }
            let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            Ok((op, value))
        }

        fn handshake(&mut self, client_id: &str) -> Result<(), String> {
            let frame = encode_frame(OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id }));
            self.write_all(&frame)?;
            let deadline = Instant::now() + Duration::from_secs(3);
            let (op, value) = self.read_frame(deadline)?;
            if op == OP_CLOSE {
                let msg = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Invalid Discord Application ID");
                return Err(msg.to_owned());
            }
            if op != OP_FRAME {
                return Err("unexpected Discord handshake reply".into());
            }
            Ok(())
        }

        pub fn poll_incoming(&mut self) -> Result<(), String> {
            while self.available()? >= 8 {
                let deadline = Instant::now() + Duration::from_millis(500);
                let (op, value) = self.read_frame(deadline)?;
                match op {
                    OP_CLOSE => {
                        let msg = value
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("closed by Discord");
                        return Err(msg.to_owned());
                    }
                    OP_PING => {
                        let pong = encode_frame(OP_PONG, &value);
                        self.write_all(&pong)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        pub fn set_activity(
            &mut self,
            payload: &PresencePayload,
            large_image: &str,
            large_text: &str,
            nonce: &mut u64,
        ) -> Result<(), String> {
            let id = *nonce;
            *nonce = nonce.wrapping_add(1);
            let frame = encode_frame(
                OP_FRAME,
                &json!({
                    "cmd": "SET_ACTIVITY",
                    "args": {
                        "pid": payload.pid,
                        "activity": payload.to_activity_json(large_image, large_text),
                    },
                    "nonce": id.to_string(),
                }),
            );
            self.write_all(&frame)
        }

        pub fn clear_activity(&mut self, pid: u32, nonce: &mut u64) -> Result<(), String> {
            let id = *nonce;
            *nonce = nonce.wrapping_add(1);
            let frame = encode_frame(
                OP_FRAME,
                &json!({
                    "cmd": "SET_ACTIVITY",
                    "args": {
                        "pid": pid,
                        "activity": Value::Null,
                    },
                    "nonce": id.to_string(),
                }),
            );
            self.write_all(&frame)
        }

        pub fn close(mut self) {
            let frame = encode_frame(OP_CLOSE, &json!({}));
            let _ = self.write_all(&frame);
        }
    }
}

#[cfg(not(windows))]
mod ipc {
    use super::PresencePayload;
    pub struct Client;
    impl Client {
        pub fn connect(_client_id: &str) -> Result<Self, String> {
            Err("Discord RPC is only supported on Windows".into())
        }
        pub fn poll_incoming(&mut self) -> Result<(), String> {
            Ok(())
        }
        pub fn set_activity(
            &mut self,
            _payload: &PresencePayload,
            _large_image: &str,
            _large_text: &str,
            _nonce: &mut u64,
        ) -> Result<(), String> {
            Ok(())
        }
        pub fn clear_activity(&mut self, _pid: u32, _nonce: &mut u64) -> Result<(), String> {
            Ok(())
        }
        pub fn close(self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_state::TravelMode;

    #[test]
    fn encodes_discord_ipc_frame_with_le_header() {
        let frame = encode_frame(0, &json!({"v":1}));
        assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), 0);
        let len = u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 8);
        assert_eq!(&frame[8..], br#"{"v":1}"#);
    }

    #[test]
    fn formats_mission_and_exploration_presence() {
        let base = GameSnapshot {
            pid: 42,
            started_at: 1000,
            telemetry_available: true,
            screen: ScreenState::InWorld,
            sys_paused: false,
            on_mission: false,
            travel: TravelMode::Driving,
            coords: Some([100.0, 200.0, 5.0]),
            region: Some("Port Gellhorn".into()),
            parent_region: None,
        };
        let roam = build_game_presence(&base, true);
        assert_eq!(roam.details, "Exploring Port Gellhorn");
        assert_eq!(roam.state, "Driving");
        assert_eq!(roam.started_at, 1000);

        let mut mission = base.clone();
        mission.on_mission = true;
        mission.region = Some("Vice Beach".into());
        mission.parent_region = Some("Vice City".into());
        let in_mission = build_game_presence(&mission, true);
        assert_eq!(in_mission.details, "In a mission · Vice Beach");
        assert_eq!(in_mission.state, "Driving · Vice City");

        let hidden = build_game_presence(&mission, false);
        assert_eq!(hidden.details, "Playing");
        assert_eq!(hidden.state, "In game");
    }

    #[test]
    fn the_page_is_left_alone_while_nobody_sees_it_behind_a_game() {
        let off = RpcStatus::disabled(String::new());
        let playing = RpcStatus { state: "connected", game_running: true, coords: Some([1, 2, 3]), ..off.clone() };
        let walked = RpcStatus { coords: Some([4, 5, 6]), region: Some("Vice Beach".into()), ..playing.clone() };
        for seen in [true, false] {
            assert!(!worth_telling(&playing, &playing, seen));
            // The game begins, ends, or Discord goes.
            assert!(worth_telling(&off, &playing, seen) && worth_telling(&walked, &off, seen));
            assert!(worth_telling(&playing, &RpcStatus { state: "waiting", ..walked.clone() }, seen));
            assert_eq!(worth_telling(&playing, &walked, seen), seen);
        }
        // Without a game nothing is held back.
        assert!(worth_telling(&off, &RpcStatus { message: "Waiting".into(), ..off.clone() }, false));
    }

    #[test]
    fn a_change_ends_the_wait_even_when_it_came_before() {
        let service = DiscordRpcService::inert();
        let seen = service.inner.0.lock().unwrap().changes;
        let began = Instant::now();
        wait_or_wake(&service.inner, seen, Some(Duration::from_millis(30)));
        assert!(began.elapsed() >= Duration::from_millis(30));
        // (Without the count this one would wait for ever.)
        service.set_process_state(None, None);
        wait_or_wake(&service.inner, seen, None);
        let other = service.clone();
        let later = service.inner.0.lock().unwrap().changes;
        let change = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            other.update_config(DiscordConfig::default());
        });
        wait_or_wake(&service.inner, later, None);
        change.join().unwrap();
    }

    #[test]
    fn resolves_remote_and_local_override_app_ids() {
        let mut local = DiscordConfig::default();
        let empty_remote = parse_remote_config(br#"{"clientId":""}"#).unwrap();
        assert_eq!(empty_remote.client_id, "");
        let fallback = resolve_app(&local, Some(&empty_remote)).unwrap();
        assert_eq!(fallback.client_id, DEFAULT_APP_ID);
        assert_eq!(fallback.source, "built-in");

        let remote = parse_remote_config(
            br#"{"clientId":"123456789012345678","largeImage":"custom_art","largeText":"Custom"}"#,
        )
        .unwrap();
        let from_server = resolve_app(&local, Some(&remote)).unwrap();
        assert_eq!(from_server.client_id, "123456789012345678");
        assert_eq!(from_server.source, "server");
        assert_eq!(from_server.large_image, "custom_art");
        assert_eq!(from_server.large_text, "Custom");

        local.client_id = "987654321098765432".into();
        let from_local = resolve_app(&local, Some(&remote)).unwrap();
        assert_eq!(from_local.client_id, "987654321098765432");
        assert_eq!(from_local.source, "custom");

        assert!(parse_remote_config(br#"{"clientId":"bad"}"#).is_none());
    }

    #[test]
    fn formats_discord_playtime_in_large_text() {
        assert_eq!(compose_large_text("Tequila", false, 0), "Tequila");
        assert_eq!(compose_large_text("Tequila", false, 12 * 3600 + 30 * 60), "Tequila");

        assert_eq!(compose_large_text("Tequila", true, 0), "Tequila");
        assert_eq!(compose_large_text("Tequila", true, 59), "Tequila");
        assert_eq!(compose_large_text("Tequila", true, 60), "Tequila · 1m played");
        assert_eq!(compose_large_text("Tequila", true, 45 * 60 + 40), "Tequila · 45m played");
        assert_eq!(compose_large_text("Tequila", true, 3600), "Tequila · 1h played");
        assert_eq!(
            compose_large_text("Tequila", true, 12 * 3600 + 30 * 60),
            "Tequila · 12h 30m played"
        );

        let long_base = "A".repeat(130);
        let formatted = compose_large_text(&long_base, true, 12 * 3600 + 30 * 60);
        assert!(formatted.len() <= 128);
        assert!(formatted.ends_with('…'));
    }

    #[test]
    fn activity_json_suppresses_cumulative_playtime_when_disabled() {
        let payload = PresencePayload {
            details: "Exploring Vice Beach".into(),
            state: "Driving".into(),
            started_at: 1_700_000_000,
            pid: 42,
        };
        let shown_text = compose_large_text("Tequila", true, 5 * 3600 + 15 * 60);
        let shown_json = payload.to_activity_json("gta6", &shown_text);
        assert_eq!(shown_json["assets"]["large_text"], "Tequila · 5h 15m played");

        let hidden_text = compose_large_text("Tequila", false, 5 * 3600 + 15 * 60);
        let hidden_json = payload.to_activity_json("gta6", &hidden_text);
        assert_eq!(hidden_json["assets"]["large_text"], "Tequila");
        assert!(!hidden_json["assets"]["large_text"].as_str().unwrap().contains("played"));
        assert_ne!(shown_text, hidden_text);

        assert_eq!(compose_large_text("   ", true, 120), "2m played");
        assert_eq!(compose_large_text("   ", false, 120), "");

        let utf8_base = "日本語".repeat(50);
        let truncated = compose_large_text(&utf8_base, true, 3600);
        assert!(truncated.len() <= 128);
        assert!(truncated.ends_with('…'));
    }
}
