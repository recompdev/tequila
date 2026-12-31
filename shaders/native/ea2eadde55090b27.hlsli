// The rigid meshes 792314eae4f7da77, 3e6992c064c72c10, da22b2adfd4f76d3 and ea2eadde55090b27: their reads in stages.
//
// A read waits for the reads its place is made of, and the card's compiler moves none across a branch. So all reads of
// a stage stand together, in front of the branches, and the arithmetic behind them:
//   1. the tables, the vertex streams' heads and the meshlets' head;
//   2. the meshlet, and what the tables name for the whole draw;
//   3. a triangle and a vertex number, before a thread that has just one of them may leave;
//   4. everything of the vertex, and the matrices, which would hold registers if they came earlier.
// (After EngineHook's early_reads, GPL-3.0-or-later.)
//
// What the numbers are made of is as in b7a81f5b96f4ca93.mesh.hlsl to the bit, with fewer operations where that is
// certain: a product with a power of two is exact, so it may be part of a mad whether that is fused or not.
#define RIGID_HELPERS_ONLY
#include "b7a81f5b96f4ca93.mesh.hlsl"

// The words of a UV (two floats, or one word with two SNORM16) and of a colour (four floats, or one word of bytes) in one
// read for both forms, so that no branch parts the reads. The streams are behind a plain address without a bound: the
// read of the short form ends with its word and starts before it, where the vertices before or the streams' head are.
uint2 uvWords(uint head, uint vtx) {
    const uint at = (head >> 7) & 33554428u, back = (head & 15) != 2 && at >= 4 ? 4 : 0;
    const uint2 w = vertices_.Load2(((head >> 3) & 60) * vtx + (at - back));
    return uint2(back != 0 ? w.y : w.x, w.y);
}
uint4 colourWords(uint head, uint vtx) {
    const uint at = (head >> 7) & 33554428u, back = (head & 15) == 6 && at >= 12 ? 12 : 0;
    const uint4 w = vertices_.Load4(((head >> 3) & 60) * vtx + (at - back));
    return uint4(back != 0 ? w.w : w.x, w.yzw);
}

float4 unorms(uint w) {
    const float4 f = float4((w >> uint4(0, 8, 16, 24)) & 255);
    precise float4 u = mad(f, 0.00390625, f * 1.53186284e-05);
    return u;
}
float4 colourFrom(uint head, uint4 w) { return (head & 15) == 6 ? unorms(w.x) : asfloat(w); }

float2 uvFrom(uint head, uint2 w, float scale) {
    // (As in uvOf: just -32768 needs the limit.)
    const float2 f = float2((int)(w.x << 16) >> 16, (int)w.x >> 16);
    precise float2 uv = scale * max(-1, mad(f, 3.05175781e-05, f * 9.31350996e-10));
    return (head & 15) == 2 ? asfloat(w) : uv;
}

float3 localFrom(uint2 w, uint4 lo, float3 scale) {
    const uint3 xyz = uint3(w.x >> 8, (w.x & 255) | ((w.y << 8) & 16776960u), w.y >> 16);
    precise float3 p = mad(float3(xyz), scale, asfloat(lo.xyz));
    return lo.w == 0 ? p.zyx : lo.w == 1 ? p.yzx : p;
}

// secondFrame. One product gives the same as its two for each of the four values of the sign.
float4 frameFrom(uint w) {
    const float3 f = float3((w >> uint3(0, 10, 20)) & 1023);
    precise float3 u = mad(f, 0.0009765625, f * 9.54606548e-07);
    precise float a = (float)(w >> 30) * 0.333333343;
    return mad(float4(u, a), 2, -1);
}

