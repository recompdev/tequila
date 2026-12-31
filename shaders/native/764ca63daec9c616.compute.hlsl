// 764ca63daec9c616, compute: which meshlets a shadow map gets, of a lamp or of a cascade of the sun. A group is up to 64
// meshlets of an instance. One that faces away, or lies out of the lamp's reach, of the planes, of the view or behind what was
// drawn is left out. The others go on a list for each kind of draw.
// BINDS: c2ee60c672aa3234
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 764ca63daec9c616.compute.dxil shaders/native/764ca63daec9c616.compute.hlsl
//
// It keeps the meshlets that the pack's program keeps, by the same sums. A list has no fixed order with either: here a wave
// takes its places on it at once, and not each lane one. The pack's program has the test against what was drawn ten times,
// once for each way there, and reads what it needs for each step behind a branch.
struct RootWords { uint4 row[3]; };
ConstantBuffer<RootWords> root : register(b0);
ByteAddressBuffer view : register(t128, space1);
ByteAddressBuffer places : register(t253, space1);
ByteAddressBuffer sizes : register(t255, space1);
ByteAddressBuffer screen : register(t129, space1);
Texture2D<float> farthest : register(t0, space2);
RWByteAddressBuffer counts : register(u0, space2);
RWBuffer<float4> survivors : register(u1, space2);

#include "shadow_cull.hlsli"

// What lies where in "view", in bytes from "own" on (87bf9e3f2bf2f052 has the same, with one word more at 8):
//   0 the instances, 4 their places          12 to the light's view, four rows of 16       76 onto its picture, four rows
//   140 both of these for what was drawn     204 the eye and its square of 32 metres       220 the light's direction
//   232 the light                            244 its place and reach                       260 twelve planes      452 how many

// Whether a sphere reaches into a side of the view, a plane x, y, w, z of any length
bool inside(float a, float b, float d, float c, float3 p, float radius)
{
    float unit = rsqrt(mad(c, c, mad(d, d, mad(a, a, b * b))));
    return mad(p.z, zeroed(c, unit), mad(unit, d, mad(p.x, zeroed(a, unit), p.y * zeroed(b, unit)))) >= -radius;
}

// Whether the box around a sphere lies behind what was drawn
bool occluded(float3 centre, float radius, uint4 m0, uint4 m1, uint4 m2, uint4 m3, float2 pixels, uint3 mips)
{
    float4 a = asfloat(m0), b = asfloat(m1), c = asfloat(m2), d = asfloat(m3);
    float3 low = centre - radius, high = centre + radius;
    float near = -1.0f;
    float2 least = 1.0f, most = -1.0f;
    [unroll] for (uint i = 0u; i < 8u; i++)
    {
        float x = (i & 1u) != 0u ? high.x : low.x, y = (i & 2u) != 0u ? high.y : low.y, z = (i & 4u) != 0u ? high.z : low.z;
        float4 p = d + mad(c, z, mad(b, y, a * x));
        precise float over = 1.0f / p.w;
        near = max(near, p.z <= p.w ? zeroed(p.z, over) : 1.0f);
        float2 q = float2(zeroed(p.x, over), zeroed(p.y, over));
        least = min(least, q);
        most = max(most, q);
    }
    if (!(1.0f > near)) return false;
    return hidden(least, most, near, pixels, mips);
}

