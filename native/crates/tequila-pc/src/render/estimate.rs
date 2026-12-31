//! Light in the place of what rays would find, while nothing is built for them (`docs/PC_RENDER.md`, "Without rays").
//!
//! The engine asks rays for the light that comes from walls and floors, for what is reflected where the screen does not show it, and for the light in
//! the air of a room. Without structures they find nothing, and its programs leave the sky's light everywhere or none. Right after such a program a
//! pass of ours puts an estimate there: the light the surfaces on the screen sent out in the frame before, in 64x36 cells, gathered at 160x90 points
//! by how much of what is around each they cover.
//!
//! All of this, and where the programs have what is needed, is from Darner's `ambient.rs`, `mirror.rs` and `light_records.rs` (GPL-3.0-or-later;
//! that a stand-in can be put there is a find of one of its contributors).
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;

use larp_game::settings::Light;

use super::*;
use crate::render::desc::Pipeline;
use crate::render::decode::pc_format;
use crate::render::rays::own_buffer;

/// What a program of the engine's does that something of ours follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Has the light of surfaces that comes from others ready.
    Resolves,
    /// Keeps the light the visible surfaces send out.
    Keeps,
    /// Adds the lamps' light to what the air scatters.
    Air,
    /// The same for what one sees through, and particles.
    Transparent,
    /// Gives rays of reflections that found nothing the sky's light.
    Misses,
    /// Measures light at places of the engine's choosing.
    Measures,
    /// Makes the mask of a mirror's view from its colours.
    MirrorColours,
    /// Draws the sky into a mirror's view, when all else in it is lit.
    MirrorSky,
}

/// By the sums of their programs ([`crate::render::created::hash`]).
pub(super) const ROLES: [(u64, Role); 14] = [
    (0x2fc5_d11e_ce80_c884, Role::Resolves),
    (0x34fb_51b8_a031_2e82, Role::Resolves),
    (0x5053_352a_c437_0ca1, Role::Resolves),
    (0x2bed_88a0_3a2f_5558, Role::Resolves),
    (0xcf76_6305_7382_2d04, Role::Resolves),
    (0x3b4f_6eb5_edb7_9848, Role::Resolves),
    (0xe6d8_226a_6870_f577, Role::Keeps),
    (0xb7de_1a80_5fbb_ac3c, Role::Air),
    (0x0b92_2bb7_5dab_88ed, Role::Transparent),
    (0x06bb_6e72_8c7c_99bf, Role::Misses),
    (0xb957_ea3d_2463_8c72, Role::Measures),
    (0x12ac_f5ee_639f_2bd7, Role::MirrorColours),
    (0x61e9_8125_98bd_0254, Role::MirrorColours),
    (0xb40b_64d9_7932_f31d, Role::MirrorSky),
];

pub(crate) fn role_of(of: &Pipeline) -> Option<Role> {
    let hash = of.compute.or(of.pixel)?;
    ROLES.iter().find(|r| r.0 == hash).map(|r| r.1)
}

/// The engine's root parameter and the entry of its table where a program has a view.
type Place = (u8, u32);
/// What the program writes that a pass of ours goes over.
fn written(role: Role) -> Place {
    (1, match role {
        Role::Resolves => 22,
        Role::Keeps => 2,
        Role::Air => 4,
        Role::Transparent | Role::Measures => 3,
        _ => 13,
    })
}
/// The picture's depth, for the program of [`Role::Misses`].
const DEPTH_OF_MISSES: Place = (0, 125);
/// What the first root constant of that program says its rays are from; from 2 on it is water, which keeps its sky.
const OPAQUE: u32 = 0;
const SEEN_THROUGH: u32 = 1;
/// The bytes of one place's light, and by how much more than the light around it is lit: with less a phone's screen is dark.
const MEASURED: u64 = 56;
const MEASURED_TIMES: f32 = 3.0;

/// The player's choices, as the bits of floats.
struct Choices {
    share: AtomicU32,
    neutral: AtomicU32,
    reflections: AtomicU32,
    air: AtomicU32,
    mirror: AtomicU32,
}
static CHOICES: Choices = Choices {
    share: AtomicU32::new(0.8f32.to_bits()),
    neutral: AtomicU32::new(0),
    reflections: AtomicU32::new(0),
    air: AtomicU32::new(1f32.to_bits()),
    mirror: AtomicU32::new(1f32.to_bits()),
};

