//! What a problem report tells of the PC beside what the launcher shows: nothing that names the player or the one PC.

use std::{fs, path::Path};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{hardware::Hardware, native, pcsetup};

#[derive(Debug, Default, Serialize)]
pub struct Pc {
    pub gpu: Option<String>,
    pub vendor_id: Option<u32>,
    /// NVIDIA's own number (`621.47`).
    pub driver: Option<String>,
    pub driver_raw: Option<String>,
    pub vram_mib: Option<u64>,
    /// Whether the processor sees all of the card's memory (Resizable BAR).
    pub rebar: Option<bool>,
    pub bar1_mib: Option<u64>,
    pub windows: String,
    pub windows_build: Option<u64>,
    pub cpu: Option<String>,
    pub ram_mib: Option<u64>,
    pub commit_limit_mib: Option<u64>,
    pub commit_free_mib: Option<u64>,
    /// Where the shader cache is.
    pub disk_free_mib: Option<u64>,
    /// The version of Wine or Proton, where it runs under one.
    pub wine: Option<String>,
    pub developer_mode: Option<bool>,
}

/// The size of the window onto the card's memory in `nvidia-smi -q -d MEMORY`, in MiB.
fn bar1(text: &str) -> Option<u64> {
    let (_, after) = text.split_once("BAR1 Memory Usage")?;
    let line = after.lines().find(|line| line.trim_start().starts_with("Total"))?;
    line.split_once(':')?.1.split_whitespace().next()?.parse().ok()
}

/// With it the window is as large as the memory; without it, 256 MiB.
fn is_rebar(bar1_mib: u64, vram_mib: Option<u64>) -> bool {
    vram_mib.map_or(bar1_mib > 256, |vram| bar1_mib > 256 && bar1_mib + 1024 >= vram)
}

#[cfg(windows)]
mod system {
    use windows::{
        Win32::{
            Graphics::{
                Direct3D::D3D_FEATURE_LEVEL_12_0,
                Direct3D12::{D3D12_FEATURE_D3D12_OPTIONS16, D3D12_FEATURE_DATA_D3D12_OPTIONS16, ID3D12Device, PFN_D3D12_CREATE_DEVICE},
                Dxgi::{CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory6},
            },
            System::{
                LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
                SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            },
        },
        core::{Interface, s, w},
    };

    /// The commit limit and what is left of it, in MiB.
    pub fn commit() -> Option<(u64, u64)> {
        let mut memory = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: a sized structure that Windows fills.
        unsafe { GlobalMemoryStatusEx(&mut memory) }.ok()?;
        Some((memory.ullTotalPageFile >> 20, memory.ullAvailPageFile >> 20))
    }

