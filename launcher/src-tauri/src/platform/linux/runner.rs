//! Native Linux runner for `tequila.exe` via `umu-run` + Proton or Wine.
//! Rust equivalent of `linux/common.sh`, `linux/run.sh`, and `linux/setup.sh`.

use std::{
    cmp::Ordering,
    env,
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

use crate::config::{Config, LinuxRunnerConfig};

/// Expected SHA-256 of Microsoft Windows SDK x64 `d3dcompiler_47.dll` (matching `linux/common.sh`).
pub(crate) const COMPILER_SHA256: &str =
    "3e56c1a0867aa04cbca948b3664fcac5d51275865cd044a45a3fd6ce636ee914";

/// Official Microsoft Windows SDK cabinet URL, SHA-256, and member name (matching `linux/setup.sh`).
const CAB_URL: &str = "https://download.microsoft.com/download/38ab8f6d-3676-4860-ae84-3361308b9d7f/KIT_BUNDLE_WINDOWSSDK_MEDIACREATION/Installers/61d57a7a82309cd161a854a6f4619e52.cab";
const CAB_SHA256: &str = "d951f1eefc051643ed28a0ba8bee804097bb9d6e7ee309d5c1be04f8272c0486";
const CAB_MEMBER: &str = "fil3585cb2ea5db13cc0838f8d06b5c9679";

/// Environment variables whose absolute Linux paths must be translated to `Z:\...`
/// before reaching Windows `tequila.exe`.
const PATH_ENV_VARS: &[&str] = &[
    "LARP_GAME_DIR",
    "LARP_CACHE_DIR",
    "LARP_DATA_DIR",
    "LARP_SHADER_REPLACE",
    "LARP_DLSS_PATH",
    "LARP_FSR_PATH",
    "LARP_XESS_PATH",
    "LARP_STREAMLINE_DIR",
    "LARP_DLSS_INT8_DIR",
    "LARP_MFG_UNLOCKER",
    "LARP_MODS_DIR",
    "LARP_MNK_BINDINGS",
    "LARP_LOG_FILE",
    "LARP_SDL_PATH",
    "LARP_DXIL",
    "TEQUILA_NATIVE_EMBED_DIR",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunnerKind {
    Proton,
    Wine,
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedRunner {
    pub kind: RunnerKind,
    pub command_path: PathBuf,
    pub proton_path: Option<PathBuf>,
    pub wine_prefix: PathBuf,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompilerStatus {
    Verified(PathBuf),
    Missing,
    Unexpected(PathBuf),
}

/// Converts an absolute Linux path into a Wine `Z:\...` path, rejecting characters
/// that cannot be represented safely in Wine paths (`:`, `\`, `\n`).
pub(crate) fn wine_path(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .with_context(|| format!("Path is not valid UTF-8: {}", path.display()))?;
    ensure!(
        !text.contains(':') && !text.contains('\\') && !text.contains('\n'),
        "Wine paths cannot contain colons, backslashes or newlines: {text}"
    );
    let normalized = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let norm_str = normalized.to_str().unwrap_or(text);
    Ok(format!("Z:{}", norm_str.replace('/', "\\")))
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

/// Searches `PATH` (plus `~/.local/bin`) for an executable named `name`.
pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return is_executable(direct).then(|| direct.to_owned());
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/bin").join(name);
        if is_executable(&local) {
            return Some(local);
        }
    }
    None
}

/// Version-aware natural comparison (matches GNU `sort -V` for `GE-Proton10-4` vs `GE-Proton9-27`).
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.as_bytes(), b.as_bytes());
    while !ai.is_empty() && !bi.is_empty() {
        let a_digit = ai[0].is_ascii_digit();
        let b_digit = bi[0].is_ascii_digit();
        if a_digit && b_digit {
            let an = ai.iter().take_while(|c| c.is_ascii_digit()).count();
            let bn = bi.iter().take_while(|c| c.is_ascii_digit()).count();
            let av: u64 = std::str::from_utf8(&ai[..an]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            let bv: u64 = std::str::from_utf8(&bi[..bn]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            match av.cmp(&bv) {
                Ordering::Equal => {
                    ai = &ai[an..];
                    bi = &bi[bn..];
                }
                ord => return ord,
            }
        } else {
            match ai[0].cmp(&bi[0]) {
                Ordering::Equal => {
                    ai = &ai[1..];
                    bi = &bi[1..];
                }
                ord => return ord,
            }
        }
    }
    ai.len().cmp(&bi.len())
}

/// Discovers an installed Proton directory (env `PROTONPATH`, configured path, or standard Steam paths).
pub(crate) fn find_proton(configured: Option<&Path>) -> Result<PathBuf> {
    let env_proton = env::var_os("PROTONPATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    if let Some(explicit) = env_proton.or_else(|| configured.filter(|p| !p.as_os_str().is_empty()).map(Path::to_owned)) {
        let bin = explicit.join("proton");
        ensure!(
            is_executable(&bin),
            "PROTONPATH must name an installed Proton directory containing executable `proton`: {}",
            explicit.display()
        );
        return Ok(fs::canonicalize(&explicit).unwrap_or(explicit));
    }

    let mut steam_roots = Vec::new();
    if let Some(data) = super::xdg_data_home() {
        steam_roots.push(data.join("Steam"));
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/share/Steam",
            ".steam/root",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ] {
            let p = home.join(rel);
            if !steam_roots.contains(&p) {
                steam_roots.push(p);
            }
        }
    }

    for steam in steam_roots {
        // 1. Prefer newest GE-Proton in compatibilitytools.d
        let compat = steam.join("compatibilitytools.d");
        if let Ok(entries) = fs::read_dir(&compat) {
            let mut ge: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(OsStr::to_str)
                        .is_some_and(|n| n.starts_with("GE-Proton"))
                        && is_executable(&p.join("proton"))
                })
                .collect();
            ge.sort_by(|a, b| {
                let an = a.file_name().and_then(OsStr::to_str).unwrap_or("");
                let bn = b.file_name().and_then(OsStr::to_str).unwrap_or("");
                natural_cmp(bn, an)
            });
            if let Some(best) = ge.into_iter().next() {
                return Ok(fs::canonicalize(&best).unwrap_or(best));
            }
        }

        // 2. Proton - Experimental
        let exp = steam.join("steamapps/common/Proton - Experimental");
        if is_executable(&exp.join("proton")) {
            return Ok(fs::canonicalize(&exp).unwrap_or(exp));
        }

        // 3. Newest numbered Proton in steamapps/common
        let common = steam.join("steamapps/common");
        if let Ok(entries) = fs::read_dir(&common) {
            let mut protons: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(OsStr::to_str)
                        .is_some_and(|n| n.starts_with("Proton "))
                        && is_executable(&p.join("proton"))
                })
                .collect();
            protons.sort_by(|a, b| {
                let an = a.file_name().and_then(OsStr::to_str).unwrap_or("");
                let bn = b.file_name().and_then(OsStr::to_str).unwrap_or("");
                natural_cmp(bn, an)
            });
            if let Some(best) = protons.into_iter().next() {
                return Ok(fs::canonicalize(&best).unwrap_or(best));
            }
        }
    }

    bail!("Install GE-Proton or Proton Experimental (or set Proton Path in Settings / PROTONPATH).")
}

