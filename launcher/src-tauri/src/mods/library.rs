//! Mod Manager V2. Blobs are immutable, placements are reversible, and imports
//! never execute package contents. Unmanaged files are inventoried in place.
use super::*;
mod bundle;
pub(crate) mod market;
use crate::marketplace::installer;
use larp_modman::catalog;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use std::io::{Read, Write};
mod assets;
mod extras;
mod gc;
mod history;
mod rpf9;
mod settings;
pub(crate) use settings::{IniFile, read_settings};
use super::ini;
type Files = Map<String, String>;
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Package {
    id: String,
    title: String,
    version: String,
    enabled: bool,
    manual: bool,
    files: Files,
    /// The `.ini` files as the package ships them, to tell the player's changes
    /// from the author's on the next update.
    #[serde(default)]
    defaults: Files,
    /// Shared runtime DLLs deduplicated against another enabled mod, retained
    /// so disabling or removing the provider hands them off cleanly.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    shared: Files,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Library {
    packages: Map<String, Package>,
    previous: Map<String, Package>,
    last: String,
    presets: Map<String, Set<String>>,
    active: String,
    safe: bool,
    crashed: bool,
    good: Option<Map<String, Package>>,
    good_mode: String,
    feed: String,
    key: String,
    serial: u64,
    releases: Vec<Release>,
    /// Compatibility warnings the player has dismissed, by their text: another
    /// conflict reads differently and is shown.
    ignored: Set<String>,
    /// Packages Play switched off because some of their mod files were deleted.
    broken: Set<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Release {
    id: String,
    name: String,
    version: String,
    url: String,
    sha256: String,
}
#[derive(Debug, Serialize)]
struct MarketMod {
    title: String,
    version: Option<String>,
    enabled: bool,
}
#[derive(Debug, Default, Serialize)]
pub(crate) struct Overview {
    hosts: Vec<String>,
    packages: Vec<Package>,
    last: String,
    rollback: Vec<String>,
    presets: Vec<String>,
    active: String,
    safe: bool,
    crashed: bool,
    good: bool,
    feed: String,
    key: String,
    serial: u64,
    releases: Vec<Release>,
    missing: Map<String, Vec<String>>,
    /// The compatibility warnings that name a package, by its id.
    warnings: Map<String, Vec<String>>,
    ignored: Set<String>,
    /// The packages that have settings to edit.
    configurable: Set<String>,
    /// The packages whose own settings say `enabled=0`.
    off_inside: Set<String>,
    /// The files of an enabled package that were deleted outside the manager.
    deleted: Map<String, Vec<String>>,
    /// The files of an enabled package that were modified outside the manager.
    modified: Map<String, Vec<String>>,
    /// The enabled packages with no mod file left.
    gone: Set<String>,
    /// Switched off by Play for that reason.
    broken: Set<String>,
    /// What undo would take back.
    undo: Option<String>,
    /// Installed and managed by Marketplace; shown here, changed there.
    marketplace: Vec<MarketMod>,
    catalog: Vec<(String, String, String)>,
    error: String,
}
const STATE: &str = "ModLibrary/state.json";
const PENDING: &str = "ModLibrary/pending.json";
const STATE_LIMIT: u64 = 128 * 1024 * 1024;
fn root_of(dir: &Path) -> Result<&Path> {
    dir.parent().context("No installation folder")
}
fn check(root: &Path, rel: &str) -> Result<PathBuf> {
    ensure!(install::safe_path(rel)? == rel, "Invalid relative path");
    let mut path = root.to_path_buf();
    for (depth, part) in rel.split('/').enumerate() {
        if depth == 0 && install::linked_content_folder(root, part)? {
            path.push(part);
            continue;
        }
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "Reparse point at {rel}"
                    );
                }
                ensure!(!meta.is_symlink(), "Link at {rel}");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
fn policy(rel: &str) -> Result<()> {
    let k = rel.to_ascii_lowercase();
    let s = k.strip_prefix("native/").unwrap_or(&k);
    let file = install::file_part(s);
    let ok = bundle::private(s).is_some()
        || matches!(
            s,
            "vicehook.dll" | "vise_core.dll" | "vicehook.ini" | "vise.ini" | "xinput1_4.dll"
        )
        || ["mods/", "plugins/", "scripts/", "profiles/", "packages/"]
            .iter()
            .any(|a| s.starts_with(a));
    ensure!(
        ok && !s.split('/').any(|p| p.starts_with('.')
            || matches!(
                p,
                "disabled"
                    | "removed"
                    | "compat-auto-off"
                    | "all-off.txt"
                    | "order.txt"
                    | "disabled.txt"
            ))
            && (!s.starts_with("profiles/") || file.ends_with(".json"))
            && (!install::has_extension(file, install::PROGRAMS)
                || s == "plugins/phonekit/phone-kit-host.exe"
                || (s.starts_with("scripts/phone_kit/sdk/") && file.ends_with(".js")))
            && !matches!(
                file,
                "tequila.exe" | "tequila_native.dll" | "tequila-native.exe" | "render.pack"
            )
            && (!install::is_engine_file(file) || s == "vise_core.dll"),
        "Protected file {rel}"
    );
    Ok(())
}
fn digest(p: &Path) -> Result<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p)?, &mut h)?;
    Ok(hex::encode(h.finalize()))
}
fn atomic(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let parent = path.parent().context("No parent")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn save<T: Serialize>(root: &Path, path: &str, data: &T) -> Result<()> {
    atomic(&check(root, path)?, |f| {
        serde_json::to_writer(f, data)?;
        Ok(())
    })
}
fn blob(root: &Path, h: &str) -> Result<PathBuf> {
    ensure!(
        h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid object"
    );
    check(root, &format!("ModLibrary/objects/{}/{}", &h[..2], h))
}
fn remember(root: &Path, p: &Path) -> Result<String> {
    let h = digest(p)?;
    let path = blob(root, &h)?;
    if !path.exists() {
        atomic(&path, |f| {
            std::io::copy(&mut fs::File::open(p)?, f)?;
            Ok(())
        })?;
    } else if let Ok(f) = fs::File::options().write(true).open(&path) {
        // In use again, so it counts as new to the collector.
        let _ = f.set_modified(std::time::SystemTime::now());
    }
    ensure!(digest(&path)? == h, "File changed while importing");
    Ok(h)
}
fn restore(root: &Path, rel: &str, h: &str) -> Result<()> {
    policy(rel)?;
    let p = check(root, rel)?;
    if h.is_empty() {
        if p.exists() {
            fs::remove_file(p)?;
        }
    } else {
        let b = blob(root, h)?;
        ensure!(digest(&b)? == h, "Damaged library object for {rel}");
        atomic(&p, |f| {
            std::io::copy(&mut fs::File::open(b)?, f)?;
            Ok(())
        })?;
    }
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct Journal {
    old: Library,
    before: Files,
    after: Files,
}
/// The lock file Tequila Mod Tool takes too, so that the two never overwrite each other's changes.
const LOCK: &str = "ModLibrary/.modtool.lock";
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// The locks this process holds, each with the number of its guards.
static LOCKS: std::sync::Mutex<Map<PathBuf, (fs::File, usize)>> = std::sync::Mutex::new(Map::new());

/// Releases the lock when the last guard is dropped.
struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let mut held = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = held.get_mut(&self.0) {
            entry.1 -= 1;
            if entry.1 == 0 {
                held.remove(&self.0);
            }
        }
    }
}

/// The handle that holds the lock, or `None` while another process has it.
fn try_lock_file(path: &Path) -> Result<Option<fs::File>> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        match options.share_mode(FILE_SHARE_READ).open(path) {
            Ok(file) => Ok(Some(file)),
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Ok(None),
            Err(e) => Err(e).with_context(|| format!("Cannot lock {LOCK}")),
        }
    }
    #[cfg(not(windows))]
    {
        let file = options.open(path).with_context(|| format!("Cannot lock {LOCK}"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => {
                Err(e).with_context(|| format!("Cannot lock {LOCK}"))
            }
        }
    }
}

/// Keeps other processes from changing the library while the guard lives. It may be
/// taken again by a process that holds it; threads are kept apart by `hold_changes`.
fn lock(root: &Path) -> Result<Lock> {
    let folder = check(root, "ModLibrary")?;
    let path = folder.join(".modtool.lock");
    let start = std::time::Instant::now();
    loop {
        {
            let mut held = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = held.get_mut(&path) {
                entry.1 += 1;
                return Ok(Lock(path));
            }
            fs::create_dir_all(&folder)?;
            if let Some(file) = try_lock_file(&path)? {
                held.insert(path.clone(), (file, 1));
                return Ok(Lock(path));
            }
        }
        ensure!(
            start.elapsed() < LOCK_WAIT,
            "Tequila Mod Tool or another launcher is changing the mods ({LOCK} is in use). Wait for it to finish, then try again."
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Gives up on an unfinished change that cannot be recovered. Files still as the change
/// found or left them are put back; ones edited since are kept. The journal is set aside.
fn discard_journal(root: &Path) -> Result<Vec<String>> {
    let tmp = check(root, PENDING)?;
    if !tmp.exists() {
        return Ok(vec!["There is no unfinished change".into()]);
    }
    let mut notes = Vec::new();
    match serde_json::from_slice::<Journal>(&fs::read(&tmp)?) {
        Ok(j) => {
            for (rel, before) in &j.before {
                let put_back = (|| -> Result<bool> {
                    policy(rel)?;
                    let path = check(root, rel)?;
                    let h = if path.exists() {
                        digest(&path)?
                    } else {
                        String::new()
                    };
                    if h == *before {
                        return Ok(true);
                    }
                    if j.after.get(rel) != Some(&h) {
                        return Ok(false);
                    }
                    restore(root, rel, before)?;
                    Ok(true)
                })();
                if !matches!(put_back, Ok(true)) {
                    notes.push(format!("Kept {rel} as it is now"));
                }
            }
            save(root, STATE, &j.old)?;
        }
        Err(e) => notes.push(format!(
            "The journal could not be read ({e}); no file was changed"
        )),
    }
    fs::rename(tmp, check(root, "ModLibrary/pending.discarded.json")?)?;
    history::clear(root);
    notes.push("Discarded the unfinished change".into());
    Ok(notes)
}

pub(super) fn recover(root: &Path) -> Result<()> {
    let tmp = check(root, PENDING)?;
    if !tmp.exists() {
        return Ok(());
    }
    let _lock = lock(root)?;
    let j: Journal = serde_json::from_slice(&fs::read(&tmp)?)?;
    for (rel, before) in &j.before {
        policy(rel)?;
        let path = check(root, rel)?;
        let h = if path.exists() {
            digest(&path)?
        } else {
            String::new()
        };
        if h == *before {
            continue;
        }
        ensure!(
            j.after.get(rel) == Some(&h),
            "External change to {rel}. Recovery paused. Turn all mods off to play meanwhile, or discard the unfinished change."
        );
        restore(root, rel, before)?;
    }
    save(root, STATE, &j.old)?;
    fs::remove_file(tmp)?;
    Ok(())
}
fn read(root: &Path) -> Result<Library> {
    let p = check(root, STATE)?;
    if !p.exists() {
        return Ok(Library::default());
    }
    let size = p.metadata()?.len();
    ensure!(size < STATE_LIMIT, "Library metadata too large");
    if size > STATE_LIMIT / 2 {
        static NOTE: std::sync::Once = std::sync::Once::new();
        NOTE.call_once(|| {
            eprintln!(
                "launcher: warning: {STATE} is {} MiB of at most {} MiB",
                size >> 20,
                STATE_LIMIT >> 20
            );
        });
    }
    let mut lib = serde_json::from_slice(&fs::read(p)?).context("Cannot read mod library")?;
    repair(root, &mut lib);
    Ok(lib)
}
/// Repairs what a saved state may hold and no change could be made with: files the library may not touch, and files
/// with two owners. The copy whose content is on disk keeps a file, then the enabled one. No file is touched.
fn repair(root: &Path, lib: &mut Library) {
    let allowed = |packages: &mut Map<String, Package>| {
        packages.retain(|_, p| {
            let had = p.files.len();
            p.files.retain(|rel, _| policy(rel).is_ok());
            p.defaults.retain(|rel, _| policy(rel).is_ok());
            p.shared.retain(|rel, _| policy(rel).is_ok());
            p.files.len() == had || !p.files.is_empty() || !p.shared.is_empty()
        });
    };
    allowed(&mut lib.packages);
    allowed(&mut lib.previous);
    if let Some(good) = &mut lib.good {
        allowed(good);
    }
    let mut owners: Map<String, Vec<(String, String)>> = Map::new();
    for (id, p) in &lib.packages {
        for rel in p.files.keys() {
            owners
                .entry(filekey(rel))
                .or_default()
                .push((id.clone(), rel.clone()));
        }
    }
    let mut extra = Vec::new();
    for mut copies in owners.into_values().filter(|c| c.len() > 1) {
        copies.sort_by_cached_key(|(id, rel)| {
            let p = &lib.packages[id];
            let on_disk = check(root, rel)
                .and_then(|path| digest(&path))
                .is_ok_and(|h| h == p.files[rel]);
            std::cmp::Reverse((on_disk, p.enabled))
        });
        let (keeper, kept) = &copies[0];
        let hash = lib.packages[keeper].files[kept].clone();
        extra.extend(copies.into_iter().skip(1).map(|(id, rel)| (id, rel, hash.clone())));
    }
    for (id, rel, kept) in extra {
        let Some(p) = lib.packages.get_mut(&id) else {
            continue;
        };
        let removed = p.files.remove(&rel);
        p.defaults.remove(&rel);
        // An identical shared runtime stays on record, to be handed over later.
        if shared_runtime(install::file_part(&rel))
            && let Some(h) = removed.filter(|h| *h == kept)
        {
            p.shared.insert(rel, h);
        }
        if p.files.is_empty() && p.shared.is_empty() {
            lib.packages.remove(&id);
        }
    }
}
/// The files of the library's own packages, as `filekey`s.
pub(super) fn owned(root: &Path) -> std::collections::HashSet<String> {
    read(root)
        .unwrap_or_default()
        .packages
        .values()
        .filter(|p| !p.manual)
        .flat_map(|p| p.files.keys().map(|r| filekey(r)))
        .collect()
}
fn filekey(s: &str) -> String {
    s.to_lowercase()
}
/// A mod loader beside Native, as far as the sync looks at it.
#[cfg(test)]
pub(crate) fn put_loader(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("native"))?;
    Ok(fs::write(root.join("native/vise_core.dll"), b"loader")?)
}
/// Whether `rel` is data that a mod loader beside Native reads from its own folder.
pub(super) fn asset(rel: &str) -> bool {
    assets::recognized(rel)
}
fn entrypoint(rel: &str) -> bool {
    let s = rel.strip_prefix("native/").unwrap_or(rel);
    if let Some(rest) = s.strip_prefix("packages/") {
        let Some((_id, inner)) = rest.split_once('/') else {
            return false;
        };
        return match inner.split_once('/') {
            Some(("plugins", f)) => !f.contains('/') && install::has_extension(f, &["asi", "dll"]),
            Some(("scripts", f)) => !f.contains('/') && install::has_extension(f, &["luau", "lua"]),
            _ => false,
        };
    }
    let Some((folder, f)) = s.split_once('/') else {
        return false;
    };
    !f.contains('/')
        && match folder {
            "plugins" | "mods" => install::has_extension(f, &["asi", "dll"]),
            "scripts" => install::has_extension(f, &["luau", "lua"]),
            _ => false,
        }
}
fn metadata(root: &Path, file: &str) -> Option<(String, String)> {
    let rules = catalog::rules(root);
    catalog::rows(&rules)
        .find(|r| {
            r[2].split(',')
                .any(|alias| alias.eq_ignore_ascii_case(file))
        })
        .map(|r| (r[0].into(), r[1].into()))
}
fn identity(root: &Path, f: &str) -> (String, String) {
    let k = filekey(f);
    if let Some(pair) = metadata(root, &k) {
        return pair;
    }
    match k.as_str() {
        "endlessbeatdown.asi" => (k, "EndlessBeatdown".into()),
        "sixm.dll" => ("fastermp".into(), "FasterMP".into()),
        "vi-emotes-pose.asi" => ("vi-emotes".into(), "VI Emotes".into()),
        "homeplusfinish.asi" => ("homeplus".into(), "Home Plus".into()),
        "0-wardrobestudiorow.asi" | "wardrobestudioarchives.dll" => {
            ("outfitters".into(), "Leonida Outfitters".into())
        }
        "phone_kit_runtime.luau" => ("phone-kit".into(), "Phone Kit".into()),
        "vicenet_apps.luau" | "vicenet_ui.luau" => ("vicenet".into(), "ViceNet".into()),
        "vicehook.dll" => ("vicehook".into(), "ViceHook".into()),
        _ => (k, f.to_owned()),
    }
}
/// The files Marketplace has, each with the mod's title.
fn claimed(claims: &[installer::Claim]) -> Map<String, String> {
    claims
        .iter()
        .flat_map(|c| c.files.iter().map(|f| (filekey(f), c.title.clone())))
        .collect()
}
/// Forgets the packages that are Marketplace's: it lists their entry points when
/// they were never imported, or has all but their settings. No file is touched.
fn release(lib: &mut Library, claimed: &Map<String, String>) {
    let theirs = |p: &Package| {
        let all_settings = p.files.keys().all(|r| config_file(r));
        let mut own = p
            .files
            .keys()
            .filter(|r| all_settings || !config_file(r))
            .peekable();
        own.peek().is_some() && own.all(|r| claimed.contains_key(&filekey(r)))
    };
    lib.packages.retain(|_, p| !theirs(p));
    lib.previous.retain(|_, p| !theirs(p));
    if let Some(good) = &mut lib.good {
        good.retain(|_, p| !theirs(p));
    }
}
/// Hands Marketplace's packages back for good. Before Marketplace changes its
/// files: once they are gone, nothing tells whose they were, and the Mod Manager
/// would miss them. Returns what no one but the Mod Manager may replace: the
/// files of its own packages, with their titles. Manual files that are on are
/// not held.
pub(crate) fn settle(root: &Path) -> Result<Vec<(String, String)>> {
    let _lock = if check(root, STATE)?.exists() {
        Some(lock(root)?)
    } else {
        None
    };
    let mut lib = read(root)?;
    let count = |l: &Library| {
        (
            l.packages.len(),
            l.previous.len(),
            l.good.as_ref().map(Map::len),
        )
    };
    let had = count(&lib);
    release(&mut lib, &claimed(&installer::claims(root)));
    // (An unfinished change is recovered first, from the state as it was.)
    if count(&lib) != had && !check(root, PENDING)?.exists() {
        save(root, STATE, &lib)?;
    }
    Ok(lib
        .packages
        .values()
        .filter(|p| !p.manual || !p.enabled)
        .flat_map(|p| p.files.keys().map(|r| (r.clone(), p.title.clone())))
        .collect())
}
fn discover(root: &Path, lib: &mut Library, claimed: &Map<String, String>) -> Result<()> {
    let synced = super::sync::copies(root);
    let owned: Set<_> = lib
        .packages
        .values()
        .flat_map(|p| p.files.keys().map(|r| filekey(r)))
        .chain(claimed.keys().cloned())
        .collect();
    for base in ["", "native/"] {
        for sub in ["mods", "plugins", "scripts"] {
            let folder = format!("{base}{sub}");
            for e in fs::read_dir(check(root, &folder)?)
                .into_iter()
                .flatten()
                .flatten()
            {
                let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let rel = format!("{folder}/{name}");
                if !entrypoint(&rel)
                    || owned.contains(&filekey(&rel))
                    || !e.file_type()?.is_file()
                    || policy(&rel).is_err()
                {
                    continue;
                }
                // A copy the sync made is no mod of its own: Marketplace has the
                // mod, or it is gone and the next sync takes the copy away.
                if base == "native/" && synced.contains(&filekey(&rel)) {
                    let twin = format!("{sub}/{name}");
                    if claimed.contains_key(&filekey(&twin)) || absent(root, &twin) {
                        continue;
                    }
                }
                // Let `assets::mirror` claim an identical `native/` twin of a
                // library package instead of adopting it as a separate manual mod.
                if base == "native/" {
                    let twin_key = filekey(&format!("{sub}/{name}"));
                    let path = check(root, &rel)?;
                    let h = digest(&path)?;
                    if lib.packages.values().any(|p| {
                        !p.manual
                            && p.files
                                .iter()
                                .any(|(k, v)| filekey(k) == twin_key && *v == h)
                    }) {
                        continue;
                    }
                }
                let (mut id, title) = identity(root, &name);
                if lib
                    .packages
                    .get(&id)
                    .is_some_and(|p| !p.manual || !p.enabled)
                {
                    id = format!("manual-{id}")
                }
                let pkg = lib.packages.entry(id.clone()).or_insert_with(|| Package {
                    id,
                    title,
                    enabled: true,
                    manual: true,
                    ..Default::default()
                });
                pkg.files.insert(rel, String::new());
            }
        }
    }
    Ok(())
}
fn current(root: &Path) -> Result<Library> {
    let mut l = read(root)?;
    let claimed = claimed(&installer::claims(root));
    release(&mut l, &claimed);
    // A manual package that is off waits in the library. With neither its file
    // nor that copy there is nothing left to switch on.
    let kept = |rel: &str, h: &str| {
        !absent(root, rel) || blob(root, h).is_ok_and(|b| b.is_file())
    };
    l.packages
        .retain(|_, p| !p.manual || !p.enabled && p.files.iter().any(|(r, h)| kept(r, h)));
    discover(root, &mut l, &claimed)?;
    Ok(l)
}
/// Certainly not there, as opposed to unreadable.
fn absent(root: &Path, rel: &str) -> bool {
    check(root, rel).is_ok_and(|p| matches!(p.try_exists(), Ok(false)))
}
/// `absent` for the many files of a package. Each folder is listed once, and only
/// a name that is not listed is looked up on its own.
struct Folders<'a> {
    root: &'a Path,
    listed: Map<String, Set<String>>,
}
impl<'a> Folders<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            listed: Map::new(),
        }
    }
    fn absent(&mut self, rel: &str) -> bool {
        // (Windows takes no notice of case.)
        let fold = |name: &str| {
            if cfg!(windows) {
                name.to_lowercase()
            } else {
                name.to_owned()
            }
        };
        let (folder, name) = rel.rsplit_once('/').unwrap_or(("", rel));
        let root = self.root;
        let names = self.listed.entry(folder.to_owned()).or_insert_with(|| {
            let path = if folder.is_empty() {
                Some(root.to_owned())
            } else {
                check(root, folder).ok()
            };
            path.and_then(|p| fs::read_dir(p).ok())
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(fold))
                .collect()
        });
        !names.contains(&fold(name)) && absent(root, rel)
    }
}
/// The files of the managed package `p` that should be in place and were deleted.
fn deleted(root: &Path, p: &Package) -> Vec<String> {
    if p.manual {
        return Vec::new();
    }
    let mut folders = Folders::new(root);
    placements(&Map::from([(p.id.clone(), p.clone())]))
        .unwrap_or_default()
        .into_values()
        .map(|(rel, _)| rel)
        .filter(|rel| folders.absent(rel))
        .collect()
}
/// Whether nothing of `p` is left but, possibly, its settings.
fn gone(root: &Path, p: &Package) -> bool {
    let all_settings = p.files.keys().all(|r| config_file(r));
    let mut own = p
        .files
        .keys()
        .filter(|r| all_settings || !config_file(r))
        .peekable();
    let mut folders = Folders::new(root);
    !p.manual && own.peek().is_some() && own.all(|r| folders.absent(r))
}
/// Whether a missing entry point of `p` was moved into a `disabled` folder beside its place.
fn parked(root: &Path, p: &Package) -> bool {
    p.files.keys().filter(|r| entrypoint(r)).any(|rel| {
        let Some((folder, name)) = rel.rsplit_once('/') else {
            return false;
        };
        absent(root, rel)
            && install::PARKED_DIRS.iter().any(|dir| {
                check(root, &format!("{folder}/{dir}/{name}")).is_ok_and(|p| p.is_file())
            })
    })
}
/// Whether Tequila Mod Tool is bisecting this folder. It moves mod files aside between runs, so the library must not
/// take them for deleted ones. Only a missing state file means no bisect: one that cannot be read or understood counts
/// as a running bisect.
pub fn bisect_active(root: &Path) -> bool {
    bisect_state(root).unwrap_or(true)
}
/// Whether the bisect state file is there but cannot be read or understood.
pub fn bisect_damaged(root: &Path) -> bool {
    bisect_state(root).is_none()
}
/// `None` for a damaged state file.
fn bisect_state(root: &Path) -> Option<bool> {
    match std::fs::read(root.join("ModLibrary/bisect.json")) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()?
            .get("active")?
            .as_bool(),
        Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then_some(false),
    }
}
fn note_bisect() {
    static NOTE: std::sync::Once = std::sync::Once::new();
    NOTE.call_once(|| {
        eprintln!("info: a mod bisect is running and owns the mods folder; the library leaves it unchanged");
    });
}
/// Whether the player switched Safe mode on.
pub(crate) fn safe_mode(root: &Path) -> bool {
    read(root).is_ok_and(|lib| lib.safe)
}
/// Catches the library up with mod files deleted by hand. A package with none
/// left is removed, and can be restored like any removed one. Before Play, one
/// that lost a mod file is switched off, so that half a mod is never loaded.
fn heal(root: &Path, before_play: bool) -> Result<Vec<String>> {
    if before_play {
        restore_native(root)?;
    }
    let hurt = |p: &Package| {
        p.enabled
            && (gone(root, p) || before_play && deleted(root, p).iter().any(|r| entrypoint(r)))
    };
    // Most often nothing is, and then the folders are not looked through.
    let mut seen = read(root)?;
    release(&mut seen, &claimed(&installer::claims(root)));
    if !seen.packages.values().any(hurt) {
        return Ok(Vec::new());
    }
    let mut lib = current(root)?;
    let mut notes = Vec::new();
    let ids: Vec<_> = lib.packages.keys().cloned().collect();
    for id in ids {
        let p = &lib.packages[&id];
        if !hurt(p) {
            continue;
        }
        let removed = gone(root, p) && !parked(root, p);
        let title = p.title.clone();
        let mut next = lib.clone();
        let noted = notes.len();
        if removed {
            let p = next.packages.remove(&id).context("Not installed")?;
            next.previous.insert(id, p);
            notes.push(format!(
                "{title}: its files were deleted, so it was removed. Restore it from Updates, Version history."
            ));
        } else {
            next.packages.get_mut(&id).context("Not installed")?.enabled = false;
            next.broken.insert(id);
            notes.push(format!(
                "{title}: some of its files were moved or deleted, so it was turned off. Turn it on to restore them."
            ));
        }
        if next.active != "Vanilla" {
            next.active = String::new();
        }
        install::check_writable(&root.join("mods"))?;
        if let Err(error) = apply(root, &lib, &mut next, &Set::new(), &mut notes) {
            // A file edited by hand is no reason to block Play, an unfinished change is.
            let error = error.context(format!("{title} is incomplete"));
            if !before_play || check(root, PENDING)?.exists() {
                return Err(error);
            }
            eprintln!("launcher: warning: {error:#}");
            notes.truncate(noted);
            continue;
        }
        // Undo would bring back a package without its files.
        history::clear(root);
        lib = next;
    }
    Ok(notes)
}
/// Puts back the copies in `native\` that were deleted or quarantined on their own,
/// from the intact files beside them. One that cannot be restored is left to `heal`.
fn restore_native(root: &Path) -> Result<()> {
    let mut lib = read(root)?;
    release(&mut lib, &claimed(&installer::claims(root)));
    for p in lib.packages.values().filter(|p| p.enabled && !p.manual) {
        for rel in deleted(root, p) {
            let Some(source) = rel.strip_prefix("native/") else {
                continue;
            };
            let (Some(h), Some(own)) = (p.files.get(&rel), p.files.get(source)) else {
                continue;
            };
            let restored = (|| -> Result<bool> {
                let path = check(root, source)?;
                if !path.is_file() {
                    return Ok(false);
                }
                let actual = digest(&path)?;
                // Settings may have been changed since; the others must be intact.
                if !config_file(&rel) && (actual != *h || actual != *own) {
                    return Ok(false);
                }
                install::check_writable(&root.join("mods"))?;
                restore(root, &rel, &remember(root, &path)?)?;
                Ok(true)
            })();
            match restored {
                Ok(true) => eprintln!("launcher: restored {rel}"),
                Ok(false) => {}
                Err(error) => eprintln!("launcher: warning: {rel} was not restored: {error:#}"),
            }
        }
    }
    Ok(())
}
fn placements(pkg: &Map<String, Package>) -> Result<Map<String, (String, String)>> {
    let mut files = Map::new();
    for p in pkg.values() {
        bundle::validate_owners(&p.files)?;
        for (rel, h) in &p.files {
            if !p.enabled
                && (entrypoint(rel)
                    || assets::active_file(rel)
                    || !rel.contains('/')
                    || rel.starts_with("mods/compat/")
                    || rel.starts_with("native/") && !rel[7..].contains('/')
                    || install::has_extension(
                        rel,
                        &[
                            "rpf", "asi", "dll", "lua", "luau", "ytd", "ydr", "ymt", "yft", "meta",
                        ],
                    ))
            {
                continue;
            }
            policy(rel)?;
            ensure!(
                files
                    .insert(filekey(rel), (rel.clone(), h.clone()))
                    .is_none(),
                "Two packages own {rel}"
            );
        }
    }
    Ok(files)
}
fn config_file(rel: &str) -> bool {
    !market::resource(rel) && install::has_extension(rel, install::SETTINGS)
}
/// `merged` are settings whose new content is to be written over the player's
/// file, which every other settings file is safe from, deleted files to put
/// back, and files no one has that the player agreed to replace. A file that was deleted by hand stops no change.
/// Returns the hashes of the files it changed, before and after.
/// Keeps enabled non-manual packages owning a single copy of each identical
/// shared runtime DLL: deduplicates overlaps into `shared`, and hands off any
/// `shared` DLL whose provider is no longer enabled or installed.
fn reconcile_shared(lib: &mut Library) {
    let ids: Vec<String> = lib.packages.keys().cloned().collect();
    let mut seen: Map<String, String> = Map::new();
    for id in &ids {
        let Some(p) = lib.packages.get_mut(id) else {
            continue;
        };
        if !p.enabled || p.manual {
            continue;
        }
        let mut to_share = Vec::new();
        for (rel, h) in &p.files {
            if !shared_runtime(install::file_part(rel)) {
                continue;
            }
            let key = filekey(rel);
            match seen.get(&key) {
                Some(existing) if existing == h => to_share.push(rel.clone()),
                None => {
                    seen.insert(key, h.clone());
                }
                _ => {}
            }
        }
        for rel in to_share {
            if let Some(h) = p.files.remove(&rel) {
                p.shared.insert(rel, h);
            }
        }
    }

    let mut covered: Set<String> = lib
        .packages
        .values()
        .filter(|p| p.enabled && !p.manual)
        .flat_map(|p| p.files.keys().map(|rel| filekey(rel)))
        .collect();
    for id in &ids {
        let Some(p) = lib.packages.get_mut(id) else {
            continue;
        };
        if !p.enabled || p.manual || p.shared.is_empty() {
            continue;
        }
        let adopt: Vec<String> = p
            .shared
            .keys()
            .filter(|rel| !covered.contains(&filekey(rel)))
            .cloned()
            .collect();
        for rel in adopt {
            if let Some(h) = p.shared.remove(&rel) {
                covered.insert(filekey(&rel));
                p.files.insert(rel, h);
            }
        }
    }
}
fn apply(
    root: &Path,
    old: &Library,
    new: &mut Library,
    merged: &Set<String>,
    notes: &mut Vec<String>,
) -> Result<(Files, Files)> {
    assets::mirror(root, new, notes)?;
    reconcile_shared(new);
    let mut before = placements(&old.packages)?;
    // Older launchers left root assets on disk when disabling a package.
    // Include those placements in the journal so disabling stays reversible.
    for p in old.packages.values().filter(|p| !p.enabled && !p.manual) {
        for (rel, hash) in &p.files {
            if assets::recognized(rel)
                && !p.files.contains_key(&format!("native/{rel}"))
                && check(root, rel)?.is_file()
                // Someone else's by now: it stays where it is.
                && digest(&check(root, rel)?)? == *hash
            {
                ensure!(
                    before
                        .insert(filekey(rel), (rel.clone(), hash.clone()))
                        .is_none(),
                    "Two packages own {rel}"
                );
            }
        }
    }
    // An identical file already in `native\` that a package takes over as its copy
    // counts as placed before, so that switching the package off removes it.
    for (id, p) in &new.packages {
        let Some(had) = old.packages.get(id).filter(|p| !p.manual) else {
            continue;
        };
        for (rel, hash) in &p.files {
            if rel
                .strip_prefix("native/")
                .is_some_and(|s| had.files.contains_key(s))
                && !had.files.contains_key(rel)
                && check(root, rel)?.is_file()
                && digest(&check(root, rel)?)? == *hash
            {
                before
                    .entry(filekey(rel))
                    .or_insert_with(|| (rel.clone(), hash.clone()));
            }
        }
    }
    let after = placements(&new.packages)?;
    let claimed = claimed(&installer::claims(root));
    let mut j = Journal {
        old: old.clone(),
        before: Files::new(),
        after: Files::new(),
    };
    let keys: Set<_> = before.keys().chain(after.keys()).collect();
    for key in keys {
        let a = before.get(key);
        let b = after.get(key);
        let merge = merged.contains(key);
        if a == b && !merge {
            continue;
        }
        if a.is_some_and(|x| x.1.is_empty())
            && b.is_some_and(|x| !x.1.is_empty())
            && old
                .packages
                .values()
                .any(|p| p.manual && p.files.contains_key(&a.unwrap().0))
        {
            continue;
        }
        let rel = &a.or(b).unwrap().0;
        let p = check(root, rel)?;
        let actual = if p.is_file() {
            remember(root, &p)?
        } else {
            ensure!(!p.exists(), "Folder blocks {rel}");
            String::new()
        };
        if let Some((_, h)) = a {
            if !h.is_empty() && !actual.is_empty() && *h != actual && !config_file(rel) {
                if b.is_none() {
                    bail!(
                        "{rel} changed outside Mod Manager. Accept the external changes on this mod first to disable or remove it without losing your file."
                    )
                }
                bail!("{rel} changed outside Mod Manager. No files replaced.")
            }
            if actual.is_empty() && h.is_empty() {
                bail!("Manual file missing: {rel}")
            }
        } else if !actual.is_empty()
            && !merge
            // A file no one has, with the very content wanted, is taken over.
            && !b.is_some_and(|(_, h)| *h == actual && !claimed.contains_key(key))
        {
            bail!("Existing file {rel} belongs to another installation. Kept in place.")
        }
        let mut wanted = b.map(|(_, h)| h.clone()).unwrap_or_default();
        if b.is_some() && (wanted.is_empty() || (config_file(rel) && !actual.is_empty() && !merge)) {
            wanted = actual.clone();
        }
        if b.is_some() {
            ensure!(!wanted.is_empty(), "Missing original file {rel}")
        }
        // A merged file keeps its own content; only the copy to roll back to
        // takes what the player had.
        let current = new.packages.values_mut().filter(|_| !merge);
        for pkg in current.chain(new.previous.values_mut()) {
            if let Some(h) = pkg.files.get_mut(rel) {
                if !actual.is_empty() && (h.is_empty() || config_file(rel)) {
                    *h = actual.clone()
                }
            }
        }
        if actual != wanted {
            j.before.insert(rel.clone(), actual);
            j.after.insert(rel.clone(), wanted);
        }
    }
    commit(root, &j, new)?;
    Ok((j.before, j.after))
}
/// Makes the journalled change, or takes all of it back.
fn commit(root: &Path, j: &Journal, new: &Library) -> Result<()> {
    save(root, PENDING, j)?;
    let result = (|| -> Result<()> {
        for (rel, h) in &j.after {
            let p = check(root, rel)?;
            let now = if p.exists() {
                digest(&p)?
            } else {
                String::new()
            };
            ensure!(j.before[rel] == now, "Concurrent change to {rel}");
            restore(root, rel, h)?;
        }
        save(root, STATE, new)?;
        fs::remove_file(check(root, PENDING)?)?;
        Ok(())
    })();
    if let Err(e) = result {
        recover(root).context("Rollback pending")?;
        return Err(e);
    }
    Ok(())
}

