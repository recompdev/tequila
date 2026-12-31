// BINDS: c421ea068c211d30
// 488b12f581b37bfc. Reproject a 3x3 material mask and test history depth.
// One 8x8 tile per group. Both waves share the same one-pixel border.
// The two low bits of user dword 6 hold the bias of t128 in dwords.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 488b12f581b37bfc.compute.dxil shaders/native/488b12f581b37bfc.compute.hlsl

// Rebuild with -D OVERLAP_HISTORY_READS=0 for the original serial loop.
#ifndef OVERLAP_HISTORY_READS
#define OVERLAP_HISTORY_READS 1
#endif

cbuffer UserData : register(b0) { uint4 ud[2]; };
cbuffer Parameters : register(b128, space1)
{
    float4 viewport;
    float4 rejection;
    float4 reserved[4094];
};
ByteAddressBuffer projection : register(t128, space1);
Texture2D<float4> depth : register(t0, space2);
Texture2D<uint4> material : register(t1, space2);
Texture2D<uint4> previousMask : register(t2, space2);
Texture2D<float4> previousDepth : register(t3, space2);
Texture2D<float4> motion : register(t4, space2);
RWTexture2D<float4> maskTarget : register(u0, space2);
RWTexture2D<float4> rejectionTarget : register(u1, space2);

// A wave reads four rows of eight consecutive dwords per tap. A stride
// of 24 maps their starts to banks 0, 24, 16, 8 on 32-bank shared memory.
static const uint pitch = 24;
groupshared float tileDepth[10 * pitch];
groupshared uint tileMask[10 * pitch];
static const float farthest = asfloat(0xff7fffff);

float legacyMul(float a, float b)
{
    return (a == 0.0f || b == 0.0f) ? 0.0f : a * b;
}

