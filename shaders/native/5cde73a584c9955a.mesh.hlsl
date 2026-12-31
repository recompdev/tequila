// BINDS: 796bde05973fe1f7
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -nologo -WX -Qstrip_reflect -Fo 5cde73a584c9955a.mesh.dxil shaders/native/5cde73a584c9955a.mesh.hlsl
// DXC leaves out an empty primitive signature, which form 0 has. The staged container has an empty
// PSG1 (8 bytes) put after OSG1 and is signed again; its DXIL part is the one of this command.
//
// Skinned (four bones) palette mesh with two tangent frames. 32 threads take up to four turns each.
// What a whole group has in common is read once, ahead of the turns, and only the turns
// with a vertex or a triangle are taken. This frame's and the last one's bones share one walk.
//
// The place must round as form 0 rounds it: a depth pass may compare with it. Form 0 has plain
// products and sums there and mads that may be fused. `precise` and -Gis would forbid the fusing,
// and without them products and sums are "fast". So the place is made of mad alone:
// mad(a, b, 0) is the product and mad(1, a, b) the sum, each rounded once.
#include "words.hlsli"
cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer world : register(t128, space1);
ByteAddressBuffer meshlets : register(t1, space2);
ByteAddressBuffer bones : register(t0, space2);
ByteAddressBuffer rows : register(t2, space2);

static const uint LIMIT = 2147483584u;

struct Vertex {
    float4 pos : SV_Position;
    float4 color : COLOR0;
    float4 mixMask : COLOR1;
    float4 tint : COLOR2;
    float4 uv : TEXCOORD0;
    float3 detail : TEXCOORD1;
    float scale : TEXCOORD9;
    float3 world : TEXCOORD3;
    float3 normal : TEXCOORD4;
    float3 tangent : TEXCOORD5;
    float3 bitangent : TEXCOORD6;
    float3 tangent1 : TEXCOORD7;
    float3 bitangent1 : TEXCOORD8;
    float4 prev : TEXCOORD19;
};

uint place(uint head, uint vtx) { return ((head >> 3) & 60) * vtx + ((head >> 7) & 33554428u); }
float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float3 crossed(float3 t, float3 n, float s) { return mad(t.yzx, n.zxy, -(t.zxy * n.yzx)) * s; }

// The two products of these conversions: the first is by a power of two (or exact for all four
// values), so one mad gives the bits of form 0, fused or not. The largest value gives 1 by itself.
float4 rgba(uint w) {
    const float4 f = float4((w >> uint4(0, 8, 16, 24)) & 255);
    return mad(f, 0.00390625, mad(f, 1.53186284e-05, 0));
}
float4 secondFrame(uint w) {
    const float4 f = float4((w >> uint3(0, 10, 20)) & 1023, w >> 30);
    return mad(mad(f, float4(0.0009765625.xxx, 0.33203125), mad(f, float4(9.54606548e-07.xxx, 0.00130208337), 0)), 2, -1);
}
float2 readUV(uint head, uint vtx, float scale) {
    const uint at = place(head, vtx);
    [branch] if ((head & 15) == 2) return vertices_.Load<float2>(at);
    const uint w = vertices_.Load(at);
    const float2 f = float2((int)(w << 16) >> 16, (int)w >> 16);
    // (Just -32768 is out of bounds.)
    return scale * max(mad(f, 3.05175781e-05, mad(f, 9.31350996e-10, 0)), -1);
}

float3 oct(float2 e) {
    const float z = (1 - abs(e.x)) - abs(e.y);
    return float3(folded(e, z), z);
}
void frameOf(uint w, out float3 n, out float3 t) {
    [branch] if ((int)w < 0) {
        const float3 v = oct(mad(0.00195503421, float2(w & 1023, bits(w, 10, 10)), -1));
        const float angle = mad((float)bits(w, 20, 10), 0.00614192151, -3.14159274);
        const float turns = mad(angle, 0.159154937, -trunc(angle * 0.159154937));
        const float a = (turns - round(turns)) * 6.28318548;
        // The folded octahedron leaves out the origin, and |l * z + s| is at least 1: all is finite.
        const float l = rsqrt(len2(v));
        n = v * l;
        const float s = n.z >= 0 ? 1 : -1, q = 1 / mad(l, v.z, s);
        const float sx = s * n.x, yq = n.y * q, xyq = yq * n.x;
        float sn, cs;
        sincos(a, sn, cs);
        t = float3(mad(mad(n.x * q, sx, -1), cs, -(xyq * sn)),
                   mad(s * xyq, cs, -(mad(yq, n.y, -s) * sn)), mad(sx, cs, -(n.y * sn)));
    } else {
        n = unit(oct(mad(0.00784313772, float2(w & 255, bits(w, 8, 8)), -1)));
        t = unit(oct(mad(0.0157480314, float2(bits(w, 16, 7), bits(w, 23, 7)), -1)));
    }
}

