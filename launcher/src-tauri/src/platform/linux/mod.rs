//! Native Linux platform integrations: FreeDesktop helpers, /proc & /sys hardware
//! queries, Wayland/X11 clipboard, Discord Unix socket IPC, and Proton/Wine runner.

pub(crate) mod discord;
pub(crate) mod gpu;
pub(crate) mod procs;
pub(crate) mod runner;

use std::{
    collections::BTreeSet,
    ffi::CString,
    fs,
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};

/// Percent-encodes an absolute path into a `file://` URI (RFC 8089).
pub(crate) fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn open_url(url: &str) -> Result<()> {
    Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Opening the link with xdg-open")?;
    Ok(())
}

pub(crate) fn open_folder(path: &Path) -> Result<()> {
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Opening folder with xdg-open")?;
    Ok(())
}

/// Reveals `path` in the user's file manager via FreeDesktop `FileManager1.ShowItems`,
/// falling back to `xdg-open` on its parent directory.
pub(crate) fn show_in_folder(path: &Path) -> Result<()> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let uri = file_uri(&canonical);

    // Try gdbus (GLib, installed on GNOME/GTK/Tauri systems).
    let gdbus_ok = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.FileManager1",
            "--object-path",
            "/org/freedesktop/FileManager1",
            "--method",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("['{uri}']"),
            "",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if gdbus_ok {
        return Ok(());
    }

    // Fallback to dbus-send (minimal distros without gdbus).
    let dbus_ok = Command::new("dbus-send")
        .args([
            "--session",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("array:string:{uri}"),
            "string:",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if dbus_ok {
        return Ok(());
    }

    let dir = canonical.parent().unwrap_or(&canonical);
    open_folder(dir)
}

/// Copies `path` to the Wayland (`wl-copy`) or X11 (`xclip`) clipboard as `text/uri-list`
/// so pasting into Discord or a file manager attaches the file directly.
pub(crate) fn copy_file_to_clipboard(path: &Path) -> Result<()> {
    let canonical = fs::canonicalize(path).with_context(|| format!("Locating {}", path.display()))?;
    let payload = format!("{}\r\n", file_uri(&canonical));

    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let candidates: &[(&str, &[&str])] = if is_wayland {
        &[
            ("wl-copy", &["--type", "text/uri-list"]),
            ("xclip", &["-selection", "clipboard", "-t", "text/uri-list", "-i"]),
        ]
    } else {
        &[
            ("xclip", &["-selection", "clipboard", "-t", "text/uri-list", "-i"]),
            ("wl-copy", &["--type", "text/uri-list"]),
        ]
    };

    for &(program, args) in candidates {
        let Ok(mut child) = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(payload.as_bytes());
        }
        // `wl-copy` forks to serve clipboard requests and exits immediately;
        // `xclip` may stay open briefly or fork depending on flags.
        if let Ok(status) = child.wait()
            && status.success()
        {
            return Ok(());
        }
    }

    if is_wayland {
        bail!("Install wl-clipboard (wl-copy) to copy report files to the clipboard on Wayland.")
    } else {
        bail!("Install xclip to copy report files to the clipboard on X11.")
    }
}

/// Parses a KiB value from `/proc/meminfo` (e.g. `MemTotal:       32654120 kB`).
fn parse_meminfo_kib(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix(key)?.strip_prefix(':')?;
        rest.split_whitespace().next()?.parse::<u64>().ok()
    })
}

/// Total physical RAM in bytes from `/proc/meminfo`.
pub(crate) fn host_ram() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| parse_meminfo_kib(&text, "MemTotal"))
        .map_or(0, |kib| kib.saturating_mul(1024))
}

/// Total commit capacity (RAM + Swap) and available (MemAvailable + SwapFree) in MiB.
pub(crate) fn commit_mib() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let mem_total = parse_meminfo_kib(&text, "MemTotal")?;
    let swap_total = parse_meminfo_kib(&text, "SwapTotal").unwrap_or(0);
    let mem_avail = parse_meminfo_kib(&text, "MemAvailable")
        .or_else(|| parse_meminfo_kib(&text, "MemFree"))
        .unwrap_or(0);
    let swap_free = parse_meminfo_kib(&text, "SwapFree").unwrap_or(0);
    Some((
        (mem_total + swap_total) >> 10,
        (mem_avail + swap_free) >> 10,
    ))
}

/// Free disk space in bytes for the filesystem containing `path` (or its nearest existing ancestor).
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is NUL-terminated and `stat` is a valid writable `statvfs`.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

fn parse_os_release_pretty(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            let trimmed = val.trim().trim_matches('"').trim_matches('\'').trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Human-readable Linux distribution and kernel version (e.g. `CachyOS · 6.18.0`).
pub(crate) fn os_pretty() -> String {
    let distro = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| parse_os_release_pretty(&text))
        .unwrap_or_else(|| "Linux".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    match kernel {
        Some(k) => format!("{distro} · {k}"),
        None => distro,
    }
}

/// Detects hybrid (Intel P+E or heterogeneous capacity) CPU topologies via sysfs.
pub(crate) fn cpu_hybrid() -> Option<bool> {
    if Path::new("/sys/devices/cpu_core").is_dir() && Path::new("/sys/devices/cpu_atom").is_dir() {
        return Some(true);
    }
    let mut capacities = BTreeSet::new();
    if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.strip_prefix("cpu").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                continue;
            }
            if let Ok(cap) = fs::read_to_string(entry.path().join("cpu_capacity"))
                && let Ok(val) = cap.trim().parse::<u32>()
            {
                capacities.insert(val);
            }
        }
    }
    if capacities.len() > 1 {
        return Some(true);
    }
    // On x86_64 Linux kernels 5.18+, Intel hybrid CPUs expose cpu_core + cpu_atom.
    if Path::new("/sys/devices/system/cpu/cpu0").is_dir() {
        return Some(false);
    }
    None
}

