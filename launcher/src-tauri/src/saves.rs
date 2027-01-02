//! Read-only discovery and staged replacement on the active save volume.
//! Wave 8O from tequila-smooth. Adapted from VK v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
//! The command layer serializes access and requires a stopped game for replacements.

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) const TITLE: &str = "7952987A";
const BACKUP: &str = "saves-backup-";

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    story_slots: usize,
    total_files: usize,
    total_bytes: u64,
    newest_unix: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalSaveSource {
    saves_dir: PathBuf,
    display_path: String,
    port_kind: &'static str,
    label: String,
    #[serde(flatten)]
    stats: Stats,
    has_existing_target_saves: bool,
}

#[derive(Serialize)]
pub struct Backup {
    name: String,
    #[serde(flatten)]
    stats: Stats,
}

#[derive(Serialize)]
pub struct Scan {
    active: Stats,
    sources: Vec<UniversalSaveSource>,
    // Let Browse highlight an already auto-detected source.
    selected: Vec<PathBuf>,
}

fn unix(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // includes junctions
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                meta.is_dir() && !linked(&meta),
                "Expected a regular directory at {}",
                path.display()
            );
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn walk(root: &Path, copy_to: Option<&Path>) -> Result<Stats> {
    let mut stats = Stats::default();
    let mut pending = vec![(root.to_owned(), copy_to.map(Path::to_owned))];
    while let Some((dir, dest)) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            ensure!(
                !linked(&meta),
                "Cannot import a linked save entry at {}",
                path.display()
            );
            let name = entry.file_name();
            if name
                .to_string_lossy()
                .get(..4)
                .is_some_and(|v| v.eq_ignore_ascii_case("SARC"))
            {
                stats.story_slots += 1;
            }
            let out = dest.as_ref().map(|d| d.join(&name));
            if meta.is_dir() {
                if let Some(out) = &out {
                    fs::create_dir(out)?;
                }
                pending.push((path, out));
            } else {
                ensure!(
                    meta.is_file(),
                    "Unsupported save entry at {}",
                    path.display()
                );
                if let Some(out) = out {
                    ensure!(
                        fs::copy(&path, out)? == meta.len(),
                        "Save changed during copy"
                    );
                }
                stats.total_files += 1;
                stats.total_bytes += meta.len();
                stats.newest_unix = stats.newest_unix.max(unix(meta.modified()?));
            }
        }
    }
    Ok(stats)
}

fn live(data: &Path) -> PathBuf {
    data.join(TITLE).join("saves")
}

fn configured(root: &Path) -> Option<PathBuf> {
    let file = fs::File::open(root.join("launcher-config.json")).ok()?;
    if file.metadata().ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let json: serde_json::Value = serde_json::from_reader(file).ok()?;
    let path = json
        .pointer("/paths/dataDir")
        .or_else(|| json.get("dataDir"))?
        .as_str()?;
    (!path.trim().is_empty()).then(|| root.join(path))
}

// Normalize wrapped exports for both discovery and import, including when
// Browse points to the parent of the wrapper. Never follow a linked save root.
fn source_root(mut path: PathBuf) -> Option<PathBuf> {
    while directory(&path).ok()? {
        let title = path.join(TITLE);
        if !directory(&title).ok()? || !directory(&title.join("saves")).ok()? {
            return Some(path);
        }
        path = title.join("saves");
    }
    None
}

fn candidates(path: &Path) -> impl Iterator<Item = PathBuf> {
    let paths = if path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("saves"))
    {
        vec![path.to_owned()]
    } else {
        let mut paths = Vec::with_capacity(4);
        if let Some(data) = configured(path) {
            paths.push(live(&data));
        }
        paths.extend([live(&path.join("data")), live(path), path.join("saves")]);
        paths
    };
    paths.into_iter().filter_map(source_root)
}

pub fn resolve_saves_dir(path: &Path) -> Result<PathBuf> {
    crate::config::absolute(path)?;
    candidates(path)
        .next()
        .context("Choose a port, data, 7952987A or saves folder containing saves")?
        .canonicalize()
        .context("Resolving the save folder")
}

