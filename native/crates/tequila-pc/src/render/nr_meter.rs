//! Game exposure for OptiScaler. As in Vokka's copyback/buffers.rs, sample
//! the same RGBA32F pixel that the game locks for CPU reading. Native has
//! already returned the rows to title memory. Do not issue another readback.
//! The NeuralUplift switch only controls inference. RenoDX can still read the
//! guides while the network is off, or while switching between stages.

fn wants_meter(plugin: Option<bool>, ngx: bool, hdr: bool, dispatch: usize) -> bool {
    plugin.is_some() && ngx && hdr && dispatch == 0
}

fn is_meter(d: &[u32; 14]) -> bool {
    // D3D12_RESOURCE_DESC words in the game's order: row-major, drawable
    // 2D RGBA32F, 1x1, one mip, one slice, one sample. Excludes R32_UINT.
    d[0] == 3 && d[4..9] == [1, 0, 1, 0x10001, 2] && d[9] <= 1
        && matches!(d[11], 1 | 0x100) && d[12] & 5 != 0
}

#[derive(Clone, Copy)]
struct Reading {
    owner: usize,
    frame: u64,
    scale: f32,
}

#[derive(Default)]
struct Latest(Option<Reading>);

impl Latest {
    fn sample(&mut self, owner: usize, frame: u64, pixel: u64) {
        let luma = f32::from_bits(pixel as u32);
        let log_luma = f32::from_bits((pixel >> 32) as u32);
        if luma.is_finite() && luma > 0.0 && log_luma.is_finite() && (luma.log2() - log_luma).abs() < 1.0 {
            let scale = (0.18 / (luma * 0.82)).clamp(1.0 / 1024.0, 1.0e6);
            self.0 = Some(Reading { owner, frame, scale });
        }
    }

    fn get(&self, now: u64) -> Option<Reading> {
        self.0.filter(|s| now.checked_sub(s.frame).is_some_and(|n| n <= 8))
    }

    fn forget(&mut self, owner: usize) {
        self.0.take_if(|s| s.owner == owner);
    }
}

pub(crate) fn pre_exposure(metered: bool, supplied: f32) -> f32 {
    if metered { 1.0 } else { supplied }
}

#[cfg(windows)]
pub(super) use native::*;

