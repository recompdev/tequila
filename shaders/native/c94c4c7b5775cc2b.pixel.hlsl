// BINDS: cef1ee4c8b4bb564
// BINDS: cf9fd3ef6ca52bf6 (QUAD_MASK=1)
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_debug -Qstrip_reflect -Fo c94c4c7b5775cc2b.pixel.dxil c94c4c7b5775cc2b.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_debug -Qstrip_reflect -D QUAD_MASK=1 -Fo c94c4c7b5775cc2b.quad-mask-pixel.dxil c94c4c7b5775cc2b.pixel.hlsl
//
// c94c4c7b5775cc2b, pixel. One unshadowed local light over the G-buffer: spot or
// point falloff, light profile and projected texture, a base and a coat lobe,
// transmission, and the bent normal occlusion.
//
// Differences from form 0, none of which changes the image:
// - The falloff needs the depth and the light record alone, so pixels outside the
//   light leave before the G-buffer reads. Form 0 decoded every normal first and
//   left by quad (nothing after the falloff takes derivatives here). Those out of
//   its range leave with the first row of the record alone.
// - A surface turned away from the light, where the table of the wrapped cosine
//   is zero too, has no term left. It returns zero before the lobes and occlusion.
// - The material flags of form 0 are tests on a table of 32 constants. Each test
//   is one 32-bit mask over the material number.
// - The light record is read as rows. Its base is far below the 2 GB limit of a
//   raw view, so form 0's clamp of each word cannot be reached.
// - Form 0's water branch read t7, t19, b129 and scene[880] for values that reach
//   no output: only its sign is used, and that is positive in the whole branch.
// - The projected textures have one coordinate for the whole light, so their
//   implicit derivatives are zero. They are read at level 0; sampler2 has no bias.
#ifndef QUAD_MASK
#define QUAD_MASK 0
#endif

cbuffer Root       : register(b0, space0)   { uint4 root[4]; }
cbuffer CameraData : register(b130, space1) { uint4 camera[4096]; }
cbuffer WaterData  : register(b129, space1) { float4 water[4096]; }
cbuffer EyeData    : register(b128, space1) { float4 eye[4096]; }
cbuffer DrawData   : register(b131, space1) { uint4 draw[4096]; }
cbuffer Occlusion  : register(b132, space1) { float4 occlusion[4096]; }
SamplerState irisSampler    : register(s0, space0);
SamplerState tableSampler   : register(s1, space0);
SamplerState textureSampler : register(s2, space0);
ByteAddressBuffer scene     : register(t128, space1);
ByteAddressBuffer view      : register(t130, space1);
ByteAddressBuffer frame     : register(t129, space1);
ByteAddressBuffer exposure  : register(t131, space1);
Texture2D<float4> normalTexture    : register(t16, space2); // Roughness, two 12-bit octahedral words
Texture2D<float4> albedoTexture    : register(t6, space2);  // Albedo, material number
Texture2D<uint4>  maskTexture      : register(t4, space2);
Texture2D<float4> materialTexture  : register(t9, space2);
Texture2D<uint4>  waterTiles       : register(t5, space2);
Texture2D<float4> depthTexture     : register(t12, space2);
Texture2D<float4> extraTexture     : register(t13, space2);
Texture2D<float4> coatTexture      : register(t11, space2); // Two 12-bit octahedral words, coat roughness
Texture2D<float4> waterBack        : register(t19, space2);
Texture2D<float4> waterFront       : register(t7, space2);
Buffer<float4>    layerBits        : register(t21, space2);
Texture2D<float4> layerTexture     : register(t17, space2);
ByteAddressBuffer eyeFrames        : register(t2, space2);
Texture2D<float4> irisNormal       : register(t3, space2);
ByteAddressBuffer lights           : register(t0, space2);
Texture2D<float4> wrapTable        : register(t10, space2);
Texture2DArray<float4> profiles    : register(t20, space2);
ByteAddressBuffer projections      : register(t1, space2);
Texture2D<float4> defaultColor     : register(t15, space2);
Texture2D<float4> defaultMask      : register(t8, space2);
Texture2D<float4> bentNormals      : register(t14, space2);
Texture2D<float4> contactShadow    : register(t18, space2);

