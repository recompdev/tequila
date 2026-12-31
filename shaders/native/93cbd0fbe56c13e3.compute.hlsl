// 93cbd0fbe56c13e3, compute: luminance-weighted downsample, 14x14 outputs plus a one-texel border.
// BINDS: 9abbfed6490d9af0
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 93cbd0fbe56c13e3.compute.dxil shaders/native/93cbd0fbe56c13e3.compute.hlsl
cbuffer Roots : register(b0, space0) { uint4 c[2]; }
cbuffer Params : register(b128, space1) { float4 k[4096]; }
ByteAddressBuffer exposure : register(t128, space1);
Texture2D<float4> source : register(t0, space2);
SamplerState linearSampler : register(s0, space0);
RWTexture2D<float4> result : register(u0, space2);

// Colour and weight of a sample lie side by side, so the driver can bring all four with one load. With the
// source in the card's cache an RTX 4080 takes 11 to 12% less time than for a plane each.
// Not inside a struct: DXC takes the arrays apart into planes again there.
groupshared float4 centers[256], corners[256];

// HDR samples and reciprocals can be nonfinite. Both zeros suppress the product.
float3 scaled(float3 rgb, float factor) {
    return select(or(rgb == 0, factor == 0), 0.0, rgb * factor);
}

float4 weighted(float2 uv, float scale) {
    const float3 rgb = source.SampleLevel(linearSampler, uv, 0).rgb;
    precise float3 v = scaled(rgb, scale);
    const float luma = mad(0.0721, v.b, mad(0.2125, v.r, 0.7154 * v.g));
    const float w = rcp(mad(k[1].w, luma, 1.0));
    return float4(scaled(rgb, w), w);
}

// Keep (a+b)+c together without propagating precise into the luma FMads.
float4 squareSum(float4 a, float4 b, float4 c0, float4 d) {
    return mad(-1, -c0, a + b) + d;
}

[numthreads(16, 16, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID, uint i : SV_GroupIndex) {
    const int2 p = int2(group.xy * 14 + local.xy) - 1;
    const float scale = asfloat(exposure.Load((c[1].z & 3) << 2));
    // Integer + 1/2 cannot be zero. At a corner the zero coordinate still needs its guard.
    const float2 uv = k[1].xy * ((float2)p + 0.5);
    const float2 edge = select(p == 0, 0.0, k[1].xy * (float2)p);
    const float4 m = weighted(uv, scale), corner = weighted(edge, scale);
    centers[i] = m;
    corners[i] = corner;
    GroupMemoryBarrierWithGroupSync();
    if (any(local.xy - 1u >= 14u)) return;

    const float4 nw = squareSum(centers[i-17], m, centers[i-16], centers[i-1]);
    const float4 ne = squareSum(centers[i-16], m, centers[i-15], centers[i+1]);
    const float4 sw = squareSum(centers[i-1], m, centers[i+15], centers[i+16]);
    const float4 se = squareSum(centers[i+1], m, centers[i+16], centers[i+17]);
    const float4 mid = squareSum(corners[i+16], corner, corners[i+1], corners[i+17]);

    float3 sum = scaled(nw.rgb, rcp(nw.w));
    sum = mad(ne.rgb, rcp(ne.w), sum);
    sum = mad(sw.rgb, rcp(sw.w), sum);
    sum = mad(se.rgb, rcp(se.w), sum);
    const float3 color = mad(0.125, sum, mad(0.5, scaled(mid.rgb, rcp(mid.w)), -0.0));
    const float3 valid = all(isfinite(color)) ? clamp(color, 0, 65535) : 0;
    result[p] = float4(select(valid == 0, 0.0, k[0].rgb * valid), k[0].a);
}
