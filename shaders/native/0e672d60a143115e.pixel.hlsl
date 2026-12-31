// 0e672d60a143115e, pixel. Rain and cover on the surfaces already drawn: the
// colour under water, ripples, the normal, and what each kind of material keeps
// relative to that normal. It has no target, everything goes to views.
#ifndef QUAD_MASK
// BINDS: 73bba4ee9baf1eb2
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Fo 0e672d60a143115e.pixel.dxil shaders/native/0e672d60a143115e.pixel.hlsl
#else
// BINDS: 68f77d3562399819
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -D QUAD_MASK=1 -Fo 0e672d60a143115e.quad-mask-pixel.dxil shaders/native/0e672d60a143115e.pixel.hlsl
#endif
// Form 0 turns the number of the material into flags with 27 compares and jumps;
// a set of numbers in one constant and a shift answers the same questions. What
// it wrote back unchanged, or wrote over afterwards, is not computed.

// Rebuild with -D LARP_PC_0E67_DRY=0 for the previous native program.
#ifndef LARP_PC_0E67_DRY
#define LARP_PC_0E67_DRY 1
#endif

ByteAddressBuffer view   : register(t129, space1);
ByteAddressBuffer rain   : register(t128, space1);
ByteAddressBuffer extent : register(t130, space1);
Texture2D<float4> depthMap   : register(t0, space2);
Texture2D<float4> coverMap   : register(t3, space2);
Texture2D<float4> stencilMap : register(t4, space2);
Texture2D<float4> rippleMap  : register(t2, space2);
Texture2D<float4> skyMap     : register(t1, space2); // What the rain does not reach
RWTexture2D<float4> colorView    : register(u3, space2); // sRGB, material and flags
RWTexture2D<float4> normalView   : register(u1, space2); // Gloss, normal in 12 + 12 bits
RWTexture2D<float4> specularView : register(u2, space2);
RWTexture2D<float4> layerView    : register(u5, space2); // Normal of the water, 1 - its weight
RWTexture2D<float4> extraView    : register(u0, space2); // By material: tangent, angle
RWTexture2D<float4> shadeView    : register(u4, space2);
#ifdef QUAD_MASK
cbuffer Roots  : register(b0) { uint4 root[4]; }
#else
cbuffer Roots  : register(b0) { uint4 root[3]; }
#endif
cbuffer Camera : register(b128, space1) { float4 camera[4096]; }
SamplerState rippleSampler        : register(s0);
SamplerComparisonState skySampler : register(s1);

static const float TINY  = 1.17549435e-38f;
static const float ROOT2 = 1.41421354f;
static const float HALF_ROOT2 = 0.707106769f;
static const float BYTE  = 0.00392156886f;

// Sets of materials.
#define SET(n) (1u << (n))
static const uint UNBLENDED = SET(21) | SET(22);
static const uint DENSE     = UNBLENDED | SET(29);      // Takes no water in
static const uint DRY_COLOR = DENSE | SET(6);
static const uint POROUS    = SET(7) | SET(18) | SET(19) | SET(20); // Fully
static const uint FRAMED    = SET(13) | SET(15) | SET(16) | SET(17);
static const uint TANGENT   = FRAMED | SET(1);
static const uint ANGLE_X   = SET(2) | SET(18) | SET(19);
static const uint ANGLE_Z   = SET(11) | SET(12) | SET(14) | SET(25);
static const uint ANGLES    = ANGLE_X | ANGLE_Z | SET(6) | SET(13);
bool isIn(uint material, uint set) { return ((set >> material) & 1u) != 0u; }

// The order of the products is the one of form 0.
float  dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unit(float3 v)           { return rsqrt(max(dot3(v, v), TINY)) * v; }
float  max3(float3 v)           { return max(max(v.x, v.y), v.z); }
float  ramp(float x, float low, float high)
{
    const float over = x - low;
    return over == 0.0f ? 0.0f : saturate(rcp(high - low) * over);
}

