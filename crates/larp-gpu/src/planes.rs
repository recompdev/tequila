//! The display planes of a present, drawn into the window's back buffer.
//!
//! The title hands the display one or two planes with each present
//! (`frame_end`): its back buffer, and, where its video settings ask for a
//! user interface of its own size (its Series S preset does), a second
//! back buffer that its HUD phase draws the whole interface into: start
//! screen, menus, map, HUD (`pass_rphase_hud_postfx_q`; with one plane it
//! draws the interface into a target of its own and lays that over its
//! back buffer itself). Each plane covers the whole screen (the placement
//! it passes is the constant 0, 0, 1, 1) whatever its size, and the
//! console's display lays them over each other.
//!
//! The window's back buffer has the first plane's resolution. Later planes
//! are sampled over the full buffer and blended in the order the title
//! gives them, so a 4K interface scales to a 1080p scene. The interface is
//! premultiplied by its alpha when drawn into its cleared target, so the
//! composition uses blend factors one and one minus source alpha.
//!
//! Where the title presents one plane it lays the interface over its
//! picture itself: by the same factors on an SDR output (its shaders
//! 0602c2384acbb3b2 and a78d088fa55aa495), in light on an HDR10 one, before
//! the picture is encoded for the display (88f437208de70cbf and
//! 6cf64d35bc433830). [`in_light`] says where the layer does as that.
//!
//! With RenoDX HDR (`crate::hdr::is_renodx`) the scene is graded before any
//! interface is over it: in the title's own list, ahead of its interface
//! composite, where it presents one plane ([`grade_scene`]), and at the
//! present where the interface is a plane of its own ([`grade_presented`]).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SOURCE: &str = concat!(include_str!("../../../shaders/reno4/shared.hlsli"), "\n", r#"
Texture2D<float4> plane : register(t0);
Texture2D<float4> scene : register(t1);
SamplerState stretch : register(s0);
cbuffer Params : register(b0) {
    float paper_white_nits;
    uint flags;
    float peak_nits; // `graded` alone
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}
float3 pq_to_linear(float3 code) {
    float3 p = pow(saturate(code), 1.0 / 78.84375);
    return 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125);
}
float3 to_2020(float3 lin709) {
    return float3(
        0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
        0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
        0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
    );
}
float4 texel(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    // flags & 2: SDR UI plane over HDR10 PQ back buffer (un-premultiply before sRGB->PQ, then re-premultiply)
    if ((flags & 2u) != 0u) {
        float alpha = saturate(col.a);
        float3 straight = col.rgb / max(alpha, 1e-4);
        col.rgb = linear_to_pq(to_2020(pow(saturate(straight), 2.2)) * paper_white_nits) * alpha;
        col.a = alpha;
    }
    return col;
}
// The interface's light, and what part of the scene's comes through it: as
// the title's shader 6cf64d35bc433830 has them (the colour stays multiplied
// by its alpha, and what it covers is the alpha to the power 0.65).
float4 plane_light(float4 col) {
    return float4(to_2020(pow(saturate(col.rgb), 2.2)) * paper_white_nits, 1.0 - pow(saturate(col.a), 0.65));
}
float3 scene_light(Corner c) {
    return pq_to_linear(scene.Load(int3(c.at.xy, 0)).rgb);
}
// Over a target that holds the scene: left as it is where the plane is empty.
float4 over_scene(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    if (!any(col)) discard;
    float4 ui = plane_light(col);
    return float4(linear_to_pq(ui.rgb + ui.a * scene_light(c)), 1.0);
}
// How much of `over_scene`'s pixel is the interface's, for one who takes the
// two apart by the display's codes, shown = interface + (1 - cover) * scene:
// as much as does not follow the scene when that changes, more where the
// interface would be left with less than nothing. Rounded up to the target's
// steps: no pixel with an interface on it is told to have none.
float4 cover_of_scene(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    if (!any(col)) discard;
    float4 ui = plane_light(col);
    float3 now = scene_light(c);
    float3 more = max(now, 0.5);
    float3 less = more * 0.5;
    float3 follows = (linear_to_pq(ui.rgb + ui.a * more) - linear_to_pq(ui.rgb + ui.a * less))
        / (linear_to_pq(more) - linear_to_pq(less));
    float3 most = linear_to_pq(ui.rgb + ui.a * now) / linear_to_pq(now);
    float3 through = min(follows, most);
    float cover = 1.0 - saturate(min(through.r, min(through.g, through.b)));
    return max(ceil(cover * 255.0), 1.0) / 255.0;
}
float3 renodx(float3 nits, float3 luminance) {
    return tq_reno4(nits, luminance, paper_white_nits, peak_nits);
}
// flags & 4: the scene is linear, in nits over ACEScg's primaries (the title's
// before its output pass); else PQ over BT.2020 (the picture it presents).
float4 graded(Corner c) : SV_Target {
    float4 col = plane.Load(int3(c.at.xy, 0));
    if ((flags & 4u) != 0u)
        return float4(renodx(col.rgb, float3(0.2722287, 0.6740818, 0.0536895)), col.a);
    return float4(linear_to_pq(renodx(pq_to_linear(col.rgb), float3(0.2627, 0.6780, 0.0593))), col.a);
}
"#);

