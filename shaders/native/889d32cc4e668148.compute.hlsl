// 889d32cc4e668148, compute. One guide strand of hair a lane, from its root to its tip: each node goes where its speed takes it, back to
// the length of its segment and back toward the bend of the groom (smh_sim_1, CS_SolvePerSplineConstraint).
// BINDS: 997f73e06463af2b
// The title waits up to five times for each node: for the node, then for each of four numbers of the bend that it looks up one by one. All
// their places are known when the step begins, so all are read there. The groom's record is read once, not again at every step.
// `precise` stands where the title's program is strict: it sets the last bit.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 889d32cc4e668148.compute.dxil shaders/native/889d32cc4e668148.compute.hlsl
cbuffer User : register(b0) { uint4 user[3]; }
ByteAddressBuffer viewKinds : register(t255, space1);
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer grooms : register(t0, space2);
ByteAddressBuffer rests : register(t1, space2);
RWByteAddressBuffer nodes : register(u0, space2);

static const uint GROOM = 336u, NODE = 36u, REST = 16u;
static const float UNORM16 = 1.5259022e-05f, TINY = 1e-06f;

// One bound for a whole record. It lies past the end of any buffer.
uint address(uint at, uint bias) { return min(at, 0x7fffffc0u - bias) + bias; }

struct Page { uint4 rows[4096]; };

// A node has its place, its place before, two words of halves (the correction and the speed) and a word of flags.
struct Node { float3 at; uint3 before; uint word28, word32; };

Node readNode(uint index, uint bias)
{
    uint at = address(index * NODE, bias);
    uint4 a = nodes.Load4(at), b = nodes.Load4(at + 16u);
    Node n;
    n.at = asfloat(a.xyz);
    n.before = uint3(a.w, b.xy);
    n.word28 = b.w;
    n.word32 = nodes.Load(at + 32u);
    return n;
}

// A node that is no number any more goes back to its rest.
void writeNode(uint index, uint bias, float3 at, uint3 before, uint2 halves, uint word32, float3 rest)
{
    uint to = address(index * NODE, bias);
    bool whole = all(isfinite(at));
    uint3 p = whole ? asuint(at) : asuint(rest), q = whole ? before : asuint(rest);
    halves = whole ? halves : 0u;
    nodes.Store4(to, uint4(p, q.x));
    nodes.Store4(to + 16u, uint4(q.yz, halves));
    nodes.Store(to + 32u, word32);
}

// Segment lengths are halves, two to a word.
uint lengthPlace(uint table, uint node, uint bias) { return address(table + ((node * 2u) & ~3u), bias); }
float lengthOf(uint word, uint node) { return f16tof32(word >> ((node << 4) & 16u)); }

float3 restPlace(uint2 word, float3 low, float3 wide)
{
    return mad(UNORM16 * float3(word.x & 65535u, word.x >> 16, word.y & 65535u), wide, low);
}

