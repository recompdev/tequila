// 0c028454b58543f0, compute: clear dispatch records, merge depth and build the 16x16 tile flags.
// BINDS: 92a48d1eeb3d5a39
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 0c028454b58543f0.compute.dxil shaders/native/0c028454b58543f0.compute.hlsl
cbuffer Roots : register(b0, space0) { uint4 c[2]; }
cbuffer Volumes : register(b128, space1) { uint4 volumes[4096]; }
cbuffer Features : register(b129, space1) { uint4 features[4096]; }
cbuffer Camera : register(b130, space1) { float4 camera[4096]; }
cbuffer Layout : register(b131, space1) { uint4 layout[4096]; }
ByteAddressBuffer frame : register(t128, space1);
ByteAddressBuffer view : register(t129, space1);
ByteAddressBuffer flags : register(t0, space2);
Texture2D<float4> depth : register(t1, space2);
Texture2D<uint4> excluded : register(t2, space2);
Texture2D<float4> candidate : register(t3, space2);
RWByteAddressBuffer blocks : register(u0, space2);
RWByteAddressBuffer counters : register(u1, space2);
RWByteAddressBuffer dispatches : register(u2, space2);
RWBuffer<float4> tiles : register(u3, space2);
RWTexture2D<float4> clear0 : register(u4, space2);
RWTexture2D<float4> clear1 : register(u5, space2);
RWTexture2D<float4> merged : register(u6, space2);

float edge(uint i, float3 p, bool useZ) {
    const float3 scale = asfloat(volumes[9 + i].xyz);
    const float3 bias = asfloat(volumes[13 + i].xyz);
    const float2 d = abs(mad(scale.xy, p.xy, bias.xy));
    float e = max(d.x, d.y);
    if (useZ) {
        const float z = abs(mad(scale.z, p.z, bias.z - 0.5f));
        e = max(5.00000048f * max(0.0f, z - 0.4f), e);
    }
    return e;
}

float fadeAt(uint2 p, float z, uint vs) {
    const float4 a = asfloat(view.Load4(vs + 8));
    const float4 b = asfloat(view.Load4(vs + 24));
    const float3 d = asfloat(view.Load3(vs + 40));
    const float2 invSize = asfloat(view.Load2(vs + 76));
    const float x = mad(float(p.x) * 2, invSize.x, -1);
    const float y = mad(mad(float(p.y), -2, -0.0f), invSize.y, 1);
    const float3 ray = mad(float3(a.z, b.y, d.x), x,
        mad(float3(a.w, b.z, d.y), y, float3(b.x, b.w, d.z)));
    precise float r = 1.0f / ((a.y + 1.0f) - z);
    precise float t = select(a.x == 0, 0.0f, a.x * r);
    const float3 world = mad(t, ray, camera[11].xyz);
    const float3 pos = mad(asfloat(volumes[2].xyz), world.z,
        mad(asfloat(volumes[1].xyz), world.y, asfloat(volumes[0].xyz) * world.x));
    const bool useZ = volumes[28].y != 0;
    const float first = min(edge(0, pos, useZ), edge(1, pos, useZ));
    float e = min(1.0f, min(first, edge(2, pos, useZ)));
    if (int(asfloat(volumes[8].w)) != 3) e = min(e, edge(3, pos, useZ));
    return saturate(mad(e, 16.6666679f, -6.0f));
}

float threshold(uint2 p, uint fs) {
    // Nonnegative uint inputs: the signed fraction's negative arm is unreachable.
    const float2 v = float2(frame.Load2(fs + 1532) + p) * 0.333333343f;
    const float2 f = min(frac(v), asfloat(0x3f7fffffu));
    const uint index = frame.Load(fs + 1520) + uint(int(mad(9.0f, f.y, 3.0f * f.x)));
    // 954437177 * 9 == 2^33 + 1. The original high product >> 1 is
    // floor(index / 9) throughout uint32 (error < 1/18 before truncation).
    const uint n = index % 9;
    return n == 0 ? 0.9f : float((0x18476352u >> ((n * 4 + 28) & 28)) & 15) * 0.1f;
}

groupshared uint tileFlags, tileMax;

[WaveSize(32)]
[numthreads(256, 1, 1)]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID) {
    const uint2 local = uint2(tid & 15, tid >> 4), p = (group.xy << 4) + local;
    const uint shifts = c[1].z, fs = (shifts & 3) << 2, vs = shifts & 12;
    const uint3 info = layout[0].xyz;
    const uint index = p.x + p.y * (info.z << 4);
    // The barrier for these stands right before the atomics. The wait overlaps the reads.
    if (tid == 0) { tileFlags = 0; tileMax = 0; }

    if (index < 25) {
        dispatches.Store3((index << 5) + ((shifts >> 22) & 12), uint3(0, 1, 1));
        counters.Store2((index << 3) + ((shifts >> 24) & 12), uint2(0, 0));
    }
    if (index < ((info.y + 1023u) >> 10)) {
        // index < 2^22, hence all 25 dwords including the view shift are
        // below the translated raw-address clamp. No padding between records.
        const uint at = index * 100 + ((shifts >> 26) & 12);
        [unroll] for (uint i = 0; i < 6; ++i) blocks.Store4(at + 16 * i, uint4(0, 0, 0, 0));
        blocks.Store(at + 96, 0);
    }

    // The candidate goes out with the depth. Behind the flags it would wait on its own.
    const bool merging = (features[14].y & 1) != 0;
    float value = depth[p].x;
    float z = 0;
    [branch] if (merging) z = candidate[p].x;
    clear0[p] = 0;
    clear1[p] = asfloat((info.x & 65536) != 0 ? 255u : 0u);
    uint vote = 0;
    if (frame.Load(fs + 1324) != 0x3f800000u) {
        const uint bit = p.x + p.y * uint(asfloat(view.Load(vs + 68)));
        const uint word = flags.Load(((bit >> 5) << 2) + ((shifts >> 28) & 12));
        vote = (word >> (bit & 31)) & 1;
    }

    float accepted = 0;
    if (merging) {
        if (z != 0 && z > value) {
            const uint2 last = frame.Load2(fs + 900) - 1;
            if ((excluded[min(uint2(p.x, p.y >> 4), last)].x & (1u << local.y)) == 0) {
                // With fading off the comparison is 1 >= a digit in [0, 0.9].
                if (volumes[8].z == 0 || fadeAt(p, z, vs) >= threshold(p, fs)) {
                    value = z;
                    accepted = z;
                    vote |= 2;
                }
            }
        }
    }

    merged[p] = value;

    // Only the OR and max(0, accepted depths) survive the four wave-pair
    // reductions. Accepted depths passed an ordered comparison, so after
    // clamping to zero their bit patterns have unsigned numerical order.
    const uint waveFlags = WaveActiveBitOr(vote);
    const float waveMax = max(0.0f, WaveActiveMax(accepted));
    GroupMemoryBarrierWithGroupSync();
    if (WaveIsFirstLane()) {
        InterlockedOr(tileFlags, waveFlags);
        if ((waveFlags & 2) != 0) InterlockedMax(tileMax, asuint(waveMax));
    }
    // Only the shared words are read back. No UAV is, so none has to be waited for.
    GroupMemoryBarrierWithGroupSync();
    if (tid == 0) {
        const uint at = group.x + info.z * group.y + (info.y << 1);
        const uint quantized = uint(ceil(65535.0f * asfloat(tileMax)));
        tiles[min(at, 134217727u)] = asfloat((tileFlags << 16) | (quantized & 65535));
    }
}