/// A view that reads its texture's alpha in all four channels.
const ALPHA_ALONE: u32 = 3 | 3 << 3 | 3 << 6 | 3 << 9 | 1 << 12;

/// Draws whose views a heap of ours holds, used as a ring: they last until
/// their list has run, and a present records one draw for each plane.
const DRAWS: u32 = 64;
/// The views of a draw: the plane, and the scene it is laid over in light.
const VIEWS: u32 = 2;

/// How a plane goes into its target.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Laid {
    /// In place of what the target holds.
    Alone,
    /// Blended over it as the display's codes are.
    Blended,
    /// Computed from it, in light ([`in_light`]).
    InLight,
    /// No plane: the scene itself, graded for RenoDX HDR.
    Graded,
}

/// `LARP_HDR_UI_LIGHT` (unset: at a 4K output; 1: at every one; 0: at none):
/// the title's interface is laid over an HDR10 picture of `size` in light,
/// its white as bright as `crate::hdr::interface_white` says, which is how
/// the title shows it where it has no plane of its own: at 4K without
/// `LARP_UI_PLANE_4K`. Else its colours are blended as the codes they are
/// encoded in for the display, white at `crate::hdr::paper_white`: that is
/// not how light mixes, and darkens the scene under a translucent panel far
/// more than the title means to.
///
/// (One difference is left: from nine tenths of the display's peak on the
/// title dims what it shows a little, there the interface and the scene
/// together, here the scene alone.)
pub(crate) fn in_light(size: [u32; 2]) -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    crate::hdr::hdr_active()
        && light_at(size, *ASKED.get_or_init(|| light_asked(std::env::var("LARP_HDR_UI_LIGHT").ok().as_deref())))
}

fn light_at(size: [u32; 2], asked: Option<bool>) -> bool {
    asked.unwrap_or(size == [3840, 2160])
}

fn light_asked(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// What the planes are drawn with: the heap of their views, the root
/// signature, and a pipeline for each back buffer format and way to lay one
/// (`None`: the host refused).
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, Laid, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match Pass::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "present planes: nothing to draw them with, only the first is shown, if it has the window's size");
            None
        }
    })
    .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: VIEWS,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 3,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameter, range and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: DRAWS * VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            crate::hostmem::descriptor_heap(device, &views);
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                made: Mutex::default(),
            })
        }
    }

    /// The pipeline that draws a plane, `laid` so, into a target of `format`.
    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, laid: Laid) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made.iter().find(|m| (m.0, m.1) == (format.0, laid)) {
            return pipeline.clone();
        }
        let pipeline = match self.make(device, format, laid) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                let (blend, light) = (laid == Laid::Blended, laid == Laid::InLight);
                tracing::warn!(error = %e, format = format.0, blend, light, "present planes: no pipeline to draw one, it is not shown");
                None
            }
        };
        made.push((format.0, laid, pipeline.clone()));
        pipeline
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, laid: Laid) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = match (laid, format) {
            (Laid::InLight, DXGI_FORMAT_R8_UNORM) => s!("cover_of_scene"),
            (Laid::InLight, _) => s!("over_scene"),
            (Laid::Graded, _) => s!("graded"),
            _ => s!("texel"),
        };
        let ps = crate::host::compile(SOURCE, ps, s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: (laid == Laid::Blended).into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        // SAFETY: the description points at live data through the call.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

/// Records into `list`, a list of the layer's own, the draw of `plane`
/// over all of `back`: `back` a render target of `size` and `format`,
/// `plane` readable by pixel shaders and viewed as `viewed`; blended over
/// what `back` holds (`blend`) or in place of it. The draw sets the list's
/// descriptor heap, root signature, pipeline, target, viewport, scissor
/// and topology and puts none of them back. False if nothing was drawn.
///
/// `scene`, readable by pixel shaders too, is the picture of `size` that
/// `plane` alone is laid over: where that is done [`in_light`], it is
/// computed from it, and the rest of `back`, which holds the same picture,
/// stays as it is.
///
/// Into a target of one channel goes how much of what is under it the plane
/// covers (`crate::dlssfg`, for Streamline): its alpha, or what comes to the
/// same in light.
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    blend: bool,
    scene: Option<&ID3D12Resource>,
) -> bool {
    let Some(pass) = pass(&host.device) else { return false };
    let scene = scene.filter(|_| blend && in_light(size));
    let laid = match (blend, scene) {
        (false, _) => Laid::Alone,
        (true, None) => Laid::Blended,
        (true, Some(_)) => Laid::InLight,
    };
    // (An alpha is no colour to be encoded for the display.)
    let hdr = crate::hdr::hdr_active() && format != DXGI_FORMAT_R8_UNORM;
    let flags: u32 = if hdr && blend { 2 } else if hdr { 1 } else { 0 };
    // FG's R8 coverage pass must use the same nits as the visible UI.
    let white = if blend && (hdr || laid == Laid::InLight) && crate::hdr::is_renodx() {
        crate::hdr::ui_nits()
    } else if laid == Laid::InLight {
        crate::hdr::interface_white()
    } else {
        crate::hdr::paper_white()
    };
    let target = host.rtv(0, Some(back), None);
    draw(pass, &host.device, list, target, size, format, laid, (plane, viewed), scene, [white.to_bits(), flags, 0])
}

