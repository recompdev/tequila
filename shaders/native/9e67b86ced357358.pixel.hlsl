// 9e67b86ced357358, pixel. Wet layer over the G-buffer: darkens the colour,
// rewrites the normal and stores the layer's gloss.
#ifndef QUAD_MASK
// BINDS: c7de3aec975cb4c8
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 9e67b86ced357358.pixel.dxil shaders/native/9e67b86ced357358.pixel.hlsl
#else
// BINDS: 341fdd456031a0d9
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 9e67b86ced357358.quad-mask-pixel.dxil shaders/native/9e67b86ced357358.pixel.hlsl
#endif

#ifdef QUAD_MASK
cbuffer User : register(b0) { uint4 userData[4]; }
#else
cbuffer User : register(b0) { uint4 userData[3]; }
#endif
cbuffer Root : register(b128, space1) { uint4 rootData[4096]; }
SamplerState S0 : register(s0);
SamplerComparisonState S1 : register(s1);
ByteAddressBuffer T129 : register(t129, space1);
ByteAddressBuffer T128 : register(t128, space1);
ByteAddressBuffer T130 : register(t130, space1);
Texture2D<float4> depthMap : register(t0, space2);
Texture2D<float4> surfaceMap : register(t3, space2);
Texture2D<float4> detailMap : register(t2, space2);
Texture2D<float4> shadowMap : register(t1, space2);
RWTexture2D<float4> colorTarget : register(u1, space2);
RWTexture2D<float4> normalSource : register(u0, space2);
RWTexture2D<float4> maskTarget : register(u2, space2);
RWTexture2D<float4> normalTarget : register(u3, space2);

// Sets of material codes (the low five bits of the colour's alpha byte).
// They stand in for the flag word that a ladder of 27 tests used to select.
static const uint LAYERED = 0x001C0080u;    // 7, 18, 19, 20
static const uint UNBLENDED = 0x20600000u;  // 21, 22, 29
static const uint UNDARKENED = 0x20600040u; // 6, 21, 22, 29
static const uint UNGLOSSED = 0x00600000u;  // 21, 22
static const uint CURVED = 0x20080000u;     // 19, 29

bool isAny(uint set, uint code) { return ((set >> code) & 1u) != 0u; }

float scale(float x, float k) { return x == 0.0f ? 0.0f : x * k; }
float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(dot3(v, v), asfloat(0x00800000u))); }
float luminance(float3 c) { return mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)); }

float linearChannel(float c)
{
    return 0.04045f >= c ? 0.07739938f * c : exp2(2.4f * log2(0.94786733f * (0.055f + c)));
}

float srgbChannel(float c)
{
    return c > 0.0031308f ? mad(exp2(0.41666666f * log2(c)), 1.055f, -0.055f) : 12.92f * c;
}

float inverseRange(float width)
{
    float k = 1.0f / width;
    return isinf(k) ? abs(k) : k;
}

float ramp(float value, uint packed)
{
    float start = f16tof32(packed);
    return saturate(scale(value - start, inverseRange(f16tof32(packed >> 16) - start)));
}

// A stored normal lies on the 12-bit grid it is truncated to again below, so
// the rounding here is visible: both normalizations stay.
float3 unpackNormal(float3 stored)
{
    uint3 bytes = uint3(255.0f * stored);
    uint bits = bytes.x | (bytes.y << 8) | (bytes.z << 16);
    float2 xy = mad(0.00024420026f * float2(bits & 4095u, (bits >> 12) & 4095u), 2.0f, -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    float3 v = float3(xy.x + (xy.x >= 0 ? -t : t), xy.y + (xy.y >= 0 ? -t : t), z);
    return unitVector(unitVector(v));
}

// Does not depend on the length of n.
float3 packNormal(float3 n)
{
    float inv = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(scale(n.z, -inv));
    float2 bias = float2(scale(n.x, inv) >= 0 ? fold : -fold, scale(n.y, inv) >= 0 ? fold : -fold);
    uint2 q = uint2(mad(2047.5f, mad(n.xy, inv, bias), 2047.5f));
    uint bits = q.x | (q.y << 12);
    return 0.003921569f * float3(bits & 255u, (bits >> 8) & 255u, (bits >> 16) & 255u);
}

float glossAlpha(float value, float blend, uint frameBias)
{
    float2 limits = T128.Load<float2>(424u + frameBias);
    return saturate(ramp(value, T128.Load(448u + frameBias)) * mad(limits.y - limits.x, blend, limits.x));
}

// Tangent-space detail over the geometric normal of the depth buffer. The
// result is not normalized, packNormal divides its length out.
float3 detailNormal(float3 dx, float3 dy, float2 xy, float gain)
{
    float3 n = unitVector(mad(dy.zyx, dx.xzy, -(dy.xzy * dx.zyx)).yxz);
    float side = n.z >= 0 ? 1.0f : -1.0f;
    float sx = side * n.x;
    float k = 1.0f / (n.z + side);
    float y = n.y * k;
    float crossTerm = y * n.x;
    float3 v = float3(crossTerm, mad(y, n.y, -side), n.y);
    float3 u = float3(mad(n.x * k, sx, -1.0f), side * crossTerm, sx);
    float z = sqrt(max(0.0001f, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1.0f))));
    xy *= gain;
    return mad(n, z, mad(u, xy.x, v * xy.y));
}

