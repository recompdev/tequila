//! Allocation metadata for file textures. Adapted from EngineHook's InfoCache and PtrTable
//! (dfd0ad8, GPL-3.0-or-later). A Card has one device and allocation answers never change.
//! Keep the first two descriptions in each bucket immutable. Full buckets still use the
//! ordinary cache, so a collision never sends a previously cached shape back to the driver.

use std::sync::{OnceLock, atomic::Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_ALLOCATION_INFO as Info, D3D12_RESOURCE_DESC1 as Desc, ID3D12Device10,
};

use super::textures_impl::AllocationSizes as NativeSizes;

const BUCKETS: usize = 1024;
type Bucket = [OnceLock<(Desc, Info)>; 2];

pub(super) struct AllocationSizes {
    native: NativeSizes,
    buckets: Box<[Bucket]>,
}

// files_card reads the original hit counter, including hits in either table.
impl std::ops::Deref for AllocationSizes {
    type Target = NativeSizes;

    fn deref(&self) -> &NativeSizes {
        &self.native
    }
}

impl Default for AllocationSizes {
    fn default() -> Self {
        Self::new(super::files::stream_opt() && super::dlss_inputs::says("LARP_PC_TEX_FAST_EH"))
    }
}

// Only a starting position. Width and height are often powers of two. Mix in the high
// bits of the product, then check the entire DESC1 (including alignment and feedback).
fn bucket(d: &Desc) -> usize {
    let shape = d.Width ^ (u64::from(d.Height) << 16) ^ (u64::from(d.DepthOrArraySize) << 32);
    let kind = (d.Format.0 as u64) ^ (u64::from(d.MipLevels) << 8) ^ (d.Alignment << 8);
    let hash = shape.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ kind.wrapping_mul(0xd6e8_feb8_6659_fd93);
    (hash >> (64 - BUCKETS.ilog2())) as usize
}

impl AllocationSizes {
    fn new(enabled: bool) -> Self {
        let buckets = if enabled {
            (0..BUCKETS).map(|_| Bucket::default()).collect()
        } else {
            Box::default()
        };
        Self {
            native: NativeSizes::default(),
            buckets,
        }
    }

    pub(super) fn of(&self, device: &ID3D12Device10, desc: &Desc) -> Info {
        self.lookup(desc, || self.native.of(device, desc))
    }

