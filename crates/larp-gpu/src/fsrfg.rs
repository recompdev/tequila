//! AMD FSR frame generation: the second of [`crate::dlssfg`]'s two
//! generators, through AMD's runtime ([`crate::ffx`]), which runs the newest
//! version the card has (FSR 4's frame generation on the cards that have
//! it, else FSR 3.1's frame interpolation). It generates one frame to each
//! of the title's.
//!
//! It is driven by hand (`frame-interpolation-api.md`, "Dispatch frame
//! generation"): AMD's replacement swap chain is not made, since
//! [`crate::dlssfg`] shows and paces the pictures itself. The configuration
//! and the preparation name `FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY`
//! (the generation has no flags), which keeps the
//! context off the swap chain, as AMD's sample does where it has no
//! replacement swap chain (`fsrapirendermodule.cpp`).
//!
//! A frame of the title's is given to it by three calls, in the order FSR 4
//! requires (`frame-interpolation-ml.md`, "Call order"), all recorded at the
//! title's present on [`crate::dlssfg`]'s list, on the graphics queue
//! (no asynchronous work): the configuration; the preparation, with the
//! frame's depth, motion vectors, jitter and camera, as the title gives
//! them to its own FidelityFX upscaler; and the generation, with the
//! title's picture in and the frame before it out. The three name one
//! frame number, one more than the last frame's: any other step, or a
//! reset, starts the generation anew.
//!
//! The context is not thread-safe (`frame-interpolation-api.md`, "Thread
//! safety"): it is made, used and destroyed under [`crate::dlssfg`]'s lock
//! of its presenting side.

mod car;
mod passes;

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
};
use windows::core::Interface;

use crate::ffx::{self, Header, OK, Resource};

/// `FfxApiCreateContextFramegenerationFlags`.
const MOTION_VECTORS_AT_OUTPUT: u32 = 1 << 1;
const MOTION_VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const HIGH_DYNAMIC_RANGE: u32 = 1 << 5;

/// `FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY`.
const NO_SWAP_CHAIN: u32 = 1 << 3;

/// `FFX_FRAMEGENERATION_VERSION`: the headers these descriptions are from
/// (4.0.2).
const HEADERS_VERSION: u32 = (4 << 22) | 2;

/// `FfxApiBackbufferTransferFunction`.
const TRANSFER_SRGB: u32 = 0;
const TRANSFER_PQ: u32 = 1;
const TRANSFER_SCRGB: u32 = 2;

/// `ffxCreateContextDescFrameGeneration`.
#[repr(C)]
struct CreateDesc {
    header: Header,
    flags: u32,
    display: [u32; 2],
    max_render: [u32; 2],
    format: u32,
}

/// `ffxCreateContextDescFrameGenerationVersion`.
#[repr(C)]
struct CreateVersion {
    header: Header,
    version: u32,
}

/// `FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION_REGISTERDISTORTIONRESOURCE`.
const DISTORTED_BETWEEN: u64 = 0x0002_0008;
/// `FFX_API_RESOURCE_STATE_COMMON`.
const STATE_COMMON: u32 = 1;

/// `ffxConfigureDescFrameGenerationRegisterDistortionFieldResource`.
#[repr(C)]
struct DistortedBetween {
    header: Header,
    field: Resource,
}
const _: () = assert!(size_of::<DistortedBetween>() == 64);

/// `ffxConfigureDescFrameGeneration`.
#[repr(C)]
struct Configure {
    header: Header,
    swap_chain: *mut c_void,
    present_callback: *const c_void,
    present_callback_context: *mut c_void,
    generation_callback: *const c_void,
    generation_callback_context: *mut c_void,
    enabled: bool,
    allow_async: bool,
    hudless: Resource,
    flags: u32,
    only_generated: bool,
    rect: [i32; 4],
    frame: u64,
}

/// `ffxDispatchDescFrameGenerationPrepareV2`.
#[repr(C)]
struct Prepare {
    header: Header,
    frame: u64,
    flags: u32,
    list: *mut c_void,
    render: [u32; 2],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    frame_ms: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    meters: f32,
    depth: Resource,
    vectors: Resource,
    position: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
}

