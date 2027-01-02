//! VIPT's programs as the build script made them (`build_vipt.rs`), and what each of them reads: that stands in the program itself.

include!(concat!(env!("OUT_DIR"), "/vipt_programs.rs"));

/// The build had a compiler for them. Without one there are none, and F1 says so.
pub(super) fn there() -> bool {
    !PROGRAMS.is_empty()
}

/// A program, for pictures of one of [`super::world::SIZES`].
pub(super) fn code(name: &str, level: usize) -> Result<&'static [u8], String> {
    PROGRAMS.iter().find(|(of, _)| *of == name).map(|(_, code)| code[level]).ok_or_else(|| format!("this build has no program {name}"))
}

/// What kind of register it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Sampler,
    Constants,
    Read,
    Written,
}

/// A register that a program declares. `shape`: the kind of resource as DXIL numbers them (11 raw bytes), which binding data has too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Declared {
    pub(super) kind: Kind,
    pub(super) space: u32,
    pub(super) register: u32,
    pub(super) shape: u32,
}

fn word(code: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(code.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// One part of a DXIL container, by its four letters.
pub(super) fn part<'a>(code: &'a [u8], letters: &[u8; 4]) -> Option<&'a [u8]> {
    if code.get(..4)? != b"DXBC" {
        return None;
    }
    (0..word(code, 28)? as usize).find_map(|i| {
        let at = word(code, 32 + 4 * i)? as usize;
        let len = word(code, at + 4)? as usize;
        (code.get(at..at + 4)? == letters).then(|| code.get(at + 8..at + 8 + len)).flatten()
    })
}

/// The registers a program declares, from the part that tells the pipeline of them (`PSV0`). `None`: that part is not as it should be.
pub(super) fn declared(code: &[u8]) -> Option<Vec<Declared>> {
    let part = part(code, b"PSV0")?;
    let mut at = 4 + word(part, 0)? as usize;
    let count = word(part, at)? as usize;
    at += 4;
    if count == 0 {
        return Some(Vec::new());
    }
    let stride = word(part, at)? as usize;
    at += 4;
    let mut all = Vec::with_capacity(count);
    for i in 0..count {
        let of = |n: usize| word(part, at + stride * i + 4 * n);
        let kind = match of(0)? {
            1 => Kind::Sampler,
            2 => Kind::Constants,
            3..=5 => Kind::Read,
            6..=9 => Kind::Written,
            _ => return None,
        };
        // (Ours name one register at a time.)
        let (space, first, last) = (of(1)?, of(2)?, of(3)?);
        if first != last || stride < 24 {
            return None;
        }
        all.push(Declared { kind, space, register: first, shape: of(4)? });
    }
    all.sort_unstable();
    Some(all)
}

/// The rays of `trace.hlsl` as they are, in short programs and in long ones (`-DONE_WALK`), beside what they were
/// (`-DRAYS_BEFORE`), over a made-up street: bit by bit, and how long each takes.
#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    use super::super::world;
    use crate::render::rays::own_buffer;
    use crate::render::testgpu::{Gpu, committed};

    const BENCH: &str = r#"// The rays of trace.hlsl over a made-up street, for programs.rs: what each finds lies in "dump", to be compared bit by bit.
