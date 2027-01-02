use serde::Serialize;

use crate::{
    cpu_profile::{self, AutoChoice, CpuInfo, Profile},
    settings::{SETTINGS, TITLE_SIZES},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    /// 1-based monitor index matching `LARP_DISPLAY` (primary first, then `(left, top)`).
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub display_width: Option<u32>,
    pub display_height: Option<u32>,
    pub monitors: Vec<MonitorInfo>,
    pub estimated_vram_mib: Option<i64>,
    pub(crate) vendor_id: Option<u32>,
    pub vram_bytes: Option<usize>,
    /// DXGI local-memory budget the OS grants this process (`QueryVideoMemoryInfo`).
    pub vram_budget_bytes: Option<u64>,
    pub ram_bytes: Option<u64>,
    pub logical_cores: usize,
    pub os: String,
    /// Whether to suggest Windows' Developer Mode (`devmode.rs`).
    pub developer_mode_tip: bool,
    /// The cores and threads of an X3D whose SMT seems to be off (`cpu_profile::smt_tip`).
    pub smt_tip: Option<cpu_profile::Threads>,
    pub cpu: CpuInfo,
    pub cpu_auto: AutoChoice,
    pub cpu_profiles: Vec<Profile>,
}

// Adapted from VK 94ca6b8 (GPL-3.0-or-later). Match larp-ultrawide's
// physical primary screen size even when Windows display scaling is active.
#[cfg(windows)]
pub(crate) fn primary_display() -> Option<(u32, u32)> {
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

#[cfg(not(windows))]
pub(crate) fn primary_display() -> Option<(u32, u32)> {
    None
}

#[derive(Clone, Debug)]
struct RawMonitor {
    name: String,
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    primary: bool,
}

fn sort_monitors(mut raw: Vec<RawMonitor>) -> Vec<MonitorInfo> {
    raw.sort_by(|a, b| {
        b.primary
            .cmp(&a.primary)
            .then_with(|| a.left.cmp(&b.left))
            .then_with(|| a.top.cmp(&b.top))
            .then_with(|| a.name.cmp(&b.name))
    });
    raw.into_iter()
        .enumerate()
        .map(|(i, m)| MonitorInfo {
            index: i + 1,
            name: m.name,
            width: m.width,
            height: m.height,
            primary: m.primary,
        })
        .collect()
}

#[cfg(windows)]
fn enumerate_monitors() -> Vec<MonitorInfo> {
    const MONITORINFOF_PRIMARY: u32 = 1;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfoExW {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
        sz_device: [u16; 32],
    }

    #[repr(C)]
    struct DisplayDeviceW {
        cb: u32,
        device_name: [u16; 32],
        device_string: [u16; 128],
        state_flags: u32,
        device_id: [u16; 128],
        device_key: [u16; 128],
    }

    type MonitorEnumProc = unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        fn EnumDisplayMonitors(
            hdc: isize,
            lprc_clip: *const Rect,
            lpfn_enum: MonitorEnumProc,
            dw_data: isize,
        ) -> i32;
        fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MonitorInfoExW) -> i32;
        fn EnumDisplayDevicesW(
            lp_device: *const u16,
            i_dev_num: u32,
            lp_display_device: *mut DisplayDeviceW,
            dw_flags: u32,
        ) -> i32;
    }

    fn utf16_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_owned()
    }

    unsafe extern "system" fn callback(
        hmonitor: isize,
        _hdc: isize,
        _rect: *mut Rect,
        lparam: isize,
    ) -> i32 {
        let mut info = MonitorInfoExW {
            cb_size: std::mem::size_of::<MonitorInfoExW>() as u32,
            rc_monitor: Rect::default(),
            rc_work: Rect::default(),
            dw_flags: 0,
            sz_device: [0; 32],
        };
        if unsafe { GetMonitorInfoW(hmonitor, &mut info) } == 0 {
            return 1;
        }
        let width = info.rc_monitor.right.saturating_sub(info.rc_monitor.left).max(0) as u32;
        let height = info.rc_monitor.bottom.saturating_sub(info.rc_monitor.top).max(0) as u32;
        if width == 0 || height == 0 {
            return 1;
        }
        let raw_device = utf16_z(&info.sz_device);
        let fallback = raw_device
            .strip_prefix(r"\\.\")
            .unwrap_or(&raw_device)
            .to_owned();
        let mut dev = DisplayDeviceW {
            cb: std::mem::size_of::<DisplayDeviceW>() as u32,
            device_name: [0; 32],
            device_string: [0; 128],
            state_flags: 0,
            device_id: [0; 128],
            device_key: [0; 128],
        };
        let friendly = if unsafe { EnumDisplayDevicesW(info.sz_device.as_ptr(), 0, &mut dev, 0) } != 0 {
            let s = utf16_z(&dev.device_string);
            if s.is_empty()
                || s.eq_ignore_ascii_case("Generic PnP Monitor")
                || s.eq_ignore_ascii_case("Generic Non-PnP Monitor")
                || s.eq_ignore_ascii_case("Generic Monitor")
            {
                None
            } else {
                Some(s)
            }
        } else {
            None
        };
        let name = friendly.unwrap_or_else(|| {
            if fallback.is_empty() {
                "Display".to_owned()
            } else {
                fallback
            }
        });
        let out = unsafe { &mut *(lparam as *mut Vec<RawMonitor>) };
        out.push(RawMonitor {
            name,
            left: info.rc_monitor.left,
            top: info.rc_monitor.top,
            width,
            height,
            primary: (info.dw_flags & MONITORINFOF_PRIMARY) != 0,
        });
        1
    }

    let mut raw = Vec::new();
    // SAFETY: per-monitor V2 DPI awareness matches `primary_display()` and is restored on return.
    unsafe {
        let previous = SetThreadDpiAwarenessContext(-4);
        EnumDisplayMonitors(0, std::ptr::null(), callback, (&mut raw as *mut Vec<RawMonitor>) as isize);
        if previous != 0 {
            SetThreadDpiAwarenessContext(previous);
        }
    }
    sort_monitors(raw)
}

