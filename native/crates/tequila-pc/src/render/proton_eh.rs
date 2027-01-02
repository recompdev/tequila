//! Wine (including Proton) and vkd3d-proton. LARP_PC_PROTON_OPT=0 restores the native path.
//! Descriptor limits and polling policy informed by EngineHook (GPL-3.0-or-later).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, IUnknown, Interface};

use super::{card, dlss_inputs, views};

fn setting() -> Option<&'static str> {
    static SETTING: OnceLock<Option<String>> = OnceLock::new();
    SETTING.get_or_init(|| std::env::var("LARP_PC_PROTON_OPT").ok()).as_deref()
}

pub(super) fn on_wine() -> bool {
    // The shared probe checks ntdll for wine_get_version without calling the export.
    static WINE: OnceLock<bool> = OnceLock::new();
    dlss_inputs::unless_off(setting()) && *WINE.get_or_init(crate::panels::f1::base::rig::on_wine)
}

fn layer(asked: Option<&str>, wine: impl FnOnce() -> bool, interop: impl FnOnce() -> bool) -> Option<&'static str> {
    if !dlss_inputs::unless_off(asked) {
        return None;
    }
    match (wine(), interop()) {
        (true, true) => Some("Wine with vkd3d-proton"),
        (true, false) => Some("Wine"),
        (false, true) => Some("vkd3d-proton"),
        (false, false) => None,
    }
}

fn vkd3d(device: &ID3D12Device) -> bool {
    // vkd3d-proton include/vkd3d_device_vkd3d_ext.idl. Query the actual device:
    // both implementations load d3d12.dll and a launcher can leave VKD3D_CONFIG set.
    const INTEROP: GUID = GUID::from_u128(0x39da4e09_bd1c_4198_9fae_86bbe3be41fd);
    let mut raw = std::ptr::null_mut();
    // SAFETY: QueryInterface writes one owned ID3D12DXVKInteropDevice reference on success.
    if unsafe { device.query(&INTEROP, &raw mut raw) }.is_err() || raw.is_null() {
        return false;
    }
    // SAFETY: the interface derives from IUnknown. Only its Release slot is used.
    drop(unsafe { IUnknown::from_raw(raw) });
    true
}

/// The layout in views.rs is also used to size the ring and its metadata. Silently
/// shortening just the heap would leave shader indices and descriptor copies out of bounds.
fn layout(slots: u32, reported: Option<u32>, sampler: u32) -> Result<(), String> {
    // Older runtimes lack OPTIONS19. The preceding tier 3 check guarantees one million.
    const LIMIT: u32 = 1_000_000;
    let max = reported.unwrap_or(LIMIT).min(LIMIT);
    if slots > max {
        return Err(format!("translated D3D12 supports {max} view descriptors, need {slots}"));
    }
    // Heap::new uses this same per-kind device increment for both CPU and GPU handles.
    if !matches!(sampler, 16 | 32) {
        return Err(format!("unsupported sampler increment of {sampler} bytes (expected 16 or 32)"));
    }
    Ok(())
}

/// Called per candidate, after device creation. Only the selected card starts a worker.
pub(super) fn probe(device: &ID3D12Device) -> Result<Option<Budget>, String> {
    let Some(layer) = layer(setting(), on_wine, || vkd3d(device)) else {
        return Ok(None);
    };
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS19::default();
    // SAFETY: the query writes a sized OPTIONS19 struct, the sampler query returns a scalar.
    let (reported, sampler) = unsafe {
        let result = device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS19, (&raw mut options).cast(), size_of_val(&options) as u32);
        (result.ok().map(|()| options.MaxViewDescriptorHeapSize), device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER))
    };
    layout(views::SLOTS, reported, sampler)?;
    tracing::info!("PC renderer: {layer}, {} views, sampler increment {sampler}, background VRAM polling (LARP_PC_PROTON_OPT)", views::SLOTS);
    Ok(Some(Budget::default()))
}

type Segments = [Option<[u64; 2]>; 2];
const INTERVAL: Duration = Duration::from_millis(50);
const EXPIRES: Duration = Duration::from_millis(250);

