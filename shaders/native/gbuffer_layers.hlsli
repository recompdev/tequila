// What the layered G-buffer programs share beyond gbuffer_words.hlsli. The source
// that includes this declares `material`, the draw's rows of constants.
#include "gbuffer_words.hlsli"

// The title takes the size of an endless reciprocal and never its sign.
float unsignedInf(float r)
{
    uint word = asuint(r);
    return asfloat(isinf(r) ? 0x7fffffffu & word : word);
}

float belowOne(float x)
{
    return x >= 1.0f ? 0.99999994f : x;
}

// Turned by an angle in degrees, where the material has one.
float2 turned(float2 uv, uint degrees)
{
    [branch] if (degrees == 0u)
        return uv;
    float angle = asfloat(degrees);
    float turns = mad(0.0027777776f, angle, -trunc(0.0027777776f * angle));
    float radians = (turns - round(turns)) * 6.2831855f;
    float sn = sin(radians), cs = cos(radians);
    return float2(mad(cs, uv.x, -(sn * uv.y)), mad(cs, uv.y, sn * uv.x));
}

// The detail's layer: the material's own, or six bits of its table by the mask.
float detailLayer(uint fixedLayer, float code, uint table)
{
    [branch] if (asfloat(fixedLayer) >= 0.0f)
        return round(trunc(asfloat(fixedLayer)));
    uint3 pair = (asuint(material[table].xyz) >> (uint(code) << 1u)) & 3u;
    return float((pair.y << 2u | pair.x) | pair.z << 4u);
}

// The slopes of a value over the quad, lane 1 and lane 2 against lane 0. Some of
// the layers stand in branches that not all of a quad takes. The title reads the
// other lanes there, and ddx_coarse and ddy_coarse give something else.
struct Slopes {
    float2 dx, dy;
};

Slopes quadSlopes(float2 uv)
{
    float2 corner = float2(QuadReadLaneAt(uv.x, 0u), QuadReadLaneAt(uv.y, 0u));
    Slopes s;
    s.dx = float2(QuadReadLaneAt(uv.x, 1u), QuadReadLaneAt(uv.y, 1u)) - corner;
    s.dy = float2(QuadReadLaneAt(uv.x, 2u), QuadReadLaneAt(uv.y, 2u)) - corner;
    return s;
}

// Two taps of the detail, moved apart by a noise. The driver takes the second
// tap's sum off at once in some of the title's programs and one by one in others;
// `summed` says which. The two orders differ in the last bit.
float3 layerDetail(Texture2DArray<float4> detailMap, SamplerState detailSampler,
                   Texture2DArray<float4> noiseMap, SamplerState noiseSampler,
                   float2 uv, float slice, float jitter, const bool summed)
{
    [branch] if (jitter == 0.0f)
        return detailMap.Sample(detailSampler, float3(uv, slice)).xyz;

    Slopes s = quadSlopes(uv);
    float phase = 8.0f * noiseMap.SampleLevel(noiseSampler, float3(0.02f * uv, 0.0f), 0.0f).x;
    float cell = floor(phase);
    float3 a = detailMap.SampleGrad(detailSampler, float3(detailOffset(cell) + uv, slice), s.dx, s.dy).xyz;
    float3 b = detailMap.SampleGrad(detailSampler, float3(detailOffset(1.0f + cell) + uv, slice), s.dx, s.dy).xyz;
    float difference = summed ? ((a.x + a.z) + a.y) - ((b.z + b.x) + b.y) : ((((a.x + a.z) + a.y) - b.z) - b.x) - b.y;
    return mad(b - a, saturate(mad(-0.1f, difference, belowOne(frac(phase)))), a);
}

// The scale between two distances, bent by the curve's strength and middle.
float distanceScale(float distance, float4 range, float2 curve)
{
    float along = distance - range.z;
    float x = saturate(mul0(along, unsignedInf(1.0f / (range.w - range.z))));
    float k = 1.0f - sqrt(abs(curve.x));
    [branch] if (curve.x > 0.0f)
        k = 1.0f / k;
    float bend = (curve.y - x) * k;
    float low = curve.y * x;
    float bent = curve.y > x ? mul0(low, 1.0f / (bend + x))
                             : mad((1.0f - curve.y) * (-1.0f + x), 1.0f / (1.000001f - (bend + x)), 1.0f);
    return mad(range.y - range.x, saturate(bent), range.x);
}
