//! A picture of the mods that are installed, for the F10 menu's page "Mods". Nothing here writes, moves or deletes anything.
//!
//! It reads what the launcher writes down (`ModLibrary/state.json`, `marketplace-installed.json`) and looks for loose files that neither of them has.
//! The rules for what counts as enabled are the launcher's (`launcher/src-tauri/src/mods/library.rs`, `marketplace/installer.rs`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use larp_modman::{DISABLED_DIR, DOT_DISABLED_DIR, mod_kind};
use serde_json::Value;

const STATE: &str = "ModLibrary/state.json";
const MARKETPLACE: &str = "marketplace-installed.json";
/// As the launcher has it.
const MOST_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Library,
    Marketplace,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mod {
    pub(crate) name: String,
    pub(crate) source: Source,
    pub(crate) version: Option<String>,
    pub(crate) enabled: bool,
    pub(crate) files: usize,
    /// Files that should be on the disk and are not.
    pub(crate) missing: usize,
    /// Of a loose file: where it is.
    pub(crate) place: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub(crate) mods: Vec<Mod>,
    /// The file is there and cannot be read.
    pub(crate) library_damaged: bool,
    pub(crate) marketplace_damaged: bool,
    /// A VISE plugin is enabled and `vise_core.dll` is nowhere.
    pub(crate) vise_missing: bool,
    /// Mods that get in each other's way ([`conflicts`]).
    pub(crate) problems: Vec<String>,
}

/// The snapshot of the game this program belongs to.
pub(crate) fn here() -> Snapshot {
    let Some(program) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned())) else { return Snapshot::default() };
    let root = super::tequilas(&program).unwrap_or(&program);
    let user_data = Path::new("F:/UserData");
    let elsewhere = if user_data.is_dir() {
        Some(user_data.join("tequila-launcher"))
    } else {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("app.tequila.launcher"))
    };
    let launcher = launcher_folder(root, &program, elsewhere);
    scan(&program, launcher.as_deref())
}

/// Where the launcher keeps its own files: beside itself if it is a portable one, else `elsewhere`.
fn launcher_folder(root: &Path, program: &Path, elsewhere: Option<PathBuf>) -> Option<PathBuf> {
    let portable = |dir: &Path| ["tequila-portable.txt", "vodka-portable.txt", "launcher-config.json"].iter().any(|name| dir.join(name).is_file());
    [root, program].into_iter().find(|dir| portable(dir)).map(Path::to_owned).or(elsewhere)
}

/// `program`: this program's folder, which is Tequila's or `native` in it. `launcher`: where `marketplace-installed.json` is.
pub(crate) fn scan(program: &Path, launcher: Option<&Path>) -> Snapshot {
    let root = super::tequilas(program).unwrap_or(program);
    let mut snapshot = Snapshot::default();
    // Files somebody has written down: from Tequila's folder, without `native/`, in lower case.
    let mut owned = HashSet::new();
    let mut vise = false;
    library(root, program, &mut snapshot, &mut owned, &mut vise);
    if let Some(launcher) = launcher {
        marketplace(&launcher.join(MARKETPLACE), &[root, program], &mut snapshot, &mut owned, &mut vise);
    }
    loose(root, program, &mut snapshot, &owned, &mut vise);
    snapshot.vise_missing = vise && ![root, &root.join("native"), program].iter().any(|dir| dir.join("vise_core.dll").is_file());
    // Nothing is loaded then, whatever is written down or lies where.
    if mods_off(root, program) {
        snapshot.mods.iter_mut().for_each(|m| m.enabled = false);
        snapshot.vise_missing = false;
    }
    snapshot.mods.sort_by_cached_key(|m| (m.source, m.name.to_lowercase()));
    snapshot.problems = conflicts(root);
    snapshot
}

/// `LARP_NO_MODS=1`, or an `all-off.txt` in any mods folder.
fn mods_off(root: &Path, program: &Path) -> bool {
    let named = std::env::var_os("LARP_MODS_DIR").filter(|dir| !dir.is_empty()).map(|dir| super::absolute_dir(dir.into()));
    let mut dirs = super::dirs_of(named, Some(program));
    dirs.extend([root.join("mods"), root.join("native/mods")]);
    larp_modman::env_off() || dirs.iter().any(|dir| larp_modman::is_all_off(dir))
}