/// Checks whether `path` is a valid 64-bit Windows PE (PE32+ / AMD64).
pub(crate) fn is_x64_pe(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else { return false };
    let mut header = [0u8; 64];
    if f.read_exact(&mut header).is_err() || &header[0..2] != b"MZ" {
        return false;
    }
    let pe_offset = u32::from_le_bytes([header[60], header[61], header[62], header[63]]) as u64;
    if pe_offset < 64 {
        return false;
    }
    use std::io::{Seek, SeekFrom};
    if f.seek(SeekFrom::Start(pe_offset)).is_err() {
        return false;
    }
    let mut pe = [0u8; 26];
    if f.read_exact(&mut pe).is_err() {
        return false;
    }
    // "PE\0\0", Machine = AMD64 (0x8664), Optional Header Magic = PE32+ (0x020b)
    &pe[0..4] == b"PE\0\0" && pe[4..6] == [0x64, 0x86] && pe[24..26] == [0x0b, 0x02]
}

/// Checks whether a DLL carries Wine's `"Wine builtin DLL"` DOS stub marker.
fn is_wine_builtin(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else { return false };
    let mut stub = [0u8; 128];
    let Ok(n) = f.read(&mut stub) else { return false };
    stub[..n].windows(16).any(|w| w == b"Wine builtin DLL")
}