    pub fn wine() -> Option<String> {
        // SAFETY: ntdll is in every process; Wine's has this function, which takes nothing and gives a fixed C string.
        unsafe {
            let version = GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, s!("wine_get_version"))?;
            let version: unsafe extern "C" fn() -> *const std::ffi::c_char = std::mem::transmute(version);
            Some(std::ffi::CStr::from_ptr(version()).to_string_lossy().into_owned())
        }
    }

    /// Direct3D's word for whether the processor can write anywhere in the card's memory, for cards of any maker.
    pub fn upload_heaps() -> Option<bool> {
        // SAFETY: Windows' own d3d12.dll, whose function has this type; the device is let go at the end.
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok()?;
            let library = LoadLibraryExW(w!("d3d12.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let create: PFN_D3D12_CREATE_DEVICE = std::mem::transmute(GetProcAddress(library, s!("D3D12CreateDevice"))?);
            let mut device: Option<ID3D12Device> = None;
            create?(std::mem::transmute_copy(&adapter), D3D_FEATURE_LEVEL_12_0, &ID3D12Device::IID, &mut device as *mut _ as *mut _).ok().ok()?;
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
            device?
                .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, &mut options as *mut _ as *mut _, std::mem::size_of_val(&options) as u32)
                .ok()?;
            Some(options.GPUUploadHeapSupported.as_bool())
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    pub fn commit() -> Option<(u64, u64)> {
        crate::platform::linux::commit_mib()
    }
    pub fn wine() -> Option<String> {
        crate::platform::linux::runner::detected_runner_label()
    }
    pub fn upload_heaps() -> Option<bool> {
        crate::platform::linux::gpu::detect_gpus().primary.and_then(|g| g.rebar)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub fn commit() -> Option<(u64, u64)> {
        None
    }
    pub fn wine() -> Option<String> {
        None
    }
    pub fn upload_heaps() -> Option<bool> {
        None
    }
}

/// The version of Wine or Proton the launcher runs under, if it does.
pub(crate) fn wine() -> Option<String> {
    system::wine()
}

pub fn look(hardware: &Hardware, cache: &Path) -> Pc {
    let facts = pcsetup::facts();
    let mib = |bytes: u64| bytes >> 20;
    let vram_mib = hardware.vram_bytes.map(|bytes| mib(bytes as u64));
    // (Asked for memory alone: the full list has the card's serial number.)
    let smi = if cfg!(windows) { "nvidia-smi.exe" } else { "nvidia-smi" };
    let bar1_mib = (facts.vendor == 0x10de).then(|| bar1(&pcsetup::run(smi, &["-q", "-d", "MEMORY"])?)).flatten();
    let commit = system::commit();
    Pc {
        gpu: hardware.gpu.clone(),
        vendor_id: hardware.vendor_id,
        driver: facts.nvidia_driver.map(|(major, minor)| format!("{major}.{minor:02}")),
        driver_raw: facts.driver_raw,
        vram_mib,
        rebar: bar1_mib.map(|bar1| is_rebar(bar1, vram_mib)).or_else(system::upload_heaps),
        bar1_mib,
        windows: hardware.os.clone(),
        windows_build: hardware.os.rsplit('.').next().and_then(|build| build.trim().parse().ok()),
        cpu: hardware.cpu.name.clone(),
        ram_mib: hardware.ram_bytes.map(mib),
        commit_limit_mib: commit.map(|c| c.0),
        commit_free_mib: commit.map(|c| c.1),
        disk_free_mib: native::free(cache).map(mib),
        wine: system::wine(),
        developer_mode: pcsetup::reg_value(crate::devmode::KEY, crate::devmode::VALUE)
            .and_then(|value| pcsetup::dword(&value))
            .map(|value| value == 1),
    }
}

/// A program file as the report names it: never its content.
#[derive(Debug, PartialEq, Serialize)]
pub struct Module {
    pub name: String,
    pub version: Option<String>,
    pub size: u64,
    pub sha256: Option<String>,
    pub enabled: bool,
    /// `mods`, `beside tequila.exe`, `native`, `plugins`, ...
    #[serde(rename = "where")]
    pub place: String,
}

/// No mod is larger; what is, is named without its version.
const MOST_READ: u64 = 512 << 20;

pub fn module(path: &Path, place: &str, enabled: bool) -> Option<Module> {
    let size = fs::metadata(path).ok().filter(|about| about.is_file())?.len();
    let bytes = (size <= MOST_READ).then(|| fs::read(path).ok()).flatten();
    Some(Module {
        name: path.file_name()?.to_string_lossy().into_owned(),
        version: bytes.as_deref().and_then(file_version),
        size,
        sha256: bytes.map(|bytes| Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect()),
        enabled,
        place: place.to_owned(),
    })
}

/// The version in a program's own resources: that of its `VS_FIXEDFILEINFO`, which its signature and the number of
/// its own layout begin.
fn file_version(bytes: &[u8]) -> Option<String> {
    const MARK: [u8; 8] = [0xBD, 0x04, 0xEF, 0xFE, 0x00, 0x00, 0x01, 0x00];
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let at = bytes.windows(MARK.len()).position(|part| part == MARK)?;
    let number = |from: usize| Some(u16::from_le_bytes(bytes.get(at + from..at + from + 2)?.try_into().ok()?));
    let parts = [number(10)?, number(8)?, number(14)?, number(12)?];
    (parts != [0; 4]).then(|| parts.map(|part| part.to_string()).join("."))
}

/// The names Windows itself has a file for and games load by name: one beside the game's program is loaded in its
/// place, which is how a mod loader gets in.
const PROXIES: [&str; 15] = [
    "xinput1_1.dll", "xinput1_2.dll", "xinput1_3.dll", "xinput1_4.dll", "xinput9_1_0.dll", "dxgi.dll", "d3d9.dll", "d3d11.dll", "d3d12.dll",
    "dinput8.dll", "winmm.dll", "version.dll", "winhttp.dll", "wininet.dll", "dsound.dll",
];

pub fn is_proxy(name: &str) -> bool {
    PROXIES.iter().any(|proxy| name.eq_ignore_ascii_case(proxy))
}

/// The files of `folder` whose names `wanted` takes, in order.
pub fn files(folder: &Path, wanted: impl Fn(&str) -> bool) -> Vec<std::path::PathBuf> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(&wanted))
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizable_bar_is_read_from_the_size_of_the_window() {
        let text = "    FB Memory Usage\n        Total                     : 8188 MiB\n    BAR1 Memory Usage\n        Total                     : 8192 MiB\n        Used                      : 8135 MiB\n";
        assert_eq!(bar1(text), Some(8192));
        assert_eq!(bar1("nothing"), None);
        assert!(is_rebar(8192, Some(7956)) && is_rebar(16384, Some(15900)));
        assert!(!is_rebar(256, Some(7956)) && !is_rebar(256, None));
    }

    #[test]
    fn a_module_is_told_by_its_version_and_its_hash() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("A.asi");
        let mut bytes = b"MZ of a program".to_vec();
        bytes.extend([0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, 2, 0, 1, 0, 4, 0, 3, 0]);
        fs::write(&path, &bytes).unwrap();
        let found = module(&path, "mods", true).unwrap();
        assert_eq!((found.version.as_deref(), found.size), (Some("1.2.3.4"), bytes.len() as u64));
        assert_eq!(found.sha256.unwrap().len(), 64);
        fs::write(&path, b"no program").unwrap();
        assert_eq!(module(&path, "mods", true).unwrap().version, None);
        assert_eq!(module(temp.path(), "mods", true), None);
    }

    #[test]
    fn this_pc_can_be_looked_at() {
        let pc = look(&crate::hardware::detect(), &std::env::temp_dir());
        println!("{}", serde_json::to_string_pretty(&pc).unwrap());
        #[cfg(windows)]
        assert!(pc.windows_build.is_some_and(|build| build > 10000) && pc.commit_limit_mib > Some(1024) && pc.disk_free_mib.is_some());
    }
}