fn display(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
    }
}

fn kind(path: &Path) -> Option<&'static str> {
    let s = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if s.contains("vodka") {
        Some("VK")
    } else if s.contains("mandy") {
        Some("Mandy")
    } else if s.contains("whiskey") {
        Some("Whiskey")
    } else if s.contains("tequila") {
        Some("Tequila")
    } else if ["larp", "lmb", "americas", "gta"]
        .iter()
        .any(|k| s.contains(k))
    {
        Some("LarpCity / LMB")
    } else {
        None
    }
}

fn children(root: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let m = entry.metadata().ok()?;
            (m.is_dir() && !linked(&m)).then(|| entry.path())
        })
}

/// Whether this launcher has saves where it kept them before RecompLauncher gave it a folder (`base`), while that
/// folder has none. They are the player's to import: nothing is copied by itself.
pub fn left_behind(base: &Path) -> bool {
    std::env::var_os("APPDATA").is_some_and(|roaming| left_in(base, &Path::new(&roaming).join("app.tequila.launcher")))
}

fn left_in(base: &Path, before: &Path) -> bool {
    let has_saves = |base: &Path| walk(&live(&base.join("data")), None).is_ok_and(|stats| stats.total_files != 0);
    !has_saves(base) && has_saves(before)
}

pub fn scan_save_sources(current: &Path, exe: &Path, extra: &[PathBuf]) -> Result<Scan> {
    let roots = ["APPDATA", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from);
    scan(current, exe, extra, roots)
}

fn scan(
    current: &Path,
    exe: &Path,
    extra: &[PathBuf],
    roots: impl IntoIterator<Item = PathBuf>,
) -> Result<Scan> {
    directory(&crate::config::data_dir(current)?.join(TITLE))?;
    let target = live(current);
    let resolved = prospective(&target)?;
    let mut seen = HashSet::new();
    let active = if directory(&target)? {
        walk(&target, None)?
    } else {
        Stats::default()
    };
    let mut sources = Vec::new();
    let mut selected = Vec::new();
    let mut add = |path: PathBuf, port_kind: &'static str, appdata: bool, picked: bool| {
        let Ok(dir) = path.canonicalize() else { return };
        if dir.starts_with(&resolved) || resolved.starts_with(&dir) {
            return;
        }
        if picked && !selected.contains(&dir) {
            selected.push(dir.clone());
        }
        if !seen.insert(dir.clone()) {
            return;
        }
        let Ok(stats) = walk(&dir, None) else { return };
        if stats.total_files == 0 {
            return;
        }
        sources.push(UniversalSaveSource {
            display_path: display(&dir),
            saves_dir: dir,
            port_kind,
            label: if appdata {
                format!("{port_kind} (AppData)")
            } else {
                port_kind.into()
            },
            stats,
            has_existing_target_saves: active.total_files != 0,
        });
    };
    for root in roots {
        for dir in children(&root) {
            let Some(port) = kind(&dir) else { continue };
            let mut pending = vec![(dir, 0)];
            while let Some((path, depth)) = pending.pop() {
                for candidate in candidates(&path) {
                    add(candidate, port, true, false);
                }
                if depth < 2 {
                    pending.extend(
                        children(&path)
                            .filter(|child| {
                                let name = child
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_ascii_lowercase();
                                !matches!(name.as_str(), "saves" | "7952987a" | "webview")
                                    && !name.starts_with(BACKUP)
                            })
                            .map(|p| (p, depth + 1)),
                    );
                }
            }
        }
    }
    for parent in [
        exe.parent(),
        current.parent(),
        current.parent().and_then(Path::parent),
    ]
    .into_iter()
    .flatten()
    {
        for sibling in children(parent) {
            if let Some(port) = kind(&sibling) {
                for path in candidates(&sibling) {
                    add(path, port, false, false);
                }
            } else if let Some(path) = source_root(live(&sibling.join("data"))) {
                add(path, "Port Folder", false, false);
            }
        }
    }
    for path in extra {
        crate::config::absolute(path)?;
        for candidate in candidates(path) {
            add(candidate, "Custom", false, true);
        }
    }
    sources.sort_by_key(|s| {
        (
            !selected.contains(&s.saves_dir),
            std::cmp::Reverse(s.stats.newest_unix),
        )
    });
    selected.retain(|p| sources.iter().any(|s| &s.saves_dir == p));
    Ok(Scan {
        active,
        sources,
        selected,
    })
}

