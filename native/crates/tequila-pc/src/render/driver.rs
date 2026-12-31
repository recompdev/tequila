//! What the driver and Windows do about pipelines beside us (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! NVIDIA's driver and Windows each keep something of every pipeline, in files that belong to the path of the program ([`files`]).
//!
//! Windows can keep the finished code of the card ([`Place`]). A pipeline there takes the driver a millisecond or two. Without a cache of finished code
//! it can take up to 700 ms, even with the blob the driver gave us, and the driver's threads compile on behind ([`behind`]).
//!
//! With Windows' cache active, reading the driver's own file cost two seconds and 3.6 GB without speeding up pipeline loads. Where Windows keeps
//! nothing, the driver's file may be the only cache of finished code. Keep it in that case, both when compiling and when playing.
use std::collections::BTreeSet;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::System::ProcessStatus::K32GetMappedFileNameW;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessAffinityMask, GetThreadTimes, OpenThread, SetThreadAffinityMask, THREAD_QUERY_INFORMATION, THREAD_QUERY_LIMITED_INFORMATION,
    THREAD_SET_INFORMATION,
};
use windows::core::{IUnknown, Interface};

use crate::d3d::err;

const WAKE: &[u8] = include_bytes!("../../shaders/wake.dxil");
const WINDOWS: &str = r"D3DSCache\";
const NVIDIA: &str = r"NVIDIA\DXCache\";
const AMD: &str = r"AMD\DxcCache\";
/// Where such files are, below the user's `AppData\Local`.
/// The profile's redirected cache is for diagnostics only. Only [`of_program`] identifies files for deletion.
const FOLDERS: [&str; 6] = [NVIDIA, WINDOWS, r"AMD\DxCache\", AMD, r"Intel\ShaderCache\", r"larp\dxcache\"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CachePolicy {
    Auto,
    Keep,
    Disable,
}

impl CachePolicy {
    fn parse(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("1" | "on" | "true" | "yes" | "keep") => Self::Keep,
            Some("0" | "off" | "false" | "no" | "disable") => Self::Disable,
            _ => Self::Auto,
        }
    }
}

pub(super) fn cache_policy() -> CachePolicy {
    CachePolicy::parse(std::env::var("LARP_PC_DRIVER_CACHE").ok().as_deref())
}

fn should_disable(policy: CachePolicy, windows_cache: bool) -> bool {
    match policy {
        CachePolicy::Auto => windows_cache,
        CachePolicy::Keep => false,
        CachePolicy::Disable => true,
    }
}

/// Only discard the compiler's cache when the game would also switch it off.
pub(super) fn should_forget(policy: CachePolicy, has_place: bool) -> bool {
    should_disable(policy, has_place)
}

/// D3D12CreateDevice returns the process singleton for this LUID. Waking that
/// device would open the driver's file before the compiler could disable it.
fn probe_device(compiler: &ID3D12Device) -> Result<ID3D12Device, String> {
    let mut factory: Option<ID3D12DeviceFactory> = None;
    let mut probe: Option<ID3D12Device> = None;
    // SAFETY: live compiler and adapter, local COM out parameters. Inherit the
    // debug layer and other global settings without changing the singleton.
    unsafe {
        let luid = compiler.GetAdapterLuid();
        let dxgi: IDXGIFactory4 = CreateDXGIFactory1().map_err(err("listing adapters for the cache probe"))?;
        let adapter: IDXGIAdapter1 = dxgi.EnumAdapterByLuid(luid).map_err(err("the compiler's adapter"))?;
        D3D12GetInterface(&CLSID_D3D12DeviceFactory, &mut factory).map_err(err("a device factory for the cache probe"))?;
        let factory = factory.ok_or("no device factory for the cache probe")?;
        factory.InitializeFromGlobalState().map_err(err("the compiler's device settings"))?;
        factory.SetFlags(D3D12_DEVICE_FACTORY_FLAG_DISALLOW_STORING_NEW_DEVICE_AS_SINGLETON).map_err(err("an independent cache probe"))?;
        factory.CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut probe).map_err(err("a device for the cache probe"))?;
        let probe = probe.ok_or("no device for the cache probe")?;
        let identity = |d: &ID3D12Device| d.cast::<IUnknown>().map_err(err("cache probe device identity"));
        if probe.GetAdapterLuid() != luid || identity(&probe)? == identity(compiler)? {
            return Err("the cache probe requires a separate device on the compiler's adapter".into());
        }
        Ok(probe)
    }
}

/// Only auto needs evidence before the first sampler PSO. Without a separate
/// device (including rollback), keep the driver's cache to protect #116.
pub(super) fn probe_cache(compiler: &ID3D12Device) -> bool {
    probe_if(cache_policy(), super::dlss_inputs::says("LARP_PC_PREPARE_PROBE_DEV"), || {
        let probe = probe_device(compiler)?;
        let own = |on: bool| {
            its_own(&probe, on);
            #[cfg(test)]
            CACHE_EVENTS.with_borrow_mut(|events| events.push((if on { "enable" } else { "disable" }, probe.as_raw() as usize)));
        };
        woken_without_its_own(own, || wake(&probe).map(|_| Place::among(&files()).is_some()))
    })
}

/// Whether Windows keeps finished code, seen by `look`, which has the driver compile something. NVIDIA's own file is off by then. Woken with it on, the
/// driver seems to stay with that file as long as the process lives, though the compiler's device has it off: it finds everything there, Windows is
/// given nothing to keep, and the game waits for each pipeline at its first draw. (Found by xalow.)
/// Where Windows keeps nothing it is on again: it is the only one that does, then.
fn woken_without_its_own(own: impl Fn(bool), look: impl FnOnce() -> Result<bool, String>) -> Result<bool, String> {
    own(false);
    let windows_cache = look();
    if windows_cache != Ok(true) {
        own(true);
    }
    windows_cache
}

