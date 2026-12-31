#ifndef QUAD_MASK
// BINDS: 0dab370b0cb23469
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo c9443dc523f51e29.pixel.dxil c9443dc523f51e29.pixel.hlsl
#else
// BINDS: 308f379835fde5ee
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -DQUAD_MASK=1 -Fo c9443dc523f51e29.quad-mask-pixel.dxil c9443dc523f51e29.pixel.hlsl
#endif
#include "words.hlsli"

cbuffer Roots : register(b0) { uint4 root[5]; }
cbuffer Material : register(b128, space1) { float4 material[4096]; }
cbuffer View : register(b129, space1) { float4 view[4096]; }
SamplerState surfaceSampler : register(s3, space2);
SamplerState colorSampler : register(s11, space2);
SamplerState noiseSampler : register(s2, space2);
SamplerState coverageSampler : register(s0, space2);
ByteAddressBuffer instanceData : register(t130, space1);
ByteAddressBuffer opacityData : register(t131, space1);
ByteAddressBuffer scene : register(t128, space1);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer textures : register(t0, space2);
ByteAddressBuffer properties : register(t2, space2);
ByteAddressBuffer masks : register(t1, space2);
Texture2DArray<float4> noiseArray : register(t3, space2);
Texture2D<float4> coverageMap : register(t6, space2);
Texture2D<float4> noiseMap : register(t4, space2);
Texture2D<float4> slopeMap : register(t5, space2);

struct Input {
    float4 position : SV_Position;
    float4 color : COLOR0;
    float4 mask : COLOR1;
    float4 tint : COLOR2;
    float4 uv : TEXCOORD0;
    float3 detail : TEXCOORD1;
    float scale : TEXCOORD9;
    float3 world : TEXCOORD3;
    float fade : TEXCOORD10;
    float3 normal : TEXCOORD4;
    float3 tangent : TEXCOORD5;
    float3 bitangent : TEXCOORD6;
    float3 tangent1 : TEXCOORD7;
    float3 bitangent1 : TEXCOORD8;
    nointerpolation uint front : SV_IsFrontFace;
};

struct Output {
    float4 target0 : SV_Target0;
    float4 target1 : SV_Target1;
    float4 target2 : SV_Target2;
    float4 target3 : SV_Target3;
    float4 target4 : SV_Target4;
    float4 target5 : SV_Target5;
};

static const float Unorm = 0.00392156886f;
static const float Mid = 0.494117647f;
static const uint Limit = 0x7fffffc0u;

struct LayerMaps {
    uint color, height, normal, surface;
};

struct Maps {
    LayerMaps a, b;
    uint detail, blend, overlay;
};

Maps readMaps(uint shift, uint at) {
    uint limit = Limit - shift;
    uint4 lo, mid;
    uint3 hi;
    // The clamp applies to each relative address before adding the view bias.
    // Keep uint wraparound and repeated reads of the last word at the boundary.
    [branch] if (at <= limit - 44) {
        lo = textures.Load4(shift + at);
        mid = textures.Load4(shift + at + 16);
        hi = textures.Load3(shift + at + 36);
    } else {
        [unroll] for (uint i = 0; i < 4; ++i) {
            lo[i] = textures.Load(shift + min(at + 4 * i, limit));
            mid[i] = textures.Load(shift + min(at + 16 + 4 * i, limit));
        }
        [unroll] for (uint j = 0; j < 3; ++j)
            hi[j] = textures.Load(shift + min(at + 36 + 4 * j, limit));
    }
    Maps maps = { {mid.w, mid.y, mid.x, hi.x}, {lo.z, lo.w, hi.y, lo.x}, lo.y, hi.z, mid.z };
    return maps;
}

