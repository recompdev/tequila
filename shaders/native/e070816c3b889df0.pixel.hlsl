// e070816c3b889df0, pixel. The diffuse light of skin, gathered under its surface: four or eight places around the pixel on a spiral, weighted by
// how far light of each colour gets through this kind of skin, and then the colour of the skin itself. The tiles it is
// drawn for hold other surfaces too, which only take their colour.
//
// Against the title's program: the kind of surface comes out of a table and not out of 26 questions in a row, what the
// kinds share is worked out once, the places in the view heap and the mip are looked up before the loop, two places are
// read at a time, and two depths and all that hung on them are not read: they only ever told whether a number is above
// nought that cannot be otherwise. The sums keep their order; one word of the half precision target in some hundred
// thousand is a single step off.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo e070816c3b889df0.pixel.dxil shaders/native/e070816c3b889df0.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo e070816c3b889df0.quad-mask-pixel.dxil shaders/native/e070816c3b889df0.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 47182f215c60d550
#else
// BINDS: 9265f9064bef37ab
#endif
#include "words.hlsli"

cbuffer CB0 : register(b0, space0) {
#ifdef QUAD_MASK
    uint4 root[5];
#else
    uint4 root[4];
#endif
}
cbuffer CB128 : register(b128, space1) { uint4 gather[3]; }
cbuffer CB129 : register(b129, space1) { float4 tuning[5]; }
SamplerState samp0 : register(s0, space0);
ByteAddressBuffer frame : register(t128, space1);
ByteAddressBuffer camera : register(t129, space1);
ByteAddressBuffer weather : register(t130, space1);
ByteAddressBuffer views : register(t252, space1);
#ifdef QUAD_MASK
#define T(n, q) register(t##q, space2)
#else
#define T(n, q) register(t##n, space2)
#endif
ByteAddressBuffer profiles : register(t0, space2);
#ifdef QUAD_MASK
ByteAddressBuffer exposure : register(t1, space2);
#else
ByteAddressBuffer exposure : register(t131, space1);
#endif
Texture2D<float4> colours : T(1, 2);        // colour, kind of surface
Texture2D<uint4> lit : T(2, 3);             // one bit for each pixel of four by four
Texture2D<uint4> marks : T(3, 4);           // one bit for each pixel of a column of sixteen
Texture2D<float4> specular : T(5, 6);
Texture2D<float4> normals : T(6, 7);
Texture2D<float4> depths : T(7, 8);
Texture2D<float4> masks : T(8, 9);
Texture2DArray<float4> blueNoise : T(9, 10);
Texture2D<float4> extras : T(10, 11);
Texture2D<uint4> light : T(12, 13);
Buffer<float4> holes : T(13, 14);

// What each kind of surface is made of, by the low five bits of the colour's alpha.
static const uint kinds[32] = {
    0u, 1u, 4u, 2u, 64u, 16u, 128u, 8u, 4096u, 512u, 16384u, 32768u, 0x18000u, 5u, 32769u, 0x18001u,
    3u, 4097u, 12u, 44u, 10u, 1058u, 1570u, 576u, 32832u, 33280u, 0x21000u, 0x21010u, 0x40000u, 8224u, 0u, 0u
};

struct Input { float4 pos : SV_Position; };
struct Output { float4 rt0 : SV_Target0; };

// The title's product: nought times anything is nought.
float guarded(float x, float y)
{
    precise float p = x * y;
    return x == 0.0f ? 0.0f : p;
}

float over(float x)
{
    precise float r = 1.0f / x;
    return r;
}

float finite(float x) { return asfloat(isinf(x) ? 0x7fffffffu & asuint(x) : asuint(x)); }
float below1(float x) { return x >= 1.0f ? 0.99999994f : x; }
float dotRow(float3 row, float2 p) { return mad(row.x, p.x, mad(row.y, p.y, row.z)); }
float grey(float3 c) { return mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)); }

float gradient(float frameNumber, float2 p)
{
    float x = frac(mad(0.06711056f, mad(5.588238f, frameNumber, p.x), 0.00583715f * mad(5.588238f, frameNumber, p.y)));
    return below1(frac(52.982918f * below1(x)));
}

float fiveToLinear(float x)
{
    return 0.04045f < 0.032258064f * x ? exp2(2.4f * log2(mad(x, 0.030576365f, 0.052132703f))) : 0.002496754f * x;
}

