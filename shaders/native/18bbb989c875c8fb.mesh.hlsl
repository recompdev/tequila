// 18bbb989c875c8fb, mesh. Four weighted bones and both texture frames.
// BINDS: 1ba8627acbc9b0ea
// Same streams as boned.hlsli, with the form-0 row packing and stride table.
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 18bbb989c875c8fb.mesh.dxil shaders/native/18bbb989c875c8fb.mesh.hlsl
cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer strides : register(t255, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer bones_ : register(t0, space2);
#include "things.hlsli"

static const uint Limit = 0x7fffffc0u;

uint word(Buf b, uint offset)
{
    return b.L(min(offset, Limit - b.base));
}

// Decode both signed halves together. Scaling the signed value directly
// gives the same rounding as restoring the sign after scaling its magnitude.
float2 texcoords(uint header, uint2 pair, float scale)
{
    if ((header & 15) == 2) return asfloat(pair);
    int2 uv = asint(uint2(pair.x << 16, pair.x)) >> 16;
    float2 f = float2(uv);
    precise float2 scaled = f * 3.05175781e-05f + f * 9.31350996e-10f;
    return scale * select(uv <= -32767, -1.0f, select(uv >= 32767, 1.0f, scaled));
}

float3 secondDirection(uint packed)
{
    uint3 u = uint3(packed, packed >> 10, packed >> 20) & 1023;
    float3 f = float3(u);
    precise float3 scaled = f * 0.0009765625f + f * 9.54606548e-07f;
    return mad(select(u == 1023, 1.0f, scaled), 2.0f, -1.0f);
}

// The same two float3 rows supply all three transformed UV sets. Coalesce
// the reads for complete rows, keeping per-word clamps for short views.
float3 uvRow(Buf b, uint offset, uint stride)
{
    if ((stride == 0 || stride >= 12) && offset <= Limit - b.base - 8)
        return asfloat(b.L3(offset));
    return asfloat(uint3(word(b, offset), word(b, offset + 4), word(b, offset + 8)));
}

struct Pose {
    float4 x, y, z;
};

Pose poseAt(uint bone, uint shift)
{
    uint start = bone * 48;
    Pose p;
    p.x = bones_.Load<float4>(shift + min(start,      Limit - shift));
    p.y = bones_.Load<float4>(shift + min(start + 16, Limit - shift));
    p.z = bones_.Load<float4>(shift + min(start + 32, Limit - shift));
    return p;
}

// Match the depth pass through the current pose and projection. The
// previous pose uses fused multiply-adds for the motion vector.
struct Out {
    precise float4 pos : SV_Position;
    HALF4 c0 : COLOR0;
    HALF4 c1 : COLOR1;
    nointerpolation uint c3 : COLOR3;
    nointerpolation uint t20 : TEXCOORD20;
    // Preserve both terms of the signed-normalized UV conversion.
    precise float4 t0 : TEXCOORD0;
    precise float2 t1 : TEXCOORD1;
    precise float2 t2 : TEXCOORD2;
    HALF3 t3 : TEXCOORD3;
    HALF3 t4 : TEXCOORD4;
    HALF3 t13 : TEXCOORD13;
    HALF4 t5 : TEXCOORD5;
    HALF4 t6 : TEXCOORD6;
    HALF3 t7 : TEXCOORD7;
    HALF3 t8 : TEXCOORD8;
#if defined(LARP_SUN_BLOCK) || defined(PACKED_HALVES)
    // larp-pack defines LARP_SUN_BLOCK for every build. Its interface
    // check matches interpolation modes and allows registers to move.
    float3 t10 : TEXCOORD10;
    float t22 : TEXCOORD22;
#else
    // The standalone swap needs 22 in 13.w beside 10. Without a separate
    // packing group DXC puts it in 6.w. Raster interpolation comes from PS.
    centroid float3 t10 : TEXCOORD10;
    centroid float t22 : TEXCOORD22;
#endif
    float4 t19 : TEXCOORD19;
};

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    // ---- The tables, and the heads of the vertex buffer's streams.
    const uint zero = c[4].y;
    const uint3 a = (c[2 + zero].xyz >> 5) << 2;
    const uint a0 = a.x, a1 = a.y, a2 = a.z;
    const uint cmd = c[3 + zero].y, bs = (c[4 + zero].z >> 28) & 12;
    const uint wUvs = tables.Load(a0 + 192), wTypes = tables.Load(a0 + 320), wFade = tables.Load(a0 + 340), wList = tables.Load(a0 + 344), wProps = tables.Load(a0 + 356);
    const uint4 w0 = tables.Load4(a1), w5 = tables.Load4(a1 + 20); const uint wCam = tables.Load(a1 + 36), wK = tables.Load(a2);
    const uint4 h0 = vertices_.Load4(0), h44 = vertices_.Load4(44); const uint hUv1 = vertices_.Load(16), hUv3 = vertices_.Load(60);
    const uint3 skin = vertices_.Load3(24);
    const uint hBone = skin.z;
    const uint4 vbMin = vertices_.Load4(96); const float4 vbScale = asfloat(vertices_.Load4(112));

    // ---- What needs a word.
    const Buf what = buf(w0.x), mesh = buf(w5.x), world = buf(w5.z), shades = buf(w5.w), mats = buf(w0.w), cam = cbv(wCam), types = buf(wTypes), props = buf(wProps);
    const uint gid = group.x & 33554431u; uint piece;
    const uint2 head = mesh.L2(0);
    if ((cmd & 268435456u) != 0) { Buffer<float4> pieces = ResourceDescriptorHeap[cmd & 1023]; piece = WaveReadLaneFirst(asuint(pieces[((cmd >> 6) & 2097136u) + gid].x)) & 65535u; }
    else piece = (head.x & 131071u) > gid ? gid : 0;
    const uint prop = buf(w0.z).L(20) * 48;
    const uint2 boneBase = what.L2(48); const uint listAt = what.L(116), listOf = what.L(84), shadeBase = shades.L(1024);
    const float3 k180 = asfloat(cbv(wK).L3(180));

    // ---- The piece.
    const uint idxHead = ((head.x << 4) & 2097136u) | 12u;
    const uint descAt = ((piece << 4) | 12u) + mesh.base;
    ByteAddressBuffer meshData = ResourceDescriptorHeap[mesh.slot];
    const uint2 desc = uint2(meshData.Load(min(descAt, Limit)), meshData.Load(min(descAt + 4, Limit)));
    const uint nv = (desc.x & 127) + 1, np = bits(desc.x, 7, 7) + 1;
    const uint type = (word(props, prop + 36) >> 16) * 1580;
    const uint matrixBase = (word(props, prop | 4) >> 16) * 96;

    const uint vAt = (tid << 1) + (((((desc.x << 2) & 65536u) | (desc.y & 65535u)) << 1) + idxHead) + (head.y << 2);
    const uint vWord = meshData.Load(min((vAt & 0x7ffffffcu) + mesh.base, Limit)), vtx = (vAt & 2) != 0 ? vWord >> 16 : vWord & 65535u;
    const uint triAt = ((((desc.x << 1) & 65536u) | (desc.y >> 16)) + tid) * 4 + idxHead;
    ByteAddressBuffer typeData = ResourceDescriptorHeap[types.slot];
    const uint mode = typeData.Load(min(types.base + type + 944, Limit));
    // The triangle's word starts with the vertex's, not behind the branch: one wait less. Threads
    // without a triangle read on within the view and use nothing of it.
    const uint tri = word(mesh, triAt);
    SetMeshOutputCounts(nv, np);
    if (tid < np) {
        const uint3 t = uint3(tri & 127, bits(tri, 7, 7), bits(tri, 14, 7));
        tris[tid] = all(t < nv) ? t : uint3(0, 0, 0);
    }
    if (tid >= nv) return;

    float3 u0 = float3(1, 0, 0), u1 = float3(0, 1, 0);
    if (!(k180.x < 0)) {
        const Buf uvs = buf(wUvs);
        const uint stride = strides.Load(uvs.slot * 4) & 0x3fffffffu;
        const uint offset = matrixBase + uint(k180.x) * 12;
        u0 = uvRow(uvs, offset, stride);
        u1 = uvRow(uvs, offset + 48, stride);
    }

    // ---- The vertex, all of it.
    const uint2 boneWord = vertices_.Load2(place(hBone, vtx)); const uint weightWord = vertices_.Load(place(skin.x, vtx));
    const uint2 pw = vertices_.Load2(place(h0.x, vtx)); const uint4 cw = vertices_.Load4(place(h0.y, vtx)); const uint nw = vertices_.Load(place(h0.z, vtx));
    const uint2 uw0 = vertices_.Load2(place(h0.w, vtx)), uw1 = vertices_.Load2(place(hUv1, vtx)), uw2 = vertices_.Load2(place(h44.w, vtx)), uw3 = vertices_.Load2(place(hUv3, vtx));
    const uint sw = vertices_.Load(place(h44.x, vtx)), c1w = vertices_.Load(place(h44.y, vtx)), c2w = vertices_.Load(place(h44.z, vtx));

    // ---- What hangs on it: which bone, which shade, which material.
    uint4 bone; float4 much; fourBones(hBone, boneWord, weightWord, bone, much);
    const float4 col = (h0.y & 15) == 6 ? float4(unorm8(cw.x & 255), unorm8(bits(cw.x, 8, 8)), unorm8(bits(cw.x, 16, 8)), unorm8(cw.x >> 24)) : asfloat(cw);
    const float4 col1 = float4(unorm8(c1w & 255), unorm8(bits(c1w, 8, 8)), unorm8(bits(c1w, 16, 8)), unorm8(c1w >> 24));
    const uint part = (uint)(255 * col.w), mat = (uint)(255 * col1.w); const Buf list = buf(wList);
    if (listAt != 0xffffffffu) {
        const uint4 want = listOf + bone, o = listAt + ((want >> 2) & 1020);
        const uint4 listed = uint4(word(list, o.x), word(list, o.y), word(list, o.z), word(list, o.w));
        // Only the low 12 bits of each remapped bone reach the pose table.
        const uint4 bit = 1u << (want & 15u);
        const uint4 rank = countbits(listed & (bit - 1u));
        bone = select((listed & bit) != 0, (listed >> 16) + rank + 1u, 0u);
    }
    const uint ownAt = types.base + type + 876 + ((part >> 3) & 0x1ffffffcu);
    const uint own = typeData.Load(min(ownAt, Limit)) & (1u << (part & 31));
    const uint shadeAt = word(shades, part << 2), matWord = word(mats, (mat << 4) + 12);
    bone &= 4095;
    const uint shade = 256 > shadeAt ? shadeAt : 0;

    // ---- The bones, and what only the end needs.
    const Pose first = poseAt(boneBase.x + bone.x, bs);
    const Pose previous = poseAt(boneBase.y + bone.x, bs);
    float4 b0 = first.x * much.x, b1 = first.y * much.x, b2 = first.z * much.x;
    float4 d0 = previous.x * much.x, d1 = previous.y * much.x, d2 = previous.z * much.x;
    // fourBones stops the weights at the first zero. Fetch each remaining
    // pair of poses only for vertices that use that influence.
    [unroll] for (uint j = 1; j < 4; ++j) {
        if (much[j] != 0) {
            const Pose now = poseAt(boneBase.x + bone[j], bs);
            const Pose old = poseAt(boneBase.y + bone[j], bs);
            b0 = much[j] * now.x + b0;
            b1 = much[j] * now.y + b1;
            b2 = much[j] * now.z + b2;
            d0 = mad(old.x, much[j], d0);
            d1 = mad(old.y, much[j], d1);
            d2 = mad(old.z, much[j], d2);
        }
    }
    const uint fade = word(buf(wFade), (shadeBase + (shade & 255)) * 100 + 52);
    const float3 m0 = asfloat(world.L3(0)), m1 = asfloat(world.L3(16)), m2 = asfloat(world.L3(32)), m3 = asfloat(world.L3(48));
    const float4 n0 = asfloat(world.L4(64)), n1 = asfloat(world.L4(80)), n2 = asfloat(world.L4(96)), n3 = asfloat(world.L4(112));
    const float4 p0 = asfloat(cam.L4(352)), p1 = asfloat(cam.L4(368)), p2 = asfloat(cam.L4(384)), p3 = asfloat(cam.L4(400)), q0 = asfloat(cam.L4(416)), q1 = asfloat(cam.L4(432)), q2 = asfloat(cam.L4(448)), q3 = asfloat(cam.L4(464));
    const float2 jitter = asfloat(buf(w5.y).L2(68));

    // ---- Where it is, now and in the frame before.
    const float px = vbScale.x * (float)(pw.x >> 8) + asfloat(vbMin.x), py = vbScale.y * (float)((pw.x & 255) | ((pw.y << 8) & 16776960u)) + asfloat(vbMin.y), pz = vbScale.z * (float)(pw.y >> 16) + asfloat(vbMin.z);
    const float3 local = vbMin.w == 0 ? float3(pz, py, px) : vbMin.w == 1 ? float3(py, pz, px) : float3(px, py, pz);
#define ON_BONE(b) (b.w + ((b.z * local.z) + ((b.y * local.y) + (local.x * b.x))))
    const float3 r = float3(ON_BONE(b0), ON_BONE(b1), ON_BONE(b2)), o = float3(dot3(d0.xyz, local) + d0.w, dot3(d1.xyz, local) + d1.w, dot3(d2.xyz, local) + d2.w);
    const float3 at = m3 + ((m2 * r.z) + ((m1 * r.y) + (m0 * r.x)));
    const float4 was = n3 + mad(n2, o.z, mad(n1, o.y, n0 * o.x)), clip = mad(q3, was.w, mad(q2, was.z, mad(q1, was.y, q0 * was.x)));

    // ---- Its directions.
    float3 N, T; directions(nw, N, T);
    const float3 U = secondDirection(sw);
    const float side = (nw & 1073741824u) != 0 ? -1 : 1;
#define ALONG_BONE(v) float3(dot3(b0.xyz, v), dot3(b1.xyz, v), dot3(b2.xyz, v))
#define IN_WORLD(v) unit(mad(m2, v.z, mad(m1, v.y, m0 * v.x)))
    const float3 nb = ALONG_BONE(N), tb = ALONG_BONE(T), ub = ALONG_BONE(U);
    precise float3 nw3 = IN_WORLD(nb), tw = IN_WORLD(tb), bt = unit(crossed(tw, nw3, side));

    precise float turn = turnOf(tb, nb, ub, side);

    const float2 uv0 = texcoords(h0.w, uw0, vbScale.w), uv1 = texcoords(hUv1, uw1, vbScale.w), uv2 = texcoords(h44.w, uw2, vbScale.w);
#define PLACED(uv) float2(mad(k180.y, u0.z, mad(u0.x, uv.x, u0.y * uv.y)), mad(k180.z, u1.z, mad(u1.x, uv.x, u1.y * uv.y)))
    Out v;
    v.pos = p3 + ((p2 * at.z) + ((p1 * at.y) + (p0 * at.x)));
    v.c0 = halves(float4(mode == 2 ? float3(unorm8(c2w & 255), unorm8(bits(c2w, 8, 8)), unorm8(bits(c2w, 16, 8))) : mode == 1 ? col1.xyz : col.xyz, mode == 1 ? col1.w : mode == 0 ? col.w : saturate(f16tof32(fade >> 16) + saturate(N.z))));
    v.c1 = halves(float4(col1.xyz, 0));
    v.c3 = (mat << 8) | shade | (own != 0 ? 4278190080u : (matWord << 24) + 4278190080u) | (own != 0 ? 16711680u : 16711680u & (16711680u + (16711680u & (matWord << 8))));
    v.t20 = 0;
    v.t0 = float4(PLACED(uv0), PLACED(uv1));
    v.t1 = PLACED(uv2);
    v.t2 = texcoords(hUv3, uw3, vbScale.w);
    v.t3 = halves(at);
    v.t4 = halves(nw3);
    v.t13 = halves(N);
    v.t5 = halves(float4(tw, side));
    v.t6 = halves(float4(bt, turn));
    precise float3 uw = IN_WORLD(ub);
    const uint sw2 = sw >> 30; const float fs = (float)sw2;
    v.t7 = halves(uw);
    precise float side2 = mad(select(sw2 == 3, 1.0f, fs * 0.33203125 + fs * 0.00130208337), 2, -1);
    precise float3 bitangent2 = unit(crossed(uw, nw3, side2));
    v.t8 = halves(bitangent2);
    v.t10 = local;
    v.t22 = 0;
    v.t19 = float4(jitter.x * (clip.x * 0.5), jitter.y * (-0.5 * clip.y), clip.z, clip.w);
    verts[tid] = v;
}
