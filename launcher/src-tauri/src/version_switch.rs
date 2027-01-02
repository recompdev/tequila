//! Going from one release to another, up or down, without losing the player's way back.
//!
//! `updater.rs` writes the files and has the journal that undoes a switch which was cut short. This is what lies
//! around that: which releases can be switched to, the settings that an older launcher would drop or not read, and
//! the watch over the first seconds of the other launcher. That watch is a copy of the launcher that was replaced: if
//! the other one breaks off, it puts itself and its files back.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};

use crate::{
    bindings,
    config::{Config, FRAME_CAPS},
    hardware, native,
    optiscaler_xefg::{self, Route},
    process, settings,
    updater::{self, CURRENT_VERSION, JOURNAL, SemVer, parse_semver, sha_hex, write_atomic_file},
};

/// The first release whose own updater knows every file of today's: from an older one, the way back up would leave
/// the native version's files out. (Before 0.3.0 there is no recovery either, and its journal would stay behind.)
pub const OLDEST: &str = "0.7.0";

pub fn too_old(version: &SemVer) -> bool {
    parse_semver(OLDEST).is_some_and(|oldest| *version < oldest)
}

/// In the launcher's own folder: `<version>/` holds the settings as that version left them.
const FOLDER: &str = "version-switch";
const CONFIG: &str = "launcher-config.json";
/// There too: the `bindings.ini` that 0.7.0 and 0.7.1 would have refused, and its place.
const BINDINGS: &str = "bindings.json";
/// The version the player went back to, for which newer ones are not announced at each start.
const CHOSEN: &str = "chosen.txt";
/// The program of the watch. It stays there until this version is back: it cannot delete itself.
const WATCHER: &str = "tequila-launcher-watch.exe";

fn read_json(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_str(std::str::from_utf8(&bytes).ok()?.trim_start_matches('\u{feff}')).ok()
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    settings::atomic_write(path, format!("{value:#}\n").as_bytes())
}

/// Asked only when it matters: the maker of the graphics card.
type Vendor = fn() -> Option<u32>;

fn vendor() -> Option<u32> {
    hardware::detect().vendor_id
}

fn before_1_1_0(version: &SemVer) -> bool {
    parse_semver("1.1.0-0").is_some_and(|there| *version < there)
}

/// The settings in the words of `version`. Up to 0.7.2 the DualSense speaker was a switch, with the police radio as
/// another; a text there made those launchers refuse the whole file and start without the player's folders. Before
/// 1.1.0 the frame cap was one of a list, and another number meant none: there it is the next lower one. And 1.0.0 had
/// OptiScaler for NVIDIA alone: on another graphics card (`vendor`) it is off, as its page does not let it be changed.
fn in_words_of(version: &SemVer, config: &Value, vendor: Vendor) -> Value {
    let mut config = config.clone();
    let switches = parse_semver("0.8.0-0").is_some_and(|texts| *version < texts);
    if switches
        && let Some(launch) = config.get_mut("launch").and_then(Value::as_object_mut)
        && let Some(on) = launch.get("dsSpeaker").and_then(Value::as_str).map(|speaker| speaker != "off")
    {
        launch.insert("dsSpeaker".into(), json!(on));
        launch.insert("dsPoliceRadio".into(), json!(true));
    }
    if before_1_1_0(version)
        && let Some(cap) = config.pointer_mut("/launch/frameCap")
        && let Some(own) = cap.as_str().filter(|own| !FRAME_CAPS.contains(own)).and_then(|own| own.parse::<u32>().ok())
    {
        let listed = || FRAME_CAPS.iter().filter_map(|text| text.parse::<u32>().ok());
        let lower = listed().filter(|listed| *listed <= own).max().or_else(|| listed().min());
        *cap = json!(lower.map(|cap| cap.to_string()));
    }
    if before_1_1_0(version)
        && let Some(on) = config.pointer_mut("/launch/optiscalerXefg").filter(|on| **on == json!(true))
        && optiscaler_xefg::route_for_vendor(vendor()) != Some(Route::NvidiaNative)
    {
        *on = json!(false);
    }
    config
}

/// Keeps the settings of this version, and leaves them in a form that `version` reads. Nothing is kept on the way up:
/// a newer launcher reads what an older one saved.
pub fn leave(base: &Path, version: &str) -> Result<()> {
    leave_on(base, version, vendor)
}

fn leave_on(base: &Path, version: &str, vendor: Vendor) -> Result<()> {
    let folder = base.join(FOLDER);
    let (Some(to), Some(own)) = (parse_semver(version), parse_semver(CURRENT_VERSION)) else { return Ok(()) };
    if to >= own {
        return forget_choice(base);
    }
    let kept = folder.join(CURRENT_VERSION);
    let saved = base.join(CONFIG);
    if let Ok(config) = Config::load(base) {
        if !config.paths.data_dir.as_os_str().is_empty()
            && let Ok(bytes) = fs::read(settings::path(&config.paths.data_dir))
        {
            settings::atomic_write(&kept.join("settings.ini"), &bytes)?;
        }
        if before_1_1_0(&to) {
            clear_optiscaler(&config.paths.larp_exe)?;
        }
        if parse_semver("0.7.2").is_some_and(|reads_all| to < reads_all)
            && let Err(error) = shorten_bindings(&config, base, &kept.join(BINDINGS))
        {
            // (Only their page for the controls needs it.)
            eprintln!("launcher: the controls could not be put in the words of the other version: {error:#}");
        }
    }
    // (One that does not read is left alone: each launcher keeps such a file before it saves another.)
    if let Some(config) = read_json(&saved) {
        write_json(&kept.join(CONFIG), &config).context("Keeping the launcher's settings")?;
        put_in_words_of(&to, &saved, vendor)?;
    }
    settings::atomic_write(&folder.join(CHOSEN), version.as_bytes())
}

