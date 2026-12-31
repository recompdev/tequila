// Max Ray Tracing (Beer RR): what water and glass mirror, raw, where the engine keeps its smoothed picture of it (src/render/raw.rs).
// From Tequila's crates/larp-gpu/src/rrraw/layers.rs (GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -Fo raw_layers.dxil raw_layers.hlsl
uint pack_title_rgb9e5(float3 color) {
    color = float3(color.r > 0.0 ? min(color.r, 65408.0) : 0.0,
                   color.g > 0.0 ? min(color.g, 65408.0) : 0.0,
                   color.b > 0.0 ? min(color.b, 65408.0) : 0.0);
    float peak = max(asfloat(0x37800000u), max(color.r, max(color.g, color.b)));
    uint bias_bits = (asuint(peak) + 0x07804000u) & 0x7f800000u;
    precise float3 mantissa = color + asfloat(bias_bits);
    uint3 m = asuint(mantissa) & 511u;
    uint exponent = (bias_bits << 4u) + 0x10000000u;
    return m.r | (m.g << 9u) | (m.b << 18u) | exponent;
}

cbuffer Set : register(b0) {
    uint2 extent;
    /// The engine writes two targets, and not one.
    uint two;
    /// Bit 0: the card counted the groups of the engine's dispatch: with none it wrote nothing, and there is nothing to do.
    /// Bit 1: the water layer, where a pixel filled from history (bit 29) keeps the engine's own result.
    uint flags;
};
Texture2D<float4> samples : register(t0);
Texture2D<uint> owners : register(t1);
ByteAddressBuffer engine_groups : register(t2);
RWTexture2D<uint> lit : register(u0);
RWTexture2D<uint> second_lit : register(u1);

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    bool counted = (flags & 1u) != 0u;
    bool water = (flags & 2u) != 0u;
    if (counted && any(engine_groups.Load3(0u) == 0u)) return;
    if (any(id.xy >= extent)) return;

    uint word = owners[id.xy];
    bool filled = (word & (1u << 29u)) != 0u;
    if (word == 0xffffffffu || (filled && water)) return;

    float3 color = samples[id.xy].rgb;
    // Only infinities and NaN are dropped: a daytime sky is brighter than 48 and has to stay lit.
    if (!(all(color > -65000.0) && all(color <= 65504.0))) color = 0.0;
    uint packed = pack_title_rgb9e5(color);
    lit[id.xy] = packed;
    if (two != 0u) second_lit[id.xy] = packed;
}