/// The player chooses (nothing: as it usually is). They count from the next frame on, and only without rays.
pub(crate) fn set(of: Light, value: Option<f64>) {
    let (to, usual, most) = match of {
        Light::Estimate => (&CHOICES.share, 0.8, 4.0),
        Light::Neutral => (&CHOICES.neutral, 0.0, 2.0),
        Light::Reflections => (&CHOICES.reflections, 0.0, 1.0),
        Light::Air => (&CHOICES.air, 1.0, 16.0),
        Light::Mirror => (&CHOICES.mirror, 1.0, 16.0),
        _ => return,
    };
    let value = value.filter(|v| v.is_finite()).map_or(usual, |v| v as f32).clamp(0.0, most);
    to.store(value.to_bits(), Relaxed);
}

/// Of one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    pub(super) share: f32,
    pub(super) neutral: f32,
    pub(super) reflections: f32,
    pub(super) air: f32,
    pub(super) mirror: f32,
}

impl Wanted {
    pub(super) fn now() -> Wanted {
        let of = |v: &AtomicU32| f32::from_bits(v.load(Relaxed));
        let c = &CHOICES;
        Wanted { share: of(&c.share), neutral: of(&c.neutral), reflections: of(&c.reflections), air: of(&c.air), mirror: of(&c.mirror) }
    }

    /// Whether anything of ours follows the engine's program.
    fn follows(&self, role: Role) -> bool {
        match role {
            Role::Resolves | Role::Transparent | Role::Measures => self.share > 0.0,
            Role::Keeps => self.share > 0.0 || self.reflections > 0.0,
            Role::Air => self.share > 0.0 && self.air > 0.0,
            Role::Misses => self.reflections > 0.0,
            Role::MirrorColours | Role::MirrorSky => self.share > 0.0 && self.mirror > 0.0,
        }
    }
}

/// Ours, in the order of [`CODE`].
#[derive(Clone, Copy, Debug)]
enum Part {
    Keep,
    Mean,
    Place,
    Gather,
    GatherMore,
    Raise,
    Air,
    Reflect,
    Bound,
    Neutral,
    Nothing,
    Measured,
}
const CODE: [&[u8]; 12] = [
    include_bytes!("../../shaders/estimate_keep.dxil"),
    include_bytes!("../../shaders/estimate_mean.dxil"),
    include_bytes!("../../shaders/estimate_place.dxil"),
    include_bytes!("../../shaders/estimate_gather.dxil"),
    include_bytes!("../../shaders/estimate_gather_more.dxil"),
    include_bytes!("../../shaders/estimate_raise.dxil"),
    include_bytes!("../../shaders/estimate_clear_air.dxil"),
    include_bytes!("../../shaders/estimate_reflect_light.dxil"),
    include_bytes!("../../shaders/estimate_bound_light.dxil"),
    include_bytes!("../../shaders/estimate_neutral.dxil"),
    include_bytes!("../../shaders/estimate_nothing.dxil"),
    include_bytes!("../../shaders/estimate_measured.dxil"),
];
const CORNER: &[u8] = include_bytes!("../../shaders/estimate_corner.dxil");
const MIRROR: &[u8] = include_bytes!("../../shaders/estimate_mirror.dxil");

/// The bytes of what is kept from frame to frame, as `shaders/estimate.hlsl` has it: the cells and the points.
const CELLS: u64 = 64 * 36;
const CELL_BYTES: u64 = (79 * CELLS + 2) * 16;
const POINT_BYTES: u64 = (160 * 90 * 16 + 2) * 16;

type Groups = (Part, [u32; 2], u32);

const PLACE: Groups = (Part::Place, [8, 9], 1);
const GATHER: Groups = (Part::Gather, [5, 90], 1);

/// What follows where reflections find nothing. (They read a point's own surface, and none of those beside it.)
fn behind_reflections(groups: [u32; 2]) -> [Groups; 3] {
    [PLACE, GATHER, (Part::Reflect, groups, 1)]
}

struct Passes {
    signature: ID3D12RootSignature,
    parts: Vec<ID3D12PipelineState>,
    /// For a mirror's view, by the format of what is drawn into.
    mirror: Mutex<Vec<(u32, Option<ID3D12PipelineState>)>>,
    cells: ID3D12Resource,
    points: ID3D12Resource,
}

