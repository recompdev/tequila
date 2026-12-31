// 3a79195f06d3ed85, compute. Skins the vertices of a pedestrian once for all passes that draw it: place, place in the pose before and tangent
// frame, 32 vertices a group (CS_PedStandardSkinning).
// BINDS: 3d360c4deacd9a32
// The title has this body four times over, one for each way past the visibility mask, and in each of them walks along the bones: it reads
// one, looks whether the next has a weight, reads that, and then the same again for the pose before. Here the words of the vertex start
// together, then the four joints, then all bones of both poses. A bone without weight is read and left out: vertices of a pedestrian
// rarely have less than three.
// `precise` stands where the title's program is strict: it sets the last bit.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 3a79195f06d3ed85.compute.dxil shaders/native/3a79195f06d3ed85.compute.hlsl
cbuffer User : register(b0) { uint4 user[3]; }
cbuffer Root : register(b128, space1) { uint4 root[4096]; }
ByteAddressBuffer viewKinds : register(t255, space1);
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer bones : register(t0, space2);
ByteAddressBuffer masks : register(t1, space2);
ByteAddressBuffer peds : register(t2, space2);
ByteAddressBuffer jobs : register(t3, space2);
RWByteAddressBuffer out0 : register(u0, space2);
RWByteAddressBuffer out1 : register(u1, space2);

// One bound for a whole record. It lies past the end of any buffer.
uint address(uint at, uint bias) { return min(at, 0x7fffffc0u - bias) + bias; }

