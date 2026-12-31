// 11eeb27c2d15980d, compute: the lights of each 8 x 8 tile, joined over the clusters of the depth slices it has pixels in.
// BINDS: c7adede9bafa268c
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 11eeb27c2d15980d.compute.dxil shaders/native/11eeb27c2d15980d.compute.hlsl
//
// Form 0 keeps the twelve words of lights in registers it picks by number, with a loop over the wave for each read and
// each write, and looks at every light of every cluster anew to leave out those a tile does not want. Here a tile joins
// the clusters' words first, four at a time. A light is left out by its own flags and the tile's alone, so that can wait
// until the words are joined. Lane n then reads the flags of light n of a word for the whole wave.
cbuffer Draw : register(b0, space0) { uint4 draw[2]; }
cbuffer Frame : register(b128, space1) { uint4 frame[4096]; }
ByteAddressBuffer user : register(t252, space1);
ByteAddressBuffer view : register(t128, space1);
ByteAddressBuffer lights : register(t0, space2);
Buffer<float4> clusters : register(t1, space2);
Texture2D<float4> first : register(t2, space2);
Texture2D<uint4> last : register(t3, space2);

[WaveSize(32)]
[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    const uint2 at = group.xy * 8u + local.xy;
    const uint3 names = min(user.Load3(((draw[1].y >> 5) << 2) + 8u) & 0x0fffffffu, 0xf423fu);
    Texture2D<float4> depths = ResourceDescriptorHeap[names.x];
    Texture2D<uint4> kinds = ResourceDescriptorHeap[names.y];
    RWTexture3D<float4> lists = ResourceDescriptorHeap[names.z];
    uint width, height, mips;
    depths.GetDimensions(0u, width, height, mips);
    const bool inside = at.x <= ((width - 1u) & 0xffffu) && at.y <= ((height - 1u) & 0xffffu);

    // Lanes with nothing to do stay to the end, as the others need their help with the flags.
    const uint slices = inside ? asuint(depths.Load(int3(at, 0)).x) : 0u;
    const uint from = asuint(first.Load(int3(at, 0)).x), to = last.Load(int3(at, 0)).x;
    const uint kind = kinds.Load(int3(at >> 1, 0)).x;
    const uint2 size = view.Load2(1296u + ((draw[1].z & 3u) << 2));
    const uint column = size.y * (at.y >> 2) + size.y * (at.x >> 2) * size.x;
    const uint low = min(11u, from >> 5), high = min(11u, to >> 5);

    uint kept[12];
    [unroll] for (uint b = 0u; b < 12u; b += 4u) {
        uint4 word = 0u;
        if (low <= high && low < b + 4u && high >= b) {
            for (uint left = slices; left != 0u; left &= left - 1u) {
                const uint record = (column + firstbitlow(left)) * 13u + 1u + b;
                [unroll] for (uint i = 0u; i < 4u; ++i) word[i] |= asuint(clusters[min(record + i, 0x07ffffffu)].x);
            }
        }
        [unroll] for (uint k = 0u; k < 4u; ++k) kept[b + k] = word[k];
    }

    const bool chooses = (kind & 21u) != 16u && (frame[3].w & 1u) != 0u;
    const uint shift = (draw[1].z >> 28) & 12u, count = 1u - from + to;
    uint some = 0u;
    [unroll] for (uint w = 0u; w < 12u; ++w) {
        // Only lights "from" to "to". The numbers wrap round as in form 0.
        const uint skip = uint(clamp(int(from - (w << 5)), 0, 31)), many = uint(min(int(count), int(32u - skip)));
        kept[w] &= many != 32u ? ((1u << (many & 31u)) - 1u) << skip : 0xffffffffu;
        if (w < low || w > high) kept[w] = 0u;
        if (WaveActiveAnyTrue(chooses && kept[w] != 0u)) {
            const uint flags = lights.Load(min(((w * 32u + WaveGetLaneIndex()) << 9) + 24u + shift, 0x7fffffc0u));
            const uint a = WaveActiveBallot((flags & (1u << 21)) != 0u).x;
            const uint c = WaveActiveBallot((flags & (1u << 17)) != 0u).x;
            const uint d = WaveActiveBallot((flags & (1u << 26)) != 0u).x;
            // Form 0 turns a light's bit over for each reason, so two reasons leave it in.
            if (chooses) kept[w] &= ~(((kind & 4u) != 0u ? a : 0u) ^ ((kind & 16u) == 0u ? c : 0u) ^ ((kind & 1u) != 0u ? d : 0u));
        }
        some |= kept[w];
    }

    if (some != 0u) {
        lists[uint3(at, 0u)] = asfloat((high << 16) | low);
        [unroll] for (uint n = 0u; n < 12u; ++n) lists[uint3(at, n + 1u)] = asfloat(kept[n]);
    }
    else if (inside)
        lists[uint3(at, 0u)] = asfloat(0xffffffffu);
}
