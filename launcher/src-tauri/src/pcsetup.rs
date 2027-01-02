//! PC Setup: checks of the PC that the usual crashes and slowdowns come from
//! (pagefile, NVIDIA shader heap profile, GPU choice, hardware scheduling,
//! driver, game files, remappers and overlays, RAM and disk), each with its
//! fix where one can be applied from here, and the import of saves from a
//! LarpCity install.
//!
//! The graphics preset by VRAM is decided here ([`recommended_preset`]) but
//! applied by the frontend, which owns the launcher config and settings.ini.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::{config::{Config, GAME_EXE}, process::command};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Warn,
    Bad,
    Info,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub status: Status,
    pub detail: String,
    /// Label of the button that fixes it, when it can be fixed from here.
    pub fix: Option<&'static str>,
    /// The fix asks for administrator rights (one UAC prompt).
    pub admin: bool,
    /// The fix takes effect after a restart of Windows.
    pub reboot: bool,
    /// (Game files) A folder near the chosen one that holds all of them.
    pub folder: Option<PathBuf>,
}

impl Check {
    fn new(id: &'static str, title: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Self { id, title, status, detail: detail.into(), fix: None, admin: false, reboot: false, folder: None }
    }
    fn fix(mut self, label: &'static str, admin: bool, reboot: bool) -> Self {
        if self.status != Status::Ok {
            self.fix = Some(label);
            self.admin = admin;
            self.reboot = reboot;
        }
        self
    }
}

/// Maximum pixel count considered "light" (1080p 16:9) for 7–10 GB cards.
const MAX_LIGHT_PIXELS: u64 = 1920 * 1080;

/// Parse `(width, height)` from strings like `"1920x1080"` or `"2560×1440"`.
/// Returns `None` for `"default"`, `"auto"`, empty, or malformed values.
fn parse_resolution(resolution: &str) -> Option<(u32, u32)> {
    let (w, h) = resolution.trim().split_once(['x', 'X', '×'])?;
    let w = w.trim().parse::<u32>().ok()?;
    let h = h.trim().parse::<u32>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

fn is_upscaler_name(upscaler: &str) -> bool {
    matches!(
        upscaler.trim().to_ascii_lowercase().as_str(),
        "dlss" | "fsr" | "xess" | "anr" | "dittosr" | "auto" | "default"
    )
}

/// Whether `upscaler` with `upscaler_mode` actively reduces internal render
/// resolution (DLAA / Native AA does not save VRAM).
fn is_upscaler_active(upscaler: &str, upscaler_mode: &str) -> bool {
    if upscaler_mode.trim().eq_ignore_ascii_case("native") {
        return false;
    }
    is_upscaler_name(upscaler)
}

/// Recommended console profile and texture detail for a card with
/// `vram_gb` GB, target `resolution` `(width, height)`, `upscaler`, and
/// `upscaler_mode`:
/// - `< 7 GB`: Series S, textures two levels down.
/// - `7..11 GB`: Series S above 1920×1080 pixels (or unknown resolution)
///   without active upscaling (native AA counts as unscaled); no forced
///   warning at `<= 1920×1080` pixels or with downscaling upscaler active.
/// - `>= 11 GB`: no restriction.
/// (Suggested, never forced: the Setup tab applies it on request.)
pub fn recommended_preset_for_ex(
    vram_gb: f64,
    resolution: Option<(u32, u32)>,
    upscaler: &str,
    upscaler_mode: &str,
) -> Option<(&'static str, &'static str)> {
    if vram_gb <= 0.0 {
        None
    } else if vram_gb < 7.0 {
        Some(("series-s", "2 levels down"))
    } else if vram_gb < 11.0 {
        let light_res = resolution.is_some_and(|(w, h)| (w as u64) * (h as u64) <= MAX_LIGHT_PIXELS);
        if light_res || is_upscaler_active(upscaler, upscaler_mode) {
            None
        } else {
            Some(("series-s", "default"))
        }
    } else {
        None
    }
}

/// Backward-compatible wrapper around [`recommended_preset_for_ex`] that assumes
/// standard 16:9 width from `height` and a non-native upscaler mode.
#[allow(dead_code)]
pub fn recommended_preset_for(
    vram_gb: f64,
    height: Option<u32>,
    upscaler: &str,
) -> Option<(&'static str, &'static str)> {
    recommended_preset_for_ex(vram_gb, height.map(|h| (1920, h)), upscaler, "")
}

/// Backward-compatible VRAM-only wrapper around [`recommended_preset_for_ex`].
#[allow(dead_code)]
pub fn recommended_preset(vram_gb: f64) -> Option<(&'static str, &'static str)> {
    recommended_preset_for_ex(vram_gb, None, "off", "")
}

// ---------------------------------------------------------------------------
// Small Windows readers, through the tools every Windows has (reg, tasklist).
// ---------------------------------------------------------------------------

/// How long a small helper program may take before it is ended.
const HELPER_LIMIT: Duration = Duration::from_secs(20);

/// Runs a small helper program (no window, no administrator prompt) and ends it
/// when it does not answer, so a check or a fix never stands for ever.
fn within(child: &mut Command, limit: Duration) -> std::io::Result<ExitStatus> {
    let mut child = child.spawn()?;
    let from = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if from.elapsed() >= limit {
            let _ = child.kill();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("Windows did not answer in {} seconds. An antivirus may be holding it; try again.", limit.as_secs()),
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = command(program).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The data of value `name` under `key` as `reg query` prints it.
pub(crate) fn reg_value(key: &str, name: &str) -> Option<String> {
    let text = run("reg.exe", &["query", key, "/v", name])?;
    parse_reg_value(&text, name)
}

pub(crate) fn parse_reg_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(name)?;
        let rest = rest.trim_start();
        let (_kind, data) = rest.split_once(char::is_whitespace)?;
        Some(data.trim().to_owned())
    })
}

pub(crate) fn dword(data: &str) -> Option<u32> {
    u32::from_str_radix(data.trim().trim_start_matches("0x"), 16).ok()
}

/// Lower-case image names of the running processes.
fn processes() -> Vec<String> {
    run("tasklist.exe", &["/FO", "CSV", "/NH"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().strip_prefix('"')?.split('"').next().map(str::to_ascii_lowercase))
        .collect()
}

/// The running programs that read or remap controllers, and whether Steam is one of them.
pub(crate) fn controller_programs() -> (Vec<&'static str>, bool) {
    controller_programs_in(&processes())
}

fn controller_programs_in(procs: &[String]) -> (Vec<&'static str>, bool) {
    let mut found = running(REMAPPERS, procs);
    let steam = procs.iter().any(|p| p == "steam.exe");
    if steam {
        found.push("Steam");
    }
    (found, steam)
}

/// The XInput slots (0 to 3) with a controller connected.
#[cfg(windows)]
pub(crate) fn xinput_slots() -> Vec<u8> {
    use std::ffi::c_void;

    /// `XINPUT_STATE`: a packet number and 12 bytes of buttons, triggers and sticks.
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    struct XInputState {
        packet: u32,
        gamepad: [u16; 6],
    }
    type GetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    for name in ["xinput1_4.dll", "xinput9_1_0.dll"] {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a zero-terminated name; the launcher searches System32 only for it (`dll_search`).
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            continue;
        }
        // SAFETY: a module just loaded and a zero-terminated name.
        let address = unsafe { GetProcAddress(module, c"XInputGetState".as_ptr().cast()) };
        let slots = (!address.is_null()).then(|| {
            // SAFETY: `XInputGetState` has this signature in both libraries.
            let get_state: GetState = unsafe { std::mem::transmute(address) };
            (0..4u8)
                .filter_map(|slot| {
                    let mut state = XInputState::default();
                    // SAFETY: `state` is writable and has the size of `XINPUT_STATE`. 0 is ERROR_SUCCESS.
                    (unsafe { get_state(u32::from(slot), &mut state) == 0 }).then_some(slot + 1)
                })
                .collect()
        });
        // SAFETY: loaded above, and `get_state` is no longer used.
        unsafe { FreeLibrary(module) };
        if let Some(slots) = slots {
            return slots;
        }
    }
    Vec::new()
}

#[cfg(not(windows))]
pub(crate) fn xinput_slots() -> Vec<u8> {
    Vec::new()
}

fn elevated_powershell_command(script: &str) -> String {
    let inner = crate::process::ps_single_quote(script);
    format!(
        "$p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-NonInteractive','-Command',{inner}; exit $p.ExitCode"
    )
}

/// Runs `script` in an elevated PowerShell (one UAC prompt) and waits for it.
fn elevated_powershell(script: &str) -> Result<()> {
    let outer = elevated_powershell_command(script);
    let status = command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &outer])
        .status()
        .context("Starting PowerShell")?;
    if !status.success() {
        bail!("The change was not made (administrator approval canceled or failed).");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Hardware facts
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub(crate) gpu: String,
    pub(crate) vendor: u32,
    vram_gb: f64,
    /// NVIDIA's driver version (e.g. 572.16), from the user-mode driver version.
    pub(crate) nvidia_driver: Option<(u32, u32)>,
    /// Windows' own number for the driver, of any maker.
    pub(crate) driver_raw: Option<String>,
    /// Hardware (non-software) adapters.
    adapters: usize,
    ram_gb: f64,
}

