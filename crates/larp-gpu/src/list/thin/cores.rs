//! Which kind of core a translating thread runs on, for hybrid hosts (Intel
//! P-cores and E-cores): where the threads that translate lists are placed
//! (`LARP_THIN_CORES`) and whether a submitter takes over a list a thread
//! of ours translates on a slower core (`LARP_THIN_TAKEOVER`).
//!
//! The host describes its cores with `GetLogicalProcessorInformationEx`
//! (`RelationProcessorCore`): each core's efficiency class and processors.
//! A host with more than one class is hybrid; its fast processors are those
//! of the highest class. Hosts with processors in more than one group are
//! taken as not hybrid (nothing changes there).

use std::sync::OnceLock;

/// Group 0's logical processors by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Classes {
    /// Processors of the fastest efficiency class.
    pub(super) fast: u64,
    /// Every described processor.
    pub(super) all: u64,
}

impl Classes {
    /// Cores of more than one efficiency class.
    pub(super) fn hybrid(&self) -> bool {
        self.fast != 0 && self.fast != self.all
    }

    /// `processor` is one of a hybrid host's slower processors.
    pub(super) fn is_slow(&self, processor: u32) -> bool {
        processor < 64
            && self.hybrid()
            && self.all >> processor & 1 == 1
            && self.fast >> processor & 1 == 0
    }
}

fn le(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n]
        .iter()
        .rev()
        .fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// `RelationProcessorCore`.
const CORE: u64 = 0;

/// Reads `GetLogicalProcessorInformationEx(RelationProcessorCore)`'s
/// entries. `None` for a malformed buffer or a core outside group 0.
pub(super) fn parse(bytes: &[u8]) -> Option<Classes> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class at 9, 20 reserved
    /// bytes, the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut cores: Vec<(u8, u64)> = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = le(bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if le(bytes, at, 4) == CORE {
            let entry = &bytes[at..at + size];
            if size < ENTRY || le(entry, 30, 2) != 1 || le(entry, 40, 2) != 0 {
                return None;
            }
            cores.push((entry[9], le(entry, 32, 8)));
        }
        at += size;
    }
    let fastest = cores.iter().map(|c| c.0).max()?;
    Some(
        cores
            .iter()
            .fold(Classes::default(), |c, &(class, mask)| Classes {
                fast: if class == fastest {
                    c.fast | mask
                } else {
                    c.fast
                },
                all: c.all | mask,
            }),
    )
}

#[cfg(windows)]
fn described() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
    };
    let mut len = 0u32;
    // SAFETY: a size query; nothing is written with a null buffer.
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len)
    };
    if len == 0 {
        return None;
    }
    // (8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `words` holds `len` bytes.
    if unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, words.as_mut_ptr().cast(), &mut len)
    } == 0
    {
        return None;
    }
    Some(
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .take(len as usize)
            .collect(),
    )
}

#[cfg(not(windows))]
fn described() -> Option<Vec<u8>> {
    None
}

/// The host's processors by kind, read once (`None`: not described).
pub(super) fn classes() -> Option<Classes> {
    static CLASSES: OnceLock<Option<Classes>> = OnceLock::new();
    *CLASSES.get_or_init(|| described().as_deref().and_then(parse))
}

/// The calling thread runs on one of a hybrid host's slower processors now.
pub(super) fn on_slow_core() -> bool {
    let Some(classes) = classes().filter(Classes::hybrid) else {
        return false;
    };
    #[cfg(windows)]
    {
        // SAFETY: a plain query of the calling thread.
        let processor =
            unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessorNumber() };
        classes.is_slow(processor)
    }
    #[cfg(not(windows))]
    {
        let _ = classes;
        false
    }
}

/// Where the threads that translate lists run (`LARP_THIN_CORES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CoresMode {
    /// `all` / `0` / `off`: every processor of the process.
    All,
    /// `fast` / `1` / `pcores`: beside the title's threads, on the better
    /// cores the placement binds them to.
    Fast,
    /// `auto` (default): [`Self::Fast`] on a hybrid host whose bound pool of
    /// fast processors has at least [`AUTO_FAST_THREADS`], else [`Self::All`].
    Auto,
}