/// `ffxDispatchDescFrameGeneration`.
#[repr(C)]
struct Generate {
    header: Header,
    list: *mut c_void,
    picture: Resource,
    outputs: [Resource; 4],
    count: u32,
    reset: bool,
    transfer: u32,
    luminance: [f32; 2],
    rect: [i32; 4],
    frame: u64,
}

/// `FfxApiEffectMemoryUsage` and `ffxQueryDescFrameGenerationGetGPUMemoryUsage`.
#[repr(C)]
#[derive(Default)]
struct MemoryUsage {
    total: u64,
    aliasable: u64,
}

#[repr(C)]
struct MemoryQuery {
    header: Header,
    usage: *mut MemoryUsage,
}

// The headers' layouts on x64.
const _: () = {
    assert!(std::mem::size_of::<Resource>() == 48);
    assert!(std::mem::size_of::<CreateDesc>() == 40);
    assert!(std::mem::size_of::<Configure>() == 144);
    assert!(std::mem::size_of::<Prepare>() == 232);
    assert!(std::mem::size_of::<Generate>() == 312);
};

/// The context's creation flags for these inputs and pictures; a context
/// is made again when they change.
pub(crate) fn flags(depth_inverted: bool, vectors_jittered: bool, vectors_at_output: bool, picture: DXGI_FORMAT) -> u32 {
    let mut flags = 0;
    for (on, flag) in [
        (depth_inverted, DEPTH_INVERTED),
        (vectors_jittered, MOTION_VECTORS_JITTERED),
        (vectors_at_output, MOTION_VECTORS_AT_OUTPUT),
        (hdr(picture), HIGH_DYNAMIC_RANGE),
    ] {
        if on {
            flags |= flag;
        }
    }
    flags
}

/// The swap chain's colour space is left at DXGI's default, which for a
/// half-float picture is linear scRGB: the one picture format of ours that
/// is high dynamic range (or HDR10 PQ where the title runs HDR output).
/// Also what DLSS-G's `DLSSG.ColorBuffersHDR` means ([`crate::dlssfg`]).
pub(crate) fn hdr(picture: DXGI_FORMAT) -> bool {
    picture == DXGI_FORMAT_R16G16B16A16_FLOAT
        || (picture == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active())
}

fn transfer_and_luminance(picture: DXGI_FORMAT) -> (u32, [f32; 2]) {
    if picture == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active() {
        (TRANSFER_PQ, [0.0, 10000.0])
    } else if picture == DXGI_FORMAT_R16G16B16A16_FLOAT {
        (TRANSFER_SCRGB, [0.0, 80.0])
    } else {
        (TRANSFER_SRGB, [0.0, 0.0])
    }
}

/// Why a context for pictures of `size` in the runtime's surface format
/// `format`, from inputs of `render` at most, is not asked of the runtime,
/// if it is not: a size of nothing, inputs larger than the pictures or a
/// format the runtime has no name for (0). What it would make of such a
/// description it does not always return as an error.
fn unfit_context(size: [u32; 2], render: [u32; 2], format: u32) -> Option<String> {
    let [w, h] = size;
    let [rw, rh] = render;
    if w == 0 || h == 0 || rw == 0 || rh == 0 {
        return Some(format!("a size of nothing (pictures {w}x{h}, inputs {rw}x{rh})"));
    }
    if rw > w || rh > h {
        return Some(format!("inputs of {rw}x{rh}, larger than the pictures of {w}x{h}"));
    }
    if format == 0 {
        return Some("a picture format the runtime has no name for".to_owned());
    }
    None
}