#[cfg(windows)]
pub(crate) fn facts() -> Facts {
    use windows::Win32::{
        Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIFactory6, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE},
        System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    };
    use windows::core::Interface;
    let mut facts = Facts::default();
    // SAFETY: plain DXGI queries; the descriptors are filled by DXGI.
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut adapters: Vec<IDXGIAdapter1> = Vec::new();
            if let Ok(f6) = factory.cast::<IDXGIFactory6>() {
                let mut i = 0;
                while let Ok(a) = f6.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) {
                    adapters.push(a);
                    i += 1;
                }
            } else {
                let mut i = 0;
                while let Ok(a) = factory.EnumAdapters1(i) {
                    adapters.push(a);
                    i += 1;
                }
            }
            let hardware: Vec<_> = adapters
                .into_iter()
                .filter_map(|a| a.GetDesc1().ok().map(|d| (a, d)))
                .filter(|(_, d)| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
                // Real GPUs only: virtual display adapters (Parsec, remote
                // desktop) have no video memory and are no choice for a game.
                .filter(|(_, d)| d.DedicatedVideoMemory > 0 || matches!(d.VendorId, 0x10de | 0x1002 | 0x8086))
                .collect();
            facts.adapters = hardware.len();
            if let Some((adapter, desc)) = hardware.first() {
                facts.gpu = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned();
                facts.vendor = desc.VendorId;
                facts.vram_gb = desc.DedicatedVideoMemory as f64 / (1u64 << 30) as f64;
                if let Ok(umd) = adapter.CheckInterfaceSupport(&IDXGIDevice::IID) {
                    let umd = umd as u64;
                    facts.driver_raw = Some([48, 32, 16, 0].map(|by| (umd >> by & 0xffff).to_string()).join("."));
                    if desc.VendorId == 0x10de {
                        facts.nvidia_driver = Some(nvidia_version(umd));
                    }
                }
            }
        }
        let mut memory = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut memory).is_ok() {
            facts.ram_gb = memory.ullTotalPhys as f64 / (1u64 << 30) as f64;
        }
    }
    facts
}

#[cfg(not(windows))]
pub(crate) fn facts() -> Facts {
    Facts::default()
}

/// NVIDIA's version from the user-mode driver version `a.b.c.d` (e.g.
/// 32.0.15.7216 → 572.16): the last digit of `c` and the four of `d`.
fn nvidia_version(umd: u64) -> (u32, u32) {
    let c = ((umd >> 16) & 0xffff) as u32;
    let d = (umd & 0xffff) as u32;
    let joined = (c % 10) * 10000 + d;
    (joined / 100, joined % 100)
}

/// The oldest NVIDIA driver the Setup tab is happy with.
const MIN_NVIDIA_DRIVER: (u32, u32) = (572, 16);

// ---------------------------------------------------------------------------
// Checks
// ---------------------------------------------------------------------------

const MEMORY_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const GRAPHICS_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const GPU_PREFS_KEY: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";

/// How the pagefile is set, from the `PagingFiles` value.
#[derive(Debug, PartialEq)]
enum Pagefile {
    None,
    /// System managed (on some drive, or on all of them).
    Managed,
    /// Fixed sizes: the largest maximum in MB.
    Custom(u64),
}

fn parse_pagefile(data: &str) -> Pagefile {
    let entries: Vec<&str> = data.split("\\0").map(str::trim).filter(|e| !e.is_empty()).collect();
    if entries.is_empty() {
        return Pagefile::None;
    }
    let mut largest = 0;
    for entry in entries {
        let parts: Vec<&str> = entry.split_whitespace().collect();
        let sizes: Vec<u64> = parts.iter().skip(1).filter_map(|p| p.parse().ok()).collect();
        if entry.starts_with('?') || sizes.is_empty() || sizes.iter().all(|&s| s == 0) {
            return Pagefile::Managed;
        }
        largest = largest.max(*sizes.last().unwrap_or(&0));
    }
    Pagefile::Custom(largest)
}

