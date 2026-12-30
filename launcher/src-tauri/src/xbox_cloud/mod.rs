//! The story's saves on Xbox and here, kept the same (PC Setup, Xbox cloud saves).
//!
//! Tequila runs the game's Xbox version, which writes the same save files on a PC as on the
//! console: a save goes from one to the other as it is, byte for byte. What is new on one side only
//! may go to the other. Where both have something new the player says which one stays. Nothing is
//! replaced before a copy of it is on the disk.
//!
//! `<data>/7952987A/xbox-sync/`: `<account>.json` (each slot as it was when both sides were last
//! the same), `<account>.lock` (`cloud.rs`), `copies/<time>/<slot>/` (what the Xbox cloud had
//! before a slot of it was replaced). `<account>` is a hash: no name and no number of the player is
//! kept.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod asav;
mod broker;
mod cloud;

use broker::{Link, XboxApp};
use cloud::{Cloud, Container, Parts, SCID, Saves};

/// The one player of the game's saves here, in the first profile (`players::FIRST`).
const USER: &str = "0009000000000001";
/// In a copy's folder: what of it was replaced on Xbox, and when, so what there is to put back.
const SENT: &str = "sent";

fn is_slot(name: &str) -> bool {
    name.len() == 8
        && name
            .strip_prefix("SARC")
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    use ring::rand::SecureRandom;
    let mut bytes = [0; N];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Windows gave no random number"))?;
    Ok(bytes)
}

fn random_hex(bytes: usize) -> Result<String> {
    Ok(hex::encode(&random::<16>()?[..bytes]))
}

fn random_uuid() -> Result<String> {
    let mut raw = random::<16>()?;
    raw[6] = raw[6] & 0x0F | 0x40;
    raw[8] = raw[8] & 0x3F | 0x80;
    let h = hex::encode_upper(raw);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

/// The time since 1970.
fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// As the cloud has a time: `2026-12-30T17:01:53.123456+00:00`.
fn iso(time: Duration) -> String {
    format!(
        "{}.{:06}+00:00",
        crate::sessions::stamp(time.as_secs()).trim_end_matches('Z'),
        time.subsec_micros()
    )
}

/// As a folder has it, so that the newest is the last: `20261230-170153-123`.
fn folder_time(milliseconds: u64) -> String {
    let seconds = crate::sessions::stamp(milliseconds / 1000)
        .replace(['-', ':', 'Z'], "")
        .replace('T', "-");
    format!("{seconds}-{:03}", milliseconds % 1000)
}

fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn account(link: &dyn Link) -> String {
    digest(format!("tequila xbox account {}", link.xuid()).as_bytes())[..16].to_owned()
}

fn work(data: &Path) -> Result<PathBuf> {
    Ok(crate::config::data_dir(data)?
        .join(crate::saves::TITLE)
        .join("xbox-sync"))
}

// ---- The saves here ("Saves" in native/docs/PC_SYSTEM.md) ---------------------------------------

/// A slot's folder under the `saves` folder: its name and FNV-1a of it.
fn folder(saves: &Path, slot: &str) -> PathBuf {
    let hash = slot.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
    });
    saves
        .join(USER)
        .join(SCID)
        .join(format!("{slot}~{hash:016x}"))
}

