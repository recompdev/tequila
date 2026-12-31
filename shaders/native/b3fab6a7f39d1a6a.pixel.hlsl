// b3fab6a7f39d1a6a, pixel: the weather on plain surfaces that have decals or a layer (dirt, snow, leaves), into the G-buffer.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo b3fab6a7f39d1a6a.pixel.dxil shaders/native/b3fab6a7f39d1a6a.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -D QUAD_MASK=1 -Fo b3fab6a7f39d1a6a.quad-mask-pixel.dxil shaders/native/b3fab6a7f39d1a6a.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 9ef78d9280d356a0
#else
// BINDS: 78b966e720dd35a1
#endif
//
// 144249440a4b420e with a decal's texel and a layer's normal and thickness besides, and here how thick the layer lies is kept.
// A pixel with neither decal nor layer, where no weather reaches, reads those two, its normal and the mask, and is done.
// Form 0 reads its colour, its depth and most often its response too, and writes back what it read.

#ifdef QUAD_MASK
cbuffer User : register(b0) { uint4 userData[4]; }
#else
cbuffer User : register(b0) { uint4 userData[3]; }
#endif
cbuffer Root : register(b128, space1) { float4 root[4096]; }
SamplerState clamped : register(s0);
SamplerState tiled : register(s1);
SamplerComparisonState shadowed : register(s2);
SamplerState wrapped : register(s3);
ByteAddressBuffer weather : register(t128, space1);
ByteAddressBuffer views : register(t129, space1);
ByteAddressBuffer wind : register(t130, space1);
ByteAddressBuffer scene : register(t0, space2);
Texture2D<float4> depths : register(t1, space2);
Texture2D<float4> places : register(t2, space2);
Texture2D<float4> film : register(t3, space2);
Texture2DArray<float4> noises : register(t4, space2);
Texture2D<float4> shelter : register(t5, space2);
Texture2D<float4> ripples : register(t6, space2);
Texture2D<float4> decals : register(t7, space2);
Texture2D<uint4> stencils : register(t8, space2);
RWTexture2D<float4> responses : register(u0, space2);
RWTexture2D<float4> normals : register(u1, space2);
RWTexture2D<float4> albedos : register(u2, space2);
RWTexture2D<float4> masks : register(u3, space2);
RWTexture2D<float4> layers : register(u4, space2);
RWTexture2D<float4> materials : register(u5, space2);
#include "weathering.hlsli"

float thickness(float value, float blend, float gain, uint weatherBias)
{
    float2 limits = weather.Load<float2>(424u + weatherBias);
    float weight = ramp(value, weather.Load(448u + weatherBias));
    return max(0.0f, gain * saturate(weight * mad(limits.y - limits.x, blend, limits.x)));
}

// The normal of drops on a surface: that of the ground by the depths beside it, bent as the texture says.
float3 rippled(float3 dx, float3 dy, float2 xy, float gain)
{
    dx = unitVector(dx);
    dy = unitVector(dy);
    float3 raw = unitVector(mad(dy.zyx, dx.xzy, -(dy.xzy * dx.zyx)).yxz);
    float inverse = rsqrt(dot3(raw, raw));
    float3 n = float3(scale(raw.x, inverse), scale(raw.y, inverse), scale(raw.z, inverse));
    float side = n.z >= 0.0f ? 1.0f : -1.0f;
    float sx = side * n.x;
    float k = 1.0f / mad(raw.z, inverse, side);
    float y = scale(n.y, k);
    float across = y * n.x;
    float3 v = unitVector(float3(across, mad(y, n.y, -side), n.y));
    float3 u = unitVector(float3(mad(scale(n.x, k), sx, -1.0f), side * across, sx));
    float z = sqrt(max(0.0001f, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1.0f))));
    if (gain > 1.0f || gain < 1.0f) xy = gain * xy;
    float3 bent = mad(unitVector(n), z, mad(u, xy.x, v * xy.y));
    return unitVector(unitVector(unitVector(bent)));
}

