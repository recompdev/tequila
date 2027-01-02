//! NVIDIA's DLSS frame generation, through the same part of the driver as DLSS ([`super::dlss`]). From Darner's `dlssfg.rs` (GPL-3.0-or-later).
//!
//! Its model is `nvngx_dlssg.dll` in one of the folders DLSS's is looked for in. Without one there the driver may take one of its own: that of driver
//! 621.40 (310.2.1) made the feature and then refused every picture (0xbad00005), where 310.9.16 made them all (RTX 5070).
use std::ffi::c_void;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::dlss::{Map, NGX, ONE, Params, held, slot, well};
use super::generate::{Inputs, MOST_BY_DLSS, View, single};

/// `NVSDK_NGX_Feature_FrameGeneration`.
const FEATURE: i32 = 11;

/// What the driver's part says of it: how many pictures to a frame at the most, or why none.
pub(super) fn able(can: Map) -> Result<u32, String> {
    let number = |name| can.get(slot::GET_I32, name);
    if number(c"FrameGeneration.NeedsUpdatedDriver").is_some_and(|v| v != 0) {
        let least = [c"FrameGeneration.MinDriverVersionMajor", c"FrameGeneration.MinDriverVersionMinor"].map(|n| can.get(slot::GET_U32, n));
        return Err(format!("the driver is too old for it (at least {least:?})"));
    }
    if number(c"FrameGeneration.Available") != Some(1) {
        let why = number(c"FrameGeneration.FeatureInitResult");
        return Err(format!("this card, driver or Windows has none, or nvngx_dlssg.dll is missing ({why:x?})"));
    }
    Ok(can.get(slot::GET_U32, c"DLSSG.MultiFrameCountMax").unwrap_or(1).clamp(1, MOST_BY_DLSS))
}

/// What a feature is made for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct For {
    pub(super) size: [u32; 2],
    pub(super) format: DXGI_FORMAT,
    pub(super) render: [u32; 2],
}

/// Goes when the last list that used it has run: whoever records with it keeps it until then.
pub(super) struct Feature {
    handle: usize,
    params: usize,
    pub(super) of: For,
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _one = held(&ONE);
        // SAFETY: made by the library for us; no list uses it any more.
        unsafe {
            (ngx.release)(self.handle as *mut c_void);
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

impl Feature {
    /// `list` is open.
    pub(super) fn new(list: &ID3D12GraphicsCommandList7, of: For) -> Result<Feature, String> {
        let ngx = NGX.get().ok_or("the driver's part is not there")?;
        let _one = held(&ONE);
        let mut params = std::ptr::null_mut();
        // SAFETY: a place for the answer.
        let said = unsafe { (ngx.allocate)(&mut params) };
        if !well(said) || params.is_null() {
            return Err(format!("no parameters ({said:#x})"));
        }
        let map = Map(params);
        for (name, value) in [
            (c"CreationNodeMask", 1),
            (c"VisibilityNodeMask", 1),
            (c"Width", of.size[0]),
            (c"Height", of.size[1]),
            (c"DLSSG.BackbufferFormat", of.format.0 as u32),
            (c"DLSSG.InternalWidth", of.render[0]),
            (c"DLSSG.InternalHeight", of.render[1]),
            (c"DLSSG.DynamicResolution", 0),
        ] {
            map.u32(name, value);
        }
        let mut handle = std::ptr::null_mut();
        // SAFETY: an open list of ours, the parameters just filled, a place for the answer.
        let said = unsafe { (ngx.create)(list.as_raw(), FEATURE, params, &mut handle) };
        if !well(said) || handle.is_null() {
            // SAFETY: made just now.
            unsafe { (ngx.destroy)(params) };
            return Err(format!("{of:?} is refused ({said:#x})"));
        }
        tracing::info!("frame generation: DLSS's is made for {of:?}");
        Ok(Feature { handle: handle as usize, params: params as usize, of })
    }
}

/// What one frame's pictures are made of.
pub(super) struct Work<'a> {
    /// The engine's picture without the interface, and where the generated ones go.
    pub(super) picture: &'a ID3D12Resource,
    pub(super) into: &'a [ID3D12Resource],
    pub(super) inputs: &'a Inputs,
    pub(super) view: &'a View,
    pub(super) earlier: &'a View,
    pub(super) reset: bool,
    /// The picture is made for a screen in HDR.
    pub(super) bright: bool,
    /// How the picture was turned after it was drawn ([`super::warp`]).
    pub(super) field: Option<&'a ID3D12Resource>,
}

/// Where the engine has drawn its interface into the picture: without being told, the model bends it with the scene.
/// (The present's side tells of it, `screen_generated.rs`: until that has such a picture nobody makes one of these.)
#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct DrawnOver<'a> {
    /// The same picture without it, of the same size and format.
    pub(super) without: &'a ID3D12Resource,
    /// How much of each pixel it covers, in red, of the picture's size.
    pub(super) cover: Option<&'a ID3D12Resource>,
}