uint slot(uint word) { return min(word & 0x07ffffffu, 606782u); }
float dotYXZ(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float facing(float3 n, float3 eye) { return mad(-n.z, eye.z, mad(n.x, -eye.x, -(n.y * eye.y))); }

float phaseFraction(float x) {
    float f = frac(x);
    return select(f >= 1, 0.99999994f, f);
}

float interleavedNoise(float2 pixel) {
    float seed = mad(0.0671105608f, pixel.x, 0.00583714992f * pixel.y);
    return phaseFraction(52.9829178f * phaseFraction(seed));
}

struct Frame {
    float2 uv;
    float3 t, b;
};

Frame chooseFrame(Input i, float selector) {
    bool primary = asuint(selector) == asuint(1.0f);
    Frame f;
    f.uv = primary ? i.uv.xy : i.uv.zw;
    f.t = primary ? i.tangent : i.tangent1;
    f.b = primary ? i.bitangent : i.bitangent1;
    return f;
}

struct Footprint {
    float2 dx, dy;
};

Footprint gradients(float2 uv) {
    Footprint g;
    g.dx = ddx_coarse(uv);
    g.dy = ddy_coarse(uv);
    return g;
}

// One initial tap and up to fifteen advances, with the original incremental
// coordinates and depth. Only the first height carries the intersection bias.
float2 traceHeight(uint map, Frame f, Footprint g, float3 eye, float invFacing,
                   float height, float bias, float invSteps) {
    if (height == 0) return 0;
    Texture2D<float4> tex = ResourceDescriptorHeap[slot(map)];
    float2 direction = float2(dotYXZ(f.t, eye), dotYXZ(f.b, eye)) * invFacing;
    float2 offset = bias * direction;
    float2 travel = height * -direction;
    float2 uv = offset + f.uv;
    float2 advance = invSteps * travel;
    float depth = 1;
    float h = 1.0e-6f + tex.SampleGrad(surfaceSampler, uv, g.dx, g.dy).b;
    float previousDepth = depth, previousHeight = h;
    [loop] for (uint step = 1; step < 16 && h < depth; ++step) {
        previousDepth = depth;
        previousHeight = h;
        uv += advance;
        depth -= invSteps;
        h = tex.SampleGrad(surfaceSampler, uv, g.dx, g.dy).b;
    }
    float after = depth - h;
    float before = previousDepth - previousHeight;
    float span = before - after;
    float hit = span > 0 ? (depth * before - previousDepth * after) * (1 / span) : h;
    return mad(1 - saturate(hit), travel, offset);
}

float remapMask(float x, float strengthSq) {
    float k = 1 / max(0.001f, strengthSq);
    return x * (1 / max(0.01f, mad(1 - k, x, k)));
}

float maskPower(float logAlpha, float exponent, float bias) {
    return bias + exp2(mul0(exponent, logAlpha));
}

float angleRadians(float value, float factor) {
    float turns = mad(factor, value, -trunc(factor * value));
    return (turns - round(turns)) * 6.28318548f;
}

float2 detailUV(float2 uv, float scale, float2 tiling, float degrees) {
    if (asuint(degrees) != 0) {
        float sn, cs;
        sincos(angleRadians(degrees, 0.00277777761f), sn, cs);
        uv = mad(cs, uv, float2(-(sn * uv.y), sn * uv.x));
    }
    return (tiling * scale) * uv;
}

float detailOffset(float cell) {
    return sin(angleRadians(cell, 0.477464795f));
}

// A single footprint covers both translated taps. The array slice never
// contributes to the spatial derivatives, even at a material boundary.
float3 sampleDetail(uint map, float2 uv, Footprint g, float slice, float jitter) {
    Texture2DArray<float4> tex = ResourceDescriptorHeap[slot(map)];
    if (jitter == 0)
        return tex.SampleGrad(colorSampler, float3(uv, slice), g.dx, g.dy).xyz;

    float phase = 8 * noiseArray.SampleLevel(noiseSampler, float3(0.02f * uv, 0), 0).x;
    float cell = floor(phase);
    float3 a = tex.SampleGrad(colorSampler, float3(detailOffset(cell) + uv, slice), g.dx, g.dy).xyz;
    float3 b = tex.SampleGrad(colorSampler, float3(detailOffset(1 + cell) + uv, slice), g.dx, g.dy).xyz;
    float difference = ((((a.x + a.z) + a.y) - b.z) - b.x) - b.y;
    float weight = saturate(mad(-0.1f, difference, phaseFraction(phase)));
    return mad(b - a, weight, a);
}

float3 detailLayer(uint map, float2 uv, Footprint g, float2 control, float4 tiling,
                   float4 settings, uint lookup, bool second) {
    if (all(tiling.zw == 24)) return float3(0, 0, 0.5f);
    float strength = mad(settings.x < 0 ? 0.0f : 1.0f, settings.x - control.x, control.x);
    float slice = settings.y;
    if (!(slice >= 0)) {
        uint shift = (uint(16 * control.y) << 1) & 31;
        uint3 codes = (asuint(material[lookup].xyz) >> shift) & 3;
        slice = float(codes.x | (codes.y << 2) | (codes.z << 4));
    }
    float3 sampleValue = sampleDetail(map, uv, g, round(trunc(slice)), settings.z);
    float2 xy = mad(sampleValue.xy, 2, -1);
    if (second) {
        // Layer two re-encodes the scaled normal before reversing its sign.
        xy = strength * (tiling.y * xy);
        xy = mad(mad(xy, 0.5f, 0.5f), -2, 1);
    } else {
        xy = (tiling.y * strength) * xy;
    }
    return float3(xy, mad(sampleValue.z - 0.5f, strength, 0.5f));
}

float3 mappedNormal(float2 encoded, float2 detail, float scale, Frame f, float3 n, bool second) {
    float2 slope = mad(encoded, 2, -1);
    float k = second ? mad(slope.x, detail.x, mad(slope.y, detail.y, 2))
                     : 2 + mad(slope.x, -detail.x, -(slope.y * detail.y));
    float2 xy = mad(encoded - 0.5f, k, second ? -detail : detail);
    float z = sqrt(max(0.0001f, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1))));
    if (scale < 1 || scale > 1) xy *= scale;
    return mad(z, n, mad(xy.x, f.t, xy.y * f.b));
}

