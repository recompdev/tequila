//! CPU profiles (experimental): preset Subrender Workers / Async Compute pairs
//! picked for a CPU family. "custom" keeps the manual settings untouched.
//!
//! Both values are runtime-only in the engine's pipeline manifest
//! (`LARP_SUBRENDER_WORKERS`, `LARP_ASYNC_COMPUTE`), so switching profiles
//! never invalidates the pipeline or shader caches.

use serde::Serialize;

/// Provisional values, still being tuned with tester feedback. This is the
/// only place to edit them. `workers: 0` means the engine's own Auto.
/// Rule: more than 5 workers needs Async Compute Off (1 + workers x 2 must fit
/// in the title's 12 context slots, see `config::review_workers`).
pub const PROFILES: &[Profile] = &[
    // The engine's Auto: it picks 8 or 5 from the processors it keeps the game
    // on, which on a dual-CCD X3D are fewer than the CPU has.
    // On fewer than [`EIGHT_WORKER_THREADS`] threads: the Safe pair ([`Profile::on`]).
    Profile { id: "x3d", label: "AMD X3D", workers: 0, async_compute: false },
    // On fewer than [`EIGHT_WORKER_THREADS`] threads: the Safe pair ([`Profile::on`]).
    // Measured in a busy city street, same build and save, on an i5-14600KF
    // (20 threads): 31.5 and 31.8 base FPS with 5 workers and Async Compute On,
    // 36.4 twice with 8 and Off; the graphics card waited for work 26 % of a
    // frame, then 12 %. A Core Ultra 9 275HX (24 threads) gained 3-4 FPS too.
    Profile { id: "hybrid", label: "Intel P+E cores", workers: 8, async_compute: false },
    SAFE,
];

const SAFE: Profile = Profile { id: "safe", label: "Safe", workers: 5, async_compute: true };

/// The threads from which a CPU can get 8 workers: the engine's own limit
/// for them (`default_workers` in `apps/larp/src/subrender.rs`).
pub const EIGHT_WORKER_THREADS: usize = 16;

/// The profile 0.4.3 to 0.5.2 had for hybrids of 24 threads and more. Its
/// values are what `hybrid` gives those CPUs now, so a saved one becomes it.
pub const RETIRED_HYBRID_LARGE: &str = "hybrid_large";

/// What Auto falls back to on a CPU that is neither hybrid nor X3D: the 0.4
/// defaults (engine-chosen worker count, async compute left on).
pub const AUTO_OTHER: Values = Values { workers: 0, async_compute: true };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: &'static str,
    pub label: &'static str,
    pub workers: u8,
    pub async_compute: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Values {
    pub workers: u8,
    pub async_compute: bool,
}

impl Profile {
    fn values(&self) -> Values {
        Values { workers: self.workers, async_compute: self.async_compute }
    }

    /// The profile with the values it has on `cpu`: a hybrid or X3D with too
    /// few threads to feed 8 workers keeps the game's own 5.
    fn on(self, cpu: &CpuInfo) -> Self {
        if matches!(self.id, "hybrid" | "x3d") && cpu.logical_cores < EIGHT_WORKER_THREADS {
            return Self { workers: SAFE.workers, async_compute: SAFE.async_compute, ..self };
        }
        self
    }
}

/// Every profile, with the values it has on `cpu`.
pub fn profiles(cpu: &CpuInfo) -> Vec<Profile> {
    PROFILES.iter().map(|p| p.on(cpu)).collect()
}

pub fn profile(id: &str, cpu: &CpuInfo) -> Option<Profile> {
    PROFILES.iter().find(|p| p.id == id).map(|p| p.on(cpu))
}

