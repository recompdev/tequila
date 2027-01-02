// Max Ray Tracing (Beer RR): what water and glass mirror, raw, where the engine keeps its smoothed picture of it (src/render/raw.rs).
// From Tequila's crates/larp-gpu/src/rrraw/layers.rs (GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -Qstrip_reflect -Qstrip_debug -Fo raw_layers.dxil raw_layers.hlsl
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
    /// Bits 2 to 4: over how many pixels each way the water's rays are evened out (0: each stays as it came).
    /// Bits 5 to 7: a ray of the water's counts for no more than two to the power of this times what is usual around it (0: in full).
    uint flags;
};
Texture2D<float4> samples : register(t0);
Texture2D<uint> owners : register(t1);
ByteAddressBuffer engine_groups : register(t2);
RWTexture2D<uint> lit : register(u0);
RWTexture2D<uint> second_lit : register(u1);

// The sample of a pixel of the same layer, or false.
bool sample_at(int2 p, out float3 color) {
    color = 0.0;
    if (any(p < 0) || any(p >= int2(extent))) return false;
    uint word = owners[p];
    if (word == 0xffffffffu || (word & (1u << 29u)) != 0u) return false;
    color = samples[p].rgb;
    return all(color >= 0.0) && all(color <= 65504.0);
}

static const float3 LUMA = float3(0.2125, 0.7154, 0.0721);

// How bright it is around a pixel, as most of the pixels there have it: the mean of the logarithms. One ray in fifty that finds a lamp ten thousand
// times as bright as the rest moves it by a fifth, where it would be all there is of a plain mean.
float usual(int2 p) {
    float sum = 0.0;
    float count = 0.0;
    float3 c;
    [loop] for (int y = -4; y <= 4; ++y) {
        [loop] for (int x = -4; x <= 4; ++x) {
            if (sample_at(p + int2(x, y), c)) {
                sum += log2(dot(c, LUMA) + 1e-4);
                count += 1.0;
            }
        }
    }
    return count < 9.0 ? -1.0 : exp2(sum / count);
}

float3 held(float3 color, float most) {
    float bright = dot(color, LUMA);
    return bright > most ? color * (most / bright) : color;
}

// Water goes up and down between two pixels, so that few of its rays find a lamp, and others in each picture: they flash. None counts for more than
// `times` what is usual around it (0: all count in full), and what is around a pixel is averaged (`reach` 0: it is not). Where lamps are mirrored in
// earnest many rays find them, and what is usual there is bright.
float3 evened(int2 p, int reach, float times, float3 own) {
    float typical = times > 0.0 ? usual(p) : -1.0;
    float most = typical >= 0.0 ? times * typical : 65504.0;
    if (reach == 0) return held(own, most);
    float3 sum = 0.0;
    float weights = 0.0;
    float narrow = 1.5 / float(reach * reach);
    float3 c;
    [loop] for (int y = -reach; y <= reach; ++y) {
        [loop] for (int x = -reach; x <= reach; ++x) {
            if (sample_at(p + int2(x, y), c)) {
                float w = exp(-narrow * float(x * x + y * y));
                sum += w * held(c, most);
                weights += w;
            }
        }
    }
    return weights > 0.0 ? sum / weights : held(own, most);
}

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
    int reach = int((flags >> 2u) & 7u);
    uint cap = (flags >> 5u) & 7u;
    [branch] if (water && (reach != 0 || cap != 0u)) color = evened(int2(id.xy), reach, cap != 0u ? float(1u << cap) : 0.0, color);
    uint packed = pack_title_rgb9e5(color);
    lit[id.xy] = packed;
    if (two != 0u) second_lit[id.xy] = packed;
}