fn check_wine_dll(root: &Path, prefix: &Path, name: &str) -> Result<()> {
    let dll_name = format!("{name}.dll");
    let beside = root.join(&dll_name);
    let sys32 = prefix.join("drive_c/windows/system32").join(&dll_name);
    let chosen = if beside.is_file() { beside } else { sys32 };
    if !chosen.is_file() || !is_x64_pe(&chosen) || is_wine_builtin(&chosen) {
        bail!(
            "Missing native {dll_name}. Configure x64 vkd3d-proton (d3d12/d3d12core) and DXVK (dxgi) in {} or beside tequila.exe.",
            prefix.display()
        );
    }
    Ok(())
}

/// Default `WINEPREFIX` for `kind`, respecting `WINEPREFIX`, launcher config, and legacy `vodka/` fallback.
pub(crate) fn default_prefix(kind: RunnerKind, cfg: &LinuxRunnerConfig) -> PathBuf {
    if let Some(env_pfx) = env::var_os("WINEPREFIX")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return env_pfx;
    }
    if cfg.wine_prefix.is_absolute() {
        return cfg.wine_prefix.clone();
    }
    let sub = match kind {
        RunnerKind::Proton => "proton",
        RunnerKind::Wine => "wine",
    };
    let share = super::xdg_data_home().unwrap_or_else(|| PathBuf::from("/tmp"));
    let tequila = share.join("tequila").join(sub);
    let vodka = share.join("vodka").join(sub);
    if !tequila.exists() && vodka.is_dir() {
        vodka
    } else {
        tequila
    }
}