pub fn is_known(id: &str) -> bool {
    matches!(id, "auto" | "custom") || PROFILES.iter().any(|p| p.id == id)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub name: Option<String>,
    /// More than one core efficiency class (Intel P+E). `None` when unknown.
    pub hybrid: Option<bool>,
    pub x3d: bool,
    pub logical_cores: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoChoice {
    /// The profile Auto picked, or `None` for the 0.4 defaults.
    pub profile: Option<&'static str>,
    pub values: Values,
    /// One plain English sentence: what was detected and why.
    pub reason: String,
}

/// What Auto resolves to on this CPU. X3D wins over hybrid (no X3D part is
/// hybrid today, but the cache matters more for the worker count).
pub fn auto_choice(cpu: &CpuInfo) -> AutoChoice {
    let name = cpu.name.as_deref().unwrap_or("an unidentified CPU");
    let threads = cpu.logical_cores;
    let pick = |id: &'static str, why: String| {
        let p = profile(id, cpu).expect("profile table entry");
        AutoChoice {
            profile: Some(id),
            values: p.values(),
            reason: format!("{why} Auto uses the {} values: {}.", p.label, describe(p.values())),
        }
    };
    if cpu.x3d {
        return pick(
            "x3d",
            format!("Detected {name} ({threads} threads) with AMD 3D V-Cache."),
        );
    }
    if cpu.hybrid == Some(true) {
        return pick(
            "hybrid",
            format!("Detected {name} ({threads} threads) with performance and efficiency cores."),
        );
    }
    let what = match cpu.hybrid {
        Some(false) => "no efficiency cores and no 3D V-Cache",
        _ => "no 3D V-Cache (core layout unknown)",
    };
    AutoChoice {
        profile: None,
        values: AUTO_OTHER,
        reason: format!(
            "Detected {name} ({threads} threads), {what}. Auto keeps the standard values: {}.",
            describe(AUTO_OTHER)
        ),
    }
}

/// The worker count and async compute that reach the engine. `None` for
/// "custom" (and unknown ids): the manual settings apply.
pub fn resolve(id: &str, cpu: &CpuInfo) -> Option<Values> {
    match id {
        "auto" => Some(auto_choice(cpu).values),
        other => profile(other, cpu).map(|p| p.values()),
    }
}

/// Adjusts a resolved CPU profile for the GPU vendor.
///
/// On discrete non-AMD GPUs, `engine/beside.rs` dynamically lends the
/// remaining async compute contexts alongside 8 recording workers (and enables
/// 4-way lighting split), so keeping async compute enabled improves both CPU-bound
/// and 4K GPU-bound frame times. AMD GPUs stay off until RDNA async-compute water
/// flicker is fully resolved.
pub fn for_card(values: Values, amd_gpu: bool) -> Values {
    if !amd_gpu && values.workers > 5 {
        Values { workers: values.workers, async_compute: true }
    } else {
        values
    }
}

pub fn describe(values: Values) -> String {
    let workers = match values.workers {
        0 => "Auto Subrender Workers".to_owned(),
        n => format!("{n} Subrender Workers"),
    };
    let async_compute = if values.async_compute { "On" } else { "Off" };
    format!("{workers}, Async Compute {async_compute}")
}

fn is_x3d(name: &str) -> bool {
    name.to_ascii_uppercase().contains("X3D")
}

/// The Ryzen X3D models that have two threads to a core. A model that is not listed gets no notice.
const X3D_WITH_SMT: &[&str] = &[
    "5500X3D", "5600X3D", "5700X3D", "5800X3D", "7500X3D", "7600X3D", "7800X3D", "7900X3D", "7945HX3D", "7950X3D",
    "9800X3D", "9850X3D", "9900X3D", "9950X3D", "9955HX3D",
];

/// What Windows says of the whole processor, whatever this process may use of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Threads {
    pub cores: usize,
    pub logical: usize,
}

/// Whether to say that SMT may be off: an X3D that has it shows one thread to every core. In a virtual machine (`guest`)
/// the count is the machine's setting, not the processor's.
fn smt_off(name: Option<&str>, threads: Option<Threads>, guest: bool) -> Option<Threads> {
    let known = |word: &str| X3D_WITH_SMT.iter().any(|model| word.eq_ignore_ascii_case(model));
    let has_smt = name?.split_whitespace().any(known);
    threads.filter(|t| has_smt && !guest && t.cores > 1 && t.logical == t.cores)
}

/// The cores and threads for the launcher's notice, `None` where there is nothing to say.
pub fn smt_tip(cpu: &CpuInfo) -> Option<Threads> {
    smt_off(cpu.name.as_deref(), threads_of(&cores()), guest())
}