/// The colours of a mirror's view as its mask was made from them: the texture's object, its description, its number, the view, and the frame.
#[derive(Clone, Copy)]
struct Colours {
    object: usize,
    shape: [u32; 14],
    id: u32,
    words: Option<[u32; 10]>,
    frame: u64,
}

/// What the renderer keeps for it.
pub(super) struct Estimate {
    /// Nothing is built for rays in this run.
    pub(super) without_rays: AtomicBool,
    passes: OnceLock<Option<Passes>>,
    colours: Mutex<Option<Colours>>,
    /// The roles somebody followed already (for the log).
    said: AtomicU32,
}

impl Default for Estimate {
    fn default() -> Estimate {
        Estimate { without_rays: AtomicBool::new(!crate::render::light::rays()), passes: OnceLock::new(), colours: Mutex::default(), said: AtomicU32::new(0) }
    }
}

// SAFETY: D3D12 objects are free-threaded; the rest is behind locks.
unsafe impl Send for Estimate {}
// SAFETY: as above.
unsafe impl Sync for Estimate {}

fn code(bytes: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() }
}

impl Passes {
    fn new(device: &ID3D12Device) -> Result<Passes, String> {
        // SAFETY: plain creations; programs of ours, whose root signature stands in each of them.
        let (signature, parts) = unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE[0]).map_err(err("the light estimate's root signature"))?;
            let make = |bytes: &&[u8]| {
                let mut desc =
                    D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())), CS: code(bytes), ..Default::default() };
                let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
                std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
                made.map_err(err("a program of the light estimate"))
            };
            (signature.clone(), CODE.iter().map(make).collect::<Result<Vec<_>, _>>()?)
        };
        // (New memory of the card's is nought: nothing is kept yet, which the programs ask first.)
        Ok(Passes { signature, parts, mirror: Mutex::default(), cells: own_buffer(device, CELL_BYTES)?, points: own_buffer(device, POINT_BYTES)? })
    }

    /// The pipeline that adds light into a target of `format`.
    fn mirror(&self, device: &ID3D12Device, format: u32) -> Option<ID3D12PipelineState> {
        let mut made = self.mirror.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = made.iter().find(|m| m.0 == format) {
            return p.clone();
        }
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ONE,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: 0xf,
            ..Default::default()
        };
        let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
        formats[0] = DXGI_FORMAT(format as i32);
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(self.signature.clone())),
            VS: code(CORNER),
            PS: code(MIRROR),
            BlendState: blend,
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, DepthClipEnable: true.into(), ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: formats,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        // SAFETY: the description names programs and a signature that live for the call.
        let p = unsafe { device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc) };
        // SAFETY: made above, and not used again.
        unsafe { std::mem::ManuallyDrop::drop(&mut desc.pRootSignature) };
        let p = p.inspect_err(|e| tracing::warn!("mirror light: none into format {format}: {e}")).ok();
        made.push((format, p.clone()));
        p
    }
}

/// What our programs wrote is there for the next; with `all` what anybody did before is over (a mirror's pixels read our cells).
fn barrier(list: &ID3D12GraphicsCommandList7, all: bool) {
    let (sync, access) = if all {
        (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON)
    } else {
        (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS)
    };
    let all = D3D12_GLOBAL_BARRIER { SyncBefore: sync, SyncAfter: sync, AccessBefore: access, AccessAfter: access };
    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &all } };
    // SAFETY: a list of the caller's; the barrier lives for the call.
    unsafe { list.Barrier(&[group]) };
}

/// The formats of a depth texture; 32 bits of depth alone if `whole`.
fn is_depth(format: u32, whole: bool) -> bool {
    matches!(pc_format(format), 19 | 20 | 39 | 40) || !whole && matches!(pc_format(format), 44 | 45)
}

/// A texture at an entry.
struct Seen {
    slot: u32,
    object: usize,
    tex: Arc<Tex>,
    words: Option<[u32; 10]>,
}

impl Seen {
    fn size(&self) -> [u32; 2] {
        [self.tex.title.width as u32, self.tex.title.height]
    }
    /// It is the depth of a depth texture, not its stencil.
    fn shows_depth(&self, whole: bool) -> bool {
        let t = &self.tex.title;
        is_depth(t.format, whole) && !t.volume() && t.samples == 1 && self.tex.view(self.words.as_ref(), false).is_some_and(|(w, part)| part.plane == 0 && w[1] == 4)
    }
}