#[cfg(not(windows))]
fn enumerate_monitors() -> Vec<MonitorInfo> {
    Vec::new()
}

/// The screen the game starts on: the one it is told to use (`LARP_DISPLAY`, [`MonitorInfo::index`]), else the
/// primary one. For a number no screen has, the game takes the primary one too.
pub(crate) fn launch_display(
    opt: &crate::LaunchOptions,
    primary: Option<(u32, u32)>,
    monitors: &[MonitorInfo],
) -> Option<(u32, u32)> {
    opt.display
        .parse::<usize>()
        .ok()
        .and_then(|index| monitors.iter().find(|m| m.index == index))
        .map(|m| (m.width, m.height))
        .or(primary)
}

/// [`launch_display`] on the screens there are now.
pub(crate) fn current_display(opt: &crate::LaunchOptions) -> Option<(u32, u32)> {
    launch_display(opt, primary_display(), &enumerate_monitors())
}

/// The size the game starts at by itself with this console profile, whatever the screen.
fn console_size(console: &str) -> (u32, u32) {
    if console == "series-x" { (3840, 2160) } else { (1920, 1080) }
}

/// What Resolution on Auto asks the game for: the screen's own size where the Resolution option lists it, else the
/// largest of the game's own sizes that fits the screen, and never more pixels than the console profile's. None:
/// nothing is asked for, as the game has that size by itself, Ultrawide takes the screen's in the game, or the screen
/// is unknown. (`autoResolution` in launcher/src/controls.ts says the same.)
pub(crate) fn auto_size(opt: &crate::LaunchOptions, display: Option<(u32, u32)>) -> Option<String> {
    if opt.resolution != crate::settings::DEFAULT || opt.ultrawide {
        return None;
    }
    let (width, height) = display?;
    let own = console_size(&opt.console);
    // A 16:10 or 21:9 screen is filled, by the same any-resolution patches as when its size is chosen by hand.
    // (Only the option's sizes: one that nobody offers, as 1366x768, is not asked for.)
    let screen = format!("{width}x{height}");
    let offered = SETTINGS.iter().any(|def| def.key == "resolution" && def.choices.iter().any(|c| c.text == screen));
    let pixels = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
    if offered && (width, height) != own && pixels((width, height)) <= pixels(own) {
        return Some(screen);
    }
    let sizes = || TITLE_SIZES.into_iter().filter(|&(w, h)| w <= own.0 && h <= own.1);
    let fits = sizes().filter(|&(w, h)| w <= width && h <= height).max().or(sizes().min())?;
    (fits != own).then(|| format!("{}x{}", fits.0, fits.1))
}

