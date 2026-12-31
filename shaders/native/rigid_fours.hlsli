// Rigid meshes with four vertices a thread: what cf43bdbfc75c9296, ba8d52f4ea1a1bac, the programs of rigid_layers.hlsli
// and those of rigid_things.hlsli have in common.
//
// NVIDIA's cards keep room for all a group may hand on, so just two to four of these groups are on a pair of processors at
// once (native/docs/PC_RENDER.md, "Outputs that nothing reads"). What such a group takes is how many reads wait for one
// another, and the title's programs have a branch between most of them, which the card's compiler moves no read across.
//   * The reads of a stage stand together, in front of the branches: tables and heads; the piece of the mesh and what
//     the tables name; triangles and vertex numbers; all of the vertices, with the matrices; the palette.
//     (After EngineHook's early_reads, GPL-3.0-or-later.)
//   * A group is one wave of 32 threads. What is the same for all of a draw is read by each of them once, not by 128;
//     one read has a thread's four triangles and one its four vertex numbers; and the four vertices' words are all
//     under way before the first of them is worked out.
//
// Every value is the title's to the bit, whether the card fuses a product with its sum or not. A mad stands for two
// products only where one of them is with a power of two, which is exact.
// For NVIDIA's cards alone (render/pack.rs): AMD advises 128 threads that write a vertex each, and has not been measured.
#include "words.hlsli"

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer mesh : register(t0, space2);

static const uint LIMIT = 2147483584u;

float4 row4(Buf b, uint at) { return asfloat(b.L4(at)); }
float3 row3(Buf b, uint at) { return asfloat(b.L3(at)); }
float2 row2(Buf b, uint at) { return asfloat(b.L2(at)); }

struct Piece {
    uint nv, np, vertexAt, triAt;
};
Piece pieceFrom(uint2 head, uint2 desc) {
    const uint start = ((head.x << 4) & 2097136u) | 12u;
    Piece p;
    p.nv = (desc.x & 127) + 1;
    p.np = bits(desc.x, 7, 7) + 1;
    p.vertexAt = start + (head.y << 2) + ((((desc.x << 2) & 65536u) | (desc.y & 65535u)) << 1);
    p.triAt = start + ((((desc.x << 1) & 65536u) | (desc.y >> 16)) << 2);
    return p;
}
Piece pieceAt(uint gid, uint shift) {
    const uint2 head = mesh.Load2(shift);
    const uint cmd = c[3].y;
    gid &= 33554431u;
    uint which;
    [branch] if (cmd & 268435456u) {
        Buffer<float4> list = ResourceDescriptorHeap[cmd & 1023];
        which = WaveReadLaneFirst(asuint(list[((cmd >> 6) & 2097136u) + gid].x)) & 65535u;
    } else which = gid < (head.x & 131071u) ? gid : 0;
    const uint2 desc = mesh.Load2(shift + 12 + (which << 4));
    return pieceFrom(head, desc);
}
// A thread's four triangles and the numbers of its four vertices, in one read each.
uint4 triangles4(Piece p, uint shift, uint tid) { return mesh.Load4(shift + p.triAt + (tid << 4)); }
uint4 vertices4(Piece p, uint shift, uint tid) {
    const uint at = p.vertexAt + (tid << 3);
    const uint3 w = mesh.Load3(shift + (at & ~3u));
    const uint2 two = (at & 2) ? uint2((w.x >> 16) | (w.y << 16), (w.y >> 16) | (w.z << 16)) : w.xy;
    // (Nought in the place of those behind the last vertex: the streams have no bound.)
    return select(tid * 4 + uint4(0, 1, 2, 3) < p.nv, uint4(two.x & 65535u, two.x >> 16, two.y & 65535u, two.y >> 16), 0);
}
uint3 indicesOf(uint word, uint nv) {
    const uint3 t = uint3(word & 127, bits(word, 7, 7), bits(word, 14, 7));
    return all(t < nv) ? t : uint3(0, 0, 0);
}

uint place(uint head, uint vtx) { return ((head >> 3) & 60) * vtx + ((head >> 7) & 33554428u); }

// The streams are behind a plain address without a bound: the read of the short form ends with its word and starts
// before it, where the vertices before or the streams' head are.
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
    const float2 f = float2((int)(w.x << 16) >> 16, (int)w.x >> 16);
    precise float2 uv = scale * max(-1, mad(f, 3.05175781e-05, f * 9.31350996e-10));
    return (head & 15) == 2 ? asfloat(w) : uv;
}
float3 localFrom(uint2 w, uint4 lo, float3 scale) {
    const uint3 xyz = uint3(w.x >> 8, (w.x & 255) | ((w.y << 8) & 16776960u), w.y >> 16);
    precise float3 p = mad(float3(xyz), scale, asfloat(lo.xyz));
    return lo.w == 0 ? p.zyx : lo.w == 1 ? p.yzx : p;
}