fn versions(folder: &Path) -> Result<Vec<u64>> {
    let mut found = Vec::new();
    match fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let name = entry?.file_name().to_string_lossy().into_owned();
                found.extend(
                    name.strip_prefix('v')
                        .filter(|n| !n.starts_with('0'))
                        .and_then(|n| n.parse::<u64>().ok()),
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    found.sort_unstable_by(|a, b| b.cmp(a));
    Ok(found)
}

fn names_in(mut manifest: &[u8]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    while !manifest.is_empty() {
        let (len, rest) = manifest.split_first_chunk::<4>()?;
        let (name, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        names.push(String::from_utf8(name.to_vec()).ok()?);
        manifest = rest;
    }
    (names.len() >= 2).then_some(names)
}

/// The parts of a version, if it is whole.
fn whole(version: &Path, slot: &str) -> Option<Parts> {
    let names = names_in(&fs::read(version.join("manifest")).ok()?)?;
    let parts = &names[2..];
    // (The oldest saves have no count.)
    let counted = fs::read(version.join("blobs"))
        .map_or(true, |count| count == (parts.len() as u32).to_le_bytes());
    if names[0] != slot || !counted {
        return None;
    }
    parts
        .iter()
        .enumerate()
        .map(|(n, name)| Some((name.clone(), fs::read(version.join(n.to_string())).ok()?)))
        .collect()
}

/// A slot as the game would load it. One of which nothing can be read is an error, not an empty
/// slot.
fn local(saves: &Path, slot: &str) -> Result<Option<Parts>> {
    let folder = folder(saves, slot);
    let versions = versions(&folder)?;
    let newest = versions
        .iter()
        .find_map(|n| whole(&folder.join(format!("v{n}")), slot));
    ensure!(
        newest.is_some() || versions.is_empty(),
        "The save on this PC cannot be read"
    );
    Ok(newest)
}

fn local_slots(saves: &Path) -> Result<Vec<String>> {
    match fs::read_dir(saves.join(USER).join(SCID)) {
        Ok(entries) => Ok(entries
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|e| {
                Some(
                    e.file_name()
                        .to_string_lossy()
                        .split_once('~')?
                        .0
                        .to_owned(),
                )
            })
            .filter(|slot| is_slot(slot) && folder(saves, slot).is_dir())
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// Writes a slot's next version, as the game does.
fn put(saves: &Path, slot: &str, parts: &Parts) -> Result<()> {
    let folder = folder(saves, slot);
    let next = versions(&folder)?.first().map_or(1, |n| n + 1);
    let version = folder.join(format!("v{next}"));
    fs::create_dir_all(&version)?;
    let mut manifest = Vec::new();
    // (The game shows the title that is in the save, not this second name.)
    for name in [slot, slot]
        .into_iter()
        .chain(parts.keys().map(String::as_str))
    {
        manifest.extend_from_slice(&(name.len() as u32).to_le_bytes());
        manifest.extend_from_slice(name.as_bytes());
    }
    for (n, data) in parts.values().enumerate() {
        fs::write(version.join(n.to_string()), data)?;
    }
    fs::write(version.join("blobs"), (parts.len() as u32).to_le_bytes())?;
    fs::write(version.join("manifest"), manifest)?;
    ensure!(
        whole(&version, slot).as_ref() == Some(parts),
        "The save was not written whole"
    );
    Ok(())
}

// ---- What there is on both sides ----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Side {
    title: String,
    time: u64,
    percent: Option<f32>,
    hash: String,
    /// Why it stays where it is.
    problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Same,
    /// New on Xbox only.
    XboxNewer,
    /// New here only.
    PcNewer,
    /// Different, and nobody but the player knows which one stays.
    Both,
    OnlyXbox,
    /// Xbox has no such slot, and none is made there: that way is not tried out by anybody.
    OnlyPc,
    Unreadable,
}

#[derive(Debug, Serialize)]
pub struct Slot {
    slot: String,
    state: State,
    xbox: Option<Side>,
    pc: Option<Side>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    gamertag: String,
    account: String,
    slots: Vec<Slot>,
    /// What else the game keeps on Xbox. It says whether an account without saves is one that has
    /// played.
    others: Vec<String>,
    /// When something was last sent, in seconds since 1970, if there is a copy of what Xbox had
    /// before.
    sent: Option<u64>,
}

fn story(parts: &Parts) -> Result<asav::Story> {
    let part = |name: &str| parts.get(name).context("This save has no story data");
    asav::read(part(asav::DATA)?, part(asav::HEADER)?)
}

fn hash(parts: &Parts) -> String {
    digest(parts.get(asav::DATA).map_or(&[], Vec::as_slice))
}

fn side(parts: Result<Option<Parts>>) -> Option<Side> {
    let bad = |hash, error: anyhow::Error| Side {
        title: String::new(),
        time: 0,
        percent: None,
        hash,
        problem: Some(error.to_string()),
    };
    match parts {
        Ok(None) => None,
        Ok(Some(parts)) => Some(match story(&parts) {
            Ok(s) => Side {
                title: s.title,
                time: s.time,
                percent: s.percent,
                hash: hash(&parts),
                problem: None,
            },
            Err(error) => bad(hash(&parts), error),
        }),
        Err(error) => Some(bad(String::new(), error)),
    }
}

fn state(xbox: Option<&Side>, pc: Option<&Side>, last: Option<&String>) -> State {
    match (xbox, pc) {
        (Some(x), _) if x.problem.is_some() => State::Unreadable,
        (_, Some(p)) if p.problem.is_some() => State::Unreadable,
        (Some(x), Some(p)) if x.hash == p.hash => State::Same,
        (Some(_), Some(p)) if last == Some(&p.hash) => State::XboxNewer,
        (Some(x), Some(_)) if last == Some(&x.hash) => State::PcNewer,
        (Some(_), Some(_)) => State::Both,
        (Some(_), None) => State::OnlyXbox,
        (None, _) => State::OnlyPc,
    }
}

type Known = BTreeMap<String, String>;

fn known(work: &Path, account: &str) -> Known {
    // (Without it a slot that differs is asked about, so nothing is lost.)
    fs::read(work.join(format!("{account}.json")))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

fn keep_known(work: &Path, account: &str, known: &Known) -> Result<()> {
    fs::create_dir_all(work)?;
    let mut file = tempfile::NamedTempFile::new_in(work)?;
    serde_json::to_writer_pretty(&mut file, known)?;
    file.persist(work.join(format!("{account}.json")))?;
    Ok(())
}

fn compare(
    data: &Path,
    gamertag: String,
    account: String,
    Saves {
        slots: xbox,
        others,
    }: Saves,
) -> Result<Overview> {
    let (work, saves) = (work(data)?, crate::saves::live(data));
    let mut known = known(&work, &account);
    let before = known.clone();
    let mut names = local_slots(&saves)?;
    names.extend(xbox.keys().cloned());
    names.sort();
    names.dedup();
    let slots: Vec<Slot> = names
        .into_iter()
        .map(|slot| {
            let (xbox, pc) = (
                side(Ok(xbox.get(&slot).map(|c| c.parts.clone()))),
                side(local(&saves, &slot)),
            );
            let state = state(xbox.as_ref(), pc.as_ref(), known.get(&slot));
            Slot {
                slot,
                state,
                xbox,
                pc,
            }
        })
        .collect();
    for slot in slots.iter().filter(|s| s.state == State::Same) {
        known.extend(
            slot.pc
                .as_ref()
                .map(|pc| (slot.slot.clone(), pc.hash.clone())),
        );
    }
    if known != before {
        keep_known(&work, &account, &known)?;
    }
    let sent = last_copy(&work, &account)?.map(|(_, sent)| sent.time);
    Ok(Overview {
        gamertag,
        account,
        slots,
        others,
        sent,
    })
}

// ---- Copies of what Xbox had --------------------------------------------------------------------

#[derive(Default, Serialize, Deserialize)]
struct Sent {
    time: u64,
    slots: Vec<String>,
}

fn copy_folder(work: &Path, account: &str) -> Result<PathBuf> {
    let copies = work.join("copies");
    fs::create_dir_all(&copies)?;
    let mut time = now().as_millis() as u64;
    loop {
        let dir = copies.join(format!("{}-{account}", folder_time(time)));
        match fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => time += 1,
            made => return made.map(|()| dir).map_err(Into::into),
        }
    }
}

fn keep_copy(dir: &Path, slot: &str, parts: &Parts) -> Result<()> {
    let dir = dir.join(slot);
    fs::create_dir(&dir)?;
    for (n, (name, data)) in parts.iter().enumerate() {
        // (The two parts of a story by name; what else there may be by number.)
        let file = if [asav::DATA, asav::HEADER].contains(&name.as_str()) {
            name.clone()
        } else {
            format!("part {n}")
        };
        fs::write(dir.join(&file), data)?;
        ensure!(
            fs::read(dir.join(&file))? == *data,
            "The copy of the Xbox save was not written whole"
        );
    }
    Ok(())
}

/// The newest copy of which something was replaced.
fn last_copy(work: &Path, account: &str) -> Result<Option<(PathBuf, Sent)>> {
    let entries = match fs::read_dir(work.join("copies")) {
        Ok(entries) => entries.collect::<std::io::Result<Vec<_>>>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let sent = |dir: &Path| {
        serde_json::from_slice::<Sent>(&fs::read(dir.join(SENT)).ok()?)
            .ok()
            .filter(|s| !s.slots.is_empty())
    };
    Ok(entries
        .into_iter()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(account))
        })
        .filter_map(|p| sent(&p).map(|s| (p, s)))
        .max_by(|a, b| a.0.cmp(&b.0)))
}

// ---- What the player asks for -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum To {
    Pc,
    Xbox,
}