/// The size the game draws at. `in_file`: the Resolution settings.ini has (`settings::chosen_resolution`), which counts
/// before Auto. With Ultrawide, one of the game's own sizes there gives way to the screen's, as in the game.
pub(crate) fn output_size(opt: &crate::LaunchOptions, display: Option<(u32, u32)>, in_file: Option<&str>) -> String {
    if opt.resolution != crate::settings::DEFAULT {
        return opt.resolution.clone();
    }
    let listed = |size: &str| TITLE_SIZES.iter().any(|(w, h)| size == format!("{w}x{h}"));
    if let Some(size) = in_file.filter(|size| !opt.ultrawide || !listed(size)) {
        return size.to_owned();
    }
    if let Some((w @ 640..=7680, h @ 360..=4320)) = display.filter(|_| opt.ultrawide) {
        return format!("{w}x{h}");
    }
    auto_size(opt, display).unwrap_or_else(|| {
        let (w, h) = console_size(&opt.console);
        format!("{w}x{h}")
    })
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
    let monitors = enumerate_monitors();
    let display = primary_display().or_else(|| monitors.first().map(|m| (m.width, m.height)));
    Hardware {
        display_width: display.map(|d| d.0),
        display_height: display.map(|d| d.1),
        monitors,
        vendor_id,
        estimated_vram_mib: None,
        gpu,
        vram_bytes,
        vram_budget_bytes,
        ram_bytes: (ram > 0).then_some(ram),
        logical_cores: cpu.logical_cores,
        os,
        developer_mode_tip: false,
        smt_tip: cpu_profile::smt_tip(&cpu),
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

#[cfg(not(windows))]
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
        for (w, h, inside) in [
            (3840, 1600, "3840x1600"),
            (5120, 2160, "3840x2160"),
            (5120, 1440, "5120x1440"),
            (2560, 1080, "2560x1080"),
        ] {
            hw.display_width = Some(w);
            hw.display_height = Some(h);
            let display = Some((w, h));
            cfg.launch.ultrawide = true;
            cfg.launch.resolution = crate::settings::DEFAULT.into();
            let auto = budget::estimate(&hw, &cfg, &values, None);
            let native = format!("{w}x{h}");
            assert_eq!(output_size(&cfg.launch, display, None), native);
            assert_eq!(output_size(&cfg.launch, None, None), fallback);
            assert_eq!(output_size(&cfg.launch, Some((7681, 2160)), None), fallback);
            cfg.launch.ultrawide = false;
            let inside = if console == "series-s" { fallback } else { inside };
            assert_eq!(output_size(&cfg.launch, display, None), inside);
            cfg.launch.resolution = native;
            assert_eq!(auto, budget::estimate(&hw, &cfg, &values, None));
            cfg.launch.ultrawide = true;
            cfg.launch.resolution = "3440x1440".into();
            assert_eq!(output_size(&cfg.launch, display, None), "3440x1440");
            assert_ne!(auto, budget::estimate(&hw, &cfg, &values, None));
        }
    }
}

#[test]
fn monitors_sort_primary_first_then_left_to_right_and_top_to_bottom() {
    let raw = vec![
        RawMonitor { name: "Right".into(), left: 2560, top: 0, width: 1920, height: 1080, primary: false },
        RawMonitor { name: "LeftBottom".into(), left: -1920, top: 1080, width: 1920, height: 1080, primary: false },
        RawMonitor { name: "LeftTop".into(), left: -1920, top: 0, width: 1920, height: 1080, primary: false },
        RawMonitor { name: "Main".into(), left: 0, top: 0, width: 2560, height: 1440, primary: true },
    ];
    let sorted = sort_monitors(raw);
    assert_eq!(sorted.len(), 4);
    assert_eq!(
        sorted.iter().map(|m| (m.index, m.name.as_str(), m.primary)).collect::<Vec<_>>(),
        vec![
            (1, "Main", true),
            (2, "LeftTop", false),
            (3, "LeftBottom", false),
            (4, "Right", false),
        ]
    );
}

#[test]
fn hardware_serializes_vendor_id_and_monitors_in_camel_case() {
    let mut hw = finish(
        Some(0x1002),
        Some("AMD Radeon RX 6800".into()),
        Some(16usize << 30),
        None,
        "Windows 11".into(),
    );
    hw.monitors = vec![MonitorInfo {
        index: 1,
        name: "Main Monitor".into(),
        width: 2560,
        height: 1440,
        primary: true,
    }];
    let json = serde_json::to_value(&hw).unwrap();
    assert_eq!(json["vendorId"], 0x1002);
    assert_eq!(json["monitors"][0]["index"], 1);
    assert_eq!(json["monitors"][0]["name"], "Main Monitor");
    assert_eq!(json["monitors"][0]["primary"], true);
}

