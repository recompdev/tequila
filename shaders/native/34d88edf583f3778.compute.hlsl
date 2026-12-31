// 34d88edf583f3778, compute. Distance to the next occupied fog slice.
// BINDS: 931d05f20b129aa3
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 34d88edf583f3778.compute.dxil shaders/native/34d88edf583f3778.compute.hlsl
// LARP_PC_NATIVE_SHADERS=0 restores the packed search.

cbuffer Medium : register(b128, space1) { float4 medium[4096]; }
Texture3D<float4> occupancy : register(t0, space2);
Texture2D<float4> columnDepth : register(t1, space2);
RWTexture3D<float4> stepLimit : register(u0, space2);

float distanceAt(uint slice)
{
    float d = exp2(medium[155].w * (medium[156].z * float(slice))) - 1.0f;
    return medium[157].x * d;
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID)
{
    // The dispatch covers the volume in 2x2x16 blocks. One wave takes a
    // square of four blocks so that adjacent lanes read adjacent columns.
    // As in the pack, loads outside the grid return zero and stores are ignored.
    if (((group.x | group.y) & 1u) != 0u)
        return;

    uint lane = WaveGetLaneIndex();
    uint2 xy = group.xy * 2u + uint2(lane & 3u, (lane >> 2u) & 3u);
    uint base = group.z * 16u;
    uint halfColumn = lane >> 4u;
    uint first = halfColumn * 8u;

    // Each pair reads 32 consecutive slices and writes the first 16.
    // A search starts one slice ahead and stops after 15, so only bits
    // 1 through 30 can affect any result in this block.
    uint bits = 0u;
    [unroll] for (uint i = 0u; i < 16u; ++i)
    {
        float value = occupancy.Load(int4(xy, base + halfColumn * 16u + i, 0)).x;
        bits |= (value > 0.0f ? 1u : 0u) << i;
    }
    bits <<= halfColumn * 16u;
    float farLimit = medium[65].w;
    [branch] if (!WaveActiveAnyTrue((bits & 0x7ffffffeu) != 0u))
    {
        [unroll] for (uint i = 0u; i < 8u; ++i)
            stepLimit[uint3(xy, base + first + i)] = farLimit.xxxx;
        return;
    }

    uint mask = bits | WaveReadLaneAt(bits, lane ^ 16u);
    float limit = columnDepth.Load(int3(xy, 0)).x;
    [unroll] for (uint i = 0u; i < 8u; ++i)
    {
        uint offset = first + i;
        uint ahead = (mask >> (offset + 1u)) & 0x7fffu;
        float here = distanceAt(base + offset);
        float next = distanceAt(base + offset + 1u + firstbitlow(ahead));
        // Preserve the packed -1 sentinel and the rounding of both distances
        // before subtraction. Factoring out medium[157].x changes some R16_FLOAT results.
        precise float result = !(here > limit) && ahead != 0u && (next > -1.0f || next < -1.0f)
            ? next - here : farLimit;
        stepLimit[uint3(xy, base + offset)] = result.xxxx;
    }
}
