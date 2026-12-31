// b7a81f5b96f4ca93, mesh. A palette lookup and a transformed UV, with half-rounded directions.
// BINDS: efd5dfb6620129fb
//
// The other three rigid mesh programs include just the common routines above main.
// t0 space2 supplies either the meshlet stream or the two world transforms.
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo b7a81f5b96f4ca93.mesh.dxil shaders/native/b7a81f5b96f4ca93.mesh.hlsl
#include "words.hlsli"
cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer promoted : register(t0, space2);

static const uint LIMIT = 2147483584u;

float row1(Buf b, uint at) {
    ByteAddressBuffer data = ResourceDescriptorHeap[b.slot];
    return data.Load<float>(b.base + at);
}
float2 row2(Buf b, uint at) {
    ByteAddressBuffer data = ResourceDescriptorHeap[b.slot];
    return data.Load<float2>(b.base + at);
}
float3 row3(Buf b, uint at) {
    ByteAddressBuffer data = ResourceDescriptorHeap[b.slot];
    return data.Load<float3>(b.base + at);
}
float4 row4(Buf b, uint at) {
    ByteAddressBuffer data = ResourceDescriptorHeap[b.slot];
    return data.Load<float4>(b.base + at);
}

uint pieceOf(uint cmd, uint gid, uint head) {
    gid &= 33554431u;
    if (cmd & 268435456u) {
        Buffer<float4> list = ResourceDescriptorHeap[cmd & 1023];
        return WaveReadLaneFirst(asuint(list[((cmd >> 6) & 2097136u) + gid].x)) & 65535u;
    }
    return gid < (head & 131071u) ? gid : 0;
}

struct Piece {
    uint nv, np, vertexAt, triAt;
    uint vertex(uint word) { return (vertexAt & 2) ? word >> 16 : word & 65535u; }
    uint3 indicesOf(uint word) {
        // All three indices are seven bits. An out-of-range triangle becomes (0,0,0).
        uint3 t = uint3(word & 127, bits(word, 7, 7), bits(word, 14, 7));
        return all(t < nv) ? t : uint3(0, 0, 0);
    }
};
Piece pieceAt(uint2 head, uint2 desc, uint tid) {
    const uint start = ((head.x << 4) & 2097136u) | 12u;
    const uint vi = ((desc.x << 2) & 65536u) | (desc.y & 65535u);
    const uint pi = ((desc.x << 1) & 65536u) | (desc.y >> 16);
    Piece p;
    p.nv = (desc.x & 127) + 1;
    p.np = bits(desc.x, 7, 7) + 1;
    p.vertexAt = start + (head.y << 2) + ((vi + tid) << 1);
    p.triAt = start + ((pi + tid) << 2);
    return p;
}

// The palette programs have the mesh itself in the promoted view.
Piece promotedPiece(uint gid, uint tid, uint shift) {
    const uint2 head = promoted.Load2(shift);
    const uint index = pieceOf(c[3].y, gid, head.x);
    return pieceAt(head, promoted.Load2(shift + 12 + (index << 4)), tid);
}

// The clipped programs instead use a table word. The two addresses are clamped
// independently in the translation, including the last word at the limit.
Piece tablePiece(Buf mesh, uint gid, uint tid) {
    const uint2 head = mesh.L2(0);
    const uint index = pieceOf(c[3].y, gid, head.x);
    const uint at = mesh.base + 12 + (index << 4);
    ByteAddressBuffer data = ResourceDescriptorHeap[mesh.slot];
    uint2 desc;
    [branch] if (at <= LIMIT - 4) desc = data.Load2(at);
    else desc = uint2(data.Load(min(at, LIMIT)), data.Load(min(at + 4, LIMIT)));
    return pieceAt(head, desc, tid);
}

uint vertexOf(Buf mesh, Piece p) {
    ByteAddressBuffer data = ResourceDescriptorHeap[mesh.slot];
    return p.vertex(data.Load(min(mesh.base + (p.vertexAt & 0x7ffffffc), LIMIT)));
}

uint place(uint head, uint vtx) { return ((head >> 3) & 60) * vtx + ((head >> 7) & 33554428u); }

float3 localOf(uint head, uint vtx, uint4 lo, float3 scale) {
    const uint2 w = vertices_.Load2(place(head, vtx));
    const uint3 xyz = uint3(w.x >> 8, (w.x & 255) | ((w.y << 8) & 16776960u), w.y >> 16);
    precise float3 p = mad(float3(xyz), scale, asfloat(lo.xyz));
    return lo.w == 0 ? p.zyx : lo.w == 1 ? p.yzx : p;
}

float2 uvOf(uint head, uint vtx, float scale) {
    const uint2 w = vertices_.Load2(place(head, vtx));
    // Signed multiplication rounds symmetrically. The split scale sums to
    // exactly 1 at 32767; only -32768 needs limiting. No per-axis branches.
    const float2 f = float2((int)(w.x << 16) >> 16, (int)w.x >> 16);
    precise float2 uv = scale * max(-1, f * 3.05175781e-05 + f * 9.31350996e-10);
    return (head & 15) == 2 ? asfloat(w) : uv;
}