// Everything that needs the position is confined to this path.
bool projectDetail(uint2 pixel, uint rootBase, uint cameraBias, uint frameBias, float coverage, inout float3 n)
{
    float4 a = T129.Load<float4>(8u + cameraBias);
    float4 b = T129.Load<float4>(24u + cameraBias);
    float3 c = T129.Load<float3>(40u + cameraBias);
    float2 stepSize = T129.Load<float2>(76u + cameraBias);
    float3 cameraX = float3(a.z, b.y, c.x);
    float3 cameraY = float3(a.w, b.z, c.y);
    float3 cameraZ = float3(b.x, b.w, c.z);
    float farOffset = a.y + 1.0f;

    float2 center = float2(pixel) + 0.5f;
    float2 ndc = mad(stepSize * center, float2(2, -2), float2(-1, 1));
    float depth = a.x * (1.0f / (farOffset - depthMap.Load(int3(pixel, 0)).x));
    float3 world = (cameraZ + mad(cameraX, ndc.x, cameraY * ndc.y)) * depth;
    float3 local = world - asfloat(rootData[rootBase + 12u].xyz);

    float3 stretch = T128.Load<float3>(148u + frameBias);
    float3 offset = T128.Load<float3>(160u + frameBias);
    uint2 packed = T128.Load2(480u + frameBias);
    float3 shadow = mad(local, stretch, offset);
    float3 texel = detailMap.SampleLevel(S0, mad(local.xy, f16tof32(packed.x), f16tof32(packed.y >> 16)), 0).xyz;
    float weight = texel.x * shadowMap.SampleCmpLevelZero(S1, shadow.xy, saturate(shadow.z));

    float factor = (weight * saturate(4.9999995f * (abs(n.z) - 0.4f))) * (1.0f - saturate(0.1f * (depth - 10.0f)));
    float threshold = f16tof32(T128.Load(496u + frameBias));
    float cutoff = mad(-0.95f, threshold >= 0 ? threshold : coverage, 1.0f);
    if (!(factor > 0) || factor < cutoff) return false;

    // The differences below cancel most of their digits, so the rays keep the
    // roundings of the original, which are not those of ndc.
    float x0 = ndc.x;
    float x1 = mad((1.5f + float(pixel.x)) * 2.0f, stepSize.x, -1.0f);
    float y0 = mad(1.0f - stepSize.y * center.y, 2.0f, -1.0f);
    float y1 = mad(mad(-stepSize.y, 1.5f + float(pixel.y), 1.0f), 2.0f, -1.0f);
    float depthX = scale(a.x, 1.0f / (farOffset - depthMap.Load(int3(pixel + uint2(1, 0), 0)).x));
    float depthY = scale(a.x, 1.0f / (farOffset - depthMap.Load(int3(pixel + uint2(0, 1), 0)).x));
    float3 dx = mad(depthX, mad(cameraX, x1, mad(cameraY, y0, cameraZ)), -world);
    float3 dy = mad(depthY, mad(cameraX, x0, mad(cameraY, y1, cameraZ)), -world);
    n = detailNormal(dx, dy, mad(texel.yz, 2.0f, -1.0f), f16tof32(packed.y));
    return true;
}

