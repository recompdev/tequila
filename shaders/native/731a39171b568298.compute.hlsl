// 731a39171b568298. Composite the two filtered layers and a distorted
// half-resolution image. Four groups follow a 16x16 tile in a U pattern.
// Each Wave32 covers four rows of an 8x8 quadrant. The two waves do
// independent work, including one half-resolution write per 2x2 block.
// mad(a, b, -0) keeps DXC from reassociating a separately rounded product.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 731a39171b568298.compute.dxil shaders/native/731a39171b568298.compute.hlsl

#ifndef LARP_PC_731A_READS
#define LARP_PC_731A_READS 1
#endif
#ifndef LARP_PC_731A_NOISE
#define LARP_PC_731A_NOISE 1
#endif
#ifndef LARP_PC_731A_DEPTH
#define LARP_PC_731A_DEPTH 1
#endif
#ifndef LARP_PC_731A_CONSTANTS
#define LARP_PC_731A_CONSTANTS 1
#endif
#ifndef LARP_PC_731A_SPLIT
#define LARP_PC_731A_SPLIT 1
#endif
#ifndef LARP_PC_731A_AZIMUTH
#define LARP_PC_731A_AZIMUTH 1
#endif

cbuffer UserData : register(b0) { uint4 ud[2]; }
cbuffer Distortion : register(b128, space1) { float4 layer[13]; uint2 grid; }
cbuffer Frame : register(b129, space1) { float4 frame[4096]; }
cbuffer Camera : register(b130, space1) { float4 view[4096]; }

ByteAddressBuffer scene  : register(t128, space1);
ByteAddressBuffer screen : register(t129, space1);
ByteAddressBuffer tables : register(t252, space1);
Texture2D<float4> halfColor   : register(t0, space2);
Texture2D<float4> noise       : register(t1, space2);
Texture2D<float4> depthRange  : register(t2, space2);
Buffer<float4>    jitter      : register(t3, space2);
Texture2D<float4> depth       : register(t4, space2);
Texture2D<uint4>  mask        : register(t5, space2);
Buffer<float4>    tiles       : register(t6, space2);
Texture2D<float4> weights     : register(t7, space2);
Texture2D<float4> middle      : register(t8, space2);
Texture2D<float4> coverage    : register(t9, space2);
Texture2D<float4> nearDepth   : register(t10, space2);
Texture2D<float4> farColor    : register(t11, space2);
RWTexture2D<float4> color     : register(u0, space2);
RWTexture2D<float4> motion    : register(u1, space2);
SamplerState linearClamp : register(s0);
SamplerState linearWrap  : register(s1);
SamplerState pointClamp  : register(s2);

// The legacy reciprocal maps either infinity to +inf. A zero numerator
// contributes zero even when both endpoints are equal.
float ramp(float x, float span)
{
    float inv = rcp(span);
    return saturate(select(x == 0, 0.0, x * select(isinf(inv), asfloat(0x7f800000u), inv)));
}

// The translation uses the first three lanes of each quad for both
// gradients. Keep the reads in the same control flow as the texture taps.
float2 noiseTap(float2 uv)
{
    float2 origin = QuadReadLaneAt(uv, 0);
    return noise.SampleGrad(linearWrap, uv, QuadReadLaneAt(uv, 1) - origin, QuadReadLaneAt(uv, 2) - origin).xy;
}

static const float PI = 3.1415927f;
static const float TURNS = 0.15915494f;

// Keep the translated atan and acos polynomials in turns. The pole
// override applies per lane, so no wave-wide branch is needed.
float azimuth(float x, float y)
{
    float ratio = y == 0 ? 0 : y * rcp(x);
    float a = abs(ratio);
    bool steep = !(a <= 1);
    float t = steep ? rcp(a) : a;
    float t2 = t * t;
    float p = mad(t2, 0.0208351f, -0.085133001f);
    p = mad(p, t2, 0.180141f);
    p = mad(p, t2, -0.3302995f);
    p = mad(p, t2, 0.99986601f);
    float angle = select(steep, mad(-t, p, 1.5707964f), t * p);
    if (!(ratio >= 0)) angle = -angle;
#if LARP_PC_731A_AZIMUTH
    // Choose the signed half-turn before adding it. Use the same sign
    // for the pole override. Unordered y keeps the original NaN result.
    bool south = y < 0;
    angle = select(x < 0, angle + select(south, -PI, PI), angle);
    return select(and(x == 0, or(south, y >= 0)), select(south, -0.25f, 0.25f), angle * TURNS);
#else
    angle = select(x < 0 && y >= 0, angle + PI, angle);
    angle = select(x < 0 && y < 0, angle - PI, angle);
    float turns = select(x == 0 && y < 0, -0.25, angle * TURNS);
    return select(x == 0 && y >= 0, 0.25, turns);
#endif
}