fn extract_drive(entry: &str) -> Option<String> {
    let trimmed = entry.trim().trim_start_matches(r"\??\");
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

/// Drives that have a system-managed pagefile according to `PagingFiles` (and
/// `ExistingPageFiles` when `PagingFiles` uses `?:\pagefile.sys`), falling back
/// to `sys_drive` when no explicit drive letter is present (#236).
fn managed_pagefile_drives(paging_files: &str, existing: Option<&str>, sys_drive: &str) -> Vec<String> {
    let mut drives = Vec::new();
    let mut saw_auto = false;
    for entry in paging_files.split("\\0").map(str::trim).filter(|e| !e.is_empty()) {
        let parts: Vec<&str> = entry.split_whitespace().collect();
        let sizes: Vec<u64> = parts.iter().skip(1).filter_map(|p| p.parse().ok()).collect();
        let is_managed = entry.starts_with('?') || sizes.is_empty() || sizes.iter().all(|&s| s == 0);
        if !is_managed {
            continue;
        }
        if entry.starts_with('?') {
            saw_auto = true;
        } else if let Some(d) = extract_drive(entry)
            && !drives.contains(&d)
        {
            drives.push(d);
        }
    }
    if saw_auto
        && let Some(existing) = existing
    {
        for entry in existing.split("\\0").map(str::trim).filter(|e| !e.is_empty()) {
            if let Some(d) = extract_drive(entry)
                && !drives.contains(&d)
            {
                drives.push(d);
            }
        }
    }
    if drives.is_empty() {
        drives.push(extract_drive(sys_drive).unwrap_or_else(|| "C:".to_owned()));
    }
    drives
}

fn check_pagefile(facts: &Facts) -> Check {
    let title = "Windows pagefile";
    if crate::pcinfo::wine().is_some() {
        return Check::new("pagefile", title, Status::Info, "Not used under Wine or Proton: the game's memory is the PC's RAM and Linux swap.");
    }
    let raw = reg_value(MEMORY_KEY, "PagingFiles");
    let state = raw.as_deref().map(parse_pagefile);
    let ram_mb = (facts.ram_gb.max(0.0) * 1024.0) as u64;
    let min_commit_mb: u64 = 36 * 1024;
    let wanted_mb = min_commit_mb.saturating_sub(ram_mb).max(16 * 1024);
    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    match state {
        Some(Pagefile::Managed) => {
            let existing = reg_value(MEMORY_KEY, "ExistingPageFiles");
            let drives = managed_pagefile_drives(raw.as_deref().unwrap_or(""), existing.as_deref(), &sys_drive);
            let best = drives
                .iter()
                .filter_map(|d| free_gb(Path::new(&format!("{d}\\"))).map(|free| (d.as_str(), free)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((drive, free)) = best
                && free < 20.0
            {
                Check::new(
                    "pagefile",
                    title,
                    Status::Warn,
                    format!(
                        "System managed, but only {free:.1} GB free on {drive} — Windows needs ~20 GB free to grow the pagefile or the game can crash with os error 1455."
                    ),
                )
            } else {
                Check::new("pagefile", title, Status::Ok, "System managed: Windows grows it when the game needs more memory.")
            }
        }
        Some(Pagefile::Custom(mb)) if mb >= wanted_mb => {
            Check::new("pagefile", title, Status::Ok, format!("Custom, up to {} GB.", mb / 1024))
        }
        Some(Pagefile::Custom(mb)) => Check::new(
            "pagefile",
            title,
            Status::Bad,
            format!(
                "Custom and small (up to {} GB; commit limit ~{} GB). The game and shader compiler can crash with os error 1455 / 0xC0000409 when commit runs out.",
                mb / 1024,
                (ram_mb + mb) / 1024
            ),
        )
        .fix("Set to System Managed", true, true),
        Some(Pagefile::None) => Check::new("pagefile", title, Status::Bad, "Turned off. The game needs one: crashes with os error 1455 are likely.")
            .fix("Set to System Managed", true, true),
        None => Check::new("pagefile", title, Status::Info, "Could not be read."),
    }
}

fn check_gpu(facts: &Facts) -> Check {
    let title = "Graphics card";
    if facts.gpu.is_empty() {
        return Check::new("gpu", title, Status::Info, "Could not be read.");
    }
    let vram = format!("{} · {:.0} GB VRAM", facts.gpu, facts.vram_gb);
    match facts.vendor {
        0x10de => Check::new("gpu", title, Status::Ok, vram),
        0x1002 => Check::new(
            "gpu",
            title,
            Status::Warn,
            format!("{vram}. TEQUILA is tuned and tested on NVIDIA only; AMD cards often crash in the shader compiler. LarpCity has a separate AMD build."),
        )
        .fix("Open LarpCity releases", false, false),
        _ => Check::new("gpu", title, Status::Warn, format!("{vram}. TEQUILA is tuned and tested on NVIDIA only.")),
    }
}

fn check_driver(facts: &Facts) -> Option<Check> {
    let (major, minor) = facts.nvidia_driver?;
    let title = "NVIDIA driver";
    let detail = format!("Version {major}.{minor:02}.");
    Some(if (major, minor) >= MIN_NVIDIA_DRIVER {
        Check::new("driver", title, Status::Ok, detail)
    } else {
        Check::new(
            "driver",
            title,
            Status::Warn,
            format!("{detail} Older than {}.{:02}: update for DLSS 4 / Frame Generation and fewer driver resets.", MIN_NVIDIA_DRIVER.0, MIN_NVIDIA_DRIVER.1),
        )
        .fix("Get the latest driver", false, false)
    })
}

fn check_preset(
    facts: &Facts,
    console: &str,
    texture: &str,
    resolution: &str,
    upscaler: &str,
    upscaler_mode: &str,
) -> Option<Check> {
    let parsed = parse_resolution(resolution);
    let (want_console, want_texture) =
        recommended_preset_for_ex(facts.vram_gb, parsed, upscaler, upscaler_mode)?;
    let title = "Settings for your VRAM";
    let ok = console == want_console && (want_texture == "default" || texture == want_texture);
    let wanted = if want_texture == "default" {
        "Series S".to_owned()
    } else {
        "Series S and Texture Detail −2 levels (fixes textures staying black or blurry on 6 GB cards)".to_owned()
    };
    let reason = if want_texture == "default" {
        let res = parsed
            .map(|(w, h)| {
                if (w as u64) * 9 == (h as u64) * 16 {
                    format!(" at {h}p")
                } else {
                    format!(" at {w}×{h}")
                }
            })
            .unwrap_or_default();
        let up = if is_upscaler_name(upscaler) && upscaler_mode.trim().eq_ignore_ascii_case("native") {
            " with native AA"
        } else {
            " without upscaling"
        };
        format!("{:.0} GB{res}{up}", facts.vram_gb)
    } else {
        format!("{:.0} GB", facts.vram_gb)
    };
    Some(if ok {
        Check::new("preset", title, Status::Ok, format!("Matches the recommendation for {reason}: {wanted}."))
    } else {
        Check::new("preset", title, Status::Warn, format!("Recommended for {reason}: {wanted}."))
            .fix("Apply recommended", false, false)
    })
}

fn check_nvprofile(facts: &Facts, exe: &Path, root: &Path) -> Option<Check> {
    if facts.vendor != 0x10de || !exe.is_file() {
        return None;
    }
    let title = "NVIDIA shader cache profile";
    let code = within(command(exe).current_dir(root).arg("nvprofile"), HELPER_LIMIT).ok()?.code();
    Some(match code {
        Some(0) => Check::new("nvprofile", title, Status::Ok, "The driver's shader heap is raised for tequila.exe (fewer 0x887A0005 device resets)."),
        Some(2) => Check::new("nvprofile", title, Status::Warn, "The driver's shader heap is at its default 512 MB: 8 GB cards can hit 0x887A0005 device resets.")
            .fix("Apply NVIDIA profile", true, false),
        _ => Check::new("nvprofile", title, Status::Info, "Could not be checked."),
    })
}

fn gpu_pref_value(exe: &Path) -> Option<String> {
    reg_value(GPU_PREFS_KEY, &exe.to_string_lossy())
}

/// The programs Windows keeps a GPU preference for: `tequila.exe`, and the native version's own.
fn gpu_programs(config: &Config) -> Vec<PathBuf> {
    let exe = &config.paths.larp_exe;
    let native = crate::native::folder(exe)
        .map(|folder| folder.join(crate::native::PROGRAM));
    [Some(exe.clone()), native].into_iter().flatten().collect()
}

/// Room for what the native version makes, and whether it was made. (`tequila.exe` writes the programs it needs itself.)
fn check_native(config: &Config) -> Option<Check> {
    let title = "Game's own files";
    let state = crate::native::state(config).ok()?;
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    Some(if let Some((free, needed)) = state.lacks_room() {
        Check::new("native", title, Status::Warn, format!("Only {:.1} GB free: Tequila needs {:.1} GB for the files it makes from your game.", gb(free), gb(needed)))
    } else if state.made && state.missing.is_empty() {
        Check::new("native", title, Status::Ok, "Ready.")
    } else {
        Check::new("native", title, Status::Info, "The first start makes its files from your game. That takes several minutes, once.")
    })
}

/// The size of the window onto the card's memory in `nvidia-smi -q -d MEMORY`, in MiB.
fn bar1(text: &str) -> Option<u64> {
    let (_, after) = text.split_once("BAR1 Memory Usage")?;
    let line = after.lines().find(|line| line.trim_start().starts_with("Total"))?;
    line.split_once(':')?.1.split_whitespace().next()?.parse().ok()
}

/// Without Resizable BAR the window is 256 MiB; with it, larger (usually full VRAM, or a larger partial BAR such as 8 GiB on a 16 GiB-modded card).
fn is_rebar(bar1_mib: u64) -> bool {
    bar1_mib > 256
}

/// Whether the processor sees an expanded BAR1 window on an NVIDIA card, as its driver says. `None`: another maker's, or not known.
fn nvidia_rebar(vendor: u32) -> Option<bool> {
    // (Asked for memory alone: the full list has the card's serial number.)
    let said = (vendor == 0x10de).then(|| run("nvidia-smi.exe", &["-q", "-d", "MEMORY"])).flatten()?;
    Some(is_rebar(bar1(&said)?))
}

/// The game does not start without Resizable BAR.
fn check_rebar(facts: &Facts) -> Option<Check> {
    nvidia_rebar(facts.vendor).map(told_rebar)
}

fn told_rebar(on: bool) -> Check {
    let title = "Resizable BAR";
    if on {
        return Check::new("rebar", title, Status::Ok, "On (Tequila needs it).");
    }
    Check::new(
        "rebar",
        title,
        Status::Bad,
        "Off: the game cannot start. Turn it on in the BIOS: Resizable BAR and Above 4G Decoding on, CSM off. \
         NVIDIA Control Panel, Help, System Information then says \"Resizable BAR: Yes\". If it is on in the BIOS and does not work, update the BIOS. \
         RTX 30 cards may need NVIDIA's firmware update as well; RTX 20 cards and older do not have it: \
         Tequila 2.0.0-legacy is the last version that plays without it.",
    )
}

fn check_gpu_preference(facts: &Facts, exes: &[PathBuf]) -> Option<Check> {
    if facts.adapters < 2 || !exes.first()?.is_file() {
        return None;
    }
    let title = "GPU used by tequila.exe";
    Some(if exes.iter().all(|exe| gpu_pref_value(exe).is_some_and(|v| v.contains("GpuPreference=2"))) {
        Check::new("gpupref", title, Status::Ok, "Set to High performance.")
    } else {
        Check::new(
            "gpupref",
            title,
            Status::Warn,
            "This PC has more than one GPU. Windows may run the game on the integrated one (very slow, or 0xC0000409 crashes).",
        )
        .fix("Use High performance GPU", false, false)
    })
}

fn check_hags(facts: &Facts) -> Option<Check> {
    if facts.vendor != 0x10de {
        return None;
    }
    let mode = reg_value(GRAPHICS_KEY, "HwSchMode").and_then(|d| dword(&d));
    Some(hags_check(mode, windows_build()))
}

/// The first build of Windows 11.
const WINDOWS_11_BUILD: u32 = 22000;

/// `HwSchMode` is 2 for on and 1 for off. Windows writes it only once somebody chose: without it Windows 11 has
/// the scheduling on, and Windows 10 off.
fn hags_check(mode: Option<u32>, build: u32) -> Check {
    let title = "Hardware-accelerated GPU scheduling";
    match mode {
        Some(2) => Check::new("hags", title, Status::Ok, "On (needed for DLSS Frame Generation)."),
        Some(1) => Check::new("hags", title, Status::Warn, "Off: DLSS Frame Generation cannot run without it.").fix("Turn on", true, true),
        _ if build >= WINDOWS_11_BUILD => {
            Check::new("hags", title, Status::Ok, "On by default in Windows 11 (needed for DLSS Frame Generation).")
        }
        _ => Check::new("hags", title, Status::Warn, "Off: DLSS Frame Generation cannot run without it.").fix("Turn on", true, true),
    }
}

/// The build of this Windows; 0 when unknown.
#[cfg(windows)]
fn windows_build() -> u32 {
    use windows::{Wdk::System::SystemServices::RtlGetVersion, Win32::System::SystemInformation::OSVERSIONINFOW};
    let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: the writable structure has the size recorded in dwOSVersionInfoSize.
    if unsafe { RtlGetVersion(&mut version) }.is_ok() { version.dwBuildNumber } else { 0 }
}

#[cfg(not(windows))]
fn windows_build() -> u32 {
    0
}

/// The game's program, and files of the game beside it whose absence it stops on.
pub(crate) const GAME_FILES: [&str; 3] = [GAME_EXE, "appdata0.rpf", r"data\ttdb\graphics\ttdb_graphics.ttpf"];
/// So many entries of a folder are looked at for the right one.
const LOOKED_AT: usize = 2000;

/// What there is of the game in a folder.
#[derive(Debug)]
pub(crate) enum GameFolder {
    Whole,
    /// It is not there itself.
    Gone,
    /// Windows does not let it be read.
    Closed(io::Error),
    /// These files are there, and Windows does not let them be read.
    ClosedFiles(Vec<&'static str>, io::Error),
    Lacks(Vec<&'static str>),
}

fn game_file(dir: &Path, name: &str) -> PathBuf {
    name.split('\\').fold(dir.to_owned(), |path, part| path.join(part))
}

fn is_gone(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

pub(crate) fn game_folder(dir: &Path) -> GameFolder {
    // (Drives that are not connected are "not found" too.)
    match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return GameFolder::Gone,
        Err(error) => return GameFolder::Closed(error),
        Ok(_) => {}
    }
    let (mut lacks, mut closed, mut why) = (Vec::new(), Vec::new(), None);
    for name in GAME_FILES {
        let file = game_file(dir, name);
        match fs::metadata(&file).and_then(|about| if about.is_file() { fs::File::open(&file).map(|_| true) } else { Ok(false) }) {
            Ok(true) => {}
            Ok(false) => lacks.push(name),
            Err(error) if is_gone(&error) => lacks.push(name),
            // (A game that runs may hold it for itself.)
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(32) => {}
            Err(error) => {
                closed.push(name);
                why.get_or_insert(error);
            }
        }
    }
    match why {
        _ if !lacks.is_empty() => GameFolder::Lacks(lacks),
        Some(error) => GameFolder::ClosedFiles(closed, error),
        None => GameFolder::Whole,
    }
}

/// A folder that holds all of the game's files: the one above `dir`, one in `dir`, or one beside it.
pub(crate) fn game_nearby(dir: &Path) -> Option<PathBuf> {
    let whole = |dir: &PathBuf| GAME_FILES.iter().all(|name| game_file(dir, name).is_file());
    let folders_of = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .take(LOOKED_AT)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        found.sort();
        found
    };
    let above = dir.parent().filter(|above| !above.as_os_str().is_empty());
    let beside = || above.map(folders_of).unwrap_or_default().into_iter().filter(|other| other != dir);
    above.map(Path::to_owned).into_iter().chain(folders_of(dir)).find(whole).or_else(|| beside().find(whole))
}

pub fn check_game_files(game_dir: &Path) -> Check {
    let title = "Game files";
    let choose = "Choose game folder";
    if game_dir.as_os_str().is_empty() {
        return Check::new("gamefiles", title, Status::Info, "Choose the game folder in Settings → Game & Paths first.").fix(choose, false, false);
    }
    let at = game_dir.display();
    let detail = match game_folder(game_dir) {
        GameFolder::Whole => return Check::new("gamefiles", title, Status::Ok, "The files the game checks at start are there."),
        GameFolder::Gone => format!("The chosen game folder is not there: {at}. If it is on another drive, connect that drive. Otherwise choose the folder again."),
        GameFolder::Closed(error) => format!("The chosen game folder cannot be read: {at}. Windows says: {error}"),
        GameFolder::ClosedFiles(names, error) => format!("Windows does not let these game files be read: {}. The chosen game folder is {at}. Windows says: {error}", names.join(", ")),
        GameFolder::Lacks(names) => {
            format!("Not in the chosen game folder {at}: {}. If your copy of the game is complete, it is in another folder: choose the one with these files.", names.join(", "))
        }
    };
    let mut check = Check::new("gamefiles", title, Status::Bad, detail).fix(choose, false, false);
    check.folder = game_nearby(game_dir);
    check
}

/// Common filename grammar. Only the updater accepts future sidecar types.
pub(crate) fn shader_extension(name: &str) -> Option<&str> {
    let mut parts = name.split('.');
    let hash = parts.next()?;
    if hash.len() != 16
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        || !matches!(parts.next()?, "compute" | "pixel" | "vertex" | "mesh")
    {
        return None;
    }
    let ext = parts.next()?;
    parts.next().is_none().then_some(ext)
}

/// Subfolders of shader-replace/ in a release up to 2.0.0-legacy, which the player may go back to: nvidia-od/, and raw/ for the raw
/// shadow programs (LARP_RAW_SHADOWS).
pub(crate) const SHADER_SUBDIRS: &[&str] = &["nvidia-od", "raw"];
/// Programs that remap controllers (and can swap or double buttons) and
/// overlays that hook the game's presentation.
const REMAPPERS: &[(&str, &str)] = &[
    ("ds4windows.exe", "DS4Windows"),
    ("dsx.exe", "DSX"),
    ("rewasd.exe", "reWASD"),
    ("rewasdengine.exe", "reWASD"),
    ("x360ce.exe", "x360ce"),
    ("joytokey.exe", "JoyToKey"),
    ("antimicrox.exe", "AntiMicroX"),
];
// (Not MSI Afterburner itself: what it draws in a game is drawn by RivaTuner Statistics Server.)
const OVERLAYS: &[(&str, &str)] = &[("rtss.exe", "RivaTuner Statistics Server")];

fn running(list: &[(&str, &'static str)], procs: &[String]) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = list.iter().filter(|(exe, _)| procs.iter().any(|p| p == exe)).map(|(_, n)| *n).collect();
    found.dedup();
    found
}

fn check_controllers(procs: &[String]) -> Check {
    let title = "Controller remappers";
    let found = running(REMAPPERS, procs);
    if found.is_empty() {
        Check::new(
            "remappers",
            title,
            Status::Ok,
            "None running. If buttons still feel swapped, turn off Steam Input for TEQUILA (when added to Steam) and the controller's own remap app (e.g. SCUF).",
        )
    } else {
        Check::new(
            "remappers",
            title,
            Status::Warn,
            format!(
                "{} running: it can swap triggers and bumpers or send each button twice. Close it while playing (TEQUILA reads Xbox, PlayStation and most pads directly).",
                found.join(", ")
            ),
        )
    }
}

fn check_overlays(procs: &[String]) -> Option<Check> {
    let found = running(OVERLAYS, procs);
    (!found.is_empty()).then(|| {
        Check::new(
            "overlays",
            "Overlays",
            Status::Warn,
            format!("{} running: its overlay can crash Frame Generation or cost frames. Close it if you have problems.", found.join(", ")),
        )
    })
}

fn free_gb(path: &Path) -> Option<f64> {
    crate::native::free(path).map(|b| b as f64 / (1u64 << 30) as f64)
}

fn validate_system_drive(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Ok(format!("{}:", bytes[0].to_ascii_uppercase() as char))
    } else {
        bail!("Invalid SystemDrive environment variable.")
    }
}

fn check_memory(facts: &Facts, cache_dir: &Path) -> Check {
    let title = "Memory and disk";
    let mut notes = Vec::new();
    let mut status = Status::Ok;
    if facts.ram_gb > 0.0 {
        if facts.ram_gb < 15.0 {
            status = Status::Warn;
            notes.push(format!("{:.0} GB RAM: 16 GB or more is needed; keep the pagefile System Managed and close other apps.", facts.ram_gb));
        } else {
            notes.push(format!("{:.0} GB RAM.", facts.ram_gb));
        }
    }
    if let Some(free) = (!cache_dir.as_os_str().is_empty()).then(|| free_gb(cache_dir)).flatten() {
        if free < 20.0 {
            status = Status::Warn;
            notes.push(format!("Only {free:.0} GB free on the shader cache drive: keep at least 20 GB free."));
        } else {
            notes.push(format!("{free:.0} GB free on the shader cache drive."));
        }
    }
    Check::new("memory", title, status, notes.join(" "))
}

/// Minimum Native `pipelines.bin` size before checking Windows `D3DSCache` size ratio.
const MIN_PIPELINE_CACHE_FOR_D3DS_CHECK: u64 = 512 << 20;

fn format_cache_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MiB", bytes >> 20)
    }
}

/// Largest `*_VEN_*.dxcache` file under `%LOCALAPPDATA%\D3DSCache\*\`.
fn largest_d3ds_cache_bytes(local_appdata: &Path) -> Option<u64> {
    let root = local_appdata.join("D3DSCache");
    let mut best = None;
    for entry in fs::read_dir(root).ok()?.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(files) = fs::read_dir(dir) else { continue };
        for file in files.flatten() {
            let path = file.path();
            let is_dxcache = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("dxcache"));
            let is_card_cache = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_uppercase().contains("_VEN_"));
            if is_dxcache
                && is_card_cache
                && let Ok(meta) = fs::metadata(&path)
            {
                let len = meta.len();
                if best.is_none_or(|prev| len > prev) {
                    best = Some(len);
                }
            }
        }
    }
    best
}

fn dir_file_bytes(root: &Path) -> Option<u64> {
    let mut total = 0u64;
    let mut found = false;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file()
                && let Ok(meta) = entry.metadata()
            {
                total = total.saturating_add(meta.len());
                found = true;
            }
        }
    }
    found.then_some(total)
}