/// Takes OptiScaler's files away from the game. Before 1.0.0 nothing would, and it would load them; and 1.0.0 knows a
/// part of them only, so that this version took the rest for the player's own when it was back. With the setting on,
/// the next start of the game brings them again.
fn clear_optiscaler(larp_exe: &Path) -> Result<()> {
    let Ok(root) = process::runtime_dir(larp_exe) else { return Ok(()) };
    for dir in [Some(root), native::folder(larp_exe)].into_iter().flatten() {
        optiscaler_xefg::cleanup(&dir)?;
    }
    Ok(())
}

fn shorten_bindings(config: &Config, base: &Path, kept: &Path) -> Result<()> {
    let path = bindings::resolve_path(&config.paths.bindings, &config.paths.game_dir, base);
    let Ok(own) = fs::read_to_string(&path) else { return Ok(()) };
    let theirs = bindings::for_0_7_1(&own);
    if theirs != own {
        write_json(kept, &json!({"path": path, "text": own}))?;
        settings::atomic_write(&path, theirs.as_bytes())?;
    }
    Ok(())
}

fn bring_bindings_back(kept: &Path) -> Result<()> {
    let Some(was) = read_json(kept) else { return Ok(()) };
    if let (Some(path), Some(own)) = (was["path"].as_str().map(Path::new), was["text"].as_str())
        && let Ok(now) = fs::read_to_string(path)
    {
        let back = bindings::back_from_0_7_1(&now, own);
        if back != now {
            settings::atomic_write(path, back.as_bytes())?;
        }
    }
    Ok(fs::remove_file(kept)?)
}

fn put_in_words_of(version: &SemVer, saved: &Path, vendor: Vendor) -> Result<()> {
    let Some(config) = read_json(saved) else { return Ok(()) };
    let theirs = in_words_of(version, &config, vendor);
    if theirs != config {
        write_json(saved, &theirs).context("Saving the settings for the other version")?;
    }
    Ok(())
}

/// The switch did not happen: the settings are again as they were.
fn put_back(base: &Path) -> Result<()> {
    let kept = base.join(FOLDER).join(CURRENT_VERSION);
    let controls = bring_bindings_back(&kept.join(BINDINGS));
    let kept = kept.join(CONFIG);
    if kept.is_file() {
        settings::atomic_write(&base.join(CONFIG), &fs::read(&kept)?)?;
        fs::remove_file(kept)?;
    }
    forget_choice(base)?;
    controls
}

pub fn undo_leave(base: &Path) {
    if let Err(error) = put_back(base) {
        eprintln!("launcher: the settings from before the switch could not be put back: {error:#}");
    }
}