/// The scene is linear, before the title's output pass (`graded`'s flag).
const LINEAR: u32 = 4;

fn grading(flags: u32) -> [u32; 3] {
    [crate::hdr::paper_white().to_bits(), flags, crate::tonemap::peak_in_use().to_bits()]
}

/// Whether the scene is graded now: RenoDX HDR asked for, and the swap chain
/// in HDR10. False for good in the other modes, which stay as they are.
#[inline]
pub(crate) fn grades() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(crate::hdr::is_renodx) && crate::hdr::hdr_active() && crate::reno4::mapper() == 2 && !crate::tonemap::lut_active()
}

/// Presents seen by [`grade_presented`], and how many there had been, plus
/// one, when the title last laid its interface over the scene itself (0: never).
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static COMPOSITE: AtomicU64 = AtomicU64::new(0);
/// The title records a frame ahead of the present of the one before: for so
/// many presents behind a composite a picture is taken to have had one.
const COMPOSITE_HOLDS: u64 = 8;

/// Whether a picture has no interface in it, by those two counts.
fn bare(presents: u64, composite: u64) -> bool {
    composite == 0 || presents.saturating_sub(composite - 1) > COMPOSITE_HOLDS
}

/// The scene of a list graded already: the interface may be drawn in pieces.
static GRADED: Mutex<Vec<(usize, u64, usize)>> = Mutex::new(Vec::new());

/// A copy of the scene for [`grade_scene`] to read: one for all lists. Each
/// writes it before it reads it, on the one graphics queue, and leaves it in
/// the state a copy writes in.
struct SceneCopy {
    size: [u32; 2],
    format: i32,
    texture: ID3D12Resource,
}
static SCENE_COPY: Mutex<Option<SceneCopy>> = Mutex::new(None);

/// A texture of ours for the grading.
fn texture(
    device: &ID3D12Device,
    size: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: size[0].into(),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    let result = unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) };
    if let Err(e) = result {
        not_graded(format_args!("no {}x{} texture of format {} ({e})", size[0], size[1], format.0));
        return None;
    }
    made.inspect(|t| crate::hostmem::committed(crate::hostmem::Pool::Textures, &heap, t))
}

fn not_graded(why: std::fmt::Arguments) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!("RenoDX HDR: the scene is shown as HDR10 has it: {why} (said once)");
    }
}

fn graded_first(at: &'static str) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    let bit = if at == AT_COMPOSITE { 1 } else { 2 };
    if SAID.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        let [white, _, peak] = grading(0).map(f32::from_bits);
        tracing::info!(white, peak, "RenoDX.4 fallback before first LUT: the scene is graded {at} (first time)");
    }
}
const AT_COMPOSITE: &str = "in front of the title's interface composite";
const AT_PRESENT: &str = "at the present, under the interface's plane";

