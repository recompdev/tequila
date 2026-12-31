// 87bf9e3f2bf2f052, compute: as 764ca63daec9c616, for meshes whose vertices a pass before has bent to their bones. A group is
// one meshlet. It is worked out from its vertices, and is left out if none lies within the lamp's reach, the planes and the
// view, if no triangle faces the light, or if it lies behind what was drawn.
// BINDS: 44fe5e03144f35ac
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 87bf9e3f2bf2f052.compute.dxil shaders/native/87bf9e3f2bf2f052.compute.hlsl
//
// It keeps the meshlets that the pack's program keeps. That one finds the box around the vertices in seven steps with a
// barrier between them; here a wave does, and the waves meet once. The triangles are looked at while the vertices are, and
// one lane asks what was drawn.
struct RootWords { uint4 row[3]; };
ConstantBuffer<RootWords> root : register(b0);
ByteAddressBuffer sizes : register(t255, space1);
ByteAddressBuffer places : register(t253, space1);
ByteAddressBuffer screen : register(t128, space1);
ByteAddressBuffer view : register(t0, space2);
Texture2D<float> farthest : register(t1, space2);
RWByteAddressBuffer counts : register(u0, space2);
RWBuffer<float4> survivors : register(u1, space2);

#include "shadow_cull.hlsli"

groupshared float3 corners[128];
groupshared uint anyIn, anyFront, leastX, leastY, mostX, mostY, mostZ;

// Floats as numbers that sort the same way
uint sortable(float v) { uint u = asuint(v); return (u & 0x80000000u) != 0u ? ~u : u | 0x80000000u; }
float unsorted(uint k) { return asfloat((k & 0x80000000u) != 0u ? k & 0x7fffffffu : ~k); }

// "raw" is a constant at both calls.
void gather(bool raw, uint items, uint itemsPlace, uint3 lists, uint group, out uint4 r, out uint start, out uint meshlet, out float4 a, out float4 b, out float4 c)
{
    uint picked = one(raw, items, itemsPlace, lists.z + (group << 2u));
    uint record = lists.x + (picked & 65535u) * 24u;
    meshlet = picked >> 16u;
    r = four(raw, items, itemsPlace, record);
    start = one(raw, items, itemsPlace, record + 16u);
    uint at = lists.y + (r.y & 0x00ffffffu) * 48u;
    a = asfloat(four(raw, items, itemsPlace, at));
    b = asfloat(four(raw, items, itemsPlace, at + 16u));
    c = asfloat(four(raw, items, itemsPlace, at + 32u));
}