/// What of the files in Tequila's folder `root` gets in each other's way. Said only: nothing is kept from loading.
pub(crate) fn conflicts(root: &Path) -> Vec<String> {
    let intimacy = std::env::var("BBC_MOD_INTIMACY").map_or(true, |value| value.trim() != "0");
    conflicts_with(root, intimacy)
}

fn conflicts_with(root: &Path, intimacy: bool) -> Vec<String> {
    let native = root.join("native");
    let mods = [root.join("mods"), native.join("mods")];
    let mut problems = Vec::new();
    if larp_modman::env_off() || mods.iter().any(|dir| larp_modman::is_all_off(dir)) {
        return problems;
    }
    let libraries = |dir: &Path| -> Vec<(String, PathBuf, u64)> {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        let files = entries.filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_lowercase();
            let path = entry.path();
            let meta = fs::metadata(&path).ok()?;
            (mod_kind(&path).is_some() && meta.is_file()).then(|| (name, path, meta.len()))
        });
        files.collect()
    };
    let in_mods: Vec<_> = mods.iter().flat_map(|dir| libraries(dir)).collect();
    let plugins: Vec<_> = [root.join("plugins"), native.join("plugins")].iter().flat_map(|dir| libraries(dir)).collect();

    let enabled = |wanted: &str| in_mods.iter().chain(&plugins).any(|(name, ..)| name == wanted);
    if intimacy && enabled("homesweethome.dll") && enabled("bbc_visf.asi") {
        problems.push("HomeSweetHome.dll and BBC_ViSF.asi both handle intimacy: set BBC_MOD_INTIMACY=0 or disable one".to_owned());
    }

    // Only files of one size can be the same: the others are not read.
    let mut same: BTreeMap<[u8; 32], BTreeSet<&str>> = BTreeMap::new();
    for (name, path, size) in &in_mods {
        if *size == 0 || !in_mods.iter().any(|(other, _, bytes)| other != name && bytes == size) {
            continue;
        }
        if let Ok(data) = fs::read(path) {
            same.entry(super::overlays::sha256(&data)).or_default().insert(name);
        }
    }
    for names in same.values().filter(|names| names.len() > 1) {
        let names: Vec<&str> = names.iter().copied().collect();
        problems.push(format!("The same mod is installed under different names: {}", names.join(", ")));
    }

    // Root against `native`, `mods` against `native\mods`: one in the root and one in `mods` may differ (a bridge and a standalone one).
    for (first, second, place) in [(root, native.as_path(), ""), (mods[0].as_path(), mods[1].as_path(), "mods\\")] {
        let hash = |dir: &Path| fs::read(dir.join("ViceHook.dll")).ok().map(|data| super::overlays::sha256(&data));
        if let (Some(a), Some(b)) = (hash(first), hash(second))
            && a != b
        {
            problems.push(format!("{place}ViceHook.dll and native\\{place}ViceHook.dll are different versions"));
        }
    }
    problems
}

/// A relative path that stays where it starts.
fn safe(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains(':') && Path::new(rel).components().all(|part| matches!(part, Component::Normal(_)))
}

fn key(rel: &str) -> String {
    let rel = rel.replace('\\', "/").to_lowercase();
    rel.strip_prefix("native/").map(str::to_owned).unwrap_or(rel)
}

fn vise_plugin(rel: &str) -> bool {
    key(rel).strip_prefix("plugins/").is_some_and(|name| name.starts_with("vise-") && name.ends_with(".asi"))
}

/// None: there is no such file.
fn json(path: &Path) -> Option<Result<Value, ()>> {
    let size = match fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(Err(())),
    };
    if size >= MOST_BYTES {
        return Some(Err(()));
    }
    Some(fs::read(path).map_err(drop).and_then(|bytes| serde_json::from_slice(&bytes).map_err(drop)))
}