/// Why a frame is not given to a context made for pictures of `size` and
/// inputs of `max_render` at most, if it is not: its pictures and inputs
/// are not of the sizes the context was made for, or its depth or motion
/// vector texture is smaller than the part of it the frame uses (the
/// runtime would read outside it).
fn unfit_frame(
    size: [u32; 2],
    max_render: [u32; 2],
    frame: [u32; 2],
    render: [u32; 2],
    depth: [u32; 2],
    vectors: [u32; 2],
    picture: [u32; 2],
    output: [u32; 2],
) -> Option<String> {
    let fits = |inner: [u32; 2], outer: [u32; 2]| inner[0] <= outer[0] && inner[1] <= outer[1];
    let text = |s: [u32; 2]| format!("{}x{}", s[0], s[1]);
    if frame != size || picture != size || output != size {
        return Some(format!(
            "pictures of {} (ours {} and {}) given to a context made for {}",
            text(frame),
            text(picture),
            text(output),
            text(size)
        ));
    }
    if render[0] == 0 || render[1] == 0 || !fits(render, max_render) {
        return Some(format!("inputs of {} given to a context made for {} at most", text(render), text(max_render)));
    }
    if !fits(render, depth) || !fits(render, vectors) {
        return Some(format!(
            "inputs of {} in a depth texture of {} and a motion vector texture of {}",
            text(render),
            text(depth),
            text(vectors)
        ));
    }
    None
}

/// The width and height of a texture.
fn dims(texture: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    [u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height]
}

/// Whether a captured pre-UI hudless texture matches this FSR FG frame's
/// picture dimensions and format (adapted from larp-more-better v0.6.3,
/// GPL-3.0-or-later).
fn hudless_fits(
    tex_size: [u32; 2],
    tex_format: DXGI_FORMAT,
    frame_size: [u32; 2],
    frame_format: DXGI_FORMAT,
) -> bool {
    tex_size == frame_size && tex_format == frame_format
}

/// A frame generation context of the runtime's.
pub(crate) struct Context {
    handle: ffx::Context,
    /// The pictures' size and the largest inputs it was made for.
    size: [u32; 2],
    max_render: [u32; 2],
    /// The number of the next frame given to it.
    next: AtomicU64,
    /// Keeps the last two hudless captures leased while FSR FG's GPU lists
    /// read them, preventing `crate::hudless`'s 4-slot ring from reusing a
    /// slot still in flight.
    hudless_held: Mutex<[Option<Arc<ID3D12Resource>>; 2]>,
    /// The version the runtime runs for it, as it names it.
    pub(crate) provider: String,
    /// The card memory it took, in bytes (0: not said).
    pub(crate) memory: u64,
    flags: u32,
    ours: passes::Ours,
    car: Mutex<Option<car::Car>>,
}

// SAFETY: the runtime's handle, used under [`crate::dlssfg`]'s lock.
unsafe impl Send for Context {}
// SAFETY: as above.
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        let Some(api) = ffx::api() else { return };
        // Every list of ours that named the context has run (as for NGX's
        // feature, `crate::dlssfg`). The SDK's shutdown configures the
        // context off first to flush its replacement swap chain's work,
        // which there is none of here.
        // SAFETY: a context the runtime made.
        let result = unsafe { (api.destroy)(&mut self.handle, std::ptr::null()) };
        if result != OK {
            tracing::warn!(result, "FSR frame generation: the context could not be destroyed");
        }
    }
}

/// What one generation is given.
pub(crate) struct Frame<'a> {
    /// The swap chain the pictures are shown on.
    pub swap_chain: *mut c_void,
    /// Our copies of the frame's depth and motion vectors, in the state of
    /// a shader's read outside the pixel stage.
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    /// The title's picture, in the same state; and the generated one's
    /// texture, in the state of unordered access. Each is left as it was.
    pub picture: &'a ID3D12Resource,
    pub output: &'a ID3D12Resource,
    pub size: [u32; 2],
    pub format: DXGI_FORMAT,
    pub render: [u32; 2],
    /// As the title gives them to its upscaler: jitter in render pixels,
    /// the motion vectors' scale to pixels, the two plane distances in its
    /// order and the vertical field of view in radians.
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub planes: [f32; 2],
    pub fov: f32,
    pub frame_ms: f32,
    pub reset: bool,
    /// The camera in the world: its position and its unit axes.
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
}

