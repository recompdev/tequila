// Shared by the two programs that pick the meshlets a shadow map gets, the lamps' and the sun's cascades':
// 764ca63daec9c616 (meshlets with a sphere and a cone) and 87bf9e3f2bf2f052 (meshlets already bent to their bones).
//
// Order of the reads: what a group needs of the view stands at the top of a program, so it comes with the first reads, and
// what one read leads to is asked for together. A shadow map gets few groups, so a card waits for them more than it works.
static const uint SLOTS = 606782u;         // of the title's views; behind them lies a view of nothing
static const uint END = 0x7fffffc0u;
struct Rows { uint4 row[4096]; };

uint bits(uint v, uint from, uint many) { return (v >> from) & ((1u << many) - 1u); }
uint reach(uint place, uint at) { return min(at, END - place) + place; }

// A buffer the title made as constants has no size in the table and is read as constants. "raw" is written out where
// these are called, so the usual way through a program has no branch for each read, which the card would wait at.
uint constant(uint slot, uint at)
{
    ConstantBuffer<Rows> c = ResourceDescriptorHeap[slot];
    return c.row[at >> 4u][(at >> 2u) & 3u];
}
uint one(bool raw, uint slot, uint place, uint at)
{
    if (!raw) return constant(slot, at);
    ByteAddressBuffer b = ResourceDescriptorHeap[slot];
    return b.Load(reach(place, at));
}
uint2 two(bool raw, uint slot, uint place, uint at)
{
    if (!raw) return uint2(constant(slot, at), constant(slot, at + 4u));
    ByteAddressBuffer b = ResourceDescriptorHeap[slot];
    return b.Load2(reach(place, at));
}
uint4 four(bool raw, uint slot, uint place, uint at)
{
    if (!raw) return uint4(constant(slot, at), constant(slot, at + 4u), constant(slot, at + 8u), constant(slot, at + 12u));
    ByteAddressBuffer b = ResourceDescriptorHeap[slot];
    return b.Load4(reach(place, at));
}

struct Place { float3 x, y, z, t; };       // where the axes go, and the origin

// a * b, and nought for a nought whatever b is
float zeroed(float a, float b) { precise float p = a * b; return a == 0.0f ? 0.0f : p; }
float3 turn(Place m, float3 v) { return mad(v.z, m.z, mad(v.y, m.y, v.x * m.x)); }
float size(float3 v) { return sqrt(mad(v.z, v.z, mad(v.y, v.y, v.x * v.x))); }

// Whether a box on the screen lies behind what was drawn. least, most: its edges, from -1 to 1. Near is great and far is
// small in depth: "near" is the box's nearest, and a mip of "farthest" has the farthest of the texels below it.
bool hidden(float2 least, float2 most, float near, float2 pixels, uint3 mips)
{
    float2 cells = exp2(floor(log2(pixels * 0.5f)));
    float2 from = float2(mad(least.x, 0.5f, 0.5f), mad(most.y, -0.5f, 0.5f)), to = float2(mad(most.x, 0.5f, 0.5f), mad(least.y, -0.5f, 0.5f));
    from = floor(float2(zeroed(from.x, cells.x), zeroed(from.y, cells.y)));
    to = ceil(float2(zeroed(to.x, cells.x), zeroed(to.y, cells.y)));
    float coarse = max(0.0f, -1.0f + ceil(log2(max(to.x - from.x, to.y - from.y)))), mip = max(0.0f, -1.0f + coarse);
    float scale = exp2(-mip);
    precise float2 f = scale * from, t = scale * to;
    int2 first = int2(floor(f)), many = int2(ceil(t)) - first;
    if (many.y > 4 || many.x > 4)
    {
        mip = coarse;
        scale = exp2(-mip);
        f = scale * from; t = scale * to;
        first = int2(floor(f)); many = int2(ceil(t)) - first;
    }
    float2 middle = 0.5f + float2(first);
    precise float2 side = scale * cells;
    precise float2 step = 1.0f / floor(scale == 0.0f ? (0.0f).xx : side);
    float2 uv = float2(zeroed(middle.x, step.x), zeroed(middle.y, step.y));
    uint level = uint(round(max(mip, 0.0f)));
    float2 texels = level < mips.z ? float2(max(1u, mips.xy >> level)) : 0.0f;
    float2 corner = floor(mad(uv, texels, -0.5f));
    float far = 1.0f;
    uint4 column, row;
    [unroll] for (uint k = 0u; k < 4u; k++)
    {
        float2 e = corner + float(k & 2u);
        if ((k & 1u) != 0u) e += 1.0f;
        uint2 at = uint2(int2(min(max(e, 0.0f), texels - 1.0f)));
        column[k] = at.x; row[k] = at.y;
    }
    [unroll] for (uint q = 0u; q < 4u; q++)
    {
        uint2 o = uint2((q & 1u) << 1u, q & 2u);
        if (many.x > int(o.x) && many.y > int(o.y))
        {
            float g0 = farthest.Load(int3(column[o.x], row[o.y], level)), g1 = farthest.Load(int3(column[o.x + 1u], row[o.y], level));
            float g2 = farthest.Load(int3(column[o.x], row[o.y + 1u], level)), g3 = farthest.Load(int3(column[o.x + 1u], row[o.y + 1u], level));
            bool wide = many.x > int(o.x + 1u), tall = many.y > int(o.y + 1u);
            far = min(min(far, g0), min(wide ? g1 : 1.0f, min(tall ? g2 : 1.0f, wide && tall ? g3 : 1.0f)));
        }
    }
    return !(near >= far);
}