/// Before a draw with a pipeline of these shader `hashes` into `target`
/// alone, viewed as `view`: if it is the title's interface composite under
/// HDR10, the scene in the target is graded. True if anything was recorded:
/// the list's state is then that of our pass.
pub(crate) fn grade_scene<'a>(
    list: &crate::host::HostList,
    target: crate::object::This,
    view: Option<&D3D12_RENDER_TARGET_VIEW_DESC>,
    hashes: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    use windows::core::Interface;
    if !crate::hudless::names(hashes, &crate::hudless::HDR_COMPOSITE) {
        return false;
    }
    COMPOSITE.store(PRESENTS.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
    let Some(host) = crate::host::host() else { return false };
    let Some(scene) = crate::resource::host_copy(target) else { return false };
    let key = (std::ptr::from_ref(list) as usize, list.id(), scene.texture.as_raw() as usize);
    let mut done = GRADED.lock().unwrap_or_else(|e| e.into_inner());
    if done.contains(&key) {
        return false;
    }
    // (Whatever comes of it: a second piece finds the first in the scene.)
    done.retain(|k| k.0 != key.0 || k.1 == key.1);
    if done.len() >= 16 {
        done.remove(0);
    }
    done.push(key);
    drop(done);
    // SAFETY: a live texture.
    let desc = unsafe { scene.texture.GetDesc() };
    let layout = list.layout_of_now(&scene, 0);
    if !crate::hudless::plain(&desc) || layout != Some(crate::barriers::LAYOUT_RENDER_TARGET) {
        not_graded(format_args!("the interface composite's target is no plain texture drawn into ({layout:?})"));
        return false;
    }
    let format = view.map(|v| v.Format).filter(|f| f.0 != 0).unwrap_or(desc.Format);
    let size = [desc.Width as u32, desc.Height];
    let Some(pass) = pass(&host.device) else { return false };
    if pass.pipeline(&host.device, format, Laid::Graded).is_none() {
        return false;
    }
    let mut slot = SCENE_COPY.lock().unwrap_or_else(|e| e.into_inner());
    let copy = match slot.as_ref().filter(|c| (c.size, c.format) == (size, desc.Format.0)) {
        Some(copy) => copy.texture.clone(),
        None => {
            let state = D3D12_RESOURCE_STATE_COPY_DEST;
            let Some(made) = texture(&host.device, size, desc.Format, D3D12_RESOURCE_FLAG_NONE, state) else {
                return false;
            };
            // (The one before lives on with the lists that hold it.)
            *slot = Some(SceneCopy { size, format: desc.Format.0, texture: made.clone() });
            made
        }
    };
    drop(slot);
    // (The title's barriers still held back go first: they are what ends the
    // scene's writes.)
    list.flush_pending_barriers();
    list.note_gpu_work();
    crate::cardzones::own(list, "layer: RenoDX HDR's grading of the scene");
    crate::hudless::copy_out(list, &scene.texture, crate::barriers::LAYOUT_RENDER_TARGET, &copy);
    let [read, rest] = [D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST];
    let target = host.rtv(0, Some(&scene.texture), view);
    // SAFETY: an open list; our copy, in the state a copy writes in.
    unsafe { list.list.ResourceBarrier(&[crate::host::transition(&copy, rest, read)]) };
    draw(pass, &host.device, &list.list, target, size, format, Laid::Graded, (&copy, format), None, grading(LINEAR));
    // SAFETY: as above.
    unsafe { list.list.ResourceBarrier(&[crate::host::transition(&copy, read, rest)]) };
    list.keep(&copy);
    list.hold(Box::new(scene));
    graded_first(AT_COMPOSITE);
    true
}

/// What [`grade_presented`] draws into, and the lists it draws on, each with
/// the flight it was sent as.
struct Presented {
    picture: Option<([u32; 2], Arc<crate::resource::HostTexture>)>,
    lists: Vec<(crate::host::HostList, u64)>,
}
// SAFETY: host objects that are free-threaded, used by whoever holds the lock.
unsafe impl Send for Presented {}
static PRESENTED: Mutex<Presented> = Mutex::new(Presented { picture: None, lists: Vec::new() });

