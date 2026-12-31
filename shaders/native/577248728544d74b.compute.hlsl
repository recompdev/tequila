// BINDS: 383953c54bfa85fb
// Height fog and bilateral volumetric resolve. Four primary taps in
// source order, then the original nine-tap search and froxel fallback.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders/replace -Fo 577248728544d74b.compute.dxil shaders/native/577248728544d74b.compute.hlsl
#include "view_heap_layout.hlsli"

#ifndef LARP_PC_5772_SEARCH
#define LARP_PC_5772_SEARCH 1
#endif

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];
};

cbuffer Cb0e101 : register(b128, space1) // table 0 entry 101
{
    float4 cbM[185];
};

cbuffer Cb1e7 : register(b129, space1) // table 1 entry 7
{
    float4 cbS[13];
};

ByteAddressBuffer rawView  : register(t128, space1); // table 1 entry 0: view consts (scale @76, rays @16/28/40)
ByteAddressBuffer rawExpo  : register(t129, space1); // table 0 entry 6: exposure (x @0, y @4)
ByteAddressBuffer rawFroxel: register(t130, space1); // table 0 entry 8: froxel slice params (@576, @592)
ByteAddressBuffer rawFrame : register(t131, space1); // table 0 entry 9: mask size @900, frame @1520

ByteAddressBuffer matFlags : register(t0, space2);   // table 0 entry 1 (raw)
ByteAddressBuffer matIndex : register(t1, space2);   // table 0 entry 16 (raw)
Texture2D<float4> lowT     : register(t2, space2);   // table 1 entry 3: half-res transmittance (a: gather)
Texture2D<float4> lowI     : register(t3, space2);   // table 1 entry 2: half-res in-scatter
Texture2D<float4> lowZ     : register(t4, space2);   // table 1 entry 4: half-res depth
Texture2DArray<float4> noise : register(t5, space2); // table 0 entry 75: 64x64 noise
Texture3D<float4> volT     : register(t6, space2);   // table 0 entry 38: froxel transmittance
Texture2D<float4> gbufId   : register(t7, space2);   // table 0 entry 69: material id in zw
Texture3D<float4> volI     : register(t8, space2);   // table 0 entry 78: froxel in-scatter
Texture2D<uint4>  tileMask : register(t9, space2);   // table 0 entry 71
Texture2D<float4> depthA   : register(t10, space2);  // table 1 entry 1
Texture2D<float4> depthB   : register(t11, space2);  // table 1 entry 5
RWTexture2D<float4> target : register(u0, space2);   // table 1 entry 6

ByteAddressBuffer tables : register(t252, space1);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

// The console's multiply where 0 * anything is 0 (`v_mul_legacy`).
float legacy_mul(float a, float r)
{
    precise float p = a * r;
    return a == 0.0f ? 0.0f : p;
}

// Signed 2-bit fields, MSB first: (-1,1) (1,1) (1,-1) (-1,-1) (-1,0) (0,1) (1,0) (0,-1) (0,0).
static const uint TAP_X = 0xd7c40000u;
static const uint TAP_Y = 0x5f130000u;

static const float K_GOLD   = asfloat(0x3f1e377au); // 0.618034
static const float K_BELOW1 = asfloat(0x3f7fffffu); // 0.99999994
static const float K_EPS5   = asfloat(0x3727c5acu); // 1e-5
static const float K_EPS4   = asfloat(0x38d1b717u); // 1e-4
static const float K_RCP3   = asfloat(0x3eaaaaabu); // 1/3
static const float K_LUM_R  = asfloat(0x3e59999au); // 0.2125
static const float K_LUM_G  = asfloat(0x3f372474u); // 0.7154
static const float K_LUM_B  = asfloat(0x3d93a92au); // 0.0721

// Exact reciprocal for tap count 1..4 without an fdiv or branch.
float rcp_1_to_4(uint count)
{
    const uint p2 = 0x3f800000u - ((count & 6u) << 22);
    return asfloat(select(count == 3u, 0x3eaaaaabu, p2));
}