// The mean of nine pixels around, for kinds 21, 22 and 29, whose colour may change from pixel to pixel.
float3 blurred(float3 colour, uint2 at, float2 reach, float2 last, uint number)
{
    uint seed = number * 0x19660du + 0x3c6ef35fu;
    uint a = 0x3c6ef35fu + ((seed + uint(8.0f * blueNoise.Load(int4(at & 63u, 0, 0)).x)) * 0x19660du);
    uint b = seed + a * 0x19660du;
    b = (b >> 16u) ^ b;
    uint c = ((a >> 16u) ^ a) + b * 0x19660du;
    uint d = c * 0x19660du + b;
    d = (d >> 16u) ^ d;
    float turn = 1.5258789e-05f * float((c & 65535u) ^ (c >> 16u));
    float3 sum = colour;
    for (uint i = 1u; i != 9u; i += 4u) {
        uint4 n = i + uint4(0u, 1u, 2u, 3u);
        float4 x = frac(mad(0.11111111f, 0.5f + float4(n), turn));
        x = mad(mad(select(x >= 1.0f, 0.99999994f, x), 2.0f, -1.0f), reach.x, float(at.x));
        float4 y = mad(mad(4.656613e-10f, float4(reversebits(n) ^ d), -1.0f), reach.y, float(at.y));
        x = max(min(x, 0.0f), min(max(x, 0.0f), last.x));
        y = max(min(y, 0.0f), min(max(y, 0.0f), last.y));
        int4 u = int4(x), v = int4(y);
        float3 p = colours.Load(int3(u.x, v.x, 0)).xyz, q = colours.Load(int3(u.y, v.y, 0)).xyz;
        float3 r = colours.Load(int3(u.z, v.z, 0)).xyz, s = colours.Load(int3(u.w, v.w, 0)).xyz;
        sum = s + (r + (q + (p + sum)));
    }
    return 0.11111111f * sum;
}