fn valid_backup(name: &str) -> bool {
    name.strip_prefix(BACKUP).is_some_and(|suffix| {
        suffix
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    })
}

pub fn list_save_backups(data: &Path) -> Result<Vec<Backup>> {
    let title = crate::config::data_dir(data)?.join(TITLE);
    directory(&title)?;
    let mut backups = Vec::new();
    for path in children(&title) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if valid_backup(&name)
            && let Ok(stats) = walk(&path, None)
        {
            backups.push(Backup { name, stats });
        }
    }
    backups.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(backups)
}

fn backup_stamp() -> String {
    #[cfg(windows)]
    {
        // SAFETY: GetSystemTime returns the current UTC value by copy.
        let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    #[cfg(not(windows))]
    unix(SystemTime::now()).to_string()
}

fn backup_path(title: &Path) -> Result<PathBuf> {
    let stem = format!("{BACKUP}{}", backup_stamp());
    let mut dest = title.join(&stem);
    let mut n = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    while dest.try_exists()? {
        dest = title.join(format!("{stem}-{n}"));
        n += 1;
    }
    Ok(dest)
}

// Resolve the nearest existing parent before creating anything. This catches an
// alias through a junction even when the destination does not exist yet.
fn prospective(path: &Path) -> Result<PathBuf> {
    let abs = std::path::absolute(path)?;
    let existing = abs
        .ancestors()
        .find(|p| p.exists())
        .context("Missing save drive")?;
    Ok(existing.canonicalize()?.join(abs.strip_prefix(existing)?))
}

/// Moves a folder, and tries again for some seconds while another program (an antivirus, OneDrive) reads something in it: Windows
/// refuses the move for as long as that lasts. (After COROQ 1.5.1 b75ff9a, rad:z4UZCHMaBaq3yLXwHoG1q5DXVQL5U, GPL-3.0-or-later.)
fn move_folder(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    let began = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(error)
                if cfg!(windows)
                    && matches!(error.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION))
                    && began.elapsed() < patience =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// How long a move is tried; and one that puts the player's saves back, without which there would be none.
const PATIENCE: Duration = Duration::from_secs(3);
const PATIENCE_BACK: Duration = Duration::from_secs(15);

fn replace(
    source: &Path,
    data: &Path,
    promote: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<String> {
    let source = source.canonicalize()?;
    let title = crate::config::data_dir(data)?.join(TITLE);
    directory(&title)?;
    let target = title.join("saves");
    let existing = directory(&target)?;
    let resolved = prospective(&target)?;
    ensure!(
        !source.starts_with(&resolved)
            && !resolved.starts_with(&source)
            && !(existing && same_file::is_same_file(&source, &target)?),
        "The source and active saves overlap. Choose a different folder."
    );
    // A tree containing links or unreadable entries could be renamed, but
    // our restore path would reject it. Check before changing the live saves.
    if existing {
        walk(&target, None).context("Checking active saves before backup")?;
    }
    fs::create_dir_all(&title)?;
    let stage = tempfile::Builder::new()
        .prefix(&format!(
            ".saves-import-staging-{}-",
            unix(SystemTime::now())
        ))
        .tempdir_in(&title)?;
    let stats = walk(&source, Some(stage.path())).context("Staging save files")?;
    ensure!(
        stats.total_files > 0,
        "No files in the selected save folder"
    );
    let staged = walk(stage.path(), None)?;
    ensure!(
        staged.total_files == stats.total_files
            && staged.total_bytes == stats.total_bytes
            && staged.story_slots == stats.story_slots,
        "Staged saves failed verification"
    );
    let mut message = format!(
        "Imported {} files ({} story slots).",
        stats.total_files, stats.story_slots
    );
    let backup = if existing {
        let path = backup_path(&title)?;
        move_folder(&target, &path, PATIENCE).context("Backing up active saves")?;
        Some(path)
    } else {
        None
    };
    if let Err(error) = promote(stage.path(), &target) {
        if let Some(path) = backup {
            move_folder(&path, &target, PATIENCE_BACK).with_context(|| {
                format!(
                    "Import failed ({error}). Could not roll back. Original saves remain at {}",
                    path.display()
                )
            })?;
        }
        return Err(error).context("Installing staged saves");
    }
    let _ = stage.keep();
    if let Some(path) = backup {
        message.push_str(&format!(" Previous saves backed up to {}.", display(&path)));
    }
    Ok(message)
}

pub fn import_saves_universal(source: &Path, data: &Path) -> Result<String> {
    replace(&resolve_saves_dir(source)?, data, |from, to| {
        move_folder(from, to, PATIENCE)
    })
}

pub fn restore_save_backup(data: &Path, name: &str) -> Result<String> {
    ensure!(valid_backup(name), "Invalid save backup name");
    let path = data.join(TITLE).join(name);
    ensure!(directory(&path)?, "Backup not found");
    replace(&path, data, |from, to| move_folder(from, to, PATIENCE))
}

pub fn open_saves_folder(data: &Path) -> Result<()> {
    let data = crate::config::data_dir(data)?;
    directory(&data.join(TITLE))?;
    let path = live(&data);
    directory(&path)?;
    fs::create_dir_all(&path)?;
    open_in_explorer(&path)
}

pub(crate) fn open_in_explorer(folder: &Path) -> Result<()> {
    let explorer = PathBuf::from(std::env::var_os("WINDIR").context("Windows folder not found")?)
        .join("explorer.exe");
    crate::process::command(explorer)
        .arg(display(&folder.canonicalize()?))
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_from_before_count_only_while_there_are_no_new_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let (now, before) = (tmp.path().join("recompdata"), tmp.path().join("app.tequila.launcher"));
        assert!(!left_in(&now, &before));
        let save = |base: &Path| {
            let dir = live(&base.join("data")).join("1");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("0"), b"save").unwrap();
        };
        save(&before);
        assert!(left_in(&now, &before));
        save(&now);
        assert!(!left_in(&now, &before));
    }

    fn fixture(data: &Path, bytes: &[u8]) -> PathBuf {
        let root = live(data);
        let slot = root.join("0009000000000001/t/SARC0001~x/v1");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("0"), bytes).unwrap();
        fs::write(root.join("SARC2"), bytes).unwrap();
        root
    }

    #[test]
    fn resolves_all_levels_and_relative_config() {
        let tmp = tempfile::tempdir().unwrap();
        let port = tmp.path().join("port");
        let root = fixture(&port.join("data"), b"save");
        for path in [
            &port,
            &port.join("data"),
            &port.join("data").join(TITLE),
            &root,
        ] {
            assert_eq!(
                resolve_saves_dir(path).unwrap(),
                root.canonicalize().unwrap()
            );
        }
        let wrapped = fixture(&tmp.path().join("saves"), b"wrapped");
        assert_eq!(
            resolve_saves_dir(&tmp.path().join("saves")).unwrap(),
            wrapped.canonicalize().unwrap()
        );
        let custom = fixture(&port.join("custom"), b"custom");
        fs::write(
            port.join("launcher-config.json"),
            r#"{"paths":{"dataDir":"custom"}}"#,
        )
        .unwrap();
        assert_eq!(
            resolve_saves_dir(&port).unwrap(),
            custom.canonicalize().unwrap()
        );
        assert!(resolve_saves_dir(&tmp.path().join("unknown")).is_err());
    }

    #[test]
    fn discovers_both_configured_and_portable_saves_once_and_excludes_active() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let roaming = base.join("roaming");
        let local = base.join("local");
        let current = base.join("ports/tequila/data");
        let exe = base.join("ports/tequila");
        let own = fixture(&current, b"old");
        let vk = roaming.join("app.skuza.vodka");
        fixture(&vk.join("data"), b"new");
        let configured = base.join("elsewhere");
        let duplicate = fixture(&configured, b"new");
        fs::write(
            vk.join("launcher-config.json"),
            serde_json::json!({"paths":{"dataDir":configured}}).to_string(),
        )
        .unwrap();
        fixture(&local.join("some-Mandy/build/1/data"), b"new");
        fixture(&local.join("larp/data"), b"new");
        fixture(&roaming.join("whiskey/another/data"), b"new");
        fixture(&base.join("ports/other/data"), b"new");
        let custom = fixture(&base.join("manual/profile"), b"new");
        let result = scan(&current, &exe, &[custom, duplicate, own], [roaming, local]).unwrap();
        assert_eq!(result.active.total_bytes, 6);
        assert_eq!(result.selected.len(), 2);
        let mut kinds: Vec<_> = result.sources.iter().map(|s| s.port_kind).collect();
        kinds.sort();
        assert_eq!(
            kinds,
            [
                "Custom",
                "LarpCity / LMB",
                "Mandy",
                "Port Folder",
                "VK",
                "VK",
                "Whiskey"
            ]
        );
        for s in result.sources {
            assert_eq!(
                (
                    s.stats.story_slots,
                    s.stats.total_files,
                    s.stats.total_bytes
                ),
                (2, 2, 6)
            );
            assert!(s.has_existing_target_saves && s.stats.newest_unix > 0);
        }
    }

    #[test]
    fn sibling_port_configs_and_browse_return_importable_absolute_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let ports = tmp.path().join("ports");
        let exe = ports.join("Tequila");
        let data = exe.join("data");
        fixture(&data, b"old");
        let vk = ports.join("vodka");
        fixture(&vk.join("profile"), b"VK");
        fs::write(vk.join("launcher-config.json"), r#"{"dataDir":"profile"}"#).unwrap();
        let lmb = fixture(&ports.join("LMB"), b"lmb");
        fixture(&ports.join("Tequila-old/data"), b"tequila");

        let found = scan(&data, &exe, &[lmb], []).unwrap();
        assert_eq!(found.sources.len(), 3);
        assert_eq!(found.sources[0].port_kind, "LarpCity / LMB");
        assert_eq!(found.selected, [found.sources[0].saves_dir.clone()]);
        for src in found.sources {
            assert_eq!(resolve_saves_dir(&src.saves_dir).unwrap(), src.saves_dir);
        }
        assert!(scan(&data, &exe, &[PathBuf::new()], []).is_err());
        assert!(import_saves_universal(Path::new("saves"), &data).is_err());
    }

    #[test]
    fn wrapped_export_preview_matches_import_and_excludes_overlapping_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("current");
        let data = exe.join("data");
        let active = fixture(&data, b"old");
        let nested = fixture(&active.join("nested"), b"nested");
        let export = tmp.path().join("export");
        let wrapper = export.join("saves");
        let source = fixture(&wrapper, b"new");
        fs::write(wrapper.join("readme.txt"), b"outside the saves").unwrap();

        let scan = scan(&data, &exe, &[export, wrapper, nested], []).unwrap();
        assert_eq!(scan.selected, [source.canonicalize().unwrap()]);
        assert_eq!(scan.sources.len(), 1);
        let preview = &scan.sources[0];
        assert_eq!(preview.saves_dir, scan.selected[0]);
        let json = serde_json::to_value(preview).unwrap();
        assert_eq!(json["totalFiles"], 2);
        assert_eq!(json["storySlots"], 2);
        assert_eq!(json["totalBytes"], 6);
        assert_eq!(json["hasExistingTargetSaves"], true);
        assert_eq!(fs::read(active.join("SARC2")).unwrap(), b"old");
        assert!(list_save_backups(&data).unwrap().is_empty());

        import_saves_universal(&preview.saves_dir, &data).unwrap();
        assert_eq!(fs::read(active.join("SARC2")).unwrap(), b"new");
        assert!(!active.join("readme.txt").exists());
        assert_eq!(
            walk(&active, None).unwrap().total_files,
            preview.stats.total_files
        );
    }

    #[test]
    fn first_import_and_legacy_epoch_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("fresh");
        let port = tmp.path().join("source");
        fixture(&port.join("data"), b"story");
        import_saves_universal(&port, &data).unwrap();
        assert!(list_save_backups(&data).unwrap().is_empty());
        let legacy = "saves-backup-1700000000";
        let old = data.join(TITLE).join(legacy);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("SARC1"), b"legacy").unwrap();
        restore_save_backup(&data, legacy).unwrap();
        assert_eq!(fs::read(live(&data).join("SARC1")).unwrap(), b"legacy");
        assert_eq!(list_save_backups(&data).unwrap().len(), 2);
    }

    #[test]
    fn roundtrip_preserves_both_sources_and_handles_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("current");
        let source = fixture(&tmp.path().join("other/data"), b"fresh");
        let old = fixture(&data, b"old");
        import_saves_universal(&source, &data).unwrap();
        let bytes = |root: &Path| fs::read(root.join("SARC2")).unwrap();
        assert_eq!(bytes(&source), b"fresh");
        assert_eq!(bytes(&old), b"fresh");
        let backups = list_save_backups(&data).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].stats.story_slots, 2);
        let name = &backups[0].name;
        restore_save_backup(&data, name).unwrap();
        assert_eq!(bytes(&old), b"old");
        assert_eq!(bytes(&data.join(TITLE).join(name)), b"old");
        assert_eq!(list_save_backups(&data).unwrap().len(), 2);
        for bad in [
            "..",
            "saves",
            "saves-backup-../foo",
            r"saves-backup-1\..\saves",
            "saves-backup-1:ads",
            "saves-backup-",
        ] {
            assert!(restore_save_backup(&data, bad).is_err());
        }
    }

    /// An antivirus that reads a save for a moment does not make an import fail, nor the way back.
    #[cfg(windows)]
    #[test]
    fn a_save_another_program_reads_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("current");
        let old = fixture(&data, b"old");
        let source = fixture(&tmp.path().join("source"), b"new");
        // (Open for others to read, and not to move.)
        let read = |path: PathBuf, ms: u64| {
            let file = fs::OpenOptions::new().read(true).share_mode(1).open(path).unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                drop(file);
            })
        };
        let reader = read(old.join("SARC2"), 400);
        assert!(move_folder(&old, &data.join("elsewhere"), Duration::ZERO).is_err(), "it is held");
        import_saves_universal(&source, &data).unwrap();
        reader.join().unwrap();
        assert_eq!(fs::read(old.join("SARC2")).unwrap(), b"new");
        // The new ones do not go in, and the old ones are read just then.
        let mut reader = None;
        let result = replace(&source, &data, |_, target| {
            let kept = children(target.parent().unwrap()).find(|path| fs::read(path.join("SARC2")).is_ok_and(|b| b == b"new") && !path.to_string_lossy().contains("staging")).unwrap();
            reader = Some(read(kept.join("SARC2"), 400));
            Err(io::Error::other("simulated promotion failure"))
        });
        assert!(result.is_err());
        reader.unwrap().join().unwrap();
        assert_eq!(fs::read(old.join("SARC2")).unwrap(), b"new", "back where they were");
    }

    #[test]
    fn rejects_overlap_empty_and_failed_promotion_without_losing_live_data() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("current");
        let old = fixture(&data, b"old");
        let nested = fixture(&old.join("nested"), b"nested");
        let source = fixture(&tmp.path().join("source"), b"new");
        let empty = tmp.path().join("empty/saves");
        fs::create_dir_all(&empty).unwrap();
        for path in [&old, &nested, &empty] {
            assert!(import_saves_universal(path, &data).is_err());
        }
        let inside = source.join("not-created");
        assert!(import_saves_universal(&source, &inside).is_err());
        assert!(!inside.exists());
        let result = replace(&source, &data, |stage, target| {
            assert!(stage.join("SARC2").is_file());
            assert!(!target.exists());
            Err(io::Error::other("simulated promotion failure"))
        });
        assert!(result.unwrap_err().to_string().contains("Installing"));
        assert_eq!(fs::read(old.join("SARC2")).unwrap(), b"old");
        assert_eq!(children(&data.join(TITLE)).count(), 1);
    }
}
