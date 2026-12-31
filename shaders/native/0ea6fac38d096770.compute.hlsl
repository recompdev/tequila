// 0ea6fac38d096770, compute: smooths a lamp's shadow mask where it is neither all light nor all shadow. A group is one tile
// of 8 x 8 pixels from a list. A pixel takes itself and eight others, two or three pixels away, at about its own depth.
// BINDS: c55e2196da70def2
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 0ea6fac38d096770.compute.dxil shaders/native/0ea6fac38d096770.compute.hlsl
//
// It works out what the pack's program works out, to the bit. That one asks for the depth and the mask of the nine pixels
// one after another, each behind a branch of its own. Here a group fetches the 16 x 14 pixels its lanes share once and
// together. A byte of the mask holds two pixels, so a lane fetches pairs.
//
// The title reads and writes one picture, so a tile may find its neighbours smoothed already or not. That is so with either
// program, and from run to run.
cbuffer Roots : register(b0) { uint4 roots[3]; }
cbuffer Settings : register(b128, space1) { uint4 settings[9]; }
Texture2D<float4> depths : register(t0, space2);
RWByteAddressBuffer list : register(u0, space2);         // a tile: its cell in the table, its corner on the screen, a word more
RWTexture2D<uint4> masks : register(u1, space2);
RWTexture2D<float4> smoothed : register(u2, space2);     // the same picture as "masks"
RWTexture2D<uint4> table : register(u3, space2);         // for each light and tile: all ones, a level below 256, or 256 + a place in the masks

#define SIDE 16u                              // 8 pixels and 4 on either side
groupshared uint tileLevel[9];                // a half; -1: each pixel has its own
groupshared uint2 tileAt[9];
groupshared float2 shared_[SIDE * 14u];       // depth, share of light

uint highProduct(uint x, uint y) { return uint((uint64_t(x) * y) >> 32); }

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint at : SV_GroupIndex)
{
    uint head = (roots[2].x >> 28u) & 12u;
    uint2 entry = list.Load2(min((gid.x + roots[1].w) * 12u, 0x7fffffc0u - head) + head);
    uint2 cell = uint2(entry.x & 16383u, (entry.x >> 14u) & 1023u);
    int2 corner = int2((entry.y & 65535u) << 3u, (entry.y >> 16u) << 3u);
    uint flags = settings[8].z;
    bool paired = (flags & 1u) != 0u;
    if (at < 9u)
    {
        // This tile and those around it. The division is the title's: an estimate and two corrections.
        uint word = table[cell + uint2(at % 3u, at / 3u) - 1u].x;
        uint columns = settings[5].x;
        precise float reciprocal = 1.0f / float(columns);
        precise float estimate = 4294966784.0f * reciprocal;
        uint m = uint(estimate);
        m += highProduct(m, (0u - columns) * m);
        uint index = word - 256u, row = highProduct(index, m), column = index - row * columns;
        [unroll] for (uint i = 0u; i < 2u; i++) if (column >= columns) { column -= columns; row++; }
        tileLevel[at] = word == 0xffffffffu ? 0u : word < 256u ? f32tof16(float(word) * 0.06666667f) : 0xbc00u;
        tileAt[at] = uint2(column * (paired ? 4u : 8u), row << 3u);
    }
    GroupMemoryBarrierWithGroupSync();

    // 14 rows of 8 pairs
    [unroll] for (uint k = 0u; k < 2u; k++)
    {
        uint n = at + k * 64u;
        if (k == 0u || at < 48u)
        {
            uint2 p = uint2((n & 7u) * 2u + 4u, (n >> 3u) + 5u);     // 8, 8 is the tile's corner
            uint t = (p.y >> 3u) * 3u + (p.x >> 3u);
            float2 depth = float2(depths.Load(int3(corner + int2(p) - 8, 0)).x, depths.Load(int3(corner + int2(p.x + 1u, p.y) - 8, 0)).x);
            uint2 level = tileLevel[t];
            if (0.0f > f16tof32(level.x))
            {
                uint raw = masks[tileAt[t] + uint2((p.x & 7u) >> 1u, p.y & 7u)].x;
                level = paired ? f32tof16(0.06666667f * float2(raw & 15u, (raw >> 4u) & 15u)) : f32tof16(0.003921569f * float(raw)).xx;
            }
            shared_[n * 2u] = float2(depth.x, f16tof32(level.x));
            shared_[n * 2u + 1u] = float2(depth.y, f16tof32(level.y));
        }
    }
    GroupMemoryBarrierWithGroupSync();

    uint2 own = uint2(at & 7u, at >> 3u);
    uint middle = (own.y + 3u) * SIDE + own.x + 4u, away = ((flags >> 5u) & 1u) ^ 3u, down = away * SIDE;
    float2 centre = shared_[middle];
    precise float inverse = 1.0f / centre.x;
    float sum = centre.y, count = 1.0f;
#define TAP(where) { float2 tap = shared_[where]; float same = 0.01125f > abs(mad(-tap.x, inverse, 1.0f)) ? 1.0f : 0.0f; sum = mad(same, tap.y, sum); count += same; }
    TAP(middle - down - away) TAP(middle - down + 1u) TAP(middle - down + away)
    TAP(middle - away) TAP(middle + away)
    TAP(middle + down - away) TAP(middle + down - 1u) TAP(middle + down + away)
    precise float share = 1.0f / count;
    uint level = uint(mad(paired ? 15.0f : 255.0f, mad(f16tof32(f32tof16(share)), sum, 0.0f), 0.5f));
    uint other = QuadReadAcrossX(level);
    if ((at & 1u) == 0u)
        smoothed[tileAt[4] + uint2(own.x >> 1u, own.y)] = asfloat((other << 4u) | level);
}