float2 sphericalUV(float2 uv, float2 fov)
{
#if !LARP_PC_731A_CONSTANTS
    fov = frame[26].xy;
#endif
    float2 xy = fov * mad(uv, float2(2, -2), float2(-1, 1));
    float3 v = mad(view[9].xyz, xy.y, view[8].xyz * xy.x) - view[10].xyz;
    float len2 = mad(v.z, v.z, mad(v.x, v.x, v.y * v.y));
    v *= rsqrt(max(len2, asfloat(0x00800000)));
    float z = abs(v.z);
    float s = sqrt(1 - z);
    float p = mad(z, -0.018729299f, 0.074261002f);
    p = mad(z, p, -0.21211439f);
    p = mad(z, p, 1.5707288f);
    float polar = select(v.z >= 0, s * p, mad(-s, p, PI));
    return float2(azimuth(v.x, v.y), polar * TURNS);
}

float2 noisePair(float2 uv, uint index)
{
    float4 a = layer[index];
    float2 first = noiseTap(mad(a.xy, uv, a.zw));
    float4 b = layer[index + 1];
    float2 second = noiseTap(mad(b.xy, uv, b.zw));
    return (first - 1) + second;
}

float max3(float3 v) { return max(max(v.x, v.y), v.z); }

float distort(uint2 pixel, float4 size, float2 fov, float z, uint bias, float4 taps, inout float2 uv, inout float blend)
{
    float4 gated = float4(layer[0] < z) * taps;
    float4 lo = float4(layer[1].x, layer[4].x, layer[7].x, layer[10].x);
    float4 hi = float4(layer[1].y, layer[4].y, layer[7].y, layer[10].y);
    float4 k = mad(gated, hi - lo, lo);
#if LARP_PC_731A_CONSTANTS
    float4 response = layer[12];
    float3 strength = mad(k.w, response.xyz - k.xyz, k.xyz);
#else
    float3 strength = mad(k.w, layer[12].xyz - k.xyz, k.xyz);
#endif
    float2 a = layer[1].zw * strength.x;
    float2 b = layer[4].zw * strength.y;
    float2 c = layer[7].zw * strength.z;
    float magnitude = max(max3(abs(float3(a.x, b.x, c.x))), max3(abs(float3(a.y, b.y, c.y))));
    float2 offset = 0;
#if LARP_PC_731A_NOISE
    // Only positive fade consumes offset. Vote across the visible lanes
    // before the original magnitude test, so every gradient keeps its
    // original quad sources even if a neighbour has zero fade.
    float fade = ramp(magnitude - frame[182].x, frame[182].y - frame[182].x);
    [branch]
    if (and(WaveActiveAnyTrue(fade > 0), magnitude > 1e-5f))
#else
    if (magnitude > 1e-5f)
#endif
    {
        float2 pos = sphericalUV(uv, fov);
        // The first pair is a product, the next two accumulate with FMad.
        offset = -0.0;
        // Fixed CBV indices let each scale die after its pair.
        [unroll]
        for (uint i = 0; i < 3; ++i)
        {
            float2 scale = i == 0 ? a : (i == 1 ? b : c);
            float2 pair = noisePair(pos, 3 * i + 2);
            offset = mad(pair, scale, offset);
        }
    }

#if !LARP_PC_731A_NOISE
    float fade = ramp(magnitude - frame[182].x, frame[182].y - frame[182].x);
#endif
    if (fade > 0)
    {
        uv += offset;
        float4 old = motion[pixel];
        float motionScale = scene.Load<float>(1556 + bias);
        float2 delta = mad(size.xy, mad(size.zw, old.xy, -offset), -old.xy);
#if LARP_PC_731A_CONSTANTS
        float scale = motionScale * mad(response.w, fade, -0.0);
#else
        float scale = motionScale * mad(layer[12].w, fade, -0.0);
#endif
        motion[pixel] = float4(mad(scale, delta, old.xy), old.zw);
        float3 w = layer[11].xyz;
        blend = max(blend, saturate(mad(strength.z, w.z, mad(w.x, strength.x, w.y * strength.y))));
    }
    return fade;
}