fn validated([local, shared]: Segments, uma: Option<bool>, dedicated: u64) -> Segments {
    // Reject stub/sentinel values before signed headroom calculations. A real
    // overage is pressure, so usage can exceed both the budget and physical VRAM.
    let valid = |&[used, room]: &[u64; 2]| room != 0 && room < 1 << 48 && used < 1 << 48;
    let local = local.filter(valid).map(|[used, room]| {
        let cap = if uma == Some(false) && dedicated != 0 { room.min(dedicated) } else { room };
        [used, cap]
    });
    // DXVK can repeat the local heap as NON_LOCAL on UMA. Allocations can change
    // between the two calls, so compare capacities rather than usage.
    let mirrored = matches!((local, shared), (Some([_, a]), Some([_, b])) if a == b);
    let shared = if uma == Some(true) && (shared == Some([0, 0]) || mirrored) { Some([0, 0]) } else { shared.filter(valid) };
    [local, shared]
}

struct Snapshot {
    generation: u64,
    started: Instant,
    segments: Segments,
}

#[derive(Default)]
pub(super) struct Budget {
    generation: AtomicU64,
    sample: RwLock<Option<Snapshot>>,
}

impl Budget {
    pub(super) fn start(&'static self, card: &'static card::Card, query: fn() -> Segments) {
        // The renderer keeps one device for the process lifetime. A blocked driver can
        // occupy at most this one worker. No caller joins it or retries synchronously.
        let worker = std::thread::Builder::new().name("VRAM budget".into()).spawn(move || {
            let uma = card::device_uma(card);
            loop {
                self.poll(Instant::now(), || validated(query(), uma, card.memory));
                std::thread::sleep(INTERVAL);
            }
        });
        if let Err(why) = worker {
            tracing::warn!("PC renderer: VRAM budget unavailable, cannot start poller: {why}");
        }
    }

    fn poll(&self, started: Instant, query: impl FnOnce() -> Segments) {
        let generation = self.generation.load(Ordering::Acquire);
        let segments = query();
        if let Ok(mut sample) = self.sample.write() {
            *sample = Some(Snapshot { generation, started, segments });
        }
    }

    pub(super) fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub(super) fn read(&self) -> Segments {
        self.at(Instant::now()).unwrap_or_default()
    }

