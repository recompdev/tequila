// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -WX -I native/crates/tequila-pc/shaders/pt -Fo pt_ao_apply.dxil native/crates/tequila-pc/shaders/pt/pt_ao_apply.hlsl
#ifndef PT_AO_QUADS
#define PT_AO_QUADS 1
#endif

#define STANDALONE_OCCLUSION
#include "pt_common.hlsli"

ByteAddressBuffer   ao_ext     : register(t2, space1);
Texture2D<float4>   in_stock   : register(t2);
Texture2D<float2>   in_half_ao : register(t3);
RWTexture2D<float4> gi_out     : register(u0);

#define PT_AO_APPLY_ROOT \
    "CBV(b0), SRV(t2, space=1, flags=DATA_VOLATILE), " \
    "DescriptorTable(SRV(t0, " VIEW_FLAGS ")), " \
    "DescriptorTable(SRV(t1, " VIEW_FLAGS ")), " \
    "DescriptorTable(SRV(t2, " VIEW_FLAGS ")), " \
    "DescriptorTable(SRV(t3, " VIEW_FLAGS ")), " \
    "DescriptorTable(UAV(u0, " VIEW_FLAGS "))"

#if PT_AO_QUADS
struct AoTap {
    float2 ao;
    float3 n;
};

AoTap ReadTap(int2 at, uint2 trace_size, uint2 offset) {
    AoTap t;
    int2 bound = clamp(at, 0, int2(trace_size) - 1);
    uint2 p = min(uint2(bound) * 2u + offset, size - 1u);
    t.ao = in_half_ao.Load(int3(bound, 0));
    t.n = DecodeTitleNormal(in_normal.Load(int3(p, 0)).yzw);
    // The zero normal gives zero weight to invalid or out-of-frame taps.
    if (any(at != bound) || !(t.ao.y > 0.0) || !all(isfinite(t.ao))) t = (AoTap)0;
    return t;
}

AoTap ShareTap(AoTap tap, uint lane) {
    AoTap value;
    value.ao = QuadReadLaneAt(tap.ao, lane);
    value.n = QuadReadLaneAt(tap.n, lane);
    return value;
}
#endif

[RootSignature(PT_AO_APPLY_ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 px = id.xy;
#if PT_AO_QUADS
    // Skip overrides before the quad reads. With zero strength or a
    // stock override the result is independent of the depth buffer.
    [branch] if (gi_override != 0u || !(gi_strength > 0.0)) {
        if (any(px >= size)) return;
        float4 original = in_stock.Load(int3(px, 0));
        [branch] if (gi_override == OVERRIDE_ZERO) {
            if (!LeftOfDivider(px) && !IsSky(DepthAt(int2(px)))) original.rgb = 0.0;
        }
        gi_out[px] = original;
        return;
    }
    float4 stock = in_stock.Load(int3(px, 0));
    float depth = DepthAt(int2(px));
    bool surface = all(px < size) && !IsSky(depth) && !LeftOfDivider(px);
    if (!WaveActiveAnyTrue(surface)) {
        if (all(px < size)) gi_out[px] = stock;
        return;
    }
    float z = LinearZ(depth);
    bool valid = surface && isfinite(z) && z > 0.0;
#else
    if (any(px >= size)) return;
    float4 stock = in_stock.Load(int3(px, 0));
    float depth = DepthAt(int2(px));
    if (IsSky(depth) || LeftOfDivider(px)) {
        gi_out[px] = stock;
        return;
    }
    if (gi_override == OVERRIDE_ZERO) {
        gi_out[px] = float4(0.0, 0.0, 0.0, stock.a);
        return;
    }
    if (gi_override != 0u || !(gi_strength > 0.0)) {
        gi_out[px] = stock;
        return;
    }
    float z = LinearZ(depth);
    if (!isfinite(z) || !(z > 0.0)) {
        gi_out[px] = stock;
        return;
    }
#endif
    float3 P = Position(int2(px), z);
    float3 N = DecodeTitleNormal(in_normal.Load(int3(px, 0)).yzw);
    uint2 trace_size = ao_ext.Load2(8u);
    uint2 block_offset = ao_ext.Load2(16u);
    int2 center_b = int2(px >> 1u);
#if PT_AO_QUADS
    // Every 2x2 quad filters the same 3x3 set. Its four lanes read two
    // taps each and share them. Keep the padding lanes through the last
    // quad read, including at the right and bottom of odd-sized views.
    int lane = int((px.x & 1u) | ((px.y & 1u) << 1u));
    AoTap first = ReadTap(center_b + int2(lane % 3, lane / 3) - 1, trace_size, block_offset);
    AoTap second = ReadTap(center_b + int2((lane + 4) % 3, (lane + 4) / 3) - 1, trace_size, block_offset);
    AoTap last = ReadTap(center_b + 1, trace_size, block_offset);
#endif
    float plane_limit = max(0.025, 0.015 * z);
    float occ_sum = 0.0;
    float w_sum = 0.0;
    [unroll]
    for (int dy = -1; dy <= 1; ++dy) {
        [unroll]
        for (int dx = -1; dx <= 1; ++dx) {
            int2 tap_b = center_b + int2(dx, dy);
#if PT_AO_QUADS
            int k = 4 + dy * 3 + dx;
            AoTap t;
            if (k < 4) t = ShareTap(first, k);
            else if (k < 8) t = ShareTap(second, k - 4);
            else t = last;
            float tap_z = t.ao.y;
            float tap_occ = t.ao.x;
#else
            if (any(tap_b < 0) || any(tap_b >= int2(trace_size))) continue;
            float2 tap = in_half_ao.Load(int3(tap_b, 0));
            float tap_occ = tap.x;
            float tap_z = tap.y;
            if (!(tap_z > 0.0) || !isfinite(tap_z) || !isfinite(tap_occ)) continue;
#endif
            uint2 tap_px = min(uint2(tap_b) * 2u + block_offset, size - 1u);
            float3 tap_P = Position(int2(tap_px), tap_z);
            float plane_dist = abs(dot(tap_P - P, N));
#if PT_AO_QUADS
            float3 tap_N = t.n;
#else
            if (!(plane_dist <= plane_limit)) continue;
            float3 tap_N = DecodeTitleNormal(in_normal.Load(int3(tap_px, 0)).yzw);
#endif
            float w_norm = saturate((dot(N, tap_N) - 0.8) * 5.0);
            float2 dpx = abs(float2(px) - float2(tap_px));
            float w_tent = max(0.0, 1.0 - dpx.x * 0.25) * max(0.0, 1.0 - dpx.y * 0.25);
            float w = w_tent * w_norm;
#if PT_AO_QUADS
            if (plane_dist <= plane_limit && w > 0.0) {
#else
            if (w > 0.0) {
#endif
                occ_sum += tap_occ * w;
                w_sum += w;
            }
        }
    }
#if PT_AO_QUADS
    if (any(px >= size)) return;
    if (!valid || !(w_sum > 0.0)) {
#else
    if (!(w_sum > 0.0)) {
#endif
        gi_out[px] = stock;
        return;
    }
    float occlusion = saturate(occ_sum / w_sum);
    gi_out[px] = float4(stock.rgb * (1.0 - gi_strength * occlusion), stock.a);
}