impl Context {
    /// A context for pictures of `size` and `format`, from inputs of
    /// `render` at most, with creation `flags` ([`flags`]).
    pub(crate) fn make(size: [u32; 2], format: DXGI_FORMAT, render: [u32; 2], flags: u32) -> Result<Context, String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        if ffx::device_removed() {
            return Err("the host device is removed".to_owned());
        }
        if let Some(why) = unfit_context(size, render, ffx::surface_format(format)) {
            return Err(format!("the context is not asked for: {why}"));
        }
        let host = crate::host::host().ok_or("no host device")?;
        let mut backend = ffx::backend().ok_or("no host device")?;
        // The runtime's pick first (FSR 4's frame generation where the card
        // has it), then each FSR 3.x it offers (`ffx::attempts`).
        let offered = ffx::versions(ffx::CREATE_FRAMEGENERATION);
        let mut ours = passes::Ours::default();
        let (result, mut handle, forced) = ffx::create_with_fallback(&offered, None, |over| {
            // The chain: frame generation -> version -> backend -> [override].
            backend.header.next = over.map_or(std::ptr::null_mut(), |o| &mut o.header);
            let mut version = CreateVersion {
                header: Header { kind: ffx::CREATE_FRAMEGENERATION_VERSION, next: &mut backend.header },
                version: HEADERS_VERSION,
            };
            let mut desc = CreateDesc {
                header: Header { kind: ffx::CREATE_FRAMEGENERATION, next: &mut version.header },
                flags,
                display: size,
                max_render: render,
                format: ffx::surface_format(format),
            };
            let mut handle: ffx::Context = std::ptr::null_mut();
            // SAFETY: a chain of descriptions that live until the call returns;
            // no allocation callbacks.
            let (result, attempt_ours) = passes::making(
                &host.device,
                flags & car::INVERTED != 0,
                passes::wanted(),
                || unsafe { (api.create)(&mut handle, &mut desc.header, std::ptr::null()) },
            );
            ours = attempt_ours;
            (result, handle)
        });
        if result != OK || handle.is_null() {
            return Err(format!("the context could not be made (FidelityFX {result})"));
        }
        let car = if ours.car() {
            match car::Car::new(&host.device) {
                Ok(c) => Some(c),
                Err(why) => {
                    tracing::warn!("FSR FG car-fix mask disabled: {why}");
                    None
                }
            }
        } else {
            None
        };
        if let Some(id) = forced {
            tracing::info!(
                version = offered.iter().find(|(v, _)| *v == id).map_or("?", |(_, n)| n.as_str()),
                "FSR frame generation: the runtime's own pick was refused; made with an FSR 3.x provider instead"
            );
        }
        let provider = ffx::provider(&mut handle).unwrap_or_else(|| "?".to_owned());
        let mut usage = MemoryUsage::default();
        let mut query = MemoryQuery { header: Header::new(ffx::QUERY_FRAMEGENERATION_GPU_MEMORY_USAGE), usage: &mut usage };
        // SAFETY: a context the runtime made; it writes the usage.
        let memory = if unsafe { (api.query)(&mut handle, &mut query.header) } == OK { usage.total } else { 0 };
        Ok(Context {
            handle,
            size,
            max_render: render,
            next: AtomicU64::new(0),
            hudless_held: Mutex::new([None, None]),
            provider,
            memory,
            flags,
            ours,
            car: Mutex::new(car),
        })
    }

    /// Records the generation of the frame before `f`'s picture on `list`;
    /// Err: the call that failed and its code.
    pub(crate) fn generate(&self, list: &ID3D12GraphicsCommandList, f: &Frame) -> Result<(), String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        if ffx::device_removed() {
            return Err("the host device is removed".to_owned());
        }
        let unfit = unfit_frame(
            self.size,
            self.max_render,
            f.size,
            f.render,
            dims(f.depth),
            dims(f.vectors),
            dims(f.picture),
            dims(f.output),
        );
        if let Some(why) = unfit {
            return Err(format!("the frame is not given to the context: {why}"));
        }
        let frame = self.next.fetch_add(1, Relaxed);
        let rect = [0, 0, f.size[0] as i32, f.size[1] as i32];
        let mut handle = self.handle;
        // Pre-UI hudless capture from `crate::hudless` (adapted from
        // larp-more-better v0.6.3, GPL-3.0-or-later): rests in COPY_DEST,
        // bracketed to NON_PIXEL_SHADER_RESOURCE around FSR FG evaluation.
        let hudless = crate::hudless::latest().filter(|t| {
            // SAFETY: live D3D12 texture leased by Arc.
            let desc = unsafe { t.GetDesc() };
            let tex_size = [u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height];
            hudless_fits(tex_size, desc.Format, f.size, f.format)
        });
        if let Some(ref tex) = hudless {
            // SAFETY: `list` is open; `tex` rests in `COPY_DEST` in `hudless`.
            unsafe {
                list.ResourceBarrier(&[crate::host::transition(
                    tex,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                )]);
            }
        }
        let outcome = (|| -> Result<(), String> {
            let car_field = if self.ours.car() {
                if let Some(host) = crate::host::host() {
                    let mut guard = self.car.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(car) = guard.as_mut() {
                        let of = car::Of {
                            depth: f.depth,
                            motion: f.vectors,
                            render: f.render,
                            motion_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
                            flags: self.flags,
                            angle: f.fov,
                            reset: f.reset,
                        };
                        // SAFETY: live device and open command list; textures stay alive until list completes.
                        match unsafe { car.find(&host.device, list, &of) } {
                            Ok(tex) => Some(tex),
                            Err(why) => {
                                tracing::debug!("fgcar skipped frame: {why}");
                                None
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let mut distortion = self.ours.car().then(|| DistortedBetween {
                header: Header::new(DISTORTED_BETWEEN),
                field: car_field
                    .as_ref()
                    .map_or(Resource::NONE, |tex| ffx::resource(tex, STATE_COMMON)),
            });
            let configure = Configure {
                header: Header {
                    kind: ffx::CONFIGURE_FRAMEGENERATION,
                    next: distortion
                        .as_mut()
                        .map_or(std::ptr::null_mut(), |d| (&raw mut d.header).cast()),
                },
                swap_chain: f.swap_chain,
                present_callback: std::ptr::null(),
                present_callback_context: std::ptr::null_mut(),
                generation_callback: std::ptr::null(),
                generation_callback_context: std::ptr::null_mut(),
                enabled: true,
                allow_async: false,
                hudless: hudless
                    .as_deref()
                    .map_or(Resource::NONE, |t| ffx::resource(t, ffx::STATE_COMPUTE_READ)),
                flags: NO_SWAP_CHAIN,
                only_generated: false,
                rect,
                frame,
            };
            // SAFETY: a context the runtime made and a description that lives
            // until the call returns.
            let result = unsafe { (api.configure)(&mut handle, &configure.header) };
            if result != OK {
                return Err(format!("configuring returned FidelityFX {result}"));
            }
            let prepare = Prepare {
                header: Header::new(ffx::DISPATCH_FRAMEGENERATION_PREPARE_V2),
                frame,
                flags: NO_SWAP_CHAIN,
                list: list.as_raw(),
                render: f.render,
                jitter: f.jitter,
                vectors_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
                frame_ms: f.frame_ms,
                reset: f.reset,
                near: f.planes[0],
                far: f.planes[1],
                fov: f.fov,
                // As AMD's sample: the runtime's own unit.
                meters: 0.0,
                depth: ffx::resource(f.depth, ffx::STATE_COMPUTE_READ),
                vectors: ffx::resource(f.vectors, ffx::STATE_COMPUTE_READ),
                position: f.position,
                up: f.up,
                right: f.right,
                forward: f.forward,
            };
            // SAFETY: as above; an open list of ours and live textures.
            let result = unsafe { (api.dispatch)(&mut handle, &prepare.header) };
            if result != OK {
                return Err(format!("the preparation returned FidelityFX {result}"));
            }
            let mut outputs = [Resource::NONE; 4];
            outputs[0] = ffx::resource(f.output, ffx::STATE_UNORDERED_ACCESS);
            let (transfer, luminance) = transfer_and_luminance(f.format);
            let generate = Generate {
                header: Header::new(ffx::DISPATCH_FRAMEGENERATION),
                list: list.as_raw(),
                picture: ffx::resource(f.picture, ffx::STATE_COMPUTE_READ),
                outputs,
                count: 1,
                reset: f.reset,
                transfer,
                luminance,
                rect,
                frame,
            };
            // SAFETY: as above.
            let result = unsafe { (api.dispatch)(&mut handle, &generate.header) };
            if result != OK {
                return Err(format!("the generation returned FidelityFX {result}"));
            }
            Ok(())
        })();
        if let Some(tex) = hudless {
            // SAFETY: restore `tex` back to its `COPY_DEST` resting state on
            // every exit path so subsequent `hudless::before_target_draw`
            // copies stay state-valid.
            unsafe {
                list.ResourceBarrier(&[crate::host::transition(
                    &tex,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
            }
            self.hudless_held.lock().unwrap_or_else(|e| e.into_inner())[(frame as usize) & 1] = Some(tex);
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::{unfit_context, unfit_frame};

    #[test]
    fn a_context_is_asked_only_for_sizes_and_a_format_it_can_take() {
        // The run that crashed: 2560x1440 pictures (R8G8B8A8_UNORM, 10 to
        // the runtime) from FSR Quality's 1712x960.
        assert_eq!(unfit_context([2560, 1440], [1712, 960], 10), None);
        assert_eq!(unfit_context([2560, 1440], [2560, 1440], 10), None);
        assert!(unfit_context([0, 1440], [1712, 960], 10).is_some());
        assert!(unfit_context([2560, 1440], [1712, 0], 10).is_some());
        assert!(unfit_context([1712, 960], [2560, 1440], 10).is_some());
        assert!(unfit_context([2560, 1440], [1712, 960], 0).is_some());
    }

    #[test]
    fn a_frame_is_given_only_as_the_context_was_made() {
        let (size, render) = ([2560, 1440], [1712, 960]);
        // Inputs in textures of the render size or larger (the part the
        // frame uses at their top left), motion vectors at either size.
        assert_eq!(unfit_frame(size, render, size, render, render, render, size, size), None);
        assert_eq!(unfit_frame(size, render, size, render, size, size, size, size), None);
        assert_eq!(unfit_frame(size, render, size, [1280, 720], render, render, size, size), None);
        // Pictures of another size than the context's, or ours not of it.
        assert!(unfit_frame(size, render, [3840, 2160], render, render, render, size, size).is_some());
        assert!(unfit_frame(size, render, size, render, render, render, [3840, 2160], size).is_some());
        assert!(unfit_frame(size, render, size, render, render, render, size, render).is_some());
        // Inputs past the most the context was made for, or of nothing.
        assert!(unfit_frame(size, render, size, [1968, 1104], size, size, size, size).is_some());
        assert!(unfit_frame(size, render, size, [0, 960], render, render, size, size).is_some());
        // A depth or motion vector texture smaller than the part used.
        assert!(unfit_frame(size, render, size, render, [1280, 720], render, size, size).is_some());
        assert!(unfit_frame(size, render, size, render, render, [1712, 720], size, size).is_some());
    }

    #[test]
    fn hudless_capture_is_accepted_only_when_size_and_format_match() {
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM,
        };
        assert!(super::hudless_fits(
            [2560, 1440],
            DXGI_FORMAT_R8G8B8A8_UNORM,
            [2560, 1440],
            DXGI_FORMAT_R8G8B8A8_UNORM,
        ));
        assert!(!super::hudless_fits(
            [1920, 1080],
            DXGI_FORMAT_R8G8B8A8_UNORM,
            [2560, 1440],
            DXGI_FORMAT_R8G8B8A8_UNORM,
        ));
        assert!(!super::hudless_fits(
            [2560, 1440],
            DXGI_FORMAT_R10G10B10A2_UNORM,
            [2560, 1440],
            DXGI_FORMAT_R8G8B8A8_UNORM,
        ));
    }

    /// Frames of a moving pattern generated on the graphics queue and on a
    /// dedicated compute queue (`crate::fgqueue`, `LARP_FG_QUEUE`), alone and
    /// beside work on the graphics queue: bit-exact output. Requires AMD's
    /// FidelityFX runtime (`LARP_FSR_PATH`).
    #[test]
    #[ignore = "requires a D3D12 hardware device and AMD's FidelityFX runtime, run alone"]
    fn a_compute_queue_generates_the_same_pictures() {
        use super::{Context, Frame};
        use crate::fgqueue::{Runner, WaitStatus};
        use crate::host::transition;
        use std::time::Instant;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        const FRAMES: usize = 6;
        let host = crate::host::host().expect("D3D12 device");
        let device = &host.device;
        println!("runtime: {}", crate::ffx::prepare().expect("AMD FidelityFX runtime"));
        let (size, render) = ([1920u32, 1080u32], [1280u32, 720u32]);
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let texture = |[w, h]: [u32; 2], format, flags, state| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: w.into(),
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            crate::dlssfg::texture(&desc, state).unwrap()
        };
        let buffer = |bytes: u64, kind, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
            made.unwrap()
        };
        let pitch = |w: u32| (w * 4).next_multiple_of(256);
        // SAFETY (all below): live objects owned by this test, synchronized via fences between queues.
        let copy = |list: &ID3D12GraphicsCommandList, buf: &ID3D12Resource, tex: &ID3D12Resource, [w, h]: [u32; 2], format, up: bool| unsafe {
            let mut place = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(buf),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                ..Default::default()
            };
            place.Anonymous.PlacedFootprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: pitch(w) },
            };
            let mut image = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(tex),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                ..Default::default()
            };
            image.Anonymous.SubresourceIndex = 0;
            let (to, from) = if up { (&image, &place) } else { (&place, &image) };
            list.CopyTextureRegion(to, 0, 0, 0, from, None);
        };
        let fill = |[w, h]: [u32; 2], texel: &dyn Fn(u32, u32) -> u32| {
            let made = buffer(u64::from(pitch(w)) * u64::from(h), D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut at = std::ptr::null_mut();
            unsafe { made.Map(0, None, Some(&mut at)) }.unwrap();
            for y in 0..h {
                let row = unsafe { std::slice::from_raw_parts_mut(at.cast::<u32>().add((pitch(w) / 4 * y) as usize), w as usize) };
                row.iter_mut().enumerate().for_each(|(x, t)| *t = texel(x as u32, y));
            }
            made
        };
        let graphics = &unsafe { device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
        let mut setup = Runner::new(device, graphics).unwrap();
        let depth = texture(render, DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_STATE_COPY_DEST);
        let vectors = texture(render, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let depth_from = fill(render, &|x, y| (0.05 + 0.4 * (x / 160 + y / 90) as f32 / 16.0).to_bits());
        let vectors_from = fill(render, &|_, _| 0xC555);
        let pictures: Vec<_> = (0..FRAMES as u32)
            .map(|n| {
                let from = fill(size, &|x, y| {
                    let x = x.wrapping_sub(n * 8);
                    0xFF00_0000 | (x / 32 ^ y / 32).wrapping_mul(0x0035_4B1D) & 0x00FF_FFFF
                });
                (texture(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_DEST), from)
            })
            .collect();
        assert!(setup.run(device, |list| unsafe {
            copy(list, &depth_from, &depth, render, DXGI_FORMAT_R32_FLOAT, true);
            copy(list, &vectors_from, &vectors, render, DXGI_FORMAT_R16G16_FLOAT, true);
            let mut done = vec![
                transition(&depth, D3D12_RESOURCE_STATE_COPY_DEST, read),
                transition(&vectors, D3D12_RESOURCE_STATE_COPY_DEST, read),
            ];
            for (picture, from) in &pictures {
                copy(list, from, picture, size, format, true);
                done.push(transition(picture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON));
            }
            list.ResourceBarrier(&done);
        }));
        assert_eq!(setup.wait(), WaitStatus::Complete);
        let context = || Context::make(size, format, render, super::flags(true, false, false, format)).unwrap();
        let generate = |context: &Context, list: &ID3D12GraphicsCommandList, n: usize, output: &ID3D12Resource| {
            let (common, picture) = (D3D12_RESOURCE_STATE_COMMON, &pictures[n].0);
            unsafe {
                list.ResourceBarrier(&[
                    transition(picture, common, read),
                    transition(output, common, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                ]);
            }
            context
                .generate(
                    list,
                    &Frame {
                        swap_chain: std::ptr::null_mut(),
                        depth: &depth,
                        vectors: &vectors,
                        picture,
                        output,
                        size,
                        format,
                        render,
                        jitter: [0.0; 2],
                        vectors_scale: [1.0; 2],
                        planes: [1000.0, 0.1],
                        fov: 1.0,
                        frame_ms: 22.0,
                        reset: n == 0,
                        position: [0.0; 3],
                        up: [0.0, 1.0, 0.0],
                        right: [1.0, 0.0, 0.0],
                        forward: [0.0, 0.0, 1.0],
                    },
                )
                .unwrap();
            unsafe {
                list.ResourceBarrier(&[
                    transition(picture, read, common),
                    transition(output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, common),
                ]);
            }
        };
        let output = || texture(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
        let bytes = u64::from(pitch(size[0])) * u64::from(size[1]);
        let pass = |runner: &mut Runner, load: &mut dyn FnMut()| {
            let mut back = Runner::new(device, graphics).unwrap();
            let context = context();
            let mut out = Vec::new();
            for n in 0..FRAMES {
                let output = output();
                load();
                let since = Instant::now();
                assert!(runner.run(device, |list| generate(&context, list, n, &output)));
                assert_eq!(runner.wait(), WaitStatus::Complete);
                assert_eq!(runner.reap(), WaitStatus::Complete);
                let ms = since.elapsed().as_secs_f64() * 1e3;
                let to = buffer(bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                assert!(back.run(device, |list| copy(list, &to, &output, size, format, false)));
                assert_eq!(back.wait(), WaitStatus::Complete);
                assert_eq!(back.reap(), WaitStatus::Complete);
                let mut at = std::ptr::null_mut();
                unsafe { to.Map(0, None, Some(&mut at)) }.unwrap();
                out.push((unsafe { std::slice::from_raw_parts(at.cast::<u8>(), bytes as usize) }.to_vec(), ms));
            }
            out
        };
        let mut direct = Runner::new(device, graphics).unwrap();
        let mut beside = Runner::compute(device, false).unwrap();
        let reference = pass(&mut direct, &mut || ());
        let again = pass(&mut direct, &mut || ());
        let compute = pass(&mut beside, &mut || ());
        let (other, spare) = (context(), output());
        let mut busy = Runner::new(device, graphics).unwrap();
        let loaded = pass(&mut beside, &mut || {
            assert!(busy.run(device, |list| {
                for _ in 0..4 {
                    generate(&other, list, 0, &spare);
                }
            }));
        });
        assert_eq!(busy.wait(), WaitStatus::Complete);
        assert_eq!(busy.reap(), WaitStatus::Complete);
        assert_eq!(direct.reap(), WaitStatus::Complete);
        assert_eq!(beside.reap(), WaitStatus::Complete);
        for (name, run) in [("graphics again", &again), ("compute", &compute), ("compute beside work", &loaded)] {
            let times: Vec<String> = run.iter().map(|(_, ms)| format!("{ms:.1}")).collect();
            let differ: Vec<usize> =
                run.iter().zip(&reference).map(|(a, b)| a.0.iter().zip(&b.0).filter(|(a, b)| a != b).count()).collect();
            println!("{name}: bytes that differ {differ:?}, ms {}", times.join(" "));
        }
        assert!(reference.iter().any(|(p, _)| p.iter().any(|&b| b != 0)), "nothing was generated");
        for n in 0..FRAMES {
            assert!(reference[n].0 == compute[n].0, "frame {n} on the compute queue");
            assert!(reference[n].0 == loaded[n].0, "frame {n} beside work");
        }
        // SAFETY: plain device health query.
        unsafe { device.GetDeviceRemovedReason() }.unwrap();
    }

    #[test]
    fn fg_car_and_edge_passes_are_opt_in_by_default() {
        assert!(!super::passes::Ours::default().car());
        assert!(super::passes::Ours { hidden: true, mixed: true }.car());
        assert!(!super::passes::Ours { hidden: true, mixed: false }.car());
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn car_pipelines_create_on_hardware() {
        let host = crate::host::host().expect("host D3D12 device unavailable");
        let _car = super::car::Car::new(&host.device).expect("Car::new failed on hardware");
    }
}