float4 rgba(uint w) {
    // Both split UNORM conversions round to exactly 1 at their upper endpoint.
    const float4 f = float4((w >> uint4(0, 8, 16, 24)) & 255);
    precise float4 color = f * 0.00390625 + f * 1.53186284e-05;
    return color;
}
float4 colorOf(uint head, uint vtx) {
    const uint4 w = vertices_.Load4(place(head, vtx));
    return (head & 15) == 6 ? rgba(w.x) : asfloat(w);
}
float4 secondFrame(uint w) {
    const uint3 n = (w >> uint3(0, 10, 20)) & 1023;
    const float3 f = float3(n);
    precise float3 u = f * 0.0009765625 + f * 9.54606548e-07;
    const float s = (float)(w >> 30);
    precise float a = s * 0.33203125 + s * 0.00130208337;
    return mad(float4(u, a), 2, -1);
}
float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float3 crossed(float3 t, float3 n, float sign_) { return mad(t.yzx, n.zxy, -(t.zxy * n.yzx)) * sign_; }
float3 oct(float2 e) {
    precise float z = (1 - abs(e.x)) - abs(e.y);
    return float3(folded(e, z), z);
}

// As in things.hlsli, but these programs decode the first pair by a single
// multiply-add with 2/1023 or 2/255. Keep the angle reduction before sin/cos.
void frameOf(uint w, out float3 n, out float3 t) {
    if ((int)w < 0) {
        const float3 v = oct(mad(0.00195503421, float2(w & 1023, bits(w, 10, 10)), -1));
        const float angle = mad((float)bits(w, 20, 10), 0.00614192151, -3.14159274);
        const float turns = mad(angle, 0.159154937, -trunc(angle * 0.159154937));
        const float a = (turns - round(turns)) * 6.28318548;
        // The folded unit octahedron excludes the origin. Both reciprocals are finite.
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

float4 project(Buf cam, uint at, float4 p) {
    const float4 x = row4(cam, at), y = row4(cam, at + 16);
    const float4 z = row4(cam, at + 32), w = row4(cam, at + 48);
    return mad(w, p.w, mad(z, p.z, mad(y, p.y, x * p.x)));
}
float4 project(Buf cam, uint at, float3 p) {
    const float4 x = row4(cam, at), y = row4(cam, at + 16);
    const float4 z = row4(cam, at + 32), w = row4(cam, at + 48);
    return w + mad(z, p.z, mad(y, p.y, x * p.x));
}
float4 motion(float4 prev, uint jitterWord) {
    const float2 jitter = row2(buf(jitterWord), 68);
    precise float2 xy = jitter * (float2(0.5, -0.5) * prev.xy);
    return float4(xy, prev.zw);
}

// The clipped variants have a three-component previous transform. Translation
// comes first in that multiply chain and last in the current one.
struct Rigid {
    float3 x, y, z, origin;
    float3 rotate(float3 v) { return mad(z, v.z, mad(y, v.y, x * v.x)); }
};
Rigid rigidAt(uint shift) {
    Rigid m;
    m.x = promoted.Load<float3>(shift);
    m.y = promoted.Load<float3>(shift + 16);
    m.z = promoted.Load<float3>(shift + 32);
    m.origin = promoted.Load<float3>(shift + 48);
    return m;
}
float3 previousAt(uint shift, float3 v) {
    Rigid m = rigidAt(shift + 64);
    return mad(m.z, v.z, mad(m.y, v.y, mad(m.x, v.x, m.origin)));
}
float planeDistance(float4 plane, float4 pos) {
    return mad(plane.z, pos.z, mad(plane.w, pos.w, mad(plane.x, pos.x, plane.y * pos.y)));
}

struct Palette {
    uint slot, stride, rows;
    float4 lookup(uint row, float col) {
        Texture1D<float4> lut = ResourceDescriptorHeap[slot];
        uint at = (row >= rows ? rows - 1 : row) * stride + (uint)mad(255, col, 0.5);
        return lut.Load(int2(at, 0));
    }
};
Palette paletteOf(uint word, uint offset) {
    const Buf ids = buf(word);
    Palette p;
    p.slot = min(ids.L(min(offset, LIMIT - ids.base)) & 134217727u, 606782u);
    Texture1D<float4> lut = ResourceDescriptorHeap[p.slot];
    uint width;
    lut.GetDimensions(width);
    width = ((width - 1) & 65535u) + 1;
    p.stride = 256u >> (width & 7);
    p.rows = width >> (8 - (width & 7));
    return p;
}
float rowOf(uint word, uint prop, float fallback) {
    const Buf rows = buf(word);
    ByteAddressBuffer data = ResourceDescriptorHeap[rows.slot];
    const float row = data.Load<float>(min(rows.base + ((prop & 65535u) << 3), LIMIT));
    return row < 0 ? fallback : row;
}

#ifndef RIGID_HELPERS_ONLY
struct Out {
    precise float4 pos : SV_Position;
    float4 color : COLOR1;
    float2 uv : TEXCOORD0;
    float scale : TEXCOORD9;
    HALF3 normal : TEXCOORD1;
    HALF4 tangent : TEXCOORD4;
    float3 at : TEXCOORD3;
    float4 prev : TEXCOORD10;
};

float3 uvRow(Buf rows, uint at) {
    uint limit = LIMIT - rows.base;
    [branch] if (at <= 0xfffffff7u && at + 8 <= limit) return row3(rows, at);
    return asfloat(uint3(rows.L(min(at, limit)), rows.L(min(at + 4, limit)), rows.L(min(at + 8, limit))));
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, a2 = (c[2].z >> 5) << 2;
    const uint shift = (c[4].z >> 28) & 12;
    const uint4 meta = tables.Load4(a0 + 344), streams = tables.Load4(a1 + 4);
    const uint wCam = tables.Load(a1 + 20), wRow = tables.Load(a0 + 292), wK = tables.Load(a2), wRows = tables.Load(a0 + 192);
    // Two chains of reads, one to the thing and its rows and one to the vertex, need nothing of each
    // other. So they start side by side, and what the end needs starts before the vertex is worked out.
    const Buf props = buf(meta.w), world = buf(streams.w), cam = cbv(wCam);
    const uint thing = buf(streams.x).L(20);
    const Piece p = promotedPiece(group.x, tid, shift);

    // Threads without a triangle or a vertex read on within the view and use nothing of it.
    const uint tri = promoted.Load(shift + p.triAt);
    const uint vtx = p.vertex(promoted.Load(min(shift + (p.vertexAt & 0x7ffffffc), LIMIT)));
    SetMeshOutputCounts(p.nv, p.np);
    if (tid < p.np) tris[tid] = p.indicesOf(tri);
    if (tid >= p.nv) return;

    const uint4 h = vertices_.Load4(0), lo = vertices_.Load4(96);
    const float4 scale = vertices_.Load<float4>(112);
    const Palette lut = paletteOf(meta.x, c[3].z + 8);
    const uint2 prop = props.L2(min(thing * 48, LIMIT - props.base));
    const float3 k = row3(cbv(wK), 0);
    float3 u0 = float3(1, 0, 0), u1 = float3(0, 1, 0);
    [branch] if (!(k.z < 0)) {
        const Buf rows = buf(wRows);
        const uint at = (prop.y >> 16) * 96 + (uint)k.z * 12;
        u0 = uvRow(rows, at);
        u1 = uvRow(rows, at + 48);
    }
    const float3 local = localOf(h.x, vtx, lo, scale.xyz);
    const uint nw = vertices_.Load(place(h.z, vtx));
    const float2 uv = uvOf(h.w, vtx, scale.w);
    const bool packed = (h.y & 15) == 6;
    const uint col = vertices_.Load(place(h.y, vtx) + (packed ? 0 : 8));
    const float channel = packed ? rgba(col).z : asfloat(col);
    const uint row = (uint)rowOf(wRow, prop.x, k.x);

    Out v;
    v.color = lut.lookup((uint)(float)(int)row, channel);
    const float4 m0 = row4(world, 0), m1 = row4(world, 16), m2 = row4(world, 32), m3 = row4(world, 48);
    const float4 w0 = row4(world, 64), w1 = row4(world, 80), w2 = row4(world, 96), w3 = row4(world, 112);
    const float4 p0 = row4(cam, 352), p1 = row4(cam, 368), p2 = row4(cam, 384), p3 = row4(cam, 400);
    const float4 q0 = row4(cam, 416), q1 = row4(cam, 432), q2 = row4(cam, 448), q3 = row4(cam, 464);
    const float2 jitter = row2(buf(streams.z), 68);
    v.uv = mad(float2(u0.x, u1.x), uv.x, mad(float2(u0.y, u1.y), uv.y, float2(u0.z, u1.z)));

    float3 n, t;
    frameOf(nw, n, t);
    n = len2(n) < 0.100000001 ? float3(0, 0, 1) : n;
    v.scale = sqrt(mad(m0.z, m0.z, mad(m0.y, m0.y, m0.x * m0.x)));
    v.normal = halves(unit(mad(m2.xyz, n.z, mad(m1.xyz, n.y, m0.xyz * n.x))));
    v.tangent = halves(float4(mad(m2.xyz, t.z, mad(m1.xyz, t.y, m0.xyz * t.x)), (nw & 0x40000000) ? -1 : 1));
    const float4 at = m3 + mad(m2, local.z, mad(m1, local.y, m0 * local.x));
    v.at = at.xyz;
    v.pos = mad(p3, at.w, mad(p2, at.z, mad(p1, at.y, p0 * at.x)));
    const float4 was = w3 + mad(w2, local.z, mad(w1, local.y, w0 * local.x));
    const float4 prev = mad(q3, was.w, mad(q2, was.z, mad(q1, was.y, q0 * was.x)));
    precise float2 xy = jitter * (float2(0.5, -0.5) * prev.xy);
    v.prev = float4(xy, prev.zw);
    verts[tid] = v;
}
#endif