fn forget_choice(base: &Path) -> Result<()> {
    match fs::remove_file(base.join(FOLDER).join(CHOSEN)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Whether the player went back to this version on purpose.
pub fn is_chosen(base: &Path) -> bool {
    fs::read_to_string(base.join(FOLDER).join(CHOSEN)).is_ok_and(|version| version.trim() == CURRENT_VERSION)
}

/// Puts into `now` what is only in `kept`. What is in both stays, as the older launcher may have changed it.
fn fill(now: &mut Map<String, Value>, kept: &Map<String, Value>) -> bool {
    let mut filled = false;
    for (key, old) in kept {
        match (now.get_mut(key), old) {
            (None, _) => {
                now.insert(key.clone(), old.clone());
                filled = true;
            }
            (Some(Value::Object(now)), Value::Object(old)) => filled |= fill(now, old),
            _ => {}
        }
    }
    filled
}

/// Settings that a launcher switches off once, and the mark that it has. A version in between that did not know the
/// mark may have turned them on by itself: then the mark is not put back, so that this launcher looks at them again.
const REVIEWED: [(&str, &str); 2] = [("allowDevUpdates", "devUpdatesReviewed"), ("steadyLight", "steadyLightReviewed")];

fn forget_reviews(now: &Value, kept: &mut Value) {
    let now = now.get("launch").and_then(Value::as_object);
    let (Some(now), Some(kept)) = (now, kept.get_mut("launch").and_then(Value::as_object_mut)) else { return };
    for (setting, mark) in REVIEWED {
        if !now.contains_key(mark) && now.get(setting).is_some_and(|value| kept.get(setting) != Some(value)) {
            kept.remove(mark);
        }
    }
}

/// At the start: the choices an older launcher dropped, because it did not know them, are back.
pub fn arrive(base: &Path) -> Result<()> {
    arrive_on(base, vendor)
}

fn arrive_on(base: &Path, vendor: Vendor) -> Result<()> {
    let _ = fs::remove_file(base.join(FOLDER).join(WATCHER));
    let (Ok(entries), Some(own)) = (fs::read_dir(base.join(FOLDER)), parse_semver(CURRENT_VERSION)) else {
        return Ok(());
    };
    let mut kept: Vec<(SemVer, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((parse_semver(entry.file_name().to_str()?)?, entry.path())))
        .filter(|(version, _)| *version <= own)
        .collect();
    kept.sort_by(|(a, _), (b, _)| b.cmp(a));
    for (_, folder) in &kept {
        if let Err(error) = bring_bindings_back(&folder.join(BINDINGS)) {
            eprintln!("launcher: the controls from before the switch could not be put back: {error:#}");
        }
    }
    kept.iter_mut().for_each(|(_, path)| path.push(CONFIG));
    kept.retain(|(_, file)| file.is_file());
    if kept.is_empty() {
        return Ok(());
    }
    let saved = base.join(CONFIG);
    if let Some(mut now) = read_json(&saved) {
        let mut changed = false;
        for (_, file) in &kept {
            let Some(mut old) = read_json(file) else { continue };
            forget_reviews(&now, &mut old);
            // As this program wrote them for the older version, and nobody changed them since.
            let theirs = parse_semver(OLDEST).map(|version| in_words_of(&version, &old, vendor));
            for setting in ["/launch/dsSpeaker", "/launch/frameCap", "/launch/optiscalerXefg"] {
                if let (Some(own), Some(theirs), Some(value)) =
                    (old.pointer(setting), theirs.as_ref().and_then(|t| t.pointer(setting)), now.pointer_mut(setting))
                    && value == theirs
                    && value != own
                {
                    *value = own.clone();
                    changed = true;
                }
            }
            // ([`in_words_of`] adds it for 0.7.x. Nothing reads it here.)
            if old.pointer("/launch/dsPoliceRadio").is_none()
                && let Some(launch) = now.get_mut("launch").and_then(Value::as_object_mut)
            {
                changed |= launch.remove("dsPoliceRadio").is_some();
            }
            if let (Some(now), Some(old)) = (now.as_object_mut(), old.as_object()) {
                changed |= fill(now, old);
            }
        }
        if changed {
            write_json(&saved, &now)?;
        }
    }
    for (_, file) in kept {
        fs::remove_file(file)?;
    }
    Ok(())
}

/// The files of the release before this one while the other launcher starts: a copy of the journal, which that one
/// clears away first of all.
const PREVIOUS: &str = ".tequila-previous";
/// In it: the SHA-256 of the launcher they belong to,
const OWNER: &str = "launcher";
/// and a file the watch holds open.
const WATCH: &str = "watch";

/// Keeps what the journal has once more, without a second copy on the disk where it can link files.
pub fn keep_previous(root: &Path, launcher: &Path) -> Result<()> {
    drop_previous(root)?;
    let temp = tempfile::Builder::new().prefix(".tequila-backup-").tempdir_in(root)?;
    for entry in fs::read_dir(root.join(JOURNAL))? {
        let entry = entry?;
        let to = temp.path().join(entry.file_name());
        if entry.file_name() != "complete" && fs::hard_link(entry.path(), &to).is_err() {
            fs::copy(entry.path(), &to)?;
        }
    }
    fs::write(temp.path().join(OWNER), sha_hex(&fs::read(launcher)?))?;
    fs::rename(temp.path(), root.join(PREVIOUS)).context("Keeping the files of this version")
}

/// Held as long as a watch goes on. None: another process has it.
fn hold_watch(root: &Path) -> Option<File> {
    let file = File::options().write(true).create(true).truncate(false).open(root.join(PREVIOUS).join(WATCH)).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Whether the launcher that was replaced still looks after this one's start.
pub fn is_watched(root: &Path) -> bool {
    root.join(PREVIOUS).is_dir() && hold_watch(root).is_none()
}

/// Another installation waits for the watch to end, so that they do not get in each other's way.
pub fn wait_for_watch(root: &Path, longest: Duration) -> Result<()> {
    let since = Instant::now();
    while is_watched(root) {
        ensure!(since.elapsed() < longest, "TEQUILA has just changed its version. Try again in half a minute");
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The other version has started: the watch is over, and its files are not needed.
fn end_watch(root: &Path, held: Option<File>) -> Result<()> {
    // Nobody's from now on: a launcher that starts at this moment (the same version, back already) leaves them alone.
    let _ = fs::remove_file(root.join(PREVIOUS).join(OWNER));
    drop(held);
    drop_previous(root)
}

fn drop_previous(root: &Path) -> Result<()> {
    match fs::remove_dir_all(root.join(PREVIOUS)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("Removing {}", root.join(PREVIOUS).display()))
        }
        _ => Ok(()),
    }
}

/// The files of the release before are back. The launcher has to be that release's already: cut short from here on,
/// its next start finishes this.
fn restore_files(root: &Path) -> Result<()> {
    let (journal, previous) = (root.join(JOURNAL), root.join(PREVIOUS));
    if !journal.try_exists()? {
        fs::rename(&previous, &journal).context("Finding the files of the version before")?;
    }
    updater::recover(root, None)?;
    drop_previous(root)
}

/// At the start, after the journal: a watch that was cut short (the PC went off) has left its files. With the launcher
/// they belong to back in its place they go back as well; else the switch had worked.
pub fn settle(root: &Path, launcher: &Path) -> Result<()> {
    let previous = root.join(PREVIOUS);
    if !previous.is_dir() || is_watched(root) {
        return Ok(());
    }
    let owner = fs::read_to_string(previous.join(OWNER)).unwrap_or_default();
    if owner == sha_hex(&fs::read(launcher)?) {
        return restore_files(root).context("Putting the files of this version back");
    }
    drop_previous(root)
}

const WATCH_ARG: &str = "--watch-switch";
const FAILED_ARG: &str = "--switch-failed=";
/// Who breaks off later than this had started.
const STARTED: Duration = Duration::from_secs(20);
/// A slow disk may keep the other launcher at the journal for longer, up to this.
pub const LONGEST: Duration = Duration::from_secs(120);

/// The program for the watch: a copy of `replaced`. Released launchers move themselves to `tequila-launcher.exe.old`
/// when they update, which fails as long as a program runs under that name ("access denied").
fn copy_for_watch(replaced: &Path, base: &Path) -> Result<PathBuf> {
    let copy = base.join(FOLDER).join(WATCHER);
    fs::create_dir_all(base.join(FOLDER))?;
    // (The watch over the switch before may be ending just now.)
    for _ in 0..20 {
        if fs::copy(replaced, &copy).is_ok() {
            return Ok(copy);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    fs::copy(replaced, &copy).with_context(|| format!("Writing {}", copy.display()))?;
    Ok(copy)
}

/// Starts the watch, which starts the launcher at `launcher` when this process has ended (two of them cannot share
/// the folder of the web view). `replaced` is this launcher's program where it is now, and `home` where it was.
pub fn start_watched(
    replaced: &Path,
    home: &Path,
    root: &Path,
    launcher: &Path,
    base: &Path,
    version: &str,
) -> Result<()> {
    let start = |program: &Path| {
        process::command(program)
            .arg(WATCH_ARG)
            .args([root, launcher, base, home])
            .arg(version)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Starting the watch over the other version")
    };
    let mut watch = match copy_for_watch(replaced, base).and_then(|copy| start(&copy)) {
        Ok(watch) => watch,
        // Better that one than none: then an update within its time fails, and can be tried again.
        Err(error) => {
            eprintln!("launcher: {error:#}");
            start(replaced)?
        }
    };
    // The pipe closes when this process ends: that is what the watch waits for.
    std::mem::forget(watch.stdin.take());
    Ok(())
}

/// The version that did not start, if this launcher was put back for that.
pub fn failed_version(args: impl IntoIterator<Item = OsString>) -> Option<String> {
    let version = args.into_iter().skip(1).find_map(|arg| arg.to_str()?.strip_prefix(FAILED_ARG).map(str::to_owned))?;
    parse_semver(&version).map(|_| version)
}

/// Whether this process is the watch. Then it has done its work.
pub fn watch(args: impl IntoIterator<Item = OsString>) -> bool {
    let args: Vec<OsString> = args.into_iter().skip(1).collect();
    let [arg, root, launcher, base, home, version] = &args[..] else { return false };
    if arg != WATCH_ARG {
        return false;
    }
    if let Err(error) = look_after(Path::new(root), Path::new(launcher), Path::new(base), Path::new(home), version) {
        eprintln!("launcher: {error:#}");
    }
    true
}

fn look_after(root: &Path, launcher: &Path, base: &Path, home: &Path, version: &OsStr) -> Result<()> {
    let held = hold_watch(root);
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0]);
        let _ = done.send(());
    });
    let _ = ended.recv_timeout(Duration::from_secs(30));
    // (Its window may have saved once more on the way out.)
    if let Some(to) = version.to_str().and_then(parse_semver)
        && let Err(error) = put_in_words_of(&to, &base.join(CONFIG), vendor)
    {
        eprintln!("launcher: {error:#}");
    }

    if starts(root, launcher, STARTED, LONGEST) {
        return end_watch(root, held);
    }
    let own = std::env::current_exe()?;
    drop(held);
    go_back(root, launcher, base, home, &own)?;
    let mut failed = OsString::from(FAILED_ARG);
    failed.push(version);
    process::command(launcher).arg(failed).spawn().context("Starting the launcher again")?;
    Ok(())
}

/// Starts the other launcher, and whether it has started: it is still there after a while, ended in order, or is
/// already installing another version. What becomes of that is its own matter: undoing it would mix three versions.
fn starts(root: &Path, launcher: &Path, started: Duration, longest: Duration) -> bool {
    let mut other = match process::command(launcher).spawn() {
        Ok(other) => other,
        Err(error) => {
            eprintln!("launcher: {} did not start: {error}", launcher.display());
            return false;
        }
    };
    let since = Instant::now();
    let mut had_settled = false;
    loop {
        // (Looked at first: it may have ended since.)
        let settled = !root.join(JOURNAL).exists();
        if had_settled && !settled {
            return true;
        }
        had_settled |= settled;
        match other.try_wait() {
            Ok(Some(status)) => return status.success(),
            Err(_) => return true,
            Ok(None) => {}
        }
        if since.elapsed() >= longest || settled && since.elapsed() >= started {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Puts the replaced launcher back, of which `own` is a copy, and then its files and settings.
fn go_back(root: &Path, launcher: &Path, base: &Path, home: &Path, own: &Path) -> Result<()> {
    let _lock = updater::install_lock(root)?;
    ensure!(root.join(PREVIOUS).is_dir() || root.join(JOURNAL).is_dir(), "The files of the version before are gone");
    let bytes = fs::read(own)?;
    // (The launcher may have run from another folder than the one the release is in.)
    for place in [launcher, home] {
        if place == launcher || place.is_file() {
            write_atomic_file(place, &bytes)?;
        }
    }
    restore_files(root)?;
    undo_leave(base);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(version: &str) -> SemVer {
        parse_semver(version).unwrap()
    }

    #[test]
    fn versions_from_0_7_0_on_can_be_switched_to() {
        for (version, old) in [("0.1.0", true), ("0.6.0", true), ("0.7.0-rc1", true), ("0.7.0", false), ("0.7.2-marc", false), ("1.0.0", false)] {
            assert_eq!(too_old(&at(version)), old, "{version}");
        }
        assert!(!too_old(&at(CURRENT_VERSION)));
    }

    #[test]
    fn the_speaker_is_a_switch_up_to_0_7_2() {
        let config = |speaker: Value| json!({"paths": {"gameDir": "D:\\Game"}, "launch": {"dsSpeaker": speaker}});
        for (saved, on) in [("off", false), ("police", true), ("all", true)] {
            let theirs = in_words_of(&at("0.7.2"), &config(json!(saved)), || None);
            assert_eq!(theirs["launch"], json!({"dsSpeaker": on, "dsPoliceRadio": true}));
            assert_eq!(theirs["paths"]["gameDir"], "D:\\Game");
            for version in ["0.8.0", "0.8.0-rc1", "0.8.2"] {
                assert_eq!(in_words_of(&at(version), &config(json!(saved)), || None), config(json!(saved)));
            }
        }
        assert_eq!(in_words_of(&at("0.7.0"), &json!({}), || None), json!({}));
    }

    #[test]
    fn choices_an_older_launcher_dropped_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let (base, saved) = (dir.path(), dir.path().join(CONFIG));
        let mut config = Config::default();
        config.launch.ds_speaker = "police".into();
        config.launch.display = "2".into();
        config.launch.pad_menu = true;
        config.save(base).unwrap();
        leave(base, "0.7.2").unwrap();
        // This version reads what it wrote for the other one, too: a switch cut short does no harm.
        assert_eq!(Config::load(base).unwrap().launch.ds_speaker, "all");

        // 0.7.2 saves what it knows, with a change of the player's.
        let mut theirs = read_json(&saved).unwrap();
        assert_eq!(theirs["launch"]["dsSpeaker"], true);
        let launch = theirs["launch"].as_object_mut().unwrap();
        launch.remove("display");
        launch.remove("padMenu");
        launch.insert("resolution".into(), json!("2560x1440"));
        write_json(&saved, &theirs).unwrap();

        assert!(!is_chosen(base));
        arrive(base).unwrap();
        let back = Config::load(base).unwrap().launch;
        assert_eq!((back.ds_speaker.as_str(), back.display.as_str(), back.pad_menu), ("police", "2", true));
        assert_eq!(back.resolution, "2560x1440");
        // Once only: what is changed from now on stays.
        config.launch.display = Config::default().launch.display;
        config.save(base).unwrap();
        arrive(base).unwrap();
        assert_eq!(Config::load(base).unwrap().launch.display, config.launch.display);
    }

    #[test]
    fn a_frame_cap_of_ones_own_is_the_next_lower_one_before_1_1_0_and_comes_back() {
        for (own, theirs) in [("115", "90"), ("1000", "240"), ("10", "30"), ("off", "off"), ("auto", "auto"), ("144", "144")] {
            let config = json!({"launch": {"frameCap": own}});
            assert_eq!(in_words_of(&at("1.0.0"), &config, || None)["launch"]["frameCap"], theirs);
            assert_eq!(in_words_of(&at("1.1.0-rc1"), &config, || None), config);

            for (chosen, back) in [(theirs, own), ("60", "60")] {
                let dir = tempfile::tempdir().unwrap();
                let saved = dir.path().join(CONFIG);
                let mut config = Config::default();
                config.launch.frame_cap = own.into();
                config.save(dir.path()).unwrap();
                leave(dir.path(), "1.0.0").unwrap();
                let mut there = read_json(&saved).unwrap();
                assert_eq!(there["launch"]["frameCap"], theirs);
                there["launch"]["frameCap"] = json!(chosen);
                write_json(&saved, &there).unwrap();
                arrive(dir.path()).unwrap();
                assert_eq!(Config::load(dir.path()).unwrap().launch.frame_cap, back, "{own}");
            }
        }
    }

    #[test]
    fn dev_updates_that_an_older_version_turned_on_are_not_taken_for_a_choice() {
        // (before, as the older version saved it, now)
        for (own, there, now) in [(false, true, false), (true, true, true), (false, false, false), (true, false, false)] {
            let dir = tempfile::tempdir().unwrap();
            let saved = dir.path().join(CONFIG);
            let mut config = Config::default();
            config.launch.allow_dev_updates = own;
            config.save(dir.path()).unwrap();
            leave(dir.path(), "1.0.0").unwrap();
            let mut theirs = read_json(&saved).unwrap();
            let launch = theirs["launch"].as_object_mut().unwrap();
            launch.remove("devUpdatesReviewed");
            launch.insert("allowDevUpdates".into(), json!(there));
            write_json(&saved, &theirs).unwrap();
            arrive(dir.path()).unwrap();
            let back = Config::load(dir.path()).unwrap().launch;
            assert_eq!((back.allow_dev_updates, back.dev_updates_reviewed), (now, true), "{own} {there}");
        }
    }

    #[test]
    fn settings_without_launch_options_are_left_as_they_are() {
        for (now, kept) in [(json!({"launch": {}}), json!({})), (json!({}), json!({"launch": null})), (json!([]), json!([]))] {
            let mut after = kept.clone();
            forget_reviews(&now, &mut after);
            assert_eq!(after, kept);
        }
    }

    #[test]
    fn a_change_made_in_the_older_version_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.launch.ds_speaker = "police".into();
        config.save(dir.path()).unwrap();
        leave(dir.path(), "0.7.0").unwrap();
        let saved = dir.path().join(CONFIG);
        let mut theirs = read_json(&saved).unwrap();
        theirs["launch"]["dsSpeaker"] = json!(false);
        write_json(&saved, &theirs).unwrap();
        arrive(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap().launch.ds_speaker, "off");
    }

    #[test]
    fn what_was_added_for_the_older_version_goes_and_the_players_own_stays() {
        for own in [None, Some(false)] {
            let dir = tempfile::tempdir().unwrap();
            let saved = dir.path().join(CONFIG);
            Config::default().save(dir.path()).unwrap();
            let mut config = read_json(&saved).unwrap();
            if let Some(own) = own {
                config["launch"]["dsPoliceRadio"] = json!(own);
                write_json(&saved, &config).unwrap();
            }
            leave(dir.path(), "0.7.2").unwrap();
            assert_eq!(read_json(&saved).unwrap()["launch"]["dsPoliceRadio"], true);
            arrive(dir.path()).unwrap();
            let after = read_json(&saved).unwrap();
            assert_eq!(after["launch"].get("dsPoliceRadio").is_some(), own.is_some());
            assert_eq!(after["launch"]["dsSpeaker"], config["launch"]["dsSpeaker"]);
        }
    }

    #[test]
    fn the_settings_are_kept_on_the_way_down_only_and_put_back_if_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut config = Config::default();
        config.paths.data_dir = base.join("data");
        config.launch.ds_speaker = "police".into();
        config.save(base).unwrap();
        settings::atomic_write(&settings::path(&config.paths.data_dir), b"vsync = on\n").unwrap();
        let before = fs::read(base.join(CONFIG)).unwrap();

        leave(base, "999.0.0").unwrap();
        assert!(!base.join(FOLDER).join(CURRENT_VERSION).exists());

        leave(base, "0.7.1").unwrap();
        assert_ne!(fs::read(base.join(CONFIG)).unwrap(), before);
        let kept = base.join(FOLDER).join(CURRENT_VERSION);
        assert_eq!(fs::read(kept.join("settings.ini")).unwrap(), b"vsync = on\n");
        put_back(base).unwrap();
        assert_eq!(read_json(&base.join(CONFIG)), serde_json::from_slice(&before).unwrap());
        assert!(!base.join(FOLDER).join(CHOSEN).exists());

        // Without settings, or with ones that do not read, there is nothing to keep and the switch goes on.
        fs::write(base.join(CONFIG), b"{ damaged").unwrap();
        leave(base, "0.7.1").unwrap();
        assert_eq!(fs::read(base.join(CONFIG)).unwrap(), b"{ damaged");
        arrive(base).unwrap();
        fs::remove_file(base.join(CONFIG)).unwrap();
        leave(base, "0.7.1").unwrap();
        arrive(base).unwrap();
        assert!(!base.join(CONFIG).exists());
    }

    #[test]
    fn controls_an_older_page_refuses_are_taken_out_and_come_back() {
        let own = "MoveUp = W\nToggleOnFoot = F7\n[TrueKeys]\nEnabled = 1\n";
        let dir = tempfile::tempdir().unwrap();
        let (base, file) = (dir.path(), dir.path().join("bindings.ini"));
        Config::default().save(base).unwrap();
        let text = || fs::read_to_string(&file).unwrap();
        fs::write(&file, own).unwrap();
        for version in ["0.7.2", "0.8.2", "1.0.0", "999.0.0"] {
            leave_on(base, version, || None).unwrap();
            assert_eq!(text(), own, "{version}");
        }
        for version in ["0.7.0", "0.7.1"] {
            leave_on(base, version, || None).unwrap();
            assert_eq!(text(), "MoveUp = W\n");
            put_back(base).unwrap();
            assert_eq!(text(), own);
            leave_on(base, version, || None).unwrap();
            fs::write(&file, "MoveUp = Up\n").unwrap();
            arrive_on(base, || None).unwrap();
            assert_eq!(text(), "MoveUp = Up\nToggleOnFoot = F7\n[TrueKeys]\nEnabled = 1\n");
            // Once only.
            fs::write(&file, own).unwrap();
            fs::write(&file, "MoveUp = W\n").unwrap();
            arrive_on(base, || None).unwrap();
            assert_eq!(text(), "MoveUp = W\n");
            fs::write(&file, own).unwrap();
        }
        // Gone in the meantime: it is not made again.
        leave_on(base, "0.7.1", || None).unwrap();
        fs::remove_file(&file).unwrap();
        arrive_on(base, || None).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn optiscaler_is_not_left_to_versions_that_cannot_take_it_away() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let root = dir.path().join("game");
        let mut config = Config::default();
        config.paths.larp_exe = root.join("tequila.exe");
        config.save(&base).unwrap();
        for version in ["0.8.2", "1.0.0"] {
            for place in [root.clone(), root.join("native")] {
                fs::create_dir_all(place.join("OptiScaler/streamline")).unwrap();
                fs::write(root.join("tequila.exe"), b"exe").unwrap();
                let files = ["dxgi.dll", "OptiScaler/streamline/sl.common.dll"];
                for file in files {
                    fs::write(place.join(file), b"dll").unwrap();
                }
                fs::write(place.join("OptiScaler.ini"), b"[Menu]\r\nScale=2\r\n").unwrap();
                fs::write(place.join("OptiScaler/players.txt"), b"mine").unwrap();
                let marker = format!("{}\r\nOptiScaler.ini\r\n{}\r\n", optiscaler_xefg::MARKER_HEADER, files.join("\r\n"));
                fs::write(place.join("OptiScaler").join(optiscaler_xefg::MARKER_NAME), marker).unwrap();

                leave_on(&base, "1.1.0", || None).unwrap();
                leave_on(&base, "999.0.0", || None).unwrap();
                assert!(place.join("dxgi.dll").is_file());

                // (A folder in its place: a file that does not go. Then the switch does not happen.)
                fs::remove_file(place.join("dxgi.dll")).unwrap();
                fs::create_dir(place.join("dxgi.dll")).unwrap();
                assert!(leave_on(&base, version, || None).is_err());
                fs::remove_dir(place.join("dxgi.dll")).unwrap();

                leave_on(&base, version, || None).unwrap();
                assert!(!place.join("OptiScaler/streamline").exists() && !place.join("OptiScaler.ini").exists());
                assert_eq!(fs::read(place.join("OptiScaler.saved.ini")).unwrap(), b"[Menu]\r\nScale=2\r\n");
                assert_eq!(fs::read(place.join("OptiScaler/players.txt")).unwrap(), b"mine");
                // Without the marker the files are the player's.
                fs::write(place.join("dxgi.dll"), b"reshade").unwrap();
                leave_on(&base, version, || None).unwrap();
                assert_eq!(fs::read(place.join("dxgi.dll")).unwrap(), b"reshade");
                fs::remove_dir_all(&place).unwrap();
            }
        }
    }

    #[test]
    fn optiscaler_is_off_in_1_0_0_without_an_nvidia_card_and_on_again_after() {
        let cards: [(Vendor, bool); 4] = [(|| Some(0x10de), true), (|| Some(0x1002), false), (|| Some(0x8086), false), (|| None, false)];
        for (vendor, there) in cards {
            for own in [true, false] {
                let dir = tempfile::tempdir().unwrap();
                let mut config = Config::default();
                config.launch.optiscaler_xefg = own;
                config.save(dir.path()).unwrap();
                leave_on(dir.path(), "1.0.0", vendor).unwrap();
                assert_eq!(Config::load(dir.path()).unwrap().launch.optiscaler_xefg, own && there);
                arrive_on(dir.path(), vendor).unwrap();
                assert_eq!(Config::load(dir.path()).unwrap().launch.optiscaler_xefg, own);
            }
        }
    }

    #[test]
    fn only_the_version_gone_back_to_is_the_chosen_one() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_chosen(dir.path()));
        settings::atomic_write(&dir.path().join(FOLDER).join(CHOSEN), CURRENT_VERSION.as_bytes()).unwrap();
        assert!(is_chosen(dir.path()));
        leave(dir.path(), "999.0.0").unwrap();
        assert!(!is_chosen(dir.path()));
    }

    #[test]
    fn arguments_are_taken_for_what_they_are() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(failed_version(args(&["l.exe", "--switch-failed=0.8.2"])).as_deref(), Some("0.8.2"));
        assert_eq!(failed_version(args(&["l.exe", "--switch-failed=<b>"])), None);
        assert_eq!(failed_version(args(&["l.exe", "--play"])), None);
        assert!(!watch(args(&["l.exe"])));
        assert!(!watch(args(&["l.exe", "--play", "a", "b", "c", "d", "e"])));
    }

    /// 1.0.0 is installed and 0.8.2 written over it, up to the start of its launcher.
    fn switched() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let launcher = root.join("tequila-launcher.exe");
        for (name, text) in [("tequila.exe", "core 1.0.0"), ("tequila-launcher.exe", "launcher 1.0.0"), ("LICENSE", "same")] {
            fs::write(root.join(name), text).unwrap();
        }
        updater::plan_rollback(&root, &sha_hex(b"launcher 0.8.2"), &["tequila.exe".into(), "README.md".into()]).unwrap();
        fs::write(root.join("tequila.exe"), "core 0.8.2").unwrap();
        fs::write(root.join("README.md"), "0.8.2").unwrap();
        File::create(root.join(JOURNAL).join("complete")).unwrap();
        keep_previous(&root, &launcher).unwrap();
        fs::rename(&launcher, root.join("tequila-launcher.exe.old")).unwrap();
        fs::write(&launcher, "launcher 0.8.2").unwrap();
        (dir, root, launcher)
    }

    fn is_whole(root: &Path, version: &str) {
        for (name, what) in [("tequila.exe", "core"), ("tequila-launcher.exe", "launcher")] {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), format!("{what} {version}"));
        }
        assert_eq!(root.join("README.md").exists(), version == "0.8.2");
        assert!(!root.join(JOURNAL).exists() && !root.join(PREVIOUS).exists());
    }

    #[test]
    fn a_version_that_does_not_start_goes_before_and_after_its_recovery() {
        for recovered in [false, true] {
            let (_dir, root, launcher) = switched();
            if recovered {
                updater::recover(&root, Some(&launcher)).unwrap();
                assert!(!root.join(JOURNAL).exists());
            }
            go_back(&root, &launcher, &root, &launcher, &root.join("tequila-launcher.exe.old")).unwrap();
            is_whole(&root, "1.0.0");
        }
    }

    #[test]
    fn going_back_can_be_cut_short_at_any_step() {
        // The launcher is back, its files are not.
        let (_dir, root, launcher) = switched();
        updater::recover(&root, Some(&launcher)).unwrap();
        fs::write(&launcher, "launcher 1.0.0").unwrap();
        settle(&root, &launcher).unwrap();
        is_whole(&root, "1.0.0");

        // The same with the journal in its place again.
        let (_dir, root, launcher) = switched();
        updater::recover(&root, Some(&launcher)).unwrap();
        fs::write(&launcher, "launcher 1.0.0").unwrap();
        fs::rename(root.join(PREVIOUS), root.join(JOURNAL)).unwrap();
        updater::recover(&root, Some(&launcher)).unwrap();
        settle(&root, &launcher).unwrap();
        is_whole(&root, "1.0.0");
    }

    #[test]
    fn a_watch_cut_short_leaves_the_version_that_started() {
        let (_dir, root, launcher) = switched();
        updater::recover(&root, Some(&launcher)).unwrap();
        let held = hold_watch(&root).unwrap();
        assert!(is_watched(&root));
        settle(&root, &launcher).unwrap();
        assert!(root.join(PREVIOUS).exists(), "the watch still needs them");
        drop(held);
        assert!(!is_watched(&root));
        settle(&root, &launcher).unwrap();
        is_whole(&root, "0.8.2");
    }

    #[test]
    fn the_same_version_back_during_the_watch_is_left_as_it_is() {
        let (_dir, root, launcher) = switched();
        updater::recover(&root, Some(&launcher)).unwrap();
        let held = hold_watch(&root);
        assert!(held.is_some());
        assert!(wait_for_watch(&root, Duration::from_millis(250)).unwrap_err().to_string().contains("half a minute"));
        // 0.8.2 has installed 1.0.0 again, and that starts while the watch ends.
        for (name, text) in [("tequila.exe", "core 1.0.0"), ("tequila-launcher.exe", "launcher 1.0.0")] {
            fs::write(root.join(name), text).unwrap();
        }
        fs::remove_file(root.join("README.md")).unwrap();
        fs::remove_file(root.join(PREVIOUS).join(OWNER)).unwrap();
        drop(held);
        settle(&root, &launcher).unwrap();
        is_whole(&root, "1.0.0");
        end_watch(&root, None).unwrap();
        wait_for_watch(&root, Duration::ZERO).unwrap();
        is_whole(&root, "1.0.0");
    }

    #[test]
    fn an_update_by_the_other_version_ends_the_watch() {
        let (_dir, root, launcher) = switched();
        let journal = root.join(JOURNAL);
        let long = Duration::from_secs(20);
        let script = root.join("other.cmd");
        // It breaks off in the middle of its update.
        fs::write(&script, "@ping -n 4 127.0.0.1 >nul\r\n@exit 101\r\n").unwrap();
        std::thread::scope(|scope| {
            let watch = scope.spawn(|| cfg!(not(windows)) || starts(&root, &script, long, long));
            std::thread::sleep(Duration::from_millis(500));
            updater::recover(&root, Some(&launcher)).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            updater::plan_rollback(&root, &sha_hex(b"launcher 1.0.0"), &["tequila.exe".into()]).unwrap();
            assert!(watch.join().unwrap());
        });
        assert!(journal.is_dir(), "the other version's own journal is left to it");
    }

    /// What every launcher from 0.7.0 to 1.1.0 does with itself when it updates.
    #[cfg(windows)]
    fn replaces_itself(launcher: &Path) -> std::io::Result<()> {
        let old = PathBuf::from(format!("{}.old", launcher.display()));
        let _ = fs::remove_file(&old);
        fs::rename(launcher, old)
    }

    #[test]
    #[cfg(windows)]
    fn a_released_launcher_can_update_while_it_is_watched() {
        let program = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/ping.exe");
        for copied in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (launcher, old) = (dir.path().join("l.exe"), dir.path().join("l.exe.old"));
            fs::copy(&program, &launcher).unwrap();
            fs::copy(&program, &old).unwrap();
            let watch = if copied { copy_for_watch(&old, dir.path()).unwrap() } else { old.clone() };
            let run = |path: &Path| {
                process::command(path).args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
            };
            let mut running = [run(&watch), run(&launcher)];
            let replaced = replaces_itself(&launcher);
            // Needed to put the launcher back.
            assert_eq!(fs::read(&watch).unwrap(), fs::read(&program).unwrap());
            for child in &mut running {
                child.kill().unwrap();
                child.wait().unwrap();
            }
            assert_eq!(replaced.is_ok(), copied, "{replaced:?}");
            if copied {
                // It goes with the next start of this version.
                arrive_on(dir.path(), || None).unwrap();
                assert!(!watch.exists());
            }
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_launcher_has_started_when_it_stays_or_ends_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let short = Duration::from_millis(300);
        let script = |name: &str, line: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("@{line}\r\n")).unwrap();
            path
        };
        assert!(starts(dir.path(), &script("ok.cmd", "exit 0"), short, short));
        assert!(!starts(dir.path(), &script("bad.cmd", "exit 101"), Duration::from_secs(20), Duration::from_secs(20)));
        assert!(starts(dir.path(), &script("stays.cmd", "ping -n 3 127.0.0.1 >nul"), short, short));
        assert!(!starts(dir.path(), &dir.path().join("none.exe"), short, short));
    }
}
