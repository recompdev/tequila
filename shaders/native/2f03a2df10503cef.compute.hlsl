// 2f03a2df10503cef: depth hierarchy, tile classification and voxel marking.
// Each lane handles one 2x2 gather in a 16x16 tile. Gather order is BL, BR, TR, TL.
// Form 0 deliberately has no promoted views. The two root SRVs are the
// descriptor words and the byte offsets of raw views, respectively.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders/replace -Fo 2f03a2df10503cef.compute.dxil shaders/native/2f03a2df10503cef.compute.hlsl
#include "view_heap_layout.hlsli"

#ifndef LARP_PC_2F03_WAVE_IDS
#define LARP_PC_2F03_WAVE_IDS 1
#endif
#ifndef LARP_PC_2F03_WAVE_DEPTH
#define LARP_PC_2F03_WAVE_DEPTH 1
#endif
#ifndef LARP_PC_2F03_HALF_TILE
#define LARP_PC_2F03_HALF_TILE 1
#endif
#ifndef LARP_PC_2F03_VOXEL_INDEX
#define LARP_PC_2F03_VOXEL_INDEX 1
#endif
#ifndef LARP_PC_2F03_TABLE_LOADS
#define LARP_PC_2F03_TABLE_LOADS 1
#endif

cbuffer User : register(b0) { uint4 ud[2]; }
SamplerState gatherSampler : register(s0);
SamplerState overlaySampler : register(s1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer offsets : register(t253, space1);

static const uint table0 = (ud[1].x >> 5) << 2;
static const uint table1 = (ud[1].y >> 5) << 2;

uint slot(uint word)
{
    return min(word, NULL_SLOT);
}

// Negative words encode 16-byte units in the host heap. Ordinary CBVs
// start at zero, while ordinary raw SRVs use an offset indexed by the
// original word (the descriptor and offset tables have different limits).
ByteAddressBuffer bufferView(uint word, bool raw, out uint base)
{
    bool direct = asint(word) < 0;
    base = 0;
    if (direct)
        base = word << 4;
    else if (raw)
        base = offsets.Load(min(word, 2097151u) << 2);
    ByteAddressBuffer view = ResourceDescriptorHeap[slot(direct ? HEAP_VIEW_SLOT : word)];
    return view;
}

float3 normalizeSafe(float3 v)
{
    float n = mad(v.z, v.z, mad(v.x, v.x, v.y * v.y));
    float inv = rsqrt(max(n, asfloat(0x00800000)));
    // Keep the Y product rounded before it is multiplied by the other direction.
    // An explicit mad with negative zero prevents reassociation across normalize.
    return float3(v.x * inv, mad(v.y, inv, -0.0), v.z * inv);
}

// For the cascades behind the first, whose rows main reads.
float3 cascadePosition(ByteAddressBuffer scene, uint base, uint level, float3 p)
{
    // Only the indexed cascade reads have the raw-address clamp in form 0.
    uint limit = 0x7fffffc0u - base;
    uint xy = min(1200u + 16u * level, limit);
    uint z = min(1292u + 16u * level, limit);
    float4 transform = asfloat(scene.Load4(base + xy));
    float zScale = asfloat(scene.Load(base + z));
    return mad(float3(transform.ww, zScale), p, transform.xyz);
}

void markVoxels(ByteAddressBuffer scene, uint base, float3 p, float3 ray,
                uint word, uint2 size, uint count, float4 near, float nearScale)
{
    uint level = 0;
    float3 q = mad(float3(near.ww, nearScale), p, near.xyz);
    uint last = min(count - 1u, 4095u);
    [loop] while (any(abs(q) > 1) && level < last)
    {
        ++level;
        q = cascadePosition(scene, base, level, p);
    }
    if (!any(abs(q) > 1))
    {
        RWBuffer<float4> voxels = ResourceDescriptorHeap[slot(word)];
        float3 dim = float3(size.xxy);
        float3 uvw = mad(q, 0.5, 0.5);
        int3 cell = int3(mad(dim, uvw, -0.5));
        float3 offset = mad(-dim, uvw, 0.5);
        float3 view = -normalizeSafe(ray);
        // The reference traverses two X slices with four fixed YZ taps per slice.
        [loop] for (int slice = 0; slice < 2; ++slice)
        {
#if LARP_PC_2F03_VOXEL_INDEX
            // Y and Z differ by at most one within a slice. Compute its
            // linear origin just once, with the same uint wrap as each tap.
            uint x = level * size.x + uint(cell.x + slice);
            uint first = (x * size.x + uint(cell.y)) * size.y + uint(cell.z);
#endif
            [unroll] for (uint i = 0; i < 4; ++i)
            {
                int3 c = cell + int3(slice, (i >> 1) & 1, i & 1);
                float3 dir = normalizeSafe(offset + float3(c));
                float facing = mad(dir.z, view.z, mad(view.x, dir.x, view.y * dir.y));
                if (and(and(all(c >= 0), all(uint3(c) < size.xxy)), saturate(facing) > 0))
                {
#if LARP_PC_2F03_VOXEL_INDEX
                    uint index = first + (i >> 1) * size.y + (i & 1);
#else
                    uint index = ((level * size.x + c.x) * size.x + c.y) * size.y + c.z;
#endif
                    voxels[min(index, 0x07ffffffu)] = asfloat(2u);
                }
            }
        }
    }
}

float ramp(float v, float scale)
{
    float delta = v - 0.02;
    // Saturate maps NaN to zero. Either sign of zero gives the same mask tests.
    return saturate(scale * delta);
}

uint classify(ByteAddressBuffer scene, uint base, Texture2D<float4> surface, uint originWord,
              float2 uv, float2 pos, float4 z, uint4 f, uint4 mat, bool4 special)
{
    if (all(z <= 0)) return 0;
    float4 g = surface.GatherGreen(gatherSampler, uv);
    float blend = 0;
    uint3 params = scene.Load3(base + 524);
    uint rampParam = scene.Load(base + 504);
    if ((f.x & 72) == 0 && (params.z & 4096) != 0)
    {
        float2 scale = f16tof32(uint2(params.x >> 16, params.x));
        float2 bias = f16tof32(uint2(params.y >> 16, params.y));
        uint originBase;
#if !LARP_PC_2F03_TABLE_LOADS
        originWord = tables.Load(table1 + 44);
#endif
        ByteAddressBuffer origin = bufferView(originWord, false, originBase);
        Texture2D<float4> overlay = ResourceDescriptorHeap[slot(tables.Load(table1 + 4))];
        float2 coord = mad(scale, pos - asfloat(origin.Load2(originBase + 192)), bias);
        float2 sampleGB = overlay.SampleLevel(overlaySampler, coord, 0).gb;
        float weight = saturate((sampleGB.x - 0.1) * asfloat(0x3f8e38e4));
        blend = (f.x & 7) == 4 ? weight * sampleGB.y : weight;
    }
    // The constant lies strictly between adjacent half values, so the reciprocal cannot overflow.
    precise float inv = rcp(asfloat(0x3ef7c491) - f16tof32(rampParam >> 16));
    uint mask = (any(mat) ? 32 : 0) | (any(special) ? 16 : 0);
    [unroll] for (uint i = 0; i < 4; ++i)
    {
        float v = g[i];
        float a = saturate(v);
        bool adjust = or((f[i] & 72) == 0, (f[i] & 79) == 67);
        float b = mad(-saturate(mad(-10.0, a, 1.0)), max(saturate(-v), blend), a);
        float before = ramp(a, inv);
        float after = select(adjust, ramp(saturate(b), inv), before);
        // Keep the lower bound for NaN. Positive values saturate to zero after negation.
        float neg = saturate(-select(adjust, max(b, -1.0), v));
        float strength = saturate((neg - 0.02) * asfloat(0x3f829cbc));
        bool valid = z[i] > 0 && !special[i];
        mask |= and(valid, after > 0.02) ? 1 : 0;
        mask |= or(and(valid, strength > 0.02), and(z[i] > 0, abs(before - after) > 0.001)) ? 4 : 0;
    }
    return mask;
}

float reduceMax(float4 v)
{
    return max(v.x, max(max(v.y, v.z), v.w));
}

struct Tile
{
    float3 range;
    uint nearest, farthest, flagsPacked;
};
#if LARP_PC_2F03_HALF_TILE
groupshared Tile secondHalf;
#else
groupshared Tile halves[2];
#endif
#if !LARP_PC_2F03_WAVE_DEPTH
groupshared uint coarseDepth[16];
#endif
#if !LARP_PC_2F03_WAVE_IDS
groupshared uint nextLane;
#endif

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint index : SV_GroupIndex)
{
    // Exactly one of the two full waves contains group thread zero.
    // This labels both halves without assuming a mapping of threads to lanes.
    uint lane = WaveGetLaneIndex();
#if LARP_PC_2F03_WAVE_IDS
    uint id = (WaveActiveAnyTrue(index == 0) ? 0u : 32u) | lane;
#else
    if (index == 0) nextLane = 0;
    GroupMemoryBarrierWithGroupSync();
    uint first = 0;
    if (WaveIsFirstLane()) InterlockedAdd(nextLane, WaveGetLaneCount(), first);
    uint id = WaveReadLaneFirst(first) + lane;
#endif
    uint2 local = uint2(id & 7, id >> 3);
    uint2 xy = group.xy * 8 + local;
    uint2 pixel = xy * 2;
    uint projectionBase;
#if LARP_PC_2F03_TABLE_LOADS
    // Adjacent table 1 entries 9..12 are distance, signed depth, origin
    // and projection. Origin is only used on the overlay path.
    uint4 views = tables.Load4(table1 + 36);
#else
    uint4 views = uint4(tables.Load(table1 + 36), tables.Load(table1 + 40), 0, tables.Load(table1 + 48));
#endif
    ByteAddressBuffer projectionView = bufferView(views.w, false, projectionBase);
    float4 projection = asfloat(projectionView.Load4(projectionBase));
    float2 uv = float2(pixel + 1) * projection.xy;
    Texture2D<float4> depth = ResourceDescriptorHeap[slot(tables.Load(table0 + 440))];
    Texture2D<float4> flags = ResourceDescriptorHeap[slot(tables.Load(table0 + 216))];
    Texture2D<float4> material = ResourceDescriptorHeap[slot(tables.Load(table0 + 292))];
    Texture2D<float4> surface = ResourceDescriptorHeap[slot(tables.Load(table0 + 500))];
    RWTexture2D<float4> signedDepth = ResourceDescriptorHeap[slot(views.y)];
    RWTexture2D<float4> maxDistance = ResourceDescriptorHeap[slot(views.x)];
    float4 z = depth.GatherRed(gatherSampler, uv);
    uint4 f = asuint(flags.GatherGreen(gatherSampler, uv));
    uint4 mat = uint4(material.GatherAlpha(gatherSampler, uv) * 255.0) & 31;
    float4 h = mad(surface.GatherRed(gatherSampler, uv), 2.0, -1.0);
    uint4 kind = f & 7;
    bool4 type1 = (kind & 3) == 1;
    bool4 special = and(type1, or(mat - 21u < 2u, mat == 29));
    bool4 apply = and(or(z > 0, z < 0),
                      or(or((kind & 3) == 0, kind == 2), and(type1, !special)));
    // Never dereference the displacement view for an untouched gather.
    float scale = 0;
    [branch] if (any(apply))
    {
        uint dispBase;
        ByteAddressBuffer displacement = bufferView(tables.Load(table0 + 96), true, dispBase);
        scale = asfloat(displacement.Load(dispBase + 308));
    }
    float nearZ = projection.z;
    float k = projection.w + 1;
    float4 distanceZ;
    float m = 1e7;
    uint present = 0, sharedClasses = ~0u;
    static const uint2 taps[4] = {uint2(0,1), uint2(1,1), uint2(1,0), uint2(0,0)};
    [unroll] for (uint i = 0; i < 4; ++i)
    {
        float delta = (asfloat(0x40384a12) * abs(h[i])) * h[i];
        float denom = k - z[i];
        precise float d = nearZ == 0 ? 0 : nearZ * rcp(denom);
        distanceZ[i] = select(apply[i], mad(-delta, scale, d), d);
        float corrected = mad(rcp(mad(scale * delta, -denom, nearZ)), -(nearZ * denom), k);
        float outZ = apply[i] ? corrected : z[i];
        bool flip = or(mat[i] == 6, and(mat[i] == 5, kind[i] == 3));
        signedDepth[pixel + taps[i]] = outZ * (flip ? -1.0 : 1.0);
        m = min(m, outZ);
        uint classes = ((f[i] >> 1) & 4) | uint(type1[i]) | (kind[i] == 7 ? 2 : 0) | (kind[i] == 3 ? 8 : 0);
        present |= classes;
        sharedClasses &= kind[i] == 7 ? 45 : classes;
    }
    float lo = min(distanceZ.x, min(min(distanceZ.y, distanceZ.z), distanceZ.w));
    float hi = reduceMax(distanceZ);
#if LARP_PC_2F03_TABLE_LOADS
    uint4 outputs = tables.Load4(table1 + 8);
    RWTexture2D<float4> minDepth2 = ResourceDescriptorHeap[slot(outputs.y)];
#else
    RWTexture2D<float4> minDepth2 = ResourceDescriptorHeap[slot(tables.Load(table1 + 12))];
#endif
    maxDistance[xy] = hi;
    minDepth2[xy] = m;

    // Four adjacent gathers share a 4x4 output. The LDS atomic used unsigned bits.
    bool owner = ((local.x | local.y) & 1) == 0;
#if LARP_PC_2F03_WAVE_DEPTH
    uint bits = min(asuint(m), WaveReadLaneAt(asuint(m), lane ^ 1));
    bits = min(bits, WaveReadLaneAt(bits, lane ^ 8));
#else
    uint block = (local.x >> 1) | ((local.y >> 1) << 2);
    if (owner) coarseDepth[block] = 0x7f7fffffu;
    GroupMemoryBarrierWithGroupSync();
    InterlockedMin(coarseDepth[block], asuint(m));
    GroupMemoryBarrierWithGroupSync();
    uint bits = coarseDepth[block];
#endif
    if (owner)
    {
#if LARP_PC_2F03_TABLE_LOADS
        RWTexture2D<float4> minDepth4 = ResourceDescriptorHeap[slot(outputs.w)];
#else
        RWTexture2D<float4> minDepth4 = ResourceDescriptorHeap[slot(tables.Load(table1 + 20))];
#endif
        minDepth4[xy >> 1] = asfloat(min(bits, 0x7f7fffffu));
    }

    uint4 packed = (f32tof16(distanceZ) << 16) | ((local.x * 2) << 8) |
                   (local.y * 2) | uint4(1, 257, 256, 0);
    // TL uses an ordered nonzero test, while the other taps test equality to zero.
    uint4 low = select(bool4(z.xyz == 0, !or(z.w > 0, z.w < 0)), 0xffffffffu.xxxx, packed);
    uint4 high = select(z == 0, 0u.xxxx, packed);
    Tile t;
    t.nearest = WaveActiveMin(min(min(low.x, low.y), min(low.z, low.w)));
    t.farthest = WaveActiveMax(max(max(high.x, high.y), max(high.z, high.w)));
    // OR the region mask [0:5], occupancy [6], present classes [8:11] and
    // missing classes [12:17] together. Complementing the last field recovers AND.
    uint tileFlags = (present << 8) | ((~sharedClasses & 63u) << 12) |
                     (!all(z == 0) ? 64u : 0u);

    uint cam, base;
    ByteAddressBuffer camera = bufferView(tables.Load(table1), true, cam);
    ByteAddressBuffer scene = bufferView(tables.Load(table0 + 88), true, base);
    float3 r0 = asfloat(camera.Load3(cam + 16));
    float3 r1 = asfloat(camera.Load3(cam + 28));
    float3 r2 = asfloat(camera.Load3(cam + 40));
    // What markVoxels needs in any case goes out with the camera's rows. There each of these
    // waits on its own. Further up they hold registers over the gathers, and nothing is won.
    uint voxelWord = tables.Load(table0 + 676);
    uint2 voxelSize = scene.Load2(base + 1032);
    uint cascades = scene.Load(base + 1836);
    float4 nearRow = asfloat(scene.Load4(base + 1200));
    float nearScale = asfloat(scene.Load(base + 1292));
    float2 ndc = mad(uv, float2(2, -2), float2(-1, 1));
    float3 ray = mad(float3(r0.x, r1.x, r2.x), ndc.x,
                     mad(ndc.y, float3(r0.y, r1.y, r2.y), float3(r0.z, r1.z, r2.z)));
    float3 pos = ray * (((xy.x ^ xy.y) & 1) ? lo : hi);
    t.flagsPacked = WaveActiveBitOr(tileFlags | classify(scene, base, surface, views.z, uv, pos.xy, z, f, mat, special));

    // Preserve the five XOR stages and their floating-point reduction order.
    float3 range = float3(lo, hi, reduceMax(select(z == 0, 0.0.xxxx, distanceZ)));
    static const uint steps[5] = {1, 2, 8, 16, 4};
    [unroll] for (uint step = 0; step < 5; ++step)
    {
        float3 other = WaveReadLaneAt(range, lane ^ steps[step]);
        range = float3(min(range.x, other.x), max(range.yz, other.yz));
    }
    t.range = range;
    // Transfer the upper half once. The owner of the outputs already
    // holds the lower half. Both waves reach the same unconditional sync.
#if LARP_PC_2F03_HALF_TILE
    if (id == 32) secondHalf = t;
#else
    if (lane == 0) halves[id >> 5] = t;
#endif
    GroupMemoryBarrierWithGroupSync();
    if (id == 0)
    {
#if LARP_PC_2F03_HALF_TILE
        Tile a = t, b = secondHalf;
#else
        Tile a = halves[0], b = halves[1];
#endif
#if LARP_PC_2F03_TABLE_LOADS
        uint3 extra = tables.Load3(table1 + 24);
#else
        uint3 outputs = uint3(tables.Load(table1 + 8), 0, tables.Load(table1 + 16));
        uint3 extra = uint3(tables.Load(table1 + 24), tables.Load(table1 + 28), tables.Load(table1 + 32));
#endif
        RWTexture2D<float4> tileRange = ResourceDescriptorHeap[slot(outputs.x)];
        RWTexture2D<float4> tileClasses = ResourceDescriptorHeap[slot(outputs.z)];
        RWTexture2D<uint> regionMask = ResourceDescriptorHeap[slot(extra.x)];
        RWTexture2D<float4> tileFar = ResourceDescriptorHeap[slot(extra.y)];
        RWTexture2D<float4> tileCoords = ResourceDescriptorHeap[slot(extra.z)];
        uint combined = a.flagsPacked | b.flagsPacked;
        uint both = ~combined >> 12;
        uint code = (both & 32) ? 2u : both & 15;
        uint coord = (min(a.nearest, b.nearest) << 16) | (max(a.farthest, b.farthest) & 65535);
        float farZ = (combined & 64) ? max(b.range.z, a.range.z) : asfloat(camera.Load(cam + 56));
        tileRange[group.xy] = float4(min(b.range.x, a.range.x), max(b.range.y, a.range.y), 0, 0);
        tileFar[group.xy] = farZ;
        tileCoords[group.xy] = asfloat(coord);
        tileClasses[group.xy] = asfloat(((combined >> 4) & 0xf0u) | code);
        InterlockedOr(regionMask[(xy >> 4) & 0x7ffffff], combined & 63u);
    }

    // Keep the voxel traversal after the tile work so the gathered values are dead.
    markVoxels(scene, base, pos, ray, voxelWord, voxelSize, cascades, nearRow, nearScale);
}
