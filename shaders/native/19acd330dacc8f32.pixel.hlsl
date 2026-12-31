#ifndef QUAD_MASK
// BINDS: b6930433c723244b
#else
// BINDS: 6754d4732b960bf2
#endif
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -WX -I shaders/replace -Fo 19acd330dacc8f32.pixel.dxil shaders/native/19acd330dacc8f32.pixel.hlsl
// Compile with -D LARP_VEHICLE_PAINT=0 for the original program.
#ifndef LARP_VEHICLE_PAINT
#define LARP_VEHICLE_PAINT 1
#endif

// SM 6.6 vehicle material. Keep the original user-data indirection and all six MRTs.
// Build the masked variant with build_ada_lighting.py for TEXCOORD22 placement.
// In the ordinary PS, the 14 raw descriptor tables use the same packed offsets as the translation.
// t11..15 carry the former t132..128 fields in reverse register order.
// Unbundled: 20 constants + 4 for two CBVs + 14 tables = 38 DWORDs.
// The paired 0a2ea81ca59d6510 mesh costs 26, including its t252 table.

#include "view_heap_layout.hlsli"

#ifdef QUAD_MASK
cbuffer CB0 : register(b0, space0) { uint4 cb0[5]; };
cbuffer CB129 : register(b129, space1) { uint4 cb129[4096]; };
cbuffer CB128 : register(b128, space1) { uint4 cb128[4096]; };
ByteAddressBuffer T11 : register(t132, space1);
ByteAddressBuffer T12 : register(t131, space1);
ByteAddressBuffer T13 : register(t130, space1);
ByteAddressBuffer T15 : register(t128, space1);
ByteAddressBuffer T14 : register(t129, space1);
ByteAddressBuffer T4 : register(t4, space2);
ByteAddressBuffer T7 : register(t7, space2);
ByteAddressBuffer T5 : register(t5, space2);
ByteAddressBuffer T2 : register(t2, space2);
ByteAddressBuffer T6 : register(t6, space2);
ByteAddressBuffer T3 : register(t3, space2);
ByteAddressBuffer T0 : register(t0, space2);
ByteAddressBuffer T1 : register(t1, space2);
ByteAddressBuffer T8 : register(t8, space2);
#else
cbuffer CB0 : register(b0, space0) { uint4 cb0[5]; };
cbuffer CB128 : register(b128, space1) { uint4 cb128[4096]; };
cbuffer CB129 : register(b129, space1) { uint4 cb129[4096]; };

ByteAddressBuffer T0 : register(t0, space2);
ByteAddressBuffer T1 : register(t1, space2);
ByteAddressBuffer T2 : register(t2, space2);
ByteAddressBuffer T3 : register(t3, space2);
ByteAddressBuffer T4 : register(t4, space2);
ByteAddressBuffer T5 : register(t5, space2);
ByteAddressBuffer T6 : register(t6, space2);
ByteAddressBuffer T7 : register(t7, space2);
ByteAddressBuffer T8 : register(t8, space2);
ByteAddressBuffer T11 : register(t11, space2);
ByteAddressBuffer T12 : register(t12, space2);
ByteAddressBuffer T13 : register(t13, space2);
ByteAddressBuffer T14 : register(t14, space2);
ByteAddressBuffer T15 : register(t15, space2);
#endif

// The original reciprocal correction only applies through biased exponent
// 251. Keep the uncorrected value above that and zero at exp2 overflow.
float octaveScale(float width, float inverse, float corrected, uint octave)
{
    uint exponent = (asuint(width) >> 23u) + octave;
    float scale = exponent <= 251u ? corrected : inverse;
    float factor = asfloat((127u - min(octave, 126u)) << 23u);
    return octave >= 128u ? 0.0f : (octave == 127u ? scale * 0.5f : scale) * factor;
}

// One over a range given as a byte. In these two steps, as the console does it: a range of 255 then gives 1 and a full mask is full.
// Folded into one division, which the compiler does with a plain product, that is the number just below 1, and a layer that is painted
// over still shows with a trace. Not "precise": that would spread to everything the range comes from, up to the texture coordinates.
float perRange(float bytes)
{
    return mad(1.0f / bytes, asfloat(0x437effffu), -0.0f);
}

// Per-channel paint powers. A monochrome record needs only one
// reciprocal. Preserve the byte square and the two original scales.
float3 paintPowers(uint packed)
{
    uint3 bytes = (packed >> uint3(0, 8, 16)) & 255u;
    float3 values = float3(bytes);
    float3 widths = max(asfloat(0x3a83126fu), asfloat(0x3ac9925du) * (values * values));
    float red = 100.0f * rcp(widths.x);
    [branch] if (all(bytes.yz == bytes.x)) return red.xxx;
    return float3(red, 100.0f * rcp(widths.yz));
}

float materialRamp(float x, float2 limits)
{
    float delta = x - limits.x;
    float t = saturate(delta == 0.0f ? 0.0f : delta * rcp(limits.y - limits.x));
    return (t * t) * mad(t, -2.0f, 3.0f);
}

float normalVariance(float3 n, uint frameBias)
{
    float gain = T15.Load<float>(1568u + frameBias);
    float3 origin = QuadReadLaneAt(n, 0u);
    float3 dx = QuadReadLaneAt(n, 1u) - origin;
    float3 dy = QuadReadLaneAt(n, 2u) - origin;
    float xx = mad(dx.z, dx.z, mad(dx.y, dx.y, dx.x * dx.x));
    float yy = mad(dy.z, dy.z, mad(dy.y, dy.y, dy.x * dy.x));
    return sqrt(min(asfloat(0x3e3851ecu), (asfloat(0x3e22f983u) * (yy + xx)) * (gain + 1.0f)));
}

uint rawAddress(uint offset, uint bias)
{
    return min(offset, 0x7fffffc0u - bias) + bias;
}

#if LARP_VEHICLE_PAINT
// The first clamp already lies in [0, 65000]. The discarded term is
// nonpositive and this value is added to a positive packing bias.
float paintChannel(float value)
{
    return max(min(65000.0f, value), 0.0f);
}
// The old coverage test was any(abs(rgb / 255) > 0). A nonzero byte
// stays positive after scaling, and zero already gives +0.0.
float4 paintTint(uint packed)
{
    uint3 rgb = (packed >> uint3(0, 8, 16)) & 255u;
    return float4(asfloat(0x3b808081u) * float3(rgb), (packed & 0xffffffu) != 0u ? 1.0f : 0.0f);
}
#endif

// Keep the 24-bit operands and the full 32-bit product before each xor.
// The upper bits also contribute to the jitter within the cell.
static const uint mask24 = 0xffffffu;
static const float unit24 = 1.0f / 16777216.0f;

uint cellSeed(uint cell)
{
    return 12616645u * (cell & mask24) + 1013904223u;
}

float flakeDistance(uint x, uint y, float dx, float dy)
{
    uint a = 12616645u * (y & mask24) + x;
    uint b = 12616645u * (a & mask24) + y;
    a ^= a >> 12u;
    b ^= b >> 12u;
    uint c = 12616645u * (b & mask24) + a;
    uint d = 12616645u * (c & mask24) + b;
    float u = mad(unit24, float((c ^ (c >> 12u)) & mask24), dx);
    float v = mad(unit24, float((d ^ (d >> 12u)) & mask24), dy);
    return mad(u, u, v * v);
}

struct FlakeSeed
{
    float coverage;
    float radius;
    float phase;
};

FlakeSeed nearestFlake(float u, float v)
{
    float fx = min(frac(u), asfloat(0x3f7fffffu));
    float fy = min(frac(v), asfloat(0x3f7fffffu));
    float x = floor(u);
    float y = floor(v);
    uint left = cellSeed(uint(x - 1.0f));
    uint midX = cellSeed(uint(x));
    uint right = cellSeed(uint(x + 1.0f));
    uint top = cellSeed(uint(y - 1.0f));
    uint midY = cellSeed(uint(y));
    uint bottom = cellSeed(uint(y + 1.0f));

    // Nine fixed candidates, row-major. On a tie the last candidate wins.
    float best = 1.0f;
    uint sx = cellSeed(0u);
    uint sy = cellSeed(0u);
    float d0 = flakeDistance(left, top, -1.0f - fx, -1.0f - fy);
    bool take0 = d0 <= best;
    sx = take0 ? left : sx;
    best = min(best, d0);
    float d1 = flakeDistance(midX, top, -fx, -1.0f - fy);
    bool take1 = d1 <= best;
    sx = take1 ? midX : sx;
    best = min(best, d1);
    float d2 = flakeDistance(right, top, 1.0f - fx, -1.0f - fy);
    bool take2 = d2 <= best;
    sx = take2 ? right : sx;
    best = min(best, d2);
    sy = (take0 || take1 || take2) ? top : sy;

    float d3 = flakeDistance(left, midY, -1.0f - fx, -fy);
    bool take3 = d3 <= best;
    sx = take3 ? left : sx;
    best = min(best, d3);
    float d4 = flakeDistance(midX, midY, -fx, -fy);
    bool take4 = d4 <= best;
    sx = take4 ? midX : sx;
    best = min(best, d4);
    float d5 = flakeDistance(right, midY, 1.0f - fx, -fy);
    bool take5 = d5 <= best;
    sx = take5 ? right : sx;
    best = min(best, d5);
    sy = (take3 || take4 || take5) ? midY : sy;

    float d6 = flakeDistance(left, bottom, -1.0f - fx, 1.0f - fy);
    bool take6 = d6 <= best;
    sx = take6 ? left : sx;
    best = min(best, d6);
    float d7 = flakeDistance(midX, bottom, -fx, 1.0f - fy);
    bool take7 = d7 <= best;
    sx = take7 ? midX : sx;
    best = min(best, d7);
    float d8 = flakeDistance(right, bottom, 1.0f - fx, 1.0f - fy);
    bool take8 = d8 <= best;
    sx = take8 ? right : sx;
    sy = (take6 || take7 || take8) ? bottom : sy;

    uint a = (sy & mask24) * 4910730u + sx;
    uint b = (a & mask24) * 4910730u + sy;
    uint c = (a & mask24) * (b & mask24) + 3125472906u;
    a ^= a >> 12u;
    b ^= b >> 12u;
    c ^= c >> 12u;
    uint p = (b * (c & mask24) + a) & mask24;
    uint q = (p * (c & mask24) + b) & mask24;
    uint r = (p * q + c) & mask24;
    FlakeSeed seed;
    seed.coverage = float(p) * unit24;
    seed.radius = float(q) * unit24;
    seed.phase = float(r) * unit24;
    return seed;
}

// The radial distribution is shared by the two filtered octaves.
float4 flakeNormal(FlakeSeed seed, float density, float alpha, float2 shape)
{
    if (seed.coverage < density)
    {
        float weight = mad(shape.x, saturate(shape.y * alpha), 1.0f - shape.x);
        float k = seed.radius * weight;
        float numerator = mad(-seed.radius, weight, 1.0f);
        float limit = min(asfloat(0x3b752968u), (alpha * alpha) * 0.5f);
        float width = sqrt(mad(alpha, alpha, -limit));
        float inv = 1.0f / mad(k, width - 1.0f, 1.0f);
        float z2 = numerator == 0.0f ? 0.0f : numerator * inv;
        float radius = sqrt(saturate(1.0f - z2));
        // The phase is an exact 24-bit fraction in [0, 1).
        float angle = (seed.phase - round(seed.phase)) * asfloat(0x40c90fdbu);
        return float4(cos(angle) * radius, sin(angle) * radius, sqrt(saturate(z2)), 1.0f);
    }
    return float4(0.0f, 0.0f, 1.0f, 0.0f);
}

struct PSIn {
    float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    nointerpolation uint color3 : COLOR3;
    nointerpolation uint tex20 : TEXCOORD20;
    nointerpolation uint front_face : SV_IsFrontFace;
    float4 uv0 : TEXCOORD0;
    float2 uv1 : TEXCOORD1;
    float2 uv2 : TEXCOORD2;
    float3 uv3 : TEXCOORD3;
    float3 uv4 : TEXCOORD4;
    float3 uv13 : TEXCOORD13;
    float4 uv5 : TEXCOORD5;
    float4 uv6 : TEXCOORD6;
    float3 uv10 : TEXCOORD10;
    float  uv22 : TEXCOORD22;
    float4 uv19 : TEXCOORD19;
};

struct PSOut {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

// vN and block numbers follow the translated DXIL for cross-reference.
PSOut main(PSIn i) {
    PSOut o = (PSOut)0;
    float v274 = 0;
    float v275 = 0;
    float v210 = 0;
    float v211 = 0;
    float v270 = 0;
    float v271 = 0;
    float v706 = 0;
    float v707 = 0;
    uint v356 = 0;
    float v409 = 0;
    float v410 = 0;
    float v411 = 0;
    float v430 = 0;
    float v431 = 0;
    float v432 = 0;
    float v525 = 0;
    float v582 = 0;
    float v583 = 0;
    float v584 = 0;
    float v613 = 0;
    float v614 = 0;
    float v693 = 0;
    float v790 = 0;
    float v791 = 0;
    float v792 = 0;
    float v793 = 0;
    float v784 = 0;
    float v785 = 0;
    float v786 = 0;
    float v787 = 0;
    float v1274 = 0;
    float v1275 = 0;
    float v1276 = 0;
    float v1277 = 0;
    uint v1278 = 0;
    float v1279 = 0;
    float v1280 = 0;
    float v1281 = 0;
    float v1236 = 0;
    float v1237 = 0;
    float v1238 = 0;
    float v1239 = 0;
    uint v1240 = 0;
    float v1241 = 0;
    float v1264 = 0;
    float v1265 = 0;
    float v1266 = 0;
    float v1267 = 0;
    uint v1268 = 0;
    float v1269 = 0;
    float v1270 = 0;
    float v1271 = 0;
    float v1436 = 0;
    float v1437 = 0;
    float v1432 = 0;
    float v1433 = 0;
    uint v2096 = 0;
    uint v2097 = 0;
    uint v2098 = 0;
    uint v2099 = 0;
    float v2100 = 0;
    float v2101 = 0;
    float v2102 = 0;
    float v2103 = 0;
    float v2104 = 0;
    float v2105 = 0;
    float v2106 = 0;
    float v2107 = 0;
    float v2108 = 0;
    float v2109 = 0;
    float v2110 = 0;
    uint v1664 = 0;
    uint v1665 = 0;
    uint v1666 = 0;
    uint v1667 = 0;
    float v1668 = 0;
    float v1669 = 0;
    float v1670 = 0;
    float v1671 = 0;
    uint v1696 = 0;
    uint v1697 = 0;
    uint v1698 = 0;
    uint v1699 = 0;
    float v1700 = 0;
    float v1701 = 0;
    float v1702 = 0;
    float v1703 = 0;
    float v1704 = 0;
    float v1705 = 0;
    float v1706 = 0;
    float v1707 = 0;
    float v1708 = 0;
    float v1709 = 0;
    uint v1733 = 0;
    uint v1734 = 0;
    uint v1735 = 0;
    uint v1736 = 0;
    float v1737 = 0;
    float v1738 = 0;
    float v1739 = 0;
    float v1740 = 0;
    float v1741 = 0;
    float v1742 = 0;
    float v1743 = 0;
    float v1744 = 0;
    float v1745 = 0;
    float v1746 = 0;
    float v1747 = 0;
    float v1748 = 0;
    float v1749 = 0;
    uint v1756 = 0;
    uint v1757 = 0;
    uint v1758 = 0;
    uint v1759 = 0;
    float v1760 = 0;
    float v1761 = 0;
    float v1762 = 0;
    float v1763 = 0;
    float v1764 = 0;
    float v1765 = 0;
    float v1766 = 0;
    float v1767 = 0;
    float v1768 = 0;
    float v1769 = 0;
    float v1770 = 0;
    float v1771 = 0;
    float v1772 = 0;
    float v1997 = 0;
    float v1998 = 0;
    float v1999 = 0;
    float v2000 = 0;
    float v2001 = 0;
    float v2002 = 0;
    float v2003 = 0;
    float v2004 = 0;
    uint v2043 = 0;
    uint v2044 = 0;
    uint v2045 = 0;
    uint v2046 = 0;
    float v2047 = 0;
    float v2048 = 0;
    float v2049 = 0;
    float v2050 = 0;
    float v2051 = 0;
    float v2052 = 0;
    float v2053 = 0;
    float v2054 = 0;
    float v2055 = 0;
    float v2056 = 0;
    uint v2080 = 0;
    uint v2081 = 0;
    uint v2082 = 0;
    uint v2083 = 0;
    float v2084 = 0;
    float v2085 = 0;
    float v2086 = 0;
    float v2087 = 0;
    float v2088 = 0;
    float v2089 = 0;
    float v2090 = 0;
    float v2091 = 0;
    float v2092 = 0;
    float v2093 = 0;
    float v2094 = 0;
    float v2202 = 0;
    float v2203 = 0;
    float v2204 = 0;
    float v2205 = 0;
    float v2206 = 0;
    float v2207 = 0;
    float v2208 = 0;
    float v2286 = 0;
    float v2287 = 0;
    float v2288 = 0;
    float v2289 = 0;
    float v2290 = 0;
    float v2291 = 0;
    float v2334 = 0;
    float v2407 = 0;
    uint v2517 = 0;
    uint v2518 = 0;
    uint v2519 = 0;
    float v2520 = 0;
    float v2521 = 0;
    float v2522 = 0;
    float v2523 = 0;
    float v2563 = 0;
    float v2597 = 0;
    float v2598 = 0;
    float v2599 = 0;
    float v2600 = 0;
    uint v2677 = 0;
    float v2678 = 0;
    float v2679 = 0;
    float v2680 = 0;
    uint v2713 = 0;
    float v2714 = 0;
    float v2715 = 0;
    float v2716 = 0;
    float v2723 = 0;
    float v2724 = 0;
    float v2725 = 0;
    float v2726 = 0;
    float v2776 = 0;
    float v2777 = 0;
    float v2778 = 0;
    float v2807 = 0;
    float v2838 = 0;
    float v2855 = 0;
    float v2887 = 0;
    float v3009 = 0;
    uint v3010 = 0;
    uint v3011 = 0;
    float v3012 = 0;
    float v3056 = 0;
    float v3057 = 0;
    float v3127 = 0;
    uint v3177 = 0;
    uint v3178 = 0;
    uint v3179 = 0;
    uint v3180 = 0;
    uint v3181 = 0;
    float v3182 = 0;
    float v3183 = 0;
    float v3184 = 0;
    float v3200 = 0;
    uint v3228 = 0;
    uint v3229 = 0;
    uint v3258 = 0;
    uint v3259 = 0;
    uint v3260 = 0;
    uint v3261 = 0;
    float v3262 = 0;
    float v3263 = 0;
    uint v3264 = 0;
    uint v3265 = 0;
    uint v3266 = 0;
    uint v3267 = 0;
    uint v3268 = 0;
    float v3269 = 0;
    uint v3270 = 0;
    uint v3271 = 0;
    uint v3272 = 0;
    float v3273 = 0;
    float v3274 = 0;
    float v3275 = 0;
    float v3276 = 0;
    float v3277 = 0;
    float v3278 = 0;
    float v3279 = 0;
    float v3280 = 0;
    float v3281 = 0;
    uint v3282 = 0;
    uint v3283 = 0;
    float v3284 = 0;
    float v3285 = 0;
    float v3286 = 0;
    uint v3287 = 0;
    float v3288 = 0;
    float v3289 = 0;
    float v3290 = 0;
    uint v3291 = 0;
    float v3445 = 0;
    float v3446 = 0;
    float v3447 = 0;
    float v3448 = 0;
    float v3565 = 0;
    float v3566 = 0;
    float v3608 = 0;
    float v3609 = 0;
    float v4183 = 0;
    float v4184 = 0;
    float v4185 = 0;
    float v4186 = 0;
    float v4187 = 0;
    float v4188 = 0;
    uint v4189 = 0;
    float v4190 = 0;
    float v4191 = 0;
    float v4192 = 0;
    uint v4193 = 0;
    uint v4194 = 0;
    uint v4195 = 0;
    float v4196 = 0;
    float v4197 = 0;
    float v4198 = 0;
    uint v4199 = 0;
    uint v4200 = 0;
    uint v4201 = 0;
    float v4202 = 0;
    uint v4203 = 0;
    float v3934 = 0;
    float v3935 = 0;
    float v3936 = 0;
    float v3937 = 0;
    float v3938 = 0;
    float v3939 = 0;
    uint v3940 = 0;
    float v3941 = 0;
    float v3942 = 0;
    float v3943 = 0;
    float v3944 = 0;
    float v3945 = 0;
    float v3946 = 0;
    uint v3947 = 0;
    uint v3948 = 0;
    float v3949 = 0;
    uint v3986 = 0;
    float v4094 = 0;
    float v4167 = 0;
    float v4168 = 0;
    float v4169 = 0;
    float v4170 = 0;
    uint v4171 = 0;
    uint v4172 = 0;
    uint v4173 = 0;
    float v4174 = 0;
    float v4175 = 0;
    float v4176 = 0;
    uint v4177 = 0;
    float v4178 = 0;
    uint v4179 = 0;
    uint v4256 = 0;
    float v4257 = 0;
    float v4258 = 0;
    uint v4259 = 0;
    uint v4250 = 0;
    float v4251 = 0;
    float v4252 = 0;
    uint v4253 = 0;
    float v4293 = 0;
    float v5596 = 0;
    float v5597 = 0;
    uint v5598 = 0;
    uint v5599 = 0;
    float v5609 = 0;
    float v5610 = 0;
    float v5611 = 0;
    uint v5612 = 0;
    float v5654 = 0;
    float v5655 = 0;
    float v5656 = 0;
    float v5658 = 0;
    float v5659 = 0;
    float v5660 = 0;
    uint v5751 = 0;
    uint v5752 = 0;
    uint v5753 = 0;
    uint v5754 = 0;
    float v5854 = 0;
    uint v6047 = 0;
    float v6104 = 0;
    uint v6154 = 0;
    uint v6344 = 0;
    uint v6345 = 0;
    uint v6346 = 0;
    uint v6347 = 0;
    uint v6348 = 0;
    uint v6349 = 0;
    uint v6351 = 0;
    uint v6352 = 0;
    uint v6353 = 0;
    uint v6354 = 0;
    uint v6355 = 0;
    uint v7786 = 0;
    uint v7787 = 0;
    uint v7788 = 0;
    uint v7789 = 0;
    uint v7790 = 0;
    uint v7791 = 0;
    uint v6529 = 0;
    uint v6530 = 0;
    uint v6531 = 0;
    uint v6532 = 0;
    uint v6533 = 0;
    uint v6534 = 0;
    uint v6535 = 0;
    uint v6536 = 0;
    uint v6537 = 0;
    uint v6538 = 0;
    uint v6539 = 0;
    uint v6446 = 0;
    uint v6447 = 0;
    uint v6448 = 0;
    uint v6449 = 0;
    uint v6450 = 0;
    uint v6451 = 0;
    uint v6452 = 0;
    uint v6453 = 0;
    uint v6454 = 0;
    uint v6516 = 0;
    uint v6517 = 0;
    uint v6518 = 0;
    uint v6519 = 0;
    uint v6520 = 0;
    uint v6521 = 0;
    uint v6522 = 0;
    uint v6523 = 0;
    uint v6524 = 0;
    uint v6525 = 0;
    uint v6526 = 0;
    uint v7778 = 0;
    uint v7779 = 0;
    uint v7780 = 0;
    uint v7781 = 0;
    uint v7782 = 0;
    uint v7783 = 0;
    uint v6623 = 0;
    uint v6624 = 0;
    uint v6625 = 0;
    uint v6626 = 0;
    uint v6627 = 0;
    uint v6628 = 0;
    uint v6630 = 0;
    uint v6631 = 0;
    uint v6632 = 0;
    uint v6633 = 0;
    uint v6634 = 0;
    uint v7769 = 0;
    uint v7770 = 0;
    uint v7771 = 0;
    uint v7772 = 0;
    uint v7773 = 0;
    uint v7774 = 0;
    uint v6764 = 0;
    uint v6765 = 0;
    uint v6766 = 0;
    uint v6767 = 0;
    uint v6768 = 0;
    uint v6769 = 0;
    uint v6771 = 0;
    uint v6772 = 0;
    uint v6773 = 0;
    uint v6868 = 0;
    uint v6869 = 0;
    uint v6870 = 0;
    uint v6871 = 0;
    uint v6872 = 0;
    uint v6873 = 0;
    uint v6874 = 0;
    uint v7758 = 0;
    uint v7759 = 0;
    uint v7760 = 0;
    uint v7761 = 0;
    uint v7762 = 0;
    uint v7763 = 0;
    uint v7025 = 0;
    uint v7026 = 0;
    uint v7027 = 0;
    uint v7028 = 0;
    uint v7029 = 0;
    uint v7030 = 0;
    uint v7032 = 0;
    uint v7033 = 0;
    uint v7034 = 0;
    uint v7035 = 0;
    uint v7036 = 0;
    uint v7037 = 0;
    uint v7038 = 0;
    uint v7749 = 0;
    uint v7750 = 0;
    uint v7751 = 0;
    uint v7752 = 0;
    uint v7753 = 0;
    uint v7754 = 0;
    uint v7116 = 0;
    uint v7117 = 0;
    uint v7118 = 0;
    uint v7119 = 0;
    uint v7120 = 0;
    uint v7121 = 0;
    uint v7122 = 0;
    uint v7742 = 0;
    uint v7743 = 0;
    uint v7744 = 0;
    uint v7745 = 0;
    uint v7746 = 0;
    uint v7735 = 0;
    uint v7736 = 0;
    uint v7737 = 0;
    uint v7738 = 0;
    uint v7739 = 0;
    uint v7227 = 0;
    uint v7228 = 0;
    uint v7229 = 0;
    uint v7230 = 0;
    uint v7231 = 0;
    uint v7232 = 0;
    uint v7233 = 0;
    uint v7234 = 0;
    uint v7427 = 0;
    uint v7428 = 0;
    uint v7429 = 0;
    uint v7430 = 0;
    uint v7431 = 0;
    uint v7432 = 0;
    uint v7411 = 0;
    uint v7412 = 0;
    uint v7413 = 0;
    uint v7414 = 0;
    uint v7415 = 0;
    float v7416 = 0;
    uint v7417 = 0;
    uint v7725 = 0;
    uint v7726 = 0;
    uint v7727 = 0;
    uint v7728 = 0;
    uint v7729 = 0;
    uint v7516 = 0;
    uint v7517 = 0;
    uint v7518 = 0;
    uint v7519 = 0;
    uint v7520 = 0;
    float v7819 = 0;
    float v7820 = 0;
    float v7821 = 0;
    float v7822 = 0;
    float v7823 = 0;
    float v7824 = 0;
    float v7875 = 0;
    uint v7868 = 0;

    // Resolve the user data and packed raw view offsets before fetching material maps.
    // block 0
    uint4 v3 = cb0[4u];
#ifdef QUAD_MASK
    uint v4 = v3.z;
    uint lane = (uint(i.pos.x) & 1u) | ((uint(i.pos.y) & 1u) << 1u);
    // A conditional discard keeps both position components in every MRT's
    // coverage dependencies while preserving helper lanes for derivatives.
    clip(((cb0[4u + v4].y >> lane) & 1u) != 0u ? 1.0f : -1.0f);
#else
    uint v4 = v3.y;
#endif
    uint v5 = 3u + v4;
    uint4 v6 = cb0[v5];
    uint v7 = 4u + v4;
    uint4 v8 = cb0[v7];
    // T11..T15 move from the high end of the table to root SRVs
    // 132..128 in the quad form. Their five bias pairs keep their order.
#ifdef QUAD_MASK
    uint v9 = v8.w;
#else
    uint v9 = v8.z;
#endif
    uint v10 = v9 >> 6u;
    uint v11 = v10 & 12u;
    uint v12 = 20u + v11;
    uint v16 = T11.Load(v12);
    uint v17 = v9 >> 20u;
    uint v18 = v17 & 12u;
    uint v19 = 2147483584u - v18;
    uint v20 = v6.z;
    uint v21 = v20 + 48u;
    uint v22 = min(v21, v19);
    uint v23 = v22 + v18;
    uint2 matTextures = T4.Load2(v23);

    uint v27 = matTextures.x;
    uint v28 = min(v20, v19);
    uint v29 = v28 + v18;
    uint4 v30 = uint4(T4.Load(v29), 0u, 0u, 0u);
    uint v31 = v30.x;
    uint v32 = v20 + 32u;
    uint v33 = min(v32, v19);
    uint v34 = v33 + v18;
    uint3 matLayers = T4.Load3(v34);
    uint v36 = matLayers.x;
    uint v41 = matLayers.z;
    uint v46 = matTextures.y;
    uint v47 = v20 + 68u;
    uint v48 = min(v47, v19);
    uint v49 = v48 + v18;
    uint3 matDetail = T4.Load3(v49);
    uint v51 = matDetail.x;
    uint v52 = v9 >> 14u;
    uint v53 = v52 & 12u;
    uint v54 = 2147483584u - v53;
    uint v55 = v16 * 48u;
    uint v56 = v55 + 36u;
    uint v57 = min(v56, v54);
    uint v58 = v57 + v53;
    uint4 v61 = uint4(T7.Load(v58), 0u, 0u, 0u);
    uint v62 = v61.x;
    uint v63 = v55 | 12u;
    uint v64 = min(v63, v54);
    uint v65 = v64 + v53;
    uint4 v66 = uint4(T7.Load(v65), 0u, 0u, 0u);
    uint v67 = v66.x;
    uint4 v70 = cb128[1u];
    uint v71 = v70.y;
    bool v72 = v71 == 1065353216u;
    float v73 = i.uv0.y;
    float v74 = i.uv0.w;
    float v75 = v72 ? v73 : v74;
    float v76 = i.uv0.x;
    float v77 = i.uv0.z;
    float v78 = v72 ? v76 : v77;
    SamplerState h80 = SamplerDescriptorHeap[75u];
    uint v81 = v27 & 0x07ffffffu;
    uint v82 = min(v81, TITLE_LIMIT);
    Texture2D<float4> h84 = ResourceDescriptorHeap[v82];
    float4 v85 = h84.Sample(h80, float2(v78, v75));
    float v86 = v85.x;
    float v87 = v85.y;
    float v88 = i.uv6.w;
    float v89 = v88 * 0.5f;
    float v90 = trunc(v89);
    float v91 = -v90;
    float v92 = mad(v88, 0.5f, v91);
    float v93 = round(v92);
    float v94 = v92 - v93;
    SamplerState h96 = SamplerDescriptorHeap[67u];
    uint v97 = v46 & 0x07ffffffu;
    uint v98 = min(v97, TITLE_LIMIT);
    Texture2D<float4> h100 = ResourceDescriptorHeap[v98];
    float4 v101 = h100.Sample(h96, float2(v78, v75));
    float v102 = v101.w;
    uint v103 = v31 & 0x07ffffffu;
    uint v104 = min(v103, TITLE_LIMIT);
    Texture2D<float4> h106 = ResourceDescriptorHeap[v104];
    float4 v107 = h106.Sample(h80, float2(v78, v75));
    float v108 = v107.x;
    float v109 = v107.y;
    float v110 = v107.z;
    uint v111 = v51 & 0x07ffffffu;
    uint v112 = min(v111, TITLE_LIMIT);
    Texture2D<float4> h114 = ResourceDescriptorHeap[v112];
    float4 v115 = h114.Sample(h96, float2(v78, v75));
    float v116 = v115.x;
    float v117 = v115.y;
    float v118 = v115.z;
    float v119 = v115.w;
    uint4 v120 = cb128[0u];
    uint v121 = v120.w;
    float v122 = asfloat(v121);
    float v123 = asfloat(0xbb008081u) + v87;
    float v124 = saturate(v123);
    float v125 = mad(v124, 2.0f, -1.0f);
    float v126 = v122 * v125;
    SamplerState h132 = SamplerDescriptorHeap[64u];
    float v133 = asfloat(0xbb008081u) + v86;
    float v134 = saturate(v133);
    float v135 = mad(v134, 2.0f, -1.0f);
    float v136 = v122 * v135;
    uint4 v139 = cb129[0u];
    uint v140 = v139.x;
    uint v141 = v140 & 8192u;
    bool v142 = v141 != 0u;
    uint v143 = i.color3.x;
    uint3 instanceLayers = T5.Load3(((v143 >> 8u) & 255u) * 16u + ((v9 >> 18u) & 12u));
    float v145 = i.uv2.x;
    float v146 = i.uv2.y;
    float v147 = i.uv1.x;
    float v148 = i.uv1.y;
    if (v142)
    {
        // block 272
        v274 = 0.0f;
        v275 = 0.0f;
    }
    else
    {
        // block 149
        uint v156 = instanceLayers.z;
        uint v157 = v156 >> 16u;
        bool v158 = 0u != v157;
        if (v158)
        {
            // block 160
            uint v161 = v157 << 6u;
            uint v162 = v161 + 36u;
            uint v163 = v9 >> 24u;
            uint v164 = v163 & 12u;
            uint v165 = v162 + v164;
            uint4 v166 = uint4(T2.Load(v165), 0u, 0u, 0u);
            uint v167 = v166.x;
            bool v168 = 0u != v167;
            if (v168)
            {
                // block 170
                uint v171 = v161 + v164;
                uint4 v172 = T2.Load4(v171);
                uint v173 = v172.x;
                uint v174 = v173 & 255u;
                bool v175 = v174 == 1u;
                float v176 = v175 ? v76 : v77;
                bool v177 = v174 > 3u;
                float v178 = v177 ? v145 : v147;
                bool v179 = v174 > 2u;
                float v180 = v179 ? v178 : v176;
                float v181 = v175 ? v73 : v74;
                float v182 = v177 ? v146 : v148;
                float v183 = v179 ? v182 : v181;
                uint v184 = v172.y;
                uint v185 = v172.z;
                uint v186 = v172.w;
                float v187 = f16tof32(v184);
                uint v188 = v185 >> 16u;
                float v189 = f16tof32(v188);
                float v190 = mad(v183, v189, v187);
                uint v191 = v184 >> 16u;
                float v192 = f16tof32(v191);
                uint v193 = v186 >> 16u;
                float v194 = f16tof32(v193);
                float v195 = mad(v183, v194, v192);
                float v196 = f16tof32(v185);
                float v197 = mad(v180, v196, v190);
                float v198 = f16tof32(v186);
                float v199 = mad(v180, v198, v195);
                uint v200 = v167 & 0x07ffffffu;
                uint v201 = min(v200, TITLE_LIMIT);
                Texture2D<float4> h203 = ResourceDescriptorHeap[NonUniformResourceIndex(v201)];
                float4 v204 = h203.Sample(h132, float2(v197, v199));
                float v205 = v204.x;
                float v206 = v204.y;
                float v207 = mad(v206, 2.0f, -1.0f);
                float v208 = mad(v205, 2.0f, -1.0f);
                v210 = v208;
                v211 = v207;
            }
            else
            {
                // block 169
                v210 = 0.0f;
                v211 = 0.0f;
            }
        }
        else
        {
            // block 159
            v210 = 0.0f;
            v211 = 0.0f;
        }
        // block 209
        uint v214 = instanceLayers.x;
        uint v215 = v214 >> 16u;
        bool v216 = 0u != v215;
        if (v216)
        {
            // block 218
            uint v219 = v215 << 6u;
            uint v220 = v219 + 36u;
            uint v221 = v9 >> 24u;
            uint v222 = v221 & 12u;
            uint v223 = v220 + v222;
            uint4 v224 = uint4(T2.Load(v223), 0u, 0u, 0u);
            uint v225 = v224.x;
            bool v226 = 0u != v225;
            if (v226)
            {
                // block 228
                uint v229 = v219 + v222;
                uint4 v230 = T2.Load4(v229);
                uint v231 = v230.x;
                uint v232 = v231 & 255u;
                bool v233 = v232 == 1u;
                float v234 = v233 ? v76 : v77;
                bool v235 = v232 > 3u;
                float v236 = v235 ? v145 : v147;
                bool v237 = v232 > 2u;
                float v238 = v237 ? v236 : v234;
                float v239 = v233 ? v73 : v74;
                float v240 = v235 ? v146 : v148;
                float v241 = v237 ? v240 : v239;
                uint v242 = v230.y;
                uint v243 = v230.z;
                uint v244 = v230.w;
                float v245 = f16tof32(v242);
                uint v246 = v243 >> 16u;
                float v247 = f16tof32(v246);
                float v248 = mad(v241, v247, v245);
                uint v249 = v242 >> 16u;
                float v250 = f16tof32(v249);
                uint v251 = v244 >> 16u;
                float v252 = f16tof32(v251);
                float v253 = mad(v241, v252, v250);
                float v254 = f16tof32(v243);
                float v255 = mad(v238, v254, v248);
                float v256 = f16tof32(v244);
                float v257 = mad(v238, v256, v253);
                uint v258 = v225 & 0x07ffffffu;
                uint v259 = min(v258, TITLE_LIMIT);
                Texture2D<float4> h261 = ResourceDescriptorHeap[NonUniformResourceIndex(v259)];
                float4 v262 = h261.Sample(h132, float2(v255, v257));
                float v263 = v262.x;
                float v264 = v262.y;
                float v265 = -1.0f + v210;
                float v266 = mad(2.0f, v263, v265);
                float v267 = -1.0f + v211;
                float v268 = mad(2.0f, v264, v267);
                v270 = v266;
                v271 = v268;
            }
            else
            {
                // block 227
                v270 = v210;
                v271 = v211;
            }
        }
        else
        {
            // block 217
            v270 = v210;
            v271 = v211;
        }
        // block 269
        v274 = v270;
        v275 = v271;
    }
    // block 273
    float4 v284 = asfloat(cb128[15u]);
    float v285 = v284.y;
    float v286 = 1.0f - v285;
    float v287 = v286 - v102;
    uint v288 = v9 >> 4u;
    uint v289 = v288 & 12u;
    uint v290 = 308u + v289;
    float4 v293 = float4(T12.Load<float>(v290), 0.0f, 0.0f, 0.0f);
    float v294 = v293.x;
    uint v295 = v140 & 65556u;
    bool v296 = v295 == 65556u;
    uint v297 = v67 >> 16u;
    uint v298 = 255u & v143;
    uint v299 = v62 >> 16u;
    float v300 = i.color1.x;
    if (v296)
    {
        // block 704
        v706 = 0.0f;
        v707 = 0.0f;
    }
    else
    {
        // block 301
        uint v308 = instanceLayers.y;
        uint v309 = v9 >> 24u;
        uint v310 = v309 & 12u;
        uint v311 = 65535u & v308;
        uint v312 = v311 << 6u;
        uint v313 = v312 + v310;
        uint4 v314 = uint4(T2.Load(v313), 0u, 0u, 0u);
        uint v315 = v314.x;
        uint v316 = v315 & 255u;
        bool v317 = v316 == 1u;
        float v318 = v317 ? v76 : v77;
        bool v319 = v316 > 3u;
        float v320 = v319 ? v145 : v147;
        bool v321 = v316 > 2u;
        float v322 = v321 ? v320 : v318;
        float v323 = v317 ? v73 : v74;
        float v324 = v319 ? v146 : v148;
        float v325 = v321 ? v324 : v323;
        uint v326 = v9 >> 16u;
        uint v327 = v326 & 12u;
        uint v328 = v297 << 5u;
        uint v329 = v328 | 24u;
        uint v330 = v329 + v327;
        uint4 v331 = uint4(T6.Load(v330), 0u, 0u, 0u);
        uint v332 = v331.x;
        uint v333 = v332 & 131072u;
        bool v334 = v333 == 0u;
        if (v334)
        {
            // block 354
            v356 = 0u;
        }
        else
        {
            // block 335
            uint v336 = v9 >> 2u;
            uint v337 = v336 & 12u;
            uint v338 = 1024u + v337;
            uint4 v339 = uint4(T13.Load(v338), 0u, 0u, 0u);
            uint v340 = v339.x;
            uint v341 = v9 >> 22u;
            uint v342 = v341 & 12u;
            uint v343 = 2147483584u - v342;
            uint v344 = v340 + v298;
            uint v345 = v344 * 100u;
            uint v346 = v345 + 48u;
            uint v347 = min(v346, v343);
            uint v348 = v347 + v342;
            uint4 v349 = uint4(T3.Load(v348), 0u, 0u, 0u);
            uint v350 = v349.x;
            uint v351 = (v350 >> 3u) & 0x1u;
            bool v352 = 1u == v351;
            uint v353 = v352 ? 4294967295u : 0u;
            v356 = v353;
        }
        // block 355
        uint v361 = matDetail.y;
        uint v362 = v9 >> 28u;
        uint v363 = v362 & 12u;
        uint v364 = v299 * 1580u;
        uint v365 = v364 + 956u;
        uint v366 = v365 + v363;
        float4 v367 = float4(T0.Load<float>(v366), 0.0f, 0.0f, 0.0f);
        float v368 = v367.x;
        float2 layerScales = asfloat(T0.Load2(v364 + 484u + v363));
        float v372 = layerScales.x;
        uint v373 = v361 & 0x07ffffffu;
        uint v374 = min(v373, TITLE_LIMIT);
        Texture2D<float4> h376 = ResourceDescriptorHeap[v374];
        float v377 = v368 * v372;
        float v378 = v377 * v77;
        float v379 = v377 * v74;
        float4 v380 = h376.Sample(h96, float2(v378, v379));
        float v381 = v380.x;
        float v382 = v380.y;
        float v383 = v380.z;
        uint v384 = v140 & 65536u;
        bool v385 = v384 != 0u;
        if (v385)
        {
            // block 407
            v409 = 0.0f;
            v410 = 0.0f;
            v411 = 0.0f;
        }
        else
        {
            // block 386
            uint v391 = matLayers.y;
            float v395 = layerScales.y;
            float v396 = v368 * v395;
            uint v397 = v391 & 0x07ffffffu;
            uint v398 = min(v397, TITLE_LIMIT);
            Texture2D<float4> h400 = ResourceDescriptorHeap[v398];
            float v401 = v396 * v148;
            float v402 = v396 * v147;
            float4 v403 = h400.Sample(h96, float2(v402, v401));
            float v404 = v403.x;
            float v405 = v403.y;
            float v406 = v403.z;
            v409 = v404;
            v410 = v405;
            v411 = v406;
        }
        // block 408
        uint v412 = v140 & 4u;
        bool v413 = v412 != 0u;
        if (v413)
        {
            // block 428
            v430 = 0.0f;
            v431 = 0.0f;
            v432 = 0.0f;
        }
        else
        {
            // block 414
            uint v415 = v20 + 20u;
            uint v416 = min(v415, v19);
            uint v417 = v416 + v18;
            uint v419 = T4.Load(v417);
            uint v420 = v419 & 0x07ffffffu;
            uint v421 = min(v420, TITLE_LIMIT);
            Texture2D<float4> h423 = ResourceDescriptorHeap[v421];
            float4 v424 = h423.Sample(h96, float2(v145, v146));
            float v425 = v424.x;
            float v426 = v424.y;
            float v427 = v424.z;
            v430 = v425;
            v431 = v426;
            v432 = v427;
        }
        // block 429
        uint v433 = v364 + 528u;
        uint v434 = v433 + v363;
        float4 v435 = float4(T0.Load<float3>(v434), 0.0f);
        float v436 = v435.x;
        float v437 = v435.y;
        float v438 = v435.z;
        uint v439 = v364 + 512u;
        uint v440 = v439 + v363;
        float4 v441 = T0.Load<float4>(v440);
        float v442 = v441.x;
        float v443 = v441.y;
        float v444 = v441.z;
        float v445 = v441.w;
        uint v446 = v364 + 828u;
        uint v447 = v446 + v363;
        float4 v448 = T0.Load<float4>(v447);
        float v449 = v448.x;
        float v450 = v448.y;
        float v451 = v448.z;
        float v452 = v448.w;
        uint v453 = v364 + 844u;
        uint v454 = v453 + v363;
        float4 v455 = T0.Load<float4>(v454);
        float v456 = v455.x;
        float v457 = v455.y;
        float v458 = v455.z;
        float v459 = v455.w;
        // Reuse the same guarded ramp without changing the MAD order.
        float v475 = materialRamp(v300, v435.xy);
        float v485 = materialRamp(v300, v441.zw);
        float v489 = materialRamp(v300, v441.xy);
        bool v490 = v450 == 0.0f;
        float v491 = log2(v475);
        float v492 = v450 * v491;
        float v493 = v490 ? 0.0f : v492;
        uint v494 = v364 + 392u;
        uint v495 = v494 + v363;
        float4 v496 = T0.Load<float4>(v495);
        float v497 = v496.x;
        float v498 = v496.y;
        float v499 = v496.z;
        float v500 = v496.w;
        uint v501 = v364 + 352u;
        uint v502 = v501 + v363;
        float4 v503 = float4(T0.Load<float>(v502), 0.0f, 0.0f, 0.0f);
        float v504 = v503.x;
        bool v505 = v459 == 0.0f;
        if (v505)
        {
            v525 = 0.0f;
        }
        else
        {
            // block 506
            uint v507 = v364 + 496u;
            uint v508 = v507 + v363;
            float4 v509 = float4(T0.Load<float2>(v508), 0.0f, 0.0f);
            float v510 = v509.x;
            float v511 = v509.y;
            float v512 = v300 - v510;
            bool v513 = v512 == 0.0f;
            float v514 = v511 - v510;
            float v515 = 1.0f / v514;
            float v516 = v512 * v515;
            float v517 = v513 ? 0.0f : v516;
            float v518 = saturate(v517);
            float v519 = v518 * v518;
            float v520 = mad(-2.0f, v518, 3.0f);
            float v521 = v519 * v520;
            float v522 = log2(v521);
            float v523 = v459 * v522;
            v525 = v523;
        }
        // block 524
        bool v526 = v452 == 0.0f;
        float v527 = log2(v485);
        float v528 = v452 * v527;
        float v529 = v526 ? 0.0f : v528;
        bool v530 = v457 == 0.0f;
        float v531 = log2(v489);
        float v532 = v457 * v531;
        float v533 = v530 ? 0.0f : v532;
        float v534 = exp2(v493);
        float v535 = v534 * v381;
        bool v536 = v381 == 0.0f;
        float v537 = v536 ? 0.0f : v535;
        float v538 = v449 * v537;
        bool v539 = v382 == 0.0f;
        float v540 = exp2(v529);
        float v541 = v540 * v382;
        float v542 = v539 ? 0.0f : v541;
        bool v543 = 4294967295u == v356;
        float v544 = v543 ? 0.0f : 1.0f;
        float v545 = v381 * v544;
        float v546 = v504 * v545;
        float v547 = v497 * v538;
        float v548 = max(v547, v546);
        float v549 = exp2(v525);
        float v550 = v549 * v383;
        bool v551 = v383 == 0.0f;
        float v552 = v551 ? 0.0f : v550;
        float v553 = exp2(v533);
        float v554 = v553 * v383;
        float v555 = v551 ? 0.0f : v554;
        float v556 = v456 * v555;
        float v557 = v458 * v552;
        float v558 = v451 * v542;
        float v559 = v499 * v556;
        float v560 = v500 * v557;
        float v561 = v498 * v558;
        bool v562 = v384 == 0u;
        if (v562)
        {
            // block 564
            float v565 = i.color1.y;
            float v566 = 0.5f - v565;
            float v567 = v566 * 2.0f;
            float v568 = saturate(v567);
            float v569 = -0.5f + v409;
            float v570 = v568 * v569;
            float v571 = -0.5f + v410;
            float v572 = -0.75f + v565;
            float v573 = v572 * 4.0f;
            float v574 = saturate(v573);
            float v575 = v574 * v571;
            float v576 = -0.5f + v411;
            float v577 = v565 + -0.5f;
            float v578 = v577 * 2.0f;
            float v579 = saturate(v578);
            float v580 = v579 * v576;
            v582 = v580;
            v583 = v570;
            v584 = v575;
        }
        else
        {
            // block 563
            v582 = 0.0f;
            v583 = 0.0f;
            v584 = 0.0f;
        }
        // block 581
        bool v585 = v412 == 0u;
        float v586 = i.color1.z;
        if (v585)
        {
            // block 588
            uint v589 = v364 + 736u;
            uint v590 = v589 + v363;
            uint4 v591 = uint4(T0.Load2(v590), 0u, 0u);
            uint v592 = v591.x;
            uint v593 = v591.y;
            bool v594 = v593 == 1u;
            float v595 = v594 ? v431 : v430;
            bool v596 = v592 == 1u;
            float v597 = v596 ? v431 : v430;
            bool v598 = v592 == 2u;
            float v599 = v598 ? v432 : v597;
            bool v600 = v593 == 2u;
            float v601 = v600 ? v432 : v595;
            float v602 = -0.5f + v599;
            float v603 = v586 + -0.5f;
            float v604 = v603 * 2.0f;
            float v605 = saturate(v604);
            float v606 = v602 * v605;
            float v607 = -0.5f + v601;
            float v608 = 0.5f - v586;
            float v609 = v608 * 2.0f;
            float v610 = saturate(v609);
            float v611 = v607 * v610;
            v613 = v611;
            v614 = v606;
        }
        else
        {
            // block 587
            v613 = 0.0f;
            v614 = 0.0f;
        }
        // block 612
        uint v615 = v364 + 552u;
        uint v616 = v615 + v363;
        float4 v617 = float4(T0.Load<float>(v616), 0.0f, 0.0f, 0.0f);
        float v618 = v617.x;
        uint v619 = v364 + 440u;
        uint v620 = v619 + v363;
        float4 v621 = float4(T0.Load<float2>(v620), 0.0f, 0.0f);
        float v622 = v621.x;
        float v623 = v621.y;
        uint v624 = v364 + 412u;
        uint v625 = v624 + v363;
        float4 v626 = T0.Load<float4>(v625);
        float v627 = v626.x;
        float v628 = v626.y;
        float v629 = v626.z;
        float v630 = v626.w;
        float v631 = -v618;
        float v632 = 1.0f - v109;
        float v633 = mad(v632, v586, v631);
        bool v634 = v633 == 0.0f;
        float v635 = 1.0f - v618;
        float v636 = 1.0f / v635;
        float v637 = v633 * v636;
        float v638 = v634 ? 0.0f : v637;
        float v639 = max(v561, v559);
        float v640 = saturate(v638);
        float v641 = v623 * v640;
        float v642 = max(v548, v641);
        float v643 = max(v642, v639);
        float v644 = mad(v627, v614, v643);
        float v645 = mad(v622, v613, v644);
        float v646 = mad(v628, v583, v645);
        float v647 = mad(v629, v584, v646);
        float v648 = mad(v630, v582, v647);
        uint v649 = v140 & 131072u;
        bool v650 = v649 == 0u;
        bool v651 = 0u != v311;
        bool v652 = v650 && v651;
        bool v653 = v652 != true;
        float v654 = saturate(v648);
        if (v653)
        {
            // block 691
            v693 = v654;
        }
        else
        {
            // block 655
            uint v656 = v312 + 36u;
            uint v657 = v656 + v310;
            uint4 v658 = uint4(T2.Load(v657), 0u, 0u, 0u);
            uint v659 = v658.x;
            bool v660 = 0u != v659;
            if (v660)
            {
                // block 662
                uint v663 = v312 + 4u;
                uint v664 = v663 + v310;
                uint4 v665 = uint4(T2.Load3(v664), 0u);
                uint v666 = v665.x;
                uint v667 = v665.y;
                uint v668 = v665.z;
                float v669 = f16tof32(v666);
                uint v670 = v667 >> 16u;
                float v671 = f16tof32(v670);
                float v672 = mad(v325, v671, v669);
                uint v673 = v666 >> 16u;
                float v674 = f16tof32(v673);
                uint v675 = v668 >> 16u;
                float v676 = f16tof32(v675);
                float v677 = mad(v325, v676, v674);
                float v678 = f16tof32(v667);
                float v679 = mad(v322, v678, v672);
                float v680 = f16tof32(v668);
                float v681 = mad(v322, v680, v677);
                uint v682 = v659 & 0x07ffffffu;
                uint v683 = min(v682, TITLE_LIMIT);
                Texture2D<float4> h685 = ResourceDescriptorHeap[NonUniformResourceIndex(v683)];
                float4 v686 = h685.Sample(h132, float2(v679, v681));
                float v687 = v686.x;
                float v688 = -1.0f + v654;
                float v689 = mad(v687, 2.0f, v688);
                float v690 = saturate(v689);
                v693 = v690;
            }
            else
            {
                // block 661
                v693 = v654;
            }
        }
        // block 692
        uint v694 = v364 + 700u;
        uint v695 = v694 + v363;
        float4 v696 = float4(T0.Load<float2>(v695), 0.0f, 0.0f);
        float v697 = v696.x;
        float v698 = v696.y;
        float v699 = v698 - v697;
        float v700 = max(v693, v560);
        float v701 = mad(v699, v700, v697);
        float v702 = v438 * v701;
        float v703 = v438 * v560;
        v706 = v703;
        v707 = v702;
    }
    // block 705
    uint v708 = v140 & 16384u;
    bool v709 = v708 != 0u;
    if (v709)
    {
        // block 788
        v790 = v274;
        v791 = v275;
        v792 = 0.0f;
        v793 = 0.0f;
    }
    else
    {
        // block 710
        uint v717 = instanceLayers.y;
        uint v718 = v717 >> 16u;
        bool v719 = 0u != v718;
        if (v719)
        {
            // block 721
            uint v722 = v718 << 6u;
            uint v723 = v722 + 36u;
            uint v724 = v9 >> 24u;
            uint v725 = v724 & 12u;
            uint v726 = v723 + v725;
            uint4 v727 = uint4(T2.Load(v726), 0u, 0u, 0u);
            uint v728 = v727.x;
            bool v729 = 0u != v728;
            if (v729)
            {
                // block 731
                uint v732 = v722 + v725;
                uint4 v733 = T2.Load4(v732);
                uint v734 = v733.x;
                uint v735 = v734 & 255u;
                bool v736 = v735 == 1u;
                float v737 = v736 ? v76 : v77;
                bool v738 = v735 > 3u;
                float v739 = v738 ? v145 : v147;
                bool v740 = v735 > 2u;
                float v741 = v740 ? v739 : v737;
                float v742 = v736 ? v73 : v74;
                float v743 = v738 ? v146 : v148;
                float v744 = v740 ? v743 : v742;
                uint v745 = v733.y;
                uint v746 = v733.z;
                uint v747 = v733.w;
                float v748 = f16tof32(v745);
                uint v749 = v746 >> 16u;
                float v750 = f16tof32(v749);
                float v751 = mad(v744, v750, v748);
                uint v752 = v745 >> 16u;
                float v753 = f16tof32(v752);
                uint v754 = v747 >> 16u;
                float v755 = f16tof32(v754);
                float v756 = mad(v744, v755, v753);
                float v757 = f16tof32(v746);
                float v758 = mad(v741, v757, v751);
                float v759 = f16tof32(v747);
                float v760 = mad(v741, v759, v756);
                uint v761 = v728 & 0x07ffffffu;
                uint v762 = min(v761, TITLE_LIMIT);
                Texture2D<float4> h764 = ResourceDescriptorHeap[NonUniformResourceIndex(v762)];
                float4 v765 = h764.Sample(h132, float2(v758, v760));
                float v766 = v765.x;
                float v767 = v765.y;
                float v768 = v765.z;
                float v769 = v768 + -0.5f;
                float v770 = v769 * 2.0f;
                float v771 = saturate(v770);
                bool v772 = asfloat(0x3f666666u) > v771;
                bool v773 = asfloat(0x3dcccccdu) < v771;
                bool v774 = v772 && v773;
                float v775 = -1.0f + v274;
                float v776 = mad(2.0f, v766, v775);
                float v777 = v774 ? v776 : v274;
                float v778 = -1.0f + v275;
                float v779 = mad(2.0f, v767, v778);
                float v780 = v774 ? v779 : v275;
                float v781 = v768 + v768;
                float v782 = saturate(v781);
                v784 = v777;
                v785 = v780;
                v786 = v782;
                v787 = v771;
            }
            else
            {
                // block 730
                v784 = v274;
                v785 = v275;
                v786 = 0.0f;
                v787 = 0.0f;
            }
        }
        else
        {
            // block 720
            v784 = v274;
            v785 = v275;
            v786 = 0.0f;
            v787 = 0.0f;
        }
        // block 783
        v790 = v784;
        v791 = v785;
        v792 = v786;
        v793 = v787;
    }
    // block 789
    uint v794 = v9 >> 28u;
    uint v795 = v794 & 12u;
    uint v796 = v299 * 1580u;
    uint v797 = v796 + 956u;
    uint v798 = v797 + v795;
    float4 v799 = float4(T0.Load<float>(v798), 0.0f, 0.0f, 0.0f);
    float v800 = v799.x;
    uint v801 = v9 >> 2u;
    uint v802 = v801 & 12u;
    uint v803 = 1024u + v802;
    uint4 v804 = uint4(T13.Load(v803), 0u, 0u, 0u);
    uint v805 = v804.x;
    float4 v806 = asfloat(cb128[13u]);
    float v807 = v806.y;
    float v808 = abs(v807);
    bool v809 = v808 > 0.0f;
    uint v810 = v9 >> 22u;
    uint v811 = v810 & 12u;
    uint v812 = 2147483584u - v811;
    uint v813 = v805 + v298;
    uint v814 = v813 * 100u;
    uint v815 = v814 + 20u;
    uint v816 = min(v815, v812);
    uint v817 = v816 + v811;
    uint4 paintControl = T3.Load4(rawAddress(v814 + 48u, v811));
    uint4 paintScale = T3.Load4(v817);
    uint v819 = paintScale.x;
    uint v820 = v814 + 36u;
    uint v821 = min(v820, v812);
    uint v822 = v821 + v811;
    uint2 paintRange = T3.Load2(v822);
    uint v824 = paintRange.x;
    float v825 = f16tof32(v819);
    float v826 = v800 * v825;
    float v827 = v826 * v77;
    uint v828 = (v819 >> 16u) & 0xffu;
    float v829 = float(v828);
    float v830 = mad(asfloat(0x3b808081u), v829, v827);
    float v831 = f16tof32(v824);
    float v832 = v800 * v831;
    float v833 = v832 * v77;
    uint v834 = (v824 >> 16u) & 0xffu;
    float v835 = float(v834);
    float v836 = mad(asfloat(0x3b808081u), v835, v833);
    float v837 = v832 * v74;
    uint v838 = v824 >> 24u;
    float v839 = float(v838);
    float v840 = mad(asfloat(0x3b808081u), v839, v837);
    float v841 = v826 * v74;
    uint v842 = v819 >> 24u;
    float v843 = float(v842);
    float v844 = mad(asfloat(0x3b808081u), v843, v841);
    uint v845 = v41 & 0x07ffffffu;
    uint v846 = min(v845, TITLE_LIMIT);
    Texture2D<float4> h848 = ResourceDescriptorHeap[v846];
    float v849 = v809 ? v126 : 0.0f;
    float v850 = v809 ? v136 : 0.0f;
    uint v851 = v140 & 512u;
    bool v852 = v851 != 0u;
    float v853 = i.color0.x;
    float v854 = i.color0.y;
    float v855 = i.color0.z;
    if (v852)
    {
        // block 1272
        v1274 = v790;
        v1275 = v791;
        v1276 = v850;
        v1277 = v849;
        v1278 = 0u;
        v1279 = 0.0f;
        v1280 = v793;
        v1281 = 0.0f;
    }
    else
    {
        // block 856
        uint v857 = v810 & 12u;
        uint v858 = 2147483584u - v857;
        uint v859 = v813 * 100u;
        uint v864 = paintControl.x;
        uint v865 = 1u & v864;
        bool v866 = 1u == v865;
        bool v867 = 1.0f > v707;
        bool v868 = v866 && v867;
        if (v868)
        {
            // block 870
            uint v875 = paintScale.y;
            uint v880 = paintScale.z;
            uint v885 = paintScale.w;
            uint v890 = paintControl.y;
            uint v891 = v859 + 64u;
            uint v892 = min(v891, v858);
            uint v893 = v892 + v857;
            uint2 paintLow = T3.Load2(v893);
            uint v895 = paintLow.x;
            uint v900 = paintLow.y;
            uint v901 = v859 + 80u;
            uint v902 = min(v901, v858);
            uint v903 = v902 + v857;
            uint3 paintHigh = T3.Load3(v903);
            uint v905 = paintHigh.x;
            uint v910 = paintHigh.y;
            uint v915 = paintHigh.z;
            float4 v916 = h848.Sample(h96, float2(v836, v840));
            float v917 = v916.x;
            float v918 = v916.y;
            float v919 = v916.z;
            uint v920 = v794 & 12u;
            uint v921 = v796 + 544u;
            uint v922 = v921 + v920;
            float4 v923 = float4(T0.Load<float>(v922), 0.0f, 0.0f, 0.0f);
            float v924 = v923.x;
            uint v925 = v875 & 255u;
            float v926 = float(v925);
            uint v927 = v880 & 255u;
            float v928 = float(v927);
            float v929 = mad(v926, v917, v928);
            float v930 = v853 * asfloat(0x3b808081u);
            float v931 = v930 * v929;
            uint v932 = (v880 >> 8u) & 0xffu;
            float v933 = float(v932);
            uint v934 = (v875 >> 8u) & 0xffu;
            float v935 = float(v934);
            float v936 = mad(v935, v918, v933);
            float v937 = v854 * asfloat(0x3b808081u);
            float v938 = v937 * v936;
            uint v939 = (v875 >> 16u) & 0xffu;
            float v940 = float(v939);
            uint v941 = (v880 >> 16u) & 0xffu;
            float v942 = float(v941);
            float v943 = mad(v940, v919, v942);
            float v944 = v855 * asfloat(0x3b808081u);
            float v945 = v944 * v943;
            float3 powers = paintPowers(v885);
            float v952 = powers.y;
            float v954 = saturate(v938);
            float v955 = log2(v954);
            float v956 = v955 * v952;
            float v957 = v956;
            float v964 = powers.x;
            float v966 = saturate(v931);
            float v967 = log2(v966);
            float v968 = v967 * v964;
            float v969 = v968;
            float v976 = powers.z;
            float v978 = saturate(v945);
            float v979 = log2(v978);
            float v980 = v979 * v976;
            float v981 = v980;
            float v982 = exp2(v969);
            float v983 = saturate(v982);
            uint v984 = v895 & 255u;
            float v985 = float(v984);
            float v986 = mad(asfloat(0xbb808081u), v985, v983);
            uint v987 = (v895 >> 8u) & 0xffu;
            float v988 = float(v987);
            float v990 = perRange(v988);
            float v991 = v990 * v986;
            float v992 = exp2(v957);
            float v993 = saturate(v992);
            uint v994 = v900 & 255u;
            float v995 = float(v994);
            float v996 = mad(asfloat(0xbb808081u), v995, v993);
            uint v997 = (v900 >> 8u) & 0xffu;
            float v998 = float(v997);
            float v1000 = perRange(v998);
            float v1001 = v1000 * v996;
            uint v1002 = v910 & 255u;
            float v1003 = float(v1002);
            float v1004 = mad(asfloat(0xbb808081u), v1003, v993);
            uint v1005 = v905 & 255u;
            float v1006 = float(v1005);
            float v1007 = mad(asfloat(0xbb808081u), v1006, v983);
            float v1008 = saturate(v1001);
            float v1009 = saturate(v991);
            float v1010 = v1008 + v1009;
            float v1011 = exp2(v981);
            float v1012 = saturate(v1011);
            uint v1013 = (v900 >> 16u) & 0xffu;
            float v1014 = float(v1013);
            float v1015 = mad(asfloat(0xbb808081u), v1014, v1012);
            uint v1016 = v900 >> 24u;
            float v1017 = float(v1016);
            float v1019 = perRange(v1017);
            float v1020 = v1015 * v1019;
            uint v1021 = (v910 >> 16u) & 0xffu;
            float v1022 = float(v1021);
            float v1023 = mad(asfloat(0xbb808081u), v1022, v1012);
            uint v1024 = (v895 >> 16u) & 0xffu;
            float v1025 = float(v1024);
            float v1026 = mad(asfloat(0xbb808081u), v1025, -0.0f);
            float v1027 = f16tof32(v890);
            float v1028 = mad(v1027, v110, v1026);
            uint v1029 = v895 >> 24u;
            float v1030 = float(v1029);
            float v1032 = perRange(v1030);
            float v1033 = v1028 * v1032;
            float v1034 = saturate(v1020);
            float v1035 = v1010 + v1034;
            uint v1036 = (v905 >> 8u) & 0xffu;
            float v1037 = float(v1036);
            float v1039 = perRange(v1037);
            float v1040 = v1039 * v1007;
            uint v1041 = (v910 >> 8u) & 0xffu;
            float v1042 = float(v1041);
            float v1044 = perRange(v1042);
            float v1045 = v1044 * v1004;
            uint v1046 = (v905 >> 16u) & 0xffu;
            float v1047 = float(v1046);
            float v1048 = mad(asfloat(0xbb808081u), v1047, -0.0f);
            float v1049 = mad(v1027, v110, v1048);
            float v1050 = saturate(v1035);
            float v1051 = saturate(v1033);
            float v1052 = v1051 + v1050;
            uint v1053 = v910 >> 24u;
            float v1054 = float(v1053);
            float v1056 = perRange(v1054);
            float v1057 = v1023 * v1056;
            uint v1058 = (v915 >> 8u) & 0xffu;
            float v1059 = float(v1058);
            float v1061 = perRange(v1059);
            float v1062 = v1045 * v1061;
            uint v1063 = v915 & 255u;
            float v1064 = float(v1063);
            float v1066 = perRange(v1064);
            float v1067 = v1040 * v1066;
            float v1068 = saturate(v1052);
            float v1069 = max(v793, v1068);
            uint v1070 = v905 >> 24u;
            float v1071 = float(v1070);
            float v1073 = perRange(v1071);
            float v1074 = v1049 * v1073;
            float v1075 = saturate(v1067);
            float v1076 = saturate(v1062);
            float v1077 = v1076 + v1075;
            uint v1078 = (v915 >> 16u) & 0xffu;
            float v1079 = float(v1078);
            float v1081 = perRange(v1079);
            float v1082 = v1057 * v1081;
            float v1083 = v924 * v1069;
            uint v1084 = v915 >> 24u;
            float v1085 = float(v1084);
            float v1087 = perRange(v1085);
            float v1088 = v1074 * v1087;
            float v1089 = saturate(v1082);
            float v1090 = v1077 + v1089;
            float v1091 = saturate(v1090);
            float v1092 = saturate(v1088);
            float v1093 = max(v1091, v1092);
            float v1094 = v993 + v983;
            float v1095 = v1094 + v1012;
            float v1096 = saturate(v1095);
            uint v1097 = asuint(v1096);
            bool v1098 = 0u != v1097;
            float v1099 = saturate(v1083);
            if (v1098)
            {
                // block 1101
                uint v1102 = 131072u & v864;
                bool v1103 = 0u == v1102;
                if (v1103)
                {
                    // block 1105
                    // Quad lanes (1-0, 2-0) are the coarse UV derivatives.
                    float2 uv = float2(v836, v840);
                    float2 extent = max(abs(ddx_coarse(uv)), abs(ddy_coarse(uv)));
                    float v1121 = extent.x;
                    float v1129 = extent.y;
                    float v1130 = v1121 * v1121;
                    float v1131 = mad(v1129, v1129, v1130);
                    float v1132 = sqrt(v1131);
                    float v1133 = v1132 + v836;
                    float4 v1134 = h848.Sample(h96, float2(v1133, v840));
                    float v1135 = v1134.x;
                    float v1136 = v1134.y;
                    float v1137 = v1134.z;
                    float v1138 = v1132 + v840;
                    float4 v1139 = h848.Sample(h96, float2(v836, v1138));
                    float v1140 = v1139.x;
                    float v1141 = v1139.y;
                    float v1142 = v1139.z;
                    uint v1147 = paintRange.y;
                    float v1148 = mad(v935, v1141, v933);
                    float v1149 = mad(v926, v1140, v928);
                    float v1150 = mad(v940, v1142, v942);
                    float v1151 = v854 * asfloat(0x3b808081u);
                    float v1152 = v1151 * v1148;
                    float v1153 = v853 * asfloat(0x3b808081u);
                    float v1154 = v1153 * v1149;
                    float v1155 = v855 * asfloat(0x3b808081u);
                    float v1156 = v1155 * v1150;
                    float v1157 = saturate(v1152);
                    float v1158 = log2(v1157);
                    float v1159 = v1158 * v952;
                    float v1160 = v1159;
                    float v1161 = saturate(v1154);
                    float v1162 = log2(v1161);
                    float v1163 = v1162 * v964;
                    float v1164 = v1163;
                    float v1165 = saturate(v1156);
                    float v1166 = log2(v1165);
                    float v1167 = v1166 * v976;
                    float v1168 = v1167;
                    float v1169 = mad(v926, v1135, v928);
                    float v1170 = v1153 * v1169;
                    float v1171 = saturate(v1170);
                    float v1172 = log2(v1171);
                    float v1173 = v1172 * v964;
                    float v1174 = v1173;
                    float v1175 = exp2(v1174);
                    float v1176 = saturate(v1175);
                    float v1177 = mad(v935, v1136, v933);
                    float v1178 = v1151 * v1177;
                    float v1179 = saturate(v1178);
                    float v1180 = log2(v1179);
                    float v1181 = v1180 * v952;
                    float v1182 = v1181;
                    float v1183 = exp2(v1182);
                    float v1184 = saturate(v1183);
                    float v1185 = v1184 + v1176;
                    float v1186 = exp2(v1164);
                    float v1187 = saturate(v1186);
                    float v1188 = exp2(v1160);
                    float v1189 = saturate(v1188);
                    float v1190 = v1189 + v1187;
                    float v1191 = mad(v940, v1137, v942);
                    float v1192 = v1155 * v1191;
                    float v1193 = saturate(v1192);
                    float v1194 = log2(v1193);
                    float v1195 = v1194 * v976;
                    float v1196 = v1195;
                    float v1197 = exp2(v1196);
                    float v1198 = saturate(v1197);
                    float v1199 = v1185 + v1198;
                    float v1200 = exp2(v1168);
                    float v1201 = saturate(v1200);
                    float v1202 = v1190 + v1201;
                    float v1203 = saturate(v1202);
                    uint v1204 = (v1147 >> 16u) & 0xffu;
                    float v1205 = float(v1204);
                    float v1206 = mad(asfloat(0xbb808081u), v1205, v1203);
                    uint v1207 = v1147 >> 24u;
                    float v1208 = float(v1207);
                    float v1209 = v1208 - v1205;
                    float v1211 = perRange(v1209);
                    float v1212 = v1206 * v1211;
                    float v1213 = saturate(v1212);
                    float v1214 = mad(asfloat(0xbb808081u), v1205, v1096);
                    float v1215 = v1214 * v1211;
                    float v1216 = saturate(v1215);
                    float v1217 = v1213 - v1216;
                    float v1218 = asfloat(0x38d1b717u) + v1132;
                    float v1219 = 1.0f / v1218;
                    float v1220 = asfloat(0x3c23d70bu) * v1219;
                    float v1221 = v1220 * v1217;
                    float v1222 = saturate(v1199);
                    float v1223 = mad(asfloat(0xbb808081u), v1205, v1222);
                    float v1224 = v1223 * v1211;
                    float v1225 = saturate(v1224);
                    float v1226 = v1225 - v1216;
                    float v1227 = 10.0f * v1226;
                    float v1228 = asfloat(0x3a83126fu) * v1219;
                    float v1229 = v1227 * v1228;
                    float v1230 = f16tof32(v1147);
                    float v1231 = mad(v1221, v1230, v791);
                    float v1232 = mad(v1229, v1230, v790);
                    float v1233 = mad(v1229, v1230, v850);
                    float v1234 = mad(v1221, v1230, v849);
                    v1236 = v1232;
                    v1237 = v1231;
                    v1238 = v1233;
                    v1239 = v1234;
                    v1240 = 0u;
                    v1241 = v1214;
                }
                else
                {
                    // block 1104
                    v1236 = v790;
                    v1237 = v791;
                    v1238 = v850;
                    v1239 = v849;
                    v1240 = v1102;
                    v1241 = v1096;
                }
                // block 1235
                if (v1103)
                {
                    // block 1262
                    v1264 = v1236;
                    v1265 = v1237;
                    v1266 = v1238;
                    v1267 = v1239;
                    v1268 = v1240;
                    v1269 = v1093;
                    v1270 = v1083;
                    v1271 = v1099;
                }
                else
                {
                    // block 1242
                    uint v1247 = paintRange.y;
                    uint v1248 = v1247 >> 24u;
                    float v1249 = float(v1248);
                    uint v1250 = (v1247 >> 16u) & 0xffu;
                    float v1251 = float(v1250);
                    float v1252 = v1249 - v1251;
                    float v1254 = perRange(v1252);
                    float v1255 = mad(asfloat(0xbb808081u), v1251, v1241);
                    float v1256 = v1255 * v1254;
                    float v1257 = f16tof32(v1247);
                    float v1258 = -v1257;
                    float v1259 = saturate(v1256);
                    float v1260 = v1259 * v1258;
                    uint v1261 = asuint(v1260);
                    v1264 = v1236;
                    v1265 = v1237;
                    v1266 = v1238;
                    v1267 = v1239;
                    v1268 = v1261;
                    v1269 = v1093;
                    v1270 = v1083;
                    v1271 = v1099;
                }
            }
            else
            {
                // block 1100
                v1264 = v790;
                v1265 = v791;
                v1266 = v850;
                v1267 = v849;
                v1268 = 0u;
                v1269 = v1093;
                v1270 = v1083;
                v1271 = v1099;
            }
        }
        else
        {
            // block 869
            v1264 = v790;
            v1265 = v791;
            v1266 = v850;
            v1267 = v849;
            v1268 = 0u;
            v1269 = 0.0f;
            v1270 = v793;
            v1271 = 0.0f;
        }
        // block 1263
        v1274 = v1264;
        v1275 = v1265;
        v1276 = v1266;
        v1277 = v1267;
        v1278 = v1268;
        v1279 = v1269;
        v1280 = v1270;
        v1281 = v1271;
    }
    // block 1273
    uint v1282 = v140 & 256u;
    bool v1283 = v1282 != 0u;
    if (v1283)
    {
        // block 1434
        v1436 = v792;
        v1437 = 0.0f;
    }
    else
    {
        // block 1284
        uint v1285 = v810 & 12u;
        uint v1286 = 2147483584u - v1285;
        uint v1287 = v813 * 100u;
        uint v1292 = paintControl.x;
        uint v1293 = 1u & v1292;
        bool v1294 = 1u == v1293;
        bool v1295 = 1.0f > v1281;
        bool v1296 = v1294 && v1295;
        if (v1296)
        {
            // block 1298
            uint v1303 = matDetail.z;
            uint v1304 = v1287 + 8u;
            uint v1305 = min(v1304, v1286);
            uint v1306 = v1305 + v1285;
            uint3 paintColor = T3.Load3(v1306);
            uint v1308 = paintColor.x;
            uint v1313 = paintColor.y;
            uint v1318 = paintColor.z;
            uint v1319 = v1287 + 72u;
            uint v1320 = min(v1319, v1286);
            uint v1321 = v1320 + v1285;
            uint4 v1322 = uint4(T3.Load(v1321), 0u, 0u, 0u);
            uint v1323 = v1322.x;
            uint v1324 = v794 & 12u;
            uint v1325 = v796 + 548u;
            uint v1326 = v1325 + v1324;
            float4 v1327 = float4(T0.Load<float>(v1326), 0.0f, 0.0f, 0.0f);
            float v1328 = v1327.x;
            uint v1329 = v1303 & 0x07ffffffu;
            uint v1330 = min(v1329, TITLE_LIMIT);
            Texture2D<float4> h1332 = ResourceDescriptorHeap[v1330];
            float4 v1333 = h1332.Sample(h96, float2(v830, v844));
            float v1334 = v1333.x;
            float v1335 = v1333.y;
            float v1336 = v1333.z;
            float4 v1337 = h848.Sample(h96, float2(v836, v840));
            float v1338 = v1337.x;
            float v1339 = v1337.y;
            float v1340 = v1337.z;
            uint v1341 = (v1292 >> 1u) & 0x1u;
            bool v1342 = 1u == v1341;
            float v1343 = v1342 ? v1338 : v1334;
            uint v1344 = v1313 & 255u;
            float v1345 = float(v1344);
            uint v1346 = v1308 & 255u;
            float v1347 = float(v1346);
            float v1348 = mad(v1347, v1343, v1345);
            float v1349 = v855 + v854;
            float v1350 = mad(asfloat(0xbb808081u), v1349, -0.0f);
            uint v1351 = (v1323 >> 16u) & 0xffu;
            float v1352 = float(v1351);
            float v1353 = mad(v1350, v1352, v853);
            float v1354 = asfloat(0x3b808081u) * v1348;
            float v1355 = saturate(v1353);
            float v1356 = v1354 * v1355;
            float v1357 = v1342 ? v1339 : v1335;
            uint v1358 = (v1313 >> 8u) & 0xffu;
            float v1359 = float(v1358);
            uint v1360 = (v1308 >> 8u) & 0xffu;
            float v1361 = float(v1360);
            float v1362 = mad(v1361, v1357, v1359);
            float v1363 = v1342 ? v1340 : v1336;
            uint v1364 = (v1313 >> 16u) & 0xffu;
            float v1365 = float(v1364);
            uint v1366 = (v1308 >> 16u) & 0xffu;
            float v1367 = float(v1366);
            float v1368 = mad(v1367, v1363, v1365);
            float v1369 = v854 * asfloat(0x3b808081u);
            float v1370 = v1369 * v1362;
            float v1371 = v855 * asfloat(0x3b808081u);
            float v1372 = v1371 * v1368;
            float3 powers = paintPowers(v1318);
            float v1379 = powers.x;
            float v1381 = saturate(v1356);
            float v1382 = log2(v1381);
            float v1383 = v1382 * v1379;
            float v1384 = v1383;
            float v1391 = powers.y;
            float v1393 = saturate(v1370);
            float v1394 = log2(v1393);
            float v1395 = v1394 * v1391;
            float v1396 = v1395;
            float v1403 = powers.z;
            float v1405 = saturate(v1372);
            float v1406 = log2(v1405);
            float v1407 = v1406 * v1403;
            float v1408 = v1407;
            float v1409 = exp2(v1396);
            float v1410 = saturate(v1409);
            float v1411 = exp2(v1384);
            float v1412 = saturate(v1411);
            float v1413 = v1410 + v1412;
            float v1414 = exp2(v1408);
            float v1415 = saturate(v1414);
            float v1416 = v1413 + v1415;
            float v1417 = saturate(v1416);
            float v1418 = max(v792, v1417);
            uint v1419 = (v1323 >> 8u) & 0xffu;
            float v1420 = float(v1419);
            float v1422 = perRange(v1420);
            uint v1423 = v1323 & 255u;
            float v1424 = float(v1423);
            float v1425 = mad(asfloat(0xbb808081u), v1424, v1418);
            float v1426 = v1425 * v1422;
            float v1427 = saturate(v1426);
            float v1428 = 1.0f - v1280;
            float v1429 = v1427 * v1428;
            float v1430 = v1328 * v1429;
            v1432 = v1418;
            v1433 = v1430;
        }
        else
        {
            // block 1297
            v1432 = v792;
            v1433 = 0.0f;
        }
        // block 1431
        v1436 = v1432;
        v1437 = v1433;
    }
    // block 1435
    SamplerState h1439 = SamplerDescriptorHeap[71u];
    float v1440 = 1.0f - v1280;
    uint v1441 = v140 & 4096u;
    bool v1442 = v1441 != 0u;
    float v1444 = v1440 - v1437;
    if (v1442)
    {
        // block 1753
        v2096 = 0u;
        v2097 = 0u;
        v2098 = 0u;
        v2099 = 0u;
        v2100 = 0.0f;
        v2101 = v118;
        v2102 = 0.0f;
        v2103 = v707;
        v2104 = v1280;
        v2105 = v1444;
        v2106 = v1437;
        v2107 = 0.0f;
        v2108 = 0.0f;
        v2109 = 0.0f;
        v2110 = 1.0f;
    }
    else
    {
        // block 1445
        uint v1452 = instanceLayers.z;
        uint v1453 = 65535u & v1452;
        bool v1454 = 0u != v1453;
        if (v1454)
        {
            // block 1456
            uint v1457 = v9 >> 24u;
            uint v1458 = v1457 & 12u;
            uint v1459 = v1453 << 6u;
            uint v1460 = v1459 + v1458;
            uint4 v1461 = T2.Load4(v1460);
            uint v1462 = v1461.x;
            uint v1463 = v1462 & 255u;
            bool v1464 = v1463 == 1u;
            float v1465 = v1464 ? v76 : v77;
            bool v1466 = v1463 > 3u;
            float v1467 = v1466 ? v145 : v147;
            bool v1468 = v1463 > 2u;
            float v1469 = v1468 ? v1467 : v1465;
            float v1470 = v1464 ? v73 : v74;
            float v1471 = v1466 ? v146 : v148;
            float v1472 = v1468 ? v1471 : v1470;
            uint v1473 = v1461.y;
            uint v1474 = v1461.z;
            uint v1475 = v1461.w;
            float v1476 = f16tof32(v1473);
            uint v1477 = v1474 >> 16u;
            float v1478 = f16tof32(v1477);
            float v1479 = mad(v1472, v1478, v1476);
            uint v1480 = v1473 >> 16u;
            float v1481 = f16tof32(v1480);
            uint v1482 = v1475 >> 16u;
            float v1483 = f16tof32(v1482);
            float v1484 = mad(v1472, v1483, v1481);
            float v1485 = f16tof32(v1474);
            float v1486 = mad(v1469, v1485, v1479);
            float v1487 = f16tof32(v1475);
            float v1488 = mad(v1469, v1487, v1484);
            bool v1489 = 1.0f > v1486;
            bool v1490 = 0.0f < v1486;
            bool v1491 = v1489 && v1490;
            bool v1492 = 0.0f < v1488;
            bool v1493 = v1492 && v1491;
            bool v1494 = 1.0f > v1488;
            bool v1495 = v1494 && v1493;
            if (v1495)
            {
                // block 1497
                uint3 layerParamsA = T2.Load3(v1459 + v1458 + 32u);
                uint v1501 = layerParamsA.y;
                bool v1502 = 0u != v1501;
                if (v1502)
                {
                    // block 1504
                    uint v1505 = v1501 & 0x07ffffffu;
                    uint v1506 = min(v1505, TITLE_LIMIT);
                    Texture2D<float4> h1508 = ResourceDescriptorHeap[NonUniformResourceIndex(v1506)];
                    float4 v1509 = h1508.Sample(h1439, float2(v1486, v1488));
                    float v1510 = v1509.x;
                    float v1511 = v1509.y;
                    float v1512 = v1509.z;
                    float v1513 = v1509.w;
                    uint v1514 = v1459 + 48u;
                    uint v1515 = v1514 + v1458;
                    float4 v1516 = float4(T2.Load<float>(v1515), 0.0f, 0.0f, 0.0f);
                    float v1517 = v1516.x;
                    float v1518 = abs(v1517);
                    bool v1519 = v1518 > 0.0f;
                    if (v1519)
                    {
                        // block 1546
                        uint v1547 = v1459 + 16u;
                        uint v1548 = v1547 + v1458;
                        uint4 v1549 = T2.Load4(v1548);
                        uint v1550 = v1549.x;
                        uint v1551 = v1549.y;
                        uint v1552 = v1549.z;
                        uint v1553 = v1549.w;
                        uint v1557 = layerParamsA.x;
                        uint v1558 = (v1551 >> 16u) & 0xffu;
                        float v1559 = float(v1558);
                        float v1560 = asfloat(0x3b808081u) * v1510;
                        float v1561 = v1560 * v1559;
                        uint v1562 = (v1552 >> 16u) & 0xffu;
                        float v1563 = float(v1562);
                        float v1564 = asfloat(0x3b808081u) * v1511;
                        float v1565 = v1564 * v1563;
                        uint v1566 = v1551 >> 24u;
                        float v1567 = float(v1566);
                        float v1568 = asfloat(0x3b808081u) * v1567;
                        float v1569 = v1568 * v1510;
                        uint v1570 = v1551 & 255u;
                        float v1571 = float(v1570);
                        float v1572 = v1560 * v1571;
                        float v1573 = v1572 * v1568;
                        uint v1574 = v1552 & 255u;
                        float v1575 = float(v1574);
                        float v1576 = v1564 * v1575;
                        uint v1577 = v1552 >> 24u;
                        float v1578 = float(v1577);
                        float v1579 = asfloat(0x3b808081u) * v1578;
                        float v1580 = mad(v1576, v1579, v1573);
                        uint v1581 = (v1551 >> 8u) & 0xffu;
                        float v1582 = float(v1581);
                        float v1583 = v1560 * v1582;
                        float v1584 = v1583 * v1568;
                        uint v1585 = (v1552 >> 8u) & 0xffu;
                        float v1586 = float(v1585);
                        float v1587 = v1564 * v1586;
                        float v1588 = mad(v1587, v1579, v1584);
                        float v1589 = v1561 * v1568;
                        float v1590 = mad(v1565, v1579, v1589);
                        float v1591 = mad(v1579, v1511, v1569);
                        float v1592 = v1579 * v1511;
                        uint v1593 = v1550 & 255u;
                        float v1594 = float(v1593);
                        float v1595 = v1594 * v1569;
                        uint v1596 = (v1550 >> 8u) & 0xffu;
                        float v1597 = float(v1596);
                        float v1598 = mad(v1597, v1592, v1595);
                        float v1599 = asfloat(0x3b808081u) * v1512;
                        uint v1600 = (v1553 >> 16u) & 0xffu;
                        float v1601 = float(v1600);
                        float v1602 = v1599 * v1601;
                        uint v1603 = (v1557 >> 8u) & 0xffu;
                        float v1604 = float(v1603);
                        float v1605 = asfloat(0x3b808081u) * v1604;
                        float v1606 = v1576 * v1579;
                        uint v1607 = v1557 & 255u;
                        float v1608 = float(v1607);
                        float v1609 = asfloat(0x3b808081u) * v1608;
                        float v1610 = v1609 * v1573;
                        float v1611 = mad(v1605, v1606, v1610);
                        uint v1612 = v1553 >> 24u;
                        float v1613 = float(v1612);
                        float v1614 = asfloat(0x3b808081u) * v1613;
                        float v1615 = v1614 * v1512;
                        uint v1616 = (v1550 >> 16u) & 0xffu;
                        float v1617 = float(v1616);
                        float v1618 = mad(v1617, v1615, v1598);
                        float v1619 = v1587 * v1579;
                        float v1620 = v1609 * v1584;
                        float v1621 = mad(v1605, v1619, v1620);
                        float v1622 = v1565 * v1579;
                        float v1623 = v1609 * v1589;
                        float v1624 = mad(v1605, v1622, v1623);
                        uint v1625 = v1553 & 255u;
                        float v1626 = float(v1625);
                        float v1627 = v1599 * v1626;
                        float v1628 = mad(v1627, v1614, v1580);
                        uint v1629 = (v1553 >> 8u) & 0xffu;
                        float v1630 = float(v1629);
                        float v1631 = v1599 * v1630;
                        float v1632 = mad(v1631, v1614, v1588);
                        float v1633 = mad(v1602, v1614, v1590);
                        float v1634 = asfloat(0x3b808081u) * v1444;
                        float v1635 = v1513 * v1618;
                        float v1636 = v1634 * v1635;
                        uint v1637 = (v1557 >> 16u) & 0xffu;
                        float v1638 = float(v1637);
                        float v1639 = asfloat(0x3b808081u) * v1638;
                        float v1640 = v1602 * v1614;
                        float v1641 = mad(v1639, v1640, v1624);
                        float v1642 = v1627 * v1614;
                        float v1643 = mad(v1639, v1642, v1611);
                        float v1644 = v1631 * v1614;
                        float v1645 = mad(v1639, v1644, v1621);
                        float v1646 = v1444 * v1513;
                        float v1647 = v1646 * v1641;
                        float v1648 = mad(v1614, v1512, v1591);
                        float v1649 = v1648 * v1513;
                        float v1650 = saturate(v1649);
                        uint v1651 = asuint(v1647);
                        float v1652 = v1646 * v1645;
                        uint v1653 = asuint(v1652);
                        float v1654 = v1646 * v1643;
                        uint v1655 = asuint(v1654);
                        float v1656 = v1633 * v1513;
                        float v1657 = saturate(v1656);
                        float v1658 = v1632 * v1513;
                        float v1659 = saturate(v1658);
                        float v1660 = v1628 * v1513;
                        float v1661 = saturate(v1660);
                        uint v1662 = asuint(v1636);
                        v1664 = v1653;
                        v1665 = v1655;
                        v1666 = v1662;
                        v1667 = v1651;
                        v1668 = v1661;
                        v1669 = v1659;
                        v1670 = v1657;
                        v1671 = v1650;
                    }
                    else
                    {
                        // block 1520
                        uint v1521 = v1459 + 16u;
                        uint v1522 = v1521 + v1458;
                        uint4 v1523 = uint4(T2.Load(v1522), 0u, 0u, 0u);
                        uint v1524 = v1523.x;
                        uint v1528 = layerParamsA.x;
                        uint v1529 = v1524 & 255u;
                        float v1530 = float(v1529);
                        float v1531 = asfloat(0x3b808081u) * v1513;
                        float v1532 = v1531 * v1530;
                        uint v1533 = v1528 & 255u;
                        float v1534 = float(v1533);
                        float v1535 = asfloat(0x3b808081u) * v1534;
                        float v1536 = v1512 * v1513;
                        float v1537 = v1535 * v1536;
                        uint v1538 = asuint(v1537);
                        float v1539 = v1511 * v1513;
                        float v1540 = v1535 * v1539;
                        uint v1541 = asuint(v1540);
                        float v1542 = v1510 * v1513;
                        float v1543 = v1535 * v1542;
                        uint v1544 = asuint(v1543);
                        uint v1545 = asuint(v1532);
                        v1664 = v1541;
                        v1665 = v1544;
                        v1666 = v1545;
                        v1667 = v1538;
                        v1668 = v1542;
                        v1669 = v1539;
                        v1670 = v1536;
                        v1671 = v1513;
                    }
                    // block 1663
                    float v1672 = 1.0f - v1671;
                    float v1673 = v1672 * v707;
                    uint v1674 = (v1462 >> 8u) & 0xffu;
                    bool v1675 = v1674 > 2u;
                    float v1676 = v1675 ? v1673 : v707;
                    bool v1677 = v1674 > 1u;
                    float v1678 = v1672 * v1280;
                    float v1679 = v1677 ? v1678 : v1280;
                    float v1680 = v1672 * v1437;
                    float v1681 = v1677 ? v1680 : v1437;
                    float v1682 = v1671 * v1670;
                    float v1683 = 1.0f - v1679;
                    float v1684 = v1683 - v1681;
                    float v1685 = v1684 * v1672;
                    bool v1686 = v1674 != 0u;
                    float v1687 = v1686 ? v1685 : v1684;
                    float v1688 = v1682 * v1684;
                    float v1689 = v1686 ? v1672 : 1.0f;
                    float v1690 = v1671 * v1669;
                    float v1691 = v1690 * v1684;
                    float v1692 = v1671 * v1668;
                    float v1693 = v1692 * v1684;
                    float v1694 = v1686 ? 1.0f : v1672;
                    v1696 = v1664;
                    v1697 = v1665;
                    v1698 = v1666;
                    v1699 = v1667;
                    v1700 = v1684;
                    v1701 = v1689;
                    v1702 = v1676;
                    v1703 = v1679;
                    v1704 = v1687;
                    v1705 = v1681;
                    v1706 = v1688;
                    v1707 = v1693;
                    v1708 = v1691;
                    v1709 = v1694;
                }
                else
                {
                    // block 1503
                    v1696 = 0u;
                    v1697 = 0u;
                    v1698 = 0u;
                    v1699 = 0u;
                    v1700 = v1444;
                    v1701 = 1.0f;
                    v1702 = v707;
                    v1703 = v1280;
                    v1704 = v1444;
                    v1705 = v1437;
                    v1706 = 0.0f;
                    v1707 = 0.0f;
                    v1708 = 0.0f;
                    v1709 = 1.0f;
                }
                // block 1695
                uint v1713 = layerParamsA.z;
                bool v1714 = 0u != v1713;
                if (v1714)
                {
                    // block 1716
                    uint v1717 = v1713 & 0x07ffffffu;
                    uint v1718 = min(v1717, TITLE_LIMIT);
                    Texture2D<float4> h1720 = ResourceDescriptorHeap[NonUniformResourceIndex(v1718)];
                    float4 v1721 = h1720.Sample(h132, float2(v1486, v1488));
                    float v1722 = v1721.x;
                    float v1723 = v1721.y;
                    float v1724 = v1721.z;
                    float v1725 = v1721.w;
                    float v1726 = v1502 ? v1709 : v1725;
                    float v1727 = v1726 * v1700;
                    float v1728 = v1724 - v118;
                    float v1729 = mad(v1727, v1728, v118);
                    float v1730 = v1727 * v1723;
                    float v1731 = v1727 * v1722;
                    v1733 = v1696;
                    v1734 = v1697;
                    v1735 = v1698;
                    v1736 = v1699;
                    v1737 = v1730;
                    v1738 = v1729;
                    v1739 = v1731;
                    v1740 = v1700;
                    v1741 = v1701;
                    v1742 = v1702;
                    v1743 = v1703;
                    v1744 = v1704;
                    v1745 = v1705;
                    v1746 = v1706;
                    v1747 = v1707;
                    v1748 = v1708;
                    v1749 = v1709;
                }
                else
                {
                    // block 1715
                    v1733 = v1696;
                    v1734 = v1697;
                    v1735 = v1698;
                    v1736 = v1699;
                    v1737 = 0.0f;
                    v1738 = v118;
                    v1739 = 0.0f;
                    v1740 = v1700;
                    v1741 = v1701;
                    v1742 = v1702;
                    v1743 = v1703;
                    v1744 = v1704;
                    v1745 = v1705;
                    v1746 = v1706;
                    v1747 = v1707;
                    v1748 = v1708;
                    v1749 = v1709;
                }
            }
            else
            {
                // block 1496
                v1733 = 0u;
                v1734 = 0u;
                v1735 = 0u;
                v1736 = 0u;
                v1737 = 0.0f;
                v1738 = v118;
                v1739 = 0.0f;
                v1740 = v1444;
                v1741 = 1.0f;
                v1742 = v707;
                v1743 = v1280;
                v1744 = v1444;
                v1745 = v1437;
                v1746 = 0.0f;
                v1747 = 0.0f;
                v1748 = 0.0f;
                v1749 = 1.0f;
            }
        }
        else
        {
            // block 1455
            v1733 = 0u;
            v1734 = 0u;
            v1735 = 0u;
            v1736 = 0u;
            v1737 = 0.0f;
            v1738 = v118;
            v1739 = 0.0f;
            v1740 = v1444;
            v1741 = 1.0f;
            v1742 = v707;
            v1743 = v1280;
            v1744 = v1444;
            v1745 = v1437;
            v1746 = 0.0f;
            v1747 = 0.0f;
            v1748 = 0.0f;
            v1749 = 1.0f;
        }
        // block 1732
        v1756 = v1733;
        v1757 = v1734;
        v1758 = v1735;
        v1759 = v1736;
        v1760 = v1737;
        v1761 = v1738;
        v1762 = v1739;
        v1763 = v1740;
        v1764 = v1741;
        v1765 = v1742;
        v1766 = v1743;
        v1767 = v1744;
        v1768 = v1745;
        v1769 = v1746;
        v1770 = v1747;
        v1771 = v1748;
        v1772 = v1749;
        // block 1755
        uint v1778 = instanceLayers.x;
        uint v1779 = 65535u & v1778;
        bool v1780 = 0u != v1779;
        if (v1780)
        {
            // block 1782
            uint v1783 = v9 >> 24u;
            uint v1784 = v1783 & 12u;
            uint v1785 = v1779 << 6u;
            uint v1786 = v1785 + v1784;
            uint4 layerTransform = T2.Load4(v1786);
            uint v1788 = layerTransform.x;
            uint v1789 = v1788 & 255u;
            bool v1790 = v1789 > 3u;
            float v1791 = v1790 ? v145 : v147;
            float v1792 = v1790 ? v146 : v148;
            bool v1793 = v1789 == 1u;
            float v1794 = v1793 ? v76 : v77;
            bool v1795 = v1789 > 2u;
            float v1796 = v1795 ? v1791 : v1794;
            float v1797 = v1793 ? v73 : v74;
            float v1798 = v1795 ? v1792 : v1797;
            uint v1802 = layerTransform.y;
            uint v1806 = layerTransform.z;
            uint v1810 = layerTransform.w;
            float v1811 = f16tof32(v1802);
            uint v1812 = v1806 >> 16u;
            float v1813 = f16tof32(v1812);
            float v1814 = mad(v1798, v1813, v1811);
            uint v1815 = v1802 >> 16u;
            float v1816 = f16tof32(v1815);
            uint v1817 = v1810 >> 16u;
            float v1818 = f16tof32(v1817);
            float v1819 = mad(v1798, v1818, v1816);
            float v1820 = f16tof32(v1806);
            float v1821 = mad(v1796, v1820, v1814);
            float v1822 = f16tof32(v1810);
            float v1823 = mad(v1796, v1822, v1819);
            bool v1824 = 1.0f > v1821;
            bool v1825 = 0.0f < v1821;
            bool v1826 = v1824 && v1825;
            bool v1827 = 0.0f < v1823;
            bool v1828 = v1827 && v1826;
            bool v1829 = 1.0f > v1823;
            bool v1830 = v1829 && v1828;
            if (v1830)
            {
                // block 1832
                uint3 layerParamsB = T2.Load3(v1785 + v1784 + 32u);
                uint v1836 = layerParamsB.y;
                bool v1837 = 0u != v1836;
                if (v1837)
                {
                    // block 1839
                    uint v1840 = v1836 & 0x07ffffffu;
                    uint v1841 = min(v1840, TITLE_LIMIT);
                    Texture2D<float4> h1843 = ResourceDescriptorHeap[NonUniformResourceIndex(v1841)];
                    float4 v1844 = h1843.Sample(h1439, float2(v1821, v1823));
                    float v1845 = v1844.x;
                    float v1846 = v1844.y;
                    float v1847 = v1844.z;
                    float v1848 = v1844.w;
                    uint v1849 = v1785 + 48u;
                    uint v1850 = v1849 + v1784;
                    float4 v1851 = float4(T2.Load<float>(v1850), 0.0f, 0.0f, 0.0f);
                    float v1852 = v1851.x;
                    float v1853 = abs(v1852);
                    bool v1854 = v1853 > 0.0f;
                    if (v1854)
                    {
                        // block 1877
                        uint v1878 = v1785 + 16u;
                        uint v1879 = v1878 + v1784;
                        uint4 v1880 = T2.Load4(v1879);
                        uint v1881 = v1880.x;
                        uint v1882 = v1880.y;
                        uint v1883 = v1880.z;
                        uint v1884 = v1880.w;
                        uint v1888 = layerParamsB.x;
                        uint v1889 = v1882 >> 24u;
                        float v1890 = float(v1889);
                        float v1891 = asfloat(0x3b808081u) * v1890;
                        float v1892 = v1891 * v1845;
                        uint v1893 = v1883 >> 24u;
                        float v1894 = float(v1893);
                        float v1895 = asfloat(0x3b808081u) * v1894;
                        float v1896 = mad(v1895, v1846, v1892);
                        uint v1897 = v1881 & 255u;
                        float v1898 = float(v1897);
                        float v1899 = v1898 * v1892;
                        float v1900 = v1895 * v1846;
                        uint v1901 = (v1881 >> 8u) & 0xffu;
                        float v1902 = float(v1901);
                        float v1903 = mad(v1902, v1900, v1899);
                        uint v1904 = (v1882 >> 16u) & 0xffu;
                        float v1905 = float(v1904);
                        float v1906 = asfloat(0x3b808081u) * v1845;
                        float v1907 = v1906 * v1905;
                        uint v1908 = (v1883 >> 16u) & 0xffu;
                        float v1909 = float(v1908);
                        float v1910 = asfloat(0x3b808081u) * v1846;
                        float v1911 = v1910 * v1909;
                        uint v1912 = (v1882 >> 8u) & 0xffu;
                        float v1913 = float(v1912);
                        float v1914 = v1906 * v1913;
                        float v1915 = v1914 * v1891;
                        uint v1916 = v1882 & 255u;
                        float v1917 = float(v1916);
                        float v1918 = v1906 * v1917;
                        float v1919 = v1918 * v1891;
                        uint v1920 = v1883 & 255u;
                        float v1921 = float(v1920);
                        float v1922 = v1910 * v1921;
                        float v1923 = mad(v1922, v1895, v1919);
                        uint v1924 = v1888 & 255u;
                        float v1925 = float(v1924);
                        float v1926 = asfloat(0x3b808081u) * v1925;
                        float v1927 = v1926 * v1919;
                        uint v1928 = (v1888 >> 8u) & 0xffu;
                        float v1929 = float(v1928);
                        float v1930 = asfloat(0x3b808081u) * v1929;
                        float v1931 = v1922 * v1895;
                        float v1932 = mad(v1930, v1931, v1927);
                        uint v1933 = (v1883 >> 8u) & 0xffu;
                        float v1934 = float(v1933);
                        float v1935 = v1910 * v1934;
                        float v1936 = mad(v1935, v1895, v1915);
                        float v1937 = v1935 * v1895;
                        float v1938 = v1926 * v1915;
                        float v1939 = mad(v1930, v1937, v1938);
                        float v1940 = v1911 * v1895;
                        float v1941 = v1907 * v1891;
                        float v1942 = v1926 * v1941;
                        float v1943 = mad(v1930, v1940, v1942);
                        uint v1944 = v1884 >> 24u;
                        float v1945 = float(v1944);
                        float v1946 = asfloat(0x3b808081u) * v1945;
                        float v1947 = mad(v1946, v1847, v1896);
                        float v1948 = v1946 * v1847;
                        uint v1949 = (v1881 >> 16u) & 0xffu;
                        float v1950 = float(v1949);
                        float v1951 = mad(v1950, v1948, v1903);
                        uint v1952 = (v1884 >> 16u) & 0xffu;
                        float v1953 = float(v1952);
                        float v1954 = asfloat(0x3b808081u) * v1847;
                        float v1955 = v1954 * v1953;
                        uint v1956 = (v1884 >> 8u) & 0xffu;
                        float v1957 = float(v1956);
                        float v1958 = v1954 * v1957;
                        float v1959 = mad(v1958, v1946, v1936);
                        uint v1960 = v1884 & 255u;
                        float v1961 = float(v1960);
                        float v1962 = v1954 * v1961;
                        float v1963 = v1962 * v1946;
                        uint v1964 = (v1888 >> 16u) & 0xffu;
                        float v1965 = float(v1964);
                        float v1966 = asfloat(0x3b808081u) * v1965;
                        float v1967 = mad(v1966, v1963, v1932);
                        float v1968 = v1958 * v1946;
                        float v1969 = mad(v1966, v1968, v1939);
                        float v1970 = v1955 * v1946;
                        float v1971 = mad(v1966, v1970, v1943);
                        float v1972 = v1772 * v1971;
                        float v1973 = v1767 * v1972;
                        float v1974 = v1947 * v1848;
                        float v1975 = saturate(v1974);
                        float v1976 = v1767 * v1951;
                        float v1977 = asfloat(0x3b808081u) * v1976;
                        float v1978 = v1772 * v1977;
                        float v1979 = v1978 * v1848;
                        float v1980 = v1973 * v1848;
                        float v1981 = v1772 * v1969;
                        float v1982 = v1767 * v1981;
                        float v1983 = v1982 * v1848;
                        float v1984 = v1772 * v1967;
                        float v1985 = v1767 * v1984;
                        float v1986 = v1985 * v1848;
                        float v1987 = mad(v1911, v1895, v1941);
                        float v1988 = mad(v1955, v1946, v1987);
                        float v1989 = v1988 * v1848;
                        float v1990 = saturate(v1989);
                        float v1991 = v1959 * v1848;
                        float v1992 = saturate(v1991);
                        float v1993 = mad(v1962, v1946, v1923);
                        float v1994 = v1993 * v1848;
                        float v1995 = saturate(v1994);
                        v1997 = v1975;
                        v1998 = v1995;
                        v1999 = v1992;
                        v2000 = v1986;
                        v2001 = v1990;
                        v2002 = v1983;
                        v2003 = v1979;
                        v2004 = v1980;
                    }
                    else
                    {
                        // block 1855
                        uint v1856 = v1785 + 16u;
                        uint v1857 = v1856 + v1784;
                        uint4 v1858 = uint4(T2.Load(v1857), 0u, 0u, 0u);
                        uint v1859 = v1858.x;
                        uint v1863 = layerParamsB.x;
                        uint v1864 = v1859 & 255u;
                        float v1865 = float(v1864);
                        float v1866 = asfloat(0x3b808081u) * v1848;
                        float v1867 = v1866 * v1865;
                        uint v1868 = v1863 & 255u;
                        float v1869 = float(v1868);
                        float v1870 = asfloat(0x3b808081u) * v1869;
                        float v1871 = v1847 * v1848;
                        float v1872 = v1870 * v1871;
                        float v1873 = v1846 * v1848;
                        float v1874 = v1870 * v1873;
                        float v1875 = v1845 * v1848;
                        float v1876 = v1870 * v1875;
                        v1997 = v1848;
                        v1998 = v1875;
                        v1999 = v1873;
                        v2000 = v1876;
                        v2001 = v1871;
                        v2002 = v1874;
                        v2003 = v1867;
                        v2004 = v1872;
                    }
                    // block 1996
                    float v2005 = asfloat(v1757);
                    float v2006 = v2000 + v2005;
                    float v2007 = asfloat(v1758);
                    float v2008 = v2003 + v2007;
                    float v2009 = asfloat(v1759);
                    float v2010 = v2004 + v2009;
                    float v2011 = 1.0f - v1997;
                    float v2012 = v2011 * v1766;
                    uint v2013 = (v1788 >> 8u) & 0xffu;
                    bool v2014 = v2013 > 1u;
                    float v2015 = v2014 ? v2012 : v1766;
                    float v2016 = v2011 * v1768;
                    float v2017 = v2014 ? v2016 : v1768;
                    float v2018 = asfloat(v1756);
                    float v2019 = v2002 + v2018;
                    bool v2020 = v2013 > 2u;
                    float v2021 = v2011 * v1765;
                    float v2022 = v2020 ? v2021 : v1765;
                    float v2023 = 1.0f - v2015;
                    float v2024 = v2023 - v2017;
                    float v2025 = v2024 * v1764;
                    float v2026 = v1997 * v1998;
                    float v2027 = mad(v2026, v2025, v1770);
                    float v2028 = v1997 * v1999;
                    float v2029 = mad(v2028, v2025, v1771);
                    float v2030 = v1997 * v2001;
                    float v2031 = mad(v2030, v2025, v1769);
                    float v2032 = v2011 * v1772;
                    float v2033 = v2032 * v2011;
                    bool v2034 = v2013 == 0u;
                    float v2035 = v2034 ? v2033 : v2032;
                    float v2036 = v2025 * v2011;
                    float v2037 = v2034 ? v2025 : v2036;
                    uint v2038 = asuint(v2019);
                    uint v2039 = asuint(v2010);
                    uint v2040 = asuint(v2008);
                    uint v2041 = asuint(v2006);
                    v2043 = v2038;
                    v2044 = v2041;
                    v2045 = v2040;
                    v2046 = v2039;
                    v2047 = v1997;
                    v2048 = v2025;
                    v2049 = v2022;
                    v2050 = v2015;
                    v2051 = v2037;
                    v2052 = v2017;
                    v2053 = v2031;
                    v2054 = v2027;
                    v2055 = v2029;
                    v2056 = v2035;
                }
                else
                {
                    // block 1838
                    v2043 = v1756;
                    v2044 = v1757;
                    v2045 = v1758;
                    v2046 = v1759;
                    v2047 = 0.0f;
                    v2048 = v1763;
                    v2049 = v1765;
                    v2050 = v1766;
                    v2051 = v1767;
                    v2052 = v1768;
                    v2053 = v1769;
                    v2054 = v1770;
                    v2055 = v1771;
                    v2056 = v1772;
                }
                // block 2042
                uint v2060 = layerParamsB.z;
                bool v2061 = 0u != v2060;
                if (v2061)
                {
                    // block 2063
                    uint v2064 = v2060 & 0x07ffffffu;
                    uint v2065 = min(v2064, TITLE_LIMIT);
                    Texture2D<float4> h2067 = ResourceDescriptorHeap[NonUniformResourceIndex(v2065)];
                    float4 v2068 = h2067.Sample(h132, float2(v1821, v1823));
                    float v2069 = v2068.x;
                    float v2070 = v2068.y;
                    float v2071 = v2068.z;
                    float v2072 = v2068.w;
                    float v2073 = v1837 ? v2047 : v2072;
                    float v2074 = v2073 * v2048;
                    float v2075 = mad(v2074, v2069, v1762);
                    float v2076 = mad(v2074, v2070, v1760);
                    float v2077 = v2071 - v1761;
                    float v2078 = mad(v2074, v2077, v1761);
                    v2080 = v2043;
                    v2081 = v2044;
                    v2082 = v2045;
                    v2083 = v2046;
                    v2084 = v2076;
                    v2085 = v2078;
                    v2086 = v2075;
                    v2087 = v2049;
                    v2088 = v2050;
                    v2089 = v2051;
                    v2090 = v2052;
                    v2091 = v2053;
                    v2092 = v2054;
                    v2093 = v2055;
                    v2094 = v2056;
                }
                else
                {
                    // block 2062
                    v2080 = v2043;
                    v2081 = v2044;
                    v2082 = v2045;
                    v2083 = v2046;
                    v2084 = v1760;
                    v2085 = v1761;
                    v2086 = v1762;
                    v2087 = v2049;
                    v2088 = v2050;
                    v2089 = v2051;
                    v2090 = v2052;
                    v2091 = v2053;
                    v2092 = v2054;
                    v2093 = v2055;
                    v2094 = v2056;
                }
            }
            else
            {
                // block 1831
                v2080 = v1756;
                v2081 = v1757;
                v2082 = v1758;
                v2083 = v1759;
                v2084 = v1760;
                v2085 = v1761;
                v2086 = v1762;
                v2087 = v1765;
                v2088 = v1766;
                v2089 = v1767;
                v2090 = v1768;
                v2091 = v1769;
                v2092 = v1770;
                v2093 = v1771;
                v2094 = v1772;
            }
        }
        else
        {
            // block 1781
            v2080 = v1756;
            v2081 = v1757;
            v2082 = v1758;
            v2083 = v1759;
            v2084 = v1760;
            v2085 = v1761;
            v2086 = v1762;
            v2087 = v1765;
            v2088 = v1766;
            v2089 = v1767;
            v2090 = v1768;
            v2091 = v1769;
            v2092 = v1770;
            v2093 = v1771;
            v2094 = v1772;
        }
        // block 2079
        v2096 = v2080;
        v2097 = v2081;
        v2098 = v2082;
        v2099 = v2083;
        v2100 = v2084;
        v2101 = v2085;
        v2102 = v2086;
        v2103 = v2087;
        v2104 = v2088;
        v2105 = v2089;
        v2106 = v2090;
        v2107 = v2091;
        v2108 = v2092;
        v2109 = v2093;
        v2110 = v2094;
    }
    // block 2095
    bool v2113 = 0.0f < v2104;
    bool v2114 = v851 == 0u;
    bool v2115 = v2113 && v2114;
    uint v2116 = v36 & 0x07ffffffu;
    uint v2117 = min(v2116, TITLE_LIMIT);
    Texture2DArray<float4> h2119 = ResourceDescriptorHeap[v2117];
    if (v2115)
    {
        // block 2121
        uint v2129 = paintControl.z;
        uint v2130 = v9 >> 26u;
        uint v2131 = v2130 & 12u;
        uint v2133 = v813 << 1u;
        uint v2134 = v2133 + v813;
        uint v2135 = 2u + v2134;
        uint v2136 = v2135 * 76u;
        uint3 tint2 = T1.Load3(rawAddress(v2136 + 16u, v2131));
        uint v2141 = tint2.y;
        uint v2146 = tint2.z;
        uint v2151 = tint2.x;
        uint v2152 = v2141 & 255u;
        float v2153 = float(v2152);
        float v2154 = 0.5f + v2153;
        float v2155 = 0.00390625f * v2154;
        float v2156 = saturate(v108);
        uint v2157 = (v2141 >> 8u) & 0xffu;
        float v2158 = float(v2157);
        float4 v2159 = h2119.SampleLevel(h132, float3(v2156, v2155, v2158), 0.0f);
        float v2160 = v2159.x;
        float v2161 = v2159.y;
        float v2162 = v2159.z;
        uint v2163 = (v2146 >> 8u) & 0xffu;
        float v2164 = float(v2163);
        uint v2165 = v2146 & 255u;
        float v2166 = float(v2165);
        float v2167 = v2164 - v2166;
        float v2168 = mad(v2167, v116, v2166);
        uint v2169 = v2146 >> 24u;
        float v2170 = float(v2169);
        uint v2171 = (v2146 >> 16u) & 0xffu;
        float v2172 = float(v2171);
        float v2173 = v2170 - v2172;
        float v2174 = mad(v2173, v117, v2172);
        float v2175 = asfloat(0x3b808081u) * v2104;
        float v2176 = mad(v2175, v2168, v2102);
        float v2177 = mad(v2175, v2174, v2100);
        uint v2178 = v2151 & 255u;
        float v2179 = float(v2178);
        float v2180 = mad(asfloat(0xbb808081u), v2179, v2160);
        uint v2181 = (v2151 >> 8u) & 0xffu;
        float v2182 = float(v2181);
        float v2183 = mad(asfloat(0xbb808081u), v2182, v2161);
        uint v2184 = (v2151 >> 16u) & 0xffu;
        float v2185 = float(v2184);
        float v2186 = mad(asfloat(0xbb808081u), v2185, v2162);
        uint v2187 = v2129 >> 24u;
        float v2188 = float(v2187);
        float v2189 = asfloat(0xbd20a0a1u) * v2104;
        float v2190 = v2189 * v2188;
        float v2191 = asfloat(0x3b808081u) * v2179;
        float v2192 = mad(v2180, v1279, v2191);
        float v2193 = asfloat(0x3b808081u) * v2182;
        float v2194 = mad(v2183, v1279, v2193);
        float v2195 = asfloat(0x3b808081u) * v2185;
        float v2196 = mad(v2186, v1279, v2195);
        float v2197 = mad(v2192, v2104, v2108);
        float v2198 = mad(v2194, v2104, v2109);
        float v2199 = mad(v2196, v2104, v2107);
        float v2200 = v2104 * v1279;
        v2202 = v2177;
        v2203 = v2176;
        v2204 = v2190;
        v2205 = v2199;
        v2206 = v2197;
        v2207 = v2198;
        v2208 = v2200;
    }
    else
    {
        // block 2120
        v2202 = v2100;
        v2203 = v2102;
        v2204 = 0.0f;
        v2205 = v2107;
        v2206 = v2108;
        v2207 = v2109;
        v2208 = 0.0f;
    }
    // block 2201
    bool v2209 = v1282 == 0u;
    bool v2210 = 0.0f < v2106;
    bool v2211 = v2210 && v2209;
    if (v2211)
    {
        // block 2213
        uint v2214 = v810 & 12u;
        uint v2215 = 2147483584u - v2214;
        uint v2216 = v813 * 100u;
        uint v2221 = paintControl.z;
        uint v2222 = v2216 + 76u;
        uint v2223 = min(v2222, v2215);
        uint v2224 = v2223 + v2214;
        uint4 v2225 = uint4(T3.Load(v2224), 0u, 0u, 0u);
        uint v2226 = v2225.x;
        uint v2227 = v9 >> 26u;
        uint v2228 = v2227 & 12u;
        uint v2229 = 2147483584u - v2228;
        uint v2230 = v813 << 1u;
        uint v2231 = v2230 + v813;
        uint v2232 = 1u + v2231;
        uint v2233 = v2232 * 76u;
        uint v2234 = v2233 + 20u;
        uint v2235 = min(v2234, v2229);
        uint v2236 = v2235 + v2228;
        uint2 tint1 = T1.Load2(v2236);
        uint v2238 = tint1.x;
        uint v2243 = tint1.y;
        uint v2244 = v2221 >> 24u;
        float v2245 = float(v2244);
        float v2246 = asfloat(0xbd20a0a1u) * v2106;
        float v2247 = mad(v2246, v2245, v2204);
        uint v2248 = v2226 & 255u;
        float v2249 = float(v2248);
        float v2250 = mad(asfloat(0xbb808081u), v2249, v1436);
        uint v2251 = (v2226 >> 8u) & 0xffu;
        float v2252 = float(v2251);
        float v2254 = perRange(v2252);
        float v2255 = v2250 * v2254;
        float v2256 = saturate(v2255);
        uint v2257 = v2238 & 255u;
        float v2258 = float(v2257);
        float v2259 = 0.5f + v2258;
        float v2260 = 0.00390625f * v2259;
        uint v2261 = (v2238 >> 8u) & 0xffu;
        float v2262 = float(v2261);
        float4 v2263 = h2119.SampleLevel(h132, float3(v2256, v2260, v2262), 0.0f);
        float v2264 = v2263.x;
        float v2265 = v2263.y;
        float v2266 = v2263.z;
        uint v2267 = (v2243 >> 8u) & 0xffu;
        float v2268 = float(v2267);
        uint v2269 = v2243 & 255u;
        float v2270 = float(v2269);
        float v2271 = v2268 - v2270;
        float v2272 = mad(v2271, v116, v2270);
        uint v2273 = (v2243 >> 16u) & 0xffu;
        float v2274 = float(v2273);
        uint v2275 = v2243 >> 24u;
        float v2276 = float(v2275);
        float v2277 = v2276 - v2274;
        float v2278 = mad(v2277, v117, v2274);
        float v2279 = asfloat(0x3b808081u) * v2106;
        float v2280 = mad(v2279, v2272, v2203);
        float v2281 = mad(v2279, v2278, v2202);
        float v2282 = mad(v2266, v2106, v2205);
        float v2283 = mad(v2265, v2106, v2207);
        float v2284 = mad(v2264, v2106, v2206);
        v2286 = v2281;
        v2287 = v2280;
        v2288 = v2247;
        v2289 = v2282;
        v2290 = v2284;
        v2291 = v2283;
    }
    else
    {
        // block 2212
        v2286 = v2202;
        v2287 = v2203;
        v2288 = v2204;
        v2289 = v2205;
        v2290 = v2206;
        v2291 = v2207;
    }
    // block 2285
    uint v2292 = v120.z;
    bool v2293 = 0.0f < v2105;
    float v2294 = i.uv3.y;
    float v2295 = i.uv3.x;
    float v2296 = i.uv3.z;
    float v2297 = i.uv4.z;
    float v2298 = i.uv10.z;
    float v2299 = i.uv10.y;
    float v2300 = i.uv10.x;
    float v2301 = i.uv4.y;
    float v2302 = i.uv4.x;
    if (v2293)
    {
        // block 2304
        uint v2312 = paintControl.x;
        uint v2313 = (v2312 >> 27u) & 0x1u;
        bool v2314 = 1u == v2313;
        if (v2314)
        {
            // block 2316
            uint v2317 = v794 & 12u;
            uint v2318 = v796 + 64u;
            uint v2319 = v2318 + v2317;
            float4 v2320 = float4(T0.Load<float3>(v2319), 0.0f);
            float v2321 = v2320.x;
            float v2322 = v2320.y;
            float v2323 = v2320.z;
            uint v2324 = v796 + 56u;
            uint v2325 = v2324 + v2317;
            float4 v2326 = float4(T0.Load<float2>(v2325), 0.0f, 0.0f);
            float v2327 = v2326.x;
            float v2328 = v2326.y;
            float v2329 = v2322 * v2299;
            float v2330 = mad(v2321, v2300, v2329);
            float v2331 = mad(v2323, v2298, v2330);
            float v2332 = mad(v2327, v2331, v2328);
            v2334 = v2332;
        }
        else
        {
            // block 2315
            v2334 = v109;
        }
        // block 2333
        uint v2335 = v9 >> 26u;
        uint v2336 = v2335 & 12u;
        uint v2337 = 2147483584u - v2336;
        uint v2338 = v813 << 1u;
        uint v2339 = v2338 + v813;
        uint v2340 = v2339 * 76u;
        uint4 tint0 = T1.Load4(rawAddress(v2340 + 12u, v2336));
        uint v2345 = tint0.z;
        uint v2350 = tint0.y;
        uint v2351 = v2345 & 255u;
        float v2352 = float(v2351);
        float v2353 = 0.5f + v2352;
        float v2354 = 0.00390625f * v2353;
        uint v2355 = (v2345 >> 8u) & 0xffu;
        float v2356 = float(v2355);
        float v2357 = saturate(v2334);
        float4 v2358 = h2119.SampleLevel(h132, float3(v2357, v2354, v2356), 0.0f);
        float v2359 = v2358.x;
        float v2360 = v2358.y;
        float v2361 = v2358.z;
        uint v2362 = v794 & 12u;
        float2 tintPower = asfloat(T0.Load2(v796 + 100u + v2362));
        float2 tintThreshold = asfloat(T0.Load2(v796 + 128u + v2362));
        float v2366 = tintPower.x;
        float v2370 = tintThreshold.x;
#if LARP_VEHICLE_PAINT
        float4 baseTint = paintTint(v2350);
        float v2373 = baseTint.y;
        float v2378 = baseTint.x;
        float v2383 = baseTint.z;
        bool v2393 = baseTint.w != 0.0f;
#else
        uint v2371 = (v2350 >> 8u) & 0xffu;
        float v2372 = float(v2371);
        float v2373 = asfloat(0x3b808081u) * v2372;
        float v2374 = abs(v2373);
        bool v2375 = v2374 > 0.0f;
        uint v2376 = v2350 & 255u;
        float v2377 = float(v2376);
        float v2378 = asfloat(0x3b808081u) * v2377;
        float v2379 = abs(v2378);
        bool v2380 = v2379 > 0.0f;
        uint v2381 = (v2350 >> 16u) & 0xffu;
        float v2382 = float(v2381);
        float v2383 = asfloat(0x3b808081u) * v2382;
        float v2384 = abs(v2383);
        bool v2385 = v2384 > 0.0f;
#endif
        bool v2386 = v2366 == 0.0f;
        float v2387 = 1.0f - v2103;
        float v2388 = v2105 * v2387;
        float v2389 = log2(v2388);
        float v2390 = v2366 * v2389;
        float v2391 = v2386 ? 0.0f : v2390;
#if !LARP_VEHICLE_PAINT
        bool v2392 = v2380 || v2375;
        bool v2393 = v2385 || v2392;
#endif
        float v2394 = v2393 ? 0.0f : 1.0f;
        float v2395 = mad(v2394, v2105, v2208);
        float v2396 = exp2(v2391);
        bool v2397 = v2370 < v2396;
        if (v2397)
        {
            // block 2399
            uint v2400 = v796 + 156u;
            uint v2401 = v2400 + v2362;
            uint4 v2402 = uint4(T0.Load(v2401), 0u, 0u, 0u);
            uint v2403 = v2402.x;
            bool v2404 = v2403 == 0u;
            float v2405 = v2404 ? v2396 : 1.0f;
            v2407 = v2405;
        }
        else
        {
            // block 2398
            v2407 = 0.0f;
        }
        // block 2406
        uint v2408 = v2340 + 72u;
        uint v2409 = min(v2408, v2337);
        uint v2410 = v2409 + v2336;
        uint4 v2411 = uint4(T1.Load(v2410), 0u, 0u, 0u);
        uint v2412 = v2411.x;
        float v2413 = asfloat(v2097);
        uint v2414 = v2412 >> 24u;
        float v2415 = float(v2414);
        float v2416 = asfloat(0x3b808081u) * v2407;
        float v2417 = v2416 * v2415;
        float v2418 = mad(v2417, v2378, v2413);
        uint v2419 = (v2312 >> 8u) & 0x1u;
        bool v2420 = 1u == v2419;
        float v2421 = v2420 ? v2418 : v2413;
        float v2422 = asfloat(v2096);
        float v2423 = mad(v2417, v2373, v2422);
        float v2424 = v2420 ? v2423 : v2422;
        float v2425 = asfloat(v2099);
        float v2426 = mad(v2417, v2383, v2425);
        float v2427 = v2420 ? v2426 : v2425;
        float v2428 = mad(v2417, v108, v2421);
        uint v2429 = (v2312 >> 30u) & 0x1u;
        bool v2430 = 1u == v2429;
        float v2431 = v2430 ? v2428 : v2421;
        float v2432 = mad(v2417, v109, v2424);
        float v2433 = v2430 ? v2432 : v2424;
        float v2434 = mad(v2417, v110, v2427);
        float v2435 = v2430 ? v2434 : v2427;
        uint v2436 = 805306368u & v2312;
        bool v2437 = 0u != v2436;
        float v2438 = -0.5f + v2357;
        float v2439 = abs(v2438);
        float v2440 = mad(v2439, -2.0f, 1.0f);
        float v2441 = saturate(v2440);
        float v2442 = v2438 + v2438;
        float v2443 = saturate(v2442);
        uint v2444 = (v2312 >> 28u) & 0x1u;
        bool v2445 = 1u == v2444;
        float v2446 = mad(v2357, -2.0f, 1.0f);
        float v2447 = saturate(v2446);
        if (v2437)
        {
            // block 2452
            uint v2453 = v2340 + 4u;
            uint v2454 = min(v2453, v2337);
            uint v2455 = v2454 + v2336;
            uint4 v2456 = uint4(T1.Load(v2455), 0u, 0u, 0u);
            uint v2457 = v2456.x;
            uint v2458 = 1u + v2339;
            uint v2459 = v2458 * 76u;
            uint v2460 = v2459 + 4u;
            uint v2461 = min(v2460, v2337);
            uint v2462 = v2461 + v2336;
            uint4 v2463 = uint4(T1.Load(v2462), 0u, 0u, 0u);
            uint v2464 = v2463.x;
            uint v2465 = 2u + v2339;
            uint v2466 = v2465 * 76u;
            uint v2467 = v2466 + 4u;
            uint v2468 = min(v2467, v2337);
            uint v2469 = v2468 + v2336;
            uint4 v2470 = uint4(T1.Load(v2469), 0u, 0u, 0u);
            uint v2471 = v2470.x;
            uint v2472 = v2464 & 255u;
            float v2473 = float(v2472);
            uint v2474 = v2457 & 255u;
            float v2475 = float(v2474);
            float v2476 = v2475 * v2447;
            float v2477 = mad(v2473, v2441, v2476);
            uint v2478 = (v2457 >> 8u) & 0xffu;
            float v2479 = float(v2478);
            float v2480 = v2479 * v2447;
            uint v2481 = (v2464 >> 8u) & 0xffu;
            float v2482 = float(v2481);
            float v2483 = mad(v2482, v2441, v2480);
            uint v2484 = (v2464 >> 16u) & 0xffu;
            float v2485 = float(v2484);
            uint v2486 = (v2457 >> 16u) & 0xffu;
            float v2487 = float(v2486);
            float v2488 = v2487 * v2447;
            float v2489 = mad(v2485, v2441, v2488);
            uint v2490 = v2471 & 255u;
            float v2491 = float(v2490);
            float v2492 = mad(v2491, v2443, v2477);
            uint v2493 = (v2471 >> 8u) & 0xffu;
            float v2494 = float(v2493);
            float v2495 = mad(v2494, v2443, v2483);
            uint v2496 = (v2471 >> 16u) & 0xffu;
            float v2497 = float(v2496);
            float v2498 = mad(v2497, v2443, v2489);
            float v2499 = asfloat(0x3b808081u) * v2492;
            float v2500 = mad(v2499, v2417, v2431);
            uint v2501 = (v2312 >> 29u) & 0x1u;
            bool v2502 = 1u == v2501;
            float v2503 = v2502 ? v2500 : v2431;
            float v2504 = asfloat(0x3b808081u) * v2495;
            float v2505 = mad(v2504, v2417, v2433);
            float v2506 = v2502 ? v2505 : v2433;
            float v2507 = asfloat(0x3b808081u) * v2498;
            float v2508 = mad(v2507, v2417, v2435);
            float v2509 = v2502 ? v2508 : v2435;
            uint v2510 = asuint(v2509);
            uint v2511 = asuint(v2506);
            uint v2512 = asuint(v2503);
            float v2513 = v2445 ? v2507 : v2383;
            float v2514 = v2445 ? v2504 : v2373;
            float v2515 = v2445 ? v2499 : v2378;
            v2517 = v2511;
            v2518 = v2512;
            v2519 = v2510;
            v2520 = v2504;
            v2521 = v2514;
            v2522 = v2515;
            v2523 = v2513;
        }
        else
        {
            // block 2448
            uint v2449 = asuint(v2431);
            uint v2450 = asuint(v2433);
            uint v2451 = asuint(v2435);
            v2517 = v2450;
            v2518 = v2449;
            v2519 = v2451;
            v2520 = v2415;
            v2521 = v2373;
            v2522 = v2378;
            v2523 = v2383;
        }
        // block 2516
        float v2524 = v2360 - v2521;
        float v2525 = mad(v2524, v2394, v2521);
        float v2526 = v2361 - v2523;
        float v2527 = mad(v2526, v2394, v2523);
        float v2528 = v806.x;
        float v2529 = v2359 - v2522;
        float v2530 = mad(v2529, v2394, v2522);
        float v2531 = v108 - v2530;
        float v2532 = mad(v2528, v2531, v2530);
        float v2533 = v109 - v2525;
        float v2534 = mad(v2528, v2533, v2525);
        float v2535 = v110 - v2527;
        float v2536 = mad(v2528, v2535, v2527);
        uint v2537 = 16u & v2312;
        bool v2538 = 0u == v2537;
        if (v2538)
        {
            // block 2540
            float v2544 = tintPower.y;
            float v2548 = tintThreshold.y;
            bool v2549 = v2544 == 0.0f;
            float v2550 = v2544 * v2389;
            float v2551 = v2549 ? 0.0f : v2550;
            float v2552 = exp2(v2551);
            bool v2553 = v2548 < v2552;
            if (v2553)
            {
                // block 2555
                uint v2556 = v796 + 160u;
                uint v2557 = v2556 + v2362;
                uint4 v2558 = uint4(T0.Load(v2557), 0u, 0u, 0u);
                uint v2559 = v2558.x;
                bool v2560 = v2559 == 0u;
                float v2561 = v2560 ? v2552 : 1.0f;
                v2563 = v2561;
            }
            else
            {
                // block 2554
                v2563 = 0.0f;
            }
            // block 2562
            uint v2564 = 1024u & v2312;
            bool v2565 = 0u == v2564;
#if LARP_VEHICLE_PAINT
            // Bit 10 enables the base tint in both the single and layered cases.
            float4 tint = 0.0f;
            if (!v2565)
                tint = paintTint(T1.Load(rawAddress(v2340 + 32u, v2336)));
            if (v2445)
            {
                float4 second = paintTint(T1.Load(rawAddress((v2339 + 1u) * 76u + 32u, v2336)));
                float4 third = paintTint(T1.Load(rawAddress((v2339 + 2u) * 76u + 32u, v2336)));
                tint = mad(third, v2443, mad(second, v2441, tint * v2447));
            }
            v2713 = asuint(tint.z);
            v2714 = tint.y;
            v2715 = tint.x;
            v2716 = tint.w;
#else
            if (v2445)
            {
                // block 2567
                if (v2565)
                {
                    // block 2595
                    v2597 = 0.0f;
                    v2598 = 0.0f;
                    v2599 = 0.0f;
                    v2600 = 0.0f;
                }
                else
                {
                    // block 2568
                    uint v2569 = v2340 + 32u;
                    uint v2570 = min(v2569, v2337);
                    uint v2571 = v2570 + v2336;
                    uint4 v2572 = uint4(T1.Load(v2571), 0u, 0u, 0u);
                    uint v2573 = v2572.x;
                    uint v2574 = v2573 & 255u;
                    float v2575 = float(v2574);
                    float v2576 = asfloat(0x3b808081u) * v2575;
                    float v2577 = abs(v2576);
                    bool v2578 = v2577 > 0.0f;
                    uint v2579 = (v2573 >> 8u) & 0xffu;
                    float v2580 = float(v2579);
                    float v2581 = asfloat(0x3b808081u) * v2580;
                    float v2582 = abs(v2581);
                    bool v2583 = v2582 > 0.0f;
                    uint v2584 = (v2573 >> 16u) & 0xffu;
                    float v2585 = float(v2584);
                    float v2586 = asfloat(0x3b808081u) * v2585;
                    float v2587 = abs(v2586);
                    bool v2588 = v2587 > 0.0f;
                    bool v2589 = v2583 || v2578;
                    bool v2590 = v2588 || v2589;
                    float v2591 = v2590 ? 1.0f : 0.0f;
                    float v2592 = v2590 ? v2586 : 0.0f;
                    float v2593 = v2590 ? v2581 : 0.0f;
                    float v2594 = v2590 ? v2576 : 0.0f;
                    v2597 = v2592;
                    v2598 = v2593;
                    v2599 = v2594;
                    v2600 = v2591;
                }
                // block 2596
                uint v2601 = 1u + v2339;
                uint v2602 = v2601 * 76u;
                uint v2603 = v2602 + 32u;
                uint v2604 = min(v2603, v2337);
                uint v2605 = v2604 + v2336;
                uint4 v2606 = uint4(T1.Load(v2605), 0u, 0u, 0u);
                uint v2607 = v2606.x;
                uint v2608 = 2u + v2339;
                uint v2609 = v2608 * 76u;
                uint v2610 = v2609 + 32u;
                uint v2611 = min(v2610, v2337);
                uint v2612 = v2611 + v2336;
                uint4 v2613 = uint4(T1.Load(v2612), 0u, 0u, 0u);
                uint v2614 = v2613.x;
                uint v2615 = v2607 & 255u;
                float v2616 = float(v2615);
                float v2617 = asfloat(0x3b808081u) * v2616;
                bool v2618 = 0.0f > v2617;
                bool v2619 = 0.0f < v2617;
                bool v2620 = v2619 || v2618;
                uint v2621 = (v2607 >> 8u) & 0xffu;
                float v2622 = float(v2621);
                float v2623 = asfloat(0x3b808081u) * v2622;
                bool v2624 = 0.0f > v2623;
                bool v2625 = 0.0f < v2623;
                bool v2626 = v2625 || v2624;
                uint v2627 = (v2607 >> 16u) & 0xffu;
                float v2628 = float(v2627);
                float v2629 = asfloat(0x3b808081u) * v2628;
                bool v2630 = 0.0f > v2629;
                bool v2631 = 0.0f < v2629;
                bool v2632 = v2631 || v2630;
                uint v2633 = v2614 & 255u;
                float v2634 = float(v2633);
                float v2635 = asfloat(0x3b808081u) * v2634;
                bool v2636 = 0.0f > v2635;
                bool v2637 = 0.0f < v2635;
                bool v2638 = v2637 || v2636;
                uint v2639 = (v2614 >> 8u) & 0xffu;
                float v2640 = float(v2639);
                float v2641 = asfloat(0x3b808081u) * v2640;
                bool v2642 = 0.0f > v2641;
                bool v2643 = 0.0f < v2641;
                bool v2644 = v2643 || v2642;
                uint v2645 = (v2614 >> 16u) & 0xffu;
                float v2646 = float(v2645);
                float v2647 = asfloat(0x3b808081u) * v2646;
                bool v2648 = 0.0f > v2647;
                bool v2649 = 0.0f < v2647;
                bool v2650 = v2649 || v2648;
                bool v2651 = v2626 || v2620;
                bool v2652 = v2632 || v2651;
                float v2653 = v2652 ? v2617 : 0.0f;
                float v2654 = v2599 * v2447;
                float v2655 = mad(v2653, v2441, v2654);
                float v2656 = v2652 ? v2623 : 0.0f;
                float v2657 = v2598 * v2447;
                float v2658 = mad(v2656, v2441, v2657);
                bool v2659 = v2644 || v2638;
                bool v2660 = v2650 || v2659;
                float v2661 = v2652 ? v2629 : 0.0f;
                float v2662 = v2597 * v2447;
                float v2663 = mad(v2661, v2441, v2662);
                float v2664 = v2652 ? 1.0f : 0.0f;
                float v2665 = v2600 * v2447;
                float v2666 = mad(v2664, v2441, v2665);
                float v2667 = v2660 ? v2635 : 0.0f;
                float v2668 = mad(v2667, v2443, v2655);
                float v2669 = v2660 ? v2641 : 0.0f;
                float v2670 = mad(v2669, v2443, v2658);
                float v2671 = v2660 ? v2647 : 0.0f;
                float v2672 = mad(v2671, v2443, v2663);
                float v2673 = v2660 ? 1.0f : 0.0f;
                float v2674 = mad(v2673, v2443, v2666);
                uint v2675 = asuint(v2672);
                v2677 = v2675;
                v2678 = v2670;
                v2679 = v2668;
                v2680 = v2674;
            }
            else
            {
                // block 2566
                v2677 = v2564;
                v2678 = v2529;
                v2679 = 0.0f;
                v2680 = v2520;
            }
            // block 2676
            if (v2445)
            {
                // block 2711
                v2713 = v2677;
                v2714 = v2678;
                v2715 = v2679;
                v2716 = v2680;
            }
            else
            {
                // block 2681
                if (v2565)
                {
                    // block 2710
                    v2713 = 0u;
                    v2714 = 0.0f;
                    v2715 = 0.0f;
                    v2716 = 0.0f;
                }
                else
                {
                    // block 2682
                    uint v2683 = v2340 + 32u;
                    uint v2684 = min(v2683, v2337);
                    uint v2685 = v2684 + v2336;
                    uint4 v2686 = uint4(T1.Load(v2685), 0u, 0u, 0u);
                    uint v2687 = v2686.x;
                    uint v2688 = v2687 & 255u;
                    float v2689 = float(v2688);
                    float v2690 = asfloat(0x3b808081u) * v2689;
                    float v2691 = abs(v2690);
                    bool v2692 = v2691 > 0.0f;
                    uint v2693 = (v2687 >> 8u) & 0xffu;
                    float v2694 = float(v2693);
                    float v2695 = asfloat(0x3b808081u) * v2694;
                    float v2696 = abs(v2695);
                    bool v2697 = v2696 > 0.0f;
                    uint v2698 = (v2687 >> 16u) & 0xffu;
                    float v2699 = float(v2698);
                    float v2700 = asfloat(0x3b808081u) * v2699;
                    float v2701 = abs(v2700);
                    bool v2702 = v2701 > 0.0f;
                    bool v2703 = v2697 || v2692;
                    bool v2704 = v2702 || v2703;
                    float v2705 = v2704 ? 1.0f : 0.0f;
                    uint v2706 = asuint(v2700);
                    uint v2707 = v2704 ? v2706 : 0u;
                    float v2708 = v2704 ? v2695 : 0.0f;
                    float v2709 = v2704 ? v2690 : 0.0f;
                    v2713 = v2707;
                    v2714 = v2708;
                    v2715 = v2709;
                    v2716 = v2705;
                }
            }
#endif
            // block 2712
            float v2717 = v2715 * v2563;
            float v2718 = v2714 * v2563;
            float v2719 = asfloat(v2713);
            float v2720 = v2719 * v2563;
            float v2721 = v2716 * v2563;
            v2723 = v2721;
            v2724 = v2720;
            v2725 = v2718;
            v2726 = v2717;
        }
        else
        {
            // block 2539
            v2723 = 0.0f;
            v2724 = 0.0f;
            v2725 = 0.0f;
            v2726 = 0.0f;
        }
        // block 2722
        // The same three finish words feed every branch selected by bit 28.
        uint3 finish1 = 0u;
        uint3 finish2 = 0u;
        uint3 finish0 = T1.Load3(rawAddress(v2340 + 60u, v2336));
#if LARP_VEHICLE_PAINT
        // Blend all five finish bytes together. Only the first words of the
        // two additional records need to stay live across the T0 reads.
        float4 finish = float4((finish0.y >> uint4(0, 8, 16, 24)) & 255u);
        float detail = float((finish0.z >> 16u) & 255u);
        if (v2445)
        {
            finish1 = T1.Load3(rawAddress((v2339 + 1u) * 76u + 60u, v2336));
            finish2 = T1.Load3(rawAddress((v2339 + 2u) * 76u + 60u, v2336));
            float4 second = float4((finish1.y >> uint4(0, 8, 16, 24)) & 255u);
            float4 third = float4((finish2.y >> uint4(0, 8, 16, 24)) & 255u);
            finish = mad(third, v2443, mad(second, v2441, finish * v2447));
            float detail1 = float((finish1.z >> 16u) & 255u);
            float detail2 = float((finish2.z >> 16u) & 255u);
            detail = mad(detail2, v2443, mad(detail1, v2441, detail * v2447));
        }
        v2776 = finish.x;
        v2777 = finish.y;
        v2778 = finish.z;
        v2838 = finish.w;
        v2887 = detail;
#else
        uint v2731 = finish0.y;
        uint v2732 = (v2731 >> 16u) & 0xffu;
        float v2733 = float(v2732);
        uint v2734 = (v2731 >> 8u) & 0xffu;
        float v2735 = float(v2734);
        uint v2736 = v2731 & 255u;
        float v2737 = float(v2736);
        if (v2445)
        {
            // block 2739
            finish1 = T1.Load3(rawAddress((v2339 + 1u) * 76u + 60u, v2336));
            finish2 = T1.Load3(rawAddress((v2339 + 2u) * 76u + 60u, v2336));
            uint v2746 = finish1.y;
            uint v2753 = finish2.y;
            uint v2754 = (v2746 >> 16u) & 0xffu;
            float v2755 = float(v2754);
            float v2756 = v2733 * v2447;
            float v2757 = mad(v2755, v2441, v2756);
            uint v2758 = (v2746 >> 8u) & 0xffu;
            float v2759 = float(v2758);
            float v2760 = v2735 * v2447;
            float v2761 = mad(v2759, v2441, v2760);
            uint v2762 = v2746 & 255u;
            float v2763 = float(v2762);
            float v2764 = v2737 * v2447;
            float v2765 = mad(v2763, v2441, v2764);
            uint v2766 = v2753 & 255u;
            float v2767 = float(v2766);
            float v2768 = mad(v2767, v2443, v2765);
            uint v2769 = (v2753 >> 8u) & 0xffu;
            float v2770 = float(v2769);
            float v2771 = mad(v2770, v2443, v2761);
            uint v2772 = (v2753 >> 16u) & 0xffu;
            float v2773 = float(v2772);
            float v2774 = mad(v2773, v2443, v2757);
            v2776 = v2768;
            v2777 = v2771;
            v2778 = v2774;
        }
        else
        {
            // block 2738
            v2776 = v2737;
            v2777 = v2735;
            v2778 = v2733;
        }
#endif
        // block 2775
        uint v2779 = v796 + 108u;
        uint v2780 = v2779 + v2362;
        float4 v2781 = T0.Load<float4>(v2780);
        float v2782 = v2781.x;
        float v2783 = v2781.y;
        float v2784 = v2781.z;
        float v2785 = v2781.w;
        uint v2786 = v796 + 136u;
        uint v2787 = v2786 + v2362;
        float4 v2788 = T0.Load<float4>(v2787);
        float v2789 = v2788.x;
        float v2790 = v2788.y;
        float v2791 = v2788.z;
        float v2792 = v2788.w;
        bool v2793 = v2782 == 0.0f;
        float v2794 = v2782 * v2389;
        float v2795 = v2793 ? 0.0f : v2794;
        float v2796 = exp2(v2795);
        bool v2797 = v2789 < v2796;
        if (v2797)
        {
            // block 2799
            uint v2800 = v796 + 164u;
            uint v2801 = v2800 + v2362;
            uint4 v2802 = uint4(T0.Load(v2801), 0u, 0u, 0u);
            uint v2803 = v2802.x;
            bool v2804 = v2803 == 0u;
            float v2805 = v2804 ? v2796 : 1.0f;
            v2807 = v2805;
        }
        else
        {
            // block 2798
            v2807 = 0.0f;
        }
        // block 2806
#if !LARP_VEHICLE_PAINT
        uint v2811 = finish0.y;
        uint v2812 = v2811 >> 24u;
        float v2813 = float(v2812);
        if (v2445)
        {
            // block 2815
            uint v2822 = finish1.y;
            uint v2829 = finish2.y;
            uint v2830 = v2822 >> 24u;
            float v2831 = float(v2830);
            float v2832 = v2813 * v2447;
            float v2833 = mad(v2831, v2441, v2832);
            uint v2834 = v2829 >> 24u;
            float v2835 = float(v2834);
            float v2836 = mad(v2835, v2443, v2833);
            v2838 = v2836;
        }
        else
        {
            // block 2814
            v2838 = v2813;
        }
#endif
        // block 2837
        float v2839 = v2783 * v2389;
        bool v2840 = v2783 == 0.0f;
        float v2841 = v2840 ? 0.0f : v2839;
        float v2842 = asfloat(0x3b808081u) * v2838;
        float v2843 = exp2(v2841);
        float v2844 = v2842 * v2807;
        bool v2845 = v2790 < v2843;
        if (v2845)
        {
            // block 2847
            uint v2848 = v796 + 168u;
            uint v2849 = v2848 + v2362;
            uint4 v2850 = uint4(T0.Load(v2849), 0u, 0u, 0u);
            uint v2851 = v2850.x;
            bool v2852 = v2851 == 0u;
            float v2853 = v2852 ? v2843 : 1.0f;
            v2855 = v2853;
        }
        else
        {
            // block 2846
            v2855 = 0.0f;
        }
        // block 2854
#if !LARP_VEHICLE_PAINT
        uint v2860 = finish0.z;
        uint v2861 = (v2860 >> 16u) & 0xffu;
        float v2862 = float(v2861);
        if (v2445)
        {
            // block 2864
            uint v2871 = finish1.z;
            uint v2878 = finish2.z;
            uint v2879 = (v2871 >> 16u) & 0xffu;
            float v2880 = float(v2879);
            float v2881 = v2862 * v2447;
            float v2882 = mad(v2880, v2441, v2881);
            uint v2883 = (v2878 >> 16u) & 0xffu;
            float v2884 = float(v2883);
            float v2885 = mad(v2884, v2443, v2882);
            v2887 = v2885;
        }
        else
        {
            // block 2863
            v2887 = v2862;
        }
        // block 2886
#endif
        float v2888 = asfloat(v2098);
        float v2889 = asfloat(0x3b808081u) * v2887;
        float v2890 = mad(v2889, v2855, v2888);
        uint v2895 = tint0.w;
        uint v2900 = finish0.x;
        uint v2901 = (v2895 >> 8u) & 0xffu;
        float v2902 = float(v2901);
        uint v2903 = v2895 & 255u;
        float v2904 = float(v2903);
        uint v2905 = 16777216u & v2900;
        bool v2906 = 0u == v2905;
        uint v2907 = (v2895 >> 16u) & 0xffu;
        float v2908 = float(v2907);
        float v2909 = asfloat(0x3b808081u) * v2908;
        uint v2910 = v2895 >> 24u;
        float v2911 = float(v2910);
        float v2912 = asfloat(0x3b808081u) * v2911;
        if (v2445)
        {
            // block 2926
            uint v2927 = (v2900 >> 16u) & 0xffu;
            float v2928 = float(v2927);
            float v2929 = asfloat(0x3b808081u) * v2928;
            float v2930 = v2906 ? v2909 : v2929;
            uint v2931 = 1u + v2339;
            uint v2932 = v2931 * 76u;
            uint v2933 = v2932 + 24u;
            uint v2934 = min(v2933, v2337);
            uint v2935 = v2934 + v2336;
            uint4 v2936 = uint4(T1.Load(v2935), 0u, 0u, 0u);
            uint v2937 = v2936.x;
            uint v2942 = finish1.x;
            uint v2943 = (v2942 >> 16u) & 0xffu;
            float v2944 = float(v2943);
            float v2945 = asfloat(0x3b808081u) * v2944;
            uint v2946 = (v2942 >> 24u) & 0x1u;
            bool v2947 = 1u == v2946;
            uint v2948 = (v2937 >> 16u) & 0xffu;
            float v2949 = float(v2948);
            float v2950 = asfloat(0x3b808081u) * v2949;
            float v2951 = v2947 ? v2945 : v2950;
            float v2952 = v2930 * v2447;
            float v2953 = mad(v2951, v2441, v2952);
            uint v2954 = 2u + v2339;
            uint v2955 = v2954 * 76u;
            uint v2956 = v2955 + 24u;
            uint v2957 = min(v2956, v2337);
            uint v2958 = v2957 + v2336;
            uint4 v2959 = uint4(T1.Load(v2958), 0u, 0u, 0u);
            uint v2960 = v2959.x;
            uint v2965 = finish2.x;
            uint v2966 = v2937 >> 24u;
            float v2967 = float(v2966);
            float v2968 = asfloat(0x3b808081u) * v2967;
            float v2969 = v2947 ? v2945 : v2968;
            float v2970 = v2906 ? v2912 : v2929;
            float v2971 = v2970 * v2447;
            float v2972 = mad(v2969, v2441, v2971);
            uint v2973 = v2937 & 255u;
            float v2974 = float(v2973);
            float v2975 = v2904 * v2447;
            float v2976 = mad(v2974, v2441, v2975);
            uint v2977 = (v2937 >> 8u) & 0xffu;
            float v2978 = float(v2977);
            float v2979 = v2902 * v2447;
            float v2980 = mad(v2978, v2441, v2979);
            uint v2981 = (v2965 >> 16u) & 0xffu;
            float v2982 = float(v2981);
            float v2983 = asfloat(0x3b808081u) * v2982;
            uint v2984 = (v2965 >> 24u) & 0x1u;
            bool v2985 = 1u == v2984;
            uint v2986 = (v2960 >> 16u) & 0xffu;
            float v2987 = float(v2986);
            float v2988 = asfloat(0x3b808081u) * v2987;
            float v2989 = v2985 ? v2983 : v2988;
            float v2990 = mad(v2989, v2443, v2953);
            uint v2991 = v2960 >> 24u;
            float v2992 = float(v2991);
            float v2993 = asfloat(0x3b808081u) * v2992;
            float v2994 = v2985 ? v2983 : v2993;
            float v2995 = mad(v2994, v2443, v2972);
            uint v2996 = v2960 & 255u;
            float v2997 = float(v2996);
            float v2998 = mad(v2997, v2443, v2976);
            uint v2999 = (v2960 >> 8u) & 0xffu;
            float v3000 = float(v2999);
            float v3001 = mad(v3000, v2443, v2980);
            float v3002 = v2995 - v2990;
            float v3003 = mad(v3002, v117, v2990);
            float v3004 = v3001 - v2998;
            float v3005 = asfloat(0x3b808081u) * v3004;
            float v3006 = asfloat(0x3b808081u) * v2998;
            float v3007 = mad(v3005, v116, v3006);
            v3009 = v3003;
            v3010 = v2931;
            v3011 = v2954;
            v3012 = v3007;
        }
        else
        {
            // block 2913
            uint v2914 = (v2900 >> 16u) & 0xffu;
            float v2915 = float(v2914);
            float v2916 = asfloat(0x3b808081u) * v2915;
            float v2917 = v2906 ? v2909 : v2916;
            float v2918 = v2902 - v2904;
            float v2919 = mad(v2918, v116, v2904);
            float v2920 = v2906 ? v2912 : v2916;
            float v2921 = v2920 - v2917;
            float v2922 = mad(v2921, v117, v2917);
            float v2923 = asfloat(0x3b808081u) * v2919;
            uint v2924 = 1u + v2339;
            uint v2925 = 2u + v2339;
            v3009 = v2922;
            v3010 = v2924;
            v3011 = v2925;
            v3012 = v2923;
        }
        // block 3008
        uint v3016 = finish0.x;
        float v3017 = mad(v2105, v3012, v2287);
        float v3018 = mad(v3009, v2105, v2286);
        uint v3019 = (v3016 >> 8u) & 0xffu;
        float v3020 = float(v3019);
        float v3021 = asfloat(0x3b808081u) * v3020;
        uint v3022 = v3016 & 255u;
        float v3023 = float(v3022);
        float v3024 = asfloat(0x3b808081u) * v3023;
        if (v2445)
        {
            // block 3026
            uint v3032 = finish2.x;
            uint v3038 = finish1.x;
            float v3039 = v3021 * v2447;
            uint v3040 = (v3038 >> 8u) & 0xffu;
            float v3041 = float(v3040);
            float v3042 = v3041 * v2441;
            uint v3043 = v3038 & 255u;
            float v3044 = float(v3043);
            float v3045 = v3044 * v2441;
            uint v3046 = v3032 & 255u;
            float v3047 = float(v3046);
            float v3048 = mad(v3047, v2443, v3045);
            uint v3049 = (v3032 >> 8u) & 0xffu;
            float v3050 = float(v3049);
            float v3051 = mad(v3050, v2443, v3042);
            float v3052 = v3024 * v2447;
            float v3053 = mad(asfloat(0x3b808081u), v3048, v3052);
            float v3054 = mad(asfloat(0x3b808081u), v3051, v3039);
            v3056 = v3054;
            v3057 = v3053;
        }
        else
        {
            // block 3025
            v3056 = v3021;
            v3057 = v3024;
        }
        // block 3055
        uint v3062 = tint0.x;
#if LARP_VEHICLE_PAINT
        // Both arms select the same records. Start at the byte offset
        // already used for the base tint and clamp each address as before.
        uint v3068 = T1.Load(rawAddress(v2340 + 2u * 76u + 12u, v2336));
        uint v3074 = T1.Load(rawAddress(v2340 + 76u + 12u, v2336));
#else
        uint v3063 = v3011 * 76u;
        uint v3064 = v3063 + 12u;
        uint v3065 = min(v3064, v2337);
        uint v3066 = v3065 + v2336;
        uint4 v3067 = uint4(T1.Load(v3066), 0u, 0u, 0u);
        uint v3068 = v3067.x;
        uint v3069 = v3010 * 76u;
        uint v3070 = v3069 + 12u;
        uint v3071 = min(v3070, v2337);
        uint v3072 = v3071 + v2336;
        uint4 v3073 = uint4(T1.Load(v3072), 0u, 0u, 0u);
        uint v3074 = v3073.x;
#endif
        float v3075 = mad(v3057, v2105, v2288);
        bool v3076 = v2784 == 0.0f;
        float v3077 = v2784 * v2389;
        float v3078 = v3076 ? 0.0f : v3077;
        float v3079 = f16tof32(0u);
        float v3080 = v2294 * v2294;
        float v3081 = mad(v2295, v2295, v3080);
        float v3082 = mad(v2296, v2296, v3081);
        float v3083 = rsqrt(v3082);
        float v3084 = mad(v3083, v2296, v3079);
        float v3085 = mad(v3083, v2294, v3079);
        float v3086 = v2301 * v3085;
        float v3087 = mad(v3083, v2295, v3079);
        float v3088 = mad(v2302, v3087, v3086);
        float v3089 = mad(v2297, v3084, v3088);
        float v3090 = f16tof32(v3068);
        bool v3091 = 0.0f < v3090;
        float v3092 = abs(v3089);
        float v3093 = max(asfloat(0x38d1b717u), v3092);
        float v3094 = 1.0f / v3093;
        float v3095 = v3091 ? v3094 : v3093;
        uint v3096 = v3074 >> 16u;
        float v3097 = f16tof32(v3096);
        float v3098 = max(0.0f, v3097);
        float v3099 = v3095 * v3098;
        uint v3100 = v3068 >> 16u;
        float v3101 = f16tof32(v3100);
        float v3102 = min(v3101, v3099);
        float v3103 = f16tof32(v3068);
        float v3104 = abs(v3103);
        float v3105 = v3102 - v3098;
        float v3106 = mad(v3104, v3105, v3098);
        float v3107 = f16tof32(v3074);
        float v3108 = max(0.0f, v3106);
        float v3109 = asfloat(0xbfb8aa3bu) * v3108;
        float v3110 = v3109 * v3107;
        float v3111 = exp2(v3078);
        bool v3112 = v2791 < v3111;
        uint v3113 = v3062 >> 16u;
        float v3114 = f16tof32(v3113);
        float v3115 = v3109 * v3114;
        float v3116 = f16tof32(v3062);
        float v3117 = v3109 * v3116;
        if (v3112)
        {
            // block 3119
            uint v3120 = v796 + 172u;
            uint v3121 = v3120 + v2362;
            uint4 v3122 = uint4(T0.Load(v3121), 0u, 0u, 0u);
            uint v3123 = v3122.x;
            bool v3124 = v3123 == 0u;
            float v3125 = v3124 ? v3111 : 1.0f;
            v3127 = v3125;
        }
        else
        {
            // block 3118
            v3127 = 0.0f;
        }
        // block 3126
        uint v3128 = v2412 & 255u;
        float v3129 = float(v3128);
        float v3130 = asfloat(0x3b808081u) * v3127;
        float v3131 = v3130 * v3129;
        bool v3132 = asfloat(0x3c23d70au) < v3131;
        if (v3132)
        {
            // block 3134
            uint v3135 = v2340 + 32u;
            uint v3136 = min(v3135, v2337);
            uint v3137 = v3136 + v2336;
            uint4 v3138 = uint4(T1.Load(v3137), 0u, 0u, 0u);
            uint v3139 = v3138.x;
            uint v3140 = (v2412 >> 8u) & 0xffu;
            float v3141 = float(v3140);
            float v3142 = asfloat(0x3b808081u) * v3141;
            float v3143 = v3142 * v2536;
            float v3144 = sqrt(v2532);
            float v3145 = -v3144;
            uint v3146 = v3139 & 255u;
            float v3147 = float(v3146);
            float v3148 = mad(asfloat(0x3b808081u), v3147, v3145);
            float v3149 = sqrt(v2534);
            float v3150 = -v3149;
            uint v3151 = (v3139 >> 8u) & 0xffu;
            float v3152 = float(v3151);
            float v3153 = mad(asfloat(0x3b808081u), v3152, v3150);
            float v3154 = sqrt(v2536);
            float v3155 = -v3154;
            uint v3156 = (v3139 >> 16u) & 0xffu;
            float v3157 = float(v3156);
            float v3158 = mad(asfloat(0x3b808081u), v3157, v3155);
            bool v3159 = 0u != v2537;
            float v3160 = v3159 ? 1.0f : 0.0f;
            float v3161 = mad(v3160, v3148, v3144);
            float v3162 = mad(v3160, v3153, v3149);
            float v3163 = mad(v3160, v3158, v3154);
            float v3164 = v3163 * v3131;
            uint v3165 = asuint(v3164);
            float v3166 = v3162 * v3131;
            uint v3167 = asuint(v3166);
            float v3168 = v3161 * v3131;
            uint v3169 = asuint(v3168);
            uint v3170 = (v2412 >> 16u) & 0xffu;
            float v3171 = float(v3170);
            float v3172 = mad(asfloat(0x3c008081u), v3171, -1.0f);
            uint v3173 = asuint(v3172);
            float v3174 = v3142 * v2534;
            float v3175 = v3142 * v2532;
            v3177 = v3165;
            v3178 = v3167;
            v3179 = v3169;
            v3180 = v3173;
            v3181 = 8u;
            v3182 = v3174;
            v3183 = v3175;
            v3184 = v3143;
        }
        else
        {
            // block 3133
            v3177 = 0u;
            v3178 = 0u;
            v3179 = 0u;
            v3180 = v2292;
            v3181 = 0u;
            v3182 = v2534;
            v3183 = v2532;
            v3184 = v2536;
        }
        // block 3176
        float v3185 = log2(v2105);
        float v3186 = v2785 * v3185;
        bool v3187 = v2785 == 0.0f;
        float v3188 = v3187 ? 0.0f : v3186;
        float v3189 = exp2(v3188);
        bool v3190 = v2792 < v3189;
        if (v3190)
        {
            // block 3192
            uint v3193 = v796 + 176u;
            uint v3194 = v3193 + v2362;
            uint4 v3195 = uint4(T0.Load(v3194), 0u, 0u, 0u);
            uint v3196 = v3195.x;
            bool v3197 = v3196 == 0u;
            float v3198 = v3197 ? v3189 : 1.0f;
            v3200 = v3198;
        }
        else
        {
            // block 3191
            v3200 = 0.0f;
        }
        // block 3199
        uint v3204 = finish0.z;
        uint v3205 = (v3204 >> 8u) & 0xffu;
        float v3206 = float(v3205);
        float v3207 = asfloat(0x3c40c0c2u) * v3200;
        float v3208 = v3207 * v3206;
        uint v3209 = v3204 & 255u;
        float v3210 = float(v3209);
        float v3211 = mad(asfloat(0x3c40c0c2u), v3210, -1.0f);
        float v3212 = mad(v3211, v3200, 1.0f);
        uint v3213 = (v2312 >> 13u) & 0x1u;
        bool v3214 = 1u == v3213;
        if (v3214)
        {
            // block 3217
            uint v3221 = finish0.y;
            uint v3222 = v3221 >> 24u;
            float v3223 = float(v3222);
            float v3224 = asfloat(0x3b808081u) * v2105;
            float v3225 = mad(v3224, v3223, v2844);
            uint v3226 = asuint(v3225);
            v3228 = v3226;
            v3229 = v298;
        }
        else
        {
            // block 3215
            uint v3216 = asuint(v2844);
            v3228 = v3216;
            v3229 = 0u;
        }
        // block 3227
        uint v3230 = v3204 >> 24u;
        bool v3231 = 0u != v3230;
        uint v3232 = asuint(v2388);
        uint v3233 = v3231 ? v3232 : 0u;
        float v3234 = v2110 * v2105;
        float v3235 = mad(v3234, v3183, v2290);
        float v3236 = mad(v3234, v3182, v2291);
        float v3237 = mad(v3234, v3184, v2289);
        float v3238 = -1.0f + v3212;
        float v3239 = 0.5f * v3238;
        uint v3240 = asuint(v3208);
        float v3241 = exp2(v3110);
        float v3242 = -1.0f + v3241;
        float v3243 = mad(v3242, v2105, 1.0f);
        float v3244 = exp2(v3115);
        float v3245 = -1.0f + v3244;
        float v3246 = mad(v3245, v2105, 1.0f);
        float v3247 = exp2(v3117);
        float v3248 = -1.0f + v3247;
        float v3249 = mad(v3248, v2105, 1.0f);
        uint v3250 = (v3016 >> 27u) & 0x1u;
        float v3251 = v3056 * v2105;
        uint v3252 = asuint(v2890);
        float v3253 = asfloat(0x3b808081u) * v2777;
        float v3254 = asfloat(0x3b808081u) * v2778;
        uint v3255 = asuint(v3254);
        float v3256 = asfloat(0x3b808081u) * v2776;
        v3258 = v2517;
        v3259 = v2518;
        v3260 = v3252;
        v3261 = v2519;
        v3262 = v3018;
        v3263 = v3017;
        v3264 = v3233;
        v3265 = v3228;
        v3266 = v3177;
        v3267 = v3250;
        v3268 = v3178;
        v3269 = v3239;
        v3270 = v3179;
        v3271 = v3240;
        v3272 = v3230;
        v3273 = v3075;
        v3274 = v2723;
        v3275 = v2724;
        v3276 = v2725;
        v3277 = v2726;
        v3278 = v3251;
        v3279 = v3243;
        v3280 = v3246;
        v3281 = v3249;
        v3282 = v3180;
        v3283 = v3181;
        v3284 = v3237;
        v3285 = v3235;
        v3286 = v3236;
        v3287 = v3255;
        v3288 = v3256;
        v3289 = v3253;
        v3290 = v2395;
        v3291 = v3229;
    }
    else
    {
        // block 2303
        v3258 = v2096;
        v3259 = v2097;
        v3260 = v2098;
        v3261 = v2099;
        v3262 = v2286;
        v3263 = v2287;
        v3264 = 0u;
        v3265 = 0u;
        v3266 = 0u;
        v3267 = 0u;
        v3268 = 0u;
        v3269 = 0.0f;
        v3270 = 0u;
        v3271 = 0u;
        v3272 = 0u;
        v3273 = v2288;
        v3274 = 0.0f;
        v3275 = 0.0f;
        v3276 = 0.0f;
        v3277 = 0.0f;
        v3278 = 0.0f;
        v3279 = 1.0f;
        v3280 = 1.0f;
        v3281 = 1.0f;
        v3282 = v2292;
        v3283 = 0u;
        v3284 = v2289;
        v3285 = v2290;
        v3286 = v2291;
        v3287 = 0u;
        v3288 = 0.0f;
        v3289 = 0.0f;
        v3290 = v2208;
        v3291 = 0u;
    }
    // block 3257
    uint v3292 = v140 & 64u;
    bool v3293 = v3292 != 0u;
    if (v3293)
    {
        // block 3443
        v3445 = 0.0f;
        v3446 = 0.0f;
        v3447 = 0.0f;
        v3448 = 0.0f;
    }
    else
    {
        // block 3294
        uint v3295 = v20 + 84u;
        uint v3296 = min(v3295, v19);
        uint v3297 = v3296 + v18;
        uint4 v3298 = uint4(T4.Load(v3297), 0u, 0u, 0u);
        uint v3299 = v3298.x;
        uint v3300 = v810 & 12u;
        uint v3301 = 2147483584u - v3300;
        uint v3302 = v813 * 100u;
        uint v3307 = paintControl.w;
        uint v3308 = min(v3302, v3301);
        uint v3309 = v3308 + v3300;
        uint2 paintFlags = T3.Load2(v3309);
        uint v3311 = paintFlags.x;
        uint v3316 = paintControl.x;
        uint v3321 = paintFlags.y;
        uint v3322 = v3302 + 92u;
        uint v3323 = min(v3322, v3301);
        uint v3324 = v3323 + v3300;
        uint4 v3325 = uint4(T3.Load(v3324), 0u, 0u, 0u);
        uint v3326 = v3325.x;
        uint v3327 = v794 & 12u;
        uint v3328 = v796 + 76u;
        uint v3329 = v3328 + v3327;
        float4 v3330 = float4(T0.Load<float2>(v3329), 0.0f, 0.0f);
        float v3331 = v3330.x;
        float v3332 = v3330.y;
        uint v3333 = v3311 & 255u;
        float v3334 = float(v3333);
        uint v3335 = (v3311 >> 8u) & 0xffu;
        float v3336 = float(v3335);
        float v3337 = i.color0.w;
        float v3338 = mad(v3334, v3337, v3336);
        uint v3339 = v3321 & 255u;
        float v3340 = float(v3339);
        uint v3341 = (v3321 >> 8u) & 0xffu;
        float v3342 = float(v3341);
        float v3343 = mad(v3340, v3337, v3342);
        uint v3344 = v3326 >> 24u;
        float v3345 = float(v3344);
        float v3346 = asfloat(0x3e48c8cau) * v3345;
        float v3347 = v800 * v3346;
        float v3348 = mad(v3347, v77, v3331);
        uint v3349 = v3299 & 0x07ffffffu;
        uint v3350 = min(v3349, TITLE_LIMIT);
        Texture2D<float4> h3352 = ResourceDescriptorHeap[v3350];
        float v3353 = mad(v3347, v74, v3332);
        float4 v3354 = h3352.Sample(h96, float2(v3348, v3353));
        float v3355 = v3354.x;
        float v3356 = v3354.y;
        float v3357 = v3354.z;
        uint v3358 = v796 + 44u;
        uint v3359 = v3358 + v3327;
        float4 v3360 = float4(T0.Load<float2>(v3359), 0.0f, 0.0f);
        float v3361 = v3360.x;
        float v3362 = v3360.y;
        float v3363 = -v3361;
        float v3364 = 1.0f - v3356;
        float v3365 = mad(v3363, v3364, 1.0f);
        float v3366 = v3362 * v3365;
        float v3367 = saturate(v3366);
        float v3368 = asfloat(0x3b808081u) * v3338;
        float v3369 = v3368 * v3367;
        float v3370 = 1.0f - v3357;
        float v3371 = mad(v3363, v3370, 1.0f);
        float v3372 = v3362 * v3371;
        float v3373 = saturate(v3372);
        float v3374 = asfloat(0x3b808081u) * v3373;
        uint v3375 = (v3326 >> 16u) & 0xffu;
        float v3376 = float(v3375);
        float v3377 = v3374 * v3376;
        float v3378 = 1.0f - v3355;
        float v3379 = mad(v3363, v3378, 1.0f);
        float v3380 = v3362 * v3379;
        float v3381 = saturate(v3380);
        float v3382 = asfloat(0x3b808081u) * v3381;
        uint v3383 = (v3326 >> 8u) & 0xffu;
        float v3384 = float(v3383);
        float v3385 = v3382 * v3384;
        uint v3386 = (v3316 >> 18u) & 0x1u;
        bool v3387 = 1u == v3386;
        float v3388 = v3387 ? v3385 : 0.0f;
        uint v3389 = (v3316 >> 21u) & 0x1u;
        bool v3390 = 1u == v3389;
        float v3391 = v3390 ? v3377 : 0.0f;
        float v3392 = v3391 + v3388;
        uint v3393 = (v3316 >> 19u) & 0x1u;
        bool v3394 = 1u == v3393;
        float v3395 = v3394 ? v3385 : 0.0f;
        uint v3396 = (v3316 >> 22u) & 0x1u;
        bool v3397 = 1u == v3396;
        float v3398 = v3397 ? v3377 : 0.0f;
        float v3399 = v3398 + v3395;
        uint v3400 = (v3307 >> 8u) & 0xffu;
        float v3401 = float(v3400);
        float v3402 = mad(asfloat(0x3c008081u), v3401, -1.0f);
        float v3403 = mad(v3402, v3385, v3369);
        uint v3404 = (v3316 >> 25u) & 0x1u;
        bool v3405 = 1u == v3404;
        float v3406 = asfloat(0x3b808081u) * v3343;
        float v3407 = v3406 * v3367;
        float v3408 = saturate(v3407);
        float v3409 = v3405 ? v3408 : 0.0f;
        float v3410 = v3399 + v3409;
        uint v3411 = (v3316 >> 24u) & 0x1u;
        bool v3412 = 1u == v3411;
        float v3413 = v3412 ? v3408 : 0.0f;
        float v3414 = v3392 + v3413;
        uint v3415 = (v3316 >> 20u) & 0x1u;
        bool v3416 = 1u == v3415;
        float v3417 = v3416 ? v3385 : 0.0f;
        uint v3418 = (v3316 >> 23u) & 0x1u;
        bool v3419 = 1u == v3418;
        float v3420 = v3419 ? v3377 : 0.0f;
        float v3421 = v3420 + v3417;
        uint v3422 = v3307 >> 24u;
        float v3423 = float(v3422);
        float v3424 = mad(asfloat(0x3c008081u), v3423, -1.0f);
        float v3425 = mad(v3424, v3377, v3403);
        uint v3426 = (v3316 >> 26u) & 0x1u;
        bool v3427 = 1u == v3426;
        float v3428 = v3427 ? v3408 : 0.0f;
        float v3429 = v3421 + v3428;
        float v3430 = saturate(v3414);
        float v3431 = asfloat(0x3d20a0a1u) * v3430;
        uint v3432 = v3307 & 255u;
        float v3433 = float(v3432);
        float v3434 = v3431 * v3433;
        float v3435 = saturate(v3410);
        float v3436 = asfloat(0x3d20a0a1u) * v3435;
        uint v3437 = (v3307 >> 16u) & 0xffu;
        float v3438 = float(v3437);
        float v3439 = v3436 * v3438;
        float v3440 = max(v3425, -1.0f);
        float v3441 = min(v3440, 1.0f);
        float v3442 = saturate(v3429);
        v3445 = v3441;
        v3446 = v3439;
        v3447 = v3442;
        v3448 = v3434;
    }
    // block 3444
    bool v3449 = v3286 < v3284;
    uint v3457 = paintControl.z;
    float v3458 = max(v3286, v3284);
    bool v3459 = v3285 < v3458;
    float v3460 = min(v3285, v3458);
    float v3461 = min(v3286, v3284);
    float v3462 = v3460 - v3461;
    float v3463 = v3449 ? asfloat(0x3f2aaaabu) : asfloat(0xbeaaaaabu);
    float v3464 = v3449 ? -1.0f : 0.0f;
    float v3465 = v3459 ? v3463 : v3464;
    float v3466 = asfloat(0x3b808081u) * v2105;
    float v3467 = v3466 * v3446;
    float v3468 = min(v3460, v3461);
    float v3469 = max(v3285, v3458);
    float v3470 = v3469 - v3468;
    float v3471 = mad(6.0f, v3470, asfloat(0x2edbe6ffu));
    float v3472 = 1.0f / v3471;
    float v3473 = mad(v3462, v3472, v3465);
    bool v3474 = v3470 == 0.0f;
    float v3475 = asfloat(0x2edbe6ffu) + v3469;
    float v3476 = 1.0f / v3475;
    float v3477 = v3470 * v3476;
    float v3478 = v3474 ? 0.0f : v3477;
    float v3479 = v3466 * v3448;
    float v3480 = -v3479;
    uint v3481 = v3457 & 255u;
    float v3482 = float(v3481);
    float v3483 = mad(v3480, v3482, v3273);
    float v3484 = 1.0f - v3290;
    float v3485 = v3484 * 2.0f;
    float v3486 = -0.5f + v109;
    float v3487 = v3486 * v3485;
    float v3488 = mad(v3467, v3482, v3278);
    uint v3489 = (v3457 >> 16u) & 0xffu;
    float v3490 = float(v3489);
    float v3491 = v3490 * v2104;
    uint v3492 = (v3457 >> 8u) & 0xffu;
    float v3493 = float(v3492);
    float v3494 = mad(v3493, v2106, v3491);
    float v3495 = mad(v3482, v2105, v3494);
    float v3496 = asfloat(0x3b808081u) * v3495;
    float v3497 = mad(v3496, v3447, v3262);
    uint v3498 = v813 << 1u;
    uint v3499 = v3498 + v813;
    bool v3500 = 0.0f > v3487;
#if LARP_VEHICLE_PAINT
    // Both signs and the optional second adjustment use these same two words.
    uint paintBias = (v9 >> 26u) & 12u;
    uint adjust2 = T1.Load(rawAddress((v3499 + 2u) * 76u + 28u, paintBias));
    uint adjust0 = T1.Load(rawAddress(v3499 * 76u + 28u, paintBias));
#endif
    if (v3500)
    {
        // block 3532
#if LARP_VEHICLE_PAINT
        uint v3542 = adjust2;
        uint v3548 = adjust0;
#else
        uint v3533 = v9 >> 26u;
        uint v3534 = v3533 & 12u;
        uint v3535 = 2147483584u - v3534;
        uint v3536 = 2u + v3499;
        uint v3537 = v3536 * 76u;
        uint v3538 = v3537 + 28u;
        uint v3539 = min(v3538, v3535);
        uint v3540 = v3539 + v3534;
        uint4 v3541 = uint4(T1.Load(v3540), 0u, 0u, 0u);
        uint v3542 = v3541.x;
        uint v3543 = v3499 * 76u;
        uint v3544 = v3543 + 28u;
        uint v3545 = min(v3544, v3535);
        uint v3546 = v3545 + v3534;
        uint4 v3547 = uint4(T1.Load(v3546), 0u, 0u, 0u);
        uint v3548 = v3547.x;
#endif
        uint v3549 = (v3542 >> 16u) & 0xffu;
        float v3550 = float(v3549);
        float v3551 = v3550 * v2104;
        uint v3552 = (v3548 >> 16u) & 0xffu;
        float v3553 = float(v3552);
        float v3554 = v2106 + v2105;
        float v3555 = mad(v3553, v3554, v3551);
        float v3556 = asfloat(0xbb808081u) * v3555;
        float v3557 = -v3487;
        float v3558 = saturate(v3557);
        float v3559 = mad(v3556, v3558, 1.0f);
        float v3560 = -v3559;
        float v3561 = 1.0f - v3478;
        float v3562 = mad(v3560, v3561, 1.0f);
        float v3563 = v3559 * v3469;
        v3565 = v3563;
        v3566 = v3562;
    }
    else
    {
        // block 3501
#if LARP_VEHICLE_PAINT
        uint v3511 = adjust2;
        uint v3517 = adjust0;
#else
        uint v3502 = v9 >> 26u;
        uint v3503 = v3502 & 12u;
        uint v3504 = 2147483584u - v3503;
        uint v3505 = 2u + v3499;
        uint v3506 = v3505 * 76u;
        uint v3507 = v3506 + 28u;
        uint v3508 = min(v3507, v3504);
        uint v3509 = v3508 + v3503;
        uint4 v3510 = uint4(T1.Load(v3509), 0u, 0u, 0u);
        uint v3511 = v3510.x;
        uint v3512 = v3499 * 76u;
        uint v3513 = v3512 + 28u;
        uint v3514 = min(v3513, v3504);
        uint v3515 = v3514 + v3503;
        uint4 v3516 = uint4(T1.Load(v3515), 0u, 0u, 0u);
        uint v3517 = v3516.x;
#endif
        uint v3518 = v3511 >> 24u;
        float v3519 = float(v3518);
        float v3520 = v3519 * v2104;
        uint v3521 = v3517 >> 24u;
        float v3522 = float(v3521);
        float v3523 = v2106 + v2105;
        float v3524 = mad(v3522, v3523, v3520);
        float v3525 = asfloat(0xbb808081u) * v3524;
        float v3526 = saturate(v3487);
        float v3527 = mad(v3525, v3526, 1.0f);
        float v3528 = -v3527;
        float v3529 = 1.0f - v3469;
        float v3530 = mad(v3528, v3529, 1.0f);
        float v3531 = v3527 * v3478;
        v3565 = v3530;
        v3566 = v3531;
    }
    // block 3564
    bool v3567 = 0.0f < v3445;
    bool v3568 = 0.0f > v3445;
    bool v3569 = v3567 || v3568;
    if (v3569)
    {
        // block 3571
        float v3572 = v3482 * v2105;
        float v3573 = v3491 + v3572;
        uint v3574 = v9 >> 26u;
#if LARP_VEHICLE_PAINT
        uint v3583 = adjust2;
        uint v3589 = adjust0;
#else
        uint v3575 = v3574 & 12u;
        uint v3576 = 2147483584u - v3575;
        uint v3577 = 2u + v3499;
        uint v3578 = v3577 * 76u;
        uint v3579 = v3578 + 28u;
        uint v3580 = min(v3579, v3576);
        uint v3581 = v3580 + v3575;
        uint4 v3582 = uint4(T1.Load(v3581), 0u, 0u, 0u);
        uint v3583 = v3582.x;
        uint v3584 = v3499 * 76u;
        uint v3585 = v3584 + 28u;
        uint v3586 = min(v3585, v3576);
        uint v3587 = v3586 + v3575;
        uint4 v3588 = uint4(T1.Load(v3587), 0u, 0u, 0u);
        uint v3589 = v3588.x;
#endif
        float v3590 = v3493 * v2106;
        float v3591 = v3573 + v3590;
        float v3592 = asfloat(0x3b808081u) * v3445;
        float v3593 = v3592 * v3591;
        uint v3594 = (v3589 >> 8u) & 0xffu;
        float v3595 = float(v3594);
        float v3596 = v2105 + v2106;
        float v3597 = v3595 * v3596;
        uint v3598 = (v3583 >> 8u) & 0xffu;
        float v3599 = float(v3598);
        float v3600 = mad(v3599, v2104, v3597);
        float v3601 = mad(asfloat(0xbb808081u), v3600, -0.0f);
        float v3602 = mad(v3601, v3593, 1.0f);
        float v3603 = -v3602;
        float v3604 = 1.0f - v3565;
        float v3605 = mad(v3603, v3604, 1.0f);
        float v3606 = v3602 * v3566;
        v3608 = v3605;
        v3609 = v3606;
    }
    else
    {
        // block 3570
        v3608 = v3565;
        v3609 = v3566;
    }
    // block 3607
    uint v3610 = asuint(v3473);
    uint v3611 = 2147483647u & v3610;
    float v3612 = asfloat(v3611);
    float v3613 = mad(v3612, 6.0f, -3.0f);
    float v3614 = abs(v3613);
    float v3615 = v3614 + -1.0f;
    float v3616 = saturate(v3615);
    float v3617 = -1.0f + v3616;
    float v3618 = mad(v3617, v3609, 1.0f);
    float v3619 = v3618 * v3608;
    float v3620 = mad(6.0f, v3612, -4.0f);
    float v3621 = abs(v3620);
    float v3622 = 2.0f - v3621;
    float v3623 = saturate(v3622);
    float v3624 = -1.0f + v3623;
    float v3625 = mad(v3624, v3609, 1.0f);
    float v3626 = v3625 * v3608;
    float v3627 = mad(6.0f, v3612, -2.0f);
    float v3628 = abs(v3627);
    float v3629 = 2.0f - v3628;
    float v3630 = saturate(v3629);
    float v3631 = -1.0f + v3630;
    float v3632 = mad(v3631, v3609, 1.0f);
    float v3633 = v3632 * v3608;
    uint v3634 = v140 & 4u;
    bool v3635 = v3634 != 0u;
    float v3636 = saturate(v3497);
    float v3637 = saturate(v3488);
    uint v3638 = asuint(v3637);
    float v3639 = saturate(v3483);
    uint v3640 = asuint(v3639);
    if (v3635)
    {
        // block 4181
        v4183 = v126;
        v4184 = v136;
        v4185 = v1274;
        v4186 = v1275;
        v4187 = v1276;
        v4188 = v1277;
        v4189 = v1278;
        v4190 = v3636;
        v4191 = v2101;
        v4192 = v3263;
        v4193 = v3266;
        v4194 = v3268;
        v4195 = v3270;
        v4196 = v3633;
        v4197 = v3619;
        v4198 = v3626;
        v4199 = v3640;
        v4200 = v3638;
        v4201 = v3282;
        v4202 = v2105;
        v4203 = v3283;
    }
    else
    {
        // block 3641
        uint v3642 = v20 + 12u;
        uint v3643 = min(v3642, v19);
        uint v3644 = v3643 + v18;
        uint2 arrayMasks = T4.Load2(v3644);
        uint v3646 = arrayMasks.x;
        float v3647 = v2103 + v706;
        bool v3648 = 0.0f < v3647;
        uint v3649 = v3646 & 0x07ffffffu;
        uint v3650 = min(v3649, TITLE_LIMIT);
        Texture2DArray<float4> h3652 = ResourceDescriptorHeap[v3650];
        if (v3648)
        {
            // block 3654
            uint v3659 = arrayMasks.y;
            uint v3660 = v9 >> 28u;
            uint v3661 = v3660 & 12u;
            uint v3662 = v796 + 480u;
            uint v3663 = v3662 + v3661;
            float4 v3664 = float4(T0.Load<float>(v3663), 0.0f, 0.0f, 0.0f);
            float v3665 = v3664.x;
            uint v3666 = v796 + 712u;
            uint v3667 = v3666 + v3661;
            uint4 v3668 = uint4(T0.Load(v3667), 0u, 0u, 0u);
            uint v3669 = v3668.x;
            uint v3703 = v796 + 872u;
            uint v3704 = v3703 + v3661;
            float4 v3705 = float4(T0.Load<float>(v3704), 0.0f, 0.0f, 0.0f);
            float v3706 = v3705.x;
            uint v3722 = v796 + 40u;
            uint v3723 = v3722 + v3661;
            float4 v3724 = float4(T0.Load<float>(v3723), 0.0f, 0.0f, 0.0f);
            float v3725 = v3724.x;
            uint v3726 = v796 + 200u;
            uint v3727 = v3726 + v3661;
            float4 v3728 = float4(T0.Load<float>(v3727), 0.0f, 0.0f, 0.0f);
            float v3729 = v3728.x;
            uint v3735 = v3659 & 0x07ffffffu;
            uint v3736 = min(v3735, TITLE_LIMIT);
            Texture2DArray<float4> h3738 = ResourceDescriptorHeap[v3736];
            float v3739 = v800 * v3665;
            float v3740 = v3739 * v74;
            float v3741 = float(v3669);
            float v3742 = v3739 * v77;
            float4 v3743 = h3738.Sample(h80, float3(v3742, v3740, v3741));
            float v3744 = v3743.z;
            uint4 v3745 = cb128[21u];
            uint v3746 = v3745.y;
            float v3747 = asfloat(v3746);
            bool v3748 = v3747 >= 0.0f;
            uint v3749 = asuint(v3741);
            uint v3750 = v3748 ? v3746 : v3749;
            float v3751 = asfloat(v3750);
            float v3752 = trunc(v3751);
            float v3753 = round(v3752);
            float4 v3754 = h3652.Sample(h80, float3(v3742, v3740, v3753));
            float v3755 = v3754.x;
            float v3756 = v3754.y;
            uint v3670 = v796 + 748u;
            uint v3671 = v3670 + v3661;
            float4 v3672 = T0.Load<float4>(v3671);
            float v3673 = v3672.x;
            float v3674 = v3672.y;
            float v3675 = v3672.z;
            float v3676 = v3672.w;
            float v3757 = max(v2103, v706);
            float v3758 = v3757 - v3706;
            bool v3759 = v3758 == 0.0f;
            float v3760 = 1.0f - v3706;
            float v3761 = 1.0f / v3760;
            float v3762 = v3758 * v3761;
            float v3763 = v3759 ? 0.0f : v3762;
            float v3764 = saturate(v3763);
            float v3765 = v3764 * v3764;
            uint v3698 = v796 + 692u;
            uint v3699 = v3698 + v3661;
            float4 v3700 = float4(T0.Load<float2>(v3699), 0.0f, 0.0f);
            float v3701 = v3700.x;
            float v3702 = v3700.y;
            float v3766 = v3729 * v3765;
            float v3767 = v3725 * v3765;
            float v3768 = -v3767;
            float v3769 = mad(v3764, -2.0f, 3.0f);
            float v3770 = mad(v3768, v3769, v3639);
            float v3771 = mad(v3766, v3769, v3637);
            float v3772 = v3674 - v3675;
            float v3773 = v300 - v3772;
            float v3774 = v3702 - v3701;
            bool v3775 = v3773 == 0.0f;
            float v3776 = 1.0f / v3675;
            float v3777 = v3773 * v3776;
            float v3778 = v3775 ? 0.0f : v3777;
            float v3779 = v3757 - v3701;
            bool v3780 = v3779 == 0.0f;
            uint v3712 = v796 + 620u;
            uint v3713 = v3712 + v3661;
            float4 v3714 = float4(T0.Load<float>(v3713), 0.0f, 0.0f, 0.0f);
            float v3715 = v3714.x;
            uint v3716 = v796 + 240u;
            uint v3717 = v3716 + v3661;
            float4 v3718 = float4(T0.Load<float3>(v3717), 0.0f);
            float v3719 = v3718.x;
            float v3720 = v3718.y;
            float v3721 = v3718.z;
            float v3781 = 1.0f / v3774;
            float v3782 = v3779 * v3781;
            float v3783 = v3780 ? 0.0f : v3782;
            float v3784 = saturate(v3778);
            float v3785 = v3784 * v3784;
            float v3786 = mad(v3784, -2.0f, 3.0f);
            float v3787 = v3785 * v3786;
            float v3788 = v3715 * v706;
            float v3789 = max(v3673, v3788);
            float v3790 = v3787 * v3789;
            float v3791 = saturate(v3783);
            float v3792 = v3791 * v3791;
            float v3793 = mad(v3791, -2.0f, 3.0f);
            float v3794 = v3792 * v3793;
            float v3795 = -v3619;
            float v3796 = -v3676;
            float v3797 = mad(v3796, v3790, 1.0f);
            uint v3691 = v796 + 660u;
            uint v3692 = v3691 + v3661;
            float4 v3693 = T0.Load<float4>(v3692);
            float v3694 = v3693.x;
            float v3695 = v3693.y;
            float v3696 = v3693.z;
            float v3697 = v3693.w;
            float v3798 = mad(v3797, v3719, v3795);
            float v3799 = mad(v3798, v3794, v3619);
            float v3800 = -v3633;
            float v3801 = mad(v3797, v3720, v3800);
            float v3802 = -v3626;
            float v3803 = mad(v3797, v3721, v3802);
            float v3804 = mad(v3801, v3794, v3633);
            float v3805 = mad(v3803, v3794, v3626);
            uint v3677 = v796 + 592u;
            uint v3678 = v3677 + v3661;
            float4 v3679 = T0.Load<float4>(v3678);
            float v3680 = v3679.x;
            float v3681 = v3679.y;
            float v3682 = v3679.z;
            float v3683 = v3679.w;
            uint v3684 = v796 + 324u;
            uint v3685 = v3684 + v3661;
            float4 v3686 = T0.Load<float4>(v3685);
            float v3687 = v3686.x;
            float v3688 = v3686.y;
            float v3689 = v3686.z;
            float v3690 = v3686.w;
            float v3806 = v3757 - v3694;
            bool v3807 = v3806 == 0.0f;
            float v3808 = v3695 - v3694;
            float v3809 = 1.0f / v3808;
            float v3810 = v3806 * v3809;
            float v3811 = v3807 ? 0.0f : v3810;
            float v3812 = v3680 + v3680;
            float v3813 = -0.5f + v3744;
            float v3814 = v3813 * v3812;
            uint v3707 = v796 + 764u;
            uint v3708 = v3707 + v3661;
            float4 v3709 = float4(T0.Load<float2>(v3708), 0.0f, 0.0f);
            float v3710 = v3709.x;
            float v3711 = v3709.y;
            float v3815 = v3689 - v3263;
            float v3816 = v3690 - v3689;
            float v3817 = mad(v3816, v3814, v3815);
            float v3818 = saturate(v3811);
            float v3819 = v3818 * v3818;
            float v3820 = v3819 * v3817;
            float v3821 = mad(v3818, -2.0f, 3.0f);
            float v3822 = mad(v3820, v3821, v3263);
            float v3823 = v3688 - v3687;
            float v3824 = mad(v3823, v3814, v3687);
            float v3825 = v3710 - v3824;
            float v3826 = v3711 - v3710;
            float v3827 = mad(v3826, v3814, v3825);
            float v3828 = v3824 - v3636;
            uint v3730 = v796 + 556u;
            uint v3731 = v3730 + v3661;
            float4 v3732 = float4(T0.Load<float2>(v3731), 0.0f, 0.0f);
            float v3733 = v3732.x;
            float v3734 = v3732.y;
            float v3829 = mad(v3790, v3827, v3828);
            float v3830 = v3697 - v3696;
            float v3831 = v3757 - v3696;
            bool v3832 = v3831 == 0.0f;
            float v3833 = 1.0f / v3830;
            float v3834 = v3831 * v3833;
            float v3835 = v3832 ? 0.0f : v3834;
            float v3836 = saturate(v3835);
            float v3837 = v3836 * v3836;
            float v3838 = v3837 * v3829;
            float v3839 = mad(v3836, -2.0f, 3.0f);
            float v3840 = mad(v3838, v3839, v3636);
            float v3841 = v706 - v3733;
            bool v3842 = v3841 == 0.0f;
            float v3843 = v3734 - v3733;
            float v3844 = 1.0f / v3843;
            float v3845 = v3841 * v3844;
            float v3846 = v3842 ? 0.0f : v3845;
            float v3847 = -v3841;
            bool v3848 = v3847 == 0.0f;
            float v3849 = v3847 * v3844;
            float v3850 = v3848 ? 0.0f : v3849;
            float v3851 = v3683 - v3682;
            float v3852 = asfloat(v1278);
            float v3853 = saturate(v3846);
            float v3854 = -v3853;
            float v3855 = mad(v3854, v3852, v3852);
            float v3856 = v3850 + 1.0f;
            float v3857 = saturate(v3856);
            float v3858 = v3857 * v1277;
            float v3859 = mad(v3756, 2.0f, -1.0f);
            float v3860 = v3681 * v3859;
            float v3861 = v3757 - v3682;
            bool v3862 = v3861 == 0.0f;
            float v3863 = 1.0f / v3851;
            float v3864 = v3861 * v3863;
            float v3865 = v3862 ? 0.0f : v3864;
            float v3866 = -v1274;
            float v3867 = saturate(v3865);
            float v3868 = mad(v3755, 2.0f, -1.0f);
            float v3869 = v3681 * v3868;
            float v3870 = mad(v3869, v3867, v3866);
            float v3871 = -v1275;
            float v3872 = mad(v3860, v3867, v3871);
            float v3873 = mad(v3870, v3757, v1274);
            float v3874 = 1.0f - v2101;
            float v3875 = mad(v3853, v3874, v2101);
            float v3876 = mad(v3872, v3757, v1275);
            float v3877 = 1.0f - v3757;
            float v3878 = v3877 * v2105;
            bool v3879 = 0.0f < v706;
            float v3880 = v3857 * v1276;
            float v3881 = v3857 * v126;
            float v3882 = v3857 * v136;
            uint v3883 = asuint(v3855);
            float v3884 = saturate(v3771);
            uint v3885 = asuint(v3884);
            float v3886 = saturate(v3770);
            uint v3887 = asuint(v3886);
            if (v3879)
            {
                // block 3889
                uint v3890 = v9 >> 28u;
                uint v3891 = v3890 & 12u;
                uint v3892 = v796 + 720u;
                uint v3893 = v3892 + v3891;
                uint4 v3894 = uint4(T0.Load(v3893), 0u, 0u, 0u);
                uint v3895 = v3894.x;
                uint v3896 = v796 + 728u;
                uint v3897 = v3896 + v3891;
                float4 v3898 = float4(T0.Load<float>(v3897), 0.0f, 0.0f, 0.0f);
                float v3899 = v3898.x;
                uint v3900 = v796 + 632u;
                uint v3901 = v3900 + v3891;
                float4 v3902 = float4(T0.Load<float3>(v3901), 0.0f);
                float v3903 = v3902.x;
                float v3904 = v3902.y;
                float v3905 = v3902.z;
                float v3906 = float(v3895);
                uint v3907 = asuint(v3906);
                uint v3908 = v3748 ? v3746 : v3907;
                float v3909 = asfloat(v3908);
                float v3910 = trunc(v3909);
                float v3911 = round(v3910);
                float v3912 = v800 * v3899;
                float v3913 = v3912 * v74;
                float v3914 = v3912 * v77;
                float4 v3915 = h3652.Sample(h80, float3(v3914, v3913, v3911));
                float v3916 = v3915.x;
                float v3917 = v3915.y;
                float v3918 = v706 - v3904;
                bool v3919 = v3918 == 0.0f;
                float v3920 = v3905 - v3904;
                float v3921 = 1.0f / v3920;
                float v3922 = v3918 * v3921;
                float v3923 = v3919 ? 0.0f : v3922;
                float v3924 = mad(v3917, 2.0f, -1.0f);
                float v3925 = v3903 * v3924;
                float v3926 = mad(v3916, 2.0f, -1.0f);
                float v3927 = v3903 * v3926;
                float v3928 = saturate(v3923);
                float v3929 = mad(v3927, v3928, v3880);
                float v3930 = mad(v3925, v3928, v3858);
                float v3931 = mad(v3925, v3928, v3881);
                float v3932 = mad(v3927, v3928, v3882);
                v3934 = v3931;
                v3935 = v3932;
                v3936 = v3873;
                v3937 = v3876;
                v3938 = v3929;
                v3939 = v3930;
                v3940 = v3883;
                v3941 = v3840;
                v3942 = v3875;
                v3943 = v3822;
                v3944 = v3804;
                v3945 = v3799;
                v3946 = v3805;
                v3947 = v3887;
                v3948 = v3885;
                v3949 = v3878;
            }
            else
            {
                // block 3888
                v3934 = v3881;
                v3935 = v3882;
                v3936 = v3873;
                v3937 = v3876;
                v3938 = v3880;
                v3939 = v3858;
                v3940 = v3883;
                v3941 = v3840;
                v3942 = v3875;
                v3943 = v3822;
                v3944 = v3804;
                v3945 = v3799;
                v3946 = v3805;
                v3947 = v3887;
                v3948 = v3885;
                v3949 = v3878;
            }
        }
        else
        {
            // block 3653
            v3934 = v126;
            v3935 = v136;
            v3936 = v1274;
            v3937 = v1275;
            v3938 = v1276;
            v3939 = v1277;
            v3940 = v1278;
            v3941 = v3636;
            v3942 = v2101;
            v3943 = v3263;
            v3944 = v3633;
            v3945 = v3619;
            v3946 = v3626;
            v3947 = v3640;
            v3948 = v3638;
            v3949 = v2105;
        }
        // block 3933
        uint v3950 = v796 + 272u;
        uint v3951 = v9 >> 28u;
        uint v3952 = v3951 & 12u;
        uint v3953 = v3950 + v3952;
        float4 v3954 = T0.Load<float4>(v3953);
        float v3955 = v3954.x;
        float v3956 = v3954.y;
        float v3957 = v3954.z;
        float v3958 = v3954.w;
        float v3959 = saturate(v3958);
        bool v3960 = 0.0f >= v3959;
        if (v3960)
        {
            // block 4180
            v4183 = v3934;
            v4184 = v3935;
            v4185 = v3936;
            v4186 = v3937;
            v4187 = v3938;
            v4188 = v3939;
            v4189 = v3940;
            v4190 = v3941;
            v4191 = v3942;
            v4192 = v3943;
            v4193 = v3266;
            v4194 = v3268;
            v4195 = v3270;
            v4196 = v3944;
            v4197 = v3945;
            v4198 = v3946;
            v4199 = v3947;
            v4200 = v3948;
            v4201 = v3282;
            v4202 = v3949;
            v4203 = v3283;
        }
        else
        {
            // block 3961
            uint v3962 = v297 << 5u;
            uint v3963 = v3962 | 24u;
            uint v3964 = v9 >> 16u;
            uint v3965 = v3964 & 12u;
            uint v3966 = v3963 + v3965;
            uint4 v3967 = uint4(T6.Load(v3966), 0u, 0u, 0u);
            uint v3968 = v3967.x;
            uint v3969 = v3968 & 131072u;
            bool v3970 = v3969 == 0u;
            if (v3970)
            {
                // block 3984
                v3986 = 0u;
            }
            else
            {
                // block 3971
                uint v3980 = paintControl.x;
                uint v3981 = (v3980 >> 3u) & 0x1u;
                bool v3982 = 1u == v3981;
                uint v3983 = v3982 ? 4294967295u : 0u;
                v3986 = v3983;
            }
            // block 3985
            bool v3987 = 4294967295u == v3986;
            if (v3987)
            {
                // block 3989
                uint v3990 = v796 + 288u;
                uint v3991 = v3990 + v3952;
                float4 v3992 = T0.Load<float4>(v3991);
                float v3993 = v3992.x;
                float v3994 = v3992.y;
                float v3995 = v3992.z;
                float v3996 = v3992.w;
                float v3997 = v2299 - v3994;
                float v3998 = v2300 - v3993;
                float v3999 = v2298 - v3995;
                float v4000 = v3997 * v3997;
                float v4001 = mad(v3998, v3998, v4000);
                float v4002 = mad(v3999, v3999, v4001);
                float v4003 = sqrt(v4002);
                float v4004 = -v4003;
                float v4005 = 1.0f / v3996;
                float v4006 = mad(v4004, v4005, 1.0f);
                float v4007 = asfloat(0x40555555u) * v4006;
                float v4008 = saturate(v4007);
                float v4009 = v4008 * v3959;
                bool v4010 = 0.0f < v4009;
                if (v4010)
                {
                    // block 4012
                    uint v4013 = v796 + 712u;
                    uint v4014 = v4013 + v3952;
                    uint4 v4015 = uint4(T0.Load(v4014), 0u, 0u, 0u);
                    uint v4016 = v4015.x;
                    float v4017 = -v4009;
                    float v4018 = mad(v4017, v3943, v3943);
                    float v4019 = v3957 - v3946;
                    float v4020 = mad(v4019, v4009, v3946);
                    float v4021 = 1.0f - v3941;
                    float v4022 = mad(v4009, v4021, v3941);
                    uint v4023 = v796 + 480u;
                    uint v4024 = v4023 + v3952;
                    float4 v4025 = float4(T0.Load<float>(v4024), 0.0f, 0.0f, 0.0f);
                    float v4026 = v4025.x;
                    uint4 v4027 = cb128[21u];
                    uint v4028 = v4027.y;
                    float v4029 = asfloat(v4028);
                    bool v4030 = v4029 >= 0.0f;
                    float v4031 = float(v4016);
                    uint v4032 = asuint(v4031);
                    uint v4033 = v4030 ? v4028 : v4032;
                    float v4034 = asfloat(v4033);
                    float v4035 = trunc(v4034);
                    float v4036 = round(v4035);
                    float v4037 = v800 * v4026;
                    float v4038 = v4037 * v74;
                    float v4039 = v4037 * v77;
                    float4 v4040 = h3652.Sample(h80, float3(v4039, v4038, v4036));
                    float v4041 = v4040.x;
                    float v4042 = v4040.y;
                    uint v4043 = v796 + 596u;
                    uint v4044 = v4043 + v3952;
                    float4 v4045 = float4(T0.Load<float3>(v4044), 0.0f);
                    float v4046 = v4045.x;
                    float v4047 = v4045.y;
                    float v4048 = v4045.z;
                    uint v4049 = v796 + 116u;
                    uint v4050 = v4049 + v3952;
                    float4 v4051 = float4(T0.Load<float>(v4050), 0.0f, 0.0f, 0.0f);
                    float v4052 = v4051.x;
                    float v4053 = v3955 - v3945;
                    float v4054 = mad(v4053, v4009, v3945);
                    float v4055 = v3956 - v3944;
                    float v4056 = mad(v4055, v4009, v3944);
                    uint v4057 = v796 + 144u;
                    uint v4058 = v4057 + v3952;
                    float4 v4059 = float4(T0.Load<float>(v4058), 0.0f, 0.0f, 0.0f);
                    float v4060 = v4059.x;
                    bool v4061 = v4052 == 0.0f;
                    float v4062 = log2(v4009);
                    float v4063 = v4052 * v4062;
                    float v4064 = v4061 ? 0.0f : v4063;
                    float v4065 = v4009 - v4047;
                    bool v4066 = v4065 == 0.0f;
                    float v4067 = v4048 - v4047;
                    float v4068 = 1.0f / v4067;
                    float v4069 = v4065 * v4068;
                    float v4070 = v4066 ? 0.0f : v4069;
                    float v4071 = mad(v4042, 2.0f, -1.0f);
                    float v4072 = v4046 * v4071;
                    float v4073 = -v3936;
                    float v4074 = mad(v4041, 2.0f, -1.0f);
                    float v4075 = v4046 * v4074;
                    float v4076 = saturate(v4070);
                    float v4077 = mad(v4075, v4076, v4073);
                    float v4078 = -v3937;
                    float v4079 = mad(v4072, v4076, v4078);
                    float v4080 = mad(v4077, v4009, v3936);
                    float v4081 = mad(v4079, v4009, v3937);
                    float v4082 = exp2(v4064);
                    bool v4083 = v4060 < v4082;
                    float v4084 = v3949 - v4009;
                    if (v4083)
                    {
                        // block 4086
                        uint v4087 = v796 + 172u;
                        uint v4088 = v4087 + v3952;
                        uint4 v4089 = uint4(T0.Load(v4088), 0u, 0u, 0u);
                        uint v4090 = v4089.x;
                        bool v4091 = v4090 == 0u;
                        float v4092 = v4091 ? v4082 : 1.0f;
                        v4094 = v4092;
                    }
                    else
                    {
                        // block 4085
                        v4094 = 0.0f;
                    }
                    // block 4093
                    uint v4095 = v9 >> 26u;
                    uint v4096 = v4095 & 12u;
                    uint v4097 = 2147483584u - v4096;
                    uint v4098 = v3499 * 76u;
                    uint v4099 = v4098 + 72u;
                    uint v4100 = min(v4099, v4097);
                    uint v4101 = v4100 + v4096;
                    uint4 v4102 = uint4(T1.Load(v4101), 0u, 0u, 0u);
                    uint v4103 = v4102.x;
                    uint v4104 = v4103 & 255u;
                    float v4105 = float(v4104);
                    float v4106 = asfloat(0x3b808081u) * v4094;
                    float v4107 = v4106 * v4105;
                    bool v4108 = asfloat(0x3c23d70au) < v4107;
                    float v4109 = saturate(v4084);
                    if (v4108)
                    {
                        // block 4111
                        uint v4120 = paintControl.x;
                        uint v4121 = v4098 + 32u;
                        uint v4122 = min(v4121, v4097);
                        uint v4123 = v4122 + v4096;
                        uint4 v4124 = uint4(T1.Load(v4123), 0u, 0u, 0u);
                        uint v4125 = v4124.x;
                        uint v4126 = (v4103 >> 8u) & 0xffu;
                        float v4127 = float(v4126);
                        float v4128 = asfloat(0x3b808081u) * v4127;
                        float v4129 = v4128 * v4020;
                        float v4130 = sqrt(v4054);
                        float v4131 = -v4130;
                        uint v4132 = v4125 & 255u;
                        float v4133 = float(v4132);
                        float v4134 = mad(asfloat(0x3b808081u), v4133, v4131);
                        float v4135 = sqrt(v4056);
                        float v4136 = -v4135;
                        uint v4137 = (v4125 >> 8u) & 0xffu;
                        float v4138 = float(v4137);
                        float v4139 = mad(asfloat(0x3b808081u), v4138, v4136);
                        float v4140 = sqrt(v4020);
                        float v4141 = -v4140;
                        uint v4142 = (v4125 >> 16u) & 0xffu;
                        float v4143 = float(v4142);
                        float v4144 = mad(asfloat(0x3b808081u), v4143, v4141);
                        uint v4145 = (v4120 >> 4u) & 0x1u;
                        bool v4146 = 1u == v4145;
                        float v4147 = v4146 ? 1.0f : 0.0f;
                        float v4148 = mad(v4147, v4134, v4130);
                        float v4149 = mad(v4147, v4139, v4135);
                        float v4150 = mad(v4147, v4144, v4140);
                        float v4151 = asfloat(v3270);
                        float v4152 = mad(v4148, v4107, v4151);
                        float v4153 = asfloat(v3268);
                        float v4154 = mad(v4149, v4107, v4153);
                        float v4155 = asfloat(v3266);
                        float v4156 = mad(v4150, v4107, v4155);
                        uint v4157 = asuint(v4156);
                        uint v4158 = asuint(v4154);
                        uint v4159 = asuint(v4152);
                        float v4160 = v4128 * v4056;
                        float v4161 = v4128 * v4054;
                        uint v4162 = (v4103 >> 16u) & 0xffu;
                        float v4163 = float(v4162);
                        float v4164 = mad(asfloat(0x3c008081u), v4163, -1.0f);
                        uint v4165 = asuint(v4164);
                        v4167 = v4080;
                        v4168 = v4081;
                        v4169 = v4022;
                        v4170 = v4018;
                        v4171 = v4157;
                        v4172 = v4158;
                        v4173 = v4159;
                        v4174 = v4160;
                        v4175 = v4161;
                        v4176 = v4129;
                        v4177 = v4165;
                        v4178 = v4109;
                        v4179 = 8u;
                    }
                    else
                    {
                        // block 4110
                        v4167 = v4080;
                        v4168 = v4081;
                        v4169 = v4022;
                        v4170 = v4018;
                        v4171 = v3266;
                        v4172 = v3268;
                        v4173 = v3270;
                        v4174 = v4056;
                        v4175 = v4054;
                        v4176 = v4020;
                        v4177 = v3282;
                        v4178 = v4109;
                        v4179 = v3283;
                    }
                }
                else
                {
                    // block 4011
                    v4167 = v3936;
                    v4168 = v3937;
                    v4169 = v3941;
                    v4170 = v3943;
                    v4171 = v3266;
                    v4172 = v3268;
                    v4173 = v3270;
                    v4174 = v3944;
                    v4175 = v3945;
                    v4176 = v3946;
                    v4177 = v3282;
                    v4178 = v3949;
                    v4179 = v3283;
                }
            }
            else
            {
                // block 3988
                v4167 = v3936;
                v4168 = v3937;
                v4169 = v3941;
                v4170 = v3943;
                v4171 = v3266;
                v4172 = v3268;
                v4173 = v3270;
                v4174 = v3944;
                v4175 = v3945;
                v4176 = v3946;
                v4177 = v3282;
                v4178 = v3949;
                v4179 = v3283;
            }
            // block 4166
            v4183 = v3934;
            v4184 = v3935;
            v4185 = v4167;
            v4186 = v4168;
            v4187 = v3938;
            v4188 = v3939;
            v4189 = v3940;
            v4190 = v4169;
            v4191 = v3942;
            v4192 = v4170;
            v4193 = v4171;
            v4194 = v4172;
            v4195 = v4173;
            v4196 = v4174;
            v4197 = v4175;
            v4198 = v4176;
            v4199 = v3947;
            v4200 = v3948;
            v4201 = v4177;
            v4202 = v4178;
            v4203 = v4179;
        }
    }
    // block 4182
    uint v4204 = v140 & 1024u;
    bool v4205 = v4204 != 0u;
    if (v4205)
    {
        // block 4254
        v4256 = 0u;
        v4257 = 1.0f;
        v4258 = 0.0f;
        v4259 = v4203;
    }
    else
    {
        // block 4206
        float v4207 = asfloat(v3265);
        bool v4208 = 0.0f < v4207;
        float v4209 = asfloat(v3264);
        bool v4210 = 0.0f < v4209;
        bool v4211 = v4210 || v4208;
        if (v4211)
        {
            // block 4213
            uint v4214 = v20 + 60u;
            uint v4215 = min(v4214, v19);
            uint v4216 = v4215 + v18;
            uint4 v4217 = uint4(T4.Load(v4216), 0u, 0u, 0u);
            uint v4218 = v4217.x;
            uint v4219 = v805 + v3291;
            uint v4220 = v4219 << 1u;
            uint v4221 = v4220 + v4219;
            uint v4222 = v9 >> 26u;
            uint v4223 = v4222 & 12u;
            uint v4224 = 2147483584u - v4223;
            uint v4225 = v4221 * 76u;
            uint v4226 = v4225 + 44u;
            uint v4227 = min(v4226, v4224);
            uint v4228 = v4227 + v4223;
            uint4 v4229 = uint4(T1.Load(v4228), 0u, 0u, 0u);
            uint v4230 = v4229.x;
            uint v4231 = v4218 & 0x07ffffffu;
            uint v4232 = min(v4231, TITLE_LIMIT);
            Texture2DArray<float4> h4234 = ResourceDescriptorHeap[v4232];
            float v4235 = f16tof32(v4230);
            float v4236 = v800 * v4235;
            float v4237 = v4236 * v74;
            float v4238 = v4236 * v77;
            uint v4239 = v4230 >> 24u;
            float v4240 = float(v4239);
            float4 v4241 = h4234.Sample(h80, float3(v4238, v4237, v4240));
            float v4242 = v4241.x;
            float v4243 = v4241.y;
            uint v4244 = 4u | v4203;
            uint v4245 = v4208 ? v4244 : v4203;
            float v4246 = mad(v4243, 2.0f, -1.0f);
            float v4247 = mad(v4242, 2.0f, -1.0f);
            uint v4248 = v4208 ? 1u : 0u;
            v4250 = v4248;
            v4251 = v4247;
            v4252 = v4246;
            v4253 = v4245;
        }
        else
        {
            // block 4212
            v4250 = 0u;
            v4251 = 1.0f;
            v4252 = 0.0f;
            v4253 = v4203;
        }
        // block 4249
        v4256 = v4250;
        v4257 = v4251;
        v4258 = v4252;
        v4259 = v4253;
    }
    // block 4255
    uint v4262 = v140 & 128u;
    bool v4263 = 0.0f < v3288;
    bool v4264 = v4262 == 0u;
    bool v4265 = v4264 && v4263;
    if (v4265)
    {
        // block 4267
        uint v4268 = v9 >> 28u;
        uint v4269 = v4268 & 12u;
        uint v4270 = v796 + 96u;
        uint v4271 = v4270 + v4269;
        float4 v4272 = float4(T0.Load<float>(v4271), 0.0f, 0.0f, 0.0f);
        float v4273 = v4272.x;
        uint v4274 = v796 + 124u;
        uint v4275 = v4274 + v4269;
        float4 v4276 = float4(T0.Load<float>(v4275), 0.0f, 0.0f, 0.0f);
        float v4277 = v4276.x;
        bool v4278 = v4273 == 0.0f;
        float v4279 = log2(v4202);
        float v4280 = v4273 * v4279;
        float v4281 = v4278 ? 0.0f : v4280;
        float v4282 = exp2(v4281);
        bool v4283 = v4277 < v4282;
        if (v4283)
        {
            // block 4285
            uint v4286 = v796 + 152u;
            uint v4287 = v4286 + v4269;
            uint4 v4288 = uint4(T0.Load(v4287), 0u, 0u, 0u);
            uint v4289 = v4288.x;
            bool v4290 = v4289 == 0u;
            float v4291 = v4290 ? v4282 : 1.0f;
            v4293 = v4291;
        }
        else
        {
            // block 4284
            v4293 = 0.0f;
        }
        // block 4292
        float v4294 = mad(v800, v77, 256.0f);
        uint v4295 = v9 & 3u;
        uint v4296 = v4295 << 2u;
        uint v4297 = 1656u + v4296;
        uint3 flakeParams = T15.Load3(v4297);
        float v4299 = asfloat(flakeParams.x);
        float v4300 = mad(v800, v74, 256.0f);
        uint v4301 = asuint(v4300);
        uint v4302 = QuadReadLaneAt(v4301, 1u);
        uint v4303 = QuadReadLaneAt(v4301, 0u);
        uint v4304 = asuint(v4294);
        uint v4305 = QuadReadLaneAt(v4304, 1u);
        uint v4306 = QuadReadLaneAt(v4304, 0u);
        uint v4307 = QuadReadLaneAt(v4301, 2u);
        uint v4308 = QuadReadLaneAt(v4304, 2u);
        float v4309 = asfloat(v4307);
        float v4310 = asfloat(v4303);
        float v4311 = v4309 - v4310;
        float v4312 = asfloat(v4308);
        float v4313 = asfloat(v4306);
        float v4314 = v4312 - v4313;
        float v4315 = asfloat(v4302);
        float v4316 = v4315 - v4310;
        float v4317 = abs(v4316);
        float v4318 = abs(v4311);
        float v4319 = v4318 + v4317;
        float v4320 = asfloat(v4305);
        float v4321 = v4320 - v4313;
        float v4322 = abs(v4321);
        float v4323 = abs(v4314);
        float v4324 = v4323 + v4322;
        bool v4325 = v4319 == 0.0f;
        float v4326 = v3289 * v3289;
        float v4327 = max(asfloat(0x38d1b717u), v4326);
        float v4328 = 1.0f / v4327;
        // v4327 >= 1e-4. Preserve the rounded reciprocal before the cell-count multiply.
        float v4329 = asfloat(0x45f09009u) * asfloat(min(asuint(v4328), asuint(16384.0f)));
        float v4330 = max(1.0f, v4329);
        float v4331 = sqrt(v4330);
        float v4332 = ceil(v4331);
        uint v4333 = uint(v4332);
        float v4334 = float(v4333);
        float v4335 = 1.0f / v4334;
        // Preserve both rounded reciprocals. Width is positive and normal.
        float v4336 = 1.0f / asfloat(max(asuint(v4335), 0x00800000u));
        float v4337 = v4319 * v4336;
        float v4338 = v4325 ? 0.0f : v4337;
        bool v4339 = v4324 == 0.0f;
        float v4340 = v4324 * v4336;
        float v4341 = v4339 ? 0.0f : v4340;
        float v4342 = max(v4341, v4338);
        float v4343 = v4299 * v4342;
        float v4344 = v3288 * v3288;
        float v4345 = v4344 * v3288;
        float v4346 = max(asfloat(0x38d1b717u), v4343);
        float v4347 = log2(v4346);
        float v4348 = max(0.0f, v4347);
        bool v4349 = asfloat(0x38d1b717u) > v4348;
        float v4350 = asfloat(v3287);
        float v4351 = v4350 * v4350;
        // Reuse the corrected reciprocal at each octave. The cell width is in
        // [1/8775, 1], so before scaling it and its reciprocal are both normal.
        uint v4355 = asuint(v4335);
        uint v4356 = v4355 & 2139095040u;
        float v4357 = asfloat(v4356);
        float v4358 = v4336;
        uint v4359 = asuint(v4358);
        uint v4360 = v4359 & 2147483647u;
        float v4361 = asfloat(v4360);
        float v4362 = v4361 * v4357;
        uint v4363 = v4359 & 8388607u;
        uint v4364 = v4363 | 8388608u;
        uint v4365 = v4355 & 8388607u;
        uint v4366 = v4365 | 8388608u;
        uint v4367 = v4366 * v4364;
        float v4368 = float(int(v4367));
        float v4369 = v4362 * asfloat(0x34000000u);
        float v4370 = v4368 * v4369;
        float v4371 = round(v4370);
        uint v4372 = uint(int(v4371));
        uint v4373 = v4359 - v4372;
        uint v4374 = v4373 & 8388607u;
        uint v4375 = v4374 | 8388608u;
        uint v4376 = v4366 * v4375;
        uint v4377 = v4376 << 1u;
        bool v4378 = int(v4377) > int(v4366);
        uint v4379 = v4378 ? 1u : 0u;
        uint v4380 = v4373 - v4379;
        uint v4381 = 0u - v4366;
        bool v4382 = int(v4377) < int(v4381);
        uint v4383 = v4382 ? 1u : 0u;
        uint v4384 = v4380 + v4383;
        uint v4385 = (v4355 >> 23u) & 0xffu;
        uint v4386 = v4385 - 1u;
        bool v4387 = v4386 <= 250u;
        uint v4388 = v4387 ? v4384 : v4359;
        // Both paths use the lower octave. Only minified flakes need the
        // second neighborhood and a normalized interpolation of the normals.
        float density = v4345;
        float alpha = v4351;
        v5596 = v4190;
        if (!v4349)
        {
            float fade = exp2(-v4348);
            float roughness = v4350 == 0.0f ? 0.0f : fade * v4350;
            alpha = roughness * roughness;
            v5596 = sqrt(mad(v4351 * density, 1.0f - fade, v4190 * v4190));
        }
        float2 perturbation = 0.0f;
        float coverage = 1.0f;
        if (v4349 || alpha >= asfloat(0x38d1b717u))
        {
            uint octave = (uint)min(v4348, 128.0f);
            float2 shape = asfloat(flakeParams.yz);
            float scale = octaveScale(v4335, v4336, asfloat(v4388), octave);
            FlakeSeed seed = nearestFlake(v4294 * scale, v4300 * scale);
            float4 lower = flakeNormal(seed, density, alpha, shape);
            perturbation = lower.xy;
            coverage = lower.w;
            if (!v4349)
            {
                float blend = min(frac(v4348), asfloat(0x3f7fffffu));
                float nextScale = octaveScale(v4335, v4336, asfloat(v4388), octave + 1u);
                FlakeSeed nextSeed = nearestFlake(v4294 * nextScale, v4300 * nextScale);
                float4 upper = flakeNormal(nextSeed, density, alpha, shape);
                float3 n = mad(upper.xyz - lower.xyz, blend, lower.xyz);
                float len2 = mad(n.z, n.z, mad(n.x, n.x, n.y * n.y));
                perturbation = n.xy * rsqrt(max(len2, asfloat(0x00800000u)));
                coverage = blend < 0.5f ? lower.w : upper.w;
            }
        }
        v5597 = perturbation.y;
        v5598 = asuint(coverage);
        v5599 = asuint(perturbation.x);
        // block 5595
        uint v5600 = 256u | v4259;
        float v5601 = asfloat(v5598);
        bool v5602 = 0.0f < v5601;
        float v5603 = asfloat(v5599);
        float v5604 = mad(v5603, v4293, v4185);
        float v5605 = v5602 ? v5604 : v4185;
        float v5606 = mad(v5597, v4293, v4186);
        float v5607 = v5602 ? v5606 : v4186;
        v5609 = v5605;
        v5610 = v5607;
        v5611 = v5596;
        v5612 = v5600;
    }
    else
    {
        // block 4266
        v5609 = v4185;
        v5610 = v4186;
        v5611 = v4190;
        v5612 = v4259;
    }
    // block 5608
    float v5613 = v94 * asfloat(0x40c90fdbu);
    float v5614 = sin(v5613);
    float v5615 = cos(v5613);
    bool v5616 = v4204 == 0u;
    float v5617 = i.uv5.z;
    float v5618 = i.uv6.y;
    float v5619 = i.uv6.z;
    float v5620 = i.uv5.x;
    float v5621 = i.uv5.y;
    float v5622 = i.uv5.w;
    float v5623 = i.uv6.x;
    if (v5616)
    {
        // block 5625
        float v5626 = asfloat(v3265);
        bool v5627 = 0.0f < v5626;
        float v5628 = asfloat(v3264);
        bool v5629 = 0.0f < v5628;
        bool v5630 = v5629 || v5627;
        if (v5630)
        {
            // block 5632
            float v5633 = v4257 * v5614;
            float v5634 = v4258 * v5622;
            float v5635 = mad(v5634, v5615, v5633);
            float v5636 = v5634 * v5614;
            float v5637 = -v5636;
            float v5638 = mad(v4257, v5615, v5637);
            float v5639 = v5635 * v5619;
            float v5640 = mad(v5638, v5617, v5639);
            float v5641 = v5635 * v5618;
            float v5642 = mad(v5638, v5621, v5641);
            float v5643 = v5642 * v5642;
            float v5644 = v5635 * v5623;
            float v5645 = mad(v5638, v5620, v5644);
            float v5646 = mad(v5645, v5645, v5643);
            float v5647 = mad(v5640, v5640, v5646);
            float v5648 = max(v5647, asfloat(0x00800000u));
            float v5649 = rsqrt(v5648);
            float v5650 = v5649 * v5640;
            float v5651 = v5649 * v5642;
            float v5652 = v5649 * v5645;
            v5654 = v5650;
            v5655 = v5651;
            v5656 = v5652;
        }
        else
        {
            // block 5631
            v5654 = 1.0f;
            v5655 = 0.0f;
            v5656 = 0.0f;
        }
        // block 5653
        v5658 = v5654;
        v5659 = v5655;
        v5660 = v5656;
    }
    else
    {
        // block 5624
        v5658 = 1.0f;
        v5659 = 0.0f;
        v5660 = 0.0f;
    }
    // block 5657
    bool v5661 = 0u != v4256;
    uint v5662 = 507u & v5612;
    uint v5663 = v5661 ? v5612 : v5662;
    float v5664 = mad(v5609, v5614, v4183);
    float v5665 = v5610 * v5622;
    float v5666 = mad(v5665, v5615, v5664);
    float v5667 = v5665 * v5614;
    float v5668 = -v5667;
    float v5669 = mad(v5609, v5615, v5668);
    float v5670 = asfloat(v3258);
    float v5671 = abs(v5670);
    bool v5672 = v5671 > 0.0f;
    float v5673 = asfloat(v3261);
    float v5674 = abs(v5673);
    bool v5675 = v5674 > 0.0f;
    float v5676 = v5669 + v4184;
    float v5677 = asfloat(v3271);
    bool v5678 = asfloat(0x3c23d70au) >= v5677;
    uint v5679 = v5678 ? v5663 : 2u;
    bool v5680 = 32u < v3272;
    uint v5681 = v5680 ? 98304u : 32768u;
    float v5682 = asfloat(v3264);
    bool v5683 = 0.0f < v5682;
    uint v5684 = v5683 ? v5681 : v5679;
    float v5685 = -v5676;
    float v5686 = -v5666;
    float v5687 = mad(v5686, v5666, 1.0f);
    float v5688 = mad(v5685, v5676, v5687);
    float v5689 = asfloat(v3259);
    float v5690 = abs(v5689);
    bool v5691 = v5690 > 0.0f;
    float v5692 = asfloat(v3260);
    bool v5693 = 0.0f < v5692;
    uint v5694 = v5693 ? 33280u : v5684;
    bool v5695 = v5675 || v5672;
    bool v5696 = v5691 || v5695;
    uint v5697 = v5696 ? 64u : v5694;
    float v5698 = v5666 * v5619;
    float v5699 = mad(v5676, v5617, v5698);
    float v5700 = max(asfloat(0x38d1b717u), v5688);
    float v5701 = sqrt(v5700);
    float v5702 = mad(v5701, v2297, v5699);
    uint v5703 = 99326u & v5697;
    uint v5704 = v5693 ? 1u : 0u;
    uint v5705 = 1u ^ v5704;
    uint v5706 = v5696 ? 0u : v5705;
    bool v5707 = 0u != v5706;
    uint v5708 = v5707 ? v5697 : v5703;
    uint v5709 = v5707 ? v4199 : 0u;
    float v5710 = asfloat(v5709);
    bool v5711 = !(0.0f < v5710);
    bool v5712 = 0u == v5706;
    bool v5713 = v5711 || v5712;
    float v5714 = v5707 ? v3279 : 1.0f;
    float v5715 = v5707 ? v3281 : 1.0f;
    float v5716 = v5666 * v5623;
    float v5717 = mad(v5676, v5620, v5716);
    float v5718 = mad(v5701, v2302, v5717);
    float v5719 = v5666 * v5618;
    float v5720 = mad(v5676, v5621, v5719);
    float v5721 = mad(v5701, v2301, v5720);
    float v5722 = v5707 ? v3280 : 1.0f;
    if (v5713)
    {
        // block 5749
        v5751 = v5708;
        v5752 = 0u;
        v5753 = 1065353216u;
        v5754 = 0u;
    }
    else
    {
        // block 5723
        float v5724 = v4188 * v5622;
        float v5725 = v4187 * v5614;
        float v5726 = mad(v5724, v5615, v5725);
        float v5727 = v5724 * v5614;
        float v5728 = -v5727;
        float v5729 = mad(v4187, v5615, v5728);
        float v5730 = v5726 * v5619;
        float v5731 = -v5729;
        float v5732 = -v5726;
        float v5733 = mad(v5732, v5726, 1.0f);
        float v5734 = mad(v5731, v5729, v5733);
        float v5735 = v5726 * v5623;
        float v5736 = mad(v5729, v5620, v5735);
        float v5737 = v5726 * v5618;
        float v5738 = mad(v5729, v5621, v5737);
        float v5739 = mad(v5729, v5617, v5730);
        float v5740 = max(asfloat(0x38d1b717u), v5734);
        float v5741 = sqrt(v5740);
        float v5742 = mad(v5741, v2297, v5739);
        uint v5743 = asuint(v5742);
        float v5744 = mad(v5741, v2301, v5738);
        uint v5745 = asuint(v5744);
        float v5746 = mad(v5741, v2302, v5736);
        uint v5747 = asuint(v5746);
        uint v5748 = 1u | v5708;
        v5751 = v5748;
        v5752 = v5747;
        v5753 = v5743;
        v5754 = v5745;
    }
    // block 5750
    uint v5755 = v9 & 3u;
    uint v5756 = v5755 << 2u;
    uint v5757 = 1728u + v5756;
    float4 v5758 = float4(T15.Load<float2>(v5757), 0.0f, 0.0f);
    float v5759 = v5758.x;
    float v5760 = v5758.y;
    float v5761 = abs(v3277);
    bool v5762 = v5761 > 0.0f;
    float v5763 = abs(v3276);
    bool v5764 = v5763 > 0.0f;
    float v5765 = max(v4197, v4196);
    float v5766 = max(v5765, v4198);
    float v5767 = v5766 - v5759;
    float v5768 = abs(v3275);
    bool v5769 = v5768 > 0.0f;
    float v5770 = v5760 - v5759;
    float v5771 = 1.0f / v5770;
    bool v5772 = isinf(v5771);
    uint v5773 = asuint(v5771);
    uint v5774 = 2147483647u & v5773;
    uint v5775 = v5772 ? v5774 : v5773;
    float v5776 = abs(v3274);
    bool v5777 = v5776 > 0.0f;
    bool v5778 = v5767 == 0.0f;
    float v5779 = asfloat(v5775);
    float v5780 = v5779 * v5767;
    float v5781 = v5778 ? 0.0f : v5780;
    float v5782 = saturate(v5781);
    float v5783 = -v5782;
    float v5784 = asfloat(v4201);
    float v5785 = mad(asfloat(0x3d23d70au), v5784, asfloat(0x3d23d70au));
    float v5786 = saturate(v5785);
    float v5787 = mad(v5786, v5783, v4198);
    float v5788 = v5782 * v5786;
    float v5789 = mad(v5787, v4192, v5788);
    bool v5790 = v5764 || v5762;
    bool v5791 = v5769 || v5790;
    bool v5792 = v5777 || v5791;
    float v5793 = mad(v5786, v5783, v4197);
    float v5794 = mad(v5793, v4192, v5788);
    float v5795 = v3277 - v5794;
    float v5796 = mad(v5795, v3274, v5794);
    float v5797 = v5792 ? v5796 : v5794;
    float v5798 = mad(v5786, v5783, v4196);
    float v5799 = mad(v5798, v4192, v5788);
    float v5800 = v3276 - v5799;
    float v5801 = mad(v5800, v3274, v5799);
    float v5802 = v5792 ? v5801 : v5799;
    float v5803 = v3275 - v5789;
    float v5804 = mad(v5803, v3274, v5789);
    float v5805 = v5792 ? v5804 : v5789;
    float v5806 = max(v3277, v3276);
    float v5807 = max(v5806, v3275);
    float v5808 = 1.0f - v5807;
    float v5809 = saturate(v5808);
    float v5810 = 1.0f - v4192;
    float v5811 = saturate(v5810);
    float v5812 = v5809 - v5811;
    float v5813 = mad(v5812, v3274, v5811);
    float v5814 = v5792 ? v5813 : v5811;
    uint v5815 = 304u + v5756;
    float4 v5816 = T15.Load<float4>(v5815);
    float v5817 = v5816.x;
    float v5818 = v5816.y;
    float v5819 = v5816.z;
    float v5820 = v5816.w;
    uint v5821 = 320u + v5756;
    float4 v5822 = float4(T15.Load<float2>(v5821), 0.0f, 0.0f);
    float v5823 = v5822.x;
    float v5824 = v5822.y;
    float v5825 = v5814 * v4197;
    float v5826 = v5805 * v4191;
    float v5827 = i.pos.w;
    float v5828 = v5827 - v5819;
    float v5829 = v5820 - v5819;
    float v5830 = 1.0f / v5829;
    bool v5831 = isinf(v5830);
    uint v5832 = asuint(v5830);
    uint v5833 = 2147483647u & v5832;
    uint v5834 = v5831 ? v5833 : v5832;
    bool v5835 = v5828 == 0.0f;
    float v5836 = asfloat(v5834);
    float v5837 = v5836 * v5828;
    float v5838 = v5835 ? 0.0f : v5837;
    float v5839 = abs(v5823);
    float v5840 = sqrt(v5839);
    float v5841 = 1.0f - v5840;
    bool v5842 = v5823 > 0.0f;
    float v5843 = v5825 * v4191;
    float v5844 = v5814 * v4196;
    float v5845 = v5844 * v4191;
    float v5846 = v5814 * v4198;
    float v5847 = v5846 * v4191;
    float v5848 = v5802 * v4191;
    float v5849 = v5797 * v4191;
    if (v5842)
    {
        // block 5851
        float v5852 = 1.0f / v5841;
        v5854 = v5852;
    }
    else
    {
        // block 5850
        v5854 = v5841;
    }
    // block 5853
    uint v5855 = v5707 ? v4200 : 0u;
    float v5856 = saturate(v5838);
    float v5857 = v5824 - v5856;
    float v5858 = v5857 * v5854;
    float v5859 = v5824 * v5856;
    bool v5860 = v5859 == 0.0f;
    float v5861 = v5858 + v5856;
    float v5862 = 1.0f / v5861;
    float v5863 = v5859 * v5862;
    float v5864 = v5860 ? 0.0f : v5863;
    float v5865 = asfloat(0x3f800008u) - v5856;
    float v5866 = v5865 - v5858;
    float v5867 = 1.0f - v5824;
    float v5868 = -1.0f + v5856;
    float v5869 = v5867 * v5868;
    float v5870 = 1.0f / v5866;
    float v5871 = mad(v5869, v5870, 1.0f);
    bool v5872 = v5824 > v5856;
    float v5873 = v5872 ? v5864 : v5871;
    uint v5874 = 1520u + v5756;
    uint4 v5875 = uint4(T15.Load(v5874), 0u, 0u, 0u);
    uint v5876 = v5875.x;
    float v5877 = v2294 * v2294;
    float v5878 = mad(v2295, v2295, v5877);
    float v5879 = mad(v2296, v2296, v5878);
    float v5880 = max(v5879, asfloat(0x00800000u));
    float v5881 = rsqrt(v5880);
    float v5882 = v2295 * v5881;
    float v5883 = v2294 * v5881;
    float v5884 = v2301 * v5883;
    float v5885 = v5818 - v5817;
    float v5886 = saturate(v5873);
    float v5887 = mad(v5885, v5886, v5817);
    float v5888 = -v5884;
    float v5889 = -v5882;
    float v5890 = mad(v2302, v5889, v5888);
    float v5891 = -v2297;
    float v5892 = v2296 * v5881;
    float v5893 = mad(v5891, v5892, v5890);
    uint v5894 = v9 >> 12u;
    uint v5895 = v5894 & 12u;
    uint v5896 = 68u + v5895;
    float4 v5899 = float4(T8.Load<float2>(v5896), 0.0f, 0.0f);
    float v5900 = v5899.x;
    float v5901 = v5899.y;
    float v5902 = asfloat(v4189);
    float v5903 = v5902 + 1.0f;
    float v5904 = v5903 * 0.5f;
    float v5905 = asfloat(0xbefcfcfdu) + v5904;
    float v5906 = v5887 * v5905;
    uint v5907 = v5876 + 19u;
    uint v5908 = v5907 & 63u;
    float v5909 = float(v5908);
    float v5910 = i.pos.y;
    float v5911 = mad(asfloat(0x40b2d2d8u), v5909, v5910);
    float v5912 = asfloat(0x3bbf4590u) * v5911;
    float v5913 = i.pos.x;
    float v5914 = mad(asfloat(0x40b2d2d8u), v5909, v5913);
    float v5915 = mad(asfloat(0x3d897143u), v5914, v5912);
    float v5916 = frac(v5915);
    bool v5917 = v5916 >= 1.0f;
    float v5918 = v5917 ? asfloat(0x3f7fffffu) : v5916;
    float v5919 = asfloat(0x4253ee82u) * v5918;
    float v5920 = frac(v5919);
    bool v5921 = v5920 >= 1.0f;
    float v5922 = v5921 ? asfloat(0x3f7fffffu) : v5920;
    float v5923 = i.uv19.x;
    bool v5924 = v5923 == 0.0f;
    float v5925 = i.uv19.w;
    float v5926 = 1.0f / v5925;
    float v5927 = v5923 * v5926;
    float v5928 = v5924 ? 0.0f : v5927;
    float v5929 = i.uv19.y;
    bool v5930 = v5929 == 0.0f;
    float v5931 = v5929 * v5926;
    float v5932 = v5930 ? 0.0f : v5931;
    float v5933 = saturate(v287);
    uint v5934 = asuint(v5933);
    uint v5935 = QuadReadAcrossX(v5934);
    uint v5936 = QuadReadAcrossX(v3260);
    uint v5937 = QuadReadAcrossX(v5709);
    float v5938 = asfloat(v5935);
    float v5939 = v5938 + v5933;
    uint v5940 = 2147483647u & v3265;
    uint v5941 = QuadReadAcrossX(v5940);
    float v5942 = asfloat(v5936);
    float v5943 = v5942 + v5692;
    float v5944 = asfloat(v5937);
    float v5945 = v5944 + v5710;
    uint v5946 = asuint(v5939);
    uint v5947 = QuadReadAcrossY(v5946);
    float v5948 = asfloat(v3265);
    float v5949 = abs(v5948);
    float v5950 = asfloat(v5941);
    float v5951 = v5950 + v5949;
    uint v5952 = asuint(v5943);
    uint v5953 = QuadReadAcrossY(v5952);
    uint v5954 = asuint(v5945);
    uint v5955 = QuadReadAcrossY(v5954);
    float v5956 = asfloat(v5947);
    float v5957 = v5939 + v5956;
    uint v5958 = asuint(v5951);
    uint v5959 = QuadReadAcrossY(v5958);
    float v5960 = asfloat(v5953);
    float v5961 = v5943 + v5960;
    uint v5962 = QuadReadAcrossX(v3259);
    uint v5963 = QuadReadAcrossX(v3258);
    float v5964 = asfloat(v5959);
    float v5965 = v5951 + v5964;
    float v5966 = asfloat(v5955);
    float v5967 = v5945 + v5966;
    float v5968 = asfloat(v5962);
    float v5969 = v5968 + v5689;
    uint v5970 = QuadReadAcrossX(v3272);
    uint v5971 = QuadReadAcrossX(v3261);
    uint v5972 = QuadReadAcrossX(v3271);
    float v5973 = asfloat(v5963);
    float v5974 = v5973 + v5670;
    float v5975 = asfloat(v5971);
    float v5976 = v5975 + v5673;
    uint v5977 = asuint(v5969);
    uint v5978 = QuadReadAcrossY(v5977);
    float v5979 = asfloat(v5972);
    float v5980 = v5979 + v5677;
    uint v5981 = asuint(v5974);
    uint v5982 = QuadReadAcrossY(v5981);
    uint v5983 = asuint(v5976);
    uint v5984 = QuadReadAcrossY(v5983);
    float v5985 = asfloat(v5978);
    float v5986 = v5985 + v5969;
    uint v5987 = asuint(v5980);
    uint v5988 = QuadReadAcrossY(v5987);
    uint v5989 = v5970 + v3272;
    uint v5990 = QuadReadAcrossY(v5989);
    float v5991 = asfloat(v5982);
    float v5992 = v5991 + v5974;
    float v5993 = asfloat(v5984);
    float v5994 = v5993 + v5976;
    float v5995 = asfloat(v5988);
    float v5996 = v5980 + v5995;
    uint v5997 = 1u & v5751;
    bool v5998 = 1u == v5997;
    if (v5998)
    {
        float variance = normalVariance(asfloat(uint3(v5754, v5752, v5753)), v5756);
        uint v6043 = asuint(saturate(variance + asfloat(v5855)));
        v6047 = v6043;
    }
    else
    {
        // block 5999

        v6047 = v5855;
    }
    // block 6045
    uint v6048 = 8u & v5751;
    bool v6049 = 0u == v6048;
    // Both roughness outputs use the same coarse normal variance, with
    // different base values selected by the material flags.
    v6104 = v5611;
    v6154 = asuint(v294);
    if (!v6049 || (v5751 & 128u) == 0u)
    {
        float variance = normalVariance(float3(v5721, v5718, v5702), v5756);
        if (v6049)
            v6104 = saturate(v5611 + variance);
        else
            v6154 = asuint(saturate(v294 + variance));
    }
    // block 6153
    float v6155 = abs(v5718);
    float v6156 = abs(v5721);
    float v6157 = v6156 + v6155;
    float v6158 = abs(v5702);
    float v6159 = v6157 + v6158;
    bool v6160 = v5718 == 0.0f;
    float v6161 = 1.0f / v6159;
    float v6162 = v5718 * v6161;
    float v6163 = v6160 ? 0.0f : v6162;
    bool v6164 = v5721 == 0.0f;
    float v6165 = v5721 * v6161;
    float v6166 = v6164 ? 0.0f : v6165;
    bool v6167 = v5702 == 0.0f;
    float v6168 = -v6161;
    float v6169 = v5702 * v6168;
    float v6170 = v6167 ? 0.0f : v6169;
    float v6171 = saturate(v6170);
    uint v6172 = asuint(v6171);
    uint v6173 = v6172 ^ 2147483648u;
    bool v6174 = 0.0f <= v6166;
    uint v6175 = v6174 ? v6172 : v6173;
    bool v6176 = 0.0f <= v6163;
    uint v6177 = v6176 ? v6172 : v6173;
    float v6178 = asfloat(v6177);
    float v6179 = mad(v5718, v6161, v6178);
    float v6180 = asfloat(v6175);
    float v6181 = mad(v5721, v6161, v6180);
    float v6182 = mad(2047.5f, v6181, 2047.5f);
    uint v6183 = uint(v6182);
    uint v6184 = v6183 << 12u;
    float v6185 = mad(2047.5f, v6179, 2047.5f);
    uint v6186 = uint(v6185);
    uint v6187 = v6184 | v6186;
    uint v6188 = (v6187 >> 8u) & 0xffu;
    float v6189 = float(v6188);
#if LARP_VEHICLE_PAINT
    // Reassembling three bytes through float reproduces the low 24
    // bits of v6187. Decode those bits directly and keep the RT1 bytes.
    float v6193 = float(v6186 & 255u);
    float v6197 = float((v6187 >> 16u) & 255u);
    uint v6195 = v6187; // Only bits 0..11 are used below.
    uint v6201 = (v6187 >> 12u) & 0xfffu;
#else
    uint v6190 = uint(v6189);
    uint v6191 = v6190 << 8u;
    uint v6192 = v6186 & 255u;
    float v6193 = float(v6192);
    uint v6194 = uint(v6193);
    uint v6195 = v6191 | v6194;
    uint v6196 = (v6187 >> 16u) & 0xffu;
    float v6197 = float(v6196);
    uint v6198 = uint(v6197);
    uint v6199 = v6198 << 16u;
    uint v6200 = v6199 | v6195;
    uint v6201 = (v6200 >> 12u) & 0xfffu;
#endif
    float v6202 = float(v6201);
    float v6203 = mad(asfloat(0x3a000801u), v6202, -1.0f);
    float v6204 = abs(v6203);
    uint v6205 = 4095u & v6195;
    float v6206 = float(v6205);
    float v6207 = mad(asfloat(0x3a000801u), v6206, -1.0f);
    float v6208 = abs(v6207);
    float v6209 = 1.0f - v6208;
    float v6210 = v6209 - v6204;
    float v6211 = -v6210;
    float v6212 = saturate(v6211);
    uint v6213 = asuint(v6212);
    uint v6214 = v6213 ^ 2147483648u;
    bool v6215 = 0.0f <= v6203;
    uint v6216 = v6215 ? v6214 : v6213;
    bool v6217 = 0.0f <= v6207;
    uint v6218 = v6217 ? v6214 : v6213;
    float v6219 = asfloat(v6218);
    float v6220 = v6219 + v6207;
    float v6221 = asfloat(v6216);
    float v6222 = v6221 + v6203;
    float v6223 = v6222 * v6222;
    float v6224 = mad(v6220, v6220, v6223);
    float v6225 = mad(v6210, v6210, v6224);
    float v6226 = max(v6225, asfloat(0x00800000u));
    float v6227 = rsqrt(v6226);
    float v6228 = v6227 * v6210;
    // Shared normal basis. All seven packing paths are guarded by
    // the same masks that select their hemisphere.
    float hemisphere = v6228 >= 0.0f ? 1.0f : -1.0f;
    float invBasis = 1.0f / (hemisphere + v6228);
    bool v6229 = 0.0f < v5957;
    uint v6230 = (v5751 >> 9u) & 0x1u;
    bool v6231 = 1u == v6230;
    bool v6232 = 0.0f < v5961;
    bool v6233 = v6231 && v6232;
    bool v6234 = 0.0f < v5967;
    bool v6235 = 0.0f < v5965;
    bool v6236 = v6235 && v6234;
    uint v6237 = 5u & v5751;
    bool v6238 = 5u == v6237;
    bool v6239 = v6238 && v6236;
    bool v6240 = v6239 != true;
    float v6241 = v6222 * v6227;
    float v6242 = v6220 * v6227;
    if (v6240)
    {
        // block 6329
        bool v6330 = 0.0f < v5992;
        bool v6331 = 0.0f < v5986;
        bool v6332 = v6330 || v6331;
        bool v6333 = 0.0f < v5994;
        bool v6334 = v6333 || v6332;
        bool v6335 = 0u == v5751;
        uint v6336 = v6335 ? 1056964608u : 0u;
        uint v6337 = v6229 ? v5934 : v6336;
        uint v6338 = v6233 ? v3260 : v6337;
        float v6339 = 1.0f - v119;
        uint v6340 = asuint(v6339);
        uint v6341 = v6334 ? 1u : 0u;
        v6344 = v6340;
        v6345 = v6237;
        v6346 = v3258;
        v6347 = v3259;
        v6348 = v3260;
        v6349 = v3261;
        v6351 = v3264;
        v6352 = v3265;
        v6353 = v4193;
        v6354 = v6338;
        v6355 = v6341;
    }
    else
    {
        // block 6243
        bool v6244 = v6241 == 0.0f;
        float v6246 = hemisphere;
        float v6248 = invBasis;
        float v6249 = v6248 * v6241;
        float v6250 = v6244 ? 0.0f : v6249;
        float v6251 = v6242 * v6246;
        float v6252 = v6251 * v6242;
        float v6253 = mad(v6252, v6248, -1.0f);
        float v6254 = -v6246;
        float v6255 = mad(v6250, v6241, v6254);
        float v6256 = asfloat(v5752);
        float v6257 = asfloat(v5754);
        float v6258 = v6257 * v6255;
        float v6259 = v6250 * v6242;
        float v6260 = mad(v6256, v6259, v6258);
        float v6261 = v6259 * v6246;
        float v6262 = v6257 * v6261;
        float v6263 = mad(v6256, v6253, v6262);
        float v6264 = asfloat(v5753);
        float v6265 = mad(v6264, v6251, v6263);
        float v6266 = v5659 * v6261;
        float v6267 = mad(v5660, v6253, v6266);
        float v6268 = mad(v5658, v6251, v6267);
        float v6269 = mad(v5922, asfloat(0x3d020821u), asfloat(0xbc820821u));
        float v6270 = mad(asfloat(0x3fb504f3u), v6268, v6269);
        float v6271 = v6257 * v6241;
        float v6272 = mad(v6256, v6242, v6271);
        float v6273 = mad(v6264, v6228, v6272);
        float v6274 = abs(v6265);
        float v6275 = v6274 + v6273;
        float v6276 = max(v6270, -1.0f);
        float v6277 = min(v6276, 1.0f);
        float v6278 = 63.0f * v6277;
        uint v6279 = uint(int(v6278));
        float v6280 = float(int(v6279));
        float v6281 = asfloat(0x3c820821u) * v6280;
        float v6282 = abs(v6281);
        float v6283 = v5659 * v6255;
        float v6284 = mad(v5660, v6259, v6283);
        float v6285 = mad(v5658, v6241, v6284);
        float v6286 = mad(asfloat(0x3fb504f3u), v6285, v6269);
        float v6287 = max(v6286, -1.0f);
        float v6288 = min(v6287, 1.0f);
        float v6289 = 63.0f * v6288;
        uint v6290 = uint(int(v6289));
        float v6291 = float(int(v6290));
        float v6292 = asfloat(0x3c820821u) * v6291;
        float v6293 = abs(v6292);
        float v6294 = min(v6293, v6282);
        float v6295 = mad(v6264, v6241, v6260);
        float v6296 = abs(v6295);
        float v6297 = v6275 + v6296;
        float v6298 = v6265 - v6295;
        float v6299 = float(v3267);
        float v6300 = asfloat(0x3f008081u) * v6299;
        float v6301 = mad(asfloat(0x3efefeffu), v5710, v6300);
        bool v6302 = v6293 < v6282;
        bool v6303 = v6302 != true;
        float v6304 = v6281 * v6292;
        bool v6305 = 0.0f > v6304;
        bool v6306 = v6305 ? v6303 : v6302;
        float v6307 = 1.0f / v6297;
        float v6308 = v6298 * 0.5f;
        float v6309 = mad(v6308, v6307, 0.5f);
        uint v6310 = v6306 ? 1u : 0u;
        uint v6311 = v6305 ? 2u : 0u;
        uint v6312 = v6310 | v6311;
        float v6313 = float(v6312);
        float v6314 = asfloat(0x3e7cfcfdu) * v6294;
        float v6315 = mad(asfloat(0x3e808081u), v6313, v6314);
        uint v6316 = asuint(v6315);
        uint v6317 = asuint(v6309);
        float v6318 = v6295 + v6265;
        float v6319 = v6318 * 0.5f;
        float v6320 = mad(v6319, v6307, 0.5f);
        uint v6321 = asuint(v6320);
        uint v6322 = asuint(v6313);
        uint v6323 = asuint(v6307);
        uint v6324 = asuint(v6301);
        uint v6325 = asuint(v6319);
        uint v6326 = asuint(v6273);
        uint v6327 = asuint(v6286);
        uint v6328 = asuint(v6295);
        v6344 = v6317;
        v6345 = v6321;
        v6346 = v6328;
        v6347 = v6323;
        v6348 = v6322;
        v6349 = v6325;
        v6351 = v6316;
        v6352 = v6326;
        v6353 = v6327;
        v6354 = v6324;
        v6355 = 13u;
    }
    // block 6343
    if (v6239)
    {
        // block 7784
        v7786 = v6344;
        v7787 = v6345;
        v7788 = v6351;
        v7789 = v6354;
        v7790 = v6355;
        v7791 = v6047;
    }
    else
    {
        // block 6356
        uint v6357 = 0u - v5990;
        bool v6358 = v5989 != v6357;
        uint v6359 = 32769u & v5751;
        bool v6360 = 32769u == v6359;
        bool v6361 = v6234 != true;
        bool v6362 = v6238 && v6235;
        bool v6363 = v6362 || v6361;
        bool v6364 = v6360 && v6358;
        bool v6365 = v6364 ? v6363 : true;
        if (v6365)
        {
            // block 6527
            v6529 = v6344;
            v6530 = v6359;
            v6531 = v6346;
            v6532 = v6347;
            v6533 = v6348;
            v6534 = v6349;
            v6535 = v6352;
            v6536 = v6353;
            v6537 = v6354;
            v6538 = v6355;
            v6539 = v6047;
        }
        else
        {
            // block 6366
            bool v6367 = v6362 != true;
            float v6370 = v6241;
            bool v6371 = v6370 == 0.0f;
            float v6372 = hemisphere;
            float v6374 = invBasis;
            float v6375 = v6374 * v6370;
            float v6376 = v6371 ? 0.0f : v6375;
            float v6377 = v6242 * v6372;
            float v6378 = v6377 * v6242;
            float v6379 = mad(v6378, v6374, -1.0f);
            float v6380 = -v6372;
            float v6381 = mad(v6376, v6370, v6380);
            uint v6382 = 65536u & v5751;
            bool v6383 = 0u == v6382;
            bool v6384 = v6383 ? v6362 : true;
            float v6385 = v6376 * v6242;
            float v6386 = v6385 * v6372;
            uint v6387 = v3272 << 3u;
            uint v6388 = v6387 + 248u;
            uint v6389 = 248u & v6388;
            if (v6384)
            {
                // block 6438
                uint v6439 = asuint(v6377);
                uint v6440 = asuint(v6376);
                uint v6441 = asuint(v6379);
                uint v6442 = asuint(v6385);
                uint v6443 = asuint(v6386);
                uint v6444 = asuint(v6381);
                v6446 = v6389;
                v6447 = v6439;
                v6448 = v6442;
                v6449 = v6441;
                v6450 = v6443;
                v6451 = v6444;
                v6452 = v6440;
                v6453 = v6354;
                v6454 = v6355;
            }
            else
            {
                // block 6390
                float v6391 = v5659 * v6381;
                float v6392 = mad(v5660, v6385, v6391);
                float v6393 = v5659 * v6386;
                float v6394 = mad(v5660, v6379, v6393);
                float v6395 = mad(v5658, v6370, v6392);
                float v6396 = mad(v5658, v6377, v6394);
                float v6397 = mad(v5922, asfloat(0x3c008081u), asfloat(0xbb808081u));
                float v6398 = mad(asfloat(0x3fb504f3u), v6396, v6397);
                float v6399 = max(v6398, -1.0f);
                float v6400 = min(v6399, 1.0f);
                float v6401 = 255.0f * v6400;
                uint v6402 = uint(int(v6401));
                float v6403 = float(int(v6402));
                float v6404 = asfloat(0x3b808081u) * v6403;
                float v6405 = abs(v6404);
                float v6406 = mad(asfloat(0x3fb504f3u), v6395, v6397);
                float v6407 = max(v6406, -1.0f);
                float v6408 = min(v6407, 1.0f);
                float v6409 = 255.0f * v6408;
                uint v6410 = uint(int(v6409));
                float v6411 = float(int(v6410));
                float v6412 = asfloat(0x3b808081u) * v6411;
                float v6413 = abs(v6412);
                float v6414 = min(v6413, v6405);
                bool v6415 = v6413 < v6405;
                bool v6416 = v6415 && v6367;
                uint v6417 = v6416 ? 1u : 0u;
                uint v6418 = v6417 | v6389;
                bool v6419 = 0.0f > v6404;
                bool v6420 = v6419 && v6367;
                float v6421 = float(v3267);
                float v6422 = asfloat(0x3f008081u) * v6421;
                float v6423 = mad(asfloat(0x3efefeffu), v5710, v6422);
                bool v6424 = 0.0f > v6412;
                bool v6425 = v6424 && v6367;
                uint v6426 = v6425 ? 2u : 0u;
                uint v6427 = v6418 | v6426;
                uint v6428 = v6420 ? 4u : 0u;
                uint v6429 = v6427 | v6428;
                float v6430 = float(v6429);
                float v6431 = asfloat(0x3b808081u) * v6430;
                uint v6432 = asuint(v6431);
                uint v6433 = asuint(v6430);
                uint v6434 = asuint(v6423);
                uint v6435 = asuint(v6421);
                uint v6436 = asuint(v6414);
                uint v6437 = asuint(v6398);
                v6446 = v6433;
                v6447 = v6436;
                v6448 = v6432;
                v6449 = v6435;
                v6450 = v6426;
                v6451 = v6428;
                v6452 = v6437;
                v6453 = v6434;
                v6454 = 14u;
            }
            // block 6445
            bool v6455 = v6383 || v6362;
            if (v6455)
            {
                // block 6514
                v6516 = v6446;
                v6517 = v6447;
                v6518 = v6448;
                v6519 = v6449;
                v6520 = v6450;
                v6521 = v6451;
                v6522 = v6452;
                v6523 = v6382;
                v6524 = v6453;
                v6525 = v6454;
                v6526 = v6047;
            }
            else
            {
                // block 6456
                float v6457 = asfloat(v6449);
                float v6458 = asfloat(v5752);
                float v6459 = asfloat(v6450);
                float v6460 = asfloat(v5754);
                float v6461 = v6460 * v6459;
                float v6462 = mad(v6458, v6457, v6461);
                float v6463 = asfloat(v6451);
                float v6464 = v6460 * v6463;
                float v6465 = asfloat(v6447);
                float v6466 = asfloat(v5753);
                float v6467 = mad(v6466, v6465, v6462);
                float v6468 = asfloat(v6448);
                float v6469 = mad(v6458, v6468, v6464);
                float v6470 = asfloat(v6047);
                float v6471 = mad(v5922, asfloat(0x3e088889u), asfloat(0xbd888889u));
                float v6472 = v6470 + v6471;
                float v6473 = abs(v6467);
                float v6474 = v6460 * v6370;
                float v6475 = mad(v6458, v6242, v6474);
                float v6476 = mad(v6466, v6228, v6475);
                float v6477 = v6473 + v6476;
                float v6478 = mad(v6466, v6370, v6469);
                float v6479 = abs(v6478);
                float v6480 = v6477 + v6479;
                float v6481 = saturate(v6472);
                float v6482 = 15.0f * v6481;
                uint v6483 = uint(v6482);
                uint v6484 = v6483 << 4u;
                float v6485 = v6471 + v5710;
                float v6486 = saturate(v6485);
                float v6487 = 15.0f * v6486;
                uint v6488 = uint(v6487);
                uint v6489 = v6484 | v6488;
                float v6490 = v6467 - v6478;
                float v6491 = v6478 + v6467;
                float v6492 = v6491 * 0.5f;
                float v6493 = 1.0f / v6480;
                float v6494 = mad(v6492, v6493, 0.5f);
                uint v6495 = v6489 & 255u;
                float v6496 = float(v6495);
                float v6497 = asfloat(0x3b808081u) * v6496;
                uint v6498 = asuint(v6497);
                uint v6499 = asuint(v6494);
                float v6500 = v6490 * 0.5f;
                float v6501 = mad(v6500, v6493, 0.5f);
                uint v6502 = asuint(v6501);
                uint v6503 = v6446 | v3267;
                uint v6504 = v6503 & 255u;
                float v6505 = float(v6504);
                float v6506 = asfloat(0x3b808081u) * v6505;
                uint v6507 = asuint(v6506);
                uint v6508 = asuint(v6496);
                uint v6509 = asuint(v6500);
                uint v6510 = asuint(v6492);
                uint v6511 = asuint(v6476);
                uint v6512 = asuint(v6505);
                uint v6513 = asuint(v6471);
                v6516 = v6512;
                v6517 = v6499;
                v6518 = v6507;
                v6519 = v6509;
                v6520 = v6508;
                v6521 = v6510;
                v6522 = v6511;
                v6523 = v6513;
                v6524 = v6498;
                v6525 = 15u;
                v6526 = v6502;
            }
            // block 6515
            v6529 = v6516;
            v6530 = v6517;
            v6531 = v6518;
            v6532 = v6519;
            v6533 = v6520;
            v6534 = v6521;
            v6535 = v6522;
            v6536 = v6523;
            v6537 = v6524;
            v6538 = v6525;
            v6539 = v6526;
        }
        // block 6528
        bool v6540 = v6364 ? v6234 : v6239;
        if (v6540)
        {
            // block 7776
            v7778 = v6530;
            v7779 = v6531;
            v7780 = v6351;
            v7781 = v6537;
            v7782 = v6538;
            v7783 = v6539;
        }
        else
        {
            // block 6541
            bool v6542 = 0.0f < v5996;
            uint v6543 = 3u & v5751;
            bool v6544 = 3u == v6543;
            bool v6545 = v6364 || v6363;
            bool v6546 = v6544 && v6542;
            bool v6547 = v6546 ? v6545 : true;
            if (v6547)
            {
                // block 6621
                v6623 = v6529;
                v6624 = v6543;
                v6625 = v6531;
                v6626 = v6532;
                v6627 = v6533;
                v6628 = v6534;
                v6630 = v6351;
                v6631 = v6535;
                v6632 = v6537;
                v6633 = v6538;
                v6634 = v6539;
            }
            else
            {
                // block 6548
                float v6553 = hemisphere;
                float v6555 = invBasis;
                float v6556 = v6241;
                float v6557 = v6555 * v6556;
                bool v6558 = v6556 == 0.0f;
                float v6559 = v6558 ? 0.0f : v6557;
                float v6560 = v6242 * v6553;
                float v6561 = v6560 * v6242;
                float v6562 = mad(v6561, v6555, -1.0f);
                float v6563 = -v6553;
                float v6564 = mad(v6559, v6556, v6563);
                float v6565 = asfloat(v5754);
                float v6566 = v6565 * v6564;
                float v6567 = v6559 * v6242;
                float v6568 = v6567 * v6553;
                float v6569 = v6565 * v6568;
                float v6570 = asfloat(v5752);
                float v6571 = mad(v6570, v6562, v6569);
                float v6572 = asfloat(v6539);
                float v6573 = mad(v5922, asfloat(0x3e088889u), asfloat(0xbd888889u));
                float v6574 = v6572 + v6573;
                float v6575 = mad(v6570, v6567, v6566);
                float v6576 = asfloat(v5753);
                float v6577 = mad(v6576, v6560, v6571);
                float v6578 = mad(v6576, v6556, v6575);
                float v6579 = abs(v6577);
                float v6580 = v6565 * v6556;
                float v6581 = mad(v6570, v6242, v6580);
                float v6582 = mad(v6576, v6228, v6581);
                float v6583 = v6579 + v6582;
                float v6584 = abs(v6578);
                float v6585 = v6583 + v6584;
                float v6586 = saturate(v6574);
                float v6587 = 15.0f * v6586;
                uint v6588 = uint(v6587);
                uint v6589 = v6588 << 4u;
                float v6590 = v6573 + v5710;
                float v6591 = saturate(v6590);
                float v6592 = 15.0f * v6591;
                uint v6593 = uint(v6592);
                uint v6594 = v6589 | v6593;
                float v6595 = v6577 - v6578;
                float v6596 = float(v3267);
                float v6597 = asfloat(0x3f008081u) * v6596;
                float v6598 = saturate(v3269);
                float v6599 = mad(asfloat(0x3efefeffu), v6598, v6597);
                float v6600 = v6595 * 0.5f;
                float v6601 = 1.0f / v6585;
                float v6602 = mad(v6600, v6601, 0.5f);
                uint v6603 = asuint(v6602);
                float v6604 = v6578 + v6577;
                float v6605 = v6604 * 0.5f;
                float v6606 = mad(v6605, v6601, 0.5f);
                uint v6607 = asuint(v6606);
                uint v6608 = v6594 & 255u;
                float v6609 = float(v6608);
                float v6610 = asfloat(0x3b808081u) * v6609;
                uint v6611 = asuint(v6610);
                uint v6612 = asuint(v6599);
                uint v6613 = asuint(v6600);
                uint v6614 = asuint(v6605);
                uint v6615 = asuint(v6601);
                uint v6617 = asuint(v6577);
                float v6618 = asfloat(0x3eaaaaabu) * v5677;
                uint v6619 = asuint(v6618);
                uint v6620 = asuint(v6582);
                v6623 = v6613;
                v6624 = v6607;
                v6625 = v6612;
                v6626 = v6615;
                v6627 = v6614;
                v6628 = v6617;
                v6630 = v6619;
                v6631 = v6620;
                v6632 = v6611;
                v6633 = 16u;
                v6634 = v6603;
            }
            // block 6622
            bool v6635 = v6546 || v6364;
            bool v6636 = v6635 ? v6234 : v6239;
            if (v6636)
            {
                // block 7775
                v7778 = v6624;
                v7779 = v6625;
                v7780 = v6630;
                v7781 = v6632;
                v7782 = v6633;
                v7783 = v6634;
            }
            else
            {
                // block 6637
                if (v6636)
                {
                    // block 7766
                    uint v7767 = 4097u & v5751;
                    v7769 = v6623;
                    v7770 = v7767;
                    v7771 = v6630;
                    v7772 = v6632;
                    v7773 = v6633;
                    v7774 = v6634;
                }
                else
                {
                    // block 6638
                    uint v6639 = 12u & v5751;
                    bool v6640 = 12u == v6639;
                    bool v6641 = v6640 ? v6636 : true;
                    if (v6641)
                    {
                        // block 6762
                        v6764 = v6623;
                        v6765 = v6639;
                        v6766 = v6625;
                        v6767 = v6626;
                        v6768 = v6627;
                        v6769 = v6628;
                        v6771 = v6630;
                        v6772 = v6633;
                        v6773 = v6634;
                    }
                    else
                    {
                        // block 6642
                        float v6643 = v6241;
                        bool v6644 = v6643 == 0.0f;
                        bool v6645 = true != v6636;
                        float v6648 = hemisphere;
                        float v6650 = invBasis;
                        float v6651 = v6650 * v6643;
                        float v6652 = v6644 ? 0.0f : v6651;
                        float v6653 = v6242 * v6648;
                        float v6654 = v6653 * v6242;
                        float v6655 = mad(v6654, v6650, -1.0f);
                        float v6656 = -v6648;
                        float v6657 = mad(v6652, v6643, v6656);
                        float v6658 = v5659 * v6657;
                        float v6659 = v6652 * v6242;
                        float v6660 = mad(v5660, v6659, v6658);
                        float v6661 = v6659 * v6648;
                        float v6662 = v5659 * v6661;
                        float v6663 = mad(v5660, v6655, v6662);
                        float v6664 = mad(v5658, v6643, v6660);
                        float v6665 = mad(v5658, v6653, v6663);
                        float v6666 = mad(v5922, asfloat(0x3c810204u), asfloat(0xbc010204u));
                        float v6667 = mad(asfloat(0x3fb504f3u), v6665, v6666);
                        float v6668 = max(v6667, -1.0f);
                        float v6669 = min(v6668, 1.0f);
                        float v6670 = 127.0f * v6669;
                        uint v6671 = uint(int(v6670));
                        float v6672 = float(int(v6671));
                        float v6673 = asfloat(0x3c010204u) * v6672;
                        float v6674 = abs(v6673);
                        float v6675 = mad(asfloat(0x3fb504f3u), v6664, v6666);
                        float v6676 = max(v6675, -1.0f);
                        float v6677 = min(v6676, 1.0f);
                        float v6678 = 127.0f * v6677;
                        uint v6679 = uint(int(v6678));
                        float v6680 = float(int(v6679));
                        float v6681 = asfloat(0x3c010204u) * v6680;
                        float v6682 = abs(v6681);
                        float v6683 = min(v6682, v6674);
                        uint v6684 = v6631 ^ 2147483648u;
                        float v6685 = v6673 * v6681;
                        bool v6686 = 0.0f > v6685;
                        bool v6687 = v6686 && v6645;
                        uint v6688 = v6687 ? v6684 : v6631;
                        bool v6689 = v6682 < v6674;
                        bool v6690 = v6689 || v6636;
                        bool v6691 = v6690 != true;
                        bool v6692 = v6689 && v6645;
                        bool v6693 = v6686 ? v6691 : v6692;
                        float v6694 = asfloat(v6536);
                        float v6695 = mad(v5922, asfloat(0x3c9e8e0au), asfloat(0xbc1e8e0au));
                        float v6696 = v6695 + v6694;
                        float v6697 = v6693 ? 1.0f : 0.0f;
                        float v6698 = asfloat(v6688);
                        float v6699 = mad(asfloat(0x3e7efeffu), v6698, asfloat(0x3e7efeffu));
                        float v6700 = mad(asfloat(0x3f008081u), v6697, v6699);
                        float v6701 = asfloat(v4195);
                        float v6702 = v6695 + v6701;
                        float v6703 = saturate(v6702);
                        float v6704 = log2(v6703);
                        float v6705 = asfloat(0x3ed55555u) * v6704;
                        float v6706 = exp2(v6705);
                        float v6707 = mad(v6706, asfloat(0x3f870a3du), asfloat(0xbd6147aeu));
                        bool v6708 = asfloat(0x3b4d2e1cu) < v6703;
                        bool v6709 = v6708 && v6645;
                        float v6710 = v6709 ? v6707 : v6703;
                        float v6711 = asfloat(0x414eb852u) * v6703;
                        bool v6712 = v6708 || v6636;
                        float v6713 = v6712 ? v6710 : v6711;
                        float v6714 = asfloat(v4194);
                        float v6715 = v6695 + v6714;
                        float v6716 = saturate(v6715);
                        float v6717 = log2(v6716);
                        float v6718 = asfloat(0x3ed55555u) * v6717;
                        float v6719 = exp2(v6718);
                        float v6720 = mad(v6719, asfloat(0x3f870a3du), asfloat(0xbd6147aeu));
                        bool v6721 = asfloat(0x3b4d2e1cu) < v6716;
                        bool v6722 = v6721 && v6645;
                        float v6723 = v6722 ? v6720 : v6716;
                        float v6724 = asfloat(0x414eb852u) * v6716;
                        bool v6725 = v6721 || v6636;
                        float v6726 = v6725 ? v6723 : v6724;
                        float v6727 = saturate(v6696);
                        float v6728 = log2(v6727);
                        float v6729 = asfloat(0x3ed55555u) * v6728;
                        float v6730 = exp2(v6729);
                        float v6731 = mad(v6730, asfloat(0x3f870a3du), asfloat(0xbd6147aeu));
                        bool v6732 = asfloat(0x3b4d2e1cu) < v6727;
                        bool v6733 = v6732 && v6645;
                        float v6734 = v6733 ? v6731 : v6727;
                        bool v6735 = v6732 || v6636;
                        float v6736 = asfloat(0x414eb852u) * v6727;
                        float v6737 = v6735 ? v6734 : v6736;
                        float v6738 = 31.0f * v6726;
                        uint v6739 = uint(v6738);
                        uint v6740 = v6739 << 5u;
                        float v6741 = 31.0f * v6713;
                        uint v6742 = uint(v6741);
                        uint v6743 = v6740 | v6742;
                        float v6744 = 31.0f * v6737;
                        uint v6745 = uint(v6744);
                        uint v6746 = v6745 << 10u;
                        uint v6747 = v6746 | v6743;
                        uint v6748 = (v6747 >> 8u) & 0xffu;
                        float v6749 = float(v6748);
                        float v6750 = asfloat(0x3b808081u) * v6749;
                        uint v6751 = asuint(v6750);
                        uint v6752 = v6743 & 255u;
                        float v6753 = float(v6752);
                        float v6754 = asfloat(0x3b808081u) * v6753;
                        uint v6755 = asuint(v6754);
                        uint v6756 = asuint(v6700);
                        uint v6758 = asuint(v6683);
                        uint v6759 = asuint(v6673);
                        uint v6760 = asuint(v6681);
                        uint v6761 = asuint(v6695);
                        v6764 = v6751;
                        v6765 = v6755;
                        v6766 = v6739;
                        v6767 = v6760;
                        v6768 = v6759;
                        v6769 = v6761;
                        v6771 = v6758;
                        v6772 = 18u;
                        v6773 = v6756;
                    }
                    // block 6763
                    bool v6774 = v6640 || v6636;
                    if (v6774)
                    {
                        // block 7765
                        v7769 = v6764;
                        v7770 = v6765;
                        v7771 = v6771;
                        v7772 = v6632;
                        v7773 = v6772;
                        v7774 = v6773;
                    }
                    else
                    {
                        // block 6775
                        float v6776 = asfloat(v6773);
                        float v6777 = asfloat(0x3eaaaaabu) * v5677;
                        bool v6778 = true != v6636;
                        uint v6779 = 10u & v5751;
                        bool v6780 = 10u == v6779;
                        bool v6781 = v6780 && v6778;
                        float v6782 = v6781 ? v6777 : v6776;
                        float v6783 = asfloat(v6779);
                        float v6784 = saturate(v3269);
                        float v6785 = v6781 ? v6784 : v6783;
                        uint v6786 = v6781 ? 20u : v6772;
                        bool v6787 = v6780 || v6636;
                        uint v6788 = v6781 ? 1065353216u : v6771;
                        uint v6789 = asuint(v6785);
                        uint v6790 = asuint(v6782);
                        if (v6787)
                        {
                            // block 7764
                            v7769 = v6764;
                            v7770 = v6789;
                            v7771 = v6788;
                            v7772 = v6632;
                            v7773 = v6786;
                            v7774 = v6790;
                        }
                        else
                        {
                            // block 6791
                            bool v6794 = 0u != v6786;
                            bool v6795 = v6232 && v6794;
                            uint v6796 = 576u & v5751;
                            bool v6797 = 576u == v6796;
                            bool v6798 = v6797 && v6795;
                            bool v6799 = v6798 ? v6636 : true;
                            if (v6799)
                            {
                                // block 6866
                                v6868 = v6796;
                                v6869 = v6789;
                                v6870 = v6766;
                                v6871 = v6767;
                                v6872 = v6788;
                                v6873 = v6786;
                                v6874 = v6790;
                            }
                            else
                            {
                                // block 6800
                                uint v6801 = v9 & 12u;
                                uint v6802 = 4u + v6801;
                                float4 v6803 = float4(T14.Load<float>(v6802), 0.0f, 0.0f, 0.0f);
                                float v6804 = v6803.x;
                                float v6805 = asfloat(v6769);
                                float v6806 = v6804 * v6805;
                                float v6807 = asfloat(v6766);
                                float v6808 = v6804 * v6807;
#if LARP_VEHICLE_PAINT
                                float v6813 = paintChannel(v6808);
                                float v6814 = asfloat(v6767);
                                float v6815 = v6804 * v6814;
                                float v6820 = paintChannel(v6815);
                                float v6825 = paintChannel(v6806);
#else
                                float v6809 = min(65000.0f, v6808);
                                float v6810 = max(v6809, 0.0f);
                                float v6811 = min(v6810, 65408.0f);
                                float v6812 = min(v6808, 0.0f);
                                float v6813 = max(v6812, v6811);
                                float v6814 = asfloat(v6767);
                                float v6815 = v6804 * v6814;
                                float v6816 = min(65000.0f, v6815);
                                float v6817 = max(v6816, 0.0f);
                                float v6818 = min(v6817, 65408.0f);
                                float v6819 = min(v6815, 0.0f);
                                float v6820 = max(v6819, v6818);
                                float v6821 = min(65000.0f, v6806);
                                float v6822 = max(v6821, 0.0f);
                                float v6823 = min(v6822, 65408.0f);
                                float v6824 = min(v6806, 0.0f);
                                float v6825 = max(v6824, v6823);
#endif
                                float v6826 = max(asfloat(0x37800000u), v6820);
                                float v6827 = max(v6826, v6813);
                                float v6828 = max(v6827, v6825);
                                uint v6829 = asuint(v6828);
                                uint v6830 = 125845504u + v6829;
                                uint v6831 = 2139095040u & v6830;
                                float v6832 = asfloat(v6831);
                                float v6833 = v6832 + v6820;
                                float v6834 = v6832 + v6825;
                                uint v6835 = asuint(v6834);
                                uint v6836 = v6835 << 18u;
                                uint v6837 = v6831 << 4u;
                                uint v6838 = v6837 + 268435456u;
                                uint v6839 = v6836 | v6838;
                                float v6840 = v6832 + v6813;
                                uint v6841 = asuint(v6840);
                                uint v6842 = v6841 << 9u;
                                uint v6843 = v6839 | v6842;
                                uint v6844 = v6843 & 4294704128u;
                                uint v6845 = asuint(v6833);
                                uint v6846 = 510u & v6845;
                                uint v6847 = v6844 | v6846;
                                uint v6848 = v6847 >> 24u;
                                float v6849 = float(v6848);
                                float v6850 = asfloat(0x3b808081u) * v6849;
                                uint v6851 = asuint(v6850);
                                uint v6852 = (v6847 >> 16u) & 0xffu;
                                float v6853 = float(v6852);
                                float v6854 = asfloat(0x3b808081u) * v6853;
                                uint v6855 = asuint(v6854);
                                uint v6856 = (v6847 >> 8u) & 0xffu;
                                float v6857 = float(v6856);
                                float v6858 = asfloat(0x3b808081u) * v6857;
                                uint v6859 = asuint(v6858);
                                uint v6860 = v6847 & 255u;
                                float v6861 = float(v6860);
                                float v6862 = asfloat(0x3b808081u) * v6861;
                                uint v6863 = asuint(v6862);
                                uint v6864 = asuint(v6853);
                                uint v6865 = asuint(v6857);
                                v6868 = v6851;
                                v6869 = v6855;
                                v6870 = v6865;
                                v6871 = v6864;
                                v6872 = v6863;
                                v6873 = 23u;
                                v6874 = v6859;
                            }
                            // block 6867
                            bool v6875 = v6798 || v6636;
                            if (v6875)
                            {
                                // block 7756
                                v7758 = v6868;
                                v7759 = v6869;
                                v7760 = v6768;
                                v7761 = v6872;
                                v7762 = v6873;
                                v7763 = v6874;
                            }
                            else
                            {
                                // block 6876
                                // Packing is first-match. Here v6239, v6540, v6636 and v6798
                                // are already false. Each later case can test its own flag
                                // and quad result, then reuse that decision at the join.
                                // In order: bits 15+6, 0, 3, 2, 1, 15, 6 of v5751.
                                // A sign bit gated by the winning case is enabled inside it.
#if LARP_VEHICLE_PAINT
                                uint v6881 = 32832u & v5751;
                                bool v6883 = !(v6881 == 32832u && v6358);
#else
                                bool v6877 = v6546 || v6360;
                                bool v6878 = v6877 ? v6234 : v6239;
                                bool v6879 = v6358 ? v6878 : true;
                                bool v6880 = v6798 || v6879;
                                uint v6881 = 32832u & v5751;
                                bool v6882 = 32832u == v6881;
                                bool v6883 = v6882 ? v6880 : true;
#endif
                                if (v6883)
                                {
                                    // block 7023
                                    v7025 = v6881;
                                    v7026 = v6869;
                                    v7027 = v6870;
                                    v7028 = v6871;
                                    v7029 = v6768;
                                    v7030 = v6769;
                                    v7032 = v6872;
                                    v7033 = v6631;
                                    v7034 = v6536;
                                    v7035 = v3267;
                                    v7036 = v4194;
                                    v7037 = v6873;
                                    v7038 = v6874;
                                }
                                else
                                {
                                    // block 6884
                                    uint v6885 = v9 & 12u;
                                    uint v6886 = 4u + v6885;
                                    float4 v6887 = float4(T14.Load<float>(v6886), 0.0f, 0.0f, 0.0f);
                                    float v6888 = v6887.x;
#if !LARP_VEHICLE_PAINT
                                    bool v6889 = v6798 || v6878;
#endif
                                    float v6890 = asfloat(v6769);
                                    float v6891 = v6888 * v6890;
                                    float v6892 = v6241;
                                    bool v6893 = v6892 == 0.0f;
#if LARP_VEHICLE_PAINT
                                    bool v6894 = true;
#else
                                    bool v6894 = v6889 != true;
#endif
                                    float v6897 = hemisphere;
                                    float v6899 = invBasis;
                                    float v6900 = v6899 * v6892;
                                    float v6901 = v6893 ? 0.0f : v6900;
                                    float v6902 = v6242 * v6897;
                                    float v6903 = v6902 * v6242;
                                    float v6904 = mad(v6903, v6899, -1.0f);
                                    float v6905 = -v6897;
                                    float v6906 = mad(v6901, v6892, v6905);
                                    float v6907 = asfloat(v6871);
                                    float v6908 = v6888 * v6907;
#if LARP_VEHICLE_PAINT
                                    float v6913 = paintChannel(v6908);
                                    float v6914 = asfloat(v6870);
                                    float v6915 = v6888 * v6914;
                                    float v6920 = paintChannel(v6915);
                                    float v6925 = paintChannel(v6891);
#else
                                    float v6909 = min(65000.0f, v6908);
                                    float v6910 = max(v6909, 0.0f);
                                    float v6911 = min(v6910, 65408.0f);
                                    float v6912 = min(v6908, 0.0f);
                                    float v6913 = max(v6912, v6911);
                                    float v6914 = asfloat(v6870);
                                    float v6915 = v6888 * v6914;
                                    float v6916 = min(65000.0f, v6915);
                                    float v6917 = max(v6916, 0.0f);
                                    float v6918 = min(v6917, 65408.0f);
                                    float v6919 = min(v6915, 0.0f);
                                    float v6920 = max(v6919, v6918);
                                    float v6921 = min(65000.0f, v6891);
                                    float v6922 = max(v6921, 0.0f);
                                    float v6923 = min(v6922, 65408.0f);
                                    float v6924 = min(v6891, 0.0f);
                                    float v6925 = max(v6924, v6923);
#endif
                                    float v6926 = v5659 * v6906;
                                    float v6927 = v6901 * v6242;
                                    float v6928 = mad(v5660, v6927, v6926);
                                    float v6929 = v6927 * v6897;
                                    float v6930 = v5659 * v6929;
                                    float v6931 = mad(v5660, v6904, v6930);
                                    float v6932 = mad(v5658, v6892, v6928);
                                    float v6933 = mad(v5658, v6902, v6931);
                                    float v6934 = mad(v5922, asfloat(0x3d842108u), asfloat(0xbd042108u));
                                    float v6935 = mad(asfloat(0x3fb504f3u), v6933, v6934);
                                    float v6936 = max(asfloat(0x37800000u), v6913);
                                    float v6937 = max(v6936, v6920);
                                    float v6938 = max(v6937, v6925);
                                    uint v6939 = asuint(v6938);
                                    uint v6940 = 125845504u + v6939;
                                    uint v6941 = 2139095040u & v6940;
                                    float v6942 = asfloat(v6941);
                                    float v6943 = v6942 + v6913;
                                    float v6944 = v6942 + v6925;
                                    uint v6945 = asuint(v6944);
                                    uint v6946 = v6945 << 18u;
                                    uint v6947 = v6941 << 4u;
                                    uint v6948 = v6947 + 268435456u;
                                    uint v6949 = v6946 | v6948;
                                    float v6950 = v6942 + v6920;
                                    uint v6951 = asuint(v6950);
                                    uint v6952 = v6951 << 9u;
                                    uint v6953 = v6949 | v6952;
                                    uint v6954 = 4294967295u + v3272;
                                    uint v6955 = 7u & v6954;
                                    float v6956 = float(v6955);
                                    uint v6957 = uint(v6956);
                                    uint v6958 = v6957 << 8u;
                                    uint v6959 = 512u & v6958;
                                    uint v6960 = 1u & v6957;
                                    uint v6961 = v6959 | v6960;
                                    uint v6962 = v6957 << 16u;
                                    uint v6963 = 262144u & v6962;
                                    uint v6964 = v6961 | v6963;
                                    uint v6965 = asuint(v6943);
                                    uint v6966 = 510u & v6965;
                                    uint v6967 = v6964 | v6966;
                                    uint v6968 = 4294704128u & v6953;
                                    uint v6969 = v6967 | v6968;
                                    float v6970 = max(v6935, -1.0f);
                                    float v6971 = min(v6970, 1.0f);
                                    float v6972 = 31.0f * v6971;
                                    uint v6973 = uint(int(v6972));
                                    float v6974 = float(int(v6973));
                                    float v6975 = asfloat(0x3d042108u) * v6974;
                                    float v6976 = abs(v6975);
                                    float v6977 = mad(asfloat(0x3fb504f3u), v6932, v6934);
                                    float v6978 = max(v6977, -1.0f);
                                    float v6979 = min(v6978, 1.0f);
                                    float v6980 = 31.0f * v6979;
                                    uint v6981 = uint(int(v6980));
                                    float v6982 = float(int(v6981));
                                    float v6983 = asfloat(0x3d042108u) * v6982;
                                    float v6984 = abs(v6983);
                                    float v6985 = min(v6984, v6976);
                                    bool v6986 = 0.0f > v6975;
                                    bool v6987 = v6986 && v6894;
                                    bool v6988 = v6984 < v6976;
                                    bool v6989 = v6988 && v6894;
                                    uint v6990 = v6989 ? 1u : 0u;
                                    bool v6991 = 0.0f > v6983;
                                    bool v6992 = v6991 && v6894;
                                    uint v6993 = v6992 ? 2u : 0u;
                                    uint v6994 = v6993 | v6990;
                                    uint v6995 = v6987 ? 4u : 0u;
                                    uint v6996 = v6994 | v6995;
                                    float v6997 = float(v6996);
                                    float v6998 = asfloat(0x3df8f8f9u) * v6985;
                                    float v6999 = mad(asfloat(0x3e008081u), v6997, v6998);
                                    uint v7000 = asuint(v6999);
                                    uint v7001 = v6969 >> 24u;
                                    float v7002 = float(v7001);
                                    float v7003 = asfloat(0x3b808081u) * v7002;
                                    uint v7004 = asuint(v7003);
                                    uint v7005 = (v6969 >> 16u) & 0xffu;
                                    float v7006 = float(v7005);
                                    float v7007 = asfloat(0x3b808081u) * v7006;
                                    uint v7008 = asuint(v7007);
                                    uint v7009 = (v6969 >> 8u) & 0xffu;
                                    float v7010 = float(v7009);
                                    float v7011 = asfloat(0x3b808081u) * v7010;
                                    uint v7012 = asuint(v7011);
                                    uint v7013 = asuint(v6997);
                                    uint v7014 = asuint(v7006);
                                    uint v7015 = asuint(v7010);
                                    uint v7016 = v6969 & 255u;
                                    float v7017 = float(v7016);
                                    float v7018 = asfloat(0x3b808081u) * v7017;
                                    uint v7019 = asuint(v7018);
                                    uint v7021 = asuint(v6977);
                                    uint v7022 = asuint(v6937);
                                    v7025 = v7004;
                                    v7026 = v7008;
                                    v7027 = v7015;
                                    v7028 = v7013;
                                    v7029 = v7000;
                                    v7030 = v7014;
                                    v7032 = v7019;
                                    v7033 = v6959;
                                    v7034 = v6948;
                                    v7035 = v7022;
                                    v7036 = v7021;
                                    v7037 = 24u;
                                    v7038 = v7012;
                                }
                                // block 7024
#if LARP_VEHICLE_PAINT
                                bool v7042 = !v6883;
#else
                                bool v7039 = v6546 ? v6234 : v6239;
                                bool v7040 = v6358 || v7039;
                                bool v7041 = v6882 ? v7040 : v6636;
                                bool v7042 = v6798 || v7041;
#endif
                                if (v7042)
                                {
                                    // block 7755
                                    v7758 = v7025;
                                    v7759 = v7026;
                                    v7760 = v7029;
                                    v7761 = v7032;
                                    v7762 = v7037;
                                    v7763 = v7038;
                                }
                                else
                                {
                                    // block 7043
                                    if (v7042)
                                    {
                                        // block 7747
                                        v7749 = 0u;
                                        v7750 = 0u;
                                        v7751 = 0u;
                                        v7752 = v6632;
                                        v7753 = 8u;
                                        v7754 = 1065353216u;
                                    }
                                    else
                                    {
                                        // block 7044
#if LARP_VEHICLE_PAINT
                                        bool v7051 = !(v5997 != 0u && v6234);
#else
                                        bool v7045 = v6882 || v6360;
                                        bool v7046 = v7045 && v6358;
                                        bool v7047 = v7046 || v6363;
                                        bool v7048 = v6546 || v7047;
                                        bool v7049 = v6798 || v7048;
                                        bool v7050 = 0u != v5997;
                                        bool v7051 = v7050 ? v7049 : true;
#endif
                                        if (v7051)
                                        {
                                            // block 7114
                                            v7116 = 0u;
                                            v7117 = 0u;
                                            v7118 = v7027;
                                            v7119 = v7028;
                                            v7120 = 0u;
                                            v7121 = v6632;
                                            v7122 = 8u;
                                        }
                                        else
                                        {
                                            // block 7052
                                            float v7053 = asfloat(v5752);
                                            float v7054 = abs(v7053);
                                            float v7055 = asfloat(v5754);
                                            float v7056 = abs(v7055);
                                            float v7057 = v7056 + v7054;
                                            float v7058 = asfloat(v5753);
                                            float v7059 = abs(v7058);
                                            float v7060 = v7057 + v7059;
                                            bool v7061 = v7053 == 0.0f;
                                            float v7062 = 1.0f / v7060;
                                            float v7063 = v7053 * v7062;
                                            float v7064 = v7061 ? 0.0f : v7063;
                                            bool v7065 = v7058 == 0.0f;
                                            float v7066 = -v7062;
                                            float v7067 = v7058 * v7066;
                                            float v7068 = v7065 ? 0.0f : v7067;
                                            bool v7069 = v7055 == 0.0f;
                                            float v7070 = v7055 * v7062;
                                            float v7071 = v7069 ? 0.0f : v7070;
#if !LARP_VEHICLE_PAINT
                                            bool v7072 = v6798 || v6546;
                                            bool v7073 = v7072 || v7046;
                                            bool v7074 = v7073 || v6362;
#endif
                                            float v7075 = saturate(v7068);
                                            uint v7076 = asuint(v7075);
                                            uint v7077 = v7076 ^ 2147483648u;
#if LARP_VEHICLE_PAINT
                                            bool v7078 = true;
#else
                                            bool v7078 = v7074 != true;
#endif
                                            bool v7079 = 0.0f <= v7064;
                                            bool v7080 = v7079 && v7078;
                                            uint v7081 = v7080 ? v7076 : v7077;
                                            float v7082 = asfloat(v7081);
                                            float v7083 = mad(v7053, v7062, v7082);
                                            bool v7084 = 0.0f <= v7071;
                                            bool v7085 = v7084 && v7078;
                                            uint v7086 = v7085 ? v7076 : v7077;
                                            float v7087 = asfloat(v7086);
                                            float v7088 = mad(v7055, v7062, v7087);
                                            uint v7089 = v7035 & 255u;
                                            float v7090 = float(v7089);
                                            float v7091 = asfloat(0x3f008081u) * v7090;
                                            float v7092 = mad(asfloat(0x3efefeffu), v5710, v7091);
                                            float v7093 = mad(2047.5f, v7088, 2047.5f);
                                            uint v7094 = uint(v7093);
                                            uint v7095 = v7094 << 12u;
                                            float v7096 = mad(2047.5f, v7083, 2047.5f);
                                            uint v7097 = uint(v7096);
                                            uint v7098 = v7095 | v7097;
                                            uint v7099 = (v7098 >> 16u) & 0xffu;
                                            float v7100 = float(v7099);
                                            float v7101 = asfloat(0x3b808081u) * v7100;
                                            uint v7102 = asuint(v7101);
                                            uint v7103 = (v7098 >> 8u) & 0xffu;
                                            float v7104 = float(v7103);
                                            float v7105 = asfloat(0x3b808081u) * v7104;
                                            uint v7106 = asuint(v7105);
                                            uint v7107 = v7097 & 255u;
                                            float v7108 = float(v7107);
                                            float v7109 = asfloat(0x3b808081u) * v7108;
                                            uint v7110 = asuint(v7109);
                                            uint v7111 = asuint(v7100);
                                            uint v7112 = asuint(v7104);
                                            uint v7113 = asuint(v7092);
                                            v7116 = v7102;
                                            v7117 = v7106;
                                            v7118 = v7112;
                                            v7119 = v7111;
                                            v7120 = v7110;
                                            v7121 = v7113;
                                            v7122 = 1u;
                                        }
                                        // block 7115
#if LARP_VEHICLE_PAINT
                                        bool v7126 = !v7051;
#else
                                        bool v7123 = v6882 && v6358;
                                        bool v7124 = v7123 || v6234;
                                        bool v7125 = v7050 ? v7124 : v7041;
                                        bool v7126 = v6798 || v7125;
#endif
                                        if (v7126)
                                        {
                                            // block 7740
                                            v7742 = v7116;
                                            v7743 = v7117;
                                            v7744 = v7120;
                                            v7745 = v7122;
                                            v7746 = v7038;
                                        }
                                        else
                                        {
                                            // block 7127
#if LARP_VEHICLE_PAINT
                                            bool v7137 = !v6049;
#else
                                            bool v7128 = v6049 != true;
                                            bool v7129 = v6234 || v7128;
                                            bool v7130 = v6362 ? v7129 : v7128;
                                            bool v7131 = v6546 ? v7129 : v7130;
                                            bool v7132 = v6358 || v7131;
                                            bool v7133 = v6635 ? v7129 : v7130;
                                            bool v7134 = v6882 ? v7132 : v7133;
                                            bool v7135 = v7123 || v7129;
                                            bool v7136 = v7050 ? v7135 : v7134;
                                            bool v7137 = v6798 || v7136;
#endif
                                            if (v7137)
                                            {
                                                // block 7733
                                                v7735 = v7034;
                                                v7736 = v7036;
                                                v7737 = 7u;
                                                v7738 = v4195;
                                                v7739 = v6154;
                                            }
                                            else
                                            {
                                                // block 7138
#if LARP_VEHICLE_PAINT
                                                bool v7151 = !((v5751 & 4u) != 0u && v6235);
#else
                                                bool v7139 = v6235 ? v6234 : true;
                                                bool v7140 = v6235 != true;
                                                bool v7141 = v6238 ? v7139 : v7140;
                                                bool v7142 = v6546 ? v7139 : v7141;
                                                bool v7143 = v6358 || v7142;
                                                bool v7144 = v6635 ? v7139 : v7141;
                                                bool v7145 = v6882 ? v7143 : v7144;
                                                bool v7146 = v7123 || v7139;
                                                bool v7147 = v7050 ? v7146 : v7145;
                                                bool v7148 = v6798 || v7147;
                                                uint v7149 = (v5751 >> 2u) & 0x1u;
                                                bool v7150 = 1u == v7149;
                                                bool v7151 = v7150 ? v7148 : true;
#endif
                                                if (v7151)
                                                {
                                                    // block 7225
                                                    v7227 = v7118;
                                                    v7228 = v7119;
                                                    v7229 = v7030;
                                                    v7230 = v7034;
                                                    v7231 = v7036;
                                                    v7232 = 7u;
                                                    v7233 = v4195;
                                                    v7234 = v6154;
                                                }
                                                else
                                                {
                                                    // block 7152
#if LARP_VEHICLE_PAINT
                                                    bool v7166 = true;
#else
                                                    bool v7153 = v6234 ? false : v6049;
                                                    bool v7154 = v6238 ? v7153 : v6049;
                                                    bool v7155 = v6235 && v7154;
                                                    bool v7156 = v6235 && v7153;
                                                    bool v7157 = v6546 ? v7156 : v7155;
                                                    bool v7158 = v6798 || v6358;
                                                    bool v7159 = v7158 ? false : v7157;
                                                    bool v7160 = v6635 ? v7156 : v7155;
                                                    bool v7161 = v6798 ? false : v7160;
                                                    bool v7162 = v6882 ? v7159 : v7161;
                                                    bool v7163 = v7158 ? false : v7156;
                                                    bool v7164 = v6798 ? false : v7156;
                                                    bool v7165 = v6882 ? v7163 : v7164;
                                                    bool v7166 = v7050 ? v7165 : v7162;
#endif
                                                    float v7167 = v6241;
                                                    bool v7168 = v7167 == 0.0f;
                                                    float v7171 = hemisphere;
                                                    float v7173 = invBasis;
                                                    float v7174 = v7173 * v7167;
                                                    float v7175 = v7168 ? 0.0f : v7174;
                                                    float v7176 = v6242 * v7171;
                                                    float v7177 = v7176 * v6242;
                                                    float v7178 = mad(v7177, v7173, -1.0f);
                                                    float v7179 = -v7171;
                                                    float v7180 = mad(v7175, v7167, v7179);
                                                    float v7181 = v7175 * v6242;
                                                    float v7182 = v7181 * v7171;
                                                    float v7183 = v5659 * v7182;
                                                    float v7184 = mad(v5660, v7178, v7183);
                                                    float v7185 = v5659 * v7180;
                                                    float v7186 = mad(v5660, v7181, v7185);
                                                    float v7187 = mad(v5658, v7176, v7184);
                                                    float v7188 = mad(v5658, v7167, v7186);
                                                    float v7189 = mad(v5922, asfloat(0x3c810204u), asfloat(0xbc010204u));
                                                    float v7190 = mad(asfloat(0x3fb504f3u), v7188, v7189);
                                                    float v7191 = mad(asfloat(0x3fb504f3u), v7187, v7189);
                                                    float v7192 = max(v7191, -1.0f);
                                                    float v7193 = min(v7192, 1.0f);
                                                    float v7194 = 127.0f * v7193;
                                                    uint v7195 = uint(int(v7194));
                                                    float v7196 = float(int(v7195));
                                                    float v7197 = asfloat(0x3c010204u) * v7196;
                                                    float v7198 = abs(v7197);
                                                    float v7199 = max(v7190, -1.0f);
                                                    float v7200 = min(v7199, 1.0f);
                                                    float v7201 = 127.0f * v7200;
                                                    uint v7202 = uint(int(v7201));
                                                    float v7203 = float(int(v7202));
                                                    float v7204 = asfloat(0x3c010204u) * v7203;
                                                    float v7205 = abs(v7204);
                                                    float v7206 = min(v7205, v7198);
                                                    uint v7207 = v7033 ^ 2147483648u;
                                                    float v7208 = v7197 * v7204;
                                                    bool v7209 = 0.0f > v7208;
                                                    bool v7210 = v7209 && v7166;
                                                    uint v7211 = v7210 ? v7207 : v7033;
                                                    bool v7212 = v7205 < v7198;
                                                    bool v7213 = v7212 ? false : v7166;
                                                    bool v7214 = v7212 && v7166;
                                                    bool v7215 = v7209 ? v7213 : v7214;
                                                    float v7216 = v7215 ? 1.0f : 0.0f;
                                                    float v7217 = asfloat(v7211);
                                                    float v7218 = mad(asfloat(0x3e7efeffu), v7217, asfloat(0x3e7efeffu));
                                                    float v7219 = mad(asfloat(0x3f008081u), v7216, v7218);
                                                    uint v7220 = asuint(v7219);
                                                    uint v7221 = asuint(v7206);
                                                    uint v7222 = asuint(v7208);
                                                    uint v7223 = asuint(v7182);
                                                    uint v7224 = asuint(v7181);
                                                    v7227 = v7222;
                                                    v7228 = v7224;
                                                    v7229 = v7223;
                                                    v7230 = 0u;
                                                    v7231 = v7220;
                                                    v7232 = 2u;
                                                    v7233 = v7221;
                                                    v7234 = 0u;
                                                }
                                                // block 7226
#if LARP_VEHICLE_PAINT
                                                bool v7243 = !v7151;
#else
                                                bool v7235 = v6235 || v6234;
                                                bool v7236 = v6546 ? v7235 : v6235;
                                                bool v7237 = v6358 || v7236;
                                                bool v7238 = v6635 ? v7235 : v6235;
                                                bool v7239 = v6882 ? v7237 : v7238;
                                                bool v7240 = v7123 || v7235;
                                                bool v7241 = v7050 ? v7240 : v7239;
                                                bool v7242 = v7150 ? v7241 : v7125;
                                                bool v7243 = v6798 || v7242;
#endif
                                                if (v7243)
                                                {
                                                    // block 7732
                                                    v7735 = v7230;
                                                    v7736 = v7231;
                                                    v7737 = v7232;
                                                    v7738 = v7233;
                                                    v7739 = v7234;
                                                }
                                                else
                                                {
                                                    // block 7244
#if LARP_VEHICLE_PAINT
                                                    float v7261 = asfloat(v7231);
                                                    float v7262 = asfloat(0x3eaaaaabu) * v5677;
                                                    bool v7268 = (v5751 & 2u) != 0u && v6542;
#else
                                                    bool v7245 = v6358 || v6234;
                                                    bool v7246 = v6358 || v6239;
                                                    bool v7247 = v6544 ? v7245 : v7246;
                                                    bool v7248 = v6544 ? v6234 : v6540;
                                                    bool v7249 = v6882 ? v7247 : v7248;
                                                    bool v7250 = v6358 || v7235;
                                                    bool v7251 = v6358 || v6235;
                                                    bool v7252 = v6544 ? v7250 : v7251;
                                                    bool v7253 = v6364 ? v7235 : v6235;
                                                    bool v7254 = v6544 ? v7235 : v7253;
                                                    bool v7255 = v6882 ? v7252 : v7254;
                                                    bool v7256 = v6882 ? v7250 : v7235;
                                                    bool v7257 = v7050 ? v7256 : v7255;
                                                    bool v7258 = v6882 ? v7245 : v6234;
                                                    bool v7259 = v7050 ? v7258 : v7249;
                                                    bool v7260 = v7150 ? v7257 : v7259;
                                                    float v7261 = asfloat(v7231);
                                                    float v7262 = asfloat(0x3eaaaaabu) * v5677;
                                                    bool v7263 = true != v7260;
                                                    bool v7264 = v6542 && v7263;
                                                    bool v7265 = v6798 ? false : v7264;
                                                    uint v7266 = (v5751 >> 1u) & 0x1u;
                                                    bool v7267 = 1u == v7266;
                                                    bool v7268 = v7267 && v7265;
#endif
                                                    float v7269 = v7268 ? v7262 : v7261;
                                                    float v7270 = asfloat(v7230);
                                                    float v7271 = saturate(v3269);
                                                    float v7272 = v7268 ? v7271 : v7270;
#if LARP_VEHICLE_PAINT
                                                    bool v7289 = v7268;
#else
                                                    bool v7273 = v6542 ? v7247 : v7246;
                                                    bool v7274 = v6542 ? v7248 : v6540;
                                                    bool v7275 = v6882 ? v7273 : v7274;
                                                    bool v7276 = v6542 ? v7252 : v7251;
                                                    bool v7277 = v6542 ? v7254 : v7253;
                                                    bool v7278 = v6882 ? v7276 : v7277;
                                                    bool v7279 = v7050 ? v7256 : v7278;
                                                    bool v7280 = v7050 ? v7258 : v7275;
                                                    bool v7281 = v7150 ? v7279 : v7280;
                                                    bool v7282 = v6882 ? v7246 : v6540;
                                                    bool v7283 = v7050 ? v7258 : v7282;
                                                    bool v7284 = v6882 ? v7251 : v7253;
                                                    bool v7285 = v7050 ? v7256 : v7284;
                                                    bool v7286 = v7150 ? v7285 : v7283;
                                                    bool v7287 = v6542 || v7286;
                                                    bool v7288 = v7267 ? v7287 : v7281;
                                                    bool v7289 = v6798 || v7288;
#endif
                                                    uint v7290 = v7268 ? 3u : v7232;
                                                    uint v7291 = asuint(v7272);
                                                    uint v7292 = asuint(v7269);
                                                    uint v7293 = v7268 ? 1065353216u : v7234;
                                                    if (v7289)
                                                    {
                                                        // block 7730
                                                        uint v7731 = v7268 ? 1065353216u : v7233;
                                                        v7735 = v7291;
                                                        v7736 = v7292;
                                                        v7737 = v7290;
                                                        v7738 = v7731;
                                                        v7739 = v7293;
                                                    }
                                                    else
                                                    {
                                                        // block 7294
#if LARP_VEHICLE_PAINT
                                                        bool v7314 = !((v5751 & 32768u) != 0u && v6358);
#else
                                                        bool v7295 = v6360 ? v7235 : v6235;
                                                        bool v7296 = v6358 ? v7295 : true;
                                                        bool v7297 = v6358 ? v7235 : true;
                                                        bool v7298 = v7050 || v6546;
                                                        bool v7299 = v7298 ? v7297 : v7296;
                                                        bool v7300 = v6360 ? v6234 : v6239;
                                                        bool v7301 = v6358 ? v7300 : true;
                                                        bool v7302 = v6358 ? v6234 : true;
                                                        bool v7303 = v7298 ? v7302 : v7301;
                                                        bool v7304 = v7150 ? v7299 : v7303;
                                                        bool v7305 = v7050 ? v7302 : v7301;
                                                        bool v7306 = v7050 ? v7297 : v7296;
                                                        bool v7307 = v7150 ? v7306 : v7305;
                                                        bool v7308 = v6542 || v7307;
                                                        bool v7309 = v7267 ? v7308 : v7304;
                                                        bool v7310 = v6798 || v7309;
                                                        bool v7311 = v6882 || v7310;
                                                        uint v7312 = (v5751 >> 15u) & 0x1u;
                                                        bool v7313 = 1u == v7312;
                                                        bool v7314 = v7313 ? v7311 : true;
#endif
                                                        if (v7314)
                                                        {
                                                            // block 7425
                                                            v7427 = v7227;
                                                            v7428 = v7228;
                                                            v7429 = v7229;
                                                            v7430 = v7291;
                                                            v7431 = v7292;
                                                            v7432 = v7290;
                                                        }
                                                        else
                                                        {
                                                            // block 7315
#if LARP_VEHICLE_PAINT
                                                            bool v7324 = false; // Prior cases lost and bit 15 won. Only bit 16 remains.
#else
                                                            bool v7316 = v7298 ? v7235 : v7295;
                                                            bool v7317 = v7298 ? v6234 : v7300;
                                                            bool v7318 = v7150 ? v7316 : v7317;
                                                            bool v7319 = v7050 ? v7235 : v7295;
                                                            bool v7320 = v7050 ? v6234 : v7300;
                                                            bool v7321 = v7150 ? v7319 : v7320;
                                                            bool v7322 = v6542 || v7321;
                                                            bool v7323 = v7267 ? v7322 : v7318;
                                                            bool v7324 = v6798 || v7323;
#endif
                                                            uint v7325 = 65536u & v5751;
                                                            bool v7326 = 0u == v7325;
                                                            bool v7327 = v7326 ? v7324 : true;
                                                            uint v7328 = v3272 << 3u;
                                                            uint v7329 = v7328 + 248u;
                                                            uint v7330 = 248u & v7329;
                                                            if (v7327)
                                                            {
                                                                // block 7409
                                                                v7411 = v7330;
                                                                v7412 = v7227;
                                                                v7413 = v7228;
                                                                v7414 = v7229;
                                                                v7415 = v7291;
                                                                v7416 = v7269;
                                                                v7417 = v7290;
                                                            }
                                                            else
                                                            {
                                                                // block 7331
#if LARP_VEHICLE_PAINT
                                                                bool v7351 = true;
#else
                                                                bool v7332 = v6234 ? false : v6049;
                                                                bool v7333 = v6360 ? v7332 : v6049;
                                                                bool v7334 = v6235 ? false : v7333;
                                                                bool v7335 = v6358 && v7334;
                                                                bool v7336 = v6235 ? false : v7332;
                                                                bool v7337 = v6358 && v7336;
                                                                bool v7338 = v7298 ? v7337 : v7335;
                                                                bool v7339 = v6360 || v6362;
                                                                bool v7340 = v7339 ? v7332 : v6049;
                                                                bool v7341 = v6358 && v7340;
                                                                bool v7342 = v6358 && v7332;
                                                                bool v7343 = v7298 ? v7342 : v7341;
                                                                bool v7344 = v7150 ? v7338 : v7343;
                                                                bool v7345 = v7050 ? v7342 : v7341;
                                                                bool v7346 = v7050 ? v7337 : v7335;
                                                                bool v7347 = v7150 ? v7346 : v7345;
                                                                bool v7348 = v6798 || v6542;
                                                                bool v7349 = v7348 ? false : v7347;
                                                                bool v7350 = v6798 ? false : v7344;
                                                                bool v7351 = v7267 ? v7349 : v7350;
#endif
                                                                float v7352 = v6241;
                                                                bool v7353 = v7352 == 0.0f;
                                                                float v7356 = hemisphere;
                                                                float v7358 = invBasis;
                                                                float v7359 = v7358 * v7352;
                                                                float v7360 = v7353 ? 0.0f : v7359;
                                                                float v7361 = v6242 * v7356;
                                                                float v7362 = v7361 * v6242;
                                                                float v7363 = mad(v7362, v7358, -1.0f);
                                                                float v7364 = -v7356;
                                                                float v7365 = mad(v7360, v7352, v7364);
                                                                float v7366 = v7360 * v6242;
                                                                float v7367 = v7366 * v7356;
                                                                float v7368 = v5659 * v7367;
                                                                float v7369 = v5659 * v7365;
                                                                float v7370 = mad(v5660, v7366, v7369);
                                                                float v7371 = mad(v5660, v7363, v7368);
                                                                float v7372 = mad(v5658, v7352, v7370);
                                                                float v7373 = mad(v5658, v7361, v7371);
                                                                float v7374 = mad(v5922, asfloat(0x3c008081u), asfloat(0xbb808081u));
                                                                float v7375 = mad(asfloat(0x3fb504f3u), v7373, v7374);
                                                                float v7376 = max(v7375, -1.0f);
                                                                float v7377 = min(v7376, 1.0f);
                                                                float v7378 = 255.0f * v7377;
                                                                uint v7379 = uint(int(v7378));
                                                                float v7380 = float(int(v7379));
                                                                float v7381 = asfloat(0x3b808081u) * v7380;
                                                                float v7382 = abs(v7381);
                                                                float v7383 = mad(asfloat(0x3fb504f3u), v7372, v7374);
                                                                float v7384 = max(v7383, -1.0f);
                                                                float v7385 = min(v7384, 1.0f);
                                                                float v7386 = 255.0f * v7385;
                                                                uint v7387 = uint(int(v7386));
                                                                float v7388 = float(int(v7387));
                                                                float v7389 = asfloat(0x3b808081u) * v7388;
                                                                float v7390 = abs(v7389);
                                                                float v7391 = min(v7390, v7382);
                                                                bool v7392 = 0.0f > v7381;
                                                                bool v7393 = v7392 && v7351;
                                                                bool v7394 = 0.0f > v7389;
                                                                bool v7395 = v7394 && v7351;
                                                                uint v7396 = v7395 ? 2u : 0u;
                                                                bool v7397 = v7390 < v7382;
                                                                bool v7398 = v7397 && v7351;
                                                                uint v7399 = v7398 ? 1u : 0u;
                                                                uint v7400 = v7399 | v7330;
                                                                uint v7401 = v7400 | v7396;
                                                                uint v7402 = v7393 ? 4u : 0u;
                                                                uint v7403 = v7401 | v7402;
                                                                float v7404 = float(v7403);
                                                                float v7405 = asfloat(0x3b808081u) * v7404;
                                                                uint v7406 = asuint(v7404);
                                                                uint v7407 = asuint(v7391);
                                                                uint v7408 = asuint(v7381);
                                                                v7411 = v7406;
                                                                v7412 = v7408;
                                                                v7413 = v7399;
                                                                v7414 = v7402;
                                                                v7415 = v7407;
                                                                v7416 = v7405;
                                                                v7417 = 11u;
                                                            }
                                                            // block 7410
                                                            bool v7418 = v7326 || v7324;
                                                            uint v7419 = v7411 & 255u;
                                                            float v7420 = float(v7419);
                                                            float v7421 = asfloat(0x3b808081u) * v7420;
                                                            float v7422 = v7418 ? v7416 : v7421;
                                                            uint v7423 = asuint(v7422);
                                                            uint v7424 = v7418 ? v7417 : 12u;
                                                            v7427 = v7412;
                                                            v7428 = v7413;
                                                            v7429 = v7414;
                                                            v7430 = v7415;
                                                            v7431 = v7423;
                                                            v7432 = v7424;
                                                        }
                                                        // block 7426
#if LARP_VEHICLE_PAINT
                                                        bool v7442 = !v7314;
#else
                                                        bool v7433 = v7050 ? v7250 : v7276;
                                                        bool v7434 = v7050 ? v7245 : v7273;
                                                        bool v7435 = v7150 ? v7433 : v7434;
                                                        bool v7436 = v7050 ? v7245 : v7246;
                                                        bool v7437 = v7050 ? v7250 : v7251;
                                                        bool v7438 = v7150 ? v7437 : v7436;
                                                        bool v7439 = v6542 || v7438;
                                                        bool v7440 = v7267 ? v7439 : v7435;
                                                        bool v7441 = v7313 ? v7440 : v7288;
                                                        bool v7442 = v6798 || v7441;
#endif
                                                        if (v7442)
                                                        {
                                                            // block 7723
                                                            v7725 = v7032;
                                                            v7726 = v7430;
                                                            v7727 = v7431;
                                                            v7728 = v7432;
                                                            v7729 = v7293;
                                                        }
                                                        else
                                                        {
                                                            // block 7443
#if LARP_VEHICLE_PAINT
                                                            bool v7449 = !((v5751 & 64u) != 0u && v6794);
#else
                                                            bool v7444 = v6794 ? v7441 : true;
                                                            bool v7445 = v6797 && v6232;
                                                            bool v7446 = v7445 || v7444;
                                                            uint v7447 = (v5751 >> 6u) & 0x1u;
                                                            bool v7448 = 1u == v7447;
                                                            bool v7449 = v7448 ? v7446 : true;
#endif
                                                            if (v7449)
                                                            {
                                                                // block 7514
                                                                v7516 = v7032;
                                                                v7517 = v7430;
                                                                v7518 = v7431;
                                                                v7519 = v7432;
                                                                v7520 = v7293;
                                                            }
                                                            else
                                                            {
                                                                // block 7450
                                                                uint v7451 = v9 & 12u;
                                                                uint v7452 = 4u + v7451;
                                                                float4 v7453 = float4(T14.Load<float>(v7452), 0.0f, 0.0f, 0.0f);
                                                                float v7454 = v7453.x;
                                                                float v7455 = asfloat(v7429);
                                                                float v7456 = v7454 * v7455;
                                                                float v7457 = asfloat(v7427);
                                                                float v7458 = v7454 * v7457;
#if LARP_VEHICLE_PAINT
                                                                float v7463 = paintChannel(v7458);
                                                                float v7464 = asfloat(v7428);
                                                                float v7465 = v7454 * v7464;
                                                                float v7470 = paintChannel(v7465);
                                                                float v7475 = paintChannel(v7456);
#else
                                                                float v7459 = min(65000.0f, v7458);
                                                                float v7460 = max(v7459, 0.0f);
                                                                float v7461 = min(v7460, 65408.0f);
                                                                float v7462 = min(v7458, 0.0f);
                                                                float v7463 = max(v7462, v7461);
                                                                float v7464 = asfloat(v7428);
                                                                float v7465 = v7454 * v7464;
                                                                float v7466 = min(65000.0f, v7465);
                                                                float v7467 = max(v7466, 0.0f);
                                                                float v7468 = min(v7467, 65408.0f);
                                                                float v7469 = min(v7465, 0.0f);
                                                                float v7470 = max(v7469, v7468);
                                                                float v7471 = min(65000.0f, v7456);
                                                                float v7472 = max(v7471, 0.0f);
                                                                float v7473 = min(v7472, 65408.0f);
                                                                float v7474 = min(v7456, 0.0f);
                                                                float v7475 = max(v7474, v7473);
#endif
                                                                float v7476 = max(asfloat(0x37800000u), v7470);
                                                                float v7477 = max(v7476, v7463);
                                                                float v7478 = max(v7477, v7475);
                                                                uint v7479 = asuint(v7478);
                                                                uint v7480 = 125845504u + v7479;
                                                                uint v7481 = 2139095040u & v7480;
                                                                float v7482 = asfloat(v7481);
                                                                float v7483 = v7482 + v7470;
                                                                float v7484 = v7482 + v7475;
                                                                uint v7485 = asuint(v7484);
                                                                uint v7486 = v7485 << 18u;
                                                                uint v7487 = v7481 << 4u;
                                                                uint v7488 = v7487 + 268435456u;
                                                                uint v7489 = v7486 | v7488;
                                                                float v7490 = v7482 + v7463;
                                                                uint v7491 = asuint(v7490);
                                                                uint v7492 = v7491 << 9u;
                                                                uint v7493 = v7489 | v7492;
                                                                uint v7494 = v7493 & 4294704128u;
                                                                uint v7495 = asuint(v7483);
                                                                uint v7496 = 510u & v7495;
                                                                uint v7497 = v7494 | v7496;
                                                                uint v7498 = v7497 >> 24u;
                                                                float v7499 = float(v7498);
                                                                float v7500 = asfloat(0x3b808081u) * v7499;
                                                                uint v7501 = asuint(v7500);
                                                                uint v7502 = (v7497 >> 16u) & 0xffu;
                                                                float v7503 = float(v7502);
                                                                float v7504 = asfloat(0x3b808081u) * v7503;
                                                                uint v7505 = asuint(v7504);
                                                                uint v7506 = (v7497 >> 8u) & 0xffu;
                                                                float v7507 = float(v7506);
                                                                float v7508 = asfloat(0x3b808081u) * v7507;
                                                                uint v7509 = asuint(v7508);
                                                                uint v7510 = v7497 & 255u;
                                                                float v7511 = float(v7510);
                                                                float v7512 = asfloat(0x3b808081u) * v7511;
                                                                uint v7513 = asuint(v7512);
                                                                v7516 = v7513;
                                                                v7517 = v7505;
                                                                v7518 = v7509;
                                                                v7519 = 4u;
                                                                v7520 = v7501;
                                                            }
                                                            // block 7515
                                                            uint v7521 = v5751 >> 11u;
                                                            uint v7522 = v7521 & 16u;
                                                            uint v7523 = v7522 | 9u;
                                                            uint v7524 = v6229 ? 5u : 0u;
                                                            uint v7525 = v6233 ? v7523 : v7524;
#if LARP_VEHICLE_PAINT
                                                            bool v7612 = !v7449;
                                                            bool v7713 = v7449; // Bit 3 already failed at block 7127.
#else
                                                            bool v7526 = v6794 || v7245;
                                                            bool v7527 = v7445 ? v7526 : v7245;
                                                            bool v7528 = v6794 || v6234;
                                                            bool v7529 = v7445 ? v7528 : v6234;
                                                            bool v7530 = v6882 ? v7527 : v7529;
                                                            bool v7531 = v6794 || v7273;
                                                            bool v7532 = v7445 ? v7531 : v7273;
                                                            bool v7533 = v6794 || v7274;
                                                            bool v7534 = v7445 ? v7533 : v7274;
                                                            bool v7535 = v6882 ? v7532 : v7534;
                                                            bool v7536 = v7050 ? v7530 : v7535;
                                                            bool v7537 = v6794 || v7250;
                                                            bool v7538 = v7445 ? v7537 : v7250;
                                                            bool v7539 = v6794 || v7235;
                                                            bool v7540 = v7445 ? v7539 : v7235;
                                                            bool v7541 = v6882 ? v7538 : v7540;
                                                            bool v7542 = v6794 || v7276;
                                                            bool v7543 = v7445 ? v7542 : v7276;
                                                            bool v7544 = v6794 || v7277;
                                                            bool v7545 = v7445 ? v7544 : v7277;
                                                            bool v7546 = v6882 ? v7543 : v7545;
                                                            bool v7547 = v7050 ? v7541 : v7546;
                                                            bool v7548 = v7150 ? v7547 : v7536;
                                                            bool v7549 = v6542 || v7245;
                                                            bool v7550 = v6794 || v7549;
                                                            bool v7551 = v7445 ? v7550 : v7549;
                                                            bool v7552 = v6542 || v6234;
                                                            bool v7553 = v6794 || v7552;
                                                            bool v7554 = v7445 ? v7553 : v7552;
                                                            bool v7555 = v6882 ? v7551 : v7554;
                                                            bool v7556 = v6542 || v7246;
                                                            bool v7557 = v6794 || v7556;
                                                            bool v7558 = v7445 ? v7557 : v7556;
                                                            bool v7559 = v6542 || v6540;
                                                            bool v7560 = v6794 || v7559;
                                                            bool v7561 = v7445 ? v7560 : v7559;
                                                            bool v7562 = v6882 ? v7558 : v7561;
                                                            bool v7563 = v7050 ? v7555 : v7562;
                                                            bool v7564 = v6542 || v7250;
                                                            bool v7565 = v6794 || v7564;
                                                            bool v7566 = v7445 ? v7565 : v7564;
                                                            bool v7567 = v6542 || v7235;
                                                            bool v7568 = v6794 || v7567;
                                                            bool v7569 = v7445 ? v7568 : v7567;
                                                            bool v7570 = v6882 ? v7566 : v7569;
                                                            bool v7571 = v6542 || v7251;
                                                            bool v7572 = v6794 || v7571;
                                                            bool v7573 = v7445 ? v7572 : v7571;
                                                            bool v7574 = v6542 || v7253;
                                                            bool v7575 = v6794 || v7574;
                                                            bool v7576 = v7445 ? v7575 : v7574;
                                                            bool v7577 = v6882 ? v7573 : v7576;
                                                            bool v7578 = v7050 ? v7570 : v7577;
                                                            bool v7579 = v7150 ? v7578 : v7563;
                                                            bool v7580 = v7267 ? v7579 : v7548;
                                                            bool v7581 = v7050 ? v7527 : v7532;
                                                            bool v7582 = v7050 ? v7538 : v7543;
                                                            bool v7583 = v7150 ? v7582 : v7581;
                                                            bool v7584 = v7050 ? v7551 : v7558;
                                                            bool v7585 = v7050 ? v7566 : v7573;
                                                            bool v7586 = v7150 ? v7585 : v7584;
                                                            bool v7587 = v7267 ? v7586 : v7583;
                                                            bool v7588 = v7313 ? v7587 : v7580;
                                                            bool v7589 = v6882 ? v7526 : v7528;
                                                            bool v7590 = v6882 ? v7531 : v7533;
                                                            bool v7591 = v7050 ? v7589 : v7590;
                                                            bool v7592 = v6882 ? v7537 : v7539;
                                                            bool v7593 = v6882 ? v7542 : v7544;
                                                            bool v7594 = v7050 ? v7592 : v7593;
                                                            bool v7595 = v7150 ? v7594 : v7591;
                                                            bool v7596 = v6882 ? v7550 : v7553;
                                                            bool v7597 = v6882 ? v7557 : v7560;
                                                            bool v7598 = v7050 ? v7596 : v7597;
                                                            bool v7599 = v6882 ? v7565 : v7568;
                                                            bool v7600 = v6882 ? v7572 : v7575;
                                                            bool v7601 = v7050 ? v7599 : v7600;
                                                            bool v7602 = v7150 ? v7601 : v7598;
                                                            bool v7603 = v7267 ? v7602 : v7595;
                                                            bool v7604 = v7050 ? v7526 : v7531;
                                                            bool v7605 = v7050 ? v7537 : v7542;
                                                            bool v7606 = v7150 ? v7605 : v7604;
                                                            bool v7607 = v7050 ? v7550 : v7557;
                                                            bool v7608 = v7050 ? v7565 : v7572;
                                                            bool v7609 = v7150 ? v7608 : v7607;
                                                            bool v7610 = v7267 ? v7609 : v7606;
                                                            bool v7611 = v7313 ? v7610 : v7603;
                                                            bool v7612 = v7448 ? v7611 : v7588;
                                                            bool v7613 = v6234 ? false : v6049;
                                                            bool v7614 = v6358 ? false : v7613;
                                                            bool v7615 = v6794 ? false : v7614;
                                                            bool v7616 = v7445 ? v7615 : v7614;
                                                            bool v7617 = v6794 ? false : v7613;
                                                            bool v7618 = v7445 ? v7617 : v7613;
                                                            bool v7619 = v6882 ? v7616 : v7618;
                                                            bool v7620 = v6362 ? v7613 : v6049;
                                                            bool v7621 = v6358 ? false : v7620;
                                                            bool v7622 = v6546 ? v7614 : v7621;
                                                            bool v7623 = v6794 ? false : v7622;
                                                            bool v7624 = v7445 ? v7623 : v7622;
                                                            bool v7625 = v6364 ? v7613 : v7620;
                                                            bool v7626 = v6546 ? v7613 : v7625;
                                                            bool v7627 = v6794 ? false : v7626;
                                                            bool v7628 = v7445 ? v7627 : v7626;
                                                            bool v7629 = v6882 ? v7624 : v7628;
                                                            bool v7630 = v7050 ? v7619 : v7629;
                                                            bool v7631 = v6235 ? false : v7613;
                                                            bool v7632 = v6358 ? false : v7631;
                                                            bool v7633 = v6794 ? false : v7632;
                                                            bool v7634 = v7445 ? v7633 : v7632;
                                                            bool v7635 = v6794 ? false : v7631;
                                                            bool v7636 = v7445 ? v7635 : v7631;
                                                            bool v7637 = v6882 ? v7634 : v7636;
                                                            bool v7638 = v6235 ? false : v6049;
                                                            bool v7639 = v6358 ? false : v7638;
                                                            bool v7640 = v6546 ? v7632 : v7639;
                                                            bool v7641 = v6794 ? false : v7640;
                                                            bool v7642 = v7445 ? v7641 : v7640;
                                                            bool v7643 = v6364 ? v7631 : v7638;
                                                            bool v7644 = v6546 ? v7631 : v7643;
                                                            bool v7645 = v6794 ? false : v7644;
                                                            bool v7646 = v7445 ? v7645 : v7644;
                                                            bool v7647 = v6882 ? v7642 : v7646;
                                                            bool v7648 = v7050 ? v7637 : v7647;
                                                            bool v7649 = v7150 ? v7648 : v7630;
                                                            bool v7650 = v6542 ? false : v7614;
                                                            bool v7651 = v6794 ? false : v7650;
                                                            bool v7652 = v7445 ? v7651 : v7650;
                                                            bool v7653 = v6542 ? false : v7613;
                                                            bool v7654 = v6794 ? false : v7653;
                                                            bool v7655 = v7445 ? v7654 : v7653;
                                                            bool v7656 = v6882 ? v7652 : v7655;
                                                            bool v7657 = v6542 ? false : v7621;
                                                            bool v7658 = v6794 ? false : v7657;
                                                            bool v7659 = v7445 ? v7658 : v7657;
                                                            bool v7660 = v6542 ? false : v7625;
                                                            bool v7661 = v6794 ? false : v7660;
                                                            bool v7662 = v7445 ? v7661 : v7660;
                                                            bool v7663 = v6882 ? v7659 : v7662;
                                                            bool v7664 = v7050 ? v7656 : v7663;
                                                            bool v7665 = v6542 ? false : v7632;
                                                            bool v7666 = v6794 ? false : v7665;
                                                            bool v7667 = v7445 ? v7666 : v7665;
                                                            bool v7668 = v6542 ? false : v7631;
                                                            bool v7669 = v6794 ? false : v7668;
                                                            bool v7670 = v7445 ? v7669 : v7668;
                                                            bool v7671 = v6882 ? v7667 : v7670;
                                                            bool v7672 = v6542 ? false : v7639;
                                                            bool v7673 = v6794 ? false : v7672;
                                                            bool v7674 = v7445 ? v7673 : v7672;
                                                            bool v7675 = v6542 ? false : v7643;
                                                            bool v7676 = v6794 ? false : v7675;
                                                            bool v7677 = v7445 ? v7676 : v7675;
                                                            bool v7678 = v6882 ? v7674 : v7677;
                                                            bool v7679 = v7050 ? v7671 : v7678;
                                                            bool v7680 = v7150 ? v7679 : v7664;
                                                            bool v7681 = v7267 ? v7680 : v7649;
                                                            bool v7682 = v7050 ? v7616 : v7624;
                                                            bool v7683 = v7050 ? v7634 : v7642;
                                                            bool v7684 = v7150 ? v7683 : v7682;
                                                            bool v7685 = v7050 ? v7652 : v7659;
                                                            bool v7686 = v7050 ? v7667 : v7674;
                                                            bool v7687 = v7150 ? v7686 : v7685;
                                                            bool v7688 = v7267 ? v7687 : v7684;
                                                            bool v7689 = v7313 ? v7688 : v7681;
                                                            bool v7690 = v6882 ? v7615 : v7617;
                                                            bool v7691 = v6882 ? v7623 : v7627;
                                                            bool v7692 = v7050 ? v7690 : v7691;
                                                            bool v7693 = v6882 ? v7633 : v7635;
                                                            bool v7694 = v6882 ? v7641 : v7645;
                                                            bool v7695 = v7050 ? v7693 : v7694;
                                                            bool v7696 = v7150 ? v7695 : v7692;
                                                            bool v7697 = v6882 ? v7651 : v7654;
                                                            bool v7698 = v6882 ? v7658 : v7661;
                                                            bool v7699 = v7050 ? v7697 : v7698;
                                                            bool v7700 = v6882 ? v7666 : v7669;
                                                            bool v7701 = v6882 ? v7673 : v7676;
                                                            bool v7702 = v7050 ? v7700 : v7701;
                                                            bool v7703 = v7150 ? v7702 : v7699;
                                                            bool v7704 = v7267 ? v7703 : v7696;
                                                            bool v7705 = v7050 ? v7615 : v7623;
                                                            bool v7706 = v7050 ? v7633 : v7641;
                                                            bool v7707 = v7150 ? v7706 : v7705;
                                                            bool v7708 = v7050 ? v7651 : v7658;
                                                            bool v7709 = v7050 ? v7666 : v7673;
                                                            bool v7710 = v7150 ? v7709 : v7708;
                                                            bool v7711 = v7267 ? v7710 : v7707;
                                                            bool v7712 = v7313 ? v7711 : v7704;
                                                            bool v7713 = v7448 ? v7712 : v7689;
#endif
                                                            uint v7714 = 262144u & v5751;
                                                            bool v7715 = 0u == v7714;
                                                            bool v7716 = v7715 && v7713;
                                                            uint v7717 = v7716 ? v7525 : 28u;
                                                            uint v7718 = v7612 ? v7519 : v7717;
                                                            uint v7719 = v7612 ? v7516 : 0u;
                                                            uint v7720 = v7612 ? v7518 : 0u;
                                                            uint v7721 = v7612 ? v7517 : 0u;
                                                            uint v7722 = v7612 ? v7520 : 0u;
                                                            v7725 = v7719;
                                                            v7726 = v7721;
                                                            v7727 = v7720;
                                                            v7728 = v7718;
                                                            v7729 = v7722;
                                                        }
                                                        // block 7724
                                                        v7735 = v7726;
                                                        v7736 = v7727;
                                                        v7737 = v7728;
                                                        v7738 = v7725;
                                                        v7739 = v7729;
                                                    }
                                                }
                                            }
                                            // block 7734
                                            v7742 = v7739;
                                            v7743 = v7735;
                                            v7744 = v7736;
                                            v7745 = v7737;
                                            v7746 = v7738;
                                        }
                                        // block 7741
                                        v7749 = v7742;
                                        v7750 = v7743;
                                        v7751 = v7744;
                                        v7752 = v7121;
                                        v7753 = v7745;
                                        v7754 = v7746;
                                    }
                                    // block 7748
                                    v7758 = v7749;
                                    v7759 = v7750;
                                    v7760 = v7752;
                                    v7761 = v7754;
                                    v7762 = v7753;
                                    v7763 = v7751;
                                }
                            }
                            // block 7757
                            v7769 = v7758;
                            v7770 = v7759;
                            v7771 = v7761;
                            v7772 = v7760;
                            v7773 = v7762;
                            v7774 = v7763;
                        }
                    }
                }
                // block 7768
                v7778 = v7770;
                v7779 = v7774;
                v7780 = v7771;
                v7781 = v7772;
                v7782 = v7773;
                v7783 = v7769;
            }
        }
        // block 7777
        v7786 = v7783;
        v7787 = v7778;
        v7788 = v7780;
        v7789 = v7781;
        v7790 = v7782;
        v7791 = v7779;
    }
    // block 7785
    bool v7792 = 0u != v5997;
    bool v7793 = v7792 && v6234;
    if (v7793)
    {
        // block 7795
        float v7796 = 1.0f - v5714;
        float v7797 = asfloat(0x3b808081u) * v7796;
        float v7798 = mad(v5922, 2.0f, -1.0f);
        float v7799 = v7797 * v7798;
        float v7800 = 1.0f - v5715;
        float v7801 = asfloat(0x3b808081u) * v7800;
        float v7802 = v7801 * v7798;
        float v7803 = mad(v5849, v5715, v7802);
        float v7804 = 1.0f - v5722;
        float v7805 = asfloat(0x3b808081u) * v7804;
        float v7806 = v7805 * v7798;
        float v7807 = mad(v5848, v5722, v7806);
        float v7808 = mad(v5826, v5714, v7799);
        float v7809 = saturate(v7808);
        float v7810 = mad(v5714, v5847, v7799);
        float v7811 = saturate(v7810);
        float v7812 = saturate(v7807);
        float v7813 = mad(v5722, v5845, v7806);
        float v7814 = saturate(v7813);
        float v7815 = saturate(v7803);
        float v7816 = mad(v5715, v5843, v7802);
        float v7817 = saturate(v7816);
        v7819 = v7817;
        v7820 = v7814;
        v7821 = v7811;
        v7822 = v7809;
        v7823 = v7812;
        v7824 = v7815;
    }
    else
    {
        // block 7794
        v7819 = v5843;
        v7820 = v5845;
        v7821 = v5847;
        v7822 = v5826;
        v7823 = v5848;
        v7824 = v5849;
    }
    // block 7818
    uint v7825 = 1804u + v5756;
    uint4 v7826 = uint4(T15.Load(v7825), 0u, 0u, 0u);
    uint v7827 = v7826.x;
    float v7828 = max(asfloat(0x3e31ceafu), v5893);
    float v7829 = asfloat(0x40384a12u) * v7828;
    float v7830 = v5818 * v7829;
    float v7831 = v5928 - v5913;
    float v7832 = v5932 - v5910;
    float v7833 = v5900 * 0.5f;
    precise float v7834 = v7831 + v7833;
    bool v7835 = v5906 == 0.0f;
    float v7836 = 1.0f / v7830;
    float v7837 = v5906 * v7836;
    float v7838 = v7835 ? 0.0f : v7837;
    float v7839 = v5901 * 0.5f;
    precise float v7840 = v7832 + v7839;
    uint v7841 = v7827 & 2097152u;
    bool v7842 = v7841 == 0u;
    float v7843 = float(v7790);
    if (v7842)
    {
        // block 7873
        v7875 = v7843;
    }
    else
    {
        // block 7844
        uint v7845 = v297 << 5u;
        uint v7846 = v7845 | 24u;
        uint v7847 = v9 >> 16u;
        uint v7848 = v7847 & 12u;
        uint v7849 = v7846 + v7848;
        uint4 v7850 = uint4(T6.Load(v7849), 0u, 0u, 0u);
        uint v7851 = v7850.x;
        uint v7852 = v7851 & 131072u;
        bool v7853 = v7852 == 0u;
        if (v7853)
        {
            // block 7866
            v7868 = 0u;
        }
        else
        {
            // block 7854
            uint v7863 = paintControl.x;
            uint v7864 = v7863 << 4u;
            uint v7865 = 128u & v7864;
            v7868 = v7865;
        }
        // block 7867
        uint v7869 = uint(v7843);
        uint v7870 = v7869 & 127u;
        uint v7871 = v7870 | v7868;
        float v7872 = float(v7871);
        v7875 = v7872;
    }
    // Pack all six targets, preserving the motion vector in RT4.
    // block 7874
    bool v7876 = 0u == v7790;
    bool v7877 = 0u != v5751;
    bool v7878 = v7877 && v7876;
    uint v7879 = v7878 ? 1056964608u : v7789;
    float v7880 = abs(v7838);
    float v7881 = sqrt(v7880);
    uint v7882 = asuint(v7881);
    uint v7883 = 2147483647u & v7882;
    uint v7884 = asuint(v7838);
    uint v7885 = 2147483648u & v7884;
    uint v7886 = v7885 | v7883;
    float v7887 = asfloat(v7886);
    o.rt0.x = v7819;
    o.rt0.y = v7820;
    o.rt0.z = v7821;
    float v7888 = asfloat(0x3b808081u) * v7875;
    o.rt0.w = v7888;
    float v7889 = 1.0f - v6104;
    o.rt1.x = v7889;
    float v7890 = asfloat(0x3b808081u) * v6193;
    o.rt1.y = v7890;
    float v7891 = asfloat(0x3b808081u) * v6189;
    o.rt1.z = v7891;
    float v7892 = asfloat(0x3b808081u) * v6197;
    o.rt1.w = v7892;
    float v7893 = 1.0f - v7824;
    float v7894 = sqrt(v7893);
    float v7895 = 1.0f - v7894;
    float v7896 = sqrt(v7895);
    o.rt2.x = v7896;
    float v7897 = 1.0f - v7823;
    float v7898 = sqrt(v7897);
    float v7899 = 1.0f - v7898;
    float v7900 = sqrt(v7899);
    o.rt2.y = v7900;
    float v7901 = 1.0f - v7822;
    float v7902 = sqrt(v7901);
    float v7903 = 1.0f - v7902;
    float v7904 = sqrt(v7903);
    o.rt2.z = v7904;
    float v7905 = asfloat(v7879);
    o.rt2.w = v7905;
    float v7906 = mad(v7887, 0.5f, 0.5f);
    float v7907 = saturate(v7906);
    float v7908 = mad(v5922, asfloat(0x3c008081u), asfloat(0xbb808081u));
    float v7909 = v7907 + v7908;
    float v7910 = saturate(v7909);
    o.rt3.x = v7910;
    float v7911 = saturate(v7908);
    o.rt3.y = v7911;
    uint v7912 = v16 & 255u;
    float v7913 = float(v7912);
    float v7914 = asfloat(0x3b808081u) * v7913;
    o.rt3.z = v7914;
    uint v7915 = (v16 >> 8u) & 0xffu;
    float v7916 = float(v7915);
    float v7917 = asfloat(0x3b808081u) * v7916;
    o.rt3.w = v7917;
    o.rt4.x = v7834;
    o.rt4.y = v7840;
    float v7918 = asfloat(v7788);
    o.rt5.x = v7918;
    float v7919 = asfloat(v7791);
    o.rt5.y = v7919;
    float v7920 = asfloat(v7787);
    o.rt5.z = v7920;
    float v7921 = asfloat(v7786);
    o.rt5.w = v7921;
    return o;
}