#if LARP_PC_5772_SEARCH
float2 searchUV(float2 uv, float2 texel, uint tap)
{
    const uint shift = 2u * tap;
    const float ofx = float(int(TAP_X << shift) >> 30);
    const float ofy = float(int(TAP_Y << shift) >> 30);
    precise float2 p = mad(texel, float2(ofx, ofy), uv);
    return p;
}
#endif

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint gi : SV_GroupIndex)
{
    const uint sh = ud[1].z;
    const uint b131 = (sh >> 4) & 12u;
    const uint2 maskSize = rawFrame.Load2(900u + b131);
    const uint li = WaveGetLaneIndex();
    // Ada assigns the 64 consecutive group threads to two waves.
    const uint lane = gi;
    const uint x = (gid.x << 3) + (lane & 7u);
    const uint y = (gid.y << 3) + (lane >> 3);
    const uint b128 = (sh & 3u) << 2;

    const float d = depthA.Load(int3(x, y, 0)).x;
    const uint mx0 = min(maskSize.x - 1u, x);
    const uint my0 = min(maskSize.y - 1u, gid.y >> 1); // Eight rows per group, sixteen per mask bitfield.
    // All four rows in a Wave32 share the same eight mask texels; issue once per column.
    uint maskWord = 0u;
    if (li < 8u)
        maskWord = tileMask.Load(int3(mx0, my0, 0)).x;
    maskWord = WaveReadLaneAt(maskWord, li & 7u);
    const uint bit = 1u << (y & 15u);
    const bool isB = (maskWord & bit) != 0u;
    precise float Z0 = cbM[26].z * (1.0f / ((cbM[26].w + 1.0f) - d));
    const bool sky = 0.0f >= d;

    if (isB)
    {
        const float2 c = asfloat(rawView.Load2(8u + b128));
        const float d2 = depthB.Load(int3(x, y, 0)).x;
        precise float z2 = c.x * (1.0f / ((c.y + 1.0f) - d2));
        // The rejected path has T = 1, I = 0 and zero luma. Leave the target untouched.
        if (z2 > Z0)
            return;
    }

    const float2 scale = asfloat(rawView.Load2(76u + b128));
    const float n0 = noise.Load(int4(x & 63u, y & 63u, 0, 0)).x;
    const float n1 = noise.Load(int4(y & 63u, x & 63u, 0, 0)).x;
    const float frame = float(rawFrame.Load(1520u + b131) & 15u);
    precise float u = scale.x * (0.5f + float(x));
    precise float v = scale.y * (0.5f + float(y));
    float3 T, I; // transmittance and exposed in-scatter
    {
        // Jittered footprint of the 4-tap test.
        const float4 g = lowT.GatherAlpha(s0, float2(u, v));
        const float2 texel = cbM[27].xy;
        const float4 c79 = cbM[79];
        const float4 c80 = cbM[80];
        precise float fade = mad(c80.x - c79.y, saturate(mad(Z0, c80.y, c80.z)), c79.y - c79.x);
        precise float gmax = max(max(g.x, g.y), max(g.z, g.w));
        precise float j0 = frac(mad(K_GOLD, frame, n0));
        precise float j1 = frac(mad(K_GOLD, frame, n1));
        j0 = j0 >= 1.0f ? K_BELOW1 : j0;
        j1 = j1 >= 1.0f ? K_BELOW1 : j1;
        precise float amp = mad(fade, 1.0f - min(1.0f, gmax), c79.x);
        precise float hx = (0.5f * texel.x) * (j0 * amp);
        precise float hy = (0.5f * texel.y) * (j1 * amp);

        // Depth to compare with: the view depth, or for sky pixels the nearer exit of the ray from a sphere.
        precise float Z = Z0;
        if (sky)
        {
            const float cw = cbM[145].w;
            const float rz = cbS[12].z;
            const float4 r16 = asfloat(rawView.Load4(16u + b128));
            const float4 r32 = asfloat(rawView.Load4(32u + b128));
            const float r48 = asfloat(rawView.Load(48u + b128));
            precise float ny = mad(v, -2.0f, 1.0f);
            precise float nx = mad(u, 2.0f, -1.0f);
            precise float twoC = cw + cw;
            precise float rr = ((cw + 1.0f) + max(rz, 0.0f)) - rz;
            precise float q = mad(rr, rr, -(cw * cw));
            precise float dx = mad(r16.x, nx, mad(ny, r16.y, r16.z));
            precise float dy = mad(r32.z, nx, mad(ny, r32.w, r48));
            precise float bq = mad(rr, dy, rr * dy);
            precise float dz = mad(r16.w, nx, mad(ny, r32.x, r32.y));
            precise float a = mad(dy, dy, mad(dx, dx, dz * dz));
            const bool aNz = 0.0f < a; // sum of squares
            precise float disc = mad(bq, bq, (-4.0f * a) * q);
            const bool hit = (0.0f <= disc) && aNz;
            // A miss previously selected two negative roots, hence twoC.
            Z = twoC;
            if (hit)
            {
                precise float sq = sqrt(disc);
                precise float inv = 1.0f / (a + a);
                precise float t0 = legacy_mul(-bq - sq, inv);
                precise float t1 = legacy_mul(sq - bq, inv);
                // A negative t1 requires bq > sq and a positive inverse.
                // Then -bq - sq is at least as negative as sq - bq, so t0
                // is negative too. An unordered t1 still takes the min path.
                if (!(0.0f > t1))
                    Z = min(min(twoC, t0), t1);
            }
        }

        const float thr = asfloat(rawView.Load(56u + b128));
        const bool notFar = !(thr < Z); // fcmp uge, matching NaN thr handling
        // Issue all four independent depth samples before testing any result.
        float depths[4];
        [unroll]
        for (uint i = 0; i < 4u; ++i)
        {
            const bool right = (i == 1u) || (i == 2u);
            const bool bot = i >= 2u;
            const float2 tp = float2(right ? (u + hx) : (u - hx), bot ? (v - hy) : (v + hy));
            depths[i] = lowZ.SampleLevel(s1, tp, 0.0f).x;
        }

        // Both tap paths use the same exposure, including the froxel fallback.
        const float2 ex = asfloat(rawExpo.Load2(sh & 12u));

        // Count the passing taps directly. On the fallback path count starts at zero.
        // Hold the four decisions in one mask across the texture reads.
        uint passed = 0u;
        [unroll]
        for (uint i = 0; i < 4u; ++i)
        {
            const float s = depths[i];
            const bool farSkip = (!notFar) & (!(thr >= s));
            const bool pass = farSkip | (abs(s - Z) < 0.25f * max(K_EPS5, s));
            passed |= uint(pass) << i;
        }
        uint count = countbits(passed);

        precise float exposure = ex.x * ex.y;
        float3 sumT = float3(0.0f, 0.0f, 0.0f);
        float3 sumI = float3(0.0f, 0.0f, 0.0f);
        if (count != 0u)
        {
            if (passed & 1u)
            {
                const float2 tp = float2(u - hx, v + hy);
                sumI = lowI.SampleLevel(s1, tp, 0.0f).xyz;
                sumT = lowT.SampleLevel(s1, tp, 0.0f).xyz;
            }
            if (passed & 2u)
            {
                const float2 tp = float2(u + hx, v + hy);
                const float3 tapI = lowI.SampleLevel(s1, tp, 0.0f).xyz;
                const float3 tapT = lowT.SampleLevel(s1, tp, 0.0f).xyz;
                sumI = tapI + sumI;
                sumT = tapT + sumT;
            }
            if (passed & 4u)
            {
                const float2 tp = float2(u + hx, v - hy);
                const float3 tapI = lowI.SampleLevel(s1, tp, 0.0f).xyz;
                const float3 tapT = lowT.SampleLevel(s1, tp, 0.0f).xyz;
                sumI = tapI + sumI;
                sumT = tapT + sumT;
            }
            if (passed & 8u)
            {
                const float2 tp = float2(u - hx, v - hy);
                const float3 tapI = lowI.SampleLevel(s1, tp, 0.0f).xyz;
                const float3 tapT = lowT.SampleLevel(s1, tp, 0.0f).xyz;
                sumI = tapI + sumI;
                sumT = tapT + sumT;
            }
        }
        else
        {
#if LARP_PC_5772_SEARCH
            // Overlap the nine depth tests. Only the first four matches
            // need color, in the original order. Recreate their coordinates
            // from the mask instead of keeping nine pairs live.
            uint accepted = 0u;
            [unroll]
            for (uint i = 0u; i < 9u; ++i)
            {
                const float2 p = searchUV(float2(u, v), texel, i);
                const float s = lowZ.SampleLevel(s1, p, 0.0f).x;
                accepted |= uint(abs(s - Z) < 0.25f * max(K_EPS5, s)) << i;
            }
            [loop]
            while ((accepted != 0u) & (count != 4u))
            {
                const float2 p = searchUV(float2(u, v), texel, firstbitlow(accepted));
                const float3 tapI = lowI.SampleLevel(s1, p, 0.0f).xyz;
                const float3 tapT = lowT.SampleLevel(s1, p, 0.0f).xyz;
                sumI = tapI + sumI;
                sumT = tapT + sumT;
                accepted &= accepted - 1u;
                count += 1u;
            }
#else
            [loop]
            for (uint shift = 0; (shift < 18u) & (count != 4u); shift += 2u)
            {
                const float ofx = float(int(TAP_X << shift) >> 30);
                const float ofy = float(int(TAP_Y << shift) >> 30);
                precise float pu = mad(texel.x, ofx, u);
                precise float pv = mad(texel.y, ofy, v);
                const float s = lowZ.SampleLevel(s1, float2(pu, pv), 0.0f).x;
                if (abs(s - Z) < 0.25f * max(K_EPS5, s))
                {
                    const float3 tapI = lowI.SampleLevel(s1, float2(pu, pv), 0.0f).xyz;
                    const float3 tapT = lowT.SampleLevel(s1, float2(pu, pv), 0.0f).xyz;
                    sumI = tapI + sumI;
                    sumT = tapT + sumT;
                    count += 1u;
                }
            }
#endif
        }
        if (count != 0u)
        {
            const float rn = rcp_1_to_4(count);
            precise float re = rn * exposure;
            precise float3 avgT = mad(sumT, rn, 0.0f);
            precise float3 avgI = mad(sumI, re, 0.0f);
            T = avgT;
            I = avgI;
        }
        else
        {
            // No tap kept (only the 9-tap path gets here): the froxel volumes at the depth's slice.
            const uint b130 = (sh >> 2) & 12u;
            const float2 f592 = asfloat(rawFroxel.Load2(592u + b130));
            precise float w = 0.0f;
            if (!(f592.x == 0.0f))
            {
                precise float zr = 1.0f / asfloat(rawFroxel.Load(576u + b130));
                precise float zs = saturate(legacy_mul(Z, zr));
                w = f592.x * log2(mad(zs, f592.y, 1.0f));
            }
            const float3 vi = volI.SampleLevel(s1, float3(u, v, w), 0.0f).xyz;
            T = volT.SampleLevel(s1, float3(u, v, w), 0.0f).xyz;
            precise float ef = exposure * ex.y;
            I = float3(ef * vi.x, ef * vi.y, ef * vi.z);
        }

        // Issue the target read before height-fog so its latency overlaps the gbuf/material/mask chain.
        const float4 c184 = cbM[184];
        const float4 o = target[uint2(x, y)];

        // Height-fog blend for materials whose flags ask for it, where the table 0 entry 23 bit of this
        // pixel's mask texel is clear (bit-clear pass) or set (bit-set pass).
        if (!sky && c184.x > 0.0f)
        {
            // Non-sky lanes still have Z == Z0.
            const float2 idf = gbufId.Load(int3(x, y, 0)).zw;
            const uint id = (uint(255.0f * idf.y) << 8) | uint(255.0f * idf.x);
            if (65535u != id)
            {
                const uint bi = (sh >> 26) & 12u;
                const uint rec = matIndex.Load(min(id * 48u + 12u, 2147483584u - bi) + bi);
                const uint flags = matFlags.Load(((rec >> 16) << 5) + 4u + ((sh >> 28) & 12u));
                if ((flags & 0x8004u) == 4u)
                {
                    // Same clamped mask coordinates and row bit as the tile test.
                    const uint slot = min(tables.Load(((ud[1].x >> 5) << 2) + 92u), NULL_SLOT);
                    uint bits;
                    if (isB)
                    {
                        Texture2D<uint4> m = ResourceDescriptorHeap[slot];
                        bits = m.Load(int3(mx0, my0, 0)).x;
                    }
                    else
                    {
                        Texture2D<float4> m = ResourceDescriptorHeap[slot];
                        bits = asuint(m.Load(int3(mx0, my0, 0)).x);
                    }
                    if (((bits & bit) != 0u) == isB)
                    {
                        precise float span = max(K_EPS4, c184.w - c184.z);
                        precise float f = mad(c184.y - 1.0f, saturate((Z - c184.z) * (1.0f / span)), 1.0f);
                        precise float keep = mad(-f, c184.x, 1.0f);
                        precise float add = c184.x * f;
                        I = float3(keep * I.x, keep * I.y, keep * I.z);
                        T = float3(mad(add, 1.0f - T.x, T.x), mad(add, 1.0f - T.y, T.y), mad(add, 1.0f - T.z, T.z));
                    }
                }
            }
        }

        precise float lum = mad(K_LUM_B, I.z, mad(K_LUM_R, I.x, K_LUM_G * I.y));
        target[uint2(x, y)] = float4(mad(o.x, T.x, I.x), mad(o.y, T.y, I.y), mad(o.z, T.z, I.z),
            mad(o.w, max(max(T.x, T.y), T.z), lum));
    }
}
