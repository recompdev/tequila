// BINDS: a5d7b90b4626ae78
// BINDS: 7e298cd268871ac2 (QUAD_MASK=1)
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo e5a6ec7657990b89.pixel.dxil shaders/native/e5a6ec7657990b89.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo e5a6ec7657990b89.quad-mask-pixel.dxil shaders/native/e5a6ec7657990b89.pixel.hlsl

// Deferred material, sun and clustered local lighting. Numbered values follow form 0.

cbuffer CB0 : register(b0, space0) { uint4 root[5]; };
cbuffer CB128 : register(b128, space1) { uint4 frame[4096]; };
cbuffer CB129 : register(b129, space1) { uint4 camera[4096]; };
SamplerState smp0 : register(s0, space0);
SamplerState smp1 : register(s1, space0);
SamplerState smp2 : register(s2, space0);
SamplerState smp3 : register(s3, space0);
SamplerState smp4 : register(s4, space0);
ByteAddressBuffer scene : register(t128, space1);
ByteAddressBuffer viewData : register(t129, space1);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer rimData : register(t130, space1);
ByteAddressBuffer exposureData : register(t131, space1);
ByteAddressBuffer sunData : register(t132, space1);
Texture2D<float4> materialTexture : register(t39, space2);
Texture2D<float4> tex36 : register(t36, space2);
Texture2D<float4> tex23 : register(t23, space2);
Texture2D<uint4> stencilTexture : register(t26, space2);
Texture2D<float4> tex35 : register(t35, space2);
Texture2D<float4> tex31 : register(t31, space2);
Texture2D<float4> tex41 : register(t41, space2);
Texture2D<float4> tex28 : register(t28, space2);
ByteAddressBuffer materialIDs : register(t6, space2);
ByteAddressBuffer materials : register(t5, space2);
Texture2D<float4> tex43 : register(t43, space2);
Texture2D<float4> tex30 : register(t30, space2);
Texture2D<float4> tex33 : register(t33, space2);
Texture2D<float4> tex27 : register(t27, space2);
Texture2D<float4> tex40 : register(t40, space2);
Texture2D<float4> tex24 : register(t24, space2);
Texture2D<float4> tex29 : register(t29, space2);
Texture2D<float4> tex21 : register(t21, space2);
Texture3D<float4> tex19 : register(t19, space2);
Buffer<float4> tex45 : register(t45, space2);
Texture2D<float4> tex15 : register(t15, space2);
Texture2D<float4> tex14 : register(t14, space2);
Texture2D<float4> tex34 : register(t34, space2);
Texture2D<float4> tex42 : register(t42, space2);
Texture2D<float4> tex44 : register(t44, space2);
Texture2D<float4> tex20 : register(t20, space2);
Texture2D<float4> tex18 : register(t18, space2);
Texture2DArray<float4> tex17 : register(t17, space2);
ByteAddressBuffer tex8 : register(t8, space2);
ByteAddressBuffer tex7 : register(t7, space2);
Texture1D<float4> tex22 : register(t22, space2);
Texture2D<float4> tex32 : register(t32, space2);
Texture3D<float4> tex9 : register(t9, space2);
Texture3D<float4> tex11 : register(t11, space2);
Texture3D<uint4> clusterWords : register(t16, space2);
ByteAddressBuffer lights : register(t0, space2);
ByteAddressBuffer shadowSlots : register(t4, space2);
Texture2D<uint4> shadowTiles : register(t12, space2);
Texture2D<uint4> shadowAtlas : register(t13, space2);
ByteAddressBuffer tex1 : register(t1, space2);
ByteAddressBuffer tex2 : register(t2, space2);
Texture2D<float4> tex10 : register(t10, space2);
ByteAddressBuffer tex3 : register(t3, space2);
Texture2D<float4> tex38 : register(t38, space2);
Texture2D<float4> tex25 : register(t25, space2);
Texture2D<float4> tex37 : register(t37, space2);

#include "tiled_cube.hlsli"

// Constant tiles contain a byte. Indirect tiles address 8x8 texels, either
// one byte per texel or two adjacent four-bit values in the same byte.
float readShadow(uint id, uint2 pixel, uint shifts, uint packed, uint columns)
{
    uint bias = (shifts >> 20u) & 12u;
    int2 offset = asint(shadowSlots.Load2((id << 3u) + bias) + pixel);
    uint code = shadowTiles.Load(int3(offset / 8, 0)).x;
    if (code <= 255u)
    {
        precise float inv = 1.0f / (packed != 0u ? 15.0f : 255.0f);
        return float(code) * inv;
    }

    uint index = code - 256u;
    uint row = index / max(columns, 1u);
    // For zero columns the saturated reciprocal estimate gets two increments.
    if (columns == 0u) row = max(index, 1u) + 1u;
    uint column = index - row * columns;
    uint2 uv = uint2((column << (3u - packed)) + ((pixel.x & 7u) >> packed),
                     (row << 3u) | (pixel.y & 7u));
    uint bits = shadowAtlas.Load(int3(uv, 0)).x;
    if (packed != 0u)
        return float((bits >> ((pixel.x & 1u) << 2u)) & 15u) * asfloat(0x3d888889u);
    return float(bits) * asfloat(0x3b808081u);
}

