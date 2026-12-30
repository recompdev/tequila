//! GTA VI's saves in the Xbox cloud ("connected storage"): what is there, and putting another
//! version in a slot that is there.
//!
//! The requests, their order and the checks around a change are those of Save Garage's `storage.py`
//! and `uploads.py` (LotteWS, GPL-3.0), which players have tested on Xbox Series X and S. A slot is
//! a "container" of named parts; a change uploads new parts first and then swaps the container's
//! list in one step, only if nobody changed it since it was read (`If-Match`).

use std::{collections::BTreeMap, fs, path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};

use super::{
    broker::{Answer, Link},
    iso, now, random_uuid,
};

pub const SCID: &str = "00000000-0000-0000-0000-00007952987a";
const PFN: &str = "RockstarGamesInc.28872443D20A7_k2ss7vbb13xte";
const BLOCK: usize = 4 << 20;
/// More than any save of the game, which writes 16 MiB at the most at once.
const LARGEST: usize = 64 << 20;

pub type Parts = BTreeMap<String, Vec<u8>>;

/// A slot in the cloud's list of all: its container's file, the name to show and the version.
#[derive(Clone, PartialEq)]
struct Entry {
    file: String,
    shown: String,
    etag: String,
}

/// The story's slots, and the names of what else the game keeps there.
#[derive(Default)]
pub struct Saves {
    pub slots: BTreeMap<String, Container>,
    pub others: Vec<String>,
}

/// A slot as the cloud has it.
#[derive(Debug, Clone)]
pub struct Container {
    file: String,
    shown: String,
    etag: String,
    /// The parts' names, and the files they are in.
    list: BTreeMap<String, String>,
    pub parts: Parts,
}

/// What it is, without what it holds.
#[cfg(test)]
impl std::fmt::Display for Container {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<_> = self
            .parts
            .iter()
            .map(|(name, data)| (name, data.len()))
            .collect();
        write!(
            f,
            "{} ({:?}, version {:?}): {parts:?}",
            self.file, self.shown, self.etag
        )
    }
}

pub struct Cloud<'a> {
    link: &'a mut dyn Link,
    root: String,
    /// Where the number of a lock is kept until the cloud has it back.
    lock_file: PathBuf,
    lock: Option<String>,
    /// How long to wait before asking again.
    pause: Duration,
}

fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b',' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A container's name without what says that it is one: `,savedgame`, which Xbox does not always
/// write in the same letters.
fn name_of(file: &str) -> Option<&str> {
    file.rsplit_once(',')
        .filter(|(_, kind)| kind.eq_ignore_ascii_case("savedgame"))
        .map(|(name, _)| name)
}

/// `SARC0003,savedgame` is slot `SARC0003`. Everything else (the profile, the settings) is left
/// alone.
fn slot_of(file: &str) -> Option<String> {
    let slot = name_of(file).unwrap_or(file).to_ascii_uppercase();
    super::is_slot(&slot).then_some(slot)
}

fn list_of(manifest: &Value) -> Result<BTreeMap<String, String>> {
    let atoms = manifest
        .get("atoms")
        .or_else(|| manifest.get("Atoms"))
        .context("Xbox gave a save's list in a form this version does not know")?;
    let pairs: Vec<(Option<&str>, Option<&str>)> = match atoms {
        Value::Object(map) => map
            .iter()
            .map(|(name, atom)| (Some(name.as_str()), atom.as_str()))
            .collect(),
        Value::Array(all) => {
            let word = |item: &Value, small: &str, large: &str| {
                item.get(small).or_else(|| item.get(large)).cloned()
            };
            let mut list = BTreeMap::new();
            for item in all {
                let (name, atom) = (word(item, "name", "Name"), word(item, "atom", "Atom"));
                let (name, atom) = (
                    name.as_ref().and_then(Value::as_str),
                    atom.as_ref().and_then(Value::as_str),
                );
                insert(&mut list, name, atom)?;
            }
            return Ok(list);
        }
        _ => bail!("Xbox gave a save's list in a form this version does not know"),
    };
    let mut list = BTreeMap::new();
    for (name, atom) in pairs {
        insert(&mut list, name, atom)?;
    }
    Ok(list)
}