void applyLayer(uint2 pixel, uint rootBase, uint shifts, float strength, float wet, float coverage)
{
    uint frameBias = (shifts & 3u) << 2;
    float4 source = normalSource[pixel];
    float3 n = unpackNormal(source.yzw);
    uint surface = asuint(surfaceMap.Load(int3(pixel, 0)).y);
    uint type = surface & 7u;
    float gloss = 0.0f;

    [branch]
    if (type != 2u)
    {
        float4 color = colorTarget[pixel];
        uint alpha = uint(255.0f * color.w);
        uint code = alpha & 31u;
        bool layered = isAny(LAYERED, code);

        // x, y: height range, z: height gain and darkening, w: darkening ramp
        uint4 params = T128.Load4(432u + frameBias);
        float2 range = asfloat(params.xy);
        float rise = 1.0f - saturate(-0.04f * inverseRange(0.04f * f16tof32(params.z) - 0.04f));
        float blend = rise * saturate(((1.0f - source.x) - range.y) * inverseRange(range.x - range.y));
        blend = layered ? 1.0f : (isAny(UNBLENDED, code) ? 0.0f : blend);

        [branch]
        if ((surface & 3u) == 1u)
        {
            float curve = mad(mad(coverage, 0.07f, 0.06f), coverage, 0.27f) * coverage;
            float wetCurve = mad(mad(wet, 0.07f, 0.06f), wet, 0.27f) * wet;
            float t = saturate(1.428571f * coverage);
            float steep = mad(mad(t, 0.36f, -0.9f), t, 1.5f) * t;
            if (code == 6u) gloss = strength * coverage;
            else if (isAny(UNGLOSSED, code)) gloss = 0.0f;
            else if (isAny(CURVED, code)) gloss = steep * strength;
            else if (layered) gloss = strength * wetCurve;
            else [branch] if (strength > 0) gloss = strength * glossAlpha(curve, blend, frameBias);
        }
        else
        {
            bool project = false;
            [branch]
            if (type - 3u >= 2u && (surface & 72u) == 0u)
                project = blend < f16tof32(T128.Load(476u + frameBias) >> 16);

            [branch]
            if (project)
            {
                if (projectDetail(pixel, rootBase, shifts & 12u, frameBias, coverage, n)) gloss = 0.5f;
            }
            else
            {
                // Where the layer leaves the colour alone, a store would only
                // return the bytes that were loaded.
                [branch]
                if (!isAny(UNDARKENED, code))
                {
                    float2 dark = T128.Load<float2>(416u + frameBias);
                    float dense = f16tof32(params.z >> 16);
                    float3 rgb = float3(linearChannel(color.x), linearChannel(color.y), linearChannel(color.z));
                    float gain = mad(mad(luminance(rgb), dark.x - dark.y, dark.y - dense), blend, dense - 1.0f);
                    rgb *= mad(ramp(wet, params.w), gain, 1.0f);
                    colorTarget[pixel] = float4(srgbChannel(rgb.x), srgbChannel(rgb.y), srgbChannel(rgb.z),
                                                0.003921569f * float(alpha & 255u));
                }
                if (layered) gloss = strength * wet;
                else [branch] if (strength > 0) gloss = strength * glossAlpha(wet, blend, frameBias);
            }
        }
    }
    normalTarget[pixel] = float4(packNormal(n), 1.0f - gloss);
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
    if (((userData[base + 2u].z >> bit) & 1u) == 0u) discard;
    uint shifts = userData[base + 3u].x;
#else
    uint base = userData[2].z;
    uint shifts = userData[base + 2u].w;
#endif

    // The amount of the layer is the same for the whole draw. The distance
    // fade is multiplied by max(min(max(-h, 0), h), 0), which is 0 for every
    // h, so all that is left of it is whether its range has a reciprocal.
    uint frameBias = (shifts & 3u) << 2;
    float base0 = f16tof32(T128.Load(376u + frameBias));
    float strength = 0.50392157f - f16tof32(T128.Load(504u + frameBias) >> 16);
    float fade = 1.0f / (0.5f * T130.Load<float>(304u + ((shifts >> 2) & 12u)));
    float coverage = saturate(-0.02f * inverseRange(strength - 0.02f));
    float wet = saturate(coverage * (isfinite(fade) ? (1.0f - base0) + base0 : base0));

    // Nothing of the layer reads or writes the mask. In front of the branch its
    // read is under way together with the numbers above, not after the layer.
    float4 mask = maskTarget[pixel];
    maskTarget[pixel] = float4(mask.x, 0.0f, mask.zw);

    [branch]
    if (wet > 0.02f) applyLayer(pixel, base, shifts, strength, wet, coverage);
}