/// Resolves the active Linux runner (Proton via `umu-run`, or plain Wine).
pub(crate) fn resolve_runner(root: &Path, cfg: &LinuxRunnerConfig) -> Result<ResolvedRunner> {
    let env_kind = env::var("TEQUILA_RUNNER")
        .or_else(|_| env::var("VODKA_RUNNER"))
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let mode = env_kind
        .as_deref()
        .unwrap_or_else(|| cfg.runner.trim());

    let resolve_proton = || -> Result<ResolvedRunner> {
        let umu = find_in_path("umu-run").context(
            "Install umu-launcher (`umu-run`) to launch TEQUILA with Proton — \
             Arch/CachyOS: `sudo pacman -S umu-launcher` · \
             Fedora: `sudo dnf install umu-launcher` · \
             Other distros: https://github.com/Open-Wine-Components/umu-launcher",
        )?;
        let configured = (!cfg.proton_path.as_os_str().is_empty()).then_some(cfg.proton_path.as_path());
        let proton = find_proton(configured)?;
        let prefix = default_prefix(RunnerKind::Proton, cfg);
        let proton_name = proton
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("Proton");
        Ok(ResolvedRunner {
            kind: RunnerKind::Proton,
            command_path: umu,
            proton_path: Some(proton.clone()),
            wine_prefix: prefix,
            label: format!("Proton ({proton_name}) via umu-run"),
        })
    };

    let resolve_wine = || -> Result<ResolvedRunner> {
        let wine_name = env::var("WINE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "wine".to_owned());
        let wine = find_in_path(&wine_name)
            .context("Install Wine or set WINE to its executable.")?;
        let prefix = default_prefix(RunnerKind::Wine, cfg);
        ensure!(
            prefix.join("drive_c").is_dir() && prefix.join("dosdevices/z:").exists(),
            "Select an initialized 64-bit Wine prefix with a Z: mapping to / (current: {}).",
            prefix.display()
        );
        check_wine_dll(root, &prefix, "d3d12")?;
        check_wine_dll(root, &prefix, "d3d12core")?;
        check_wine_dll(root, &prefix, "dxgi")?;
        let ver = Command::new(&wine)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Wine".into());
        Ok(ResolvedRunner {
            kind: RunnerKind::Wine,
            command_path: wine,
            proton_path: None,
            wine_prefix: prefix,
            label: ver,
        })
    };

    match mode {
        "proton" => resolve_proton(),
        "wine" => resolve_wine(),
        "" | "auto" => resolve_proton().or_else(|proton_err| {
            resolve_wine().map_err(|_| proton_err)
        }),
        other => bail!("TEQUILA_RUNNER must be auto, proton or wine (got `{other}`)."),
    }
}

/// Returns a short Wine/Proton description string for problem reports (`pcinfo::wine()`).
pub(crate) fn detected_runner_label() -> Option<String> {
    let cfg = LinuxRunnerConfig::default();
    if let Some(umu) = find_in_path("umu-run")
        && let Ok(proton) = find_proton(None)
    {
        let name = proton.file_name().and_then(OsStr::to_str).unwrap_or("Proton");
        return Some(format!("{name} ({})", umu.file_name().and_then(OsStr::to_str).unwrap_or("umu-run")));
    }
    if let Some(wine) = find_in_path("wine") {
        let ver = Command::new(wine)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());
        return ver.or_else(|| Some("wine".into()));
    }
    let _ = cfg;
    None
}

fn sha256_file(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

/// Checks whether the verified Microsoft x64 `d3dcompiler_47.dll` is present beside `tequila.exe`
/// or inside the Wine/Proton prefix.
pub(crate) fn check_compiler(root: &Path, prefix: Option<&Path>) -> CompilerStatus {
    // Check beside tequila.exe (case-insensitive match, like linux/common.sh)
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| n.eq_ignore_ascii_case("d3dcompiler_47.dll")) {
                let p = entry.path();
                if sha256_file(&p).as_deref() == Some(COMPILER_SHA256) {
                    return CompilerStatus::Verified(p);
                }
                return CompilerStatus::Unexpected(p);
            }
        }
    }
    if let Some(pfx) = prefix {
        for rel in [
            "drive_c/windows/system32/d3dcompiler_47.dll",
            "pfx/drive_c/windows/system32/d3dcompiler_47.dll",
        ] {
            let p = pfx.join(rel);
            if sha256_file(&p).as_deref() == Some(COMPILER_SHA256) {
                return CompilerStatus::Verified(p);
            }
        }
    }
    CompilerStatus::Missing
}