// A product that stays one: dxc and the driver may move a plain one into its neighbours.
float product(float a, float b) { return mad(a, b, -0.0f); }
float scale(float v, float k) { return v == 0.0f ? 0.0f : product(v, k); }
float3 scaled(float3 v, float k) { return float3(scale(v.x, k), scale(v.y, k), scale(v.z, k)); }
float length2(float3 v) { return mad(v.z, v.z, mad(v.x, v.x, v.y * v.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(length2(v), 1.17549435e-38f)); }

float3 unfold(float2 e)
{
    float z = (1.0f - abs(e.x)) - abs(e.y);
    float t = saturate(-z);
    return float3((e.x >= 0.0f ? -t : t) + e.x, (e.y >= 0.0f ? -t : t) + e.y, z);
}

float2 fold(float3 v)
{
    float inv = 1.0f / ((abs(v.y) + abs(v.x)) + abs(v.z));
    float t = saturate(scale(v.z, -inv));
    return float2(mad(v.x, inv, scale(v.x, inv) >= 0.0f ? t : -t), mad(v.y, inv, scale(v.y, inv) >= 0.0f ? t : -t));
}

struct Page { uint4 rows[4096]; };
struct Bone { float4 x, y, z; };

Bone readBone(uint index, uint bias)
{
    uint at = address(index * 48u, bias);
    Bone b;
    b.x = bones.Load<float4>(at);
    b.y = bones.Load<float4>(at + 16u);
    b.z = bones.Load<float4>(at + 32u);
    return b;
}

void accumulate(inout Bone m, Bone b, float weight, bool on)
{
    m.x = on ? mad(b.x, weight, m.x) : m.x;
    m.y = on ? mad(b.y, weight, m.y) : m.y;
    m.z = on ? mad(b.z, weight, m.z) : m.z;
}

struct Four { Bone a, b, c, d; };

Four readFour(uint palette, uint4 joint, uint bias)
{
    Four f;
    f.a = readBone(palette + joint.x, bias);
    f.b = readBone(palette + joint.y, bias);
    f.c = readBone(palette + joint.z, bias);
    f.d = readBone(palette + joint.w, bias);
    return f;
}

Bone blend(Four f, float4 weight, bool3 on)
{
    Bone m = f.a;
    m.x *= weight.x;
    m.y *= weight.x;
    m.z *= weight.x;
    accumulate(m, f.b, weight.y, on.x);
    accumulate(m, f.c, weight.z, on.y);
    accumulate(m, f.d, weight.w, on.z);
    return m;
}

float3 turn(Bone m, float3 v)
{
    float3 x = float3(m.x.x, m.y.x, m.z.x), y = float3(m.x.y, m.y.y, m.z.y), z = float3(m.x.z, m.y.z, m.z.z);
    return mad(z, v.z, mad(y, v.y, x * v.x));
}

float3 place(Bone m, float3 v) { return turn(m, v) + float3(m.x.w, m.y.w, m.z.w); }

// A place in three floats, in 24, 24 and 16 bits or in 10 bits each, within three metres of the pedestrian.
uint3 packPlace(float3 p, uint words)
{
    if (words == 3u) return asuint(p);
    float3 q = 3.0f + p;
    if (words == 1u)
    {
        uint3 u = uint3(mad(1023.0f, saturate(0.16666667f * q), 0.5f));
        return uint3(((u.y << 10) | u.x) | (u.z << 20) | 0x80000000u, 0u, 0u);
    }
    uint2 u = uint2(min(max(2796202.5f * q.xy, 0.0f), 16777215.0f));
    uint z = uint(min(max(10922.5f * q.z, 0.0f), 65535.0f));
    return uint3((u.y & 255u) | (u.x << 8), ((u.y >> 8) & 65535u) | (z << 16), 0u);
}

// Whether what a pedestrian wears hides the vertex: it has a number from 1 to 256 in either of two sets of parts, and a bit there. (Only the
// word with the bit is read. The title reads four and picks one; picked by an index they would go through slow memory.)
bool hidden(uint numbers, uint2 part, uint ped, uint bias)
{
    uint2 bit = uint2(1.0000077f * float2(numbers & 255u, (numbers >> 8) & 255u)) - 1u;
    bool2 has = and(bit < 256u, part < 20u);
    uint2 word = 0u;
    if (has.x) word.x = masks.Load(address(ped * 1280u + (part.x << 5) + ((bit.x >> 5) << 2), bias));
    if (has.y) word.y = masks.Load(address(ped * 1280u + 640u + (part.y << 5) + ((bit.y >> 5) << 2), bias));
    return any((word & (1u << (bit & 31u))) != 0u);
}

void write(bool second, uint to, uint words, uint4 v)
{
    if (second)
    {
        if (words == 4u) out1.Store4(to, v);
        else if (words == 3u) out1.Store3(to, v.xyz);
        else if (words == 2u) out1.Store2(to, v.xy);
        else out1.Store(to, v.x);
    }
    else
    {
        if (words == 4u) out0.Store4(to, v);
        else if (words == 3u) out0.Store3(to, v.xyz);
        else if (words == 2u) out0.Store2(to, v.xy);
        else out0.Store(to, v.x);
    }
}

[numthreads(32, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint id = ((group + user[2].x) << 5) + lane, shifts = user[2].y, format = root[3].y, count = root[3].z;
    uint words = (format & 0x20000000u) != 0u ? 3u : (format & 0x10000000u) != 0u ? 1u : 2u;
    uint stride = words * 4u, strideBefore = (format & 0x40000000u) != 0u ? stride + 4u : 0u;
    bool second = ((format >> 24) & 3u) != 0u;
    uint begin = (format << 4) & 0xffffff0u, outBias = second ? (shifts >> 18) & 12u : (shifts >> 20) & 12u;
    if (id == 0u)
    {
        write(second, begin + outBias, 4u, uint4(count, 0xdeadbeefu, 0u, 0u));
        write(second, begin + 16u + outBias, 4u, 0u);
    }
    if (id >= count) return;

    uint view = min(root[4].x & 0x7ffffffu, 606782u);
    uint job = jobs.Load(address(root[3].w * 48u + 28u, (shifts >> 22) & 12u));
    uint kind = viewKinds.Load(view * 4u) & 0x3fffffffu, bias = viewBias.Load(view * 4u);
    ByteAddressBuffer mesh = ResourceDescriptorHeap[view];

    // Where the words of a vertex stand: first byte << 8 | stride.
    uint placeAt = root[0].x, frameAt = root[0].y, maskAt = root[0].z, jointAt = root[0].w, weightAt = root[1].x;
    uint2 placeBits = mesh.Load2(address((placeAt >> 8) + (placeAt & 255u) * id, bias));
    uint frame = mesh.Load(address((frameAt >> 8) + (frameAt & 255u) * id, bias));
    uint weightBits = mesh.Load(address((weightAt >> 8) + (weightAt & 255u) * id, bias));
    uint4 joints;
    [branch] if ((jointAt & 255u) == 16u)
        joints = mesh.Load4(address((id << 4) + (jointAt >> 8), bias));
    else
        joints = (mesh.Load(address((jointAt >> 8) + (jointAt & 255u) * id, bias)) >> uint4(0u, 8u, 16u, 24u)) & 255u;
    float3 stepSize;
    float4 origin;
    if (kind != 0u)
    {
        stepSize = mesh.Load<float3>(112u + bias);
        origin = mesh.Load<float4>(96u + bias);
    }
    else
    {
        ConstantBuffer<Page> page = ResourceDescriptorHeap[view];
        stepSize = asfloat(page.rows[7].xyz);
        origin = asfloat(page.rows[6]);
    }

    uint first = address(stride * id + begin + 32u, outBias);
    if (maskAt != 0u && (root[2].x & root[2].y) != ~0u)
    {
        uint ped = peds.Load((job >> 16) * 416u + 160u + ((shifts >> 24) & 12u));
        if (int(ped) >= 0 && hidden(mesh.Load(address((maskAt >> 8) + (maskAt & 255u) * id, bias)), root[2].xy, ped, (shifts >> 26) & 12u))
        {
            write(second, first, words, ~0u);
            return;
        }
    }

    Buffer<float4> palette = ResourceDescriptorHeap[min(root[4].y & 0x7ffffffu, 606782u)];
    uint4 slot = min(root[3].x + (joints & 4095u), 0x7ffffffu);
    uint4 bone = uint4(asuint(palette[slot.x].x), asuint(palette[slot.y].x), asuint(palette[slot.z].x), asuint(palette[slot.w].x)) & 4095u;
    uint boneBias = (shifts >> 28) & 12u;
    Four now = readFour(root[2].z, bone, boneBias), then = readFour(root[2].w, bone, boneBias);

    float4 raw = float4((weightBits >> uint4(0u, 8u, 16u, 24u)) & 255u);
    precise float each = 1.0f / product(0.003921569f, ((raw.y + raw.x) + raw.z) + raw.w);
    precise float4 weight = 0.003921569f * raw;
    weight = float4(scale(weight.x, each), scale(weight.y, each), scale(weight.z, each), scale(weight.w, each));
    // The list ends at the first bone without weight, whatever stands behind it.
    bool3 on = abs(weight.yzw) > 0.0f;
    on.y = on.x && on.y;
    on.z = on.y && on.z;
    Bone m = blend(now, weight, on), before = blend(then, weight, on);

    float3 q = mad(stepSize, float3(placeBits.x >> 8, (placeBits.x & 255u) | ((placeBits.y << 8) & 0xffff00u), placeBits.y >> 16), origin.xyz);
    uint order = asuint(origin.w);
    float3 p = order == 0u ? q.zyx : order == 1u ? q.yzx : q;

    float3 n, t;
    if (int(frame) >= 0)
    {
        n = unitVector(unfold(mad(0.007843138f, float2(frame & 255u, (frame >> 8) & 255u), -1.0f)));
        t = unitVector(unfold(mad(0.015748031f, float2((frame >> 16) & 127u, (frame >> 23) & 127u), -1.0f)));
    }
    else
    {
        // A normal and the angle of the tangent around it.
        float3 r = unfold(mad(0.0019550342f, float2(frame & 1023u, (frame >> 10) & 1023u), -1.0f));
        float inv = rsqrt(length2(r));
        n = scaled(r, inv);
        float angle = mad(float((frame >> 20) & 1023u), 0.0061419215f, -3.1415927f);
        float turns = mad(angle, 0.15915494f, -trunc(0.15915494f * angle));
        float phase = (turns - round(turns)) * 6.2831855f, s = sin(phase), c = cos(phase);
        float side = n.z >= 0.0f ? 1.0f : -1.0f, sx = side * n.x, k = 1.0f / mad(inv, r.z, side), y = scale(n.y, k), xy = y * n.x;
        t.x = mad(mad(scale(n.x, k), sx, -1.0f), c, -(xy * s));
        t.y = mad(side * xy, c, -(mad(y, n.y, -side) * s));
        t.z = mad(sx, c, -(n.y * s));
    }
    float2 nf = fold(unitVector(turn(m, n))), tf = fold(unitVector(turn(m, t)));
    uint2 nq = uint2(mad(255.0f, saturate(mad(nf, 0.5f, 0.5f)), 0.5f)), tq = uint2(mad(127.0f, saturate(mad(tf, 0.5f, 0.5f)), 0.5f));
    uint packed = nq.x | (nq.y << 8) | (tq.x << 16) | (tq.y << 23) | (frame & 0x40000000u);

    write(second, first, words, uint4(packPlace(place(m, p), words), 0u));
    write(second, address(begin + stride * count + 32u + strideBefore * id, outBias), words + 1u, uint4(packed, packPlace(place(before, p), words)));
}
