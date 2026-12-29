//! Linux `/proc` process inspection and termination helpers.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Returns lower-cased names of running processes (both `/proc/<pid>/comm` and
/// executable basenames from `/proc/<pid>/cmdline`, including `.exe` under Wine/Proton).
pub(crate) fn running_process_names() -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return names;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dir = entry.path();
        if let Ok(comm) = fs::read_to_string(dir.join("comm")) {
            let comm = comm.trim().to_ascii_lowercase();
            if !comm.is_empty() {
                names.push(comm);
            }
        }
        if let Ok(raw) = fs::read(dir.join("cmdline"))
            && let Some(first) = raw.split(|&b| b == 0).next()
            && !first.is_empty()
        {
            let arg0 = String::from_utf8_lossy(first);
            let base = arg0
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&arg0)
                .to_ascii_lowercase();
            if !base.is_empty() {
                names.push(base);
            }
        }
    }
    names
}

/// Reads `/proc/<pid>/cmdline` as UTF-8 lossy arguments.
pub(crate) fn cmdline(pid: u32) -> Option<Vec<String>> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if raw.is_empty() {
        return None;
    }
    Some(
        raw.split(|&b| b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
    )
}

/// Reads `(state, ppid)` from `/proc/<pid>/stat`.
fn stat_state_and_ppid(pid: u32) -> Option<(char, u32)> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close = text.rfind(')')?;
    let rest = text.get(close + 2..)?;
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let ppid = fields.next()?.parse::<u32>().ok()?;
    Some((state, ppid))
}

/// True while `pid` exists and is not a zombie.
pub(crate) fn is_alive(pid: u32) -> bool {
    let Some((state, _)) = stat_state_and_ppid(pid) else {
        return false;
    };
    state != 'Z'
}

/// Converts a Wine `Z:\...` command-line argument back to a Linux path if it looks like one.
pub(crate) fn wine_arg_to_linux_path(arg: &str) -> Option<PathBuf> {
    let rest = arg
        .strip_prefix("Z:\\")
        .or_else(|| arg.strip_prefix("z:\\"))
        .or_else(|| arg.strip_prefix("Z:/"))
        .or_else(|| arg.strip_prefix("z:/"))?;
    Some(PathBuf::from(format!("/{}", rest.replace('\\', "/"))))
}

/// Returns the Linux path of a process's executable (resolving Wine `Z:\...` args when present).
pub(crate) fn program_path(pid: u32) -> Option<PathBuf> {
    if let Some(args) = cmdline(pid)
        && let Some(first) = args.first()
    {
        if let Some(linux) = wine_arg_to_linux_path(first) {
            return Some(linux);
        }
        let p = Path::new(first);
        if p.is_absolute() && p.is_file() {
            return Some(p.to_owned());
        }
    }
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Returns all PIDs currently alive under `/proc`.
pub(crate) fn all_pids() -> Vec<u32> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| is_alive(pid))
        .collect()
}

/// Returns all direct and indirect child PIDs of `root_pid`.
pub(crate) fn descendants_of(root_pid: u32) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    for pid in all_pids() {
        if let Some((_, ppid)) = stat_state_and_ppid(pid) {
            parents.push((pid, ppid));
        }
    }
    let mut found = Vec::new();
    let mut frontier = vec![root_pid];
    while let Some(parent) = frontier.pop() {
        for &(pid, ppid) in &parents {
            if ppid == parent && !found.contains(&pid) {
                found.push(pid);
                frontier.push(pid);
            }
        }
    }
    found
}

/// Terminates `pid` gracefully (`SIGTERM`), escalating to `SIGKILL` after a short wait.
pub(crate) fn stop_process(pid: u32) -> io::Result<()> {
    let raw = i32::try_from(pid).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid pid"))?;
    // SAFETY: sending a signal to an integer PID is memory-safe.
    let rc = unsafe { libc::kill(raw, libc::SIGTERM) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(err);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !is_alive(pid) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(40));
    }
    // SAFETY: escalate to SIGKILL if the process ignored SIGTERM.
    unsafe {
        let _ = libc::kill(raw, libc::SIGKILL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_wine_z_drive_args_to_linux_paths() {
        assert_eq!(
            wine_arg_to_linux_path(r"Z:\home\user\tequila\native\tequila.exe"),
            Some(PathBuf::from("/home/user/tequila/native/tequila.exe"))
        );
        assert_eq!(wine_arg_to_linux_path("/usr/bin/wine"), None);
    }

    #[test]
    fn current_process_is_alive() {
        assert!(is_alive(std::process::id()));
    }
}