fn builtins() -> Vec<Release> {
    [
        (
            "vise",
            "VISE Runner",
            "1.2.2",
            "letilav0/VISE/releases/download/v1.2.2/VISE-Runner-Bundle-1.2.2-windows-x64.zip",
            "06f92c6684e45f3eb51930889db33a2e8033fbecb0dd18bd5c2ab4086c249cdd",
        ),
        (
            "vicehook",
            "ViceHook",
            "0.36.0",
            "0x000NULL/vicehook/releases/download/v0.36.0/ViceHook-0.36.0-windows-x64.zip",
            "327f61c78a29b6a2cea4ffe23f5f874ee2fd238bcc43ca085907a323a97c41f0",
        ),
        (
            "phone-kit",
            "Phone Kit",
            "0.3.0",
            "dazacode/phone-kit/releases/download/v0.3.0/dazacode.phone-kit-0.3.0.zip",
            "85332443295f42342b239212cfea98dff1822609f5476ad7ac627c6690140539",
        ),
    ]
    .into_iter()
    .map(|(id, name, version, path, h)| Release {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        url: format!("https://github.com/{path}"),
        sha256: h.into(),
    })
    .collect()
}
fn releases(l: &Library) -> Vec<Release> {
    let mut out = l.releases.clone();
    for item in builtins() {
        if !out.iter().any(|r| r.id == item.id) {
            out.push(item)
        }
    }
    // An older bundled loader is not an update to a newer GitHub install.
    out.retain(|r| !market::older_loader(l, r));
    out
}
fn inputs(
    path: &Path,
    budget: &mut install::Limits,
) -> Result<(Vec<install::Item>, Option<tempfile::TempDir>)> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("No archive name")?;
    let m = path.symlink_metadata()?;
    ensure!(!m.is_symlink(), "Choose the package itself");
    if m.is_dir() {
        return Ok((install::walk(path, name, budget)?, None));
    }
    ensure!(m.is_file(), "Select a regular file");
    if install::has_extension(name, &["zip"]) {
        let d = install::unzip(path, name, budget)?;
        let mut second = install::LIMITS;
        return Ok((install::walk(d.path(), name, &mut second)?, Some(d)));
    }
    install::spend(budget, m.len(), name)?;
    Ok((
        vec![install::Item {
            from: path.into(),
            rel: install::safe_path(name)?,
        }],
        None,
    ))
}
// Some releases ship the same ASIs twice, once per loader. Select a whole
// sibling tree (including its settings) only when both ASI lists agree.
// Leave all other collisions to route's normal destination checks.
fn select_loader_variant(
    root: &Path,
    items: &mut Vec<install::Item>,
    notes: &mut Vec<String>,
) -> Result<()> {
    fn branch(rel: &str) -> Option<(&str, usize, &str)> {
        let mut tail = rel;
        while let Some((folder, rest)) = tail.split_once('/') {
            let which = if install::same(folder, "VISE") {
                Some(0)
            } else if install::same(folder, "ViceHook") {
                Some(1)
            } else {
                None
            };
            if let Some(i) = which {
                let name = match rest.split_once('/') {
                    Some((f, name)) if install::same(f, "plugins") || install::same(f, "mods") => {
                        name
                    }
                    _ => rest,
                };
                return Some((&rel[..rel.len() - tail.len()], i, name));
            }
            tail = rest;
        }
        None
    }
    let mut groups: Map<String, [Set<String>; 2]> = Map::new();
    for item in items
        .iter()
        .filter(|i| install::has_extension(&i.rel, &["asi"]))
    {
        if let Some((parent, i, name)) = branch(&item.rel) {
            groups.entry(filekey(parent)).or_default()[i].insert(filekey(name));
        }
    }
    groups.retain(|_, pair| !pair[0].is_empty() && pair[0] == pair[1]);
    if groups.is_empty() {
        return Ok(());
    }
    let present = |name: &str| {
        [root.to_owned(), root.join("native")]
            .iter()
            .any(|dir| dir.join(name).is_file())
    };
    // VISE bundles ViceHook.dll, so its core takes priority.
    let (pick, host, dir) = if present("vise_core.dll") {
        (0, "VISE", "plugins")
    } else if present("ViceHook.dll") || present("mods/ViceHook.dll") {
        (1, "ViceHook", "mods")
    } else {
        // VISE is Tequila's own runner and brings ViceHook with it.
        notes.push(
            "Selected the VISE version because no loader is installed yet. Install VISE Runner to run it."
                .into(),
        );
        (0, "VISE", "plugins")
    };
    items.retain_mut(|item| {
        let Some((parent, i, name)) = branch(&item.rel) else {
            return true;
        };
        if !groups.contains_key(&filekey(parent)) {
            return true;
        }
        if i != pick {
            return false;
        }
        // Retain enclosing folders so ignored paths (docs, tools, etc.) stay ignored.
        item.rel = format!("{parent}{dir}/{name}");
        true
    });
    if present("vise_core.dll") || host == "ViceHook" {
        notes.push(format!("Selected the {host} version for this installation."));
    }
    Ok(())
}
/// A folder that holds nothing the game loads.
fn left_out(dir: &str, kind: &str) -> bool {
    dir.starts_with('.')
        || (dir.eq_ignore_ascii_case("sdk") && kind != "phone-kit")
        || matches!(
            dir.to_ascii_lowercase().as_str(),
            "disabled" | "docs" | "tools" | "licenses" | "examples" | "optional" | "__macosx"
        )
}
/// An optional part of a release.
fn extra(dir: &str) -> bool {
    dir.eq_ignore_ascii_case("optional") || dir.eq_ignore_ascii_case("examples")
}
/// Whether all the mod content of a release is in its optional parts.
fn only_extras(items: &[install::Item], kind: &str) -> bool {
    let mut found = items.iter().filter_map(|i| {
        let mut dirs: Vec<_> = i.rel.split('/').collect();
        let file = dirs.pop()?;
        let usable = assets::content(file)
            && !loader_dll(file)
            && !install::is_clutter(&i.rel)
            && !dirs.iter().any(|d| left_out(d, kind) && !extra(d));
        usable.then(|| dirs.iter().any(|d| extra(d)))
    });
    found.next() == Some(true) && found.all(|inside| inside)
}
/// The `bin/` folder a release keeps its whole payload in, if it has one. What
/// lies beside it is for the release's own installer, not for the game. `None`
/// when a mod file or a game folder lies outside it too.
fn payload_folder(items: &[install::Item], kind: &str) -> Option<String> {
    fn game_folder(dir: &str) -> bool {
        matches!(dir, "mods" | "plugins" | "scripts" | "profiles" | "packages")
    }
    let keys: Vec<_> = items
        .iter()
        .map(|i| filekey(&i.rel))
        .filter(|k| !k.split('/').any(|dir| left_out(dir, kind)))
        .collect();
    let folder = keys.iter().find_map(|k| {
        let dirs: Vec<_> = k.split('/').collect();
        let at = dirs
            .windows(3)
            .position(|w| w[0] == "bin" && game_folder(w[1]))?;
        Some(format!("{}/", dirs[..=at].join("/")))
    })?;
    let elsewhere = keys.iter().filter(|k| !k.starts_with(&folder)).any(|k| {
        install::has_extension(k, &["asi", "dll", "lua", "luau"])
            || k.rsplit_once('/')
                .is_some_and(|(dirs, _)| dirs.split('/').any(game_folder))
    });
    (!elsewhere).then_some(folder)
}
fn route(
    root: &Path,
    items: &[install::Item],
    mapped: bool,
    label: &str,
    release: Option<&Release>,
    notes: &mut Vec<String>,
    // None keeps a copy of each file in the library; a preview only reads them,
    // and gets to know where each comes from.
    mut preview: Option<&mut Map<String, PathBuf>>,
    // The folder with the game's archives, which raw archive members are converted against.
    game: Option<&Path>,
    temps: &mut Vec<tempfile::TempDir>,
) -> Result<Package> {
    let kind = release.map(|r| r.id.as_str()).unwrap_or("");
    let vise = items
        .iter()
        .any(|i| install::same(install::file_part(&i.rel), "vise_core.dll"));
    let has_luau = items
        .iter()
        .any(|i| install::has_extension(&i.rel, &["luau"]));
    let has_mod = items
        .iter()
        .any(|i| install::has_extension(&i.rel, &["asi", "dll"]));
    let mut data = Vec::new();
    let mut names = Set::new();
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut beside = Vec::new();
    let payload = payload_folder(items, kind);
    let extras = only_extras(items, kind);
    if extras {
        notes.push(
            "This package only has files under optional or examples folders, so those were installed."
                .into(),
        );
    }
    let companions = extras::Companions::find(items, kind, extras)?;
    let mut patches = extras::Patches::default();
    let mut shader_id = None;
    // Resolve matching settings even if the archive lists them before the ASI.
    // Key by relative stem so unrelated folders and classic mods stay separate.
    let mut vise_entries = Set::new();
    for item in items
        .iter()
        .filter(|item| install::has_extension(&item.rel, &["asi"]))
    {
        if pe::vise_plugin(&item.from)? {
            if let Some((stem, _)) = item.rel.rsplit_once('.') {
                vise_entries.insert(filekey(stem));
            }
        }
    }
    let vise_packages: Set<String> = items
        .iter()
        .filter_map(|item| {
            let dirs: Vec<_> = item.rel.split('/').collect();
            let last = dirs.last()?;
            if !last.eq_ignore_ascii_case("vise.mod.json") || dirs.len() < 3 {
                return None;
            }
            let parent = dirs[dirs.len() - 3];
            parent.eq_ignore_ascii_case("packages").then(|| {
                let mut key = dirs[..dirs.len() - 1]
                    .iter()
                    .map(|s| s.to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join("/");
                key.push('/');
                key
            })
        })
        .collect();
    let shallow = items
        .iter()
        .filter(|i| install::has_extension(&i.rel, &["dll", "asi", "luau", "lua"]))
        .min_by_key(|i| i.rel.matches('/').count())
        .and_then(|i| i.rel.rsplit_once('/'))
        .map(|(a, _)| format!("{a}/"))
        .unwrap_or_default();
    for item in items {
        let rel = &item.rel;
        let file = install::file_part(rel);
        let k = file.to_ascii_lowercase();
        let dirs: Vec<_> = rel.split('/').collect();
        if install::is_clutter(rel)
            || install::is_document(file)
            || dirs.iter().any(|s| left_out(s, kind) && !(extras && extra(s)))
        {
            continue;
        }
        if kind == "vicehook" && k != "vicehook.dll" {
            continue;
        }
        let phone = kind == "phone-kit"
            && release.is_some_and(|r| builtins().iter().any(|b| b.sha256 == r.sha256));
        let trusted_helper = phone && k == "phone-kit-host.exe";
        let trusted_web = phone && rel.contains("/scripts/phone_kit/sdk/") && k.ends_with(".js");
        if (install::has_extension(file, install::PROGRAMS) && !trusted_helper && !trusted_web)
            || install::has_extension(
                file,
                &[
                    "sh", "py", "zip", "7z", "rar", "jar", "hta", "url", "sys", "vbe", "wsf",
                    "cpl", "msix", "chm", "com", "pif", "jse", "cmd", "scf",
                ],
            )
        {
            skipped.push(file.to_owned());
            continue;
        }
        if install::is_engine_file(file) && k != "vise_core.dll" {
            skipped.push(file.into());
            continue;
        }
        if payload.as_ref().is_some_and(|f| !filekey(rel).starts_with(f)) {
            beside.push(file.to_owned());
            continue;
        }
        if patches.take(item)? {
            continue;
        }
        let bin = install::has_extension(file, &["dll", "asi"]);
        if bin {
            if let Err(f) = pe::inspect(&item.from)? {
                bail!("{file}: {}", f.code())
            }
        }
        let idx = dirs.iter().enumerate().position(|(i, v)| {
            let lower = v.to_ascii_lowercase();
            matches!(lower.as_str(), "mods" | "plugins" | "scripts" | "profiles")
                || (lower == "packages" && i + 3 <= dirs.len() && {
                    let mut key = dirs[..=i + 1]
                        .iter()
                        .map(|s| s.to_ascii_lowercase())
                        .collect::<Vec<_>>()
                        .join("/");
                    key.push('/');
                    vise_packages.contains(&key)
                })
        });
        let short = rel.strip_prefix(&shallow).unwrap_or(rel);
        // Installation instructions beside the mod. Inside a folder of its own,
        // a mod may mean something else by the name.
        if idx.is_none()
            && !short.contains('/')
            && matches!(k.as_str(), "install.txt" | "installation.txt")
        {
            continue;
        }
        let detected = (k.ends_with(".asi") || config_file(file))
            && rel
                .rsplit_once('.')
                .is_some_and(|(stem, _)| vise_entries.contains(&filekey(stem)))
            && idx.is_none_or(|i| dirs[i].eq_ignore_ascii_case("mods") && i + 2 == dirs.len());
        let private = mapped && bundle::private(&filekey(rel)).is_some();
        let mut dest = if private {
            rel.to_owned()
        } else if trusted_helper {
            "plugins/PhoneKit/phone-kit-host.exe".to_owned()
        } else if matches!(
            k.as_str(),
            "vise_core.dll" | "vicehook.dll" | "vise.ini" | "vicehook.ini"
        ) || (vise && k == "xinput1_4.dll")
        {
            file.into()
        } else if k == "xinput1_4.dll" {
            skipped.push(file.into());
            continue;
        } else if detected {
            if k.ends_with(".asi") {
                notes.push(format!("Detected VISE plugin {file}."));
            }
            format!("plugins/{file}")
        } else if let Some(i) = idx {
            let folder = dirs[i].to_ascii_lowercase();
            if folder == "profiles" && (!vise || !k.ends_with(".json")) {
                continue;
            }
            format!("{folder}/{}", dirs[i + 1..].join("/"))
        } else if let Some(dest) = companions.destination(rel).filter(|_| !bin) {
            dest
        } else if k.ends_with(".luau") || k.ends_with(".lua") {
            format!("scripts/{short}")
        } else if bin {
            let is_plugin = metadata(root, file).is_some_and(|(id, _)| {
                matches!(
                    id.as_str(),
                    "pandamart"
                        | "wallpapers"
                        | "extended-shops"
                        | "vicenet"
                        | "phone-kit"
                        | "exchange"
                        | "silkpath"
                )
            });
            format!("{}/{file}", if is_plugin { "plugins" } else { "mods" })
        } else if has_luau && !has_mod {
            // Text above the folder the scripts are in is about the release.
            let folder = &rel[..rel.len() - file.len()];
            if k.ends_with(".txt") && shallow.len() > folder.len() && shallow.starts_with(folder) {
                continue;
            }
            format!("scripts/{short}")
        } else {
            format!("mods/{short}")
        };
        if k.ends_with(".dxbc") {
            let stem = k.trim_end_matches(".dxbc");
            ensure!(
                stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit()),
                "Shader names must be 16 hexadecimal digits"
            );
            if !dest.starts_with("mods/compat/") {
                let module = items
                    .iter()
                    .find(|f| install::has_extension(&f.rel, &["asi", "dll"]))
                    .map(|f| install::file_part(&f.rel))
                    .context(
                        "Supply an ASI/DLL with loose shaders or use mods/compat/<id>/shaders",
                    )?;
                dest = format!("mods/compat/{module}/shaders/{file}");
            }
            shader_id = dest.split('/').nth(2).map(str::to_owned);
        }
        if dest.starts_with("mods/compat/") {
            shader_id = dest.split('/').nth(2).map(str::to_owned);
        }
        if entrypoint(&dest) || matches!(k.as_str(), "vicehook.dll" | "vise_core.dll") {
            entries.push(file)
        }
        let mut targets = vec![dest.clone()];
        if (private
            || dest.starts_with("scripts/")
            || dest.starts_with("plugins/")
            || dest.starts_with("profiles/")
            || dest.starts_with("packages/")
            || matches!(
                k.as_str(),
                "vise_core.dll" | "vicehook.dll" | "vise.ini" | "vicehook.ini" | "xinput1_4.dll"
            ))
            && (root.join("native/vise_core.dll").is_file() || vise || kind == "vicehook")
        {
            targets.push(format!("native/{dest}"));
        }
        for target in targets {
            policy(&target)?;
            check(root, &target)?;
            ensure!(names.insert(filekey(&target)), "Repeated path {target}");
            data.push((target, &item.from));
        }
    }
    patches.convert(game, temps)?;
    entries.sort_by_key(|f| {
        (
            shared_runtime(f),
            metadata(root, f).is_none(),
            !f.ends_with(".asi"),
            f.len(),
        )
    });
    // A runtime DLL names the package only when the package is nothing but those.
    let runtime_only = data
        .iter()
        .all(|(rel, _)| shared_runtime(install::file_part(rel)));
    let entry = entries
        .first()
        .copied()
        .filter(|f| !shared_runtime(f))
        .or(shader_id.as_deref())
        .or_else(|| entries.first().copied().filter(|_| runtime_only));
    let (mut id, mut title) = if let Some(entry) = entry {
        identity(root, entry)
    } else {
        // A VISE asset pack needs no script or ASI. Only import its data files.
        // One that brings runtime DLLs has scripts further down, and keeps all.
        if entries.is_empty() {
            data.retain(|(rel, _)| assets::recognized(rel));
        }
        ensure!(
            !data.is_empty() || !patches.staged.is_empty(),
            "{label} has no supported plugin, script, shader profile or VISE assets{}",
            patches.why_not()
        );
        let name = Path::new(label)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(label);
        let key = hex::encode(Sha256::digest(filekey(name).as_bytes()));
        let prefix = if !entries.is_empty() {
            "pack"
        } else if data.is_empty() {
            "patch"
        } else {
            "vise-assets"
        };
        (format!("{prefix}-{}", &key[..16]), name.to_owned())
    };
    if vise
        && entries
            .iter()
            .any(|s| s.eq_ignore_ascii_case("vise-luau.asi"))
    {
        id = "vise".into();
        title = "VISE Runner".into();
    }
    if let Some(r) = release {
        id = r.id.clone();
        title = r.name.clone();
    }
    for (target, from) in patches.destinations(root, &id) {
        policy(&target)?;
        check(root, &target)?;
        ensure!(names.insert(filekey(&target)), "Repeated path {target}");
        data.push((target, from));
    }
    notes.extend(patches.note(items));
    if !skipped.is_empty() {
        notes.push(format!(
            "Skipped {} unsupported files: {}",
            skipped.len(),
            skipped.into_iter().take(5).collect::<Vec<_>>().join(", ")
        ))
    }
    if !beside.is_empty() {
        notes.push(format!(
            "Left out {} release files outside bin: {}",
            beside.len(),
            beside.into_iter().take(5).collect::<Vec<_>>().join(", ")
        ))
    }
    let mut files = Files::new();
    for (dest, from) in data {
        let hash = match preview.as_deref_mut() {
            Some(sources) => {
                sources.insert(dest.clone(), from.clone());
                digest(from)?
            }
            None => remember(root, from)?,
        };
        files.insert(dest, hash);
    }
    bundle::validate_owners(&files)?;
    let defaults = files
        .iter()
        .filter(|(rel, _)| install::has_extension(rel, &["ini"]))
        .map(|(rel, h)| (rel.clone(), h.clone()))
        .collect();
    Ok(Package {
        id,
        title,
        version: release
            .map(|r| r.version.clone())
            .unwrap_or_else(|| label.to_owned()),
        enabled: true,
        manual: false,
        files,
        defaults,
        shared: Files::new(),
    })
}
/// Carries the settings of `prev` over to its update `p`. An `.ini` the update
/// ships too gets the player's values put into the new file; those are noted in
/// `merged`. Every other settings file stays as the player has it.
fn keep_settings(root: &Path, prev: &Package, p: &mut Package, merged: &mut Set<String>) -> Result<()> {
    for (rel, h) in prev.files.iter().filter(|(rel, _)| config_file(rel)) {
        let existing = check(root, rel)?;
        let theirs = if existing.is_file() {
            remember(root, &existing)?
        } else {
            h.clone()
        };
        let shipped = p.files.keys().find(|k| install::same(k, rel)).cloned();
        if let Some(shipped) = shipped {
            let new = fs::read(blob(root, &p.files[&shipped])?)?;
            p.files.remove(&shipped);
            if install::has_extension(rel, &["ini"]) && !theirs.is_empty() {
                let base = match prev.defaults.iter().find(|(k, _)| install::same(k, rel)) {
                    Some((_, h)) => Some(fs::read(blob(root, h)?)?),
                    None => None,
                };
                let user = fs::read(blob(root, &theirs)?)?;
                if let Some(bytes) = ini::merge(base.as_deref(), &user, &new) {
                    let mut tmp = tempfile::NamedTempFile::new()?;
                    tmp.write_all(&bytes)?;
                    p.files.insert(rel.clone(), remember(root, tmp.path())?);
                    merged.insert(filekey(rel));
                    continue;
                }
            }
        }
        p.files.insert(rel.clone(), theirs);
    }
    Ok(())
}
/// Sorts what was picked into packages, without placing anything.
fn stage(
    root: &Path,
    sources: &[PathBuf],
    release: Option<&Release>,
    notes: &mut Vec<String>,
    mut preview: Option<&mut Map<String, PathBuf>>,
    // Unpacked archives, which `preview` points into.
    temps: &mut Vec<tempfile::TempDir>,
    game: Option<&Path>,
) -> Result<Vec<Package>> {
    ensure!(!sources.is_empty(), "Choose a package");
    let mut budget = install::LIMITS;
    let mut loose = Vec::new();
    let mut batch = Vec::new();
    for source in sources {
        let label = source
            .file_name()
            .and_then(|x| x.to_str())
            .context("Filename")?;
        let (mut items, tmp) = inputs(source, &mut budget)?;
        let verified = if release.is_none() && tmp.is_some() {
            let h = digest(source)?;
            builtins().into_iter().find(|r| r.sha256 == h)
        } else {
            None
        };
        if tmp.is_none() && !source.is_dir() {
            loose.extend(items);
            continue;
        }
        let noted = notes.len();
        // Folder imports and archives must select the same payload.
        items.retain(|i| {
            !install::is_document(install::file_part(&i.rel)) && !install::is_clutter(&i.rel)
        });
        select_loader_variant(root, &mut items, notes)?;
        let loader_install = release
            .or(verified.as_ref())
            .is_some_and(|r| r.id == "vise");
        let mapped = !loader_install && bundle::select(root, &mut items, notes)?;
        batch.push(route(
            root,
            &items,
            mapped,
            label,
            release.or(verified.as_ref()),
            notes,
            preview.as_deref_mut(),
            game,
            temps,
        )?);
        temps.extend(tmp);
        // Releases by one author often leave the same files out, so say which
        // of the picked ones each note is about.
        if sources.len() > 1 {
            for note in &mut notes[noted..] {
                *note = format!("{label}: {note}");
            }
        }
    }
    if !loose.is_empty() {
        batch.push(route(
            root,
            &loose,
            false,
            install::file_part(&loose[0].rel),
            release,
            notes,
            preview.as_deref_mut(),
            game,
            temps,
        )?);
    }
    let mut ids = Set::new();
    for p in &batch {
        ensure!(ids.insert(&p.id), "Two versions of {}", p.title);
    }
    Ok(batch)
}
/// A DLL of a mod loader, which mods often bring along for those without it.
fn loader_dll(rel: &str) -> bool {
    let k = filekey(rel);
    matches!(
        k.strip_prefix("native/").unwrap_or(&k),
        "vicehook.dll" | "vise_core.dll" | "xinput1_4.dll"
    )
}
/// A runtime library that unrelated mods bring along, so its name says nothing
/// about which mod a package is.
fn shared_runtime(file: &str) -> bool {
    let k = file.to_ascii_lowercase();
    let Some(stem) = k.strip_suffix(".dll") else {
        return false;
    };
    matches!(stem, "ucrtbase" | "sqlite3" | "uikit" | "dxcompiler" | "dxil")
        || [
            "vcruntime140",
            "msvcp140",
            "python3",
            "libcrypto-",
            "libssl-",
            "libffi-",
            "zlib",
            "zstd",
            "sdl",
            "openal",
            "api-ms-win-",
        ]
        .iter()
        .any(|a| stem.starts_with(a))
}
/// Leaves out of `p` its copies of shared runtime DLLs that an enabled mod of the
/// library has at the same place, byte for byte. A package with nothing else
/// stays whole.
fn drop_shared(old: &Library, new: &Library, p: &mut Package, notes: &mut Vec<String>) {
    let had = old.packages.get(&p.id);
    let provided: Set<String> = p
        .files
        .iter()
        .filter(|(rel, h)| {
            shared_runtime(install::file_part(rel))
                && !had.is_some_and(|x| x.files.keys().any(|n| install::same(n, rel)))
                && new.packages.values().any(|o| {
                    o.id != p.id
                        && o.enabled
                        && !o.manual
                        && o.files
                            .iter()
                            .any(|(n, theirs)| install::same(n, rel) && theirs == *h)
                })
        })
        .map(|(rel, _)| rel.clone())
        .collect();
    let others = p
        .files
        .keys()
        .any(|r| !config_file(r) && !provided.contains(r));
    if provided.is_empty() || !others {
        return;
    }
    for rel in &provided {
        if let Some(h) = p.files.remove(rel) {
            p.shared.insert(rel.clone(), h);
        }
    }
    notes.push(format!(
        "Skipped {} shared runtime file(s) already provided by installed mods.",
        provided.len()
    ));
}
/// Leaves out of `p` its copies of loader DLLs that are there already: another
/// package's, Marketplace's, or a file in the folder. A loader's own package,
/// and one with nothing else to install, stay whole for `admit` to refuse.
fn drop_provided(
    root: &Path,
    old: &Library,
    new: &Library,
    claimed: &Map<String, String>,
    p: &mut Package,
    notes: &mut Vec<String>,
) -> Result<()> {
    if matches!(p.id.as_str(), "vise" | "vicehook")
        || p.files.keys().all(|r| loader_dll(r) || config_file(r))
    {
        return Ok(());
    }
    let had = old.packages.get(&p.id);
    let mut provided = Vec::new();
    for rel in p.files.keys().filter(|r| loader_dll(r)) {
        if had.is_some_and(|h| h.files.keys().any(|n| install::same(n, rel))) {
            continue;
        }
        let file = install::file_part(rel);
        let owner = new
            .packages
            .values()
            .filter(|o| o.id != p.id && o.files.keys().any(|n| install::same(n, rel)))
            .max_by_key(|o| o.enabled);
        let why = if let Some(title) = claimed.get(&filekey(rel)) {
            format!("{title} already provides it.")
        } else if let Some(o) = owner {
            let mut why = format!("{} already provides it.", o.title);
            if !o.enabled {
                why += &format!(" Turn {} on to use it.", o.title);
            }
            why
        } else if check(root, rel)?.is_file() {
            "the installation folder already has it.".into()
        } else {
            continue;
        };
        let note = format!("Skipped bundled {file} because {why}");
        if !notes.contains(&note) {
            notes.push(note);
        }
        provided.push(rel.clone());
    }
    for rel in provided {
        p.files.remove(&rel);
    }
    if let Some(vise) = new.packages.get("vise") {
        let vise_owned: Set<String> = vise.files.keys().map(|r| filekey(r)).collect();
        let kept = |rel: &str| {
            had.is_some_and(|h| h.files.keys().any(|n| install::same(n, rel)))
                || !vise_owned.contains(&filekey(rel))
        };
        let vise_dup: Vec<String> = p
            .files
            .keys()
            .filter(|r| !kept(r))
            .cloned()
            .collect();
        if !vise_dup.is_empty() {
            let had_entry = p.files.keys().any(|r| entrypoint(r));
            let keeps_entry = p.files.keys().any(|r| entrypoint(r) && kept(r));
            let keeps_other = p
                .files
                .keys()
                .any(|r| !loader_dll(r) && !config_file(r) && kept(r));
            if keeps_other && (!had_entry || keeps_entry) {
                for rel in &vise_dup {
                    p.files.remove(rel);
                    p.defaults.remove(rel);
                }
                let n = vise_dup.len();
                let mut note = if n == 1 {
                    format!(
                        "Skipped 1 bundled {} file because {} already provides it.",
                        vise.title, vise.title
                    )
                } else {
                    format!(
                        "Skipped {n} bundled {} files because {} already provides them.",
                        vise.title, vise.title
                    )
                };
                if !vise.enabled {
                    note += &format!(" Turn {} on to use them.", vise.title);
                }
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
    }
    Ok(())
}
/// Files an installed mod of the library hands over to the one being installed.
struct Taken {
    /// The owner as it was.
    owner: Package,
    /// As the owner names them.
    files: Vec<String>,
}
/// The other copy of a VISE asset, beside the launcher or beside Native.
fn counterpart(rel: &str) -> Option<String> {
    let bare = rel.strip_prefix("native/").unwrap_or(rel);
    if !assets::recognized(bare) {
        None
    } else if bare.len() == rel.len() {
        Some(format!("native/{rel}"))
    } else {
        Some(bare.into())
    }
}
/// Takes the files `p` wants away from the mods that have them. Manual mods,
/// Marketplace's files and the mods picked together with `p` keep theirs, for
/// `admit` to refuse. Both copies of a VISE asset change hands together.
fn take_over(
    old: &Library,
    new: &mut Library,
    claimed: &Map<String, String>,
    batch: &Set<String>,
    p: &mut Package,
) -> Vec<Taken> {
    let wanted: Vec<(String, String)> = p
        .files
        .iter()
        .flat_map(|(rel, h)| {
            std::iter::once(rel.clone())
                .chain(counterpart(rel))
                .map(move |r| (r, h.clone()))
        })
        .filter(|(rel, _)| !claimed.contains_key(&filekey(rel)))
        .collect();
    let owners: Vec<String> = new
        .packages
        .iter()
        .filter(|(id, o)| {
            **id != p.id && !o.manual && !batch.contains(*id) && old.packages.contains_key(*id)
        })
        .map(|(id, _)| id.clone())
        .collect();
    let mut mine: Set<String> = p.files.keys().map(|r| filekey(r)).collect();
    let mut all = Vec::new();
    for id in owners {
        let owner = new.packages[&id].clone();
        let theirs: Map<String, &String> = owner.files.keys().map(|r| (filekey(r), r)).collect();
        let mut files = Set::new();
        for (rel, h) in &wanted {
            if let Some(name) = theirs.get(&filekey(rel)) {
                files.insert((*name).clone());
                if mine.insert(filekey(rel)) {
                    p.files.insert(rel.clone(), h.clone());
                }
            }
        }
        if files.is_empty() {
            continue;
        }
        let files: Vec<_> = files.into_iter().collect();
        drop_files(new, &id, &files);
        all.push(Taken { owner, files });
    }
    all
}
/// Removes `files` from the package `id`. One with nothing left goes to the
/// older copies, as a removed one does.
fn drop_files(lib: &mut Library, id: &str, files: &[String]) {
    let Some(mut p) = lib.packages.remove(id) else {
        return;
    };
    let was = p.clone();
    let gone: Set<String> = files.iter().map(|r| filekey(r)).collect();
    p.files.retain(|rel, _| !gone.contains(&filekey(rel)));
    p.defaults.retain(|rel, _| !gone.contains(&filekey(rel)));
    if p.files.is_empty() {
        lib.broken.remove(id);
        lib.previous.insert(id.into(), was);
    } else {
        lib.packages.insert(id.into(), p);
    }
}
/// Whether the player changed the settings file `rel` of `owner`. Such a file
/// keeps its content when another mod takes it over.
fn edited(root: &Path, owner: &Package, rel: &str) -> Result<bool> {
    let path = check(root, rel)?;
    if !config_file(rel) || !path.is_file() {
        return Ok(false);
    }
    let shipped = owner.defaults.get(rel).or_else(|| owner.files.get(rel));
    Ok(shipped != Some(&digest(&path)?))
}
/// The files `p` would place where a file that no one has is already: those with
/// the same content, and those with another.
fn untracked(
    root: &Path,
    old: &Library,
    new: &Library,
    claimed: &Map<String, String>,
    taken: &Set<String>,
    p: &Package,
) -> Result<(Vec<String>, Vec<String>)> {
    let had = |o: &Package, rel: &str| o.files.keys().any(|n| install::same(n, rel));
    let (mut same, mut other) = (Vec::new(), Vec::new());
    for (key, (rel, h)) in placements(&Map::from([(p.id.clone(), p.clone())]))? {
        if claimed.contains_key(&key)
            || taken.contains(&key)
            || old.packages.get(&p.id).is_some_and(|x| had(x, &rel))
            || new.packages.values().any(|o| o.id != p.id && had(o, &rel))
        {
            continue;
        }
        let path = check(root, &rel)?;
        if !path.is_file() {
            continue;
        }
        if digest(&path)? == h {
            same.push(rel);
        } else {
            other.push(rel);
        }
    }
    Ok((same, other))
}
fn adopted_note(n: usize, title: &str) -> String {
    format!("{n} file(s) already in the folder match and become part of {title}.")
}
/// Why `p` may not take its place among `new`. `taken` are the files it was
/// given by other mods. With `replace`, files that no one has may be replaced.
fn admit(
    root: &Path,
    old: &Library,
    new: &Library,
    claimed: &Map<String, String>,
    taken: &Set<String>,
    p: &Package,
    replace: bool,
) -> Result<()> {
    if let Some(prev) = old.packages.get(&p.id) {
        let way = if prev.enabled {
            "Import it, or turn it off and remove it"
        } else {
            "Remove the original first"
        };
        ensure!(
            !prev.manual,
            "{} is installed manually. {way}. No files replaced.",
            p.title
        );
    }
    // Every file another package has, by owner, so that one line names each.
    let mut owned: Map<&str, Vec<&str>> = Map::new();
    for rel in p.files.keys() {
        if let Some(other) = new
            .packages
            .values()
            .find(|other| other.id != p.id && other.files.keys().any(|n| install::same(n, rel)))
        {
            owned.entry(&other.title).or_default().push(rel);
        }
    }
    let owned: Vec<_> = owned
        .into_iter()
        .map(|(title, files)| match files[..] {
            [rel] => format!("{rel} is already owned by {title}"),
            [rel, ..] => format!(
                "{rel} and {} more are already owned by {title}",
                files.len() - 1
            ),
            [] => unreachable!("an owner is listed with its files"),
        })
        .collect();
    ensure!(owned.is_empty(), "{}", owned.join("; "));
    for (rel, h) in &p.files {
        if let Some(title) = claimed.get(&filekey(rel)) {
            let had = old.packages.get(&p.id);
            ensure!(
                had.is_some_and(|h| h.files.keys().any(|n| install::same(n, rel))),
                "{rel} belongs to {title} from Marketplace. Remove it there first."
            );
        }
        if old.packages.get(&p.id).is_none() && !taken.contains(&filekey(rel)) {
            let path = check(root, rel)?;
            if path.exists() {
                ensure!(
                    path.is_file() && (replace || digest(&path)? == *h),
                    "Existing {rel} was left untouched. Resolve the duplicate first."
                );
            }
        }
    }
    Ok(())
}
pub(crate) fn add(
    root: &Path,
    sources: &[PathBuf],
    overwrite: bool,
    release: Option<&Release>,
) -> Result<install::Outcome> {
    add_for(root, sources, overwrite, release, None)
}

/// [`add`] with the folder of the game the package is for.
pub(crate) fn add_for(
    root: &Path,
    sources: &[PathBuf],
    overwrite: bool,
    release: Option<&Release>,
    game: Option<&Path>,
) -> Result<install::Outcome> {
    add_with_replace(root, sources, overwrite, release, false, game)
}

/// [`add_for`], where with `replace_owned` the player agreed that files of other
/// installed mods are replaced and become the new one's.
pub(crate) fn add_with_replace(
    root: &Path,
    sources: &[PathBuf],
    overwrite: bool,
    release: Option<&Release>,
    replace_owned: bool,
    game: Option<&Path>,
) -> Result<install::Outcome> {
    let _lock = lock(root)?;
    let old = current(root)?;
    let mut new = old.clone();
    let mut out = install::Outcome::default();
    let temps = &mut Vec::new();
    let batch = stage(root, sources, release, &mut out.notes, None, temps, game)?;
    let claimed = claimed(&installer::claims(root));
    let mut merged = Set::new();
    let ids: Set<String> = batch.iter().map(|p| p.id.clone()).collect();
    for mut p in batch {
        assets::mirror_incoming(root, &new, &mut p)?;
        if let Some(prev) = old.packages.get(&p.id) {
            if !prev.manual && !overwrite {
                out.conflicts.push(p.title.clone());
                continue;
            }
            if !prev.manual {
                p.enabled = prev.enabled;
                keep_settings(root, prev, &mut p, &mut merged)?;
                new.previous.insert(p.id.clone(), prev.clone());
            }
        } else if !new.previous.get(&p.id).is_some_and(|x| x.manual) {
            // (A removed manual mod may have no other copy, so it stays restorable.)
            new.previous.remove(&p.id);
        }
        drop_provided(root, &old, &new, &claimed, &mut p, &mut out.notes)?;
        drop_shared(&old, &new, &mut p, &mut out.notes);
        let mut taken = Set::new();
        if replace_owned {
            for t in take_over(&old, &mut new, &claimed, &ids, &mut p) {
                let title = &t.owner.title;
                let n = t.files.len();
                let s = if n == 1 { "" } else { "s" };
                out.notes
                    .push(format!("Replaced {n} file{s} previously owned by {title}."));
                if !new.packages.contains_key(&t.owner.id) {
                    out.notes.push(format!(
                        "{title} has no files left, so it was removed. Undo brings it back."
                    ));
                }
                for rel in &t.files {
                    taken.insert(filekey(rel));
                    if !config_file(rel) {
                        continue;
                    }
                    if edited(root, &t.owner, rel)? {
                        out.notes.push(format!("Kept your changed {rel}."));
                    } else {
                        merged.insert(filekey(rel));
                    }
                }
            }
        }
        admit(root, &old, &new, &claimed, &taken, &p, replace_owned)?;
        let (same, other) = untracked(root, &old, &new, &claimed, &taken, &p)?;
        if !same.is_empty() {
            out.notes.push(adopted_note(same.len(), &p.title));
        }
        if replace_owned && !other.is_empty() {
            out.notes.push(format!(
                "Replaced {} file(s) that were already in the folder. Undo brings them back.",
                other.len()
            ));
            merged.extend(other.iter().map(|r| filekey(r)));
        }
        // Installing again also puts back what was deleted.
        merged.extend(deleted(root, &p).iter().map(|r| filekey(r)));
        new.broken.remove(&p.id);
        out.installed.push(p.title.clone());
        new.last = p.id.clone();
        new.packages.insert(p.id.clone(), p);
    }
    if out.conflicts.is_empty() {
        let changed = apply(root, &old, &mut new, &merged, &mut out.notes)?;
        history::record(root, out.installed.join(", "), &old, &new, changed);
        gc::collect(root);
    } else {
        out.installed.clear()
    }
    Ok(out)
}

/// What installing would do. Nothing on disk changes.
#[derive(Debug, Default, Serialize)]
pub(crate) struct Preview {
    packages: Vec<PreviewPackage>,
    /// Warnings of the compatibility scan that the new files would bring.
    conflicts: Vec<String>,
    /// Why the install would be refused.
    blockers: Vec<String>,
    notes: Vec<String>,
    /// Files of other installed mods that would be replaced, if the player agrees.
    overlaps: Vec<String>,
}
#[derive(Debug, Serialize)]
struct PreviewPackage {
    title: String,
    version: String,
    /// The version it takes the place of.
    installed: Option<String>,
    enabled: bool,
    /// Each destination with `add`, `replace`, `merge`, `keep`, `same` or
    /// `remove`.
    files: Vec<(String, &'static str)>,
    missing: Vec<String>,
}
pub(crate) fn preview(root: &Path, sources: &[PathBuf]) -> Result<Preview> {
    preview_for(root, sources, None)
}

pub(crate) fn preview_for(root: &Path, sources: &[PathBuf], game: Option<&Path>) -> Result<Preview> {
    let old = current(root)?;
    let mut out = Preview::default();
    let mut from = Map::new();
    let mut temps = Vec::new();
    let batch = stage(
        root,
        sources,
        None,
        &mut out.notes,
        Some(&mut from),
        &mut temps,
        game,
    )?;
    let claimed = claimed(&installer::claims(root));
    let claims = installer::claims(root);
    let mut new = old.clone();
    let mut incoming = Map::new();
    let mut outgoing = Vec::new();
    let several = batch.len() > 1;
    let ids: Set<String> = batch.iter().map(|p| p.id.clone()).collect();
    for mut p in batch {
        let prev = old.packages.get(&p.id);
        if let Some(prev) = prev {
            p.enabled = prev.enabled;
        }
        assets::mirror_incoming(root, &new, &mut p)?;
        drop_provided(root, &old, &new, &claimed, &mut p, &mut out.notes)?;
        drop_shared(&old, &new, &mut p, &mut out.notes);
        let taken = take_over(&old, &mut new, &claimed, &ids, &mut p);
        let mut owners = Map::new();
        // Their places on disk, which `p` gets.
        let mut handed = Map::new();
        for t in &taken {
            let title = &t.owner.title;
            let first = &t.files[0];
            let line = match t.files.len() {
                1 => format!("{first} will replace a file from {title}"),
                n => format!("{first} and {} more will replace files from {title}", n - 1),
            };
            out.overlaps.push(if several {
                format!("{}: {line}", p.title)
            } else {
                line
            });
            if !new.packages.contains_key(&t.owner.id) {
                out.notes.push(format!(
                    "{title} will be removed, because all of its files are replaced."
                ));
            }
            let placed = placements(&Map::from([(t.owner.id.clone(), t.owner.clone())]))?;
            for rel in &t.files {
                let key = filekey(rel);
                owners.insert(key.clone(), &t.owner);
                if let Some(at) = placed.get(&key) {
                    handed.insert(key, at.clone());
                } else if !t.owner.enabled && assets::recognized(rel) {
                    // Left on disk by older launchers, as `apply` allows for.
                    let h = &t.owner.files[rel];
                    let path = check(root, rel)?;
                    if path.is_file() && digest(&path)? == *h {
                        handed.insert(key, (rel.clone(), h.clone()));
                    }
                }
            }
        }
        let keys_taken: Set<String> = owners.keys().cloned().collect();
        let refused = admit(root, &old, &new, &claimed, &keys_taken, &p, true).err();
        let (same, other) = untracked(root, &old, &new, &claimed, &keys_taken, &p)?;
        if !same.is_empty() {
            out.notes.push(adopted_note(same.len(), &p.title));
        }
        if refused.is_none() && !other.is_empty() {
            let line = match other.len() {
                1 => format!("{} will replace a file already in the folder", other[0]),
                n => format!(
                    "{} and {} more will replace files already in the folder",
                    other[0],
                    n - 1
                ),
            };
            out.overlaps.push(if several {
                format!("{}: {line}", p.title)
            } else {
                line
            });
        }
        let replaceable: Set<String> = other.iter().map(|r| filekey(r)).collect();
        let prev = prev.filter(|prev| !prev.manual);
        let mut files = Vec::new();
        for (rel, h) in &p.files {
            let path = check(root, rel)?;
            let actual = if path.is_file() {
                Some(digest(&path)?)
            } else {
                None
            };
            let had = prev.and_then(|prev| {
                prev.files
                    .iter()
                    .find(|(n, _)| install::same(n, rel))
                    .map(|(_, h)| h)
            });
            let action = match &actual {
                None => "add",
                // Listed as replaced even when the bytes match: it changes owner.
                Some(_) if owners.contains_key(&filekey(rel)) => {
                    if edited(root, owners[&filekey(rel)], rel)? {
                        out.notes.push(format!("Your changed {rel} will be kept."));
                        "keep"
                    } else {
                        "replace"
                    }
                }
                Some(a) if a == h => "same",
                Some(_) if had.is_some() && config_file(rel) => {
                    if install::has_extension(rel, &["ini"]) {
                        "merge"
                    } else {
                        "keep"
                    }
                }
                Some(_) => "replace",
            };
            files.push((rel.clone(), action));
            if !matches!(action, "same" | "merge" | "keep") && actual.as_ref() != Some(h) {
                // (A copy added by `take_over` comes from the same file.)
                if let Some(source) = from
                    .get(rel)
                    .or_else(|| counterpart(rel).and_then(|other| from.get(&other)))
                {
                    incoming.insert(rel.clone(), source.clone());
                }
            }
        }
        // What `apply` would refuse.
        let placed = |p: &Package| placements(&Map::from([(p.id.clone(), p.clone())]));
        let mut before = prev.map(placed).transpose()?.unwrap_or_default();
        before.extend(handed);
        let after = placed(&p)?;
        // (A disabled package's mods are not placed, so nothing loads them.)
        incoming.retain(|rel, _| !p.files.contains_key(rel) || after.contains_key(&filekey(rel)));
        let keys: Set<_> = match refused {
            None => before.keys().chain(after.keys()).collect(),
            Some(e) => {
                out.blockers.push(if several {
                    format!("{}: {e}", p.title)
                } else {
                    e.to_string()
                });
                Set::new()
            }
        };
        for key in keys {
            let (a, b) = (before.get(key), after.get(key));
            let rel = &a.or(b).context("No placement")?.0;
            let path = check(root, rel)?;
            let actual = if path.is_file() {
                digest(&path)?
            } else {
                String::new()
            };
            match a {
                _ if a == b => {}
                Some((_, h)) if !actual.is_empty() && *h != actual && !config_file(rel) => out.blockers.push(format!(
                    "{rel} changed outside Mod Manager. No files replaced."
                )),
                None if !actual.is_empty()
                    && !replaceable.contains(key)
                    && !b.is_some_and(|(_, h)| *h == actual && !claimed.contains_key(key)) =>
                {
                    out.blockers.push(format!(
                        "Existing file {rel} belongs to another installation. Kept in place."
                    ))
                }
                _ => {}
            }
        }
        for rel in prev.iter().flat_map(|prev| prev.files.keys()) {
            if !config_file(rel) && !p.files.keys().any(|n| install::same(n, rel)) {
                files.push((rel.clone(), "remove"));
                outgoing.push(rel.clone());
            }
        }
        out.packages.push(PreviewPackage {
            title: p.title.clone(),
            version: p.version.clone(),
            installed: prev.map(|prev| prev.version.clone()),
            enabled: p.enabled,
            files,
            missing: Vec::new(),
        });
        new.packages.insert(p.id.clone(), p);
    }
    let rules = catalog::rules(root);
    let present = present(root, new.packages.values(), &claims);
    let added = new
        .packages
        .values()
        .filter(|p| old.packages.get(&p.id) != Some(p));
    for p in added {
        if let Some(shown) = out.packages.iter_mut().find(|s| s.title == p.title) {
            shown.missing = needs(&rules, p, &present, |rel| {
                from.get(rel)
                    .is_some_and(|f| pe::vise_plugin(f).unwrap_or(false))
            });
        }
    }
    out.conflicts = new_warnings(root, &incoming, &outgoing)?;
    out.blockers.sort();
    out.blockers.dedup();
    Ok(out)
}
/// Whether `text` names `name` as a word of its own.
fn mentions(text: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    text.match_indices(name).any(|(at, _)| {
        let mut after = text[at + name.len()..].chars();
        let next = after.next();
        !text[..at].chars().next_back().is_some_and(part)
            && !next.is_some_and(part)
            // (A full stop ends a sentence; `name.dll` is another name.)
            && !(next == Some('.') && after.next().is_some_and(part))
    })
}
impl Overview {
    pub(super) fn has_package(&self, id: &str) -> bool {
        self.packages.iter().any(|p| p.id == id)
    }
    /// Puts each warning of the compatibility scan on the packages it names.
    pub(super) fn attribute(&mut self, root: &Path, warnings: &[String]) {
        let rules = catalog::rules(root);
        for p in &self.packages {
            let mut names: Set<String> = [p.id.clone(), p.title.clone()].into();
            let mut script = false;
            for rel in p.files.keys().filter(|rel| entrypoint(rel)) {
                let file = install::file_part(rel);
                names.insert(file.into());
                script |= install::has_extension(file, &["luau", "lua"]);
                if let Some((id, name)) = metadata(root, &filekey(file)) {
                    names.extend([id, name]);
                }
                // Enhanced Gore's pack is named after its module.
                if let Some((stem, _)) = file.rsplit_once('.') {
                    if catalog::rows(&rules).any(|r| r[2].eq_ignore_ascii_case(file)) {
                        names.insert(format!("{stem}.pack"));
                    }
                }
            }
            let names: Vec<_> = names.iter().map(|n| n.to_lowercase()).collect();
            let found: Vec<_> = warnings
                .iter()
                .filter(|w| {
                    let w = w.to_lowercase();
                    names.iter().any(|n| mentions(&w, n))
                        || script && w.starts_with("scripts detected without")
                })
                .cloned()
                .collect();
            if !found.is_empty() {
                self.warnings.insert(p.id.clone(), found);
            }
        }
    }
}
/// What compat::scan looks at, under a `mods`, `native/mods` or like folder.
fn scanned(rel: &str) -> bool {
    let k = filekey(rel);
    let s = k.strip_prefix("native/").unwrap_or(&k);
    entrypoint(&k)
        || s.starts_with("mods/compat/")
        || s.starts_with("mods/compat-auto-off/")
        || matches!(s, "vicehook.dll" | "vise_core.dll" | "enhancedgore.pack")
        || k == "modlibrary/rules.txt"
        || s.strip_prefix("mods/")
            .is_some_and(|f| !f.contains('/') && f.ends_with(".txt"))
}
/// The warnings of compat::scan that the new files would bring. They are tried
/// on a throwaway copy of what the scan reads.
fn new_warnings(
    root: &Path,
    incoming: &Map<String, PathBuf>,
    outgoing: &[String],
) -> Result<Vec<String>> {
    fn copy_tree(root: &Path, to: &Path, rel: &str) -> Result<()> {
        let path = check(root, rel)?;
        if path.is_dir() {
            for e in fs::read_dir(path)?.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    let child = format!("{rel}/{name}");
                    let folder = e.file_type()?.is_dir();
                    let k = filekey(&child);
                    // (Only the profile folders are read below their top.)
                    if !folder || k.contains("mods/compat") {
                        copy_tree(root, to, &child)?;
                    }
                }
            }
        } else if path.is_file() && scanned(rel) && path.metadata()?.len() < 128 * 1024 * 1024 {
            let target = to.join(rel);
            fs::create_dir_all(target.parent().context("No parent")?)?;
            fs::copy(path, target)?;
        }
        Ok(())
    }
    let shadow = tempfile::tempdir()?;
    let to = shadow.path();
    fs::create_dir_all(to.join("mods"))?;
    for base in ["", "native/"] {
        for name in [
            "mods",
            "plugins",
            "scripts",
            "vicehook.dll",
            "vise_core.dll",
            "EnhancedGore.pack",
        ] {
            // (A folder that cannot be copied only costs a prediction.)
            let _ = copy_tree(root, to, &format!("{base}{name}"));
        }
    }
    let _ = copy_tree(root, to, "ModLibrary/rules.txt");
    let before: Set<_> = compat::scan(&to.join("mods")).warnings.into_iter().collect();
    for rel in outgoing {
        let _ = fs::remove_file(to.join(rel));
    }
    for (rel, from) in incoming {
        if scanned(rel) {
            let target = to.join(rel);
            fs::create_dir_all(target.parent().context("No parent")?)?;
            fs::copy(from, target)?;
        }
    }
    Ok(compat::scan(&to.join("mods"))
        .warnings
        .into_iter()
        .filter(|w| !before.contains(w))
        .collect())
}
/// The file names that are there for mods to load, in lower case.
fn present<'a>(
    root: &Path,
    packages: impl Iterator<Item = &'a Package>,
    claims: &[installer::Claim],
) -> Set<String> {
    let mut present = Set::new();
    for p in packages.filter(|p| p.enabled) {
        for f in p.files.keys() {
            let name = filekey(install::file_part(f));
            if entrypoint(f) || matches!(name.as_str(), "vicehook.dll" | "vise_core.dll") {
                present.insert(name);
            }
        }
    }
    for claim in claims.iter().filter(|c| c.enabled) {
        present.extend(
            claim
                .files
                .iter()
                .filter(|f| entrypoint(f))
                .map(|f| filekey(install::file_part(f))),
        );
    }
    for base in [root.to_owned(), root.join("native")] {
        for name in ["vicehook.dll", "vise_core.dll"] {
            if base.join(name).is_file() {
                present.insert(name.into());
            }
        }
    }
    present
}
/// What `p` needs and is not there.
fn needs(
    rules: &str,
    p: &Package,
    present: &Set<String>,
    vise_plugin: impl Fn(&str) -> bool,
) -> Vec<String> {
    // What each catalogued file needs, looked up once per file of the package.
    let mut catalogued = Map::new();
    for row in catalog::rows(rules) {
        for name in row[2].split(',') {
            catalogued.entry(name).or_insert(row[3]);
        }
    }
    let mut needed = Set::new();
    if p.id == "vicenet" && !present.contains("vicenet.asi") {
        needed.insert("vicenet.asi");
    }
    if p.id == "fastermp" {
        needed.extend(["sixm_host.dll", "sixm.dll"]);
    }
    if p.id == "vi-emotes" {
        needed.insert("vi-emotes-pose.asi");
    }
    if p.id == "phone-kit" {
        needed.insert("phone-kit.asi");
    }
    for path in p.files.keys() {
        let name = install::file_part(path).to_ascii_lowercase();
        if (path.starts_with("plugins/")
            || (path.starts_with("packages/") && path.contains("/plugins/")))
            && name.ends_with(".asi")
            && !present.contains("vise_core.dll")
            && p.enabled
            && vise_plugin(path)
        {
            needed.insert("vise_core.dll");
        }
        if name.ends_with(".luau") {
            needed.extend(["vise_core.dll", "vise-luau.asi"]);
        }
        if let Some(reqs) = catalogued.get(name.as_str()) {
            for req in reqs.split(',').filter(|s| !s.is_empty()) {
                if req == "hook" {
                    if !present.contains("vise_core.dll") {
                        needed.insert("vicehook.dll");
                    }
                } else {
                    needed.insert(req);
                }
            }
        }
    }
    needed
        .into_iter()
        .filter(|n| !present.contains(*n))
        .map(str::to_owned)
        .collect()
}
pub(crate) fn overview(dir: &Path) -> Overview {
    match describe(dir) {
        Ok(view) => view,
        Err(e) => Overview {
            error: format!("{e:#}"),
            ..Default::default()
        },
    }
}
/// `overview` for the Mods page, which shows one package: only `id` is checked
/// against the disk and keeps its files. The others stay for the enabled count
/// and `gone`.
pub(crate) fn page_overview(dir: &Path, id: &str) -> Overview {
    match describe_only(dir, Some(id)) {
        Ok(mut view) => {
            view.catalog.clear();
            view
        }
        Err(e) => Overview {
            error: format!("{e:#}"),
            ..Default::default()
        },
    }
}
fn describe(dir: &Path) -> Result<Overview> {
    describe_only(dir, None)
}
fn describe_only(dir: &Path, only: Option<&str>) -> Result<Overview> {
    let root = root_of(dir)?;
    let l = current(root)?;
    let mut v = Overview {
        packages: l.packages.values().cloned().collect(),
        last: l.last.clone(),
        rollback: l.previous.keys().cloned().collect(),
        presets: l.presets.keys().cloned().collect(),
        active: l.active.clone(),
        safe: l.safe,
        crashed: l.crashed,
        good: l.good.is_some(),
        feed: l.feed.clone(),
        key: l.key.clone(),
        serial: l.serial,
        releases: releases(&l),
        ignored: l.ignored.clone(),
        broken: l.broken.clone(),
        undo: history::latest(root),
        ..Default::default()
    };
    if check(root, PENDING)?.exists() {
        v.error = "An interrupted installation needs recovery.".into();
    }
    v.packages.sort_by_key(|p| p.title.to_lowercase());
    let claims = installer::claims(root);
    let present = present(root, v.packages.iter(), &claims);
    for claim in claims {
        v.marketplace.push(MarketMod {
            title: claim.title,
            version: claim.version,
            enabled: claim.enabled,
        });
    }
    if present.contains("vise_core.dll") {
        v.hosts.push("vise".into())
    }
    if present.contains("vicehook.dll") {
        v.hosts.push("vicehook".into())
    }
    let rules = catalog::rules(root);
    for row in catalog::rows(&rules) {
        v.catalog
            .push((row[0].into(), row[1].into(), row[2].into()));
    }
    for p in &mut v.packages {
        if only.is_some_and(|id| id != p.id) {
            if p.enabled && gone(root, p) {
                v.gone.insert(p.id.clone());
            }
            p.files.clear();
            p.defaults.clear();
            p.shared.clear();
            continue;
        }
        if p.enabled {
            // (A missing settings file is one the mod writes again.)
            let mut lost = deleted(root, p);
            lost.retain(|rel| !config_file(rel));
            if gone(root, p) {
                v.gone.insert(p.id.clone());
            }
            if !lost.is_empty() {
                v.deleted.insert(p.id.clone(), lost);
            }
            if !p.manual {
                let mut changed = Vec::new();
                for (rel, h) in &p.files {
                    if config_file(rel) || h.is_empty() {
                        continue;
                    }
                    let Ok(path) = check(root, rel) else {
                        continue;
                    };
                    if path.is_file() && digest(&path).is_ok_and(|d| d != *h) {
                        changed.push(rel.clone());
                    }
                }
                if !changed.is_empty() {
                    v.modified.insert(p.id.clone(), changed);
                }
            }
        }
        // (Settings that cannot be read only lose the button.)
        if !p.manual
            && let Ok(files) = settings::files(root, p)
            && !files.is_empty()
        {
            v.configurable.insert(p.id.clone());
            if settings::off_inside(&files) {
                v.off_inside.insert(p.id.clone());
            }
        }
        let missing = needs(&rules, p, &present, |rel| {
            check(root, rel)
                .ok()
                .is_some_and(|f| pe::vise_plugin(&f).unwrap_or(false))
        });
        if !missing.is_empty() {
            v.missing.insert(p.id.clone(), missing);
        }
        // Object hashes stay on disk.
        p.files
            .retain(|rel, _| entrypoint(rel) || !rel.contains('/'));
        p.defaults.clear();
        p.shared.clear();
        for h in p.files.values_mut() {
            h.clear()
        }
    }
    Ok(v)
}
fn fetch(url: &str, max: u64) -> Result<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(90))
        .user_agent("Tequila-Manager/2")
        .build()?;
    let mut data = vec![];
    client
        .get(url)
        .send()?
        .error_for_status()?
        .take(max + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, "Download exceeds limit");
    Ok(data)
}
#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Feed {
    serial: u64,
    rules: String,
    #[serde(default)]
    releases: Vec<Release>,
}
fn verify(bytes: &[u8], key: &str, last: u64) -> Result<Feed> {
    let e: Envelope = serde_json::from_slice(bytes)?;
    let public = hex::decode(key)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
        .verify(e.payload.as_bytes(), &hex::decode(e.signature)?)
        .map_err(|_| anyhow::anyhow!("Catalog signature mismatch"))?;
    let feed: Feed = serde_json::from_str(&e.payload)?;
    ensure!(feed.serial > last, "No newer signed revision");
    ensure!(
        catalog::checked_rules(&feed.rules),
        "Invalid catalog entries"
    );
    let mut ids = Set::new();
    for r in &feed.releases {
        ensure!(
            larp_modman::compat::safe_name(&r.id)
                && ids.insert(&r.id)
                && url::Url::parse(&r.url).is_ok_and(|u| u.scheme() == "https"
                    && u.host_str().is_some()
                    && u.username().is_empty()
                    && u.password().is_none())
                && hex::decode(&r.sha256)?.len() == 32,
            "Invalid release"
        );
    }
    Ok(feed)
}
fn update(root: &Path, lib: &mut Library, url: &str, key: &str) -> Result<()> {
    ensure!(
        lib.key.is_empty() || lib.key == key,
        "Public key differs from the pinned publisher"
    );
    let feed = verify(&fetch(url, 1024 * 1024)?, key, lib.serial)?;
    let path = check(root, "ModLibrary/rules.txt")?;
    let prev = fs::read(&path).ok();
    atomic(&path, |f| {
        f.write_all(feed.rules.as_bytes())?;
        Ok(())
    })?;
    lib.key = key.into();
    lib.feed = url.into();
    lib.serial = feed.serial;
    lib.releases = feed.releases;
    if !catalog::rules(root).ends_with(&feed.rules) || save(root, STATE, lib).is_err() {
        if let Some(bytes) = prev {
            atomic(&path, |f| {
                f.write_all(&bytes)?;
                Ok(())
            })?
        } else {
            fs::remove_file(path)?
        }
        bail!("Could not activate this catalog. Check duplicate aliases or permissions.")
    }
    Ok(())
}
fn download(root: &Path, id: &str) -> Result<install::Outcome> {
    let l = read(root)?;
    let r = releases(&l)
        .into_iter()
        .find(|r| r.id == id)
        .context("Unknown release")?;
    let raw = fetch(&r.url, 128 * 1024 * 1024)?;
    ensure!(
        hex::encode(Sha256::digest(&raw)).eq_ignore_ascii_case(&r.sha256),
        "Release digest mismatch"
    );
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("release.zip");
    fs::write(&file, raw)?;
    add(root, &[file], true, Some(&r))
}
fn mode(lib: &mut Library, name: &str) -> Result<()> {
    if name == "Vanilla" {
        lib.active = name.into();
        return Ok(());
    }
    let selected = lib.presets.get(name);
    ensure!(
        selected.is_some() || matches!(name, "Story" | "Multiplayer" | "Custom"),
        "Unknown collection"
    );
    for p in lib.packages.values_mut() {
        p.enabled = selected.map_or_else(
            || match name {
                "Story" => p.id != "fastermp",
                "Multiplayer" => matches!(
                    p.id.as_str(),
                    "fastermp" | "native_input.dll" | "jf-input" | "truekeys"
                ),
                _ => p.enabled,
            },
            |s| s.contains(&p.id),
        );
    }
    lib.active = name.into();
    Ok(())
}
pub(crate) fn action(root: &Path, op: &str, id: &str, value: &str) -> Result<Vec<String>> {
    let _lock = lock(root)?;
    if op == "discard_journal" {
        return discard_journal(root);
    }
    let old = current(root)?;
    let mut next = old.clone();
    let mut notes = Vec::new();
    // Settings files to be written over what is there.
    let mut merged = Set::new();
    match op {
        "ini" => merged = settings::edit(root, &mut next, id, value)?,
        "adopt" => {
            import_existing(root, &mut next, id)?;
            for p in next
                .packages
                .values()
                .filter(|p| old.packages.get(&p.id).is_some_and(|x| x.manual) && !p.manual)
            {
                for (rel, h) in &p.files {
                    ensure!(
                        digest(&check(root, rel)?)? == *h,
                        "Change during import of {rel}"
                    );
                }
            }
            placements(&next.packages)?;
            save(root, STATE, &next)?;
            // Undoing an older change would silently give up the import.
            history::clear(root);
            return Ok(vec!["Imported in place. No live files moved.".into()]);
        }
        "recover" => return Ok(vec!["Library checked".into()]),
        "tidy" if bisect_active(root) => {
            note_bisect();
            return Ok(notes);
        }
        "tidy" => return heal(root, false),
        "repair" => ensure!(
            next.packages.get(id).is_some_and(|p| p.enabled && !p.manual),
            "Not installed"
        ),
        "sync" => {
            let p = next
                .packages
                .get_mut(id)
                .filter(|p| p.enabled && !p.manual)
                .context("Not installed")?;
            let mut synced = 0usize;
            for (rel, h) in &mut p.files {
                if config_file(rel) || h.is_empty() {
                    continue;
                }
                let path = check(root, rel)?;
                if path.is_file() {
                    let actual = digest(&path)?;
                    if actual != *h {
                        *h = remember(root, &path)?;
                        synced += 1;
                    }
                }
            }
            if synced > 0 {
                let title = p.title.clone();
                save(root, STATE, &next)?;
                history::record(
                    root,
                    format!("Accept changes: {title}"),
                    &old,
                    &next,
                    (Files::new(), Files::new()),
                );
                gc::collect(root);
                notes.push(format!(
                    "Accepted external changes for {title} ({synced} file(s))."
                ));
            }
            return Ok(notes);
        }
        "undo" => return Ok(vec![format!("Undone: {}", history::undo(root)?)]),
        "ignore" => {
            // Only the list of dismissed warnings changes, so no file is looked at.
            let mut lib = read(root)?;
            if !lib.ignored.remove(id) {
                ensure!(id.len() < 1024 && lib.ignored.len() < 256, "Too many ignored warnings");
                lib.ignored.insert(id.into());
            }
            save(root, STATE, &lib)?;
            return Ok(notes);
        }
        "install" => {
            let out = download(root, id)?;
            notes.extend(out.notes);
            notes.extend(out.installed);
            return Ok(notes);
        }
        "feed" => {
            update(root, &mut next, id.trim(), value.trim())?;
            return Ok(vec!["Signed catalog updated".into()]);
        }
        "report" => {
            let view = describe(&root.join("mods"))?;
            let report = serde_json::json!({"manager":2,"view":view,"compatibility":compat::scan(&root.join("mods"))});
            save(root, "ModLibrary/diagnostics.json", &report)?;
            notes.push(
                "Saved ModLibrary/diagnostics.json. Review local details before sharing.".into(),
            );
            return Ok(notes);
        }
        "safe" => next.safe = !next.safe,
        // Unlike the toggle, this can never switch Safe mode back on.
        "safe_off" if !next.safe => return Ok(notes),
        "safe_off" => next.safe = false,
        "save" => {
            ensure!(
                larp_modman::compat::safe_name(id) && id != "Vanilla",
                "Choose a valid collection name"
            );
            next.presets.insert(
                id.into(),
                next.packages
                    .values()
                    .filter(|p| p.enabled)
                    .map(|p| p.id.clone())
                    .collect(),
            );
            next.active = id.into();
        }
        "preset" => {
            if next.active.is_empty() && !next.presets.contains_key("Custom") {
                next.presets.insert(
                    "Custom".into(),
                    old.packages
                        .values()
                        .filter(|p| p.enabled)
                        .map(|p| p.id.clone())
                        .collect(),
                );
            }
            mode(&mut next, id)?;
        }
        "good" => {
            let good = old.good.clone().context("No successful session yet")?;
            for (id, p) in &mut next.packages {
                if let Some(g) = good.get(id) {
                    // A package installed since in place of a manual mod stays.
                    if p.manual || g.manual {
                        p.enabled = g.enabled
                    } else {
                        *p = g.clone()
                    }
                } else {
                    p.enabled = false
                }
            }
            for (id, p) in &good {
                if !p.manual {
                    next.packages.entry(id.clone()).or_insert_with(|| p.clone());
                }
            }
            // A mod installed since may have taken files of a restored one,
            // which gets them back.
            let restored: Set<String> = good
                .keys()
                .filter_map(|id| next.packages.get(id))
                .filter(|p| !p.manual)
                .flat_map(|p| p.files.keys().map(|r| filekey(r)))
                .collect();
            let since: Vec<_> = next
                .packages
                .values()
                .filter(|p| !p.manual && !good.contains_key(&p.id))
                .map(|p| {
                    let files: Vec<String> = p
                        .files
                        .keys()
                        .filter(|r| restored.contains(&filekey(r)))
                        .cloned()
                        .collect();
                    (p.id.clone(), files)
                })
                .filter(|(_, files)| !files.is_empty())
                .collect();
            for (id, files) in since {
                drop_files(&mut next, &id, &files);
            }
            next.active = old.good_mode.clone();
            next.safe = false;
        }
        "last" | "toggle" => {
            let target = if op == "last" { old.last.as_str() } else { id };
            let p = next
                .packages
                .get_mut(target)
                .context("Package no longer available")?;
            p.enabled = op != "last" && !p.enabled;
            if next.active != "Vanilla" {
                next.active = String::new();
            }
        }
        "remove" => {
            let p = next.packages.remove(id).context("Not installed")?;
            // One that is on is a live file, placed by hand.
            ensure!(!p.manual || !p.enabled, "Turn this mod off before removing it");
            next.previous.insert(id.into(), p);
        }
        "rollback" => {
            let p = next.previous.remove(id).context("No older copy")?;
            if let Some(replaced) = next.packages.insert(id.into(), p) {
                next.previous.insert(id.into(), replaced);
            }
        }
        _ => bail!("Unknown operation"),
    }
    // Switching a package on, rolling it back or repairing it puts back the
    // files that were deleted.
    for p in next.packages.values().filter(|p| p.enabled) {
        if matches!(op, "repair" | "rollback") && p.id == id
            || !old.packages.get(&p.id).is_some_and(|o| o.enabled)
        {
            merged.extend(deleted(root, p).iter().map(|r| filekey(r)));
            next.broken.remove(&p.id);
        }
    }
    let changed = apply(root, &old, &mut next, &merged, &mut notes)?;
    let title = match op {
        "safe" | "safe_off" => "Safe mode".to_owned(),
        "good" => "Last good session".to_owned(),
        "last" => old.last.clone(),
        _ => id.to_owned(),
    };
    let title = old
        .packages
        .get(&title)
        .or_else(|| next.packages.get(&title))
        .map_or(title, |p| p.title.clone());
    history::record(root, title, &old, &next, changed);
    gc::collect(root);
    Ok(notes)
}
pub(crate) fn prepare(cmd: &mut std::process::Command, root: &Path) -> Result<()> {
    if !root.join("ModLibrary").exists() {
        // No library, so nothing is unfinished, bisected or in Safe mode.
        if !larp_modman::is_all_off(&root.join("mods")) && !larp_modman::env_off() {
            let _held = super::hold_changes();
            super::sync::before_play(root);
        }
        return Ok(());
    }
    let _held = super::hold_changes();
    // With no mods to load, neither a damaged library nor an unfinished change stops Play.
    let off = larp_modman::is_all_off(&root.join("mods")) || larp_modman::env_off();
    if off || !bisect_active(root) && read(root).is_ok_and(|l| l.safe || l.active == "Vanilla") {
        cmd.env("LARP_NO_MODS", "1");
        return Ok(());
    }
    ensure!(
        !check(root, PENDING)?.exists(),
        "Open Mods and recover the unfinished installation before playing"
    );
    // The bisector decides what this run loads and has files moved aside: neither turn mods off nor heal or backfill.
    if bisect_active(root) {
        note_bisect();
        return Ok(());
    }
    let _lock = lock(root)?;
    let mut l = read(root)?;
    release(&mut l, &claimed(&installer::claims(root)));
    if !heal(root, true)?.is_empty() {
        l = read(root)?;
        release(&mut l, &claimed(&installer::claims(root)));
    }
    // Backfill managed packages installed before Native asset support, or
    // before VISE itself. Never change the library from the read-only overview.
    let mut next = l.clone();
    // (Play has nowhere to show the notes about places that are taken.)
    let mut notes = Vec::new();
    let backfill = (|| -> Result<()> {
        if assets::mirror(root, &mut next, &mut notes)? {
            install::check_writable(&root.join("mods"))?;
            apply(root, &l, &mut next, &Set::new(), &mut notes)?;
            history::clear(root);
        }
        Ok(())
    })();
    if let Err(error) = backfill {
        eprintln!("launcher: the native copies were not added: {error:#}");
    }
    ensure!(
        !check(root, PENDING)?.exists(),
        "Open Mods and recover the unfinished installation before playing"
    );
    // Last, so that it mirrors what the library settled on.
    super::sync::before_play(root);
    Ok(())
}
/// For a program that only looks at the mods: leaves them out where [`prepare`] would, and changes nothing else.
pub(crate) fn leave_out(cmd: &mut std::process::Command, root: &Path) {
    if root.join("ModLibrary").exists() && read(root).is_ok_and(|l| l.safe || l.active == "Vanilla") {
        cmd.env("LARP_NO_MODS", "1");
    }
}
pub(crate) fn session(root: &Path, success: bool) -> Result<()> {
    let _held = super::hold_changes();
    // A bisect run is an experiment: it says nothing about the player's setup.
    if bisect_active(root) {
        note_bisect();
        return Ok(());
    }
    let dir = root.join("mods");
    install::check_writable(&dir)?;
    let _lock = lock(root)?;
    let mut lib = current(root)?;
    if lib.safe
        || lib.active == "Vanilla"
        || larp_modman::is_all_off(&dir)
        || larp_modman::env_off()
    {
        return Ok(());
    }
    lib.crashed = !success;
    if success {
        lib.good = Some(lib.packages.clone());
        lib.good_mode = lib.active.clone();
    }
    save(root, STATE, &lib)
}