float2 surfaceResponse(float3 n, float3 eye, float height, float detail, float base,
                       float2 adjustment, float gain, float2 transform, float fresnel, float subtractRoughness) {
    float high = 0.5f * saturate(mad(detail, 2, -1));
    float low = saturate(mad(detail, -2, 1));
    float roughness = saturate(mad(high, adjustment.y, mad(adjustment.x, low, base)));
    float twice = height + height;
    float diff = mad(-2 * (1 - height), 1 - detail, mad(-twice, detail, 1));
    float overlay = mad(diff, height < 0.5f ? 0.0f : 1.0f, mad(twice, detail, -height));
    float h = mad(transform.x, mad(gain, overlay, height - Mid), transform.y);
    float grazing = saturate(1 - facing(n, eye));
    float g2 = grazing * grazing, g4 = g2 * g2;
    float change = g2 * mad(roughness, 1 + fresnel, -roughness);
    // Leave the final mad open for the blend path's subtract-before-add.
    return float2(h, mad(g4 * g4, change, roughness - subtractRoughness));
}

struct Surface {
    float3 color, normal;
    float metal, roughness, alpha, height, specular;
};

Surface layers(Input i, uint zero, Maps maps, Frame a, Frame b, float3 eye,
               float2 deltaA, float2 deltaB, uint mask, out float2 offset) {
    float4 settings = material[zero + 7];
    float4 blend = material[zero + 9];
    float4 modes = material[zero + 18];
    bool invert = abs(settings.w) > 0;
    float exponent = blend.x * blend.x;
    float alphaByte = float(mask >> 24);
    float alpha = Unorm * alphaByte;
    float logAlpha = log2(alpha);
    float preMask;
    if (modes.w == 0)
        preMask = remapMask(saturate(mad(i.mask.x, invert ? 1.0f : 0.0f, i.mask.x)), exponent);
    else
        preMask = maskPower(logAlpha, exponent * (invert ? 1.0f : 0.0f), blend.w);

    float weight = 1 > mad(Unorm, alphaByte, blend.y) ? alpha : min(blend.z, 0.011764707f * alphaByte);
    float preBlend = saturate(mad(saturate(preMask), weight, blend.w));
    float2 delta = deltaB - deltaA;
    float2 blendUV = asuint(settings.z) == asuint(1.0f) ? i.uv.xy : i.uv.zw;
    blendUV = mad(preBlend, delta, deltaA + blendUV);
    Texture2D<float4> blendMap = ResourceDescriptorHeap[slot(maps.blend)];
    float4 control = blendMap.Sample(surfaceSampler, blendUV);
    float4 factors = material[zero + 8];
    if (asuint(blend.y) == asuint(1.0f) && alpha < 1) factors.z = alpha;
    float value = mad(factors.z, control.z, mad(factors.w, control.w,
                  mad(factors.x, control.x, factors.y * control.y)));
    float channel = invert ? 1 - value : value;
    bool power = abs(modes.w) > 0;
    float maskValue = power ? maskPower(logAlpha, exponent * channel, blend.w)
                            : remapMask(saturate(mad(channel, i.mask.x, i.mask.x)), exponent);

    // Both colors are required outside the alpha branches. Reuse the second
    // sample for the optional alpha modulation as well as the material itself.
    Texture2D<float4> colorB = ResourceDescriptorHeap[slot(maps.b.color)];
    Texture2D<float4> colorA = ResourceDescriptorHeap[slot(maps.a.color)];
    float4 ca = colorA.Sample(colorSampler, a.uv);
    float4 cb = colorB.Sample(colorSampler, b.uv);
    bool independent = abs(modes.z) > 0;
    float mix = saturate(mad(saturate(maskValue), weight, blend.w));
    if (!independent) mix *= cb.a;
    float normalMix = max(0, mix);
    offset = mad(normalMix, delta, deltaA);
    float alphaB = independent && !power ? ca.a : cb.a;

    // Derivatives are formed on reconverged quads. All reads below either
    // take that explicit footprint or use the fixed noise mip.
    Footprint ga = gradients(a.uv), gb = gradients(b.uv);
    float4 tileA = material[zero + 22], tileB = material[zero + 27];
    float4 detailA = material[zero + 23], detailB = material[zero + 28];
    float2 da = detailUV(a.uv, i.scale, tileA.zw, detailA.w);
    float2 db = detailUV(b.uv, i.scale, tileB.zw, detailB.w);
    Footprint dga = gradients(da), dgb = gradients(db);
    float tintScale = material[zero + 15].x;
    float relief = 1 - i.detail.z;
    Surface s = (Surface)0;
    float firstDetail = 0;
    [branch] if (ca.a != 0) {
        Texture2D<float4> heights = ResourceDescriptorHeap[slot(maps.a.height)];
        Texture2D<float4> normals = ResourceDescriptorHeap[slot(maps.a.normal)];
        Texture2D<float4> surface = ResourceDescriptorHeap[slot(maps.a.surface)];
        float4 h = heights.SampleGrad(surfaceSampler, a.uv, ga.dx, ga.dy);
        float2 encoded = normals.SampleGrad(colorSampler, a.uv, ga.dx, ga.dy).xy;
        float2 params = surface.SampleGrad(surfaceSampler, a.uv, ga.dx, ga.dy).xy;
        float4 c0 = material[zero], c2 = material[zero + 2], c3 = material[zero + 3];
        float3 tint = mad(i.tint.rgb - i.color.rgb, c3.w - 1 < 0.1f ? 0.0f : 1.0f, i.color.rgb);
        float amount = material[zero + 1].x * mad(-tintScale, 1 - h.a, 1);
        s.color = mad(tint * ca.rgb - ca.rgb, amount, ca.rgb);
        float3 d = detailLayer(maps.detail, da, dga, h.xy, tileA, detailA, zero + 26, false);
        float3 n = mappedNormal(encoded, d.xy, c0.w, a, i.normal, false);
        s.normal = n * rsqrt(max(len2(n), TINY));
        float2 response = surfaceResponse(s.normal, eye, h.b, d.z, params.y,
            material[zero + 24].yz, material[zero + 25].w, float2(c2.w, c3.x), c3.y, 0);
        s.metal = params.x;
        s.roughness = response.y;
        s.alpha = ca.a;
        s.height = mad(response.x, relief, Mid);
        s.specular = c0.z;
        firstDetail = d.z;
    }

    // Where the first layer stands and the blend is exactly zero, as it is where
    // nothing is painted, every term of the second one is multiplied by zero. Only
    // the first layer's detail tint and the normalization are left.
    bool replace = s.alpha < 0.025f;
    [branch] if (alphaB != 0 && !replace && mix == 0) {
        s.color = mad(mad(saturate(firstDetail), 2, -1), material[zero + 24].x, 1) * s.color;
        s.normal = s.normal * rsqrt(max(len2(s.normal), TINY));
    } else if (alphaB != 0) {
        Texture2D<float4> heights = ResourceDescriptorHeap[slot(maps.b.height)];
        Texture2D<float4> surface = ResourceDescriptorHeap[slot(maps.b.surface)];
        Texture2D<float4> normals = ResourceDescriptorHeap[slot(maps.b.normal)];
        float4 h = heights.SampleGrad(surfaceSampler, b.uv, gb.dx, gb.dy);
        float2 params = surface.SampleGrad(surfaceSampler, b.uv, gb.dx, gb.dy).xy;
        float2 encoded = normals.SampleGrad(colorSampler, b.uv, gb.dx, gb.dy).xy;
        float4 c4 = material[zero + 4], c6 = material[zero + 6], c29 = material[zero + 29];
        float3 tint = mad(settings.y - 1 < 0.1f ? 0.0f : 1.0f, i.tint.rgb - i.color.rgb, i.color.rgb);
        float amount = c4.z * mad(-tintScale, 1 - h.a, 1);
        float3 tintDelta = amount * mad(cb.rgb, tint, -cb.rgb);
        // The two alpha cases trace the same detail layer and normal. Share
        // them, retaining their different normalization and blend ordering.
        float3 d = detailLayer(maps.detail, db, dgb, h.xy, tileB, detailB, zero + 31, true);
        float3 n = mappedNormal(encoded, d.xy, c4.y, b, i.normal, true);
        float invLen = rsqrt(replace ? max(len2(n), TINY) : len2(n));
        float3 unitNormal = replace ? n * invLen : mul0(n, invLen);
        float2 response = surfaceResponse(unitNormal, eye, h.b, d.z, params.y,
            c29.yz, material[zero + 30].w, c6.yz, c6.w, replace ? 0 : s.roughness);
        if (replace) {
            s.color = tintDelta + cb.rgb;
            s.normal = unitNormal;
            s.metal = params.x;
            s.roughness = response.y;
            s.alpha = alphaB * mix;
            s.height = mad(response.x, relief, Mid);
            s.specular = c4.x;
        } else {
            float first = mad(saturate(firstDetail), 2, -1);
            float second = mad(saturate(d.z), 2, -1);
            float gain = material[zero + 24].x;
            float light = mad(mad(second, c29.x, -(gain * first)), mix, mad(first, gain, 1));
            s.color = light * mad((cb.rgb - s.color) + tintDelta, mix, s.color);
            float3 mixed = mad(mad(n, invLen, -s.normal), normalMix, s.normal);
            s.normal = mixed * rsqrt(max(len2(mixed), TINY));
            s.metal = mad(params.x - s.metal, mix, s.metal);
            s.roughness = mad(response.y, mix, s.roughness);
            s.alpha = mad(alphaB - s.alpha, mix, s.alpha);
            s.height = mad(mad(response.x, relief, Mid - s.height), mix, s.height);
            s.specular = mad(c4.x - s.specular, mix, s.specular);
        }
    }
    return s;
}