fn insert(
    list: &mut BTreeMap<String, String>,
    name: Option<&str>,
    atom: Option<&str>,
) -> Result<()> {
    let (name, atom) = name
        .zip(atom)
        .context("Xbox gave a save's list in a form this version does not know")?;
    let id = atom.split(',').next().unwrap_or_default();
    ensure!(
        !name.is_empty()
            && id.len() == 36
            && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
        "Xbox gave a save's list in a form this version does not know"
    );
    ensure!(
        list.insert(name.to_owned(), id.to_owned()).is_none(),
        "Xbox lists a part of a save twice"
    );
    Ok(())
}

/// Only an address of Microsoft's storage gets a part of a save.
fn block_address(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .host_str()
            .and_then(|h| h.strip_suffix(".blob.core.windows.net"))
            .is_some_and(|account| {
                !account.is_empty()
                    && account
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
}

impl<'a> Cloud<'a> {
    pub fn new(link: &'a mut dyn Link, lock_file: PathBuf) -> Self {
        let root = format!(
            "https://titlestorage.xboxlive.com/connectedstorage/users/xuid({})/scids/{SCID}",
            link.xuid()
        );
        Cloud {
            link,
            root,
            lock_file,
            lock: None,
            pause: Duration::from_secs(if cfg!(test) { 0 } else { 2 }),
        }
    }

    /// Asks once, and again what can be asked twice: what only reads (`again`), or was refused for
    /// a sign-in that ran out.
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
        extra: &[(&str, String)],
        again: bool,
    ) -> Result<Answer> {
        let mut headers = vec![
            ("x-xbl-contract-version", "107".to_owned()),
            ("x-xbl-pfn", PFN.to_owned()),
            ("accept", "application/json, */*".to_owned()),
            ("accept-language", "en-US".to_owned()),
            ("accept-encoding", "identity".to_owned()),
        ];
        if let Some(lock) = &self.lock {
            headers.push(("x-xbl-lock-ext", lock.clone()));
        }
        let body = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        if !body.is_empty() {
            headers.push(("content-type", "application/json".to_owned()));
        }
        headers.extend_from_slice(extra);
        let url = format!("{}{path}", self.root);
        let mut renew = false;
        for attempt in 0.. {
            let last = attempt == 2;
            match self.link.send(method, &url, &headers, &body, renew) {
                Ok(answer) if (200..300).contains(&answer.status) => {
                    ensure!(
                        answer.body.len() <= LARGEST,
                        "Xbox sent more than a save can hold"
                    );
                    return Ok(answer);
                }
                Ok(answer) if answer.status == 401 && !renew => renew = true,
                Ok(answer) if again && !last && (answer.status == 429 || answer.status >= 500) => {
                    std::thread::sleep(self.pause)
                }
                Ok(answer) => return Err(Refused(answer.status).into()),
                Err(_) if again && !last => std::thread::sleep(self.pause),
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }

    fn json(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let answer = self.call(method, path, body, &[], method == "GET")?;
        serde_json::from_slice(&answer.body).context("Xbox gave an answer that cannot be read")
    }

    /// The containers of the story's slots, and the files of the others.
    fn index(&mut self) -> Result<(BTreeMap<String, Entry>, Vec<String>)> {
        let (mut found, mut others) = (BTreeMap::new(), Vec::new());
        let mut next: Option<String> = None;
        for _ in 0..100 {
            let more = next
                .as_deref()
                .map(|t| format!("&continuationToken={}", escape(t)))
                .unwrap_or_default();
            let page = match self.json("GET", &format!("?maxItems=100{more}"), None) {
                // (An account that never saved in the cloud has no storage there yet.)
                Err(e)
                    if next.is_none()
                        && e.downcast_ref::<Refused>().is_some_and(|r| r.0 == 404) =>
                {
                    return Ok((found, others));
                }
                page => page?,
            };
            for entry in page["blobs"]
                .as_array()
                .context("Xbox gave an answer that cannot be read")?
            {
                let file = entry["fileName"]
                    .as_str()
                    .context("Xbox gave an answer that cannot be read")?;
                let Some(slot) = slot_of(file) else {
                    others.push(file.to_owned());
                    continue;
                };
                let text = |key: &str| entry[key].as_str().map(str::to_owned);
                let shown = text("displayName").unwrap_or_else(|| slot.clone());
                let one = Entry {
                    file: file.to_owned(),
                    shown,
                    etag: text("etag").unwrap_or_default(),
                };
                if let Some(other) = found.insert(slot.clone(), one.clone()) {
                    ensure!(other == one, "Xbox lists {slot} twice");
                }
            }
            let token = page
                .pointer("/pagingInfo/continuationToken")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty());
            if token.is_none() || token == next.as_deref() {
                return Ok((found, others));
            }
            next = token.map(str::to_owned);
        }
        bail!("Xbox lists more saves than this version can read")
    }

    /// The parts of a container and their files, and its version if the answer has it.
    fn list(&mut self, file: &str) -> Result<(BTreeMap<String, String>, String)> {
        let answer = self.call("GET", &format!("/{}", escape(file)), None, &[], true)?;
        let manifest = serde_json::from_slice(&answer.body)
            .context("Xbox gave an answer that cannot be read")?;
        Ok((
            list_of(&manifest)?,
            answer.headers.get("etag").cloned().unwrap_or_default(),
        ))
    }

    fn parts(&mut self, list: &BTreeMap<String, String>) -> Result<Parts> {
        list.iter()
            .map(|(name, id)| {
                Ok((
                    name.clone(),
                    self.call("GET", &format!("/{id},binary"), None, &[], true)?
                        .body,
                ))
            })
            .collect()
    }

    /// The story's slots with all they hold, or only some of them.
    pub fn download(&mut self, only: Option<&[&str]>) -> Result<Saves> {
        let (index, others) = self.index()?;
        let mut slots = BTreeMap::new();
        for (
            slot,
            Entry {
                file,
                shown,
                etag: listed,
            },
        ) in index
        {
            if only.is_some_and(|only| !only.contains(&slot.as_str())) {
                continue;
            }
            let one = |cloud: &mut Self| -> Result<Container> {
                let (list, etag) = cloud.list(&file)?;
                let parts = cloud.parts(&list)?;
                // (Not half of one save and half of the next.)
                ensure!(
                    cloud.list(&file)? == (list.clone(), etag.clone()),
                    "The Xbox changed this save just now. Try again in a moment."
                );
                let etag = if etag.is_empty() {
                    listed.clone()
                } else {
                    etag
                };
                Ok(Container {
                    file: file.clone(),
                    shown: shown.clone(),
                    etag,
                    list,
                    parts,
                })
            };
            let container = one(self).with_context(|| format!("Downloading {slot} from Xbox"))?;
            slots.insert(slot, container);
        }
        Ok(Saves { slots, others })
    }

    // ---- The lock: while it is ours, no console writes to the game's saves ----------------------

    fn keep_lock(&self) -> Result<()> {
        match &self.lock {
            Some(lock) => {
                fs::create_dir_all(self.lock_file.parent().context("No folder for the lock")?)?;
                fs::write(&self.lock_file, lock)?;
            }
            None => {
                let _ = fs::remove_file(&self.lock_file);
            }
        }
        Ok(())
    }

    /// Takes the lock. One that an earlier time could not give back is asked for by its own number,
    /// so it is no other's.
    pub fn lock(&mut self) -> Result<()> {
        let left = fs::read_to_string(&self.lock_file)
            .ok()
            .filter(|l| BASE64.decode(l).is_ok_and(|raw| raw.len() == 16));
        if left.is_some() {
            self.lock = left;
            self.unlock(false);
        }
        self.lock = Some(BASE64.encode(super::random::<16>()?));
        self.keep_lock()?;
        let taken = self.call(
            "PUT",
            "/lock?friendlyName=Tequila",
            None,
            &[("x-xbl-lock-ver", "1".into())],
            false,
        );
        match taken {
            Ok(_) => Ok(()),
            Err(error) => {
                if let Some(refused) = error.downcast_ref::<Refused>() {
                    let busy = refused.0 == 409;
                    self.lock = None;
                    self.keep_lock()?;
                    ensure!(
                        !busy,
                        "The Xbox is using these saves. Close GTA VI on the console, wait a minute and try again."
                    );
                } else {
                    // (No answer: the cloud may have given it.)
                    self.unlock(false);
                }
                Err(error)
            }
        }
    }

    /// Gives the lock back. If that does not get through, its number stays for the next time.
    pub fn unlock(&mut self, changed: bool) {
        if self.lock.is_none() {
            return;
        }
        for _ in 0..2 {
            match self.call(
                "DELETE",
                &format!("/lock?newSavesUploaded={changed}"),
                None,
                &[],
                false,
            ) {
                Err(e)
                    if e.downcast_ref::<Refused>()
                        .is_none_or(|r| r.0 == 429 || r.0 >= 500) =>
                {
                    std::thread::sleep(self.pause)
                }
                _ => {
                    self.lock = None;
                    let _ = self.keep_lock();
                    return;
                }
            }
        }
        self.lock = None;
    }

    // ---- A change -------------------------------------------------------------------------------

    fn upload(&mut self, data: &[u8]) -> Result<String> {
        let id = random_uuid()?;
        let place = self.json(
            "POST",
            &format!("/atoms/{id}"),
            Some(json!({ "size": data.len() })),
        )?;
        let address = place
            .get("blobUri")
            .or_else(|| place.get("BlobUri"))
            .and_then(Value::as_str)
            .context("Xbox gave no place for the save")?;
        ensure!(
            block_address(address),
            "Xbox named a place for the save that is not Microsoft's"
        );
        let mut blocks = Vec::new();
        for (n, block) in data.chunks(BLOCK).enumerate() {
            let name = BASE64.encode((n as u32).to_le_bytes());
            // (The address is signed: it stays as it is, with the block's name behind it.)
            let and = if address.contains('?') { '&' } else { '?' };
            let url = format!("{address}{and}comp=block&blockid={}", escape(&name));
            let mut tries = 0;
            loop {
                tries += 1;
                match self.link.upload(&url, block) {
                    Ok(answer) if (200..300).contains(&answer.status) => break,
                    Ok(answer) if tries == 3 => return Err(Refused(answer.status).into()),
                    Err(error) if tries == 3 => return Err(error),
                    _ => std::thread::sleep(self.pause),
                }
            }
            blocks.push(name);
        }
        self.call(
            "POST",
            &format!("/atoms/{id}?commit=true"),
            Some(json!({ "blockIds": blocks, "size": data.len() })),
            &[],
            false,
        )?;
        Ok(id)
    }

    /// Puts `parts` in the slot `before` was read from, if it is still as it was read, and reads
    /// them back. Needs the lock. What else the slot has stays. `swapped` hears `true` right before
    /// the slot may become another one, and `false` if Xbox then said no.
    pub fn replace(
        &mut self,
        before: &Container,
        parts: &Parts,
        mut swapped: impl FnMut(bool) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.lock.is_some(), "The Xbox saves are not locked");
        ensure!(
            parts.keys().all(|name| before.parts.contains_key(name)),
            "This save has other parts than the one on Xbox"
        );
        ensure!(
            !before.etag.is_empty(),
            "Xbox did not say which version it has"
        );
        const CHANGED: &str =
            "The save on Xbox changed in the meantime. Nothing was sent. Check again.";
        let same = |now: &(BTreeMap<String, String>, String)| {
            now.0 == before.list && (now.1.is_empty() || now.1 == before.etag)
        };
        ensure!(same(&self.list(&before.file)?), CHANGED);
        let mut list = before.list.clone();
        for (name, data) in parts
            .iter()
            .filter(|(name, data)| before.parts[*name] != **data)
        {
            list.insert(name.clone(), self.upload(data)?);
        }
        ensure!(same(&self.list(&before.file)?), CHANGED);
        let atoms: Vec<_> = list
            .iter()
            .map(|(name, id)| json!({ "name": name, "atom": id }))
            .collect();
        let name = name_of(&before.file)
            .context("Xbox names this save in a way this version does not know")?;
        let path = format!(
            "/savedgames/{}?clientFileTime={}&displayName={}",
            escape(name),
            escape(&iso(now())),
            escape(&before.shown)
        );
        swapped(true)?;
        let answer = self.call(
            "PUT",
            &path,
            Some(json!({ "atoms": atoms })),
            &[("if-match", before.etag.clone())],
            false,
        );
        if let Err(error) = answer {
            // (Of a 500 nobody knows how far it got.)
            if let Some(refused) = error.downcast_ref::<Refused>().filter(|r| r.0 < 500) {
                swapped(false)?;
                ensure!(refused.0 != 412, CHANGED);
            }
            return Err(error);
        }
        let mut whole = before.parts.clone();
        whole.extend(parts.clone());
        let (now, _) = self.list(&before.file)?;
        ensure!(
            self.parts(&now)? == whole,
            "The save on Xbox does not read back as it was sent"
        );
        Ok(())
    }
}

/// The cloud answered, and said no.
#[derive(Debug)]
pub struct Refused(pub u16);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            401 | 403 => write!(
                f,
                "Xbox refused the sign-in (HTTP {}). Open the Xbox app, check the account and try again.",
                self.0
            ),
            status => write!(
                f,
                "Xbox answered with an error (HTTP {status}). Try again later."
            ),
        }
    }
}

impl std::error::Error for Refused {}
