// 291822a279c07067, compute: depth of field, blur radius range and mask for each 8 x 8 tile.
// BINDS: 5379b7b3fb0f5842
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 291822a279c07067.compute.dxil shaders/native/291822a279c07067.compute.hlsl
cbuffer UserData : register(b0) { uint4 ud[2]; }
cbuffer Camera : register(b128, space1) { float4 cam[4096]; }
cbuffer View : register(b129, space1) { float4 view[4096]; }
ByteAddressBuffer lensData : register(t128, space1);
Texture2D<float4> mask : register(t0, space2);
Texture2D<float4> layers : register(t1, space2);
Texture2D<float4> depth : register(t2, space2);
SamplerState pointClamp : register(s0);
SamplerState bilinear : register(s1);
RWTexture2D<float4> tiles : register(u0, space2);

float largest(float4 v) { return max(max(max(v.x, v.y), v.z), v.w); }
float smallest(float4 v) { return min(min(min(v.x, v.y), v.z), v.w); }

// A zero numerator contributes zero even with an infinite reciprocal.
float ratio(float a, float b)
{
    precise float value = a * rcp(b);
    return select(a == 0, 0.0f, value);
}

float radius(float z, float3 lens)
{
    const bool manual = asuint(cam[14].z) != 0;
    const float2 weights = cam[9].xy;
    const float4 bounds = cam[5];
    float r = 0;
    if (!manual) {
        const float delta = mad(1000.0f, z, -lens.z);
        precise float aperture = lens.y * cam[10].z;
        precise float blur = aperture * ratio(delta, 1000.0f * z) * ratio(lens.x, lens.z - lens.x);
        precise float screen = cam[13].w * clamp(blur, -1.0f, 1.0f) * 0.5f * cam[11].y;
        r = screen;
    }
    if (manual || !all(weights <= 0)) {
        if (bounds.y > z) {
            const float t = saturate(ratio(z - bounds.x, bounds.y - bounds.x));
            const float nearBlur = weights.x * mad(t * t, mad(-2.0f, t, 3.0f), -1.0f);
            r = manual ? nearBlur : min(r, nearBlur);
        } else if (bounds.z < z) {
            const float t = saturate(ratio(z - bounds.z, bounds.w - bounds.z));
            precise float farBlur = weights.y * (t * t) * mad(-2.0f, t, 3.0f);
            r = manual ? farBlur : max(r, farBlur);
        }
    }
    return abs(clamp(r, -23.0f, 23.0f));
}

groupshared float3 other;

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint i : SV_GroupIndex)
{
    const float2 uv = float2(group.xy * 8 + uint2(i & 7, i >> 3)) * view[1].xy;
    const float4 raw = depth.GatherRed(pointClamp, uv);
    const float4 layer = layers.SampleLevel(bilinear, uv, 0);
    const float4 local = mask.GatherRed(pointClamp, uv);
    const float3 lens = asfloat(lensData.Load3(4 + (ud[1].z & 3) * 4));
    precise float4 d = cam[0].w + (1.0f - raw);
    precise float4 z = select(cam[0].z == 0, 0.0f, cam[0].z * rcp(d));
    // Keep the two ordered comparisons. They differ when the lens data contains a NaN.
    const float a = lens.x >= lens.z ? 0 : radius(smallest(z), lens);
    const float b = lens.x < lens.z ? radius(largest(z), lens) : 0;
    const float3 result = float3(WaveActiveMax(max(a, b)),
        WaveActiveMax(max(largest(local), largest(layer))), WaveActiveMin(min(a, b)));

    // Form 0 passes each scalar separately through the same LDS word. Publish the three
    // extrema of the wave without thread zero together, then merge with one barrier.
    const bool first = WaveActiveAnyTrue(i == 0);
    if (!first && WaveIsFirstLane())
        other = result;
    GroupMemoryBarrierWithGroupSync();
    if (i == 0)
        tiles[group.xy] = float4(max(other.xy, result.xy), min(other.z, result.z), 0);
}