/// One slot to copy, with both sides as the player saw them.
#[derive(Debug, Deserialize)]
pub struct Choice {
    slot: String,
    to: To,
    xbox: String,
    pc: Option<String>,
}

fn download(link: &mut dyn Link, work: &Path) -> Result<Saves> {
    let lock = work.join(format!("{}.lock", account(link)));
    Cloud::new(link, lock).download(None)
}

fn send(
    link: &mut dyn Link,
    work: &Path,
    wanted: &[(String, Container, Parts)],
    mut done: impl FnMut(&str, &Parts) -> Result<()>,
) -> Result<()> {
    let account = account(link);
    let dir = copy_folder(work, &account)?;
    for (slot, before, _) in wanted {
        keep_copy(&dir, slot, &before.parts)?;
    }
    let mut cloud = Cloud::new(link, work.join(format!("{account}.lock")));
    cloud.lock()?;
    let mut sent = Sent {
        time: now().as_secs(),
        slots: Vec::new(),
    };
    let result = wanted.iter().try_for_each(|(slot, before, parts)| {
        let note = |swapped| {
            if swapped {
                sent.slots.push(slot.clone())
            } else {
                sent.slots.retain(|s| s != slot)
            }
            Ok(fs::write(dir.join(SENT), serde_json::to_vec(&sent)?)?)
        };
        cloud
            .replace(before, parts, note)
            .with_context(|| format!("Sending {slot} to Xbox"))?;
        done(slot, parts)
    });
    cloud.unlock(!sent.slots.is_empty());
    result
}

