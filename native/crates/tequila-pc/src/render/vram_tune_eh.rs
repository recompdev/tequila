//! Earlier retirement of empty buffer heaps and their optional L0 staging.
//! Based on EngineHook dfd0ad8 (GPL-3.0-or-later), memory_watch, shared_ledger
//! and resource::alloc::reserve. The renderer owns the reserve and all fences.
use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{card, cvv, dlss_inputs, frames, limit, strayed};

const MIB: u64 = 1 << 20;
// The counter worker queries both segments every three seconds, even without the panel.
const FRESH: Duration = Duration::from_secs(4);
// EngineHook holds a surplus for 40 ticks of 50 ms. Keep recently emptied heaps
// for a return trip, even under pressure. The existing emergency rules win.
const HOLD: Duration = Duration::from_secs(2);
const PER_FRAME: u8 = 8;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        dlss_inputs::says("LARP_PC_VRAM_TUNE_EH")
            && dlss_inputs::vram_trim()
            && limit::trims().space
            && dlss_inputs::says("LARP_PC_SPACE_TRIM_EMPTY")
    })
}

#[derive(Clone, Copy)]
struct Shared {
    at: Instant,
    free: u64,
}

impl Shared {
    fn from_dxgi(at: Instant, [used, room]: [u64; 2]) -> Option<Self> {
        (room != 0).then_some(Self {
            at,
            free: room.saturating_sub(used),
        })
    }
}

static SUPPORTED: OnceLock<bool> = OnceLock::new();
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

/// DXGI NON_LOCAL includes intentional allocations. Only its remaining budget
/// matters here. A failed query or a unified segment gives no evidence.
pub(super) fn shared(sample: Option<[u64; 2]>) {
    // Probe once alongside the existing adapter queries, outside the frame sweep.
    let Some(card) = card::get() else { return };
    if *SUPPORTED.get_or_init(|| {
        // Preserve the special 6 GiB budget and only use node 0 for a single discrete GPU.
        enabled() && card.memory > 6400 * MIB && !crate::panels::f1::base::rig::on_wine()
            // SAFETY: a plain query on the renderer's live device.
            && unsafe { card.device.GetNodeCount() } == 1 && card::device_uma(card) == Some(false)
    }) && let Ok(mut last) = SHARED.try_lock()
    {
        *last = sample.and_then(|s| Shared::from_dxgi(Instant::now(), s));
    }
}

// Renderer::frame calls card::look, Space::frame and Rays::frame on the same
// thread, in that order. Only the extra age checks spend this frame's quota.
// A stale queue entry or a protected spare may spend a check without freeing.
thread_local! {
    static SWEEP: Cell<Option<(Instant, u8)>> = const { Cell::new(None) };
}

fn hold(
    now: Instant,
    [used, room]: [u64; 2],
    fg: bool,
    shared: Option<Shared>,
    fallback: bool,
    moved: u64,
) -> Option<Duration> {
    let shared = shared?;
    if room == 0 || now.checked_duration_since(shared.at)? > FRESH {
        return None;
    }
    let free = room.saturating_sub(used);
    // The existing PDH estimate compares process residency with DXGI. LOCAL
    // already charges those bytes. Never add them to usage a second time.
    if (free < 2 << 30 && moved >= strayed::WORTH_A_WORD) || (fallback && shared.free < 512 * MIB) {
        return Some(HOLD / 2);
    }
    // EngineHook's reserve allowance starts shrinking when half the remaining
    // budget falls below 1/16 of the budget. Bound the lead over the existing
    // 768 MiB margin, with the same extra 256 MiB for generated frames.
    let lead = (room / 8).clamp(1024 * MIB, 1536 * MIB) + if fg { 256 * MIB } else { 0 };
    (free < lead).then_some(HOLD)
}

pub(super) fn frame(local: [u64; 2], fg: bool, immediate: bool) {
    SWEEP.set(None);
    let [used, room] = local;
    if immediate || room == 0 || SUPPORTED.get() != Some(&true) || !frames::world_drawn() {
        return;
    }
    let fallback = cvv::using_shared_fallback();
    if room.saturating_sub(used) >= 2 << 30 && !fallback {
        return;
    }
    let Ok(last) = SHARED.try_lock().map(|s| *s) else {
        return;
    };
    let moved = if strayed::known() >= strayed::WORTH_A_WORD {
        strayed::bytes()
    } else {
        0
    };
    schedule(Instant::now(), local, fg, last, fallback, moved);
}

fn schedule(
    now: Instant,
    local: [u64; 2],
    fg: bool,
    last: Option<Shared>,
    fallback: bool,
    moved: u64,
) {
    let cutoff = hold(now, local, fg, last, fallback, moved).and_then(|age| now.checked_sub(age));
    SWEEP.set(cutoff.map(|at| (at, PER_FRAME)));
}

