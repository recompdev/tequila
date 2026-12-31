// 53a2a19cf91c6088 | Meshlet and packed texture coordinates
// Form 0 only, expected_binds = 44d473c9bc610e08
// No built program is kept of this one and the game does not load it. To make one that is form 0 to the bit:
// dxc -T ms_6_6 -E main -HV 2021 -O3 -nologo -WX -Qstrip_reflect, then place_texcoord9() of build_gbuffer.py,
// which puts TEXCOORD9 where the pixel programs look for it. build() there adds -Gis, and that is too strict:
// it holds sums form 0 leaves free, and 1 to 2 vertices in 1,000 get another last bit in normal or tangent.
//
// Against form 0: what does not hang on the meshlet is read beside its description, the words of the
// triangle and of the vertex are read together before any branch, and so are all rows, tables and
// streams before the arithmetic starts. The groups wait for memory, not for arithmetic.
//
// Form 0 leaves some sums and products free and holds others to one rounding. Those held are mad() here:
// `precise` would reach every sum before it as well, and then normals differ from form 0 in their last bits.
#include "gbuffer_words.hlsli"

cbuffer CB0 : register(b0, space0) { uint4 root[5]; }
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer strides : register(t255, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer meshlets : register(t0, space2);

struct Output {
    float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 t0 : TEXCOORD0;
    float3 t1 : TEXCOORD1;
    float4 t4 : TEXCOORD4;
    float3 t3 : TEXCOORD3;
    float t9 : TEXCOORD9;
    float2 t7 : TEXCOORD7;
    float4 t10 : TEXCOORD10;
};

static const uint LIMIT = 0x7fffffc0u;

float4 plus(float4 x, float4 y) { return mad(-x, -1, y); }
float4 times(float4 x, float y) { return mad(x, y, -0.0); }
// Nought times anything is nought, as on the console.
float timesOrZero(float x, float y) { return x == 0 ? 0 : mad(x, y, -0.0); }

// Two shorts of a word as -1..1. The two products add up to exactly 1 at 32767: only -32768 needs a limit.
float2 shorts(uint w)
{
    const float2 s = float2((int)(w << 16) >> 16, (int)w >> 16);
    precise float2 r = s * 3.05175781e-05 + s * 9.31350996e-10;
    return max(r, -1);
}

// The lower half of an octahedron turned out, by the bits of the sign.
float2 folds(float2 e, float w)
{
    const uint below = asuint(saturate(-w));
    return asfloat(select(0.0f <= e, below ^ 0x80000000u, below)) + e;
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Output verts[128], out indices uint3 tris[128])
{
    const uint zero = root[4].y;
    const uint3 user = root[2 + zero].xyz;
    const uint2 cmd = root[3 + zero].yz;
    const uint mesh = (root[4 + zero].z >> 28) & 12;
    const uint3 table = (user >> 5) << 2;
    const uint groupIndex = group.x & 0x1ffffffu;

    // The same for every thread of the draw.
    const uint2 head = meshlets.Load2(mesh);
    const uint4 sceneWords = descriptors.Load4(table.x + 344);
    const uint colourWord = descriptors.Load(table.x + 292);
    const uint3 meshWords = descriptors.Load3(table.y + 12);      // the picture's size, the object, the view
    const uint objectWord = descriptors.Load(table.y + 4);
    const uint globalWord = descriptors.Load(table.z);

    uint piece;
    [branch] if (cmd.x & 0x10000000u) {
        Buffer<float4> list = ResourceDescriptorHeap[cmd.x & 1023u];
        piece = WaveReadLaneFirst(asuint(list[((cmd.x >> 6) & 0x1ffff0u) + groupIndex].x)) & 65535u;
    } else {
        piece = (head.x & 0x1ffffu) > groupIndex ? groupIndex : 0u;
    }
    const uint2 desc = meshlets.Load2(((piece << 4) | 12u) + mesh);

    const Buf slots = buf(sceneWords.x), instances = buf(sceneWords.w);
    ByteAddressBuffer slotData = ResourceDescriptorHeap[slots.slot];
    const uint lutWord = slotData.Load(min(cmd.y + 8, LIMIT - slots.base) + slots.base);
    const uint number = buf(objectWord).L(20);
    ByteAddressBuffer instanceData = ResourceDescriptorHeap[instances.slot];
    const uint2 instance = instanceData.Load2(min(number * 48, LIMIT - instances.base) + instances.base);

    // Both words at once and before every branch: a thread whose number is past the end reads one in vain.
    const uint start = ((head.x << 4) & 0x1ffff0u) | 12u;
    const uint nv = (desc.x & 127u) + 1, np = ((desc.x >> 7) & 127u) + 1;
    const uint triangleAt = start + ((((desc.x << 1) & 0x10000u) | (desc.y >> 16)) + tid) * 4;
    const uint vertexAt = start + (head.y << 2) + ((((desc.x << 2) & 0x10000u) | (desc.y & 65535u)) + tid) * 2;
    const uint corners = meshlets.Load(triangleAt + mesh);
    const uint pair = meshlets.Load(min((0x7ffffffcu & vertexAt) + mesh, LIMIT));

    // Both counts include the encoded +1.
    SetMeshOutputCounts(nv, np);
    if (tid < np) tris[tid] = triangleIndices(corners, nv);
    if (tid >= nv) return;

    const uint vtx = (vertexAt & 2) ? pair >> 16 : pair & 65535u;
    const uint4 streams = vertices_.Load4(0);
    const uint stream4 = vertices_.Load(16), stream14 = vertices_.Load(56);
    const float4 low = vertices_.Load<float4>(96), scale = vertices_.Load<float4>(112);

    // The object's rows now and a frame ago, and the camera's.
    const Buf object = buf(meshWords.y), view = cbv(meshWords.z), size = buf(meshWords.x);
    ByteAddressBuffer objectData = ResourceDescriptorHeap[object.slot];
    const float4 m0 = objectData.Load<float4>(object.base);
    const float4 m1 = objectData.Load<float4>(object.base + 16);
    const float4 m2 = objectData.Load<float4>(object.base + 32);
    const float4 m3 = objectData.Load<float4>(object.base + 48);
    const float4 q0 = objectData.Load<float4>(object.base + 64);
    const float4 q1 = objectData.Load<float4>(object.base + 80);
    const float4 q2 = objectData.Load<float4>(object.base + 96);
    const float4 q3 = objectData.Load<float4>(object.base + 112);
    ByteAddressBuffer viewData = ResourceDescriptorHeap[view.slot];
    const float4 now0 = viewData.Load<float4>(view.base + 352);
    const float4 now1 = viewData.Load<float4>(view.base + 368);
    const float4 now2 = viewData.Load<float4>(view.base + 384);
    const float4 now3 = viewData.Load<float4>(view.base + 400);
    const float4 ago0 = viewData.Load<float4>(view.base + 416);
    const float4 ago1 = viewData.Load<float4>(view.base + 432);
    const float4 ago2 = viewData.Load<float4>(view.base + 448);
    const float4 ago3 = viewData.Load<float4>(view.base + 464);
    ByteAddressBuffer sizeData = ResourceDescriptorHeap[size.slot];
    const float2 picture = sizeData.Load<float2>(68 + size.base);

    // The vertex. A UV is two floats, or two shorts in one word: the second read stays inside the vertex.
    const uint2 p = vertices_.Load2(streamAddress(streams.x, vtx));
    const uint frame = vertices_.Load(streamAddress(streams.z, vtx));
    const uint colourAt = streamAddress(streams.y, vtx);
    const uint uvAt = streamAddress(streams.w, vtx);
    const uint uv4At = streamAddress(stream4, vtx), uv14At = streamAddress(stream14, vtx);
    const bool3 whole = (uint3(streams.w, stream4, stream14) & 15u) == 2u;
    const uint c0 = vertices_.Load(colourAt);
    const uint a0 = vertices_.Load(uvAt), b0 = vertices_.Load(uv4At), d0 = vertices_.Load(uv14At);
    const uint a1 = vertices_.Load(uvAt + select(whole.x, 4u, 0u));
    const uint b1 = vertices_.Load(uv4At + select(whole.y, 4u, 0u));
    const uint d1 = vertices_.Load(uv14At + select(whole.z, 4u, 0u));

    Output v;
    const float2 uv = select(whole.x, asfloat(uint2(a0, a1)), scale.w * shorts(a0));
    const float2 uv4 = select(whole.y, asfloat(uint2(b0, b1)), scale.w * shorts(b0));
    v.t7 = select(whole.z, asfloat(uint2(d0, d1)), scale.w * shorts(d0));

    // 255 gives exactly 1 by itself: the two products add up to it.
    precise float4 bytes = float4(c0 & 255, (c0 >> 8) & 255, (c0 >> 16) & 255, c0 >> 24);
    precise float4 colour = bytes * 0.00390625 + bytes * 1.53186284e-05;
    [branch] if ((streams.y & 15u) != 6u) colour = asfloat(uint4(c0, vertices_.Load3(colourAt + 4)));
    v.color0 = colour;

    const float3 xyz = mad(float3(uint3(p.x >> 8, (p.x & 255) | ((p.y << 8) & 0xffff00u), p.y >> 16)),
                           scale.xyz, low.xyz);
    const uint order = asuint(low.w);
    const float3 local = select(order == 0, xyz.zyx, select(order == 1, xyz.yzx, xyz));

    // The tint: a row by the instance or the scene, a column by the vertex colour's blue.
    const Buf globals = cbv(globalWord), colours = buf(colourWord);
    Texture1D<float4> lut = ResourceDescriptorHeap[textureSlot(lutWord)];
    const uint width = dimensions(lut).x;
    ByteAddressBuffer globalData = ResourceDescriptorHeap[globals.slot];
    const float3 global = globalData.Load<float3>(globals.base);
    const float secondToo = globalData.Load<float>(globals.base + 96);
    ByteAddressBuffer colourData = ResourceDescriptorHeap[colours.slot];
    const float picked = colourData.Load<float>(min(((instance.x & 65535u) << 3) + colours.base, LIMIT));
    const uint row = uint(float(asint(uint(picked < 0.0f ? global.x : picked))));
    const uint texels = ((width - 1) & 65535u) + 1, shift = texels & 7u, rows = texels >> (8u - shift);
    v.color1 = lut.Load(int2((row >= rows ? rows - 1 : row) * (256u >> shift) + uint(mad(255.0f, colour.z, 0.5f)), 0));

    // Both pairs of texture coordinates take the same two rows, or none where the material has none.
    float3 rowU = float3(1, 0, 0), rowV = float3(0, 1, 0);
    [branch] if (!(global.z < 0.0f)) {
        const Buf affine = buf(descriptors.Load(table.x + 192));
        ByteAddressBuffer affineData = ResourceDescriptorHeap[affine.slot];
        const uint at = (instance.y >> 16) * 96u + uint(global.z) * 12u;
        rowU = asfloat(readRow(strides, affineData, affine.slot, affine.base, at));
        rowV = asfloat(readRow(strides, affineData, affine.slot, affine.base, at + 48u));
    }

    // Normal and tangent: two octahedra, or one with a turn around it.
    float3 normal, tangent;
    [branch] if ((int)frame < 0) {
        const float x = mad(0.0019550342f, (float)(frame & 1023u), -1.0f);
        const float y = mad(0.0019550342f, (float)((frame >> 10) & 1023u), -1.0f);
        const float turn = mad((float)((frame >> 20) & 1023u), 0.0061419215f, -3.1415927f);
        const float w = (1.0f - abs(x)) - abs(y);
        const float2 f = folds(float2(x, y), w);
        const float r = rsqrt(mad(w, w, mad(f.x, f.x, f.y * f.y)));
        normal = float3(timesOrZero(f.x, r), timesOrZero(f.y, r), timesOrZero(w, r));
        const float side = 0.0f <= normal.z ? 1.0f : -1.0f;
        const float inverse = 1.0f / mad(r, w, side);
        const float cycles = mad(turn, 0.15915494f, -trunc(0.15915494f * turn));
        float s, c;
        sincos((cycles - round(cycles)) * 6.2831855f, s, c);
        const float sx = side * normal.x;
        const float ay = timesOrZero(normal.y, inverse), ax = timesOrZero(normal.x, inverse), xy = ay * normal.x;
        tangent.x = mad(mad(ax, sx, -1.0f), c, -(xy * s));
        tangent.y = mad(side * xy, c, -(mad(ay, normal.y, -side) * s));
        tangent.z = mad(sx, c, -(normal.y * s));
    } else {
        const float2 a = mad(0.007843138f, float2(frame & 255u, (frame >> 8) & 255u), -1.0f);
        const float2 b = mad(0.015748031f, float2((frame >> 16) & 127u, (frame >> 23) & 127u), -1.0f);
        const float az = (1.0f - abs(a.x)) - abs(a.y), bz = (1.0f - abs(b.x)) - abs(b.y);
        const float2 af = folds(a, az), bf = folds(b, bz);
        const float ar = rsqrt(max(mad(az, az, mad(af.x, af.x, af.y * af.y)), TINY));
        const float br = rsqrt(max(mad(bz, bz, mad(bf.x, bf.x, bf.y * bf.y)), TINY));
        normal = float3(af.x * ar, af.y * ar, ar * az);
        tangent = float3(bf.x * br, bf.y * br, br * bz);
    }

    const float4 world = plus(m3, mad(m2, local.z, mad(m1, local.y, times(m0, local.x))));
    v.pos = mad(now3, world.w, mad(now2, world.z, mad(now1, world.y, times(now0, world.x))));
    v.t3 = world.xyz;
    const float4 before = q3 + mad(q2, local.z, mad(q1, local.y, q0 * local.x));
    const float4 was = mad(ago3, before.w, mad(ago2, before.z, mad(ago1, before.y, ago0 * before.x)));
    v.t10 = float4(picture.x * (was.x * 0.5f), picture.y * (-0.5f * was.y), was.zw);

    // Values the title has in half precision are rounded to it.
    const float3 n = 0.1f > mad(normal.z, normal.z, mad(normal.x, normal.x, normal.y * normal.y)) ? float3(0, 0, 1) : normal;
    const float3 turned = mad(m2.xyz, n.z, mad(m1.xyz, n.y, m0.xyz * n.x));
    v.t1 = f16tof32(f32tof16(rsqrt(max(mad(turned.z, turned.z, mad(turned.x, turned.x, turned.y * turned.y)), TINY)) * turned));
    v.t4.xyz = f16tof32(f32tof16(mad(tangent.z, m2.xyz, mad(m1.xyz, tangent.y, m0.xyz * tangent.x))));
    v.t4.w = ((frame >> 30) & 1u) ? -1.0f : 1.0f;
    v.t9 = sqrt(mad(m0.z, m0.z, mad(m0.y, m0.y, m0.x * m0.x)));

    v.t0.xy = float2(mad(rowU.x, uv.x, mad(rowU.y, uv.y, rowU.z)), mad(rowV.x, uv.x, mad(rowV.y, uv.y, rowV.z)));
    v.t0.zw = secondToo != 0.0f ? float2(mad(rowU.x, uv4.x, mad(rowU.y, uv4.y, rowU.z)), mad(rowV.x, uv4.x, mad(rowV.y, uv4.y, rowV.z))) : uv4;
    verts[tid] = v;
}