/// Downloads and verifies Microsoft Windows SDK x64 `d3dcompiler_47.dll`, placing it beside `tequila.exe`.
pub(crate) fn install_compiler(root: &Path) -> Result<PathBuf> {
    let dest = root.join("d3dcompiler_47.dll");
    match check_compiler(root, None) {
        CompilerStatus::Verified(p) => return Ok(p),
        CompilerStatus::Unexpected(p) => {
            bail!("Refusing to replace unexpected {}. Remove it first.", p.display());
        }
        CompilerStatus::Missing => {}
    }
    let cabextract = find_in_path("cabextract").context(
        "Install `cabextract` to extract d3dcompiler_47.dll — \
         Arch/CachyOS: `sudo pacman -S cabextract` · \
         Fedora: `sudo dnf install cabextract` · \
         Debian/Ubuntu: `sudo apt install cabextract` · \
         openSUSE: `sudo zypper install cabextract`",
    )?;
    let temp = tempfile::Builder::new()
        .prefix(".tequila-compiler-")
        .tempdir_in(root)
        .with_context(|| format!("Creating temporary folder in {}", root.display()))?;
    let cab_path = temp.path().join("sdk.cab");

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .context("Creating HTTP client")?;
    let mut response = client
        .get(CAB_URL)
        .send()
        .context("Downloading Microsoft Windows SDK shader compiler cabinet")?
        .error_for_status()
        .context("Microsoft SDK download returned an error")?;
    {
        let mut out = fs::File::create(&cab_path)?;
        std::io::copy(&mut response, &mut out)?;
    }
    ensure!(
        sha256_file(&cab_path).as_deref() == Some(CAB_SHA256),
        "Microsoft SDK cabinet checksum mismatch. Nothing installed."
    );

    let status = Command::new(cabextract)
        .args(["-q", "-L", "-F", CAB_MEMBER, "-d"])
        .arg(temp.path())
        .arg(&cab_path)
        .stdin(Stdio::null())
        .status()
        .context("Running cabextract")?;
    ensure!(status.success(), "cabextract failed to extract d3dcompiler_47.dll");

    let extracted = temp.path().join(CAB_MEMBER);
    ensure!(
        sha256_file(&extracted).as_deref() == Some(COMPILER_SHA256),
        "Extracted d3dcompiler_47.dll checksum mismatch. Nothing installed."
    );
    if fs::hard_link(&extracted, &dest).is_err() {
        fs::copy(&extracted, &dest).context("Installing d3dcompiler_47.dll")?;
    }
    Ok(dest)
}

/// Computes `PRESSURE_VESSEL_FILESYSTEMS_RW` entries for paths outside standard Steam Runtime mounts.
pub(crate) fn compute_expose_paths(existing: Option<&str>, paths: &[PathBuf]) -> Option<String> {
    let mut out: Vec<String> = existing
        .unwrap_or("")
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for path in paths {
        let Some(p) = path.to_str() else { continue };
        if !p.starts_with('/') {
            continue;
        }
        let standard = p == "/"
            || p.starts_with("/home/")
            || p.starts_with("/usr/")
            || (p.starts_with("/run/") && !p.starts_with("/run/media/"))
            || p.starts_with("/tmp/")
            || p.starts_with("/nix/")
            || p.starts_with("/etc/")
            || p.starts_with("/dev/")
            || p.starts_with("/sys/")
            || p.starts_with("/proc/");
        if standard {
            continue;
        }
        if !out.iter().any(|e| e == p) {
            out.push(p.to_owned());
        }
    }
    (!out.is_empty()).then(|| out.join(":"))
}

fn is_proton_prefix_ready(prefix: &Path) -> bool {
    prefix.join("pfx/drive_c/windows/system32/d3d12.dll").is_file()
        || prefix.join("drive_c/windows/system32/d3d12.dll").is_file()
}

fn append_winedlloverride(current: Option<&str>, extra: &str) -> String {
    match current.filter(|s| !s.is_empty()) {
        Some(prev) => format!("{prev};{extra}"),
        None => extra.to_owned(),
    }
}