/// Only called on the existing empty queues, after the ordinary lifetime tests.
pub(super) fn cold(since: Instant) -> bool {
    let Some((cutoff, left)) = SWEEP.get() else {
        return false;
    };
    if since > cutoff || left == 0 {
        return false;
    }
    SWEEP.set(Some((cutoff, left - 1)));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_headroom_uses_the_effective_budget_and_preserves_the_burst_reserve() {
        let now = Instant::now();
        let sample = Some(Shared {
            at: now,
            free: 8 << 30,
        });
        for (room, lead) in [(7073, 1024), (10_400, 1300), (15_280, 1536)] {
            for fg in [true, false] {
                let room = room * MIB;
                let free = (lead + if fg { 256 } else { 0 }) * MIB;
                assert_eq!(hold(now, [room - free, room], fg, sample, false, 0), None);
                assert_eq!(
                    hold(now, [room - free + 1, room], fg, sample, false, 0),
                    Some(HOLD)
                );
            }
        }
    }

    #[test]
    fn shared_allocations_are_distinct_from_demoted_local_memory() {
        let now = Instant::now();
        let check = |used, free, staged, moved| {
            hold(
                now,
                [used * MIB, 15280 * MIB],
                false,
                Some(Shared { at: now, free }),
                staged,
                moved,
            )
        };
        // 4080 city run: 1805 MiB shared, normal residency.
        let plenty = (16384 - 1805) * MIB;
        assert_eq!(check(7327, plenty, false, 0), None);
        assert_eq!(check(7327, plenty, true, 0), None);
        assert_eq!(check(7327, 0, false, 0), None);
        assert_eq!(check(7327, 512 * MIB, true, 0), None);
        assert_eq!(check(7327, 512 * MIB - 1, true, 0), Some(HOLD / 2));
        assert_eq!(check(13500, plenty, false, strayed::WORTH_A_WORD - 1), None);
        assert_eq!(
            check(13500, plenty, false, strayed::WORTH_A_WORD),
            Some(HOLD / 2)
        );
    }

    #[test]
    fn absent_or_outdated_samples_do_not_shorten_heap_lifetime() {
        let now = Instant::now();
        assert!(Shared::from_dxgi(now, [0, 0]).is_none());
        let last = Shared::from_dxgi(now, [u64::MAX, 8 << 30]);
        assert_eq!(last.map(|s| s.free), Some(0));
        let local = [7 << 30, 8 << 30];
        assert_eq!(hold(now, local, true, None, true, u64::MAX), None);
        assert_eq!(hold(now, [u64::MAX, 0], true, last, true, u64::MAX), None);
        assert_eq!(
            hold(
                now + FRESH + Duration::from_millis(1),
                local,
                true,
                last,
                true,
                u64::MAX
            ),
            None
        );
        assert_eq!(
            hold(now, [u64::MAX, 8 << 30], false, last, true, 0),
            Some(HOLD / 2)
        );
    }

    #[test]
    fn only_cold_candidates_spend_the_bounded_frame_quota() {
        let now = Instant::now();
        let sample = Some(Shared {
            at: now,
            free: 8 << 30,
        });
        schedule(
            now + HOLD,
            [7300 * MIB, 8192 * MIB],
            false,
            sample,
            false,
            0,
        );
        for _ in 0..PER_FRAME {
            assert!(!cold(now + Duration::from_nanos(1)));
            assert!(cold(now));
        }
        assert!(!cold(now));
        SWEEP.set(Some((now, PER_FRAME)));
        frame([0, 0], false, false);
        assert!(!cold(now));
    }

    // Run alone with LARP_PC_DEFER_DROP=0 for synchronous measurements. To
    // force staging set LARP_PC_RENDER_SHARED=1, LARP_PC_RENDER_GPU_UPLOAD=0 and LARP_CVV=0.
    #[test]
    #[ignore = "D3D12 empty-heap retention and DXGI measurement"]
    fn buffer_heap_retirement() {
        use crate::render::{space::Space, testgpu::Gpu};
        use windows::Win32::Graphics::Dxgi::*;

        let gpu = Gpu::get().expect("D3D12 test device");
        let device = &gpu.device;
        // SAFETY: queries on the adapter of this test's own device.
        let adapter: IDXGIAdapter3 = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap()
        };
        let usage = || {
            [
                DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
            ]
            .map(|kind| {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                // SAFETY: the adapter fills our local result.
                unsafe { adapter.QueryVideoMemoryInfo(0, kind, &mut info) }.unwrap();
                info.CurrentUsage / MIB
            })
        };
        let space = Space::new(device).unwrap();
        let staged = cvv::staged(device);
        let base = 5 << 30;
        let burst = 144 * MIB;
        let live = 2 * MIB;
        space.hold(base, burst + live).unwrap();
        let marker = [0x5a; 256];
        // SAFETY: a held range, and the source stays valid for the copy.
        unsafe { space.write(base + burst, marker.as_ptr(), marker.len() as u64) }.unwrap();
        space.let_go(base, burst);
        for _ in 0..6 {
            space.frame();
        }
        space.mapper().settle();
        let start = Instant::now();
        let before = usage();
        assert_eq!(space.bytes_on_card(), burst + live);
        // Advance only the age policy's clock, never a fence.
        let step = |age, local| {
            if enabled() {
                schedule(
                    start + age,
                    local,
                    false,
                    Some(Shared {
                        at: start,
                        free: 8 << 30,
                    }),
                    staged,
                    0,
                );
            }
            space.frame();
            SWEEP.set(None);
            space.mapper().settle();
            space.frame();
        };
        let local = if staged {
            [7300 * MIB, 8192 * MIB]
        } else {
            [9200 * MIB, 10400 * MIB]
        };
        step(Duration::ZERO, local);
        step(HOLD, [7327 * MIB, 15280 * MIB]);
        assert_eq!(space.bytes_on_card(), burst + live);
        for _ in 0..16 {
            let was = space.bytes_on_card();
            step(HOLD, local);
            assert!(was - space.bytes_on_card() <= u64::from(PER_FRAME) * 2 * MIB);
        }
        let after = usage();
        println!(
            "tune={} staged={staged} DXGI [local, non-local] MiB {before:?} -> {after:?}, retained {} MiB",
            enabled(),
            space.bytes_on_card() / MIB
        );
        // Even with the normal 48 MiB reserve the drained burst has a surplus.
        assert_eq!(
            space.bytes_on_card(),
            live + if enabled() { 48 * MIB } else { burst }
        );
        let (window, at) = space.place(base + burst).unwrap();
        assert_eq!(gpu.read_buffer(window, at, 256), marker);
        assert!(gpu.complaints().is_empty());
    }
}