/// Whether Windows runs in a virtual machine. The hypervisor bit alone does not say so: with Hyper-V or memory integrity on,
/// the PC's own Windows runs on Microsoft's hypervisor too, as the partition that may create others.
#[cfg(target_arch = "x86_64")]
fn guest() -> bool {
    use std::arch::x86_64::__cpuid;
    // Leaves 0x40000000 and up are only read where the processor says that a hypervisor answers them.
    if __cpuid(1).ecx & 1 << 31 == 0 {
        return false;
    }
    let first = __cpuid(0x4000_0000);
    let vendor = [first.ebx, first.ecx, first.edx].map(u32::to_le_bytes).concat();
    is_guest(&vendor, if first.eax >= 0x4000_0003 { __cpuid(0x4000_0003).ebx } else { 0 })
}

#[cfg(not(target_arch = "x86_64"))]
fn guest() -> bool {
    false
}

/// `rights`: EBX of leaf 0x40000003, whose lowest bit is `CreatePartitions`.
fn is_guest(vendor: &[u8], rights: u32) -> bool {
    vendor != b"Microsoft Hv" || rights & 1 == 0
}

/// CPU brand string from CPUID leaves 0x80000002..=0x80000004.
#[cfg(target_arch = "x86_64")]
fn cpu_name() -> Option<String> {
    use std::arch::x86_64::__cpuid;
    // CPUID is always available on x86_64; the extended leaf range is checked
    // before reading the brand string leaves.
    let max = __cpuid(0x8000_0000).eax;
    if max < 0x8000_0004 {
        return None;
    }
    let mut bytes = Vec::with_capacity(48);
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        let r = __cpuid(leaf);
        for reg in [r.eax, r.ebx, r.ecx, r.edx] {
            bytes.extend_from_slice(&reg.to_le_bytes());
        }
    }
    let name = String::from_utf8_lossy(&bytes);
    let name = name.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(name)
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu_name() -> Option<String> {
    None
}

/// Hybrid when the processor cores report more than one efficiency class.
fn hybrid(cores: &[Core]) -> Option<bool> {
    let first = cores.first()?;
    Some(cores.iter().any(|core| core.class != first.class))
}

fn threads_of(cores: &[Core]) -> Option<Threads> {
    (!cores.is_empty()).then(|| Threads { cores: cores.len(), logical: cores.iter().map(|core| core.threads).sum() })
}

/// A physical core: its efficiency class and its logical processors.
#[derive(Clone, Copy)]
struct Core {
    class: u8,
    threads: usize,
}

/// Every core Windows has. Empty when it cannot be asked.
#[cfg(windows)]
fn cores() -> Vec<Core> {
    read_cores().unwrap_or_default()
}

#[cfg(windows)]
fn read_cores() -> Option<Vec<Core>> {
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut length = 0u32;
    // First call only reports the needed size.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut length) };
    if length == 0 {
        return None;
    }
    // u64 storage keeps the records aligned.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    let base = buffer.as_mut_ptr().cast::<u8>();
    // SAFETY: the buffer holds `length` writable bytes.
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(base.cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()),
            &mut length,
        )
    }
    .ok()?;
    let mut cores = Vec::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<u32>() * 2 <= length as usize {
        // SAFETY: each record starts inside the filled range and carries its
        // own size; RelationProcessorCore records hold PROCESSOR_RELATIONSHIP.
        let record = unsafe { &*base.add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() };
        if record.Size == 0 {
            break;
        }
        if record.Relationship == RelationProcessorCore {
            // SAFETY: as above. A core is in one processor group, so it has one mask.
            let core = unsafe { &record.Anonymous.Processor };
            cores.push(Core { class: core.EfficiencyClass, threads: core.GroupMask[0].Mask.count_ones() as usize });
        }
        offset += record.Size as usize;
    }
    Some(cores)
}

#[cfg(not(windows))]
fn cores() -> Vec<Core> {
    Vec::new()
}

