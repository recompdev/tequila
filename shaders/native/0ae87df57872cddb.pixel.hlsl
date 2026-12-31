// 0ae87df57872cddb, pixel: how much the air shimmers over each place of the picture, at 480 x 270, eased from picture to picture.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 0ae87df57872cddb.pixel.dxil shaders/native/0ae87df57872cddb.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -D QUAD_MASK=1 -Fo 0ae87df57872cddb.quad-mask-pixel.dxil shaders/native/0ae87df57872cddb.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 709de152824f218b
#else
// BINDS: 198e372dd249b485
#endif
//
// Each texel looks at one point of the full picture, so its reads lie far apart and are most of its cost. Form 0 reads every
// target and makes every term, also where a factor is nought: too near, sky, nothing by the title's setting, or no surface that
// could be wet. Here the depth and the stencil come first, and the rest only where it can still count.
#include "wet_surface.hlsli"

#ifdef QUAD_MASK
cbuffer User : register(b0) { uint4 userData[4]; }
#else
cbuffer User : register(b0) { uint4 userData[3]; }
#endif
cbuffer Haze : register(b128, space1) { float4 haze[4096]; }
cbuffer Eye : register(b129, space1) { float4 eye[4096]; }
SamplerState wrap : register(s0);
SamplerState volume : register(s1);
SamplerState smooth : register(s2);
ByteAddressBuffer scene : register(t128, space1);
ByteAddressBuffer views : register(t129, space1);
ByteAddressBuffer wind : register(t130, space1);
ByteAddressBuffer froxels : register(t131, space1);
Texture2D<float4> depths : register(t0, space2);
Texture2D<uint4> stencils : register(t1, space2);
Texture2D<float4> albedos : register(t2, space2);
Texture3D<float4> air : register(t3, space2);
Texture2D<float4> responses : register(t4, space2);
Texture2DArray<float4> noises : register(t5, space2);
Texture2D<float4> normals : register(t6, space2);
Texture2D<float4> before : register(t7, space2);