void readTap(int2 p, float2 size, uint slot, out uint mask, out float z)
{
    bool valid = !any(bool4(size <= float2(p), p < 0));
    uint bits = material.Load(int3(p, 0)).y;
    z = valid ? depth.Load(int3(p, 0)).x : farthest;
    mask = (0x88188418u >> ((bits & 7u) * 4u)) & 15u;
    tileMask[slot] = mask;
    tileDepth[slot] = z;
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint2 origin = group.xy * 8;
    float4 vp = viewport;
    // Cull invalid depths once at load time. The mask includes the border
    // even when it lies outside the viewport (texture loads return zero).
    // The interior follows the same conflict-free bank mapping as the
    // filter. Keep the central tap in registers. Only the 36 halo lanes
    // need a second pair of loads, with no variable-trip upload loop.
    uint2 local = uint2(lane & 7u, lane >> 3u);
    uint2 pixel = origin + local;
    uint base = mad(local.y, pitch, local.x);
    uint centerMask;
    float centerDepth;
    readTap(int2(pixel), vp.xy, base + pitch + 1u, centerMask, centerDepth);
    if (lane < 36u)
    {
        // Top and bottom include corners. Side columns cover rows 1..8.
        uint2 halo = lane < 20u ? uint2(lane % 10u, lane < 10u ? 0u : 9u)
                                : uint2(lane < 28u ? 0u : 9u, 1u + ((lane - 20u) & 7u));
        uint unusedMask;
        float unusedDepth;
        readTap(int2(origin + halo) - 1, vp.xy, halo.y * pitch + halo.x, unusedMask, unusedDepth);
    }
    GroupMemoryBarrierWithGroupSync();

    uint mask = 0;
    float nearest = farthest;
    int winner = -4; // Pack the signed x offset above the two row bits.
    // Column first, strict comparison. On equal depths the first tap wins.
    [unroll]
    for (uint tap = 0; tap < 9; ++tap)
    {
        uint index = base + tap / 3 + pitch * (tap % 3);
        mask |= tap == 4u ? centerMask : tileMask[index];
        float z = tap == 4u ? centerDepth : tileDepth[index];
        // Both coordinates are constants after unrolling.
        winner = select(z > nearest, 4 * (int(tap / 3) - 1) + int(tap % 3), winner);
        nearest = max(z, nearest);
    }

    uint2 source = select(nearest > farthest, pixel + uint2(winner >> 2, (winner & 3) - 1), 0u);
    float2 delta = motion.Load(int3(source, 0)).xy;
    uint bias = (ud[1].z & 3) * 4;
    float2 proj = asfloat(projection.Load2(8 + bias));
    delta *= any(abs(delta) > 0.01f) ? 1.0f : 0.0f;
    float2 uv = mad(vp.zw, delta, vp.zw * (float2(pixel) + 0.5f));
    float2 history = mad(uv, vp.xy, -0.5f);
    int2 start = int2(floor(history));
    float2 f = frac(history);
    f = select(f >= 1.0f, asfloat(0x3f7fffff), f);

    float offset = proj.y + 1.0f;
    precise float current = legacyMul(proj.x, rcp(offset - nearest));

#if OVERLAP_HISTORY_READS
    // Start the four independent mask reads before waiting on any depth.
    // An exact row, column or texel center still skips zero-weight corners.
    float4 weights = float4(1 - f.x, f.x, 1 - f.x, f.x) * float4(1 - f.y, 1 - f.y, f.y, f.y);
    bool4 testDepth;
    [unroll]
    for (uint j = 0; j < 4; ++j)
    {
        int2 p = start + int2(j & 1, j >> 1);
        [branch] if (weights[j] != 0)
            testDepth[j] = (previousMask.Load(int3(p, 0)).x & mask) != 0;
        else
            testDepth[j] = false;
    }

    // A disjoint mask rejects the full weight without reading history depth.
    float4 contributions = weights;
    [unroll]
    for (uint k = 0; k < 4; ++k)
    {
        [branch] if (testDepth[k])
        {
            int2 p = start + int2(k & 1, k >> 1);
            float z = previousDepth.Load(int3(p, 0)).x;
            float difference = saturate(mad(-proj.x, rcp(offset - z), current));
            contributions[k] = select(rejection.y < difference, weights[k], 0.0f);
        }
    }
    // Preserve row order even when DXC unrolls the four taps.
    precise float rejected = contributions.x + contributions.y + contributions.z + contributions.w;
    precise float total = weights.x + weights.y + weights.z + weights.w;
#else
    // Keep the loop to stop DXC from reassociating the sum of four weights.
    // Row first for bilinear accumulation. A disjoint mask rejects the tap
    // without reading depth. Keep the reciprocal normalization at the end.
    float threshold = rejection.y;
    float negScale = -proj.x;
    float rejected = 0.0f;
    float total = 0.0f;
    [loop]
    for (uint j = 0; j < 4; ++j)
    {
        uint2 corner = uint2(j & 1, j >> 1);
        float wx = select(corner.x != 0, f.x, 1.0f - f.x);
        float wy = select(corner.y != 0, f.y, 1.0f - f.y);
        // Both factors are finite fractions. An exact texel center
        // needs only one history tap and an exact row or column two.
        float weight = wy * wx;
        [branch]
        if (weight == 0.0f) continue;
        int2 p = start + int2(corner);
        float contribution = weight;
        [branch]
        if ((previousMask.Load(int3(p, 0)).x & mask) != 0)
        {
            float z = previousDepth.Load(int3(p, 0)).x;
            float inverse = rcp(offset - z);
            float difference = saturate(mad(negScale, inverse, current));
            contribution = select(threshold < difference, weight, 0.0f);
        }
        rejected += contribution;
        total += weight;
    }
#endif
    maskTarget[pixel] = asfloat(mask).xxxx;
    // At least one bilinear weight is >= 1/4, so the reciprocal is finite.
    rejectionTarget[pixel] = (rejected * rcp(total)).xxxx;
}
