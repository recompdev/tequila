// ea2eadde55090b27, mesh. Two rows of a colour palette and two normalized tangent frames.
// BINDS: 57c21e5923ad785c
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo ea2eadde55090b27.mesh.dxil shaders/native/ea2eadde55090b27.mesh.hlsl
#include "ea2eadde55090b27.hlsli"

struct Out {
    precise float4 pos : SV_Position;
    float4 c0 : COLOR0;
    float4 c1 : COLOR1;
    float4 c2 : COLOR2;
    float4 uv : TEXCOORD0;
    float3 uv2 : TEXCOORD1;
    float scale : TEXCOORD9;
    float3 at : TEXCOORD3;
    float3 normal : TEXCOORD4;
    float3 tangent : TEXCOORD5;
    float3 bitangent : TEXCOORD6;
    float3 tangent2 : TEXCOORD7;
    float3 bitangent2 : TEXCOORD8;
    float4 prev : TEXCOORD19;
};

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, a2 = (c[2].z >> 5) << 2;
    const uint shift = (c[4].z >> 28) & 12;
    const uint4 meta = tables.Load4(a0 + 344), streams = tables.Load4(a1 + 4);
    const uint wCam = tables.Load(a1 + 20), wRow = tables.Load(a0 + 292), wK = tables.Load(a2);
    const uint4 h = vertices_.Load4(0), h44 = vertices_.Load4(44), lo = vertices_.Load4(96);
    const uint h16 = vertices_.Load(16);
    const float4 scale = vertices_.Load<float4>(112);
    const uint2 head = promoted.Load2(shift);

    const Buf props = buf(meta.w), world = buf(streams.w), cam = cbv(wCam);
    const uint instance = buf(streams.x).L(20);
    const float fallback = row1(cbv(wK), 0);
    const uint slot = paletteSlot(meta.x, c[3].z + 4);
    const Piece p = pieceAt(head, promoted.Load2(shift + 12 + (pieceOf(c[3].y, group.x, head.x) << 4)), tid);

    const uint prop = props.L(min(instance * 48, LIMIT - props.base));
    const uint corners = promoted.Load(shift + p.triAt);
    const uint number = promoted.Load(min(shift + (p.vertexAt & 0x7ffffffc), LIMIT));
    SetMeshOutputCounts(p.nv, p.np);
    if (tid < p.np) tris[tid] = p.indicesOf(corners);
    if (tid >= p.nv) return;

    const uint vtx = p.vertex(number), width = paletteWidth(slot);
    const uint2 xyz = vertices_.Load2(place(h.x, vtx));
    const uint nw = vertices_.Load(place(h.z, vtx)), sw = vertices_.Load(place(h44.x, vtx));
    const uint4 first = colourWords(h.y, vtx);
    const uint mask = vertices_.Load(place(h44.y, vtx));
    const uint2 u0 = uvWords(h.w, vtx), u1 = uvWords(h16, vtx), u2 = uvWords(h44.w, vtx);
    const float kept = keptRow(wRow, prop);
    const Rigid m = rigidFrom(world);
    const View before = viewAt(world, 64), now = viewAt(cam, 352), then = viewAt(cam, 416);
    const float2 jitter = row2(buf(streams.z), 68);

    const Rows rows = rowsOf(slot, width, kept, fallback);
    const float4 col = colourFrom(h.y, first), col1 = unorms(mask);
    Out v;
    v.c0 = float4(rows.of(col.z), col.w);
    v.c1 = float4(col1.xy, col.xy);
    v.c2 = float4(rows.nextOf(mask >> 24), col.w);
    v.uv = float4(uvFrom(h.w, u0, scale.w), uvFrom(h16, u1, scale.w));
    v.uv2 = float3(uvFrom(h44.w, u2, scale.w), col1.z);

    const float3 local = localFrom(xyz, lo, scale.xyz);
    v.scale = sqrt(mad(m.x.z, m.x.z, mad(m.x.y, m.x.y, m.x.x * m.x.x)));
    v.at = m.origin + m.rotate(local);
    v.pos = now.project(v.at);
    v.prev = moved(then.project(before.project(local)), jitter);

    float3 n, t;
    framesFrom(nw, n, t);
    const float4 second = frameFrom(sw);
    v.normal = unit(m.rotate(n));
    v.tangent = unit(m.rotate(t));
    v.tangent2 = unit(m.rotate(second.xyz));
    v.bitangent = unitCrossed(v.tangent, v.normal, nw);
    v.bitangent2 = unit(crossed(v.tangent2, v.normal, second.w));
    verts[tid] = v;
}