float3 unpackNormal(float4 texel)
{
    uint3 bytes = uint3(255.0f * texel.yzw);
    uint bits = bytes.x | (bytes.y << 8) | (bytes.z << 16);
    float2 xy = mad(0.0004884005f, float2(bits & 4095u, (bits >> 12) & 4095u), -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    return unitVector(float3(xy.x + select(xy.x >= 0.0f, -t, t), xy.y + select(xy.y >= 0.0f, -t, t), z));
}

// Whether a layer of its own covers the surface, by the material and the target's last channel.
bool hasLayer(uint material, float extra)
{
    uint flags = materialFlags[material];
    if ((flags & 0x21010u) == 0x21010u) return ((uint(255.0f * extra) >> 4) & 15u) != 0u;
    if ((flags & 0x8040u) == 0x8040u || (flags & 0x7201u) != 0u) return false;
    return extra > 0.0f && flags != 0u;
}

// Whether water stands on the ground here, as the pass for weathered surfaces has it.
bool wet(uint2 pixel, uint sceneBias, uint viewBias, uint windBias, float4 limits, float4 blend, float level, float3 place,
         float3 view, float facing)
{
    float2 velocity = wind.Load<float2>(160u + windBias);
    float3 height = wind.Load<float3>(172u + windBias);
    float time = scene.Load<float>(1544u + sceneBias);
    float2 tiling = scene.Load<float2>(1716u + sceneBias);
    float speed = mad(height.z - height.y, saturate(height.x * place.z), height.y);
    float2 uv = tiling.x * mad(blend.w, -(time * held2(velocity * speed)), place.xy);
    float noise = noises.SampleLevel(wrap, float3(uv, 0), 0).x;
    float3 n = depthNormal(depths, loadCamera(views, viewBias), pixel);
    float weight = saturate(((limits.z * saturate(mad(tiling.y, mad(noise, 2.0f, -1.0f), level))) * saturate(n.z)) * limits.x);
    return facing <= saturate(limits.y * weight) && saturate(dot3(n, view)) <= weight;
}

#ifndef QUAD_MASK
[earlydepthstencil]
#endif
float4 main(noperspective float4 position : SV_Position, float2 uv : TEXCOORD0) : SV_Target0
{
#ifdef QUAD_MASK
    uint base = userData[2].w;
    uint2 lane = uint2(position.xy) & 1u;
    if ((userData[base + 2u].z & (1u << (lane.x | (lane.y << 1)))) == 0u) discard;
    uint shifts = userData[base + 3u].x;
#else
    uint base = userData[2].z;
    uint shifts = userData[base + 2u].w;
#endif
    nought = base;
    uint viewBias = shifts & 12u;
    float2 size = views.Load<float2>(68u + viewBias);
    uint2 pixel = uint2(int2(size * uv));
    float4 lens = haze[base + 9u];
    float2 ndc = lens.xy * (haze[base + 11u].xy + mad(uv, float2(2.0f, -2.0f), float2(-1.0f, 1.0f)));
    float3 ray = mad(eye[base + 9u].xyz, ndc.y, eye[base + 8u].xyz * ndc.x) - eye[base + 10u].xyz;

    float z = depths.Load(int3(pixel, 0)).x;
    uint stencil = stencils.Load(int3(pixel, 0)).y;
    float distance = scale(lens.z, 1.0f / ((lens.w + 1.0f) - z));
    float3 place = mad(ray, distance, haze[base + 4u].xyz);
    float inverse = -rsqrt(dot3(ray, ray));
    float3 view = float3(scale(ray.x, inverse), scale(ray.y, inverse), scale(ray.z, inverse));

    float4 now = 0.0f;
    uint layer = stencil & 7u;
    bool behind = distance < scale(lens.z, 1.0f / (lens.w + 1.0f));
    [branch] if ((stencil & 136u) == 0u && (stencil & 3u) != 1u && (stencil & 23u) != 16u)
    {
        bool water = layer == 3u;
        float4 from = haze[base], to = haze[base + 1u], away = haze[base + 2u], gone = haze[base + 3u];
        float4 fall = haze[base + 15u], power = haze[base + 14u];
        float4 rise = float4(scale(distance - from.x, 1.0f / (to.x - from.x)), scale(distance - from.y, 1.0f / (to.y - from.y)),
                             scale(distance - from.z, 1.0f / (to.z - from.z)), scale(distance - from.w, 1.0f / (to.w - from.w)));
        float4 drop = float4(scale(distance - away.x, 1.0f / (gone.x - away.x)), scale(distance - away.y, 1.0f / (gone.y - away.y)),
                             scale(distance - away.z, 1.0f / (gone.z - away.z)), scale(distance - away.w, 1.0f / (gone.w - away.w)));
        float4 range = mad(-saturate(drop), select(away > 0.0f, 1.0f, 0.0f), 1.0f) * saturate(rise);
        float steep = saturate(mad(-inverseRange(water ? fall.w : fall.z), saturate(view.z), 1.0f));
        float4 amount = held4(haze[base + (water ? 13u : 12u)] * range) * steep;
        // (Under a power below nought a factor can be infinite, and nought times that is not nought.)
        [branch] if (any(amount != 0.0f) && (behind || power.w < 0.0f))
        {
            bool counts = true;
            float4 albedo = 0.0f;
            [branch] if (!water)
            {
                albedo = albedos.Load(int3(pixel, 0));
                float4 response = responses.Load(int3(pixel, 0));
                float4 packed = normals.Load(int3(pixel, 0));
                uint material = uint(255.0f * albedo.w);
                counts = !(layer == 0u && (material & 31u) == 0u && (material & 128u) != 0u) && !(layer == 4u && hasLayer(material & 31u, response.w));
                [branch] if (counts)
                {
                    uint sceneBias = (shifts & 3u) << 2;
                    float4 limits = scene.Load<float4>(1684u + sceneBias);
                    float4 blend = scene.Load<float4>(1700u + sceneBias);
                    float3 normal = unpackNormal(packed);
                    float3 shine = (response.xyz * response.xyz) * mad(-response.xyz, response.xyz, 2.0f);
                    float tone = saturate(scale(luminance(albedo.xyz) - blend.y, inverseRange(blend.z - blend.y)));
                    float level = mad(blend.x - 1.0f, tone, 1.0f) * mad(1.0f - limits.w, saturate(2.7027028f * (peak(shine) - 0.08f)), limits.w);
                    float toward = 0.0f;
                    if (power.w != 0.0f)
                    {
                        float low = saturate(dot3(normal, power.xyz)) - fall.x;
                        toward = power.w * log2(saturate(scale(low, inverseRange(fall.y - fall.x))));
                    }
                    float lit = exp2(toward);
                    amount = float4(scale(amount.x, lit), scale(amount.y, lit), scale(amount.z, lit), scale(amount.w, lit)) * level;
                    float facing = saturate(dot3(normal, view));
                    bool stands = false;
                    [branch] if (amount.w != 0.0f && mayBeWet(facing, limits.z * limits.x, limits.y))
                        stands = wet(pixel, sceneBias, viewBias, (shifts >> 2) & 12u, limits, blend, level, place, view, facing);
                    amount.w *= stands ? 1.0f : 0.0f;
                }
            }
            [branch] if (counts)
            {
                uint froxelBias = (shifts >> 4) & 12u;
                float2 slices = froxels.Load<float2>(592u + froxelBias);
                float slice = 0.0f;
                if (slices.x != 0.0f)
                    slice = slices.x * log2(mad(saturate(scale(distance, 1.0f / froxels.Load<float>(576u + froxelBias))), slices.y, 1.0f));
                now = (peak(air.SampleLevel(volume, float3(uv, slice), 0).xyz) * amount) * (behind ? 1.0f : 0.0f);
            }
        }
    }

    // Eased towards what the last picture had at this place.
    float4 row0 = haze[base + 5u], row1 = haze[base + 6u], row2 = haze[base + 7u], row3 = haze[base + 8u];
    float2 clip = row3.xy + mad(row2.xy, place.z, mad(row1.xy, place.y, row0.xy * place.x));
    float nearness = 1.0f / (row3.w + mad(row2.w, place.z, mad(row1.w, place.y, row0.w * place.x)));
    float2 there = mad(float2(scale(clip.x, nearness), scale(clip.y, nearness)), float2(0.5f, -0.5f), 0.5f);
    float4 last = now;
    [branch] if (!any(there < 0.0f) && !any(there > 1.0f)) last = before.Sample(smooth, there);
    return mad(haze[base + 10u], last - now, now);
}