// Drops where rain falls, which a map of what is sheltered says: how thick they lie, and their normal.
float dropped(Camera camera, uint2 pixel, float3 world, float3 place, float depth, float strengthBase, uint weatherBias, inout float3 n)
{
    uint2 packed = weather.Load2(480u + weatherBias);
    float3 at = mad(place, weather.Load<float3>(148u + weatherBias), weather.Load<float3>(160u + weatherBias));
    float open = shelter.SampleCmpLevelZero(shadowed, at.xy, saturate(at.z));
    float3 texel = ripples.SampleLevel(tiled, mad(place.xy, f16tof32(packed.x), f16tof32(packed.y >> 16)), 0).xyz;
    float weight = texel.x * open;
    if (weight == 0.0f) return 0.0f;
    float amount = (weight * saturate(4.9999995f * (abs(n.z) - 0.4f))) * (1.0f - saturate(0.1f * (depth - 10.0f)));
    float threshold = f16tof32(weather.Load(496u + weatherBias));
    if (!(amount > 0.0f) || amount < mad(-0.95f, threshold >= 0.0f ? threshold : strengthBase, 1.0f)) return 0.0f;

    float2 stepSize = camera.viewport.zw;
    float x = mad((1.5f + float(pixel.x)) * 2.0f, stepSize.x, -1.0f);
    float y = mad(1.0f - stepSize.y * (0.5f + float(pixel.y)), 2.0f, -1.0f);
    float2 here = float2(pixel) + 0.5f;
    float x0 = mad(here.x * 2.0f, stepSize.x, -1.0f);
    float y1 = mad(mad(-stepSize.y, 1.5f + float(pixel.y), 1.0f), 2.0f, -1.0f);
    float depthY = linearDepth(camera, places.Load(int3(pixel + uint2(0, 1), 0)).x);
    float depthX = camera.numerator == 0.0f ? 0.0f : camera.numerator * (1.0f / (camera.offset - places.Load(int3(pixel + uint2(1, 0), 0)).x));
    float3 dx = mad(depthX, mad(camera.x, x, mad(camera.y, y, camera.origin)), -world);
    float3 dy = mad(depthY, mad(camera.x, x0, mad(camera.y, y1, camera.origin)), -world);
    n = rippled(dx, dy, mad(texel.yz, 2.0f, -1.0f), f16tof32(packed.y));
    return 0.5f;
}