// Decode the octahedral normal from two 12-bit fields. The fold is applied
// to XY only. The squared length follows the original Y, X, Z order.
float3 unpackNormal(float3 channels)
{
    uint3 bytes = uint3(255.0f * channels);
    uint low = (bytes.y << 8u) | bytes.x;
    uint high = ((bytes.z << 16u) | low) >> 12u;
    float2 xy = mad(0.0004884005f, float2(uint2(low, high) & 4095u), -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float fold = saturate(-z);
    xy = select(xy >= 0.0f, -fold, fold) + xy;
    float len2 = mad(z, z, mad(xy.x, xy.x, xy.y * xy.y));
    return float3(xy, z) * rsqrt(max(len2, 1.1754944e-38f));
}

float3 lightAxis(uint xy, uint z)
{
    float3 d = f16tof32(uint3(xy, xy >> 16u, z));
    float len2 = mad(d.z, d.z, mad(d.y, d.y, d.x * d.x));
    return d * rsqrt(max(len2, 1.1754944e-38f));
}

float clipFactor(uint base, float3 delta)
{
    uint count = min(lights.Load(base + 60u) >> 24u, 128u);
    float result = 1.0f;
    [loop] for (uint i = 0u; i < count; ++i)
    {
        float4 plane = lights.Load<float4>(base + 160u + i * 32u);
        float d = mad(-delta.z, plane.z, mad(-delta.x, plane.x, -delta.y * plane.y));
        float weight = saturate(d + plane.w);
        result = (weight * weight) * result;
    }
    return result;
}

struct Output
{
    float4 color : SV_Target0;
    uint bits : SV_Target1;
};

Output main(noperspective float4 position : SV_Position)
{
    Output output = (Output)0;
    uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    uint rootOffset = root[4].x;
    uint quadBit = (pixel.x & 1u) | ((pixel.y & 1u) << 1u);
    if (((root[rootOffset + 3u].w >> quadBit) & 1u) == 0u) discard;
    uint shifts = root[rootOffset + 4u].y;
#else
    uint rootOffset = root[3].w;
    uint shifts = root[rootOffset + 4u].x;
#endif
    uint4 tables = root[(2u + rootOffset)];
    uint v16 = pixel.y >> 4u;
    float v17 = float(pixel.y);
    float v18 = float(pixel.x);

    // Decode the material channels and reconstruct the view direction.
    float4 material = materialTexture.Load(int3(pixel.x, pixel.y, 0u));
    uint sceneBias = (shifts & 3u) << 2u;
    float4 viewport = scene.Load<float4>((68u + sceneBias));
    uint viewBias = shifts & 12u;
    uint2 v43 = viewData.Load2((900u + viewBias));
    uint v47 = viewData.Load((1804u + viewBias));
    float4 materialLayer = tex36.Load(int3(pixel.x, pixel.y, 0u));
    float4 v57 = tex23.Load(int3(pixel.x, pixel.y, 0u));
    uint surfaceFlags = asuint(v57.y);
    uint4 v65 = stencilTexture.Load(int3(min((v43.x + 0xffffffffu), pixel.x), min((v43.y + 0xffffffffu), v16), 0u));
    float4 depthSample = tex35.Load(int3(pixel.x, pixel.y, 0u));
    float4 v73 = tex31.Load(int3(pixel.x, pixel.y, 0u));
    float4 v78 = tex41.Load(int3(pixel.x, pixel.y, 0u));
    float4 albedo = tex28.Load(int3(pixel.x, pixel.y, 0u));
    float3 v91 = scene.Load<float3>((16u + sceneBias));
    float4 v96 = scene.Load<float4>((28u + sceneBias));
    float4 v102 = scene.Load<float4>((44u + sceneBias));
    bool v108 = (v47 & 0x200000u) == 0u;
    float3 normal = unpackNormal(material.yzw);
    float pixelCenterX = 0.5f + v18;
    float v145 = mad((-v73.x), v73.x, 2.0f);
    float pixelCenterY = 0.5f + v17;
    float v153 = mad((pixelCenterX + pixelCenterX), viewport.z, -1.0f);
    float v154 = v73.x * v73.x;
    float v157 = mad((-(pixelCenterY + pixelCenterY)), viewport.w, 1.0f);
    uint v163 = (surfaceFlags >> 3u) & 1u;
    uint materialID = (uint((255.0f * materialLayer.w)) << 8u) | uint((255.0f * materialLayer.z));
    float v166 = mad(v96.x, v153, mad(v96.y, v157, v96.z));
    float v167 = mad(v96.w, v153, mad(v102.x, v157, v102.y));
    float v168 = mad(v91.x, v153, mad(v157, v91.y, v91.z));

    uint v316;
    if (v108)
    {
        v316 = 0u;
    }
    else
    {
        uint v272 = 7u & surfaceFlags;
        bool v273 = 2u == v272;

        uint v282;
        if (v273)
        {
            v282 = asuint(float(((uint((255.0f * albedo.w)) >> 7u) & 1u)));
        }
        else
        {
            v282 = v272;
        }

        uint v313;
        if (v273)
        {
            v313 = v282;
        }
        else
        {
            if ((1u == (3u & surfaceFlags)) || (0u == v282))
            {
                uint v293 = (shifts >> 16u) & 12u;
                uint v297 = materialIDs.Load((min(((materialID * 48u) + 12u), (0x7fffffc0u - v293)) + v293));
                uint v305 = materials.Load(((((v297 >> 16u) << 5u) + 24u) + ((shifts >> 18u) & 12u)));
                v313 = asuint((0.003921569f * float((v305 & 255u))));
            }
            else
            {
                v313 = 0u;
            }
        }
        v316 = v313;
    }
    bool v322 = 0u != (v65.x & (1u << (15u & pixel.y)));
    float v323 = v102.w - v102.z;
    float v324 = v102.w * v102.z;
    float v325 = asfloat((0x7fffffffu & asuint(depthSample.x)));
    bool v329 = v324 == 0.0f;
    float depth = select(v329, 0.0f, (v324 * rcp(mad(v323, v325, v102.z))));
    float3 surface = depth * float3(v168, v166, v167);

    uint eyeView = descriptors.Load((((tables.y >> 5u) << 2u) + 48u));
    bool packedEye = asint(eyeView) < 0;
    ByteAddressBuffer eyeData = ResourceDescriptorHeap[min(select(packedEye, 606783u, (eyeView & 0xfffffffu)), 999999u)];
    float3 eye = eyeData.Load<float3>((select(packedEye, (eyeView << 4u), 0u) + 192u));
    float v404;
    if (v322)
    {
        uint4 v353 = frame[(147u + rootOffset)];
        float v355 = asfloat(v353.x);

        uint v365;
        if ((v355 < -1.0f) || (v355 > -1.0f))
        {
            v365 = v353.x;
        }
        else
        {
            uint4 v361 = frame[(116u + rootOffset)];
            v365 = v361.w;
        }
        float4 v366 = tex43.Load(int3(pixel.x, pixel.y, 0u));
        float4 v368 = tex30.Load(int3(pixel.x, pixel.y, 0u));

        uint v393;
        if ((0.0f < v368.x) || (0.0f < v366.x))
        {
            bool v375 = v368.x > v366.x;

            uint v382;
            if (v375)
            {
                uint v379 = viewData.Load((880u + viewBias));
                v382 = v379;
            }
            else
            {
                v382 = 0xc47a0000u;
            }
            if (v375)
            {
                v393 = v382;
            }
            else
            {
                v393 = asuint(mad(select(v329, 0.0f, (v324 * rcp(mad(v323, v366.x, v102.z)))), v167, (-eye.z)));
            }
        }
        else
        {
            v393 = 0xc47a0000u;
        }
        float v394 = asfloat(v393);
        v404 = max(((eye.z - surface.z) + asfloat(select(((-1000.0f < v394) || (-1000.0f > v394)), v393, v365))), 0.0001f);
    }
    else
    {
        v404 = 0.0f;
    }
    float v406 = 0.70710677f * v78.x;
    uint v407 = asuint(v406);
    float v408 = mad(v78.z, 2.0f, -1.0f);
    float v409 = mad(v78.w, 2.0f, -1.0f);
    uint v411 = uint((255.0f * v78.y));
    uint v418 = asuint(sqrt(saturate(mad((-v406), v406, 1.0f))));
    float v420 = (1.0f - abs(v408)) - abs(v409);
    uint v425 = asuint(saturate((-v420)));
    float v426 = select((0.0f <= normal.z), 1.0f, -1.0f);
    bool v428 = 1u == ((v411 >> 4u) & 1u);
    uint v430 = v425 ^ 0x80000000u;
    float v432 = rcp((v426 + normal.z));
    uint v433 = select(v428, v407, v418);
    uint v434 = select(v428, v418, v407);
    float v437 = asfloat(select((0.0f <= v409), v430, v425)) + v409;
    uint4 v457 = frame[(115u + rootOffset)];
    uint4 v465 = frame[(116u + rootOffset)];
    float v471 = select((normal.y == 0.0f), 0.0f, (v432 * normal.y));
    float v472 = v426 * normal.x;
    float v474 = asfloat(select((0.0f <= v408), v430, v425)) + v408;
    float v480 = v471 * normal.x;
    float v481 = asfloat(select((1u == ((v411 >> 5u) & 1u)), (v434 ^ 0x80000000u), v434));
    float v492 = surface.x - eye.x;
    float v493 = surface.y - eye.y;
    float v495 = rsqrt(max(mad(v420, v420, mad(v474, v474, (v437 * v437))), 1.1754944e-38f));
    float v498 = asfloat(select((1u == ((v411 >> 6u) & 1u)), (v433 ^ 0x80000000u), v433));
    float v499 = mad(v480, v498, (mad((v472 * normal.x), v432, -1.0f) * v481));
    float v500 = mad(mad(v471, normal.y, (-v426)), v498, ((v481 * v426) * v480));
    float v502 = mad(v498, normal.y, (v481 * v472));
    float v503 = v474 * v495;
    float v504 = v437 * v495;
    float v505 = v495 * v420;
    float v506 = (21.523449f * v154) * v145;

    uint v627, v628, v629, v630, v631;
    uint v632;
    if ((v457.w & 8u) == 0u)
    {
        v627 = v457.z;
        v628 = v457.y;
        v629 = v457.x;
        v630 = v465.x;
        v631 = v465.y;
        v632 = v465.z;
    }
    else
    {
        uint v513 = descriptors.Load((((tables.x >> 5u) << 2u) + 720u));
        bool v515 = asint(v513) < 0;
        uint v519 = select(v515, (v513 << 4u), 0u);
        ByteAddressBuffer v522 = ResourceDescriptorHeap[min(select(v515, 606783u, (v513 & 0xfffffffu)), 999999u)];
        float4 v523 = v522.Load<float4>(v519);
        float4 v529 = v522.Load<float4>((v519 + 16u));
        float v535 = v492 - v529.x;
        float v537 = v492 - v523.x;
        float v540 = v529.w * 0.5f;
        float v544 = select((v535 == 0.0f), 0.0f, (v535 * rcp(v529.z)));
        float v547 = mad((-(v493 - v529.y)), rcp(v529.w), 1.0f);
        float v550 = select((v537 == 0.0f), 0.0f, (v537 * rcp(v523.z)));
        float v552 = mad((-(v493 - v523.y)), rcp(v523.w), 1.0f);
        float4 v553 = tex33.SampleLevel(smp0, float2(v544, v547), 0.0f);
        float v558 = v529.z * 0.5f;
        float4 v559 = tex27.SampleLevel(smp0, float2(v550, v552), 0.0f);
        float4 v564 = tex40.SampleLevel(smp0, float2(v544, v547), 0.0f);
        float4 v569 = tex24.SampleLevel(smp0, float2(v550, v552), 0.0f);
        float v580 = abs(((v492 - v558) - v529.x));
        float v585 = abs(((v493 - v540) - v529.y));
        float v588 = select((v585 == 0.0f), 0.0f, (v585 * rcp(v540)));
        float v590 = max(saturate(select((v580 == 0.0f), 0.0f, (v580 * rcp(v558)))), saturate(v588));
        float v593 = saturate((5.0000005f * (-0.8f + v590)));
        float v596 = (v593 * v593) * mad(-2.0f, v593, 3.0f);
        float v607 = mad(v596, (v559.w - v553.w), v553.w);
        float v609 = mad(v596, (v569.w - v564.w), v564.w);
        v627 = asuint((mad(v596, (v559.z - v553.z), v553.z) * v607));
        v628 = asuint((mad(v596, (v559.y - v553.y), v553.y) * v607));
        v629 = asuint((mad(v596, (v559.x - v553.x), v553.x) * v607));
        v630 = asuint((mad(v596, (v569.x - v564.x), v564.x) * v609));
        v631 = asuint((mad(v596, (v569.y - v564.y), v564.y) * v609));
        v632 = asuint((mad(v596, (v569.z - v564.z), v564.z) * v609));
    }

    uint v662, v663, v664, v665, v666;
    uint v667;
    if ((v457.w & 40u) != 40u)
    {
        v662 = v627;
        v663 = v628;
        v664 = v629;
        v665 = v630;
        v666 = v631;
        v667 = v632;
    }
    else
    {
        v662 = asuint((asfloat(v457.z) * asfloat(v627)));
        v663 = asuint((asfloat(v457.y) * asfloat(v628)));
        v664 = asuint((asfloat(v457.x) * asfloat(v629)));
        v665 = asuint((asfloat(v465.x) * asfloat(v630)));
        v666 = asuint((asfloat(v465.y) * asfloat(v631)));
        v667 = asuint((asfloat(v465.z) * asfloat(v632)));
    }

    uint v708, v709, v710, v711, v712;
    uint v713;
    if ((v457.w & 16u) == 0u)
    {
        v708 = v662;
        v709 = v663;
        v710 = v664;
        v711 = v665;
        v712 = v666;
        v713 = v667;
    }
    else
    {
        float4 v672 = asfloat(frame[(112u + rootOffset)]);
        float4 v678 = asfloat(frame[(113u + rootOffset)]);
        float v682 = asfloat(v664);
        float v684 = asfloat(v663);
        float v686 = asfloat(v662);
        float v688 = asfloat(v665);
        float v690 = asfloat(v666);
        float v692 = asfloat(v667);
        v708 = asuint(mad(v672.w, (v672.z - v686), v686));
        v709 = asuint(mad(v672.w, (v672.y - v684), v684));
        v710 = asuint(mad(v672.w, (v672.x - v682), v682));
        v711 = asuint(mad(v672.w, (v678.x - v688), v688));
        v712 = asuint(mad(v672.w, (v678.y - v690), v690));
        v713 = asuint(mad(v672.w, (v678.z - v692), v692));
    }
    float v714 = 1.0f - material.x;
    float v716 = float((15u & v411));
    float v722 = max(0.0f, (15.0f * albedo.z));
    float v723 = rsqrt(mad(v167, v167, mad(v168, v168, (v166 * v166))));
    float v730 = max(asfloat(v713), asfloat(v708));
    float v731 = log2(max(1e-07f, albedo.z));
    float v733 = mad(v500, normal.z, (-(v502 * normal.y)));
    float v736 = select((v166 == 0.0f), 0.0f, (v723 * v166));
    float v739 = select((v168 == 0.0f), 0.0f, (v723 * v168));
    float v742 = select((v167 == 0.0f), 0.0f, (v723 * v167));
    float v744 = mad(v499, normal.y, (-(v500 * normal.x)));
    float v746 = v736 * normal.y;
    float v749 = max(asfloat(v712), asfloat(v709));
    float v753 = max(asfloat(v711), asfloat(v710));
    float v754 = -v739;
    float v759 = -v742;
    float v760 = mad(v759, v502, mad(v754, v499, (-(v736 * v500))));
    float v762 = mad(v742, normal.z, mad(v739, normal.x, v746)) * 2.0f;
    float v763 = v760 * v760;
    float v769 = mad(v723, v168, (-(v762 * normal.x)));
    float v771 = mad(v723, v166, (-(v762 * normal.y)));
    float v773 = mad(v723, v167, (-(v762 * normal.z)));
    float4 v774 = tex29.SampleLevel(smp0, float2(saturate(v763), 0.5f), 0.0f);
    float v778 = mad(albedo.x, 0.05859375f, 0.001953125f);
    float v779 = floor(v722);
    float v780 = frac(v722);
    float v782 = select((v780 >= 1.0f), 0.99999994f, v780);
    float v783 = mad(albedo.y, 0.9375f, 0.03125f);
    float v789 = log2(max(1e-07f, albedo.x));
    float4 v790 = tex21.SampleLevel(smp1, float2(mad(0.0625f, v779, v778), v783), 0.0f);
    float4 v794 = tex21.SampleLevel(smp1, float2(mad(0.0625f, (1.0f + v779), v778), v783), 0.0f);
    float v798 = mad(0.026666667f, v716, 0.5f);
    float v800 = log2(max(1e-07f, albedo.y));
    float4 v801 = tex19.SampleLevel(smp0, float3(albedo.z, v798, v714), 0.0f);
    float4 v803 = tex19.SampleLevel(smp0, float3(albedo.y, v798, v714), 0.0f);
    float4 v805 = tex19.SampleLevel(smp0, float3(albedo.x, v798, v714), 0.0f);
    float v808 = mad(v502, normal.x, (-(v499 * normal.z)));
    float v817 = rsqrt(max(mad(v744, v744, mad(v733, v733, (v808 * v808))), 1.1754944e-38f));
    float v818 = v817 * v744;
    float v820 = -v774.w;
    float v826 = mad((v774.y - v774.x), select((0.0f < v404), 1.0f, 0.0f), v774.x);
    float v827 = exp2(((0.04785012f * (v789 * v789)) * v820));
    float v828 = v817 * v808;
    bool v829 = 5u == (7u & surfaceFlags);
    float v830 = 1.0f - v826;
    float v831 = exp2(((0.04785012f * (v731 * v731)) * v820));
    float v832 = v817 * v733;
    float v834 = v830 * v830;
    float v835 = exp2(((0.04785012f * (v800 * v800)) * v820));
    float v837 = mad((-v760), v760, 1.0f);
    float v838 = -v826;
    bool v843 = v826 == 0.0f;
    float v844 = select(v843, 0.0f, (v826 * v827));
    float v848 = select(v829, normal.y, v504);
    float v853 = select(v843, 0.0f, (v826 * v835));
    float v855 = select(v843, 0.0f, (v826 * v831));
    bool v857 = v834 == 0.0f;
    float v858 = select(v857, 0.0f, (v834 * v831));
    float v862 = select(v857, 0.0f, (v834 * v827));
    float v864 = select(v857, 0.0f, (v834 * v835));
    float v866 = select(v829, normal.x, v503);
    float v872 = mad(v759, v818, mad(v754, v832, (-(v736 * v828))));
    float v874 = v844 * v862;
    float v876 = v855 * v858;
    float v877 = v853 * v864;
    float v879 = select(v829, normal.z, v505);
    float v882 = mad(v759, normal.z, mad(v754, normal.x, (-v746)));
    float v892 = mad(v714, 0.55999994f, 0.34f);
    float v893 = mad(v714, 0.35000002f, 0.65f);
    float v894 = max(0.001f, (v714 * v714));
    float v895 = select(v322, 0.005835262f, 0.046460956f);
    float v896 = max(0.5f, saturate(v506)) * v895;
    float v897 = surface.z - eye.z;
    float v899 = min(max(mad(v759, v879, mad(v754, v866, (-(v736 * v848)))), 0.0001f), 1.0f);
    float v901 = max(0.0001f, abs(v882));
    float v903 = min(max((v872 * rsqrt(max(1.1920929e-07f, v837))), -1.0f), 1.0f);
    float v904 = 0.31830987f * mad((v794.z - v790.z), v782, v790.z);
    float v905 = 0.31830987f * mad((v794.y - v790.y), v782, v790.y);
    float v906 = 0.31830987f * mad((v794.x - v790.x), v782, v790.x);
    float v907 = (v855 * v876) * rcp(max(0.0001f, mad(v838, v831, 1.0f)));
    float v908 = (v853 * v877) * rcp(max(0.0001f, mad(v838, v835, 1.0f)));
    float v909 = (v844 * v874) * rcp(max(0.0001f, mad(v838, v827, 1.0f)));

    uint settingsView = descriptors.Load((((tables.x >> 5u) << 2u) + 712u));
    bool packedSettings = asint(settingsView) < 0;
    uint settingsBase = select(packedSettings, (settingsView << 4u), 0u);
    ByteAddressBuffer settings = ResourceDescriptorHeap[min(select(packedSettings, 606783u, (settingsView & 0xfffffffu)), 999999u)];

    // The material record controls all three late lighting paths. Resolve
    // it once and keep the no-material sentinel out of the ID buffer.
    uint materialBase = 0u;
    uint materialFlags = 0u;
    float reflectionScale = 0.0f;
    if (materialID != 65535u)
    {
        uint idBias = (shifts >> 16u) & 12u;
        uint id = materialIDs.Load(min(materialID * 48u + 12u, 0x7fffffc0u - idBias) + idBias);
        materialBase = ((id >> 16u) << 5u) + ((shifts >> 18u) & 12u);
        materialFlags = materials.Load(materialBase + 4u);
        reflectionScale = settings.Load<float>(settingsBase + 492u);
    }
    float materialReflection = select((materialFlags & 4u) != 0u, reflectionScale, 0.0f);
    uint v966 = settings.Load((settingsBase + 48u));

    float v1145;
    if (v966 == 0u)
    {
        v1145 = 0.0f;
    }
    else
    {
        uint v975 = (uint(viewport.x) + 15u) >> 4u;
        uint v980 = (v975 * v16) + (pixel.x >> 4u);
        float4 v983 = tex45.Load(min((v980 + ((((uint(viewport.y) + 15u) >> 4u) * v975) << 1u)), 0x7ffffffu));
        float4 v986 = tex15.Load(int3(pixel.x, pixel.y, 0u));
        float v988 = v986.x * v986.x;

        float v1142;
        if (1u == ((asuint(v983.x) >> 14u) & 1u))
        {
            uint v993 = 0xffffffffu + pixel.x;
            uint v994 = 0xffffffffu + pixel.y;
            uint v995 = 1u + pixel.x;
            uint v996 = 1u + pixel.y;
            uint v997 = 0xfffffffeu + pixel.x;
            uint v998 = 0xfffffffeu + pixel.y;
            uint v999 = 2u + pixel.y;
            uint v1000 = 0xfffffffcu + pixel.x;
            uint v1001 = 4u + pixel.x;
            uint v1002 = 0xfffffffcu + pixel.y;
            uint v1003 = 4u + pixel.y;
            float v1004 = 0.00275f * v325;
            float4 v1005 = tex14.Load(int3(v993, v994, 0u));
            float4 v1007 = tex14.Load(int3(v995, v994, 0u));
            float4 v1009 = tex15.Load(int3(v993, v994, 0u));
            float4 v1011 = tex14.Load(int3(v993, v996, 0u));
            float4 v1013 = tex15.Load(int3(v995, v994, 0u));
            float4 v1015 = tex14.Load(int3(v995, v996, 0u));
            float4 v1017 = tex15.Load(int3(v993, v996, 0u));
            float4 v1019 = tex14.Load(int3(v997, pixel.y, 0u));
            float4 v1021 = tex15.Load(int3(v995, v996, 0u));
            uint v1023 = 2u + pixel.x;
            float4 v1024 = tex14.Load(int3(v1023, pixel.y, 0u));
            float4 v1026 = tex15.Load(int3(v997, pixel.y, 0u));
            float4 v1028 = tex14.Load(int3(pixel.x, v998, 0u));
            float4 v1030 = tex15.Load(int3(v1023, pixel.y, 0u));
            float4 v1032 = tex14.Load(int3(pixel.x, v999, 0u));
            float4 v1034 = tex15.Load(int3(pixel.x, v998, 0u));
            float4 v1036 = tex14.Load(int3(v1000, pixel.y, 0u));
            float4 v1038 = tex15.Load(int3(pixel.x, v999, 0u));
            float4 v1040 = tex14.Load(int3(v1001, pixel.y, 0u));
            float4 v1042 = tex15.Load(int3(v1000, pixel.y, 0u));
            float4 v1044 = tex14.Load(int3(pixel.x, v1002, 0u));
            float4 v1046 = tex15.Load(int3(v1001, pixel.y, 0u));
            float4 v1048 = tex14.Load(int3(pixel.x, v1003, 0u));
            float4 v1050 = tex15.Load(int3(pixel.x, v1002, 0u));
            float4 v1052 = tex15.Load(int3(pixel.x, v1003, 0u));
            bool v1057 = abs((v1005.x - v325)) < v1004;
            float v1059 = select(v1057, 2.0f, 1.0f);
            bool v1061 = abs((v1007.x - v325)) < v1004;
            float v1062 = select(v1057, mad(v1009.x, v1009.x, v988), v988);
            bool v1067 = abs((v1011.x - v325)) < v1004;
            float v1068 = select(v1061, (1.0f + v1059), v1059);
            float v1069 = select(v1061, mad(v1013.x, v1013.x, v1062), v1062);
            bool v1074 = abs((v1015.x - v325)) < v1004;
            float v1075 = select(v1067, (1.0f + v1068), v1068);
            float v1076 = select(v1067, mad(v1017.x, v1017.x, v1069), v1069);
            bool v1080 = abs((v1019.x - v325)) < v1004;
            float v1081 = select(v1074, (1.0f + v1075), v1075);
            float v1084 = select(v1074, mad(v1021.x, v1021.x, v1076), v1076);
            float v1086 = select(v1080, (1.0f + v1081), v1081);
            bool v1089 = abs((v1024.x - v325)) < v1004;
            float v1091 = select(v1080, mad(v1026.x, v1026.x, v1084), v1084);
            float v1093 = select(v1089, (1.0f + v1086), v1086);
            bool v1096 = abs((v1028.x - v325)) < v1004;
            float v1098 = select(v1089, mad(v1030.x, v1030.x, v1091), v1091);
            float v1100 = select(v1096, (1.0f + v1093), v1093);
            bool v1103 = abs((v1032.x - v325)) < v1004;
            float v1105 = select(v1096, mad(v1034.x, v1034.x, v1098), v1098);
            float v1107 = select(v1103, (1.0f + v1100), v1100);
            bool v1110 = abs((v1036.x - v325)) < v1004;
            float v1112 = select(v1103, mad(v1038.x, v1038.x, v1105), v1105);
            float v1114 = select(v1110, (1.0f + v1107), v1107);
            bool v1117 = abs((v1040.x - v325)) < v1004;
            float v1119 = select(v1110, mad(v1042.x, v1042.x, v1112), v1112);
            float v1121 = select(v1117, (1.0f + v1114), v1114);
            bool v1124 = abs((v1044.x - v325)) < v1004;
            float v1126 = select(v1117, mad(v1046.x, v1046.x, v1119), v1119);
            float v1128 = select(v1124, (1.0f + v1121), v1121);
            bool v1131 = abs((v1048.x - v325)) < v1004;
            float v1133 = select(v1124, mad(v1050.x, v1050.x, v1126), v1126);
            float v1137 = select(v1131, mad(v1052.x, v1052.x, v1133), v1133);
            v1142 = select((v1137 == 0.0f), 0.0f, (v1137 * rcp(select(v1131, (1.0f + v1128), v1128))));
        }
        else
        {
            v1142 = v988;
        }
        v1145 = v1142;
    }
    float4 v1147 = asfloat(camera[(33u + rootOffset)]);
    float4 v1153 = asfloat(camera[(34u + rootOffset)]);
    float4 v1159 = asfloat(camera[(35u + rootOffset)]);
    uint v1168 = (shifts >> 2u) & 12u;
    float2 v1170 = rimData.Load<float2>((580u + v1168));
    float v1179 = v1147.w + mad(v1147.z, surface.z, mad(v1147.y, surface.y, (v1147.x * surface.x)));
    float v1180 = v1153.w + mad(v1153.z, surface.z, mad(v1153.y, surface.y, (v1153.x * surface.x)));
    float v1181 = v1159.w + mad(v1159.z, surface.z, mad(v1159.y, surface.y, (v1159.x * surface.x)));
    float v1182 = mad(v1179, 2.0f, -1.0f);
    float v1183 = mad(v1180, 2.0f, -1.0f);

    float v1206, v1207, v1208, v1209;
    if ((abs(v1183) > 1.0f) || (abs(v1182) > 1.0f))
    {
        v1206 = 1.0f;
        v1207 = 0.0f;
        v1208 = 0.0f;
        v1209 = 0.0f;
    }
    else
    {
        float4 v1194 = tex34.SampleLevel(smp0, float2(v1179, v1180), 1.0f);
        float v1200 = max(asfloat((0x7fffffffu & asuint(v1182))), asfloat((0x7fffffffu & asuint(v1183))));
        v1206 = saturate((10.0f * (-0.9f + v1200)));
        v1207 = v1194.x;
        v1208 = v1194.y;
        v1209 = v1194.z;
    }
    uint v1219 = asuint(int(viewport.x)) + 0xffffffffu;
    uint v1220 = asuint(int(viewport.y)) + 0xffffffffu;
    uint v1226 = asuint(max(0, asint(asuint(min(asint(v1219), asint((0xfffffffeu + pixel.x)))))));
    uint v1227 = asuint(max(0, asint(asuint(min(asint(v1220), asint((0xfffffffeu + pixel.y)))))));
    uint v1228 = asuint(max(0, asint(asuint(min(asint(v1219), asint((0xffffffffu + pixel.x)))))));
    uint v1230 = asuint(max(0, asint(asuint(min(asint(v1219), asint((1u + pixel.x)))))));
    float4 v1233 = tex14.Load(int3(v1228, v1227, 0u));
    float4 v1235 = tex14.Load(int3(v1226, v1227, 0u));
    float4 v1237 = tex14.Load(int3(v1230, v1227, 0u));
    uint v1239 = asuint(max(0, asint(asuint(min(asint(v1219), asint((2u + pixel.x)))))));
    uint v1240 = asuint(max(0, asint(asuint(min(asint(v1220), asint((0xffffffffu + pixel.y)))))));
    float4 v1242 = tex14.Load(int3(v1239, v1227, 0u));
    float4 v1244 = tex14.Load(int3(v1226, v1240, 0u));
    float4 v1246 = tex14.Load(int3(v1228, v1240, 0u));
    float4 v1248 = tex14.Load(int3(v1230, v1240, 0u));
    float4 v1250 = tex14.Load(int3(v1239, v1240, 0u));
    uint v1255 = asuint(max(0, asint(asuint(min(asint(v1220), asint((1u + pixel.y)))))));
    float v1257 = select((v325 >= v1235.x), 0.20961143f, 0.0f);
    float v1260 = select((v325 >= v1237.x), 0.37660348f, 0.0f);
    float v1261 = (select((v325 >= v1233.x), 0.37660348f, 0.0f) + v1257) + v1260;
    float v1268 = select((v325 >= v1244.x), 0.37660348f, 0.0f);
    float v1269 = (v1261 + select((v325 >= v1242.x), 0.20961143f, 0.0f)) + v1268;
    uint v1271 = asuint(max(0, asint(asuint(min(asint(v1220), asint((2u + pixel.y)))))));
    float4 v1275 = tex14.Load(int3(v1228, v1255, 0u));
    float4 v1277 = tex14.Load(int3(v1226, v1255, 0u));
    float4 v1279 = tex14.Load(int3(v1239, v1255, 0u));
    float4 v1281 = tex14.Load(int3(v1230, v1255, 0u));
    float4 v1283 = tex14.Load(int3(v1228, v1271, 0u));
    float4 v1285 = tex14.Load(int3(v1226, v1271, 0u));
    float4 v1287 = tex14.Load(int3(v1239, v1271, 0u));
    float4 v1289 = tex14.Load(int3(v1230, v1271, 0u));
    float v1291 = select((v325 >= v1248.x), 0.6766339f, 0.0f);
    float v1292 = (v1269 + select((v325 >= v1246.x), 0.6766339f, 0.0f)) + v1291;
    float4 v1293 = tex42.Load(int3(pixel.x, pixel.y, 0u));
    float2 v1296 = settings.Load<float2>((settingsBase + 472u));
    float v1304 = select((v325 >= v1277.x), 0.37660348f, 0.0f);
    float v1305 = (v1292 + select((v325 >= v1250.x), 0.37660348f, 0.0f)) + v1304;
    float v1310 = select((v325 >= v1281.x), 0.6766339f, 0.0f);
    float v1311 = (v1305 + select((v325 >= v1275.x), 0.6766339f, 0.0f)) + v1310;
    float v1316 = select((v325 >= v1285.x), 0.20961143f, 0.0f);
    float v1317 = (v1311 + select((v325 >= v1279.x), 0.37660348f, 0.0f)) + v1316;
    float v1324 = select((v325 >= v1289.x), 0.37660348f, 0.0f);
    float v1325 = (v1317 + select((v325 >= v1283.x), 0.37660348f, 0.0f)) + v1324;
    float v1330 = 0.15248993f * (v1325 + select((v325 >= v1287.x), 0.20961143f, 0.0f));
    float v1338 = saturate((exp2((-1.442695f * min(v1209, max(0.0f, mad(v1208, v1181, (-v1207)))))) + v1170.y));
    float v1340 = exp2((log2(((0.06666667f * v716) * saturate(v1330))) * 0.5f));
    float v1342 = mad((v1170.x - v1338), v1206, v1338);
    float v1344 = max(select((1u == v163), 1.0f, 0.0f), v1293.x);
    float v1345 = mad(v1340, 1.4000001f, 0.3f);

    float v1895;
    uint v1896;
    if ((v1296.y <= 0.0f) && (v1296.x <= 0.0f))
    {
        v1895 = 0.0f;
        v1896 = 0u;
    }
    else
    {
        // Resolve the filtered shadow and the two projection paths.
        float4 v1352 = tex44.GatherRed(smp0, float2((viewport.z * (1.0f + v18)), (viewport.w * (1.0f + v17))));
        uint v1354 = asuint(v1352.x);
        uint v1356 = asuint(v1352.y);
        uint v1358 = asuint(v1352.z);
        uint v1360 = asuint(v1352.w);
        float v1366 = saturate((0.032258064f * float(((v1354 >> 6u) & 31u))));
        float v1369 = saturate((0.032258064f * float(((v1356 >> 6u) & 31u))));
        uint v1370 = (v1360 >> 11u) & 31u;
        float v1375 = saturate((0.032258064f * float(((v1358 >> 6u) & 31u))));
        float v1380 = saturate((0.032258064f * float(((v1360 >> 6u) & 31u))));
        float v1385 = saturate((0.032258064f * float(((v1354 >> 11u) & 31u))));
        float v1389 = saturate((0.032258064f * float(((v1356 >> 11u) & 31u))));
        float v1393 = saturate((0.032258064f * float(((v1358 >> 11u) & 31u))));
        float v1394 = float(v1370);
        float v1396 = saturate((0.032258064f * v1394));
        bool v1399 = (0.0f < v1380) || ((0.0f < v1375) || ((0.0f < v1369) || (0.0f < v1366)));

        float v1643, v1644, v1645, v1648, v1650;
        float v1651, v1652, v1653;
        uint v1646, v1647, v1649, v1654, v1655;
        uint v1656, v1657;
        if (v1399)
        {
            uint v1404 = 0xfffffffeu & pixel.y;
            uint v1405 = 0xfffffffeu & pixel.x;
            uint v1407 = uint((viewport.y + -1.0f));
            uint v1408 = uint((viewport.x + -1.0f));
            float v1411 = 0.125f * max(1e-05f, depth);
            uint v1413 = min(v1408, v1405);
            uint v1414 = min(v1407, (2u + v1404));
            uint v1415 = min(v1408, (2u + v1405));
            uint v1416 = min(v1407, v1404);
            float4 v1421 = tex14.Load(int3(v1415, v1414, 0u));
            float4 v1423 = tex14.Load(int3(v1413, v1416, 0u));
            float4 v1425 = tex14.Load(int3(v1413, v1414, 0u));
            float4 v1427 = tex14.Load(int3(v1415, v1416, 0u));
            float v1433 = saturate((0.015873017f * float((63u & v1356))));
            float v1435 = frac((0.5f * v18));
            float v1437 = select((v1435 >= 1.0f), 0.99999994f, v1435);
            float v1438 = frac((0.5f * v17));
            float v1440 = select((v1438 >= 1.0f), 0.99999994f, v1438);
            float v1442 = saturate((0.015873017f * float((63u & v1354))));
            float v1445 = saturate((0.015873017f * float((63u & v1360))));
            float v1446 = 1.0f - v1437;
            float v1447 = 1.0f - v1440;
            float v1449 = v1446 * v1440;
            float v1451 = v1447 * v1437;
            float2 v1453 = settings.Load<float2>((settingsBase + 484u));
            float v1463 = -depth;
            float v1466 = abs(mad(v324, rcp(mad(v323, v1421.x, v102.z)), v1463));
            float v1470 = abs(mad(v324, rcp(mad(v323, v1423.x, v102.z)), v1463));
            float v1474 = (v1440 * v1437) * select((v1466 < v1411), 1.0f, 0.0f);
            float v1479 = (v1447 * v1446) * select((v1470 < v1411), 1.0f, 0.0f);
            float v1483 = select((abs(mad(v324, rcp(mad(v323, v1425.x, v102.z)), v1463)) < v1411), 1.0f, 0.0f);
            float v1484 = v1449 * v1483;
            float v1488 = select((abs(mad(v324, rcp(mad(v323, v1427.x, v102.z)), v1463)) < v1411), 1.0f, 0.0f);
            float v1491 = saturate((0.015873017f * float((63u & v1358))));
            float v1492 = v1451 * v1488;
            float v1498 = mad(v1491, v1492, mad(v1445, v1479, mad(v1442, v1484, (v1433 * v1474))));
            float v1499 = rcp((mad(v1449, v1483, v1474) + mad(v1451, v1488, v1479)));
            float v1501 = mad(v1375, v1492, mad(v1380, v1479, mad(v1366, v1484, (v1369 * v1474))));
            float v1502 = mad(v1393, v1492, mad(v1396, v1479, mad(v1385, v1484, (v1389 * v1474))));
            float v1506 = saturate(select((v1498 == 0.0f), 0.0f, (v1498 * v1499)));
            float v1507 = -v1498;
            float v1512 = saturate((select((v1507 == 0.0f), 0.0f, (v1507 * v1499)) + 1.0f));
            float v1521 = 0.2f + v1506;
            float v1523 = v1512 * saturate(select((v1502 == 0.0f), 0.0f, (v1502 * v1499)));
            float v1524 = v1521 * v1521;
            float v1525 = rcp(v1524);
            float v1526 = mad(v1525, 0.04f, -0.0286f);
            float v1528 = mad(v1453.y, (v1526 - v1512), v1512);
            float v1529 = (v1296.x * saturate(select((v1501 == 0.0f), 0.0f, (v1501 * v1499)))) * v1528;
            float v1530 = v1296.y * v1523;

            float v1628, v1629, v1630, v1633, v1635;
            float v1636, v1637;
            uint v1631, v1632, v1634;
            if ((0.0f < v1530) || (0.0f < v1529))
            {
                uint v1550 = viewData.Load((1520u + viewBias));
                float v1553 = viewData.Load<float>((1544u + viewBias));
                float v1557 = 5.588238f * float((v1550 & 63u));
                float v1563 = saturate(((abs(v866) + -0.5f) * 2.0f));
                float4 v1571 = asfloat(frame[(117u + rootOffset)]);
                float4 v1574 = asfloat(frame[(118u + rootOffset)]);
                float v1577 = frac(mad(0.06711056f, (v1557 + v18), (0.00583715f * (v1557 + v17))));
                float v1580 = v1563 + saturate(((abs(v848) + -0.5f) * 2.0f));
                float v1583 = frac((52.982918f * select((v1577 >= 1.0f), 0.99999994f, v1577)));
                float v1586 = (v1580 + saturate(((abs(v879) + -0.5f) * 2.0f))) * select((v1583 >= 1.0f), 0.99999994f, v1583);
                float v1587 = 0.023873242f * v1553;
                bool v1589 = v1586 < v1563;
                bool v1590 = v1589 || (v1586 < v1580);
                float4 v1592 = asfloat(frame[(172u + rootOffset)]);
                float v1594 = select(v1590, select((v897 == 0.0f), 0.0f, (exp2(mad((-v1453.x), v1506, -0.5f)) * v897)), v493);
                float v1596 = select(v1589, v493, v492);
                float v1599 = mad(v1574.y, v1594, 0.5f);
                float v1602 = 0.075f * (v1574.y * v1596);
                float v1603 = mad(v1574.y, v1596, 0.5f) - v1587;
                float4 v1604 = tex20.SampleLevel(smp2, float2(v1602, (0.075f * mad(v1574.y, v1594, v1587))), 0.0f);
                float v1610 = max(0.0f, log2(mad((v1592.w * v1506), v1574.w, 1.0f)));
                float v1612 = mad(v1574.y, v1594, v1604.z);
                float v1614 = mad(v1574.y, v1596, v1587) + v1604.y;
                float4 v1617 = tex18.SampleLevel(smp2, float2((v1603 - v1604.y), (v1599 - v1604.z)), v1610);
                float4 v1619 = tex18.SampleLevel(smp2, float2(v1614, v1612), v1610);
                float v1623 = v1571.w * ((v1617.z + v1619.z) * 0.5f);
                v1628 = v1623 * v1530;
                v1629 = v1623;
                v1630 = v1619.z;
                v1631 = asuint(v1610);
                v1632 = asuint(v1612);
                v1633 = v1614;
                v1634 = asuint((v1623 * v1529));
                v1635 = v1603;
                v1636 = v1587;
                v1637 = v1599;
            }
            else
            {
                v1628 = v1530;
                v1629 = v18;
                v1630 = v17;
                v1631 = asuint(v1506);
                v1632 = asuint(v1523);
                v1633 = v493;
                v1634 = asuint(v1529);
                v1635 = v1528;
                v1636 = v1526;
                v1637 = v1525;
            }
            v1643 = v1628;
            v1644 = v1629;
            v1645 = v1630;
            v1646 = v1631;
            v1647 = v1632;
            v1648 = v1633;
            v1649 = v1634;
            v1650 = v1635;
            v1651 = v1636;
            v1652 = v1637;
            v1653 = v1501;
            v1654 = asuint(v1524);
            v1655 = asuint(v1498);
            v1656 = asuint(v1499);
            v1657 = asuint(v1445);
        }
        else
        {
            v1643 = v1394;
            v1644 = v18;
            v1645 = v17;
            v1646 = pixel.x;
            v1647 = pixel.y;
            v1648 = v493;
            v1649 = v1370;
            v1650 = v1393;
            v1651 = v1375;
            v1652 = v1366;
            v1653 = v1369;
            v1654 = v1354;
            v1655 = v1356;
            v1656 = v1358;
            v1657 = v1360;
        }

        float v1891;
        uint v1892;
        if (v1399)
        {
            v1891 = v1643;
            v1892 = v1649;
        }
        else
        {
            if ((0.0f < v1396) || ((0.0f < v1650) || ((0.0f < v1385) || (0.0f < v1389))))
            {
                uint v1670 = 0xfffffffeu & v1647;
                uint v1671 = 0xfffffffeu & v1646;
                uint v1673 = uint((viewport.y + -1.0f));
                uint v1674 = uint((viewport.x + -1.0f));
                float v1677 = 0.125f * max(1e-05f, depth);
                uint v1679 = min(v1674, v1671);
                uint v1680 = min(v1673, (2u + v1670));
                uint v1681 = min(v1674, (2u + v1671));
                uint v1682 = min(v1673, v1670);
                float4 v1687 = tex14.Load(int3(v1681, v1680, 0u));
                float4 v1689 = tex14.Load(int3(v1679, v1682, 0u));
                float4 v1691 = tex14.Load(int3(v1679, v1680, 0u));
                float4 v1693 = tex14.Load(int3(v1681, v1682, 0u));
                float v1699 = frac((0.5f * v1644));
                float v1701 = select((v1699 >= 1.0f), 0.99999994f, v1699);
                float v1702 = frac((0.5f * v1645));
                float v1704 = select((v1702 >= 1.0f), 0.99999994f, v1702);
                float v1705 = 1.0f - v1701;
                float2 v1708 = settings.Load<float2>((settingsBase + 484u));
                float v1716 = 1.0f - v1704;
                float v1717 = v1705 * v1704;
                float v1719 = v1716 * v1701;
                float v1722 = -depth;
                float v1726 = abs(mad(v324, rcp(mad(v323, v1687.x, v102.z)), v1722));
                float v1730 = abs(mad(v324, rcp(mad(v323, v1689.x, v102.z)), v1722));
                float v1733 = (v1704 * v1701) * select((v1726 < v1677), 1.0f, 0.0f);
                float v1737 = saturate((0.015873017f * float((63u & v1655))));
                float v1740 = (v1716 * v1705) * select((v1730 < v1677), 1.0f, 0.0f);
                float v1744 = saturate((0.015873017f * float((63u & v1654))));
                float v1745 = select((abs(mad(v324, rcp(mad(v323, v1691.x, v102.z)), v1722)) < v1677), 1.0f, 0.0f);
                float v1746 = v1717 * v1745;
                float v1751 = saturate((0.015873017f * float((63u & v1657))));
                float v1752 = select((abs(mad(v324, rcp(mad(v323, v1693.x, v102.z)), v1722)) < v1677), 1.0f, 0.0f);
                float v1754 = v1719 * v1752;
                float v1757 = saturate((0.015873017f * float((63u & v1656))));
                float v1763 = rcp((mad(v1717, v1745, v1733) + mad(v1719, v1752, v1740)));
                float v1765 = mad(v1757, v1754, mad(v1751, v1740, mad(v1744, v1746, (v1737 * v1733))));
                float v1767 = mad(v1651, v1754, mad(v1380, v1740, mad(v1652, v1746, (v1653 * v1733))));
                float v1768 = mad(v1650, v1754, mad(v1396, v1740, mad(v1385, v1746, (v1389 * v1733))));
                float v1772 = saturate(select((v1765 == 0.0f), 0.0f, (v1765 * v1763)));
                float v1773 = -v1765;
                float v1778 = saturate((select((v1773 == 0.0f), 0.0f, (v1773 * v1763)) + 1.0f));
                float v1787 = 0.2f + v1772;
                float v1792 = mad(rcp((v1787 * v1787)), 0.04f, -0.0286f) - v1778;
                float v1795 = (v1296.x * saturate(select((v1767 == 0.0f), 0.0f, (v1767 * v1763)))) * mad(v1708.y, v1792, v1778);
                float v1796 = v1296.y * (v1778 * saturate(select((v1768 == 0.0f), 0.0f, (v1768 * v1763))));
                if ((0.0f < v1796) || (0.0f < v1795))
                {
                    uint v1814 = viewData.Load((1520u + viewBias));
                    float v1817 = viewData.Load<float>((1544u + viewBias));
                    float v1821 = 5.588238f * float((v1814 & 63u));
                    float v1827 = saturate(((abs(v866) + -0.5f) * 2.0f));
                    float4 v1835 = asfloat(frame[(117u + rootOffset)]);
                    float4 v1838 = asfloat(frame[(118u + rootOffset)]);
                    float v1841 = frac(mad(0.06711056f, (v1821 + v1644), (0.00583715f * (v1821 + v1645))));
                    float v1844 = v1827 + saturate(((abs(v848) + -0.5f) * 2.0f));
                    float v1847 = frac((52.982918f * select((v1841 >= 1.0f), 0.99999994f, v1841)));
                    float v1850 = (v1844 + saturate(((abs(v879) + -0.5f) * 2.0f))) * select((v1847 >= 1.0f), 0.99999994f, v1847);
                    float v1851 = 0.023873242f * v1817;
                    bool v1853 = v1850 < v1827;
                    bool v1854 = v1853 || (v1850 < v1844);
                    float v1855 = select(v1854, select((v897 == 0.0f), 0.0f, (exp2(mad((-v1708.x), v1772, -0.5f)) * v897)), v1648);
                    float v1856 = select(v1853, v1648, v492);
                    float4 v1858 = asfloat(frame[(172u + rootOffset)]);
                    float v1866 = 0.075f * (v1838.y * v1856);
                    float4 v1868 = tex20.SampleLevel(smp2, float2(v1866, (0.075f * mad(v1838.y, v1855, v1851))), 0.0f);
                    float v1874 = max(0.0f, log2(mad((v1858.w * v1772), v1838.w, 1.0f)));
                    float v1876 = mad(v1838.y, v1856, v1851) + v1868.y;
                    float v1877 = mad(v1838.y, v1855, 0.5f) - v1868.z;
                    float4 v1879 = tex18.SampleLevel(smp2, float2(((mad(v1838.y, v1856, 0.5f) - v1851) - v1868.y), v1877), v1874);
                    float4 v1881 = tex18.SampleLevel(smp2, float2(v1876, mad(v1838.y, v1855, v1868.z)), v1874);
                    float v1885 = v1835.w * ((v1879.z + v1881.z) * 0.5f);
                    v1891 = v1885 * v1796;
                    v1892 = asuint((v1885 * v1795));
                }
                else
                {
                    v1891 = v1796;
                    v1892 = asuint(v1795);
                }
            }
            else
            {
                v1891 = 0.0f;
                v1892 = 0u;
            }
        }
        v1895 = v1891;
        v1896 = v1892;
    }

    float v2340, v2341, v2342, v2343, v2344;
    float v2345;
    if (0.0f < v1145)
    {
        // Accumulate direct illumination before the local light lists.
        float2 v1905 = rimData.Load<float2>((280u + v1168));
        float4 v1909 = rimData.Load<float4>((264u + v1168));
        float3 v1915 = rimData.Load<float3>((1996u + v1168));
        float3 v1920 = rimData.Load<float3>((236u + v1168));
        float v1925 = scene.Load<float>((4u + sceneBias));
        float v1927 = mad(v1915.z, surface.x, v1915.x);
        float v1928 = mad(v1915.z, surface.y, v1915.y);
        float v1929 = 1.0233277f * v1920.z;
        float4 v1932 = tex17.SampleLevel(smp0, float3(v1927, v1928, 0.0f), 0.0f);
        float4 v1937 = tex17.SampleLevel(smp0, float3(v1927, v1928, 2.0f), 0.0f);
        float4 v1942 = tex17.SampleLevel(smp0, float3(v1927, v1928, 1.0f), 0.0f);
        float v1947 = v1920.z * (0.8580852f * v1920.x);
        float v1948 = 1.0233277f * v1920.y;
        float v1949 = 0.8580852f * v1920.y;
        float v1950 = 1.0233277f * v1920.x;
        float v1954 = tex8.Load<float>((84u + ((shifts >> 12u) & 12u)));
        float v1958 = v1920.z * v1949;
        float v1962 = tex7.Load<float>((8u + ((shifts >> 14u) & 12u)));
        float v1975 = mad(v1950, v1942.w, mad(v1948, v1942.y, mad(v1929, v1937.y, (0.88622755f * v1932.y))));
        float4 v1976 = tex22.SampleLevel(smp0, exp2((0.25f * log2((0.000125f * v897)))), 0.0f);
        float4 v1980 = tex17.SampleLevel(smp0, float3(v1927, v1928, 3.0f), 0.0f);
        float4 v1985 = tex17.SampleLevel(smp0, float3(v1927, v1928, 4.0f), 0.0f);
        float4 v1990 = tex17.SampleLevel(smp0, float3(v1927, v1928, 6.0f), 0.0f);
        float4 v1994 = tex17.SampleLevel(smp0, float3(v1927, v1928, 5.0f), 0.0f);
        float4 v1999 = tex32.SampleLevel(smp1, float2((viewport.z * pixelCenterX), (viewport.w * pixelCenterY)), 0.0f);
        float v2003 = mad(v1950, v1932.w, mad(v1948, v1942.x, mad(v1929, v1937.x, (0.88622755f * v1932.x))));
        float v2004 = mad(v1950, v1937.w, mad(v1948, v1942.z, mad(v1929, v1937.z, (0.88622755f * v1932.z))));
        float v2005 = v1920.x * v1949;
        float v2007 = mad(0.7431249f, (v1920.z * v1920.z), -0.24770829f);
        uint v2009 = (shifts >> 4u) & 12u;
        float3 v2011 = exposureData.Load<float3>((272u + v2009));
        float3 v2016 = exposureData.Load<float3>((300u + v2009));
        float3 v2021 = exposureData.Load<float3>((328u + v2009));
        float v2025 = 0.4290426f * ((v1920.x * v1920.x) - (v1920.y * v1920.y));
        float v2027 = v1909.w * (1.0f - v1342);
        float v2028 = v1954 * v2016.y;
        float v2029 = v1954 * v2016.x;
        float v2030 = v1954 * v2016.z;
        float v2042 = mad(v2007, v1990.y, mad(v2005, v1994.y, mad(v1947, v1980.y, mad(v1958, v1985.y, v1975))));
        float v2043 = mad(v2007, v1990.x, mad(v2005, v1994.x, mad(v1947, v1980.x, mad(v1958, v1985.x, v2003))));
        float v2044 = mad(v2007, v1990.z, mad(v2005, v1994.z, mad(v1947, v1980.z, mad(v1958, v1985.z, v2004))));
        float v2045 = rcp(max(0.001f, v1342));
        float v2060 = mad((-v2028), v1976.y, ((v1909.z * max(0.0f, (v1962 * mad(v2025, v1985.w, v2042)))) * v2045));
        float v2066 = mad((-v2029), v1976.x, ((v1909.z * max(0.0f, (v1962 * mad(v2025, v1980.w, v2043)))) * v2045));
        float v2070 = mad((v2021.y + -1.0f), v1344, 1.0f);
        float v2073 = mad((-v2030), v1976.z, ((v1909.z * max(0.0f, (v1962 * mad(v2025, v1994.w, v2044)))) * v2045));
        float v2076 = mad((v2021.x + -1.0f), v1344, 1.0f);
        float v2079 = (mad(v2027, v2060, (v2028 * v1976.y)) * v1145) * v1999.y;
        float v2082 = mad((v2021.z + -1.0f), v1344, 1.0f);
        float v2083 = (mad(v2027, v2066, (v2029 * v1976.x)) * v1145) * v1999.x;
        float v2084 = v2079 * v2070;
        float v2085 = (mad(v2027, v2073, (v2030 * v1976.z)) * v1145) * v1999.z;
        float v2086 = -v2011.y;
        float v2088 = v2083 * v2076;
        float v2090 = v2085 * v2082;
        float v2091 = -v2011.x;
        float v2093 = mad((v1909.x - v1909.y), v1342, v1909.y);
        float v2095 = -v2011.z;
        float v2097 = saturate(mad(v2095, v773, mad(v2091, v769, (v2086 * v771))));
        float v2098 = mad(0.0721f, v2090, mad(0.2125f, v2088, (0.7154f * v2084)));
        float v2105 = mad(mad(v2070, (-v2079), v2098), materialReflection, v2084);
        float v2106 = mad(mad(v2082, (-v2085), v2098), materialReflection, v2090);
        float v2107 = mad(mad(v2076, (-v2083), v2098), materialReflection, v2088);

        float v2133, v2134, v2135;
        if (v1905.y > v2097)
        {
            float v2111 = mad(v2011.y, v2097, v771);
            float v2112 = mad(v2011.x, v2097, v769);
            float v2113 = mad(v2011.z, v2097, v773);
            float v2120 = rsqrt(mad(v2113, v2113, mad(v2112, v2112, (v2111 * v2111))));
            float v2121 = mad((v1905.x * v2111), v2120, v2086);
            float v2122 = mad((v1905.x * v2112), v2120, v2091);
            float v2123 = mad((v1905.x * v2113), v2120, v2095);
            float v2128 = rsqrt(max(mad(v2123, v2123, mad(v2122, v2122, (v2121 * v2121))), 1.1754944e-38f));
            v2133 = v2121 * v2128;
            v2134 = v2122 * v2128;
            v2135 = v2123 * v2128;
        }
        else
        {
            v2133 = v771;
            v2134 = v769;
            v2135 = v773;
        }
        float4 v2137 = asfloat(camera[(21u + rootOffset)]);
        float v2148 = mad(normal.z, v2135, mad(normal.x, v2134, (normal.y * v2133)));
        float v2149 = mad(v502, v2135, mad(v499, v2134, (v500 * v2133)));
        float v2150 = mad(v818, v2135, mad(v832, v2134, (v828 * v2133)));
        bool v2151 = 0.0f < v2093;
        float v2152 = mad(v2093, material.x, v714);
        float v2153 = select(v2151, v2152, v714);
        float v2159 = 1.0f - v2153;
        float v2164 = saturate(mad(v2149, 0.5f, 0.5f));
        float v2166 = saturate(mad(v760, 0.5f, 0.5f));
        float v2168 = mad(0.75f, (v2153 - v2159), v2159);
        float v2170 = max(1.1920929e-07f, (mad(v872, v872, (v882 * v882)) * mad(v2150, v2150, (v2148 * v2148))));
        float v2171 = 1.0f - v2168;
        float v2177 = saturate((v763 * abs(v760)));
        float v2179 = saturate(mad(v903, 0.5f, 0.5f));
        float4 v2183 = tex9.SampleLevel(smp0, float3(v2164, v2166, v2153), 0.0f);
        float4 v2193 = tex9.SampleLevel(smp0, float3(v2164, v2166, mad(0.75f, (v2168 - v2171), v2171)), 0.0f);
        float4 v2198 = tex9.SampleLevel(smp0, float3(v2164, v2166, v2168), 0.0f);
        float v2203 = mad((0.0f - v2011.x), v503, ((0.0f - v2011.y) * v504));
        float v2206 = min(max((mad(v2150, v872, (v2148 * v882)) * rsqrt(v2170)), -1.0f), 1.0f);
        float v2207 = sqrt(saturate(mad((-v2149), v2149, 1.0f)));
        float v2208 = v862 * v798;
        float v2211 = saturate(mad(v2137.z, (v1925 * (-222.22223f * depth)), 1.1111112f));
        float v2213 = saturate(mad(v2206, 0.5f, 0.5f));
        float v2214 = v858 * v798;
        float v2216 = v864 * v798;
        float v2221 = v2211 * v73.w;
        float v2223 = mad((-v2211), v73.w, 1.0f) * saturate(mad(v505, (0.0f - v2011.z), v2203));
        float4 v2224 = tex11.SampleLevel(smp0, float3(v2177, mad(v2213, 0.48412699f, 0.515873f), v2179), 0.0f);
        float4 v2228 = tex11.SampleLevel(smp0, float3(v2177, (0.48412699f * v2213), v2179), 0.0f);
        float v2234 = v2208 * v2208;
        float v2235 = v2216 * v2216;
        float v2236 = v2214 * v2214;
        float v2240 = 0.15915494f * v2207;
        float v2241 = 0.1f + select(v2151, max(0.001f, (v2152 * v2152)), v894);
        float v2242 = mad(v2223, saturate((v2206 + 1.0f)), v2221) * mad(-0.5f, v2221, 1.5f);
        float v2246 = 1.001f * (v2241 * v2241);
        float v2248 = mad((0.25f * v1905.x), mad(3.0f, v2241, v1905.x), v2246);
        float v2254 = select((v2246 == 0.0f), 0.0f, (v2246 * rcp(v2248)));
        float v2262 = 0.15915494f * v2183.w;
        float v2264 = (0.15915494f * v826) * v2193.x;
        float v2265 = 0.15915494f * v2193.z;
        float v2266 = 0.15915494f * v2193.w;
        float v2267 = 0.15915494f * v2193.y;
        float v2277 = 0.15915494f * v2198.w;
        float v2285 = mad(v2267, v858, mad(v2266, v907, mad(v2265, v876, mad(v2236, v2240, v2264))));
        float v2286 = mad(v2267, v864, mad(v2266, v908, mad(v2265, v877, mad(v2235, v2240, v2264))));
        float v2287 = mad(0.333f, mad(0.31830987f, v2207, (-v2224.x)), v2224.x);
        float v2288 = mad(0.25f, (v2207 - v2224.z), v2224.z);
        float v2290 = mad(v2267, v862, mad(v2266, v909, mad(v2265, v874, mad(v2234, v2240, v2264))));
        float v2291 = v2198.y * v2224.y;
        float v2294 = mad(0.333f, (v2224.y - v2228.y), v2228.y) * v2183.y;
        float v2296 = v2198.z * v2288;
        float v2297 = (v2287 * v826) * v2198.x;
        float v2304 = mad(0.25f, (v2288 - v2228.z), v2228.z) * v2183.z;
        float v2314 = mad(v2236, v2285, mad(v2304, v876, mad(v2294, v858, (v2262 * v907))));
        float v2317 = mad(v2235, v2286, mad(v2304, v877, mad(v2294, v864, (v2262 * v908))));
        float v2318 = mad(v2234, v2290, mad(v2304, v874, mad(v2294, v862, (v2262 * v909))));
        float v2324 = (v2242 * v801.x) * mad(mad(v2291, v858, mad(v2277, v907, mad(v2296, v876, v2297))), v2214, v2314);
        float v2326 = ((v2183.x * v826) * mad(0.333f, (v2287 - v2228.x), v2228.x)) * v2242;
        float v2327 = (v2242 * v803.x) * mad(mad(v2291, v864, mad(v2277, v908, mad(v2296, v877, v2297))), v2216, v2317);
        float v2328 = (v2242 * v805.x) * mad(mad(v2291, v862, mad(v2277, v909, mad(v2296, v874, v2297))), v2208, v2318);
        v2340 = (v2254 * v2106) * v2326;
        v2341 = (v2254 * v2105) * v2326;
        v2342 = (v2254 * v2090) * (v2324 * rcp(max(1e-06f, albedo.z)));
        v2343 = (v2254 * v2107) * v2326;
        v2344 = (v2254 * v2088) * (v2328 * rcp(max(1e-06f, albedo.x)));
        v2345 = (v2254 * v2084) * (v2327 * rcp(max(1e-06f, albedo.y)));
    }
    else
    {
        v2340 = 0.0f;
        v2341 = 0.0f;
        v2342 = 0.0f;
        v2343 = 0.0f;
        v2344 = 0.0f;
        v2345 = 0.0f;
    }
    float v2346 = asfloat(v1896);

    float v2403, v2404, v2405;
    if (0.0f < v2346)
    {
        uint v2356 = (shifts >> 4u) & 12u;
        float3 v2358 = exposureData.Load<float3>((300u + v2356));
        float v2365 = tex8.Load<float>((84u + ((shifts >> 12u) & 12u)));
        float4 v2367 = tex22.SampleLevel(smp0, exp2((0.25f * log2((0.000125f * v897)))), 0.0f);
        float3 v2372 = exposureData.Load<float3>((272u + v2356));
        float v2382 = v2372.z - (v2372.z + v2372.z);
        float v2387 = saturate(mad((-v2382), v879, mad((-v2372.x), v866, ((-v2372.y) * v848))));
        float v2389 = 1.0f - abs(v2382);
        float v2391 = v2389 * v2389;
        float v2395 = mad((0.98f * v2389), (v2391 * v2391), 0.02f) * ((0.31830987f * v2346) * v2387);
        v2403 = mad(((v2365 * v2358.z) * v2367.z), v2395, v2342);
        v2404 = mad(((v2365 * v2358.x) * v2367.x), v2395, v2344);
        v2405 = mad(((v2365 * v2358.y) * v2367.y), v2395, v2345);
    }
    else
    {
        v2403 = v2342;
        v2404 = v2344;
        v2405 = v2345;
    }
    uint tileX = uint((0.125f * pixelCenterX));
    uint tileY = uint((0.125f * pixelCenterY));
    uint range = clusterWords.Load(int4(tileX, tileY, 0, 0)).x;
    float3 direct = float3(v2340, v2341, v2343);
    float3 specular = float3(v2404, v2405, v2403);
    float3 scattered = 0.0f;
    if (range != 0xffffffffu)
    {
        // Traverse the union of active tile ranges in wave order.
        uint firstGroup = WaveActiveMin(range & 65535u);
        uint lastGroup = WaveActiveMax(range >> 16u);
        // Only one rejection bit applies to a surface, including when both are set.
        uint rejectBit = (surfaceFlags & 3u) == 1u ? 0x4000000u : 0x20000u;
        uint lightBias = (shifts >> 28u) & 12u;
        uint shadowPacking = settings.Load(settingsBase + 136u) & 1u;
        uint shadowColumns = settings.Load(settingsBase + 80u);
        [loop] for (uint lightGroup = firstGroup; lightGroup <= lastGroup; ++lightGroup)
        {
            if (lightGroup - firstGroup >= 128u)
            {
                discard;
                return output;
            }
            uint pixelLights = clusterWords.Load(int4(tileX, tileY, lightGroup + 1u, 0)).x;
            uint remaining = WaveActiveBitOr(pixelLights);
            // Each iteration clears the lowest set bit. A word takes at most 32 iterations.
            [loop] while (remaining != 0u)
            {
                uint bitIndex = firstbitlow(remaining);
                remaining &= remaining - 1u;
                if ((pixelLights & (1u << bitIndex)) == 0u) continue;

                // A 16-bit group and five-bit slot address 512-byte records. Even the last
                // clip plane plus the 12-byte view bias stays below the raw-buffer limit.
                uint lightIndex = bitIndex + (lightGroup << 5u);
                uint lightBase = (lightIndex << 9u) + lightBias;
                uint4 lightParams = lights.Load4(lightBase + 16u);
                uint flags = lightParams.z;
                if ((flags & rejectBit) != 0u) continue;

                // Bit 23 takes precedence over bit 22. Apply both room factors in order.
                float visibility = 1.0f;
                if (!v108)
                {
                    visibility = select((flags & 0x400000u) != 0u, asfloat(v316), 1.0f);
                    visibility = select((flags & 0x800000u) != 0u, 1.0f - asfloat(v316), visibility);
                }
                visibility = select((flags & 0x100000u) != 0u, visibility * v1344, visibility);
                visibility = select((flags & 0x200000u) != 0u, visibility * (1.0f - v1344), visibility);

                float4 lightPosition = lights.Load<float4>(lightBase);
                float3 delta = lightPosition.xyz - surface;
                if ((flags & 0x1000000u) != 0u && visibility != 0.0f)
                {
                    float clipWeight = clipFactor(lightBase, delta);
                    visibility = select((flags & 0x8000000u) != 0u, 1.0f - clipWeight, clipWeight) * visibility;
                }
                if (!((0.0f < visibility) || (0.0f > visibility))) continue;

                float4 shadowParams = lights.Load<float4>(lightBase + 80u);
                uint v2676 = asuint(shadowParams.y);
                uint shadowID = v2676 & 511u;

                float shadow;
                if (shadowID == 511u)
                {
                    shadow = 1.0f;
                }
                else
                {
                    float v2866 = readShadow(shadowID, pixel, shifts, shadowPacking, shadowColumns);
                    shadow = v2866;
                }
                float2 lightScale = lights.Load<float2>(lightBase + 96u);
                float shadowStrength = 0.003921569f * float((asuint(lightScale.x) >> 24u));

                float v2922 = mad(shadowStrength, (-1.0f + shadow), 1.0f) * visibility;
                if (!(abs(v2922) > 0.0f)) continue;

                // Leave the light frame and material decode until the shadow test passes.
                uint4 lightFlags = lights.Load4(lightBase + 64u);
                float roughnessBias = 0.003921569f * float((lightFlags.w >> 24u));

                float roughness2, roughness;
                if (0.0f >= roughnessBias)
                {
                    roughness2 = v894;
                    roughness = v714;
                }
                else
                {
                    float v2477 = mad(roughnessBias, material.x, v714);
                    roughness2 = max(0.001f, (v2477 * v2477));
                    roughness = v2477;
                }
                uint4 lightShape = lights.Load4(lightBase + 32u);
                float3 axis = lightAxis(lightParams.y, lightParams.z);
                float3 up = lightAxis(lightShape.x, lightShape.y);
                float3 side = axis.yzx * up.zxy - axis.zxy * up.yzx;
                float distance2 = mad(delta.z, delta.z, mad(delta.x, delta.x, delta.y * delta.y));
                float3 direction = rsqrt(max(distance2, 1.1754944e-38f)) * delta;
                uint lightType = lightParams.z >> 30u;
                float radius = f16tof32(lightShape.w);
                uint v2930 = asuint(shadowParams.x);
                float v2934 = f16tof32(v2930);
                float radius2 = radius * radius;
                float v2939 = mad(v879, direction.z, mad(v866, direction.x, (v848 * direction.y)));
                float v2940 = mad(axis.z, delta.z, mad(axis.x, delta.x, (axis.y * delta.y)));
                float v2942 = f16tof32(asuint(lightPosition.w));
                float4 cookieParams = lights.Load<float4>(lightBase + 48u);
                uint v2950 = asuint(cookieParams.x);
                uint cookieID = v2950 & 0xffffffu;
                bool hasCookie = cookieID != 0u;
                float v2958 = f16tof32(asuint(cookieParams.w));
                uint probeID = lightFlags.w & 0xffffffu;
                bool hasProbe = probeID != 0u;
                float v2969 = float(((lightParams.x >> 18u) & 15u));
                float probeLod = v2969 * v893;

                // Test each shape's final weight before its texture and probe samples.
                // The ordered positive test also rejects NaNs, as at accumulation.
                float v4401, v4402, v4403, v4405;
                float v4406, v4407, v4408, v4409, v4410;
                float v4411, v4412, v4413, v4414, v4415;
                float v4416, v4417, v4418, v4419, v4420;
                if (1u != lightType)
                {

                    float v4384, v4386, v4387, v4388;
                    float v4389, v4390, v4391, v4392, v4393;
                    float v4394, v4395, v4396, v4397, v4398;
                    float v4399;
                    if (0u != lightType)
                    {
                        float v3526 = f16tof32((lightShape.w >> 16u));
                        if (2u != lightType)
                        {

                            float v4367, v4369, v4370, v4371;
                            float v4372, v4373, v4374, v4375, v4376;
                            float v4377, v4378, v4379, v4380, v4381;
                            float v4382;
                            if (-0.0f > v2940)
                            {
                                float v3938 = 0.0f - radius;
                                float v3939 = 0.0f - v3526;
                                float v3940 = -delta.x;
                                float v3945 = -delta.z;
                                float v3946 = mad(v3945, up.z, mad(v3940, up.x, (-(up.y * delta.y))));
                                float v3947 = mad(v3945, side.z, mad(v3940, side.x, (-(side.y * delta.y))));
                                float v3948 = up.y * radius;
                                float v3949 = v2942 * distance2;
                                bool v3950 = 0.0f <= v3946;
                                float v3951 = -v3947;
                                float v3952 = -delta.y;
                                bool v3954 = 0.0f <= v3947;
                                float v3957 = -v3946;
                                float v3962 = -select(v3950, radius, v3938);
                                float v3963 = mad(v3962, up.y, mad(v3951, side.y, v3952));
                                float v3964 = mad(v3962, up.x, mad(v3951, side.x, v3940));
                                float v3966 = -select(v3954, v3526, v3939);
                                float v3967 = mad(v3966, side.y, mad(v3957, up.y, v3952));
                                float v3968 = mad(v3962, up.z, mad(v3951, side.z, v3945));
                                float v3969 = mad(v3966, side.x, mad(v3957, up.x, v3940));
                                float v3971 = mad(v3966, side.z, mad(v3957, up.z, v3945));
                                float v3973 = side.y * v3526;
                                float v3974 = up.x * radius;
                                float v3979 = side.x * v3526;
                                float v3981 = up.z * radius;
                                float v3983 = rsqrt(max(mad(v3968, v3968, mad(v3964, v3964, (v3963 * v3963))), 1.1754944e-38f));
                                float v3984 = v3974 - v3979;
                                float v3985 = (delta.x - v3974) - v3979;
                                float v3986 = side.z * v3526;
                                float v3987 = v3981 - v3986;
                                float v3989 = rsqrt(max(mad(v3971, v3971, mad(v3969, v3969, (v3967 * v3967))), 1.1754944e-38f));
                                float v3990 = v3948 - v3973;
                                uint v4005 = asuint(mad(up.z, (v3983 * v3968), mad(up.x, (v3983 * v3964), (up.y * (v3983 * v3963)))));
                                float v4011 = v3984 + delta.x;
                                float v4012 = v3987 + delta.z;
                                uint v4014 = asuint(mad(side.z, (v3989 * v3971), mad(side.x, (v3989 * v3969), (side.y * (v3989 * v3967)))));
                                float v4015 = v3979 + (v3974 + delta.x);
                                float v4016 = asfloat(select(v3950, (v4005 ^ 0x80000000u), v4005));
                                float v4018 = saturate(mad(v4016, f16tof32(lightParams.w), f16tof32((lightParams.w >> 16u))));
                                float v4020 = (delta.y - v3948) - v3973;
                                float v4021 = v3990 + delta.y;
                                float v4023 = delta.y - v3990;
                                float v4024 = v3973 + (v3948 + delta.y);
                                float v4027 = (delta.z - v3981) - v3986;
                                float v4028 = v3986 + (v3981 + delta.z);
                                float v4032 = delta.x - v3984;
                                float v4037 = delta.z - v3987;
                                float v4062 = asfloat(select(v3954, (v4014 ^ 0x80000000u), v4014));
                                float v4064 = saturate(mad(v4062, f16tof32(lightShape.z), f16tof32((lightShape.z >> 16u))));
                                float v4105 = (saturate(mad((-v3949), v3949, 1.0f)) * v4018) * v4064;
                                float v4114 = saturate(mad(distance2, v2958, cookieParams.z)) * v2922;
                                float v4280 = ((v4114 * mad(-2.0f, v4018, 3.0f)) * mad(v4064, -2.0f, 3.0f)) * (v4105 * v4105);
                                float v4041 = rsqrt(max(mad(v4027, v4027, mad(v3985, v3985, (v4020 * v4020))), 1.1754944e-38f));
                                float v4049 = rsqrt(max(mad(v4012, v4012, mad(v4011, v4011, (v4021 * v4021))), 1.1754944e-38f));
                                float v4052 = v4041 * v3985;
                                float v4054 = rsqrt(max(mad(v4028, v4028, mad(v4015, v4015, (v4024 * v4024))), 1.1754944e-38f));
                                float v4055 = v4041 * v4027;
                                float v4056 = v4041 * v4020;
                                float v4057 = v4049 * v4012;
                                float v4058 = v4049 * v4011;
                                float v4060 = rsqrt(max(mad(v4037, v4037, mad(v4032, v4032, (v4023 * v4023))), 1.1754944e-38f));
                                float v4061 = v4049 * v4021;
                                float v4066 = v4054 * v4028;
                                float v4067 = v4054 * v4015;
                                float v4069 = v4054 * v4024;
                                float v4071 = mad(v4058, v4055, (-(v4057 * v4052)));
                                float v4073 = v4060 * v4032;
                                float v4077 = mad(v4057, v4056, (-(v4061 * v4055)));
                                float v4079 = v4060 * v4037;
                                float v4081 = mad(v4067, v4057, (-(v4066 * v4058)));
                                float v4083 = v4060 * v4023;
                                float v4267 = saturate(mad(v879, v4057, mad(v866, v4058, (v848 * v4061))));
                                float v4277 = saturate(mad(v879, v4066, mad(v866, v4067, (v848 * v4069))));
                                float v4282 = saturate(mad(v879, v4079, mad(v866, v4073, (v848 * v4083))));
                                float v4295 = ((v4267 + saturate(mad(v879, v4055, mad(v866, v4052, (v848 * v4056))))) + v4277) + v4282;
                                float v4088 = mad(v4061, v4052, (-(v4058 * v4056)));
                                float v4091 = mad(v4066, v4061, (-(v4069 * v4057)));
                                float v4098 = mad(v4069, v4058, (-(v4067 * v4061)));
                                float v4101 = mad(v4073, v4066, (-(v4079 * v4067)));
                                float v4104 = rsqrt(max(mad(v4088, v4088, mad(v4077, v4077, (v4071 * v4071))), 1.1754944e-38f));
                                float v4109 = mad(v4079, v4069, (-(v4083 * v4066)));
                                float v4113 = rsqrt(max(mad(v4098, v4098, mad(v4091, v4091, (v4081 * v4081))), 1.1754944e-38f));
                                float v4117 = mad(v4083, v4067, (-(v4073 * v4069)));
                                float v4119 = v4104 * v4077;
                                float v4120 = v4104 * v4071;
                                float v4121 = v4104 * v4088;
                                float v4125 = mad(v4079, v4052, (-(v4073 * v4055)));
                                float v4127 = v4113 * v4081;
                                float v4129 = rsqrt(max(mad(v4117, v4117, mad(v4109, v4109, (v4101 * v4101))), 1.1754944e-38f));
                                float v4132 = mad(v4083, v4055, (-(v4079 * v4056)));
                                float v4135 = v4113 * v4091;
                                float v4136 = v4113 * v4098;
                                float v4138 = mad(v4073, v4056, (-(v4083 * v4052)));
                                float v4141 = v4129 * v4101;
                                float v4142 = v4129 * v4109;
                                float v4148 = v4129 * v4117;
                                float v4149 = mad(v4121, v4136, mad(v4119, v4135, (v4120 * v4127)));
                                float v4151 = rsqrt(max(mad(v4138, v4138, mad(v4132, v4132, (v4125 * v4125))), 1.1754944e-38f));
                                float v4163 = v4151 * v4132;
                                float v4174 = v4151 * v4125;
                                float v4192 = v4151 * v4138;
                                float v4196 = mad(v4148, v4192, mad(v4142, v4163, (v4141 * v4174)));
                                float v4204 = mad(v4192, v4121, mad(v4163, v4119, (v4174 * v4120)));
                                float v4158 = mad(v4136, v4148, mad(v4135, v4142, (v4127 * v4141)));
                                float v4155 = abs(v4149);
                                float v4162 = mad(mad(-0.0043601324f, v4155, 0.019467467f), v4155, -0.045130268f);
                                float v4177 = sqrt((1.0f - v4155));
                                float v4178 = mad(mad(mad(v4162, v4155, 0.08797309f), v4155, -0.21453293f), v4155, 1.5707964f);
                                float v4217 = select((-0.0f > v4149), (v4178 * v4177), mad((-v4178), v4177, 3.1415927f));
                                float v4164 = abs(v4158);
                                float v4170 = mad(mad(-0.0043601324f, v4164, 0.019467467f), v4164, -0.045130268f);
                                float v4182 = sqrt((1.0f - v4164));
                                float v4191 = mad(mad(mad(v4170, v4164, 0.08797309f), v4164, -0.21453293f), v4164, 1.5707964f);
                                float v4252 = select((-0.0f > v4158), (v4191 * v4182), mad((-v4191), v4182, 3.1415927f));
                                float v4207 = abs(v4196);
                                float v4214 = mad(mad(-0.0043601324f, v4207, 0.019467467f), v4207, -0.045130268f);
                                float v4229 = sqrt((1.0f - v4207));
                                float v4230 = mad(mad(mad(v4214, v4207, 0.08797309f), v4207, -0.21453293f), v4207, 1.5707964f);
                                float v4268 = select((-0.0f > v4196), (v4230 * v4229), mad((-v4230), v4229, 3.1415927f));
                                float v4210 = abs(v4204);
                                float v4223 = mad(mad(-0.0043601324f, v4210, 0.019467467f), v4210, -0.045130268f);
                                float v4240 = sqrt((1.0f - v4210));
                                float v4251 = mad(mad(mad(v4223, v4210, 0.08797309f), v4210, -0.21453293f), v4210, 1.5707964f);
                                float v4274 = select((-0.0f > v4204), (v4251 * v4240), mad((-v4251), v4240, 3.1415927f));
                                float v4296 = (shadowParams.z * v4280) * max(0.0f, ((((-6.2831855f + v4217) + v4252) + v4268) + v4274));
                                if (!(0.0f < v4296)) continue;

                                float v4159 = -(0.001f + saturate(mad(v773, axis.z, mad(axis.x, v769, (axis.y * v771)))));
                                float v4160 = mad(axis.y, v4159, v771);
                                float v4161 = mad(axis.x, v4159, v769);
                                float v4169 = mad(axis.z, v4159, v773);
                                float v4199 = select((v2940 == 0.0f), 0.0f, (v2940 * rcp(mad(axis.z, v4169, mad(axis.x, v4161, (axis.y * v4160))))));
                                float v4205 = mad(v4169, v4199, (surface.z - lightPosition.z));
                                float v4206 = mad(v4160, v4199, (surface.y - lightPosition.y));
                                float v4215 = mad(v4161, v4199, (surface.x - lightPosition.x));
                                float v4226 = mad(up.z, v4205, mad(up.x, v4215, (up.y * v4206)));
                                float v4227 = mad(side.z, v4205, mad(side.x, v4215, (side.y * v4206)));
                                float v4234 = max(min(v4226, v3938), min(max(v4226, v3938), radius));
                                float v4238 = max(min(v4227, v3939), min(max(v4227, v3939), v3526));
                                float v4248 = mad(side.y, v4238, mad(up.y, v4234, delta.y));
                                float v4249 = mad(side.x, v4238, mad(up.x, v4234, delta.x));
                                float v4250 = mad(side.z, v4238, mad(up.z, v4234, delta.z));
                                float v4278 = rsqrt((1e-06f + mad(v4250, v4250, mad(v4249, v4249, (v4248 * v4248)))));
                                float v4288 = select((v4248 == 0.0f), 0.0f, (v4248 * v4278));
                                float v4293 = select((v4249 == 0.0f), 0.0f, (v4249 * v4278));
                                float v4299 = select((v4250 == 0.0f), 0.0f, (v4250 * v4278));
                                float v4304 = f16tof32((v2930 >> 16u));
                                float v4310 = (0.039788734f * v4296) * mad(4.0f, saturate(v2939), v4295);
                                float v4311 = ((v4278 * v4278) * v4280) * saturate(mad(axis.z, (-v4299), (-mad(axis.x, v4293, (axis.y * v4288)))));

                                uint3 projectionData = lights.Load3(lightBase + 112u);

                                float v4335, v4336, v4337;
                                if (hasCookie)
                                {
                                    float v4321 = rcp((1.0f - v2940)) * 0.5f;
                                    float v4322 = f16tof32((projectionData.x >> 16u)) * (v2934 * v3946);
                                    float v4323 = f16tof32(projectionData.x) * (v4304 * v3947);
                                    Texture2D<float4> v4329 = ResourceDescriptorHeap[min(cookieID, 606782u)];
                                    float4 v4330 = v4329.SampleLevel(smp0, float2(mad(v4323, v4321, 0.5f), mad((-v4322), v4321, 0.5f)), 0.0f);
                                    v4335 = v4330.x;
                                    v4336 = v4330.y;
                                    v4337 = v4330.z;
                                }
                                else
                                {
                                    v4335 = 1.0f;
                                    v4336 = 1.0f;
                                    v4337 = 1.0f;
                                }
                                if (hasProbe)
                                {
                                    float v2972 = f16tof32(projectionData.z);
                                    float v2973 = f16tof32((projectionData.z >> 16u));
                                    float v2974 = f16tof32(projectionData.y);
                                    float v2976 = f16tof32((projectionData.y >> 16u));
                                    float v4344 = rcp((1.0f - v2940));
                                    float v4347 = (-0.5f * v2940) * (v2934 + v4304);
                                    float v4352 = mad((v2974 * v3947), v4344, v2972);
                                    float v4353 = -(v2976 * v3946);
                                    Texture2D<float4> v4357 = ResourceDescriptorHeap[min(probeID, 606782u)];
                                    float4 v4358 = v4357.SampleLevel(smp1, float2(v4352, mad(v4353, v4344, v2973)), (v2969 * saturate(v4347)));
                                    float4 v4362 = v4357.SampleLevel(smp1, float2(mad(v4227, v2974, v2972), mad((-v4226), v2976, v2973)), probeLod);
                                    v4367 = v4311;
                                    v4369 = v4278;
                                    v4370 = v4299;
                                    v4371 = v4288;
                                    v4372 = v4293;
                                    v4373 = v4310;
                                    v4374 = v4335;
                                    v4375 = v4336;
                                    v4376 = v4337;
                                    v4377 = v4362.x;
                                    v4378 = v4362.y;
                                    v4379 = v4362.z;
                                    v4380 = v4358.x;
                                    v4381 = v4358.y;
                                    v4382 = v4358.z;
                                }
                                else
                                {
                                    v4367 = v4311;
                                    v4369 = v4278;
                                    v4370 = v4299;
                                    v4371 = v4288;
                                    v4372 = v4293;
                                    v4373 = v4310;
                                    v4374 = v4335;
                                    v4375 = v4336;
                                    v4376 = v4337;
                                    v4377 = 1.0f;
                                    v4378 = 1.0f;
                                    v4379 = 1.0f;
                                    v4380 = 1.0f;
                                    v4381 = 1.0f;
                                    v4382 = 1.0f;
                                }
                            }
                            else
                            {
                                continue;
                            }
                            v4384 = v4367;
                            v4386 = v4369;
                            v4387 = v4370;
                            v4388 = v4371;
                            v4389 = v4372;
                            v4390 = v4373;
                            v4391 = v4374;
                            v4392 = v4375;
                            v4393 = v4376;
                            v4394 = v4377;
                            v4395 = v4378;
                            v4396 = v4379;
                            v4397 = v4380;
                            v4398 = v4381;
                            v4399 = v4382;
                            v4401 = distance2;
                            v4402 = v4384;
                            v4403 = direction.z;
                            v4405 = direction.x;
                            v4406 = v4386;
                            v4407 = direction.y;
                            v4408 = v4387;
                            v4409 = v4388;
                            v4410 = v4389;
                            v4411 = v4390;
                            v4412 = v4391;
                            v4413 = v4392;
                            v4414 = v4393;
                            v4415 = v4394;
                            v4416 = v4395;
                            v4417 = v4396;
                            v4418 = v4397;
                            v4419 = v4398;
                            v4420 = v4399;
                        }
                        else
                        {
                            float v3529 = v3526 * 0.5f;
                            float v3530 = v3526 * axis.x;
                            float v3531 = v3526 * axis.y;
                            float v3535 = v3526 * axis.z;
                            float v3538 = lightPosition.y - (axis.y * v3529);
                            float v3539 = lightPosition.x - (axis.x * v3529);
                            float v3541 = lightPosition.z - (axis.z * v3529);
                            float v3549 = mad(v3535, (surface.z - v3541), mad(v3530, (surface.x - v3539), (v3531 * (surface.y - v3538))));
                            float v3552 = select((v3549 == 0.0f), 0.0f, (v3549 * rcp(mad(v3535, v3535, mad(v3531, v3531, (v3530 * v3530))))));
                            float v3553 = saturate(v3552);
                            float v3554 = mad(v3553, v3531, v3538);
                            float v3555 = mad(v3553, v3530, v3539);
                            float v3556 = mad(v3553, v3535, v3541);
                            float v3557 = v3554 - surface.y;
                            float v3558 = v3555 - surface.x;
                            float v3559 = v3556 - surface.z;
                            float v3565 = mad(v3559, v3559, mad(v3558, v3558, (v3557 * v3557)));
                            float v3566 = rsqrt(v3565);
                            float v3570 = select((v3557 == 0.0f), 0.0f, (v3557 * v3566));
                            float v3573 = select((v3558 == 0.0f), 0.0f, (v3558 * v3566));
                            float v3576 = select((v3559 == 0.0f), 0.0f, (v3559 * v3566));
                            float v3580 = select((radius2 == 0.0f), 0.0f, (radius2 * rcp(v3565)));
                            float v3663 = v2942 * v3565;
                            float v3668 = saturate(mad((-v3663), v3663, 1.0f));
                            float v3680 = ((v3668 * v3668) * v2922) * saturate(mad(v2958, v3565, cookieParams.z));
                            float v3684 = (shadowParams.z * v3580) * v3680;
                            if (!(0.0f < v3684)) continue;

                            float v3583 = mad(v879, v3576, mad(v866, v3573, (v848 * v3570)));
                            uint v3586 = asuint(sqrt(abs(v3583)));
                            float v3590 = sqrt(saturate(mad(rsqrt(v3580), 0.01010101f, -0.01010101f)));
                            uint v3592 = select((0.0f > v3583), (v3586 ^ 0x80000000u), v3586);
                            float4 v3597 = tex10.SampleLevel(smp0, float2(mad(asfloat(v3592), 0.5f, 0.5f), v3590), 0.0f);
                            float v3599 = roughness2 * roughness2;
                            float v3602 = mad(mad(v3558, v3566, (-v769)), v3599, v769);
                            float v3603 = mad(mad(v3557, v3566, (-v771)), v3599, v771);
                            float v3606 = v3538 - surface.y;
                            float v3608 = mad(mad(v3559, v3566, (-v773)), v3599, v773);
                            float v3609 = v3539 - surface.x;
                            float v3613 = v3541 - surface.z;
                            float v3616 = mad(v3535, v3608, mad(v3530, v3602, (v3531 * v3603)));
                            float v3621 = -mad(v3535, v3613, mad(v3530, v3609, (v3531 * v3606)));
                            float v3622 = mad(v3616, mad(v3608, v3613, mad(v3602, v3609, (v3603 * v3606))), v3621);
                            float v3627 = saturate(select((v3622 == 0.0f), 0.0f, (v3622 * rcp(mad((-v3616), v3616, (v3526 * v3526))))));
                            float v3628 = mad(v3531, v3627, v3606);
                            float v3629 = mad(v3530, v3627, v3609);
                            float v3630 = mad(v3535, v3627, v3613);
                            float v3635 = mad(v3630, v3608, mad(v3629, v3602, (v3628 * v3603)));
                            float v3637 = mad(v3635, v3603, (-v3628));
                            float v3639 = mad(v3635, v3602, (-v3629));
                            float v3641 = mad(v3635, v3608, (-v3630));
                            float v3645 = 0.003921569f * float((v2950 >> 24u));
                            float v3646 = mad(v3645, (lightPosition.z - v3556), v3559);
                            float v3647 = mad(v3645, (lightPosition.y - v3554), v3557);
                            float v3649 = mad(v3645, (lightPosition.x - v3555), v3558);
                            float v3654 = 0.0001f + mad(v3641, v3641, mad(v3639, v3639, (v3637 * v3637)));
                            float v3656 = mad(side.z, v3646, mad(side.x, v3649, (side.y * v3647)));
                            float v3658 = mad(axis.z, v3646, mad(axis.x, v3649, (axis.y * v3647)));
                            float v3662 = saturate(select((radius == 0.0f), 0.0f, (rsqrt(v3654) * radius)));
                            float v3664 = mad(v3662, v3637, v3628);
                            float v3665 = mad(v3662, v3639, v3629);
                            float v3669 = mad(v3662, v3641, v3630);
                            float v3670 = v3662 * v3637;
                            float v3672 = v3662 * v3639;
                            float v3681 = v3662 * v3641;
                            float v3682 = rsqrt((0.0001f + mad(v3669, v3669, mad(v3665, v3665, (v3664 * v3664)))));
                            float v3687 = mad((-up.z), v3646, (-mad(up.x, v3649, (up.y * v3647))));
                            float v3691 = select((v3665 == 0.0f), 0.0f, (v3665 * v3682));
                            float v3694 = select((v3664 == 0.0f), 0.0f, (v3664 * v3682));
                            float v3697 = select((v3669 == 0.0f), 0.0f, (v3669 * v3682));
                            float v3698 = (v3682 * v3682) * v3680;
                            float v3699 = v3684 * v3597.x;

                            float v3765, v3766, v3767;
                            if (hasCookie)
                            {
                                TextureCube<float4> v3738 = ResourceDescriptorHeap[min(cookieID, 606782u)];
                                float4 v3760 = v3738.SampleLevel(smp0, lightCubeDirection(v3656, v3687, v3658), 0.0f);
                                v3765 = v3760.x;
                                v3766 = v3760.y;
                                v3767 = v3760.z;
                            }
                            else
                            {
                                v3765 = 1.0f;
                                v3766 = 1.0f;
                                v3767 = 1.0f;
                            }
                            if (hasProbe)
                            {
                                float v3771 = mad((-v3670), roughness, v3664);
                                float v3773 = mad((-v3672), roughness, v3665);
                                float v3776 = mad((-v3681), roughness, v3669);
                                float v3779 = select((v3771 == 0.0f), 0.0f, (v3771 * v3682));
                                float v3782 = select((v3773 == 0.0f), 0.0f, (v3773 * v3682));
                                float v3786 = select((v3776 == 0.0f), 0.0f, (v3776 * v3682));
                                float v3805 = mad(v3786, v3630, mad(v3782, v3629, (v3779 * v3628)));
                                float v3809 = v3805 - sqrt(mad(v3805, v3805, (radius2 - mad(v3630, v3630, mad(v3629, v3629, (v3628 * v3628))))));
                                float v3811 = mad(v3809, v3779, (surface.y - lightPosition.y));
                                float v3813 = mad(v3809, v3782, (surface.x - lightPosition.x));
                                float v3817 = mad(v3809, v3786, (surface.z - lightPosition.z));
                                float v3821 = mad(axis.x, v3813, (axis.y * v3811));
                                float v3827 = mad(up.z, v3817, mad(up.x, v3813, (up.y * v3811)));
                                float v3828 = mad(side.z, v3817, mad(side.x, v3813, (side.y * v3811)));
                                TextureCube<float4> v3881 = ResourceDescriptorHeap[min(probeID, 606782u)];
                                float4 v3903 = v3881.SampleLevel(smp2, lightCubeDirection(-v3828, v3827, -mad(axis.z, v3817, v3821)), probeLod);
                                float4 v3928 = v3881.SampleLevel(smp2, lightCubeDirection(v3656, v3687, v3658), 40.0f * radius);
                                v4401 = v3565;
                                v4402 = v3698;
                                v4403 = v3576;
                                v4405 = v3573;
                                v4406 = v3682;
                                v4407 = v3570;
                                v4408 = v3697;
                                v4409 = v3694;
                                v4410 = v3691;
                                v4411 = v3699;
                                v4412 = v3765;
                                v4413 = v3766;
                                v4414 = v3767;
                                v4415 = v3903.x;
                                v4416 = v3903.y;
                                v4417 = v3903.z;
                                v4418 = v3928.x;
                                v4419 = v3928.y;
                                v4420 = v3928.z;
                            }
                            else
                            {
                                v4401 = v3565;
                                v4402 = v3698;
                                v4403 = v3576;
                                v4405 = v3573;
                                v4406 = v3682;
                                v4407 = v3570;
                                v4408 = v3697;
                                v4409 = v3694;
                                v4410 = v3691;
                                v4411 = v3699;
                                v4412 = v3765;
                                v4413 = v3766;
                                v4414 = v3767;
                                v4415 = 1.0f;
                                v4416 = 1.0f;
                                v4417 = 1.0f;
                                v4418 = 1.0f;
                                v4419 = 1.0f;
                                v4420 = 1.0f;
                            }
                        }
                    }
                    else
                    {
                        uint v3235 = asuint(sqrt(abs(v2939)));
                        float v3238 = select((radius2 == 0.0f), 0.0f, (radius2 * rcp(distance2)));
                        float v3268 = v2942 * distance2;
                        float v3274 = saturate(mad((-v3268), v3268, 1.0f));
                        float v3285 = ((v3274 * v3274) * v2922) * saturate(mad(distance2, v2958, cookieParams.z));
                        float v3289 = (shadowParams.z * v3238) * v3285;
                        if (!(0.0f < v3289)) continue;

                        uint v3241 = select((0.0f > v2939), (v3235 ^ 0x80000000u), v3235);
                        float v3247 = sqrt(saturate(mad(rsqrt(v3238), 0.01010101f, -0.01010101f)));
                        float4 v3248 = tex10.SampleLevel(smp0, float2(mad(asfloat(v3241), 0.5f, 0.5f), v3247), 0.0f);
                        float v3252 = mad(delta.z, v773, mad(delta.x, v769, (delta.y * v771)));
                        float v3253 = -delta.y;
                        float v3254 = mad(v3252, v771, v3253);
                        float v3255 = -delta.x;
                        float v3256 = mad(v3252, v769, v3255);
                        float v3257 = -delta.z;
                        float v3258 = mad(v3252, v773, v3257);
                        float v3262 = rsqrt(mad(v3258, v3258, mad(v3256, v3256, (v3254 * v3254))));
                        float v3266 = saturate(select((radius == 0.0f), 0.0f, (v3262 * radius)));
                        float v3267 = mad(v3266, v3254, delta.y);
                        float v3269 = mad(v3266, v3256, delta.x);
                        float v3270 = mad(v3266, v3258, delta.z);
                        float v3283 = rsqrt(mad(v3270, v3270, mad(v3269, v3269, (v3267 * v3267))));
                        float v3290 = mad(axis.z, direction.z, mad(axis.x, direction.x, (axis.y * direction.y)));
                        float v3293 = mad((-up.z), direction.z, (-mad(up.x, direction.x, (up.y * direction.y))));
                        float v3295 = mad(side.z, direction.z, mad(side.x, direction.x, (side.y * direction.y)));
                        float v3298 = select((v3270 == 0.0f), 0.0f, (v3270 * v3283));
                        float v3301 = select((v3267 == 0.0f), 0.0f, (v3267 * v3283));
                        float v3304 = select((v3269 == 0.0f), 0.0f, (v3269 * v3283));
                        float v3305 = (v3283 * v3283) * v3285;
                        float v3306 = v3289 * v3248.x;

                        float v3372, v3373, v3374;
                        if (hasCookie)
                        {
                            TextureCube<float4> v3345 = ResourceDescriptorHeap[min(cookieID, 606782u)];
                            float4 v3367 = v3345.SampleLevel(smp0, lightCubeDirection(v3295, v3293, v3290), 0.0f);
                            v3372 = v3367.x;
                            v3373 = v3367.y;
                            v3374 = v3367.z;
                        }
                        else
                        {
                            v3372 = 1.0f;
                            v3373 = 1.0f;
                            v3374 = 1.0f;
                        }
                        if (hasProbe)
                        {
                            float v3381 = mad((direction.y - v3301), roughness, v3301);
                            float v3382 = mad((direction.x - v3304), roughness, v3304);
                            float v3383 = mad((direction.z - v3298), roughness, v3298);
                            float v3387 = mad(v3383, delta.z, mad(v3382, delta.x, (v3381 * delta.y)));
                            float v3390 = v3387 - sqrt(mad(v3387, v3387, (radius2 - distance2)));
                            float v3404 = mad(v3390, v3381, v3253);
                            float v3405 = mad(v3390, v3382, v3255);
                            float v3406 = mad(v3390, v3383, v3257);
                            float v3417 = mad(axis.x, v3405, (axis.y * v3404));
                            float v3421 = mad(up.z, v3406, mad(up.x, v3405, (up.y * v3404)));
                            float v3422 = mad(side.z, v3406, mad(side.x, v3405, (side.y * v3404)));
                            TextureCube<float4> v3473 = ResourceDescriptorHeap[min(probeID, 606782u)];
                            float4 v3495 = v3473.SampleLevel(smp2, lightCubeDirection(-v3422, v3421, -mad(axis.z, v3406, v3417)), probeLod);
                            float4 v3520 = v3473.SampleLevel(smp2, lightCubeDirection(v3295, v3293, v3290), 40.0f * radius);
                            v4384 = v3305;
                            v4386 = v3283;
                            v4387 = v3298;
                            v4388 = v3301;
                            v4389 = v3304;
                            v4390 = v3306;
                            v4391 = v3372;
                            v4392 = v3373;
                            v4393 = v3374;
                            v4394 = v3495.x;
                            v4395 = v3495.y;
                            v4396 = v3495.z;
                            v4397 = v3520.x;
                            v4398 = v3520.y;
                            v4399 = v3520.z;
                        }
                        else
                        {
                            v4384 = v3305;
                            v4386 = v3283;
                            v4387 = v3298;
                            v4388 = v3301;
                            v4389 = v3304;
                            v4390 = v3306;
                            v4391 = v3372;
                            v4392 = v3373;
                            v4393 = v3374;
                            v4394 = 1.0f;
                            v4395 = 1.0f;
                            v4396 = 1.0f;
                            v4397 = 1.0f;
                            v4398 = 1.0f;
                            v4399 = 1.0f;
                        }
                        v4401 = distance2;
                        v4402 = v4384;
                        v4403 = direction.z;
                        v4405 = direction.x;
                        v4406 = v4386;
                        v4407 = direction.y;
                        v4408 = v4387;
                        v4409 = v4388;
                        v4410 = v4389;
                        v4411 = v4390;
                        v4412 = v4391;
                        v4413 = v4392;
                        v4414 = v4393;
                        v4415 = v4394;
                        v4416 = v4395;
                        v4417 = v4396;
                        v4418 = v4397;
                        v4419 = v4398;
                        v4420 = v4399;
                    }
                }
                else
                {
                    uint v2978 = asuint(shadowParams.w);
                    uint v2983 = asuint(sqrt(abs(v2939)));
                    float v2986 = 0.003921569f * float((lightFlags.x >> 24u));
                    float v2988 = mad(axis.y, v2940, (-delta.y));
                    uint v2990 = select((0.0f > v2939), (v2983 ^ 0x80000000u), v2983);
                    float v2992 = mad(axis.x, v2940, (-delta.x));
                    float v2994 = mad(axis.z, v2940, (-delta.z));
                    float v2997 = mad(axis.y, v2986, lightPosition.y);
                    float v2998 = v2997 - surface.y;
                    float v2999 = mad(axis.x, v2986, lightPosition.x);
                    float v3000 = v2999 - surface.x;
                    float v3001 = mad(axis.z, v2986, lightPosition.z);
                    float v3003 = v3001 - surface.z;
                    float v3009 = mad(v3003, v3003, mad(v3000, v3000, (v2998 * v2998)));
                    float v3014 = mad(axis.z, v3003, mad(axis.x, v3000, (axis.y * v2998)));
                    float v3022 = tex2.Load<float>(((lightIndex << 3u) + ((shifts >> 24u) & 12u)));
                    float v3026 = rsqrt(max(v3009, 1.1754944e-38f));
                    float v3027 = f16tof32((lightFlags.y >> 16u));
                    float v3031 = select((radius2 == 0.0f), 0.0f, (radius2 * rcp((radius2 + v3009))));
                    float v3033 = -v2940;
                    float v3046 = -(0.001f + saturate(mad(v773, axis.z, mad(axis.x, v769, (axis.y * v771)))));
                    float v3047 = mad(axis.y, v3046, v771);
                    float v3048 = mad(axis.x, v3046, v769);
                    float v3049 = mad(axis.z, v3046, v773);
                    float v3056 = select((v3014 == 0.0f), 0.0f, (v3014 * rcp(mad(axis.z, v3049, mad(axis.x, v3048, (axis.y * v3047))))));
                    float v3057 = mad(v3047, v3056, (surface.y - v2997));
                    float v3058 = mad(v3048, v3056, (surface.x - v2999));
                    float v3059 = mad(v3049, v3056, (surface.z - v3001));
                    float v3064 = axis.y * direction.y;
                    float v3065 = v2942 * distance2;
                    float v3074 = saturate(mad((-v3065), v3065, 1.0f));
                    float v3077 = saturate((max(0.0f, (v3033 - f16tof32((v2978 >> 16u)))) * f16tof32(v2978)));
                    float v3081 = saturate(mad((-axis.z), direction.z, mad(axis.x, (-direction.x), (-v3064))));
                    float v3082 = rsqrt(mad(v3059, v3059, mad(v3058, v3058, (v3057 * v3057))));
                    float v3087 = saturate(mad(v3081, f16tof32(lightParams.w), f16tof32((lightParams.w >> 16u))));
                    float v3091 = (f16tof32(lightFlags.y) - v3027) * (v3077 * v3077);
                    float v3093 = sqrt(mad(v2994, v2994, mad(v2992, v2992, (v2988 * v2988))));
                    float v3097 = saturate(select((radius == 0.0f), 0.0f, (radius * v3082)));
                    float v3098 = -v3087;
                    float v3102 = v3087 * v3087;
                    float v3103 = mad(v3097, v3057, v2998);
                    float v3104 = mad(v3097, v3058, v3000);
                    float v3105 = mad(v3097, v3059, v3003);
                    float v3107 = saturate(mad(distance2, v2958, cookieParams.z));
                    float v3109 = saturate((mad(v3091, mad(v3077, -2.0f, 3.0f), v3027) * v3093));
                    float v3116 = mad((v3102 * v3102), mad(v3098, v3087, mad(v3098, v3087, 3.0f)), mad(v3087, v3098, v3087));
                    float v3117 = (((v3074 * v3074) * (select((v3022 >= v3033), 1.0f, 0.0f) * v2922)) * v3107) * v3087;
                    float v3125 = v3000 * v3026;
                    float v3126 = rsqrt((1e-06f + mad(v3105, v3105, mad(v3104, v3104, (v3103 * v3103)))));
                    float v3127 = v2998 * v3026;
                    float v3128 = (v3117 * v3116) * mad((-(v3109 * v3109)), mad(v3109, -2.0f, 3.0f), 1.0f);
                    float v3130 = (shadowParams.z * v3031) * v3128;
                    if (!(0.0f < v3130)) continue;

                    float v3038 = sqrt(saturate(mad(rsqrt(v3031), 0.01010101f, -0.01010101f)));
                    float4 v3039 = tex10.SampleLevel(smp0, float2(mad(asfloat(v2990), 0.5f, 0.5f), v3038), 0.0f);
                    float v3131 = v3033 - v2986;
                    float v3133 = v3003 * v3026;
                    float v3136 = select((v3103 == 0.0f), 0.0f, (v3103 * v3126));
                    float v3139 = select((v3105 == 0.0f), 0.0f, (v3105 * v3126));
                    float v3142 = select((v3104 == 0.0f), 0.0f, (v3104 * v3126));
                    float v3143 = (v3126 * v3126) * v3128;
                    float v3144 = v3130 * v3039.x;

                    uint3 projectionData = lights.Load3(lightBase + 112u);

                    float v3183, v3184, v3185;
                    if (hasCookie)
                    {
                        float v3158 = f16tof32(lightShape.z);
                        float v3159 = rcp((f16tof32((lightShape.z >> 16u)) * mad(axis.z, direction.z, mad(axis.x, direction.x, v3064))));
                        float v3160 = v3158 * mad(side.z, direction.z, mad(side.x, direction.x, (side.y * direction.y)));
                        float v3161 = v3158 * mad(up.z, direction.z, mad(up.x, direction.x, (up.y * direction.y)));
                        float v3167 = select((v3160 == 0.0f), 0.0f, (v3160 * v3159));
                        float v3170 = select((v3161 == 0.0f), 0.0f, (v3161 * v3159));
                        float v3174 = mad(mad(-0.5f, f16tof32((projectionData.x >> 16u)), -0.0f), v3170, 0.5f);
                        Texture2D<float4> v3177 = ResourceDescriptorHeap[min(cookieID, 606782u)];
                        float4 v3178 = v3177.SampleLevel(smp3, float2(mad((0.5f * f16tof32(projectionData.x)), v3167, 0.5f), v3174), 0.0f);
                        v3183 = v3178.x;
                        v3184 = v3178.y;
                        v3185 = v3178.z;
                    }
                    else
                    {
                        v3183 = 1.0f;
                        v3184 = 1.0f;
                        v3185 = 1.0f;
                    }
                    if (hasProbe)
                    {
                        float v2972 = f16tof32(projectionData.z);
                        float v2973 = f16tof32((projectionData.z >> 16u));
                        float v2974 = f16tof32(projectionData.y);
                        float v2976 = f16tof32((projectionData.y >> 16u));
                        float v3194 = -v3000;
                        float v3200 = rcp((1.0f + v3131));
                        float v3202 = -v3003;
                        float v3208 = mad(mad(side.z, v3059, mad(side.x, v3058, (side.y * v3057))), v2974, v2972);
                        float v3211 = -mad(up.z, v3059, mad(up.x, v3058, (up.y * v3057)));
                        Texture2D<float4> v3216 = ResourceDescriptorHeap[min(probeID, 606782u)];
                        float4 v3217 = v3216.SampleLevel(smp1, float2(v3208, mad(v3211, v2976, v2973)), probeLod);
                        float v3221 = mad((v2974 * mad(v3202, side.z, mad(v3194, side.x, (-(side.y * v2998))))), v3200, v2972);
                        float v3223 = mad((-(v2976 * mad(v3202, up.z, mad(v3194, up.x, (-(up.y * v2998)))))), v3200, v2973);
                        float4 v3224 = v3216.SampleLevel(smp1, float2(v3221, v3223), (v2969 * saturate((v3131 * v2934))));
                        v4401 = distance2;
                        v4402 = v3143;
                        v4403 = v3133;
                        v4405 = v3125;
                        v4406 = v3126;
                        v4407 = v3127;
                        v4408 = v3139;
                        v4409 = v3136;
                        v4410 = v3142;
                        v4411 = v3144;
                        v4412 = v3183;
                        v4413 = v3184;
                        v4414 = v3185;
                        v4415 = v3217.x;
                        v4416 = v3217.y;
                        v4417 = v3217.z;
                        v4418 = v3224.x;
                        v4419 = v3224.y;
                        v4420 = v3224.z;
                    }
                    else
                    {
                        v4401 = distance2;
                        v4402 = v3143;
                        v4403 = v3133;
                        v4405 = v3125;
                        v4406 = v3126;
                        v4407 = v3127;
                        v4408 = v3139;
                        v4409 = v3136;
                        v4410 = v3142;
                        v4411 = v3144;
                        v4412 = v3183;
                        v4413 = v3184;
                        v4414 = v3185;
                        v4415 = 1.0f;
                        v4416 = 1.0f;
                        v4417 = 1.0f;
                        v4418 = 1.0f;
                        v4419 = 1.0f;
                        v4420 = 1.0f;
                    }
                }
                float v2870 = sqrt(distance2);
                uint v2682 = (lightParams.x >> 9u) & 511u;
                float v4701 = 0.0f;
                // The transmission lookup is unused for weak shadows and missing entries.
                if (v2682 != 511u && 0.5f <= shadowStrength)
                {
                    uint entry = v2682 * 136u + ((shifts >> 26u) & 12u);
                    bool masked = (surfaceFlags & 64u) != 0u;
                    if (!masked || (tex1.Load(entry) & 8u) != 0u)
                    {
                        float fade = 1.0f;
                        if ((lightParams.z & 0x10000000u) == 0u)
                        {
                            float2 falloff = tex1.Load<float2>(entry + 104u);
                            float offset = masked ? 1.0f - falloff.x : 0.0f;
                            fade = offset + falloff.y * v2870;
                        }
                        float v2955 = (1.0f - shadowStrength) + fade;
                        v4701 = saturate(-111.111115f * (-0.01f + v2955));
                    }
                }

                float v4425 = 0.003921569f * float(((v2676 >> 9u) & 255u));
                float v4427 = mad(v4425, (-1.0f + v4419), 1.0f);
                float v4428 = mad(v4425, (-1.0f + v4418), 1.0f);
                float v4429 = mad(v4425, (-1.0f + v4420), 1.0f);
                float v4433 = mad((v4427 - v4416), v892, v4416);
                float v4435 = mad((v4428 - v4415), v892, v4415);
                float4 v4441 = tex3.Load<float4>((((511u & lightParams.x) << 4u) + ((shifts >> 22u) & 12u)));
                float v4447 = mad((v4429 - v4417), v892, v4417);
                float v4448 = f16tof32((32736u & (lightFlags.z << 5u)));
                float v4449 = v4441.z * v4441.w;
                float v4450 = v4441.y * v4441.w;
                float v4451 = v4441.x * v4441.w;

                float v4496, v4497, v4498, v4499;
                if (hasCookie)
                {
                    uint v4454 = lightFlags.x & 0xffffffu;

                    float v4475, v4476, v4477;
                    if (v4454 == 0u)
                    {
                        v4475 = v4412;
                        v4476 = v4413;
                        v4477 = v4414;
                    }
                    else
                    {
                        float v4463 = 1.0f - v4413;
                        v4475 = saturate(mad(0.003921569f, float((lightFlags.x & 255u)), v4463)) * v4412;
                        v4476 = saturate(mad(0.003921569f, float(((v4454 >> 8u) & 255u)), v4463)) * v4412;
                        v4477 = saturate(mad(0.003921569f, float((v4454 >> 16u)), v4463)) * v4412;
                    }
                    float v4483 = saturate(mad(f16tof32(asuint(cookieParams.y)), v4401, lightScale.y));
                    float v4485 = mad(v4483, (1.0f - v4475), v4475);
                    float v4486 = mad(v4483, (1.0f - v4476), v4476);
                    float v4487 = mad(v4483, (1.0f - v4477), v4477);
                    v4496 = (0.33333334f * v4448) * ((v4485 + v4486) + v4487);
                    v4497 = v4449 * v4487;
                    v4498 = v4450 * v4486;
                    v4499 = v4451 * v4485;
                }
                else
                {
                    v4496 = v4448;
                    v4497 = v4449;
                    v4498 = v4450;
                    v4499 = v4451;
                }
                float v4534, v4535, v4536;
                if ((0x40000u & lightParams.z) == 0u)
                {
                    v4534 = 1.0f;
                    v4535 = 1.0f;
                    v4536 = 1.0f;
                }
                else
                {
                    float v4520 = exp2(((-1.442695f * v730) * v2870));
                    float v4521 = exp2(((-1.442695f * v749) * v2870));
                    float v4522 = exp2(((-1.442695f * v753) * v2870));
                    float v4527 = max((-direction.z), 0.0f);
                    float v4529 = (v4527 * v4527) * v4527;
                    v4534 = v4529 * v4520;
                    v4535 = v4529 * v4521;
                    v4536 = v4529 * v4522;
                }
                float v4546 = v4536 * v4499;
                float v4547 = v4535 * v4498;
                float v4548 = v4534 * v4497;
                float v4549 = mad(normal.z, v4408, mad(normal.x, v4410, (normal.y * v4409)));
                float v4550 = mad(v502, v4408, mad(v499, v4410, (v500 * v4409)));
                float v4551 = mad(v818, v4408, mad(v832, v4410, (v828 * v4409)));
                float v4552 = f16tof32((lightFlags.z >> 16u)) * v4406;
                float v4553 = (v4441.w * v4411) * v4496;

                float v4563, v4564, v4565, v4566, v4567;
                float v4568;
                if (hasProbe)
                {
                    v4563 = v4548 * v4447;
                    v4564 = v4547 * v4433;
                    v4565 = v4546 * v4435;
                    v4566 = v4548 * v4429;
                    v4567 = v4547 * v4427;
                    v4568 = v4546 * v4428;
                }
                else
                {
                    v4563 = v4548;
                    v4564 = v4547;
                    v4565 = v4546;
                    v4566 = v4548;
                    v4567 = v4547;
                    v4568 = v4546;
                }
                float luminance = mad(0.0721f, v4563, mad(0.2125f, v4565, (0.7154f * v4564)));
                float3 contribution = float3(v4563, v4564, v4565);
                contribution = mad(luminance - contribution, materialReflection, contribution);

                float v4602 = 1.0f - roughness;
                float v4607 = saturate(mad(v4550, 0.5f, 0.5f));
                float v4609 = saturate(mad(v760, 0.5f, 0.5f));
                float v4612 = mad(0.75f, (roughness - v4602), v4602);
                float v4613 = max(1.1920929e-07f, (mad(v872, v872, (v882 * v882)) * mad(v4551, v4551, (v4549 * v4549))));
                float v4615 = 1.0f - v4612;
                float v4619 = saturate((v763 * abs(v760)));
                float4 v4621 = tex9.SampleLevel(smp0, float3(v4607, v4609, v4612), 0.0f);
                float v4627 = saturate(mad(v903, 0.5f, 0.5f));
                float v4628 = 0.1f + roughness2;
                float v4631 = v858 * v798;
                float4 v4634 = tex9.SampleLevel(smp0, float3(v4607, v4609, roughness), 0.0f);
                float4 v4639 = tex9.SampleLevel(smp0, float3(v4607, v4609, mad(0.75f, (v4612 - v4615), v4615)), 0.0f);
                float v4647 = min(max((mad(v4551, v872, (v4549 * v882)) * rsqrt(v4613)), -1.0f), 1.0f);
                float v4650 = 1.001f * (v4628 * v4628);
                float v4653 = saturate(mad(v4647, 0.5f, 0.5f));
                float4 v4663 = tex11.SampleLevel(smp0, float3(v4619, mad(v4653, 0.48412699f, 0.515873f), v4627), 0.0f);
                float4 v4667 = tex11.SampleLevel(smp0, float3(v4619, (0.48412699f * v4653), v4627), 0.0f);
                float v4674 = v864 * v798;
                float v4675 = v862 * v798;
                float v4678 = sqrt(saturate(mad((-v4550), v4550, 1.0f)));
                float v4681 = select((v4650 == 0.0f), 0.0f, (v4650 * rcp(mad((0.25f * v4552), mad(3.0f, v4628, v4552), v4650))));
                float v4682 = v4675 * v4675;
                float v4683 = v4674 * v4674;
                float v4684 = v4631 * v4631;
                float v4691 = 0.15915494f * v4678;
                float v4700 = saturate(mad(v505, v4403, mad(v503, v4405, (v504 * v4407))));
                float v4704 = v4701 * v73.w;
                float v4713 = mad((mad((-v4701), v73.w, 1.0f) * v4700), saturate((v4647 + 1.0f)), v4704);
                float v4715 = 0.15915494f * v4621.w;
                float v4716 = 0.15915494f * v4634.w;
                float v4717 = (0.15915494f * v826) * v4639.x;
                float v4718 = 0.15915494f * v4639.z;
                float v4719 = 0.15915494f * v4639.w;
                float v4720 = 0.15915494f * v4639.y;
                float v4738 = mad(v4720, v862, mad(v4719, v909, mad(v4718, v874, mad(v4682, v4691, v4717))));
                float v4739 = mad(v4720, v864, mad(v4719, v908, mad(v4718, v877, mad(v4683, v4691, v4717))));
                float v4740 = mad(0.333f, mad(0.31830987f, v4678, (-v4663.x)), v4663.x);
                float v4741 = mad(0.25f, (v4678 - v4663.z), v4663.z);
                float v4742 = v4621.y * v4663.y;
                float v4744 = mad(v4720, v858, mad(v4719, v907, mad(v4718, v876, mad(v4684, v4691, v4717))));
                float v4747 = v4621.z * v4741;
                float v4748 = mad(0.333f, (v4663.y - v4667.y), v4667.y) * v4634.y;
                float v4749 = (v4740 * v826) * v4621.x;
                float v4755 = mad(0.25f, (v4741 - v4667.z), v4667.z) * v4634.z;
                float v4765 = mad(v4682, v4738, mad(v4755, v874, mad(v4748, v862, (v4716 * v909))));
                float v4767 = mad(v4683, v4739, mad(v4755, v877, mad(v4748, v864, (v4716 * v908))));
                float v4768 = mad(v4684, v4744, mad(v4755, v876, mad(v4748, v858, (v4716 * v907))));
                float v4776 = v4713 * mad(-0.5f, v4704, 1.5f);
                float v4782 = (mad(mad(v4742, v862, mad(v4715, v909, mad(v4747, v874, v4749))), v4675, v4765) * v805.x) * v4776;
                float v4783 = (mad(mad(v4742, v864, mad(v4715, v908, mad(v4747, v877, v4749))), v4674, v4767) * v803.x) * v4776;
                float v4784 = (mad(mad(v4742, v858, mad(v4715, v907, mad(v4747, v876, v4749))), v4631, v4768) * v801.x) * v4776;
                float v4785 = ((v4634.x * v826) * mad(0.333f, (v4740 - v4667.x), v4667.x)) * v4776;
                direct = mad((contribution * v4402) * v4681, v4785, direct);
                float3 response = float3(v4782, v4783, v4784) * rcp(max(1e-06f, albedo.xyz));
                specular = mad((float3(v4568, v4567, v4566) * v4402) * v4681, response, specular);
                scattered = mad(float3(v904, v905, v906) * v830, v4553, scattered);
            }
        }
    }

    // Finish indirect lighting and pack both targets.
    bool noMaterial = 65535u == materialID;
    float2 lightScaleData = tex7.Load<float2>(((shifts >> 14u) & 12u));
    uint v4860 = select((1u == (3u & surfaceFlags)), 1u, 0u);
    float v4861 = mad((v830 + sqrt(saturate(v837))), -0.5f, 1.0f);
    float v4863 = viewport.z * pixelCenterX;
    float v4864 = viewport.w * pixelCenterY;
    float4 v4865 = tex38.SampleLevel(smp1, float2(v901, mad(v714, 0.5f, 0.5f)), 0.0f);
    float4 v4868 = tex25.SampleLevel(smp4, float2(v4863, v4864), 0.0f);
    float v4873 = mad(v894, 0.65000004f, 0.55f);
    float v4876 = mad(exp2(((-7.213475f * material.x) * v4861)), 0.6816901f, 0.31830987f);
    float v4879 = v1345 * mad((mad(v894, 0.15999997f, 1.4f) - v4873), v894, v4873);
    float4 v4880 = tex37.SampleLevel(smp0, float2(v4863, v4864), 0.0f);
    float v4886 = lightScaleData.x * v4868.y;
    float v4887 = lightScaleData.x * v4868.x;
    float v4888 = mad(v4865.x, (saturate((49.5f * v895)) - v896), (v4865.y * v896));
    float v4889 = lightScaleData.x * v4868.z;
    float v4896 = (v4876 * mad(v1340, 0.91f, 0.19500001f)) * mad((-v4879), v4888, 1.0f);
    float v4898 = mad(0.0721f, v4889, mad(0.2125f, v4887, (0.7154f * v4886)));
    float v4899 = -lightScaleData.x;
    float v4907 = (v4879 * v4888) * mad((-1.0f + rcp(v4865.y)), v896, 1.0f);
    float v4910 = lightScaleData.x * (v4896 * v4880.y);
    float v4911 = lightScaleData.x * (v4896 * v4880.x);
    float v4912 = lightScaleData.x * (v4896 * v4880.z);
    float v4913 = v4907 * mad(mad(v4868.y, v4899, v4898), materialReflection, v4886);
    float v4914 = v4907 * mad(mad(v4899, v4868.x, v4898), materialReflection, v4887);
    float v4915 = v4907 * mad(mad(v4868.z, v4899, v4898), materialReflection, v4889);

    uint sunMask = ((materialFlags >> 1u) & 1u) | v4860;

    float v4993, v4994, v4995, v4996, v4997;
    float v4998;
    if (0u != sunMask)
    {
        uint v4946 = (shifts >> 6u) & 12u;
        float4 v4948 = sunData.Load<float4>((144u + v4946));
        float3 v4954 = sunData.Load<float3>((164u + v4946));
        float v4963 = sunData.Load<float>((24u + v4946));
        float3 v4965 = sunData.Load<float3>(v4946);
        float v4971 = exp2(select((v4948.w == 0.0f), 0.0f, (v4948.w * log2(saturate((1.0f - v899))))));
        float v4978 = mad((v4948.z - v4948.y), saturate(select((depth == 0.0f), 0.0f, (depth * rcp(v4948.x)))), v4948.y);
        float v4982 = v4963 * ((saturate((v4954.z + v879)) * v4978) * mad((v4954.y - v4954.x), v4971, v4954.x));
        float v4983 = v4965.x * v4982;
        float v4984 = v4965.y * v4982;
        float v4985 = v4965.z * v4982;
        v4993 = mad(v4985, v4912, v4912);
        v4994 = mad(v4985, v4915, v4915);
        v4995 = mad(v4984, v4913, v4913);
        v4996 = mad(v4983, v4914, v4914);
        v4997 = mad(v4983, v4911, v4911);
        v4998 = mad(v4984, v4910, v4910);
    }
    else
    {
        v4993 = v4912;
        v4994 = v4915;
        v4995 = v4913;
        v4996 = v4914;
        v4997 = v4911;
        v4998 = v4910;
    }
    float v5005 = mad(v4997, v1895, (v4997 + specular.x));
    float v5006 = mad(v4993, v1895, (v4993 + specular.z));
    float v5007 = mad(v4998, v1895, (v4998 + specular.y));
    float v5008 = (scattered.y + direct.y) + v4995;
    float v5009 = (scattered.z + direct.z) + v4996;
    float v5010 = (scattered.x + direct.x) + v4994;

    float v5108, v5109, v5110;
    if (noMaterial)
    {
        v5108 = v5009;
        v5109 = v5008;
        v5110 = v5010;
    }
    else
    {
        float v5036 = (1.0f - reflectionScale) * (0.003921569f * float((materialFlags >> 24u)));
        if (0u != asuint(v5036))
        {
            float v5043 = materials.Load<float>((materialBase + 20u));
            float3 v5050 = settings.Load<float3>((settingsBase + ((14u + (14u & (materialFlags >> 2u))) << 4u)));
            float v5055 = viewData.Load<float>((1544u + viewBias));
            float4 v5058 = settings.Load<float4>((settingsBase + 176u));
            float3 v5062 = settings.Load<float3>((settingsBase + 208u));
            float v5066 = mad(v5062.x, depth, v5062.y);
            float v5070 = saturate(((v5066 * v5066) * mad(-2.0f, v5066, 3.0f)));
            float v5072 = mad(v5058.x, v5055, (v5043 + v492));
            float v5079 = mad(v5072, 0.15915494f, (-trunc((0.15915494f * v5072))));
            float v5085 = abs(sin(((v5079 - round(v5079)) * 6.2831855f)));
            float v5089 = v5085 * rcp(max(0.01f, mad(v5085, (1.0f - v5062.z), v5062.z)));
            float v5100 = max(0.2f, mad(0.0721f, v5006, mad(0.2125f, v5005, (0.7154f * v5007))));
            v5108 = mad((v5058.w * (((v5050.x * v5036) * v5089) * v5070)), v5100, v5009);
            v5109 = mad((v5058.w * (((v5050.y * v5036) * v5089) * v5070)), v5100, v5008);
            v5110 = mad((v5058.w * (((v5050.z * v5036) * v5089) * v5070)), v5100, v5010);
        }
        else
        {
            v5108 = v5009;
            v5109 = v5008;
            v5110 = v5010;
        }
    }
    float3 indirect = float3(v5005, v5007, v5006);
    float grey = mad(0.0721f, indirect.z, mad(0.2125f, indirect.x, 0.7154f * indirect.y));
    float3 reflected = lightScaleData.y * mad(grey - indirect, materialReflection, indirect);
    float3 diffuse = lightScaleData.y * float3(v5108, v5109, v5110);
    float exposure = settings.Load<float>(settingsBase + 64u);
    float3 exposed = mad(exposure, reflected, diffuse);
    output.color.rgb = mad(reflected, albedo.rgb, diffuse);
    output.color.a = mad(0.0721f, exposed.b, mad(0.2125f, exposed.r, 0.7154f * exposed.g));

    // Each ten-bit field keeps bits 5..14 of the corresponding half encoding.
    uint3 packed = (f32tof16(min(65504.0f, reflected)) >> 5u) & 1023u;
    output.bits = (packed.r << 22u) | (packed.g << 12u) | (packed.b << 2u);
    return output;
}
