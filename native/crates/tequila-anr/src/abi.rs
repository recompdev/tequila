//! What `anr.dll` takes and answers, in the layout of its interface 1.0 (SDK 0.2.0). Written for this crate; nothing of the SDK is copied here.
//! The sizes and places at the end were read from its own header with a C compiler.
use std::ffi::{c_char, c_void};

/// Interface 1.0.0, as the library packs a version.
pub(crate) const VERSION: u32 = 1 << 22;

pub(crate) const D3D12: i32 = 1;
pub(crate) const UPSCALER: i32 = 1;
pub(crate) const RAYS: i32 = 2;
pub(crate) const FRAMES: i32 = 3;

pub(crate) const TEXTURE: i32 = 1;
/// `D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE` and `D3D12_RESOURCE_STATE_UNORDERED_ACCESS`.
pub(crate) const READ: u32 = 0x40;
pub(crate) const WRITTEN: u32 = 0x8;

// How a feature's pictures are.
pub const HDR: u32 = 1;
pub const VECTORS_AS_DRAWN: u32 = 1 << 1;
pub const VECTORS_JITTERED: u32 = 1 << 2;
pub const DEPTH_INVERTED: u32 = 1 << 3;
pub const AUTO_EXPOSURE: u32 = 1 << 6;
/// Roughness is told as the engine's surfaces have it, not squared.
pub const ROUGHNESS_AS_PAINTED: u32 = 1 << 13;

pub(crate) type Matrix = [[f32; 4]; 4];
pub(crate) type Said = i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Resource {
    pub kind: i32,
    pub format: u32,
    pub handle: *mut c_void,
    pub vulkan: [u64; 2],
    pub size: [u32; 2],
    pub mip: u32,
    pub layer: u32,
    pub state: u32,
    pub aspect: u32,
    pub bytes: u64,
}

impl Resource {
    pub(crate) const NONE: Resource =
        Resource { kind: 0, format: 0, handle: std::ptr::null_mut(), vulkan: [0; 2], size: [0; 2], mip: 0, layer: 0, state: 0, aspect: 0, bytes: 0 };

    pub(crate) fn texture(handle: *mut c_void, state: u32) -> Resource {
        if handle.is_null() { Resource::NONE } else { Resource { kind: TEXTURE, handle, state, ..Resource::NONE } }
    }
}

#[repr(C)]
pub(crate) struct Init {
    pub size: u32,
    pub next: *const c_void,
    pub version: u32,
    pub backend: i32,
    pub app: u64,
    pub app_name: *const c_char,
    /// Folders and tables; none: beside the library.
    pub paths: [*const c_char; 8],
    pub log_level: i32,
    pub log: Option<Log>,
    pub log_data: *mut c_void,
    pub device: *mut c_void,
    pub vulkan: [*mut c_void; 5],
    pub instance_extensions: *const *const c_char,
    pub instance_extension_count: u32,
    pub device_extensions: *const *const c_char,
    pub device_extension_count: u32,
    pub vulkan_flags: u32,
    pub flags: u32,
}

#[repr(C)]
pub(crate) struct Able {
    pub size: u32,
    pub next: *mut c_void,
    pub feature: i32,
    pub supported: u32,
    pub most_frames: u32,
    pub metering: [u32; 2],
    pub scale: [f32; 2],
    pub vendor: u32,
    pub device: u32,
    pub card: [c_char; 128],
    pub architecture: [c_char; 64],
    pub path: [c_char; 64],
    pub reason: [c_char; 256],
}

#[repr(C)]
pub(crate) struct Create {
    pub size: u32,
    pub next: *const c_void,
    pub feature: i32,
    pub list: *mut c_void,
    pub render: [u32; 2],
    pub output: [u32; 2],
    pub quality: i32,
    pub flags: u32,
    pub model: *const c_char,
    pub program: *const c_char,
    pub path: *const c_char,
    pub planes: [f32; 2],
    pub frames: CreateFrames,
}

#[repr(C)]
pub(crate) struct CreateFrames {
    pub format: u32,
    pub transfer: i32,
    pub nits: f32,
    pub most: u32,
    pub no_cuts: u32,
    pub cut_degrees: f32,
    pub check_hudless: u32,
    pub model: i32,
}

#[repr(C)]
pub(crate) struct Info {
    pub size: u32,
    pub next: *mut c_void,
    pub feature: i32,
    pub render: [u32; 2],
    pub output: [u32; 2],
    pub vram: u64,
    pub evaluated: u64,
    pub milliseconds: f64,
    pub bridge: u32,
    pub model: [c_char; 64],
    pub path: [c_char; 64],
    pub precision: [c_char; 16],
}

#[repr(C)]
pub(crate) struct Upscale {
    pub size: u32,
    pub next: *const c_void,
    pub color: Resource,
    pub depth: Resource,
    pub vectors: Resource,
    pub out: Resource,
    pub exposure: Resource,
    pub masks: [Resource; 2],
    /// Where in the picture, the depth, the movements and the output each part begins.
    pub offsets: [[u32; 2]; 4],
    pub render: [u32; 2],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub before_exposure: f32,
    pub exposure_scale: f32,
    pub planes: [f32; 2],
    pub has_projection: u32,
    pub projection: Matrix,
    pub reset: u32,
    pub has_flags: u32,
    pub flags: u32,
}

#[repr(C)]
pub(crate) struct Rays {
    pub size: u32,
    pub next: *const c_void,
    pub base: Upscale,
    pub diffuse: Resource,
    pub specular: Resource,
    pub normals: Resource,
    pub roughness: Resource,
    pub distance: Resource,
    pub mirrored: Resource,
    pub offsets: [[u32; 2]; 5],
    /// 1: roughness is the normals' fourth part.
    pub packed: i32,
    pub has_view: u32,
    pub view: Matrix,
    pub has_projection: u32,
    pub projection: Matrix,
}