void applyOverlay(inout Surface s, Input i, uint zero, uint map, uint mask, float2 offset) {
    float4 c12 = material[zero + 12], c13 = material[zero + 13];
    float2 uv = c13.xy + mad(float2(c12.y, -c12.z), float2(i.uv.z, 1 - i.uv.w),
                              float2(offset.x, 1 + offset.y));
    Texture2D<float4> overlay = ResourceDescriptorHeap[slot(map)];
    float4 texel = overlay.Sample(colorSampler, uv);
    float x = saturate(mul0(c13.z < 0 ? s.height - 1 : s.height, 1 / c13.z));
    float coverage = ((x * x) * mad(-2, x, 3)) * (texel.a * i.mask.y);
    float4 c10 = material[zero + 10];
    float channel = Unorm * float(bits(mask, 16, 8));
    float strength = channel < 1 ? channel : c10.x;
    float amount = c10.y == 0 ? coverage * strength : saturate(c10.z * ((coverage - 1) + strength));
    if (amount > 0 || amount < 0) {
        float2 weights = material[zero + 11].xy;
        float blend = weights.x * amount;
        float3 color = texel.rgb;
        if (c10.w != 0) {
            float luma = mad(0.0720999986f, s.color.b, mad(0.212500006f, s.color.r, 0.715399981f * s.color.g));
            float3 base = mad(luma - s.color, blend, s.color);
            color = select(color < 0.5f, color * (base + base), mad(-2 * (1 - color), 1 - base, 1));
        }
        s.color = mad(color - s.color, blend, s.color);
        s.roughness = saturate(mad(weights.y, amount, s.roughness));
        s.metal = saturate(mad(-c12.x, amount, s.metal));
    }
}