fn sync(
    link: &mut dyn Link,
    data: &Path,
    shown_account: &str,
    choices: &[Choice],
) -> Result<String> {
    let account = account(link);
    ensure!(
        account == shown_account,
        "Another account is signed in to the Xbox app now. Check again."
    );
    ensure!(!choices.is_empty(), "Nothing to copy");
    let (work, saves) = (work(data)?, crate::saves::live(data));
    let mut known = known(&work, &account);
    let names: Vec<&str> = choices.iter().map(|c| c.slot.as_str()).collect();
    ensure!(
        names
            .iter()
            .enumerate()
            .all(|(n, slot)| is_slot(slot) && !names[..n].contains(slot)),
        "Unknown save slot"
    );
    let mut xbox = Cloud::new(link, work.join(format!("{account}.lock")))
        .download(Some(&names))?
        .slots;

    let (mut here, mut there) = (Vec::new(), Vec::new());
    for choice in choices {
        let slot = &choice.slot;
        let container = xbox
            .remove(slot)
            .with_context(|| format!("{slot} is not on Xbox any more. Check again."))?;
        let pc = local(&saves, slot)?;
        ensure!(
            hash(&container.parts) == choice.xbox && pc.as_ref().map(hash) == choice.pc,
            "The saves changed in the meantime. Nothing was copied. Check again."
        );
        match choice.to {
            To::Pc => {
                story(&container.parts).with_context(|| format!("{slot} from Xbox"))?;
                here.push((slot.clone(), container.parts));
            }
            To::Xbox => {
                let mut pc = pc.with_context(|| format!("{slot} is not on this PC"))?;
                story(&pc).with_context(|| format!("{slot} on this PC"))?;
                pc.retain(|name, _| [asav::DATA, asav::HEADER].contains(&name.as_str()));
                there.push((slot.clone(), container, pc));
            }
        }
    }

    let mut message = Vec::new();
    if !here.is_empty() {
        fs::create_dir_all(&work)?;
        crate::saves::change(data, &work, |saves| {
            here.iter()
                .try_for_each(|(slot, parts)| put(saves, slot, parts))
        })?;
        known.extend(here.iter().map(|(slot, parts)| (slot.clone(), hash(parts))));
        keep_known(&work, &account, &known)?;
        message.push(format!("Copied to this PC: {}.", here.len()));
    }
    if !there.is_empty() {
        let result = send(link, &work, &there, |slot, parts| {
            known.insert(slot.to_owned(), hash(parts));
            keep_known(&work, &account, &known)
        });
        if let Err(error) = result {
            if message.is_empty() {
                return Err(error);
            }
            bail!("{} {error:#}", message.join(" "));
        }
        message.push(format!("Copied to Xbox: {}.", there.len()));
    }
    Ok(message.join(" "))
}