#[test]
fn auto_draws_no_more_than_the_screen_shows() {
    let auto = |console: &str, display| {
        let launch = crate::LaunchOptions { console: console.into(), ..Default::default() };
        (auto_size(&launch, display), output_size(&launch, display, None))
    };
    for (display, size) in [
        ((2560, 1440), "2560x1440"),
        ((1920, 1080), "1920x1080"),
        // Another shape, or a size the game does not list: the screen's own, as the Resolution option has it.
        ((2560, 1600), "2560x1600"),
        ((2880, 1800), "2880x1800"),
        ((1920, 1200), "1920x1200"),
        ((3440, 1440), "3440x1440"),
        ((5120, 1440), "5120x1440"),
        ((1600, 900), "1600x900"),
        // More pixels than the console's, or a size the option does not have: the largest of the game's own inside it.
        ((3840, 2400), "3840x2160"),
        ((5120, 2160), "3840x2160"),
        ((2560, 1664), "2560x1440"),
        ((1366, 768), "1280x720"),
        // Smaller than all of them, or upright.
        ((1024, 768), "1280x720"),
        ((1080, 1920), "1280x720"),
    ] {
        let given = auto("series-x", Some(display));
        assert_eq!(given, (Some(size.to_owned()).filter(|size| size != "3840x2160"), size.to_owned()), "{display:?}");
    }
    // Series S draws 1920x1080: larger screens stay at that, smaller ones have their own size.
    assert_eq!(auto("series-s", Some((1680, 1050))), (Some("1680x1050".to_owned()), "1680x1050".to_owned()));
    // The console's own size stays the most there is, and the game has it by itself: nothing is said then.
    for display in [Some((3840, 2160)), Some((5120, 2880)), Some((3840, 2400)), None] {
        assert_eq!(auto("series-x", display), (None, "3840x2160".to_owned()), "{display:?}");
    }
    for display in [Some((1920, 1080)), Some((1920, 1200)), Some((2560, 1080)), Some((2560, 1440)), Some((3840, 2160)), None] {
        assert_eq!(auto("series-s", display), (None, "1920x1080".to_owned()), "{display:?}");
    }
    // Chosen by hand, or Ultrawide, which takes the screen's own size in the game.
    let by_hand = crate::LaunchOptions { console: "series-x".into(), resolution: "3840x2160".into(), ..Default::default() };
    assert_eq!(auto_size(&by_hand, Some((1920, 1080))), None);
    assert_eq!(output_size(&by_hand, Some((1920, 1080)), None), "3840x2160");
    let ultrawide = crate::LaunchOptions { console: "series-x".into(), ultrawide: true, ..Default::default() };
    assert_eq!(auto_size(&ultrawide, Some((3440, 1440))), None);
    assert_eq!(output_size(&ultrawide, Some((3440, 1440)), None), "3440x1440");
}

#[test]
fn auto_goes_by_the_screen_native_is_told_to_start_on() {
    let monitor = |index, width, height| MonitorInfo { index, name: String::new(), width, height, primary: index == 1 };
    let monitors = [monitor(1, 1920, 1080), monitor(2, 2560, 1440)];
    let primary = Some((1920, 1080));
    let launch = |display: &str| crate::LaunchOptions { display: display.into(), ..Default::default() };
    assert_eq!(launch_display(&launch("2"), primary, &monitors), Some((2560, 1440)));
    // No choice, or a screen that is not there: the primary one.
    assert_eq!(launch_display(&launch(crate::settings::DEFAULT), primary, &monitors), primary);
    assert_eq!(launch_display(&launch("3"), primary, &monitors), primary);
}

// The same as `Auto names the Resolution chosen in the game` in launcher/tests/resolution-aspect.test.mjs.
#[test]
fn a_resolution_chosen_in_the_game_counts_before_auto() {
    let screen = Some((2560, 1440));
    let mut launch = crate::LaunchOptions { console: "series-x".into(), ..Default::default() };
    assert_eq!(output_size(&launch, screen, None), "2560x1440");
    for size in ["3840x2160", "1280x720", "3200x1350"] {
        assert_eq!(output_size(&launch, screen, Some(size)), size);
        assert_eq!(output_size(&launch, None, Some(size)), size);
    }
    // Ultrawide takes the screen's size, unless the file has one the game does not list.
    launch.ultrawide = true;
    assert_eq!(output_size(&launch, Some((3440, 1440)), Some("1920x1080")), "3440x1440");
    assert_eq!(output_size(&launch, Some((3440, 1440)), Some("3200x1350")), "3200x1350");
    // One chosen in the launcher counts first.
    launch.ultrawide = false;
    launch.resolution = "1920x1080".into();
    assert_eq!(output_size(&launch, screen, Some("3840x2160")), "1920x1080");
}

#[test]
fn the_memory_estimate_goes_by_the_resolution_chosen_in_the_game() {
    use crate::{budget, config::Config, settings::Values};
    let mut hw = finish(Some(0x10de), None, Some(12usize << 30), None, "Windows 11".into());
    (hw.display_width, hw.display_height) = (Some(2560), Some(1440));
    let values = Values::new();
    let mut cfg = Config::default();
    cfg.launch.console = "series-x".into();
    let auto = budget::estimate(&hw, &cfg, &values, None);
    let in_game = budget::estimate(&hw, &cfg, &values, Some("3840x2160"));
    assert!(in_game > auto, "{in_game} MiB at 4K, {auto} MiB at 1440p");
    cfg.launch.resolution = "3840x2160".into();
    assert_eq!(in_game, budget::estimate(&hw, &cfg, &values, None));
    assert_eq!(in_game, budget::estimate(&hw, &cfg, &values, Some("1280x720")));
}
