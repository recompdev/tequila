// What the mesh programs of rigid things have in common: buildings, bridges, walls, fences and furniture.
//
// The title hands the card every piece of a thing it draws, and many lie beside the picture: of the triangles of its
// busiest three programs in the sun's cascades 99, 54 and 41 in 100 are clipped away. Here a group finds that out by itself
// and hands on nothing:
//   * no vertex can lie outside the box its thing's vertices are written in. If that box is beyond one side of the
//     picture, no vertex is read at all;
//   * else the vertices are worked out, and if all of a piece are beyond one side, it ends there.
// Every triangle that can touch a pixel is handed on as the title hands it on, in its order and to the bit.
//
// A group is one wave of 32 threads with four vertices and four triangles each: the words of a thread's four lie next to
// each other, and what a wave finds out all of the group knows. For cards with waves of 32 (NVIDIA), and measured there.
//
// Reads stand in stages, in front of the branches: a read waits for those its place is made of, and the card's compiler
// moves none across a branch. (After EngineHook's early_reads, GPL-3.0-or-later.)
#include "words.hlsli"

#define LANES 32
#define TURNS 4

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer vertices_ : register(STREAM, space1);

static const uint LIMIT = 2147483584u;

// A matrix by its rows, or three axes and a place.
struct Rows { float4 x, y, z, w; };

float3 swizzled(float3 p, uint order) { return order == 0 ? p.zyx : order == 1 ? p.yzx : p; }

// A vertex keeps its place as whole numbers of 24, 24 and 16 bits, so all of a thing's lie between the least and the
// greatest of them, whatever the thing. Whether that box is wholly beyond one side of the picture, with room for all that
// rounding can do to a vertex and to this. A side is a plane in x, y and w, and so the whole of a triangle is beyond it
// if its corners are, before the eye or behind it. (Depth is left out: a cascade keeps what is in front of its range.)
static const float ROOM = 1.52587891e-05;   // 2^-16 of the sum of all that is added up. Both together can be off by 2^-19.
bool beyond(Rows m, Rows v, float4 lo, float3 scale) {
    const uint order = asuint(lo.w);
    const float3 least = swizzled(lo.xyz, order), wide = swizzled(scale * float3(16777215, 16777215, 65535), order);
    const float3 most = abs(least) + abs(wide);
    const float3 ax = v.x.xyw, ay = v.y.xyw, az = v.z.xyw, aw = v.w.xyw;
    const float4 at = m.w + mad(m.z, least.z, mad(m.y, least.y, m.x * least.x));
    const float4 far_ = abs(m.w) + mad(abs(m.z), most.z, mad(abs(m.y), most.y, abs(m.x) * most.x));
    const float3 clip = mad(aw, at.w, mad(az, at.z, mad(ay, at.y, ax * at.x)));
    const float3 size = mad(abs(aw), far_.w, mad(abs(az), far_.z, mad(abs(ay), far_.y, abs(ax) * far_.x)));
    const float3 ex = wide.x * mad(aw, m.x.w, mad(az, m.x.z, mad(ay, m.x.y, ax * m.x.x)));
    const float3 ey = wide.y * mad(aw, m.y.w, mad(az, m.y.z, mad(ay, m.y.y, ax * m.y.x)));
    const float3 ez = wide.z * mad(aw, m.z.w, mad(az, m.z.z, mad(ay, m.z.y, ax * m.z.x)));
    // How far the box reaches inside of each side, at the most: w + x and w + y, then w - x and w - y.
    const float2 low = clip.z + clip.xy + max(ex.z + ex.xy, 0) + max(ey.z + ey.xy, 0) + max(ez.z + ez.xy, 0);
    const float2 high = clip.z - clip.xy + max(ex.z - ex.xy, 0) + max(ey.z - ey.xy, 0) + max(ez.z - ez.xy, 0);
    return any(min(low, high) < -ROOM * (size.z + size.xy));
}

// The sides of the picture a corner is beyond, a bit for each.
uint sidesOf(float4 p) {
    return (p.x < -p.w ? 1 : 0) | (p.x > p.w ? 2 : 0) | (p.y < -p.w ? 4 : 0) | (p.y > p.w ? 8 : 0);
}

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
uint3 indicesOf(uint word, uint nv) {
    const uint3 t = uint3(word & 127, bits(word, 7, 7), bits(word, 14, 7));
    return all(t < nv) ? t : uint3(0, 0, 0);
}

uint2 xyzWords(uint head, uint vtx) { return vertices_.Load2(((head >> 3) & 60) * vtx + ((head >> 7) & 33554428u)); }
float3 localFrom(uint2 w, float4 lo, float3 scale) {
    precise float3 p = mad(float3(w.x >> 8, (w.x & 255) | ((w.y << 8) & 16776960u), w.y >> 16), scale, lo.xyz);
    return swizzled(p, asuint(lo.w));
}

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
// A product with a power of two is exact, so it may be part of a mad whether that is fused or not. The two products of a
// number sum to exactly 1 at its upper end; only -32768 needs the limit.
float2 uvFrom(uint head, uint2 w, float scale) {
    const float2 f = float2((int)(w.x << 16) >> 16, (int)w.x >> 16);
    precise float2 uv = scale * max(-1, mad(f, 3.05175781e-05, f * 9.31350996e-10));
    return (head & 15) == 2 ? asfloat(w) : uv;
}
float4 colourFrom(uint head, uint4 w) {
    const float4 f = float4((w.x >> uint4(0, 8, 16, 24)) & 255);
    precise float4 u = mad(f, 0.00390625, f * 1.53186284e-05);
    return (head & 15) == 6 ? u : asfloat(w);
}

// A thing's axes and its place as seen from the eye. Places are kept in cells of 32, so that large ones lose nothing.
Rows seenFrom(float4 r0, float4 r1, float4 r2, float4 eye) {
    const float2 place = float2(r0.w, r1.w), whole = trunc(0.03125 * place);
    const float2 cell = float2((int)(asuint(eye.w) << 16) >> 16, asint(eye.w) >> 16);
    precise float2 xy = mad(32, whole - cell, mad(-32, whole, place - eye.xy));
    precise float z = r2.w - eye.z;
    Rows m;
    m.x = float4(r0.xyz, 0);
    m.y = float4(r1.xyz, 0);
    m.z = float4(r2.xyz, 0);
    m.w = float4(xy, z, 1);
    return m;
}
