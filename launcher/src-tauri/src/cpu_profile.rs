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
    Profile { id: "x3d", label: "AMD X3D", workers: 8, async_compute: false },
    // On fewer than [`HYBRID_EIGHT_THREADS`] threads: the Safe pair ([`Profile::on`]).
    // Measured in a busy city street, same build and save, on an i5-14600KF
    // (20 threads): 31.5 and 31.8 base FPS with 5 workers and Async Compute On,
    // 36.4 twice with 8 and Off; the graphics card waited for work 26 % of a
    // frame, then 12 %. A Core Ultra 9 275HX (24 threads) gained 3-4 FPS too.
    Profile { id: "hybrid", label: "Intel P+E cores", workers: 8, async_compute: false },
    SAFE,
];

const SAFE: Profile = Profile { id: "safe", label: "Safe", workers: 5, async_compute: true };

/// The threads from which a hybrid CPU gets 8 workers: the engine's own limit
/// for them (`default_workers` in `apps/larp/src/subrender.rs`).
pub const HYBRID_EIGHT_THREADS: usize = 16;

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

    /// The profile with the values it has on `cpu`: a hybrid with too few
    /// threads to feed 8 workers keeps the game's own 5.
    fn on(self, cpu: &CpuInfo) -> Self {
        if self.id == "hybrid" && cpu.logical_cores < HYBRID_EIGHT_THREADS {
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
#[cfg(windows)]
fn hybrid() -> Option<bool> {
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
    let mut classes = std::collections::BTreeSet::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<u32>() * 2 <= length as usize {
        // SAFETY: each record starts inside the filled range and carries its
        // own size; RelationProcessorCore records hold PROCESSOR_RELATIONSHIP.
        let record = unsafe { &*base.add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() };
        if record.Size == 0 {
            break;
        }
        if record.Relationship == RelationProcessorCore {
            classes.insert(unsafe { record.Anonymous.Processor.EfficiencyClass });
        }
        offset += record.Size as usize;
    }
    (!classes.is_empty()).then(|| classes.len() > 1)
}

#[cfg(target_os = "linux")]
fn hybrid() -> Option<bool> {
    crate::platform::linux::cpu_hybrid()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn hybrid() -> Option<bool> {
    None
}

pub fn detect() -> CpuInfo {
    let name = cpu_name();
    CpuInfo {
        x3d: name.as_deref().is_some_and(is_x3d),
        name,
        hybrid: hybrid(),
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
    fn table_respects_the_async_compute_slot_rule() {
        for p in PROFILES {
            assert!(matches!(p.workers, 0 | 5..=8), "{}", p.id);
            assert!(p.workers <= 5 || !p.async_compute, "{}: >5 workers need async off", p.id);
        }
        assert!(AUTO_OTHER.workers <= 5 || !AUTO_OTHER.async_compute);
    }

    #[test]
    fn provisional_values() {
        assert_eq!(resolve("x3d", &CpuInfo::default()), Some(Values { workers: 8, async_compute: false }));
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
        assert_eq!(resolve("auto", &x3d), Some(Values { workers: 8, async_compute: false }));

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
        assert_eq!(resolve("x3d", &cpu("AMD X3D", Some(false), 12)), Some(eight));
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
    }
}
