// BINDS: 70d04ed6ba0cf474
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 0d9d1c59733d6340.mesh.dxil 0d9d1c59733d6340.mesh.hlsl
#include "words.hlsli"

cbuffer Roots : register(b0) { uint4 root[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer strides : register(t255, space1);
ByteAddressBuffer streams : register(t3, space1);
ByteAddressBuffer mesh : register(t0, space2);

struct Vertex {
    float4 position : SV_Position;
    float4 color : COLOR0;
    float4 mask : COLOR1;
    float4 tint : COLOR2;
    float4 uv : TEXCOORD0;
    float3 detail : TEXCOORD1;
    float scale : TEXCOORD9;
    float3 world : TEXCOORD3;
    float fade : TEXCOORD10;
    float3 normal : TEXCOORD4;
    float3 tangent : TEXCOORD5;
    float3 bitangent : TEXCOORD6;
    float3 tangent1 : TEXCOORD7;
    float3 bitangent1 : TEXCOORD8;
};

static const uint Limit = 0x7fffffc0u;

uint address(uint header, uint vertex) {
    return ((header >> 3) & 60) * vertex + ((header >> 7) & 0x01fffffc);
}

// The words of a UV (two floats, or one word with two SNORM16) and of a colour
// (four floats, or one word of bytes) in one read for both forms, so that no
// branch parts the reads. The streams are behind a plain address without a
// bound: the read of the short form ends with its word and starts before it,
// where the vertices before or the streams' head are.
uint2 uvWords(uint header, uint vertex) {
    uint at = (header >> 7) & 0x01fffffc, back = (header & 15) != 2 && at >= 4 ? 4 : 0;
    uint2 word = streams.Load2(((header >> 3) & 60) * vertex + (at - back));
    return uint2(back != 0 ? word.y : word.x, word.y);
}
uint4 colourWords(uint header, uint vertex) {
    uint at = (header >> 7) & 0x01fffffc, back = (header & 15) == 6 && at >= 12 ? 12 : 0;
    uint4 word = streams.Load4(((header >> 3) & 60) * vertex + (at - back));
    return uint4(back != 0 ? word.w : word.x, word.yzw);
}

// Keep the two rounded products. They sum to exactly one at the positive
// endpoint, so only the extra negative code of SNORM16 needs a clamp.
// Here and below the product with a power of two is exact: as a part of a mad
// it gives the same bits, whether that is fused or not.
float2 uvFrom(uint header, uint2 word, float scale) {
    float2 s = float2(int(word.x << 16) >> 16, int(word.x) >> 16);
    float2 uv = scale * max(-1, mad(s, 3.05175781e-05f, s * 9.31350996e-10f));
    return (header & 15) == 2 ? asfloat(word) : uv;
}

float4 rgba(uint word) {
    float4 f = float4((word >> uint4(0, 8, 16, 24)) & 255);
    return mad(f, 0.00390625f, f * 1.53186284e-05f);
}

float4 unpackTangent(uint word) {
    float3 f = float3((word >> uint3(0, 10, 20)) & 1023);
    float3 xyz = mad(f, 0.0009765625f, f * 9.54606548e-07f);
    // One product, with the bits of the title's two for all four values.
    float sign = float(word >> 30) * 0.333333343f;
    return mad(float4(xyz, sign), 2, -1);
}

float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }

float3 octNormal(float2 xy) {
    float z = (1 - abs(xy.x)) - abs(xy.y);
    return float3(folded(xy, z), z);
}

void unpackFrame(uint word, out float3 n, out float3 t) {
    if (int(word) >= 0) {
        float2 a = float2(word & 255, bits(word, 8, 8));
        float2 b = float2(bits(word, 16, 7), bits(word, 23, 7));
        n = unit(octNormal(mad(0.00784313772f, a, -1)));
        t = unit(octNormal(mad(0.0157480314f, b, -1)));
    } else {
        float2 a = float2(word & 1023, bits(word, 10, 10));
        float3 v = octNormal(mad(0.00195503421f, a, -1));
        float angle = mad(float(bits(word, 20, 10)), 0.00614192151f, -3.14159274f);
        // Never a whole turn to take off. The rounding stays: the greatest
        // of the 1024 angles is a little more than half a turn.
        float turns = angle * 0.159154937f;
        float sn, cs;
        sincos((turns - round(turns)) * 6.28318548f, sn, cs);
        // The folded octahedron excludes the origin. Adding the sign of
        // the normalized z keeps the second denominator away from zero.
        float invLen = rsqrt(len2(v));
        n = v * invLen;
        float s = n.z >= 0 ? 1 : -1;
        float q = 1 / mad(invLen, v.z, s);
        float sx = s * n.x, yq = n.y * q, xyq = yq * n.x;
        t = float3(mad(mad(n.x * q, sx, -1), cs, -(xyq * sn)),
                   mad(s * xyq, cs, -(mad(yq, n.y, -s) * sn)),
                   mad(sx, cs, -(n.y * sn)));
    }
}

struct Transform {
    float3 x, y, z, origin;
    float3 rotate(float3 v) { return mad(z, v.z, mad(y, v.y, x * v.x)); }
};

Transform readTransform(Buf view, uint stride) {
    ByteAddressBuffer src = ResourceDescriptorHeap[view.slot];
    Transform m;
    m.x = src.Load<float3>(view.base);
    m.y = src.Load<float3>(view.base + 16);
    m.z = src.Load<float3>(view.base + 32);
    // The first three rows have padding before the next row. Use the
    // stride table for the tail so narrow views can end on a word read.
    [branch] if (stride == 0 || stride >= 12) {
        m.origin = src.Load<float3>(view.base + 48);
    } else {
        m.origin = asfloat(uint3(src.Load(view.base + 48), src.Load(view.base + 52),
                                 src.Load(view.base + 56)));
    }
    return m;
}

float3 bitangent(float3 t, float3 n, float handedness) {
    return unit(mad(t.yzx, n.zxy, -(t.zxy * n.yzx)) * handedness);
}

// The same for a sign, which may come at any place among the products.
float3 bitangentOf(float3 t, float3 n, bool left) {
    float3 v = mad(t.yzx, n.zxy, -(t.zxy * n.yzx));
    float r = rsqrt(max(len2(v), TINY));
    return v * (left ? -r : r);
}

uint meshletIndex(uint cmd, uint group, uint count) {
    group &= 0x01ffffffu;
    if (cmd & 0x10000000u) {
        Buffer<float4> list = ResourceDescriptorHeap[cmd & 1023];
        uint at = ((cmd >> 6) & 0x1ffff0u) + group;
        return WaveReadLaneFirst(asuint(list[at].x)) & 65535;
    }
    return group < count ? group : 0;
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128]) {
    uint zero = root[4].y;
    uint2 draw = root[3 + zero].yz;
    uint shift = (root[4 + zero].z >> 28) & 12;
    // Reads in stages: a read waits for those its place is made of, and the
    // card's compiler moves none across a branch. So what can start together
    // stands together, in front of the branches. (After EngineHook's
    // early_reads, GPL-3.0-or-later.) First the tables and the heads.
    uint2 head = mesh.Load2(shift);
    uint4 h = streams.Load4(0);
    uint4 aux = streams.Load4(44);
    uint4 lo = streams.Load4(96);
    float4 scale = streams.Load<float4>(112);
    uint uvHead = streams.Load(16);
    uint3 table = (root[2 + zero].xyz >> 5) << 2;
    uint4 meta = tables.Load4(table.x + 344);
    uint2 views = tables.Load2(table.y + 16);
    uint instanceWord = tables.Load(table.y + 4), rowWord = tables.Load(table.x + 292);
    uint fallbackWord = tables.Load(table.z);

    // The meshlet, and what the tables name for the whole draw.
    Buf ids = buf(meta.x), props = buf(meta.w), world = buf(views.x), camera = cbv(views.y);
    uint paletteWord = ids.L(min(draw.y + 32, Limit - ids.base));
    uint instance = buf(instanceWord).L(20);
    float fallback = asfloat(cbv(fallbackWord).L(0));
    uint stride = strides.Load(world.slot * 4) & 0x3fffffffu;
    uint count = head.x & 0x1ffffu;
    uint index = meshletIndex(draw.x, group.x, count);
    uint2 desc = mesh.Load2(shift + 12 + (index << 4));
    uint start = (count << 4) + 12;
    uint nv = (desc.x & 127) + 1, np = bits(desc.x, 7, 7) + 1;

    // A triangle and a vertex number, before the threads part.
    uint prop = props.L(min(instance * 48, Limit - props.base));
    uint firstTriangle = ((desc.x << 1) & 65536) | (desc.y >> 16);
    uint word = mesh.Load(shift + start + ((firstTriangle + tid) << 2));
    uint first = ((desc.x << 2) & 65536) | (desc.y & 65535);
    uint at = start + (head.y << 2) + ((first + tid) << 1);
    uint pair = mesh.Load(min(shift + (at & 0x7ffffffcu), Limit));
    SetMeshOutputCounts(nv, np);

    // Seven-bit counts and indices already enforce the 128-entry limit.
    // Emit one final triple, including the degenerate out-of-range case.
    if (tid < np) {
        uint3 t = (word >> uint3(0, 7, 14)) & 127;
        tris[tid] = all(t < nv) ? t : uint3(0, 0, 0);
    }
    if (tid >= nv) return;

    // Everything of the vertex, and the matrices, which would hold registers
    // if they came earlier.
    uint vertex = (pair >> ((at & 2) << 3)) & 65535;
    Texture1D<float4> palette = ResourceDescriptorHeap[min(paletteWord & 0x07ffffffu, 606782u)];
    uint width;
    palette.GetDimensions(width);
    uint2 raw = streams.Load2(address(h.x, vertex));
    uint frame = streams.Load(address(h.z, vertex)), frame1 = streams.Load(address(aux.x, vertex));
    uint4 colour = colourWords(h.y, vertex);
    uint maskWord = streams.Load(address(aux.y, vertex));
    uint2 uv0 = uvWords(h.w, vertex), uv1 = uvWords(uvHead, vertex);
    uint2 uv2 = uvWords(aux.w, vertex);
    Buf remap = buf(rowWord);
    ByteAddressBuffer rowData = ResourceDescriptorHeap[remap.slot];
    float row = rowData.Load<float>(min(remap.base + ((prop & 65535) << 3), Limit));
    float4 x = asfloat(camera.L4(352)), y = asfloat(camera.L4(368));
    float4 z = asfloat(camera.L4(384)), w = asfloat(camera.L4(400));
    Transform m = readTransform(world, stride);

    width = ((width - 1) & 65535) + 1;
    uint pitch = 256u >> (width & 7), rows = width >> (8 - (width & 7));
    row = float(uint(row < 0 ? fallback : row));
    uint2 r = uint2(row, 1 + row);
    r = select(r >= rows, rows - 1, r);

    float4 base = (h.y & 15) == 6 ? rgba(colour.x) : asfloat(colour);
    float4 mask = rgba(maskWord);
    // The column of a byte's UNORM value is the byte.
    uint2 columns = uint2(uint(mad(255, base.b, 0.5f)), maskWord >> 24);
    uint2 texels = r * pitch + columns;

    Vertex v;
    v.color = float4(palette.Load(int2(texels.x, 0)).rgb, base.a);
    v.tint = float4(palette.Load(int2(texels.y, 0)).rgb, base.a);
    v.mask = float4(mask.rg, base.rg);
    v.uv = float4(uvFrom(h.w, uv0, scale.w), uvFrom(uvHead, uv1, scale.w));
    v.detail = float3(uvFrom(aux.w, uv2, scale.w), mask.b);

    uint3 xyz = uint3(raw.x >> 8, (raw.x & 255) | ((raw.y << 8) & 0xffff00), raw.y >> 16);
    float3 p = mad(float3(xyz), scale.xyz, asfloat(lo.xyz));
    p = lo.w == 0 ? p.zyx : lo.w == 1 ? p.yzx : p;
    v.world = m.origin + m.rotate(p);
    v.scale = sqrt(mad(m.x.z, m.x.z, mad(m.x.y, m.x.y, m.x.x * m.x.x)));
    float radius = sqrt(mad(v.world.z, v.world.z, mad(v.world.y, v.world.y, v.world.x * v.world.x)));
    v.fade = saturate((radius - 3) * 0.0666666701f);
    v.position = w + mad(z, v.world.z, mad(y, v.world.y, x * v.world.x));

    float3 n, t;
    unpackFrame(frame, n, t);
    v.normal = unit(m.rotate(n));
    v.tangent = unit(m.rotate(t));
    v.bitangent = bitangentOf(v.tangent, v.normal, (frame & 0x40000000) != 0);
    float4 second = unpackTangent(frame1);
    v.tangent1 = unit(m.rotate(second.xyz));
    v.bitangent1 = bitangent(v.tangent1, v.normal, second.w);
    verts[tid] = v;
}