[numthreads(128, 1, 1)]
void main(uint3 gid : SV_GroupID, uint lane : SV_GroupIndex)
{
    if (lane == 0u) { anyIn = 0u; anyFront = 0u; leastX = leastY = 0xffffffffu; mostX = mostY = mostZ = 0u; }
    uint own = (root.row[2].w >> 28u) & 12u;
    uint mode = root.row[1].y;
    uint3 lists = view.Load3(own);
    float4 v0 = asfloat(view.Load4(12u + own)), v1 = asfloat(view.Load4(28u + own)), v2 = asfloat(view.Load4(44u + own)), v3 = asfloat(view.Load4(60u + own));
    float4 p0 = asfloat(view.Load4(76u + own)), p1 = asfloat(view.Load4(92u + own)), p2 = asfloat(view.Load4(108u + own)), p3 = asfloat(view.Load4(124u + own));
    float4 ball = asfloat(view.Load4(244u + own));
    uint many = view.Load(452u + own);
    float2 pixels = asfloat(screen.Load2(68u + ((root.row[2].w & 3u) << 2u)));
    uint3 mips;
    farthest.GetDimensions(0u, mips.x, mips.y, mips.z);
    uint items = min(root.row[1].z & 0x07ffffffu, SLOTS), itemsPlace = places.Load(items << 2u), itemsSize = sizes.Load(items << 2u);
    uint4 r;
    uint start, meshletIndex;
    float4 a, b, c;
    [branch] if ((itemsSize & 0x3fffffffu) != 0u) gather(true, items, itemsPlace, lists, gid.x + root.row[2].z, r, start, meshletIndex, a, b, c);
    else gather(false, items, itemsPlace, lists, gid.x + root.row[2].z, r, start, meshletIndex, a, b, c);
    uint how = r.x >> 24u;

    uint streamSlot = min((r.w & 0x03000000u) == 0u ? root.row[1].w & 0x07ffffffu : root.row[2].x & 0x07ffffffu, SLOTS);
    uint streamPlace = places.Load(streamSlot << 2u);
    uint mesh = min(r.x & 0x00ffffffu, SLOTS), meshPlace = places.Load(mesh << 2u), meshSize = sizes.Load(mesh << 2u);
    ByteAddressBuffer m = ResourceDescriptorHeap[mesh];
    uint2 meshlet = m.Load2(((meshletIndex << 4u) | 12u) + meshPlace), head = m.Load2(meshPlace);
    if ((meshSize & 0x3fffffffu) == 0u) { meshlet = two(false, mesh, 0u, (meshletIndex << 4u) | 12u); head = two(false, mesh, 0u, 0u); }

    uint last = meshlet.x & 127u, triangles = bits(meshlet.x, 7u, 7u) + 1u;
    uint table = ((head.x << 4u) & 0x001ffff0u) | 12u;
    uint at = (min(last, lane) << 1u) + ((table + (head.y << 2u)) + ((((meshlet.x << 2u) & 0x00010000u) | (meshlet.y & 65535u)) << 1u));
    uint pair = m.Load(min((0x7ffffffcu & at) + meshPlace, END));
    uint vertex = (at & 2u) != 0u ? pair >> 16u : pair & 65535u;
    uint face = 0u;
    bool looks = lane < triangles && (how & 1u) != 0u;
    if (looks) face = m.Load(reach(meshPlace, (((((meshlet.x << 1u) & 0x00010000u) | (meshlet.y >> 16u)) + lane) << 2u) + table));

    ByteAddressBuffer stream = ResourceDescriptorHeap[streamSlot];
    uint from = ((r.w << 4u) & 0x0ffffff0u) + 32u + streamPlace;
    float3 p;
    bool none;
    [branch] if ((r.w & 0x20000000u) != 0u)
    {
        uint3 w = stream.Load3(vertex * 12u + from);
        p = asfloat(w);
        none = (w.x & w.y & w.z) == 0xffffffffu;
    }
    else if ((r.w & 0x10000000u) != 0u)
    {
        uint w = stream.Load(vertex * 4u + from);
        p = mad(0.0058651026f, float3(w & 1023u, bits(w, 10u, 10u), bits(w, 20u, 10u)), -3.0f);
        none = w == 0xffffffffu;
    }
    else
    {
        uint2 w = stream.Load2(vertex * 8u + from);
        p = float3(mad(3.576279e-07f, float2(w.x >> 8u, (w.x & 255u) | ((w.y << 8u) & 0x00ffff00u)), -3.0f), mad(9.155413e-05f, float(w.y >> 16u), -3.0f));
        none = (w.x & w.y) == 0xffffffffu;
    }
    if (none) p = 0.0f;
    p = float3(a.w, b.w, c.w) + mad(c.xyz, p.z, mad(b.xyz, p.y, a.xyz * p.x));
    float4 e = v3 + mad(v2, p.z, mad(v1, p.y, v0 * p.x));
    float4 q = mad(p3, e.w, mad(p2, e.z, mad(p1, e.y, p0 * e.x)));
    corners[lane] = q.xyw;
    precise float over = 1.0f / q.w;
    float3 screenAt = float3(zeroed(q.x, over), zeroed(q.y, over), zeroed(q.z, over));

    bool within = true;
    if ((mode & 0x10000000u) != 0u && !(ball.w <= 0.0f)) within = size(p - ball.xyz) < abs(ball.w);
    if ((mode & 0x08000000u) != 0u && many != 0u)
        [loop] for (uint i = 0u; i < min(many, 4096u); i += 4u)
        {
            float4 plane[4];
            uint j;
            [unroll] for (j = 0u; j < 4u; j++) plane[j] = asfloat(view.Load4(260u + ((i + j) << 4u) + own));
            [unroll] for (j = 0u; j < 4u; j++)
                within = (i + j >= many || 0.0f <= mad(plane[j].x, p.x, mad(plane[j].y, p.y, mad(plane[j].z, p.z, plane[j].w)))) && within;
        }
    if ((how & 2u) != 0u) within = within && 0.0f < screenAt.z && abs(screenAt.y) < 1.0f && abs(screenAt.x) < 1.0f;
    GroupMemoryBarrierWithGroupSync();

    bool front = false;
    if (looks)
    {
        float3 f = corners[face & 127u], g = corners[bits(face, 7u, 7u)], h = corners[bits(face, 14u, 7u)];
        float s = mad(mad(h.y, g.x, -(h.x * g.y)), f.z, -(mad(h.z, g.x, -(h.x * g.z)) * f.y));
        front = 0.0f < mad(mad(h.z, g.y, -(h.y * g.z)), f.x, s);
    }
    bool pyramid = (how & 4u) != 0u;
    within = WaveActiveAnyTrue(within);
    front = WaveActiveAnyTrue(front);
    float2 low = 0.0f;
    float3 high = 0.0f;
    if (pyramid) { low = WaveActiveMin(screenAt.xy); high = WaveActiveMax(screenAt); }
    if (WaveIsFirstLane())
    {
        if (within) InterlockedOr(anyIn, 1u);
        if (front) InterlockedOr(anyFront, 1u);
        if (pyramid)
        {
            InterlockedMin(leastX, sortable(low.x)); InterlockedMin(leastY, sortable(low.y));
            InterlockedMax(mostX, sortable(high.x)); InterlockedMax(mostY, sortable(high.y)); InterlockedMax(mostZ, sortable(high.z));
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (lane == 0u && anyIn != 0u && ((how & 1u) == 0u || anyFront != 0u))
    {
        bool seen = true;
        if (pyramid) seen = !hidden(float2(unsorted(leastX), unsorted(leastY)), float2(unsorted(mostX), unsorted(mostY)), unsorted(mostZ), pixels, mips);
        if (seen)
        {
            uint shift = (root.row[2].w >> 26u) & 12u, place;
            counts.InterlockedAdd(min(bits(start, 20u, 10u) * (mode & 0x03ffffffu), END - shift) + shift, 1u, place);
            survivors[min((start & 0x000fffffu) + place, 0x07ffffffu)] = asfloat(meshletIndex);
        }
    }
}