fn probe_if(policy: CachePolicy, enabled: bool, probe: impl FnOnce() -> Result<bool, String>) -> bool {
    policy == CachePolicy::Auto && enabled && probe().unwrap_or_else(|why| {
        tracing::warn!(why, "PC renderer: cannot probe Windows' shader cache, keeping the driver's cache");
        false
    })
}

#[cfg(test)]
thread_local! {
    // Record identities without extending either device's lifetime.
    pub(super) static CACHE_EVENTS: std::cell::RefCell<Vec<(&'static str, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn configure_cache(device: &ID3D12Device, windows_cache: bool) -> &'static str {
    let policy = cache_policy();
    #[cfg(test)]
    CACHE_EVENTS.with_borrow_mut(|events| events.push((if should_disable(policy, windows_cache) { "disable" } else { "keep" }, device.as_raw() as usize)));
    if should_disable(policy, windows_cache) {
        without_its_own(device)
    } else if policy == CachePolicy::Keep {
        "kept (LARP_PC_DRIVER_CACHE=1)"
    } else {
        "kept (no Windows D3DSCache active)"
    }
}

/// Windows lets a program switch the driver's own file off where the PC is set up for developers. What came of it, for the log.
///
/// Never the other kind with it (`IMPLICIT_D3D_CACHE_FOR_DRIVER`): that is Windows' file, with the finished code ([`Place`]). On a PC in developer mode it
/// was switched off here as well. Everything was compiled before play, nothing of it was kept, and each pipeline took 35 ms in play instead of one or two:
/// 72 draws waited in the first two minutes of a play test, for 40 to 540 ms each (12-24).
pub(super) fn without_its_own(device: &ID3D12Device) -> &'static str {
    if its_own(device, false) { "is off" } else { "stays on" }
}

/// Switches the driver's own file on or off for `device`. Whether Windows did.
fn its_own(device: &ID3D12Device, on: bool) -> bool {
    let kinds = D3D12_SHADER_CACHE_KIND_FLAG_IMPLICIT_DRIVER_MANAGED;
    let how = if on { D3D12_SHADER_CACHE_CONTROL_FLAG_ENABLE } else { D3D12_SHADER_CACHE_CONTROL_FLAG_DISABLE };
    // SAFETY: a plain call.
    device.cast::<ID3D12Device9>().and_then(|d| unsafe { d.ShaderCacheControl(kinds, how) }).is_ok()
}

/// Asks that the driver compile no program anew beside the game: on NVIDIA's cards its threads for that take a part of three to six processors where the
/// processor is the limit. `LARP_D3D_BG_WORK=0`: with every card; `1`: with none; `fixed`: it does not even measure them. Windows does that only where the
/// PC is set up for developers, and all goes on as before where it is not. From Tequila's `host.rs` (GPL-3.0-or-later), there after larp-more-better v0.6.3.
pub(super) fn leaves_programs(device: &ID3D12Device, vendor: u32) {
    let asked = std::env::var("LARP_D3D_BG_WORK").ok();
    let Some(how) = left_alone(vendor == super::driver_profile::NVIDIA, asked.as_deref()) else { return };
    // SAFETY: a plain call; there is nothing to signal.
    let done = device.cast::<ID3D12Device6>().and_then(|d| unsafe { d.SetBackgroundProcessingMode(how, D3D12_MEASUREMENTS_ACTION_KEEP_ALL, None, None) });
    match done {
        Ok(()) => tracing::info!("PC renderer: the driver compiles no programs anew beside the game (LARP_D3D_BG_WORK=1 lets it)"),
        Err(why) => tracing::info!("PC renderer: the driver may compile programs anew beside the game: Windows forbids it only in developer mode ({why})"),
    }
}

fn left_alone(nvidia: bool, asked: Option<&str>) -> Option<D3D12_BACKGROUND_PROCESSING_MODE> {
    let asked = asked.map(|v| v.trim().to_ascii_lowercase());
    let off = match asked.as_deref() {
        Some("1" | "on" | "true" | "yes") => false,
        Some("0" | "off" | "false" | "no") => true,
        _ => nvidia,
    };
    let fixed = asked.as_deref() == Some("fixed");
    off.then_some(if fixed { D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_PROFILING_BY_SYSTEM } else { D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK })
}

/// Tells the driver that nothing it has found out about the programs while they ran is of use any more. By that it compiles some of them again, on two
/// threads of its own beside the game, and puts them into Windows' file: `LARP_PC_RENDER_LEARN=0` says it every second, to see what the learning is
/// worth and what it costs. (Not to do such a thing at all it can only be told where the PC is set up for developers.)
pub(super) fn learnt_nothing(device: &ID3D12Device) -> Result<(), String> {
    let device = device.cast::<ID3D12Device6>().map_err(err("a device that learns"))?;
    // SAFETY: a plain call; there is nothing to signal.
    unsafe { device.SetBackgroundProcessingMode(D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED, D3D12_MEASUREMENTS_ACTION_DISCARD_PREVIOUS, None, None) }
        .map_err(err("what the driver learnt"))
}

/// A number no start had before, as far as anybody can tell.
fn now() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as u32)
}

/// Has the driver compile something it never saw, and says how long that took.
pub(super) fn wake(device: &ID3D12Device) -> Result<Duration, String> {
    #[cfg(test)]
    CACHE_EVENTS.with_borrow_mut(|events| events.push(("wake", device.as_raw() as usize)));
    compile(device, now())
}

