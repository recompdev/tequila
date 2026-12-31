// 10efcf59eb60cca7, compute: the least and the greatest depth within 12 cells of each cell of a sun cascade, for the search
// of what may shadow a pixel. It also makes three mips of that picture and of the one it reads.
// BINDS: e8b6848c928d4088
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 10efcf59eb60cca7.compute.dxil shaders/native/10efcf59eb60cca7.compute.hlsl
//
// It stores the bits that the pack's program stores. That one loads the 441 cells of the disc for each cell. Here a group
// loads the 32 x 32 cells it needs once: a lane takes half a row and leaves the least and greatest of each eight cells in a
// row. A row of the disc is then two to four of those. Least and greatest do not mind a cell that is counted twice.
cbuffer Part : register(b128, space1) { int2 part; }                 // the cascade's first and last row in the shadow map
cbuffer Cascades : register(b129, space1) { float4 cascades[22]; }   // row 21: the width of a cascade
Texture2D<float2> cells : register(t0, space2);
RWTexture2D<float4> wide0 : register(u0, space2);
RWTexture2D<float4> wide3 : register(u1, space2);
RWTexture2D<float4> own2 : register(u2, space2);
RWTexture2D<float4> own1 : register(u3, space2);
RWTexture2D<float4> own3 : register(u4, space2);
RWTexture2D<float4> wide2 : register(u5, space2);
RWTexture2D<float4> wide1 : register(u6, space2);

// 32 rows of 26 runs. 26 is on purpose: with 32 the lanes of a group wait for the same banks (+70 % on an RTX 4080).
#define LINE 26u
groupshared float2 runs[32u * LINE];
groupshared float4 quads[16];

float2 both(float2 a, float2 b) { return float2(min(a.x, b.x), max(a.y, b.y)); }

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint at : SV_GroupIndex)
{
    int top = part.x >> 3, bottom = part.y >> 3, right = (int(cascades[21].x) >> 3) - 1;
    int2 group = int2(gid.xy << 3u);

    // Runs of eight that begin 12 cells left of the group and on, 13 for a lane
    uint row = at >> 1u, first = (at & 1u) * 13u;
    int y = min(bottom, max(top, top + group.y + int(row) - 12));
    float2 t[20];
    uint i;
    [unroll] for (i = 0u; i < 20u; i++) t[i] = cells.Load(int3(min(right, max(0, group.x + int(first + i) - 12)), y, 0));
    [unroll] for (i = 0u; i < 19u; i++) t[i] = both(t[i], t[i + 1u]);
    [unroll] for (i = 0u; i < 17u; i++) t[i] = both(t[i], t[i + 2u]);
    [unroll] for (i = 0u; i < 13u; i++) t[i] = both(t[i], t[i + 4u]);
    [unroll] for (i = 0u; i < 13u; i++) runs[row * LINE + first + i] = t[i];

    // Four lanes in a row are a quad of cells, four quads in a row a quad of quads
    uint2 place = uint2((at & 1u) | ((at >> 1u) & 2u) | ((at >> 2u) & 4u), ((at >> 1u) & 1u) | ((at >> 2u) & 2u) | ((at >> 3u) & 4u));
    int2 cell = int2(group.x + int(place.x), top + group.y + int(place.y));
    int x = min(right, max(0, cell.x));
    float2 own = cells.Load(int3(x, min(bottom, max(top, cell.y)), 0));
    float2 wide = both(cells.Load(int3(x, min(bottom, max(top, cell.y - 12)), 0)), cells.Load(int3(x, min(bottom, max(top, cell.y + 12)), 0)));
    GroupMemoryBarrierWithGroupSync();

    // The disc's rows: "half" cells to either side, "dy" rows away
#define RUN(dx, dy) runs[(place.y + uint(12 + (dy))) * LINE + place.x + uint(12 + (dx))]
#define SHORT(half, dy) wide = both(wide, both(RUN(-(half), dy), RUN((half) - 7, dy)));
#define LONG(half, dy) SHORT(half, dy) wide = both(wide, RUN(-4, dy));
    SHORT(4, -11) SHORT(6, -10) SHORT(7, -9) LONG(8, -8) LONG(9, -7) LONG(10, -6) LONG(10, -5) LONG(11, -4) LONG(11, -3) LONG(11, -2) LONG(11, -1)
    LONG(12, 0) wide = both(wide, RUN(4, 0));
    LONG(11, 1) LONG(11, 2) LONG(11, 3) LONG(11, 4) LONG(10, 5) LONG(10, 6) LONG(9, 7) LONG(8, 8) SHORT(7, 9) SHORT(6, 10) SHORT(4, 11)
    wide0[cell] = wide.xyxx;

    float4 all = float4(wide, own);
    all = float4(min(all.x, QuadReadAcrossX(all.x)), max(all.y, QuadReadAcrossX(all.y)), min(all.z, QuadReadAcrossX(all.z)), max(all.w, QuadReadAcrossX(all.w)));
    all = float4(min(all.x, QuadReadAcrossY(all.x)), max(all.y, QuadReadAcrossY(all.y)), min(all.z, QuadReadAcrossY(all.z)), max(all.w, QuadReadAcrossY(all.w)));
    if ((at & 3u) == 0u)
    {
        wide1[cell >> 1] = all.xyxx;
        own1[cell >> 1] = all.zwzz;
        quads[at >> 2u] = all;
    }
    GroupMemoryBarrierWithGroupSync();

    if ((at & 15u) == 0u)
    {
        uint q = at >> 2u;
        float4 four = quads[q];
        [unroll] for (i = 1u; i < 4u; i++) four = float4(both(four.xy, quads[q + i].xy), both(four.zw, quads[q + i].zw));
        wide2[cell >> 2] = four.xyxx;
        own2[cell >> 2] = four.zwzz;
    }
    if (at == 0u)
    {
        float4 eight = quads[0];
        [unroll] for (i = 1u; i < 16u; i++) eight = float4(both(eight.xy, quads[i].xy), both(eight.zw, quads[i].zw));
        wide3[cell >> 3] = eight.xyxx;
        own3[cell >> 3] = eight.zwzz;
    }
}
