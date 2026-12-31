//! Persistent gameplay time tracker stored in `playtime.json` alongside `launcher-config.json`.
//!
//! Tracks only actual gameplay sessions (never shader compilation or benchmarks),
//! checkpoints periodically during play so crashes or sudden closes do not lose time,
//! and writes atomically so `playtime.json` is never truncated.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tempfile::NamedTempFile;

const FILE_NAME: &str = "playtime.json";
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(30);
const EVENT_NAME: &str = "playtime-updated";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredPlaytime {
    pub total_seconds: u64,
    pub sessions: u64,
    pub last_played_at: Option<u64>,
    pub last_session_seconds: u64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaytimeSnapshot {
    pub total_seconds: u64,
    pub sessions: u64,
    pub last_played_at: Option<u64>,
    pub last_session_seconds: u64,
    /// Elapsed seconds in the currently active gameplay session, or `None` when idle.
    pub active_session_seconds: Option<u64>,
    /// Unix epoch milliseconds when the active gameplay session began.
    pub session_started_at_ms: Option<u64>,
}

struct ActiveSession {
    started: Instant,
    started_at_ms: u64,
    last_checkpoint: Instant,
    flushed_seconds: u64,
    session_counted: bool,
}

struct Inner {
    path: PathBuf,
    stored: StoredPlaytime,
    active: Option<ActiveSession>,
}

#[derive(Clone)]
pub struct Tracker {
    inner: Arc<Mutex<Inner>>,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn load_file(path: &Path) -> StoredPlaytime {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<StoredPlaytime>(&bytes) {
            Ok(data) => data,
            Err(error) => {
                eprintln!("launcher: could not parse {}: {error}", path.display());
                StoredPlaytime::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => StoredPlaytime::default(),
        Err(error) => {
            eprintln!("launcher: could not read {}: {error}", path.display());
            StoredPlaytime::default()
        }
    }
}

fn save_file_atomic(path: &Path, data: &StoredPlaytime) -> Result<()> {
    let parent = path
        .parent()
        .context("playtime file has no parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("Creating folder {}", parent.display()))?;
    let mut bytes = serde_json::to_vec_pretty(data).context("Serializing playtime")?;
    bytes.push(b'\n');
    let mut temp = NamedTempFile::new_in(parent)
        .with_context(|| format!("Creating temp file in {}", parent.display()))?;
    temp.write_all(&bytes)
        .with_context(|| format!("Writing temp playtime file for {}", path.display()))?;
    temp.as_file().sync_all().ok();
    temp.persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("Persisting {}", path.display()))?;
    Ok(())
}

impl Inner {
    fn snapshot_at(&self, now: Instant) -> PlaytimeSnapshot {
        match &self.active {
            Some(active) => {
                let elapsed = now.saturating_duration_since(active.started).as_secs();
                let pending = elapsed.saturating_sub(active.flushed_seconds);
                PlaytimeSnapshot {
                    total_seconds: self.stored.total_seconds.saturating_add(pending),
                    sessions: self.stored.sessions,
                    last_played_at: self.stored.last_played_at,
                    last_session_seconds: if elapsed > 0 {
                        elapsed
                    } else {
                        self.stored.last_session_seconds
                    },
                    active_session_seconds: Some(elapsed),
                    session_started_at_ms: Some(active.started_at_ms),
                }
            }
            None => PlaytimeSnapshot {
                total_seconds: self.stored.total_seconds,
                sessions: self.stored.sessions,
                last_played_at: self.stored.last_played_at,
                last_session_seconds: self.stored.last_session_seconds,
                active_session_seconds: None,
                session_started_at_ms: None,
            },
        }
    }

    /// Commits any newly elapsed whole seconds into `self.stored`. Returns `true` if persisted state changed.
    fn commit_elapsed(&mut self, now: Instant, epoch_secs: u64) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        let elapsed = now.saturating_duration_since(active.started).as_secs();
        let delta = elapsed.saturating_sub(active.flushed_seconds);
        if delta == 0 {
            return false;
        }
        self.stored.total_seconds = self.stored.total_seconds.saturating_add(delta);
        self.stored.last_session_seconds = elapsed;
        self.stored.last_played_at = Some(epoch_secs);
        if !active.session_counted {
            self.stored.sessions = self.stored.sessions.saturating_add(1);
            active.session_counted = true;
        }
        active.flushed_seconds = elapsed;
        active.last_checkpoint = now;
        true
    }

    fn begin_at(&mut self, now: Instant, now_ms: u64) -> Option<PlaytimeSnapshot> {
        if self.active.is_some() {
            return None;
        }
        self.active = Some(ActiveSession {
            started: now,
            started_at_ms: now_ms,
            last_checkpoint: now,
            flushed_seconds: 0,
            session_counted: false,
        });
        Some(self.snapshot_at(now))
    }

    fn checkpoint_at(&mut self, now: Instant, epoch_secs: u64) -> Option<PlaytimeSnapshot> {
        let due = self
            .active
            .as_ref()
            .is_some_and(|a| now.saturating_duration_since(a.last_checkpoint) >= CHECKPOINT_INTERVAL);
        if !due {
            return None;
        }
        if self.commit_elapsed(now, epoch_secs) {
            if let Err(error) = save_file_atomic(&self.path, &self.stored) {
                eprintln!("launcher: could not save playtime: {error:#}");
            }
            return Some(self.snapshot_at(now));
        }
        None
    }

    fn end_at(&mut self, now: Instant, epoch_secs: u64) -> Option<PlaytimeSnapshot> {
        self.active.as_ref()?;
        let changed = self.commit_elapsed(now, epoch_secs);
        self.active = None;
        if changed
            && let Err(error) = save_file_atomic(&self.path, &self.stored)
        {
            eprintln!("launcher: could not save playtime: {error:#}");
        }
        Some(self.snapshot_at(now))
    }
}

impl Tracker {
    pub fn load(base: PathBuf) -> Self {
        let path = base.join(FILE_NAME);
        let stored = load_file(&path);
        Self {
            inner: Arc::new(Mutex::new(Inner {
                path,
                stored,
                active: None,
            })),
        }
    }

    pub fn snapshot(&self) -> PlaytimeSnapshot {
        self.inner.lock().unwrap().snapshot_at(Instant::now())
    }

    pub fn begin(&self, app: &AppHandle) {
        let snapshot = self
            .inner
            .lock()
            .unwrap()
            .begin_at(Instant::now(), now_epoch_ms());
        if let Some(snapshot) = snapshot {
            let _ = app.emit(EVENT_NAME, &snapshot);
        }
    }

    pub fn checkpoint(&self, app: &AppHandle) {
        let now_ms = now_epoch_ms();
        let snapshot = self
            .inner
            .lock()
            .unwrap()
            .checkpoint_at(Instant::now(), now_ms / 1000);
        if let Some(snapshot) = snapshot {
            let _ = app.emit(EVENT_NAME, &snapshot);
        }
    }

    pub fn end(&self, app: Option<&AppHandle>) {
        let now_ms = now_epoch_ms();
        let snapshot = self
            .inner
            .lock()
            .unwrap()
            .end_at(Instant::now(), now_ms / 1000);
        if let (Some(app), Some(snapshot)) = (app, snapshot) {
            let _ = app.emit(EVENT_NAME, &snapshot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_corrupt_file_defaults_to_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let tracker = Tracker::load(tmp.path().to_path_buf());
        let snap = tracker.snapshot();
        assert_eq!(snap.total_seconds, 0);
        assert_eq!(snap.sessions, 0);
        assert_eq!(snap.last_played_at, None);
        assert_eq!(snap.active_session_seconds, None);

        fs::write(tmp.path().join(FILE_NAME), b"{not valid json").unwrap();
        let tracker = Tracker::load(tmp.path().to_path_buf());
        assert_eq!(tracker.snapshot().total_seconds, 0);
    }

    #[test]
    fn checkpoints_and_end_never_double_count_and_persist_across_reloads() {
        let tmp = tempfile::tempdir().unwrap();
        let tracker = Tracker::load(tmp.path().to_path_buf());
        let t0 = Instant::now();

        {
            let mut inner = tracker.inner.lock().unwrap();
            let started = inner.begin_at(t0, 1_700_000_000_000).unwrap();
            assert_eq!(started.active_session_seconds, Some(0));
            assert_eq!(started.session_started_at_ms, Some(1_700_000_000_000));

            // Re-entrant begin (e.g. native self-restart) must not reset or double-count.
            assert!(inner.begin_at(t0 + Duration::from_secs(10), 1_700_000_010_000).is_none());

            // Before checkpoint interval, checkpoint does nothing.
            assert!(inner.checkpoint_at(t0 + Duration::from_secs(20), 1_700_000_020).is_none());
            // Live snapshot still reflects the 20 un-flushed seconds.
            let live = inner.snapshot_at(t0 + Duration::from_secs(20));
            assert_eq!(live.total_seconds, 20);
            assert_eq!(live.active_session_seconds, Some(20));

            // At 35s, checkpoint commits 35s and increments sessions once.
            let cp = inner.checkpoint_at(t0 + Duration::from_secs(35), 1_700_000_035).unwrap();
            assert_eq!(cp.total_seconds, 35);
            assert_eq!(cp.sessions, 1);
            assert_eq!(cp.last_session_seconds, 35);
            assert_eq!(cp.last_played_at, Some(1_700_000_035));

            // Ending at 95s commits only the remaining 60s (total 95s, still 1 session).
            let ended = inner.end_at(t0 + Duration::from_secs(95), 1_700_000_095).unwrap();
            assert_eq!(ended.total_seconds, 95);
            assert_eq!(ended.sessions, 1);
            assert_eq!(ended.last_session_seconds, 95);
            assert_eq!(ended.last_played_at, Some(1_700_000_095));
            assert_eq!(ended.active_session_seconds, None);
            assert_eq!(ended.session_started_at_ms, None);
        }

        // Reloading from disk sees the exact persisted totals.
        let reloaded = Tracker::load(tmp.path().to_path_buf());
        let snap = reloaded.snapshot();
        assert_eq!(snap.total_seconds, 95);
        assert_eq!(snap.sessions, 1);
        assert_eq!(snap.last_session_seconds, 95);
        assert_eq!(snap.last_played_at, Some(1_700_000_095));

        // Second session adds cleanly on top of the first.
        {
            let mut inner = reloaded.inner.lock().unwrap();
            let t1 = t0 + Duration::from_secs(200);
            inner.begin_at(t1, 1_700_000_200_000).unwrap();
            let ended = inner.end_at(t1 + Duration::from_secs(125), 1_700_000_325).unwrap();
            assert_eq!(ended.total_seconds, 220);
            assert_eq!(ended.sessions, 2);
            assert_eq!(ended.last_session_seconds, 125);
        }
    }

    #[test]
    fn sub_second_abort_does_not_inflate_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let tracker = Tracker::load(tmp.path().to_path_buf());
        let t0 = Instant::now();
        {
            let mut inner = tracker.inner.lock().unwrap();
            inner.begin_at(t0, 1_700_000_000_000).unwrap();
            let ended = inner.end_at(t0 + Duration::from_millis(400), 1_700_000_000).unwrap();
            assert_eq!(ended.total_seconds, 0);
            assert_eq!(ended.sessions, 0);
            assert_eq!(ended.last_played_at, None);
        }
        assert!(!tmp.path().join(FILE_NAME).exists());
    }
}
