use serde::Serialize;

use crate::cpu_profile::{self, AutoChoice, CpuInfo, Profile};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub display_width: Option<u32>,
    pub display_height: Option<u32>,
    pub estimated_vram_mib: Option<i64>,
    #[serde(skip)]
    pub(crate) vendor_id: Option<u32>,
    pub vram_bytes: Option<usize>,
    /// DXGI local-memory budget the OS grants this process (`QueryVideoMemoryInfo`).
    pub vram_budget_bytes: Option<u64>,
    pub ram_bytes: Option<u64>,
    pub logical_cores: usize,
    pub os: String,
    /// Whether to suggest Windows' Developer Mode (`devmode.rs`).
    pub developer_mode_tip: bool,
    pub cpu: CpuInfo,
    pub cpu_auto: AutoChoice,
    pub cpu_profiles: Vec<Profile>,
}

// Adapted from VK 94ca6b8 (GPL-3.0-or-later). Match larp-ultrawide's
// physical primary screen size even when Windows display scaling is active.
#[cfg(windows)]
fn primary_display() -> Option<(u32, u32)> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    }
    // SAFETY: use the documented per-monitor V2 context and restore it on this thread.
    unsafe {
        let previous = SetThreadDpiAwarenessContext(-4);
        let (w, h) = (GetSystemMetrics(0), GetSystemMetrics(1));
        if previous != 0 {
            SetThreadDpiAwarenessContext(previous);
        }
        (w > 0 && h > 0).then_some((w as u32, h as u32))
    }
}

#[cfg(target_os = "linux")]
fn primary_display() -> Option<(u32, u32)> {
    crate::platform::linux::primary_display()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn primary_display() -> Option<(u32, u32)> {
    None
}

pub(crate) fn output_size(opt: &crate::LaunchOptions, display: Option<(u32, u32)>) -> String {
    if opt.resolution != crate::settings::DEFAULT {
        return opt.resolution.clone();
    }
    if let Some((w @ 640..=7680, h @ 360..=4320)) = display.filter(|_| opt.ultrawide) {
        return format!("{w}x{h}");
    }
    // Tequila leaves Auto unset on both consoles, without a preset clamp.
    if opt.console == "series-x" {
        "3840x2160"
    } else {
        "1920x1080"
    }
    .into()
}

fn finish(
    vendor_id: Option<u32>,
    gpu: Option<String>,
    vram_bytes: Option<usize>,
    vram_budget_bytes: Option<u64>,
    os: String,
) -> Hardware {
    let cpu = cpu_profile::detect();
    let ram = crate::config::host_ram();
    let display = primary_display();
    Hardware {
        display_width: display.map(|d| d.0),
        display_height: display.map(|d| d.1),
        vendor_id,
        estimated_vram_mib: None,
        gpu,
        vram_bytes,
        vram_budget_bytes,
        ram_bytes: (ram > 0).then_some(ram),
        logical_cores: cpu.logical_cores,
        os,
        developer_mode_tip: false,
        cpu_auto: cpu_profile::auto_choice(&cpu),
        cpu_profiles: cpu_profile::profiles(&cpu),
        cpu,
    }
}

#[cfg(windows)]
pub fn detect() -> Hardware {
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::{
            Graphics::Dxgi::{
                CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3, IDXGIFactory1,
                IDXGIFactory6,
            },
            System::SystemInformation::OSVERSIONINFOW,
        },
        core::Interface,
    };

    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // DXGI fills the adapter descriptor and ntdll fills the sized version structure.
    let adapter = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .ok()
            .and_then(|factory| {
                let preferred = factory.cast::<IDXGIFactory6>().ok();
                (0..)
                    .map_while(|index| {
                        preferred
                            .as_ref()
                            .map_or_else(
                                || factory.EnumAdapters1(index),
                                |factory| {
                                    factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                                        index,
                                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                                    )
                                },
                            )
                            .ok()
                    })
                    .filter_map(|adapter| adapter.GetDesc1().ok().map(|desc| (adapter, desc)))
                    .find(|(_, desc)| desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            })
    };
    let budget = adapter.as_ref().and_then(|(adapter, _)| {
        let adapter = adapter.cast::<IDXGIAdapter3>().ok()?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: node 0 exists on every adapter; `info` is a writable out value.
        unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
            .ok()?;
        (info.Budget > 0).then_some(info.Budget)
    });
    let adapter = adapter.map(|(_, desc)| desc);
    let os = if unsafe { RtlGetVersion(&mut version) }.is_ok() {
        let name = if version.dwBuildNumber >= 22000 {
            "Windows 11"
        } else {
            "Windows"
        };
        format!(
            "{name} · {}.{}.{}",
            version.dwMajorVersion, version.dwMinorVersion, version.dwBuildNumber
        )
    } else {
        "Windows".into()
    };
    finish(
        adapter.as_ref().map(|desc| desc.VendorId),
        adapter.as_ref().map(|desc| {
            String::from_utf16_lossy(&desc.Description)
                .trim_end_matches('\0')
                .to_owned()
        }),
        adapter.map(|desc| desc.DedicatedVideoMemory),
        budget,
        os,
    )
}

#[cfg(target_os = "linux")]
pub fn detect() -> Hardware {
    let summary = crate::platform::linux::gpu::detect_gpus();
    let os = crate::platform::linux::os_pretty();
    match summary.primary {
        Some(gpu) => finish(
            Some(gpu.vendor_id),
            Some(gpu.name),
            (gpu.vram_bytes > 0).then_some(gpu.vram_bytes as usize),
            None,
            os,
        ),
        None => finish(None, None, None, None, os),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn detect() -> Hardware {
    finish(None, None, None, None, std::env::consts::OS.to_owned())
}

#[test]
fn auto_ultrawide_budgets_native_pixels_and_preserves_explicit_modes() {
    use crate::{Config, budget, settings::Values};
    let mut hw = finish(Some(0x10de), None, Some(10 << 30), None, String::new());
    let mut cfg = Config::default();
    let values = Values::new();
    for (console, fallback) in [("series-s", "1920x1080"), ("series-x", "3840x2160")] {
        cfg.launch.console = console.into();
        for (w, h) in [(3840, 1600), (5120, 2160), (5120, 1440), (2560, 1080)] {
            hw.display_width = Some(w);
            hw.display_height = Some(h);
            let display = Some((w, h));
            cfg.launch.ultrawide = true;
            cfg.launch.resolution = crate::settings::DEFAULT.into();
            let auto = budget::estimate(&hw, &cfg, &values);
            let native = format!("{w}x{h}");
            assert_eq!(output_size(&cfg.launch, display), native);
            assert_eq!(output_size(&cfg.launch, None), fallback);
            assert_eq!(output_size(&cfg.launch, Some((7681, 2160))), fallback);
            cfg.launch.ultrawide = false;
            assert_eq!(output_size(&cfg.launch, display), fallback);
            cfg.launch.resolution = native;
            assert_eq!(auto, budget::estimate(&hw, &cfg, &values));
            cfg.launch.ultrawide = true;
            cfg.launch.resolution = "3440x1440".into();
            assert_eq!(output_size(&cfg.launch, display), "3440x1440");
            assert_ne!(auto, budget::estimate(&hw, &cfg, &values));
        }
    }
}