    fn at(&self, now: Instant) -> Option<Segments> {
        let sample = self.sample.try_read().ok()?;
        let sample = sample.as_ref()?;
        (sample.generation == self.generation.load(Ordering::Acquire) && now.saturating_duration_since(sample.started) < EXPIRES)
            .then_some(sample.segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;
    const LOCAL: Option<[u64; 2]> = Some([3 * GIB, 7 * GIB]);
    const SHARED: Option<[u64; 2]> = Some([GIB, 12 * GIB]);
    const BOTH: Segments = [LOCAL, SHARED];

    #[test]
    fn rollback_skips_both_probes() {
        for off in ["0", " 0 ", "OFF", "false", "No"] {
            assert_eq!(layer(Some(off), || panic!("Wine lookup"), || panic!("device query")), None);
        }
    }

    #[test]
    fn detection_requires_a_positive_export_or_device_probe() {
        for asked in [None, Some("1"), Some("unknown")] {
            assert_eq!(layer(asked, || false, || false), None);
            assert_eq!(layer(asked, || true, || false), Some("Wine"));
            assert_eq!(layer(asked, || false, || true), Some("vkd3d-proton"));
            assert_eq!(layer(asked, || true, || true), Some("Wine with vkd3d-proton"));
        }
    }

    #[test]
    fn the_fixed_layout_fits_tier_three_with_either_sampler_stride() {
        assert_eq!(views::SLOTS, 1_000_000);
        for stride in [16, 32] {
            for max in [None, Some(1_000_000), Some(1_245_184), Some(u32::MAX)] {
                assert_eq!(layout(views::SLOTS, max, stride), Ok(()));
                assert!(layout(views::SLOTS + 1, max, stride).is_err());
            }
        }
    }

    #[test]
    fn a_short_heap_or_unknown_sampler_layout_is_rejected_before_creation() {
        for cap in [0, views::SLOTS - 1] {
            assert!(layout(views::SLOTS, Some(cap), 16).is_err_and(|why| why.contains(&cap.to_string())));
        }
        for stride in [0, 1, 8, 15, 17, 24, 31, 33, 64, u32::MAX] {
            assert!(layout(views::SLOTS, None, stride).is_err_and(|why| why.contains("sampler")));
        }
    }

    #[test]
    fn bad_or_missing_counters_only_remove_the_affected_segment() {
        for bad in [None, Some([0, 0]), Some([1, 0]), Some([u64::MAX, GIB]), Some([1, u64::MAX]), Some([1 << 48, GIB])] {
            assert_eq!(validated([bad, SHARED], Some(false), 8 * GIB), [None, SHARED]);
            assert_eq!(validated([LOCAL, bad], Some(false), 8 * GIB), [LOCAL, None]);
        }
        let idle = [Some([0, GIB]), Some([0, 2 * GIB])];
        assert_eq!(validated(idle, Some(false), GIB), idle);
    }

    #[test]
    fn discrete_local_capacity_limits_room_but_never_usage_or_shared_memory() {
        let over = Some([9 * GIB, 10 * GIB]);
        assert_eq!(validated([over, SHARED], Some(false), 8 * GIB), [Some([9 * GIB, 8 * GIB]), SHARED]);
        assert_eq!(validated([over, SHARED], Some(false), 0), [over, SHARED]);
        let pressure = [Some([9 * GIB, 6 * GIB]), Some([3 * GIB, GIB])];
        assert_eq!(validated(pressure, Some(false), 8 * GIB), pressure);
    }

    #[test]
    fn uma_carveout_does_not_cap_the_budget_or_count_the_same_heap_twice() {
        for shared in [LOCAL, Some([4 * GIB, 7 * GIB]), Some([0, 0])] {
            assert_eq!(validated([LOCAL, shared], Some(true), GIB), [LOCAL, Some([0, 0])]);
        }
        assert_eq!(validated([LOCAL, None], Some(true), GIB), [LOCAL, None]);
        assert_eq!(validated(BOTH, Some(true), GIB), BOTH);
        assert_eq!(validated([LOCAL, LOCAL], None, GIB), [LOCAL, LOCAL]);
    }

    #[test]
    fn cold_failed_and_stale_polls_never_fabricate_headroom() {
        let budget = Budget::default();
        let start = Instant::now();
        assert_eq!(budget.read(), [None; 2]);
        budget.poll(start, || BOTH);
        assert_eq!(budget.at(start + INTERVAL), Some(BOTH));
        assert_eq!(budget.at(start + EXPIRES), None);
        budget.poll(start + EXPIRES, || [None, SHARED]);
        assert_eq!(budget.at(start + EXPIRES), Some([None, SHARED]));
        budget.poll(start + EXPIRES + INTERVAL, || [None; 2]);
        assert_eq!(budget.at(start + EXPIRES + INTERVAL), Some([None; 2]));
    }

    #[test]
    fn readers_never_wait_for_a_query_or_publication() {
        let budget = Budget::default();
        let start = Instant::now();
        budget.poll(start, || BOTH);
        budget.poll(start + INTERVAL, || {
            assert_eq!(budget.at(start + INTERVAL), Some(BOTH));
            // Age starts before the driver call, even if the call takes a long time.
            assert_eq!(budget.at(start + EXPIRES), None);
            [LOCAL, None]
        });
        assert_eq!(budget.at(start + INTERVAL + EXPIRES), None);
        let _publishing = budget.sample.write().unwrap();
        assert_eq!(budget.read(), [None; 2]);
    }

    #[test]
    fn a_refusal_invalidates_both_the_published_and_in_flight_samples() {
        let budget = Budget::default();
        let start = Instant::now();
        budget.poll(start, || BOTH);
        budget.poll(start, || {
            budget.invalidate();
            assert_eq!(budget.at(start), None);
            BOTH
        });
        assert_eq!(budget.at(start), None);
        budget.poll(start, || [LOCAL, None]);
        assert_eq!(budget.at(start), Some([LOCAL, None]));
    }
}