/// Combined shader cache bytes visible to the GPU driver:
/// - Largest `*_VEN_*.dxcache` file under `%LOCALAPPDATA%\D3DSCache\*\`
/// - On NVIDIA (`vendor == 0x10de`), also sums `%LOCALAPPDATA%\NVIDIA\DXCache`,
///   `..\LocalLow\NVIDIA\PerDriverVersion\DXCache`, and Tequila's redirected
///   `%LOCALAPPDATA%\larp\dxcache` (`driver_profile.rs`) when present.
fn shader_cache_bytes(vendor: u32, local_appdata: &Path) -> Option<u64> {
    let mut total = largest_d3ds_cache_bytes(local_appdata);
    if vendor == 0x10de {
        let nv_local = local_appdata.join("NVIDIA").join("DXCache");
        let nv_locallow = local_appdata
            .parent()
            .map(|p| p.join("LocalLow").join("NVIDIA").join("PerDriverVersion").join("DXCache"));
        let larp_dxcache = local_appdata.join("larp").join("dxcache");
        for dir in [Some(nv_local), nv_locallow, Some(larp_dxcache)].into_iter().flatten() {
            if let Some(bytes) = dir_file_bytes(&dir) {
                total = Some(total.unwrap_or(0).saturating_add(bytes));
            }
        }
    }
    total
}