#[cfg(windows)]
mod native {
    use super::{Latest, is_meter, wants_meter};
    use super::super::{dlss_inputs, files, frames, recorder::Renderer, views::Mapped};
    use std::{collections::VecDeque, mem::ManuallyDrop, sync::{Mutex, OnceLock}, time::Instant};
    use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};

    static LAST: Mutex<Latest> = Mutex::new(Latest(None));

    fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| dlss_inputs::says("TEQUILA_NR_GAME_METER"))
    }

    pub(in super::super) fn opened(owner: usize, desc: &[u32; 14], address: u64) {
        if !is_meter(desc) || address == 0 || files::is_handle(address)
            || crate::settings::plugin_nr().is_none() || !enabled() { return; }
        if let Some(pixel) = files::word(address) {
            LAST.lock().unwrap_or_else(|e| e.into_inner()).sample(owner, frames::now(), pixel);
        }
    }

    pub(in super::super) fn released(owner: usize, desc: &[u32; 14]) {
        if is_meter(desc) {
            LAST.lock().unwrap_or_else(|e| e.into_inner()).forget(owner);
        }
    }

    const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    const COPY: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_DEST;

    // Vokka uses one texture and a ring of upload rows. Native can evaluate
    // on different queues. Keep each pair until retirement and leave its
    // texture in the state that OptiScaler and NR expect, even on NR Off.
    struct Slot {
        upload: Mapped,
        texture: ID3D12Resource,
    }

    impl Slot {
        fn make(r: &Renderer) -> Option<Self> {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 1, Height: 1,
                DepthOrArraySize: 1, MipLevels: 1, Format: DXGI_FORMAT_R32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_NONE, ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut texture = None;
            // SAFETY: one committed single-plane float texture.
            unsafe { r.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, READ, None, &mut texture) }.ok()?;
            Some(Self { upload: Mapped::new(&r.device, 256).ok()?, texture: texture? })
        }

        fn write(&self, list: &ID3D12GraphicsCommandList7, scale: f32) {
            self.upload.put(0, scale.to_bits());
            let row = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT_R32_FLOAT, Width: 1, Height: 1, Depth: 1, RowPitch: 256,
                },
            };
            // SAFETY: the slot owns both borrowed COM references through list
            // retirement. One row at offset zero. No UAV or post-NGX barrier.
            unsafe {
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.upload.resource),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: row },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                let transition = |before, after| D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(&self.texture), Subresource: 0,
                            StateBefore: before, StateAfter: after,
                        }),
                    },
                };
                list.ResourceBarrier(&[transition(READ, COPY)]);
                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                list.ResourceBarrier(&[transition(COPY, READ)]);
            }
        }
    }

    #[derive(Default)]
    pub(in super::super) struct Meter(Mutex<VecDeque<(Instant, Slot)>>);

    pub(in super::super) struct Prepared<'a> {
        r: &'a Renderer,
        pending: Option<Slot>,
        scale: f32,
    }

    impl Meter {
        // DLSS evaluation holds CONTEXTS. Never wait for a GPU fence here.
        fn take(&self, r: &Renderer) -> Option<Slot> {
            let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if slots.front().is_some_and(|(at, _)| r.lists.through(*at)) {
                return slots.pop_front().map(|s| s.1);
            }
            if slots.len() >= 64 { return None; }
            drop(slots);
            Slot::make(r)
        }

        pub(in super::super) fn prepare<'a>(&self, r: &'a Renderer, ngx: bool, hdr: bool, dispatch: usize) -> Option<Prepared<'a>> {
            if !wants_meter(crate::settings::plugin_nr(), ngx, hdr, dispatch) || !enabled() { return None; }
            let now = frames::now();
            let reading = LAST.lock().unwrap_or_else(|e| e.into_inner()).get(now)?;
            let slot = self.take(r)?;
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::info!("NR meter: game CPU Map, scale={}, age={} frames", reading.scale, now - reading.frame));
            Some(Prepared { r, pending: Some(slot), scale: reading.scale })
        }
    }

    impl Prepared<'_> {
        pub(in super::super) fn record(&mut self, list: &ID3D12GraphicsCommandList7) -> Option<ID3D12Resource> {
            // If an RR attempt falls back to SR on a separate list, the first
            // upload must remain intact. Acquire another pair for that attempt.
            let slot = self.pending.take().or_else(|| self.r.nr_meter.take(self.r))?;
            slot.write(list, self.scale);
            let result = slot.texture.clone();
            self.r.nr_meter.0.lock().unwrap_or_else(|e| e.into_inner()).push_back((Instant::now(), slot));
            Some(result)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_does_not_disappear_when_only_neural_uplift_changes() {
        for state in [Some(true), Some(false), Some(true)] {
            assert!(wants_meter(state, true, true, 0));
        }
        assert!(!wants_meter(None, true, true, 0));
        assert!(!wants_meter(Some(true), false, true, 0));
        assert!(!wants_meter(Some(true), true, false, 0));
        assert!(!wants_meter(Some(true), true, true, 42));
    }

    #[test]
    fn only_a_single_mapped_rgba32f_title_meter_matches() {
        let good = [3,0,0,0,1,0,1,65537,2,1,0,0x100,4,0];
        assert!(is_meter(&good));
        for (i,v) in [(0,1),(4,1920),(5,1),(6,1088),(7,65538),(7,131073),(8,42),(8,34),(8,41),(9,4),(11,0),(12,0)] {
            let mut desc = good;
            desc[i] = v;
            assert!(!is_meter(&desc));
        }
    }

    #[test]
    fn validate_both_channels_and_forget_the_freed_source() {
        let mut last = Latest::default();
        assert!(last.get(0).is_none());
        let pair = |a:f32, b:f32| u64::from(a.to_bits()) | (u64::from(b.to_bits()) << 32);
        for (a,b) in [(0.,0.),(-1.,0.),(1.,1.),(1.,-1.),(1.,f32::NAN),(f32::INFINITY,0.),(f32::NAN,0.)] {
            last.sample(1, 1, pair(a,b));
            assert!(last.get(1).is_none());
        }
        last.sample(1, 2, pair(1.,0.));
        assert!((last.get(2).unwrap().scale - 0.2195122).abs()<1e-6);
        last.sample(2, 3, pair(0.25,-2.));
        last.forget(1);
        assert!((last.get(5).unwrap().scale - 0.8780488).abs()<1e-6);
        assert!(last.get(2).is_none());
        assert!(last.get(12).is_none());
        last.forget(2);
        assert!(last.get(4).is_none());
    }

    #[test]
    fn pre_exposure_is_one_only_for_a_synthesised_texture() {
        assert_eq!(pre_exposure(true, 0.375), 1.0);
        assert_eq!(pre_exposure(false, 0.375), 0.375);
    }
}