float3 toLinear(float3 c)
{
    return select(c > 0.0404499993f, exp2(2.4000001f * log2(0.947867334f * (0.0549999997f + c))), 0.0773993805f * c);
}

float3 toSrgb(float3 c)
{
    return select(c > 0.00313080009f, mad(exp2(0.416666657f * log2(c)), 1.05499995f, -0.0549999997f), 12.9200001f * c);
}

// Octahedron with the fold of form 0, in two numbers of 12 bits.
uint2 encodeNormal(float3 n)
{
    const float scale = rcp(max(abs(n.y) + abs(n.x) + abs(n.z), TINY));
    const float fold = saturate(-scale * n.z);
    const float2 e = n.xy * scale;
    return uint2(mad(2047.5f, mad(n.xy, scale, select(e >= 0.0f, fold, -fold)), 2047.5f));
}

float3 normalOf(float2 e)
{
    const float z = 1.0f - abs(e.x) - abs(e.y);
    const float fold = saturate(-z);
    return unit(float3(e + select(e >= 0.0f, -fold, fold), z));
}

float3 decodeNormal(float3 bytes)
{
    const uint3 b = uint3(255.0f * bytes);
    const uint bits = (b.z << 16) | (b.y << 8) | b.x;
    return normalOf(mad(0.000244200259f * float2(bits & 4095u, bits >> 12), 2.0f, -1.0f));
}

float3 asBytes(uint2 code)
{
    return BYTE * float3(code.x & 255u, (code.x >> 8) | ((code.y & 15u) << 4), code.y >> 4);
}

struct Frame { float3 t, b; };

Frame frameOf(float3 n)
{
    const float side = 0.0f <= n.z ? 1.0f : -1.0f;
    const float scale = rcp(side + n.z);
    const float x = side * n.x;
    const float y = scale * n.y;
    const float xy = y * n.x;
    Frame f;
    f.t = float3(mad(x * n.x, scale, -1.0f), xy * side, x);
    f.b = float3(xy, mad(y, n.y, -side), n.y);
    return f;
}