    #[inline]
    fn lookup(&self, desc: &Desc, miss: impl FnOnce() -> Info) -> Info {
        if let Some(pair) = self.buckets.get(bucket(desc)) {
            for slot in pair {
                if let Some((held, info)) = slot.get() {
                    if held == desc {
                        self.native.hits.fetch_add(1, Relaxed);
                        return *info;
                    }
                } else {
                    // Run the query outside publication. If another thread wins the slot,
                    // keep its entry and return our own result, even for different keys.
                    let info = miss();
                    if info.SizeInBytes != 0 && info.SizeInBytes != u64::MAX {
                        let _ = slot.set((*desc, info));
                    }
                    return info;
                }
            }
        }
        miss()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    fn file() -> Desc {
        Desc {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 4096,
            Width: 64,
            Height: 64,
            DepthOrArraySize: 1,
            MipLevels: 7,
            Format: DXGI_FORMAT_BC7_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        }
    }

    fn answer(n: u64) -> Info {
        Info {
            SizeInBytes: n * 4096,
            Alignment: 4096,
        }
    }

    #[test]
    fn every_field_counts_and_devices_do_not_share_answers() {
        let d = file();
        let mut different = [d; 14];
        different[0].Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        different[1].Alignment = 0;
        different[2].Width += 1 << 32;
        different[3].Height += 1;
        different[4].DepthOrArraySize = 6;
        different[5].MipLevels = 0;
        different[6].Format = DXGI_FORMAT_BC7_UNORM_SRGB;
        different[7].SampleDesc.Count = 4;
        different[8].SampleDesc.Quality = 1;
        different[9].Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        different[10].Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        different[11].SamplerFeedbackMipRegion.Width = 1;
        different[12].SamplerFeedbackMipRegion.Height = 1;
        different[13].SamplerFeedbackMipRegion.Depth = 1;
        for other in different {
            let sizes = AllocationSizes::new(true);
            assert_eq!(sizes.lookup(&d, || answer(1)), answer(1));
            assert_eq!(sizes.lookup(&other, || answer(2)), answer(2));
            assert_eq!(
                sizes.lookup(&other, || panic!("second description missed")),
                answer(2)
            );
            assert_eq!(
                sizes.lookup(&d, || panic!("first description missed")),
                answer(1)
            );
            assert_eq!(sizes.hits.load(Relaxed), 2);
            assert_eq!(
                AllocationSizes::new(true).lookup(&d, || answer(3)),
                answer(3)
            );
        }
    }

    #[test]
    fn failures_are_retried_and_a_full_bucket_falls_back() {
        let sizes = AllocationSizes::new(true);
        let d = file();
        for size in [0, u64::MAX] {
            assert_eq!(
                sizes
                    .lookup(&d, || Info {
                        SizeInBytes: size,
                        Alignment: 65536
                    })
                    .SizeInBytes,
                size
            );
        }
        for _ in 0..2 {
            for n in 1..=3 {
                let mut other = d;
                other.SampleDesc.Quality = n;
                assert_eq!(bucket(&other), bucket(&d));
                assert_eq!(sizes.lookup(&other, || answer(n.into())), answer(n.into()));
            }
        }
        assert_eq!(sizes.hits.load(Relaxed), 2);
        let off = AllocationSizes::new(false);
        assert!(off.buckets.is_empty());
        for n in 1..=3 {
            assert_eq!(off.lookup(&d, || answer(n)), answer(n));
        }
        assert_eq!(off.hits.load(Relaxed), 0);
    }

    #[test]
    fn simultaneous_misses_in_one_slot_return_their_own_answer() {
        let sizes = AllocationSizes::new(true);
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for n in 1..=2 {
                let (sizes, gate) = (&sizes, &gate);
                scope.spawn(move || {
                    let mut d = file();
                    d.SampleDesc.Quality = n;
                    let info = sizes.lookup(&d, || {
                        gate.wait();
                        answer(n.into())
                    });
                    assert_eq!(info, answer(n.into()));
                    for _ in 0..1000 {
                        assert_eq!(sizes.lookup(&d, || answer(n.into())), answer(n.into()));
                    }
                });
            }
        });
        assert_eq!(sizes.hits.load(Relaxed), 1999);
    }

    fn warp() -> Option<ID3D12Device10> {
        super::super::files_card::upload_test_gpu()?
            .device
            .cast()
            .ok()
    }

    #[test]
    fn file_cache_matches_the_device_for_both_placement_requests() {
        let Some(device) = warp() else { return };
        let sizes = super::super::textures::AllocationSizes::default();
        let enabled = super::super::files::stream_opt()
            && super::super::dlss_inputs::says("LARP_PC_TEX_FAST_EH");
        assert_eq!(!sizes.buckets.is_empty(), enabled);
        for alignment in [0, 4096] {
            let d = Desc {
                Alignment: alignment,
                ..file()
            };
            // SAFETY: a live device and one initialized descriptor, read only for the call.
            let expected = unsafe { device.GetResourceAllocationInfo2(0, 1, &d, None) };
            assert_eq!(sizes.of(&device, &d), expected);
            assert_eq!(sizes.of(&device, &d), expected);
        }
        assert_eq!(
            sizes.hits.load(Relaxed),
            if super::super::files::stream_opt() {
                2
            } else {
                0
            }
        );
    }

    #[test]
    #[ignore = "CPU measurement of file texture placement metadata on a software device"]
    fn bench_file_sizes() {
        let device = warp().expect("WARP device 10");
        assert!(super::super::files::stream_opt());
        let mut shapes = Vec::new();
        for format in [71, 72, 77, 78, 80, 83, 98, 99, 28, 29] {
            for log in 4..=11u16 {
                for aspect in 0..3 {
                    for mips in [1, log + 1] {
                        let mut d = file();
                        d.Format = DXGI_FORMAT(format);
                        d.Width = 1 << log;
                        d.Height = 1 << (log - aspect);
                        d.MipLevels = mips;
                        d.Alignment = if d.Width * u64::from(d.Height) <= 16384 {
                            4096
                        } else {
                            0
                        };
                        shapes.push(d);
                    }
                }
            }
        }
        let stock = NativeSizes::default();
        let fast = AllocationSizes::new(true);
        for d in &shapes {
            let info = stock.of(&device, d);
            assert!(!matches!(info.SizeInBytes, 0 | u64::MAX), "{d:?}");
            assert_eq!(fast.of(&device, d), info);
        }
        let mut state = 123u32;
        let queries: Vec<_> = (0..229_033)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                &shapes[(state >> 8) as usize % shapes.len()]
            })
            .collect();
        // Time the real per-card caches, including the shared hit counter. A cold pass
        // includes cache construction, all first-use driver queries and teardown.
        let run = |on, cold: bool| {
            let start = Instant::now();
            if on {
                let fresh = cold.then(|| AllocationSizes::new(true));
                let cache = fresh.as_ref().unwrap_or(&fast);
                for &d in &queries {
                    black_box(cache.of(&device, black_box(d)));
                }
                if cold {
                    assert_eq!(
                        cache.hits.load(Relaxed),
                        (queries.len() - shapes.len()) as u64
                    );
                }
            } else {
                let fresh = cold.then(NativeSizes::default);
                let cache = fresh.as_ref().unwrap_or(&stock);
                for &d in &queries {
                    black_box(cache.of(&device, black_box(d)));
                }
                if cold {
                    assert_eq!(
                        cache.hits.load(Relaxed),
                        (queries.len() - shapes.len()) as u64
                    );
                }
            }
            start.elapsed()
        };
        println!(
            "{} shapes, {} queries, {} bytes of buckets",
            shapes.len(),
            queries.len(),
            size_of_val(&*fast.buckets)
        );
        for (state, cold) in [("warm", false), ("cold", true)] {
            let mut samples = [Vec::new(), Vec::new()];
            for _ in 0..6 {
                for on in [false, true, true, false] {
                    samples[usize::from(on)].push(run(on, cold));
                }
            }
            for (name, times) in ["native", "fast"].into_iter().zip(samples.iter_mut()) {
                times.sort_unstable();
                let median = (times[5] + times[6]) / 2;
                println!(
                    "{state} {name}: {median:?} ({:.2} ns/lookup)",
                    median.as_secs_f64() * 1e9 / queries.len() as f64
                );
            }
        }
        assert_eq!(stock.hits.load(Relaxed), 12 * queries.len() as u64);
        assert_eq!(fast.hits.load(Relaxed), stock.hits.load(Relaxed));
    }
}