fn import_existing(root: &Path, lib: &mut Library, id: &str) -> Result<()> {
    let claimed = claimed(&installer::claims(root));
    for p in lib
        .packages
        .values_mut()
        .filter(|p| p.manual && p.enabled && (id.is_empty() || p.id == id))
    {
        let owned: &[&str] = match &*p.id {
            "fight-club" => &["mods/FightClub"],
            "homestead" => &["mods/Homestead"],
            "outfitters" => &[
                "plugins/WardrobeStudio",
                "plugins/WardrobeStudio.ini",
                "plugins/wardrobe_locations.json",
            ],
            "vi-emotes" => &["scripts/vi_emotes", "plugins/vi-emotes-pose.ini"],
            "homeplus" => &["scripts/HomePlus"],
            "kerosene" => &["plugins/Kerosene"],
            "enhanced-gore" => &["plugins/EnhancedGore.ini"],
            "pandamart" => &[
                "plugins/pandamart.ini",
                "scripts/pandakea-icon.png",
                "scripts/pandamart-icon.png",
            ],
            "vi-radio" => &["plugins/vi_radio_state.json"],
            "vicenet" => &["scripts/vicenet_fonts", "scripts/vicenet_pics"],
            _ => &[],
        };
        for base in ["", "native/"] {
            for part in owned {
                let rel = format!("{base}{part}");
                let path = check(root, &rel)?;
                if path.is_file() {
                    p.files.insert(rel, String::new());
                } else if path.is_dir() {
                    let mut limit = install::LIMITS;
                    for i in install::walk(&path, &rel, &mut limit)? {
                        let name = format!("{rel}/{}", i.rel);
                        if policy(&name).is_ok()
                            && !install::has_extension(
                                &name,
                                &[
                                    "log", "tmp", "bak", "ps1", "cmd", "bat", "exe", "js", "dll",
                                    "asi",
                                ],
                            )
                        {
                            p.files.insert(name, String::new());
                        }
                    }
                }
            }
        }
        p.files.retain(|rel, _| !claimed.contains_key(&filekey(rel)));
        for (rel, h) in &mut p.files {
            policy(rel)?;
            *h = remember(root, &check(root, rel)?)?;
        }
        p.version = "Imported".into();
        p.manual = false;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(root: &Path, v: &str) -> PathBuf {
        let dir = root.join(v);
        fs::create_dir_all(dir.join("pack/bin/scripts")).unwrap();
        fs::create_dir_all(dir.join("pack/bin/plugins")).unwrap();
        fs::write(dir.join("pack/bin/scripts/example.luau"), v).unwrap();
        fs::write(
            dir.join("pack/bin/plugins/sample.asi"),
            pe::sample::dll(&[]),
        )
        .unwrap();
        fs::write(dir.join("pack/bin/plugins/sample.ini"), "preset").unwrap();
        fs::write(dir.join("pack/installer.cmd"), "skip").unwrap();
        dir
    }
    #[test]
    fn a_moved_entry_point_is_parked_not_deleted() -> Result<()> {
        for dir in ["disabled", ".disabled"] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            let p = Package {
                files: Map::from([("plugins/a.asi".to_owned(), String::new())]),
                ..Default::default()
            };
            assert!(gone(root, &p) && !parked(root, &p), "{dir}");
            fs::create_dir_all(root.join("plugins").join(dir))?;
            fs::write(root.join("plugins").join(dir).join("a.asi"), b"a")?;
            assert!(gone(root, &p) && parked(root, &p), "{dir}");
        }
        Ok(())
    }
    #[test]
    fn a_read_state_drops_disallowed_files_and_second_owners() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("plugins"))?;
        fs::write(root.join("plugins/a.asi"), b"a")?;
        let on_disk = digest(&root.join("plugins/a.asi"))?;
        let other = "0".repeat(64);
        let package = |id: &str, enabled: bool, files: &[(&str, &String)]| {
            let p = Package {
                id: id.into(),
                enabled,
                files: files
                    .iter()
                    .map(|(rel, h)| ((*rel).to_owned(), (*h).clone()))
                    .collect(),
                ..Default::default()
            };
            (id.to_owned(), p)
        };
        let bad = || {
            package(
                "bad",
                true,
                &[("plugins/.disabled/x.asi", &other), ("tequila.exe", &other)],
            )
        };
        let packages = Map::from([
            bad(),
            package(
                "first",
                true,
                &[("plugins/a.asi", &other), ("plugins/b.asi", &other)],
            ),
            package(
                "second",
                false,
                &[("plugins/a.asi", &on_disk), ("plugins/b.asi", &other)],
            ),
        ]);
        let state = Library {
            packages,
            previous: Map::from([bad()]),
            good: Some(Map::from([bad()])),
            ..Default::default()
        };
        save(root, STATE, &state)?;
        let lib = read(root)?;
        assert_eq!(lib.packages.len(), 2);
        let files = |id: &str| lib.packages[id].files.keys().cloned().collect::<Vec<_>>();
        assert_eq!(files("first"), ["plugins/b.asi"]);
        assert_eq!(files("second"), ["plugins/a.asi"]);
        assert!(lib.previous.is_empty() && lib.good.is_some_and(|g| g.is_empty()));
        Ok(())
    }
    #[test]
    fn listed_folders_answer_like_looking_up_each_file() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("scripts/a"))?;
        fs::write(root.join("scripts/a/here.luau"), b"")?;
        fs::write(root.join("vise.ini"), b"")?;
        let mut folders = Folders::new(root);
        for rel in [
            "scripts/a/here.luau",
            "scripts/a/HERE.luau",
            "scripts/a/gone.luau",
            "scripts/none/gone.luau",
            "vise.ini",
            "vicehook.ini",
        ] {
            assert_eq!(folders.absent(rel), absent(root, rel), "{rel}");
        }
        assert!(folders.absent("scripts/a/gone.luau"));
        assert!(!folders.absent("scripts/a/here.luau"));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn content_folders_linked_from_elsewhere_are_used() -> Result<()> {
        let t = tempfile::tempdir()?;
        let (root, shared) = (t.path().join("tequila"), t.path().join("shared"));
        for name in ["mods", "plugins", "scripts"] {
            install::junction(&root.join(name), &shared.join(name));
        }
        add(&root, &[sample(t.path(), "one")], false, None)?;
        let lib = read(&root)?;
        let files: Vec<_> = lib.packages[&lib.last].files.keys().cloned().collect();
        assert!(files.iter().any(|rel| rel.starts_with("scripts/")));
        assert!(files.iter().all(|rel| shared.join(rel).is_file()));
        assert_eq!(overview(&root.join("mods")).error, "");
        action(&root, "toggle", &lib.last, "")?;
        assert!(!shared.join("scripts/example.luau").exists());
        action(&root, "toggle", &lib.last, "")?;
        assert!(files.iter().all(|rel| shared.join(rel).is_file()));
        for name in ["mods", "plugins", "scripts"] {
            assert!(root.join(name).symlink_metadata()?.file_type().is_symlink());
        }
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn links_below_a_content_folder_or_into_the_game_are_refused() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path().join("tequila");
        let game = t.path().join("game");
        fs::create_dir_all(&game)?;
        fs::write(game.join(larp_modman::GAME_EXE), b"game")?;
        install::junction(
            &root.join("plugins").join("sub"),
            &t.path().join("elsewhere"),
        );
        install::junction(&root.join("scripts"), &game.join("scripts"));
        install::junction(&root.join("mods"), &t.path().join("gone"));
        fs::remove_dir(t.path().join("gone"))?;
        install::junction(&root.join("native"), &t.path().join("native"));
        for rel in [
            "plugins/sub/a.ini",
            "scripts/a.luau",
            "mods/a.asi",
            "native/mods/a.asi",
        ] {
            assert!(check(&root, rel).is_err(), "{rel}");
            assert!(install::installed_target(&root, rel).is_err(), "{rel}");
        }
        Ok(())
    }
    #[test]
    fn auto_vise_routes_by_export_and_keeps_settings() -> Result<()> {
        for prefix in ["", "release/", "release/mods/", "plugins/"] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            let src = root.join("sample");
            let at = src.join(prefix);
            fs::create_dir_all(&at)?;
            fs::create_dir_all(root.join("native"))?;
            fs::write(root.join("native/vise_core.dll"), b"")?;
            fs::write(at.join("Demo.ini"), "my settings")?;
            fs::write(at.join("Demo.ASI"), pe::sample::vise())?;
            if prefix.is_empty() {
                add(
                    root,
                    &[at.join("Demo.ini"), at.join("Demo.ASI")],
                    false,
                    None,
                )?;
            } else {
                add(root, &[src], false, None)?;
            }
            let lib = read(root)?;
            let p = &lib.packages["demo.asi"];
            assert_eq!(p.files.len(), 4);
            for dir in ["plugins", "native/plugins"] {
                assert_eq!(
                    fs::read(root.join(dir).join("Demo.ASI"))?,
                    pe::sample::vise()
                );
                assert_eq!(
                    fs::read_to_string(root.join(dir).join("Demo.ini"))?,
                    "my settings"
                );
            }
            assert!(!root.join("mods/Demo.ASI").exists());
            action(root, "toggle", "demo.asi", "")?;
            for dir in ["plugins", "native/plugins"] {
                assert!(!root.join(dir).join("Demo.ASI").exists());
            }
            action(root, "toggle", "demo.asi", "")?;
            assert_eq!(read(root)?.packages, lib.packages);
        }
        Ok(())
    }
    #[test]
    fn plain_asi_stays_classic_and_missing_vise_is_reported() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let classic = root.join("Plain.asi");
        fs::write(&classic, pe::sample::dll(&["vise_plugin_init"]))?;
        add(root, &[classic], false, None)?;
        assert!(root.join("mods/Plain.asi").is_file());
        let plugin = root.join("Future.asi");
        fs::write(&plugin, pe::sample::vise())?;
        add(root, &[plugin], false, None)?;
        assert!(root.join("plugins/Future.asi").is_file());
        let view = describe(&root.join("mods"))?;
        assert_eq!(view.missing["future.asi"], vec!["vise_core.dll"]);
        Ok(())
    }
    #[test]
    fn loader_variants_keep_one_complete_folder() -> Result<()> {
        for vise in [true, false] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            fs::create_dir_all(root.join("native"))?;
            fs::write(root.join("ViceHook.dll"), b"")?;
            if vise {
                fs::write(root.join("native/vise_core.dll"), b"")?;
            }
            let source = root.join("bundle");
            for (name, path) in [
                ("vise", "Release/ViSe/plugins"),
                ("hook", "Release/ViceHook"),
            ] {
                let sub = source.join(path);
                fs::create_dir_all(&sub)?;
                fs::write(sub.join("Demo.asi"), pe::sample::dll(&[]))?;
                fs::write(sub.join("Demo.ini"), name)?;
            }
            let out = add(root, &[source.clone()], false, None)?;
            assert_eq!(out.installed.len(), 1);
            let dir = if vise { "plugins" } else { "mods" };
            let ini = format!("{dir}/Demo.ini");
            let wanted = if vise { "vise" } else { "hook" };
            assert_eq!(fs::read_to_string(root.join(&ini))?, wanted);
            assert!(root.join(dir).join("Demo.asi").is_file());
            assert!(
                !root
                    .join(if vise {
                        "mods/Demo.asi"
                    } else {
                        "plugins/Demo.asi"
                    })
                    .exists()
            );
            if vise {
                assert_eq!(
                    fs::read_to_string(root.join("native/plugins/Demo.ini"))?,
                    wanted
                );
                assert!(root.join("native/plugins/Demo.asi").is_file());
            }
            fs::write(root.join(&ini), "custom")?;
            assert_eq!(
                add(root, &[source.clone()], false, None)?.conflicts.len(),
                1
            );
            add(root, &[source], true, None)?;
            assert_eq!(fs::read_to_string(root.join(ini))?, "custom");
        }
        Ok(())
    }
    #[test]
    fn zip_documents_do_not_collide_with_other_packages_or_existing_files() -> Result<()> {
        use std::io::Write;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("mods"))?;
        fs::write(root.join("mods/README.md"), b"keep")?;
        let archive = |name: &str, paths: &[&str]| -> Result<PathBuf> {
            let path = root.join(name);
            let mut zip = ZipWriter::new(fs::File::create(&path)?);
            for rel in paths {
                zip.start_file(*rel, SimpleFileOptions::default())?;
                zip.write_all(rel.as_bytes())?;
            }
            zip.finish()?;
            Ok(path)
        };
        let first = archive(
            "a.zip",
            &[
                "scripts/a.luau",
                "mods/README.md",
                "mods/readme.MD",
                "NOTES.markdown",
                "notes.MARKDOWN",
                "Read_Me.txt",
                "LICENSE.txt",
                "Thumbs.db",
                "thumbs.DB",
            ],
        )?;
        let second = archive("b.zip", &["scripts/b.luau", "mods/README.md"])?;
        let out = add(root, &[first, second], false, None)?;
        assert_eq!(out.installed.len(), 2);
        let installed = read(root)?;
        for p in installed.packages.values() {
            assert_eq!(p.files.len(), 1);
            assert!(p.files.keys().all(|rel| rel.ends_with(".luau")));
            action(root, "toggle", &p.id, "")?;
            action(root, "toggle", &p.id, "")?;
        }
        assert_eq!(fs::read(root.join("mods/README.md"))?, b"keep");
        for paths in [
            ["scripts/c.luau", "scripts/C.LUAU"],
            ["scripts/c.luau", "../README.md"],
            ["scripts/c.luau", "mods/../LICENSE.txt"],
        ] {
            let bad = archive("bad.zip", &paths)?;
            assert!(add(root, &[bad], false, None).is_err());
            assert!(!root.join("scripts/c.luau").exists());
        }
        Ok(())
    }

    #[test]
    fn variant_selection_does_not_hide_duplicates_or_guess_a_loader() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let package = root.join("source");
        for name in ["VISE", "ViceHook"] {
            fs::create_dir_all(package.join(name))?;
            fs::write(package.join(name).join("Demo.asi"), pe::sample::dll(&[]))?;
        }
        let shown = preview(root, std::slice::from_ref(&package))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.packages[0].files,
            [("plugins/Demo.asi".to_owned(), "add")]
        );
        assert!(shown
            .notes
            .iter()
            .any(|n| n.starts_with("Selected the VISE version because no loader")));
        assert!(!root.join(STATE).exists());
        fs::write(root.join("vise_core.dll"), b"")?;
        fs::rename(package.join("ViceHook"), package.join("Separate"))?;
        assert!(
            add(root, &[package], false, None)
                .unwrap_err()
                .to_string()
                .contains("Repeated path")
        );
        assert!(!root.join(STATE).exists());
        Ok(())
    }
    #[test]
    #[ignore]
    fn stage_archive() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("TQ_STAGE").context("test folder absent")?);
        let archive = PathBuf::from(std::env::var_os("TQ_ARCHIVE").context("archive absent")?);
        ensure!(
            root.ends_with("v2-staging")
                && !root.join("tequila.exe").exists()
                && !root.join(STATE).exists(),
            "Empty staging only"
        );
        let out = add(&root, &[archive], false, None)?;
        ensure!(
            out.installed.len() == 1 && out.conflicts.is_empty(),
            "Unexpected result"
        );
        let lib = read(&root)?;
        let p = &lib.packages[&lib.last];
        for (rel, h) in &p.files {
            assert_eq!(digest(&root.join(rel))?, *h);
            assert_eq!(digest(&blob(&root, h)?)?, *h);
        }
        println!("{:?} {:?} {:?}", out.installed, out.notes, p.files.keys());
        action(&root, "toggle", &lib.last, "")?;
        for rel in p.files.keys().filter(|r| entrypoint(r)) {
            assert!(!root.join(rel).exists());
        }
        action(&root, "toggle", &lib.last, "")?;
        assert_eq!(read(&root)?.packages, lib.packages);
        Ok(())
    }
    #[test]
    fn lifecycle() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let dir = root.join("mods");
        let a = sample(root, "v1");
        let b = sample(root, "v2");
        let r = add(root, &[a], false, None)?;
        assert_eq!(r.notes.len(), 1);
        let p = describe(&dir)?.packages.remove(0);
        assert!(!p.manual);
        let script = root.join("scripts/example.luau");
        let ini = root.join("plugins/sample.ini");
        fs::write(&ini, "edited")?;
        session(root, true)?;
        assert_eq!(add(root, &[b.clone()], false, None)?.conflicts.len(), 1);
        add(root, &[b], true, None)?;
        assert_eq!(fs::read_to_string(&script)?, "v2");
        assert_eq!(fs::read_to_string(&ini)?, "edited");
        action(root, "rollback", &p.id, "")?;
        assert_eq!(fs::read_to_string(&script)?, "v1");
        action(root, "toggle", &p.id, "")?;
        assert!(!script.exists());
        assert!(ini.exists());
        action(root, "good", "", "")?;
        assert!(script.exists());
        action(root, "remove", &p.id, "")?;
        assert!(!script.exists());
        assert!(!ini.exists());
        action(root, "rollback", &p.id, "")?;
        assert_eq!(fs::read_to_string(&ini)?, "edited");
        action(root, "preset", "Vanilla", "")?;
        let mut cmd = std::process::Command::new("unused");
        prepare(&mut cmd, root)?;
        assert!(cmd.get_envs().any(|(s, _)| s == "LARP_NO_MODS"));
        Ok(())
    }
    #[test]
    fn updates_merge_ini_into_both_placements() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("native"))?;
        fs::write(root.join("native/vise_core.dll"), b"")?;
        let pack = |v: &str, ini: &str| {
            let dir = sample(root, v);
            fs::write(dir.join("pack/bin/plugins/sample.ini"), ini).unwrap();
            dir
        };
        let first = "[a]\r\n; one\r\nsize=1\r\nrate=1\r\n";
        let second = "[a]\r\n; two\r\nsize=1\r\nrate=2\r\nnew=3\r\n";
        let third = "[a]\r\nsize=4\r\nrate=5\r\nnew=6\r\n";
        add(root, &[pack("v1", first)], false, None)?;
        let id = read(root)?.last;
        let inis = ["plugins/sample.ini", "native/plugins/sample.ini"];
        let all = |want: &str| {
            for rel in inis {
                assert_eq!(fs::read_to_string(root.join(rel)).unwrap(), want, "{rel}");
            }
        };
        for rel in inis {
            fs::write(root.join(rel), first.replace("size=1", "size=9"))?;
        }
        add(root, &[pack("v2", second)], true, None)?;
        let merged = second.replace("size=1", "size=9");
        all(&merged);
        // The next update compares with what v2 shipped, not with the merge.
        add(root, &[pack("v3", third)], true, None)?;
        all("[a]\r\nsize=9\r\nrate=5\r\nnew=6\r\n");
        // A disabled package leaves its settings on disk; they are merged too.
        action(root, "toggle", &id, "")?;
        add(root, &[pack("v4", second)], true, None)?;
        all(&merged);
        // Rolling a package back keeps the settings, as before.
        action(root, "rollback", &id, "")?;
        all(&merged);
        // A settings file that is no `.ini` stays as the player has it.
        for rel in inis {
            fs::write(root.join(rel), "free text")?;
        }
        add(root, &[pack("v5", third)], true, None)?;
        all("free text");
        Ok(())
    }
    #[test]
    fn preview_changes_nothing_and_says_what_would() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let a = sample(root, "v1");
        let b = sample(root, "v2");
        let first = preview(root, &[a.clone()])?;
        assert!(!root.join("ModLibrary").exists() && !root.join("scripts").exists());
        assert!(first.blockers.is_empty());
        let shown = &first.packages[0];
        assert!(shown.installed.is_none() && shown.files.iter().all(|f| f.1 == "add"));
        assert!(shown.missing.contains(&"vise_core.dll".to_owned()));
        assert!(first.conflicts.iter().any(|w| w.contains("vise-luau.asi")));
        add(root, &[a], false, None)?;
        fs::write(root.join("plugins/sample.ini"), "mine")?;
        let update = preview(root, &[b.clone()])?;
        let action = |rel: &str| update.packages[0].files.iter().find(|f| f.0 == rel).unwrap().1;
        assert_eq!(action("scripts/example.luau"), "replace");
        assert_eq!(action("plugins/sample.asi"), "same");
        assert_eq!(action("plugins/sample.ini"), "merge");
        assert!(update.blockers.is_empty() && update.conflicts.is_empty());
        fs::write(root.join("scripts/example.luau"), "edited by hand")?;
        assert!(preview(root, &[b.clone()])?.blockers[0].contains("changed outside"));
        assert!(add(root, &[b.clone()], true, None).is_err());
        // Deleted by hand: there is nothing to protect, so it installs again.
        fs::remove_file(root.join("scripts/example.luau"))?;
        let again = preview(root, &[b.clone()])?;
        assert!(again.blockers.is_empty());
        add(root, &[b], true, None)?;
        assert_eq!(fs::read_to_string(root.join("scripts/example.luau"))?, "v2");
        // A file in the way of a new package is a blocker, not a failure.
        let other = tempfile::tempdir()?;
        fs::create_dir_all(other.path().join("plugins"))?;
        fs::write(other.path().join("plugins/sample.ini"), "theirs")?;
        let shown = preview(other.path(), &[sample(root, "v3")])?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.overlaps,
            ["plugins/sample.ini will replace a file already in the folder"]
        );
        let error = add(other.path(), &[sample(root, "v3")], false, None).unwrap_err();
        assert!(error.to_string().contains("left untouched"), "{error}");
        Ok(())
    }
    #[test]
    fn warnings_go_to_the_rows_they_name_and_stay_ignored() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        for name in ["Demo.dll", "Other.dll"] {
            let file = root.join(name);
            fs::write(&file, pe::sample::dll(&[]))?;
            add(root, &[file], false, None)?;
        }
        let warnings = [
            "F5 requested by demo.dll and other.dll".to_owned(),
            "Demo.dll has copies of different sizes. Check root and native folders.".to_owned(),
            "MyDemo.dll is unrelated, and so is demo.dll.bak".to_owned(),
        ];
        let mut view = describe(&root.join("mods"))?;
        view.attribute(root, &warnings);
        assert_eq!(view.warnings["demo.dll"], warnings[..2]);
        assert_eq!(view.warnings["other.dll"], warnings[..1]);
        action(root, "ignore", &warnings[0], "")?;
        action(root, "toggle", "demo.dll", "")?;
        assert!(describe(&root.join("mods"))?.ignored.contains(&warnings[0]));
        action(root, "ignore", &warnings[0], "")?;
        assert!(describe(&root.join("mods"))?.ignored.is_empty());
        Ok(())
    }
    const SCRIPT: &str = "scripts/example.luau";
    const PLUGIN: &str = "plugins/sample.asi";
    /// One installed package of a plugin, a script and a settings file.
    fn installed(root: &Path) -> Result<String> {
        add(root, &[sample(root, "v1")], false, None)?;
        Ok(read(root)?.last)
    }
    fn play(root: &Path) -> Result<()> {
        prepare(&mut std::process::Command::new("unused"), root)
    }

    #[test]
    fn a_fully_deleted_package_is_removed_and_can_be_restored() -> Result<()> {
        for tidy in [false, true] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            let id = installed(root)?;
            fs::write(root.join("plugins/sample.ini"), "mine")?;
            fs::remove_dir_all(root.join("scripts"))?;
            fs::remove_file(root.join(PLUGIN))?;
            let before = fs::read(root.join(STATE))?;
            let view = describe(&root.join("mods"))?;
            assert!(view.gone.contains(&id) && view.deleted[&id].len() == 2);
            // Looking changes nothing.
            assert_eq!(fs::read(root.join(STATE))?, before);
            if tidy {
                assert_eq!(action(root, "tidy", "", "")?.len(), 1);
            } else {
                play(root)?;
            }
            let lib = read(root)?;
            assert!(lib.packages.is_empty() && lib.previous.contains_key(&id));
            assert!(!root.join("plugins/sample.ini").exists());
            assert!(history::latest(root).is_none());
            action(root, "rollback", &id, "")?;
            assert!(root.join(SCRIPT).is_file() && root.join(PLUGIN).is_file());
            assert_eq!(fs::read_to_string(root.join("plugins/sample.ini"))?, "mine");
        }
        Ok(())
    }

    #[test]
    fn a_partly_deleted_package_is_switched_off_for_play_and_restored() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let id = installed(root)?;
        fs::remove_file(root.join(PLUGIN))?;
        // Opening the page only forgets packages with nothing left.
        assert!(action(root, "tidy", "", "")?.is_empty());
        let view = describe(&root.join("mods"))?;
        assert!(!view.gone.contains(&id));
        assert_eq!(view.deleted[&id], [PLUGIN]);
        play(root)?;
        let lib = read(root)?;
        assert!(!lib.packages[&id].enabled && lib.broken.contains(&id));
        assert!(!root.join(SCRIPT).exists());
        play(root)?;
        action(root, "toggle", &id, "")?;
        assert!(root.join(SCRIPT).is_file() && root.join(PLUGIN).is_file());
        assert!(read(root)?.broken.is_empty());
        Ok(())
    }

    #[test]
    fn deleted_files_stop_no_change() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let id = installed(root)?;
        let lose = || fs::remove_file(root.join(PLUGIN));
        lose()?;
        action(root, "repair", &id, "")?;
        assert!(root.join(PLUGIN).is_file());
        lose()?;
        add(root, &[root.join("v1")], true, None)?;
        assert!(root.join(PLUGIN).is_file());
        lose()?;
        action(root, "toggle", &id, "")?;
        assert!(!root.join(SCRIPT).exists());
        action(root, "toggle", &id, "")?;
        assert!(root.join(PLUGIN).is_file());
        lose()?;
        action(root, "remove", &id, "")?;
        assert!(!root.join(SCRIPT).exists() && read(root)?.packages.is_empty());
        Ok(())
    }

    #[test]
    fn a_changed_file_beside_a_deleted_one_is_still_protected() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let id = installed(root)?;
        fs::remove_file(root.join(PLUGIN))?;
        fs::write(root.join(SCRIPT), "edited by hand")?;
        for op in ["remove", "toggle"] {
            let error = action(root, op, &id, "").unwrap_err().to_string();
            assert!(error.contains("changed outside"), "{error}");
        }
        // The edit stops the package from being switched off, but not Play.
        play(root)?;
        assert!(read(root)?.packages[&id].enabled);
        assert_eq!(fs::read_to_string(root.join(SCRIPT))?, "edited by hand");
        // Repair puts back what is gone and leaves the edit, and Play works.
        action(root, "repair", &id, "")?;
        assert!(root.join(PLUGIN).is_file());
        assert_eq!(fs::read_to_string(root.join(SCRIPT))?, "edited by hand");
        play(root)?;
        Ok(())
    }

    #[test]
    fn a_discarded_journal_keeps_edited_files() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        installed(root)?;
        let journal = Journal {
            before: Files::from([(SCRIPT.into(), digest(&root.join(SCRIPT))?)]),
            after: Files::from([(SCRIPT.into(), String::new())]),
            old: read(root)?,
        };
        save(root, PENDING, &journal)?;
        fs::write(root.join(SCRIPT), "edited by hand")?;
        assert!(recover(root).is_err());
        action(root, "discard_journal", "", "")?;
        assert!(!root.join(PENDING).exists());
        assert_eq!(fs::read_to_string(root.join(SCRIPT))?, "edited by hand");
        Ok(())
    }

    #[test]
    fn a_held_lock_is_shared_within_the_process_and_released() -> Result<()> {
        let t = tempfile::tempdir()?;
        let path = t.path().join(LOCK);
        let first = lock(t.path())?;
        let second = lock(t.path())?;
        drop(first);
        assert!(try_lock_file(&path)?.is_none());
        drop(second);
        assert!(try_lock_file(&path)?.is_some());
        Ok(())
    }

    #[test]
    fn externally_modified_files_are_reported_and_can_be_accepted() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let id = installed(root)?;
        fs::write(root.join(SCRIPT), "edited by user")?;
        let view = describe(&root.join("mods"))?;
        assert_eq!(view.modified.get(&id), Some(&vec![SCRIPT.to_owned()]));
        let err = action(root, "toggle", &id, "").unwrap_err().to_string();
        assert!(err.contains("Accept the external changes"), "{err}");

        let notes = action(root, "sync", &id, "")?;
        assert!(notes.iter().any(|n| n.contains("Accepted external changes")), "{notes:?}");
        assert!(describe(&root.join("mods"))?.modified.is_empty());

        // Now disabling succeeds and re-enabling restores the user's archived edit.
        action(root, "toggle", &id, "")?;
        assert!(!root.join(SCRIPT).exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read_to_string(root.join(SCRIPT))?, "edited by user");
        Ok(())
    }

    #[test]
    fn a_manual_mod_that_is_off_is_kept_while_its_copy_is() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("plugins"))?;
        fs::write(root.join(PLUGIN), pe::sample::dll(&[]))?;
        action(root, "toggle", "sample.asi", "")?;
        assert!(!root.join(PLUGIN).exists());
        assert!(current(root)?.packages.contains_key("sample.asi"));
        fs::remove_dir_all(root.join("ModLibrary/objects"))?;
        assert!(current(root)?.packages.is_empty());
        action(root, "tidy", "", "")?;
        play(root)?;
        Ok(())
    }

    /// A plugin placed by hand, then switched off.
    fn manual_off(root: &Path) -> Result<Vec<u8>> {
        fs::create_dir_all(root.join("plugins"))?;
        let mut bytes = pe::sample::dll(&[]);
        bytes.extend(b"by hand");
        fs::write(root.join(PLUGIN), &bytes)?;
        action(root, "toggle", "sample.asi", "")?;
        Ok(bytes)
    }
    /// A package with the id and file of that plugin.
    fn same_id(root: &Path) -> Result<PathBuf> {
        let dir = root.join("new");
        fs::create_dir_all(dir.join("bin/plugins"))?;
        fs::write(dir.join("bin/plugins/sample.asi"), pe::sample::dll(&[]))?;
        Ok(dir)
    }

    #[test]
    fn a_manual_mod_that_is_off_can_be_removed_restored_and_undone() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let bytes = manual_off(root)?;
        action(root, "remove", "sample.asi", "")?;
        assert!(!root.join(PLUGIN).exists());
        assert!(current(root)?.packages.is_empty());
        let view = describe(&root.join("mods"))?;
        assert_eq!(view.rollback, ["sample.asi"]);
        // Restore brings it back switched off, and it switches on as it was.
        action(root, "rollback", "sample.asi", "")?;
        assert!(!current(root)?.packages["sample.asi"].enabled);
        assert!(!root.join(PLUGIN).exists());
        action(root, "toggle", "sample.asi", "")?;
        assert_eq!(fs::read(root.join(PLUGIN))?, bytes);
        action(root, "toggle", "sample.asi", "")?;
        action(root, "remove", "sample.asi", "")?;
        action(root, "undo", "", "")?;
        let lib = current(root)?;
        assert!(!lib.packages["sample.asi"].enabled && lib.previous.is_empty());
        assert!(!root.join(PLUGIN).exists());
        Ok(())
    }

    #[test]
    fn removing_a_manual_mod_lets_the_same_mod_be_installed() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let bytes = manual_off(root)?;
        let new = same_id(root)?;
        let error = add(root, &[new.clone()], true, None).unwrap_err().to_string();
        assert!(error.contains("Remove the original first"), "{error}");
        assert!(preview(root, &[new.clone()])?.blockers[0].contains("installed manually"));
        action(root, "remove", "sample.asi", "")?;
        let shown = preview(root, &[new.clone()])?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert!(shown.packages[0].installed.is_none() && shown.packages[0].enabled);
        add(root, &[new.clone()], false, None)?;
        let lib = current(root)?;
        let p = &lib.packages["sample.asi"];
        assert!(p.enabled && !p.manual);
        assert_eq!(fs::read(root.join(PLUGIN))?, pe::sample::dll(&[]));
        // The hand-placed copy can still be had, and swapped back.
        assert!(lib.previous["sample.asi"].manual);
        action(root, "rollback", "sample.asi", "")?;
        assert!(!root.join(PLUGIN).exists());
        action(root, "toggle", "sample.asi", "")?;
        assert_eq!(fs::read(root.join(PLUGIN))?, bytes);
        // Undo walks back to before the install.
        for _ in 0..3 {
            action(root, "undo", "", "")?;
        }
        let lib = current(root)?;
        assert!(lib.packages.is_empty() && lib.previous["sample.asi"].manual);
        assert!(!root.join(PLUGIN).exists());
        Ok(())
    }

    #[test]
    fn a_manual_mod_that_is_on_cannot_be_removed() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("plugins"))?;
        fs::write(root.join(PLUGIN), pe::sample::dll(&[]))?;
        let error = action(root, "remove", "sample.asi", "").unwrap_err().to_string();
        assert!(error.contains("Turn this mod off"), "{error}");
        assert!(root.join(PLUGIN).is_file() && !root.join(STATE).exists());
        let new = same_id(root)?;
        let error = add(root, &[new], true, None).unwrap_err().to_string();
        assert!(error.contains("turn it off and remove it"), "{error}");
        Ok(())
    }

    #[test]
    fn removing_a_manual_mod_never_touches_a_file_put_back_by_hand() -> Result<()> {
        for objects in [true, false] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            manual_off(root)?;
            fs::write(root.join(PLUGIN), b"put back")?;
            if !objects {
                fs::remove_dir_all(root.join("ModLibrary/objects"))?;
            }
            action(root, "remove", "sample.asi", "")?;
            assert_eq!(fs::read(root.join(PLUGIN))?, b"put back");
            // It is on disk, so it is listed again, as on.
            assert!(current(root)?.packages["sample.asi"].enabled);
        }
        Ok(())
    }

    #[test]
    fn a_manual_mod_without_its_copy_has_nothing_to_remove() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        manual_off(root)?;
        fs::remove_dir_all(root.join("ModLibrary/objects"))?;
        assert!(action(root, "remove", "sample.asi", "").is_err());
        add(root, &[same_id(root)?], false, None)?;
        assert!(root.join(PLUGIN).is_file());
        Ok(())
    }

    #[test]
    fn last_good_session_keeps_a_package_that_replaced_a_manual_mod() -> Result<()> {
        for on in [false, true] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            manual_off(root)?;
            if on {
                action(root, "toggle", "sample.asi", "")?;
            }
            session(root, true)?;
            if on {
                action(root, "toggle", "sample.asi", "")?;
            }
            action(root, "remove", "sample.asi", "")?;
            add(root, &[same_id(root)?], false, None)?;
            action(root, "good", "", "")?;
            let p = &current(root)?.packages["sample.asi"];
            assert!(!p.manual && p.enabled == on);
            assert_eq!(root.join(PLUGIN).is_file(), on);
        }
        Ok(())
    }

    #[test]
    fn legacy() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        for s in ["scripts", "native/scripts"] {
            fs::create_dir_all(root.join(s))?;
            fs::write(root.join(s).join("A.luau"), s)?;
        }
        let dir = root.join("mods");
        assert_eq!(describe(&dir)?.packages.len(), 1);
        assert!(!root.join("ModLibrary").exists());
        action(root, "toggle", "a.luau", "")?;
        assert!(!root.join("scripts/A.luau").exists());
        action(root, "toggle", "a.luau", "")?;
        action(root, "adopt", "", "")?;
        assert!(!describe(&dir)?.packages[0].manual);
        action(root, "preset", "Multiplayer", "")?;
        action(root, "preset", "Custom", "")?;
        assert_eq!(
            fs::read_to_string(root.join("native/scripts/A.luau"))?,
            "native/scripts"
        );
        assert_eq!(fs::read_to_string(root.join("scripts/A.luau"))?, "scripts");
        Ok(())
    }
    fn folder(root: &Path, name: &str, files: &[&str], bytes: &[u8]) -> Result<PathBuf> {
        let dir = root.join(name);
        for file in files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, bytes)?;
        }
        Ok(dir)
    }
    /// An installation with VISE Runner and its loader DLLs.
    fn with_runner(root: &Path) -> Result<Vec<(String, Vec<u8>)>> {
        fs::create_dir_all(root.join("native"))?;
        let runner = folder(
            &root.join("in"),
            "runner",
            &[
                "vise_core.dll",
                "ViceHook.dll",
                "xinput1_4.dll",
                "plugins/vise-luau.asi",
            ],
            &pe::sample::dll(&[]),
        )?;
        add(root, &[runner], false, None)?;
        read(root)?.packages["vise"]
            .files
            .keys()
            .map(|rel| Ok((rel.clone(), fs::read(root.join(rel))?)))
            .collect()
    }

    #[test]
    fn bundled_loader_dlls_that_are_there_already_are_left_out() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let runner = with_runner(root)?;
        let untouched = || {
            runner
                .iter()
                .all(|(rel, b)| fs::read(root.join(rel)).unwrap() == *b)
        };
        let bundle = folder(
            &root.join("in"),
            "bundle",
            &["bin/xinput1_4.dll", "mods/ViceHook.dll", "mods/SomeMod.asi"],
            &pe::sample::dll(&["KERNEL32.dll"]),
        )?;
        let note = "Skipped bundled ViceHook.dll because VISE Runner already provides it.";

        let shown = preview(root, std::slice::from_ref(&bundle))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.packages[0].files,
            [("mods/SomeMod.asi".to_owned(), "add")]
        );
        assert!(shown.notes.iter().any(|n| n == note), "{:?}", shown.notes);
        assert!(shown.notes.iter().any(|n| n.contains("xinput1_4.dll")));

        let out = add(root, &[bundle], false, None)?;
        assert_eq!(out.notes, shown.notes);
        let lib = read(root)?;
        let p = &lib.packages[&lib.last];
        assert_eq!(p.files.keys().collect::<Vec<_>>(), ["mods/SomeMod.asi"]);
        assert!(root.join("mods/SomeMod.asi").is_file() && untouched());
        action(root, "remove", &p.id, "")?;
        assert!(!root.join("mods/SomeMod.asi").exists() && untouched());
        Ok(())
    }

    #[test]
    fn a_loader_dll_placed_by_hand_is_kept() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::write(root.join("ViceHook.dll"), b"by hand")?;
        let bundle = folder(
            &root.join("in"),
            "bundle",
            &["mods/ViceHook.dll", "mods/SomeMod.asi"],
            &pe::sample::dll(&[]),
        )?;
        let out = add(root, &[bundle], false, None)?;
        assert_eq!(
            out.notes,
            ["Skipped bundled ViceHook.dll because the installation folder already has it."]
        );
        assert_eq!(fs::read(root.join("ViceHook.dll"))?, b"by hand");
        assert!(root.join("mods/SomeMod.asi").is_file());
        Ok(())
    }

    #[test]
    fn a_loader_dll_alone_and_other_shared_files_are_still_refused() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        with_runner(root)?;
        let dll = pe::sample::dll(&["KERNEL32.dll"]);
        let input = root.join("in");
        let alone = folder(&input, "alone", &["ViceHook.dll"], &dll)?;
        let first = folder(&input, "first", &["mods/foo.asi", "mods/a.asi"], &dll)?;
        add(root, &[first], false, None)?;
        let second = folder(&input, "second", &["mods/foo.asi", "mods/b.asi"], &dll)?;
        for (source, rel) in [(alone, "ViceHook.dll"), (second, "mods/foo.asi")] {
            let lib = read(root)?;
            let owner = lib
                .packages
                .values()
                .find(|p| p.files.contains_key(rel))
                .unwrap();
            // (The loader DLL has a second copy in native\.)
            let more = if rel == "ViceHook.dll" { " and 1 more are" } else { " is" };
            let wanted = format!("{rel}{more} already owned by {}", owner.title);
            let shown = preview(root, std::slice::from_ref(&source))?;
            assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
            assert_eq!(shown.overlaps.len(), 1);
            let error = add(root, &[source], false, None).unwrap_err();
            assert_eq!(error.to_string(), wanted);
        }
        Ok(())
    }

    #[test]
    fn mods_bringing_the_same_runtime_keep_their_own_identity() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let dll = pe::sample::dll(&["KERNEL32.dll"]);
        let shared = ["mods/python312.dll", "mods/UiKit.dll"];
        for name in ["Alpha", "Beta"] {
            let own = format!("mods/{name}LongName.dll");
            let source = folder(&input, name, &[&own, shared[0], shared[1]], &dll)?;
            let shown = preview(root, std::slice::from_ref(&source))?;
            assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
            add(root, &[source], false, None)?;
        }
        let lib = read(root)?;
        assert_eq!(
            lib.packages.keys().collect::<Vec<_>>(),
            ["alphalongname.dll", "betalongname.dll"]
        );
        assert_eq!(lib.packages["betalongname.dll"].files.len(), 1);
        assert_eq!(lib.packages["alphalongname.dll"].files.len(), 3);
        // Another build of the runtime is still a conflict.
        let other = folder(&input, "c", &["mods/c.dll", shared[0]], &pe::sample::dll(&[]))?;
        assert!(add(root, &[other], false, None).is_err());
        // Nothing but provided files: refused as before, not silently emptied.
        let only = folder(&input, "only", &[shared[0]], &dll)?;
        assert!(add(root, &[only], false, None).is_err());
        // Disabling Alpha hands the shared runtimes to still-enabled Beta.
        action(root, "toggle", "alphalongname.dll", "")?;
        let lib = read(root)?;
        assert!(lib.packages["betalongname.dll"].files.contains_key(shared[0]));
        assert!(lib.packages["betalongname.dll"].files.contains_key(shared[1]));
        // Once Beta is disabled too, a disabled owner provides nothing.
        action(root, "toggle", "betalongname.dll", "")?;
        let third = folder(&input, "d", &["mods/d.dll", shared[0]], &dll)?;
        assert!(add(root, &[third], false, None).is_err());
        Ok(())
    }

    #[test]
    fn optional_folders_are_used_only_when_there_is_nothing_else() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let only = folder(
            &input,
            "only",
            &["optional/scripts/a.luau", "docs/b.luau", "info.json"],
            b"x",
        )?;
        let shown = preview(root, &[only])?;
        let files: Vec<_> = shown.packages[0].files.iter().map(|f| f.0.as_str()).collect();
        assert!(files.contains(&"scripts/a.luau"), "{files:?}");
        assert!(!files.iter().any(|f| f.ends_with("b.luau")));
        assert!(shown.notes.iter().any(|n| n.contains("optional or examples")));

        let normal = folder(
            &input,
            "normal",
            &["scripts/main.luau", "optional/extra.luau", "examples/demo.luau"],
            b"x",
        )?;
        let shown = preview(root, &[normal])?;
        assert_eq!(shown.packages[0].files.len(), 1);
        Ok(())
    }
    /// A release as its authors pack it: the payload in `bin/`, and beside it
    /// an installer, a manifest and checksums, the same names for every mod.
    fn release_folder(root: &Path, name: &str) -> Result<PathBuf> {
        folder(
            root,
            name,
            &[
                &format!("bin/scripts/{name}.luau"),
                &format!("bin/mods/textures/{name}/icon.dgtex"),
                "Install.bat",
                "Install.ps1",
                "installer/engine.ps1",
                "installer/window.ps1",
                "installer/setup.json",
                "installer/icon.png",
                "vise.mod.json",
                "SHA256SUMS.txt",
                "checksums.txt",
                "INSTALL.txt",
                "README.md",
            ],
            b"x",
        )
    }

    #[test]
    fn releases_with_the_same_extra_files_install_together() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let sources = [
            release_folder(&input, "one")?,
            release_folder(&input, "two")?,
        ];
        let shown = preview(root, &sources)?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        for (package, name) in shown.packages.iter().zip(["one", "two"]) {
            let files: Vec<_> = package.files.iter().map(|f| f.0.clone()).collect();
            assert_eq!(
                files,
                [
                    format!("mods/textures/{name}/icon.dgtex"),
                    format!("scripts/{name}.luau")
                ]
            );
        }
        let skipped: Vec<_> = shown
            .notes
            .iter()
            .filter(|n| n.contains("unsupported files"))
            .collect();
        assert_eq!(skipped.len(), 2, "{:?}", shown.notes);
        assert!(skipped[0].starts_with("one: ") && skipped[1].starts_with("two: "));
        let single = preview(root, &sources[..1])?;
        assert_eq!(
            single
                .notes
                .iter()
                .filter(|n| n.starts_with("Skipped 4 unsupported files: "))
                .count(),
            1,
            "{:?}",
            single.notes
        );
        add(root, &sources, false, None)?;
        assert!(root.join("scripts/two.luau").is_file());
        for stray in ["scripts/SHA256SUMS.txt", "scripts/installer", "mods/vise.mod.json"] {
            assert!(!root.join(stray).exists(), "{stray}");
        }
        Ok(())
    }

    #[test]
    fn checksums_and_instructions_are_not_installed() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let pack = folder(
            &root.join("in"),
            "pack",
            &[
                "files/a.luau",
                "files/data.txt",
                "notes.txt",
                "SHA256SUMS",
                "sha512sums.txt",
                "md5sums.txt",
                "sha1sums.txt",
                "files/Checksums.txt",
                "files/install.txt",
                "files/a/install.txt",
                "files/sha256sums_table.txt",
            ],
            b"x",
        )?;
        let shown = preview(root, &[pack])?;
        let files: Vec<_> = shown.packages[0].files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            files,
            [
                "scripts/a.luau",
                "scripts/a/install.txt",
                "scripts/data.txt",
                "scripts/sha256sums_table.txt"
            ]
        );
        Ok(())
    }

    /// Only a `bin/` that holds everything the game loads is taken for the
    /// whole payload.
    #[test]
    fn files_beside_a_partial_bin_folder_are_kept() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let pack = folder(
            &root.join("in"),
            "pack",
            &["bin/mods/data.dat", "scripts/a.luau"],
            b"x",
        )?;
        let shown = preview(root, &[pack])?;
        assert_eq!(shown.packages[0].files.len(), 2);
        Ok(())
    }

    #[test]
    fn many_files_of_one_owner_make_one_line() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let shared = ["mods/t/1.dgtex", "mods/t/2.dgtex", "mods/t/3.dgtex"];
        let mut files = vec!["scripts/first.luau"];
        files.extend(shared);
        add(root, &[folder(&input, "first", &files, b"x")?], false, None)?;
        files[0] = "scripts/second.luau";
        let second = folder(&input, "second", &files, b"x")?;
        let shown = preview(root, std::slice::from_ref(&second))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.overlaps,
            ["mods/t/1.dgtex and 2 more will replace files from first.luau"]
        );
        assert_eq!(
            add(root, &[second], false, None).unwrap_err().to_string(),
            "mods/t/1.dgtex and 2 more are already owned by first.luau"
        );
        Ok(())
    }

    fn replace(root: &Path, source: &Path) -> Result<install::Outcome> {
        add_with_replace(root, &[source.to_owned()], true, None, true, None)
    }

    #[test]
    fn replacing_owned_files_moves_them_and_undo_gives_them_back() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let files = ["scripts/first.luau", "mods/t/1.panim", "mods/t/2.panim"];
        add(root, &[folder(&input, "first", &files, b"old")?], false, None)?;
        let second = folder(
            &input,
            "second",
            &["scripts/second.luau", "mods/t/1.panim"],
            b"new",
        )?;
        let shown = preview(root, std::slice::from_ref(&second))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.overlaps,
            ["mods/t/1.panim will replace a file from first.luau"]
        );
        assert!(shown.packages[0]
            .files
            .contains(&("mods/t/1.panim".into(), "replace")));
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"old");

        let out = replace(root, &second)?;
        assert!(out
            .notes
            .contains(&"Replaced 1 file previously owned by first.luau.".to_owned()));
        let lib = read(root)?;
        assert!(!lib.packages["first.luau"].files.contains_key("mods/t/1.panim"));
        assert!(lib.packages["first.luau"].files.contains_key("mods/t/2.panim"));
        assert!(lib.packages["second.luau"].files.contains_key("mods/t/1.panim"));
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"new");
        assert_eq!(fs::read(root.join("mods/t/2.panim"))?, b"old");

        action(root, "undo", "", "")?;
        let lib = read(root)?;
        assert!(lib.packages["first.luau"].files.contains_key("mods/t/1.panim"));
        assert!(!lib.packages.contains_key("second.luau"));
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"old");
        assert!(!root.join("scripts/second.luau").exists());
        Ok(())
    }

    #[test]
    fn a_mod_with_every_file_replaced_is_removed() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        // Asset packs have no entry point, so all their files can be taken.
        let first = folder(&input, "first", &["mods/textures/a.dgtex"], b"old")?;
        add(root, &[first], false, None)?;
        let id = read(root)?.last;
        let second = folder(
            &input,
            "second",
            &["mods/textures/a.dgtex", "mods/textures/b.dgtex"],
            b"new",
        )?;
        let out = replace(root, &second)?;
        assert!(out.notes.iter().any(|n| n.contains("has no files left")));
        let lib = read(root)?;
        assert!(!lib.packages.contains_key(&id));
        assert!(lib.previous.contains_key(&id));
        assert!(lib.packages.values().all(|p| !p.files.is_empty()));
        action(root, "undo", "", "")?;
        assert!(read(root)?.packages.contains_key(&id));
        assert_eq!(fs::read(root.join("mods/textures/a.dgtex"))?, b"old");
        assert!(!root.join("mods/textures/b.dgtex").exists());
        Ok(())
    }

    #[test]
    fn mirrored_native_copies_change_owner_together() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("native"))?;
        fs::write(root.join("native/vise_core.dll"), b"installed")?;
        let input = root.join("in");
        const SHARED: &str = "mods/textures/shared.dgtex";
        let files = ["scripts/first.luau", SHARED, "mods/textures/own.dgtex"];
        add(root, &[folder(&input, "first", &files, b"old")?], false, None)?;
        let second = folder(&input, "second", &["scripts/second.luau", SHARED], b"new")?;
        let shown = preview(root, std::slice::from_ref(&second))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        replace(root, &second)?;
        let lib = read(root)?;
        for rel in [SHARED.to_owned(), format!("native/{SHARED}")] {
            assert!(!lib.packages["first.luau"].files.contains_key(&rel));
            assert!(lib.packages["second.luau"].files.contains_key(&rel));
            assert_eq!(fs::read(root.join(&rel))?, b"new");
        }
        action(root, "undo", "", "")?;
        for rel in [SHARED.to_owned(), format!("native/{SHARED}")] {
            assert!(read(root)?.packages["first.luau"].files.contains_key(&rel));
            assert_eq!(fs::read(root.join(&rel))?, b"old");
        }
        Ok(())
    }

    #[test]
    fn manual_marketplace_and_edited_files_are_not_replaced() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let first = folder(&input, "first", &["scripts/first.luau", "mods/t/1.panim"], b"old")?;
        add(root, &[first], false, None)?;
        let second = folder(&input, "second", &["scripts/second.luau", "mods/t/1.panim"], b"new")?;
        let refused = |why: &str| -> Result<()> {
            let shown = preview(root, std::slice::from_ref(&second))?;
            assert!(shown.blockers.iter().any(|b| b.contains(why)), "{:?}", shown.blockers);
            let error = replace(root, &second).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
            Ok(())
        };
        fs::write(root.join("mods/t/1.panim"), b"mine")?;
        refused("changed outside Mod Manager")?;
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"mine");
        fs::write(root.join("mods/t/1.panim"), b"old")?;

        let mut lib = read(root)?;
        lib.packages.get_mut("first.luau").unwrap().manual = true;
        // A manual mod that is off stays listed while its copy is kept.
        lib.packages.get_mut("first.luau").unwrap().enabled = false;
        save(root, STATE, &lib)?;
        refused("already owned by first.luau")?;
        assert!(preview(root, std::slice::from_ref(&second))?.overlaps.is_empty());

        let claimed = Map::from([("mods/t/1.panim".to_owned(), "Shop".to_owned())]);
        lib.packages.get_mut("first.luau").unwrap().manual = false;
        let mut new = lib.clone();
        let mut p = lib.packages["first.luau"].clone();
        p.id = "second.luau".into();
        p.files.retain(|rel, _| rel == "mods/t/1.panim");
        assert!(take_over(&lib, &mut new, &claimed, &Set::new(), &mut p).is_empty());
        assert!(admit(root, &lib, &new, &claimed, &Set::new(), &p, false).is_err());
        Ok(())
    }

    #[test]
    fn identical_files_nobody_has_are_taken_over() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let data = folder(root, "mods/t", &["1.panim"], b"same")?.join("1.panim");
        let source = folder(
            &root.join("in"),
            "pack",
            &["scripts/pack.luau", "mods/t/1.panim"],
            b"same",
        )?;
        let shown = preview(root, std::slice::from_ref(&source))?;
        assert!(shown.blockers.is_empty() && shown.overlaps.is_empty());
        assert!(shown.packages[0]
            .files
            .contains(&("mods/t/1.panim".into(), "same")));
        let out = add(root, &[source], false, None)?;
        assert_eq!(out.notes, shown.notes);
        assert!(out.notes.iter().any(|n| n.starts_with("1 file(s) already")));
        // Undo leaves what was there before the install.
        action(root, "undo", "", "")?;
        assert!(read(root)?.packages.is_empty());
        assert_eq!(fs::read(&data)?, b"same");
        assert!(!root.join("scripts/pack.luau").exists());
        Ok(())
    }

    #[test]
    fn different_files_nobody_has_are_replaced_only_on_request() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let there = ["1.panim", "a.json"];
        folder(root, "mods/t", &there, b"mine")?;
        let files = ["scripts/pack.luau", "mods/t/1.panim", "mods/t/a.json"];
        let source = folder(&root.join("in"), "pack", &files, b"new")?;
        let shown = preview(root, std::slice::from_ref(&source))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(
            shown.overlaps,
            ["mods/t/1.panim and 1 more will replace files already in the folder"]
        );
        assert!(add(root, std::slice::from_ref(&source), true, None).is_err());
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"mine");
        replace(root, &source)?;
        for file in there {
            assert_eq!(fs::read(root.join("mods/t").join(file))?, b"new");
        }
        action(root, "undo", "", "")?;
        for file in there {
            assert_eq!(fs::read(root.join("mods/t").join(file))?, b"mine");
        }
        assert!(!root.join("scripts/pack.luau").exists());
        Ok(())
    }

    #[test]
    fn untracked_files_of_marketplace_and_manual_mods_stay() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        folder(root, "mods", &["foo.asi"], b"mine")?;
        let source = folder(
            &root.join("in"),
            "pack",
            &["mods/foo.asi", "mods/bar.asi"],
            &pe::sample::dll(&[]),
        )?;
        assert!(!preview(root, std::slice::from_ref(&source))?.blockers.is_empty());
        assert!(replace(root, &source).is_err());
        assert_eq!(fs::read(root.join("mods/foo.asi"))?, b"mine");

        let lib = Library::default();
        let p = Package {
            id: "p".into(),
            enabled: true,
            files: Map::from([("mods/foo.asi".into(), "0".repeat(64))]),
            ..Default::default()
        };
        let claimed = Map::from([("mods/foo.asi".to_owned(), "Shop".to_owned())]);
        assert!(admit(root, &lib, &lib, &claimed, &Set::new(), &p, true).is_err());
        Ok(())
    }

    #[test]
    fn mods_picked_together_do_not_replace_each_other() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let one = folder(&input, "one", &["scripts/one.luau", "mods/t/1.panim"], b"a")?;
        let two = folder(&input, "two", &["scripts/two.luau", "mods/t/1.panim"], b"b")?;
        let shown = preview(root, &[one.clone(), two.clone()])?;
        assert!(shown.overlaps.is_empty());
        assert_eq!(shown.blockers.len(), 1);
        assert!(add_with_replace(root, &[one, two], true, None, true, None).is_err());
        assert!(!root.join("mods/t/1.panim").exists());
        Ok(())
    }

    #[test]
    fn only_unchanged_settings_are_replaced() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let files = ["scripts/first.luau", "mods/t/a.json", "mods/t/b.json"];
        add(root, &[folder(&input, "first", &files, b"old")?], false, None)?;
        fs::write(root.join("mods/t/b.json"), b"mine")?;
        let second = folder(
            &input,
            "second",
            &["scripts/second.luau", "mods/t/a.json", "mods/t/b.json"],
            b"new",
        )?;
        let out = replace(root, &second)?;
        assert!(out.notes.contains(&"Kept your changed mods/t/b.json.".to_owned()));
        assert_eq!(fs::read(root.join("mods/t/a.json"))?, b"new");
        assert_eq!(fs::read(root.join("mods/t/b.json"))?, b"mine");
        action(root, "undo", "", "")?;
        assert_eq!(fs::read(root.join("mods/t/a.json"))?, b"old");
        assert_eq!(fs::read(root.join("mods/t/b.json"))?, b"mine");
        Ok(())
    }

    #[test]
    fn the_last_good_session_gets_replaced_files_back() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let input = root.join("in");
        let first = folder(&input, "first", &["scripts/first.luau", "mods/t/1.panim"], b"old")?;
        add(root, &[first], false, None)?;
        // (As a successful session records it, without taking the lock the
        // command tests need.)
        let mut lib = read(root)?;
        lib.good = Some(lib.packages.clone());
        save(root, STATE, &lib)?;
        let second = folder(&input, "second", &["scripts/second.luau", "mods/t/1.panim"], b"new")?;
        replace(root, &second)?;
        action(root, "good", "", "")?;
        let lib = read(root)?;
        assert!(lib.packages["first.luau"].files.contains_key("mods/t/1.panim"));
        assert!(!lib.packages["second.luau"].enabled);
        assert_eq!(fs::read(root.join("mods/t/1.panim"))?, b"old");
        Ok(())
    }

    /// Dry run of real releases against an empty folder:
    /// `TQ_REAL="a.zip;b.zip" cargo test real_releases -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_releases() -> Result<()> {
        let list = std::env::var("TQ_REAL").context("no archives")?;
        let sources: Vec<_> = list.split(';').map(PathBuf::from).collect();
        let t = tempfile::tempdir()?;
        let shown = preview(t.path(), &sources)?;
        for p in &shown.packages {
            println!("package {} ({} files)", p.title, p.files.len());
            for (rel, _) in &p.files {
                let top = rel.strip_prefix("native/").unwrap_or(rel);
                assert!(
                    !top.to_ascii_lowercase().contains("sha256sums")
                        && !top.contains("installer/")
                        && !top.ends_with("vise.mod.json"),
                    "{rel}"
                );
            }
        }
        println!("notes {:#?}", shown.notes);
        println!("blockers {:#?}", shown.blockers);
        Ok(())
    }

    #[test]
    fn collision() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let a = sample(root, "v1");
        fs::create_dir_all(root.join("plugins"))?;
        fs::write(root.join("plugins/sample.ini"), "old")?;
        assert!(add(root, &[a], false, None).is_err());
        assert!(!root.join("scripts/example.luau").exists());
        assert!(check(root, "../bad").is_err());
        assert!(policy("mods/order.txt").is_err());
        assert!(policy("native/tequila.exe").is_err());
        Ok(())
    }
    #[test]
    fn signed() -> Result<()> {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let pk = hex::encode(key.public_key().as_ref());
        let data = serde_json::json!({"serial":4,"rules":"demo|Example|demo.asi||6|||release"})
            .to_string();
        let msg = serde_json::to_vec(
            &serde_json::json!({"payload":data,"signature":hex::encode(key.sign(data.as_bytes()).as_ref())}),
        )?;
        verify(&msg, &pk, 3)?;
        assert!(verify(&msg, &pk, 4).is_err());
        assert!(verify(&msg, &"00".repeat(32), 0).is_err());
        Ok(())
    }
    #[test]
    fn archives() -> Result<()> {
        let Some(dir) = std::env::var_os("TQ_ARCHIVES").map(PathBuf::from) else {
            return Ok(());
        };
        for r in builtins() {
            let t = tempfile::tempdir()?;
            let file = dir.join(install::file_part(&r.url));
            assert_eq!(digest(&file)?, r.sha256);
            add(t.path(), &[file], false, Some(&r))?;
            let p = read(t.path())?.packages.remove(&r.id).unwrap();
            println!("{} staged {} files", p.id, p.files.len());
            assert!(p.files.len() > 0);
            if r.id == "phone-kit" {
                assert!(p.files.keys().any(|k| k.ends_with("phone-kit.js")));
            }
            if r.id == "vise" {
                assert!(p.files.keys().any(|k| k.ends_with("profiles/1.0.2.1.json")));
            }
        }
        Ok(())
    }
    #[test]
    fn sample_view() -> Result<()> {
        if let Some(dir) = std::env::var_os("TQ_SAMPLE").map(PathBuf::from) {
            let snap = super::super::snapshot(dir.join("mods"))?;
            assert!(snap.game_folder.is_none());
            install::check_writable(&dir.join("mods"))?;
            let dest =
                PathBuf::from(std::env::var_os("TQ_ARCHIVES").unwrap()).join("manager-view.json");
            fs::write(dest, serde_json::to_vec(&snap)?)?;
        }
        Ok(())
    }
    #[test]
    #[ignore]
    fn stage_import() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("TQ_STAGE").context("test folder absent")?);
        ensure!(
            root.ends_with("v2-staging")
                && !root.join("tequila.exe").exists()
                && !root.join("ModLibrary").exists(),
            "Staging only"
        );
        action(&root, "adopt", "", "")?;
        let l = read(&root)?;
        println!("{} packages, {} paths", l.packages.len(), l.packages.values().map(|p| p.files.len()).sum::<usize>());
        for p in l.packages.values() {
            println!("{} ({})", p.title, p.files.len());
        }
        Ok(())
    }

    #[test]
    fn bundled_vise_files_are_skipped_when_vise_is_installed() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let mut old = Library::default();
        let mut vise_files = Files::new();
        for rel in [
            "vise_core.dll",
            "native/vise_core.dll",
            "plugins/vise-luau.asi",
            "native/plugins/vise-luau.asi",
            "scripts/lib/debug_draw.luau",
            "native/scripts/lib/debug_draw.luau",
        ] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap())?;
            fs::write(&p, b"v")?;
            vise_files.insert(rel.into(), remember(root, &p)?);
        }
        old.packages.insert(
            "vise".into(),
            Package {
                id: "vise".into(),
                title: "VISE Runner".into(),
                version: "1.2.0".into(),
                enabled: true,
                manual: false,
                files: vise_files,
                defaults: Files::new(),
                shared: Files::new(),
            },
        );
        save(root, STATE, &old)?;
        let src = root.join("in/mod");
        fs::create_dir_all(src.join("scripts/lib"))?;
        fs::write(src.join("scripts/web_swing.luau"), b"return 1")?;
        fs::write(src.join("scripts/lib/debug_draw.luau"), b"other")?;
        fs::write(src.join("vise_core.dll"), pe::sample::dll(&[]))?;
        let shown = preview(root, &[src.clone()])?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert!(
            shown
                .notes
                .iter()
                .any(|n| n.contains("bundled VISE Runner") && n.contains("already provides")),
            "{:?}",
            shown.notes
        );
        let files: Vec<&str> = shown.packages[0]
            .files
            .iter()
            .map(|f| f.0.as_str())
            .collect();
        assert!(files.contains(&"scripts/web_swing.luau"));
        assert!(files.contains(&"native/scripts/web_swing.luau"));
        assert!(!files.iter().any(|f| f.ends_with("debug_draw.luau")));
        assert!(!files.iter().any(|f| f.ends_with("vise_core.dll")));
        add(root, &[src], false, None)?;
        assert!(root.join("scripts/web_swing.luau").is_file());
        assert_eq!(fs::read(root.join("scripts/lib/debug_draw.luau"))?, b"v");
        Ok(())
    }

    #[test]
    fn vise_only_bundle_is_not_stripped_empty() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let mut old = Library::default();
        let mut vise_files = Files::new();
        vise_files.insert("scripts/lib/debug_draw.luau".into(), "h1".into());
        vise_files.insert("plugins/vise-luau.asi".into(), "h2".into());
        old.packages.insert(
            "vise".into(),
            Package {
                id: "vise".into(),
                title: "VISE Runner".into(),
                version: "1.2.0".into(),
                enabled: true,
                manual: false,
                files: vise_files,
                defaults: Files::new(),
                shared: Files::new(),
            },
        );
        let new = old.clone();
        let mut cand = Package {
            id: "renamed-vise".into(),
            title: "Renamed".into(),
            version: "1".into(),
            enabled: true,
            manual: false,
            files: Files::from([
                ("scripts/lib/debug_draw.luau".into(), "h9".into()),
                ("plugins/vise-luau.asi".into(), "h8".into()),
            ]),
            defaults: Files::new(),
            shared: Files::new(),
        };
        let mut notes = Vec::new();
        drop_provided(root, &old, &new, &Map::new(), &mut cand, &mut notes)?;
        assert_eq!(cand.files.len(), 2);
        assert!(notes.is_empty());
        Ok(())
    }

    #[test]
    fn vise_package_stays_intact_and_mirrors_to_native() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("native"))?;
        fs::write(root.join("native/vise_core.dll"), b"")?;
        let pkg = root.join("in/pkg/packages/atm_mod");
        fs::create_dir_all(pkg.join("plugins"))?;
        fs::create_dir_all(pkg.join("scripts/lib"))?;
        fs::write(
            pkg.join("vise.mod.json"),
            br#"{"schema":"vise.mod.v1","id":"atm_mod","entry":"scripts/main.luau","plugins":["plugins/atm-mod.asi"]}"#,
        )?;
        fs::write(pkg.join("plugins/atm-mod.asi"), pe::sample::vise())?;
        fs::write(pkg.join("scripts/main.luau"), b"require('@/atm_bank')")?;
        fs::write(pkg.join("scripts/lib/atm_bank.luau"), b"return {}")?;
        let src = root.join("in/pkg");
        let shown = preview(root, &[src.clone()])?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        let files: Vec<&str> = shown.packages[0]
            .files
            .iter()
            .map(|f| f.0.as_str())
            .collect();
        for expected in [
            "packages/atm_mod/vise.mod.json",
            "packages/atm_mod/plugins/atm-mod.asi",
            "packages/atm_mod/scripts/main.luau",
            "packages/atm_mod/scripts/lib/atm_bank.luau",
            "native/packages/atm_mod/vise.mod.json",
            "native/packages/atm_mod/plugins/atm-mod.asi",
            "native/packages/atm_mod/scripts/main.luau",
            "native/packages/atm_mod/scripts/lib/atm_bank.luau",
        ] {
            assert!(files.contains(&expected), "missing {expected} in {files:?}");
        }
        assert!(!files.contains(&"scripts/main.luau"));
        assert!(!files.contains(&"plugins/atm-mod.asi"));
        add(root, &[src], false, None)?;
        assert!(root.join("native/packages/atm_mod/scripts/main.luau").is_file());
        assert!(root.join("native/packages/atm_mod/plugins/atm-mod.asi").is_file());
        assert!(!root.join("native/scripts/main.luau").exists());
        assert!(!root.join("native/plugins/atm-mod.asi").exists());
        Ok(())
    }

    #[test]
    fn shared_runtime_hands_off_on_disable_and_deduplicates_on_re_enable() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let runtime = pe::sample::dll(&["KERNEL32.dll"]);
        for (name, script) in [("mod_a", b"return 'a'"), ("mod_b", b"return 'b'")] {
            let dir = root.join(format!("in/{name}/mods"));
            fs::create_dir_all(&dir)?;
            fs::write(dir.join(format!("{name}.luau")), script)?;
            fs::write(dir.join("vcruntime140.dll"), &runtime)?;
        }
        add(root, &[root.join("in/mod_a")], false, None)?;
        add(root, &[root.join("in/mod_b")], false, None)?;
        let lib = read(root)?;
        let id_a = lib.packages.values().find(|p| p.files.contains_key("mods/mod_a.luau")).unwrap().id.clone();
        let id_b = lib.packages.values().find(|p| p.files.contains_key("mods/mod_b.luau")).unwrap().id.clone();
        assert!(lib.packages[&id_a].files.contains_key("mods/vcruntime140.dll"));
        assert!(!lib.packages[&id_b].files.contains_key("mods/vcruntime140.dll"));
        assert!(lib.packages[&id_b].shared.contains_key("mods/vcruntime140.dll"));
        let shared_hash = lib.packages[&id_b].shared["mods/vcruntime140.dll"].clone();
        assert!(blob(root, &shared_hash)?.is_file());
        assert!(root.join("mods/vcruntime140.dll").is_file());

        // Disabling Mod A hands vcruntime140.dll to enabled Mod B without deleting it.
        action(root, "toggle", &id_a, "")?;
        let lib = read(root)?;
        assert!(!lib.packages[&id_a].enabled);
        assert!(lib.packages[&id_b].enabled);
        assert!(lib.packages[&id_b].files.contains_key("mods/vcruntime140.dll"));
        assert!(root.join("mods/vcruntime140.dll").is_file());

        // Re-enabling Mod A deduplicates back cleanly without a duplicate-owner error.
        action(root, "toggle", &id_a, "")?;
        let lib = read(root)?;
        let owners: Vec<_> = lib
            .packages
            .values()
            .filter(|p| p.files.contains_key("mods/vcruntime140.dll"))
            .collect();
        assert_eq!(owners.len(), 1);
        assert!(root.join("mods/vcruntime140.dll").is_file());

        // Disabling both removes the runtime from disk; re-enabling Mod B alone restores it.
        action(root, "toggle", &id_a, "")?;
        action(root, "toggle", &id_b, "")?;
        assert!(!root.join("mods/vcruntime140.dll").exists());
        action(root, "toggle", &id_b, "")?;
        assert!(root.join("mods/vcruntime140.dll").is_file());
        assert_eq!(fs::read(root.join("mods/vcruntime140.dll"))?, runtime);
        Ok(())
    }

    #[test]
    fn packages_folder_without_manifest_keeps_legacy_routing() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let src = root.join("in/loose/packages/foo/scripts");
        fs::create_dir_all(&src)?;
        fs::write(src.join("only.luau"), b"return 1")?;
        let shown = preview(root, &[root.join("in/loose")])?;
        let files: Vec<&str> = shown.packages[0]
            .files
            .iter()
            .map(|f| f.0.as_str())
            .collect();
        assert_eq!(files, ["scripts/only.luau"]);
        Ok(())
    }
}