Output main(Input input)
{
    Output output;
    uint2 at = uint2(input.pos.xy);
#ifdef QUAD_MASK
    uint zero = root[3].w;
    if (((root[3u + zero].z >> ((at.x & 1u) | ((at.y & 1u) << 1u))) & 1u) == 0u) discard;
    const uint shifts = root[4u + zero].x;
#else
    uint zero = root[3].z;
    const uint shifts = root[3u + zero].w;
#endif
    const uint s128 = (shifts & 3u) << 2u, s129 = shifts & 12u, s130 = (shifts >> 2u) & 12u;
    float4 texel = colours.Load(int3(at, 0));
    float4 rough = specular.Load(int3(at, 0)), extra = extras.Load(int3(at, 0));
    float2 mask = masks.Load(int3(at, 0)).xy;
    float shade = 1.0f - normals.Load(int3(at, 0)).w;
    float depth = depths.Load(int3(at, 0)).x;
    uint2 last = frame.Load2(900u + s128) - 1u;
    bool marked = (marks.Load(int3(min(last, uint2(at.x, at.y >> 4u)), 0)).x & (1u << (at.y & 15u))) != 0u;
    float4 size = camera.Load<float4>(68u + s129);
    float4 lens = camera.Load<float4>(s129);
    float2 middle = 0.5f + float2(int2(at));
    float2 ndc = float2(mad(middle.x + middle.x, size.z, -1.0f), mad(-(middle.y + middle.y), size.w, 1.0f));
    float away = lens.z == 0.0f ? 0.0f : lens.z * over((lens.w + 1.0f) - depth);

    // Only kinds 18 and 19 (skin) shine here, and only 19, 21, 22 and 29 let light through.
    // For all others the shared words hold what this pass has no use for.
    const uint kind = kinds[31u & uint(255.0f * texel.w)];
    float3 colour = texel.xyz;
    float reach = 0.0f;
    uint which = 0u;
    [branch] if ((kind & 9216u) == 0u) {
        [branch] if ((kind & 32u) != 0u) {
            uint word = (uint(255.0f * extra.w) << 8u) + uint(255.0f * extra.z);
            which = frame.Load((32767u < word ? 1504u : 1508u) + s128);
            reach = rough.z;
        }
    } else {
        uint word = uint(255.0f * mask.x);
        float part = 0.0f;
        bool still = marked || (word & 64u) != 0u, through = false;
        [branch] if ((kind & 8192u) == 0u) {
            uint low = uint(255.0f * extra.y);
            part = (low & 8u) == 0u ? extra.z : 0.0f;
            through = 0.019607844f < part && 2047u != (((low << 8u) & 1792u) | uint(255.0f * extra.x));
            which = frame.Load(1500u + s128);
            reach = through ? 1.0f - part : 1.0f;
        } else {
            uint n = uint(mad(size.x, float(at.y), float(at.x)));
            which = uint(255.0f * extra.x) & 127u;
            reach = extra.z * extra.z;
            still = still || (asuint(holes[n >> 5u].x) & (1u << (n & 31u))) == 0u;
        }
        [branch] if (!still) {
            float wide = 2.828427f * away, by = exp2(0.2f * log2(shade));
            float2 r = 0.0003f * float2(over(lens.x * wide), over(lens.y * wide));
            r = size.xy * float2(guarded(r.x, by), guarded(r.y, by));
            [branch] if (0.0f < r.y && 0.0f < r.x) colour = blurred(colour, at, r, size.xy + -1.0f, frame.Load(1520u + s128));
        }
        [branch] if (through) {
            float bright = saturate(333.33334f * (-0.002f + grey(colour)));
            colour = (bright * colour) * saturate(mad(-tuning[4u + zero].z, part, 1.0f));
        }
    }

    // The skin's own colour, less what its surface already threw back.
    const uint profile = which * 48u + ((shifts >> 28u) & 12u);
    const uint mode = profiles.Load(profile + 32u);
    [branch] if (mode != 0u && (kind & 12u) == 12u) {
        // Three fives of the light that shines.
        const bool skin = (kind & 32u) != 0u;
        uint low = uint(255.0f * extra.z), word = (uint(255.0f * extra.w) << 8u) + low;
        float3 five = float3(uint3(low, word >> 5u, word >> 10u) & 31u);
        float3 spec = (rough.xyz * rough.xyz) * mad(-rough.xyz, rough.xyz, 2.0f);
        if (skin) spec = spec.xxx;
        float open = 1.0f - mask.y;
        float3 tint = float3(fiveToLinear(five.x), fiveToLinear(five.y), fiveToLinear(five.z)) * open;
        [branch] if (!marked) tint = (1.0f - saturate(guarded(shade, finite(over(0.50392157f - f16tof32(weather.Load(504u + s130) >> 16u)))))) * tint;
        float3 bounced = saturate((25.0f * tint) * spec);
        if (32767u < word) {
            float g = grey(bounced);
            bounced = mad(weather.Load<float>(320u + s130), g - bounced, bounced);
        }
        float3 whole = colour * over(max(saturate(1.0f - max(max(spec.x, spec.y), spec.z)), 5.9604645e-08f));
        if (skin) {
            float x = saturate(33.333336f * max(max(tint.x, tint.y), tint.z));
            x = (x * x) * mad(-2.0f, x, 3.0f);
            open = x * open;
            whole = mad(x, whole - colour, colour);
        }
        float3 left = mad(open, bounced - spec, spec);
        colour = saturate(1.0f - max(max(left.x, left.y), left.z)) * whole;
    }
    if (mode == 0u) colour = 1.0f;
    else if (mode == 2u) colour = sqrt(colour);

    uint five3 = light.Load(int3(at, 0)).x;
    float3 own = f16tof32(32736u & uint3(five3 >> 17u, five3 >> 7u, five3 << 3u));
    [branch] if (0.0f < reach) {
        const bool kind29 = (kind & 8192u) != 0u, all = (kind & 1024u) != 0u && (gather[1u + zero].w & 1u) != 0u;
        float4 skin = profiles.Load<float4>(profile);
        float spread = skin.w * reach, wide = 2.828427f * away;
        float2 scale = float2(over(lens.x * wide), over(lens.y * wide));
        float span = 0.019860262f * spread;
        float2 pixels = float2(int2(size.xy * float2(guarded(span, scale.x), guarded(span, scale.y))));
        uint radius = uint(sqrt(mad(pixels.x, pixels.x, pixels.y * pixels.y)));
        uint4 limits = gather[zero];
        [branch] if (limits.x < radius) {
            uint limit = all ? 0u : kind29 ? gather[1u + zero].x : limits.w;
            bool few = float(radius) <= float(limit);
            float weight = few ? saturate(mad(float(radius), asfloat(limits.y), asfloat(limits.z))) : 1.0f;
            const uint count = few ? 4u : 8u;
            const float part = few ? 0.25f : 0.125f;
            float3 thin = float3(guarded(skin.x, over(reach)), guarded(skin.y, over(reach)), guarded(skin.z, over(reach)));

            uint table = (root[2u + zero].y >> 5u) << 2u;
            uint slotDepth = views.Load(table + 24u) & 0xfffffffu, slotMark = views.Load(table + 20u) & 0xfffffffu;
            Texture2D<float4> around = ResourceDescriptorHeap[min(slotDepth, 999999u)];
            uint4 rest = gather[2u + zero];
            uint4 grid = gather[1u + zero];
            float2 place = float2(uint2(size.xy * (size.zw * middle)));
            float start = mad(gradient(float((rest.x + 9u) & 63u), place), 0.20000002f, 0.4f);
            float turn = gradient(float((rest.x + 5u) & 63u), place);
            float area = 1.0000001e-06f * (spread * spread), taps = 0.0625f * float(count);
            float each = over(guarded(guarded(area, scale.x), scale.y));
            float mip = min(max(max(-0.5f * log2(guarded(taps, each)), min(2.0f, 0.15f * scale.x)), 0.0f), 4.0f);
            float3 rowX = camera.Load<float3>(16u + s129), rowY = camera.Load<float3>(28u + s129), rowZ = camera.Load<float3>(40u + s129);
            float3 here = away * float3(dotRow(rowX, ndc), dotRow(rowY, ndc), dotRow(rowZ, ndc));
            uint2 markLast = 0u;
            if (all || kind29) {
                Texture2D<uint4> quarters = ResourceDescriptorHeap[min(slotMark, 999999u)];
                quarters.GetDimensions(markLast.x, markLast.y);
                markLast = (markLast - 1u) & 65535u;
            }
            uint wanted = all ? 1u : kind29 ? 2u : 0u;
            float hit = asfloat(kind29 ? rest.z : rest.w);

            float3 sum = 0.0f, weights = 0.0f;
            float seen = 1.0f;
            // Two places at a time. Both texels are asked for before the first is needed, and before it is known
            // whether they count: a place outside the lit tiles adds nothing.
            [loop] for (uint i = 0u; i != count; i += 2u) {
                float2 n = float(i) + float2(0.0f, 1.0f);
                float2 x = mad(-(start + n), part, 1.0f), x2 = x * x;
                float2 angle = frac(mad(n, part, turn));
                angle = select(angle >= 1.0f, 0.99999994f, angle);
                angle = (angle - round(angle)) * 6.2831855f;
                float2 four = 4.0f * x;
                float2 g = mad(four, mad(2.0f, x, sqrt(mad(x2, 4.0f, 1.0f))), 1.0f);
                float2 root3 = exp2(-0.33333334f * log2(g));
                g = mad(root3 * root3, g, 1.0f + root3);
                float2 r = (0.001f * spread) * mad(2.0794415f, log2(g), mad(log2(x), -2.0794415f, -4.158883f));
                float2 p[2], c = cos(angle), s = sin(angle);
                uint2 cell[2];
                float4 texels[2];
                bool counts[2];
                uint k;
                [unroll] for (k = 0u; k != 2u; ++k) {
                    p[k] = float2(mad(guarded(c[k], scale.x), r[k], size.z * middle.x), mad(guarded(s[k], scale.y), r[k], size.w * middle.y));
                    cell[k] = uint2(floor(p[k] * float2(grid.yz)));
                    counts[k] = (lit.Load(int3(cell[k] >> 2u, 0)).x & (1u << (((cell[k].y << 2u) & 12u) | (cell[k].x & 3u)))) != 0u;
                    texels[k] = around.SampleLevel(samp0, p[k], mip);
                }
                float2 worth = 1.0f;
                [branch] if (all || kind29) {
                    Texture2D<uint4> quarters = ResourceDescriptorHeap[min(slotMark, 999999u)];
                    [unroll] for (k = 0u; k != 2u; ++k) {
                        uint2 q = uint2(size.xy * p[k]);
                        if ((quarters.Load(int3(min(markLast, q >> 1u), 0)).x & (wanted << (((q.x << 1u) & 2u) | ((q.y << 2u) & 4u)))) != 0u) worth[k] = hit;
                    }
                }
                [unroll] for (k = 0u; k != 2u; ++k) {
                    [branch] if (counts[k]) {
                        float4 texel = texels[k];
                        [branch] if (0.0f < texel.w) {
                            float2 f = float2(mad(p[k].x, 2.0f, -1.0f), mad(p[k].y, -2.0f, 1.0f));
                            float3 d = mad(float3(dotRow(rowX, f), dotRow(rowY, f), dotRow(rowZ, f)), texel.w, -here);
                            float g2 = g[k] * g[k];
                            float far = -1e+03f * sqrt(mad(d.z, d.z, mad(d.y, d.y, d.x * d.x)));
                            float by = (g2 * guarded(25.132742f * spread, over(four[k] * mad(16.0f, x2[k], g2)))) * g[k];
                            float3 w = ((0.039788734f * thin) * by) * (exp2((0.48089835f * thin) * far) + exp2((1.442695f * thin) * far));
                            sum = mad(w, texel.xyz, sum);
                            weights = w + weights;
                        }
                        seen = worth[k] + seen;
                    }
                }
            }
            float even = seen * over(1.0f + float(count));
            float3 gathered = even * sum;
            float3 found = float3(weights.x == 0.0f ? own.x : guarded(gathered.x, over(weights.x)), weights.y == 0.0f ? own.y : guarded(gathered.y, over(weights.y)),
                                  weights.z == 0.0f ? own.z : guarded(gathered.z, over(weights.z)));
            own = mad(found - own, weight, own);
        }
    }
#ifdef QUAD_MASK
    float2 bright = exposure.Load<float2>((shifts >> 26u) & 12u);
#else
    float2 bright = exposure.Load<float2>((shifts >> 4u) & 12u);
#endif
    output.rt0 = float4(bright.y * (bright.x * (own * colour)), 0.0f);
    return output;
}