static const float TINY = 1.17549435e-38f;
static const float INV_PI = 0.318309873f;

struct Input
{
    float4 position : SV_Position;
    float4 ray : TEXCOORD1;
    nointerpolation uint instance : TEXCOORD2;
};

// The order of the products is the one of form 0.
float  dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unit(float3 v)           { return v * rsqrt(max(dot3(v, v), TINY)); }
float  over(float x, float r)   { return x == 0.0f ? 0.0f : x * r; }
uint   byteOf(float v)          { return uint(255.0f * v); }
bool   inSet(uint set, uint id) { return ((set >> id) & 1u) != 0u; }

float3 decodeNormal(float3 packed)
{
    const uint low = byteOf(packed.x) | (byteOf(packed.y) << 8u);
    const uint high = low | (byteOf(packed.z) << 16u);
    const float2 p = mad(0.000488400517f, float2(low & 4095u, (high >> 12u) & 4095u), -1.0f);
    const float z = 1.0f - abs(p.x) - abs(p.y);
    const float fold = saturate(-z);
    return unit(float3(p + select(p >= 0.0f, -fold, fold), z));
}

// Reflectance seen through a layer of index 1.33.
float3 underLayer(float3 f0)
{
    const float3 s = sqrt(f0);
    const float3 f = saturate(mad(2.32999992f, s, -0.330000043f) / mad(-0.330000043f, s, 2.32999992f));
    return f * f;
}

// GGX times the cosine of the light, over pi, with the height correlated mask.
float ggx(float alpha, float nov, float nol, float noh)
{
    const float a2 = alpha * alpha;
    const float keep = 1.0f - a2;
    const float mask = mad(sqrt(mad(nol * nol, keep, a2)), nov, nol * sqrt(mad(nov * nov, keep, a2)));
    const float q = mad(noh * noh, a2, mad(-noh, noh, 1.0f));
    return (a2 * nol) * (0.5f * INV_PI) / (mask * q * q);
}

// The wrapped cosine of a sphere light, forward and through.
float2 wrapped(float nl, float softened)
{
    const float bent = sqrt(abs(nl));
    return wrapTable.SampleLevel(tableSampler, float2(mad(nl < 0.0f ? -bent : bent, 0.5f, 0.5f),
        sqrt(saturate(mad(sqrt(softened), 1010.10104f, -0.0101010101f)))), 0.0f).xy;
}

