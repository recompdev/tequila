//! "XeMFG standalone" of dashdogy's MFG Unlocker: it makes the pictures between two with Intel's XeSS, 2x to 6x or as
//! many as a frame rate needs. It has to find two things, and gets them only from a player who switched the option on:
//!
//! - Intel's `libxess_fg.dll` and `libxell.dll` in a folder `RTXMFG-XeSS` beside its own DLL. That they are there is
//!   not without effect while it is off: 1.8.2 then puts its hooks for a switch in the middle of a game (in Reflex's
//!   sleep and the swap chain) into every start with DLSS frame generation.
//! - `"xemfgStandalone": 1` in its settings, `MFG-Unlocker\RTXMFG-Universal.json` beside the program that loads it. A
//!   number and not `true`, with which it would pass over the whole file.
//!
//! What this module puts there it marks, and takes back when the option is off again. What a player set up without it,
//! in the unlocker's own menu or by hand, has no mark and stays.
//!
//! With XeMFG off it also keeps DLSS's own 3x and 4x on an RTX 20 or 30 ([`settle_metering`]).

use std::{
    ffi::OsString,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value};
use tempfile::NamedTempFile;

use crate::config::LaunchOptions;
use crate::settings::Values;

pub const PAIR: [&str; 2] = ["libxess_fg.dll", "libxell.dll"];
const PAIR_FOLDER: &str = "RTXMFG-XeSS";
const PAIR_MARK: &str = "copied-by-tequila.txt";
const FOLDER: &str = "MFG-Unlocker";
const CONTROL: &str = "RTXMFG-Universal.json";
const CONTROL_MARK: &str = "xemfg-by-tequila.txt";
const SWITCH: &str = "xemfgStandalone";
/// The unlocker reads no more of its settings than this.
const CONTROL_MOST: usize = 4096;
/// The unlocker's own defaults, for a player without settings of theirs: it reads no file without a `multiplier`.
const CONTROL_NEW: &str = r#"{"followGame":true,"mode":"follow","multiplier":2,"dlssgDefaults":1,"version":13}"#;

/// Whether a start is to have it: the option is on, and nothing else makes the pictures between two. DLSS INT8 does
/// that itself (the two crash together), and with FSR's, XeSS's or ANR's own frame generation there would be two at once.
pub fn wanted(launch: &LaunchOptions, settings: &Values) -> bool {
    let value = |key: &str| settings.get(key).map(|v| v.trim().to_ascii_lowercase());
    let generates = !matches!(value("frame_generation").as_deref(), None | Some("off" | "default"));
    let other = matches!(value("frame_generator").as_deref(), Some("fsr" | "xess" | "anr"));
    !launch.optiscaler_xefg && launch.xemfg_standalone && launch.use_mfg_unlocker && launch.dlss_int8 == "off" && !(generates && other)
}

/// How many times the frames the player asks for in Frame Generation, for a first start with it.
pub fn multiplier(settings: &Values) -> Option<u32> {
    let value = settings.get("frame_generation")?.trim().to_ascii_lowercase();
    let times = value.strip_suffix('x')?.parse().ok()?;
    (2..=6).contains(&times).then_some(times)
}

/// The settings the unlocker will read in a program in `dir`, and what is in them.
pub fn settings_file(dir: &Path) -> (PathBuf, Map<String, Value>) {
    let path = control(dir, std::env::var_os("RTX_MFG_CONFIG_PATH"));
    let map = read(&path).ok().flatten().and_then(|text| parsed(&text).ok()).unwrap_or_default();
    (path, map)
}

/// What the unlocker's own menu says of DLSS's multiplier, where it does not follow the game.
#[derive(Debug, PartialEq)]
pub enum OwnMode {
    Dynamic,
    Fixed(u64),
}

/// As the unlocker reads it: without `followGame` the file is from before there was such a choice, and does not follow.
pub fn own_mode(map: &Map<String, Value>) -> Option<OwnMode> {
    let times = map.get("multiplier").and_then(Value::as_u64)?;
    if map.get("followGame").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    Some(if map.get("mode").and_then(Value::as_str) == Some("dynamic") { OwnMode::Dynamic } else { OwnMode::Fixed(times) })
}

/// Sets one value there, or takes it out for the unlocker's own default. A new file has what the unlocker asks of one.
pub fn set_value(dir: &Path, key: &str, value: Option<Value>) -> Result<()> {
    let gone = value.is_none();
    change(dir, gone, |text| match value {
        // (A preset B without the mark of a newer version is taken for the old default.)
        Some(value) if key == "dlssgPreset" => with(&with(text, "dlssgDefaults", 1)?, key, value),
        Some(value) => with(text, key, value),
        None => without(text, key),
    })
}

/// NVIDIA's Dynamic MFG on, or DLSS's multiplier left to the game.
pub fn set_dynamic(dir: &Path, on: bool) -> Result<()> {
    change(dir, !on, |text| with(&with(text, "followGame", !on)?, "mode", if on { "dynamic" } else { "follow" }))
}