/// A small program under a root signature with `number` in it: that makes it another one to the driver.
fn compile(device: &ID3D12Device, number: u32) -> Result<Duration, String> {
    let range = |kind| D3D12_DESCRIPTOR_RANGE1 { RangeType: kind, NumDescriptors: 1, ..Default::default() };
    let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV)];
    let table = |of: &D3D12_DESCRIPTOR_RANGE1| D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER1_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 { NumDescriptorRanges: 1, pDescriptorRanges: of } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let unused = D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            // (The highest spaces are Windows' own.)
            Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 1, RegisterSpace: number & 0x7fff_ffff, Num32BitValues: 1 },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [table(&ranges[0]), table(&ranges[1]), unused];
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        MaxLOD: f32::MAX,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..Default::default()
    };
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: parameters.len() as u32,
                pParameters: parameters.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            },
        },
    };
    // SAFETY: descriptions that live for the calls; a program of ours.
    unsafe {
        let mut blob = None;
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).map_err(err("a root signature to wake the driver with"))?;
        let blob = blob.ok_or("no root signature")?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let signature: ID3D12RootSignature = device.CreateRootSignature(0, bytes).map_err(err("a root signature to wake the driver with"))?;
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(signature)),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: WAKE.as_ptr().cast(), BytecodeLength: WAKE.len() },
            ..Default::default()
        };
        let began = Instant::now();
        let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
        let took = began.elapsed();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        made.map(|_| took).map_err(err("a pipeline to wake the driver with"))
    }
}

fn find_ascii(text: &[u8], part: &[u8]) -> Option<usize> {
    text.windows(part.len()).position(|s| s.eq_ignore_ascii_case(part))
}

fn strip_prefix_ascii<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = name.split_at_checked(prefix.len())?;
    start.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// The part of a file's name below `AppData\Local`, if it is one of those the driver or Windows keep shaders in.
fn of_shaders(file: &str) -> Option<&str> {
    const LOCAL: &[u8] = br"\AppData\Local\";
    let name = &file[find_ascii(file.as_bytes(), LOCAL)? + LOCAL.len()..];
    FOLDERS.iter().any(|f| strip_prefix_ascii(name, f).is_some()).then_some(name)
}

/// The files the driver and Windows keep this process' shaders in, as far as they are open now, below the user's `AppData\Local`.
pub(super) fn files() -> Vec<String> {
    let mut all = BTreeSet::new();
    let mut at = 0usize;
    loop {
        let mut of = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: a plain question about addresses of this process.
        if unsafe { VirtualQuery(Some(at as *const c_void), &mut of, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        if of.State == MEM_COMMIT && of.Type == MEM_MAPPED && of.BaseAddress == of.AllocationBase {
            let mut name = [0u16; 520];
            // SAFETY: as above; the name is cut to the room there is.
            let len = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), of.BaseAddress, &mut name) } as usize;
            let name = String::from_utf16_lossy(&name[..len.min(name.len())]);
            all.extend(of_shaders(&name).map(str::to_owned));
        }
        let end = of.BaseAddress as usize + of.RegionSize;
        if end <= at {
            break;
        }
        at = end;
    }
    all.into_iter().collect()
}

fn number(n: &str) -> bool {
    (1..=16).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_hexdigit())
}

fn local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

/// Where Windows keeps the finished code of a program's pipelines: the file of a folder that is named after the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    /// The folder's name.
    pub name: String,
    /// When the file was made. (Another one is made when somebody deletes it.)
    pub made: u64,
    /// How long it was when somebody looked. (It only grows.)
    pub bytes: u64,
}

impl Place {
    /// The one among a program's files, `names` as [`files`] said them there. (Only the smallest of the folder's files is seen in the process.)
    pub(super) fn among(names: &[String]) -> Option<Place> {
        Self::among_in(&local()?, names)
    }

    fn among_in(local: &Path, names: &[String]) -> Option<Place> {
        names.iter().find_map(|name| {
            let (folder, _) = strip_prefix_ascii(name, WINDOWS)?.split_once('\\')?;
            if !number(folder) {
                return None;
            }
            Self::now(local, folder)
        })
    }

    fn now(local: &Path, folder: &str) -> Option<Place> {
        let all = std::fs::read_dir(local.join(WINDOWS).join(folder)).ok()?.flatten().map(|file| file.path());
        // (There is one more for Direct3D's own. Both begin with the same length.)
        let of_card = |path: &PathBuf| {
            path.extension().is_some_and(|e| e.as_encoded_bytes().eq_ignore_ascii_case(b"dxcache"))
                && path.file_name().is_some_and(|name| find_ascii(name.as_encoded_bytes(), b"_VEN_").is_some())
        };
        let file = all.filter(of_card).filter_map(|path| std::fs::metadata(path).ok()).max_by_key(std::fs::Metadata::len)?;
        Some(Place { name: folder.to_owned(), made: file.creation_time(), bytes: file.len() })
    }

    /// It is there still, with all that was in it.
    pub(super) fn is_there(&self) -> bool {
        self.current_bytes().is_some()
    }

    /// Its current size on disk if it is still the same file and has not shrunk.
    pub(super) fn current_bytes(&self) -> Option<u64> {
        local().and_then(|local| self.current_bytes_in(&local))
    }

    fn current_bytes_in(&self, local: &Path) -> Option<u64> {
        if !number(&self.name) {
            return None;
        }
        Self::now(local, &self.name).filter(|now| now.made == self.made && now.bytes >= self.bytes).map(|now| now.bytes)
    }

    #[cfg(test)]
    fn is_in(&self, local: &Path) -> bool {
        self.current_bytes_in(local).is_some()
    }
}

/// The files AMD's driver keeps the finished code of programs with one name in. What [`super::compiled`] keeps on its cards is less than a KiB for each
/// pipeline (2 MiB for 3,072 of them in the log of an RX 7600, driver 32.0.32031.5009; NVIDIA's have 32 KiB each): without these files the driver
/// compiles each of them whole again.
///
/// They are only looked at, in the listing of their folder: nothing here opens, writes, renames or deletes one.
/// From `driver_held.rs` and `driver_cache.rs` of EngineHook (GPL-3.0-or-later).
pub(super) struct Amds {
    folder: PathBuf,
    /// What their names begin with, up to the first dot: for the name as the program was started, and in small letters.
    numbers: [String; 2],
}

impl Amds {
    /// Those of this program, where the renderer's card is one of AMD's. `LARP_PC_DRIVER_EPOCH=0`: nobody asks for them.
    pub(super) fn here() -> Option<Amds> {
        if super::card::radeon().is_none() || !super::dlss_inputs::says("LARP_PC_DRIVER_EPOCH") {
            return None;
        }
        Some(Self::of(&local()?, std::env::current_exe().ok()?.file_name()?))
    }

