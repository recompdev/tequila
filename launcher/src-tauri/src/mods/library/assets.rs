//! VISE reads loose assets relative to the running executable. Native runs
//! one directory below the launcher. Keep both placements in one package so
//! the normal transaction, conflict checks and rollback cover both copies.
use super::*;

const STREAM: &[&str] = &[
    "zdd", "ztd", "zdr", "zbn", "zcd", "zft", "zpt", "zvr", "zmap", "ztyp", "zfd", "zmmd", "zmt",
];
/// Loose data that can lie in any asset folder. Plugins, programs, logs and
/// `.ini` or `.txt` control files are on none of these lists.
const DATA: &[&str] = &["panim", "wav", "ogg", "json", "bin", "xml", "meta"];
/// Also found in the folders that have no format of their own.
const MEDIA: &[&str] = &[
    "dgtex", "mp3", "flac", "opus", "awc", "rel", "dat", "png", "jpg", "jpeg", "webp", "dds",
    "ttf", "otf", "rpf", "ytd", "ydr", "ymt", "yft",
];

pub(super) fn recognized(rel: &str) -> bool {
    let Some((base, rest)) = rel.split_once('/') else {
        return false;
    };
    let Some((dir, file)) = rest.split_once('/') else {
        return false;
    };
    let is = |list: &[&str]| install::has_extension(file, list);
    install::same(base, "mods")
        && match dir.to_ascii_lowercase().as_str() {
            "textures" => is(&["dgtex"]) || is(DATA),
            "stream" => is(STREAM) || is(DATA),
            "audio" | "fonts" | "intimacy" | "rpf" | "common" => {
                is(STREAM) || is(DATA) || is(MEDIA)
            }
            _ => false,
        }
}

/// A file name that only a mod's content has, wherever an archive puts it.
pub(super) fn content(file: &str) -> bool {
    install::has_extension(file, &["asi", "dll", "lua", "luau", "dxbc", "dgtex", "panim", "rpf"])
        || install::has_extension(file, STREAM)
}

pub(super) fn active_file(rel: &str) -> bool {
    recognized(rel.strip_prefix("native/").unwrap_or(rel))
}

/// Whether the loader that reads files beside Native is there, or about to be.
fn runner(root: &Path, lib: &Library) -> bool {
    root.join("native/vise_core.dll").is_file()
        || lib
            .packages
            .values()
            .any(|p| p.enabled && p.files.contains_key("native/vise_core.dll"))
}

/// What Native reads from its own folder.
fn mirrored(rel: &str) -> bool {
    recognized(rel)
        || ["scripts/", "plugins/", "profiles/", "packages/"]
            .iter()
            .any(|a| rel.starts_with(a))
        || bundle::private(rel).is_some()
}

/// Gives a package being installed the Native copies of its assets. `admit` and
/// `apply` then treat them like its other files.
pub(super) fn mirror_incoming(root: &Path, lib: &Library, p: &mut Package) -> Result<()> {
    if !runner(root, lib) && !p.files.contains_key("native/vise_core.dll") {
        return Ok(());
    }
    let mut copies = Files::new();
    for (rel, hash) in p.files.iter().filter(|(rel, _)| recognized(rel)) {
        let target = format!("native/{rel}");
        if !p.files.keys().any(|n| install::same(n, &target)) {
            policy(&target)?;
            check(root, &target)?;
            copies.insert(target, hash.clone());
        }
    }
    p.files.extend(copies);
    Ok(())
}

/// The content the Native copy of `rel` gets, or `None` when its place is taken.
fn vacant(root: &Path, rel: &str, target: &str, hash: &str) -> Result<Option<String>> {
    if policy(target).is_err() {
        return Ok(None);
    }
    let Ok(path) = check(root, target) else {
        return Ok(None);
    };
    if path.ancestors().skip(1).any(|a| a.is_file()) {
        return Ok(None);
    }
    let source = check(root, rel)?;
    // Native gets the settings as the player has them.
    let wanted = if config_file(rel) && source.is_file() {
        remember(root, &source)?
    } else {
        hash.to_owned()
    };
    Ok(match path.try_exists() {
        Ok(false) => Some(wanted),
        Ok(true) if path.is_file() && digest(&path)? == wanted => Some(wanted),
        _ => None,
    })
}