#ifndef QUAD_MASK
[earlydepthstencil]
#endif
void main(noperspective float4 position : SV_Position)
{
    uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    uint base = userData[2].w;
    uint bit = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if ((userData[base + 2u].z & (1u << bit)) == 0u) discard;
    uint shifts = userData[base + 3u].x;
#else
    uint base = userData[2].z;
    uint shifts = userData[base + 2u].w;
#endif
    nought = base;
    uint weatherBias = (shifts & 3u) << 2;
    uint sceneBias = (shifts >> 28) & 12u;
    Camera camera = loadCamera(views, shifts & 12u);
    float2 center = float2(pixel) + 0.5f;
    float2 ndc = mad(camera.viewport.zw * center, float2(2.0f, -2.0f), float2(-1.0f, 1.0f));
    float3 ray = camera.origin + mad(camera.x, ndc.x, camera.y * ndc.y);
    float3 view = held3(ray * -rsqrt(dot3(ray, ray)));

    uint stencil = stencils.Load(int3(pixel, 0)).y;
    uint layer = stencil & 7u;
    float2 strength = scene.Load<float2>(1208u + sceneBias);
    float4 tint = scene.Load<float4>(1080u + 16u * layer + sceneBias);
    float3 limits = scene.Load<float3>(1684u + sceneBias);
    // With so much water that most pixels need all of it, asking first only makes the reads wait for each other.
    bool soon = limits.x * limits.y * limits.z > 0.5f;
    float4 source = 0.0f, texel = 0.0f;
    float place = 0.0f;
    [branch] if (soon)
    {
        source = albedos[pixel];
        texel = responses[pixel];
        place = places.Load(int3(pixel, 0)).x;
    }
    float4 decal = decals.Load(int3(pixel, 0));
    float4 lying = layers[pixel];
    float4 mask = masks[pixel];
    float4 packed = normals[pixel];
    float3 original = unpackNormal(packed);

    float gain = held(0.50392157f - f16tof32(weather.Load(504u + weatherBias) >> 16));
    float strengthBase = saturate(-0.02f * inverseRange(gain - 0.02f));
    float2 size = scene.Load<float2>(304u + sceneBias);
    float halfWidth = size.y * -0.5f;
    float edge = max(min(0.0f, halfWidth), min(max(0.0f, halfWidth), size.y * 0.5f));
    float inverse = 1.0f / (size.x * 0.5f);
    float least = f16tof32(weather.Load(376u + weatherBias));
    float fade = saturate(1.25f * (held(-max(-edge, 0.0f) * inverse) + 1.0f));
    float coverage = saturate(strengthBase * mad(fade, 1.0f - least, least));
    bool covered = coverage > 0.02f;
    bool over = decal.x > 0.007843138f, painted = 3.0f * decal.y > 0.0f;
    float cover = 1.0f - lying.w;
    bool layered = cover > 0.0f;
    bool open = (stencil & 136u) == 0u && (stencil & 3u) != 1u && layer != 3u;
    bool coloured = covered || strength.x > 0.0f || tint.w > 0.0f || painted || over;

    bool changed = false;
    float uncovered = 1.0f - decal.w;
    // (Without a layer the normal is the target's own, so here it says how flat the pixel is seen.)
    [branch] if (coloured || layered || strength.y > 0.0f || (open && mayBeWet(saturate(dot3(original, view)), limits.z * limits.x, limits.y)))
    {
        [branch] if (!soon)
        {
            source = albedos[pixel];
            texel = responses[pixel];
        }
        uint materialByte = uint(255.0f * source.w);
        uint material = over ? 9u : painted ? 3u : materialByte & 31u;
        uint flags = materialFlags[materialByte & 31u];
        uint marks = over ? materialByte | 128u : materialByte;
        bool bent = layered && !(flags & 1024u);
        if (bent) original = held3(unitVector(mad(original, 1.0f - cover, mad(lying.xyz, 2.0f, -1.0f))));
        float facing = saturate(dot3(original, view));
        bool eligible = open && ((material | layer) != 0u || !(marks & 128u)) && mayBeWet(facing, limits.z * limits.x, limits.y);
        bool lies = covered && layer != 2u;

        float depth = 0.0f;
        [branch] if (lies || eligible)
        {
            [branch] if (!soon) place = places.Load(int3(pixel, 0)).x;
            depth = held(camera.numerator * (1.0f / (camera.offset - place)));
        }
        float3 world = ray * depth;
        float3 rgb = linearColor(source.xyz);
        float3 color = held3(tint.w * (tint.xyz - rgb)) + rgb;

        float4 stored = 0.0f;
        float3 response = 0.0f;
        if (over || strength.x > 0.0f || (open && (strength.y > 0.0f || covered || layered || eligible)))
        {
            stored = texel;
            response = (stored.xyz * stored.xyz) * mad(-stored.xyz, stored.xyz, 2.0f);
            if ((flags & 44u) == 44u) response = response.xxx;
        }
        if (strength.x > 0.0f)
        {
            float3 sum = saturate(color + response);
            response = strength.x * sum;
            color = held3(saturate(1.0f - strength.x) * sum);
        }
        [branch] if (strength.y > 0.0f)
            response = filmed(response, strength.y, facing, packed.x, sceneBias, weatherBias);

        float amount = 0.0f, bias = 0.0f, flatten = 0.0f;
        bool thick = (flags & 16u) != 0u;
        if (open)
        {
            ownLayer(flags, stored.w, thick, amount, flatten, bias);
            bias = mad(saturate(10.0f * cover), -bias, bias);
            amount *= 1.0f - uncovered;
            flatten *= 1.0f - uncovered;
        }
        float3 top = original;
        float alpha = 0.0f;
        top = held3(unitVector(mad(-original, flatten, original)));
        [branch] if (lies)
        {
            float3 dull = weather.Load<float3>(432u + weatherBias);
            uint packedLimit = asuint(dull.z);
            bool special = layer == 3u || layer == 4u;
            float shine = saturate((peak(response) - 0.04f) * inverseRange(held(0.04f * f16tof32(packedLimit)) - 0.04f));
            float weight = (1.0f - shine) * saturate(((1.0f - packed.x) - dull.y) * inverseRange(dull.x - dull.y));
            if (special && thick) weight = mad(saturate(amount + amount), -weight, weight);
            if ((flags & 0x2400u) || ((flags & 1u) && flatten > 0.0f)) weight = 0.0f;
            float blend = saturate(bias + ((flags & 8u) ? 1.0f : weight));
            uint range = weather.Load(380u + weatherBias);
            float farDistance = f16tof32(range);
            float nearDistance = f16tof32(range >> 16);
            float distance = mad(-nearDistance, nearDistance, dot3(world, world));
            float inRange = saturate(mad(-inverseRange(mad(farDistance, farDistance, -(nearDistance * nearDistance))), distance, 1.0f));
            float attenuation = saturate(1.25f * mad(-max(0.0f, edge * -inRange), inverse, 1.0f));
            float value = saturate(mad(1.0f - least, attenuation, least) * strengthBase);
            if ((stencil & 3u) == 1u)
            {
                if (flags & 128u) alpha = gain * strengthBase;
                else if (flags & 1024u) alpha = 0.0f;
                else if ((flags & 0x2000u) || (flags & 44u) == 44u)
                {
                    float x = saturate(1.428571f * strengthBase);
                    alpha = held(mad(mad(x, 0.36f, -0.9f), x, 1.5f) * x) * gain;
                }
                else
                {
                    float x = (flags & 8u) ? value : strengthBase;
                    float f = held(mad(mad(x, 0.07f, 0.06f), x, 0.27f) * x);
                    alpha = (flags & 8u) ? gain * f : thickness(f, blend, gain, weatherBias);
                }
            }
            else
            {
                float threshold = f16tof32(weather.Load(476u + weatherBias) >> 16);
                if (and(blend < threshold, and(!(stencil & 72u), !special)))
                    alpha = dropped(camera, pixel, world, world - root[base + 12u].xyz, depth, strengthBase, weatherBias, top);
                else
                {
                    if (!(flags & 0x2480u))
                    {
                        float2 curve = weather.Load<float2>(416u + weatherBias);
                        float level = f16tof32(packedLimit >> 16);
                        float luma = mad(luminance(color), curve.x - curve.y, curve.y - level);
                        color *= mad(ramp(value, weather.Load(444u + weatherBias)), mad(luma, blend, level - 1.0f), 1.0f);
                    }
                    alpha = (flags & 8u) ? gain * coverage : thickness(value, blend, gain, weatherBias);
                }
            }
        }

        float3 normal = original;
        [branch] if (eligible && (layer != 4u || !(amount > 0.0f)))
            changed = standing(pixel, camera, sceneBias, (shifts >> 2) & 12u, world - root[base + 12u].xyz, color, response, view, facing, normal);
        if (changed)
        {
            // Water covers all of it: x + (1 - x) in two steps, as form 0 has it.
            response = held3(1.0f - response) + response;
            color = 0.0f;
            material = 0u;
            packed.x = held(1.0f - packed.x) + packed.x;
            uncovered = decal.w + uncovered;
        }
        [branch] if (changed || coloured)
            albedos[pixel] = float4(srgbColor(color), 0.003921569f * float((marks & 224u) | material));
        [branch] if (changed || bent || over)
            normals[pixel] = float4(packed.x, packNormal(normal));
        [branch] if (painted)
            materials[pixel] = float4(1.0f, decal.y, 0.22500002f, 0.0f);
        [branch] if (!(flags & 0x2480u) && (changed || over || strength.x > 0.0f || strength.y > 0.0f))
        {
            float3 encoded = encodeResponse(response);
            responses[pixel] = (flags & 44u) == 44u ? float4(encoded.x, stored.yzw) : float4(encoded, over ? decal.x : stored.w);
        }
        [branch] if (layered || (covered && !changed))
            layers[pixel] = float4(packNormal(top), changed || !(coverage > 0.0f) ? 1.0f : 1.0f - alpha);
    }

    [branch] if (mask.y != uncovered) masks[pixel] = float4(mask.x, uncovered, mask.zw);
}