impl Recorder {
    /// What the program of the last draw or dispatch does that something of ours follows, while nothing is built for rays.
    #[inline]
    pub(super) fn role(&self) -> Option<Role> {
        let role = self.program.as_ref()?.1.role?;
        self.r.estimate.without_rays.load(Relaxed).then_some(role)
    }

    /// What a program of the engine's has at an entry, if it is a texture of the card's.
    ///
    /// # Safety
    /// Behind [`Recorder::arguments`] for it.
    unsafe fn seen(&mut self, n: usize, roots: &Roots, (param, entry): Place) -> Option<Seen> {
        let i = roots.table_at(param)?;
        // SAFETY: the caller's: the records are bound now.
        let (slot, says) = unsafe {
            let record = self.cell(n, i, entry).record;
            if record == 0 {
                return None;
            }
            (self.slot_of(n, i, entry), self.r.views.read(record)?)
        };
        let (object, words) = match says {
            Says::Shader { resource, desc } | Says::Unordered { resource, desc } => (resource.object, desc),
            Says::Placed { resource, desc, .. } if resource[0] != D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let address = self.r.space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
                let object = self.r.textures.target_at(address).or_else(|| self.r.textures.copied_at(address))?;
                (object, desc[..10].try_into().ok())
            }
            _ => return None,
        };
        Some(Seen { slot, object, tex: self.r.textures.get(object)?, words })
    }

    /// What a program reads as a 2D shader texture at an entry, if it `fits`.
    /// Decodes the record and checks `fits` before resolving a descriptor slot.
    ///
    /// # Safety
    /// As [`Self::seen`].
    unsafe fn seen_read(&mut self, n: usize, roots: &Roots, (param, entry): Place, fits: &impl Fn(&Seen) -> bool) -> Option<Seen> {
        let i = roots.table_at(param)?;
        let record = self.slot_record(n, i, entry);
        if record == 0 {
            return None;
        }
        // SAFETY: the caller's: the record is bound now.
        let says = unsafe { self.r.views.read(record)? };
        let (object, words) = match says {
            Says::Shader { resource, desc } => (resource.object, desc),
            // (What a program writes is no texture it reads: its view is another kind.)
            Says::Placed { unordered: false, resource, desc } if resource[0] != D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let address = self.r.space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
                let object = self.r.textures.target_at(address).or_else(|| self.r.textures.copied_at(address))?;
                (object, desc[..10].try_into().ok())
            }
            _ => return None,
        };
        let tex = self.r.textures.get(object)?;
        if tex.title.volume() || !tex.view(words.as_ref(), false).is_some_and(|(w, _)| w[1] == 4) {
            return None;
        }
        let mut seen = Seen { slot: 0, object, tex, words };
        if !fits(&seen) {
            return None;
        }
        // SAFETY: the caller's: the record is bound now.
        seen.slot = unsafe { self.slot_of(n, i, entry) };
        Some(seen)
    }

    // VK #5222. A published ring slot can still be named by earlier draws.
    // Check candidate SRVs before taking a slot. Output UAVs keep the normal
    // binding path because binding one can create its texture.
    unsafe fn candidate(&mut self, n: usize, roots: &Roots, place: Place, fits: &impl Fn(&Seen) -> bool) -> Option<Seen> {
        static CHECK: OnceLock<bool> = OnceLock::new();
        // SAFETY: as for seen, the caller holds the bound records.
        unsafe {
            if *CHECK.get_or_init(|| crate::render::dlss_inputs::says("LARP_PC_ESTIMATE_CHECK_VIEW")) {
                self.seen_read(n, roots, place, fits)
            } else {
                self.seen(n, roots, place).filter(fits)
            }
        }
    }

    /// The first texture a program reads (two dimensions, no whole numbers) that `fits`.
    ///
    /// # Safety
    /// As [`Self::seen`].
    unsafe fn read_by(&mut self, n: usize, roots: &Roots, plan: &Plan, fits: impl Fn(&Seen) -> bool) -> Option<Seen> {
        const FLAT: u8 = 2;
        let views = plan.stages.iter().flat_map(|s| &s.srvs).flat_map(|run| &run.views).filter(|(_, v)| v.shape == FLAT);
        for (_, v) in views {
            // SAFETY: the caller's.
            if let Some(seen) = unsafe { self.candidate(n, roots, (v.slot, v.entry), &fits) } {
                return Some(seen);
            }
        }
        None
    }

    /// The first depth texture a program reads that `fits`. Darner 5ae6208e1d (#1228, GPL-3.0-or-later): on AMD cards a program may reach its textures
    /// by their place in the heap instead of a register; there, where no register has one, those entries are looked at too. (The pack names each entry
    /// of a table that a program may read any of.)
    ///
    /// # Safety
    /// As [`Self::seen`].
    unsafe fn depth_read_by(&mut self, n: usize, roots: &Roots, plan: &Plan, fits: impl Fn(&Seen) -> bool) -> Option<Seen> {
        // SAFETY: the caller's.
        let there = unsafe { self.read_by(n, roots, plan, &fits) };
        if there.is_some() || crate::render::card::radeon().is_none() {
            return there;
        }
        // SAFETY: the caller's.
        plan.slot_entries.iter().find_map(|&place| unsafe { self.seen_read(n, roots, place, &fits) })
    }

    /// (All that the passes read and write is their own, or the engine's program was at it just before, in the same list. The mirror's light says so itself.)
    fn passes<'a>(&mut self) -> Option<&'a Passes> {
        let r = self.shared();
        let make = || Passes::new(&r.device).inspect_err(|e| tracing::warn!("light estimate: none: {e}")).ok();
        r.estimate.passes.get_or_init(make).as_ref()
    }

    /// The program of [`Role::Misses`] is left out: nearly every ray comes to it, and floors seen at a slant would be white with the sky. With the
    /// estimate for reflections it runs for what one sees through, and the estimate goes over it.
    pub(super) fn misses_nothing(&self, pipe: Pipe) -> bool {
        match ctx!(self, pipe.values().1, u32) {
            OPAQUE => true,
            SEEN_THROUGH => !Wanted::now().follows(Role::Misses),
            _ => false,
        }
    }

    /// In place of that program: what its rays reflect is nothing.
    ///
    /// # Safety
    /// As [`Self::follow`].
    pub(super) unsafe fn reflect_nothing(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe) {
        // SAFETY: the caller's.
        unsafe {
            let Some(roots) = pipe.roots(self.ctx) else { return };
            let image = self.seen(1, &roots, written(Role::Misses));
            match image.filter(|i| pc_format(i.tex.title.format) == 26 && !i.tex.title.volume()) {
                Some(image) => self.run_passes(list, &image, image.slot, [0.0; 2], [0; 2], &[(Part::Nothing, image.size().map(|s| s.div_ceil(8)), 1)]),
                None => self.r.why("reflections without rays: no picture to clear"),
            }
        }
    }

    /// Passes of ours over `image`, with `depth` (a slot) and its size. The list's state for dispatches is ours then.
    unsafe fn run_passes(&mut self, list: &ID3D12GraphicsCommandList7, image: &Seen, depth: u32, [level, other]: [f32; 2], size: [u32; 2], parts: &[(Part, [u32; 2], u32)]) {
        let Some(p) = self.passes() else { return };
        let views = self.r.views.clone();
        let words = [level.to_bits(), other.to_bits(), size[0], size[1], 0, 0];
        // SAFETY: a list with the views' heap; the engine's program has just used what the two slots show, in the layouts they need; buffers and
        // programs that live as long as the renderer.
        unsafe {
            barrier(list, true);
            list.SetComputeRootSignature(&p.signature);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, views.card(depth));
            list.SetComputeRootDescriptorTable(2, views.card(image.slot));
            list.SetComputeRootUnorderedAccessView(3, p.cells.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, p.points.GetGPUVirtualAddress());
            for &(part, [x, y], z) in parts {
                list.SetPipelineState(&p.parts[part as usize]);
                list.Dispatch(x, y, z);
                barrier(list, false);
            }
        }
        self.forget_state(1);
    }

    /// The pipeline and the arguments of one kind are set anew for the engine's next work.
    fn forget_state(&mut self, n: usize) {
        self.state = 0;
        self.sets[n].anew(0);
    }

    fn say_once(&self, role: Role, size: [u32; 2], with: f32) {
        let bit = 1 << role as u32;
        if self.r.estimate.said.fetch_or(bit, Relaxed) & bit == 0 {
            tracing::info!("light estimate: follows the engine's program that {role:?}, {}x{}, at {with}", size[0], size[1]);
        }
    }

    /// Behind a dispatch of the engine's program of `role`, with nothing built for rays.
    ///
    /// # Safety
    /// The dispatch was recorded just now, with [`Recorder::arguments`]; the context's thread.
    pub(super) unsafe fn follow(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, plan: &Plan, role: Role) {
        const GATHERED: [(Part, [u32; 2], u32); 3] = [PLACE, GATHER, (Part::GatherMore, [450, 1], 1)];
        let wanted = Wanted::now();
        if !wanted.follows(role) || role == Role::Misses && ctx!(self, pipe.values().1, u32) > SEEN_THROUGH {
            return;
        }
        // SAFETY: the caller's.
        unsafe {
            let Some(roots) = pipe.roots(self.ctx) else { return };
            if role == Role::Measures {
                return self.light_measured(list, pipe, &roots, wanted.share);
            }
            let volume = matches!(role, Role::Air | Role::Transparent);
            let format = if role == Role::Resolves { 42 } else { 26 };
            let image = self.seen(1, &roots, written(role));
            let Some(image) = image.filter(|i| pc_format(i.tex.title.format) == format && i.tex.title.volume() == volume) else {
                return self.r.why(&format!("light estimate: not where the engine {role:?}: another picture"));
            };
            let size = image.size();
            let groups = size.map(|s| s.div_ceil(8));
            match role {
                Role::Resolves if wanted.neutral > 0.0 => {
                    self.run_passes(list, &image, image.slot, [wanted.neutral, 0.0], size, &[(Part::Neutral, groups, 1)]);
                }
                Role::Resolves => {
                    let Some(depth) = self.depth_read_by(1, &roots, plan, |s| s.shows_depth(false) && s.size() == size) else {
                        return self.r.why("light estimate: no depth of the picture's size where the engine resolves its light");
                    };
                    let parts = [GATHERED[0], GATHERED[1], GATHERED[2], (Part::Raise, groups, 1)];
                    self.run_passes(list, &image, depth.slot, [wanted.share, 0.0], size, &parts);
                }
                Role::Keeps => self.run_passes(list, &image, image.slot, [wanted.share, 0.0], size, &[(Part::Keep, [64, 36], 1), (Part::Mean, [1, 1], 1)]),
                Role::Air | Role::Transparent => {
                    let most = if role == Role::Air { wanted.air } else { 1.0 };
                    let deep = image.tex.title.depth.div_ceil(2);
                    self.run_passes(list, &image, image.slot, [wanted.share, most], size, &[(Part::Air, groups, deep)]);
                }
                _ => {
                    // (Its picture is half the scene's.)
                    let twice = |s: &Seen| s.shows_depth(true) && (0..2).all(|i| s.size()[i].abs_diff(2 * size[i]) <= 1);
                    let depth = match self.candidate(1, &roots, DEPTH_OF_MISSES, &twice) {
                        None => self.depth_read_by(1, &roots, plan, twice),
                        there => there,
                    };
                    match depth {
                        Some(depth) => {
                            let parts = behind_reflections(groups);
                            self.run_passes(list, &image, depth.slot, [wanted.reflections, 0.0], depth.size(), &parts);
                        }
                        None => self.run_passes(list, &image, image.slot, [wanted.reflections, 0.0], size, &[(Part::Bound, groups, 1)]),
                    }
                }
            }
            self.say_once(role, size, wanted.share);
        }
    }

    /// The light the engine measured is no less than the light around.
    unsafe fn light_measured(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, roots: &Roots, share: f32) {
        // SAFETY: the caller's: the engine's program wrote these bytes just now.
        unsafe {
            let (param, entry) = written(Role::Measures);
            let Some(i) = roots.table_at(param) else { return };
            let record = self.cell(1, i, entry).record;
            let Some((address, bytes)) = (record != 0).then(|| self.r.views.own_bytes_shown(record)).flatten() else {
                return self.r.why("light estimate: no bytes where the engine measures light");
            };
            let count = ctx!(self, pipe.values().1, u32).min(u32::try_from(bytes / MEASURED).unwrap_or(u32::MAX));
            let at = self.r.space.va(address);
            let Some(p) = self.passes().filter(|_| count != 0 && at != 0) else { return };
            let words = [(share * MEASURED_TIMES).to_bits(), 0, 0, 0, count, 0];
            barrier(list, true);
            list.SetComputeRootSignature(&p.signature);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootUnorderedAccessView(3, p.cells.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, at);
            list.SetPipelineState(&p.parts[Part::Measured as usize]);
            list.Dispatch(count.div_ceil(32), 1, 1);
            barrier(list, false);
            self.forget_state(1);
            self.say_once(Role::Measures, [count, 1], share);
        }
    }

    /// Behind the draw that makes the mask of a mirror's view: which texture its colours are.
    ///
    /// # Safety
    /// As [`Self::follow`], for a draw.
    pub(super) unsafe fn note_mirror(&mut self, plan: &Plan) {
        // SAFETY: the caller's.
        unsafe {
            let Some(roots) = Pipe::Graphics.roots(self.ctx) else { return };
            let colours = self.read_by(0, &roots, plan, |s| matches!(pc_format(s.tex.title.format), 27..=29));
            let Some(c) = colours else { return self.r.why("mirror light: a mask without colours") };
            let Some(What::Texture { desc, .. }) = resources::what(c.object) else { return };
            let noted = Colours { object: c.object, shape: desc, id: c.tex.id, words: c.words, frame: self.r.space.frames() };
            *self.r.estimate.colours.lock().unwrap_or_else(|e| e.into_inner()) = Some(noted);
        }
    }

    /// Before the sky is drawn into a mirror's view, which is lit by then: the light around on its colours, within the sky's viewport and scissor.
    /// Whether something was recorded: the engine's targets, state and arguments have to be set again.
    ///
    /// # Safety
    /// Behind [`Recorder::bind_targets`] and [`Recorder::fixed_state`] for the sky's draw.
    pub(super) unsafe fn light_mirror(&mut self, list: &ID3D12GraphicsCommandList7) -> bool {
        let wanted = Wanted::now();
        if !wanted.follows(Role::MirrorSky) {
            return false;
        }
        let r = self.shared();
        let noted = *r.estimate.colours.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = noted.filter(|c| c.frame == r.space.frames()) else {
            r.why("mirror light: no colours of the view in this frame");
            return false;
        };
        let Some(from) = r.textures.get(c.object).filter(|t| t.id == c.id) else { return false };
        let view = ctx!(self, at::TARGETS, usize);
        if view == 0 {
            return false;
        }
        // SAFETY: the target the engine has bound.
        let Ok((to, target)) = (unsafe { self.targets.get(&r.textures, view, false) }) else { return false };
        let (handle, format) = (target.at, target.format());
        let decode = match from.view(c.words.as_ref(), false).map(|(w, _)| w[0]) {
            Some(28) => 1.0f32,
            Some(29) => 0.0,
            _ => return false,
        };
        let flat = |t: &Tex| t.title.samples == 1 && !t.title.volume();
        if to.id == from.id || (to.title.width, to.title.height) != (from.title.width, from.title.height) || !flat(&to) || !flat(&from) {
            r.why("mirror light: the lit picture and the colours do not match");
            return false;
        }
        if let Some(touch) = self.touch() {
            touch.ours = true;
        }
        let Some((p, pipeline)) = self.passes().and_then(|p| Some((p, p.mirror(&r.device, format)?))) else { return false };
        let slot = self.ring_slots(1);
        r.views.own(slot, c.object, &c.shape, c.words.as_ref(), false);
        self.tracker.visit(&from, Range::whole(&from));
        self.tracker.memory();
        self.tracker.emit(list);
        let words = [(wanted.share * wanted.mirror).to_bits(), 0, 0, 0, 0, decode.to_bits()];
        // SAFETY: an open list with the views' heap; the colours are at home, the target is one; buffers and programs that live as long as the renderer.
        unsafe {
            list.SetGraphicsRootSignature(&p.signature);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetGraphicsRootDescriptorTable(1, r.views.card(slot));
            list.SetGraphicsRootUnorderedAccessView(3, p.cells.GetGPUVirtualAddress());
            list.SetGraphicsRootUnorderedAccessView(4, p.points.GetGPUVirtualAddress());
            list.OMSetRenderTargets(1, Some(&handle), false, None);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.DrawInstanced(3, 1, 0, 0);
        }
        self.tracker.after_visit(&from, Range::whole(&from));
        self.targets_of = None;
        self.fixed.topology = None;
        self.forget_state(0);
        self.say_once(Role::MirrorSky, [to.title.width as u32, to.title.height], wanted.share * wanted.mirror);
        true
    }
}