/// Bound fast processors from which `auto` keeps the translators on them:
/// at least 24 P-threads (12+ P-cores with HT). On 8P+8E (16 P-threads, e.g.
/// i9-12900K) and 6P+8E (12 P-threads), subrender + wide + audio + submit
/// already fill the P-core pool; pinning `larp-list-*` there hurts steady
/// pacing (p95 Δ 2.14 -> 8.74 ms), whereas leaving translators free on all
/// cores paired with [`TakeoverMode::Auto`] avoids both P-core oversubscription
/// and slow E-core tail spikes.
pub(super) const AUTO_FAST_THREADS: usize = 24;

impl CoresMode {
    pub(super) fn parse(asked: Option<&str>) -> Self {
        match asked.map(str::trim) {
            Some(v)
                if ["1", "fast", "pcores", "p", "on", "true"]
                    .iter()
                    .any(|k| v.eq_ignore_ascii_case(k)) =>
            {
                Self::Fast
            }
            Some(v)
                if ["0", "all", "off", "false", "no", "free"]
                    .iter()
                    .any(|k| v.eq_ignore_ascii_case(k)) =>
            {
                Self::All
            }
            _ => Self::Auto,
        }
    }

    /// Whether the translators are bound beside the title's threads.
    /// `bound`: the processors the placement binds frame threads to, when it
    /// binds them to fewer than all of the process's.
    pub(super) fn fast(self, hybrid: bool, bound: Option<usize>) -> bool {
        match self {
            Self::Fast => true,
            Self::All => false,
            Self::Auto => hybrid && bound.is_some_and(|n| n >= AUTO_FAST_THREADS),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Fast => "fast",
            Self::Auto => "auto",
        }
    }
}

/// Whether a submitter waiting for a list that a thread of ours translates
/// takes it over at the next chunk (`LARP_THIN_TAKEOVER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TakeoverMode {
    /// `0` / `off`: the submitter sleeps until the thread of ours finishes.
    Off,
    /// `auto` (default, also `1` / `on`): on a hybrid host, when the thread
    /// of ours runs on a slower core and the submitter does not.
    Auto,
    /// `always`: whenever there are chunks enough to be worth the switch.
    Always,
}

impl TakeoverMode {
    pub(super) fn parse(asked: Option<&str>) -> Self {
        match asked.map(str::trim) {
            Some(v)
                if ["0", "off", "false", "no"]
                    .iter()
                    .any(|k| v.eq_ignore_ascii_case(k)) =>
            {
                Self::Off
            }
            Some(v)
                if ["always", "force"]
                    .iter()
                    .any(|k| v.eq_ignore_ascii_case(k)) =>
            {
                Self::Always
            }
            _ => Self::Auto,
        }
    }