fn text<'a>(of: &'a Value, name: &str) -> Option<&'a str> {
    of.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn library(root: &Path, program: &Path, snapshot: &mut Snapshot, owned: &mut HashSet<String>, vise: &mut bool) {
    let Some((base, state)) = [root, program].into_iter().find_map(|base| Some((base, json(&base.join(STATE))?))) else { return };
    let packages = match &state {
        // (A library without packages is an empty one.)
        Ok(Value::Object(state)) => match state.get("packages") {
            None => return,
            Some(packages) => packages.as_object(),
        },
        _ => None,
    };
    let Some(packages) = packages else {
        snapshot.library_damaged = true;
        return;
    };
    for (id, package) in packages {
        let (Some(enabled), Some(files)) = (package.get("enabled").and_then(Value::as_bool), package.get("files").and_then(Value::as_object)) else {
            snapshot.library_damaged = true;
            continue;
        };
        // What was found lying there and is enabled, the launcher looks for anew each time: so does `loose`.
        if enabled && package.get("manual").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let mut missing = 0;
        for rel in files.keys() {
            if !safe(rel) {
                snapshot.library_damaged = true;
                continue;
            }
            owned.insert(key(rel));
            // (A disabled package's files are taken away: that is nothing missing.)
            if enabled {
                *vise |= vise_plugin(rel);
                missing += usize::from(!base.join(rel).is_file());
            }
        }
        snapshot.mods.push(Mod {
            name: text(package, "title").unwrap_or(id).to_owned(),
            source: Source::Library,
            version: text(package, "version").map(str::to_owned),
            enabled,
            files: files.len(),
            missing,
            place: None,
        });
    }
}