// What the material keeps relative to its normal `n`, relative to `to` instead.
// The tangent turns with the normal of the water if `blended`.
#if LARP_PC_0E67_DRY
float4 reframe(float4 raw, uint material, bool blended, float3 n, uint2 code, float keep, float3 layerNormal)
#else
float4 reframe(float4 raw, uint material, bool blended, float3 n, float3 to, float keep, float3 layerNormal)
#endif
{
    float4 result = raw;
    [branch]
    if (material == 1u)
    {
        result.yzw = asBytes(encodeNormal(unit(mad(keep, decodeNormal(raw.yzw), layerNormal))));
        return result;
    }

    const Frame old = frameOf(n);
#if !LARP_PC_0E67_DRY
    const Frame now = frameOf(to);
#endif
    const bool framed = isIn(material, FRAMED);
    float3 tangent = 0.0f;

    [branch]
    if (framed)
    {
        const float2 e = mad(raw.zw, 2.0f, -1.0f);
        const float2 uv = float2((e.y + e.x) * 0.5f, (e.x - e.y) * 0.5f);
        const float3 local = unit(float3(uv, 1.0f - abs(uv.x) - abs(uv.y)));
        tangent = mad(local.z, n, mad(local.x, old.t, local.y * old.b));
        if (blended) tangent = unit(mad(keep, tangent, layerNormal));
#if LARP_PC_0E67_DRY
    }

    // Material 1 returned above. Build the new basis after the local
    // tangent so its six components need not live across that calculation.
    const float3 to = normalOf(mad(0.000488400517f, float2(code), -1.0f));
    const Frame now = frameOf(to);
    [branch]
    if (framed)
    {
#endif
        const float t = dot3(tangent, now.t);
        const float b = dot3(tangent, now.b);
        const float scale = rcp((abs(t) + dot3(tangent, to)) + abs(b));
        result.zw = mad(float2((b + t) * 0.5f, (t - b) * 0.5f), scale, 0.5f);
    }

    [branch]
    if (isIn(material, ANGLES))
    {
        // The smaller of sine and cosine, and which of them it is.
        const bool packed = material == 6u;
        const bool inZ = isIn(material, ANGLE_Z);
        uint bits;
        float small;
        if (material == 13u)
        {
            bits = uint(mad(raw.x, 3.98437476f, BYTE));
            small = saturate(4.04761887f * mad(-0.250980407f, float(bits), raw.x));
        }
        else
        {
            const bool bytes = packed || inZ;
            bits = uint(mad(raw.y, bytes ? 255.0f : 1.99218738f, bytes ? 0.0f : BYTE));
            small = inZ ? raw.z : raw.x;
        }
        small *= HALF_ROOT2;
        const float large = sqrt(mad(-small, small, 1.0f));
        const bool swapped = (bits & (packed ? 16u : 1u)) != 0u;
        float along = swapped ? large : small;
        float across = swapped ? small : large;
        if (inZ || packed)
        {
            along = (bits & (packed ? 32u : 4u)) != 0u ? -along : along;
            across = (bits & (packed ? 64u : 2u)) != 0u ? -across : across;
        }
        float3 direction = mad(across, old.b, along * old.t);
        if (packed) direction = unit(direction);
        float2 bt = float2(dot3(direction, now.b), dot3(direction, now.t));
        if (!packed)
        {
            const float steps = inZ ? 255.0f : material == 13u ? 63.0f : 127.0f;
            const float inverse = inZ ? BYTE : material == 13u ? 0.0158730168f : 0.00787401572f;
            bt = inverse * trunc(steps * clamp(ROOT2 * bt, -1.0f, 1.0f));
        }
        const float2 size = abs(bt);
        const float least = min(size.x, size.y);
        const bool first = size.x < size.y;
        const bool opposed = 0.0f > bt.y * bt.x;
        const bool turned = first != opposed;
        if (inZ)
            result.z = least;
        else if (packed)
        {
            const uint signs = (bt.y < 0.0f ? 2u : 0u) | (bt.x < 0.0f ? 4u : 0u) | (first ? 1u : 0u);
            result.x = ROOT2 * least;
            result.y = BYTE * float((signs << 4) | (bits & 143u));
        }
        else if (material == 13u)
        {
            const uint flags = (turned ? 1u : 0u) | (((bits & 2u) != 0u) != opposed ? 2u : 0u);
            result.x = mad(0.250980407f, float(flags), 0.247058824f * least);
        }
        else
        {
            const float rest = mad(saturate(2.00787401f * mad(-0.501960814f, float(bits), raw.y)), 2.0f, -1.0f);
            result.x = least;
            result.y = mad(0.501960814f, turned ? 1.0f : 0.0f, mad(0.249019608f, opposed ? -rest : rest, 0.249019608f));
        }
    }
    return result;
}

