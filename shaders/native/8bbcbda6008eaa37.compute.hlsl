// Volumetric cloud and atmosphere ray march. One 8x4 tile per wave.
// BINDS: 830e17076b798c16
// Keep the packed program's table indices, sample positions, froxel writes,
// finite-value guards and 4096-iteration limits. The wave shares only depth
// maxima. Each pixel still decides independently whether to write its column.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders/replace -Fo 8bbcbda6008eaa37.compute.dxil shaders/native/8bbcbda6008eaa37.compute.hlsl

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };

cbuffer Cb128 : register(b128, space1) { float4 cb128[4096]; };
cbuffer Cb129 : register(b129, space1) { float4 cb129[4096]; };
cbuffer Cb130 : register(b130, space1) { float4 cb130[4096]; };
cbuffer Cb131 : register(b131, space1) { float4 cb131[4096]; };
cbuffer Cb132 : register(b132, space1) { float4 cb132[4096]; };

ByteAddressBuffer rs128 : register(t128, space1);
ByteAddressBuffer rs129 : register(t129, space1);
ByteAddressBuffer rs130 : register(t130, space1);
ByteAddressBuffer rs131 : register(t131, space1);
ByteAddressBuffer rs132 : register(t132, space1);
ByteAddressBuffer rs133 : register(t133, space1);
ByteAddressBuffer t_tables : register(t252, space1);

Texture3D<float4>      t0  : register(t0,  space2);
Texture2D<float4>      t1  : register(t1,  space2);
Texture3D<float4>      t2  : register(t2,  space2);
Texture2D<float4>      t3  : register(t3,  space2);
Texture3D<float4>      t4  : register(t4,  space2);
Texture2D<float4>      t5  : register(t5,  space2);
Texture2D<float4>      t6  : register(t6,  space2);
Texture2D<float4>      t7  : register(t7,  space2);
Texture2D<float4>      t8  : register(t8,  space2);
Texture2DArray<float4> t9  : register(t9,  space2);
Texture3D<float4>      t10 : register(t10, space2);
Texture2DArray<float4> t11 : register(t11, space2);
Texture3D<float4>      t12 : register(t12, space2);
Texture3D<float4>      t13 : register(t13, space2);
Texture2D<float4>      t14 : register(t14, space2);
Texture2D<float4>      t15 : register(t15, space2);
Texture2D<float4>      t16 : register(t16, space2);
Texture3D<float4>      t17 : register(t17, space2);
Texture3D<float4>      t18 : register(t18, space2);
Texture3D<float4>      t19 : register(t19, space2);
Texture3D<float4>      t20 : register(t20, space2);
Texture1D<float4>      t21 : register(t21, space2);
Texture3D<float4>      t22 : register(t22, space2);
Texture3D<float4>      t23 : register(t23, space2);
Texture2D<float4>      t24 : register(t24, space2);
Texture2D<uint4>       t25 : register(t25, space2);
Texture2DArray<float4> t26 : register(t26, space2);
Buffer<float4>         t27 : register(t27, space2);

RWTexture3D<float4> u0 : register(u0, space2);
RWTexture3D<float4> u1 : register(u1, space2);
RWTexture2D<float4> u2 : register(u2, space2);
RWTexture2D<float4> u3 : register(u3, space2);
RWTexture2D<float4> u4 : register(u4, space2);
RWTexture2D<float4> u5 : register(u5, space2);
RWTexture2D<float4> u6 : register(u6, space2);
RWTexture2D<float4> u7 : register(u7, space2);
RWTexture2D<float4> u8 : register(u8, space2);
RWTexture2D<float4> u9 : register(u9, space2);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);
SamplerState s2 : register(s2, space0);
SamplerState s3 : register(s3, space0);
SamplerState s4 : register(s4, space0);
SamplerState s5 : register(s5, space0);
SamplerState s6 : register(s6, space0);
SamplerComparisonState s7 : register(s7, space0);

// Bit-exact finiteness guards: leave all finite values (including large HDR) unchanged,
// and convert NaN/+-Inf to 0.0f so non-finite intermediates cannot leak into fog/bloom/DLSS.
float finite_f(float v)
{
    return (asuint(v) & 0x7fffffffu) < 0x7f800000u ? v : 0.0f;
}

float3 finite_rgb(float3 v)
{
    return select((asuint(v) & 0x7fffffffu) < 0x7f800000u, v, 0.0f);
}

// Clamped Henyey-Greenstein d^(-1.5) using rsqrt instead of 1/exp2(1.5*log2(d)), preserving the
// max(1e-6, d) guard so looking into the sun (cos(theta) = 1) can never yield NaN/Inf.
float hg_inv_pow15(float d)
{
    float r = rsqrt(max(1.0e-6f, d));
    return (r * r) * r;
}

float cascade_metric(float x, float y, float z, bool check_z)
{
    float m = max(abs(x), abs(y));
    return check_z ? max(5.0000005f * max(0.0f, abs(z - 0.5f) - 0.4f), m) : m;
}

uint table1_slot(uint entry)
{
    return min(t_tables.Load(((ud[1].y >> 5u) + entry) << 2u), NULL_SLOT);
}

Texture2D<float4> table1_tex(uint entry)
{
    Texture2D<float4> t = ResourceDescriptorHeap[table1_slot(entry)];
    return t;
}

// Dwords of the console program's own code that it reads as data (its s_getpc-relative table:
// the 2x2 dither order 0, 2, 1, 3 at dword 0, then sample offsets); indices clamp to its end as
// in the translation.
static const uint g_code[70] =
{
    0x00000000u, 0x00000002u, 0x00000001u, 0x00000003u, 0x00000000u, 0x00000000u, 0x00000000u, 0x3f000000u,
    0x00000000u, 0x00000000u, 0x00000000u, 0x3f000000u, 0x00000000u, 0x00000000u, 0x00000000u, 0x3f000000u,
    0x3f000000u, 0x3f000000u, 0x00000000u, 0x3f000000u, 0x00000000u, 0x3f000000u, 0x00000000u, 0x3f000000u,
    0x3f000000u, 0x3f000000u, 0x3f000000u, 0x3f000000u, 0x00000000u, 0x00000000u, 0x00000000u, 0xbf810000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u
};

// An 8x4 tile intersects at most four columns and two rows of 3x3 cells.
// In each half-wave, lanes 0..11 reduce one vertical triple apiece. Fetch
// the three columns of the caller's cell while all 32 lanes are active.
// The source lane comes from the cell, independent of thread ID ordering.
float cellDepth(uint2 origin, uint2 cell)
{
    uint2 first = origin / 3u;
    uint lane = WaveGetLaneIndex();
    uint2 p = first * 3u + uint2(lane & 15u, (lane >> 4u) * 3u);
    float column = 0.0f;
    if ((lane & 15u) < 12u)
    {
        float a = t6.Load(int3(p, 0)).y;
        float b = t6.Load(int3(p, 0), int2(0, 1)).y;
        float c = t6.Load(int3(p, 0), int2(0, 2)).y;
        column = max(max(max(0.0f, a), b), c);
    }
    uint2 local = cell - first;
    uint base = local.y * 16u + local.x * 3u;
    float left = WaveReadLaneAt(column, base);
    float mid = WaveReadLaneAt(column, base + 1u);
    float right = WaveReadLaneAt(column, base + 2u);
    return max(max(left, mid), right);
}

uint froxelSlice(float depth, float invFar, float2 params)
{
    float scale = 68.0f * params.x;
    float z = saturate(select(depth == 0.0f, 0.0f, depth * invFar));
    return asuint((int)select(scale == 0.0f, 0.0f, scale * log2(mad(z, params.y, 1.0f))));
}