/// `LARP_FG_HUDLESS`, `LARP_FG_UI_ALPHA`: whether the model is told of either.
fn tells() -> [bool; 2] {
    static ON: std::sync::OnceLock<[bool; 2]> = std::sync::OnceLock::new();
    *ON.get_or_init(|| ["LARP_FG_HUDLESS", "LARP_FG_UI_ALPHA"].map(super::dlss_inputs::says))
}

/// Opt-in `LARP_FG_CAMERA=projection`: identity prev/curr clip matrices and
/// origin/unit axes (looking down -Z, right-handed); default stays `real`.
pub(super) fn projection_camera() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_FG_CAMERA").ok().as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref(),
            Some("projection" | "proj")
        )
    })
}

impl Feature {
    /// Records all of them; the picture has no interface in it.
    ///
    /// # Safety
    /// `list` is open; all textures lie for it as the library wants them (what it reads for shaders to read, what it writes for them to write), and
    /// live, as does the feature, until the list has run.
    pub(super) unsafe fn record(&self, list: &ID3D12GraphicsCommandList7, work: &Work) -> Result<(), String> {
        // SAFETY: the caller's.
        unsafe { self.record_with(list, work, None) }
    }

    /// The same for a picture that may have the interface in it.
    ///
    /// # Safety
    /// As [`Feature::record`]; the interface's textures are read too.
    pub(super) unsafe fn record_with(&self, list: &ID3D12GraphicsCommandList7, work: &Work, interface: Option<DrawnOver>) -> Result<(), String> {
        let [hudless, covers] = tells();
        let interface = interface.filter(|_| hudless);
        let ngx = NGX.get().ok_or("the driver's part is not there")?;
        let map = Map(self.params as *mut Params);
        let (said, view) = (&work.inputs.said, work.view);
        let (to_clip, from_clip) = (single(&view.to_clip), single(&view.from_clip));
        let same: [[f32; 4]; 4] = std::array::from_fn(|i| std::array::from_fn(|j| f32::from(u8::from(i == j))));
        let proj_only = projection_camera();
        let (to_earlier, from_earlier) = if proj_only {
            (same, same)
        } else {
            (single(&view.to(work.earlier)), single(&work.earlier.to(view)))
        };
        let _one = held(&ONE);
        for (name, texture) in [(c"DLSSG.Backbuffer", work.picture), (c"DLSSG.MVecs", &work.inputs.copies.vectors), (c"DLSSG.Depth", &work.inputs.copies.depth)] {
            map.resource(name, texture.as_raw());
        }
        for name in [c"DLSSG.UI", c"DLSSG.OutputReal", c"DLSSG.OutputDisableInterpolation"] {
            map.resource(name, std::ptr::null_mut());
        }
        let cover = interface.and_then(|i| i.cover).filter(|_| covers);
        for (texture, [name, x, y, w, h]) in [
            (interface.map(|i| i.without), [c"DLSSG.HUDLess", c"DLSSG.HUDLessSubrectBaseX", c"DLSSG.HUDLessSubrectBaseY", c"DLSSG.HUDLessSubrectWidth", c"DLSSG.HUDLessSubrectHeight"]),
            (cover, [c"DLSSG.UIAlpha", c"DLSSG.UIAlphaSubrectBaseX", c"DLSSG.UIAlphaSubrectBaseY", c"DLSSG.UIAlphaSubrectWidth", c"DLSSG.UIAlphaSubrectHeight"]),
        ] {
            map.resource(name, texture.map_or(std::ptr::null_mut(), |t| t.as_raw()));
            let [width, height] = if texture.is_some() { self.of.size } else { [0; 2] };
            for (name, value) in [(x, 0), (y, 0), (w, width), (h, height)] {
                map.u32(name, value);
            }
        }
        map.resource(c"DLSSG.BidirectionalDistortionField", work.field.map_or(std::ptr::null_mut(), |f| f.as_raw()));
        for (name, matrix) in [
            (c"DLSSG.CameraViewToClip", &to_clip),
            (c"DLSSG.ClipToCameraView", &from_clip),
            (c"DLSSG.ClipToLensClip", &same),
            (c"DLSSG.ClipToPrevClip", &to_earlier),
            (c"DLSSG.PrevClipToClip", &from_earlier),
        ] {
            map.pointer(name, matrix.as_ptr().cast());
        }
        let or_one = |v: f32| if v == 0.0 { 1.0 } else { v };
        let [right, up, forward, at] = if proj_only {
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.0, 0.0]]
        } else {
            view.axes()
        };
        for (name, value) in [
            // (On the screen: twice as much, and upwards.)
            (c"DLSSG.JitterOffsetX", 2.0 * said.jitter[0] / said.render[0].max(1) as f32),
            (c"DLSSG.JitterOffsetY", -2.0 * said.jitter[1] / said.render[1].max(1) as f32),
            (c"DLSSG.MvecScaleX", or_one(said.vectors_scale[0])),
            (c"DLSSG.MvecScaleY", or_one(said.vectors_scale[1])),
            (c"DLSSG.CameraPinholeOffsetX", 0.0),
            (c"DLSSG.CameraPinholeOffsetY", 0.0),
            (c"DLSSG.CameraPosX", at[0]),
            (c"DLSSG.CameraPosY", at[1]),
            (c"DLSSG.CameraPosZ", at[2]),
            (c"DLSSG.CameraUpX", up[0]),
            (c"DLSSG.CameraUpY", up[1]),
            (c"DLSSG.CameraUpZ", up[2]),
            (c"DLSSG.CameraRightX", right[0]),
            (c"DLSSG.CameraRightY", right[1]),
            (c"DLSSG.CameraRightZ", right[2]),
            (c"DLSSG.CameraFwdX", forward[0]),
            (c"DLSSG.CameraFwdY", forward[1]),
            (c"DLSSG.CameraFwdZ", forward[2]),
            (c"DLSSG.CameraNear", view.near),
            (c"DLSSG.CameraFar", view.far),
            (c"DLSSG.CameraFOV", view.fov),
            (c"DLSSG.CameraAspectRatio", view.aspect),
        ] {
            map.f32(name, value);
        }
        for (name, value) in [
            (c"DLSSG.MultiFrameCount", work.into.len() as u32),
            (c"DLSSG.ColorBuffersHDR", work.bright.into()),
            (c"DLSSG.DepthInverted", said.inverted.into()),
            (c"DLSSG.CameraMotionIncluded", 1),
            (c"DLSSG.NotRenderingGameFrames", 0),
            (c"DLSSG.OrthoProjection", 0),
            (c"DLSSG.MvecDilated", 0),
            (c"DLSSG.MvecJittered", said.vectors_jittered.into()),
            (c"DLSSG.MenuDetectionEnabled", 0),
            // (Not said, the library's log complains of it.)
            (c"DLSSG.BackbufferSubrectBaseX", 0),
            (c"DLSSG.BackbufferSubrectBaseY", 0),
            (c"DLSSG.BackbufferSubrectWidth", self.of.size[0]),
            (c"DLSSG.BackbufferSubrectHeight", self.of.size[1]),
            // (The engine's textures may be larger than what a frame uses.)
            (c"DLSSG.MVecsSubrectBaseX", 0),
            (c"DLSSG.MVecsSubrectBaseY", 0),
            (c"DLSSG.MVecsSubrectWidth", said.vectors_size[0]),
            (c"DLSSG.MVecsSubrectHeight", said.vectors_size[1]),
            (c"DLSSG.DepthSubrectBaseX", 0),
            (c"DLSSG.DepthSubrectBaseY", 0),
            (c"DLSSG.DepthSubrectWidth", said.render[0]),
            (c"DLSSG.DepthSubrectHeight", said.render[1]),
        ] {
            map.u32(name, value);
        }
        for (i, into) in work.into.iter().enumerate() {
            map.resource(c"DLSSG.OutputInterpolated", into.as_raw());
            map.u32(c"DLSSG.MultiFrameIndex", i as u32 + 1);
            map.u32(c"DLSSG.Reset", u32::from(work.reset && i == 0));
            // SAFETY: the caller's; the matrices live until the call returns.
            let went = unsafe { (ngx.evaluate)(list.as_raw(), self.handle as *const c_void, map.0, std::ptr::null()) };
            if !well(went) {
                return Err(format!("the library refuses a picture ({went:#x})"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::generate::{Copies, Lie, M4, Said, turn};
    use super::super::passes::texture;
    use super::super::testgpu::Gpu;
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn the_library_makes_pictures_between_two_with_the_interface_in_them_or_not() {
        let gpu = Gpu::get().expect("a card");
        println!("{:?}", super::super::dlss::prepare(&gpu.device, &super::super::nvidia_files::folders()));
        let (size, render) = ([3840, 2160], [2560, 1440]);
        let format = DXGI_FORMAT_R10G10B10A2_UNORM;
        let of = |size, format| texture(&gpu.device, size, format).unwrap();
        let [picture, without, into] = [(); 3].map(|()| of(size, format));
        let cover = of(size, DXGI_FORMAT_R8_UNORM);
        let copies = std::sync::Arc::new(Copies::for_tests(of(render, DXGI_FORMAT_R32_FLOAT), of(render, DXGI_FORMAT_R16G16_FLOAT)));
        let said =
            Said { render, vectors_size: render, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: false, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
        let same: M4 = std::array::from_fn(|i| std::array::from_fn(|j| f64::from(u8::from(i == j))));
        let view = View { to_world: same, from_world: same, to_clip: same, from_clip: same, near: 0.1, far: 1000.0, fov: 1.0, aspect: 16.0 / 9.0 };
        let inputs = Inputs { copies, moves: true, said, view: None, consumed: Default::default() };
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(l, For { size, format, render }));
        let feature = feature.expect("a feature");
        let into = [into];
        for (i, interface) in [None, Some((&without, None)), Some((&without, Some(&cover))), None].into_iter().enumerate() {
            let work = Work { picture: &picture, into: &into, inputs: &inputs, view: &view, earlier: &view, reset: i == 0, bright: true, field: None };
            let reads = [&picture, &without, &cover, &inputs.copies.depth, &inputs.copies.vectors];
            let mut done = Err(String::new());
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| unsafe {
                turn(l, &reads, Lie::Home, Lie::Read);
                turn(l, &[&into[0]], Lie::Home, Lie::Written);
                done = feature.record_with(l, &work, interface.map(|(without, cover)| DrawnOver { without, cover }));
                turn(l, &[&into[0]], Lie::Written, Lie::Home);
                turn(l, &reads, Lie::Read, Lie::Home);
            });
            done.expect("a picture");
        }
    }
}