// The ripples of the rain where it hits. Returns whether there are any.
bool ripples(uint2 pixel, float facing, uint viewShift, uint rainShift, uint zero, float2 scales,
             float wet, out float3 normal)
{
    normal = 0.0f;
    const float2 inverseSize = view.Load<float2>(76u + viewShift);
    const float4 v8 = view.Load<float4>(8u + viewShift);
    const float4 v24 = view.Load<float4>(24u + viewShift);
    const float3 v40 = view.Load<float3>(40u + viewShift);
    const float2 at = 0.5f + float2(pixel);
    const float2 ndc = float2(mad(inverseSize.x * at.x, 2.0f, -1.0f), mad(inverseSize.y * at.y, -2.0f, 1.0f));
    const float bias = v8.y + 1.0f;
    const float distance = v8.x * rcp(bias - depthMap.Load(int3(pixel, 0)).x);

    // What does not need the maps comes first, it rejects walls and the distance.
    const float upward = saturate(4.99999952f * (-0.400000006f + abs(facing)));
    const float nearby = 1.0f - saturate(0.100000001f * (-10.0f + distance));
    [branch]
    if (!(0.0f < upward * nearby)) return false;

    const float3 ray = float3(v24.x + mad(v8.z, ndc.x, v8.w * ndc.y),
                              v24.w + mad(v24.y, ndc.x, v24.z * ndc.y),
                              v40.z + mad(v40.x, ndc.x, v40.y * ndc.y));
    const float3 here = ray * distance;
    const float3 world = here - camera[12u + zero].xyz;
    const float scale = f16tof32(asuint(scales.x));
    const float offset = f16tof32(asuint(scales.y) >> 16);
    const float bump = f16tof32(asuint(scales.y));
    const float3 ripple = rippleMap.SampleLevel(rippleSampler, mad(world.xy, scale, offset), 0.0f).xyz;

    // The comparison is a share of one, so it only lowers the weight.
    const float low = f16tof32(rain.Load(496u + rainShift));
    const float least = mad(-0.949999988f, 0.0f > low ? wet : low, 1.0f);
    const float most = (ripple.x * upward) * nearby;
    [branch]
    if (!(0.0f < most) || most < least) return false;

    const float4 r148 = rain.Load<float4>(148u + rainShift);
    const float2 r164 = rain.Load<float2>(164u + rainShift);
    const float3 sky = mad(world, r148.xyz, float3(r148.w, r164));
    const float open = skyMap.SampleCmpLevelZero(skySampler, sky.xy, saturate(sky.z));
    const float weight = ((ripple.x * open) * upward) * nearby;
    [branch]
    if (!(0.0f < weight) || weight < least) return false;

    // The normal of the geometry, from the pixels to the right and below.
    const float right = v8.x * rcp(bias - depthMap.Load(int3(pixel.x + 1u, pixel.y, 0)).x);
    const float below = v8.x * rcp(bias - depthMap.Load(int3(pixel.x, pixel.y + 1u, 0)).x);
    const float2 next = float2(mad((1.5f + float(pixel.x)) * 2.0f, inverseSize.x, -1.0f),
                               mad(mad(-inverseSize.y, 1.5f + float(pixel.y), 1.0f), 2.0f, -1.0f));
    const float3 toRight = mad(right, float3(mad(v8.z, next.x, mad(v8.w, ndc.y, v24.x)),
                                             mad(v24.y, next.x, mad(v24.z, ndc.y, v24.w)),
                                             mad(v40.x, next.x, mad(v40.y, ndc.y, v40.z))), -here);
    const float3 toBelow = mad(below, float3(mad(v8.z, ndc.x, mad(v8.w, next.y, v24.x)),
                                             mad(v24.y, ndc.x, mad(v24.z, next.y, v24.w)),
                                             mad(v40.x, ndc.x, mad(v40.y, next.y, v40.z))), -here);
    const float3 ground = unit(cross(toBelow, toRight));
    const Frame f = frameOf(ground);
    const float2 slope = mad(ripple.yz, 2.0f, -1.0f);
    const float up = sqrt(max(9.99999975e-05f, mad(-slope.x, slope.x, mad(-slope.y, slope.y, 1.0f))));
    normal = mad(ground, up, mad(f.t, bump * slope.x, f.b * (bump * slope.y)));
    return true;
}