    pub(super) fn of(local: &Path, program: &OsStr) -> Amds {
        Amds { folder: local.join(AMD), numbers: [program, &program.to_ascii_lowercase()].map(|name| format!("{:08x}", Self::number(name))) }
    }

    /// FNV-1a over the name's UTF-16. (EngineHook has it for the name a program tells AMD's library. For one that tells none it is the name of its file,
    /// without the folder: `34b286d2` in the log above is `tequila.exe`.)
    fn number(program: &OsStr) -> u32 {
        program.encode_wide().flat_map(u16::to_le_bytes).fold(0x811c_9dc5, |n, byte| (n ^ u32::from(byte)).wrapping_mul(0x0100_0193))
    }

    /// When each of them was made. (Without the folder there are none.)
    pub(super) fn made(&self) -> std::io::Result<Vec<SystemTime>> {
        let all = match std::fs::read_dir(&self.folder) {
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            all => all?,
        };
        let mut made = Vec::new();
        for file in all {
            let file = file?;
            let name = file.file_name();
            let first = name.as_encoded_bytes().split(|&b| b == b'.').next().unwrap_or_default();
            if self.numbers.iter().any(|number| first.eq_ignore_ascii_case(number.as_bytes())) {
                made.push(file.metadata()?.created()?);
            }
        }
        Ok(made)
    }
}

/// The time the threads of this process took that the driver compiles on with behind everybody.
pub(super) fn behind() -> Duration {
    let of = |id| {
        // SAFETY: a handle for the one question, closed behind it.
        unsafe {
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let [mut made, mut gone, mut kernel, mut user] = [FILETIME::default(); 4];
            let asked = GetThreadTimes(thread, &mut made, &mut gone, &mut kernel, &mut user);
            let _ = CloseHandle(thread);
            asked.ok()?;
            let hundreds = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            Some(Duration::from_nanos((hundreds(kernel) + hundreds(user)) * 100))
        }
    };
    larp_loader::Thread::others().iter().filter(|t| t.name().starts_with("D3D Background")).filter_map(|t| of(t.id())).sum()
}

fn process_affinity() -> Option<usize> {
    let (mut process, mut system) = (0, 0);
    // SAFETY: a plain question about this process.
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) }.ok()?;
    Some(process)
}

/// Where the driver's threads that compile behind the game are held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    mask: usize,
    /// Only while the world is played. In a loading screen, a menu or before the world they may run anywhere the process may ([`in_play`]).
    in_play: bool,
    why: &'static str,
}

/// Fewer logical processors than these have none to spare for the driver alone.
const ENOUGH: u32 = 12;

/// Unasked, an Intel with two kinds of cores holds them on all of its `slower` ones: Windows puts them on the fast ones as well, beside the threads
/// a frame waits for. A PC with one kind of cores, at least [`ENOUGH`] logical processors and a card of NVIDIA's holds them while the world is played,
/// on the two highest allowed logical processors, which need not share a physical core. Every other PC leaves them to Windows.
/// `LARP_DRIVER_THREADS=in_play` asks for the second wherever there are enough processors, `1` for the same two processors all the time.
fn driver_thread_mask(
    asked: Option<&str>, affinity: impl FnOnce() -> Option<usize>, slower: impl FnOnce(usize) -> Option<usize>, one_kind_and_nvidia: impl FnOnce() -> bool,
) -> Option<Held> {
    let asked = asked.unwrap_or_default().trim();
    let highest = |mask: usize| 1usize << (usize::BITS - 1 - mask.leading_zeros());
    let last_two = |allowed: usize, in_play, why| {
        (allowed.count_ones() >= ENOUGH).then(|| Held { mask: highest(allowed) | highest(allowed & !highest(allowed)), in_play, why })
    };
    if asked.is_empty() || asked.eq_ignore_ascii_case("auto") {
        let allowed = affinity()?;
        if let Some(mask) = slower(allowed) {
            return Some(Held { mask, in_play: false, why: "the slower cores; LARP_DRIVER_THREADS=0 leaves them to Windows" });
        }
        let held = last_two(allowed, true, "while the world is played; LARP_DRIVER_THREADS=0 leaves them to Windows")?;
        return one_kind_and_nvidia().then_some(held);
    }
    if asked.eq_ignore_ascii_case("in_play") {
        return last_two(affinity()?, true, "LARP_DRIVER_THREADS=in_play");
    }
    if !super::rays::enabled(asked) {
        return None;
    }
    last_two(affinity()?, false, "LARP_DRIVER_THREADS=1")
}

fn held_here() -> Option<Held> {
    static HELD: OnceLock<Option<Held>> = OnceLock::new();
    *HELD.get_or_init(|| {
        use crate::engine::placement::{one_kind_of_cores, slower_of_two_kinds};
        let one_kind_and_nvidia = || one_kind_of_cores() && super::is_nvidia() && !super::card::is_uma();
        driver_thread_mask(std::env::var("LARP_DRIVER_THREADS").ok().as_deref(), process_affinity, slower_of_two_kinds, one_kind_and_nvidia)
    })
}

/// The world is played: it has been drawn, and neither a loading screen nor the game's menu is up.
fn in_play() -> bool {
    super::frames::world_drawn() && !tequila_input::on_loading_screen() && !tequila_input::paused()
}

/// The driver's compile threads that were handled, and where they are held now.
#[derive(Default)]
pub(super) struct Aside {
    known: BTreeSet<u32>,
    /// By [`Held::in_play`]: they are on their own processors now.
    confined: bool,
}

impl Aside {
    fn turn(&mut self, held: Held, playing: bool, everywhere: impl FnOnce() -> Option<usize>) -> Option<usize> {
        if !held.in_play {
            return Some(held.mask);
        }
        let changed = self.confined != playing;
        if changed {
            self.confined = playing;
            self.known.clear();
        }
        match (playing, changed) {
            (true, _) => Some(held.mask),
            (false, true) => everywhere(),
            (false, false) => None,
        }
    }
}

