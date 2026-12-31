// da22b2adfd4f76d3, mesh. Two tangent frames, a clip plane and distance fades.
// BINDS: 61c30b48f019d267
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo da22b2adfd4f76d3.mesh.dxil shaders/native/da22b2adfd4f76d3.mesh.hlsl
#include "ea2eadde55090b27.hlsli"

struct Out {
    precise float4 pos : SV_Position;
    precise float4 plane : SV_ClipDistance0;
    float4 c0 : COLOR0;
    float4 c1 : COLOR1;
    float4 c2 : COLOR2;
    float c3 : COLOR3;
    float2 uv2 : TEXCOORD1;
    float fade : TEXCOORD15;
    float4 uv : TEXCOORD0;
    float3 normal : TEXCOORD2;
    float distanceFade : TEXCOORD16;
    float3 at : TEXCOORD3;
    float3 tangent : TEXCOORD4;
    float3 bitangent : TEXCOORD5;
    float3 tangent2 : TEXCOORD6;
    float3 bitangent2 : TEXCOORD7;
    float3 view : TEXCOORD8;
    float2 view2 : TEXCOORD10;
    float4 prev : TEXCOORD14;
};

float along(float3 v, float3 at) { return mad(v.z, at.z, mad(v.x, at.x, v.y * at.y)); }

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a1 = (c[2].y >> 5) << 2, shift = (c[4].z >> 28) & 12;
    const uint3 words = tables.Load3(a1 + 12);   // The mesh and, behind a word of no use here, the jitter.
    const uint2 views = tables.Load2(a1 + 32);   // The camera and the plane.
    const uint4 h = vertices_.Load4(0), h44 = vertices_.Load4(44), lo = vertices_.Load4(96);
    const uint h16 = vertices_.Load(16);
    const float4 scale = vertices_.Load<float4>(112);

    const Buf mesh = buf(words.x), cam = cbv(views.x);
    const float4 plane = row4(cbv(views.y), 0);
    const Piece p = tablePiece(mesh, group.x, tid);

    const uint corners = mesh.L(min(p.triAt, LIMIT - mesh.base));
    ByteAddressBuffer meshData = ResourceDescriptorHeap[mesh.slot];
    const uint number = meshData.Load(min(mesh.base + (p.vertexAt & 0x7ffffffc), LIMIT));
    SetMeshOutputCounts(p.nv, p.np);
    if (tid < p.np) tris[tid] = p.indicesOf(corners);
    if (tid >= p.nv) return;

    const uint vtx = p.vertex(number);
    const uint2 xyz = vertices_.Load2(place(h.x, vtx));
    const uint nw = vertices_.Load(place(h.z, vtx)), sw = vertices_.Load(place(h44.x, vtx));
    const uint4 first = colourWords(h.y, vtx);
    const uint col1 = vertices_.Load(place(h44.y, vtx)), col2 = vertices_.Load(place(h44.z, vtx));
    const uint2 u0 = uvWords(h.w, vtx), u1 = uvWords(h16, vtx), u2 = uvWords(h44.w, vtx);
    const Rigid m = rigidAt(shift), was = rigidAt(shift + 64);
    const View now = viewAt(cam, 352), then = viewAt(cam, 416);
    const float2 jitter = row2(buf(words.z), 68);

    Out v;
    v.uv = float4(uvFrom(h.w, u0, scale.w), uvFrom(h16, u1, scale.w));
    v.uv2 = uvFrom(h44.w, u2, scale.w);
    v.c0 = colourFrom(h.y, first);
    v.c1 = unorms(col1);
    v.c2 = unorms(col2);
    // Round(255 * unorm8(byte)) is the byte for every input, including 255.
    v.c2.z = (float)bits(col2, 16, 4) * 0.0666666701;
    v.c3 = (float)bits(col2, 20, 4) * 0.0666666701;

    const float3 local = localFrom(xyz, lo, scale.xyz);
    v.at = m.origin + m.rotate(local);
    v.pos = now.project(v.at);
    v.plane = float4(planeDistance(plane, v.pos), 0, 0, 0);
    // (Its origin comes first in the multiply chain, the current one's last.)
    v.prev = moved(then.project(mad(was.z, local.z, mad(was.y, local.y, mad(was.x, local.x, was.origin)))), jitter);

    float3 n, t;
    framesFrom(nw, n, t);
    const float4 second = frameFrom(sw);
    v.normal = m.rotate(n);
    v.tangent = m.rotate(t);
    v.tangent2 = m.rotate(second.xyz);
    v.bitangent = crossed(v.tangent, v.normal, (nw & 0x40000000) ? -1 : 1);
    v.bitangent2 = crossed(v.tangent2, v.normal, second.w);
    v.view = float3(along(v.tangent, v.at), along(v.bitangent, v.at), along(v.normal, v.at));
    v.view2 = float2(along(v.tangent2, v.at), along(v.bitangent2, v.at));

    // The two length calculations accumulate x and y in opposite orders.
    const float r2 = mad(v.at.z, v.at.z, mad(v.at.y, v.at.y, v.at.x * v.at.x));
    const float3 dir = v.at * rsqrt(max(r2, TINY));
    const float d = sqrt(r2) - 3;
    v.fade = saturate(mad(d, -0.0666666701, 1)) * (1 - v.c2.x);
    v.distanceFade = mad(0.200000003, abs(len2(dir)), 0.800000012 * saturate(0.0666666701 * d));
    verts[tid] = v;
}