/// Adds the missing Native copies of the library's packages. One whose place is
/// taken is skipped and noted, so that it never stops a change.
pub(super) fn mirror(root: &Path, lib: &mut Library, notes: &mut Vec<String>) -> Result<bool> {
    if !runner(root, lib) {
        return Ok(false);
    }
    let claimed = claimed(&installer::claims(root));
    let owned: Set<String> = lib
        .packages
        .values()
        .flat_map(|p| p.files.keys().map(|r| filekey(r)))
        .collect();
    let mut changed = false;
    let mut skipped = Vec::new();
    for package in lib.packages.values_mut().filter(|p| !p.manual) {
        let mine: Set<String> = package.files.keys().map(|r| filekey(r)).collect();
        let mut missing = Files::new();
        for (rel, hash) in &package.files {
            let target = format!("native/{rel}");
            let key = filekey(&target);
            if !mirrored(rel) || mine.contains(&key) {
                continue;
            }
            let free = !owned.contains(&key) && !claimed.contains_key(&key);
            match free.then(|| vacant(root, rel, &target, hash)).transpose()?.flatten() {
                Some(hash) => {
                    missing.insert(target, hash);
                }
                None => skipped.push(target),
            }
        }
        changed |= !missing.is_empty();
        package.files.extend(missing);
    }
    if !skipped.is_empty() {
        notes.push(format!(
            "Left {} file(s) in the native folder as they were, because other files are there: {}",
            skipped.len(),
            skipped.into_iter().take(3).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(changed)
}

const MIRROR_STATE: &str = "native/.tequila-mirror.json";
const NATIVE_ROOT_FOLDERS: &[&str] = &["plugins", "scripts", "packages", "MissionReplay"];

#[derive(Default, Clone, Serialize, Deserialize)]
struct MirrorState {
    files: Map<String, MirrorEntry>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct MirrorEntry {
    source: String,
    #[serde(default)]
    len: u64,
    #[serde(default)]
    sha256: String,
}

pub(super) fn tracked_mirrors(root: &Path) -> Set<String> {
    let Ok(path) = check(root, MIRROR_STATE) else {
        return Set::new();
    };
    let Ok(bytes) = fs::read(path) else {
        return Set::new();
    };
    let Ok(state) = serde_json::from_slice::<MirrorState>(&bytes) else {
        return Set::new();
    };
    state.files.keys().map(|rel| filekey(rel)).collect()
}

pub(super) fn has_native_runtime(root: &Path) -> bool {
    root.join("native/vise_core.dll").is_file() || root.join("native/ViceHook.dll").is_file()
}

#[cfg(test)]
pub(crate) fn init_test_native_runtime(root: &Path) -> Result<()> {
    let dir = root.join("native");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("vise_core.dll"), b"native")?;
    Ok(())
}

fn is_ignored_mirror_name(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("disabled")
        || name.eq_ignore_ascii_case("removed")
        || name.eq_ignore_ascii_case("compat-auto-off")
        || name.eq_ignore_ascii_case("all-off.txt")
        || name.eq_ignore_ascii_case("order.txt")
        || name.eq_ignore_ascii_case("disabled.txt")
}

fn is_runtime_log_or_temp(name: &str) -> bool {
    install::has_extension(name, &["log", "tmp"])
}

fn walk_mirror_dir(
    root: &Path,
    rel_dir: &str,
    managed_root: &Set<String>,
    native_owned: &Set<String>,
    profiles_only_json: bool,
    out: &mut Map<String, (String, String)>,
) -> Result<()> {
    let dir_path = match check(root, rel_dir) {
        Ok(p) if p.is_dir() => p,
        _ => return Ok(()),
    };
    let mut entries: Vec<_> = fs::read_dir(&dir_path)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if is_ignored_mirror_name(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if let Ok(meta) = entry.path().symlink_metadata()
                && meta.file_attributes() & 0x400 != 0
            {
                continue;
            }
        }
        if ft.is_symlink() {
            continue;
        }
        let rel = format!("{rel_dir}/{name}");
        if ft.is_dir() {
            if profiles_only_json {
                continue;
            }
            walk_mirror_dir(root, &rel, managed_root, native_owned, false, out)?;
        } else if ft.is_file() {
            if is_runtime_log_or_temp(&name)
                || (profiles_only_json && !install::has_extension(&name, &["json"]))
            {
                continue;
            }
            let target = format!("native/{rel}");
            let rkey = filekey(&rel);
            let tkey = filekey(&target);
            if managed_root.contains(&rkey) || native_owned.contains(&tkey) {
                continue;
            }
            if check(root, &rel).is_err()
                || check(root, &target).is_err()
                || policy(&target).is_err()
            {
                continue;
            }
            out.entry(tkey).or_insert((rel, target));
        }
    }
    Ok(())
}

fn collect_active_sources(
    root: &Path,
    lib: Option<&Library>,
    clear_only: bool,
) -> Result<(Map<String, (String, String)>, Set<String>)> {
    let mut managed_root = Set::new();
    let mut native_owned = Set::new();
    if let Some(lib) = lib {
        for p in lib.packages.values() {
            for rel in p.files.keys().chain(p.shared.keys()) {
                let k = filekey(rel);
                if rel.starts_with("native/") {
                    native_owned.insert(k);
                } else if !p.manual {
                    managed_root.insert(k);
                }
            }
        }
    }
    if clear_only {
        return Ok((Map::new(), native_owned));
    }
    let mut desired = Map::new();
    for top in NATIVE_ROOT_FOLDERS {
        walk_mirror_dir(root, top, &managed_root, &native_owned, false, &mut desired)?;
    }
    walk_mirror_dir(root, "profiles", &managed_root, &native_owned, true, &mut desired)?;

    // Mirror active subdirectories of `mods/` (`stream/`, `rpf/`, `fonts/`, `textures/`,
    // `CarbonVI/`, `LeonidaMap/`, `MissionReplay/`, `WardrobeStudio/`, etc.) so `vise-vfs`
    // and data-loading mods see the exact same `mods/` tree from `native/mods/`. Top-level
    // `.asi`/`.dll` mods directly in `mods/` are already scanned from `<root>/mods/` by `tequila-pc`.
    if let Ok(mods_dir) = check(root, "mods")
        && mods_dir.is_dir()
    {
        let mut subdirs: Vec<_> = fs::read_dir(&mods_dir)?.flatten().collect();
        subdirs.sort_by_key(|e| e.file_name());
        for entry in subdirs {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if is_ignored_mirror_name(&name) {
                continue;
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            walk_mirror_dir(
                root,
                &format!("mods/{name}"),
                &managed_root,
                &native_owned,
                false,
                &mut desired,
            )?;
        }
    }
    Ok((desired, native_owned))
}

fn prune_empty_mirror_parents(root: &Path, mut dir: Option<&Path>) {
    let native_root = root.join("native");
    while let Some(folder) = dir {
        if folder == native_root || !folder.starts_with(&native_root) {
            break;
        }
        if fs::remove_dir(folder).is_err() {
            break;
        }
        dir = folder.parent();
    }
}

fn link_or_copy(src: &Path, dst: &Path, src_rel: &str, len: u64) -> Result<MirrorEntry> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = dst.symlink_metadata() {
        ensure!(
            meta.is_file() && !meta.file_type().is_symlink(),
            "Refusing to replace non-regular mirror target {}",
            dst.display()
        );
        fs::remove_file(dst)?;
    }
    if fs::hard_link(src, dst).is_ok() {
        return Ok(MirrorEntry {
            source: src_rel.to_owned(),
            len,
            sha256: String::new(),
        });
    }
    let sha = digest(src)?;
    let parent = dst.parent().context("No mirror parent")?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::copy(&mut fs::File::open(src)?, tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    tmp.persist(dst)?;
    Ok(MirrorEntry {
        source: src_rel.to_owned(),
        len,
        sha256: sha,
    })
}

/// Keeps `<root>/native` synchronized with active Marketplace mods, manual scripts/plugins/
/// packages, and `mods/` asset folders using hard links where possible (falling back to copies),
/// and prunes files that were disabled, removed, or superseded. Leaves Native's own files and
/// `ModLibrary`-owned `native/` files untouched.
pub(super) fn sync_native(root: &Path, lib: Option<&Library>, clear_only: bool) -> Result<()> {
    if !has_native_runtime(root) {
        return Ok(());
    }
    install::check_writable(&root.join("mods"))?;

    let (desired, native_owned) = collect_active_sources(root, lib, clear_only)?;
    let state_path = check(root, MIRROR_STATE)?;
    let mut state: MirrorState = if state_path.is_file() {
        serde_json::from_slice(&fs::read(&state_path)?).unwrap_or_default()
    } else {
        MirrorState::default()
    };
    let mut changed = false;

    // 1. Prune tracked mirrors that are no longer active (disabled, uninstalled, safe mode, or ModLibrary-owned).
    let keys: Vec<String> = state.files.keys().cloned().collect();
    for tracked_rel in keys {
        let tkey = filekey(&tracked_rel);
        if desired.contains_key(&tkey) && !native_owned.contains(&tkey) {
            continue;
        }
        let Some(entry) = state.files.remove(&tracked_rel) else {
            continue;
        };
        changed = true;
        if let Ok(dst) = check(root, &tracked_rel)
            && dst.is_file()
        {
            let same_link = check(root, &entry.source)
                .ok()
                .filter(|s| s.is_file())
                .is_some_and(|s| same_file::is_same_file(&s, &dst).unwrap_or(false));
            let same_copy = !entry.sha256.is_empty()
                && digest(&dst).ok().as_deref() == Some(entry.sha256.as_str());
            let source_gone_unmodified = entry.sha256.is_empty()
                && dst.metadata().ok().is_some_and(|m| m.len() == entry.len)
                && check(root, &entry.source).map_or(true, |s| !s.exists());
            if same_link || same_copy || source_gone_unmodified {
                let _ = fs::remove_file(&dst);
                prune_empty_mirror_parents(root, dst.parent());
            }
        }
    }

    // 2. Link/copy missing or updated active sources without clobbering pre-existing untracked files.
    let mut tracked_by_key: Map<String, String> = state
        .files
        .keys()
        .map(|k| (filekey(k), k.clone()))
        .collect();
    for (tkey, (src_rel, target_rel)) in desired {
        let src = check(root, &src_rel)?;
        let dst = check(root, &target_rel)?;
        if !src.is_file() || dst.is_dir() {
            continue;
        }
        let tracked_key = tracked_by_key.get(&tkey).cloned();
        if dst.symlink_metadata().is_ok() && tracked_key.is_none() {
            // Pre-existing file in `native/` not owned by our mirror (e.g. Native VISE plugins or user file).
            continue;
        }
        let src_len = src.metadata()?.len();
        if let Some(prev_key) = tracked_key {
            let prev = state.files.get(&prev_key).cloned();
            if dst.is_file() && same_file::is_same_file(&src, &dst).unwrap_or(false) {
                if prev.as_ref().is_some_and(|e| e.source != src_rel || e.len != src_len) {
                    state.files.insert(
                        prev_key,
                        MirrorEntry {
                            source: src_rel,
                            len: src_len,
                            sha256: String::new(),
                        },
                    );
                    changed = true;
                }
                continue;
            }
            if dst.is_file()
                && let Some(e) = &prev
                && !e.sha256.is_empty()
                && digest(&src).ok().as_deref() == Some(e.sha256.as_str())
                && digest(&dst).ok().as_deref() == Some(e.sha256.as_str())
            {
                continue;
            }
            if prev_key != target_rel {
                state.files.remove(&prev_key);
                if let Ok(old_dst) = check(root, &prev_key)
                    && old_dst.is_file()
                {
                    let _ = fs::remove_file(&old_dst);
                }
            }
        }
        let entry = link_or_copy(&src, &dst, &src_rel, src_len)?;
        state.files.insert(target_rel.clone(), entry);
        tracked_by_key.insert(tkey, target_rel);
        changed = true;
    }

    if changed || (!state.files.is_empty() && !state_path.is_file()) {
        if state.files.is_empty() {
            if state_path.is_file() {
                let _ = fs::remove_file(state_path);
            }
        } else {
            save(root, MIRROR_STATE, &state)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODEL: &str = "mods/stream/roads/sign.zdr";
    const TYPE: &str = "mods/stream/addon/bar.ztyp";
    const TEX: &str = "mods/textures/brands/ad.dgtex";

    fn put(base: &Path, rel: &str, data: &[u8]) -> Result<()> {
        let path = base.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
        Ok(())
    }

    fn pack(root: &Path) -> Result<PathBuf> {
        let src = root.join("city");
        for rel in [MODEL, TYPE, TEX] {
            put(&src.join("bin"), rel, b"one")?;
        }
        Ok(src)
    }

    #[test]
    fn asset_only_package_updates_rolls_back_and_toggles_both_layouts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        put(root, "native/vise_core.dll", b"installed")?;
        let src = pack(root)?;
        put(&src, "bin/mods/unrelated.ini", b"ignore")?;
        add(root, std::slice::from_ref(&src), false, None)?;
        let lib = read(root)?;
        let id = &lib.last;
        assert_eq!(lib.packages[id].files.len(), 6);
        assert!(!root.join("mods/unrelated.ini").exists());
        put(&src.join("bin"), TEX, b"two")?;
        add(root, &[src], true, None)?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"two");
        action(root, "rollback", id, "")?;
        for op in ["toggle", "toggle", "remove", "rollback"] {
            action(root, op, id, "")?;
            let active = read(root)?.packages.get(id).is_some_and(|p| p.enabled);
            for base in [root.to_owned(), root.join("native")] {
                for rel in [MODEL, TYPE, TEX] {
                    assert_eq!(base.join(rel).exists(), active);
                    if active {
                        assert_eq!(fs::read(base.join(rel))?, b"one");
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn existing_packages_migrate_once_without_overwriting_manual_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = pack(root)?;
        put(&src, "bin/scripts/places.luau", b"script")?;
        add(root, &[src], false, None)?;
        let mut cmd = std::process::Command::new("unused");
        prepare(&mut cmd, root)?;
        assert!(!root.join("native").join(MODEL).exists());
        let before = fs::read(root.join(STATE))?;
        put(root, "native/vise_core.dll", b"installed")?;
        let manual = root.join("native").join(TEX);
        put(&root.join("native"), TEX, b"mine")?;
        prepare(&mut cmd, root)?;
        assert_ne!(fs::read(root.join(STATE))?, before);
        assert_eq!(fs::read(&manual)?, b"mine");
        assert_eq!(fs::read(root.join("native").join(MODEL))?, b"one");
        assert_eq!(fs::read(root.join("native/scripts/places.luau"))?, b"script");
        fs::remove_file(&manual)?;
        prepare(&mut cmd, root)?;
        assert_eq!(fs::read(&manual)?, b"one");
        let migrated = fs::read(root.join(STATE))?;
        assert_eq!(fs::read(root.join("native").join(MODEL))?, b"one");
        prepare(&mut cmd, root)?;
        assert_eq!(fs::read(root.join(STATE))?, migrated);
        Ok(())
    }

    #[test]
    fn files_copied_by_hand_are_taken_over() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let id = read(root)?.last;
        put(root, "native/vise_core.dll", b"installed")?;
        for rel in [MODEL, TYPE, TEX] {
            put(&root.join("native"), rel, b"one")?;
        }
        prepare(&mut std::process::Command::new("unused"), root)?;
        action(root, "toggle", &id, "")?;
        assert!(!root.join("native").join(TEX).exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"one");
        Ok(())
    }

    #[test]
    fn a_changed_file_of_a_disabled_package_is_left_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let mut old = read(root)?;
        let id = old.last.clone();
        old.packages.get_mut(&id).unwrap().enabled = false;
        save(root, STATE, &old)?;
        put(root, TEX, b"mine")?;
        put(root, "native/vise_core.dll", b"installed")?;
        prepare(&mut std::process::Command::new("unused"), root)?;
        assert_eq!(fs::read(root.join(TEX))?, b"mine");
        assert!(!root.join(MODEL).exists());
        Ok(())
    }

    #[test]
    fn disabled_legacy_package_stays_disabled_until_enabled() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let mut old = read(root)?;
        let id = old.last.clone();
        old.packages.get_mut(&id).unwrap().enabled = false;
        save(root, STATE, &old)?;
        put(root, "native/vise_core.dll", b"installed")?;
        prepare(&mut std::process::Command::new("unused"), root)?;
        assert!(!root.join(TEX).exists());
        assert!(!root.join("native").join(TEX).exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"one");
        Ok(())
    }

    #[test]
    fn enabling_the_runner_mirrors_older_mods_and_skips_taken_places() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("older");
        put(&src, "scripts/a.luau", b"a")?;
        put(&src, "mods/audio/hit.wav", b"wav")?;
        put(&src, "mods/common/table.meta", b"meta")?;
        add(root, &[src], false, None)?;
        put(root, "native/scripts/a.luau", b"theirs")?;
        put(root, "native/mods/common/table.meta", b"meta")?;
        let runner = root.join("runner");
        put(&runner, "vise_core.dll", &pe::sample::dll(&[]))?;
        put(&runner, "plugins/vise-luau.asi", &pe::sample::dll(&[]))?;
        let out = add(root, &[runner], false, None)?;
        assert!(out.notes.iter().any(|n| n.starts_with("Left 1 file(s)")), "{:?}", out.notes);
        assert_eq!(fs::read(root.join("native/scripts/a.luau"))?, b"theirs");
        assert_eq!(fs::read(root.join("native/mods/audio/hit.wav"))?, b"wav");
        let lib = read(root)?;
        let older = lib.packages.values().find(|p| p.id != "vise").unwrap();
        assert!(older.files.contains_key("native/mods/common/table.meta"));
        assert!(!older.files.contains_key("native/scripts/a.luau"));
        Ok(())
    }

    #[test]
    fn only_vise_data_in_the_expected_directories_is_mirrored() {
        assert!(recognized("mods/Stream/A/B.ZMAP"));
        assert!(recognized("mods/Textures/Name.DGTEX"));
        for rel in [
            "mods/audio/a.wav",
            "mods/fonts/a.ttf",
            "mods/intimacy/x/a.panim",
            "mods/rpf/a.rpf",
            "mods/common/a.meta",
            "mods/stream/a.panim",
            "mods/textures/a.json",
        ] {
            assert!(recognized(rel), "{rel}");
        }
        for rel in [
            "mods/streaming/a.zdr",
            "mods/stream/a.dll",
            "mods/stream/a.ini",
            "mods/stream/a.dgtex",
            "mods/textures/a.zdr",
            "mods/textures/a.png",
            "mods/other/a.dgtex",
            "native/mods/stream/a.zdr",
            "mods/audio/a.asi",
            "mods/audio/a.dll",
            "mods/audio/a.exe",
            "mods/audio/a.log",
            "mods/common/a.ini",
            "mods/common/a.txt",
            "mods/common/a.luau",
            "mods/compat/a.bin",
            "mods/removed/a.wav",
            "mods/disabled/a.wav",
        ] {
            assert!(!recognized(rel), "{rel}");
        }
    }

    #[test]
    fn sync_native_mirrors_plugins_scripts_packages_and_mods_and_prunes_on_clear() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        put(root, "native/vise_core.dll", b"native-vise")?;
        // Pre-existing untracked Native runtime plugin must never be overwritten or removed.
        put(root, "native/plugins/vise-menu.asi", b"native-menu")?;
        put(root, "plugins/vise-menu.asi", b"classic-menu")?;
        put(root, "plugins/ExtendedShops.asi", b"shop-asi")?;
        put(root, "plugins/ExtendedShops/logo.png", b"png")?;
        put(root, "scripts/tennis_anyone.luau", b"tennis")?;
        put(root, "packages/better_preview/vise.mod.json", b"{}")?;
        put(root, "mods/stream/addon/tennis_1.zcd", b"zcd")?;
        put(root, "mods/fonts/Figtree.ttf", b"ttf")?;
        put(root, "mods/rpf/data.rpf", b"rpf")?;
        put(root, "mods/WardrobeStudio/logos/a.png", b"wlogo")?;
        put(root, "mods/MissionReplay/stages.txt", b"stages")?;
        put(root, "mods/CarbonVI.asi", b"root-asi")?;
        put(root, "mods/disabled/secret.asi", b"off")?;

        sync_native(root, None, false)?;

        // Pre-existing Native file stays untouched.
        assert_eq!(fs::read(root.join("native/plugins/vise-menu.asi"))?, b"native-menu");
        // Mirrored plugins, scripts, packages, and mods subdirs appear in `native/`.
        for (rel, expected) in [
            ("native/plugins/ExtendedShops.asi", b"shop-asi".as_slice()),
            ("native/plugins/ExtendedShops/logo.png", b"png".as_slice()),
            ("native/scripts/tennis_anyone.luau", b"tennis".as_slice()),
            ("native/packages/better_preview/vise.mod.json", b"{}".as_slice()),
            ("native/mods/stream/addon/tennis_1.zcd", b"zcd".as_slice()),
            ("native/mods/fonts/Figtree.ttf", b"ttf".as_slice()),
            ("native/mods/rpf/data.rpf", b"rpf".as_slice()),
            ("native/mods/WardrobeStudio/logos/a.png", b"wlogo".as_slice()),
            ("native/mods/MissionReplay/stages.txt", b"stages".as_slice()),
        ] {
            assert_eq!(fs::read(root.join(rel))?, expected, "{rel}");
        }
        // Top-level `mods/*.asi` (already loaded from root mods/ by tequila-pc) and `disabled/` are excluded.
        assert!(!root.join("native/mods/CarbonVI.asi").exists());
        assert!(!root.join("native/mods/disabled/secret.asi").exists());

        // Safe / Vanilla / all-off prunes mirrored files without touching Native's own runtime.
        sync_native(root, None, true)?;
        assert_eq!(fs::read(root.join("native/plugins/vise-menu.asi"))?, b"native-menu");
        assert!(!root.join("native/plugins/ExtendedShops.asi").exists());
        assert!(!root.join("native/packages/better_preview/vise.mod.json").exists());
        assert!(!root.join("native/mods/rpf/data.rpf").exists());
        Ok(())
    }
}