// Three rows, each with the translation last.
struct Skin {
    float4 x, y, z;
    void add(uint at, float w) {
        x = mad(bones.Load<float4>(at), w, x);
        y = mad(bones.Load<float4>(at + 16), w, y);
        z = mad(bones.Load<float4>(at + 32), w, z);
    }
    float3 rotate(float3 v) {
        return mad(float3(x.z, y.z, z.z), v.z, mad(float3(x.y, y.y, z.y), v.y, mad(float3(x.x, y.x, z.x), v.x, 0)));
    }
    float3 move(float3 v) { return mad(1, rotate(v), float3(x.w, y.w, z.w)); }
};
// Form 0 limits each row by itself. The limit leaves 64 bytes below 2^31, so with the first row
// limited the other two still cannot wrap, and no buffer reaches there.
uint boneAt(uint bone, uint shift) { return min(bone * 48, LIMIT - shift) + shift; }

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128]) {
    const uint zero = c[4].y;
    const uint3 own = c[2 + zero].xyz;
    const uint shifts = c[4 + zero].z;

    // All that hangs on the tables alone starts here, beside the reads that lead to the meshlet.
    // The streams of the vertices: place, colour, directions, UV; second UV, -, weights, -;
    // bones, -, -, second direction; mix, -, third UV.
    const uint4 h0 = vertices_.Load4(0), h1 = vertices_.Load4(16), h2 = vertices_.Load4(32);
    const uint3 h3 = vertices_.Load3(48);
    const uint4 lo = vertices_.Load4(96);
    const float4 scale = vertices_.Load<float4>(112);

    const uint3 a = (own >> 5) << 2;
    const uint4 meta = tables.Load4(a.x + 344), views = tables.Load4(a.y);
    const Buf cam = cbv(tables.Load(a.y + 20)), props = buf(meta.w), jitters = buf(views.w);
    const uint2 firstBone = buf(views.x).L2(48);
    const uint thing = buf(views.y).L(20);
    const Buf ids = buf(meta.x);
    const uint idWord = ids.L(min(c[3 + zero].z + 4, LIMIT - ids.base));

    const uint shift = (shifts >> 26) & 12;
    const uint2 head = meshlets.Load2(shift);
    const uint gid = group.x & 33554431u;
    const uint2 desc = meshlets.Load2(shift + 12 + (gid < (head.x & 131071u) ? gid << 4 : 0));
    const uint nv = (desc.x & 127) + 1, np = bits(desc.x, 7, 7) + 1;
    const uint prop = props.L(min(thing * 48, LIMIT - props.base));
    SetMeshOutputCounts(nv, np);

    const uint start = ((head.x << 4) & 2097136u) | 12u;
    const uint triAt = start + ((((desc.x << 1) & 65536u) | (desc.y >> 16)) << 2) + shift;
    const uint vertexAt = start + (head.y << 2) + ((((desc.x << 2) & 65536u) | (desc.y & 65535u)) << 1);
    // The words of all turns together: one wait, not four. Behind the last triangle they are read
    // within the view, and nothing is made of them.
    uint words[4];
    [unroll] for (uint j = 0; j < 4; ++j) words[j] = meshlets.Load(triAt + ((tid + 32 * j) << 2));
    [unroll] for (uint n = 0; n < 4; ++n) {
        const uint p = tid + 32 * n;
        if (p < np) {
            const uint w = words[n];
            const uint3 t = uint3(w & 127, bits(w, 7, 7), bits(w, 14, 7));
            tris[p] = all(t < nv) ? t : uint3(0, 0, 0);
        }
    }
    if (tid >= nv) return;

    // The palette: two rows of it, one after the other, both the same for the whole group.
    Texture1D<float4> lut = ResourceDescriptorHeap[min(idWord & 134217727u, 606782u)];
    uint width;
    lut.GetDimensions(width);
    width = ((width - 1) & 65535u) + 1;
    const uint stride = 256u >> (width & 7), count = width >> (8 - (width & 7));
    float row = rows.Load<float>(((prop & 65535u) << 3) + ((shifts >> 24) & 12));
    [branch] if (row < 0) {
        const Buf k = cbv(tables.Load(a.z));
        ByteAddressBuffer data = ResourceDescriptorHeap[k.slot];
        row = data.Load<float>(k.base);
    }
    row = float(uint(row));
    const uint2 line_ = uint2(uint(row), uint(1 + row));
    const uint2 lines = select(line_ >= count, count - 1, line_) * stride;

    const uint worldAt = (shifts & 3) << 2;
    const float3 w0 = world.Load<float3>(worldAt), w1 = world.Load<float3>(worldAt + 16);
    const float3 w2 = world.Load<float3>(worldAt + 32), w3 = world.Load<float3>(worldAt + 48);
    const float4 p0 = world.Load<float4>(worldAt + 64), p1 = world.Load<float4>(worldAt + 80);
    const float4 p2 = world.Load<float4>(worldAt + 96), p3 = world.Load<float4>(worldAt + 112);
    ByteAddressBuffer view = ResourceDescriptorHeap[cam.slot];
    const float4 v0 = view.Load<float4>(cam.base + 352), v1 = view.Load<float4>(cam.base + 368);
    const float4 v2 = view.Load<float4>(cam.base + 384), v3 = view.Load<float4>(cam.base + 400);
    const float4 q0 = view.Load<float4>(cam.base + 416), q1 = view.Load<float4>(cam.base + 432);
    const float4 q2 = view.Load<float4>(cam.base + 448), q3 = view.Load<float4>(cam.base + 464);
    ByteAddressBuffer jitterData = ResourceDescriptorHeap[jitters.slot];
    const float2 jitter = jitterData.Load<float2>(jitters.base + 68) * float2(0.5, -0.5);
    const float size = sqrt(mad(w0.z, w0.z, mad(w0.y, w0.y, w0.x * w0.x)));
    const uint boneShift = (shifts >> 28) & 12;

    [loop] for (uint i = tid; i < nv; i += 32) {
        Vertex v;
        const uint at = vertexAt + (i << 1);
        const uint pair = meshlets.Load(min((at & 0x7ffffffc) + shift, LIMIT));
        const uint vtx = (at & 2) ? pair >> 16 : pair & 65535u;

        const uint2 raw = vertices_.Load2(place(h0.x, vtx));
        const uint nw = vertices_.Load(place(h0.z, vtx));
        const uint mixWord = vertices_.Load(place(h3.x, vtx));
        const float4 second = secondFrame(vertices_.Load(place(h2.w, vtx)));
        const float4 weight = rgba(vertices_.Load(place(h1.z, vtx)));
        const uint colorAt = place(h0.y, vtx), boneIds = place(h2.x, vtx);

        // An eight-bit number through the palette's 255 * x + 0.5 is itself.
        float4 base;
        uint column;
        [branch] if ((h0.y & 15) == 6) {
            const uint w = vertices_.Load(colorAt);
            base = rgba(w);
            column = bits(w, 16, 8);
        } else {
            base = vertices_.Load<float4>(colorAt);
            column = uint(mad(255, base.z, 0.5));
        }
        const float4 mix = rgba(mixWord);
        v.color = float4(lut.Load(int2(lines.x + column, 0)).rgb, base.w);
        v.tint = float4(lut.Load(int2(lines.y + (mixWord >> 24), 0)).rgb, base.w);
        v.mixMask = float4(mix.xy, base.xy);
        v.uv = float4(readUV(h0.w, vtx, scale.w), readUV(h1.x, vtx, scale.w));
        v.detail = float3(readUV(h3.z, vtx, scale.w), mix.z);
        v.scale = size;

        uint4 bone;
        [branch] if ((h2.x & 15) == 5) bone = (vertices_.Load(boneIds) >> uint4(0, 8, 16, 24)) & 255;
        else bone = vertices_.Load4(boneIds) & 4095;
        Skin now = (Skin)0, was = (Skin)0;
        now.add(boneAt(firstBone.x + bone.x, boneShift), weight.x);
        was.add(boneAt(firstBone.y + bone.x, boneShift), weight.x);
        [branch] if (weight.y > 0) {
            now.add(boneAt(firstBone.x + bone.y, boneShift), weight.y);
            was.add(boneAt(firstBone.y + bone.y, boneShift), weight.y);
            [branch] if (weight.z > 0) {
                now.add(boneAt(firstBone.x + bone.z, boneShift), weight.z);
                was.add(boneAt(firstBone.y + bone.z, boneShift), weight.z);
                [branch] if (weight.w > 0) {
                    now.add(boneAt(firstBone.x + bone.w, boneShift), weight.w);
                    was.add(boneAt(firstBone.y + bone.w, boneShift), weight.w);
                }
            }
        }

        const uint3 xyz = uint3(raw.x >> 8, (raw.x & 255) | ((raw.y << 8) & 16776960u), raw.y >> 16);
        float3 local = mad(float3(xyz), scale.xyz, asfloat(lo.xyz));
        local = lo.w == 0 ? local.zyx : lo.w == 1 ? local.yzx : local;

        const float3 s = now.move(local);
        const float3 at3 = mad(1, mad(w2, s.z, mad(w1, s.y, mad(w0, s.x, 0))), w3);
        v.world = at3;
        v.pos = mad(1, mad(v2, at3.z, mad(v1, at3.y, mad(v0, at3.x, 0))), v3);
        const float3 o = was.move(local);
        const float4 before = mad(p2, o.z, mad(p1, o.y, p0 * o.x)) + p3;
        const float4 prev = mad(q3, before.w, mad(q2, before.z, mad(q1, before.y, q0 * before.x)));
        v.prev = float4(prev.xy * jitter, prev.zw);

        float3 n, t;
        frameOf(nw, n, t);
        n = now.rotate(n);
        t = now.rotate(t);
        const float3 t1 = now.rotate(second.xyz);
        v.normal = unit(mad(w2, n.z, mad(w1, n.y, w0 * n.x)));
        v.tangent = unit(mad(w2, t.z, mad(w1, t.y, w0 * t.x)));
        v.bitangent = unit(crossed(v.tangent, v.normal, (nw & 0x40000000) ? -1 : 1));
        v.tangent1 = unit(mad(w2, t1.z, mad(w1, t1.y, w0 * t1.x)));
        v.bitangent1 = unit(crossed(v.tangent1, v.normal, second.w));
        verts[i] = v;
    }
}