pub fn detect() -> CpuInfo {
    let name = cpu_name();
    CpuInfo {
        x3d: name.as_deref().is_some_and(is_x3d),
        name,
        hybrid: hybrid(&cores()),
        logical_cores: std::thread::available_parallelism().map_or(1, usize::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(name: &str, hybrid: Option<bool>, threads: usize) -> CpuInfo {
        CpuInfo { name: Some(name.into()), hybrid, x3d: is_x3d(name), logical_cores: threads }
    }

    #[test]
    fn native_non_amd_keeps_async_compute_on_for_8_worker_profiles() {
        let eight_off = Values { workers: 8, async_compute: false };
        assert_eq!(for_card(eight_off, false), Values { workers: 8, async_compute: true });
        assert_eq!(for_card(eight_off, true), eight_off);
        assert_eq!(for_card(SAFE.values(), false), SAFE.values());
    }

    #[test]
    fn table_respects_the_async_compute_slot_rule() {
        for p in PROFILES {
            assert!(matches!(p.workers, 0 | 5..=8), "{}", p.id);
            assert!(p.workers <= 5 || !p.async_compute, "{}: >5 workers need async off", p.id);
        }
        assert!(AUTO_OTHER.workers <= 5 || !AUTO_OTHER.async_compute);
    }

    #[test]
    fn provisional_values() {
        assert_eq!(resolve("x3d", &CpuInfo::default()), Some(Values { workers: 5, async_compute: true }));
        assert_eq!(resolve("hybrid", &CpuInfo::default()), Some(Values { workers: 5, async_compute: true }));
        assert_eq!(resolve("safe", &CpuInfo::default()), Some(Values { workers: 5, async_compute: true }));
        assert_eq!(resolve("custom", &CpuInfo::default()), None);
        assert_eq!(resolve("bogus", &CpuInfo::default()), None);
    }

    #[test]
    fn auto_picks_by_cpu_family() {
        let intel = cpu("14th Gen Intel(R) Core(TM) i5-14600KF", Some(true), 20);
        let choice = auto_choice(&intel);
        assert_eq!(choice.profile, Some("hybrid"));
        assert_eq!(choice.values, Values { workers: 8, async_compute: false });
        assert!(choice.reason.contains("efficiency cores"), "{}", choice.reason);
        assert!(choice.reason.contains("8 Subrender Workers, Async Compute Off"), "{}", choice.reason);

        let x3d = cpu("AMD Ryzen 7 7800X3D 8-Core Processor", Some(false), 16);
        assert_eq!(auto_choice(&x3d).profile, Some("x3d"));
        assert_eq!(resolve("auto", &x3d), Some(Values { workers: 0, async_compute: false }));

        let plain = cpu("AMD Ryzen 7 5800X 8-Core Processor", Some(false), 16);
        assert_eq!(auto_choice(&plain).profile, None);
        assert_eq!(resolve("auto", &plain), Some(AUTO_OTHER));

        assert_eq!(auto_choice(&CpuInfo::default()).values, AUTO_OTHER);
    }

    #[test]
    fn a_hybrid_gets_8_workers_from_the_threads_the_engine_asks_for() {
        let eight = Values { workers: 8, async_compute: false };
        let five = Values { workers: 5, async_compute: true };
        for (threads, want) in [(8, five), (12, five), (15, five), (16, eight), (20, eight), (24, eight), (32, eight)] {
            let info = cpu("Intel P+E", Some(true), threads);
            let choice = auto_choice(&info);
            assert_eq!((choice.profile, choice.values), (Some("hybrid"), want), "{threads}");
            // Chosen by hand it is the same, and the launcher shows what applies here.
            assert_eq!(resolve("hybrid", &info), Some(want), "{threads}");
            let shown = profiles(&info).into_iter().find(|p| p.id == "hybrid").unwrap();
            assert_eq!(shown.values(), want, "{threads}");
        }
        // The threads alone do not make a hybrid of a CPU, nor change another profile.
        for layout in [None, Some(false)] {
            assert_eq!(auto_choice(&cpu("Other", layout, 32)).profile, None);
        }
        assert_eq!(auto_choice(&cpu("AMD X3D", Some(true), 32)).profile, Some("x3d"));
        assert_eq!(resolve("safe", &cpu("Intel P+E", Some(true), 32)), Some(five));
    }

    #[test]
    fn an_x3d_leaves_the_worker_count_to_the_engine_from_16_threads() {
        let auto = Values { workers: 0, async_compute: false };
        let five = Values { workers: 5, async_compute: true };
        // 8 and 12: 7800X3D with SMT off, six-core parts. 24: 7900X3D. 32: 7950X3D.
        for (threads, want) in [(8, five), (12, five), (15, five), (16, auto), (24, auto), (32, auto)] {
            let info = cpu("AMD X3D", Some(false), threads);
            let choice = auto_choice(&info);
            assert_eq!((choice.profile, choice.values), (Some("x3d"), want), "{threads}");
            assert_eq!(resolve("x3d", &info), Some(want), "{threads}");
            let shown = profiles(&info).into_iter().find(|p| p.id == "x3d").unwrap();
            assert_eq!(shown.values(), want, "{threads}");
        }
        let reason = auto_choice(&cpu("AMD X3D", Some(false), 16)).reason;
        assert!(reason.contains("Auto Subrender Workers, Async Compute Off"), "{reason}");
    }

    #[test]
    fn an_x3d_with_one_thread_to_a_core_may_have_smt_off() {
        let off = |name: &str, cores, logical, guest| smt_off(Some(name), Some(Threads { cores, logical }), guest);
        let x3d = "AMD Ryzen 7 7800X3D 8-Core Processor";
        assert_eq!(off(x3d, 8, 8, false), Some(Threads { cores: 8, logical: 8 }));
        assert_eq!(off("AMD Ryzen 9 9950X3D 16-Core Processor", 16, 16, false), Some(Threads { cores: 16, logical: 16 }));
        for model in X3D_WITH_SMT {
            assert!(is_x3d(model) && off(&format!("AMD Ryzen 7 {model} 8-Core Processor"), 8, 8, false).is_some(), "{model}");
        }
        // SMT on, also where Windows is told to use only some of the threads.
        assert_eq!(off(x3d, 8, 16, false), None);
        assert_eq!(off(x3d, 4, 8, false), None);
        assert_eq!(off(x3d, 5, 9, false), None);
        // One processor alone says nothing, and a virtual machine has the threads it was given.
        assert_eq!(off(x3d, 1, 1, false), None);
        assert_eq!(off(x3d, 8, 8, true), None);
        // Without SMT from the factory, not an X3D, or a model nobody listed.
        for name in ["AMD Ryzen 5 7500F 6-Core Processor", "AMD Ryzen 5 3500X 6-Core Processor", "Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz", "AMD Ryzen 7 1234X3D"] {
            assert_eq!(off(name, 6, 6, false), None, "{name}");
        }
        assert_eq!(smt_off(None, Some(Threads { cores: 8, logical: 8 }), false), None);
        assert_eq!(smt_off(Some(x3d), None, false), None);
    }

    #[test]
    fn the_pcs_own_windows_on_hyper_v_is_not_a_virtual_machine() {
        assert!(!is_guest(b"Microsoft Hv", 0x2bb9ff), "memory integrity or Hyper-V on");
        assert!(is_guest(b"Microsoft Hv", 0x2bb9fe));
        assert!(is_guest(b"VMwareVMware", 0x1) && is_guest(b"KVMKVMKVM\0\0\0", 0));
    }

    #[test]
    fn cores_are_counted_with_their_threads_and_classes() {
        let core = |class, threads| Core { class, threads };
        assert_eq!(threads_of(&[core(0, 2); 8]), Some(Threads { cores: 8, logical: 16 }));
        assert_eq!(threads_of(&[core(0, 1); 8]), Some(Threads { cores: 8, logical: 8 }));
        assert_eq!((threads_of(&[]), hybrid(&[])), (None, None));
        assert_eq!(hybrid(&[core(0, 2); 8]), Some(false));
        assert_eq!(hybrid(&[core(1, 2), core(1, 2), core(0, 1)]), Some(true));
    }

    #[test]
    fn known_ids() {
        for id in ["auto", "x3d", "hybrid", "safe", "custom"] {
            assert!(is_known(id), "{id}");
        }
        // A saved one is moved to `hybrid` before it is checked (`Config::load`).
        assert!(!is_known(RETIRED_HYBRID_LARGE));
        assert!(!is_known("turbo"));
    }

    #[test]
    fn detection_does_not_panic() {
        let info = detect();
        assert!(info.logical_cores >= 1);
        #[cfg(windows)]
        {
            let threads = threads_of(&cores()).expect("Windows names its cores");
            assert!(threads.cores >= 1 && threads.logical >= threads.cores.max(info.logical_cores), "{threads:?}");
            println!("{info:?} {threads:?} guest={} tip={:?}", guest(), smt_tip(&info));
        }
    }
}