/// Wraps a `Command` targeting Windows `tequila.exe` into a native Linux `umu-run` (Proton)
/// or `wine` invocation, translating paths and environment variables identically to `linux/run.sh`.
pub(crate) fn wrap_windows_command(orig: &Command, root: &Path, config: &Config) -> Result<Command> {
    let resolved = resolve_runner(root, &config.linux)?;
    let exe_path = Path::new(orig.get_program());
    let wine_exe = wine_path(exe_path)?;

    let mut exposed: Vec<PathBuf> = vec![
        fs::canonicalize(root).unwrap_or_else(|_| root.to_owned()),
        resolved.wine_prefix.clone(),
    ];

    // Translate positional arguments (stopping path translation after `--` for title args).
    let mut translated_args: Vec<OsString> = Vec::new();
    let mut after_sep = false;
    for arg in orig.get_args() {
        if arg == "--" {
            after_sep = true;
            translated_args.push(arg.to_owned());
            continue;
        }
        if !after_sep
            && let Some(s) = arg.to_str()
            && s.starts_with('/')
        {
            let p = Path::new(s);
            let dir = if p.is_file() { p.parent().unwrap_or(p) } else { p };
            exposed.push(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned()));
            translated_args.push(OsString::from(wine_path(p)?));
        } else {
            translated_args.push(arg.to_owned());
        }
    }

    let mut wrapped = Command::new(&resolved.command_path);
    wrapped.arg(&wine_exe).args(&translated_args);
    wrapped
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Keep working directory writable (data_dir if available, else root).
    let workdir = if config.paths.data_dir.is_absolute() {
        let _ = fs::create_dir_all(&config.paths.data_dir);
        config.paths.data_dir.as_path()
    } else {
        orig.get_current_dir().unwrap_or(root)
    };
    wrapped.current_dir(workdir);

    // Ensure prefix directory exists before launching.
    let _ = fs::create_dir_all(&resolved.wine_prefix);

    // Replay environment overrides from `orig`, translating Linux paths in PATH_ENV_VARS to `Z:\...`.
    let mut has_vkd3d_config = env::var_os("VKD3D_CONFIG").is_some();
    let mut dll_overrides = env::var("WINEDLLOVERRIDES").ok();

    for (key, val) in orig.get_envs() {
        let Some(val) = val else {
            wrapped.env_remove(key);
            continue;
        };
        let key_str = key.to_string_lossy();
        if key_str.eq_ignore_ascii_case("VKD3D_CONFIG") {
            has_vkd3d_config = true;
        }
        if key_str.eq_ignore_ascii_case("WINEDLLOVERRIDES") {
            dll_overrides = Some(val.to_string_lossy().into_owned());
            continue;
        }
        let is_path_var = PATH_ENV_VARS
            .iter()
            .any(|v| v.eq_ignore_ascii_case(&key_str));
        if is_path_var
            && let Some(s) = val.to_str()
            && s.starts_with('/')
        {
            let p = Path::new(s);
            let dir = if key_str.eq_ignore_ascii_case("LARP_MNK_BINDINGS")
                || key_str.eq_ignore_ascii_case("LARP_LOG_FILE")
                || key_str.eq_ignore_ascii_case("LARP_MFG_UNLOCKER")
                || key_str.eq_ignore_ascii_case("LARP_DXIL")
            {
                p.parent().unwrap_or(p)
            } else {
                p
            };
            exposed.push(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned()));
            wrapped.env(key, wine_path(p)?);
        } else {
            wrapped.env(key, val);
        }
    }

    if !has_vkd3d_config {
        wrapped.env("VKD3D_CONFIG", "pipeline_library_app_cache,no_descriptor_heap");
    }

    wrapped.env("WINEPREFIX", &resolved.wine_prefix);
    match resolved.kind {
        RunnerKind::Proton => {
            if let Some(proton) = &resolved.proton_path {
                wrapped.env("PROTONPATH", proton);
            }
            if env::var_os("GAMEID").is_none() {
                wrapped.env("GAMEID", "umu-default");
            }
            // When the Proton prefix is already initialized with vkd3d-proton, use
            // `PROTON_VERB=runinprefix` to bypass Proton's `steam.exe` GUI shim (which
            // spawns a separate `conhost.exe` window and detaches stdout/stderr from the
            // launcher's progress and console pipes). `runinprefix` skips Proton's
            // per-launch DLL override injection, so we request native vkd3d-proton/DXVK
            // explicitly alongside `d3dcompiler_47=n`.
            let prefix_ready = is_proton_prefix_ready(&resolved.wine_prefix);
            if env::var_os("PROTON_VERB").is_none() && prefix_ready {
                wrapped.env("PROTON_VERB", "runinprefix");
                dll_overrides = Some(append_winedlloverride(
                    dll_overrides.as_deref(),
                    "d3d12,d3d12core,dxgi,d3d11,d3d10core,d3d9,nvapi64,nvapi=n",
                ));
                if env::var_os("DXVK_ENABLE_NVAPI").is_none() {
                    wrapped.env("DXVK_ENABLE_NVAPI", "1");
                }
            }
            if env::var_os("STEAM_COMPAT_INSTALL_PATH").is_none() {
                wrapped.env("STEAM_COMPAT_INSTALL_PATH", root);
            }
            let existing_pv = env::var("PRESSURE_VESSEL_FILESYSTEMS_RW").ok();
            if let Some(pv) = compute_expose_paths(existing_pv.as_deref(), &exposed) {
                wrapped.env("PRESSURE_VESSEL_FILESYSTEMS_RW", pv);
            }
        }
        RunnerKind::Wine => {
            dll_overrides = Some(append_winedlloverride(
                dll_overrides.as_deref(),
                "d3d12,d3d12core,dxgi=n",
            ));
        }
    }
    let final_overrides = append_winedlloverride(dll_overrides.as_deref(), "d3dcompiler_47=n");
    wrapped.env("WINEDLLOVERRIDES", final_overrides);

    Ok(wrapped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wine_path_translates_slashes_and_rejects_bad_chars() {
        assert_eq!(
            wine_path(Path::new("/home/user/Games/tequila.exe")).unwrap(),
            r"Z:\home\user\Games\tequila.exe"
        );
        assert!(wine_path(Path::new("/tmp/bad:name")).is_err());
        assert!(wine_path(Path::new("/tmp/bad\\name")).is_err());
    }

    #[test]
    fn natural_cmp_orders_ge_proton_versions_correctly() {
        let mut list = vec!["GE-Proton9-27", "GE-Proton10-4", "GE-Proton11-17", "GE-Proton10-12"];
        list.sort_by(|a, b| natural_cmp(b, a));
        assert_eq!(list, vec!["GE-Proton11-17", "GE-Proton10-12", "GE-Proton10-4", "GE-Proton9-27"]);
    }

    #[test]
    fn compute_expose_paths_includes_media_and_custom_mounts_only() {
        let pv = compute_expose_paths(
            None,
            &[
                PathBuf::from("/home/user/tequila"),
                PathBuf::from("/run/media/user/Games"),
                PathBuf::from("/mnt/nvme/game"),
                PathBuf::from("/tmp/cache"),
            ],
        );
        assert_eq!(pv.as_deref(), Some("/run/media/user/Games:/mnt/nvme/game"));
    }

    #[test]
    fn x64_pe_detection_validates_amd64_pe32_plus() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ok.dll");
        let mut bytes = vec![0u8; 128];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&[0x64, 0x86]); // AMD64
        bytes[88..90].copy_from_slice(&[0x0b, 0x02]); // PE32+
        fs::write(&file, &bytes).unwrap();
        assert!(is_x64_pe(&file));
        assert!(!is_wine_builtin(&file));

        let bad = dir.path().join("bad.dll");
        fs::write(&bad, b"not a PE").unwrap();
        assert!(!is_x64_pe(&bad));
    }

    #[test]
    fn proton_prefix_readiness_detects_initialized_d3d12() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_proton_prefix_ready(dir.path()));
        let sys32 = dir.path().join("pfx/drive_c/windows/system32");
        fs::create_dir_all(&sys32).unwrap();
        fs::write(sys32.join("d3d12.dll"), b"stub").unwrap();
        assert!(is_proton_prefix_ready(dir.path()));
    }

    #[test]
    fn winedlloverride_appends_cleanly() {
        assert_eq!(append_winedlloverride(None, "d3dcompiler_47=n"), "d3dcompiler_47=n");
        assert_eq!(
            append_winedlloverride(Some("nvapi64=n"), "d3dcompiler_47=n"),
            "nvapi64=n;d3dcompiler_47=n"
        );
    }
}