    /// Whether a submitter asks for the list (`submitter_slow`: it runs on a
    /// slower core itself).
    pub(super) fn ask(self, hybrid: bool, submitter_slow: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Always => true,
            Self::Auto => hybrid && !submitter_slow,
        }
    }

    /// Whether a thread of ours asked for its list gives it up
    /// (`worker_slow`: it runs on a slower core).
    pub(super) fn give(self, worker_slow: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Always => true,
            Self::Auto => worker_slow,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::Always => "always",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(class: u8, mask: u64, group: u16, groups: u16) -> Vec<u8> {
        let mut e = vec![0u8; 48];
        e[0..4].copy_from_slice(&0u32.to_le_bytes());
        e[4..8].copy_from_slice(&48u32.to_le_bytes());
        e[9] = class;
        e[30..32].copy_from_slice(&groups.to_le_bytes());
        e[32..40].copy_from_slice(&mask.to_le_bytes());
        e[40..42].copy_from_slice(&group.to_le_bytes());
        e
    }

    /// An i9-12900K: 8 P-cores with two threads (0-15), 8 E-cores (16-23).
    fn alder_lake() -> Vec<u8> {
        let mut bytes = Vec::new();
        for p in 0..8 {
            bytes.extend(core(1, 0b11 << (2 * p), 0, 1));
        }
        for e in 16..24 {
            bytes.extend(core(0, 1 << e, 0, 1));
        }
        bytes
    }

    #[test]
    fn hybrid_hosts_are_told_apart_by_efficiency_class() {
        let classes = parse(&alder_lake()).unwrap();
        assert_eq!(classes.fast, 0xffff);
        assert_eq!(classes.all, 0xff_ffff);
        assert!(classes.hybrid());
        for p in 0..16 {
            assert!(!classes.is_slow(p));
        }
        for e in 16..24 {
            assert!(classes.is_slow(e));
        }
        assert!(!classes.is_slow(24));
        assert!(!classes.is_slow(64));
        assert!(!classes.is_slow(u32::MAX));

        let mut uniform = Vec::new();
        for c in 0..8 {
            uniform.extend(core(0, 0b11 << (2 * c), 0, 1));
        }
        let classes = parse(&uniform).unwrap();
        assert!(!classes.hybrid());
        assert!((0..16).all(|p| !classes.is_slow(p)));
    }

    #[test]
    fn other_relations_are_skipped_and_bad_buffers_or_groups_refused() {
        let mut bytes = Vec::new();
        // A cache entry (relation 2) of another size first.
        let mut cache = vec![0u8; 56];
        cache[0..4].copy_from_slice(&2u32.to_le_bytes());
        cache[4..8].copy_from_slice(&56u32.to_le_bytes());
        bytes.extend(cache);
        bytes.extend(alder_lake());
        assert!(parse(&bytes).unwrap().hybrid());

        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&alder_lake()[..47]), None);
        let mut short = alder_lake();
        short[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(parse(&short), None);
        assert_eq!(parse(&core(1, 1, 1, 1)), None);
        assert_eq!(parse(&core(1, 1, 0, 2)), None);
    }

    #[test]
    fn thin_cores_auto_binds_only_large_hybrid_fast_pools() {
        for asked in [None, Some(""), Some("auto"), Some("AUTO"), Some("other")] {
            assert_eq!(CoresMode::parse(asked), CoresMode::Auto);
        }
        for asked in ["1", "fast", "FAST", "pcores", "PCORES", " fast "] {
            assert_eq!(CoresMode::parse(Some(asked)), CoresMode::Fast);
        }
        for asked in ["0", "all", "ALL", "off", "false", "free"] {
            assert_eq!(CoresMode::parse(Some(asked)), CoresMode::All);
        }
        let auto = CoresMode::Auto;
        // 12P+ (24+ bound P-threads): enough headroom to pin translators to P-cores.
        assert!(auto.fast(true, Some(AUTO_FAST_THREADS)));
        assert!(auto.fast(true, Some(32)));
        // 8P+8E (16 P-threads) and 6P+8E (12 P-threads): left free; TakeoverMode::Auto
        // rescues any slow E-core list on demand without oversubscribing P-cores.
        assert!(!auto.fast(true, Some(16)));
        assert!(!auto.fast(true, Some(12)));
        assert!(!auto.fast(true, Some(8)));
        // Not hybrid (e.g. one L3 domain of a symmetric dual-CCD part) or not bound.
        assert!(!auto.fast(false, Some(24)));
        assert!(!auto.fast(true, None));
        assert!(CoresMode::Fast.fast(false, None));
        assert!(!CoresMode::All.fast(true, Some(32)));
    }

    #[test]
    fn takeover_defaults_to_slow_cores_on_hybrid_hosts() {
        for asked in [None, Some(""), Some("auto"), Some("1"), Some("on")] {
            assert_eq!(TakeoverMode::parse(asked), TakeoverMode::Auto);
        }
        for asked in ["0", "off", "OFF", "false", "no"] {
            assert_eq!(TakeoverMode::parse(Some(asked)), TakeoverMode::Off);
        }
        for asked in ["always", "ALWAYS", "force"] {
            assert_eq!(TakeoverMode::parse(Some(asked)), TakeoverMode::Always);
        }
        let auto = TakeoverMode::Auto;
        assert!(auto.ask(true, false));
        assert!(!auto.ask(true, true));
        assert!(!auto.ask(false, false));
        assert!(auto.give(true));
        assert!(!auto.give(false));
        assert!(!TakeoverMode::Off.ask(true, false));
        assert!(!TakeoverMode::Off.give(true));
        assert!(TakeoverMode::Always.ask(false, true));
        assert!(TakeoverMode::Always.give(false));
    }
}
