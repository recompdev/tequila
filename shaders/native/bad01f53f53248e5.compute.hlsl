// bad01f53f53248e5, compute: classify a 16x16 tile, append its origin and bin four 8x8 depth ranges.
// BINDS: 90df2d24e640da1e
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo bad01f53f53248e5.compute.dxil shaders/native/bad01f53f53248e5.compute.hlsl
#include "words.hlsli"

// Rebuild with -D TILE_WAVE_REDUCTION=0 for the original two partials and masked votes.
#ifndef TILE_WAVE_REDUCTION
#define TILE_WAVE_REDUCTION 1
#endif

cbuffer Roots : register(b0, space0) { uint4 c[2]; }
cbuffer Projection : register(b128, space1) { float4 projection[4096]; }
cbuffer Mask : register(b129, space1) { uint4 mask[4096]; }
cbuffer List : register(b130, space1) { uint4 list[4096]; }
cbuffer Mode : register(b131, space1) { float4 mode[4096]; }
cbuffer Features : register(b132, space1) { uint4 features[4096]; }
ByteAddressBuffer frame : register(t128, space1);
ByteAddressBuffer view : register(t129, space1);
ByteAddressBuffer surface : register(t130, space1);
ByteAddressBuffer weights : register(t131, space1);
ByteAddressBuffer tables : register(t252, space1);
SamplerState nearest : register(s0, space0);
Buffer<float4> ranges : register(t0, space2);
Texture2D<uint4> coverage : register(t1, space2);
Buffer<float4> tileFlags : register(t2, space2);
Texture2D<uint4> excluded : register(t3, space2);
Texture2D<float4> kinds : register(t4, space2);
Texture2D<float4> materials : register(t5, space2);
Texture2D<float4> limits : register(t6, space2);
Texture2D<float4> opacity : register(t7, space2);
Texture2D<float4> depth : register(t8, space2);
Texture2D<uint4> occupied : register(t9, space2);
RWByteAddressBuffer counters : register(u0, space2);
RWTexture2D<float4> codes : register(u1, space2);
RWBuffer<float4> origins : register(u2, space2);
RWTexture2D<float4> bins : register(u3, space2);
RWTexture2D<float4> kindMask : register(u4, space2);
RWTexture2D<float4> lower : register(u5, space2);
RWTexture2D<float4> upper : register(u6, space2);
RWTexture2D<float4> classes : register(u7, space2);

// Keep the original reciprocal estimate and both unsigned remainder corrections.
uint highProduct(uint x, uint y) { return (uint)(((uint64_t)x * y) >> 32); }
uint quotient(uint p, uint d, uint r) {
    uint q = highProduct(p, r), rem = p - q * d;
    if (rem >= d) { ++q; rem -= d; }
    return q + uint(rem >= d);
}

struct Settings {
    Buf materialInfo;
    float height, scale, product, invOpacity;
    float2 interval;
    bool force, allow;
};

// In the 32-entry kind switch only five predicates survive. Each mask has bit k
// set for the kinds satisfying that test. In particular (flags & 0x21000) ==
// 0x21000 implies bit 12, so the copy of the material lookup outside that arm is dead.
void classify(uint2 p, float denom, float kind, float alpha, float material, bool covered,
              Settings s, inout uint counts, inout uint flags) {
    const uint k = uint(255 * kind) & 31, bit = 1u << k;
    const bool extra = (bit & 0x08000020u) != 0; // flags & 16
    const float a = saturate(mul0(1 - alpha, s.invOpacity));
    const bool translucent = and(!covered, or(a > 0, (bit & 0x00600000u) != 0));
    // Three 10-bit fields. Even 256 matching pixels cannot carry into the next field.
    counts += covered ? 1u : translucent ? 1024u : 0u;

    bool write = s.force;
    if (!write && (bit & 0x0c020100u) != 0) { // flags & 4096
        const float h = mad(s.height, denom, -0.0f);
        const float distance = mul0(s.product, 1.0f / (s.scale * h));
        write = !and(s.interval.x <= distance, s.interval.y >= distance);
        if (!write && (bit & 0x0c000000u) != 0) {
            write = covered || s.allow;
            if (!write && a > 0.3f) {
                const uint id = uint(255 * material) & (extra ? 15u : ~0u);
                const Buf data = s.materialInfo;
                ByteAddressBuffer info = ResourceDescriptorHeap[data.slot];
                write = info.Load(min(data.base + id * 48 + 36, 2147483584u)) == 1;
            }
        }
    }
    // A store replaces the kind register with the 0/5 offset *before* the bit vote.
    uint vote = k;
    if (write) {
        vote = extra ? 5 : 0;
        const uint code = covered ? 60 : translucent ? 30 : s.force ? 90 : 0;
        codes[p] = float(code + vote) * 1.52590219e-05f;
    }
    flags |= 1u << vote;
    // (flags & 262168) != 0 and (flags & 9216) == 0, on the original kind.
    if (vote != 0 && (bit & 0x181c00a0u) != 0) counts += 1u << 20;
}