// Form 0 maps either signed infinity from a reciprocal to positive infinity
// and suppresses 0 * infinity before clamping the result.
float ramp(float numerator, float denominator) {
    float r = 1 / denominator;
    return saturate(mul0(numerator, select(isinf(r), abs(r), r)));
}

float2 unpackPair(uint packed) {
    return f16tof32(uint2(packed, packed >> 16));
}

float median(float x, float2 range) {
    return max(min(x, range.x), min(max(x, range.x), range.y));
}

float distanceScale(float w, float4 range, float2 curve) {
    float x = ramp(w - range.z, range.w - range.z);
    float k = 1 - sqrt(abs(curve.x));
    if (curve.x > 0) k = 1 / k;
    float offset = (curve.y - x) * k;
    float lower = mul0(curve.y * x, 1 / (offset + x));
    float upper = mad((1 - curve.y) * (x - 1), 1 / ((1.00000095f - x) - offset), 1);
    return mad(range.y - range.x, saturate(curve.y > x ? lower : upper), range.x);
}

float coverage(Input i, Surface s, uint zero, uint base, uint instanceBase) {
    float2 xy = i.world.xy - view[zero + 12].xy;
    float4 c14 = material[zero + 14];
    float noiseScale = scene.Load<float>(base + 800);
    float4 uv = scene.Load<float4>(base + 384);
    float4 strength = scene.Load<float4>(base + 400);
    float4 slope = scene.Load<float4>(base + 536);
    float4 thresholds = scene.Load<float4>(base + 764);
    float4 weights = scene.Load<float4>(base + 780);
    float sampleA = coverageMap.SampleLevel(coverageSampler,
        mad(uv.yz, xy, float2(uv.w, strength.x)), 0).x;
    float sampleB = noiseMap.SampleLevel(noiseSampler, c14.z * (noiseScale * xy), 0).x;
    float2 terrain = slopeMap.SampleLevel(noiseSampler, mad(slope.x, xy, 0.5f), 0).xy;
    float baseAmount = mad(strength.w, mad(sampleB, 2, -1), mad(strength.z - strength.y, sampleA, strength.y));

    bool special = asuint(c14.w) == 4785u;
    float control = i.mask.w;
    float amount = special ? saturate(8 * (control - 0.125f)) : 0;
    float normalZ = max(i.normal.z, s.normal.z);
    float cavity = saturate(weights.y * (1 - s.height));
    float slopeFactor = max(ramp(normalZ - thresholds.x, 1 - thresholds.x),
                           cavity * ramp(normalZ - thresholds.y, 1 - thresholds.y));
    float mapped = median(terrain.y, unpackPair(asuint(slope.z)));
    float t = ramp(mapped - slope.y, 1 - slope.y);
    float extra = max(0, mad(amount, 2, -1)) * t;
    float opacity = saturate(mad(uv.x, extra, baseAmount) * saturate(20 * sampleA));
    float primary = (mad(mad(-t, t, sqrt(t)), amount, t * t) * opacity) * slopeFactor;

    float limit = 1;
    float intensity = material[zero + 13].w;
    if (special) {
        intensity *= saturate(1.33333337f * (control - 0.25f));
        if (control <= 0.125f) {
            float x = saturate(8 * control);
            float2 params = unpackPair(scene.Load(base + 860));
            float jitter = noiseMap.SampleLevel(noiseSampler, params.y * xy, 0).x;
            limit = max(x, saturate(mad(jitter, ramp((x - 1) + params.x, params.x), x)));
        }
    } else {
        intensity *= control;
    }

    float cut = scene.Load<float>(base + 232);
    float height = saturate(1.53846157f * (i.normal.z - cut)) * median(terrain.x, unpackPair(asuint(slope.w)));
    float scale = 0.503921568f - f16tof32(scene.Load(base + 504) >> 16);
    float edge = saturate(mad(i.normal.z, 64, -63));
    float slopeWeight = max(saturate((thresholds.z + edge) * thresholds.w),
                            cavity * ramp(i.normal.z - weights.x, 1 - weights.x));
    float contrast = mad(8, mad(-sampleB, s.height, 1), -4);
    float bias = min(max(c14.y, -1), 0);
    float adjustment = weights.w * mad(abs(bias), contrast - bias, -saturate(c14.y));
    float3 controlPoints = scene.Load<float3>(base + 824);
    float2 widths = scene.Load<float2>(base + 836);
    uint2 packed = scene.Load2(base + 852);
    float2 rangeA = unpackPair(packed.x), rangeB = unpackPair(packed.y);
    float x = saturate(mul0(intensity - controlPoints.y, 1 / widths.x));
    float y = saturate(mul0(intensity - controlPoints.z, 1 / widths.y));
    float a = mad(rangeA.y - rangeA.x, x, rangeA.x);
    a = saturate(max(rangeA.x, mad(weights.z, (contrast - c14.y) * intensity, a)));
    float b = saturate(mad(controlPoints.x, ramp(y - rangeB.x, rangeB.y - rangeB.x), adjustment));
    float secondary = slopeWeight * mad(mad(a, -scale, b), b, a * scale);

    bool overrideMask = abs(instanceData.Load<float>(instanceBase)) > 0;
    uint flags = instanceData.Load(instanceBase + 12);
    float value = Unorm * float(flags & 255);
    bool subtract = (flags & 2048) != 0;
    float minimum = saturate(max(overrideMask ? 0 : height * scale, scale * a) * limit);
    float result = saturate(max(minimum, min(limit, max(overrideMask ? 0 : primary, secondary))));
    result = max(result, subtract ? 0 : value * scale);
    float reduction = max(scene.Load<float>(base + 352), subtract ? value : 0);
    return clamp(mad(-saturate(mad(-10, result, 1)), reduction, result), -1, 1);
}

