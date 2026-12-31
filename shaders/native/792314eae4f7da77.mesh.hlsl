// 792314eae4f7da77, mesh. Two palette rows, four UV sets and three tangent frames.
// BINDS: 57c21e5923ad785c
// The translation lists t255,space1 but never creates a handle for it.
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 792314eae4f7da77.mesh.dxil shaders/native/792314eae4f7da77.mesh.hlsl
#include "ea2eadde55090b27.hlsli"

struct Vertex {
    precise float4 pos : SV_Position;
    float4 color : COLOR0;
    float4 mixMask : COLOR1;
    float4 tint : COLOR2;
    nointerpolation float4 layer : COLOR3;
    float4 uv : TEXCOORD0;
    float3 detail : TEXCOORD1;
    float scale : TEXCOORD9;
    nointerpolation float2 layerUV : TEXCOORD2;
    float3 world : TEXCOORD3;
#ifdef DISTANCE_FADE
    float fade : TEXCOORD10;
#endif
    float3 normal : TEXCOORD4;
    float3 tangent : TEXCOORD5;
    float3 bitangent : TEXCOORD6;
    float3 tangent1 : TEXCOORD7;
    float3 bitangent1 : TEXCOORD8;
    float3 tangent2 : TEXCOORD22;
    float3 bitangent2 : TEXCOORD23;
    float4 prev : TEXCOORD19;
};

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128]) {
    const uint zero = c[4].y;
    const uint2 draw = c[3 + zero].yz;
    const uint shift = (c[4 + zero].z >> 28) & 12;
    const uint3 a = (c[2 + zero].xyz >> 5) << 2;
    const uint4 meta = tables.Load4(a.x + 344), streams = tables.Load4(a.y + 4);
    const uint wCam = tables.Load(a.y + 20), wRow = tables.Load(a.x + 292), wK = tables.Load(a.z);
    const uint4 h = vertices_.Load4(0), aux = vertices_.Load4(44), lo = vertices_.Load4(96);
    const uint h16 = vertices_.Load(16);
    const uint4 more = vertices_.Load4(60);      // The layer's UV and, twelve bytes on, the third frame.
    const float4 scale = vertices_.Load<float4>(112);
    const uint2 head = promoted.Load2(shift);

    const Buf props = buf(meta.w), world = buf(streams.w), cam = cbv(wCam);
    const uint instance = buf(streams.x).L(20);
    const float fallback = row1(cbv(wK), 0);
    const uint slot = paletteSlot(meta.x, draw.y + 4);
    const Piece p = pieceAt(head, promoted.Load2(shift + 12 + (pieceOf(draw.x, group.x, head.x) << 4)), tid);

    const uint prop = props.L(min(instance * 48, LIMIT - props.base));
    const uint corners = promoted.Load(shift + p.triAt);
    const uint number = promoted.Load(min(shift + (p.vertexAt & 0x7ffffffc), LIMIT));
    SetMeshOutputCounts(p.nv, p.np);
    if (tid < p.np) tris[tid] = p.indicesOf(corners);
    if (tid >= p.nv) return;

    const uint vtx = p.vertex(number), width = paletteWidth(slot);
    const uint2 xyz = vertices_.Load2(place(h.x, vtx));
    const uint nw = vertices_.Load(place(h.z, vtx)), w1 = vertices_.Load(place(aux.x, vtx)), w2 = vertices_.Load(place(more.w, vtx));
    const uint4 first = colourWords(h.y, vtx);
    const uint mask = vertices_.Load(place(aux.y, vtx)), layer = vertices_.Load(place(aux.z, vtx));
    const uint2 u0 = uvWords(h.w, vtx), u1 = uvWords(h16, vtx);
    const uint2 u2 = uvWords(aux.w, vtx), u3 = uvWords(more.x, vtx);
    const float kept = keptRow(wRow, prop);
    const Rigid m = rigidFrom(world);
    const View before = viewAt(world, 64), now = viewAt(cam, 352), then = viewAt(cam, 416);
    const float2 jitter = row2(buf(streams.z), 68);

    const Rows rows = rowsOf(slot, width, kept, fallback);
    const float4 base = colourFrom(h.y, first), mix = unorms(mask);
    Vertex v;
    v.color = float4(rows.of(base.b), base.a);
    v.tint = float4(rows.nextOf(mask >> 24), base.a);
    v.mixMask = float4(mix.rg, base.rg);
    v.layer = unorms(layer);
    v.uv = float4(uvFrom(h.w, u0, scale.w), uvFrom(h16, u1, scale.w));
    v.detail = float3(uvFrom(aux.w, u2, scale.w), mix.b);
    v.layerUV = uvFrom(more.x, u3, scale.w);

    const float3 local = localFrom(xyz, lo, scale.xyz);
    v.world = m.origin + m.rotate(local);
#ifdef DISTANCE_FADE
    // The radius uses X, Y, Z order, unlike the frame normalization.
    const float radius = sqrt(mad(v.world.z, v.world.z, mad(v.world.y, v.world.y, v.world.x * v.world.x)));
    v.fade = saturate((radius - 3.0f) * 0.06666667f);
#endif
    v.pos = now.project(v.world);
    v.scale = sqrt(mad(m.x.z, m.x.z, mad(m.x.y, m.x.y, m.x.x * m.x.x)));
    v.prev = moved(then.project(before.project(local)), jitter);

    float3 n, t;
    framesFrom(nw, n, t);
    const float4 t1 = frameFrom(w1), t2 = frameFrom(w2);
    v.normal = unit(m.rotate(n));
    v.tangent = unit(m.rotate(t));
    v.bitangent = unitCrossed(v.tangent, v.normal, nw);
    v.tangent1 = unit(m.rotate(t1.xyz));
    v.bitangent1 = unit(crossed(v.tangent1, v.normal, t1.w));
    v.tangent2 = unit(m.rotate(t2.xyz));
    v.bitangent2 = unit(crossed(v.tangent2, v.normal, t2.w));
    verts[tid] = v;
}
