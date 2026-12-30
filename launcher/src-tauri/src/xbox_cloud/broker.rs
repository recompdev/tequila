//! The way to the Xbox cloud: through the Xbox app that is signed in on this PC.
//!
//! The two scripts are Save Garage's (`engine/xbox_cloud/windows`, by LotteWS, GPL-3.0), unchanged.
//! One starts the other inside the Xbox app's package, where the app's own sign-in signs each
//! request. No password or token comes here or to the disk, and the second script refuses every
//! address but this account's profile and GTA VI's own cloud storage. This is the client of its
//! pipe, after the same project's `native_bridge.py` and `transport.py`.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};

use super::{cloud::SCID, random_hex};

const LAUNCH: &str = include_str!("launch_xbox_app_broker.ps1");
const BROKER: &str = include_str!("native_storage_broker.ps1");

#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    /// By name, in small letters.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// What carries requests to the cloud: the Xbox app, or a cloud of the tests.
pub trait Link {
    fn xuid(&self) -> &str;
    fn gamertag(&self) -> &str;
    /// A request to GTA VI's cloud storage. `renew` asks for a new sign-in first.
    fn send(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: &[u8],
        renew: bool,
    ) -> Result<Answer>;
    /// One block of a new file, to the address the cloud gave for it. No sign-in goes there.
    fn upload(&mut self, url: &str, block: &[u8]) -> Result<Answer>;
}

/// The folder of one connection. It holds the account's number and name, so it goes with the
/// connection.
struct Session(PathBuf);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct XboxApp {
    pipe: Option<BufReader<fs::File>>,
    xuid: String,
    gamertag: String,
    blocks: reqwest::blocking::Client,
    _session: Session,
}