fn parse_drm_mode(line: &str) -> Option<(u32, u32)> {
    let (w, h) = line.trim().split_once('x')?;
    let w = w.parse::<u32>().ok()?;
    let h = h.split(['i', 'p', '@', ' ']).next()?.parse::<u32>().ok()?;
    (w >= 640 && h >= 360).then_some((w, h))
}

/// Reads the active display resolution from DRM sysfs (works on Wayland and X11
/// across all compositors without spawning compositor-specific tools).
pub(crate) fn primary_display() -> Option<(u32, u32)> {
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    let mut fallback: Option<(u32, u32)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let status = fs::read_to_string(path.join("status")).ok();
        if status.as_deref().map(str::trim) != Some("connected") {
            continue;
        }
        let modes = fs::read_to_string(path.join("modes")).ok()?;
        let Some(mode) = modes.lines().find_map(parse_drm_mode) else {
            continue;
        };
        let enabled = fs::read_to_string(path.join("enabled")).ok();
        if enabled.as_deref().map(str::trim) == Some("enabled") {
            return Some(mode);
        }
        fallback.get_or_insert(mode);
    }
    fallback
}

/// Shows a native Linux chooser dialog (`zenity` or `kdialog`) for selecting a native player
/// profile when multiple profiles exist (also works in headless `--play` mode).
pub(crate) fn ask_player(names: &[String], gone: &dyn Fn() -> bool) -> Result<Option<usize>, String> {
    if names.is_empty() {
        return Ok(None);
    }
    let try_zenity = || -> Option<Result<Option<usize>, String>> {
        let mut cmd = Command::new("zenity");
        cmd.args([
            "--list",
            "--title=TEQUILA",
            "--text=Who's playing? Each player has their own game saves.",
            "--column=ID",
            "--column=Player",
            "--hide-column=1",
            "--print-column=1",
        ]);
        for (i, name) in names.iter().enumerate() {
            cmd.arg(i.to_string()).arg(name);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().ok()?;
        Some(wait_chooser(&mut child, gone))
    };

    let try_kdialog = || -> Option<Result<Option<usize>, String>> {
        let mut cmd = Command::new("kdialog");
        cmd.args([
            "--title",
            "TEQUILA",
            "--menu",
            "Who's playing? Each player has their own game saves.",
        ]);
        for (i, name) in names.iter().enumerate() {
            cmd.arg(i.to_string()).arg(name);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().ok()?;
        Some(wait_chooser(&mut child, gone))
    };

    if let Some(res) = try_zenity() {
        return res;
    }
    if let Some(res) = try_kdialog() {
        return res;
    }
    Err("Install zenity or kdialog to choose a player profile on Linux".into())
}

fn wait_chooser(child: &mut std::process::Child, gone: &dyn Fn() -> bool) -> Result<Option<usize>, String> {
    loop {
        if gone() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Ok(None);
                }
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    use std::io::Read;
                    let _ = stdout.read_to_string(&mut out);
                }
                let idx = out.trim().parse::<usize>().ok();
                return Ok(idx);
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("Waiting for player chooser failed: {e}")),
        }
    }
}

/// Checks if the current CPU exposes AVX2 in `/proc/cpuinfo`.
pub(crate) fn has_avx2() -> Option<bool> {
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("flags").and_then(|s| s.split_once(':')) {
            return Some(rest.1.split_whitespace().any(|f| f == "avx2"));
        }
    }
    None
}

/// XDG data home (`$XDG_DATA_HOME` or `$HOME/.local/share`).
pub(crate) fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// XDG cache home (`$XDG_CACHE_HOME` or `$HOME/.cache`).
#[allow(dead_code)]
pub(crate) fn xdg_cache_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_parsing_handles_standard_proc_format() {
        let sample = "MemTotal:       32654120 kB\nMemFree:         2048000 kB\nMemAvailable:   16384000 kB\nSwapTotal:       8388608 kB\nSwapFree:        4194304 kB\n";
        assert_eq!(parse_meminfo_kib(sample, "MemTotal"), Some(32654120));
        assert_eq!(parse_meminfo_kib(sample, "MemAvailable"), Some(16384000));
        assert_eq!(parse_meminfo_kib(sample, "SwapTotal"), Some(8388608));
        assert_eq!(parse_meminfo_kib(sample, "Missing"), None);
    }

    #[test]
    fn os_release_pretty_name_is_unquoted() {
        let sample = "NAME=\"CachyOS Linux\"\nPRETTY_NAME=\"CachyOS\"\nID=cachyos\n";
        assert_eq!(parse_os_release_pretty(sample).as_deref(), Some("CachyOS"));
    }

    #[test]
    fn file_uri_percent_encodes_spaces_and_specials() {
        assert_eq!(
            file_uri(Path::new("/home/user/my reports/report #1.zip")),
            "file:///home/user/my%20reports/report%20%231.zip"
        );
    }

    #[test]
    fn drm_mode_parsing_accepts_standard_modes() {
        assert_eq!(parse_drm_mode("3440x1440"), Some((3440, 1440)));
        assert_eq!(parse_drm_mode("1920x1080i"), Some((1920, 1080)));
        assert_eq!(parse_drm_mode("bad"), None);
    }

    #[test]
    fn free_bytes_works_for_temp_and_nonexistent_child() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("does").join("not").join("exist");
        assert!(free_bytes(&child).is_some_and(|b| b > 0));
    }
}