float lengthOf(float3 v) { return sqrt(mad(v.z, v.z, mad(v.y, v.y, v.x * v.x))); }
float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float3 oct(float2 e) {
    // (Not precise: the title's leaves the order of the two to the compiler as well, and ours has to come out the same.)
    const float z = (1 - abs(e.x)) - abs(e.y);
    return float3(folded(e, z), z);
}
// The normal and the first direction of the texture out of one word. The fold leaves |x| + |y| + |z| = 1, so no length here
// is near nought, and the title's limits for that (and its other normal for a short one) are left out. The angle is
// within half a turn of 0: it has no whole turns to take off.
void framesFrom(uint w, out float3 n, out float3 t) {
    if ((int)w < 0) {
        const float3 v = oct(mad(0.00195503421, float2(w & 1023, bits(w, 10, 10)), -1));
        const float angle = mad((float)bits(w, 20, 10), 0.00614192151, -3.14159274);
        precise float turns = angle * 0.159154937;
        precise float a = (turns - round(turns)) * 6.28318548;
        const float l = rsqrt(len2(v));
        n = l * v;
        const float s = n.z >= 0 ? 1 : -1, q = 1 / mad(l, v.z, s);
        const float sx = s * n.x, yq = mul0(n.y, q), xyq = yq * n.x;
        const float sn = sin(a), cs = cos(a);
        t = float3(mad(mad(mul0(n.x, q), sx, -1), cs, -(xyq * sn)),
                   mad(s * xyq, cs, -(mad(yq, n.y, -s) * sn)), mad(sx, cs, -(n.y * sn)));
    } else {
        const float3 v = oct(mad(0.00784313772, float2(w & 255, bits(w, 8, 8)), -1));
        const float3 o = oct(mad(0.0157480314, float2(bits(w, 16, 7), bits(w, 23, 7)), -1));
        n = rsqrt(len2(v)) * v;
        t = rsqrt(len2(o)) * o;
    }
}

struct Rows4 {
    float4 x, y, z, w;
    float4 of(float3 p) { return w + mad(z, p.z, mad(y, p.y, x * p.x)); }
    float4 of(float4 p) { return mad(w, p.w, mad(z, p.z, mad(y, p.y, x * p.x))); }
    float3 turned(float3 v) { return mad(z.xyz, v.z, mad(y.xyz, v.y, x.xyz * v.x)); }
};
Rows4 rows4(Buf b, uint at) {
    Rows4 v;
    v.x = row4(b, at);
    v.y = row4(b, at + 16);
    v.z = row4(b, at + 32);
    v.w = row4(b, at + 48);
    return v;
}

uint paletteSlot(uint word) { return min(word & 134217727u, 606782u); }
uint widthOf(uint slot) {
    Texture1D<float4> lut = ResourceDescriptorHeap[slot];
    uint width;
    lut.GetDimensions(width);
    return width;
}
// Where a material's row of a palette starts.
uint rowStart(uint width, float kept, float fallback) {
    width = ((width - 1) & 65535u) + 1;
    const uint stride = 256u >> (width & 7), many = width >> (8 - (width & 7)), row = (uint)(float)(int)(uint)(kept < 0 ? fallback : kept);
    return (row >= many ? many - 1 : row) * stride;
}
// The same for the material's row and the next one.
uint2 twoRows(uint width, float kept, float fallback) {
    width = ((width - 1) & 65535u) + 1;
    const uint stride = 256u >> (width & 7), many = width >> (8 - (width & 7));
    const float row = (float)(uint)(kept < 0 ? fallback : kept);
    const uint2 two = uint2((uint)row, (uint)(1 + row));
    return select(two >= many, many - 1, two) * stride;
}
float4 texelOf(uint slot, uint at) {
    Texture1D<float4> lut = ResourceDescriptorHeap[slot];
    return lut.Load(int2(at, 0));
}
float keptRow(uint word, uint prop) {
    const Buf rows = buf(word);
    ByteAddressBuffer data = ResourceDescriptorHeap[rows.slot];
    return data.Load<float>(min(rows.base + ((prop & 65535u) << 3), LIMIT));
}

// The two rows a texture coordinate is moved with, or none.
struct Shift2 {
    float3 u, v;
    float2 of(float2 at) { return mad(float2(u.x, v.x), at.x, mad(float2(u.y, v.y), at.y, float2(u.z, v.z))); }
};
Shift2 shiftOf(uint word, uint prop, float which) {
    Shift2 s;
    s.u = float3(1, 0, 0);
    s.v = float3(0, 1, 0);
    [branch] if (!(which < 0)) {
        const Buf rows = buf(word);
        const uint at = (prop >> 16) * 96 + (uint)which * 12, limit = LIMIT - rows.base;
        s.u = row3(rows, min(at, limit));
        s.v = row3(rows, min(at + 48, limit));
    }
    return s;
}