fn check_d3ds_cache(facts: &Facts, cache_dir: &Path, local_appdata: Option<&Path>) -> Option<Check> {
    if cache_dir.as_os_str().is_empty() {
        return None;
    }
    let code_bytes = fs::metadata(cache_dir.join("pipelines").join("pc").join("pipelines.bin")).ok()?.len();
    if code_bytes < MIN_PIPELINE_CACHE_FOR_D3DS_CHECK {
        return None;
    }
    let local = local_appdata?;
    let title = "Direct3D shader cache";
    let nvidia = facts.vendor == 0x10de;
    let nvidia_tip = if nvidia {
        " In NVIDIA Control Panel → Manage 3D settings, set Shader Cache Size to 10 GB (or Unlimited) to prevent mid-game and cutscene shader stutters. If it is already set to 10 GB or Unlimited, run Prepare Shaders once to repopulate it."
    } else {
        " Make sure disk cleanup or driver settings are not capping or clearing Windows' Direct3D shader cache."
    };
    let Some(cache_bytes) = shader_cache_bytes(facts.vendor, local) else {
        let label = if nvidia {
            "No Windows D3DSCache or NVIDIA DXCache files"
        } else {
            "No Windows D3DSCache file"
        };
        return Some(Check::new(
            "d3dscache",
            title,
            Status::Warn,
            format!(
                "{label} found yet for your {} pipeline cache.{nvidia_tip}",
                format_cache_size(code_bytes)
            ),
        ));
    };
    if cache_bytes < code_bytes / 4 {
        let label = if nvidia {
            "Shader cache (D3DSCache + NVIDIA DXCache)"
        } else {
            "Windows D3DSCache"
        };
        Some(Check::new(
            "d3dscache",
            title,
            Status::Warn,
            format!(
                "{label} is only {} for a {} pipeline cache — it may be capped or pruned.{nvidia_tip}",
                format_cache_size(cache_bytes),
                format_cache_size(code_bytes)
            ),
        ))
    } else {
        Some(Check::new(
            "d3dscache",
            title,
            Status::Ok,
            format!(
                "{} cached for a {} pipeline cache.",
                format_cache_size(cache_bytes),
                format_cache_size(code_bytes)
            ),
        ))
    }
}

/// Every check, for the launcher's config and the settings it read.
pub fn run_checks(
    config: &Config,
    root: &Path,
    console: &str,
    texture: &str,
    upscaler: &str,
    upscaler_mode: &str,
) -> Vec<Check> {
    let mut checks = quiet_checks(config, console, texture, upscaler, upscaler_mode);
    // (After the pagefile.)
    let at = checks.iter().position(|check| check.id == "pagefile").map_or(checks.len(), |at| at + 1);
    if let Some(check) = check_nvprofile(&facts(), &config.paths.larp_exe, root) {
        checks.insert(at, check);
    }
    checks
}

/// The checks that start no program of ours.
pub fn quiet_checks(
    config: &Config,
    console: &str,
    texture: &str,
    upscaler: &str,
    upscaler_mode: &str,
) -> Vec<Check> {
    let facts = facts();
    let procs = processes();
    let mut checks = vec![check_gpu(&facts)];
    checks.extend(check_driver(&facts));
    checks.extend(check_preset(&facts, console, texture, &config.launch.resolution, upscaler, upscaler_mode));
    checks.push(check_pagefile(&facts));
    checks.extend(check_gpu_preference(&facts, &gpu_programs(config)));
    checks.extend(check_hags(&facts));
    checks.push(check_game_files(&config.paths.game_dir));
    checks.push(check_controllers(&procs));
    checks.extend(check_overlays(&procs));
    checks.push(check_memory(&facts, &config.paths.cache_dir));
    checks.extend(check_native(config));
    checks.extend(check_rebar(&facts));
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    checks.extend(check_d3ds_cache(&facts, &config.paths.cache_dir, local.as_deref()));
    checks
}

/// Applies the system fix of check `id` (the preset is the frontend's).
pub fn apply(id: &str, config: &Config, root: &Path) -> Result<String> {
    let exe = &config.paths.larp_exe;
    match id {
        "pagefile" => {
            let raw_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            let drive = validate_system_drive(&raw_drive)?;
            elevated_powershell(&format!(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            Ok("Pagefile set to System Managed. Restart Windows to apply it.".into())
        }
        "hags" => {
            elevated_powershell(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode -Type DWord -Value 2",
            )?;
            Ok("Hardware-accelerated GPU scheduling turned on. Restart Windows to apply it.".into())
        }
        "nvprofile" => {
            if crate::process::run_nvprofile_elevated(exe, root) {
                Ok("NVIDIA shader cache profile applied.".into())
            } else {
                bail!("The NVIDIA profile was not applied (administrator approval canceled or failed).")
            }
        }
        "gpupref" => {
            for exe in gpu_programs(config) {
                let status = within(
                    command("reg.exe").args(["add", GPU_PREFS_KEY, "/v", &exe.to_string_lossy(), "/t", "REG_SZ", "/d", "GpuPreference=2;", "/f"]),
                    HELPER_LIMIT,
                )?;
                if !status.success() {
                    bail!("Windows refused the GPU preference.");
                }
            }
            Ok("tequila.exe now runs on the High performance GPU.".into())
        }
        other => bail!("Nothing to apply for {other}"),
    }
}

// ---------------------------------------------------------------------------
// Saves from LarpCity
// ---------------------------------------------------------------------------

const TITLE: &str = "7952987A";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSource {
    /// The `data` folder holding `7952987A\saves`.
    pub data_dir: PathBuf,
    pub label: String,
    /// Story save slots (`SARC*`).
    pub slots: usize,
    /// Newest save, seconds since 1970.
    pub newest: u64,
}

fn story_slots(saves: &Path) -> (usize, u64) {
    let mut slots = 0;
    let mut newest = 0;
    let Ok(profiles) = fs::read_dir(saves) else { return (0, 0) };
    for profile in profiles.flatten() {
        let Ok(titles) = fs::read_dir(profile.path()) else { continue };
        for title in titles.flatten() {
            let Ok(items) = fs::read_dir(title.path()) else { continue };
            for item in items.flatten() {
                if item.file_name().to_string_lossy().starts_with("SARC") {
                    slots += 1;
                    let time = item
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs());
                    newest = newest.max(time);
                }
            }
        }
    }
    (slots, newest)
}

/// LarpCity's data folders: `%LOCALAPPDATA%\larp\data`, the folders its
/// launchers keep beside `larp.exe` under `%LOCALAPPDATA%` (two levels), and
/// `extra` (a folder the user picked). VK's own `current` is left out.
pub fn find_saves(current: &Path, extra: Option<&Path>) -> Vec<SaveSource> {
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push((local.join("larp").join("data"), "LarpCity (AppData)".into()));
        for entry in fs::read_dir(&local).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(name.contains("larp") || name.contains("americas") || name.contains("gta")) {
                continue;
            }
            for sub in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                candidates.push((sub.path().join("data"), entry.file_name().to_string_lossy().into_owned()));
                for deeper in fs::read_dir(sub.path()).into_iter().flatten().flatten() {
                    candidates.push((deeper.path().join("data"), entry.file_name().to_string_lossy().into_owned()));
                }
            }
        }
    }
    if let Some(extra) = extra {
        let label = "Chosen folder".to_owned();
        candidates.push((extra.to_owned(), label.clone()));
        candidates.push((extra.join("data"), label));
    }
    let current = fs::canonicalize(current).unwrap_or_else(|_| current.to_owned());
    let mut found: Vec<SaveSource> = Vec::new();
    for (dir, label) in candidates {
        let saves = dir.join(TITLE).join("saves");
        if !saves.is_dir() {
            continue;
        }
        let canonical = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if canonical == current || found.iter().any(|f| fs::canonicalize(&f.data_dir).ok().as_ref() == Some(&canonical)) {
            continue;
        }
        let (slots, newest) = story_slots(&saves);
        if slots > 0 {
            found.push(SaveSource { data_dir: dir, label, slots, newest });
        }
    }
    found.sort_by(|a, b| b.newest.cmp(&a.newest));
    found
}

