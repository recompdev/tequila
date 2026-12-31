// e535cfd7baac93b8, compute: dilate a mask and update the reprojected history.
// BINDS: fb593a8f3ae485e7
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo e535cfd7baac93b8.compute.dxil shaders/native/e535cfd7baac93b8.compute.hlsl
cbuffer Params : register(b128, space1) { float4 k[4096]; }
SamplerState nearest : register(s0, space0);
SamplerState flagsSampler : register(s1, space0);
Texture2D<float4> mask : register(t0, space2);
Texture2D<float4> flags : register(t1, space2);
Texture2D<float4> motion : register(t2, space2);
Texture2D<float4> coverage : register(t3, space2);
Texture2D<float4> history : register(t4, space2);
RWTexture2D<float4> masksOut : register(u0, space2);
RWTexture2D<float4> historyOut : register(u1, space2);

// Count bits 5 and 6 in separate four-bit fields. The weights in quarters total 14.
uint counters(float a) {
    const uint b = (uint)(255 * a);
    return (b & 32) | ((b & 64) << 3);
}

// One writer per word: the mask rounded through half once, before the nine readers, and above it the counters of the flags.
// The pixels of a group share both, so nobody gathers the flags of its neighbours again.
groupshared uint tile[100];
groupshared uint apart;
void stage(uint i, uint2 origin, int2 last) {
    const uint y = (i * 103) >> 10; // floor(i / 10) for 0..99
    const int2 p = (int2)(origin + uint2(i - 10 * y, y)) - 1;
    // Outside the picture a load of the mask is zero, while the sampler of the flags stops at the edge.
    tile[i] = f32tof16(mask.Load(int3(p, 0)).x) | counters(flags.Load(int3(clamp(p, 0, last), 0)).w) << 16;
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID) {
    const uint2 origin = group.xy * 8, local = uint2(tid & 7, tid >> 3);
    const uint2 p = origin + local;
    const float2 stepUV = k[0].zw, uv = stepUV * ((float2)p + 0.5);
    // Asking for the size is slow, so one thread does. The staged flags are those the sampler finds as long as a step is a texel.
    const int2 last = (int2)round(rcp(stepUV)) - 1;
    if (tid == 0) {
        uint2 size;
        flags.GetDimensions(size.x, size.y);
        apart = !all(abs(stepUV * (float2)size - 1) * (float2)size < 0.25);
    }
    stage(tid, origin, last);
    if (tid < 36) stage(tid + 64, origin, last);

    const float2 v = motion.Load(int3(p, 0)).xy;
    const float4 c = coverage.GatherRed(nearest, uv);
    const float2 prev = mad(stepUV * v, any(abs(v) > 0.01) ? 1.0 : 0.0, uv);
    const float h = history.SampleLevel(nearest, prev, 0).x + 0.333333343;

    GroupMemoryBarrierWithGroupSync();
    const uint i = local.x + 10 * local.y;
    const uint3 t0 = uint3(tile[i], tile[i + 1], tile[i + 2]);
    const uint3 t1 = uint3(tile[i + 10], tile[i + 11], tile[i + 12]);
    const uint3 t2 = uint3(tile[i + 20], tile[i + 21], tile[i + 22]);
    const float3 n = max(max(f16tof32(t0), f16tof32(t1)), f16tof32(t2));
    const float m = max(-3.40282347e+38, max(max(n.x, n.y), n.z));
    const float cover = max(max(max(c.x, c.y), c.z), c.w);
    const float keep = 1 - m, value = h * keep;
    const float delta = mad(-h, keep, min(k[10].w, value));
    historyOut[p] = mad(delta, cover, value);

    // The nine without the corners at the upper right and the lower left, which the title's two gathers leave out.
    uint sum = 4 * (t1.y >> 16) + 2 * ((t0.y >> 16) + (t1.x >> 16) + (t1.z >> 16) + (t2.y >> 16)) + (t0.x >> 16) + (t2.z >> 16);
    [branch] if (apart) {
        const float4 a = flags.GatherAlpha(flagsSampler, mad(-0.5, stepUV, uv));
        const float3 b = flags.GatherAlpha(flagsSampler, mad(stepUV, 0.5, uv)).xyz;
        const uint sides = counters(a.x) + counters(a.z) + counters(b.x) + counters(b.z);
        sum = 4 * counters(a.y) + 2 * sides + counters(b.y) + counters(a.w);
    }
    const uint enabled = asuint(k[5].w);
    const float2 weights = float2((sum >> 5) & 15, sum >> 9) * 0.0714285746;
    masksOut[p] = float4((enabled & 1) ? weights.x : 0, m, cover, (enabled & 2) ? weights.y : 0);
}
