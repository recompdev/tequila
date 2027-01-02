//! The key for a screenshot: the window's picture as a PNG file, where Darner puts its own. (Folder, names and key are Darner's: `darner-hle`
//! `modules/display.rs`, GPL-3.0-or-later.)
//!
//! `LARP_SCREENSHOT_DIR`: `darner` (its folder `screenshots`), `pictures`, `captures`, or a folder; without it the setting `screenshot_folder` says it.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::panels;
use crate::render::pictures;

/// One is under way: until it is written there is no other.
static UNDER_WAY: AtomicBool = AtomicBool::new(false);
const WAITS: Duration = Duration::from_secs(10);

fn folder() -> Option<PathBuf> {
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = crate::settings::home();
    let set = std::env::var("LARP_SCREENSHOT_DIR").ok().filter(|set| !set.trim().is_empty());
    folder_for(Some(set.as_deref().unwrap_or(crate::settings::screenshot_folder())), of("USERPROFILE"), home)
}

fn folder_for(set: Option<&str>, profile: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    match set.map(str::trim).unwrap_or_default() {
        "" | "tequila" => home.map(|home| home.join("screenshots")),
        "pictures" => profile.map(|own| own.join("Pictures").join("Tequila")),
        "captures" => profile.map(|own| own.join("Videos").join("Captures")),
        path => Some(PathBuf::from(path)),
    }
}

/// A name nothing in `folder` has yet, for a picture taken at `time`.
fn name(folder: &Path, time: &str) -> Option<PathBuf> {
    let of = |n| folder.join(if n == 0 { format!("Tequila_{time}.png") } else { format!("Tequila_{time}_{n}.png") });
    (0..1000).map(of).find(|path| !path.exists())
}

fn time() -> String {
    // SAFETY: plain numbers, filled in by a plain question.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Whether this key is the one for it.
pub(crate) fn is_key(vk: usize) -> bool {
    tequila_input::screenshot_keys().iter().any(|&key| usize::from(key) == vk)
}

/// Takes one of what is shown now, and says so when it is there. Nobody waits for it.
pub(crate) fn take() {
    if UNDER_WAY.swap(true, Relaxed) {
        return;
    }
    let work = || {
        match taken() {
            Ok(path) => panels::notice("Screenshot", path.file_name().unwrap_or_default().to_string_lossy()),
            Err(why) => {
                tracing::warn!("screenshot: {why}");
                panels::notice("Screenshot", format!("not taken: {why}"));
            }
        }
        UNDER_WAY.store(false, Relaxed);
    };
    if let Err(e) = std::thread::Builder::new().name("pc-screenshot".into()).spawn(work) {
        tracing::warn!("screenshot: {e}");
        UNDER_WAY.store(false, Relaxed);
    }
}

/// Photo Mode takes one of the next picture shown, as `path`; nobody waits for it, and it is said when it is there.
/// If Windows Controlled Folder Access blocks writing into `Pictures`, falls back to Tequila's own screenshots folder.
pub(crate) fn photo(path: PathBuf) {
    let path = resolve_photo_path(path, folder());
    pictures::want_next(&path);
    let work = move || {
        match written(&path) {
            Ok(()) => {
                let profile = std::env::var_os("USERPROFILE").unwrap_or_default();
                let short = path.strip_prefix(&profile).unwrap_or(&path);
                panels::notice("Photo saved", short.to_string_lossy());
            }
            Err(why) => {
                tracing::warn!("photo: {why}");
                panels::notice("Photo", format!("not saved: {why}"));
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pc-photo".into()).spawn(work) {
        tracing::warn!("photo: {e}");
    }
}

/// The free camera's picture (`scene/photo.rs`): without anything of ours on it, where the game's own Photo Mode puts its.
pub(crate) fn take_bare() {
    photo(crate::player::photos::next().1);
}

/// Ensures `dir` exists and can actually be written to (Windows Controlled Folder Access can block
/// file creation inside `Pictures` with `os error 2` even when the folder already exists).
fn ensure_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".tequila-photo-probe-{}", std::process::id()));
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&probe)?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Picks `primary` when its folder is writable; otherwise falls back to `fallback` (same filename)
/// when `fallback` is a different writable folder.
fn resolve_photo_path(primary: PathBuf, fallback: Option<PathBuf>) -> PathBuf {
    let folder = primary.parent().unwrap_or(Path::new("."));
    match ensure_writable(folder) {
        Ok(()) => primary,
        Err(err) => {
            if let Some(alt_dir) = fallback.filter(|alt| alt != folder)
                && let Some(file_name) = primary.file_name()
            {
                match ensure_writable(&alt_dir) {
                    Ok(()) => {
                        let alt = alt_dir.join(file_name);
                        tracing::warn!(
                            "photo: {} is not writable ({err}); saving to {} instead",
                            folder.display(),
                            alt_dir.display()
                        );
                        return alt;
                    }
                    Err(alt_err) => {
                        tracing::warn!(
                            "photo: {} ({err}) and fallback {} ({alt_err}) are not writable",
                            folder.display(),
                            alt_dir.display()
                        );
                    }
                }
            } else {
                tracing::warn!("photo: {}: {err}", folder.display());
            }
            primary
        }
    }
}

