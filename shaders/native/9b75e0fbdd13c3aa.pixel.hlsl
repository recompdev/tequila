// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 9b75e0fbdd13c3aa.pixel.dxil shaders/native/9b75e0fbdd13c3aa.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 9b75e0fbdd13c3aa.quad-mask-pixel.dxil shaders/native/9b75e0fbdd13c3aa.pixel.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#ifndef QUAD_MASK
// BINDS: c156ded8e9844d5e
#else
// BINDS: 53c680083aabbd19
#endif
// Build with -Gis and restore explicit FMad contraction as in build_gbuffer.py.
#include "gbuffer_words.hlsli"

cbuffer CB0 : register(b0, space0) { uint4 root[3]; };
SamplerState sourceSampler : register(s0, space0);
SamplerState profileSampler : register(s1, space0);
ByteAddressBuffer descriptors : register(t252, space1);
Texture2D<float4> source : register(t0, space2);
Texture2D<float4> profile : register(t1, space2);

// cbv() supplies a 16-byte aligned base. Each row is either entirely
// below the clamp or repeats the word at the clamp. In the latter
// case use the last component of a vector ending exactly at the limit.
float4 tapRow(ByteAddressBuffer data, uint address)
{
    bool clipped = address >= 0x7fffffc0u;
    uint4 words = data.Load4(clipped ? 0x7fffffb4u : address);
    return asfloat(clipped ? words.wwww : words);
}

float2 tapPair(ByteAddressBuffer data, uint address)
{
    bool clipped = address >= 0x7fffffc0u;
    uint2 words = data.Load2(clipped ? 0x7fffffbcu : address);
    return asfloat(clipped ? words.yy : words);
}
float safeFrac(float x)
{
    float f = frac(x);
    return f >= 1.0f ? asfloat(0x3f7fffffu) : f;
}

float jitter(float2 uv)
{
    float seed = mad(asfloat(0x414fd639u), uv.x, asfloat(0x429c774cu) * uv.y);
    float phase = mad(seed, asfloat(0x3e22f983u), -trunc(asfloat(0x3e22f983u) * seed));
    return safeFrac(43758.546875f * sin((phase - round(phase)) * asfloat(0x40c90fdbu)));
}

// Keep the original polynomial, quadrant choices and zero-axis cases.
// The angle drives both the texture lookup and the phase of the jitter.
float profileAngle(float2 dir)
{
    float slope = dir.y == 0.0f ? 0.0f : dir.y * (1.0f / dir.x);
    float magnitude = abs(slope);
    bool steep = !(magnitude <= 1.0f);
    float x = select(steep, 1.0f / magnitude, asfloat(asuint(slope) & 0x7fffffffu));
    float square = x * x;
    float p = mad(mad(square, asfloat(0x3caaae5fu), asfloat(0xbdae5a36u)), square, asfloat(0x3e3876e2u));
    p = mad(mad(p, square, asfloat(0xbea91d04u)), square, asfloat(0x3f7ff738u));
    float angle = select(steep, mad(-x, p, asfloat(0x3fc90fdbu)), x * p);
    angle = !(0.0f <= slope) ? -angle : angle;
    float adjusted = ((dir.y >= 0.0f) & (dir.x < 0.0f)) ? asfloat(0x40490fdbu) + angle : angle;
    adjusted = ((dir.y < 0.0f) & (dir.x < 0.0f)) ? asfloat(0xc0490fdbu) + angle : adjusted;
    adjusted = ((dir.x == 0.0f) & (dir.y < 0.0f)) ? asfloat(0xbfc90fdbu) : adjusted;
    return ((dir.x == 0.0f) & (dir.y >= 0.0f)) ? asfloat(0x3fc90fdbu) : adjusted;
}

