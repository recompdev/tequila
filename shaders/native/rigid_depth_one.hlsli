// The depth of one rigid thing a draw, one piece of its mesh a group: the title's MS_VS_CascadeShadows_draw and
// MS_VS_Transform_PositionOnly. An entry says
//   STREAM         the register of the vertices
//   COMMAND        the word that says where the draw's list of pieces is, if it has one
//   SHIFTS         the word with the byte shifts of the raw views
//   CAMERA         the camera's entry in table 1. Without it, camera and matrix are root views (b128, t128)
//   WHOLE_WORLD    the thing's matrix has four columns
//   LISTED         the draw's list names a thing with each piece; the entry of the things' numbers in table 1
//   TEXTURED       a texture coordinate and a colour are handed on, too
#include "rigid.hlsli"

ByteAddressBuffer mesh : register(t0, space2);
#ifdef CAMERA
ByteAddressBuffer world : register(t1, space2);
#define WORLD_AT ((SHIFTS >> 26) & 12)
#else
ByteAddressBuffer world : register(t128, space1);
#define WORLD_AT ((SHIFTS & 3) << 2)
cbuffer Camera : register(b128, space1) { float4 camera[26]; }
#endif

struct Out {
    precise float4 pos : SV_Position;
#ifdef TEXTURED
    float2 uv : TEXCOORD0;
    float4 colour : COLOR0;
#endif
};

[numthreads(LANES, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint shift = (SHIFTS >> 28) & 12, gid = group.x & 33554431u;
    const uint2 head = mesh.Load2(shift);
    const uint4 h = vertices_.Load4(0);
    const float4 lo = vertices_.Load<float4>(96), scale = vertices_.Load<float4>(112);
    Rows m, v;
#ifdef CAMERA
    const Buf cam = cbv(tables.Load(((c[2].y >> 5) << 2) + CAMERA * 4));
#endif
#ifdef LISTED
    const Buf ids = buf(tables.Load(((c[2].y >> 5) << 2) + LISTED * 4));
#elif defined(WHOLE_WORLD)
    m.x = world.Load<float4>(WORLD_AT);
    m.y = world.Load<float4>(WORLD_AT + 16);
    m.z = world.Load<float4>(WORLD_AT + 32);
    m.w = world.Load<float4>(WORLD_AT + 48);
#else
    m.x = float4(world.Load<float3>(WORLD_AT), 0);
    m.y = float4(world.Load<float3>(WORLD_AT + 16), 0);
    m.z = float4(world.Load<float3>(WORLD_AT + 32), 0);
    m.w = float4(world.Load<float3>(WORLD_AT + 48), 1);
#endif
#ifdef CAMERA
    v.x = asfloat(cam.L4(352));
    v.y = asfloat(cam.L4(368));
    v.z = asfloat(cam.L4(384));
    v.w = asfloat(cam.L4(400));
#else
    v.x = camera[22];
    v.y = camera[23];
    v.z = camera[24];
    v.w = camera[25];
#endif

    uint piece = gid, thing = 0;
    [branch] if (COMMAND & 268435456u) {
        Buffer<float4> list = ResourceDescriptorHeap[COMMAND & 1023];
        const uint item = WaveReadLaneFirst(asuint(list[((COMMAND >> 6) & 2097136u) + gid].x));
        piece = item & 65535u;
        thing = item >> 16;
    } else {
#ifdef LISTED
        piece = gid % (head.x & 131071u);
        thing = gid / (head.x & 131071u);
#else
        piece = gid < (head.x & 131071u) ? gid : 0;
#endif
    }
#ifdef LISTED
    const uint2 desc = mesh.Load2(min(12 + (piece << 4), LIMIT - shift) + shift);
    const uint at = ((ids.L(min(thing * 24, LIMIT - ids.base)) & 255) << 7) + WORLD_AT;
    m = seenFrom(world.Load<float4>(at), world.Load<float4>(at + 16), world.Load<float4>(at + 32), asfloat(cam.L4(208)));
#else
    const uint2 desc = mesh.Load2(shift + 12 + (piece << 4));
#endif

    const Piece p = pieceFrom(head, desc);
    uint outside = 15;
    uint4 corners = 0;
    Out o[TURNS];
    uint k;
    [branch] if (!beyond(m, v, lo, scale.xyz)) {
        // A thread's four triangles, and the numbers of its four vertices.
        const uint first = p.vertexAt + (tid << 3);
        corners = mesh.Load4(shift + p.triAt + (tid << 4));
        const uint3 words = mesh.Load3(shift + (first & ~3u));
        const uint2 numbers = (first & 2) ? (words.xy >> 16) | (words.yz << 16) : words.xy;
        uint2 xyz[TURNS];
#ifdef TEXTURED
        uint4 colour[TURNS];
        uint2 uv[TURNS];
#endif
        [unroll] for (k = 0; k < TURNS; k++) {
            // (Vertex 0 where there is none, for no place is safe to read but a vertex's.)
            const uint vtx = tid * TURNS + k < p.nv ? (numbers[k >> 1] >> ((k & 1) << 4)) & 65535u : 0;
            xyz[k] = xyzWords(h.x, vtx);
#ifdef TEXTURED
            colour[k] = colourWords(h.y, vtx);
            uv[k] = uvWords(h.w, vtx);
#endif
        }
        [unroll] for (k = 0; k < TURNS; k++) {
            const float3 q = localFrom(xyz[k], lo, scale.xyz);
#ifdef WHOLE_WORLD
            const float4 at = m.w + mad(m.z, q.z, mad(m.y, q.y, m.x * q.x));
            precise float4 clip = mad(v.w, at.w, mad(v.z, at.z, mad(v.y, at.y, v.x * at.x)));
#else
            const float3 at = m.w.xyz + mad(m.z.xyz, q.z, mad(m.y.xyz, q.y, m.x.xyz * q.x));
            precise float4 clip = v.w + mad(v.z, at.z, mad(v.y, at.y, v.x * at.x));
#endif
            o[k].pos = clip;
#ifdef TEXTURED
            o[k].uv = uvFrom(h.w, uv[k], scale.w);
            o[k].colour = colourFrom(h.y, colour[k]);
#endif
            if (tid * TURNS + k < p.nv) outside &= sidesOf(clip);
        }
    }
    const bool none = WaveActiveBitAnd(outside) != 0;
    SetMeshOutputCounts(none ? 0 : p.nv, none ? 0 : p.np);
    if (none) return;
    [unroll] for (k = 0; k < TURNS; k++) {
        const uint i = tid * TURNS + k;
        if (i < p.np) tris[i] = indicesOf(corners[k], p.nv);
        if (i < p.nv) verts[i] = o[k];
    }
}