fn taken() -> Result<PathBuf, String> {
    let folder = folder().ok_or("there is no folder for it")?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let path = name(&folder, &time()).ok_or("every name for it is taken")?;
    pictures::want(&path);
    written(&path).map(|()| path)
}

/// Waits until the picture that was asked for is there.
fn written(path: &Path) -> Result<(), String> {
    let every = Duration::from_millis(20);
    for _ in 0..WAITS.as_millis() / every.as_millis() {
        if let Some(done) = pictures::there(path) {
            done?;
            tracing::info!("screenshot: {}", path.display());
            return Ok(());
        }
        std::thread::sleep(every);
    }
    Err("no picture came".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_where_darners_go() {
        let of = |set| folder_for(set, Some("U".into()), Some("H".into())).unwrap();
        assert_eq!([of(None), of(Some(" ")), of(Some("tequila"))], [(); 3].map(|()| Path::new("H").join("screenshots")));
        assert_eq!(of(Some("pictures")), Path::new("U").join("Pictures").join("Tequila"));
        assert_eq!(of(Some("captures")), Path::new("U").join("Videos").join("Captures"));
        assert_eq!(of(Some(r"D:\Shots")), Path::new(r"D:\Shots"));
        assert_eq!(folder_for(None, Some("U".into()), None), None);
    }

    #[test]
    fn a_second_one_has_a_name_of_its_own() {
        let folder = std::env::temp_dir().join(format!("tequila-shots-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = name(&folder, "2026-12-17_16-35-12").unwrap();
        assert_eq!(first.file_name().unwrap(), "Tequila_2026-12-17_16-35-12.png");
        std::fs::write(&first, b"").unwrap();
        assert_eq!(name(&folder, "2026-12-17_16-35-12").unwrap().file_name().unwrap(), "Tequila_2026-12-17_16-35-12_1.png");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(time().len(), 19);
    }

    #[test]
    fn photo_falls_back_when_primary_folder_is_not_writable() {
        let root = std::env::temp_dir().join(format!("tequila-photo-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // A regular file at the primary folder path forces create_dir_all to fail (like CFA blocking Pictures).
        let blocked = root.join("blocked-pictures");
        std::fs::write(&blocked, b"not a directory").unwrap();
        let fallback = root.join("screenshots");
        let chosen = resolve_photo_path(blocked.join("2026-12-29_16-00-00-000.png"), Some(fallback.clone()));
        assert_eq!(chosen, fallback.join("2026-12-29_16-00-00-000.png"));
        assert!(fallback.is_dir());

        // When primary is writable, it stays untouched.
        let ok_dir = root.join("ok-pictures");
        let ok_path = ok_dir.join("2026-12-29_16-00-01-000.png");
        assert_eq!(resolve_photo_path(ok_path.clone(), Some(fallback)), ok_path);
        assert!(ok_dir.is_dir());

        let _ = std::fs::remove_dir_all(&root);
    }
}