// frameOf without the whole turns it takes off first: the angle is within half a turn of 0, so there are none.
// (The rounding stays, for the greatest of the 1024 angles is a little more than half a turn.)
void framesFrom(uint w, out float3 n, out float3 t) {
    if ((int)w < 0) {
        const float3 v = oct(mad(0.00195503421, float2(w & 1023, bits(w, 10, 10)), -1));
        const float angle = mad((float)bits(w, 20, 10), 0.00614192151, -3.14159274);
        precise float turns = angle * 0.159154937;
        precise float a = (turns - round(turns)) * 6.28318548;
        const float l = rsqrt(len2(v));
        n = v * l;
        const float s = n.z >= 0 ? 1 : -1, q = 1 / mad(l, v.z, s);
        const float sx = s * n.x, yq = n.y * q, xyq = yq * n.x;
        const float sn = sin(a), cs = cos(a);
        t = float3(mad(mad(n.x * q, sx, -1), cs, -(xyq * sn)),
                   mad(s * xyq, cs, -(mad(yq, n.y, -s) * sn)), mad(sx, cs, -(n.y * sn)));
    } else {
        n = unit(oct(mad(0.00784313772, float2(w & 255, bits(w, 8, 8)), -1)));
        t = unit(oct(mad(0.0157480314, float2(bits(w, 16, 7), bits(w, 23, 7)), -1)));
    }
}

// unit(crossed(t, n, w & 0x40000000 ? -1 : 1)): a sign may come at any place among the products.
float3 unitCrossed(float3 t, float3 n, uint w) {
    const float3 v = mad(t.yzx, n.zxy, -(t.zxy * n.yzx));
    const float r = rsqrt(max(len2(v), TINY));
    return v * ((w & 0x40000000) ? -r : r);
}

struct View {
    float4 x, y, z, w;
    float4 project(float3 p) { return w + mad(z, p.z, mad(y, p.y, x * p.x)); }
    float4 project(float4 p) { return mad(w, p.w, mad(z, p.z, mad(y, p.y, x * p.x))); }
};
View viewAt(Buf b, uint at) {
    View v;
    v.x = row4(b, at);
    v.y = row4(b, at + 16);
    v.z = row4(b, at + 32);
    v.w = row4(b, at + 48);
    return v;
}
Rigid rigidFrom(Buf b) {
    Rigid m;
    m.x = row3(b, 0);
    m.y = row3(b, 16);
    m.z = row3(b, 32);
    m.origin = row3(b, 48);
    return m;
}
float4 moved(float4 prev, float2 jitter) {
    precise float2 xy = jitter * (float2(0.5, -0.5) * prev.xy);
    return float4(xy, prev.zw);
}

uint paletteSlot(uint word, uint offset) {
    const Buf ids = buf(word);
    return min(ids.L(min(offset, LIMIT - ids.base)) & 134217727u, 606782u);
}
// Two rows of a palette: the row of the material and the next one.
struct Rows {
    uint slot, stride, first, next;
    float3 texel(uint row, uint column) {
        Texture1D<float4> lut = ResourceDescriptorHeap[slot];
        return lut.Load(int2(row * stride + column, 0)).rgb;
    }
    float3 of(float column) { return texel(first, (uint)mad(255, column, 0.5)); }
    // The column of a byte's UNORM value is the byte.
    float3 nextOf(uint column) { return texel(next, column); }
};
Rows rowsOf(uint slot, uint width, float kept, float fallback) {
    width = ((width - 1) & 65535u) + 1;
    const uint many = width >> (8 - (width & 7)), row = (uint)(kept < 0 ? fallback : kept), after = (uint)(1.0 + (float)row);
    Rows r;
    r.slot = slot;
    r.stride = 256u >> (width & 7);
    r.first = row >= many ? many - 1 : row;
    r.next = after >= many ? many - 1 : after;
    return r;
}
uint paletteWidth(uint slot) {
    Texture1D<float4> lut = ResourceDescriptorHeap[slot];
    uint width;
    lut.GetDimensions(width);
    return width;
}
float keptRow(uint word, uint prop) {
    const Buf rows = buf(word);
    ByteAddressBuffer data = ResourceDescriptorHeap[rows.slot];
    return data.Load<float>(min(rows.base + ((prop & 65535u) << 3), LIMIT));
}