float4 main(Input input) : SV_Target0
{
    const uint2 pixel = uint2(input.position.xy);
#if QUAD_MASK
    const uint base = root[3].x;
    const uint offsets = root[3u + base].y;
    [branch] if (((root[2u + base].w >> ((pixel.x & 1u) | ((pixel.y & 1u) << 1u))) & 1u) == 0u)
    {
        discard;
        return 0.0f;
    }
#else
    const uint base = root[2].w;
    const uint offsets = root[3u + base].x;
#endif
    const int3 at = int3(pixel, 0);
    const uint sceneOffset = (offsets & 3u) << 2u;
    const uint viewOffset = (offsets >> 2u) & 12u;
    const uint frameOffset = offsets & 12u;

    // The light. Rows: position and range, axis and packed words, tangent, cone
    // (cosine, profile scale, slope, intensity), clip plane, color and texture.
    const uint light = (draw[base].x + input.instance) * 92u + ((offsets >> 28u) & 12u);
    const float4 row0 = lights.Load<float4>(light);

    const float2 planes = view.Load<float2>(52u + viewOffset);
    const float depth = abs(depthTexture.Load(at).x);
    const float linearDepth = (planes.y * planes.x) / mad(planes.y - planes.x, depth, planes.x);
    const float3 ray = input.ray.xyz * (1.0f / input.ray.w);

    const uint4 origin = camera[13u + base];
    const int tiles = asint(origin.w);
    const float2 tile = float2((tiles << 16) >> 16, tiles >> 16);
    const float3 toLight = float3(mad(-32.0f, tile, row0.xy), row0.z) - asfloat(origin.xyz) - ray * linearDepth;
    const float d2 = dot3(toLight, toLight);
    const float3 l = toLight * rsqrt(max(d2, TINY));

    const float reach = d2 * (1.0f / (row0.w * row0.w));
    const float window = saturate(mad(-reach, reach, 1.0f));
    // Most of a light's volume stands before surfaces out of its range.
    [branch] if (window == 0.0f)
    {
        discard;
        return 0.0f;
    }
    const uint4 row1 = lights.Load4(light + 16u);
    const float4 cone = lights.Load<float4>(light + 44u);
    const float4 clip = lights.Load<float4>(light + 64u);
    const float3 axis = asfloat(row1.xyz);
    const uint words = row1.w;
    const float spot = saturate((saturate(-dot3(axis, l)) - cone.x) * cone.z);
    const float spot2 = spot * spot;
    const float curve = mad(spot2 * spot2, mad(-2.0f, spot2, 3.0f), mad(-spot, spot, spot));
    const float side = saturate(clip.w - dot3(clip.xyz, toLight));
    const float strength = window * window * spot * curve * (any(clip.xyz != 0.0f) ? side * side : 1.0f);
    const float softened = d2 + 9.99999944e-11f;
    const float falloff = strength / softened;
    [branch] if (falloff == 0.0f)
    {
        discard;
        return 0.0f;
    }

    const uint3 row5 = lights.Load3(light + 80u);
    float3 color = float3(row5.x & 255u, (row5.x >> 8u) & 255u, (row5.x >> 16u) & 255u) * (0.00392156886f * cone.w);
    const uint profile = words & 255u;
    [branch] if (profile != 255u)
    {
        const float3 tangent = lights.Load<float3>(light + 32u);
        const float3 bitangent = cross(axis, tangent);
        const float scale = 1.0f / (dot3(axis, l) * cone.y);
        const float u = over(dot3(bitangent, l) * cone.x, scale);
        const float v = over(dot3(tangent, l) * cone.x, scale);
        color *= profiles.SampleLevel(tableSampler, float3(mad(u, 0.5f, 0.5f), mad(v, -0.5f, 0.5f), profile), 0.0f).xyz;
    }
    const uint projection = (words >> 8u) & 65535u;
    const float2 where = asfloat(row5.yz);
    [branch] if (frame.Load(556u + frameOffset) > projection)
    {
        const uint4 entry = projections.Load4((projection << 4u) + ((offsets >> 26u) & 12u));
        const float2 uv = where + asfloat(entry.xy);
        Texture2D<float4> colorMap = ResourceDescriptorHeap[NonUniformResourceIndex(min(entry.z & 0x7ffffffu, 606782u))];
        Texture2D<float4> maskMap = ResourceDescriptorHeap[NonUniformResourceIndex(min(entry.w & 0x7ffffffu, 606782u))];
        color *= colorMap.SampleLevel(textureSampler, uv, 0.0f).xyz * maskMap.SampleLevel(textureSampler, uv, 0.0f).x;
    }
    else if ((row5.y | row5.z) != 0u)
    {
        color *= defaultColor.SampleLevel(textureSampler, where, 0.0f).xyz * defaultMask.SampleLevel(textureSampler, where, 0.0f).x;
    }

    // The surface.
    const float4 packedNormal = normalTexture.Load(at);
    const float4 packedAlbedo = albedoTexture.Load(at);
    const float4 material = materialTexture.Load(at);
    const float4 packedCoat = coatTexture.Load(at);
    const float2 extra = extraTexture.Load(at).xy;
    const uint id = byteOf(packedAlbedo.w) & 31u;
    float3 albedo = packedAlbedo.xyz;
    float3 n = decodeNormal(packedNormal.yzw); // Diffuse
    float3 ns = n;                             // Base lobe
    float3 nc = packedCoat.xyz;                // Coat lobe, decoded where it is used
    float smoothness = 1.0f - packedNormal.x;
    float coatWeight = 1.0f - packedCoat.w;

    const uint2 tileCount = scene.Load2(900u + sceneOffset);
    const bool wet = ((waterTiles.Load(int3(min(tileCount - 1u, uint2(pixel.x, pixel.y >> 4u)), 0)).x >> (pixel.y & 15u)) & 1u) != 0u;

    float3 f0 = material.xyz * material.xyz * mad(-material.xyz, material.xyz, 2.0f);
    float thin;
    [branch] if (inSet(0x20600000u, id)) // 21, 22 and 29
    {
        const float4 layer = layerTexture.Load(at);
        const float coatBlend = coatWeight;
        nc = decodeNormal(nc);
        thin = 0.0f;
        bool blendCoat;
        [branch] if (id == 29u)
        {
            const uint word = uint(mad(view.Load<float>(68u + viewOffset), float(pixel.y), float(pixel.x)));
            blendCoat = false;
            thin = saturate((1.0f - material.w) * layer.w);
            [branch] if (((asuint(layerBits[word >> 5u].x) >> (word & 31u)) & 1u) != 0u)
            {
                nc = unit(mad(coatBlend, nc - n, n));
                coatWeight *= eye[3u + base].y;
                blendCoat = true;
            }
        }
        else
        {
            const uint high = byteOf(layer.y);
            const uint number = ((high & 7u) << 8u) | byteOf(layer.x);
            const float depthOfIris = (high & 8u) == 0u ? layer.z : 0.0f;
            const float4 eye3 = eye[3u + base];
            f0 = f0.x;
            blendCoat = true;
            bool iris = false;
            [branch] if (number != 2047u)
            {
                const uint entry = (number << 5u) + ((offsets >> 24u) & 12u);
                const float3 a = eyeFrames.Load<float3>(entry);
                const float3 b = eyeFrames.Load<float3>(entry + 12u);
                const float3 t = unit(mad(b, -dot3(a, b), a));
                const float3 s = unit(cross(a, b));
                [branch] if (layer.z < 1.0f)
                {
                    const float2 bump = eye3.z * mad(irisNormal.SampleLevel(irisSampler, eye3.w * material.yz, 0.0f).xy, 2.0f, -1.0f);
                    ns = unit(mad(mad(bump.x, t, bump.y * s), 1.0f - layer.z, n));
                }
                iris = depthOfIris > 0.0196078438f;
                nc = unit(mad(nc - ns, coatBlend, ns));
                [branch] if (iris)
                {
                    const float4 eye4 = eye[4u + base];
                    const float3 eye5 = eye[5u + base].xyz;
                    const float2 p = mad(material.yz, 2.0f, -1.0f);
                    const float3 v = mad(s, p.y, t * p.x);
                    const float3 inward = -v * rsqrt(dot3(v, v)) - b;
                    const float rim = eye5.z == 0.0f ? 1.0f : pow(saturate(eye5.x * length(p)), eye5.z);
                    const float3 bowl = mad(eye5.y * (1.0f - rim), inward, b);
                    n = unit(mad(bowl * rsqrt(dot3(bowl, bowl)) - n, depthOfIris, n));
                    ns = n;
                    smoothness = eye4.x;
                    const float tint = eye4.z * depthOfIris;
                    const float lit = saturate(333.333344f * (dot(albedo, float3(0.212500006f, 0.715399981f, 0.0720999986f)) - 0.00200000009f));
                    f0 = mad(tint, albedo - f0, f0) * lit;
                    albedo *= lit * saturate(1.0f - tint);
                }
            }
            else
            {
                nc = unit(mad(nc - ns, coatBlend, ns));
            }
            coatWeight = mad(eye3.y - eye3.x, coatBlend, eye3.x);
            // Out of reach, a saturated value is never above one: it only keeps the
            // bindings of form 0's dead water branch in the root layout.
            [branch] if (saturate(layer.w) > 1.0f)
            {
                albedo += waterFront.Load(at).x + waterBack.Load(at).x + water[147u + base].x;
            }
        }
        [branch] if (blendCoat && (byteOf(extra.x) & 64u) != 0u)
        {
            n = unit(mad(coatBlend, nc - n, n));
            ns = unit(mad(coatBlend, nc - ns, ns));
        }
    }
    else
    {
        // The materials with a thickness in the last channel; 27 has it in four bits.
        const float thickness = id == 27u ? 0.0666666701f * float(byteOf(material.w) >> 4u) : material.w;
        thin = inSet(0x181c18fcu, id) ? saturate((1.0f - extra.y) * thickness) : 0.0f;
        f0 = id == 19u ? f0.x : f0;
        f0 = id == 6u ? (wet ? 0.005835262127f : 0.04646095634f) : f0;
        [branch] if (coatWeight > 0.0f)
        {
            nc = decodeNormal(nc);
        }
    }

    const float nl = dot3(n, l);

    // Turned away from the light, both lobes are exactly zero. Where the table has
    // nothing either, no term is left.
    [branch] if (nl < 0.0f && dot3(ns, l) <= 0.0f && (coatWeight <= 0.0f || dot3(nc, l) <= 0.0f))
    {
        const float2 share = wrapped(nl, softened);
        [branch] if (share.x == 0.0f && (thin <= 0.0f || share.y == 0.0f))
        {
            return 0.0f;
        }
    }

    const float3 e = unit(ray);
    const float coat = saturate(coatWeight / (0.503921568f - f16tof32(frame.Load(504u + frameOffset) >> 16u)));
    const float3 range = scene.Load<float3>(1588u + sceneOffset);
    const float glossy = saturate(range.x + smoothness);
    const float rough = mad(range.z, range.y - glossy, glossy);
    const float alpha = max(0.00100000005f, rough * rough);
    const float f90 = saturate(mad(16.5f, f0.z, mad(16.5f, f0.x, 16.5f * f0.y)));
    [branch] if (coat > 0.0f)
    {
        f0 = mad(underLayer(f0) - f0, coat, f0);
    }
    [branch] if (wet)
    {
        f0 = underLayer(f0);
    }

    const float3 h = unit(l - e);
    const float loh = saturate(dot3(l, h));
    const float nov = max(9.99999975e-05f, abs(dot3(ns, e)));
    const float thin2 = saturate(thin + thin);

    // The diffuse lobe, and its share that goes through.
    const float miss = 1.0f - nov;
    const float missLight = saturate(1.0f - nl);
    const float miss2 = miss * miss;
    const float missLight2 = missLight * missLight;
    const float fv = miss2 * miss2 * miss;
    const float fl = missLight2 * missLight2 * missLight;
    const float slope = thin > 0.0f ? -0.5f : mad(alpha, 0.5f, -1.0f);
    const float retro = loh * loh * (alpha + alpha);
    const float smoothLobe = mad(fl, slope, 1.0f) * mad(slope, fv, 1.0f);
    float diffuse = mad(-0.107508637f, alpha, INV_PI) * mad(mad(fl * fv, retro - 1.0f, fl + fv), retro, smoothLobe);
    float through = 0.0f;
    [branch] if (thin > 0.0f)
    {
        const float over5 = max(9.99999975e-05f, 0.200000003f * thin);
        const float x = exp2(mad(thin2 * thin2, 0.0913706869f, -0.0961796716f) / over5);
        const float amount = 0.25f * x * mad(x, x, 3.0f);
        const float forward = saturate(mad(2.0f, thin, -1.0f));
        const float g = 0.899999976f * forward;
        const float g2 = g * g;
        const float r = rsqrt(mad(2.0f * g, dot3(e, l) * -1.0f, 1.0f + g2));
        diffuse *= mad(-0.600000024f, thin2, 1.0f);
        through = INV_PI * amount * mad(-0.828380287f, forward, 1.0f) * smoothLobe * mad(1.0f - g2, r * r * r, 2.0f);
    }

    // The base lobe.
    const float missHalf = 1.0f - loh;
    const float missHalf2 = missHalf * missHalf;
    const float fh = missHalf2 * missHalf2 * missHalf;
    const float3 fresnel = mad(fh, f90 - f0, f0);
    float3 specular = fresnel * ggx(alpha, nov, saturate(dot3(ns, l)), saturate(dot3(ns, h)));
    float3 diffuse3 = diffuse * (1.0f - fresnel);
    [branch] if (coat > 0.0f)
    {
        const float coatRough = mad(rough, -(coat * coat), rough);
        const float coatAlpha = max(0.00100000005f, coatRough * coatRough);
        const float reflected = mad(0.980000019f, fh, 0.0199999996f) * coat;
        const float coatNov = min(max(abs(dot3(nc, e)), 9.99999975e-05f), 1.0f);
        const float kept = 1.0f - reflected;
        specular = mad(specular, kept, reflected * ggx(coatAlpha, coatNov, saturate(dot3(nc, l)), saturate(dot3(nc, h))));
        diffuse3 *= kept;
    }

    // Occlusion from the bent normal, and the contact shadow.
    const uint contact = draw[1u + base].z & 1u;
    float shade = 1.0f;
    [branch] if ((contact | ((row5.x >> 24u) & 1u)) == 0u && !(row0.w < 0.0f))
    {
        const float3 bent = mad(bentNormals.Load(at).xyz, 2.0f, -1.0f);
        const float bent2 = dot3(bent, bent);
        const float opening = saturate(sqrt(bent2));
        [branch] if (opening < 1.0f)
        {
            const float inverse = rsqrt(bent2);
            const float3 open = float3(over(bent.x, inverse), over(bent.y, inverse), over(bent.z, inverse));
            const float bentLight = dot3(unit(mad(n - open, opening, open)), l);
            const float4 p = occlusion[31u + base];
            const float ambient = p.y + saturate(over(opening - p.x, 1.0f / (1.0f - p.x)));
            const float limit = saturate(1.0f - over(opening - p.z, 1.0f / (1.0f - p.z)));
            const float directed = p.w + saturate(over(bentLight, 1.0f / limit));
            const float open3 = min(min(directed, 1.0f), min(ambient, 1.0f));
            shade = mad(thin2, 1.0f - open3, open3);
        }
    }
    float shadeThrough = 1.0f;
    [branch] if (contact != 0u)
    {
        const uint mask = maskTexture.Load(at).y;
        [branch] if ((mask & 7u) != 2u)
        {
            shadeThrough = max((mask & 8u) != 0u ? 1.0f : 0.0f, contactShadow.Load(at).x);
            shade *= shadeThrough;
        }
    }

    // The table has the wrapped cosine of a sphere light, forward and through.
    const float2 table = wrapped(nl, softened) * falloff;
    color *= exposure.Load<float>(4u + ((offsets >> 4u) & 12u));
    const float3 lit = mad(diffuse3 * table.x, shade, through * table.y * shadeThrough) * color;
    const float3 shine = specular * color * (strength / d2 * shade);
    return float4(mad(lit, albedo, shine), dot(lit + shine, float3(0.212500006f, 0.715399981f, 0.0720999986f)));
}