/// `only_there`: a file that is not there is not begun for it.
fn change(dir: &Path, only_there: bool, new: impl FnOnce(&str) -> Result<String>) -> Result<()> {
    let path = control(dir, std::env::var_os("RTX_MFG_CONFIG_PATH"));
    let there = read(&path)?;
    if there.is_none() && only_there {
        return Ok(());
    }
    let text = completed(there.as_deref().unwrap_or(CONTROL_NEW)).with_context(|| format!("Reading {}", path.display()))?;
    let new = new(&text).with_context(|| format!("Changing {}", path.display()))?;
    ensure!(new.len() <= CONTROL_MOST, "{} would get too long for the unlocker", path.display());
    if there.as_deref() != Some(&new) {
        put(&path, new.as_bytes())?;
    }
    Ok(())
}

/// `text` with what the unlocker asks of a file. (One with a line or two from a guide it would pass over.)
fn completed(text: &str) -> Result<String> {
    let mut text = text.to_owned();
    if !parsed(&text)?.contains_key("multiplier") {
        for (key, value) in parsed(CONTROL_NEW)? {
            if !parsed(&text)?.contains_key(&key) {
                text = with(&text, &key, value)?;
            }
        }
    }
    Ok(text)
}

/// `text` without `key`, whose value is a number or a word, and every other character as it was.
fn without(text: &str, key: &str) -> Result<String> {
    let mut wanted = parsed(text)?;
    if wanted.remove(key).is_none() {
        return Ok(text.to_owned());
    }
    let name = format!("\"{key}\"");
    let start = text.find(&name).context("not there")?;
    let end = start + text[start..].find([',', '}']).context("not an object")?;
    let new = if text[end..].starts_with(',') {
        format!("{}{}", &text[..start], text[end + 1..].trim_start())
    } else {
        format!("{}{}", text[..start].trim_end().trim_end_matches(','), &text[end..])
    };
    ensure!(parsed(&new).ok() == Some(wanted), "{key} cannot be taken out");
    Ok(new)
}

fn whole(dir: &Path) -> bool {
    PAIR.iter().all(|name| dir.join(name).is_file())
}

/// The folder with Intel's files for `unlocker`: the first of `xess` that has both, or else those already beside it.
pub fn source(unlocker: &Path, xess: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    xess.into_iter().chain([unlocker.with_file_name(PAIR_FOLDER)]).find(|dir| whole(dir))
}

fn same(a: &Path, b: &Path) -> bool {
    let len = |path: &Path| fs::metadata(path).map(|file| file.len()).ok();
    len(a).is_some() && len(a) == len(b) && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("a file without a folder")?;
    fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.persist(path).with_context(|| format!("Writing {}", path.display()))?;
    Ok(())
}

/// Intel's two files from `xess` beside `unlocker`, where they are missing or are older copies of ours. A whole pair
/// the player put there is theirs. (The unlocker takes no single file, so half of one is made whole.)
pub fn copy_pair(unlocker: &Path, xess: &Path) -> Result<()> {
    let dir = unlocker.with_file_name(PAIR_FOLDER);
    let mark = dir.join(PAIR_MARK);
    if whole(&dir) && !mark.is_file() {
        return Ok(());
    }
    ensure!(whole(xess), "{} has no {} and {}", xess.display(), PAIR[0], PAIR[1]);
    if !mark.is_file() {
        put(&mark, b"TEQUILA copied the two DLLs here from its folder xess, for \"XeMFG standalone\". It removes them when that is off.\r\n")?;
    }
    for name in PAIR {
        let (from, to) = (xess.join(name), dir.join(name));
        if !same(&from, &to) {
            put(&to, &fs::read(&from)?)?;
        }
    }
    Ok(())
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("Removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Takes back what [`copy_pair`] did. The mark goes last: until then the next start tries again.
fn remove_pair(unlocker: &Path) -> Result<()> {
    let dir = unlocker.with_file_name(PAIR_FOLDER);
    if !dir.join(PAIR_MARK).is_file() {
        return Ok(());
    }
    for name in PAIR.into_iter().chain([PAIR_MARK]) {
        remove(&dir.join(name))?;
    }
    // (Not if anything else lies in it.)
    let _ = fs::remove_dir(&dir);
    Ok(())
}

/// The settings the unlocker will read in a program in `dir`: those `said` (`RTX_MFG_CONFIG_PATH`) names, or those in
/// its folder. An older version's beside the program go before them, for it moves them over its own at its start.
fn control(dir: &Path, said: Option<OsString>) -> PathBuf {
    if let Some(path) = said.filter(|path| !path.is_empty()) {
        return dir.join(path);
    }
    let beside = dir.join(CONTROL);
    if beside.is_file() { beside } else { dir.join(FOLDER).join(CONTROL) }
}

fn parsed(text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => bail!("not an object"),
        Err(error) => Err(error.into()),
    }
}

/// `text` with `value` for `key`, and every other character as it was.
fn with(text: &str, key: &str, value: impl Into<Value>) -> Result<String> {
    let value = value.into();
    let mut wanted = parsed(text)?;
    wanted.insert(key.into(), value.clone());
    let name = format!("\"{key}\"");
    let found = text.find(&name).and_then(|at| {
        let colon = at + name.len() + text[at + name.len()..].find(':')? + 1;
        let start = colon + text[colon..].find(|c: char| !c.is_whitespace())?;
        let end = start + text[start..].find(|c: char| c == ',' || c == '}' || c.is_whitespace())?;
        Some(start..end)
    });
    let new = if let Some(range) = found {
        format!("{}{value}{}", &text[..range.start], &text[range.end..])
    } else {
        let end = text.rfind('}').context("not an object")?;
        let comma = if parsed(text)?.is_empty() { "" } else { "," };
        format!("{}{comma}{name}:{value}{}", text[..end].trim_end(), &text[end..])
    };
    ensure!(parsed(&new).ok() == Some(wanted), "{key} cannot be set");
    Ok(new)
}

/// The settings switched on. Those that say no count for XeMFG get `times`.
fn switched_on(text: &str, times: Option<u32>) -> Result<String> {
    let mut text = completed(text)?;
    if let Some(times) = times
        && !parsed(&text)?.contains_key("xemfgFrames")
    {
        text = with(&text, "xemfgFrames", times)?;
    }
    with(&text, SWITCH, 1)
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Reading {}", path.display())),
    }
}