#ifndef QUAD_MASK
[earlydepthstencil]
#endif
void main(float4 position : SV_Position)
{
    const uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    const uint zero = root[2].w;
    if (((root[2u + zero].z >> ((pixel.x & 1u) | ((pixel.y & 1u) << 1))) & 1u) == 0u)
    {
        discard;
        return;
    }
    const uint shifts = root[3u + zero].x;
#else
    const uint zero = root[2].z;
    const uint shifts = root[2u + zero].w;
#endif
    const uint rainShift = (shifts & 3u) << 2;

#if LARP_PC_0E67_DRY
    const float4 cover = coverMap.Load(int3(pixel, 0));
    const float4 layer = layerView[pixel];
    const float4 shade = shadeView[pixel];
    shadeView[pixel] = float4(shade.x, 1.0f - cover.w, shade.zw);
#else
    const float4 color = colorView[pixel];
    const float4 cover = coverMap.Load(int3(pixel, 0));
    const float4 layer = layerView[pixel];
    const uint tag = uint(255.0f * color.w);
    const uint material = tag & 31u;
#endif

    const bool covered = 0.00784313772f < cover.x;
    const bool painted = 0.0f < 3.0f * cover.y;
    const bool layered = 0.0f < 1.0f - layer.w;
#if !LARP_PC_0E67_DRY
    const bool blended = layered && !isIn(material, UNBLENDED);
#endif

    // How wet everything is, the same for the whole draw.
    const float depth = 0.503921568f - f16tof32(rain.Load(504u + rainShift) >> 16);
    const float wet = saturate(-0.0199999996f * rcp(-0.0199999996f + depth));
    const bool inside = abs(extent.Load<float>(304u + ((shifts >> 2) & 12u))) > 0.0f;
    const float soaked = inside ? wet : saturate(wet * f16tof32(rain.Load(376u + rainShift)));
    const bool raining = 0.0199999996f < soaked;

#if LARP_PC_0E67_DRY
    // A dry pixel with neither water nor cover only changes shade.
    [branch]
    if (!(raining || layered || covered || painted)) return;

    const float4 color = colorView[pixel];
    const uint tag = uint(255.0f * color.w);
    const uint material = tag & 31u;
    const bool blended = and(layered, !isIn(material, UNBLENDED));
#endif
    float3 painting = color.xyz;
    bool darkened = false;
    [branch]
    if (raining || layered || covered)
    {
        const float4 surface = normalView[pixel];
        const float3 normal = decodeNormal(surface.yzw);
        const float3 layerNormal = mad(layer.xyz, 2.0f, -1.0f);
        const float3 blend = blended ? unit(mad(layer.w, normal, layerNormal)) : normal;

        const uint2 code = encodeNormal(blend);
        float3 bytes = asBytes(code);
        [branch]
        if (blended || covered)
        {
            normalView[pixel] = float4(surface.x, bytes);
#if LARP_PC_0E67_DRY
            // Only FRAMED reads turns in reframe. Material 1 tests it here.
            const bool turns = and(blended, 1.0f > 1.0f - cover.w);
            [branch]
            if (and(!painted, isIn(material, ANGLES | FRAMED | (turns ? SET(1) : 0u))))
                extraView[pixel] = reframe(extraView[pixel], material, turns, normal, code, layer.w, layerNormal);
#else
            const bool turns = blended && isIn(material, TANGENT) && 1.0f > 1.0f - cover.w;
            // Paint writes over all of it below.
            [branch]
            if (!painted && isIn(material, ANGLES | FRAMED | (turns ? SET(1) : 0u)))
                extraView[pixel] = reframe(extraView[pixel], material, turns, normal,
                    normalOf(mad(0.000488400517f, float2(code), -1.0f)), layer.w, layerNormal);
#endif
        }

        // Water on it, and in it.
        float water = 0.0f;
        [branch]
        if (raining)
        {
            const uint stencil = asuint(stencilMap.Load(int3(pixel, 0)).y);
            [branch]
            if ((stencil & 7u) != 2u)
            {
                const float4 r416 = rain.Load<float4>(416u + rainShift);
                const uint4 r432 = rain.Load4(432u + rainShift);
                const uint r448 = rain.Load(448u + rainShift);
                const bool porous = isIn(material, POROUS);

                float porosity = porous ? 1.0f : 0.0f;
                [branch]
                if (!isIn(material, POROUS | DENSE))
                {
                    float most = 0.0f;
                    [branch]
                    if (covered)
                    {
                        const float3 s = specularView[pixel].xyz;
                        most = max3((s * s) * mad(-s, s, 2.0f));
                    }
                    porosity = saturate((1.0f - saturate((-0.0399999991f + most)
                                 * rcp(mad(0.0399999991f, f16tof32(r432.z), -0.0399999991f))))
                             * saturate(((1.0f - surface.x) - asfloat(r432.y)) * rcp(asfloat(r432.x) - asfloat(r432.y))));
                }
                const float fill = lerp(r416.z, r416.w, porosity);

                [branch]
                if ((stencil & 3u) == 1u)
                {
                    if (material == 6u)
                        water = depth * wet;
                    else if (material == 19u || material == 29u)
                    {
                        const float w = saturate(1.42857099f * wet);
                        water = (mad(mad(w, 0.360000014f, -0.899999976f), w, 1.5f) * w) * depth;
                    }
                    else if (!isIn(material, UNBLENDED))
                    {
                        const float w = porous ? soaked : wet;
                        const float level = mad(mad(w, 0.0700000003f, 0.0599999987f), w, 0.270000011f) * w;
                        water = porous ? depth * level
                              : max(0.0f, depth * saturate(ramp(level, f16tof32(r448), f16tof32(r448 >> 16)) * fill));
                    }
                }
                else
                {
                    const float3 r476 = rain.Load<float3>(476u + rainShift);
                    [branch]
                    if (porosity < f16tof32(asuint(r476.x) >> 16)
                        && (stencil & 72u) == 0u && (stencil & 7u) - 3u >= 2u)
                    {
                        float3 rippled;
                        [branch]
                        if (ripples(pixel, blend.z, shifts & 12u, rainShift, zero, r476.yz, wet, rippled))
                        {
                            water = 0.5f;
                            bytes = asBytes(encodeNormal(rippled));
                        }
                    }
                    else
                    {
                        water = porous ? depth * soaked
                              : max(0.0f, depth * saturate(ramp(soaked, f16tof32(r448), f16tof32(r448 >> 16)) * fill));
                        [branch]
                        if (!isIn(material, DRY_COLOR))
                        {
                            // Water darkens what takes it in.
                            const float dark = f16tof32(r432.z >> 16);
                            const float3 linearColor = toLinear(color.xyz);
                            const float light = mad(0.0720999986f, linearColor.z,
                                mad(0.212500006f, linearColor.x, 0.715399981f * linearColor.y));
                            const float keep = mad(ramp(soaked, f16tof32(r432.w), f16tof32(r432.w >> 16)),
                                mad(mad(light, r416.x - r416.y, r416.y - dark), porosity, dark - 1.0f), 1.0f);
                            painting = toSrgb(keep * linearColor);
                            darkened = true;
                        }
                    }
                }
            }
        }

        [branch]
        if (raining || layered)
            layerView[pixel] = float4(bytes, 1.0f - water);
    }

    [branch]
    if (darkened || painted || covered)
    {
        const uint flags = (tag & 96u) | ((tag & 128u) != 0u || covered ? 128u : 0u);
        colorView[pixel] = float4(painting, BYTE * float(flags | (covered ? 9u : painted ? 3u : material)));
    }
    [branch]
    if (painted)
        extraView[pixel] = float4(1.0f, cover.y, 0.225000024f, 0.0f);
#if LARP_PC_0E67_DRY
    const bool changeSpecular = and(covered, !isIn(material, DRY_COLOR | SET(19)));
#else
    const bool changeSpecular = covered && !isIn(material, DRY_COLOR | SET(19));
#endif
    [branch]
    if (changeSpecular)
        specularView[pixel] = float4(specularView[pixel].xyz, cover.x);

#if !LARP_PC_0E67_DRY
    const float4 shade = shadeView[pixel];
    shadeView[pixel] = float4(shade.x, 1.0f - cover.w, shade.zw);
#endif
}