#[repr(C)]
pub(crate) struct Between {
    pub size: u32,
    pub next: *const c_void,
    pub picture: Resource,
    pub depth: Resource,
    pub vectors: Resource,
    pub into: Resource,
    pub hudless: Resource,
    pub interface: Resource,
    pub real: Resource,
    pub disabled: Resource,
    pub offsets: [[u32; 2]; 2],
    pub depth_part: [u32; 4],
    pub vectors_part: [u32; 4],
    pub count: u32,
    pub index: u32,
    pub at: f32,
    pub frame: u64,
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub planes: [f32; 2],
    pub transfer: i32,
    pub hdr: u32,
    pub inverted: u32,
    pub infinite: u32,
    pub jittered: u32,
    pub mirrored: [u32; 2],
    pub reset: u32,
    pub with_interface: u32,
    pub has_clip: u32,
    pub to_before: Matrix,
    pub from_before: Matrix,
    pub has_axes: u32,
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub was_disabled: *mut u32,
}

pub(crate) type Log = unsafe extern "C" fn(i32, *const c_char, *mut c_void);
type Any = Option<unsafe extern "C" fn()>;

/// The library's table of functions. Those we have no use for are only places.
#[repr(C)]
pub(crate) struct Interface {
    pub size: u32,
    pub version: u32,
    pub library_version: Any,
    pub name_of: Option<unsafe extern "C" fn(Said) -> *const c_char>,
    pub last_error: Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub extensions: Any,
    pub init: Option<unsafe extern "C" fn(*const Init, *mut *mut c_void) -> Said>,
    pub shutdown: Option<unsafe extern "C" fn(*mut c_void) -> Said>,
    pub able: Option<unsafe extern "C" fn(*mut c_void, i32, *mut Able) -> Said>,
    pub optimal: Any,
    pub create: Option<unsafe extern "C" fn(*mut c_void, *const Create, *mut *mut c_void) -> Said>,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> Said>,
    pub info: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut Info) -> Said>,
    pub upscale: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const Upscale) -> Said>,
    pub rays: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const Rays) -> Said>,
    pub between: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const Between) -> Said>,
    pub rest: [Any; 16],
}

pub(crate) type GetInterface = unsafe extern "C" fn(u32, *mut Interface) -> Said;

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Resource>() == 64 && offset_of!(Resource, handle) == 8 && offset_of!(Resource, state) == 48 && offset_of!(Resource, bytes) == 56);
    assert!(size_of::<Init>() == 216 && offset_of!(Init, app) == 24 && offset_of!(Init, paths) == 40 && offset_of!(Init, log_level) == 104);
    assert!(offset_of!(Init, log) == 112 && offset_of!(Init, device) == 128 && offset_of!(Init, device_extension_count) == 200 && offset_of!(Init, flags) == 208);
    assert!(size_of::<Able>() == 568 && offset_of!(Able, supported) == 20 && offset_of!(Able, most_frames) == 24 && offset_of!(Able, scale) == 36);
    assert!(offset_of!(Able, card) == 52 && offset_of!(Able, path) == 244 && offset_of!(Able, reason) == 308);
    assert!(size_of::<Create>() == 120 && offset_of!(Create, list) == 24 && offset_of!(Create, render) == 32 && offset_of!(Create, flags) == 52);
    assert!(offset_of!(Create, model) == 56 && offset_of!(Create, planes) == 80 && offset_of!(Create, frames) == 88 && size_of::<CreateFrames>() == 32);
    assert!(size_of::<Info>() == 216 && offset_of!(Info, render) == 20 && offset_of!(Info, vram) == 40 && offset_of!(Info, milliseconds) == 56);
    assert!(offset_of!(Info, model) == 68 && offset_of!(Info, path) == 132 && offset_of!(Info, precision) == 196);
    assert!(size_of::<Upscale>() == 616 && offset_of!(Upscale, color) == 16 && offset_of!(Upscale, exposure) == 272 && offset_of!(Upscale, offsets) == 464);
    assert!(offset_of!(Upscale, render) == 496 && offset_of!(Upscale, jitter) == 504 && offset_of!(Upscale, before_exposure) == 520);
    assert!(offset_of!(Upscale, has_projection) == 536 && offset_of!(Upscale, reset) == 604 && offset_of!(Upscale, flags) == 612);
    assert!(size_of::<Rays>() == 1200 && offset_of!(Rays, base) == 16 && offset_of!(Rays, diffuse) == 632 && offset_of!(Rays, mirrored) == 952);
    assert!(offset_of!(Rays, offsets) == 1016 && offset_of!(Rays, packed) == 1056 && offset_of!(Rays, view) == 1064 && offset_of!(Rays, projection) == 1132);
    assert!(size_of::<Between>() == 840 && offset_of!(Between, picture) == 16 && offset_of!(Between, into) == 208 && offset_of!(Between, offsets) == 528);
    assert!(offset_of!(Between, count) == 576 && offset_of!(Between, at) == 584 && offset_of!(Between, frame) == 592 && offset_of!(Between, vectors_scale) == 600);
    assert!(offset_of!(Between, transfer) == 624 && offset_of!(Between, reset) == 652 && offset_of!(Between, has_clip) == 660);
    assert!(offset_of!(Between, has_axes) == 792 && offset_of!(Between, forward) == 820 && offset_of!(Between, was_disabled) == 832);
    assert!(size_of::<Interface>() == 248 && offset_of!(Interface, init) == 40 && offset_of!(Interface, able) == 56 && offset_of!(Interface, create) == 72);
    assert!(offset_of!(Interface, upscale) == 96 && offset_of!(Interface, between) == 112);
};