[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    float v278, v401, v462, v629, v630, v631, v632, v633, v634, v635, v640;
    float v642, v643, v644, v645, v646, v648, v649, v650, v651, v652, v654, r_wind_w;
    float v709, v710, v711, v902, v903, v951, v952, v1028;
    float v1098, v1168, v1239, v1284, v1285, v1286;
    float v1291, v1292, v1293, v1294, v1295, v1296, v1297, v1298, v1337, v1338, v1416, v1417, v1418, v1419;
    float v1420, v1421, v1422, v1423, v1424, v1425, v1426, v1427, v1428, v1429, v1647, v1648;
    float v1649, v1650, v1651, v1652, v1707, v1708, v1709, v1710;
    float v2280, v2281, v2282, v2297, v2298, v2344, v2345, v2486, v2487, v2495, v2496;
    float v2561, v2579, v2583, v2588, v2590, v2596, v2598;
    float v2741, v2742, v2743, v2770, v2771, v2772, v2808, v2809, v2810, v2888, v2889;
    float v2890, v2891, v3036, v3098, v3160, v3223, v3234, v3235, v3236, v3268, v3269, v3270;
    float v3357, v3358, v3359, v3455, v3568, v3569, v3570, v3571, v3572, v3573, v3721, v3786;
    float v3787, v3788, v3789, v3790, v3791, r_wind_out;
    float v3796, v3798, v3799, v3800, v3801, v3802, v3803, v3804, v3805, v3806, v3807, v3808, v3809;
    float v3947, v3948, v3949, v3950, v3951, v3952, v3953, v3954, v3955, v3983, v3984, v3985;
    float v3515, v3608, v3614, v3618, v3627, v3628, v3629, v3636, r_wind_next, v3773;
    float v2315, v2477, v2479, v3605, v3611;
    bool v1288_pos;
    uint v402, v463, v627, v641, v653, v2296, v2343, v2494;
    uint v2560, v2562, v2578, v2580, v2582, v2584, v2587, v2589, v2591, v2592, v2595, v2597, v2599, v2600;
    uint v2887, v3567, v3720, v3753, v3754, v3782, v3797, v3842, v3843;

    // Thread -> pixel. The group's entry of the tile list (t27) packs the 8x4 tile's x/y; the thread's
    // pixel is (v69, v68). t6 is read at the pixel and over the 3x3 cell (x/3, y/3) it belongs to: the
    // thread whose t6.y equals the cell's maximum (v153) writes that cell's froxel column (u0/u1).
    // The raw root views' byte biases come from user-data dword 8 (ud[2].x, 2 bits per view).
    uint ud_shifts = ud[2].x;
    uint b_rs128 = (ud_shifts & 3u) << 2u;
    uint b_rs129 = ud_shifts & 12u;
    uint b_rs130 = (ud_shifts >> 2u) & 12u;
    uint b_rs131 = (ud_shifts >> 4u) & 12u;
    uint v25 = (ud_shifts >> 6u) & 12u;
    uint b_rs133 = (ud_shifts >> 8u) & 12u;
    float3 v27 = rs132.Load<float3>(40u + v25);
    float2 v32 = rs132.Load<float2>(68u + v25);
    float r_rs132_56 = rs132.Load<float>(56u + v25);
    uint2 v40 = rs128.Load2(900u + b_rs128);
    // Pack the depth coefficients and the first two direction rows into two reads.
    float4 depthAndX = rs132.Load<float4>(8u + v25);
    float4 xAndY = rs132.Load<float4>(24u + v25);
    float4 v44 = float4(depthAndX.zw, xAndY.xy);
    float2 v49yz = xAndY.zw;
    float3 r_rs130 = rs130.Load<float3>(b_rs130);
    float4 v61 = t27.Load(min(((asuint(cb128[151].x) * asuint(cb128[151].y)) << 1u) + (gid.x + ud[1].w), 0x7ffffffu));
    uint v63 = asuint(v61.x);
    uint2 origin = uint2((v63 << 3u) & 2040u, ((v63 >> 8u) & 255u) << 2u);
    uint v68 = origin.y + gtid.y;
    uint v69 = origin.x + gtid.x;
    uint v70 = v68 << 1u;
    float4 v73 = t6.Load(int3(v69, v68, 0u));
    uint v76 = v69 << 1u;
    uint v83 = v69 / 3u;
    uint v84 = v68 / 3u;
    bool v153 = v73.y == cellDepth(origin, uint2(v83, v84));
    uint v104 = (uint)v73.x;
    bool v106 = 2u == v104;
    bool v107 = 3u == v104;
    uint v111 = select(v107 || v106, 1u | v70, v70);
    uint v118 = select(v107, v76, select(v106 || (1u == v104), 1u | v76, v76));
    float v127 = cb128[27].y * (0.5f + ((float)v111));
    float v130 = cb128[27].x * (0.5f + ((float)v118));
    uint v133 = (uint)(v32.y * v127);
    float v134 = mad(v130, 2.0f, -1.0f);
    uint4 v142 = t25.Load(int3(min(v40.x + 0xffffffffu, (uint)(v32.x * v130)), min(v40.y + 0xffffffffu, v133 >> 4u), 0u));
    float v146 = mad(v127, -2.0f, 1.0f);
    float v154 = mad(v44.x, v134, mad(v146, v44.y, v44.z));
    float v155 = mad(v44.w, v134, mad(v146, v49yz.x, v49yz.y));
    float v156 = mad(v27.x, v134, mad(v146, v27.y, v27.z));

    // A set bit of the t25 mask: the minimum of a 2x2 gather of t28 gives the march's start distance.
    if (0u != (v142.x & (1u << (15u & v133))))
    {
        float4 v253 = table1_tex(4u).GatherRed(s0, float2(v130, v127));
        float v260 = min(min(min(v253.x, v253.y), v253.z), v253.w);
        if (0.0f < v260)
        {
            float2 v267 = depthAndX.xy;
            v278 = max(0.0f, select(v267.x == 0.0f, 0.0f, v267.x * (1.0f / ((v267.y + 1.0f) - v260))));
        }
        else
        {
            v278 = 0.0f;
        }
    }
    else
    {
        v278 = 0.0f;
    }

    // View ray (v154..v156, from the rs132 rows and the pixel's NDC) against two spheres; the march runs
    // between the hits, limited by the depth t6.y (v423).
    float v281 = mad(v156, v156, mad(v154, v154, v155 * v155));
    float v282 = 4.0f * v281;
    bool v283 = 0.0f == v281;
    float4 v290 = rs129.Load<float4>(592u + b_rs129);
    float r_inv_froxel_far = v153 ? (1.0f / rs129.Load<float>(576u + b_rs129)) : 0.0f;
    float v303 = -cb131[12].x;
    float v305 = -cb131[12].y - v290.w;
    float v307 = -cb131[12].x - v290.z;
    float v308 = cb128[145].z;
    float v310 = v308 - cb131[12].z;
    float v311 = cb128[62].y + v308;
    float v312 = -cb131[12].y;
    float v316 = -cb131[12].z;
    float v321 = mad(v310, v156, mad(v307, v154, v305 * v155)) * 2.0f;
    float v325 = mad(v321, v321, -((mad(v310, v310, mad(v305, v305, v307 * v307)) - (v311 * v311)) * v282));
    bool v327 = (0.0f > v325) || v283;
    float v328 = sqrt(v325);
    float v330 = 1.0f / (v281 + v281);
    float v332 = -v321 - v328;
    float v333 = v328 - v321;
    float v337 = select(v327, -1.0f, select(v332 == 0.0f, 0.0f, v332 * v330));
    float v341 = select(v327, -1.0f, select(v333 == 0.0f, 0.0f, v333 * v330));
    float v351 = (-0.001f * cb131[12].x) - cb130[2].y;
    float v352 = (-0.001f * cb131[12].y) - cb130[2].z;
    float v353 = cb130[2].x + ((-0.001f * cb131[12].z) - cb130[2].w);
    float v361 = mad(v353, v156, mad(v351, v154, v352 * v155)) * 2.0f;
    float v363 = (mad(v353, v353, mad(v352, v352, v351 * v351)) - (cb130[2].x * cb130[2].x)) * v282;
    float v365 = mad(v361, v361, -v363);
    bool v367 = (0.0f > v365) || v283;
    float v368 = sqrt(v365);
    float v370 = -v361 - v368;
    float v371 = v368 - v361;
    float v374 = select(v371 == 0.0f, 0.0f, v371 * v330);
    float v375 = select(v367, v363, v374);
    float v380 = select(v367, -1000.0f, 1000.0f * v374);
    float v382 = select(v367, -1000.0f, 1000.0f * select(v370 == 0.0f, 0.0f, v370 * v330));
    uint v383 = asuint(v382);
    bool v386 = (0.0f < v380) && (0.0f < v382);
    if (!v386)
    {
        v401 = v375;
        v402 = v383;
    }
    else
    {
        bool v394 = r_rs132_56 < v73.y;
        v401 = select(v394, min(min(v73.y, v382), v380), v375);
        v402 = select(v394, 0u, 1u);
    }
    bool v404 = 0u != select(v386, v402, 1u);
    uint v422 = asuint((int)cb128[75].x);
    float v423 = min(cb128[128].z, select(v404, select(select(0.0f < v337, v404, 0.0f < v341), min(v73.y, max(v337, v341)), 0.0f), v401));
    float4 v426 = t26.Load(int4(63u & v118, 63u & v111, 0u, 0u));
    uint v439 = v422 & 0x3fffffffu;
    float4 v444 = table1_tex(6u).Load(int3((uint)(cb132[0].z * v130), (uint)(cb132[0].w * v127), 0u));
    uint v447 = (asuint(cb128[150].w) >> 9u) & 1u;
    float v450 = frac(mad(0.25f, (float)asint(g_code[min(v439, 69u)]), v426.x));
    float v452 = select(v450 >= 1.0f, 0.99999994f, v450);
    if ((asuint(cb128[150].w) & 512u) == 0u)
    {
        v462 = asfloat(0xffffffffu);
        v463 = v447;
    }
    else
    {
        float4 v454 = table1_tex(8u).Load(int3(v69, v68, 0u));
        v462 = v454.x;
        v463 = v447 & select(0xffffffffu != asuint(v454.x), 1u, 0u);
    }
    // An entered march starts filling at slice zero, even for a nonzero
    // ray start. An empty march starts the tail at the ray start instead.
    uint nextSlice = 0u;
    if (!((cb128[65].z < 1.0f) && (v278 <= v423)))
    {
        v3786 = 0.0f;
        v3787 = 0.0f;
        v3788 = 0.0f;
        v3789 = 0.0f;
        v3790 = 0.0f;
        v3791 = 0.0f;
        r_wind_out = 0.0f;
        v3796 = v278;
        v3797 = 0u;
        v3798 = 0.0f;
        v3799 = 0.0f;
        v3800 = 1.0f;
        v3801 = 1.0f;
        v3802 = 1.0f;
        v3803 = 0.0f;
        v3804 = 0.0f;
        v3805 = 1.0f;
        v3806 = 1.0f;
        v3807 = 1.0f;
        v3808 = v278;
        v3809 = 0.0f;
    }
    else
    {
        // Hoist loop-invariant raw-buffer reads, reciprocals, and uniform CBV terms out of the march.
        float r_rs128_1756 = rs128.Load<float>(1756u + b_rs128);
        float r_rs128_1224 = rs128.Load<float>(1224u + b_rs128);
        uint r_cascade0_on = rs128.Load(1324u + b_rs128) == 0x3f800000u ? 9u : 8u;
        float2 r_rs129_1024 = rs129.Load<float2>(1024u + b_rs129);
        float3 r_rs129_1996 = rs129.Load<float3>(1996u + b_rs129);
        float r_inv_rs129_1012 = 1.0f / ((float)rs129.Load(1012u + b_rs129));
        float4 r_rs131_144 = rs131.Load<float4>(144u + b_rs131);
        float r_rs131_240 = rs131.Load<float>(240u + b_rs131);
        float3 r_rs133_272 = rs133.Load<float3>(272u + b_rs133);
        float r_inv_167w = 1.0f / (0.0000001f + cb128[167].w);
        float r_inv_138z = 1.0f / cb128[138].z;
        float r_inv_141w = 1.0f / (1.0f - cb128[141].w);
        float r_inv_65w = 1.0f / cb128[65].w;

        // Loop-invariant setup: the light direction terms (cb128[73], cb128[126]), the phase / ambient fits
        // (the four `precise` products keep the translation's reciprocal-then-multiply rounding) and the t7 LUT.
        float v473 = rsqrt(max(v281, asfloat(0x00800000u)));
        float ray_len = v281 * v473;
        float v474 = v473 * v155;
        float v475 = v473 * v154;
        float v476 = v473 * v156;

        // Sun angle and PCF tap ramp are fixed for this ray. The two ramp
        // coefficients replace both direction vectors in the march.
        float v1764 = mad(v476, -r_rs133_272.z, mad(v475, -r_rs133_272.x, v474 * -r_rs133_272.y));
        float v1780 = cb128[178].y + -2.0f;
        float v1782 = saturate(mad(-0.31830987f, mad(mad(v1764 * v1764, -0.698131f, -0.872664f), v1764, 1.5707964f), 1.0f));
        float tapSlope = mad(-v1782, v1780, -1.0f);
        float tapIntercept = mad(v1782, v1780, 2.0f);

        float v506 = cb128[160].x * cb128[160].x;
        float v510 = cb130[6].w * cb130[6].w;
        float v511 = 1.0f - v506;
        float v519 = min(max(mad(cb128[73].z, v476, mad(cb128[73].x, v475, cb128[73].y * v474)), -1.0f), 1.0f);
        precise float v520 = -0.1429086f * (1.0f / (-1.67154f + cb128[126].w));
        float v523 = abs(v519);
        bool v527 = 0.0f < v519;
        float v528 = exp2(v520);
        precise float v530 = 11.964097f * (1.0f / (5.52825f + cb128[126].w));
        float v532 = mad(v519, v519, 1.0f);
        float v533 = sqrt(1.0f - v523);
        float v534 = mad(v523, mad(v523, mad(v523, -0.0187293f, 0.074261f), -0.2121144f), 1.5707288f);
        float v537 = v528 * v528;
        float v539 = v533 * v534;
        float v541 = mad(-v533, v534, 3.1415927f);
        float v544 = exp2(5.229611f - v530);
        precise float v545 = 0.8642969f * (1.0f / (-0.641583f + cb128[126].w));
        float v553 = 0.07957747f * (1.0f - v537);
        float4 v558 = t7.SampleLevel(s0, float2(select(v527, 0.4375f, 0.5625f), saturate(2.864789f * select(!(v523 >= 0.0f), v541, v539))), 0.0f);
        precise float v562 = 3.1837249f * (1.0f / (3.91029f + cb128[126].w));
        float v563 = 0.059683103f * v532;
        float v565 = exp2(-0.61882097f - v562);
        float v567 = -(v519 + v519);
        float v572 = v565 * v565;
        float v584 = 0.07957747f * (1.0f - v572);
        float v605 = ((0.119366206f * (1.0f - v510)) * (1.0f / (2.0f + v510))) * v532;
        // Clamp Henyey-Greenstein phase denominators above 0 so -O3 reassociation near cos(theta)=1
        // (looking into the sun) cannot produce NaN/Inf.
        float v609 = select(v553 == 0.0f, 0.0f, v553 * hg_inv_pow15(mad(v567, v528, 1.0f + v537)));
        float v613 = saturate(1.9098593f * (-0.5235988f + select(!(-0.0f >= v519), v541, v539)));
        float v616 = mad(select(v584 == 0.0f, 0.0f, v584 * hg_inv_pow15(mad(v567, v565, 1.0f + v572))) * mad(v519 * v519, v544, 1.0f), 1.0f / mad(1.0f + (v572 + v572), 0.33333334f * v544, 1.0f), -v609);
        float v617 = cb128[160].y * (0.07957747f * select(v511 == 0.0f, 0.0f, v511 * hg_inv_pow15(mad(cb128[160].x, v567, 1.0f + v506))));
        float v620 = select(v605 == 0.0f, 0.0f, v605 * hg_inv_pow15(mad(cb130[6].w, v567, 1.0f + v510)));
        float v621 = mad(exp2(-0.96067333f - v545), v616, v609);
        float v622 = asfloat(select(v527, asuint(cb128[71].x), asuint(cb128[71].y)));
        float v623 = v622 * v558.x;
        float v624 = v622 * v558.y;
        float v625 = v622 * v558.z;
        v627 = 0u;
        v629 = 0.0f;
        v630 = 0.0f;
        v631 = 0.0f;
        v632 = v278;
        v633 = 0.0f;
        v634 = 0.0f;
        v635 = 0.0f;
        r_wind_w = 0.0f;
        v640 = v278;
        v641 = 0u;
        v642 = 0.0f;
        v643 = 0.0f;
        v644 = 1.0f;
        v645 = 1.0f;
        v646 = 1.0f;
        v648 = 0.0f;
        v649 = 0.0f;
        v650 = 1.0f;
        v651 = 1.0f;
        v652 = 1.0f;
        v653 = asuint(cb128[145].y);
        v654 = 0.1f;

        // Main view march. Per step: the position (v662..v664) and its heights over both spheres, the five
        // volumes t20/t12/t18/t22/t19 at the step's depth slice, the four-channel coverage map t2 and the
        // per-channel profiles (cb128 rows 186-211), t0 noise, t8/t4/t14, the cascaded shadow (cb129, PCF on
        // t1 with s7), the light march below and the accumulation of scattering (v629..v631) and
        // transmittance (v644..v646). It ends past the range, on hit, or when all three transmittance
        // channels are at most cb128[65].z. Every loop keeps the translation's 4096-pass guard
        // (`return` without stores), so a runaway loop ends exactly as it does there.
        [loop] for (;;)
        {
            float v659 = min(v654, max(0.01f, v423 - v632));
            float v660 = mad(v659, v452, v632);
            float v661 = min(v660, v423);

            // The five volume fetches only need step depth. Let them overlap
            // the sphere intersections and the near-ground correction.
            float v713 = sqrt(cb128[128].w * v661);
            float4 v718 = t20.SampleLevel(s1, float3(v130, v127, v713), 0.0f);
            float4 v722 = t12.SampleLevel(s1, float3(v130, v127, v713), 0.0f);
            float4 v727 = t18.SampleLevel(s1, float3(v130, v127, v713), 0.0f);
            float4 v731 = t22.SampleLevel(s1, float3(v130, v127, v713), 0.0f);
            float4 v735 = t19.SampleLevel(s1, float3(v130, v127, v713), 0.0f);

            float v1653 = v661 * v154;
            float v1654 = v661 * v155;
            float v1655 = v661 * v156;
            float v662 = v1654 + v312;
            float v663 = v1653 + v303;
            float v664 = v1655 + v316;
            float v665 = v662 - v290.w;
            float v666 = v663 - v290.z;
            float v667 = v308 + v664;
            float v668 = 0.001f * v662;
            float v669 = 0.001f * v663;
            float v674 = mad(0.001f, v664, cb130[2].x);
            float v675 = sqrt(mad(v667, v667, mad(v666, v666, v665 * v665)));
            float v679 = sqrt(mad(v674, v674, mad(v669, v669, v668 * v668)));
            float v682 = saturate(((v675 - v308) - cb128[62].x) * cb128[62].z);
            if ((0.05f + cb130[2].x) >= v679)
            {
                float v686 = v679 - cb130[2].x;
                float v687 = 1.0f / v679;
                float v704 = cb130[2].x + max(min(v686, 0.05f), min(max(v686, 0.05f), cb130[5].x - cb130[2].x));
                v709 = v704 * select(v674 == 0.0f, 0.0f, v674 * v687);
                v710 = v704 * select(v669 == 0.0f, 0.0f, v669 * v687);
                v711 = v704 * select(v668 == 0.0f, 0.0f, v668 * v687);
            }
            else
            {
                v709 = v674;
                v710 = v669;
                v711 = v668;
            }
            float v726 = mad(cb128[73].z, v709, mad(cb128[73].x, v710, cb128[73].y * v711));
            float v739 = -v726;
            float v740 = mad(v739, cb128[73].y, v711);
            float v741 = mad(v739, cb128[73].x, v710);
            float v742 = mad(v739, cb128[73].z, v709);
            float v762 = max(select(0.0f < v726, 1.0f, 0.0f), saturate((1.0f - cb130[2].x) + sqrt(mad(v742, v742, mad(v741, v741, v740 * v740)))));
            float v764 = saturate(cb130[14].x * v661);
            float v766 = cb130[11].w * (cb130[11].z - v764);
            float v772 = cb130[11].z * v764;
            float v784 = select(cb130[11].z > v764, select(v772 == 0.0f, 0.0f, v772 * (1.0f / (v766 + v764))), mad((1.0f - cb130[11].z) * (-1.0f + v764), 1.0f / ((1.000001f - v764) - v766), 1.0f));
            float v813 = (0.0001f * mad(cb130[11].y + -1.0f, saturate(v784), 1.0f)) * mad(cb130[12].y - cb130[12].x, saturate(mad(v675, cb130[14].y, cb130[14].z)), cb130[12].x);
            float v814 = v813 * v727.x;
            float v815 = v813 * v727.y;
            float v816 = v813 * v727.z;
            float v817 = v813 * v731.x;
            float v818 = v813 * v731.y;
            float v819 = v813 * v731.z;
            float v820 = (cb128[162].z * mad(mad(v722.z, v620, v718.z * v563), v762, v735.z)) * v813;
            float v822 = max(max(v814, v815), v816);
            float v823 = (cb128[162].x * mad(mad(v722.x, v620, v718.x * v563), v762, v735.x)) * v813;
            float v824 = (cb128[162].y * mad(mad(v722.y, v620, v718.y * v563), v762, v735.y)) * v813;
            float v825 = cb128[72].x * v822;
            float v859 = v661 * ray_len;
            if (!((cb128[178].x > v682) && (0.0f < v682)))
            {
                v1284 = v818;
                v1285 = v817;
                v1286 = v819;
                v1288_pos = false;
                v1291 = 0.0f;
                v1292 = 0.0f;
                v1293 = 0.0f;
                v1294 = v822;
                v1295 = 0.0f;
                v1296 = 0.0f;
                v1297 = 0.0f;
                v1298 = 0.0f;
            }
            else
            {
                float4 v835 = t2.SampleLevel(s2, float3(mad(cb128[63].x, v663, 0.5f), mad(cb128[63].x, v662, 0.5f), v682), 0.0f);
                if (!((0.0f < v835.w) || ((0.0f < v835.z) || ((0.0f < v835.x) || (0.0f < v835.y)))))
                {
                    v1239 = 0.0f;
                }
                else
                {
                    // All four coverage channels use the same remap.
                    float4 density = cb128[149];
                    float densityRange = density.w - density.z;
                    float v861 = saturate(32.0f * v682);
                    float v862 = v861 * v835.x;
                    float v863 = v861 * v835.y;
                    float v864 = v861 * v835.z;
                    float v865 = v861 * v835.w;
                    float v867 = saturate(mad(v859, cb128[164].x, cb128[164].y));
                    bool v868 = 0.0f < v867;
                    if (!v868)
                    {
                        v902 = 0.0f;
                        v903 = 0.0f;
                    }
                    else
                    {
                        float4 v877 = t0.SampleLevel(s3, float3(mad(cb128[164].z, v663, cb128[126].x), mad(cb128[164].z, v662, cb128[126].y), mad(cb128[164].z, v664, cb128[126].z)), 0.0f);
                        float v891 = mad(cb128[163].z, v864, mad(cb128[163].w, v865, mad(cb128[163].x, v862, cb128[163].y * v863)));
                        float v895 = select(v891 == 0.0f, 0.0f, v891 * (1.0f / ((v862 + v863) + (v864 + v865)))) * v867;
                        v902 = (-0.5f + v877.y) * v895;
                        v903 = (-0.5f + v877.x) * v895;
                    }
                    float v905 = select(v868, v903, 0.0f);
                    float v906 = v905 + v664;
                    float v907 = select(v868, v902, 0.0f) + v662;
                    float v908 = v905 + v663;
                    float4 v929 = t0.SampleLevel(s4, float3(mad(cb128[150].y, v908, cb128[124].x), mad(cb128[150].y, v907, cb128[124].y), mad(cb128[150].y, v906, cb128[124].z)), 0.0f);
                    float4 v932 = t0.SampleLevel(s4, float3(mad(cb128[150].x, v908, cb128[123].x), mad(cb128[150].x, v907, cb128[123].y), mad(cb128[150].x, v906, cb128[123].z)), 0.0f);
                    if (!(v859 < abs(cb128[128].y)))
                    {
                        v951 = 0.5f;
                        v952 = 0.5f;
                    }
                    else
                    {
                        float4 v946 = t0.SampleLevel(s4, float3(mad(cb128[150].z, v908, cb128[125].x), mad(cb128[150].z, v907, cb128[125].y), mad(cb128[150].z, v906, cb128[125].z)), 0.0f);
                        v951 = v946.x;
                        v952 = v946.y;
                    }
                    float v953 = mad(v932.x, 2.0f, -1.0f);
                    float v954 = mad(v929.x, 2.0f, -1.0f);
                    float v955 = mad(v951, 2.0f, -1.0f);
                    float v956 = mad(v932.y, 2.0f, -1.0f);
                    float v957 = mad(v929.y, 2.0f, -1.0f);
                    float v958 = mad(v952, 2.0f, -1.0f);
                    if (!(0.0f < v862))
                    {
                        v1028 = 0.0f;
                    }
                    else
                    {
                        float v995 = saturate(mad(v682, cb128[188].w, cb128[188].z));
                        float v1010 = mad(mad(cb128[190].x, v956, cb128[189].x * v953), mad(cb128[187].x - cb128[186].x, v995, cb128[186].x), mad(cb128[190].y, v957, cb128[189].y * v954) * mad(cb128[187].y - cb128[186].y, v995, cb128[186].y));
                        float v1016 = mad(cb128[190].w - cb128[189].w, v862, cb128[189].w) + mad(mad(cb128[190].z, v958, cb128[189].z * v955), mad(cb128[187].z - cb128[186].z, v995, cb128[186].z), v1010);
                        float v1018 = max(0.0f, (mad(cb128[187].w - cb128[186].w, v995, cb128[186].w) * saturate(cb128[188].x * v862)) * v1016);
                        v1028 = max(0.0f, mad(densityRange, saturate(mad(abs(v862 - v1018), density.y, density.x)), density.z) * v1018);
                    }
                    if (!(0.0f < v863))
                    {
                        v1098 = v1028;
                    }
                    else
                    {
                        float v1065 = saturate(mad(v682, cb128[195].w, cb128[195].z));
                        float v1080 = mad(mad(cb128[197].x, v956, cb128[196].x * v953), mad(cb128[194].x - cb128[193].x, v1065, cb128[193].x), mad(cb128[197].y, v957, cb128[196].y * v954) * mad(cb128[194].y - cb128[193].y, v1065, cb128[193].y));
                        float v1086 = mad(cb128[197].w - cb128[196].w, v863, cb128[196].w) + mad(mad(cb128[197].z, v958, cb128[196].z * v955), mad(cb128[194].z - cb128[193].z, v1065, cb128[193].z), v1080);
                        float v1088 = max(0.0f, (mad(cb128[194].w - cb128[193].w, v1065, cb128[193].w) * saturate(cb128[195].x * v863)) * v1086);
                        v1098 = max(v1028, mad(densityRange, saturate(mad(abs(v863 - v1088), density.y, density.x)), density.z) * v1088);
                    }
                    if (!(0.0f < v864))
                    {
                        v1168 = v1098;
                    }
                    else
                    {
                        float v1135 = saturate(mad(v682, cb128[202].w, cb128[202].z));
                        float v1150 = mad(mad(cb128[204].x, v956, cb128[203].x * v953), mad(cb128[201].x - cb128[200].x, v1135, cb128[200].x), mad(cb128[204].y, v957, cb128[203].y * v954) * mad(cb128[201].y - cb128[200].y, v1135, cb128[200].y));
                        float v1156 = mad(cb128[204].w - cb128[203].w, v864, cb128[203].w) + mad(mad(cb128[204].z, v958, cb128[203].z * v955), mad(cb128[201].z - cb128[200].z, v1135, cb128[200].z), v1150);
                        float v1158 = max(0.0f, (mad(cb128[201].w - cb128[200].w, v1135, cb128[200].w) * saturate(cb128[202].x * v864)) * v1156);
                        v1168 = max(v1098, mad(densityRange, saturate(mad(abs(v864 - v1158), density.y, density.x)), density.z) * v1158);
                    }
                    if (!(0.0f < v865))
                    {
                        v1239 = v1168;
                    }
                    else
                    {
                        float v1205 = saturate(mad(v682, cb128[209].w, cb128[209].z));
                        float v1221 = mad(mad(cb128[211].x, v956, cb128[210].x * v953), mad(cb128[208].x - cb128[207].x, v1205, cb128[207].x), mad(cb128[211].y, v957, cb128[210].y * v954) * mad(cb128[208].y - cb128[207].y, v1205, cb128[207].y));
                        float v1226 = mad(cb128[211].w - cb128[210].w, v865, cb128[210].w) + mad(mad(cb128[211].z, v958, cb128[210].z * v955), mad(cb128[208].z - cb128[207].z, v1205, cb128[207].z), v1221);
                        float v1228 = max(0.0f, (mad(cb128[208].w - cb128[207].w, v1205, cb128[207].w) * saturate(cb128[209].x * v865)) * v1226);
                        v1239 = max(v1168, mad(densityRange, saturate(mad(abs(v865 - v1228), density.y, density.x)), density.z) * v1228);
                    }
                }
                float v1240 = saturate(v1239);
                float v1257 = cb128[53].x * v1240;
                float v1258 = cb128[53].y * v1240;
                float v1259 = cb128[53].z * v1240;
                float v1264 = max(max(v1257, v1258), v1259);
                v1284 = mad(cb128[59].y, v1240, v818);
                v1285 = mad(cb128[59].x, v1240, v817);
                v1286 = mad(cb128[59].z, v1240, v819);
                v1288_pos = (v1264 != 0.0f) && (dot(cb128[59].xyz, cb128[59].xyz) > 0.0f);
                v1291 = v1259;
                v1292 = v1258;
                v1293 = v1257;
                v1294 = v1264 + v822;
                v1295 = cb128[41].z * v1264;
                v1296 = cb128[41].x * v1264;
                v1297 = cb128[41].y * v1264;
                v1298 = v1240;
            }
            if (r_rs128_1756 > v664)
            {
                float v1314 = cb128[123].w * saturate(mad(v661, cb128[164].x, cb128[164].y));
                if (0.0f < v1314)
                {
                    float4 v1329 = t0.SampleLevel(s3, float3(mad(cb128[165].z, v663, cb128[127].x), mad(cb128[165].z, v662, cb128[127].y), mad(cb128[165].z, v664, cb128[127].z)), 0.0f);
                    v1337 = (-0.5f + v1329.x) * v1314;
                    v1338 = (-0.5f + v1329.y) * v1314;
                }
                else
                {
                    v1337 = 0.0f;
                    v1338 = 0.0f;
                }
                float v1341 = v1337 + v664;
                float4 v1365 = t8.SampleLevel(s5, float2(mad(cb128[33].x, v1337 + v663, cb128[34].x), mad(v1338 + v662, -cb128[33].y, 1.0f - cb128[34].y)), 0.0f);
                float v1372 = v1365.x - v1341;
                float v1380 = select(v664 < (v1365.y - cb128[179].x), 0.0f, 1.0f);
                float v1382 = saturate(select(v1372 == 0.0f, 0.0f, v1372 * r_inv_167w)) * v1365.z;
                float v1383 = select(r_rs132_56 < v632, select((v1341 < v1365.y) && (0.0f < v1365.y), 1.0f, 0.0f), v649);
                if (0.0f < v1382)
                {
                    float v1402 = cb128[51].x * v1382;
                    float v1403 = cb128[51].y * v1382;
                    float v1404 = cb128[51].z * v1382;
                    float v1409 = max(max(v1402, v1403), v1404);
                    v1416 = v1383;
                    v1417 = mad(cb128[57].y, v1382, v1284);
                    v1418 = mad(cb128[57].x, v1382, v1285);
                    v1419 = mad(cb128[57].z, v1382, v1286);
                    v1420 = v1404;
                    v1421 = v1380;
                    v1422 = v1403;
                    v1423 = v1402;
                    v1424 = cb128[45].y * v1409;
                    v1425 = cb128[45].x * v1409;
                    v1426 = v1409;
                    v1427 = mad(cb128[39].z, v1409, v1295);
                    v1428 = mad(cb128[39].x, v1409, v1296);
                    v1429 = mad(cb128[39].y, v1409, v1297);
                }
                else
                {
                    v1416 = v1383;
                    v1417 = v1284;
                    v1418 = v1285;
                    v1419 = v1286;
                    v1420 = 0.0f;
                    v1421 = v1380;
                    v1422 = 0.0f;
                    v1423 = 0.0f;
                    v1424 = 0.0f;
                    v1425 = 0.0f;
                    v1426 = 0.0f;
                    v1427 = v1295;
                    v1428 = v1296;
                    v1429 = v1297;
                }
            }
            else
            {
                v1416 = v649;
                v1417 = v1284;
                v1418 = v1285;
                v1419 = v1286;
                v1420 = 0.0f;
                v1421 = 1.0f;
                v1422 = 0.0f;
                v1423 = 0.0f;
                v1424 = 0.0f;
                v1425 = 0.0f;
                v1426 = 0.0f;
                v1427 = v1295;
                v1428 = v1296;
                v1429 = v1297;
            }
            float v1430 = v1426 + v1294;
            float v1431 = mad(cb128[72].y, v1426, v825);
            float v1437 = cb128[32].w * v1426;
            float inv_ext = (0.0f < v1430) ? (1.0f / v1430) : 1.0f;
            float v1443 = select(v1431 == 0.0f, 0.0f, inv_ext * v1431);
            float v1452 = select(v1437 == 0.0f, 0.0f, inv_ext * v1437);
            float v1456 = select(v1425 == 0.0f, 0.0f, inv_ext * v1425);
            float v1460 = select(v1424 == 0.0f, 0.0f, inv_ext * v1424);
            float v1464 = select(v1428 == 0.0f, 0.0f, inv_ext * v1428);
            float v1468 = select(v1429 == 0.0f, 0.0f, inv_ext * v1429);
            float v1472 = select(v1427 == 0.0f, 0.0f, inv_ext * v1427);
            float v1474 = saturate(mad(cb128[31].x, v632, cb128[31].y));
            if (1.0f > v1474)
            {
                if (!(((0.0f < v1460) || (0.0f > v1460)) && ((0.0f < v1456) || (0.0f > v1456))))
                {
                    v1647 = v1417;
                    v1648 = v1418;
                    v1649 = v1419;
                    v1650 = v1420;
                    v1651 = v1422;
                    v1652 = v1423;
                }
                else
                {
                    float v1498 = cb128[30].z * v663;
                    uint v1499 = asuint(cb128[31].z) * 3u;
                    float v1500 = cb128[30].z * v662;
                    float v1502 = cb128[30].w * v664;
                    float v1509 = cb128[32].x * v1452;
                    uint v1511 = ((v1499 << 2u) + 16u) >> 2u;
                    uint v1516 = v1499 + 1u;
                    float v1517 = cb128[31].w;
                    float v1518 = v1517 + -1.0f;
                    float v1520 = cb128[32].y * v1452;
                    float v1527 = cb128[32].z * v1452;
                    uint v1530 = ((v1516 << 2u) + 16u) >> 2u;
                    uint v1535 = v1499 + 2u;
                    uint v1549 = ((v1535 << 2u) + 16u) >> 2u;
                    uint v1554 = v1499 + 3u;
                    uint v1569 = ((v1554 << 2u) + 16u) >> 2u;
                    uint v1574 = v1499 + 4u;
                    uint v1588 = v1499 + 5u;
                    uint v1590 = ((v1574 << 2u) + 16u) >> 2u;
                    uint v1609 = ((v1588 << 2u) + 16u) >> 2u;
                    float4 v1622 = t4.SampleLevel(s4, float3(mad(asfloat(g_code[min(v1511, 69u)]), v1452, mad(v1498, 4.0f, -(v1517 * v1509))), mad(asfloat(g_code[min(v1530, 69u)]), v1452, mad(v1500, 4.0f, -(v1517 * v1520))), mad(asfloat(g_code[min(v1549, 69u)]), v1452, mad(v1502, 4.0f, -(v1517 * v1527)))), 0.0f);
                    float4 v1624 = t4.SampleLevel(s4, float3(mad(asfloat(g_code[min(v1569, 69u)]), v1452, mad(v1498, 4.0f, -(v1518 * v1509))), mad(asfloat(g_code[min(v1590, 69u)]), v1452, mad(v1500, 4.0f, -(v1518 * v1520))), mad(asfloat(g_code[min(v1609, 69u)]), v1452, mad(v1502, 4.0f, -(v1518 * v1527)))), 0.0f);
                    float v1628 = mad(v1517, v1624.x - v1622.x, v1622.x - v1456);
                    float v1632 = saturate(select(v1628 == 0.0f, 0.0f, v1628 * (1.0f / v1460)));
                    float v1633 = v1632 * v1632;
                    float v1634 = mad(-2.0f, v1632, 3.0f);
                    float v1638 = mad(mad(-v1633, v1634, 1.0f), v1474, v1633 * v1634);
                    v1647 = v1638 * v1417;
                    v1648 = v1638 * v1418;
                    v1649 = v1638 * v1419;
                    v1650 = v1638 * v1420;
                    v1651 = v1638 * v1422;
                    v1652 = v1638 * v1423;
                }
            }
            else
            {
                v1647 = v1417;
                v1648 = v1418;
                v1649 = v1419;
                v1650 = v1420;
                v1651 = v1422;
                v1652 = v1423;
            }
            float v1680 = cb129[33].w + mad(cb129[33].z, v1655, mad(cb129[33].y, v1654, cb129[33].x * v1653));
            float v1681 = cb129[34].w + mad(cb129[34].z, v1655, mad(cb129[34].y, v1654, cb129[34].x * v1653));
            float v1682 = cb129[35].w + mad(cb129[35].z, v1655, mad(cb129[35].y, v1654, cb129[35].x * v1653));
            float v1683 = mad(v1680, 2.0f, -1.0f);
            float v1685 = mad(v1681, 2.0f, -1.0f);
            if ((abs(v1685) > 1.0f) || (abs(v1683) > 1.0f))
            {
                v1707 = 1.0f;
                v1708 = 0.0f;
                v1709 = 0.0f;
                v1710 = 0.0f;
            }
            else
            {
                float4 v1695 = t14.SampleLevel(s0, float2(v1680, v1681), 1.0f);
                v1707 = saturate(10.0f * (-0.9f + max(abs(v1683), abs(v1685))));
                v1708 = v1695.x;
                v1709 = v1695.y;
                v1710 = v1695.z;
            }
            float v1725 = cb128[68].y + exp2(-1.442695f * min(v1710, max(0.0f, mad(v1709, v1682, -v1708))));
            float v1729 = saturate(v1725);
            float v1732 = saturate(mad(v632, cb128[185].z, cb128[185].w));
            uint v1733 = asuint(v1732);
            float v1735 = saturate(1.0f - v1725) * v1707;
            float v1736 = mad(cb128[68].z - v1729, v1707, v1729);
            if (asuint(cb129[3].w) == 0u)
            {
                v2595 = 0x3f800000u;
                v2596 = 1.0f;
                v2597 = 0x3f800000u;
                v2598 = v1732;
                v2599 = v1733;
                v2600 = v1733;
            }
            else
            {
                if (cb128[160].z > v660)
                {
                    // Cascaded sun shadow: cascade selection (cb129 rows 0-16, hoisted r_cascade0_on), then PCF taps
                    // on t1 (comparison sampler s7), blending two cascades; the two inner loops walk the filter's taps.
                    bool r_check_cascade_z = asuint(cb129[28].y) != 0u;
                    float v1762 = 0.5f - (cb129[23].z + cb129[23].z);
                    float v1800 = mad(cb129[2].x, v1655, mad(cb129[1].x, v1654, cb129[0].x * v1653));
                    float v1801 = mad(cb129[2].y, v1655, mad(cb129[1].y, v1654, cb129[0].y * v1653));
                    float v1802 = mad(cb129[2].z, v1655, mad(cb129[1].z, v1654, cb129[0].z * v1653));
                    float v1805 = max(1.0f, round(mad(tapSlope, saturate(0.071428575f * (-16.0f + v632)), tapIntercept)));
                    float v1806 = mad(cb129[9].x, v1800, cb129[13].x);
                    float v1808 = mad(cb129[9].y, v1801, cb129[13].y);
                    float v1809 = mad(cb129[9].z, v1802, cb129[13].z);
                    float v1824f = cascade_metric(v1806, v1808, v1809, r_check_cascade_z);
                    uint v1841 = select(v1762 > v1824f, r_cascade0_on, 8u);
                    float v1850 = mad(cb129[10].x, v1800, cb129[14].x);
                    float v1852 = mad(cb129[10].y, v1801, cb129[14].y);
                    float v1853 = mad(cb129[10].z, v1802, cb129[14].z);
                    float v1868f = cascade_metric(v1850, v1852, v1853, r_check_cascade_z);
                    uint v1880 = select(v1762 > v1868f, 2u | v1841, v1841);
                    float v1881 = mad(cb129[11].x, v1800, cb129[15].x);
                    float v1883 = mad(cb129[11].y, v1801, cb129[15].y);
                    float v1884 = mad(cb129[11].z, v1802, cb129[15].z);
                    float v1899f = cascade_metric(v1881, v1883, v1884, r_check_cascade_z);
                    uint v1911 = select(v1762 > v1899f, 4u | v1880, v1880);
                    float v1912 = mad(cb129[12].y, v1801, cb129[16].y);
                    float v1913 = mad(cb129[12].x, v1800, cb129[16].x);
                    float v1915 = mad(cb129[12].z, v1802, cb129[16].z);
                    float v1930f = cascade_metric(v1913, v1912, v1915, r_check_cascade_z);
                    uint v1931 = firstbitlow(v1911);
                    bool v1932 = 1u == v1931;
                    bool v1933 = 2u == v1931;
                    bool v1934 = 3u == v1931;
                    float v1942 = select(v1933, v1884, select(v1932, v1853, v1809));
                    float v1944f = select(v1934, v1913, select(v1933, v1881, select(v1932, v1850, v1806)));
                    float v1945 = select(v1934, v1915, v1942);
                    float v1948 = 0.5f + v1944f;
                    float v1949 = 0.25f * ((0.5f + ((float)asint(v1931))) + select(v1934, v1912, select(v1933, v1883, select(v1932, v1852, v1808))));
                    if (1.0f < v1805)
                    {
                        float v1961 = v659 + v632;
                        float v1965 = 1.0f / v1805;
                        float v1968 = v632 * v154;
                        float v1970 = v632 * v155;
                        float v1978 = v632 * v156;
                        float v1971 = v1961 * v154;
                        float v1972 = v1961 * v155;
                        float v1977 = v1961 * v156;
                        float v1979 = v452 * v1965;
                        float v1992 = mad(cb129[2].x, v1978, mad(cb129[1].x, v1970, cb129[0].x * v1968));
                        float v1993 = mad(cb129[2].y, v1978, mad(cb129[1].y, v1970, cb129[0].y * v1968));
                        float v1996 = mad(cb129[2].z, v1978, mad(cb129[1].z, v1970, cb129[0].z * v1968));
                        float v1999 = mad(cb129[2].y, v1977, mad(cb129[1].y, v1972, cb129[0].y * v1971)) - v1993;
                        float v2001 = mad(cb129[2].x, v1977, mad(cb129[1].x, v1972, cb129[0].x * v1971)) - v1992;
                        float v2002 = mad(cb129[2].z, v1977, mad(cb129[1].z, v1972, cb129[0].z * v1971)) - v1996;
                        float v2004 = (-1.0f + v452) + v1805;
                        float v2005 = mad(v1979, v1999, v1993);
                        float v2007 = mad(v1979, v2001, v1992);
                        float v2008 = v2004 * v1965;
                        float v2009 = mad(v1979, v2002, v1996);
                        float v2011 = mad(cb129[9].x, v2007, cb129[13].x);
                        float v2013 = mad(cb129[9].y, v2005, cb129[13].y);
                        float v2018 = mad(cb129[9].z, v2009, cb129[13].z);
                        float v2014 = mad(v2008, v2001, v1992);
                        float v2015 = mad(v2008, v1999, v1993);
                        float v2016 = mad(v2008, v2002, v1996);
                        float v2031 = cascade_metric(v2011, v2013, v2018, r_check_cascade_z);
                        uint v2043 = select(v1762 > v2031, r_cascade0_on, 8u);
                        float v2052 = mad(cb129[10].x, v2007, cb129[14].x);
                        float v2053 = mad(cb129[10].y, v2005, cb129[14].y);
                        float v2054 = mad(cb129[10].z, v2009, cb129[14].z);
                        float v2067 = cascade_metric(v2052, v2053, v2054, r_check_cascade_z);
                        uint v2078 = select(v1762 > v2067, 2u | v2043, v2043);
                        float v2079 = mad(cb129[11].x, v2007, cb129[15].x);
                        float v2080 = mad(cb129[11].y, v2005, cb129[15].y);
                        float v2081 = mad(cb129[11].z, v2009, cb129[15].z);
                        float v2094 = cascade_metric(v2079, v2080, v2081, r_check_cascade_z);
                        uint v2105 = select(v1762 > v2094, 4u | v2078, v2078);
                        float v2106 = mad(cb129[12].x, v2007, cb129[16].x);
                        float v2107 = mad(cb129[12].y, v2005, cb129[16].y);
                        float v2108 = mad(cb129[12].z, v2009, cb129[16].z);
                        float v2121 = cascade_metric(v2106, v2107, v2108, r_check_cascade_z);
                        uint v2122 = firstbitlow(v2105);
                        bool v2127 = 1u == v2122;
                        bool v2128 = 2u == v2122;
                        bool v2129 = 3u == v2122;
                        float v2140 = mad(cb129[9].x, v2014, cb129[13].x);
                        float v2141 = mad(cb129[9].y, v2015, cb129[13].y);
                        float v2142 = (0.5f + ((float)asint(v2122))) + select(v2129, v2107, select(v2128, v2080, select(v2127, v2053, v2013)));
                        float v2143 = select(v2129, v2108, select(v2128, v2081, select(v2127, v2054, v2018)));
                        float v2144 = mad(cb129[9].z, v2016, cb129[13].z);
                        float v2145 = 0.5f + select(v2129, v2106, select(v2128, v2079, select(v2127, v2052, v2011)));
                        float v2149 = 0.25f * v2142;
                        float v2159 = cascade_metric(v2140, v2141, v2144, r_check_cascade_z);
                        uint v2171 = select(v1762 > v2159, r_cascade0_on, 8u);
                        float v2180 = mad(cb129[10].x, v2014, cb129[14].x);
                        float v2181 = mad(cb129[10].y, v2015, cb129[14].y);
                        float v2182 = mad(cb129[10].z, v2016, cb129[14].z);
                        float v2195 = cascade_metric(v2180, v2181, v2182, r_check_cascade_z);
                        uint v2206 = select(v1762 > v2195, 2u | v2171, v2171);
                        float v2207 = mad(cb129[11].x, v2014, cb129[15].x);
                        float v2208 = mad(cb129[11].y, v2015, cb129[15].y);
                        float v2209 = mad(cb129[11].z, v2016, cb129[15].z);
                        float v2222 = cascade_metric(v2207, v2208, v2209, r_check_cascade_z);
                        uint v2236 = firstbitlow(select(v1762 > v2222, 4u | v2206, v2206));
                        bool v2237 = 1u == v2236;
                        bool v2238 = 2u == v2236;
                        bool v2239 = 3u == v2236;
                        float v2252 = select(v2239, mad(cb129[12].x, v2014, cb129[16].x), select(v2238, v2207, select(v2237, v2180, v2140)));
                        float v2253 = (0.5f + ((float)asint(v2236))) + select(v2239, mad(cb129[12].y, v2015, cb129[16].y), select(v2238, v2208, select(v2237, v2181, v2141)));
                        float v2254 = select(v2239, mad(cb129[12].z, v2016, cb129[16].z), select(v2238, v2209, select(v2237, v2182, v2144)));
                        float v2255 = 0.5f + v2252;
                        float v2256 = 0.25f * v2253;
                        bool v2257 = (0.0f > v2143) || (1.0f < v2143);
                        if ((abs(select(v2257, v2252, select(v2129, v2121, select(v2128, v2094, select(v2127, v2067, v2031))))) <= 0.5f) && !v2257)
                        {
                            // Both cascade paths need the same PCF endpoints. Start them
                            // alongside the depth sample and still sum the far tap last.
                            float v2287 = t1.SampleCmpLevelZero(s7, float2(v2145, v2149), v2143);
                            float farTap = t1.SampleCmpLevelZero(s7, float2(v2255, v2256), v2254);
                            float4 v2270 = t5.SampleLevel(s6, float2(v1948, v1949), 0.0f);
                            if (v2270.x < v1945)
                            {
                                float4 v2275 = t3.SampleLevel(s0, float2(v1948, v1949), 0.0f);
                                v2280 = v2275.x;
                                v2281 = v2275.y;
                                v2282 = v2275.z;
                            }
                            else
                            {
                                v2280 = 1.0f;
                                v2281 = 1.0f;
                                v2282 = 1.0f;
                            }
                            float v2283 = -1.0f + v1805;
                            bool v2284 = 1.0f < v2283;
                            float v2294 = v2284 ? (1.0f / v2283) : 0.0f;
                            if (v2122 == v2236)
                            {
                                if (v2284)
                                {
                                    float d_u = v2255 - v2145;
                                    float d_v = 0.25f * (v2253 - v2142);
                                    float d_z = v2254 - v2143;
                                    v2296 = 0u;
                                    v2297 = 1.0f;
                                    v2298 = v2287;
                                    [loop] for (;;)
                                    {
                                        float v2305 = v2297 * v2294;
                                        float v2306 = 1.0f + v2297;
                                        float v2313 = t1.SampleCmpLevelZero(s7, float2(mad(v2305, d_u, v2145), mad(d_v, v2305, v2149)), mad(v2305, d_z, v2143));
                                        v2315 = v2313 + v2298;
                                        if (v2306 >= v2283)
                                        {
                                            break;
                                        }
                                        else
                                        {
                                            uint v2318 = v2296 + 1u;
                                            if (v2318 < 4096u)
                                            {
                                                v2296 = v2318;
                                                v2297 = v2306;
                                                v2298 = v2315;
                                                continue;
                                            }
                                            else
                                            {
                                                return;
                                            }
                                        }
                                    }
                                    v2495 = v2315;
                                }
                                else
                                {
                                    v2495 = v2287;
                                }
                                v2494 = asuint(farTap + v2495);
                                v2496 = v1945;
                            }
                            else
                            {
                                if (v2284)
                                {
                                    float v2351 = (v2004 - v452) * v1965;
                                    float step_dx = v2001 * v2351;
                                    float step_dy = v1999 * v2351;
                                    float step_dz = v2002 * v2351;
                                    v2343 = 0u;
                                    v2344 = v2287;
                                    v2345 = 1.0f;
                                    [loop] for (;;)
                                    {
                                        float v2354 = v2345 * v2294;
                                        float v2359 = mad(v2354, step_dx, v2007);
                                        float v2360 = mad(v2354, step_dy, v2005);
                                        float v2361 = mad(v2354, step_dz, v2009);
                                        float v2363 = mad(cb129[9].x, v2359, cb129[13].x);
                                        float v2365 = mad(cb129[9].y, v2360, cb129[13].y);
                                        float v2367 = mad(cb129[9].z, v2361, cb129[13].z);
                                        float v2380 = cascade_metric(v2363, v2365, v2367, r_check_cascade_z);
                                        uint v2392 = select(v1762 > v2380, r_cascade0_on, 8u);
                                        float v2401 = mad(cb129[10].x, v2359, cb129[14].x);
                                        float v2402 = mad(cb129[10].y, v2360, cb129[14].y);
                                        float v2403 = mad(cb129[10].z, v2361, cb129[14].z);
                                        float v2416 = cascade_metric(v2401, v2402, v2403, r_check_cascade_z);
                                        uint v2427 = select(v1762 > v2416, 2u | v2392, v2392);
                                        float v2428 = mad(cb129[11].x, v2359, cb129[15].x);
                                        float v2429 = mad(cb129[11].y, v2360, cb129[15].y);
                                        float v2430 = mad(cb129[11].z, v2361, cb129[15].z);
                                        float v2443 = cascade_metric(v2428, v2429, v2430, r_check_cascade_z);
                                        float v2455 = 1.0f + v2345;
                                        uint v2456 = firstbitlow(select(v1762 > v2443, 4u | v2427, v2427));
                                        bool v2457 = 1u == v2456;
                                        bool v2458 = 2u == v2456;
                                        bool v2459 = 3u == v2456;
                                        v2477 = t1.SampleCmpLevelZero(s7, float2(0.5f + select(v2459, mad(cb129[12].x, v2359, cb129[16].x), select(v2458, v2428, select(v2457, v2401, v2363))), 0.25f * ((0.5f + ((float)asint(v2456))) + select(v2459, mad(cb129[12].y, v2360, cb129[16].y), select(v2458, v2429, select(v2457, v2402, v2365))))), select(v2459, mad(cb129[12].z, v2361, cb129[16].z), select(v2458, v2430, select(v2457, v2403, v2367))));
                                        v2479 = v2477 + v2344;
                                        if (v2455 >= v2283)
                                        {
                                            break;
                                        }
                                        else
                                        {
                                            uint v2482 = v2343 + 1u;
                                            if (v2482 < 4096u)
                                            {
                                                v2343 = v2482;
                                                v2344 = v2479;
                                                v2345 = v2455;
                                                continue;
                                            }
                                            else
                                            {
                                                return;
                                            }
                                        }
                                    }
                                    v2486 = v2479;
                                    v2487 = v2477;
                                }
                                else
                                {
                                    v2486 = v2287;
                                    v2487 = v1945;
                                }
                                v2494 = asuint(farTap + v2486);
                                v2495 = v2486;
                                v2496 = v2487;
                            }
                            float v2498 = asfloat(v2494) * v1965;
                            v2587 = asuint(v2498 * v2280);
                            v2588 = v2498 * v2281;
                            v2589 = asuint(v2498 * v2282);
                            v2590 = v2588;
                            v2591 = v2587;
                            v2592 = v2589;
                        }
                        else
                        {
                            v2587 = 0x3f800000u;
                            v2588 = 1.0f;
                            v2589 = 0x3f800000u;
                            v2590 = 1.0f;
                            v2591 = 0x3f800000u;
                            v2592 = 0x3f800000u;
                        }
                    }
                    else
                    {
                        bool v2528 = (1.0f < v1945) || (0.0f > v1945);
                        if ((abs(select(v2528, v1824f, select(v1934, v1930f, select(v1933, v1899f, select(v1932, v1868f, v1824f))))) <= 0.5f) && !v2528)
                        {
                            float4 v2542 = t16.SampleLevel(s6, float2(v1948, v1949), 0.0f);
                            if (v1945 <= v2542.y)
                            {
                                float4 v2548 = t5.SampleLevel(s6, float2(v1948, v1949), 0.0f);
                                if (v2548.x < v1945)
                                {
                                    float4 v2553 = t3.SampleLevel(s0, float2(v1948, v1949), 0.0f);
                                    v2560 = asuint(v2553.x);
                                    v2561 = v2553.y;
                                    v2562 = asuint(v2553.z);
                                }
                                else
                                {
                                    v2560 = 0x3f800000u;
                                    v2561 = 1.0f;
                                    v2562 = 0x3f800000u;
                                }
                                if (v1945 >= v2542.x)
                                {
                                    float v2568 = t1.SampleCmpLevelZero(s7, float2(v1948, v1949), v1945);
                                    v2578 = asuint(v2568 * asfloat(v2560));
                                    v2579 = v2568 * v2561;
                                    v2580 = asuint(v2568 * asfloat(v2562));
                                }
                                else
                                {
                                    v2578 = v2560;
                                    v2579 = v2561;
                                    v2580 = v2562;
                                }
                                v2582 = v2578;
                                v2583 = v2579;
                                v2584 = v2580;
                            }
                            else
                            {
                                v2582 = 0u;
                                v2583 = 0.0f;
                                v2584 = 0u;
                            }
                            v2587 = v2582;
                            v2588 = v2583;
                            v2589 = v2584;
                            v2590 = v2583;
                            v2591 = v2582;
                            v2592 = v2584;
                        }
                        else
                        {
                            v2587 = 0x3f800000u;
                            v2588 = 1.0f;
                            v2589 = 0x3f800000u;
                            v2590 = 1.0f;
                            v2591 = 0x3f800000u;
                            v2592 = 0x3f800000u;
                        }
                    }
                }
                else
                {
                    v2587 = 0x3f800000u;
                    v2588 = 1.0f;
                    v2589 = 0x3f800000u;
                    v2590 = 1.0f;
                    v2591 = 0x3f800000u;
                    v2592 = 0x3f800000u;
                }
                v2595 = v2587;
                v2596 = v2588;
                v2597 = v2589;
                v2598 = v2590;
                v2599 = v2591;
                v2600 = v2592;
            }
            bool v2602 = v664 == 0.0f;
            float v2612 = r_rs130.z;
            float v2621 = mad(r_rs129_1996.z, v1653, r_rs129_1996.x);
            float v2622 = mad(r_rs129_1996.z, v1654, r_rs129_1996.y);
            float4 v2623 = t9.SampleLevel(s0, float3(v2621, v2622, 0.0f), 0.0f);
            float4 v2627 = t11.SampleLevel(s0, float3(v2621, v2622, 0.0f), 0.0f);
            // Avoid sqrt(negative) -> NaN UV when the march sample lies below world Z = 0.
            float4 v2639 = t21.SampleLevel(s0, sqrt(sqrt(max(0.0f, 0.000125f * v664))), 0.0f);
            float v2655 = saturate(cb128[134].w * v664);
            float v2666 = mad(v2612 * (0.88622755f * (v2623.y - v2627.y)), v2655, v2612 * (0.88622755f * v2627.y));
            float v2671 = mad(v2612 * (0.88622755f * (v2623.x - v2627.x)), v2655, v2612 * (0.88622755f * v2627.x));
            float v2676 = mad(v2612 * (0.88622755f * (v2623.z - v2627.z)), v2655, v2612 * (0.88622755f * v2627.z));
            float v2683 = cb128[69].x * v2639.x;
            float v2686 = cb128[69].y * v2639.y;
            float v2687 = cb128[69].z * v2639.z;
            float v2688 = mad(cb128[160].w, asfloat(v2600) - v1732, v1732);
            float v2689 = mad(cb128[160].w, v2598 - v1732, v1732);
            float v2691 = mad(cb128[160].w, asfloat(v2599) - v1732, v1732);
            float v2692 = r_rs131_144.w * v2686;
            float v2693 = r_rs131_144.w * v2683;
            float v2696 = select(r_rs129_1024.x == 0.0f, 0.0f, r_rs129_1024.x * log2(mad(r_rs129_1024.y, v660, 1.0f)));
            float v2697 = sqrt(mad(v2676, v2676, mad(v2671, v2671, v2666 * v2666)));
            float v2698 = r_rs131_144.w * v2687;
            if (1.0f > v2696)
            {
                float v2704 = r_rs130.x;
                float v2716 = saturate(19.999996f * (-0.95f + v2696));
                float4 v2717 = t17.SampleLevel(s0, float3(v130, v127, max(0.0f, v2696 - r_inv_rs129_1012)), 0.0f);
                float v2724 = max(0.0f, 0.88622755f * v2717.z);
                float v2725 = max(0.0f, 0.88622755f * v2717.y);
                float v2726 = max(0.0f, 0.88622755f * v2717.x);
                float v2727 = -v2704;
                v2741 = mad(mad(v2727, v2725, v2666), v2716, v2704 * v2725);
                v2742 = mad(mad(v2727, v2724, v2676), v2716, v2704 * v2724);
                v2743 = mad(mad(v2727, v2726, v2671), v2716, v2704 * v2726);
            }
            else
            {
                v2741 = v2666;
                v2742 = v2676;
                v2743 = v2671;
            }
            bool v2744 = 0.0f < v1298;
            float v2747 = cb128[161].z * v1421;
            float v2748 = v2747 * v2743;
            float v2749 = v2747 * v2741;
            float v2750 = v2747 * v2742;
            if (v2744)
            {
                float4 v2762 = t23.SampleLevel(s2, float3(mad(cb128[63].x, v663, 0.5f), mad(cb128[63].x, v662, 0.5f), v682), 0.0f);
                v2770 = v2612 * v2762.z;
                v2771 = v2612 * v2762.y;
                v2772 = v2612 * v2762.x;
            }
            else
            {
                v2770 = 0.0f;
                v2771 = 0.0f;
                v2772 = 0.0f;
            }
            float v2783 = saturate(mad(cb128[148].z, max(max(v1652, v1651), v1650), -1.0f) * -2.0f) * v1443;
            float v2787 = mad(-v2783, v2783, 1.0f);
            float v2795 = 0.07957747f * select(v2787 == 0.0f, 0.0f, v2787 * hg_inv_pow15(mad(v567, v2783, mad(v2783, v2783, 1.0f))));
            if (0.0f < v1464)
            {
                float4 v2800 = t7.SampleLevel(s0, float2(0.3125f * v1468, v613), 0.0f);
                v2808 = v2800.z * v1464;
                v2809 = v2800.y * v1464;
                v2810 = v2800.x * v1464;
            }
            else
            {
                v2808 = 0.0f;
                v2809 = 0.0f;
                v2810 = 0.0f;
            }
            bool v2811 = 0.0f < v1472;
            float v2813 = saturate(1.25f * v682);
            float v2818 = select(v2811, mad(v623 * v1472, v2813, v2810), v2810);
            float v2820 = select(v2811, mad(v624 * v1472, v2813, v2809), v2809);
            float v2822 = select(v2811, mad(v625 * v1472, v2813, v2808), v2808);
            float v2827 = saturate((v1736 + -0.5f) * 2.0f);
            float v2828 = v1421 * v617;
            float v2832 = v2827 * v2818;
            float v2837 = v2827 * v2820;
            float v2838 = v2827 * v2822;
            float v2841 = (r_rs131_240 * ((v2691 * v1736) * v2683)) * (v2832 + v2795);
            float v2842 = (r_rs131_240 * ((v2689 * v1736) * v2686)) * (v2837 + v2795);
            float v2851 = r_rs131_144.x * ((v2828 * v2691) * v2697);
            float v2852 = mad(0.5f, 1.0f - v1736, v1736);
            float v2853 = r_rs131_144.y * ((v2828 * v2689) * v2697);
            float v2854 = r_rs131_144.z * ((v2828 * v2688) * v2697);
            float v2855 = (r_rs131_240 * ((v2688 * v1736) * v2687)) * (v2838 + v2795);
            // Collapse v1729/v1735/v1736/v2688..2691/v820/823/824 before the light march to cut live VGPRs.
            float v3289 = saturate(1.1111112f * ((-0.1f + v1729) + v1735));
            float v3462 = saturate(1.3333334f * (-0.25f + v1736));
            float v3473 = (v824 * v2689) * v3462;
            float v3485 = (v823 * v2691) * v3462;
            float v3488 = (v820 * v2688) * v3462;
            if (v2744)
            {
                // Light march toward the light: max(4, 8 * saturate(1 - 0.0002 t) * sqrt(max transmittance)) steps
                // at 500 * ((i + 0.5) / n)^2, through the same coverage map and profiles as the view march.
                uint v2869 = asuint((int)max(4.0f, (8.0f * saturate(mad(-0.0002f, v660, 1.0f))) * sqrt(max(max(v644, v645), v646))));
                float r_inv_lm_n = 1.0f / ((float)asint(v2869));
                // All four profiles use the same remap at every light step.
                float4 density = cb128[149];
                float densityRange = density.w - density.z;
                v2887 = 0u;
                v2888 = 1.0f;
                v2889 = 1.0f;
                v2890 = 1.0f;
                v2891 = 0.0f;
                [loop] for (;;)
                {
                    float v2898 = (0.5f + ((float)asint(v2887))) * r_inv_lm_n;
                    float v2900 = 500.0f * (v2898 * v2898);
                    float v2901 = mad(cb128[74].y, v2900, v662);
                    float v2902 = mad(cb128[74].x, v2900, v663);
                    float v2903 = v2901 - v290.w;
                    float v2904 = v2902 - v290.z;
                    float v2906 = mad(cb128[74].z, v2900, v664);
                    float v2908 = v308 + v2906;
                    float v2914 = saturate(((sqrt(mad(v2908, v2908, mad(v2904, v2904, v2903 * v2903))) - v308) - cb128[62].x) * cb128[62].z);
                    bool lm_active = false;
                    if ((1.0f > v2914) && (0.0f < v2914))
                    {
                        float4 v2926 = t2.SampleLevel(s2, float3(mad(cb128[63].x, v2902, 0.5f), mad(cb128[63].x, v2901, 0.5f), v2914), 0.0f);
                        if ((0.0f < v2926.w) || ((0.0f < v2926.z) || ((0.0f < v2926.x) || (0.0f < v2926.y))))
                        {
                            float4 v2959 = t0.SampleLevel(s4, float3(mad(cb128[150].x, v2902, cb128[123].x), mad(cb128[150].x, v2901, cb128[123].y), mad(cb128[150].x, v2906, cb128[123].z)), 2.0f);
                            float4 v2962 = t0.SampleLevel(s4, float3(mad(cb128[150].y, v2902, cb128[124].x), mad(cb128[150].y, v2901, cb128[124].y), mad(cb128[150].y, v2906, cb128[124].z)), 2.0f);
                            float v2966 = saturate(32.0f * v2914);
                            float v2967 = v2966 * v2926.x;
                            float v2968 = v2966 * v2926.y;
                            float v2969 = v2966 * v2926.z;
                            float v2970 = v2966 * v2926.w;
                            float v2971 = mad(v2959.x, 2.0f, -1.0f);
                            float v2972 = mad(v2959.y, 2.0f, -1.0f);
                            float v2973 = mad(v2962.y, 2.0f, -1.0f);
                            float v2974 = mad(v2962.x, 2.0f, -1.0f);
                            if (!(0.0f < v2967))
                            {
                                v3036 = 0.0f;
                            }
                            else
                            {
                                float v3009 = saturate(mad(v2914, cb128[188].w, cb128[188].z));
                                float v3019 = mad(mad(cb128[190].y, v2973, cb128[189].y * v2974), mad(cb128[187].y - cb128[186].y, v3009, cb128[186].y), mad(cb128[190].w - cb128[189].w, v2967, cb128[189].w));
                                float v3023 = (mad(cb128[187].w - cb128[186].w, v3009, cb128[186].w) * saturate(cb128[188].x * v2967)) * mad(mad(cb128[190].x, v2972, cb128[189].x * v2971), mad(cb128[187].x - cb128[186].x, v3009, cb128[186].x), v3019);
                                float v3024 = max(0.0f, v3023);
                                v3036 = max(0.0f, mad(densityRange, saturate(mad(abs(mad(-v3024, cb128[192].x, v2967)), density.y, density.x)), density.z) * (cb128[192].x * v3024));
                            }
                            if (!(0.0f < v2968))
                            {
                                v3098 = v3036;
                            }
                            else
                            {
                                float v3071 = saturate(mad(v2914, cb128[195].w, cb128[195].z));
                                float v3081 = mad(mad(cb128[197].y, v2973, cb128[196].y * v2974), mad(cb128[194].y - cb128[193].y, v3071, cb128[193].y), mad(cb128[197].w - cb128[196].w, v2968, cb128[196].w));
                                float v3085 = (mad(cb128[194].w - cb128[193].w, v3071, cb128[193].w) * saturate(cb128[195].x * v2968)) * mad(mad(cb128[197].x, v2972, cb128[196].x * v2971), mad(cb128[194].x - cb128[193].x, v3071, cb128[193].x), v3081);
                                float v3086 = max(0.0f, v3085);
                                v3098 = max(v3036, mad(densityRange, saturate(mad(abs(mad(-v3086, cb128[199].x, v2968)), density.y, density.x)), density.z) * (cb128[199].x * v3086));
                            }
                            if (!(0.0f < v2969))
                            {
                                v3160 = v3098;
                            }
                            else
                            {
                                float v3133 = saturate(mad(v2914, cb128[202].w, cb128[202].z));
                                float v3143 = mad(mad(cb128[204].y, v2973, cb128[203].y * v2974), mad(cb128[201].y - cb128[200].y, v3133, cb128[200].y), mad(cb128[204].w - cb128[203].w, v2969, cb128[203].w));
                                float v3147 = (mad(cb128[201].w - cb128[200].w, v3133, cb128[200].w) * saturate(cb128[202].x * v2969)) * mad(mad(cb128[204].x, v2972, cb128[203].x * v2971), mad(cb128[201].x - cb128[200].x, v3133, cb128[200].x), v3143);
                                float v3148 = max(0.0f, v3147);
                                v3160 = max(v3098, mad(densityRange, saturate(mad(abs(mad(-v3148, cb128[206].x, v2969)), density.y, density.x)), density.z) * (cb128[206].x * v3148));
                            }
                            if (!(0.0f < v2970))
                            {
                                v3223 = v3160;
                            }
                            else
                            {
                                float v3196 = saturate(mad(v2914, cb128[209].w, cb128[209].z));
                                float v3206 = mad(mad(cb128[211].y, v2973, cb128[210].y * v2974), mad(cb128[208].y - cb128[207].y, v3196, cb128[207].y), mad(cb128[211].w - cb128[210].w, v2970, cb128[210].w));
                                float v3209 = (mad(cb128[208].w - cb128[207].w, v3196, cb128[207].w) * saturate(cb128[209].x * v2970)) * mad(mad(cb128[211].x, v2972, cb128[210].x * v2971), mad(cb128[208].x - cb128[207].x, v3196, cb128[207].x), v3206);
                                float v3210 = max(0.0f, v3209);
                                v3223 = max(v3160, mad(densityRange, saturate(mad(abs(mad(-v3210, cb128[213].x, v2970)), density.y, density.x)), density.z) * (cb128[213].x * v3210));
                            }
                            float v3224 = saturate(v3223);
                            if (0.0f < v3224)
                            {
                                v3234 = cb128[59].z * v3224;
                                v3235 = cb128[59].y * v3224;
                                v3236 = cb128[59].x * v3224;
                                lm_active = true;
                            }
                        }
                    }
                    float v3254 = v2888;
                    float v3250 = v2889;
                    float v3247 = v2890;
                    if (lm_active)
                    {
                        float v3238 = -1.442695f * (v2900 - v2891);
                        v3247 = select(v2890 == 0.0f, 0.0f, exp2(v3238 * v3236) * v2890);
                        v3250 = select(v2889 == 0.0f, 0.0f, exp2(v3238 * v3235) * v2889);
                        v3254 = select(v2888 == 0.0f, 0.0f, exp2(v3238 * v3234) * v2888);
                    }
                    if ((0.0f == v3254) || ((0.0f == v3250) || (0.0f == v3247)))
                    {
                        v3268 = v3254;
                        v3269 = v3250;
                        v3270 = v3247;
                        break;
                    }
                    else
                    {
                        uint v3260 = v2887 + 1u;
                        if (asint(v3260) >= asint(v2869))
                        {
                            v3268 = v3254;
                            v3269 = v3250;
                            v3270 = v3247;
                            break;
                        }
                        else
                        {
                            if (v3260 < 4096u)
                            {
                                v2887 = v3260;
                                v2888 = v3254;
                                v2889 = v3250;
                                v2890 = v3247;
                                v2891 = v2900;
                                continue;
                            }
                            else
                            {
                                return;
                            }
                        }
                    }
                }
                float v3272 = -0.01f + v3270;
                float v3273 = -0.01f + v3269;
                float v3274 = -0.01f + v3268;
                float v3277 = saturate(1.010101f * v3272);
                float v3281 = saturate(1.010101f * v3274);
                float v3285 = saturate(1.010101f * v3273);
                float v3291 = max(max(v1293, v1292), v1291);
                float v3295 = asfloat(v2595);
                float v3311 = asfloat(v2597);
                float v3314 = abs(cb128[69].w);
                float v3315 = mad(v3314, mad(v3289, v3295, -1.0f), 1.0f);
                float v3316 = mad(v3314, mad(v3289, v2596, -1.0f), 1.0f);
                float v3319 = mad(v3314, mad(v3289, v3311, -1.0f), 1.0f);
                float v3337 = saturate(mad(v3291, cb128[130].z, cb128[131].z));
                float v3341 = mad(0.31830987f, saturate(mad(v3291, cb128[130].y, cb128[131].y)), saturate(mad(v3291, cb128[130].x, cb128[131].x)) * v621);
                v3359 = mad(v3337 * v2772, mad(0.75f, mad(-v3315, v3277, 1.0f), v3315 * v3277), mad((v2693 * v3277) * (v3341 + v2832), v3289 * v3295, mad(0.5f, saturate(mad(v3272, -1.010101f, 1.0f)), v3277) * v2851));
                v3358 = mad(v3337 * v2771, mad(0.75f, mad(-v3316, v3285, 1.0f), v3316 * v3285), mad((v2692 * v3285) * (v3341 + v2837), v3289 * v2596, mad(0.5f, saturate(mad(v3273, -1.010101f, 1.0f)), v3285) * v2853));
                v3357 = mad(v3337 * v2770, mad(0.75f, mad(-v3319, v3281, 1.0f), v3319 * v3281), mad((v2698 * v3281) * (v3341 + v2838), v3289 * v3311, mad(0.5f, saturate(mad(v3274, -1.010101f, 1.0f)), v3281) * v2854));
            }
            else
            {
                v3357 = 0.0f;
                v3358 = 0.0f;
                v3359 = 0.0f;
            }
            float4 v3393 = t15.SampleLevel(s5, float2(mad(cb128[139].z, v663, cb128[139].x), mad(cb128[139].w, v662, cb128[139].y)), max(0.0f, cb128[148].w + (1.0f + log2(select(v2602, 0.0f, v664 * r_inv_138z)))));
            float v3416 = mad(cb128[140].w - cb128[140].z, saturate(mad(v859, cb128[140].x, cb128[140].y)), cb128[140].z);
            float v3420 = exp2(select(cb128[137].w == 0.0f, 0.0f, cb128[137].w * log2(saturate(1.0f - mad(cb128[137].z, v664, cb128[137].y)))));
            float v3421 = mad(cb128[136].x, v3393.x, cb128[180].y);
            float v3422 = mad(cb128[136].y, v3393.y, cb128[180].z);
            float v3423 = mad(cb128[136].z, v3393.z, cb128[180].w);
            float v3433 = select(v3421 == 0.0f, 0.0f, v3420 * v3421) * v3416;
            float v3434 = select(v3422 == 0.0f, 0.0f, v3420 * v3422) * v3416;
            float v3435 = select(v3423 == 0.0f, 0.0f, v3420 * v3423) * v3416;
            if (cb128[141].z == -1.0f)
            {
                v3455 = 1.0f;
            }
            else
            {
                float v3437 = v662 - cb128[141].y;
                float v3438 = v663 - cb128[141].x;
                float v3445 = mad(cb128[141].z, sqrt(mad(v3438, v3438, v3437 * v3437)), -cb128[141].w);
                float v3449 = saturate(select(v3445 == 0.0f, 0.0f, v3445 * r_inv_141w));
                v3455 = mad(v3449 * v3449, mad(-2.0f, v3449, 3.0f), 0.0001f);
            }
            float v3457 = v3434 * v3455;
            float v3458 = v3433 * v3455;
            float v3459 = v3435 * v3455;
            float v2751 = cb128[162].w * v2748;
            float v2752 = cb128[162].w * v2749;
            float v2753 = cb128[162].w * v2750;
            float v2856 = v2851 * v2852;
            float v2857 = v2853 * v2852;
            float v2858 = v2854 * v2852;
            v3515 = v659 + v632;
            float v3522 = mad(max(min(v3485, 0.0f), min(max(v3485, 0.0f), r_rs128_1224)) * v1421, 1.0f, mad(mad(mad(1.0f, v3458, v2841), v1421, v2748 + v2856), v1652, mad(mad(v3458 * v1421, 1.0f, v2751), v814, v3359 * v1293)));
            float v3523 = mad(max(min(v3473, 0.0f), min(max(v3473, 0.0f), r_rs128_1224)) * v1421, 1.0f, mad(mad(mad(1.0f, v3457, v2842), v1421, v2749 + v2857), v1651, mad(mad(v3457 * v1421, 1.0f, v2752), v815, v3358 * v1292)));
            float v3524 = mad(max(min(v3488, 0.0f), min(max(v3488, 0.0f), r_rs128_1224)) * v1421, 1.0f, mad(mad(mad(1.0f, v3459, v2855), v1421, v2750 + v2858), v1650, mad(mad(v3459 * v1421, 1.0f, v2753), v816, v3357 * v1291)));
            float v3526 = max(max((v1293 + v814) + v1652, (v1292 + v815) + v1651), (v1291 + v816) + v1650);
            float r_s22 = v3522 * (1.0f / max(0.000001f, v1648));
            float r_s23 = v3523 * (1.0f / max(0.000001f, v1647));
            float r_s24 = v3524 * (1.0f / max(0.000001f, v1649));
            if (!((v462 < v3515) && (v632 < v462)))
            {
                v3567 = v641;
                v3568 = v642;
                v3569 = v643;
                v3570 = v648;
                v3571 = v650;
                v3572 = v651;
                v3573 = v652;
            }
            else
            {
                float v3535 = -1.442695f * (v462 - v632);
                float v3541 = exp2(v3535 * v1648);
                float v3542 = exp2(v3535 * v1647);
                float v3543 = exp2(v3535 * v1649);
                v3567 = 1u;
                v3568 = mad((1.0f - v3543) * r_s24, v646, v631);
                v3569 = mad((1.0f - v3542) * r_s23, v645, v630);
                v3570 = mad((1.0f - v3541) * r_s22, v644, v629);
                v3571 = select(v646 == 0.0f, 0.0f, v3543 * v646);
                v3572 = select(v644 == 0.0f, 0.0f, v3541 * v644);
                v3573 = select(v645 == 0.0f, 0.0f, v3542 * v645);
            }
            float v3574 = -1.442695f * v659;
            float v3589 = exp2(v3574 * v1648);
            float v3590 = exp2(v3574 * v1647);
            float v3591 = exp2(v3574 * v1649);
            float v3602 = (1.0f - v3589) * r_s22;
            v3605 = mad(v3602, v644, v629);
            v3608 = select(v644 == 0.0f, 0.0f, v3589 * v644);
            float v3609 = (1.0f - v3591) * r_s24;
            float v3610 = (1.0f - v3590) * r_s23;
            v3611 = mad(v3609, v646, v631);
            v3614 = mad(v3610, v645, v630);
            float v3615 = v3608 * v3608;
            v3618 = select(v646 == 0.0f, 0.0f, v3591 * v646);
            float v3619 = max(1.0e-12f, max(max(v3602, v3610), v3609));
            bool v3621 = v3515 == 0.0f;
            float v3623 = saturate(select(v3621, 0.0f, v3515 * r_inv_65w));
            v3627 = select(v645 == 0.0f, 0.0f, v3590 * v645);
            v3628 = mad(v3619, v632, v635);
            v3629 = v3619 + v634;
            r_wind_next = r_wind_w + select(v1288_pos, v3619, 0.0f);
            v3636 = mad(v3615 * v3615, v632 - v640, v640);
            if (1.0f > v3623)
            {
                float v3657 = (float)asuint(cb128[155].y);
                float v3658 = (float)asuint(cb128[155].x);
                float v3659 = (float)asuint(cb128[155].z);
                float v3670 = select(cb128[154].w == 0.0f, 0.0f, cb128[154].w * log2(mad(cb128[154].z, v3515, 1.0f)));
                float4 v3675 = t10.SampleLevel(s0, float3(v130, v127, v3670), 0.0f);
                float v3681 = asfloat(v653);
                uint v3688 = asuint((int)min(-1.0f + v3659, floor(v3659 * v3670)));
                float4 v3690 = t13.Load(int4(asuint((int)min(-1.0f + v3658, floor(v3658 * v130))), asuint((int)min(-1.0f + v3657, floor(v3657 * v127))), v3688, 0u));
                float v3709 = saturate(mad(-saturate(1.0f - v3681), v3623, v3675.x));
                float v3716 = mad(cb128[153].z + -1.0f, v3709, 1.0f) * mad(saturate(cb128[154].y * (-1.0f + exp2(cb128[154].x * v3515))), mad(mad(v3623, cb128[153].y + -1.0f, 1.0f), cb128[153].x, -0.1f), 0.1f);
                float v3717 = mad(0.1f, 1.0f - max(max(v3608, v3627), v3618), 1.0f) * (v3690.x - max(0.0f, mad(-1.0f + exp2(cb128[155].w * (cb128[156].z * ((float)asint(v3688)))), -cb128[157].x, v3515)));
                v3720 = asuint(max(0.0f, v3681 - v3709));
                v3721 = min(v3716, v3717);
            }
            else
            {
                v3720 = v653;
                v3721 = v659;
            }
            float v3722 = max(0.1f, v3721);
            if (v153)
            {
                // Froxel column of this 3x3 cell (68 slices, log-depth): the slices between the previous and this
                // step's depth get the running scattering (u1) and transmittance (u0).
                // The previous end is the exact start of this interval, including
                // when no slices were written. Carry its index across the loop.
                uint v3747 = nextSlice;
                uint v3748 = froxelSlice(v3515, r_inv_froxel_far, v290.xy);
                nextSlice = v3748;
                if (asint(v3747) < asint(v3748))
                {
                    // Hoist finite_rgb out of the inner froxel fill loop (same value across all slices).
                    float4 f_u1 = float4(finite_rgb(float3(v3605, v3614, v3611)), 0.0f);
                    float4 f_u0 = float4(finite_rgb(float3(v3608, v3627, v3618)), 1.0f);
                    v3753 = 0u;
                    v3754 = v3747;
                    [loop] for (;;)
                    {
                        u1[uint3(v83, v84, v3754)] = f_u1;
                        u0[uint3(v83, v84, v3754)] = f_u0;
                        uint v3755 = 1u + v3754;
                        if (v3755 == v3748)
                        {
                            break;
                        }
                        else
                        {
                            uint v3758 = v3753 + 1u;
                            if (v3758 < 4096u)
                            {
                                v3753 = v3758;
                                v3754 = v3755;
                                continue;
                            }
                            else
                            {
                                return;
                            }
                        }
                    }
                }
            }
            v3782 = v627 + 1u;
            v3773 = select(v3515 > v444.x, v633, max(v633, v3526));
            bool v3778 = ((0.0f < v1416) || (0.0f > v1416)) || ((v3515 > v423) || ((cb128[65].z >= v3618) && ((cb128[65].z >= v3627) && (cb128[65].z >= v3608))));
            if (!v3778)
            {
                if (v3782 < 4096u)
                {
                    v627 = v3782;
                    v629 = v3605;
                    v630 = v3614;
                    v631 = v3611;
                    v632 = v3515;
                    v633 = v3773;
                    v634 = v3629;
                    v635 = v3628;
                    r_wind_w = r_wind_next;
                    v640 = v3636;
                    v641 = v3567;
                    v642 = v3568;
                    v643 = v3569;
                    v644 = v3608;
                    v645 = v3627;
                    v646 = v3618;
                    v648 = v3570;
                    v649 = v1416;
                    v650 = v3571;
                    v651 = v3572;
                    v652 = v3573;
                    v653 = v3720;
                    v654 = v3722;
                    continue;
                }
                else
                {
                    return;
                }
            }
            else
            {
                break;
            }
        }
        v3786 = v3605;
        v3787 = v3614;
        v3788 = v3611;
        v3789 = v3773;
        v3790 = v3629;
        v3791 = v3628;
        r_wind_out = r_wind_next;
        v3796 = v3636;
        v3797 = v3567;
        v3798 = v3568;
        v3799 = v3569;
        v3800 = v3608;
        v3801 = v3627;
        v3802 = v3618;
        v3803 = v3570;
        v3804 = v1416;
        v3805 = v3571;
        v3806 = v3572;
        v3807 = v3573;
        v3808 = v3515;
        v3809 = (float)v3782;
    }
    if (v153)
    {
        // After the march: the rest of the froxel column (to slice 68).
        if (v3809 == 0.0f)
            nextSlice = froxelSlice(v278, r_inv_froxel_far, v290.xy);
        uint v3828 = nextSlice;
        if (asint(68u) > asint(v3828))
        {
            uint v3840 = froxelSlice(v423, r_inv_froxel_far, v290.xy);
            float4 f_u1 = float4(finite_rgb(float3(v3786, v3787, v3788)), 0.0f);
            float3 f_u0_rgb = finite_rgb(float3(v3800, v3801, v3802));
            v3842 = 0u;
            v3843 = v3828;
            [loop] for (;;)
            {
                u1[uint3(v83, v84, v3843)] = f_u1;
                u0[uint3(v83, v84, v3843)] = float4(f_u0_rgb, select(asint(v3843) > asint(v3840), 0.0f, 1.0f));
                uint v3846 = 1u + v3843;
                if (68u == v3846)
                {
                    break;
                }
                else
                {
                    uint v3849 = v3842 + 1u;
                    if (v3849 < 4096u)
                    {
                        v3842 = v3849;
                        v3843 = v3846;
                        continue;
                    }
                    else
                    {
                        return;
                    }
                }
            }
        }
    }
    float v3855 = v3801 - cb128[65].z;
    float v3856 = v3802 - cb128[65].z;
    float v3857 = v3807 - cb128[65].z;
    float v3858 = v3805 - cb128[65].z;
    float v3859 = 1.0f / (1.0f - cb128[65].z);
    uint v3860 = asuint(v3859);

    // Resolve: t24 at the march's end point, the distance terms, then the per-pixel outputs u2..u9
    // (u8 / u9 are table 1 entries 16 / 17, which the translation picks from the view heap).
    float v3869 = v3800 - cb128[65].z;
    float v3870 = v3806 - cb128[65].z;
    float v3872 = asfloat(select(isinf(v3859), v3860 & 0x7fffffffu, v3860));
    float v3876 = saturate(select(v3855 == 0.0f, 0.0f, v3872 * v3855));
    float v3880 = saturate(select(v3869 == 0.0f, 0.0f, v3872 * v3869));
    float v3884 = saturate(select(v3856 == 0.0f, 0.0f, v3872 * v3856));
    float v3888 = saturate(select(v3870 == 0.0f, 0.0f, v3872 * v3870));
    float v3892 = saturate(select(v3857 == 0.0f, 0.0f, v3872 * v3857));
    float v3896 = saturate(select(v3858 == 0.0f, 0.0f, v3872 * v3858));
    if (!((r_rs132_56 < v3808) && (0.0f < v3804)))
    {
        v3947 = v3884;
        v3948 = v3786;
        v3949 = v3787;
        v3950 = v3788;
        v3951 = v3790;
        v3952 = v3791;
        v3953 = v3796;
        v3954 = v3880;
        v3955 = v3876;
    }
    else
    {
        float2 v3906 = rs128.Load<float2>(1772u + b_rs128);
        float2 v3910 = rs128.Load<float2>(1760u + b_rs128);
        float4 v3917 = t24.SampleLevel(s0, float2(mad(v3910.x, mad(v3808, v154, v303), v3906.x), mad(v3910.y, mad(v3808, v155, v312), v3906.y)), 0.0f);
        float v3931 = max(0.05f, saturate(mad(v3808, cb128[161].x, cb128[161].y)));
        float v3932 = r_rs130.z * v3917.y;
        float v3933 = r_rs130.z * v3917.z;
        float v3934 = r_rs130.z * v3917.x;
        float v3939 = max(max(v3934, v3932), v3933);
        v3947 = 0.0f;
        v3948 = mad(v3934 * v3880, v3931, v3786);
        v3949 = mad(v3932 * v3876, v3931, v3787);
        v3950 = mad(v3933 * v3884, v3931, v3788);
        v3951 = v3939 + v3790;
        v3952 = mad(v3939, v3808, v3791);
        v3953 = v3808;
        v3954 = 0.0f;
        v3955 = 0.0f;
    }
    float v3958 = cb128[145].w;
    bool v3960 = (0u != v3797) || (0u == v463);
    float v3961 = select(v3960, v3888, v3954);
    float v3962 = select(v3960, v3803, v3948);
    float v3963 = select(v3960, v3892, v3955);
    float v3964 = select(v3960, v3896, v3947);
    float v3966 = select(v3960, v3799, v3949);
    float v3967 = select(v3960, v3798, v3950);
    float v3969 = select(v3953 > v278, min(v3953, v73.y), v73.y);
    if ((v3958 + v3958) > v73.y)
    {
        float v3978 = max(0.05f, saturate(mad(v73.y, cb128[161].x, cb128[161].y)));
        v3983 = v3978 * v3947;
        v3984 = v3978 * v3954;
        v3985 = v3978 * v3955;
    }
    else
    {
        v3983 = v3947;
        v3984 = v3954;
        v3985 = v3955;
    }
    bool v3987 = 0.0f < v3951;
    float r_wind_scale = ((0.0f < v3790) && (r_wind_out != 0.0f)) ? (r_wind_out * (1.0f / v3790)) : 0.0f;
    // Guard mean scattering distance and projection denominator against denorm/zero division
    // so u7 motion vectors and depth never become NaN/Inf.
    float v3997 = finite_f(select(v3987, select(v3952 == 0.0f, 0.0f, v3952 * (1.0f / v3951)), v3952));
    float v4007 = select(v3987 || (0.0f > v3951), v3997, v3969);
    float v4033 = r_rs130.y;
    float v4043 = mad(v4007, v154, -cb128[122].x * r_wind_scale);
    float v4044 = mad(v4007, v155, -cb128[122].y * r_wind_scale);
    float v4045 = mad(v4007, v156, -cb128[122].z * r_wind_scale);
    float v4052 = max(0.05f, saturate(mad(v462, cb128[161].x, cb128[161].y)));
    float v4056 = finite_f(v4033 * v3948);
    float v4064 = cb131[29].x + mad(cb131[28].x, v4045, mad(cb131[27].x, v4044, cb131[26].x * v4043));
    float v4065 = cb131[29].y + mad(cb131[28].y, v4045, mad(cb131[27].y, v4044, cb131[26].y * v4043));
    float v4066 = finite_f(v4033 * v3950);
    float v4067 = finite_f(v4033 * v3949);
    float v4068d = cb131[29].w + mad(cb131[28].w, v4045, mad(cb131[27].w, v4044, cb131[26].w * v4043));
    float v4068 = v4068d != 0.0f ? (1.0f / v4068d) : 0.0f;
    float3 u5_rgb = finite_rgb(float3(v3984, v3985, v3983));
    u8[uint2(v69, v68)] = float4(v4056, v4067, v4066, 0.0f);
    u6[uint2(v69, v68)] = float4(finite_rgb(float3(v4033 * v3962, v4033 * v3966, v4033 * v3967)), 0.0f);
    u5[uint2(v69, v68)] = float4(u5_rgb, 0.0f);
    u4[uint2(v69, v68)] = float4(finite_rgb(float3(v4052 * v3961, v4052 * v3963, v4052 * v3964)), 0.0f);
    u7[uint2(v69, v68)] = float4(
        finite_rgb(float3(mad(0.5f, select(v4064 == 0.0f, 0.0f, v4064 * v4068), 0.5f - v130),
                          mad(-0.5f, select(v4065 == 0.0f, 0.0f, v4065 * v4068), 0.5f - v127),
                          v3997)),
        finite_f(v3951 * (1.0f / max(1.0f, v3809))));
    float4 v4094 = u3[uint2(v69, v68)];
    u3[uint2(v69, v68)] = float4(max(0.000001f, finite_f(v3789)), v4094.y, v4094.z, v4094.w);
    float4 v4098 = u2[uint2(v69, v68)];
    u2[uint2(v69, v68)] = float4(finite_f(mad(v4098.x, max(max(u5_rgb.x, u5_rgb.y), u5_rgb.z), mad(0.0721f, v4066, mad(0.2125f, v4056, 0.7154f * v4067)))), v4098.y, v4098.z, v4098.w);
    u9[uint2(v69, v68)] = float4(0.0f, 0.0f, 0.0f, 0.0f);
    return;
}