fn why(state: &Value) -> String {
    let word = |key: &str| {
        state
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    match word("reason").as_str() {
        "No Xbox app account is signed in" => {
            return "Open the Xbox app on this PC and sign in with the account you play GTA VI on. Then try again.".into();
        }
        "Native authentication timed out" => return "The Xbox app did not answer in time. Open it, wait until it is signed in, and try again.".into(),
        "Native server profile verification failed" => {
            return "Xbox did not accept the Xbox app's sign-in. Open the Xbox app, sign out and in again, and try once more.".into();
        }
        _ => {}
    }
    let details = [word("errorType"), word("hresult"), word("stage")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    format!("The Xbox app's sign-in could not be used ({details}).")
}

fn clear_old_sessions(root: &Path) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok());
        if name.len() == 32
            && name.bytes().all(|b| b.is_ascii_hexdigit())
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && old.is_some_and(|age| age > Duration::from_secs(3600))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

impl XboxApp {
    /// Connects as the account that is signed in to the Xbox app.
    pub fn connect(work: &Path) -> Result<XboxApp> {
        ensure!(cfg!(windows), "Xbox cloud saves need Windows");
        let root = work.join("link");
        clear_old_sessions(&root);
        let session = Session(root.join(random_hex(16)?));
        let dir = std::path::absolute(&session.0)?;
        fs::create_dir_all(&dir)?;
        ensure!(
            !dir.to_string_lossy().contains(['"', '\r', '\n']),
            "The data folder's name holds a character the Xbox app cannot use"
        );
        let (launch, target, state) = (
            dir.join("launch_xbox_app_broker.ps1"),
            dir.join("target.json"),
            dir.join("state.json"),
        );
        fs::write(&launch, LAUNCH)?;
        fs::write(dir.join("native_storage_broker.ps1"), BROKER)?;
        fs::write(&target, json!({ "xuid": "", "scid": SCID }).to_string())?;
        let pipe = format!("XboxSaveTransfer-{}", random_hex(16)?);
        let windows =
            PathBuf::from(std::env::var_os("SystemRoot").context("Windows folder not found")?);
        let mut child =
            crate::process::command(windows.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ])
                .arg(&launch)
                .arg("-Metadata")
                .arg(&target)
                .arg("-Output")
                .arg(&state)
                .args(["-PipeName", &pipe])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .context("Windows PowerShell did not start")?;
        let read = || {
            fs::read(&state).ok().and_then(|raw| {
                serde_json::from_slice::<Value>(raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw))
                    .ok()
            })
        };
        let until = Instant::now() + Duration::from_secs(30);
        let started = loop {
            if let Some(status) = child.try_wait()? {
                break status.success();
            }
            if Instant::now() > until {
                let _ = child.kill();
                let _ = child.wait();
                bail!(
                    "The Xbox app did not answer in time. Open it, wait until it is signed in, and try again."
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !started {
            let said = read()
                .and_then(|s| Some(s.get("launcherError")?.as_str()?.trim().to_owned()))
                .unwrap_or_default();
            bail!(
                "The Xbox app could not be started for this. Install it from the Microsoft Store, open it once and sign in. {said}"
            );
        }
        // (The app's sign-in may take 30 seconds, and the check of the profile 25.)
        let until = Instant::now() + Duration::from_secs(90);
        let ready = loop {
            match read() {
                Some(state) if state.get("errorType").is_some() => bail!("{}", why(&state)),
                Some(state) if state["ready"] == true => break state,
                _ => ensure!(
                    Instant::now() < until,
                    "The Xbox app did not answer in time. Open it, wait until it is signed in, and try again."
                ),
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\{pipe}"))
            .context("The connection to the Xbox app was lost")?;
        let text = |key: &str| {
            ready
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let app = XboxApp {
            pipe: Some(BufReader::new(file)),
            xuid: text("xuid"),
            gamertag: text("gamertag"),
            blocks: reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .https_only(true)
                .timeout(Duration::from_secs(60))
                .build()?,
            _session: session,
        };
        ensure!(
            ready["server_profile_verified"] == true
                && !app.xuid.is_empty()
                && app.xuid.bytes().all(|b| b.is_ascii_digit()),
            "Xbox did not confirm the account of the Xbox app"
        );
        Ok(app)
    }

    fn ask(&mut self, command: &Value) -> Result<Value> {
        let pipe = self
            .pipe
            .as_mut()
            .context("The connection to the Xbox app was lost")?;
        let mut talk = || -> Result<Value> {
            let mut line = serde_json::to_vec(command)?;
            line.push(b'\n');
            pipe.get_mut().write_all(&line)?;
            let mut answer = String::new();
            ensure!(pipe.read_line(&mut answer)? > 0, "no answer");
            Ok(serde_json::from_str(&answer)?)
        };
        let answer = talk();
        if answer.is_err() {
            self.pipe = None;
        }
        answer.context("The connection to the Xbox app was lost")
    }
}

impl Drop for XboxApp {
    fn drop(&mut self) {
        if self.pipe.is_some() {
            let _ = self.ask(&json!({ "command": "close" }));
        }
    }
}

impl Link for XboxApp {
    fn xuid(&self) -> &str {
        &self.xuid
    }

    fn gamertag(&self) -> &str {
        &self.gamertag
    }

    fn send(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: &[u8],
        renew: bool,
    ) -> Result<Answer> {
        let headers: BTreeMap<_, _> = headers.iter().map(|(name, value)| (*name, value)).collect();
        let mut command = json!({ "command": "http", "method": method, "url": url, "headers": headers, "body_base64": BASE64.encode(body) });
        if renew {
            command["force_refresh"] = true.into();
        }
        let answer = self.ask(&command)?;
        if let Some(error) = answer.get("native_error").and_then(Value::as_str) {
            bail!(
                "Xbox could not be reached ({error}, {})",
                answer["hresult"].as_str().unwrap_or_default()
            );
        }
        Ok(Answer {
            status: answer["status"]
                .as_u64()
                .and_then(|s| s.try_into().ok())
                .context("Xbox gave an answer that cannot be read")?,
            headers: answer["headers"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(name, value)| {
                    Some((name.to_ascii_lowercase(), value.as_str()?.to_owned()))
                })
                .collect(),
            body: BASE64.decode(answer["body_base64"].as_str().unwrap_or_default())?,
        })
    }

    fn upload(&mut self, url: &str, block: &[u8]) -> Result<Answer> {
        // (The address is a key to the file: it must not get into a message.)
        let answer = self
            .blocks
            .put(url)
            .header("Content-Type", "application/octet-stream")
            .header("x-ms-blob-type", "BlockBlob")
            .body(block.to_vec())
            .send()
            .map_err(|e| e.without_url())?;
        Ok(Answer {
            status: answer.status().as_u16(),
            headers: BTreeMap::new(),
            body: Vec::new(),
        })
    }
}