/// A `.dll` or `.asi` directly in `mods/`: its name.
fn listed(path: &str) -> Option<&str> {
    let name = path.strip_prefix("mods/")?;
    (!name.contains('/') && mod_kind(Path::new(name)).is_some()).then_some(name)
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

fn marketplace(manifest: &Path, ours: &[&Path], snapshot: &mut Snapshot, owned: &mut HashSet<String>, vise: &mut bool) {
    let Some(read) = json(manifest) else { return };
    let entries = read.ok().filter(|m| m.get("version").and_then(Value::as_u64) == Some(1));
    let Some(entries) = entries.as_ref().and_then(|m| m.get("mods")).and_then(Value::as_array) else {
        snapshot.marketplace_damaged = true;
        return;
    };
    for entry in entries {
        let (Some(root), Some(files)) = (text(entry, "root").map(Path::new), entry.get("files").and_then(Value::as_array)) else {
            snapshot.marketplace_damaged = true;
            continue;
        };
        // Installed for another copy of the game.
        if !ours.iter().any(|dir| same_folder(dir, root)) {
            continue;
        }
        let paths: Vec<&str> = files.iter().filter_map(|f| text(f, "path")).filter(|p| safe(p)).collect();
        if paths.len() != files.len() {
            snapshot.marketplace_damaged = true;
        }
        let part = |name| entry.get("key").and_then(|k| text(k, name)).unwrap_or_default();
        let room = format!("marketplace-{}-{}", part("source"), part("id"));
        let with_listed = paths.iter().any(|p| listed(p).is_some());
        let (mut found, mut switches, mut enabled, mut missing) = (0, false, false, 0);
        for &path in &paths {
            // Where it waits while the mod is disabled; none: it stays where it is.
            let waiting: Vec<String> = [DISABLED_DIR, DOT_DISABLED_DIR]
                .iter()
                .filter_map(|disabled| match listed(path) {
                    Some(name) => Some(format!("mods/{disabled}/{name}")),
                    None if path.starts_with("mods/") && with_listed => None,
                    None => Some(format!("mods/{disabled}/{room}/{path}")),
                })
                .collect();
            owned.insert(key(path));
            owned.extend(waiting.iter().map(|w| key(w)));
            let on = root.join(path).is_file();
            let off = !on && waiting.iter().any(|w| safe(w) && root.join(w).is_file());
            if on || off {
                found += 1;
                if !waiting.is_empty() {
                    switches = true;
                    enabled |= on;
                }
            } else {
                missing += 1;
            }
        }
        // Nothing of it is left, or only settings: it was removed, as the launcher sees it.
        if found == 0 || !switches {
            continue;
        }
        *vise |= enabled && paths.iter().any(|p| vise_plugin(p));
        snapshot.mods.push(Mod {
            name: text(entry, "title").unwrap_or("?").to_owned(),
            source: Source::Marketplace,
            version: text(entry, "version").map(str::to_owned),
            enabled,
            files: paths.len(),
            missing,
            place: None,
        });
    }
}

/// VISE's own files, as far as its bundle's manifest names them.
fn vise_own(bases: &[PathBuf]) -> HashSet<String> {
    let mut own: HashSet<String> = ["vise_core.dll", "vicehook.dll", "xinput1_4.dll"].map(str::to_owned).into();
    for base in bases {
        let Some(Ok(bundle)) = json(&base.join("mods/vise-bundle.json")) else { continue };
        let plugins = bundle.get("bundled_plugins").and_then(Value::as_array);
        own.extend(plugins.into_iter().flatten().filter_map(Value::as_str).map(key));
    }
    own
}

fn loose(root: &Path, program: &Path, snapshot: &mut Snapshot, owned: &HashSet<String>, vise: &mut bool) {
    let mut bases = vec![root.to_owned(), root.join("native")];
    if !bases.iter().any(|base| same_folder(base, program)) {
        bases.push(program.to_owned());
    }
    let vise_own = vise_own(&bases);
    // By the place from its base, so that a copy in `native/` is the same mod.
    let mut found: BTreeMap<String, Mod> = BTreeMap::new();
    for base in &bases {
        let on = ["mods", "plugins"].map(|folder| (folder.to_owned(), true));
        let off = ["mods", "plugins"].iter().flat_map(|folder| [DISABLED_DIR, DOT_DISABLED_DIR].map(|off| (format!("{folder}/{off}"), false)));
        for (folder, enabled) in on.into_iter().chain(off) {
            for entry in fs::read_dir(base.join(&folder)).into_iter().flatten().flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
                if mod_kind(Path::new(&name)).is_none() || !entry.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let at = key(&format!("{folder}/{name}"));
                // (Plugins of VISE need its core also when nobody has them written down.)
                *vise |= enabled && !owned.contains(&at) && vise_plugin(&at);
                if owned.contains(&at) || vise_own.contains(&at) || vise_own.contains(&name.to_lowercase()) {
                    continue;
                }
                let path = base.join(&folder).join(&name);
                let place = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                found
                    .entry(at)
                    .and_modify(|m| m.files += 1)
                    .or_insert(Mod { name, source: Source::Manual, version: None, enabled, files: 1, missing: 0, place: Some(place) });
            }
        }
    }
    snapshot.mods.extend(found.into_values());
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("tequila-installed-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn put(&self, rel: &str, bytes: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn named<'a>(snapshot: &'a Snapshot, name: &str) -> &'a Mod {
        snapshot.mods.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("no {name}: {:?}", snapshot.mods))
    }

    const LIBRARY: &str = r#"{"packages":{
        "one":{"id":"one","title":"One","version":"1.2","enabled":true,"manual":false,"files":{"plugins/one.asi":"aa","mods/stream/missing.ytd":"bb"}},
        "two":{"id":"two","title":"Two","version":"","enabled":false,"manual":false,"files":{"plugins/two.asi":"cc"}},
        "old":{"id":"old","title":"old.asi","version":"","enabled":true,"manual":true,"files":{"plugins/old.asi":""}}
    },"safe":false}"#;

    #[test]
    fn the_librarys_packages_and_what_is_missing_of_them() {
        let folder = Folder::new("library");
        folder.put(STATE, LIBRARY);
        folder.put("plugins/one.asi", "");
        folder.put("plugins/old.asi", "");
        let snapshot = scan(&folder.0, None);
        assert!(!snapshot.library_damaged && !snapshot.vise_missing);
        assert_eq!(snapshot.mods.len(), 3);
        let one = named(&snapshot, "One");
        assert_eq!((one.source, one.version.as_deref(), one.enabled, one.files, one.missing), (Source::Library, Some("1.2"), true, 2, 1));
        let two = named(&snapshot, "Two");
        assert_eq!((two.version.as_deref(), two.enabled, two.missing), (None, false, 0));
        // An enabled manual one is what lies there, not what was written down.
        assert_eq!(named(&snapshot, "old.asi").source, Source::Manual);
    }

    #[test]
    fn a_damaged_library_is_said_and_the_files_still_show() {
        let folder = Folder::new("damaged");
        folder.put("plugins/one.asi", "");
        for bad in ["{not json", "[]", r#"{"packages":7}"#] {
            folder.put(STATE, bad);
            let snapshot = scan(&folder.0, Some(&folder.0));
            assert!(snapshot.library_damaged, "{bad}");
            assert_eq!(named(&snapshot, "one.asi").source, Source::Manual);
        }
        folder.put(STATE, "{}");
        folder.put(MARKETPLACE, "{");
        let snapshot = scan(&folder.0, Some(&folder.0));
        assert!(!snapshot.library_damaged && snapshot.marketplace_damaged);
    }

    fn manifest(root: &Path) -> String {
        let root = serde_json::to_string(&root.to_string_lossy()).unwrap();
        let entry = |id: &str, title: &str, root: &str, paths: &[&str]| {
            let files: Vec<_> = paths.iter().map(|p| format!(r#"{{"path":"{p}","sha256":""}}"#)).collect();
            format!(r#"{{"key":{{"source":"gb","id":"{id}"}},"root":{root},"title":"{title}","version":"2","files":[{}]}}"#, files.join(","))
        };
        let mods = [
            entry("a", "On", &root, &["mods/on.asi", "mods/on.ini", "plugins/on.dll"]),
            entry("b", "Off", &root, &["mods/off.asi", "plugins/off.dll"]),
            entry("c", "Gone", &root, &["mods/gone.asi"]),
            entry("d", "Elsewhere", r#""X:/another""#, &["mods/on.asi"]),
        ];
        format!(r#"{{"version":1,"mods":[{}]}}"#, mods.join(","))
    }

    #[test]
    fn the_marketplaces_files_are_not_manual_ones_too() {
        let folder = Folder::new("marketplace");
        folder.put(MARKETPLACE, &manifest(&folder.0));
        folder.put("mods/on.asi", "");
        folder.put("plugins/on.dll", "");
        folder.put("native/plugins/on.dll", "");
        folder.put("mods/disabled/off.asi", "");
        folder.put("mods/disabled/marketplace-gb-b/plugins/off.dll", "");
        let snapshot = scan(&folder.0, Some(&folder.0));
        assert!(!snapshot.marketplace_damaged);
        assert_eq!(snapshot.mods.len(), 2, "{:?}", snapshot.mods);
        let on = named(&snapshot, "On");
        assert_eq!((on.source, on.enabled, on.files, on.missing), (Source::Marketplace, true, 3, 1));
        let off = named(&snapshot, "Off");
        assert_eq!((off.enabled, off.missing, off.version.as_deref()), (false, 0, Some("2")));
    }

    #[test]
    fn loose_files_are_manual_once_each_and_vises_own_are_not() {
        let folder = Folder::new("loose");
        folder.put("mods/a.asi", "");
        folder.put("native/mods/a.asi", "");
        folder.put("native/plugins/b.dll", "");
        folder.put("mods/disabled/c.asi", "");
        folder.put("mods/readme.txt", "");
        folder.put("mods/vise-bundle.json", r#"{"bundled_plugins":["plugins/vise-menu.asi"]}"#);
        folder.put("plugins/vise-menu.asi", "");
        let snapshot = scan(&folder.0, Some(&folder.0));
        let seen: Vec<_> = snapshot.mods.iter().map(|m| (m.name.as_str(), m.source, m.enabled, m.files)).collect();
        assert_eq!(seen, [("a.asi", Source::Manual, true, 2), ("b.dll", Source::Manual, true, 1), ("c.asi", Source::Manual, false, 1)]);
        assert_eq!(named(&snapshot, "b.dll").place.as_deref(), Some("native/plugins/b.dll"));
        assert!(snapshot.vise_missing, "a VISE plugin without its core");
        folder.put("native/vise_core.dll", "");
        assert!(!scan(&folder.0, None).vise_missing);
    }

    #[test]
    fn disabled_plugins_are_shown() {
        let folder = Folder::new("disabled-plugins");
        folder.put("plugins/disabled/a.asi", "");
        folder.put("native/plugins/.disabled/vise-b.asi", "");
        let snapshot = scan(&folder.0, None);
        let seen: Vec<_> = snapshot.mods.iter().map(|m| (m.name.as_str(), m.enabled)).collect();
        assert_eq!(seen, [("a.asi", false), ("vise-b.asi", false)]);
        assert!(!snapshot.vise_missing);
    }

    #[test]
    fn all_off_shows_nothing_as_enabled() {
        let folder = Folder::new("all-off");
        folder.put(STATE, LIBRARY);
        folder.put("mods/loose.asi", "");
        folder.put("plugins/vise-x.asi", "");
        folder.put("native/mods/all-off.txt", "");
        let snapshot = scan(&folder.0, None);
        assert_eq!(snapshot.mods.len(), 4, "{:?}", snapshot.mods);
        assert!(snapshot.mods.iter().all(|m| !m.enabled) && !snapshot.vise_missing);
    }

    #[test]
    fn conflicts_are_said_and_a_bridge_beside_a_standalone_one_is_none() {
        let folder = Folder::new("conflicts");
        folder.put("ViceHook.dll", "bridge");
        folder.put("mods/ViceHook.dll", "standalone");
        folder.put("mods/disabled/copy.asi", "standalone");
        assert!(conflicts_with(&folder.0, true).is_empty());

        folder.put("mods/HomeSweetHome.dll", "home");
        folder.put("mods/BBC_ViSF.asi", "visf");
        folder.put("native/mods/other.asi", "home");
        folder.put("native/ViceHook.dll", "newer");
        folder.put("native/mods/ViceHook.dll", "newer");
        let said = conflicts_with(&folder.0, true);
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(said[1].ends_with("homesweethome.dll, other.asi"), "{said:?}");
        assert_eq!(conflicts_with(&folder.0, false).len(), 3);

        folder.put("mods/all-off.txt", "");
        assert!(conflicts_with(&folder.0, true).is_empty());
    }

    #[test]
    fn nothing_there_is_nothing_shown() {
        let folder = Folder::new("empty");
        for program in [folder.0.clone(), folder.0.join("not/there")] {
            let snapshot = scan(&program, Some(&program));
            assert!(snapshot.mods.is_empty() && !snapshot.library_damaged && !snapshot.marketplace_damaged && !snapshot.vise_missing);
        }
        fs::create_dir_all(folder.0.join("mods")).unwrap();
        assert!(scan(&folder.0, None).mods.is_empty());
    }

    #[test]
    fn from_native_and_from_tequilas_folder_it_is_the_same() {
        let folder = Folder::new("roots");
        folder.put(STATE, LIBRARY);
        folder.put("plugins/one.asi", "");
        folder.put("mods/loose.asi", "");
        folder.put("native/mods/inner.asi", "");
        folder.put("tequila-portable.txt", "");
        let native = folder.0.join("Native");
        fs::create_dir_all(folder.0.join("native")).unwrap();
        for program in [folder.0.clone(), native.clone()] {
            let names: Vec<_> = scan(&program, None).mods.into_iter().map(|m| m.name).collect();
            assert_eq!(names, ["One", "Two", "inner.asi", "loose.asi"], "{program:?}");
        }
        assert_eq!(launcher_folder(&folder.0, &native, Some("else".into())), Some(folder.0.clone()));
        fs::remove_file(folder.0.join("tequila-portable.txt")).unwrap();
        assert_eq!(launcher_folder(&folder.0, &native, Some("else".into())), Some("else".into()));
    }
}