pub(super) fn aside(state: &mut Aside) {
    let Some(held) = held_here() else { return };
    let Some(mask) = state.turn(held, in_play(), process_affinity) else { return };
    let new: Vec<u32> =
        larp_loader::Thread::others().iter().filter(|t| t.name().starts_with("D3D Background") && !state.known.contains(&t.id())).map(|t| t.id()).collect();
    let kept = new.iter().filter(|&&id| keep_on(id, mask)).count();
    if kept > 0 {
        let why = held.why;
        static SAID: std::sync::Once = std::sync::Once::new();
        if held.in_play && !state.confined {
            tracing::debug!("PC renderer: {kept} D3D Background threads may use processor mask {mask:#x} again until the world is played ({why})");
        } else if held.in_play {
            SAID.call_once(|| tracing::info!("PC renderer: {kept} D3D Background threads keep to processor mask {mask:#x} ({why})"));
        } else {
            tracing::info!("PC renderer: pinned {kept} D3D Background threads to processor mask {mask:#x} ({why})");
        }
    }
    state.known.extend(new);
}

fn keep_on(id: u32, mask: usize) -> bool {
    // SAFETY: a handle for the one call, closed behind it. (The thread may have ended: then there is none.)
    unsafe {
        let Ok(thread) = OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, false, id) else { return false };
        let done = SetThreadAffinityMask(thread, mask) != 0;
        let _ = CloseHandle(thread);
        done
    }
}

/// Thousandths of a millisecond a second, by the last two looks.
static LATELY: AtomicU64 = AtomicU64::new(0);

/// Looks at how much those threads do. `last`: what the last look left. (It asks Windows for every thread of the process: not in a frame's way.)
pub(super) fn look(last: &mut Option<(Instant, Duration)>) {
    let now = (Instant::now(), behind());
    if let Some((when, was)) = last.replace(now) {
        // (One of them may have ended, and its time with it.)
        LATELY.store((now.1.saturating_sub(was).as_secs_f64() / (now.0 - when).as_secs_f64().max(0.001) * 1e6) as u64, Relaxed);
    }
}

/// How many milliseconds they worked in a second.
pub(super) fn lately() -> f64 {
    LATELY.load(Relaxed) as f64 / 1000.0
}

/// Waits until those threads have nothing more to do. `look` gets the time they have taken, again and again, and says whether to go on waiting.
pub(super) fn quiet(look: &mut dyn FnMut(Duration) -> bool) {
    /// What they do in this time is nothing, if it comes to no more than that.
    const LOOKS: Duration = Duration::from_millis(100);
    const NOTHING: Duration = Duration::from_millis(2);
    /// They are done when they did nothing for so long.
    const DONE: Duration = Duration::from_secs(3);
    let mut last = (behind(), Instant::now());
    while last.1.elapsed() < DONE && look(last.0) {
        std::thread::sleep(LOOKS);
        let now = behind();
        if now > last.0 + NOTHING {
            last = (now, Instant::now());
        }
    }
}

/// What belongs to one program among the driver's own files. (Of the other makers' nobody has looked at that yet.)
fn of_program(name: &str) -> Option<&str> {
    let (stem, extension) = strip_prefix_ascii(name, NVIDIA)?.split_once('.')?;
    (number(stem) && extension.eq_ignore_ascii_case("nvph")).then_some(name)
}

/// Deletes what the driver kept by itself for a program that compiled everything and has ended: `names` as [`files`] said them there. How many
/// bytes that were.
pub(super) fn forget(names: &[String]) -> u64 {
    local().map_or(0, |local| forget_in(&local, names))
}

