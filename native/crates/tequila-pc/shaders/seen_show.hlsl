// Max Ray Tracing: the steady picture (seen_keep.hlsl) for the engine's program that takes the light of what is on the screen from the last frame's
// picture, in the place of the engine's own of half its size (src/render/raw_seen.rs).
//
// The engine looks a place up where this frame draws it, moved by a part of a pixel. So the picture is moved as much, and it finds the place itself.
//
//   dxc -T cs_6_0 -E main -Fo seen_show.dxil seen_show.hlsl
cbuffer Set : register(b0) {
    uint2 extent;
    float2 jitter;
};
Texture2D<float4> steady : register(t0);
ByteAddressBuffer scales : register(t1);
RWTexture2D<float4> shown : register(u0);
SamplerState smooth : register(s0);

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) return;
    float2 size = float2(extent), at = id.xy + 0.5 - jitter;
    float2 mid = floor(at - 0.5) + 0.5, f = at - mid;
    float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2, p0 = (mid - 1.0) / size, p3 = (mid + 2.0) / size, p12 = (mid + w2 / w12) / size;
    float3 c = steady.SampleLevel(smooth, p12, 0).rgb * (w12.x * w12.y);
    c += steady.SampleLevel(smooth, float2(p12.x, p0.y), 0).rgb * (w12.x * w0.y);
    c += steady.SampleLevel(smooth, float2(p0.x, p12.y), 0).rgb * (w0.x * w12.y);
    c += steady.SampleLevel(smooth, float2(p3.x, p12.y), 0).rgb * (w3.x * w12.y);
    c += steady.SampleLevel(smooth, float2(p12.x, p3.y), 0).rgb * (w12.x * w3.y);
    c /= w12.x * w12.y + w12.x * w0.y + w0.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    // (No darker or brighter seams beside lamps than what is there.)
    int2 lo = int2(mid - 0.5), edge = int2(extent) - 1;
    float3 least = 65504.0, most = 0.0;
    for (int i = 0; i < 4; i++) {
        float3 t = steady[clamp(lo + int2(i & 1, i >> 1), 0, edge)].rgb;
        least = min(least, t);
        most = max(most, t);
    }
    // As the engine's own is scaled (e6d8226a6870f577).
    float2 scale = asfloat(scales.Load2(0u));
    shown[id.xy] = float4(clamp(clamp(c, least, most) * scale.x * scale.y, 0.0, 65024.0), 1.0);
}