#if TILE_WAVE_REDUCTION
groupshared uint2 bottomTotals;
#else
groupshared uint2 partial[2];
#endif

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID) {
    // Exactly two waves. The one containing thread zero owns the top four rows.
    // This covers the tile once even if group indices are permuted within waves.
    const uint halfTile = WaveActiveAnyTrue(tid == 0) ? 0 : 1;
    const uint lane = WaveGetLaneIndex();
    const uint2 q = (group.xy << 3) + uint2(lane & 7, (lane >> 3) + 4 * halfTile);
    const uint2 p = q << 1;
    const uint shifts = c[1].z, fs = (shifts & 3) << 2, vs = shifts & 12;
    const float4 size = asfloat(view.Load4(vs + 68));
    const float2 z = asfloat(view.Load2(vs + 52));
    const uint2 grid = frame.Load2(fs + 1300);
    precise float2 control = asfloat(frame.Load2(fs + 1608));
    const uint2 tiles = (uint2(size.xy) + 15) >> 4;
    const float2 uv = (float2(q) + 0.5f) * (size.zw + size.zw);
    const float4 d = abs(depth.GatherRed(nearest, uv));
    const float4 denominators = mad(z.y - z.x, d, z.x);
    const float product = z.y * z.x;
    precise float estimate = 4294966784.0f * (1.0f / float(grid.y));
    const uint seed = uint(estimate), r = seed + highProduct(seed, (0u - grid.y) * seed);
    const uint2 cell = uint2(quotient(p.x, grid.y, r), quotient(p.y, grid.y, r));
    const bool force = control.x < 0.999f || control.y > 0.001f;

    uint counts = 0, flags = 0;
    const uint2 tile = (q >> 3) & 0x0fffffffu;
    if ((mask[157].z == 0 || excluded[tile].x == 0) && any(d > 0)) {
        const float4 k = kinds.GatherAlpha(nearest, uv);
        const float4 a = opacity.GatherAlpha(nearest, uv);
        const float4 m = materials.GatherAlpha(nearest, uv);
        const uint2 last = frame.Load2(fs + 900) - 1;
        const uint left = coverage[min(last, uint2(p.x, tile.y))].x;
        const uint right = coverage[min(last, uint2(p.x + 1, tile.y))].x;
        const uint top = 1u << (p.y & 15), bottom = top << 1;
        const uint packed = surface.Load(((shifts >> 2) & 12) + 504);
        precise float inv = 1.0f / (asfloat(0x3f010101u) - f16tof32(packed >> 16));
        Settings s;
        s.invOpacity = isinf(inv) ? abs(inv) : inv;
        s.height = size.y;
        s.scale = projection[5].y;
        s.product = product;
        s.force = force;
        s.materialInfo = cbv(tables.Load(((c[1].x >> 5) << 2) + 724));
        s.interval = asfloat(frame.Load3(fs + 1640).xz);
        s.allow = false;
        if (!force) {
            bool allow = asfloat(frame.Load(fs + 1624)) == 1 || int(mode[8].w) == 0;
            if (!allow) {
                const float4 w = asfloat(weights.Load4(((shifts >> 4) & 12) + 300));
                allow = max(w.w, max(max(w.x, w.y), w.z)) < 0.0001f;
            }
            if ((features[17].z & 1) != 0) {
                const uint at = tiles.x * tile.y + tile.x + 2 * tiles.x * tiles.y;
                allow = allow || (asuint(tileFlags[min(at, 134217727u)].x) & 1) == 0;
            }
            s.allow = allow && occupied[cell].x == 0;
        }
        // Gather order is lower left, lower right, upper right, upper left.
        if (d.x > 0) classify(p + uint2(0,1), denominators.x, k.x, a.x, m.x, (left & bottom) != 0, s, counts, flags);
        if (d.y > 0) classify(p + 1, denominators.y, k.y, a.y, m.y, (right & bottom) != 0, s, counts, flags);
        if (d.z > 0) classify(p + uint2(1,0), denominators.z, k.z, a.z, m.z, (right & top) != 0, s, counts, flags);
        if (d.w > 0) classify(p, denominators.w, k.w, a.w, m.w, (left & top) != 0, s, counts, flags);
    }
    const uint2 totals = uint2(WaveActiveSum(counts), WaveActiveBitOr(flags));
#if TILE_WAVE_REDUCTION
    // Thread zero already has its wave's totals, even if it isn't the first lane.
    if (halfTile != 0 && WaveIsFirstLane()) bottomTotals = totals;
#else
    if (WaveIsFirstLane()) partial[halfTile] = totals;
#endif
    GroupMemoryBarrierWithGroupSync();
    if (tid == 0) {
#if TILE_WAVE_REDUCTION
        const uint sum = totals.x + bottomTotals.x;
        const uint votes = totals.y | bottomTotals.y;
#else
        const uint sum = partial[0].x + partial[1].x;
        const uint votes = partial[0].y | partial[1].y;
#endif
        const uint n = sum & 1023, t = (sum >> 10) & 1023, bucket = uint((sum >> 20) != 0);
        kindMask[group.xy] = asfloat(votes);
        const uint fallback = n + t == 256 ? 0 : force ? 8 : 1;
        classes[group.xy] = asfloat(fallback | (t != 0 ? 2u : 0u) | (n != 0 ? 4u : 0u));
        const uint shift = list[13].w != 0 ? 2 : 3;
        uint old;
        counters.InterlockedAdd((bucket << 5) + ((shifts >> 28) & 12), 1u << shift, old);
        const uint at = tiles.x * tiles.y * bucket + (old >> shift);
        origins[min(at, 134217727u)] = asfloat((group.y << 20) | (group.x << 4));
    }

    // Each wave contains two whole 4x4 sets of gathers. Include all depths,
    // even excluded pixels. The unsigned minimum was initialized to 65535.
    const float farZ = f16tof32(asuint(ranges[1024].x));
    const float localZ = limits[cell].y;
    const float limit = max(min(localZ, z.x), min(max(localZ, z.x), farZ));
    precise float invFar = 1.0f / farZ, invLimit = 1.0f / limit;
    uint lo = 65535, hi = 0, bitsSet = 0;
    [unroll] for (uint i = 0; i < 4; ++i) {
        const float distance = select(product == 0, 0.0f, product * (1.0f / denominators[i]));
        const uint idx = min(1023u, uint(1024 * saturate(mul0(distance, invFar))));
        const uint2 range = asuint(ranges[idx].xy);
        lo = min(lo, range.x);
        hi = max(hi, range.y);
        const uint bin = min(grid.x - 1, uint(float(grid.x) * saturate(mul0(distance, invLimit))));
        bitsSet |= uint(distance <= farZ) << (bin & 31);
    }
#if TILE_WAVE_REDUCTION
    // Bit 2 of the lane selects the left or right 8x8 region. Reduce with
    // just that region's 16 lanes active. Lanes 0 and 4 write the two results.
    uint3 selected = 0;
    [unroll] for (uint side = 0; side < 2; ++side) {
        [branch] if (((lane >> 2) & 1) == side) {
            selected = uint3(WaveActiveBitOr(bitsSet), WaveActiveMin(lo), WaveActiveMax(hi));
        }
    }
    if ((lane & ~4u) != 0) return;
    const uint2 at = (q >> 2) & 0x1fffffffu;
    bins[at] = asfloat(selected.x);
    lower[at] = asfloat(selected.y);
    upper[at] = asfloat(selected.z);
#else
    [unroll] for (uint side = 0; side < 2; ++side) {
        const bool here = ((lane >> 2) & 1) == side;
        const uint vote = WaveActiveBitOr(here ? bitsSet : 0u);
        const uint first = WaveActiveMin(here ? lo : 65535u);
        const uint last = WaveActiveMax(here ? hi : 0u);
        if (lane == side * 4) {
            const uint2 at = (q >> 2) & 0x1fffffffu;
            bins[at] = asfloat(vote);
            lower[at] = asfloat(first);
            upper[at] = asfloat(last);
        }
    }
#endif
}