/// The picture `shown` of a present, graded, for every use the present has
/// for it; `None` where it stays as it is: not with RenoDX HDR, or the title
/// laid its interface over it itself (its scene was graded before that).
///
/// One texture for all presents: they send what reads it to the graphics
/// queue before the next one is drawn, behind it.
pub(crate) fn grade_presented(
    host: &crate::host::Host,
    shown: &crate::resource::HostTexture,
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Option<Arc<crate::resource::HostTexture>> {
    if !grades() {
        return None;
    }
    let presents = PRESENTS.fetch_add(1, Ordering::Relaxed);
    if format != DXGI_FORMAT_R10G10B10A2_UNORM || !bare(presents, COMPOSITE.load(Ordering::Relaxed)) {
        return None;
    }
    let pass = pass(&host.device)?;
    pass.pipeline(&host.device, format, Laid::Graded)?;
    let mut own = PRESENTED.lock().unwrap_or_else(|e| e.into_inner());
    if own.picture.as_ref().is_none_or(|p| p.0 != size) {
        let rest = D3D12_RESOURCE_STATE_COMMON;
        let made = texture(&host.device, size, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, rest)?;
        let made = Arc::new(crate::resource::HostTexture::own(made, rest.0 as u32));
        if let Some(before) = own.picture.replace((size, made)) {
            crate::host::retire(before);
        }
    }
    let picture = own.picture.as_ref()?.1.clone();
    let finished = crate::host::finished();
    let at = match own.lists.iter().position(|(_, flown)| *flown <= finished) {
        Some(at) => at,
        None => {
            let list = host.new_list().ok()?;
            list.close();
            own.lists.push((list, 0));
            own.lists.len() - 1
        }
    };
    let list = &own.lists[at].0;
    list.reset();
    list.hold(Box::new(picture.clone()));
    list.note_gpu_work();
    crate::cardzones::layer(&list.list, false, "layer: RenoDX HDR's grading of the picture");
    let (read, unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
    crate::barriers::record_textures(&list.list, &read);
    let [rest, drawn] = [D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_RENDER_TARGET];
    let target = host.rtv(0, Some(&picture.texture), None);
    // SAFETY: an open list of ours; our texture, at rest before and after.
    unsafe { list.list.ResourceBarrier(&[crate::host::transition(&picture.texture, rest, drawn)]) };
    draw(pass, &host.device, &list.list, target, size, format, Laid::Graded, (&shown.texture, format), None, grading(0));
    // SAFETY: as above.
    unsafe { list.list.ResourceBarrier(&[crate::host::transition(&picture.texture, drawn, rest)]) };
    crate::barriers::record_textures(&list.list, &unread);
    crate::cardzones::layer_close(&list.list);
    list.close();
    let flown = if crate::host::late() {
        host.execute_own(list)
    } else {
        host.execute(&[list]);
        0
    };
    own.lists[at].1 = flown;
    graded_first(AT_PRESENT);
    Some(picture)
}

/// [`record`]'s draw, `laid` so into the view `target` with the shader's
/// `constants`.
fn draw(
    pass: &Pass,
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    target: D3D12_CPU_DESCRIPTOR_HANDLE,
    size: [u32; 2],
    format: DXGI_FORMAT,
    laid: Laid,
    (plane, viewed): (&ID3D12Resource, DXGI_FORMAT),
    scene: Option<&ID3D12Resource>,
    constants: [u32; 3],
) -> bool {
    let Some(pipeline) = pass.pipeline(device, format, laid) else { return false };
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % DRAWS * VIEWS;
    let alpha = format == DXGI_FORMAT_R8_UNORM;
    let mapping = if alpha && scene.is_none() { ALPHA_ALONE } else { D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING };
    // (Without a scene its view, read by no shader then, is the plane's too:
    // every view of a table is to be one.)
    let views = [(plane, viewed), scene.map_or((plane, viewed), |scene| (scene, DXGI_FORMAT_R10G10B10A2_UNORM))];
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    // SAFETY: an open list; a slot of our heap; live resources and objects
    // (the pass's own live as long as the process).
    unsafe {
        for (i, (texture, format)) in views.into_iter().enumerate() {
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: mapping,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
                },
            };
            let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + i as u32) * pass.step) as usize };
            device.CreateShaderResourceView(texture, Some(&view), cpu);
            crate::shows::wrote(cpu, Some(texture), "as a pass's view of a plane");
        }
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]);
        list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_of_a_planes_alpha_reads_it_in_every_channel() {
        let read = |mapping: u32| [0, 3, 6, 9].map(|at| mapping >> at & 7);
        assert_eq!(read(D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING), [0, 1, 2, 3], "how a mapping is laid out");
        assert_eq!(read(ALPHA_ALONE), [3; 4]);
        assert_eq!(ALPHA_ALONE >> 12, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING >> 12, "the bit that marks one");
    }

    #[test]
    fn light_is_the_titles_own_way_at_4k_and_asked_for_elsewhere() {
        for (value, at_4k, at_1440p) in [
            (None, true, false),
            (Some("1"), true, true),
            (Some(" on "), true, true),
            (Some("0"), false, false),
            (Some("off"), false, false),
            (Some(""), true, false),
        ] {
            let asked = light_asked(value);
            assert_eq!(light_at([3840, 2160], asked), at_4k, "{value:?}");
            assert_eq!(light_at([2560, 1440], asked), at_1440p, "{value:?}");
        }
    }

    const SIDE: usize = 16;
    type Texels = [[u32; SIDE]; SIDE];

    /// What `plane` (RGBA8) laid over `scene` leaves in a target of `format`
    /// that held the scene (a cover: nothing), by the passes themselves on
    /// the software device; white at `white` nits. `None` without one.
    fn laid_over(laid: Laid, format: DXGI_FORMAT, plane: &Texels, scene: &Texels, flags: u32, white: f32) -> Option<Texels> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
        use windows::core::Interface;
        // One software device at a time: with several made and let go on
        // threads of their own the process ends now and then (0xc0000005).
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: every object lives through the blocking fence wait; the
        // textures are SIDE rows of SIDE texels, as are what they are filled from
        // and read into.
        unsafe {
            let adapter = CreateDXGIFactory1::<IDXGIFactory4>().ok()?.EnumWarpAdapter::<IDXGIAdapter>().ok()?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).ok()?;
            let device = device?;
            let pass = Pass::new(&device).expect("the pass");
            // (The software device's textures can lie in memory the test reads.)
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            };
            let cover = format == DXGI_FORMAT_R8_UNORM;
            let texture = |format, state, target: bool, from: Option<&Texels>| {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: SIDE as u64,
                    Height: SIDE as u32,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: if target { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET } else { D3D12_RESOURCE_FLAG_NONE },
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap();
                let made = made.unwrap();
                made.Map(0, None, None).unwrap();
                if let Some(from) = from {
                    made.WriteToSubresource(0, None, from.as_ptr().cast(), 4 * SIDE as u32, 0).unwrap();
                }
                made
            };
            let read = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
            let under = texture(if cover { DXGI_FORMAT_R10G10B10A2_UNORM } else { format }, read, false, Some(scene));
            let plane = texture(DXGI_FORMAT_R8G8B8A8_UNORM, read, false, Some(plane));
            let back = texture(format, D3D12_RESOURCE_STATE_RENDER_TARGET, true, (!cover).then_some(scene));
            let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: direct, ..Default::default() }).unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, direct, &allocator, None).unwrap();
            let targets: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .unwrap();
            let target = targets.GetCPUDescriptorHandleForHeapStart();
            device.CreateRenderTargetView(&back, None, target);
            if cover {
                list.ClearRenderTargetView(target, &[0.0; 4], None);
            }
            let constants = [white.to_bits(), flags, PEAK.to_bits()];
            let scene = (laid == Laid::InLight).then_some(&under);
            let of = if laid == Laid::Graded { (&under, format) } else { (&plane, DXGI_FORMAT_R8G8B8A8_UNORM) };
            assert!(draw(&pass, &device, &list, target, [SIDE as u32; 2], format, laid, of, scene, constants));
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            let mut out: Texels = [[0; SIDE]; SIDE];
            if cover {
                let mut bytes = [[0u8; SIDE]; SIDE];
                back.ReadFromSubresource(bytes.as_mut_ptr().cast(), SIDE as u32, 0, 0, None).unwrap();
                out = bytes.map(|row| row.map(u32::from));
            } else {
                back.ReadFromSubresource(out.as_mut_ptr().cast(), 4 * SIDE as u32, 0, 0, None).unwrap();
            }
            Some(out)
        }
    }

    /// The interface's texels, one to a column (red, green, blue and alpha,
    /// multiplied by the alpha), and the scene's light, one to a row.
    const PLANE: [[u8; 4]; SIDE] = [
        [0, 0, 0, 0],
        [255, 255, 255, 255],
        [0, 0, 0, 255],
        [0, 0, 0, 128],
        [0, 0, 0, 64],
        [0, 0, 0, 1],
        [1, 0, 0, 1],
        [128, 128, 128, 128],
        [255, 40, 0, 255],
        [0, 60, 200, 230],
        [20, 24, 30, 180],
        [90, 30, 60, 100],
        [40, 40, 40, 0],
        [10, 10, 10, 191],
        [200, 200, 200, 240],
        [5, 0, 9, 20],
    ];
    const SCENE: [[f64; 3]; SIDE] = [
        [0.0, 0.0, 0.0],
        [0.01, 0.01, 0.01],
        [0.2, 0.1, 0.05],
        [1.0, 1.0, 1.0],
        [4.0, 5.0, 9.0],
        [20.0, 20.0, 20.0],
        [50.0, 50.0, 50.0],
        [100.0, 100.0, 100.0],
        [100.0, 0.0, 0.0],
        [30.0, 120.0, 10.0],
        [200.0, 180.0, 160.0],
        [400.0, 400.0, 400.0],
        [0.0, 3.0, 300.0],
        [1000.0, 1000.0, 1000.0],
        [1499.0, 900.0, 200.0],
        [10000.0, 10000.0, 10000.0],
    ];
    const WHITE: f32 = 465.0;
    /// The display's brightest, for the grading.
    const PEAK: f32 = 1000.0;

    /// The nits of a code of the display's encoding (0 to 1).
    fn nits(code: f64) -> f64 {
        let p = code.powf(1.0 / 78.84375);
        10000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
    }

    /// The three codes of a 10-bit texel.
    fn codes(texel: u32) -> [f64; 3] {
        [0, 10, 20].map(|at| f64::from(texel >> at & 1023))
    }

    /// How the title lays `ui` over the light `scene` itself: shader
    /// 6cf64d35bc433830's colour and alpha, blended by one and one minus
    /// that alpha, and encoded behind it. In codes, not rounded.
    fn as_the_title(ui: [u8; 4], scene: [f64; 3]) -> [f64; 3] {
        let of = ui.map(|c| f64::from(c) / 255.0);
        let light = [of[0], of[1], of[2]].map(|c| c.powf(2.2));
        let through = 1.0 - of[3].powf(0.65);
        std::array::from_fn(|i| {
            let row = crate::hdr::P709_TO_P2020[i];
            let own = (row[0] * light[0] + row[1] * light[1] + row[2] * light[2]) * f64::from(WHITE);
            crate::hdr::pq_encode(own + through * scene[i]) * 1023.0
        })
    }

    fn planes() -> (Texels, Texels) {
        let word = |light: [f64; 3]| {
            let [r, g, b] = light.map(|l| (crate::hdr::pq_encode(l) * 1023.0).round() as u32);
            r | g << 10 | b << 20 | 3 << 30
        };
        ([PLANE.map(u32::from_le_bytes); SIDE], SCENE.map(|light| [word(light); SIDE]))
    }

    #[test]
    fn in_light_the_interface_is_laid_over_as_the_title_does_it() {
        let (plane, scene) = planes();
        let Some(seen) = laid_over(Laid::InLight, DXGI_FORMAT_R10G10B10A2_UNORM, &plane, &scene, 2, WHITE) else { return };
        for (y, x) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (y, x))) {
            let (ui, under) = (PLANE[x], codes(scene[y][x]));
            if ui == [0; 4] {
                assert_eq!(seen[y][x], scene[y][x], "nothing of the interface there");
                continue;
            }
            let wanted = as_the_title(ui, under.map(|c| nits(c / 1023.0)));
            for (seen, wanted) in codes(seen[y][x]).into_iter().zip(wanted) {
                assert!((seen - wanted).abs() < 0.6, "{ui:?} over {:?}: {seen}, the title {wanted}", SCENE[y]);
            }
        }
    }

    #[test]
    fn the_cover_takes_the_interface_and_the_scene_apart_by_their_codes() {
        let (plane, scene) = planes();
        let ten = DXGI_FORMAT_R10G10B10A2_UNORM;
        let Some(cover) = laid_over(Laid::InLight, DXGI_FORMAT_R8_UNORM, &plane, &scene, 0, WHITE) else { return };
        let shown = laid_over(Laid::InLight, ten, &plane, &scene, 2, WHITE).unwrap();
        // How far a generated pixel is off where the scene under the black
        // half-transparent panel has become a third brighter: by this cover,
        // and by the panel's alpha.
        let mut off = [0.0f64; 2];
        for (y, x) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (y, x))) {
            let (ui, of) = (PLANE[x], cover[y][x]);
            match ui {
                [0, 0, 0, 0] => assert_eq!(of, 0),
                [.., 255] => assert_eq!(of, 255, "{ui:?}"),
                _ => assert!(of > 0, "{ui:?}: told to be no interface"),
            }
            let (shown, under) = (codes(shown[y][x]), codes(scene[y][x]));
            for (shown, under) in shown.into_iter().zip(under) {
                let left = shown - (1.0 - f64::from(of) / 255.0) * under;
                assert!(left > -1.0, "{ui:?} over {:?}: {left} left to the interface", SCENE[y]);
            }
            if ui == [0, 0, 0, 128] && (1.0..=400.0).contains(&SCENE[y][0]) && SCENE[y][1] >= 1.0 {
                let light = SCENE[y].map(|l| l * 4.0 / 3.0);
                let wanted = as_the_title(ui, light);
                for (off, cover) in off.iter_mut().zip([f64::from(of) / 255.0, 128.0 / 255.0]) {
                    for i in 0..3 {
                        let later = crate::hdr::pq_encode(light[i]) * 1023.0;
                        let made = shown[i] - (1.0 - cover) * under[i] + (1.0 - cover) * later;
                        *off = off.max((made - wanted[i]).abs());
                    }
                }
            }
        }
        assert!(off[0] < 6.0 && off[1] > 2.0 * off[0], "{off:?} codes");
    }

    #[test]
    fn photopic_hdr10_and_hud_brightness() {
        let (plane, scene) = planes();
        let ten = DXGI_FORMAT_R10G10B10A2_UNORM;
        let Some(seen) = laid_over(Laid::Graded, ten, &plane, &scene, 0, 203.0) else { return };
        let mut prev = -1.0;
        for (y, row) in seen.iter().enumerate() {
            assert_eq!(row, &[row[0]; SIDE]);
            assert_eq!(row[0] >> 30, 3);
            for code in codes(row[0]) {
                assert!(nits(code / 1023.0) <= f64::from(PEAK) * 1.01);
            }
            if SCENE[y] == [SCENE[y][0]; 3] {
                let out = nits(codes(row[0])[0] / 1023.0);
                assert!(out > prev, "grey {} -> {out}, prev {prev}", SCENE[y][0]);
                prev = out;
            }
        }
        assert!(prev > 700.0);
        assert_eq!(seen[0][0], 3 << 30);
        let mut hud = [[0; SIDE]; SIDE];
        for row in &mut hud { row[1] = u32::MAX; }
        for requested in [48.0f32, 178.0, 203.0, 500.0] {
            for mode in [Laid::InLight, Laid::Blended] {
                let image = laid_over(mode, ten, &hud, &seen, 2, requested).unwrap();
                let measured = nits(codes(image[0][1])[0] / 1023.0);
                eprintln!("PhotopicDRT HUD {requested} -> {measured:.2} nits");
                assert!((measured - f64::from(requested)).abs() < 0.01 * f64::from(requested));
                for y in 0..SIDE { assert_eq!(image[y][0] & 0x3fff_ffff, seen[y][0] & 0x3fff_ffff); }
            }
        }
    }

    #[test]
    fn the_grading_of_the_linear_scene_is_the_same_curve() {
        // Greys, in a format of four bytes a texel.
        let grey = |nits: f32| {
            let half = half_bits(nits);
            // 11 bits: 5 of exponent, 6 of mantissa; 10 bits: 5 and 5.
            let (eleven, ten) = (half >> 4, half >> 5);
            eleven | eleven << 11 | ten << 22
        };
        let light = [0.0f32, 1.0, 4.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0, 1024.0, 2048.0, 4096.0, 8192.0, 16384.0, 2.0, 8.0];
        let scene: Texels = std::array::from_fn(|y| [grey(light[y]); SIDE]);
        let Some(seen) = laid_over(Laid::Graded, DXGI_FORMAT_R11G11B10_FLOAT, &scene, &scene, LINEAR, 150.0) else { return };
        for (y, row) in seen.iter().enumerate() {
            let red = row[0] & 0x7ff;
            let made = if red == 0 { 0.0 } else { 2f64.powi((red >> 6) as i32 - 15) * (1.0 + f64::from(red & 63) / 64.0) };
            let linear = light[y] as f64;
            let pq = (crate::hdr::pq_encode(linear) * 1023.0).round() as u32;
            let scene = [[pq | (pq << 10) | (pq << 20) | (3 << 30); SIDE]; SIDE];
            let hdr = laid_over(Laid::Graded, DXGI_FORMAT_R10G10B10A2_UNORM, &scene, &scene, 0, 150.0).unwrap();
            let wanted = nits(codes(hdr[0][0])[0] / 1023.0);
            assert!((made - wanted).abs() <= wanted / 30.0 + 0.005, "{} nits: {made}, not {wanted}", light[y]);
        }
    }

    /// A power of two (or 0) as a half float.
    fn half_bits(v: f32) -> u32 {
        if v == 0.0 { 0 } else { ((v.log2() as i32 + 15) as u32) << 10 }
    }

    #[test]
    fn a_picture_with_the_titles_interface_in_it_is_not_graded_again() {
        assert!(bare(0, 0) && bare(1000, 0), "never a composite");
        assert!(!bare(0, 1), "recorded before the first present");
        for behind in 0..=COMPOSITE_HOLDS {
            assert!(!bare(100 + behind, 101), "{behind}");
        }
        assert!(bare(101 + COMPOSITE_HOLDS, 101), "the interface is a plane again");
        assert!(!bare(99, 101), "recorded ahead of the present");
    }

    #[test]
    fn on_an_sdr_output_the_interface_is_blended_as_the_title_does_it() {
        let (plane, _) = planes();
        let grey = |y: usize| u32::from_le_bytes([17 * y as u8, 255 - 17 * y as u8, 128, 255]);
        let scene: Texels = std::array::from_fn(|y| [grey(y); SIDE]);
        let Some(seen) = laid_over(Laid::Blended, DXGI_FORMAT_R8G8B8A8_UNORM, &plane, &scene, 0, WHITE) else { return };
        for (y, x) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (y, x))) {
            let (ui, under, seen) = (PLANE[x], scene[y][x].to_le_bytes(), seen[y][x].to_le_bytes());
            for i in 0..3 {
                let wanted = f64::from(ui[i]) + (1.0 - f64::from(ui[3]) / 255.0) * f64::from(under[i]);
                assert!((f64::from(seen[i]) - wanted.min(255.0)).abs() < 0.6, "{ui:?} over {under:?}: {seen:?}");
            }
        }
    }
}
