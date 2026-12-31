// 144249440a4b420e, pixel: the weather on plain surfaces (dust, wet, standing water), written into the G-buffer in place.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 144249440a4b420e.pixel.dxil shaders/native/144249440a4b420e.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -D QUAD_MASK=1 -Fo 144249440a4b420e.quad-mask-pixel.dxil shaders/native/144249440a4b420e.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 407bf4adfd522f67
#else
// BINDS: 0d32bfd5d419ed08
#endif
//
// The plain case of 983a4ff5b7f5e8b6, whose words and terms these are. Form 0 also works out how thick a layer lies on the
// surface, with a shadow map, a mask and a look at the light, and writes it nowhere: this case has no target for it. What is
// left of the layer is what it does to the colour. The write that put the normal's own texel back is gone too.

#ifdef QUAD_MASK
cbuffer User : register(b0) { uint4 userData[4]; }
#else
cbuffer User : register(b0) { uint4 userData[3]; }
#endif
cbuffer Root : register(b128, space1) { float4 root[4096]; }
SamplerState clamped : register(s0);
SamplerState wrapped : register(s3);
ByteAddressBuffer weather : register(t128, space1);
ByteAddressBuffer views : register(t129, space1);
ByteAddressBuffer wind : register(t130, space1);
ByteAddressBuffer scene : register(t0, space2);
Texture2D<float4> depths : register(t1, space2);
Texture2D<float4> film : register(t2, space2);
Texture2DArray<float4> noises : register(t3, space2);
Texture2D<float4> stencils : register(t6, space2);
Texture2D<float4> places : register(t7, space2);
RWTexture2D<float4> normals : register(u0, space2);
RWTexture2D<float4> responses : register(u1, space2);
RWTexture2D<float4> albedos : register(u2, space2);
RWTexture2D<float4> masks : register(u3, space2);

#include "weathering.hlsli"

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

    uint stencil = asuint(stencils.Load(int3(pixel, 0)).y);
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
    float4 packed = normals[pixel];
    float3 original = unpackNormal(packed);
    float facing = saturate(dot3(original, view));

    // How much weather there is is the same for the whole draw. With how far water could reach it decides what a pixel needs:
    // the targets are most of what this costs, so but for a flood none is read before it is known to matter.
    float gain = held(0.50392157f - f16tof32(weather.Load(504u + weatherBias) >> 16));
    float strengthBase = saturate(-0.02f * inverseRange(gain - 0.02f));
    float2 size = scene.Load<float2>(304u + sceneBias);
    float halfWidth = size.y * -0.5f;
    float edge = max(min(0.0f, halfWidth), min(max(0.0f, halfWidth), size.y * 0.5f));
    float inverse = 1.0f / (size.x * 0.5f);
    float least = f16tof32(weather.Load(376u + weatherBias));
    float fade = saturate(1.25f * (held(-max(-edge, 0.0f) * inverse) + 1.0f));
    bool covered = saturate(strengthBase * mad(fade, 1.0f - least, least)) > 0.02f;
    bool open = (stencil & 136u) == 0u && (stencil & 3u) != 1u && layer != 3u;
    bool eligible = open && mayBeWet(facing, limits.z * limits.x, limits.y);
    bool coloured = covered || strength.x > 0.0f || tint.w > 0.0f;

    bool changed = false;
    [branch] if (coloured || eligible || strength.y > 0.0f)
    {
        [branch] if (!soon) source = albedos[pixel];
        uint materialByte = uint(255.0f * source.w);
        uint material = materialByte & 31u;
        uint flags = materialFlags[material];
        eligible = eligible && ((material | layer) != 0u || !(materialByte & 128u));
        // Where a layer can change the colour.
        bool dulled = covered && layer != 2u && (stencil & 3u) != 1u && !(flags & 0x2480u);

        float3 world = 0.0f;
        [branch] if (dulled || eligible)
        {
            [branch] if (!soon) place = places.Load(int3(pixel, 0)).x;
            world = ray * held(camera.numerator * (1.0f / (camera.offset - place)));
        }
        float3 rgb = linearColor(source.xyz);
        float3 color = held3(tint.w * (tint.xyz - rgb)) + rgb;

        float4 stored = 0.0f;
        float3 response = 0.0f;
        [branch] if (strength.x > 0.0f || (open && (strength.y > 0.0f || dulled || eligible)))
        {
            [branch] if (!soon) texel = responses[pixel];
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

        float amount = 0.0f, flatten = 0.0f, bias = 0.0f;
        bool thick = (flags & 16u) != 0u;
        if (open && (dulled || eligible)) ownLayer(flags, stored.w, thick, amount, flatten, bias);
        [branch] if (dulled)
        {
            float3 dull = weather.Load<float3>(432u + weatherBias);
            uint packedLimit = asuint(dull.z);
            bool special = layer == 3u || layer == 4u;
            float shine = saturate((peak(response) - 0.04f) * inverseRange(held(0.04f * f16tof32(packedLimit)) - 0.04f));
            float weight = (1.0f - shine) * saturate(((1.0f - packed.x) - dull.y) * inverseRange(dull.x - dull.y));
            if (special && thick) weight = mad(saturate(amount + amount), -weight, weight);
            if ((flags & 0x2400u) || flatten > 0.0f) weight = 0.0f;
            float blend = saturate(bias + ((flags & 8u) ? 1.0f : weight));
            float threshold = f16tof32(weather.Load(476u + weatherBias) >> 16);
            [branch] if (!(blend < threshold) || (stencil & 72u) != 0u || special)
            {
                uint range = weather.Load(380u + weatherBias);
                float farDistance = f16tof32(range);
                float nearDistance = f16tof32(range >> 16);
                float distance = mad(-nearDistance, nearDistance, dot3(world, world));
                float inRange = saturate(mad(-inverseRange(mad(farDistance, farDistance, -(nearDistance * nearDistance))), distance, 1.0f));
                float attenuation = saturate(1.25f * mad(-max(0.0f, edge * -inRange), inverse, 1.0f));
                float value = saturate(mad(1.0f - least, attenuation, least) * strengthBase);
                float2 curve = weather.Load<float2>(416u + weatherBias);
                float level = f16tof32(packedLimit >> 16);
                float luma = mad(luminance(color), curve.x - curve.y, curve.y - level);
                color *= mad(ramp(value, weather.Load(444u + weatherBias)), mad(luma, blend, level - 1.0f), 1.0f);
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
            normals[pixel] = float4(held(1.0f - packed.x) + packed.x, packNormal(normal));
        }
        [branch] if (changed || coloured)
            albedos[pixel] = float4(srgbColor(color), 0.003921569f * float((materialByte & 224u) | material));
        [branch] if (!(flags & 0x2480u) && (changed || strength.x > 0.0f || strength.y > 0.0f))
        {
            float3 encoded = encodeResponse(response);
            if ((flags & 44u) == 44u) encoded.yz = stored.yz;
            responses[pixel] = float4(encoded, stored.w);
        }
    }

    // The mask of standing water, which mostly says so already.
    float4 mask = masks[pixel];
    float standsHere = changed ? 1.0f : 0.0f;
    [branch] if (mask.y != standsHere) masks[pixel] = float4(mask.x, standsHere, mask.zw);
}