fn forget_in(local: &Path, names: &[String]) -> u64 {
    let all: BTreeSet<PathBuf> = names.iter().filter_map(|name| of_program(name)).map(|name| local.join(name)).collect();
    let mut bytes = 0;
    for path in all {
        let had = std::fs::metadata(&path).map_or(0, |m| m.len());
        match std::fs::remove_file(&path) {
            Ok(()) => bytes += had,
            Err(why) => tracing::info!("{}: {why}; it stays", path.display()),
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn driver_cache_policy_defaults_to_auto_and_recognizes_overrides() {
        assert_eq!(CachePolicy::parse(None), CachePolicy::Auto);
        for value in ["", "auto", " AUTO ", "unknown", "2"] {
            assert_eq!(CachePolicy::parse(Some(value)), CachePolicy::Auto, "{value:?}");
        }
        for value in ["1", "on", "true", "yes", "keep", " YeS ", "KEEP"] {
            assert_eq!(CachePolicy::parse(Some(value)), CachePolicy::Keep, "{value:?}");
        }
        for value in ["0", "off", "false", "no", "disable", " FaLsE ", "DISABLE"] {
            assert_eq!(CachePolicy::parse(Some(value)), CachePolicy::Disable, "{value:?}");
        }
    }

    #[test]
    fn driver_cache_control_and_cleanup_agree_with_and_without_windows() {
        use CachePolicy::{Auto, Disable, Keep};
        for (policy, windows, expected) in [
            (Auto, false, false),
            (Auto, true, true),
            (Keep, false, false),
            (Keep, true, false),
            (Disable, false, true),
            (Disable, true, true),
        ] {
            assert_eq!(should_disable(policy, windows), expected, "{policy:?}, windows={windows}");
            assert_eq!(should_forget(policy, windows), expected, "{policy:?}, windows={windows}");
        }
    }

    #[test]
    fn auto_needs_a_positive_probe_and_overrides_never_wake_the_driver() {
        use CachePolicy::{Auto, Disable, Keep};
        for result in [Ok(true), Ok(false), Err("independent devices unavailable".into())] {
            let confirmed = result == Ok(true);
            let windows = probe_if(Auto, true, || result);
            assert_eq!(should_disable(Auto, windows), confirmed);
            assert_eq!(should_forget(Auto, windows), confirmed);
        }
        for (policy, enabled) in [(Auto, false), (Keep, false), (Keep, true), (Disable, false), (Disable, true)] {
            let windows = probe_if(policy, enabled, || panic!("unexpected probe for {policy:?}"));
            assert_eq!(should_disable(policy, windows), policy == Disable);
        }
    }

    #[test]
    fn the_probe_wakes_the_driver_only_with_its_own_file_off() {
        use std::cell::RefCell;
        for (result, after) in [(Ok(true), None), (Ok(false), Some("on")), (Err("it compiles nothing".to_owned()), Some("on"))] {
            let events = RefCell::new(Vec::new());
            let own = |on| events.borrow_mut().push(if on { "on" } else { "off" });
            let look = || {
                events.borrow_mut().push("wake");
                result.clone()
            };
            assert_eq!(woken_without_its_own(own, look), result);
            assert_eq!(events.into_inner(), ["off", "wake"].into_iter().chain(after).collect::<Vec<_>>(), "{result:?}");
        }
    }

    #[test]
    fn cache_probe_is_independent_on_the_compilers_adapter_with_the_same_debug_layer() {
        // InitializeFromGlobalState must not race another test enabling the
        // debug layer on the process singleton. Production also probes alone.
        const CHILD: &str = "TEQUILA_TEST_PROBE_DEVICE";
        if std::env::var_os(CHILD).is_none() {
            let name = "render::driver::tests::cache_probe_is_independent_on_the_compilers_adapter_with_the_same_debug_layer";
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--test-threads=2"]).env(CHILD, "1").output().unwrap();
            assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{result:?}");
            return;
        }
        let Some(gpu) = Gpu::get() else { return };
        let probe = probe_device(&gpu.device).expect("independent D3D12 device");
        // SAFETY: plain queries on two live devices.
        assert_eq!(unsafe { probe.GetAdapterLuid() }, unsafe { gpu.device.GetAdapterLuid() });
        assert_ne!(probe.cast::<IUnknown>().unwrap(), gpu.device.cast::<IUnknown>().unwrap());
        assert_eq!(probe.cast::<ID3D12InfoQueue>().is_ok(), gpu.device.cast::<ID3D12InfoQueue>().is_ok());
        wake(&probe).unwrap();
        let _ = Place::among(&files());
        assert_eq!(crate::d3d::tests::complaints(&probe), Vec::<String>::new());
        drop(probe);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn what_the_driver_kept_for_one_program_goes_and_nothing_else() {
        let local = crate::render::compiled::tests::folder("forget");
        let file = |name: &str| {
            let path = local.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, [7; 100]).unwrap();
        };
        let ours = [r"NVIDIA\DXCache\0002a91ab3aa6b95.nvph", r"nViDiA\dxcache\7c2aa91a6a9d96db.NvPh"];
        let redirected = r"larp\dxcache\0002a91ab3aa6b95.nvph";
        let others = [
            r"D3DSCache\c20a976f3ebf293a\6F75932F-7DFC.dxcache-shm",
            r"NVIDIA\DXCache\7c2aa91ab3aa6b95.nvph",
            r"NVIDIA\DXCache\settings.txt",
            r"D3DSCache\61e0fc577efe3f6\A.dxcache",
            r"D3DSCache\loose.txt",
            r"AMD\DxCache\1234.bin",
            r"Else\1234\5.bin",
            redirected,
        ];
        ours.iter().chain(&others).for_each(|f| file(f));
        let mut names: Vec<String> = ours.iter().chain(&others[..1]).map(|n| (*n).to_owned()).collect();
        // (Names that nobody says, and that nothing may come of.)
        names.extend([r"NVIDIA\DXCache\settings.txt", r"NVIDIA\DXCache\..\..\Else\1234", r"D3DSCache\loose.txt", r"D3DSCache\..\Else", ""].map(str::to_owned));
        names.extend([others[5].to_owned(), others[6].to_owned(), r"D3DSCache\ffff\gone.bin".to_owned(), redirected.to_owned()]);
        assert_eq!(forget_in(&local, &names), 200);
        assert!(ours.iter().all(|name| !local.join(name).exists()));
        for name in others {
            assert!(local.join(name).exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn driver_threads_go_to_all_slower_cores_unless_it_is_said_otherwise() {
        const SLOWER: usize = 0xF_F000;
        let held = |asked, slower: Option<usize>| {
            let slower = |allowed| {
                assert_eq!(allowed, 0xF_FFFF);
                slower
            };
            driver_thread_mask(asked, || Some(0xF_FFFF), slower, || false).map(|held| (held.mask, held.in_play))
        };
        for asked in [None, Some(""), Some("  "), Some("auto"), Some(" AUTO ")] {
            assert_eq!(held(asked, Some(SLOWER)), Some((SLOWER, false)), "{asked:?}");
            assert_eq!(held(asked, None), None, "{asked:?}");
            assert_eq!(driver_thread_mask(asked, || None, |_| panic!("no processors to choose from"), || panic!("nor a card")), None, "{asked:?}");
        }
    }

    #[test]
    fn driver_threads_are_left_to_windows_on_request() {
        for asked in ["0", "off", " FaLsE ", "no", "2", "unknown"] {
            let held = driver_thread_mask(Some(asked), || panic!("unexpected affinity query for {asked:?}"), |_| panic!("unexpected look at the cores for {asked:?}"), || panic!("unexpected look at the card for {asked:?}"));
            assert_eq!(held, None, "{asked:?}");
        }
    }

    /// `LARP_DRIVER_THREADS=<value>`, which never looks at the kinds of cores.
    fn pinned(value: &str, allowed: Option<usize>) -> Option<usize> {
        driver_thread_mask(Some(value), || allowed, |_| panic!("unexpected look at the cores for {value:?}"), || panic!("unexpected look at the card for {value:?}")).map(|held| held.mask)
    }

    #[test]
    fn driver_threads_accept_explicit_pinning_overrides() {
        for value in ["1", " 1 ", "on", " TRUE ", "YeS"] {
            assert_eq!(pinned(value, Some(0xffff)), Some(0xc000), "{value:?}");
        }
    }

    #[test]
    fn driver_pinning_needs_twelve_allowed_processors_and_uses_the_highest_two() {
        let pin = |allowed| pinned("1", allowed);
        assert_eq!(pin(None), None);
        for mask in [0, 0xff, 0x07ff, 0x8000_03ff] {
            assert_eq!(pin(Some(mask)), None, "{mask:#x}");
        }
        assert_eq!(pin(Some(0x0fff)), Some(0x0c00));
        assert_eq!(pin(Some(0x8000_07ff)), Some(0x8000_0400));
        assert_eq!(pin(Some(usize::MAX)), Some(3 << (usize::BITS - 2)));
    }

    #[test]
    fn aside_holds_a_background_worker_where_this_pc_wants_it() {
        // Each process caches its choice once. Isolate the environment and use a stand-in for a driver worker.
        const CHILD: &str = "TEQUILA_TEST_DRIVER_AFFINITY";
        let Ok(mode) = std::env::var(CHILD) else {
            let name = "render::driver::tests::aside_holds_a_background_worker_where_this_pc_wants_it";
            for value in [None, Some("0"), Some("1"), Some("in_play")] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child.args(["--exact", name, "--test-threads=2"]).env(CHILD, value.unwrap_or("unset")).env_remove("LARP_DRIVER_THREADS");
                if let Some(value) = value {
                    child.env("LARP_DRIVER_THREADS", value);
                }
                let result = child.output().unwrap();
                assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{value:?}: {result:?}");
            }
            return;
        };
        let Some(allowed) = process_affinity().filter(|&mask| mask != 0) else { return };
        let (tell, id) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::Builder::new().name("D3D Background Thread".into()).spawn(move || {
            // SAFETY: both calls refer to this thread. Restoring the process mask returns the previous mask.
            tell.send(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }).unwrap();
            wait.recv().unwrap();
            unsafe { SetThreadAffinityMask(windows::Win32::System::Threading::GetCurrentThread(), allowed) }
        }).unwrap();
        let id = id.recv().unwrap();
        assert!(keep_on(id, allowed) && !keep_on(0, allowed));
        let mut state = Aside::default();
        aside(&mut state);
        go.send(()).unwrap();
        let expected = match mode.as_str() {
            "1" => pinned("1", Some(allowed)),
            "0" | "in_play" => None,
            _ => crate::engine::placement::slower_of_two_kinds(allowed),
        };
        assert_eq!(thread.join().unwrap(), expected.unwrap_or(allowed));
        assert_eq!(state.known.contains(&id), expected.is_some());
    }

    #[test]
    fn nvidias_driver_is_asked_to_leave_the_programs() {
        let (none, fixed) = (Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK), Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_PROFILING_BY_SYSTEM));
        assert_eq!([None, Some("1"), Some("0"), Some("fixed")].map(|said| left_alone(true, said)), [none, None, none, fixed]);
        assert_eq!([None, Some("1"), Some(" Off "), Some("fixed")].map(|said| left_alone(false, said)), [None, None, none, None]);
        // Whatever Windows says to it, the device goes on.
        let Some(gpu) = Gpu::get() else { return };
        leaves_programs(&gpu.device, crate::render::driver_profile::NVIDIA);
        assert_eq!(learnt_nothing(&gpu.device), Ok(()));
    }

    #[test]
    fn what_the_driver_learnt_may_be_thrown_away() {
        let Some(gpu) = Gpu::get() else { return };
        // (Without Windows' developer mode. To keep it from learning at all would take that.)
        assert_eq!(learnt_nothing(&gpu.device), Ok(()));
    }

    #[test]
    fn windows_file_is_the_same_until_somebody_deletes_it() {
        let local = crate::render::compiled::tests::folder("place");
        let folder = local.join(r"D3DSCache\5b2c7ac7e4c6900b");
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, bytes: usize| std::fs::write(folder.join(name), vec![1; bytes]).unwrap();
        let names = [r"NVIDIA\DXCache\0002a91a6a9d96db.nvph", r"d3dscache\5b2c7ac7e4c6900b\6F75_VEN_10DE&DEV_2F04.dxcache-shm"].map(str::to_owned);
        assert_eq!(Place::among_in(&local, &names), None, "nothing is in it");
        file("F4EB.dxcache", 4000);
        assert_eq!(Place::among_in(&local, &names), None, "the other one");
        let card = "6F75_ven_10DE&DEV_2F04.DxCache";
        file(card, 1000);
        file("6F75_VEN_10DE&DEV_2F04.dxcache-wal", 5000);
        let place = Place::among_in(&local, &names).unwrap();
        assert_eq!(Place::among_in(&local, &[names[1].to_ascii_uppercase()]).unwrap().bytes, 1000);
        assert_eq!((&*place.name, place.bytes), ("5b2c7ac7e4c6900b", 1000));
        assert!(place.is_in(&local));
        file(card, 1200);
        assert!(place.is_in(&local), "it grew");
        file(card, 900);
        assert!(!place.is_in(&local));
        // (Made anew, Windows gives it the time of the one before if that is only just gone.)
        let other = Place { made: place.made - 1, bytes: 900, ..place.clone() };
        assert!(!other.is_in(&local) && Place { bytes: 900, ..place.clone() }.is_in(&local));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!place.is_in(&local));
        // (Names nobody says, which nothing may come of.)
        for name in [r"D3DSCache\..\Else", r"D3DSCache\loose.txt", ""] {
            assert_eq!(Place::among_in(&local, &[name.to_owned()]), None);
        }
        assert!(!Place { name: "..".into(), made: 0, bytes: 0 }.is_in(&local));
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn amds_files_are_known_by_the_programs_name_and_only_looked_at() {
        let number = |name: &str| format!("{:08x}", Amds::number(OsStr::new(name)));
        assert_eq!(number("tequila.exe"), "34b286d2", "an RX 7600's, from a player's log");
        assert_eq!(number("EngineHook"), "565e3a98", "EngineHook's own");
        let local = crate::render::compiled::tests::folder("amds");
        let _ = std::fs::remove_dir_all(&local);
        let (folder, amds) = (local.join(AMD), Amds::of(&local, OsStr::new("Tequila.exe")));
        assert_eq!(amds.made().unwrap(), [], "no such folder, as on every other card");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(amds.made().unwrap(), []);
        let other = number("Tequila.exe");
        let ours = [
            "34b286d2.baa89345.71efbc0e.f38ae44d.0.parc".to_owned(), "34B286D2.baa89345.a4a986a3.f38ae44d.1.PARC".to_owned(),
            format!("{other}.baa89345.71efbc0e.f38ae44d.0.parc"),
        ];
        let others = ["565e3a98.a.0.parc", "34b286d20.a.0.parc", "a.34b286d2.0.parc", "settings"].map(str::to_owned);
        ours.iter().chain(&others).for_each(|name| std::fs::write(folder.join(name), name).unwrap());
        assert_eq!(amds.made().unwrap().len(), ours.len());
        assert_eq!(Amds::of(&local, OsStr::new("darner.exe")).made().unwrap(), []);
        for name in ours.iter().chain(&others) {
            assert_eq!(std::fs::read(folder.join(name)).unwrap(), name.as_bytes());
        }
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 7);
        // Something else in the folder's place: that says nothing of the files.
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(local.join(r"AMD\DxcCache"), "no folder").unwrap();
        assert!(amds.made().is_err());
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[test]
    fn amds_files_are_asked_for_on_amds_cards_alone_and_not_with_the_switch_off() {
        use crate::render::card::{Radeon, TEST_RADEON};
        // The environment is this test's alone in a process of its own.
        const CHILD: &str = "TEQUILA_TEST_DRIVER_EPOCH";
        const SWITCH: &str = "LARP_PC_DRIVER_EPOCH";
        if std::env::var_os(CHILD).is_none() {
            let name = "render::driver::tests::amds_files_are_asked_for_on_amds_cards_alone_and_not_with_the_switch_off";
            for value in [None, Some("1"), Some("0"), Some("off")] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child.args(["--exact", name, "--test-threads=1"]).env(CHILD, "1").env_remove(SWITCH);
                if let Some(value) = value {
                    child.env(SWITCH, value);
                }
                let result = child.output().unwrap();
                assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{value:?}: {result:?}");
            }
            return;
        }
        let on = !std::env::var(SWITCH).is_ok_and(|v| ["0", "off"].contains(&&*v));
        assert!(Amds::here().is_none(), "no card, or another maker's");
        TEST_RADEON.set(Some(Radeon::Later));
        assert_eq!(Amds::here().is_some(), on);
        TEST_RADEON.set(None);
    }

    #[test]
    fn only_files_of_shaders_are_named() {
        let at = |rest: &str| format!(r"\Device\HarddiskVolume3\Users\Somebody\AppData\Local\{rest}");
        assert_eq!(of_shaders(&at(r"NVIDIA\DXCache\0002a91ab9e2d87c.nvph")), Some(r"NVIDIA\DXCache\0002a91ab9e2d87c.nvph"));
        assert_eq!(of_shaders(&at(r"D3DSCache\61e0fc577efe3f6\A.dxcache-shm")), Some(r"D3DSCache\61e0fc577efe3f6\A.dxcache-shm"));
        assert_eq!(of_shaders(r"C:\Users\Renée\appdata\local\d3dscache\abc\A.DXCACHE"), Some(r"d3dscache\abc\A.DXCACHE"));
        for rest in [r"nViDiA\dxCACHE\a.NVPH", r"amd\dxcache\a", r"AMD\DXCCACHE\a", r"intel\shadercache\a"] {
            assert_eq!(of_shaders(&at(rest)), Some(rest));
        }
        for other in [at(r"NVIDIA\Other\a.bin"), at("game.pack"), r"\Device\HarddiskVolume2\NVIDIA\DXCache\a.nvph".to_owned(), String::new()] {
            assert_eq!(of_shaders(&other), None, "{other}");
        }
    }

    #[test]
    fn redirected_driver_cache_is_only_reported() {
        let standard = r"nVIDIA\DxCache\01aB.NVPH";
        assert_eq!(of_program(standard), Some(standard));
        for name in [r"larp\dxcache\01aB.nvph", r"LARP\DXCache\01aB.NVPH"] {
            assert_eq!(of_shaders(&format!(r"C:\Users\Somebody\AppData\Local\{name}")), Some(name));
            assert_eq!(of_program(name), None);
        }
        for name in [r"NVIDIA\DXCache\..\..\larp\dxcache\01aB.nvph", r"NVIDIA\DXCache\01aB.nvph.bak", r"NVIDIA\DXCache\xyz.nvph"] {
            assert_eq!(of_program(name), None, "{name}");
        }
    }

    /// A new number is new to the driver; a known one is not compiled again.
    #[test]
    fn the_driver_compiles_what_it_is_woken_with() {
        let Some(gpu) = Gpu::get() else { return };
        let first = wake(&gpu.device).expect("a pipeline");
        let number = now();
        let took = [number, number, number, number ^ 1, number ^ 2].map(|n| compile(&gpu.device, n).expect("a pipeline").as_secs_f64() * 1000.0);
        println!("woken in {:.1} ms; then a new number, twice the same, two new: {took:.2?} ms", first.as_secs_f64() * 1000.0);
        println!("kept in {:?}: {:?}", files(), Place::among(&files()));
        let mut looks = 0;
        quiet(&mut |_| {
            looks += 1;
            true
        });
        println!("its own threads took {:?} until now; {looks} looks", behind());
        assert!(looks > 5);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