fn copy_tree(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to)?;
    let mut copied = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copied += copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Copies the saves of `source` (a `data` folder) into VK's `data_dir`,
/// after moving VK's own saves to `saves-backup-<time>` beside them.
pub fn import_saves(source: &Path, data_dir: &Path) -> Result<String> {
    let from = source.join(TITLE).join("saves");
    if !from.is_dir() {
        bail!("No saves in {}", source.display());
    }
    let title = data_dir.join(TITLE);
    fs::create_dir_all(&title)?;
    let to = title.join("saves");
    let mut note = String::new();
    if to.exists() {
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let backup = title.join(format!("saves-backup-{stamp}"));
        fs::rename(&to, &backup).with_context(|| format!("Backing up {}", to.display()))?;
        note = format!(" Your previous TEQUILA saves were kept in {}.", backup.display());
    }
    let copied = copy_tree(&from, &to).context("Copying the saves")?;
    Ok(format!("Imported {copied} save files.{note}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_follow_vram() {
        // Backward-compatible wrapper matches recommended_preset_for(_, None, "off").
        for vram in [0.0, -4.0, 5.9, 6.99, 7.0, 8.0, 10.0, 10.99, 11.0, 12.0, 16.0] {
            assert_eq!(recommended_preset(vram), recommended_preset_for(vram, None, "off"), "vram={vram}");
        }
        assert_eq!(recommended_preset(5.9), Some(("series-s", "2 levels down")));
        assert_eq!(recommended_preset(8.0), Some(("series-s", "default")));
        assert_eq!(recommended_preset(10.0), Some(("series-s", "default")));
        assert_eq!(recommended_preset(12.0), None);
        assert_eq!(recommended_preset(0.0), None);

        // Non-positive, NaN, and sentinel values return None.
        for vram in [0.0, -0.0, -1.0, f64::NAN, f64::NEG_INFINITY] {
            assert_eq!(recommended_preset_for(vram, Some(1440), "off"), None, "vram={vram}");
            assert_eq!(recommended_preset_for(vram, None, "dlss"), None, "vram={vram}");
        }

        // < 7 GB always recommends Series S + 2 levels down regardless of resolution/upscaler.
        for vram in [0.1, 4.0, 6.0, 6.99] {
            assert_eq!(recommended_preset_for(vram, Some(720), "dlss"), Some(("series-s", "2 levels down")));
            assert_eq!(recommended_preset_for(vram, Some(1080), "dlss"), Some(("series-s", "2 levels down")));
            assert_eq!(recommended_preset_for(vram, Some(1440), "off"), Some(("series-s", "2 levels down")));
            assert_eq!(recommended_preset_for(vram, None, "auto"), Some(("series-s", "2 levels down")));
        }

        // 7..11 GB: no warning at <= 1080p or when an upscaler is active.
        for vram in [7.0, 8.0, 10.0, 10.99] {
            assert_eq!(recommended_preset_for(vram, Some(720), "off"), None);
            assert_eq!(recommended_preset_for(vram, Some(1080), "off"), None);
            assert_eq!(recommended_preset_for(vram, Some(1440), "dlss"), None);
            assert_eq!(recommended_preset_for(vram, Some(1440), " FSR "), None);
            assert_eq!(recommended_preset_for(vram, Some(2160), "XeSS"), None);
            assert_eq!(recommended_preset_for(vram, Some(1440), "auto"), None);
            assert_eq!(recommended_preset_for(vram, Some(1440), "default"), None);
            assert_eq!(recommended_preset_for(vram, None, "dlss"), None);
        }

        // 7..11 GB: recommend Series S at 1440p+ or unknown resolution without upscaling.
        for vram in [7.0, 8.0, 10.0, 10.99] {
            assert_eq!(recommended_preset_for(vram, Some(1081), "off"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for(vram, Some(1440), "off"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for(vram, Some(2160), "off"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for(vram, None, "off"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for(vram, None, ""), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for(vram, Some(1440), "unknown"), Some(("series-s", "default")));
        }

        // 7..11 GB: ultrawide > 1920x1080 pixels counts as heavy; native AA counts as unscaled.
        for vram in [7.0, 8.0, 10.0, 10.99] {
            assert_eq!(recommended_preset_for_ex(vram, Some((1920, 1080)), "off", ""), None);
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1080)), "off", ""), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for_ex(vram, Some((3440, 1080)), "off", ""), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1080)), "dlss", "quality"), None);
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1440)), "dlss", "native"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1440)), "fsr", " Native "), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1440)), "xess", "NATIVE"), Some(("series-s", "default")));
            assert_eq!(recommended_preset_for_ex(vram, Some((2560, 1440)), "dlss", "quality"), None);
        }

        // >= 11 GB: no restriction.
        for vram in [11.0, 12.0, 16.0, 24.0, f64::INFINITY] {
            assert_eq!(recommended_preset_for(vram, Some(2160), "off"), None);
            assert_eq!(recommended_preset_for(vram, None, "off"), None);
        }
    }

    #[test]
    fn parse_resolution_handles_valid_and_edge_cases() {
        assert_eq!(parse_resolution("1280x720"), Some((1280, 720)));
        assert_eq!(parse_resolution("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_resolution("2560×1080"), Some((2560, 1080)));
        assert_eq!(parse_resolution("2560×1440"), Some((2560, 1440)));
        assert_eq!(parse_resolution("3840X2160"), Some((3840, 2160)));
        assert_eq!(parse_resolution(" 1920 x 1080 "), Some((1920, 1080)));
        for bad in [
            "default",
            "auto",
            "Auto",
            "",
            "   ",
            "0x1080",
            "1920x0",
            "0x0",
            "-1920x1080",
            "1920x-1080",
            "1920",
            "1920x1080x60",
            "99999999999x1080",
            "bad",
        ] {
            assert_eq!(parse_resolution(bad), None, "input={bad:?}");
        }
    }

    #[test]
    fn is_upscaler_active_normalizes_case_and_whitespace() {
        for active in [
            "dlss", "DLSS", " dlss ", "fsr", " FSR ", "xess", "XeSS", "dittosr", "DittoSR", "auto", "AUTO", "default", "Default",
        ] {
            assert!(is_upscaler_active(active, ""), "expected active for {active:?}");
            assert!(is_upscaler_active(active, "quality"), "expected active for {active:?} quality");
            assert!(!is_upscaler_active(active, "native"), "expected inactive for {active:?} native");
            assert!(!is_upscaler_active(active, " Native "), "expected inactive for {active:?} Native");
        }
        for inactive in ["off", "OFF", " off ", "", "   ", "none", "taa", "unknown"] {
            assert!(!is_upscaler_active(inactive, ""), "expected inactive for {inactive:?}");
            assert!(!is_upscaler_active(inactive, "quality"), "expected inactive for {inactive:?} quality");
        }
    }

    #[test]
    fn check_preset_reports_status_fix_and_reason() {
        // 6 GB: warn when console or texture detail does not match.
        let f6 = Facts { vram_gb: 6.0, ..Facts::default() };
        let warn6 = check_preset(&f6, "series-x", "default", "1920x1080", "dlss", "quality").unwrap();
        assert_eq!(warn6.status, Status::Warn);
        assert_eq!(warn6.fix, Some("Apply recommended"));
        assert!(warn6.detail.contains("6 GB"), "got: {}", warn6.detail);

        let warn6_tex = check_preset(&f6, "series-s", "default", "1920x1080", "dlss", "quality").unwrap();
        assert_eq!(warn6_tex.status, Status::Warn);
        assert_eq!(warn6_tex.fix, Some("Apply recommended"));

        let ok6 = check_preset(&f6, "series-s", "2 levels down", "1920x1080", "dlss", "quality").unwrap();
        assert_eq!(ok6.status, Status::Ok);
        assert_eq!(ok6.fix, None);

        // 8 GB at 1440p without upscaling: warn with explicit reason.
        let f8 = Facts { vram_gb: 8.0, ..Facts::default() };
        let warn8 = check_preset(&f8, "series-x", "default", "2560x1440", "off", "").unwrap();
        assert_eq!(warn8.status, Status::Warn);
        assert_eq!(warn8.fix, Some("Apply recommended"));
        assert!(warn8.detail.contains("8 GB at 1440p without upscaling"), "got: {}", warn8.detail);

        let ok8 = check_preset(&f8, "series-s", "default", "2560x1440", "off", "").unwrap();
        assert_eq!(ok8.status, Status::Ok);
        assert_eq!(ok8.fix, None);
        assert!(ok8.detail.contains("8 GB at 1440p without upscaling"), "got: {}", ok8.detail);

        // 8 GB at ultrawide 2560x1080 without upscaling: warns with W×H format.
        let warn8_uw = check_preset(&f8, "series-x", "default", "2560x1080", "off", "").unwrap();
        assert_eq!(warn8_uw.status, Status::Warn);
        assert!(warn8_uw.detail.contains("8 GB at 2560×1080 without upscaling"), "got: {}", warn8_uw.detail);

        // 8 GB at 1440p with DLSS Native (DLAA): warns with explicit native AA reason.
        let warn8_native = check_preset(&f8, "series-x", "default", "2560x1440", "dlss", "native").unwrap();
        assert_eq!(warn8_native.status, Status::Warn);
        assert!(warn8_native.detail.contains("8 GB at 1440p with native AA"), "got: {}", warn8_native.detail);

        // 8 GB with unknown resolution and no upscaler: omits resolution in reason.
        let warn8_auto = check_preset(&f8, "series-x", "default", "default", "off", "").unwrap();
        assert_eq!(warn8_auto.status, Status::Warn);
        assert!(warn8_auto.detail.contains("8 GB without upscaling"), "got: {}", warn8_auto.detail);

        // 8 GB at 1080p or with downscaling upscaler active: no check emitted.
        assert!(check_preset(&f8, "series-x", "default", "1920x1080", "off", "").is_none());
        assert!(check_preset(&f8, "series-x", "default", "2560x1440", "dlss", "quality").is_none());

        // 0 GB and >= 11 GB: no check emitted.
        assert!(check_preset(&Facts { vram_gb: 0.0, ..Facts::default() }, "series-x", "default", "2560x1440", "off", "").is_none());
        assert!(check_preset(&Facts { vram_gb: 11.0, ..Facts::default() }, "series-x", "default", "3840x2160", "off", "").is_none());
    }

    #[test]
    fn ipc_pc_checks_deserializes_without_upscaler() {
        #[derive(serde::Deserialize)]
        struct PcChecksArgs {
            console: String,
            texture: String,
            upscaler: Option<String>,
            upscaler_mode: Option<String>,
        }

        let legacy: PcChecksArgs =
            serde_json::from_str(r#"{"console":"series-x","texture":"default"}"#).unwrap();
        assert_eq!(legacy.console, "series-x");
        assert_eq!(legacy.texture, "default");
        assert_eq!(legacy.upscaler, None);
        assert_eq!(legacy.upscaler_mode, None);
        assert_eq!(
            recommended_preset_for_ex(
                8.0,
                Some((2560, 1440)),
                legacy.upscaler.as_deref().unwrap_or(""),
                legacy.upscaler_mode.as_deref().unwrap_or(""),
            ),
            Some(("series-s", "default"))
        );

        let null_up: PcChecksArgs =
            serde_json::from_str(r#"{"console":"series-x","texture":"default","upscaler":null,"upscaler_mode":null}"#).unwrap();
        assert_eq!(null_up.upscaler, None);
        assert_eq!(null_up.upscaler_mode, None);

        let with_up: PcChecksArgs =
            serde_json::from_str(r#"{"console":"series-x","texture":"default","upscaler":"dlss","upscaler_mode":"quality"}"#).unwrap();
        assert_eq!(with_up.upscaler.as_deref(), Some("dlss"));
        assert_eq!(with_up.upscaler_mode.as_deref(), Some("quality"));
        assert_eq!(
            recommended_preset_for_ex(
                8.0,
                Some((2560, 1440)),
                with_up.upscaler.as_deref().unwrap_or(""),
                with_up.upscaler_mode.as_deref().unwrap_or(""),
            ),
            None
        );

        let native_up: PcChecksArgs =
            serde_json::from_str(r#"{"console":"series-x","texture":"default","upscaler":"dlss","upscaler_mode":"native"}"#).unwrap();
        assert_eq!(
            recommended_preset_for_ex(
                8.0,
                Some((2560, 1440)),
                native_up.upscaler.as_deref().unwrap_or(""),
                native_up.upscaler_mode.as_deref().unwrap_or(""),
            ),
            Some(("series-s", "default"))
        );
    }

    #[test]
    fn pagefile_values_are_read() {
        assert_eq!(parse_pagefile(r"?:\pagefile.sys"), Pagefile::Managed);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 0 0"), Pagefile::Managed);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 16 4096"), Pagefile::Custom(4096));
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 1024 2048\0D:\pagefile.sys 8192 32768"), Pagefile::Custom(32768));
        assert_eq!(parse_pagefile(""), Pagefile::None);
        // Issue #236: configured non-C: managed pagefile drive is respected instead of assuming C:.
        assert_eq!(managed_pagefile_drives(r"g:\pagefile.sys 0 0", None, "C:"), vec!["G:"]);
        assert_eq!(
            managed_pagefile_drives(r"C:\pagefile.sys 1024 2048\0G:\pagefile.sys 0 0", None, "C:"),
            vec!["G:"]
        );
        assert_eq!(
            managed_pagefile_drives(r"?:\pagefile.sys", Some(r"\??\G:\pagefile.sys"), "C:"),
            vec!["G:"]
        );
        assert_eq!(managed_pagefile_drives(r"?:\pagefile.sys", None, "C:"), vec!["C:"]);
    }

    fn game_in(dir: &Path) {
        for name in GAME_FILES {
            let file = game_file(dir, name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"x").unwrap();
        }
    }

    #[test]
    fn the_game_check_says_which_folder_it_looked_in_and_what_is_wrong_with_it() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("games").join("exe alone");
        let check = check_game_files(&dir);
        assert_eq!((check.status, check.fix, check.folder), (Status::Bad, Some("Choose game folder"), None));
        assert!(check.detail.starts_with(&format!("The chosen game folder is not there: {}. ", dir.display())), "{}", check.detail);

        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(GAME_EXE), b"x").unwrap();
        let check = check_game_files(&dir);
        assert_eq!(check.status, Status::Bad);
        assert_eq!(
            check.detail,
            format!(
                "Not in the chosen game folder {}: appdata0.rpf, data\\ttdb\\graphics\\ttdb_graphics.ttpf. If your copy of the game is complete, it is in another folder: choose the one with these files.",
                dir.display()
            )
        );

        // A file in the place of the folder: Windows' own words.
        let file = temp.path().join("file");
        fs::write(&file, b"x").unwrap();
        let check = check_game_files(&file);
        assert!(check.detail.starts_with("The chosen game folder cannot be read: ") && check.detail.contains(" Windows says: "), "{}", check.detail);

        game_in(&dir);
        let check = check_game_files(&dir);
        assert_eq!((check.status, check.fix, check.folder), (Status::Ok, None, None));
        assert_eq!(check_game_files(Path::new("")).fix, Some("Choose game folder"));
    }

    #[test]
    fn the_right_folder_is_found_above_below_and_beside() {
        let temp = tempfile::tempdir().unwrap();
        let games = temp.path().join("games");
        let whole = games.join("vi");
        game_in(&whole);
        for wrong in [whole.join("bin"), games.clone(), games.join("TEQUILA"), games.join("not there")] {
            let _ = (wrong != games.join("not there")).then(|| fs::create_dir_all(&wrong));
            assert_eq!(check_game_files(&wrong).folder.as_deref(), Some(&*whole), "{}", wrong.display());
        }
        // Not one that lacks a file itself, nor any further away.
        fs::remove_file(whole.join("appdata0.rpf")).unwrap();
        assert_eq!(game_nearby(&games.join("TEQUILA")), None);
        game_in(&whole);
        assert_eq!(game_nearby(temp.path()), None);
    }

    #[test]
    fn unset_gpu_scheduling_is_on_in_windows_11_only() {
        for build in [22000, 22631, 26100] {
            let check = hags_check(None, build);
            assert_eq!((check.status, check.fix), (Status::Ok, None), "build {build}");
        }
        for build in [0, 19045, 21999] {
            let check = hags_check(None, build);
            assert_eq!((check.status, check.fix), (Status::Warn, Some("Turn on")), "build {build}");
        }
        // An explicit choice counts on both.
        for build in [19045, 22000, 26100] {
            assert_eq!(hags_check(Some(2), build).status, Status::Ok);
            let off = hags_check(Some(1), build);
            assert_eq!((off.status, off.fix), (Status::Warn, Some("Turn on")));
        }
    }

    #[test]
    fn reg_query_output_is_parsed() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\...\\GraphicsDrivers\r\n    HwSchMode    REG_DWORD    0x2\r\n\r\n";
        assert_eq!(parse_reg_value(text, "HwSchMode").as_deref(), Some("0x2"));
        assert_eq!(dword("0x2"), Some(2));
        let text = "    F:\\Games\\tequila.exe    REG_SZ    GpuPreference=2;\r\n";
        assert_eq!(parse_reg_value(text, "F:\\Games\\tequila.exe").as_deref(), Some("GpuPreference=2;"));
    }

    #[test]
    fn nvidia_versions_come_from_the_umd_version() {
        // 32.0.15.7216
        let umd = (32u64 << 48) | (15 << 16) | 7216;
        assert_eq!(nvidia_version(umd), (572, 16));
        // 32.0.16.2147 → 621.47
        assert_eq!(nvidia_version((32u64 << 48) | (16 << 16) | 2147), (621, 47));
    }

    #[test]
    fn saves_import_keeps_a_backup() {
        let temp = tempfile::tempdir().unwrap();
        let larp = temp.path().join("larp").join("data");
        let slot = larp.join(TITLE).join("saves").join("0009000000000001").join("t").join("SARC0001~x").join("v1");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("0"), b"save").unwrap();
        let tequila = temp.path().join("tequila");
        let own = tequila.join(TITLE).join("saves").join("old");
        fs::create_dir_all(&own).unwrap();

        let found = find_saves(&tequila, Some(&larp));
        // Other installations under LocalAppData may also have saves.
        let mut chosen = found.iter().filter(|source| source.data_dir == larp);
        assert_eq!(chosen.next().map(|source| source.slots), Some(1));
        assert!(chosen.next().is_none());

        let message = import_saves(&larp, &tequila).unwrap();
        assert!(message.contains("Imported 1"), "{message}");
        assert!(tequila.join(TITLE).join("saves").join("0009000000000001").is_dir());
        let backups = fs::read_dir(tequila.join(TITLE)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("saves-backup-")).count();
        assert_eq!(backups, 1);
    }

    #[test]
    fn resizable_bar_is_read_from_the_size_of_the_window() {
        let text = "    FB Memory Usage\n        Total                     : 8188 MiB\n    BAR1 Memory Usage\n        Total                     : 8192 MiB\n        Used                      : 8135 MiB\n";
        assert_eq!(bar1(text), Some(8192));
        assert_eq!(bar1("nothing"), None);
        assert!(is_rebar(8192) && is_rebar(16384));
        assert!(!is_rebar(256) && !is_rebar(0));
    }

    #[test]
    fn missing_resizable_bar_is_told_before_the_game_is_tried() {
        let (on, off) = (told_rebar(true), told_rebar(false));
        assert_eq!((on.status, off.status, off.id), (Status::Ok, Status::Bad, "rebar"));
        assert!(["BIOS", "Above 4G Decoding", "2.0.0-legacy"].iter().all(|part| off.detail.contains(part)) && off.fix.is_none());
        // Of another maker's card nothing is known here.
        assert!(check_rebar(&Facts { vendor: 0x1002, ..Facts::default() }).is_none());
    }

    #[test]
    fn d3ds_cache_check_warns_when_missing_or_small_and_passes_when_healthy() {
        let temp = tempfile::tempdir().unwrap();
        let cache_dir = temp.path().join("cache");
        let local = temp.path().join("local");
        let pc_dir = cache_dir.join("pipelines").join("pc");
        let d3ds_dir = local.join("D3DSCache").join("abc123");
        fs::create_dir_all(&pc_dir).unwrap();
        fs::create_dir_all(&d3ds_dir).unwrap();

        let nvidia = Facts { vendor: 0x10de, ..Facts::default() };
        let amd = Facts { vendor: 0x1002, ..Facts::default() };

        // Below threshold: no check shown.
        let small = pc_dir.join("pipelines.bin");
        fs::File::create(&small).unwrap().set_len(256 << 20).unwrap();
        assert!(check_d3ds_cache(&nvidia, &cache_dir, Some(&local)).is_none());

        // Above threshold, no D3DSCache file yet: warns with NVIDIA guidance.
        fs::File::create(&small).unwrap().set_len(1024 << 20).unwrap();
        let missing = check_d3ds_cache(&nvidia, &cache_dir, Some(&local)).unwrap();
        assert_eq!(missing.id, "d3dscache");
        assert_eq!(missing.status, Status::Warn);
        assert!(missing.fix.is_none());
        assert!(missing.detail.contains("NVIDIA Control Panel"));
        assert!(missing.detail.contains("Shader Cache Size"));
        assert!(missing.detail.contains("If it is already set to 10 GB or Unlimited, run Prepare Shaders once to repopulate it."));

        // Capped/small D3DSCache file (< 1/4 of pipelines.bin): warns.
        let dxcache = d3ds_dir.join("card_VEN_10DE.dxcache");
        fs::File::create(&dxcache).unwrap().set_len(100 << 20).unwrap();
        let capped = check_d3ds_cache(&nvidia, &cache_dir, Some(&local)).unwrap();
        assert_eq!(capped.status, Status::Warn);
        assert!(capped.detail.contains("100 MiB"));
        assert!(capped.detail.contains("1.0 GB"));
        assert!(capped.detail.contains("NVIDIA DXCache"));
        assert!(capped.detail.contains("If it is already set to 10 GB or Unlimited, run Prepare Shaders once to repopulate it."));
        let amd_capped = check_d3ds_cache(&amd, &cache_dir, Some(&local)).unwrap();
        assert_eq!(amd_capped.status, Status::Warn);
        assert!(!amd_capped.detail.contains("NVIDIA Control Panel"));

        // Healthy D3DSCache file (>= 1/4 of pipelines.bin): Ok.
        fs::File::create(&dxcache).unwrap().set_len(512 << 20).unwrap();
        let healthy = check_d3ds_cache(&nvidia, &cache_dir, Some(&local)).unwrap();
        assert_eq!(healthy.status, Status::Ok);
        assert!(healthy.detail.contains("512 MiB"));
    }

    #[test]
    fn d3ds_cache_check_counts_nvidia_dxcache_and_locallow() {
        let temp = tempfile::tempdir().unwrap();
        let cache_dir = temp.path().join("cache");
        let appdata = temp.path().join("AppData");
        let local = appdata.join("Local");
        let pc_dir = cache_dir.join("pipelines").join("pc");
        let d3ds_dir = local.join("D3DSCache").join("abc123");
        let nv_local_dir = local.join("NVIDIA").join("DXCache");
        let nv_locallow_dir = appdata.join("LocalLow").join("NVIDIA").join("PerDriverVersion").join("DXCache").join("v572");
        fs::create_dir_all(&pc_dir).unwrap();
        fs::create_dir_all(&d3ds_dir).unwrap();
        fs::create_dir_all(&nv_local_dir).unwrap();
        fs::create_dir_all(&nv_locallow_dir).unwrap();

        fs::File::create(pc_dir.join("pipelines.bin")).unwrap().set_len(1024 << 20).unwrap();
        fs::File::create(d3ds_dir.join("card_VEN_10DE.dxcache")).unwrap().set_len(64 << 20).unwrap();
        fs::File::create(nv_local_dir.join("shader.nvph")).unwrap().set_len(128 << 20).unwrap();
        fs::File::create(nv_locallow_dir.join("driver.nvph")).unwrap().set_len(128 << 20).unwrap();

        let nvidia = Facts { vendor: 0x10de, ..Facts::default() };
        let amd = Facts { vendor: 0x1002, ..Facts::default() };

        // NVIDIA combines D3DSCache (64) + NVIDIA\DXCache (128) + LocalLow (128) = 320 MiB >= 256 MiB.
        let nv = check_d3ds_cache(&nvidia, &cache_dir, Some(&local)).unwrap();
        assert_eq!(nv.status, Status::Ok);
        assert!(nv.detail.contains("320 MiB"), "{}", nv.detail);

        // AMD ignores NVIDIA cache directories (64 MiB < 256 MiB).
        let amd_res = check_d3ds_cache(&amd, &cache_dir, Some(&local)).unwrap();
        assert_eq!(amd_res.status, Status::Warn);
        assert!(amd_res.detail.contains("64 MiB"), "{}", amd_res.detail);
    }

    #[test]
    fn afterburner_without_rivatuner_is_no_overlay() {
        let running = |names: &[&str]| check_overlays(&names.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert!(running(&["explorer.exe", "msiafterburner.exe"]).is_none());
        for procs in [&["rtss.exe"][..], &["msiafterburner.exe", "rtss.exe"]] {
            let check = running(procs).unwrap();
            assert_eq!(check.status, Status::Warn);
            assert!(check.detail.starts_with("RivaTuner Statistics Server running"), "{}", check.detail);
        }
    }

    #[test]
    fn system_drive_validation_rejects_invalid_values() {
        assert_eq!(validate_system_drive("C:").unwrap(), "C:");
        assert_eq!(validate_system_drive(" d: ").unwrap(), "D:");
        for bad in ["", "C:\\", "C:'; calc; #", "\\\\host\\share", "1:"] {
            assert!(validate_system_drive(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn elevated_powershell_command_quotes_ascii_and_typographic_quotes() {
        let cmd = elevated_powershell_command("Write-Output 'a\u{2019}b'");
        assert!(cmd.contains("'-Command','Write-Output ''a\u{2019}\u{2019}b'''"), "{cmd}");
    }

    #[cfg(windows)]
    #[test]
    fn free_gb_reads_valid_paths_and_rejects_crafted_unc_paths() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("marker.txt");
        fs::write(&file, b"ok").unwrap();
        assert!(free_gb(temp.path()).is_some_and(|gb| gb >= 0.0));
        assert!(free_gb(&temp.path().join("nonexistent-sub")).is_some_and(|gb| gb >= 0.0));
        assert!(free_gb(&file).is_some_and(|gb| gb >= 0.0));
        assert!(free_gb(Path::new(r"\\invalid'; calc; '\share\cache")).is_none());
    }
}