// What a group's lanes share: the instance, its mesh and where it stands. "raw" is a constant at both calls.
void gather(bool raw, uint items, uint itemsPlace, uint record, uint stood, uint own, uint lane,
            out uint4 r, out uint2 s, out uint mesh, out uint meshPlace, out Place m, out uint4 head, out uint4 meshlet)
{
    r = four(raw, items, itemsPlace, record);
    s = two(raw, items, itemsPlace, record + 16u);
    bool stiff = int(s.x) > -1;
    mesh = min(r.x & 0x00ffffffu, SLOTS);
    meshPlace = places.Load(mesh << 2u);
    uint meshSize = sizes.Load(mesh << 2u) & 0x3fffffffu;
    uint base = (r.z << 4u) & 0x0ffffff0u;
    [branch] if (bits(r.y, 30u, 1u) == 0u)
    {
        uint at = stood + (r.y & 0x00ffffffu) * 48u;
        float4 a = asfloat(four(raw, items, itemsPlace, at)), b = asfloat(four(raw, items, itemsPlace, at + 16u)), c = asfloat(four(raw, items, itemsPlace, at + 32u));
        m.x = a.xyz; m.y = b.xyz; m.z = c.xyz; m.t = float3(a.w, b.w, c.w);
    }
    else
    {
        uint which = r.w >> 16u, stride = stiff ? (r.z >> 22u) & 252u : 0u;
        if (stride != 0u)
            which = two(raw, items, itemsPlace, which * stride + base).x & (0xffffffffu >> (24u & ~(r.z >> 27u)));
        uint at = which * ((r.y >> 22u) & 252u) + ((r.y & 0x00ffffffu) << 4u);
        float4 a = asfloat(four(raw, items, itemsPlace, at)), b = asfloat(four(raw, items, itemsPlace, at + 16u)), c = asfloat(four(raw, items, itemsPlace, at + 32u));
        uint4 eye = view.Load4(204u + own);
        int2 cell = int2(int(eye.w << 16u) >> 16u, int(eye.w) >> 16u);
        float2 off = float2(a.w - asfloat(eye.x), b.w - asfloat(eye.y));
        m.x = a.xyz; m.y = b.xyz; m.z = c.xyz; m.t.z = c.w - asfloat(eye.z);
        if (((r.y >> 30u) & 2u) == 0u)
        {
            float2 whole = trunc(0.03125f * float2(a.w, b.w));
            m.t.xy = mad(32.0f, whole - float2(cell), mad(-32.0f, whole, off));
        }
        else
        {
            uint square = two(raw, items, itemsPlace, at + 100u).x;
            m.t.xy = off + float2(int2((int(square << 16u) >> 16u) - cell.x, (int(square) >> 16u) - cell.y) << 5u);
        }
    }

    ByteAddressBuffer meshlets = ResourceDescriptorHeap[mesh];
    head = meshlets.Load4(reach(meshPlace, 0u));
    meshlet = meshlets.Load4(reach(meshPlace, 12u + (((r.w & 65535u) + lane) << 4u)));
    if (meshSize == 0u) head = four(false, mesh, 0u, 0u);
}

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint own = (root.row[2].y & 3u) << 2u;
    uint mode = root.row[1].y;
    uint2 lists = view.Load2(own);
    float3 forward = asfloat(view.Load3(220u + own)), eyeAt = asfloat(view.Load3(232u + own));
    float4 ball = asfloat(view.Load4(244u + own));
    uint many = view.Load(452u + own);
    uint3 mips;
    farthest.GetDimensions(0u, mips.x, mips.y, mips.z);
    uint items = min(root.row[1].z & 0x07ffffffu, SLOTS), itemsPlace = places.Load(items << 2u), itemsSize = sizes.Load(items << 2u);
    uint record = lists.x + (gid.x + root.row[2].x) * 24u;

    uint4 r, head, meshlet;
    uint2 s;
    uint mesh, meshPlace;
    Place m;
    [branch] if ((itemsSize & 0x3fffffffu) != 0u) gather(true, items, itemsPlace, record, lists.y, own, lane, r, s, mesh, meshPlace, m, head, meshlet);
    else gather(false, items, itemsPlace, record, lists.y, own, lane, r, s, mesh, meshPlace, m, head, meshlet);

    bool stiff = int(s.x) > -1;
    uint index = (r.w & 65535u) + lane;
    bool alive = (head.x & 0x0001ffffu) > index, certain = false;
    [branch] if (alive && !stiff)
    {
        int bone = int(bits(head.x, 17u, 12u));
        if ((head.x & 0x20000000u) == 0u)
        {
            uint at = (index << 1u) + (((((head.x << 4u) & 0x001ffff0u) | 12u) + (head.z << 1u)) + (head.y << 2u));
            ByteAddressBuffer meshlets = ResourceDescriptorHeap[mesh];
            uint pair = meshlets.Load(reach(meshPlace, at & 0xfffffffcu));
            bone = int((at & 2u) != 0u ? pair : pair << 16u) >> 16u;
        }
        if (bone > -1)
        {
            ByteAddressBuffer b = ResourceDescriptorHeap[items];
            uint table = (s.y << 4u) & 0x0ffffff0u, n = uint(bone);
            if (table != 0u)
            {
                n += ((s.y >> 24u) << 8u) | (r.z >> 24u);
                uint word = b.Load(table + ((n >> 2u) & 1020u) + itemsPlace), bit = 1u << (n & 15u), group = n & 0xfffff000u;
                n = (word & 65535u & bit) != 0u ? (((word >> 16u) + countbits(word & 65535u & (bit - 1u))) + 1u) | group : group;
            }
            uint at = ((r.z << 4u) & 0x0ffffff0u) + n * 48u;
            float4 p = asfloat(b.Load4(reach(itemsPlace, at))), q = asfloat(b.Load4(reach(itemsPlace, at + 16u))), o = asfloat(b.Load4(reach(itemsPlace, at + 32u)));
            Place was = m;
            m.x = turn(was, float3(p.x, q.x, o.x));
            m.y = turn(was, float3(p.y, q.y, o.y));
            m.z = turn(was, float3(p.z, q.z, o.z));
            m.t = turn(was, float3(p.w, q.w, o.w)) + was.t;
        }
        else certain = true;       // it hangs on no bone and is always taken
    }

    uint how = r.x >> 24u;     // 1: by the cone, 2: by the view, 4: by what was drawn, 8: the light has a direction and no place
    bool planes = (mode & 0x08000000u) != 0u, ranged = ball.w > 0.0f && bits(mode, 28u, 1u) != 0u;
    [branch] if (alive && !certain && ((how & 7u) != 0u || planes || ranged))
    {
        uint2 packed = meshlet.zw;
        float grid = float(1u << (7u + (packed.x >> 28u))), unit = 4.884005e-04f * grid;
        float3 centre = float3(mad(unit, float(packed.x & 4095u), -grid), mad(unit, float(bits(packed.x, 12u, 12u)), -grid), mad(unit, float(packed.y & 4095u), -grid));
        centre = turn(m, centre) + m.t;
        float radius = max(max(size(m.x), size(m.y)), size(m.z)) * f16tof32(meshlet.x >> 16u);
        if ((how & 1u) != 0u && (packed.y >> 14u) != 0u)
        {
            float3 n;
            n.xy = float2(mad(0.031746034f, float(bits(packed.y, 14u, 6u)), -1.0f), mad(0.031746034f, float(bits(packed.y, 20u, 6u)), -1.0f));
            n.z = (1.0f - abs(n.x)) - abs(n.y);
            float fold = saturate(-n.z);
            n.y = (0.0f <= n.y ? -fold : fold) + n.y;
            n.x = (0.0f <= n.x ? -fold : fold) + n.x;
            n *= rsqrt(max(mad(n.z, n.z, mad(n.x, n.x, n.y * n.y)), 1.1754944e-38f));
            float spread = mad(0.031746034f, float(packed.y >> 26u), -1.0f);
            float3 axis = mad(n.z, m.z, mad(n.y, m.y, n.x * m.x));
            axis *= rsqrt(max(mad(axis.z, axis.z, mad(axis.x, axis.x, axis.y * axis.y)), 1.1754944e-38f));
            if ((how & 8u) == 0u)
            {
                float3 away = centre - eyeAt;
                float far = sqrt(mad(away.z, away.z, mad(away.y, away.y, away.x * away.x)));
                alive = mad(away.z, axis.z, mad(away.x, axis.x, away.y * axis.y)) < mad(spread, -far, radius);
            }
            else
            {
                alive = mad(forward.z, axis.z, mad(forward.x, axis.x, forward.y * axis.y)) > spread;
            }
        }
        if (ranged)
            alive = alive && size(centre - ball.xyz) < abs(ball.w + radius);
        if (planes)
        {
            alive = alive && 0.0f < radius;
            [loop] for (uint i = 0u; i < min(many, 12u) && alive; i += 4u)
            {
                float4 p[4];
                uint j;
                [unroll] for (j = 0u; j < 4u; j++) p[j] = asfloat(view.Load4(260u + own + (i + j) * 16u));
                [unroll] for (j = 0u; j < 4u; j++)
                {
                    float d = mad(p[j].x, centre.x, mad(p[j].y, centre.y, mad(p[j].z, centre.z, p[j].w)));
                    alive = alive && (i + j >= many || (i + j == 0u ? d >= -radius : !(-radius > d)));
                }
            }
        }
        if ((how & 2u) != 0u && alive)
        {
            float3 a = asfloat(view.Load3(12u + own)), b = asfloat(view.Load3(28u + own)), c = asfloat(view.Load3(44u + own)), d = asfloat(view.Load3(60u + own));
            float4 p0 = asfloat(view.Load4(76u + own)), p1 = asfloat(view.Load4(92u + own)), p2 = asfloat(view.Load4(108u + own)), p3 = asfloat(view.Load4(124u + own));
            float3 p = d + mad(c, centre.z, mad(b, centre.y, a * centre.x));
            alive = 0.0f < radius && inside(p0.w + p0.x, p1.w + p1.x, p3.w + p3.x, p2.w + p2.x, p, radius) && inside(p0.w - p0.x, p1.w - p1.x, p3.w - p3.x, p2.w - p2.x, p, radius)
                && inside(p0.w - p0.y, p1.w - p1.y, p3.w - p3.y, p2.w - p2.y, p, radius) && inside(p0.w + p0.y, p1.w + p1.y, p3.w + p3.y, p2.w + p2.y, p, radius);
        }
        if ((how & 4u) != 0u && alive)
            alive = !occluded(centre, radius, view.Load4(140u + own), view.Load4(156u + own), view.Load4(172u + own), view.Load4(188u + own), asfloat(screen.Load2(68u + (root.row[2].y & 12u))), mips);
    }

    uint mine = WavePrefixCountBits(alive), all = WaveActiveCountBits(alive), start = 0u;
    if (all != 0u && WaveIsFirstLane())
    {
        uint shift = (root.row[2].y >> 28u) & 12u;
        counts.InterlockedAdd(min(bits(s.x, 20u, 10u) * (mode & 0x03ffffffu), END - shift) + shift, all, start);
    }
    start = WaveReadLaneFirst(start);
    if (alive)
        survivors[min((s.x & 0x000fffffu) + start + mine, 0x07ffffffu)] = asfloat((r.w & 0xffff0000u) | index);
}