float2 encodeNormal(float3 n) {
    float inv = 1 / ((abs(n.x) + abs(n.y)) + abs(n.z));
    float fold = saturate(mul0(n.z, -inv));
    float2 xy = mad(n.xy, inv, select(mul0(n.xy, inv) >= 0, fold, -fold));
    uint2 q = uint2(mad(2047.5f, xy, 2047.5f));
    uint packed = (q.y << 12) | q.x;
    return Unorm * float2(q.x & 255, bits(packed, 8, 8));
}

float encodeHeight(float value, float noise) {
    uint sign = asuint(value) & 0x80000000u;
    float rootValue = asfloat(sign | (asuint(sqrt(abs(value))) & 0x7fffffffu));
    return saturate(saturate(mad(rootValue, 0.5f, 0.5f)) + noise);
}

Output main(Input i) {
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint2 coord = uint2(i.position.xy);
    uint lane = (coord.x & 1) | ((coord.y & 1) << 1);
    if (((root[4 + zero].y >> lane) & 1) == 0) discard;
    uint shifts = root[4 + zero].w;
#else
    uint zero = root[4].y;
    uint shifts = root[4 + zero].z;
#endif
    uint sceneBase = (shifts & 3) << 2;
    uint frameBase = shifts & 12;
    uint instanceBase = (shifts >> 2) & 12;
    Maps maps = readMaps((shifts >> 28) & 12, root[3 + zero].z);
    uint instance = instanceData.Load(instanceBase + 20);
    uint propBase = (shifts >> 24) & 12;
    uint prop = properties.Load(propBase + min((instance * 48) | 12, Limit - propBase));
    uint mask = masks.Load(((prop >> 16) << 5) + ((shifts >> 26) & 12));
    uint frameIndex = frame.Load(frameBase + 1520);

    float worldSq = len2(i.world);
    float3 eye = i.world * rsqrt(max(worldSq, TINY));
    float3 normal = i.normal * rsqrt(max(len2(i.normal), TINY));
    float alignment = abs(dotYXZ(normal, eye));
    int steps = int(mad(saturate(mad(0.800000012f, i.fade, 0.200000003f * alignment)), -14, 15));
    float parallax = saturate((1 - alignment) * 4) *
                     (((1 - i.fade) * (1 - i.detail.z)) * saturate(float(steps) - 1));

    Frame a = chooseFrame(i, material[zero + 1].y);
    Frame b = chooseFrame(i, material[zero + 4].w);
    float4 c5 = material[zero + 5];
    b.uv = float2(c5.x * b.uv.x, mad(-c5.y, 1 - b.uv.y, 1));
    Footprint ga = gradients(a.uv), gb = gradients(b.uv);
    float2 deltaA = 0, deltaB = 0;
    if (parallax > 0) {
        float shift = 5.58823776f * float((frameIndex + 3) & 63);
        float jitter = scene.Load<float>(sceneBase + 964) * (1 - saturate(0.0666666627f * sqrt(worldSq)));
        float invSteps = 1 / (float(steps) + jitter * interleavedNoise(shift + i.position.xy));
        float invFacing = 1 / dotYXZ(i.normal, eye);
        float2 traceA = material[zero + 2].yz * parallax;
        float2 traceB = float2(c5.w, material[zero + 6].x) * parallax;
        deltaA = traceHeight(maps.a.height, a, ga, eye, invFacing, traceA.x, traceA.y, invSteps);
        deltaB = traceHeight(maps.b.height, b, gb, eye, invFacing, traceB.x, traceB.y, invSteps);
        a.uv += deltaA;
        b.uv += deltaB;
    }

    float2 offset;
    Surface s = layers(i, zero, maps, a, b, eye, deltaA, deltaB, mask, offset);
    applyOverlay(s, i, zero, maps.overlay, mask, parallax > 0 ? offset : 0);

    float4 range = frame.Load<float4>(frameBase + 304);
    float2 curve = frame.Load<float2>(frameBase + 320);
    float height = distanceScale(i.position.w, range, curve) * (s.height - Mid);
    float projection = range.y * (2.87952089f * max(0.173639998f, facing(i.normal, eye)));
    float amount = coverage(i, s, zero, sceneBase, instanceBase);
    float2 pixel = mad(5.58823776f, float((frameIndex + 19) & 63), i.position.xy);
    float noise = mad(interleavedNoise(pixel), 0.00784313772f, -Unorm);

    float filter = material[zero + 18].y;
    if (!(filter <= 0)) {
        float variance = len2(ddy_coarse(s.normal)) + len2(ddx_coarse(s.normal));
        float factor = frame.Load<float>(frameBase + 1568) + 1;
        float width = ((filter * 0.159154937f) * variance) * factor;
        s.roughness = saturate(sqrt(min(0.180000007f, width)) + s.roughness);
    }

    float2 limits = frame.Load<float2>(frameBase + 1728);
    float peak = max(max(s.color.r, s.color.g), s.color.b);
    float falloff = ramp(peak - limits.x, limits.y - limits.x);
    float spec = saturate(mad(0.0399999991f, s.specular, 0.0399999991f));
    float3 reflectance = mad(s.metal, -mad(-falloff, spec, s.color), mad(-falloff, spec, 1));

    float opacity = (opacityData.Load<float>((shifts >> 4) & 12) * i.color.a) * s.alpha;
    float logOpacity = log2(opacity);
    float4 c15 = material[zero + 15], c16 = material[zero + 16], c17 = material[zero + 17];
    float4 exponents = float4(c16.y, c16.w, c17.y, c17.w);
    float4 scales = float4(c16.x, c16.z, c17.x, c17.z);
    float4 powers = exp2(select(exponents == 0, 0, exponents * logOpacity));
    float4 alpha = select(scales == 0, 0, scales * powers);
    Output o;
    o.target0 = float4(saturate(1 - s.metal) * s.color, alpha.x);
    o.target1 = float4(1 - s.roughness, encodeNormal(s.normal), alpha.z);
    o.target2 = float4(sqrt(1 - sqrt(reflectance)), alpha.z);
    o.target3 = float4(encodeHeight(mul0(height, 1 / projection), noise),
                       saturate(noise + amount), Unorm * float(instance & 255), alpha.w);
    o.target4 = float4(mad(s.normal, 0.5f, 0.5f), alpha.y);
    o.target5 = float4(0, 0, 0, ((c15.z < 2 || c15.z > 2) ? c15.y : 0) * opacity);
    return o;
}