[numthreads(8, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint guide = ((group + user[2].z) << 3) + lane, shifts = user[2].w;
    uint groomBias = (shifts >> 28) & 12u, restBias = (shifts >> 26) & 12u, nodeBias = (shifts >> 24) & 12u;

    uint groom = address(user[2].x * GROOM, groomBias);
    float4 row0 = grooms.Load<float4>(groom), row1 = grooms.Load<float4>(groom + 16u), row2 = grooms.Load<float4>(groom + 32u);
    uint usualStep = grooms.Load(groom + 60u), sizes = grooms.Load(groom + 84u);
    uint3 box = grooms.Load3(groom + 96u);
    uint weightWord = grooms.Load(groom + 160u);
    uint4 bendA = grooms.Load4(groom + 172u);
    uint2 bendB = grooms.Load2(groom + 192u);
    uint firstNode = grooms.Load(groom + 240u), firstRest = grooms.Load(groom + 320u);
    uint view = min(grooms.Load(groom + 288u) & 0x7ffffffu, 606782u);
    uint kind = viewKinds.Load(view * 4u) & 0x3fffffffu, bias = viewBias.Load(view * 4u);
    ByteAddressBuffer asset = ResourceDescriptorHeap[view];

    uint guides, thickAt, lengthAt, bendAt, flags;
    if (kind != 0u)
    {
        uint2 a = asset.Load2(52u + bias);
        uint4 b = asset.Load4(68u + bias);
        guides = asset.Load(88u + bias);
        thickAt = a.x;
        lengthAt = a.y;
        bendAt = b.x;
        flags = b.w;
    }
    else
    {
        ConstantBuffer<Page> page = ResourceDescriptorHeap[view];
        uint4 a = page.rows[3], b = page.rows[5];
        guides = b.z;
        thickAt = a.y;
        lengthAt = a.z;
        bendAt = page.rows[4].y;
        flags = b.x;
    }
    if ((guides & 65535u) <= guide) return;

    uint count = sizes & 255u, first = count * guide, last = max(int(count) - 1, 0);
    uint base = firstNode + first, restAt = firstRest + first * REST;
    float3 low = f16tof32(box), wide = f16tof32(box >> 16);
    Node root = readNode(base, nodeBias);
    uint4 rootRest = rests.Load4(address(restAt, restBias));
    precise float3 pos = root.at, rest = restPlace(rootRest.xy, low, wide);
    uint3 before = root.before;
    uint word32 = root.word32;
    uint2 halves = 0u;

    if (count >= 2u)
    {
        Node cur = readNode(base + 1u, nodeBias);
        uint word0 = asset.Load(lengthPlace(lengthAt, first, bias)), word1 = asset.Load(lengthPlace(lengthAt, first + 1u, bias));
        bool bends = ((flags >> 7) & 1u) == 1u;
        precise float given = 0.00024420026f * float(user[1].y);
        precise float dt = max(0.0027777778f, user[1].y != 0u ? given : f16tof32(usualStep));
        precise float inv = 1.0f / dt, inv2 = inv * inv, quick = 120.0f * dt;
        precise float soft = saturate(mad(dt, -9.900001f, 1.165f)), bendRate = saturate(quick * quick);
        precise float pull = saturate(900.0f * (1.0f / inv2)), least = 0.001f * saturate(0.0027777778f * inv);
        float unit = f16tof32(rootRest.w);
        precise float len = max(TINY, lengthOf(word1, first + 1u) * unit), lenBefore = max(TINY, lengthOf(word0, first) * unit);
        precise float3 pos2 = pos, rest2 = rest;

        for (uint i = 1u; i < count; ++i)
        {
            // Everything this step takes from memory. The node it writes is the one behind it, which nobody reads again.
            uint j = min(i + 1u, last), node = first + i;
            Node next = readNode(base + j, nodeBias);
            uint lengthWord = asset.Load(lengthPlace(lengthAt, first + j, bias));
            uint2 restWord = rests.Load2(address(restAt + i * REST, restBias));
            uint bendWord = 0u, thickWord = 0u;
            if (bends)
            {
                bendWord = asset.Load(address(bendAt + 4u + node * 8u, bias));
                thickWord = asset.Load(address(thickAt + node * 4u, bias));
            }

            bool marked = ((cur.word32 >> 30) & 1u) == 1u;
            precise float3 d = cur.at - pos, f = next.at - cur.at;
            precise float lenNext = max(TINY, lengthOf(lengthWord, first + j) * unit);
            precise float rate = saturate(mad(-len, 1.0f / lenBefore, 1.0f));
            precise float over = mad(sqrt(mad(f.z, f.z, mad(f.x, f.x, f.y * f.y))), 1.0f / lenNext, -1.0f);
            float weight = 0.003921569f * float((marked ? bendB.y >> 16 : weightWord) & 255u);
            precise float share = saturate(over * (rate + rate)) * pull * saturate(mad(-soft, weight, 1.0f));
            precise float3 v = mad(share, f, d);
            precise float3 restHere = restPlace(restWord, low, wide);
            precise float k = rsqrt(max(1.1920929e-07f, mad(v.z, v.z, mad(v.x, v.x, v.y * v.y)))) * len;
            precise float3 to = mad(k, v, pos), stepped = k * v;
            float3 moved = (to - cur.at) * (inv * (soft * weight));
            float3 turn = 0.0f, back = pos, put = to;

            if (bends && i >= 2u)
            {
                // The turn from the segment before at rest to the same one now, given to this segment.
                precise float3 a = pos2 - pos, b = rest2 - rest, c = restHere - rest, x, t, u;
                x.x = mad(b.y, a.z, -(b.z * a.y));
                x.y = mad(b.z, a.x, -(b.x * a.z));
                x.z = mad(b.x, a.y, -(b.y * a.x));
                precise float along = mad(b.z, a.z, mad(b.x, a.x, b.y * a.y));
                precise float zz = x.z * x.z, xy = mad(x.x, x.x, x.y * x.y);
                precise float w = sqrt(max(0.0f, xy + mad(along, along, zz))) + along;
                precise float norm = 1.0f / max(TINY, sqrt(xy + mad(w, w, zz)));
                precise float4 q = norm * float4(x, w);
                t.x = mad(q.w, c.x, mad(q.y, c.z, -(q.z * c.y)));
                t.y = mad(q.w, c.y, mad(q.z, c.x, -(q.x * c.z)));
                t.z = mad(q.w, c.z, mad(q.x, c.y, -(q.y * c.x)));
                u.x = mad(2.0f, mad(t.z, q.y, -(t.y * q.z)), c.x - stepped.x);
                u.y = mad(2.0f, mad(t.x, q.z, -(t.z * q.x)), c.y - stepped.y);
                u.z = mad(2.0f, mad(t.y, q.x, -(t.x * q.y)), c.z - stepped.z);
                uint stiff = marked ? bendA.w : bendA.x, damp = marked ? bendB.x : bendA.z;
                precise float comply = 1.0f / max(TINY, mad(f16tof32(stiff), f16tof32(bendWord >> 16), f16tof32(stiff >> 16)));
                precise float thick = max(0.0f, f16tof32(thickWord >> 16));
                precise float loss = mad(f16tof32(damp), thick, mad(float((cur.word28 >> 24) & 127u), 0.39370078f, f16tof32(damp >> 16)));
                precise float m = bendRate * ((0.5f * comply) * (1.0f / max(TINY, mad(inv2, max(least, loss), comply))));
                turn = m * u;
                put = mad(m, u, to);
                back = mad(-m, u, pos);
            }

            float3 was = asfloat(cur.before);
            float3 gone = (put - float3(row0.w, row1.w, row2.w)) - float3(mad(row0.z, was.z, mad(row0.y, was.y, row0.x * was.x)),
                mad(row1.z, was.z, mad(row1.y, was.y, row1.x * was.x)), mad(row2.z, was.z, mad(row2.y, was.y, row2.x * was.x)));
            float3 correction = mad(-turn, inv, -moved);
            float3 speed = j == i ? mad(gone, inv, -moved) : inv * gone;
            uint3 sum = f32tof16(correction + float3(f16tof32(halves.x), f16tof32(halves.x >> 16), f16tof32(halves.y))), own = f32tof16(speed);
            // The root keeps no speed.
            uint2 behind = i == 1u ? uint2(0u, 0u) : uint2((sum.y << 16) | (sum.x & 65535u), (halves.y & 0xffff0000u) | (sum.z & 65535u));
            writeNode(base + i - 1u, nodeBias, back, before, behind, word32, rest);

            halves = uint2((own.y << 16) | (own.x & 65535u), (cur.word28 & 0xffff0000u) | (own.z & 65535u));
            before = cur.before;
            word32 = cur.word32;
            if (bends)
            {
                pos2 = back;
                rest2 = rest;
            }
            pos = put;
            rest = restHere;
            lenBefore = max(TINY, lenBefore - len);
            len = lenNext;
            cur = next;
        }
    }
    writeNode(base + last, nodeBias, pos, before, halves, word32, rest);
}
