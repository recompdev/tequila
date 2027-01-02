//! Some plugins resolve pictures relative to the Native EXE, even when the
//! plugin lives in the outer mods directory. Expose a temporary read-only
//! view of just the installed package's pictures. Never overwrite local art.
use super::Init;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::OnceLock,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

static VIEWS: OnceLock<Vec<File>> = OnceLock::new();
const MAX_IMAGE: u64 = 16 << 20;
const MAX_TOTAL: u64 = 256 << 20;

fn regular(path: &Path, dir: bool) -> bool {
    path.symlink_metadata().is_ok_and(|m| {
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if dir { m.is_dir() } else { m.is_file() }
    })
}
fn relative(name: &str) -> Option<&str> {
    let tail = name.strip_prefix("mods/")?;
    let (dirs, file) = tail.rsplit_once('/')?;
    let (_, ext) = file.rsplit_once('.')?;
    if !matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    ) || tail.len() > 220
    {
        return None;
    }
    if dirs.split('/').any(|d| {
        larp_modman::is_disabled_dir(d)
            || matches!(
                d.to_ascii_lowercase().as_str(),
                "removed" | "compat-auto-off"
            )
    }) {
        return None;
    }
    tail.split('/')
        .all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && !s.ends_with(['.', ' '])
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_. ".contains(&c))
                && larp_modman::compat::safe_name(s)
        })
        .then_some(tail)
}

fn view(src: &Path, dst: &Path, tail: &str, left: &mut u64) -> io::Result<Option<File>> {
    let (mut from, mut to) = (src.to_owned(), dst.to_owned());
    let mut parts = tail.split('/').peekable();
    while let Some(piece) = parts.next() {
        from.push(piece);
        to.push(piece);
        if parts.peek().is_none() {
            break;
        }
        if !regular(&from, true) {
            return Ok(None);
        }
        if !to.exists() {
            fs::create_dir(&to)?;
        }
        if !regular(&to, true) {
            return Ok(None);
        }
    }
    if !regular(&from, false) || to.symlink_metadata().is_ok() {
        return Ok(None);
    }
    let max = MAX_IMAGE.min(*left);
    if fs::metadata(&from)?.len() > max {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    File::open(from)?.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > max {
        return Ok(None);
    }
    let mut handle = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(to)?;
    handle.write_all(&bytes)?;
    *left -= bytes.len() as u64;
    Ok(Some(handle))
}

fn collect(
    program: &Path,
    plugins: &[(PathBuf, Init)],
) -> Result<Vec<File>, Box<dyn std::error::Error>> {
    let mut handles = Vec::new();
    let Some(root) = super::super::tequilas(program).filter(|r| *r != program) else {
        return Ok(handles);
    };
    let (src, dst) = (root.join("mods"), program.join("mods"));
    let state = root.join("ModLibrary/state.json");
    if !regular(&src, true) || !regular(&state, false) || state.metadata()?.len() > 32 << 20 {
        return Ok(handles);
    }
    let db: serde_json::Value = serde_json::from_reader(io::BufReader::new(File::open(state)?))?;
    let Some(packages) = db["packages"].as_object() else {
        return Ok(handles);
    };
    let mut left = MAX_TOTAL;
    for package in packages.values() {
        if package["enabled"] != true || package["manual"] == true {
            continue;
        }
        let Some(files) = package["files"].as_object() else {
            continue;
        };
        if !plugins.iter().any(|(path, _)| {
            path.parent() == Some(&src)
                && path.file_name().is_some_and(|n| {
                    files.keys().any(|key| {
                        key.strip_prefix("mods/")
                            .is_some_and(|f| f.eq_ignore_ascii_case(&n.to_string_lossy()))
                    })
                })
        }) {
            continue;
        }
        if !dst.exists() {
            fs::create_dir(&dst)?;
        }
        if !regular(&dst, true) {
            break;
        }
        for tail in files.keys().filter_map(|s| relative(s)) {
            if left == 0 || handles.len() >= 4096 {
                break;
            }
            match view(&src, &dst, tail, &mut left) {
                Ok(Some(h)) => handles.push(h),
                Ok(None) => (),
                Err(e) => tracing::warn!(tail, "mods: could not expose package picture: {e}"),
            }
        }
    }
    Ok(handles)
}
pub(super) fn prepare(program: &Path, plugins: &[(PathBuf, Init)]) {
    VIEWS.get_or_init(|| match collect(program, plugins) {
        Ok(v) => {
            tracing::info!(
                pictures = v.len(),
                "mods: temporary Native package pictures"
            );
            v
        }
        Err(e) => {
            tracing::warn!("mods: package pictures unavailable: {e}");
            Vec::new()
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe extern "C" fn init(_: usize, _: u32) {}
    #[test]
    fn temporary_assets_are_scoped_and_leave_existing_files_intact() {
        for bad in [
            "mods/../bar.png",
            "mods/dir/a.dll",
            "mods/disabled/img.png",
            "mods/p.png",
            "mods/a/b:c.png",
            "mods/x/CON.png",
        ] {
            assert!(relative(bad).is_none());
        }
        let base = std::env::temp_dir().join(format!("tequila-pictures-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let native = base.join("native");
        let file = "mods/pics/a.png";
        fs::create_dir_all(base.join("mods/pics")).unwrap();
        fs::create_dir_all(native.join("mods/pics")).unwrap();
        fs::create_dir(base.join("ModLibrary")).unwrap();
        fs::write(base.join(file), b"new").unwrap();
        fs::write(native.join("mods/pics/b.png"), b"local").unwrap();
        fs::write(base.join("mods/pics/b.png"), b"other").unwrap();
        fs::write(base.join("ModLibrary/state.json"),r#"{"packages":{"a":{"enabled":true,"files":{"mods/demo.dll":"","mods/pics/a.png":"","mods/pics/b.png":""}}}}"#).unwrap();
        assert!(collect(&native, &[]).unwrap().is_empty());
        let files = collect(&native, &[(base.join("mods/demo.dll"), init)]).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(fs::read(native.join(file)).unwrap(), b"new");
        assert_eq!(fs::read_dir(native.join("mods/pics")).unwrap().count(), 2);
        drop(files);
        assert!(!native.join(file).exists());
        assert_eq!(fs::read(native.join("mods/pics/b.png")).unwrap(), b"local");
        fs::remove_dir_all(base).unwrap();
    }
}
