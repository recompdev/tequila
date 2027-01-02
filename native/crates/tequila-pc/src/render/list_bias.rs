//! A pipeline's depth bias, set in the list instead of made into the pipeline (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The engine makes one pipeline for every depth bias, clamp and slope it draws a shadow's shape with, twenty for each shape: every level of the
//! shadows' quality has some of its own. They are 25,000 of the 100,914 that draw, and 1,250 shapes. D3D12 takes the three values from the list where a
//! pipeline is made for that (`D3D12_PIPELINE_STATE_FLAG_DYNAMIC_DEPTH_BIAS`, `ID3D12GraphicsCommandList9::RSSetDepthBias`), so one pipeline of the
//! card's serves all twenty:
//!
//! * [`super::pipelines`] makes, keeps and holds a shape once: with three noughts and the flag, under a name of its own;
//! * [`super::programs`] knows which values the engine's object asked for ([`of`]);
//! * [`super::recorder`] sets them behind the pipeline. (Setting a pipeline sets the values it was made with, noughts here. So they follow every
//!   time it is set, and alone where the next object has the same pipeline and other values.)
//!
//! Only a bias with a clamp goes this way. That is every shadow's, and none of the 4,506 others that have a bias: each of those is the only one of its
//! shape, so there is nothing to share, and what is kept of it on disk stays good.
//!
//! What it is good for (RTX 4080, driver 32.0.16.2114): each of the 23,750 that go took 4.2 ms of a thread when nothing was prepared, and 25 KiB on disk, so
//! 99 s of threads and 570 of 3,590 MiB less at a first start and after every new driver. A start with everything on disk has 742 of 4,550 fewer to make of
//! what was drawn with, a twentieth less of the threads' time. No less memory: the driver keeps what they have in common once (1.6 GB either way).
//! Setting another shape takes 102 ns instead of 78, another bias of the same shape 12. The card takes the same time for both (464 us, to 0.2 %).
//!
//! A card or a Windows without it keeps its pipelines as they were, and so does `LARP_PC_EH_EXTRA=0`: both kinds have their own names on disk.
//!
//! After EngineHook's `pipeline/make/depth_bias` and `console/list/depth_bias` (`dfd0ad8`, GPL-3.0-or-later).
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::desc::Graphics;
use super::formats::depth_bias;

/// The three values as `RSSetDepthBias` takes them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bias {
    pub(super) bias: f32,
    pub(super) clamp: f32,
    pub(super) slope: f32,
}

/// By the bits: what the list was told, not what compares equal.
impl PartialEq for Bias {
    fn eq(&self, other: &Bias) -> bool {
        let bits = |b: &Bias| [b.bias, b.clamp, b.slope].map(f32::to_bits);
        bits(self) == bits(other)
    }
}

/// The bias of a pipeline whose list is to set it. None: it is made into the pipeline.
pub(super) fn of(g: &Graphics) -> Option<Bias> {
    let r = &g.rasterizer;
    let steps = depth_bias(g.depth_format, r.DepthBias);
    let bias = steps as f32;
    // (Whole numbers a float does not hold would be another bias.)
    let exact = f64::from(bias) == f64::from(steps);
    let numbers = r.DepthBiasClamp.is_finite() && r.SlopeScaledDepthBias.is_finite();
    (r.DepthBiasClamp != 0.0 && numbers && exact).then_some(Bias { bias, clamp: r.DepthBiasClamp, slope: r.SlopeScaledDepthBias })
}

/// The rasterizer of the pipeline all of them share.
pub(super) fn without(r: D3D12_RASTERIZER_DESC) -> D3D12_RASTERIZER_DESC {
    D3D12_RASTERIZER_DESC { DepthBias: 0, DepthBiasClamp: 0.0, SlopeScaledDepthBias: 0.0, ..r }
}

/// Whether lists set it on this device: the card takes it, its lists have the call, and nobody wants it the old way.
pub(super) fn on(device: &ID3D12Device) -> bool {
    super::dlss_inputs::says("LARP_PC_EH_EXTRA") && can(device)
}

/// What the device says, and whether a list of its really has the interface: one that is not there would only be missed at the first shadow.
pub(super) fn can(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    // SAFETY: a plain query into our own structure; plain creations, gone at the end of this.
    unsafe {
        let asked = device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut options).cast(), size_of_val(&options) as u32);
        if asked.is_err() || !options.DynamicDepthBiasSupported.as_bool() {
            return false;
        }
        let Ok(memory) = device.CreateCommandAllocator::<ID3D12CommandAllocator>(D3D12_COMMAND_LIST_TYPE_DIRECT) else { return false };
        let list = device.CreateCommandList::<_, _, ID3D12GraphicsCommandList>(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &memory, None);
        let has = list.is_ok_and(|list| list.cast::<ID3D12GraphicsCommandList9>().is_ok() && list.Close().is_ok());
        // Not before the list is closed: a list does not hold its memory, and vkd3d-proton (Linux) ends the program at the `Close` of one whose memory
        // is gone.
        drop(memory);
        has
    }
}

/// What a recorder has told its list, and the list's interface for it.
#[derive(Default)]
pub(super) struct Told {
    /// Since a pipeline was set last.
    last: Option<Bias>,
    /// (It holds the list, so nobody else's has its address.)
    list: Option<ID3D12GraphicsCommandList9>,
}

impl Told {
    /// A pipeline was set: the list has that one's own values now.
    #[inline]
    pub(super) fn forget(&mut self) {
        self.last = None;
    }

    /// Whether the list holds exactly this.
    #[inline]
    pub(super) fn has(&self, bias: Bias) -> bool {
        self.last == Some(bias)
    }

    /// Tells the list. `false`: it cannot be told.
    pub(super) fn tell(&mut self, list: &ID3D12GraphicsCommandList7, bias: Bias) -> bool {
        let known = self.list.as_ref().is_some_and(|l| l.as_raw() == list.as_raw());
        if !known {
            self.list = list.cast().ok();
        }
        let Some(list) = &self.list else { return false };
        // SAFETY: the recorder's own open list.
        unsafe { list.RSSetDepthBias(bias.bias, bias.clamp, bias.slope) };
        self.last = Some(bias);
        true
    }
}

#[cfg(test)]
#[path = "list_bias_tests.rs"]
mod tests;