fn is_on(text: &str) -> bool {
    parsed(text).is_ok_and(|map| map.get(SWITCH).and_then(Value::as_u64) == Some(1))
}

fn ready(text: &str) -> bool {
    parsed(text).is_ok_and(|map| map.get(SWITCH).and_then(Value::as_u64) == Some(1) && map.contains_key("multiplier"))
}

fn switch_on(dir: &Path, said: Option<OsString>, times: Option<u32>) -> Result<()> {
    let path = control(dir, said);
    let old = read(&path)?;
    if old.as_deref().is_some_and(ready) {
        return Ok(());
    }
    let new = switched_on(old.as_deref().unwrap_or(CONTROL_NEW), times).with_context(|| format!("Changing {}", path.display()))?;
    ensure!(new.len() <= CONTROL_MOST, "{} would be longer than the unlocker reads", path.display());
    let mark = dir.join(FOLDER).join(CONTROL_MARK);
    put(&mark, b"TEQUILA switched \"XeMFG standalone\" on in RTXMFG-Universal.json. It switches it off again when its own option is off.\r\n")?;
    put(&path, new.as_bytes())
}

/// Takes back what [`switch_on`] did: a switch without its mark is the player's own.
fn switch_off(dir: &Path, said: Option<OsString>) -> Result<()> {
    let mark = dir.join(FOLDER).join(CONTROL_MARK);
    if !mark.is_file() {
        return Ok(());
    }
    let path = control(dir, said);
    if let Some(text) = read(&path)?
        && is_on(&text)
    {
        put(&path, with(&text, SWITCH, 0)?.as_bytes())?;
    }
    remove(&mark)
}

/// The unlocker's other settings, and what they say of an RTX 20 or 30. No other card reads the key.
const UI: &str = "RTX40MFG-UI.ini";
const UI_SECTION: &str = "[Compatibility]";
const METERING_KEY: &str = "Rtx30FlipMetering";
const METERING_OFF: &str = "Rtx30FlipMetering=0";
const METERING_MARK: &str = "; TEQUILA: 3x and 4x on an RTX 20 or 30. Goes again at 2x.";

/// In front of the line that was there before ours: an older version of the unlocker had the metering off by default, and guides for it say `=1`.
const METERING_WAS: &str = "; TEQUILA found here: ";

/// Whether the unlocker takes a line's value for "off". Anything it does not know (`0 ; a note`) counts as its default, which is on.
fn is_off(value: &str) -> bool {
    ["0", "false", "off"].iter().any(|off| value.trim().eq_ignore_ascii_case(off))
}