float maxDepth(float2 uv)
{
    float4 d = depthRange.GatherRed(pointClamp, uv);
    return max(max3(d.xyz), d.w);
}

// Five-tap bicubic reconstruction. Preserve the separate rounding of
// each weight and the FMad order in the normalization sum.
float3 reconstruct(float2 uv, float2 size)
{
    float2 base = floor(mad(size, uv, -0.5));
    float2 center = base + 0.5;
    float2 f = mad(size, uv, -center);
    float2 f2 = f * f;
    float2 diff = mad(f, f, -f);
    float2 left = mad(f, f, mad(mad(f, f2, f), -0.5, -0.0));
    float2 mid = mad(-0.5 * f, diff, 1.0) - left;
    float2 right = (0.5 * f) * diff;
    float2 w = 1.0 + mad(1.5, f2 * f, mad(-2.5, f2, -0.0));
    float2 inv = rcp(size);
    float2 p = inv * mad(mad(-1, w, mid), rcp(mid), center);
    float2 l = inv * (base - 0.5);
    float2 r = inv * (base + 2.5);
    float3 sum = halfColor.SampleLevel(linearClamp, float2(p.x, l.y), 0).rgb * (mid.x * left.y);
    sum = mad(halfColor.SampleLevel(linearClamp, float2(l.x, p.y), 0).rgb, mid.y * left.x, sum);
    sum = mad(halfColor.SampleLevel(linearClamp, p, 0).rgb, mid.x * mid.y, sum);
    sum = mad(halfColor.SampleLevel(linearClamp, float2(r.x, p.y), 0).rgb, mid.y * right.x, sum);
    sum = mad(halfColor.SampleLevel(linearClamp, float2(p.x, r.y), 0).rgb, mid.x * right.y, sum);
    float norm = mad(mid.x, left.y, mid.y * left.x);
    norm = mad(mid.x, mid.y, norm);
    norm = mad(mid.y, right.x, norm);
    norm = mad(mid.x, right.y, norm);
    return max(0, select(sum == 0, 0, sum * rcp(norm)));
}

uint packRGB9E5(float3 rgb)
{
    rgb = min(max(rgb, 0), 65408);
    float peak = max(1.52587890625e-5f, max3(rgb));
    // Round all mantissas against the same power of two.
    uint bias = (asuint(peak) + 0x7804000u) & 0x7f800000u;
    uint3 mantissa = asuint(asfloat(bias) + rgb);
    return ((bias << 4) + 0x10000000u) | (mantissa.z << 18) | (mantissa.y << 9) | (mantissa.x & 511);
}

float3 composite(float3 base, float3 mid, float3 farLayer, float a, float b)
{
    float3 first = mad(a, mid - base, base);
    return mad(b, farLayer - first, first);
}

bool packedOutput()
{
    return (asuint(frame[150].w) & 32) != 0;
}