#include "path.hlsl"
#define REC_VIEW 10u
#define REC_SHIFT 12u
#define DEPTH 20u
#define FACING 21u
#define MASK 22u
#define DEPTH_TO 23u
#define FACING_TO 24u
#define WIDE 1024u
uint mix_(uint a, uint b) { return hash32(a ^ (b + 0x9e3779b9u + (a << 6) + (a >> 2))); }
uint mix_(uint a, float3 v) { return mix_(mix_(mix_(a, asuint(v.x)), asuint(v.y)), asuint(v.z)); }
float dice_(inout uint seed) { seed = hash32(seed + 0x9e3779b9u); return float(seed >> 8) / 16777216.0; }
uint halves(float a, float b) { return f32tof16(a) | f32tof16(b) << 16; }
[RootSignature(RS)][numthreads(1, 1, 1)]
void setup()
{
    world.Store(0, 7u); world.Store2(16, uint2(WIDE, WIDE)); world.Store4(32, uint4(REC_VIEW, REC_SHIFT, 7u, 0u));
    float3 s = normalize(float3(0.5, -0.35, 0.6)), eye = float3(310.0, -1200.0, 41.0);
    world.Store4(48, uint4(asuint(s), 1u)); world.Store4(64, uint4(asuint(float3(3.0, 2.8, 2.5)), 0u));
    world.Store(76, 200u); world.Store3(80, asuint(eye)); world.Store(124, asuint(0.05));
    for (uint k = 0; k < 2u; k++)
    {
        uint a = OFF_CAM + k * 96u;
        world.Store4(a, asuint(float4(0.9, 0.0, 0.0, 1.0))); world.Store4(a + 16u, asuint(float4(0.0, 0.0, 0.5, 0.0)));
        world.Store4(a + 32u, asuint(float4(0.0, 1.0, -0.1, 0.0))); world.Store4(a + 48u, asuint(float4(eye, 0.0)));
    }
    world.Store2(776, uint2(REC_VIEW, REC_SHIFT)); world.Store2(800, uint2(WIDE, WIDE));
    world.Store4(816, asuint(float4(1.0, 0.0, 0.9, 0.0))); world.Store4(832, asuint(float4(0.0, 0.0, 0.0, 1.0))); world.Store3(848, asuint(float3(0.0, 0.5, -0.1)));
    world.Store4(864, uint4(DEPTH, FACING, MASK, 0u)); world.Store4(880, uint4(asuint(-s), 0u));
    uint seed = 77u;
    [loop] for (uint i = 0; i < 200u; i++)
    {
        uint a = OFF_LAMP + i * LAMP_SIZE, type = i & 3u;
        float3 at = float3(dice_(seed) * 90.0 - 45.0, dice_(seed) * 80.0, dice_(seed) * 5.0 - 0.5), d = normalize(float3(dice_(seed) - 0.5, dice_(seed) - 0.5, -1.0));
        float far = 6.0 + 14.0 * dice_(seed);
        world.Store4(a, asuint(float4(at, 1.0 / (far * far))));
        world.Store4(a + 16u, uint4(asuint(float3(dice_(seed), dice_(seed), dice_(seed)) * 20.0), type));
        world.Store4(a + 32u, asuint(float4(d, 0.04)));
        world.Store4(a + 48u, uint4(asuint(1.0), 0u, type == 1u ? halves(2.0, -0.5) : 0u, 0u));
        world.Store4(a + 64u, uint4(halves(0.2, type == 2u ? 1.0 : 0.2), halves(1.0, 1.0), 0u, 0u));
        float3 side, up; frame(d, side, up);
        world.Store4(a + 80u, uint4(asuint(side), asuint(1.0)));
        world.Store4(OFF_CLIP + i * 256u, uint4(f32tof16(1.0) << 16 | (i % 5u == 0u ? 1u : 0u), asuint(1.0), 0u, 0u));
        world.Store4(OFF_CLIP + i * 256u + 16u, asuint(float4(up, 1.0)));
        world.Store4(a + 56u, uint4(type == 3u ? halves(1.0, 1.0) : world.Load(a + 56u), world.Load(a + 60u), world.Load(a + 64u), world.Load(a + 68u)));
        world.Store4(OFF_BEAM + i * 32u + 16u, uint4(halves(1.0, 1.0), 0u, 0u, 0u));
    }
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void prime(uint3 id : SV_DispatchThreadID)
{
    header(); sunHeader();
    float3 d = sunRay(id.xy); float l = length(d);
    HitMesh mesh; Hit h = intersect(0.0, d / l, 0.05, 900.0, mesh); h = withGeometry(h, mesh, 0.0, d / l);
    RWTexture2D<float> depth = ResourceDescriptorHeap[DEPTH_TO]; RWTexture2D<float4> facing = ResourceDescriptorHeap[FACING_TO], mask = ResourceDescriptorHeap[MASK];
    depth[id.xy] = h.kind ? 1.0 - l / h.t : 0.0; // (one unit deep per length of the way)
    float3 n = h.kind ? h.normal : float3(0, 0, 1);
    float2 e = octEncode(n); uint v = uint(round(e.x * 4095.0)) | uint(round(e.y * 4095.0)) << 12;
    facing[id.xy] = float4(0.0, v & 255u, (v >> 8) & 255u, v >> 16) / 255.0 + float4(0.0, 1.0, 1.0, 1.0) * (0.25 / 255.0);
    mask[id.xy] = ((hash32(id.x >> 4 ^ (id.y >> 4) * 977u) & 7u) ? 1.0 : 0.0).xxxx;
}
static float3 gP, gN, gO, gD;
static bool gThere;
static uint gAt;
void begin_(uint2 id, uint salt)
{
    header(); sunHeader(); loadLamps();
    gAt = (id.y * WIDE + id.x) * 16u;
    float z = sunDepth(id);
    gThere = z > 0.0;
    gP = sunRay(id) * z; gN = sunNormal(id); gO = gP + gN * 0.012;
    gSeed = hash32(id.x + id.y * WIDE) ^ salt; gDimension = 0u;
    gD = cosineSample(gN, rnd2());
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kBeyond(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID)
{
    begin_(id.xy, 1u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    gMirror = (group.x & 3u) == 0u; gSea = gMirror;
    Hit h = beyond(gO, gD, 0.002, reach);
    uint v = mix_(mix_(1u, h.position), h.normal);
    v = mix_(mix_(mix_(mix_(v, asuint(h.bary.x)), asuint(h.bary.y)), h.instance), asuint(h.worldArea));
    dump.Store4(gAt, uint4(h.kind | (h.shaped ? 2u : 0u) | (h.mirrored ? 4u : 0u) | h.prim << 8, asuint(h.t), h.record, mix_(v, gPane)));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kClear(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID)
{
    begin_(id.xy, 2u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    gSkip = (group.x & 3u) == 0u ? 0.4 : 0.004;
    bool a = clear(gO, gD, sunReach);
    dump.Store4(gAt, uint4(a, gPane, 0u, 1u));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kLamp(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID)
{
    begin_(id.xy, 3u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    bool a = clearToLamp(gO, gD, 20.0, (group.x & 1u) ? 12.0 : -1.0); // (in the second scene not as far as in the first, or as far)
    dump.Store4(gAt, uint4(a, gPane, 0u, 1u));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kDirect(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy, 4u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    float3 e = direct<1>(gP, gN, gN, 1u, 0.04, false);
    dump.Store4(gAt, uint4(asuint(e), gLit | gDimension << 8));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kDirect4(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy, 5u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    float3 e = direct<4>(gP, gN, gN, 4u, 0.04, false);
    dump.Store4(gAt, uint4(asuint(e), gLit | gDimension << 8));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kBlock(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy, 6u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    gBlocker = 0u;
    float a = building(gO, gD, 0.01, sunReach), b = block(1u, 0xE5u, gO, gD, 0.01, sunReach);
    float c = 0.0; bool tree = gTree, wood = false;
    if (b >= 0.0) { c = castBy(); wood = ofWood(); }
    if (tree) { gSolid = true; c += block(1u, 0xE5u, gO, gD, 0.01, sunReach, RAY_FLAG_FORCE_NON_OPAQUE); gSolid = false; }
    dump.Store4(gAt, uint4(asuint(a), asuint(b), asuint(c), gBlocker << 3 | (tree ? 1u : 0u) | (wood ? 2u : 0u) | (gInside ? 4u : 0u)));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kSolid(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy, 7u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    bool a = grownOn(gP, gN, 0.05), b = buried(gP - gN * 0.02, gD, 0.0, 0.5, false); float c = underFloor(gP - float3(0.0, 0.0, 0.05), 0.145);
    uint lift; float3 o = gO; Hit h = fromFloor(o, gD, gN, 0.0, reach, SOLE, lift);
    Outer u = outside(gP, gN, -normalize(gP), length(gP));
    dump.Store4(gAt, uint4(uint(a) | uint(b) << 1 | lift << 2, asuint(c), asuint(h.t), packOuter(u)));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kFigure(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy * 4u, 8u); gAt = (id.y * WIDE + id.x) * 16u; if (!gThere) { dump.Store4(gAt, 0u); return; }
    bool a = figureAround(gP + gN), b = onFigure(gP + gN, gD, 3.0);
    dump.Store4(gAt, uint4(a, b, 0u, 1u));
}
[RootSignature(RS)][numthreads(8, 8, 1)]
void kFollow(uint3 id : SV_DispatchThreadID)
{
    begin_(id.xy, 9u); if (!gThere) { dump.Store4(gAt, 0u); return; }
    axes(gCam);
    bool sharp = (id.x & 64u) != 0u;
    float3 d = sharp ? reflect(normalize(gP), gN) : gD;
    float away; float3 face, light = follow(gO, d, 0.0, sharp ? 0.02 : 0.5, away, face);
    dump.Store4(gAt, uint4(asuint(light), mix_(mix_(asuint(away), face), gRays)));
}
[RootSignature(RS)][numthreads(64, 1, 1)]
void outSun(uint3 id : SV_DispatchThreadID)
{
    uint i = id.y * 65536u + id.x; RWTexture2D<float4> mask = ResourceDescriptorHeap[MASK];
    dump.Store2(i * 16u, uint2(world.Load(OFF_SUN + i * 4u), asuint(mask[uint2(i % WIDE, i / WIDE)].x)));
}
[RootSignature(RS)][numthreads(64, 1, 1)]
void outLamps(uint3 id : SV_DispatchThreadID)
{
    uint i = id.y * 65536u + id.x;
    uint4 v = 0u;
    if (i * 16u < (OFF_SLOT - OFF_GRID)) v = world.Load4(OFF_GRID + i * 16u);
    else if (i * 16u < (OFF_SLOT - OFF_GRID) + MAX_LAMPS * 64u + 16u) v = world.Load4(OFF_READY + i * 16u - (OFF_SLOT - OFF_GRID));
    // (Lamps are told of in the order they are done with, which is anybody's: whether each is.)
    else if (i < 114000u && i >= 113000u) { [loop] for (uint j = 0; j < world.Load(OFF_READY + 32772u); j++) if (lampFar(j) == i - 113000u) v.x++; }
    dump.Store4(i * 16u, v);
}
"#;
    const WIDE: u32 = 1024;
    const DUMP: u64 = (WIDE * WIDE) as u64 * 16;
    /// What one of the triangles' materials is: its first word, and whether the card may take it for solid without asking.
    const KINDS: [(u32, bool); 8] = [(0, true), (3, false), (256, false), (4096, false), (0, false), (4, true), (512, false), (3, false)];
    const PLAIN: usize = 0;
    const LEAF: usize = 1;
    const FENCE: usize = 2;
    const PANE: usize = 3;
    const ASKED: usize = 4;
    const GROUND: usize = 5;
    const WATER: usize = 6;
    /// A tree far off: leaves without a picture.
    const LUMP: usize = 7;

    struct Dice(u32);
    impl Dice {
        fn next(&mut self, from: f32, to: f32) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            from + (to - from) * ((self.0 >> 8) as f32 / (1u32 << 24) as f32)
        }
    }

    type Triangle = [[f32; 3]; 3];

    fn cube() -> Vec<Triangle> {
        let mut all = Vec::new();
        for axis in 0..3 {
            for side in [-1f32, 1.] {
                let at = |u: f32, v: f32| {
                    let mut p = [0.; 3];
                    (p[axis], p[(axis + 1) % 3], p[(axis + 2) % 3]) = (side, u * side, v);
                    p
                };
                // (Clockwise from outside: that is their front.)
                all.push([at(-1., -1.), at(1., 1.), at(1., -1.)]);
                all.push([at(-1., -1.), at(-1., 1.), at(1., 1.)]);
            }
        }
        all
    }

    fn quad() -> Vec<Triangle> {
        vec![[[-1., 0., -1.], [1., 0., 1.], [1., 0., -1.]], [[-1., 0., -1.], [-1., 0., 1.], [1., 0., 1.]]]
    }

    fn leaves(dice: &mut Dice) -> Vec<Triangle> {
        let mut all = Vec::new();
        for _ in 0..160 {
            let middle = [dice.next(-1., 1.), dice.next(-1., 1.), dice.next(0., 1.5)];
            let mut arm = || [dice.next(-0.25, 0.25), dice.next(-0.25, 0.25), dice.next(-0.25, 0.25)];
            let (u, v) = (arm(), arm());
            let at = |a: f32, b: f32| std::array::from_fn(|i| middle[i] + a * u[i] + b * v[i]);
            all.push([at(-1., -1.), at(1., 1.), at(1., -1.)]);
            all.push([at(-1., -1.), at(-1., 1.), at(1., 1.)]);
        }
        all
    }

    fn upload<T: Copy>(gpu: &Gpu, data: &[T]) -> ID3D12Resource {
        let bytes = size_of_val(data);
        let to = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, bytes as u64, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: plain values into memory of their size.
        unsafe {
            let mut p = std::ptr::null_mut();
            to.Map(0, None, Some(&mut p)).unwrap();
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), p.cast(), bytes);
        }
        to
    }
    fn at(r: &ID3D12Resource) -> u64 {
        // SAFETY: a live buffer.
        unsafe { r.GetGPUVirtualAddress() }
    }

    fn build(gpu: &Gpu, mut inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> ID3D12Resource {
        inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE;
        let device: ID3D12Device5 = gpu.device.cast().unwrap();
        let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        // SAFETY: the caller's inputs, which live until the card is through.
        unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes) };
        let scratch = own_buffer(&gpu.device, sizes.ScratchDataSizeInBytes.max(256)).unwrap();
        let mut made: Option<ID3D12Resource> = None;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: sizes.ResultDataMaxSizeInBytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        // SAFETY: a plain creation, and a build into it.
        unsafe {
            gpu.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, None, &mut made)
                .unwrap();
            let made = made.unwrap();
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: at(&made),
                Inputs: inputs,
                ScratchAccelerationStructureData: at(&scratch),
                ..Default::default()
            };
            gpu.run(|list| list.BuildRaytracingAccelerationStructure(&desc, None));
            made
        }
    }

    /// A thing of the street: parts of one material each, and where its words begin in the pool of triangles and the records.
    struct Thing {
        structure: ID3D12Resource,
        pool: u32,
        record: u32,
    }

    /// The title's own buffers, as far as the rays read them.
    #[derive(Default)]
    struct Buffers {
        pool: Vec<u32>,
        records: Vec<u32>,
        /// The numbers of a part's corners and what each has, by the view they are found in.
        views: Vec<Vec<u32>>,
    }
    const VIEWS: u32 = 100;
    const PICTURE: u32 = 50;

    impl Buffers {
        fn thing(&mut self, gpu: &Gpu, parts: &[(usize, Vec<Triangle>)]) -> Thing {
            let pool = 4 * self.pool.len() as u32;
            let record = self.records.len() as u32 / 29;
            self.pool.push(parts.len() as u32);
            let mut many = 0;
            self.pool.push(0);
            for (_, triangles) in parts {
                many += triangles.len() as u32;
                self.pool.push(many);
            }
            let mut geometries = Vec::new();
            let mut held = Vec::new();
            for (kind, triangles) in parts {
                self.pool.extend(triangles.iter().flatten().flatten().map(|v| v.to_bits()));
                let (numbers, corners) = (VIEWS + self.views.len() as u32, VIEWS + self.views.len() as u32 + 1);
                let n = triangles.len() as u32;
                // Clusters of 32 triangles and 96 corners: a word for each triangle, 16 bytes for each cluster, then the corners' numbers in halves.
                let clusters = n.div_ceil(32);
                let mut words = vec![clusters, n, 0];
                (0..clusters).for_each(|c| words.extend([0, 96 * c, 0, 0]));
                words.extend((0..n).map(|t| (3 * (t % 32)) | (3 * (t % 32) + 1) << 7 | (3 * (t % 32) + 2) << 14 | (t / 32) << 21));
                words.extend((0..(3 * n).div_ceil(2)).map(|k| (2 * k) | (2 * k + 1) << 16));
                self.views.push(words);
                let mut words = vec![0u32; 32];
                words[3] = 2 | 2 << 5 | 32 << 9;
                [1, 4, 11, 12].iter().for_each(|&i| words[i] = 1 << 5 | 32 << 9);
                let uv = [[0f32, 0.], [1., 1.], [1., 0.], [0., 0.], [0., 1.], [1., 1.]];
                words.extend((0..3 * n as usize).flat_map(|k| uv[k % 6].map(f32::to_bits)));
                self.views.push(words);
                let mut words = [0u32; 29];
                (words[0], words[3], words[4], words[13]) =
                    (KINDS[*kind].0, numbers, corners, if [PLAIN, LUMP].contains(kind) { 0 } else { PICTURE });
                (words[17], words[18], words[21]) = (1f32.to_bits(), 1f32.to_bits(), 0.5f32.to_bits());
                self.records.extend(words);
                let corners = upload(gpu, triangles);
                geometries.push(D3D12_RAYTRACING_GEOMETRY_DESC {
                    Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                    Flags: if KINDS[*kind].1 { D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE } else { D3D12_RAYTRACING_GEOMETRY_FLAG_NONE },
                    Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                        Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                            VertexCount: 3 * n,
                            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: at(&corners), StrideInBytes: 12 },
                            ..Default::default()
                        },
                    },
                });
                held.push(corners);
            }
            let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
                NumDescs: geometries.len() as u32,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() },
                ..Default::default()
            };
            Thing { structure: build(gpu, inputs), pool, record }
        }
    }

    /// Boxes, for which the title has no triangles.
    fn boxes(gpu: &Gpu) -> Thing {
        let data = upload(gpu, &[[-1f32, -1., -1., 1., 1., 1.]]);
        let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_NONE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                AABBs: D3D12_RAYTRACING_GEOMETRY_AABBS_DESC {
                    AABBCount: 1,
                    AABBs: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: at(&data), StrideInBytes: 24 },
                },
            },
        };
        let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            NumDescs: 1,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry },
            ..Default::default()
        };
        Thing { structure: build(gpu, inputs), pool: !0, record: 0 }
    }

    /// The things of one of the two scenes: how each is turned, large and placed, what may see it, which it is.
    #[derive(Default)]
    struct Placed(Vec<D3D12_RAYTRACING_INSTANCE_DESC>, Vec<u32>);
    impl Placed {
        fn put(&mut self, thing: &Thing, place: [f32; 3], size: [f32; 3], turn: f32, mask: u32) {
            let (s, c) = turn.sin_cos();
            let id = self.0.len() as u32;
            self.0.push(D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: [c * size[0], -s * size[1], 0., place[0], s * size[0], c * size[1], 0., place[1], 0., 0., size[2], place[2]],
                _bitfield1: mask << 24 | id,
                _bitfield2: thing.record,
                AccelerationStructure: at(&thing.structure),
            });
            self.1.push(thing.pool);
        }
        fn built(&self, gpu: &Gpu) -> [ID3D12Resource; 2] {
            let all = upload(gpu, &self.0);
            let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                NumDescs: self.0.len() as u32,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: at(&all) },
                ..Default::default()
            };
            [build(gpu, inputs), written(gpu, &self.1)]
        }
    }

    /// A buffer that programs may write, with this in it.
    fn written(gpu: &Gpu, words: &[u32]) -> ID3D12Resource {
        let to = own_buffer(&gpu.device, 4 * words.len() as u64).unwrap();
        // SAFETY: plain values, seen as bytes.
        gpu.write_buffer(&to, 0, unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), 4 * words.len()) });
        to
    }

    fn picture(gpu: &Gpu, format: DXGI_FORMAT, size: u32, flags: D3D12_RESOURCE_FLAGS) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size.into(),
            Height: size,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation.
        unsafe { gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
        made.unwrap()
    }

    struct Bench {
        gpu: Gpu,
        heap: ID3D12DescriptorHeap,
        world: ID3D12Resource,
        dump: ID3D12Resource,
        scenes: [[ID3D12Resource; 2]; 2],
        pool: ID3D12Resource,
        shifts: ID3D12Resource,
        queries: ID3D12QueryHeap,
        times: ID3D12Resource,
        _held: Vec<ID3D12Resource>,
    }

    impl Bench {
        fn new(gpu: Gpu, boxed_too: bool) -> Bench {
            let device = &gpu.device;
            let mut dice = Dice(5);
            let mut street = Buffers::default();
            let house = street.thing(&gpu, &[(PLAIN, cube())]);
            let ground = street.thing(&gpu, &[(GROUND, cube())]);
            let trunk = || cube().into_iter().map(|t| t.map(|[x, y, z]| [0.08 * x, 0.08 * y, 0.7 * z - 0.5])).collect();
            let tree = street.thing(&gpu, &[(PLAIN, trunk()), (LEAF, leaves(&mut dice))]);
            let lump = street.thing(&gpu, &[(LUMP, leaves(&mut dice))]);
            let [fence, pane, asked, water] =
                [FENCE, PANE, ASKED, WATER].map(|kind| street.thing(&gpu, &[(kind, if kind == ASKED { cube() } else { quad() })]));
            let boxed = boxes(&gpu);
            let [mut still, mut near] = [Placed::default(), Placed::default()];
            still.put(&ground, [0., 300., -2.7], [600., 600., 1.], 0., 0xda);
            for i in 0..260 {
                let aside = dice.next(9., 30.) * if i % 2 == 0 { 1. } else { -1. };
                let high = dice.next(2., 12.);
                let mask = [0xda, 0xda, 0x9a, 0xda, 0x40, 0xc0][i % 6];
                still.put(&house, [aside, 3. * i as f32, high - 1.7], [dice.next(2., 6.), dice.next(1., 4.), high], dice.next(-0.3, 0.3), mask);
                still.put(&pane, [0.7 * aside, 3. * i as f32, 0.], [2., 2., 1.5], dice.next(0., 6.), 0xff);
            }
            for i in 0..4500 {
                let place = [dice.next(-25., 25.), dice.next(2., 160.), -1.7];
                let (size, turn) = (dice.next(0.3, 1.), dice.next(0., 6.));
                let mask = [0xff, 0xda, 0xe5, 0xff][i / 9 % 4];
                match i % 9 {
                    0..3 => near.put(if i % 4 == 0 { &lump } else { &tree }, [place[0], place[1], 1.5], [3. * size, 3. * size, 2.5], turn, mask),
                    3 | 4 => near.put(&fence, [place[0], place[1], -0.9], [2., 1., 0.8], turn, mask),
                    5 => near.put(if i % 2 == 0 { &pane } else { &water }, [place[0], place[1], -0.5], [1., 1., 1.], turn, mask),
                    6 => near.put(&asked, place, [0.5 * size, 0.5 * size, size], turn, mask),
                    7 if !boxed_too => {}
                    7 => near.put(&boxed, place, [size, size, 2. * size], turn, mask),
                    _ => near.put(&house, place, [size, 0.5 * size, size], turn, mask),
                }
            }
            let scenes = [still.built(&gpu), near.built(&gpu)];

            let ty = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: ty, NumDescriptors: 1000, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
            // SAFETY: plain creations; every view is of a buffer or picture that the bench keeps.
            let (heap, step) =
                unsafe { (device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&desc).unwrap(), device.GetDescriptorHandleIncrementSize(ty)) };
            // SAFETY: a live heap.
            let first = unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr;
            let place = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first + (n * step) as usize };
            let raw = |buffer: &ID3D12Resource, words: u32, n| {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV { NumElements: words, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() },
                    },
                };
                // SAFETY: as above.
                unsafe { device.CreateShaderResourceView(buffer, Some(&desc), place(n)) };
            };
            let mut held = Vec::new();
            // (Each begins off its view, as the title's do: the records by 12 bytes, every third of the others by 8.)
            let mut records = vec![0u32; 3];
            records.extend(&street.records);
            held.push(written(&gpu, &records));
            raw(&held[0], records.len() as u32, 10);
            let mut shifts = vec![0u32; 606_783];
            for (i, words) in street.views.iter().enumerate() {
                let n = VIEWS + i as u32;
                let begins = if i % 3 == 0 { 2 } else { 0 };
                let mut all = vec![0u32; begins];
                all.extend(words);
                shifts[n as usize] = 4 * begins as u32;
                held.push(written(&gpu, &all));
                raw(held.last().unwrap(), all.len() as u32, n);
            }
            let texture = picture(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, 64, D3D12_RESOURCE_FLAG_NONE);
            let texels: Vec<u32> = (0..64 * 64).map(|i| if (i / 7 % 3 == 0) ^ (i / 64 / 5 % 2 == 0) { 0xff40_8020 } else { 0x0040_8020 }).collect();
            gpu.copy_rows(&texture, &upload(&gpu, &texels), DXGI_FORMAT_R8G8B8A8_UNORM, [64; 2], 256, true);
            let both = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS;
            let depth = picture(&gpu, DXGI_FORMAT_R32_FLOAT, WIDE, both);
            let facing = picture(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, WIDE, both);
            let mask = picture(&gpu, DXGI_FORMAT_R16G16B16A16_FLOAT, WIDE, both);
            // SAFETY: as above.
            unsafe {
                [(&texture, PICTURE), (&texture, 0), (&depth, 20), (&facing, 21)]
                    .iter()
                    .for_each(|(t, n)| device.CreateShaderResourceView(*t, None, place(*n)));
                [(&mask, 22), (&depth, 23), (&facing, 24)].iter().for_each(|(t, n)| device.CreateUnorderedAccessView(*t, None, None, place(*n)));
            }
            held.extend([texture, depth, facing, mask]);
            held.extend([house, ground, tree, lump, fence, pane, asked, water, boxed].map(|t| t.structure));
            let mut queries: Option<ID3D12QueryHeap> = None;
            // SAFETY: a plain creation.
            unsafe { device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries) }
                .unwrap();
            Bench {
                heap,
                world: own_buffer(device, world::size_for(world::SIZES[0])).unwrap(),
                dump: own_buffer(device, DUMP).unwrap(),
                scenes,
                pool: written(&gpu, &street.pool),
                shifts: written(&gpu, &shifts),
                queries: queries.unwrap(),
                times: committed(device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE),
                _held: held,
                gpu,
            }
        }

        fn state(&self, code: &[u8]) -> (ID3D12RootSignature, ID3D12PipelineState) {
            // SAFETY: a program that holds its signature; both live for the call.
            unsafe {
                let signature: ID3D12RootSignature = self.gpu.device.CreateRootSignature(0, code).unwrap();
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let state = self.gpu.device.CreateComputePipelineState(&desc).unwrap();
                (signature, state)
            }
        }

        /// Runs it with these words so many times, and says how many milliseconds one took.
        fn go(&self, (signature, state): &(ID3D12RootSignature, ID3D12PipelineState), words: &[u32; 16], groups: [u32; 3], times: u32) -> f64 {
            let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
            // SAFETY: a list of the bench's; all that it names lives on.
            self.gpu.run(|l| unsafe {
                l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
                l.SetComputeRootSignature(signature);
                l.SetPipelineState(state);
                l.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
                let [still, near] = &self.scenes;
                for (n, buffer) in [(1, &self.world), (2, &still[1]), (3, &self.pool), (4, &self.dump), (8, &near[1])] {
                    l.SetComputeRootUnorderedAccessView(n, at(buffer));
                }
                [(5, &still[0]), (6, &self.shifts), (7, &near[0])].iter().for_each(|(n, buffer)| l.SetComputeRootShaderResourceView(*n, at(buffer)));
                l.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                for _ in 0..times {
                    l.Dispatch(groups[0], groups[1], groups[2]);
                    l.ResourceBarrier(std::slice::from_ref(&wait));
                }
                l.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.times, 0);
            });
            let ticks = self.gpu.read_buffer(&self.times, 0, 16);
            let [from, to] = [0, 8].map(|i| u64::from_le_bytes(ticks[i..i + 8].try_into().unwrap()));
            // SAFETY: a plain question.
            let rate = unsafe { self.gpu.queue.GetTimestampFrequency() }.unwrap();
            (to - from) as f64 * 1000. / rate as f64 / f64::from(times)
        }
    }

    /// The compiler that made the programs of this build.
    fn compiler() -> Option<PathBuf> {
        if let Some(named) = std::env::var_os("DXC").map(PathBuf::from).filter(|p| p.is_file()) {
            return Some(named);
        }
        let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
        std::fs::read_dir(kits).ok()?.flatten().map(|kit| kit.path().join(r"x64\dxc.exe")).filter(|p| p.is_file()).max()
    }

    fn compiled(dxc: &Path, bench: &Path, sources: &Path, entry: &str, defined: &[String]) -> Vec<u8> {
        let to = bench.with_file_name(format!("{}-{entry}.dxil", std::process::id()));
        let said = Command::new(dxc)
            .args(["-T", "cs_6_6", "-O3", "-Ges", "-HV", "2021", "-E", entry, "-I"])
            .arg(sources)
            .args(defined)
            .arg("-Fo")
            .arg(&to)
            .arg(bench)
            .output()
            .unwrap();
        assert!(said.status.success(), "{entry}: {}", String::from_utf8_lossy(&said.stderr));
        let code = std::fs::read(&to).unwrap();
        _ = std::fs::remove_file(&to);
        code
    }

    /// (`TEQUILA_VIPT_ONLY`: some of them, by name. `TEQUILA_VIPT_TRIED`: to try things, folders of shaders with what is defined for each, in the
    /// place of ours: `folder,-DTHIS;folder`. The first is what the others are held against.)
    #[test]
    #[ignore = "the card traces rays for some minutes"]
    fn the_rays_find_what_they_found() {
        // Without boxes among the things not a bit may differ. With them a walk that gives up after so many steps had some of those steps taken by
        // boxes: a few rays in a million now get farther than they did.
        found(Street::Whole, 0);
        // (Where the title has one scene alone.)
        found(Street::Single, 0);
        found(Street::Boxes, 20);
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Street {
        Whole,
        Single,
        Boxes,
    }

    fn found(street: Street, may: usize) {
        let (Some(dxc), Some(gpu)) = (compiler(), Gpu::get()) else {
            return;
        };
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/vipt");
        let ours = ours.display();
        let tried = std::env::var("TEQUILA_VIPT_TRIED").unwrap_or_else(|_| format!("{ours},-DRAYS_BEFORE;{ours};{ours},-DONE_WALK"));
        let sources: Vec<Vec<String>> = tried.split(';').map(|one| one.split(',').map(String::from).collect()).collect();
        let file = std::env::temp_dir().join(format!("tequila-vipt-rays-{}.hlsl", std::process::id()));
        std::fs::write(&file, BENCH).unwrap();
        let only = std::env::var("TEQUILA_VIPT_ONLY").ok();
        let bench = Bench::new(gpu, street == Street::Boxes);
        let f = f32::to_bits;
        let base = [
            6,
            1,
            f(1.0),
            0x19000,
            f(1.0),
            0,
            0xc803_320f,
            u32::from(street != Street::Single),
            f(20000.0),
            f(100.0),
            f(0.35),
            f(0.5),
            f(2000.0),
            f(2000.0),
            0x6402_6299,
            0x0643_0001,
        ];
        let mut sun = base;
        (sun[0], sun[1], sun[15]) = (0, 1, (WIDE / 8) | (WIDE / 8) << 16);
        let whole = [WIDE / 8, WIDE / 8, 1];
        let out = [1024, WIDE * WIDE / 65536, 1];
        let make = |entry: &str, which: usize| bench.state(&compiled(&dxc, &file, Path::new(&sources[which][0]), entry, &sources[which][1..]));
        let [setup, prime, out_sun, out_lamps] = ["setup", "prime", "outSun", "outLamps"].map(|entry| make(entry, 0));
        let [ready, grid, sun_trace] = ["ready", "grid", "sunTrace"].map(|entry| make(entry, 0));
        let anew = || {
            bench.go(&setup, &base, [1; 3], 1);
            bench.go(&prime, &base, whole, 1);
            bench.go(&ready, &base, [1; 3], 1);
            bench.go(&grid, &base, [6, 72, 1], 1);
        };
        anew();
        let mut wrong = Vec::new();
        let jobs: [(&str, [u32; 3], &[u32; 16], Option<&_>); 13] = [
            ("kBeyond", whole, &base, None),
            ("kClear", whole, &base, None),
            ("kLamp", whole, &base, None),
            ("kDirect", whole, &base, None),
            ("kDirect4", whole, &base, None),
            ("kBlock", whole, &base, None),
            ("kSolid", whole, &base, None),
            ("kFigure", [WIDE / 32, WIDE / 32, 1], &base, None),
            ("kFollow", whole, &base, None),
            ("sunTrace", whole, &sun, Some(&out_sun)),
            ("sunCompose", whole, &sun, Some(&out_sun)),
            ("ready", [1; 3], &base, Some(&out_lamps)),
            ("grid", [6, 72, 1], &base, Some(&out_lamps)),
        ];
        for (name, groups, words, show) in jobs {
            if only.as_ref().is_some_and(|o| !o.split(',').any(|o| o == name))
                || (street != Street::Whole && !["kBeyond", "kClear", "kLamp", "kBlock"].contains(&name))
            {
                continue;
            }
            let states: Vec<_> = (0..sources.len()).map(|which| make(name, which)).collect();
            let mut took = vec![Vec::new(); states.len()];
            let mut first: Option<Vec<u8>> = None;
            for which in (0..states.len()).chain([0]) {
                if show.is_some() {
                    anew();
                }
                if name == "sunCompose" {
                    bench.go(&sun_trace, words, whole, 1);
                }
                bench.go(&states[which], words, groups, 1);
                if let Some(show) = show {
                    bench.go(show, words, out, 1);
                }
                let found = bench.gpu.read_buffer(&bench.dump, 0, DUMP);
                match &first {
                    None => {
                        let words: Vec<[u32; 4]> = found
                            .chunks_exact(16)
                            .map(|b| std::array::from_fn(|i| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap())))
                            .collect();
                        let mut kinds: Vec<_> = words.clone();
                        kinds.sort_unstable();
                        kinds.dedup();
                        let share: [f32; 4] = std::array::from_fn(|i| words.iter().filter(|w| w[i] != 0).count() as f32 / words.len() as f32);
                        println!("{name}{}: {} different answers, not zero {share:.3?}", format!(" ({street:?})"), kinds.len());
                        first = Some(found);
                    }
                    Some(first) => {
                        let differ = first.chunks_exact(16).zip(found.chunks_exact(16)).filter(|(a, b)| a != b).count();
                        if differ != 0 {
                            println!("{name}: {differ} differ ({})", if which == 0 { "from itself".into() } else { sources[which][1..].join(" ") });
                            if differ > may {
                                wrong.push((name, which, differ));
                            }
                        }
                    }
                }
            }
            for turn in 0..24 * states.len() {
                let which = (turn + turn / states.len()) % states.len();
                took[which].push(bench.go(&states[which], words, groups, if groups == [1; 3] { 50 } else { 4 }));
            }
            took.iter_mut().for_each(|t| t.sort_unstable_by(f64::total_cmp));
            let of = |t: &Vec<f64>| (t[0], t[t.len() / 2]);
            let was = of(&took[0]);
            println!("{name}: before {:.4} / {:.4} ms (least / middle)", was.0, was.1);
            for (t, source) in took.iter().zip(&sources).skip(1) {
                let is = of(t);
                println!(
                    "{name}: after {:.4} / {:.4} ms: {:+.1} / {:+.1} %  {}",
                    is.0,
                    is.1,
                    100. * (is.0 / was.0 - 1.),
                    100. * (is.1 / was.1 - 1.),
                    if source.len() > 1 { source[1..].join(" ") } else { source[0].clone() }
                );
            }
        }
        _ = std::fs::remove_file(&file);
        assert!(wrong.is_empty(), "{wrong:?}");
        assert!(bench.gpu.complaints().is_empty());
    }
}