struct Input {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

float4 main(Input input) : SV_Target0
{
#ifdef QUAD_MASK
    uint4 draw = root[2u + root[2].w];
    uint lane = (uint(input.pos.x) & 1u) | ((uint(input.pos.y) & 1u) << 1u);
    if (((draw.z >> lane) & 1u) == 0u) discard;
#else
    uint4 draw = root[2u + root[2].z];
#endif
    Buf view = cbv(descriptors.Load(((draw.y >> 5u) << 2u) + 8u));
    ByteAddressBuffer data = ResourceDescriptorHeap[view.slot];
    uint2 counts = data.Load2(view.base + 1192u);
    float invCount = 1.0f / float(asint(counts.x + counts.y));
    float2 uv = input.uv;
    float2 centered = -0.5f + uv;
    float3 sum = 0.0f;

    if (counts.x != 0u) {
        float2 falloff = data.Load<float2>(view.base + 1168u);
        float2 texel = data.Load<float2>(view.base + 24u);
        float amplitude = data.Load<float>(view.base + 1252u);
        float radius = sqrt(mad(centered.y, centered.y, centered.x * centered.x));
        float fade = saturate(asfloat(0x3f19999au) - radius);
        float weight = fade * fade;

        // A group interpolates between three adjacent control points.
        // The third point is present even when the count ends mid-group.
        // The fade is 0 in the corners of the picture, where no group adds anything.
        [branch] if (weight != 0.0f)
        [loop] for (uint i = 0u; ; i += 3u) {
            uint rgb = view.base + ((i + 3u) << 4u);
            uint tap = view.base + ((i + 97u) << 4u);
            float4 rgb0 = tapRow(data, rgb);
            float4 rgb1 = tapRow(data, rgb + 16u);
            float4 rgb2 = tapRow(data, rgb + 32u);
            float4 tap0 = tapRow(data, tap);
            float4 tap1 = tapRow(data, tap + 16u);
            float4 tap2 = tapRow(data, tap + 32u);
            float2 middle = mad(rgb1.w, rgb1.w, tap1.zw);
            float2 first = mad(-rgb0.w, rgb0.w, -tap0.zw) + middle;
            float2 last = tap2.zw + mad(rgb2.w, rgb2.w, -middle);
            float span = ((abs(first.y) + abs(first.x)) + abs(last.x)) + abs(last.y);
            float steps = mad(tap0.x, span, 1.0f);
            float3 groupSum = 0.0f;
            if (!(steps <= 0.0f)) {
                float halfSteps = steps * 0.5f;
                float invHalf = 1.0f / halfSteps;
                float2 axis = -0.5f + (rgb1.w < 0.0f ? 1.0f - uv : uv);
                float4 p0 = float4(rgb0.w * rgb0.w, tap0.yzw);
                float4 p1 = float4(rgb1.w * rgb1.w, tap1.yzw);
                float4 p2 = float4(rgb2.w * rgb2.w, tap2.yzw);
                [loop] for (float stepIndex = 0.0f; ; stepIndex += 1.0f) {
                    bool second = halfSteps <= stepIndex;
                    float local = second ? stepIndex - halfSteps : stepIndex;
                    float t = local == 0.0f ? 0.0f : invHalf * local;
                    float3 tint = second ? mad(rgb2.xyz - rgb1.xyz, t, rgb1.xyz)
                                         : mad(rgb1.xyz - rgb0.xyz, t, rgb0.xyz);
                    float4 pointData = second ? mad(t, p2 - p1, p1) : mad(t, p1 - p0, p0);
                    float2 sampleUV = mad(pointData.x, axis, 0.5f) + pointData.zw;
                    // The mask hangs on the place alone, so look at it before both reads: where it is 0
                    // the tap adds 0. (An infinite texel there made the pixel NaN. Now it is not read.)
                    float2 delta = pointData.zw + pointData.x * axis;
                    float distance = sqrt(mad(delta.y, delta.y, delta.x * delta.x));
                    float mask = saturate(mad(-mad(distance, 2.0f, -falloff.x), falloff.y, 1.0f));
                    [branch] if (mask != 0.0f)
                    if (any(source.SampleLevel(sourceSampler, sampleUV, 5.0f).xyz > 0.0f)) {
                        float scale = asfloat(0x3e124925u) * pointData.y;
                        float noise = mad(scale, amplitude, amplitude) * mad(jitter(sampleUV), 2.0f, -1.0f);
                        float3 value = source.SampleLevel(sourceSampler, mad(texel, noise, sampleUV), pointData.y).xyz;
                        groupSum = mad((value * tint) * mask, weight, groupSum);
                    }
                    if ((steps <= stepIndex + 1.0f) | (stepIndex >= 127.0f)) break;
                }
            }
            sum = mad(invCount, groupSum, sum);
            if (i + 3u >= min(counts.x, 384u)) break;
        }
    }

    float4 params = data.Load<float4>(view.base + 1200u);
    float4 blend = data.Load<float4>(view.base + 1216u);
    float2 delta = 0.5f - uv;
    float2 dir = rsqrt(max(mad(delta.x, delta.x, delta.y * delta.y), TINY)) * delta;
    float angle = profileAngle(dir);
    float phase = mad(blend.y, jitter(params.xy * angle), angle);
    float2 lookup = params.zw * (params.xy + phase);
    float a = profile.Sample(profileSampler, lookup.xx).x;
    float b = profile.Sample(profileSampler, lookup.yy).x;
    float modulation = b * a;
    sum *= mad(1.0f - blend.x, modulation, blend.x);

    if (counts.y != 0u) {
        float3 shape = data.Load<float3>(view.base + 1232u);
        float2 scaled = shape.yz * centered;
        float radial = mad(scaled.x, scaled.x, scaled.y * scaled.y);
        float fade = mad(-1.0f + saturate((radial - blend.z) * blend.w), shape.x, 1.0f);
        float weight = fade == 0.0f ? 0.0f : invCount * fade;
        float2 stepUV = data.Load<float2>(view.base + 24u) * dir;
        float bias = (-0.5f + b) * (-0.5f + a);
        // As above: 0 in the middle of the picture where the title sets the full strength.
        [branch] if (weight != 0.0f)
        [loop] for (uint i = 0u; ; ++i) {
            uint pair = view.base + ((2u * i + 161u) << 4u);
            float4 color = tapRow(data, view.base + ((i + 67u) << 4u));
            float4 taps = tapRow(data, pair);
            float2 axis = tapPair(data, pair + 16u);
            float2 center = mad(mad(axis.x, bias, color.w), dir, uv);
            float3 value;
            value.x = source.SampleLevel(sourceSampler, mad(taps.y, stepUV, center), taps.x).x;
            value.y = source.SampleLevel(sourceSampler, mad(taps.z, stepUV, center), taps.x).y;
            value.z = source.SampleLevel(sourceSampler, mad(taps.w, stepUV, center), taps.x).z;
            float2 cell = 0.5f - float2(safeFrac(center.x), safeFrac(center.y));
            float f = mad(asfloat(0xbfb504f3u), sqrt(mad(cell.y, cell.y, cell.x * cell.x)), 1.0f);
            float f2 = f * f;
            float envelope = (f2 * f2) * f;
            sum = mad((color.xyz * (weight * value)) * envelope, mad(1.0f - axis.y, modulation, axis.y), sum);
            if (i + 1u >= min(counts.y, 128u)) break;
        }
    }
    return float4(sum, 1.0f);
}