// Table 1 entries 13 and 10 hold the packed and float output views.
uint halfOutput(uint outputTable, bool packed)
{
    return tables.Load(((outputTable >> 5) << 2) + (packed ? 52 : 40));
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint dispatch = group.x + ud[1].z;
#if LARP_PC_731A_CONSTANTS || LARP_PC_731A_READS
    uint outputTable = ud[1].y;
#endif
    uint tile = asuint(tiles[min(grid.x * grid.y + (dispatch >> 2), 134217727u)].x);
    uint sceneBias = (ud[1].w & 3) << 2;
    uint screenBias = ud[1].w & 12;
    uint2 limit = scene.Load2(900 + sceneBias) - 1;
    uint slice = scene.Load(1520 + sceneBias) & 7;
    float4 size = screen.Load<float4>(68 + screenBias);

#if LARP_PC_731A_READS
    // Every quadrant writes the half-resolution output. Fetch its uniform
    // descriptor alongside the scene reads, before the per-pixel work.
    bool packed = packedOutput();
    uint descriptor = halfOutput(outputTable, packed);
#endif

    // U traversal places quadrants 1 and 2 on the right (bit 0 XOR bit 1).
    uint quadrantX = ((dispatch << 3) ^ (dispatch << 2)) & 8;
    // The two waves own disjoint rows. The original LDS atomic just
    // assigned them in arrival order and did not communicate pixel data.
    uint2 pixel = uint2((tile & 65535) * 2, (tile >> 16) * 2)
                + uint2(quadrantX, (dispatch << 2) & 8)
                + uint2(lane & 7, lane >> 3);

    float blend = coverage.Load(int3(pixel, 0)).x;
    uint bits = mask.Load(int3(min(limit, uint2(pixel.x, pixel.y >> 4)), 0)).x;
    bool visible = (bits & (1u << (pixel.y & 15))) == 0;
    float2 uv = size.zw * (float2(pixel) + 0.5);
    float fade = 0;

    // Eight 128x128 slices, two jitter bytes per pixel.
    uint index = (slice << 14) | ((pixel.y & 127) << 7) | (pixel.x & 127);
    uint seed = asuint(jitter[index].x);

    // Consecutive four-lane quads fit in one eight-pixel row, so UV.y
    // is identical across the quad. Read X before masking any lanes.
    float originX = QuadReadLaneAt(uv.x, 0);
    float2 dx = float2(QuadReadLaneAt(uv.x, 1) - originX, 0);
    float2 dy = float2(QuadReadLaneAt(uv.x, 2) - originX, 0);
    float z = 0;
    if (visible)
    {
        float4 taps = weights.SampleGrad(linearClamp, uv, dx, dy);
        if (frame[26].z != 0)
            z = frame[26].z * rcp(mad(-1, depth.Load(int3(pixel, 0)).x, frame[26].w + 1));
        fade = distort(pixel, size, frame[26].xy, z, sceneBias, taps, uv, blend);
    }

    // Keep the seed packed through distortion. (byte + 0.5) / 256 - 0.5
    // is exactly (byte - 127.5) / 256 for every byte.
    float2 rnd = mad(1.0 / 256, float2(seed & 255, (seed >> 8) & 255), -127.5 / 256);
    float2 tap = mad(frame[156].w, size.zw * rnd, uv);
    float3 farLayer = farColor.SampleLevel(linearClamp, tap, 0).rgb;
    float4 old = color[pixel];
    float3 mid = middle.SampleLevel(linearClamp, tap, 0).rgb;
#if LARP_PC_731A_DEPTH
    // The depth multiplier is saturated. Exact zero coverage stays zero
    // for every possible tap, including a NaN mapped to zero by saturate.
    // Check the bits so a nonzero subnormal cannot take this shortcut.
    [branch]
    if (and(visible, (asuint(blend) & 0x7fffffffu) != 0))
#else
    if (visible)
#endif
    {
        float2 proj = screen.Load<float2>(8 + screenBias);
        float nearZ = nearDepth.SampleLevel(linearClamp, uv, 0).x;
        float2 p = tap - size.zw;
        float2 q = mad(4, size.zw, p);
        float d = 0;
        [unroll]
        for (uint corner = 0; corner < 4; ++corner)
        {
            float2 coord = float2((corner & 1) ? q.x : p.x, (corner & 2) ? q.y : p.y);
            d = max(d, maxDepth(coord));
        }
        float delta = mad(proj.x, rcp(mad(-1, d, proj.y + 1)), -nearZ);
        blend *= saturate(0.5 * min(z - nearZ, delta));
    }

    float split = frame[178].z;
    float a = ramp(blend, split);
#if LARP_PC_731A_SPLIT
    // The next float above 1 is 1 + 2^-23. A negative span here can
    // never overflow its reciprocal, and 1 - 1 gives positive zero.
    float upper = blend - split;
    float b = saturate(select(upper == 0, 0.0f, upper * rcp(1 - split)));
#else
    float b = ramp(blend - split, 1 - split);
#endif
    float3 full = composite(old.rgb, mid, farLayer, a, b);
    float3 filtered = 0;
    if (fade > 0)
    {
        filtered = reconstruct(uv, mad(0.5, size.xy, -0.0));
        full = mad(mad(full - filtered, blend, filtered - full), fade, full);
    }
    color[pixel] = float4(full, old.w);

    // Tile and quadrant origins are even. Bits 0 and 3 are local X/Y parity.
    if ((lane & 9) == 0)
    {
        uint2 dst = pixel >> 1;
#if !LARP_PC_731A_READS
        bool packed = packedOutput();
#if !LARP_PC_731A_CONSTANTS
        uint outputTable = ud[1].y;
#endif
        uint descriptor = halfOutput(outputTable, packed);
#endif
        float3 low = composite(halfColor.Load(int3(dst, 0)).rgb, mid, farLayer, a, b);
        low = select(fade > 0, mad(filtered - low, fade, low), low);
        RWTexture2D<float4> output = ResourceDescriptorHeap[min(descriptor & 0x0fffffffu, 999999u)];
        output[dst] = packed ? float4(asfloat(packRGB9E5(low)), 0, 0, 0) : float4(low, 0);
    }
}
