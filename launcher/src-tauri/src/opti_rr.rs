//! Match OtterRR 2.1.3's host-relative search and cheap availability checks.
//! Read file metadata only. Never load an ASI or model in the launcher.
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub(crate) struct Info {
    pub(crate) path: Option<PathBuf>,
    version: Option<String>,
    configured: bool,
    pub(crate) sources: bool,
    pub(crate) input: bool,
    pub(crate) gpu: Option<&'static str>,
}

fn enabled(text: &str) -> bool {
    // Legacy [OpenRR] is lower priority, regardless of section order. Ignore
    // [Log] Enabled and [Debug] CaptureEnabled.
    let mut flags = [None, None];
    let mut section = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split([';', '#']).next().unwrap_or_default().trim();
        if let Some(s) = line.strip_prefix('[') {
            let name = s.split(']').next().unwrap_or_default().trim();
            section = ["openrr", "otterrr"]
                .iter()
                .position(|s| name.eq_ignore_ascii_case(s));
        } else if let (Some(i), Some((key, value))) = (section, line.split_once('='))
            && key.trim().eq_ignore_ascii_case("enabled")
        {
            flags[i] = match value.trim().to_ascii_lowercase().as_str() {
                "yes" | "true" | "1" | "on" => Some(true),
                "no" | "false" | "0" | "off" => Some(false),
                _ => flags[i],
            };
        }
    }
    flags[1].or(flags[0]).unwrap_or(true)
}

fn ini_enabled(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    if let Some(raw) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return enabled(&String::from_utf16_lossy(
            &raw.chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        ));
    }
    enabled(&String::from_utf8_lossy(&bytes))
}

#[cfg(windows)]
fn file_version(path: &Path) -> Option<[u16; 3]> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::Storage::FileSystem::*,
        core::{PCWSTR, w},
    };
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let name = PCWSTR(name.as_ptr());
    // SAFETY: the filename is NUL-terminated and the query points into the live
    // version buffer. Read its fixed header only after checking the returned size.
    unsafe {
        let size = GetFileVersionInfoSizeW(name, None);
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(name, None, size, buf.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut ptr, &mut len).as_bool()
            || ptr.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let f = ptr.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        (f.dwSignature == 0xfeef04bd).then_some([
            (f.dwFileVersionMS >> 16) as u16,
            f.dwFileVersionMS as u16,
            (f.dwFileVersionLS >> 16) as u16,
        ])
    }
}
#[cfg(not(windows))]
fn file_version(_: &Path) -> Option<[u16; 3]> {
    None
}

pub(super) fn scan(root: &Path) -> Info {
    scan_with(root, file_version)
}

fn scan_with(root: &Path, read: impl FnOnce(&Path) -> Option<[u16; 3]>) -> Info {
    // Never skip a stale higher-priority DLL to report success on a later one.
    let path = ["native/OtterRR", "native", "native/streamline", "dlss"]
        .map(|folder| Path::new(folder).join("nvngx_dlssd.dll"))
        .into_iter()
        .find(|p| root.join(p).exists());
    let version = path
        .as_deref()
        .and_then(|p| read(&root.join(p)))
        .filter(|v| matches!(v, [310, 9, 1 | 16]))
        .map(|v| format!("310.9.{}", v[2]));
    Info {
        path,
        version,
        configured: ini_enabled(&root.join("native/OtterRR.ini")),
        sources: false,
        input: false,
        gpu: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ini_enable_is_scoped_and_preserves_legacy_precedence() {
        assert!(enabled("[Log]\nEnabled = false"));
        assert!(!enabled(
            "\u{feff}[OtterRR]\nEnabled=Off ; user\n[OpenRR]\nEnabled=1\n[Log]\nEnabled=yes"
        ));
        assert!(enabled(
            "[OpenRR]\nEnabled=no\n[OtterRR]\nEnabled=0\nENABLED=ON"
        ));
        assert!(!enabled("[OpenRR]\nEnabled=0\n[OtterRR]\nPreset=balanced"));
    }
    #[test]
    fn highest_priority_rr_model_must_itself_be_supported() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for folder in ["dlss", "native/streamline", "native", "native/OtterRR"] {
            let dll = Path::new(folder).join("nvngx_dlssd.dll");
            fs::create_dir_all(root.join(folder))?;
            fs::write(root.join(&dll), b"test")?;
            let info = scan_with(root, |p| {
                assert_eq!(p, root.join(&dll));
                Some([310, 9, 16])
            });
            assert_eq!(info.path.as_deref(), Some(dll.as_path()));
            assert_eq!(info.version.as_deref(), Some("310.9.16"));
        }
        for v in [Some([310, 8, 0]), Some([310, 9, 2]), None] {
            assert!(scan_with(root, |_| v).version.is_none());
        }
        assert_eq!(
            scan_with(root, |_| Some([310, 9, 1])).version.as_deref(),
            Some("310.9.1")
        );
        Ok(())
    }
}