/// The first `[Compatibility]` of `lines`, and the first [`METERING_KEY`] in it with its value. Windows reads no other: neither a second section of the
/// name nor a second line.
fn metering_line<'a>(lines: &[&'a str]) -> (Option<usize>, Option<(usize, &'a str)>) {
    let Some(section) = lines.iter().position(|line| line.trim().eq_ignore_ascii_case(UI_SECTION)) else { return (None, None) };
    let of_section = lines.iter().enumerate().skip(section + 1).take_while(|(_, line)| !line.trim().starts_with('['));
    let mut values = of_section.filter_map(|(i, line)| {
        let (key, value) = line.split_once('=')?;
        key.trim().eq_ignore_ascii_case(METERING_KEY).then_some((i, value))
    });
    (Some(section), values.next())
}

/// `text` (an `RTX40MFG-UI.ini`) without the driver's flip metering for an RTX 20 or 30 (`off`), or as it was before.
/// None: it says so already.
fn metering(text: &str, off: bool) -> Option<String> {
    let mut lines: Vec<&str> = text.lines().collect();
    if off {
        match metering_line(&lines) {
            (_, Some((_, value))) if is_off(value) => return None,
            // On, or nothing the unlocker knows: with it an RTX 30 stays at 2x. The line comes back with 2x.
            (_, Some((at, _))) => {
                let was = format!("{METERING_WAS}{}", lines[at].trim());
                // (Ours, which the player changed since: the mark above it stays the only one.)
                let marked = at.checked_sub(1).is_some_and(|above| lines[above].trim() == METERING_MARK);
                let ours: &[&str] = if marked { &[&was, METERING_OFF] } else { &[METERING_MARK, &was, METERING_OFF] };
                lines.splice(at..=at, ours.iter().copied());
                return Some(lines.join("\r\n") + "\r\n");
            }
            (section, None) => {
                let at = section.map_or_else(
                    || {
                        lines.push(UI_SECTION);
                        lines.len()
                    },
                    |section| section + 1,
                );
                lines.splice(at..at, [METERING_MARK, METERING_OFF]);
            }
        }
    } else {
        let at = lines.iter().position(|line| line.trim() == METERING_MARK)?;
        lines.remove(at);
        let was = lines.get(at).and_then(|line| line.trim().strip_prefix(METERING_WAS));
        if was.is_some() {
            lines.remove(at);
        }
        // (Another value there is the player's.)
        if lines.get(at).is_some_and(|line| line.trim() == METERING_OFF) {
            lines.splice(at..=at, was);
        }
    }
    Some(lines.join("\r\n") + "\r\n")
}

/// Whether DLSS is asked for more than one picture to a frame. `LARP_MFG_RTX30_DISTINCT=0`: the unlocker's own default.
fn needs_distinct(times: Option<u32>, said: Option<&str>) -> bool {
    times.is_some_and(|times| times > 2) && said.map(str::trim) != Some("0")
}

/// With the driver's flip metering Streamline makes all pictures of a frame in one texture. Since 1.8 the unlocker takes
/// that only where its own layer saw each of them presented in turn, and else holds an RTX 20 or 30 at 2x for as long as
/// that DLSS lives. Without it each picture has a texture of its own, and there is nothing to prove. So a start with 3x
/// or more goes without; at 2x there is only one picture, and the metering stays.
///
/// A line that says otherwise gives way for as long: `=1` from a guide for an older version held a player's RTX 3060 at 2x
/// just the same. (`LARP_MFG_RTX30_DISTINCT=0` keeps it.)
fn settle_metering(dir: &Path, off: bool) -> Result<()> {
    let (own, beside) = (dir.join(FOLDER).join(UI), dir.join(UI));
    // At its start the unlocker takes each value of the file beside the program over into its own.
    let mut paths: Vec<_> = [own, beside.clone()].into_iter().filter(|path| path.is_file()).collect();
    if paths.is_empty() {
        paths.push(beside);
    }
    // (One that cannot be changed keeps nobody from the other.)
    let settled = paths.iter().map(|path| match metering(&read(path)?.unwrap_or_default(), off) {
        Some(new) => put(path, new.as_bytes()),
        None => Ok(()),
    });
    settled.collect::<Vec<_>>().into_iter().collect()
}

/// The unlocker's settings back at "Follow game", where its own menu fixed DLSS at no more than the launcher's Frame
/// Generation asks for (`times`; none: 2x, the least there is). None: they follow already, or make more, or are dynamic.
fn following(text: &str, times: Option<u32>) -> Result<Option<String>> {
    let map = parsed(text)?;
    let fixed = map.get("followGame").and_then(Value::as_bool) == Some(false) && map.get("mode").and_then(Value::as_str) == Some("fixed");
    let most = u64::from(times.unwrap_or(2).max(2));
    if !fixed || map.get("multiplier").and_then(Value::as_u64).is_none_or(|fixed| fixed > most) {
        return Ok(None);
    }
    with(&with(text, "followGame", true)?, "mode", "follow").map(Some)
}

/// A count fixed in the unlocker's menu goes before what the game asks for, in every later start as well: with 2x there
/// 3x and 4x do nothing, in the launcher and in F10, and nothing says why. One above the launcher's is a wish for more
/// than the game has, and stays. `LARP_MFG_FOLLOW=0`: so does any other.
fn settle_follow(dir: &Path, said: Option<OsString>, times: Option<u32>) -> Result<()> {
    let path = control(dir, said);
    if let Some(text) = read(&path)?
        && let Some(new) = following(&text, times).with_context(|| format!("Changing {}", path.display()))?
        && new.len() <= CONTROL_MOST
    {
        put(&path, new.as_bytes())?;
    }
    Ok(())
}

/// Takes back only what Tequila marked for XeMFG, leaving DLSS metering, `followGame`, and player-owned files alone.
/// Used when the unlocker is not loaded for a start (for example AMD/Intel without Streamline, or with the unlocker off).
pub fn cleanup(dirs: &[PathBuf], unlocker: Option<&Path>) {
    let said = || std::env::var_os("RTX_MFG_CONFIG_PATH");
    let done = |what: Result<()>| {
        if let Err(error) = what {
            eprintln!("XeMFG standalone: {error:#}");
        }
    };
    for dir in dirs {
        done(switch_off(dir, said()));
    }
    if let Some(unlocker) = unlocker {
        done(remove_pair(unlocker));
    }
}

/// Before a start of the programs in `dirs` with `unlocker`: with the folder of Intel's files the option is on, without
/// it off. Whether XeMFG is on then. A start never fails for it.
pub fn settle(dirs: &[PathBuf], unlocker: &Path, xess: Option<&Path>, times: Option<u32>) -> bool {
    let said = || std::env::var_os("RTX_MFG_CONFIG_PATH");
    let done = |what: Result<()>| what.map_err(|error| eprintln!("XeMFG standalone: {error:#}")).is_ok();
    let meter = |dir: &Path, off: bool| {
        if let Err(error) = settle_metering(dir, off) {
            eprintln!("MFG Unlocker's {UI}: {error:#}");
        }
    };
    if let Some(xess) = xess
        && done(copy_pair(unlocker, xess))
        && dirs.iter().all(|dir| done(switch_on(dir, said(), times)))
    {
        // (DLSS makes no pictures then: what an earlier start with 3x or more set for it goes again.)
        dirs.iter().for_each(|dir| meter(dir, false));
        return true;
    }
    let distinct = needs_distinct(times, std::env::var("LARP_MFG_RTX30_DISTINCT").ok().as_deref());
    let follow = std::env::var("LARP_MFG_FOLLOW").map_or(true, |value| value.trim() != "0");
    for dir in dirs {
        done(switch_off(dir, said()));
        meter(dir, distinct);
        if follow && let Err(error) = settle_follow(dir, said(), times) {
            eprintln!("MFG Unlocker's {CONTROL}: {error:#}");
        }
    }
    done(remove_pair(unlocker));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs.iter().map(|&(key, value)| (key.to_owned(), value.to_owned())).collect()
    }

    /// Every file below `dir` with what is in it.
    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let (mut found, mut folders) = (Vec::new(), vec![dir.to_owned()]);
        while let Some(folder) = folders.pop() {
            for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
                if path.is_dir() { folders.push(path) } else { found.push((path.clone(), fs::read(&path).unwrap())) }
            }
        }
        found.sort();
        found
    }

    struct Place {
        temp: tempfile::TempDir,
        unlocker: PathBuf,
        xess: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let (unlocker, xess) = (temp.path().join("mfg").join("MFGUnlocker.dll"), temp.path().join("xess"));
            fs::create_dir_all(unlocker.parent().unwrap()).unwrap();
            fs::write(&unlocker, b"mfg").unwrap();
            fs::create_dir(&xess).unwrap();
            for name in PAIR {
                fs::write(xess.join(name), format!("new {name}")).unwrap();
            }
            Self { temp, unlocker, xess }
        }

        fn pair(&self) -> PathBuf {
            self.unlocker.with_file_name("RTXMFG-XeSS")
        }

        fn json(&self) -> PathBuf {
            self.temp.path().join("MFG-Unlocker").join("RTXMFG-Universal.json")
        }

        fn settle(&self, on: bool, times: Option<u32>) -> bool {
            settle(&[self.temp.path().to_owned()], &self.unlocker, on.then_some(self.xess.as_path()), times)
        }
    }

    #[test]
    fn switched_off_nothing_is_touched() {
        let place = Place::new();
        let before = files(place.temp.path());
        assert!(!place.settle(false, Some(2)));
        assert_eq!(files(place.temp.path()), before);
        assert!(!place.pair().exists() && !place.json().parent().unwrap().exists());

        // A player who set XeMFG up without the launcher keeps every bit of it.
        fs::create_dir_all(place.json().parent().unwrap()).unwrap();
        fs::write(place.json(), "{\"multiplier\":3, \"xemfgStandalone\":1,\n \"xemfgFrames\":5}").unwrap();
        fs::create_dir(place.pair()).unwrap();
        for name in PAIR {
            fs::write(place.pair().join(name), "their own").unwrap();
        }
        let before = files(place.temp.path());
        assert!(!place.settle(false, None));
        assert_eq!(files(place.temp.path()), before);
        // Nor does the option change it, on and off again.
        assert!(place.settle(true, Some(2)));
        assert!(!place.settle(false, None));
        assert_eq!(files(place.temp.path()), before);
    }

    #[test]
    fn switched_on_the_unlocker_finds_both_and_off_again_neither() {
        let place = Place::new();
        assert!(place.settle(true, Some(4)));
        for name in PAIR {
            assert_eq!(fs::read_to_string(place.pair().join(name)).unwrap(), format!("new {name}"));
        }
        let map = parsed(&fs::read_to_string(place.json()).unwrap()).unwrap();
        // The number it reads, not `true`, and the `multiplier` without which it reads nothing.
        assert_eq!(map["xemfgStandalone"], 1);
        assert_eq!((&map["multiplier"], &map["followGame"], &map["xemfgFrames"]), (&2.into(), &true.into(), &4.into()));
        let after = files(place.temp.path());
        assert!(place.settle(true, Some(2)));
        assert_eq!(files(place.temp.path()), after, "a second start has nothing to do");

        assert!(!place.settle(false, None));
        assert!(!place.pair().exists());
        assert!(!is_on(&fs::read_to_string(place.json()).unwrap()));
        assert_eq!(fs::read_dir(place.json().parent().unwrap()).unwrap().count(), 1, "no mark is left");
    }

    #[test]
    fn an_older_copy_is_renewed_and_half_a_pair_made_whole() {
        let place = Place::new();
        copy_pair(&place.unlocker, &place.xess).unwrap();
        fs::write(place.xess.join(PAIR[0]), "newer").unwrap();
        copy_pair(&place.unlocker, &place.xess).unwrap();
        assert_eq!(fs::read_to_string(place.pair().join(PAIR[0])).unwrap(), "newer");
        fs::remove_file(place.pair().join(PAIR[1])).unwrap();
        copy_pair(&place.unlocker, &place.xess).unwrap();
        assert!(whole(&place.pair()));

        let place = Place::new();
        fs::create_dir(place.pair()).unwrap();
        fs::write(place.pair().join(PAIR[1]), "alone").unwrap();
        copy_pair(&place.unlocker, &place.xess).unwrap();
        assert!(PAIR.iter().all(|name| same(&place.pair().join(name), &place.xess.join(name))));
    }

    #[test]
    fn a_players_own_pair_will_do_without_the_xess_runtime() {
        let place = Place::new();
        let xess = || [place.temp.path().join("none"), place.xess.clone()];
        assert_eq!(source(&place.unlocker, xess()), Some(place.xess.clone()));
        fs::remove_file(place.xess.join(PAIR[0])).unwrap();
        assert_eq!(source(&place.unlocker, xess()), None);
        fs::create_dir(place.pair()).unwrap();
        for name in PAIR {
            fs::write(place.pair().join(name), "their own").unwrap();
        }
        let found = source(&place.unlocker, xess());
        assert_eq!(found, Some(place.pair()));
        assert!(settle(&[place.temp.path().to_owned()], &place.unlocker, found.as_deref(), None));
        assert_eq!(fs::read_to_string(place.pair().join(PAIR[0])).unwrap(), "their own");
    }

    #[test]
    fn without_intels_files_it_stays_off_and_leaves_nothing() {
        let place = Place::new();
        fs::remove_file(place.xess.join(PAIR[1])).unwrap();
        let before = files(place.temp.path());
        assert!(!place.settle(true, None));
        assert_eq!(files(place.temp.path()), before);
    }

    #[test]
    fn the_players_other_settings_stay_to_the_letter() {
        let text = "{ \"followGame\": false,\r\n  \"mode\":\"dynamic\", \"multiplier\":4 ,\"dlss5Strength\":0.350, \"xemfgStandalone\" : 0,\r\n \"xemfgFrames\":1, \"later\":\"x\"}\r\n";
        assert_eq!(switched_on(text, Some(3)).unwrap(), text.replace("\" : 0", "\" : 1"));
        assert_eq!(with(&switched_on(text, None).unwrap(), SWITCH, 0).unwrap(), text);
        // One who wrote `true` has a file the unlocker does not read: it gets the number.
        assert!(switched_on(r#"{"multiplier":2,"xemfgStandalone":true}"#, None).unwrap().ends_with(r#""xemfgStandalone":1}"#));
        // As has one with a line from its guide and no `multiplier`.
        let map = parsed(&switched_on(r#"{"xemfgStreamline": 2}"#, None).unwrap()).unwrap();
        assert_eq!((&map["xemfgStreamline"], &map["multiplier"], &map["xemfgStandalone"]), (&2.into(), &2.into(), &1.into()));
        assert_eq!(map["followGame"], true, "or DLSS would stay at 2x once XeMFG is off again");
        for broken in ["", "[]", "{\"multiplier\":2", "\u{feff}{}"] {
            assert!(switched_on(broken, None).is_err(), "{broken:?}");
        }
    }

    #[test]
    fn settings_that_cannot_be_changed_stay_and_the_start_goes_on_without() {
        let place = Place::new();
        fs::create_dir_all(place.json().parent().unwrap()).unwrap();
        let long = format!("{{\"multiplier\":2,\"x\":\"{}\"}}", "y".repeat(CONTROL_MOST - 30));
        for text in ["not json", &long] {
            fs::write(place.json(), text).unwrap();
            assert!(!place.settle(true, None));
            assert_eq!(fs::read_to_string(place.json()).unwrap(), text);
            assert!(!place.pair().exists());
        }
    }

    #[test]
    fn the_settings_are_those_the_unlocker_will_read() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let own = dir.join("MFG-Unlocker").join("RTXMFG-Universal.json");
        assert_eq!(control(dir, None), own);
        assert_eq!(control(dir, Some("".into())), own);
        assert_eq!(control(dir, Some("other.json".into())), dir.join("other.json"));
        // An older version's are moved over its own at the next start.
        fs::write(dir.join("RTXMFG-Universal.json"), "{}").unwrap();
        assert_eq!(control(dir, None), dir.join("RTXMFG-Universal.json"));
    }

    #[test]
    fn an_rtx_3060_with_the_unlocker_starts_3x_and_4x_without_flip_metering() {
        for (choice, off) in [("off", false), ("2x", false), ("3x", true), ("4x", true)] {
            let place = Place::new();
            let times = multiplier(&values(&[("frame_generation", choice)]));
            assert!(!place.settle(false, times));
            let ini = fs::read_to_string(place.temp.path().join(UI)).unwrap_or_default();
            assert_eq!(ini.contains("[Compatibility]\r\n; TEQUILA") && ini.contains(METERING_OFF), off, "{choice}: {ini}");
        }
        // Where 1.8 keeps its settings; back at 2x they are the player's again.
        let place = Place::new();
        let own = place.temp.path().join(FOLDER).join(UI);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        let before = "[Compatibility]\r\nGpuNameOverride=1\r\n[Overlay]\r\nFirstLaunchMenuShown=1\r\n";
        fs::write(&own, before).unwrap();
        place.settle(false, Some(3));
        let three = fs::read_to_string(&own).unwrap();
        assert!(three.starts_with(&format!("[Compatibility]\r\n{METERING_MARK}\r\n{METERING_OFF}\r\nGpuNameOverride=1")), "{three}");
        place.settle(false, Some(4));
        assert_eq!(fs::read_to_string(&own).unwrap(), three, "a second start has nothing to do");
        assert!(!place.temp.path().join(UI).exists());
        place.settle(false, Some(2));
        assert_eq!(fs::read_to_string(&own).unwrap(), before);
    }

    #[test]
    fn xemfg_takes_back_what_was_set_for_dlss() {
        let place = Place::new();
        let own = place.temp.path().join(FOLDER).join(UI);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        let before = "[Compatibility]\r\nGpuNameOverride=1\r\n";
        fs::write(&own, before).unwrap();
        assert!(!place.settle(false, Some(4)));
        assert!(fs::read_to_string(&own).unwrap().contains(METERING_MARK));
        assert!(place.settle(true, Some(4)));
        assert_eq!(fs::read_to_string(&own).unwrap(), before);
        // Back with DLSS it is set again, and the player's own value stays with XeMFG as well.
        assert!(!place.settle(false, Some(4)));
        assert!(fs::read_to_string(&own).unwrap().contains(METERING_OFF));
        let theirs = "[Compatibility]\r\nRtx30FlipMetering=0\r\n";
        fs::write(&own, theirs).unwrap();
        assert!(place.settle(true, Some(4)));
        assert_eq!(fs::read_to_string(&own).unwrap(), theirs);
    }

    #[test]
    fn two_times_left_in_the_unlockers_menu_do_not_hold_3x_and_4x() {
        // As the unlocker writes them.
        let of = |follow: bool, mode: &str, times: u32| {
            format!(r#"{{"followGame":{follow},"mode":"{mode}","multiplier":{times},"dynamicTargetFrameRate":120,"dlssgPreset":0,"version":13}}"#)
        };
        for (fixed, asked) in [(2, Some(3)), (2, Some(4)), (3, Some(4)), (3, Some(3)), (2, Some(2)), (2, None)] {
            assert_eq!(following(&of(false, "fixed", fixed), asked).unwrap(), Some(of(true, "follow", fixed)), "{fixed} {asked:?}");
        }
        // More than the game asks for, a frame rate to reach, and what follows already are left alone.
        for (text, asked) in [
            (of(false, "fixed", 6), Some(4)),
            (of(false, "fixed", 3), Some(2)),
            (of(false, "fixed", 4), None),
            (of(false, "dynamic", 2), Some(4)),
            (of(true, "follow", 2), Some(4)),
            (r#"{"followGame":false,"mode":"fixed"}"#.to_owned(), Some(4)),
        ] {
            assert_eq!(following(&text, asked).unwrap(), None, "{text} {asked:?}");
        }
        assert!(following("not json", Some(3)).is_err());

        let place = Place::new();
        place.settle(false, Some(3));
        assert!(!place.json().exists(), "nothing is made where there is nothing");
        fs::create_dir_all(place.json().parent().unwrap()).unwrap();
        fs::write(place.json(), of(false, "fixed", 2)).unwrap();
        assert!(!place.settle(false, Some(3)));
        assert_eq!(fs::read_to_string(place.json()).unwrap(), of(true, "follow", 2));
        // With XeMFG the count is not DLSS's.
        fs::write(place.json(), of(false, "fixed", 2)).unwrap();
        assert!(place.settle(true, Some(3)));
        assert_eq!(parsed(&fs::read_to_string(place.json()).unwrap()).unwrap()["mode"], "fixed");
    }

    #[test]
    fn a_metering_that_is_off_already_stays_as_it_is() {
        for own in ["[Compatibility]\r\nRtx30FlipMetering=0\r\n", "[compatibility]\nrtx30flipmetering = OFF\n", "[Compatibility]\nRtx30FlipMetering=False"] {
            assert_eq!((metering(own, true), metering(own, false)), (None, None), "{own}");
        }
        assert_eq!(metering("[Compatibility]\r\nRtx30FlipMetering=1\r\n", false), None, "at 2x a player's own stays");
        assert!(needs_distinct(Some(3), None) && needs_distinct(Some(4), Some("1")));
        assert!(!needs_distinct(Some(3), Some(" 0 ")) && !needs_distinct(Some(2), None) && !needs_distinct(None, None));
    }

    #[test]
    fn a_metering_that_is_on_gives_way_to_3x_and_comes_back_with_2x() {
        // What the unlocker takes for "on": a guide's line, and any value it does not know.
        for line in ["Rtx30FlipMetering=1", "rtx30flipmetering = true", "Rtx30FlipMetering=0 ; for 3x", "Rtx30FlipMetering="] {
            let before = format!("[Overlay]\r\nFirstLaunchMenuShown=1\r\n[Compatibility]\r\nGpuNameOverride=1\r\n{line}\r\n[SceneFeed]\r\nEnabled=0\r\n");
            let three = metering(&before, true).expect(line);
            let ours = format!("{METERING_MARK}\r\n{METERING_WAS}{line}\r\n{METERING_OFF}");
            assert_eq!(three, before.replace(line, &ours));
            assert_eq!(metering(&three, true), None, "a second start has nothing to do");
            assert_eq!(metering(&three, false).unwrap(), before);
        }
        // Changed by the player below our mark: 2x leaves it, and 3x needs it off once more.
        let changed = format!("[Compatibility]\r\n{METERING_MARK}\r\nRtx30FlipMetering=1\r\n");
        assert_eq!(metering(&changed, false).unwrap(), "[Compatibility]\r\nRtx30FlipMetering=1\r\n");
        let three = metering(&changed, true).unwrap();
        assert_eq!(three.matches(METERING_MARK).count(), 1);
        assert_eq!(metering(&three, false).unwrap(), "[Compatibility]\r\nRtx30FlipMetering=1\r\n");
    }

    #[test]
    fn only_what_windows_reads_of_the_metering_counts() {
        // A second section of the name, or the key in another one, is read by nobody.
        for text in ["[Compatibility]\r\n[Overlay]\r\n[Compatibility]\r\nRtx30FlipMetering=0\r\n", "[Overlay]\r\nRtx30FlipMetering=0\r\n", "Rtx30FlipMetering=0\r\n"] {
            let three = metering(text, true).expect(text);
            let lines: Vec<_> = three.lines().collect();
            assert!(metering_line(&lines).1.is_some_and(|(_, value)| is_off(value)), "{three}");
        }
        // Of two lines the first counts.
        let three = metering("[Compatibility]\nRtx30FlipMetering=1\nRtx30FlipMetering=0\n", true).unwrap();
        assert!(three.starts_with(&format!("[Compatibility]\r\n{METERING_MARK}\r\n{METERING_WAS}Rtx30FlipMetering=1\r\n{METERING_OFF}\r\n")), "{three}");
    }

    #[test]
    fn a_file_beside_the_program_does_not_bring_the_metering_back() {
        let place = Place::new();
        let (own, beside) = (place.temp.path().join(FOLDER).join(UI), place.temp.path().join(UI));
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        let (folders, guides) = ("[Overlay]\r\nFirstLaunchMenuShown=1\r\n", "[Compatibility]\r\nRtx30FlipMetering=1\r\n");
        fs::write(&own, folders).unwrap();
        fs::write(&beside, guides).unwrap();
        place.settle(false, Some(3));
        for path in [&own, &beside] {
            let text = fs::read_to_string(path).unwrap();
            assert!(metering_line(&text.lines().collect::<Vec<_>>()).1.is_some_and(|(_, value)| is_off(value)), "{text}");
        }
        place.settle(false, Some(2));
        assert_eq!(fs::read_to_string(&beside).unwrap(), guides);
        assert!(!fs::read_to_string(&own).unwrap().contains(METERING_KEY));
    }

    #[test]
    fn it_is_for_those_who_switched_it_on_and_have_no_other_generator() {
        let mut launch = LaunchOptions::default();
        let dlss = values(&[("frame_generation", "3x"), ("frame_generator", "dlss")]);
        assert!(!wanted(&launch, &dlss), "off by default");
        launch.xemfg_standalone = true;
        assert!(wanted(&launch, &dlss) && wanted(&launch, &Values::new()));
        for other in ["fsr", "xess", "anr"] {
            assert!(!wanted(&launch, &values(&[("frame_generation", "2x"), ("frame_generator", other)])));
            assert!(wanted(&launch, &values(&[("frame_generation", "off"), ("frame_generator", other)])));
        }
        launch.dlss_int8 = "m-int8".into();
        assert!(!wanted(&launch, &dlss));
        launch.dlss_int8 = "off".into();
        launch.use_mfg_unlocker = false;
        assert!(!wanted(&launch, &dlss));
        launch.use_mfg_unlocker = true;
        launch.optiscaler_xefg = true;
        assert!(!wanted(&launch, &dlss), "OptiScaler XeFG suppresses MFG Unlocker XeMFG");
        launch.optiscaler_xefg = false;
        assert_eq!((multiplier(&dlss), multiplier(&Values::new())), (Some(3), None));
        assert_eq!(multiplier(&values(&[("frame_generation", "off")])), None);
        // Case-insensitive and trimmed values from settings.ini.
        launch.use_mfg_unlocker = true;
        assert!(!wanted(&launch, &values(&[("frame_generation", " 2X "), ("frame_generator", " FSR ")])));
        assert!(!wanted(&launch, &values(&[("frame_generation", "3X"), ("frame_generator", "XeSS")])));
        assert!(wanted(&launch, &values(&[("frame_generation", " OFF "), ("frame_generator", "FSR")])));
        assert_eq!(multiplier(&values(&[("frame_generation", " 4X ")])), Some(4));
    }

    #[test]
    fn cleanup_and_missing_multiplier_are_handled_safely() {
        let place = Place::new();
        // A manual file with `xemfgStandalone: 1` but no `multiplier` is ignored by MFG-Unlocker: fill defaults.
        fs::create_dir_all(place.json().parent().unwrap()).unwrap();
        fs::write(place.json(), r#"{"xemfgStandalone":1}"#).unwrap();
        assert!(place.settle(true, Some(3)));
        let map = parsed(&fs::read_to_string(place.json()).unwrap()).unwrap();
        assert_eq!((&map["xemfgStandalone"], &map["multiplier"], &map["xemfgFrames"]), (&1.into(), &2.into(), &3.into()));
        assert!(place.pair().join(PAIR_MARK).is_file());
        // `cleanup` takes back marked XeMFG files without creating RTX40MFG-UI.ini.
        cleanup(&[place.temp.path().to_owned()], Some(&place.unlocker));
        assert!(!place.pair().exists());
        assert!(!is_on(&fs::read_to_string(place.json()).unwrap()));
        assert!(!place.json().with_file_name(CONTROL_MARK).exists());
        assert!(!place.temp.path().join(UI).exists());
        // Without a mark, `cleanup` leaves nothing changed.
        let before = files(place.temp.path());
        cleanup(&[place.temp.path().to_owned()], Some(&place.unlocker));
        assert_eq!(files(place.temp.path()), before);
    }
}