fn undo(link: &mut dyn Link, data: &Path, shown_account: &str) -> Result<String> {
    let account = account(link);
    ensure!(
        account == shown_account,
        "Another account is signed in to the Xbox app now. Check again."
    );
    let work = work(data)?;
    let (copy, sent) =
        last_copy(&work, &account)?.context("There is no copy of an Xbox save to put back")?;
    let mut old = BTreeMap::new();
    for slot in sent.slots.into_iter().filter(|slot| is_slot(slot)) {
        let read = |name: &str| Ok((name.to_owned(), fs::read(copy.join(&slot).join(name))?));
        let parts: Parts = [asav::DATA, asav::HEADER]
            .into_iter()
            .map(read)
            .collect::<Result<_>>()?;
        story(&parts)?;
        old.insert(slot, parts);
    }
    let names: Vec<&str> = old.keys().map(String::as_str).collect();
    let mut now = Cloud::new(link, work.join(format!("{account}.lock")))
        .download(Some(&names))?
        .slots;
    let wanted = old
        .into_iter()
        .map(|(slot, parts)| {
            let container = now
                .remove(&slot)
                .with_context(|| format!("{slot} is not on Xbox any more. Check again."))?;
            Ok((slot, container, parts))
        })
        .collect::<Result<Vec<_>>>()?;
    // (What is on Xbox now is copied as well, and is what the next one of these puts back.)
    send(link, &work, &wanted, |_, _| Ok(()))?;
    fs::remove_file(copy.join(SENT))?;
    Ok(format!("Put back on Xbox: {}.", wanted.len()))
}

/// What the account that is signed in to the Xbox app has in the cloud. Reads only.
pub struct Found {
    gamertag: String,
    account: String,
    xbox: Saves,
}

pub fn look(data: &Path) -> Result<Found> {
    let work = work(data)?;
    let mut app = XboxApp::connect(&work)?;
    let xbox = download(&mut app, &work)?;
    Ok(Found {
        gamertag: app.gamertag().to_owned(),
        account: account(&app),
        xbox,
    })
}

impl Found {
    pub fn compare(self, data: &Path) -> Result<Overview> {
        compare(data, self.gamertag, self.account, self.xbox)
    }
}

pub fn copy(data: &Path, account: &str, choices: &[Choice]) -> Result<String> {
    sync(&mut XboxApp::connect(&work(data)?)?, data, account, choices)
}

pub fn put_back(data: &Path, account: &str) -> Result<String> {
    undo(&mut XboxApp::connect(&work(data)?)?, data, account)
}

#[cfg(test)]
mod tests;