#[cfg(test)]
#[test]
#[ignore]
fn rehearsal() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("TQ_STAGE").context("test folder absent")?);
    ensure!(
        root.ends_with("v2-staging")
            && !root.join("tequila.exe").exists()
            && root.join(STATE).exists(),
        "Staging only"
    );
    let original = read(&root)?;
    let mut n = 0;
    for p in original.packages.values() {
        for (rel, h) in &p.files {
            assert_eq!(digest(&blob(&root, h)?)?, *h);
            assert_eq!(digest(&root.join(rel))?, *h);
            n += 1;
        }
    }
    println!("Verified {n} placements");
    action(&root, "toggle", "kerosene", "")?;
    assert!(
        !root.join("native/plugins/Kerosene.asi").exists()
            && !root.join("plugins/Kerosene.asi").exists()
    );
    action(&root, "toggle", "kerosene", "")?;
    action(&root, "preset", "Multiplayer", "")?;
    assert!(!root.join("plugins/EnhancedGore.asi").exists());
    action(&root, "preset", "Custom", "")?;
    assert_eq!(read(&root)?.packages, original.packages);
    for p in original.packages.values() {
        for (rel, h) in &p.files {
            if entrypoint(rel) {
                assert_eq!(digest(&root.join(rel))?, *h)
            }
        }
    }
    save(&root, STATE, &original)?;
    println!("Mirror toggles, multiplayer and restore passed");
    Ok(())
}
