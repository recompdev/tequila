// 8f9eb68d0c6dd5cf, compute. Skin positions and tangent frames, with optional motion.
// BINDS: 777c2c08cbe46f6c
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 8f9eb68d0c6dd5cf.compute.dxil shaders/native/8f9eb68d0c6dd5cf.compute.hlsl

cbuffer User : register(b0) { uint4 userData[4]; }
cbuffer Root : register(b128, space1) { float4 rootData[4096]; }
ByteAddressBuffer viewStrides : register(t255, space1);
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer sections : register(t1, space2);
ByteAddressBuffer auxiliary : register(t2, space2);
ByteAddressBuffer bones : register(t0, space2);
ByteAddressBuffer instances : register(t3, space2);
RWByteAddressBuffer positions : register(u0, space2);

uint address(uint offset, uint bias)
{
    return min(offset, 0x7fffffc0u - bias) + bias;
}

float scale(float v, float k) { return v == 0.0f ? 0.0f : v * k; }
float length2(float3 v) { return mad(v.z, v.z, mad(v.x, v.x, v.y * v.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(length2(v), asfloat(0x00800000u))); }
float3 scaled(float3 v, float k) { return float3(scale(v.x, k), scale(v.y, k), scale(v.z, k)); }

float3 unfold(float2 xy)
{
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    return float3(xy.x + (xy.x >= 0 ? -t : t), xy.y + (xy.y >= 0 ? -t : t), z);
}

float3 unpack10(uint value)
{
    return mad(float3(value & 1023u, (value >> 10) & 1023u, (value >> 20) & 1023u), 0.0019550342f, -1.0f);
}

struct Frame
{
    float3 n;
    float3 t;
    bool negative;
};

// other: the tangent's own word, where the section has them.
Frame unpackFrame(uint bits, uint other, bool own)
{
    Frame frame;
    if (own)
    {
        frame.n = unpack10(bits);
        frame.t = unpack10(other);
        frame.negative = other <= 0x3fffffffu;
        return frame;
    }

    frame.negative = (bits & 0x40000000u) != 0;
    if (!(bits & 0x80000000u))
    {
        float2 a = mad(float2(bits & 255u, (bits >> 8) & 255u), 0.007843138f, -1.0f);
        float2 b = mad(float2((bits >> 16) & 127u, (bits >> 23) & 127u), 0.015748031f, -1.0f);
        frame.n = unitVector(unfold(a));
        float3 t = unfold(b);
        frame.t = scaled(t, rsqrt(length2(t)));
        return frame;
    }

    float3 raw = unfold(unpack10(bits).xy);
    float inverse = rsqrt(length2(raw));
    float3 n = scaled(raw, inverse);
    float angle = mad(float((bits >> 20) & 1023u), 0.0061419215f, -3.1415927f);
    float turns = mad(angle, 0.15915494f, -trunc(0.15915494f * angle));
    float phase = (turns - round(turns)) * 6.2831855f;
    float s = sin(phase), c = cos(phase);
    float side = n.z >= 0 ? 1.0f : -1.0f;
    float sx = side * n.x;
    float k = 1.0f / mad(inverse, raw.z, side);
    float y = scale(n.y, k);
    float xy = y * n.x;
    frame.n = n;
    frame.t.x = mad(mad(scale(n.x, k), sx, -1.0f), c, -(xy * s));
    frame.t.y = mad(side * xy, c, -(mad(y, n.y, -side) * s));
    frame.t.z = mad(sx, c, -(n.y * s));
    return frame;
}

uint packFrame(Frame frame)
{
    float3 n = frame.n;
    float inv = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(scale(n.z, -inv));
    float2 oct;
    oct.x = mad(n.x, inv, scale(n.x, inv) >= 0 ? fold : -fold);
    oct.y = mad(n.y, inv, scale(n.y, inv) >= 0 ? fold : -fold);
    float3 raw = unfold(oct);
    float inverse = rsqrt(length2(raw));
    n = scaled(raw, inverse);
    float side = n.z >= 0 ? 1.0f : -1.0f;
    float sx = side * n.x;
    float k = 1.0f / mad(inverse, raw.z, side);
    float y = scale(n.y, k);
    float xy = y * n.x;
    float3 t = frame.t;
    float x = mad(t.z, sx, mad(t.x, mad(scale(n.x, k), sx, -1.0f), t.y * (side * xy)));
    float z = min(max(x, -1.0f), 1.0f);
    float h = mad(t.z, n.y, mad(t.x, xy, t.y * mad(y, n.y, -side)));
    float a = abs(z);
    float r = sqrt(1.0f - a);
    float poly = mad(a, mad(a, mad(a, -0.0187293f, 0.074261f), -0.2121144f), 1.5707288f);
    float angle = z >= 0.0f ? r * poly : mad(-r, poly, 3.1415927f);
    float rotation = mad(h < 0.0f ? 0.15915494f : -0.15915494f, angle, 0.5f);
    uint3 quant = uint3(mad(1023.0f, saturate(float3(mad(oct, 0.5f, 0.5f), rotation)), 0.5f));
    return quant.x | (quant.y << 10) | (quant.z << 20) | (frame.negative ? 0xc0000000u : 0x80000000u);
}

float3 unpackPosition(uint3 bits, bool whole, float4 origin, float3 stepSize)
{
    if (whole)
        return asfloat(bits);
    float3 q = float3(bits.x >> 8, (bits.x & 255u) | ((bits.y << 8) & 0xffff00u), bits.y >> 16);
    float3 p = mad(q, stepSize, origin.xyz);
    uint order = asuint(origin.w);
    return order == 0u ? p.zyx : (order == 1u ? p.yzx : p);
}

uint4 bytes(uint word)
{
    return (word >> uint4(0, 8, 16, 24)) & 255u;
}

uint4 indices(ByteAddressBuffer stream, uint view, uint bias, uint vertex, uint2 attr)
{
    uint at = address(attr.x + vertex * attr.y, bias);
    if (attr.y == 16u)
    {
        // Use a full element fetch on wide views. Narrow views can span two
        // elements, so keep the two halves independently addressable.
        if ((viewStrides.Load(view * 4u) & 0x3fffffffu) >= 16u)
            return stream.Load4(at);
        return uint4(stream.Load2(at), stream.Load2(at + 8u));
    }
    if (attr.y == 8u)
    {
        uint2 bits = stream.Load2(at);
        return uint4(bits.x & 65535u, bits.x >> 16, bits.y & 65535u, bits.y >> 16);
    }
    return bytes(stream.Load(at));
}

uint remap(uint index, uint table, uint bias)
{
    uint entry = auxiliary.Load(address(table + ((index >> 2) & 1020u), bias));
    uint bit = 1u << (index & 15u);
    uint rank = (entry >> 16) + countbits(entry & (bit - 1u)) + 1u;
    return (entry & bit) ? rank : 0u;
}

struct Skin
{
    uint4 first, second;
    float4 w, extra;
};

struct Transform
{
    float4 x, y, z;
};

Transform bone(uint start, uint index, uint bias)
{
    uint offset = (start + (index & 4095u)) * 48u;
    Transform m;
    uint at = address(offset, bias);
    m.x = bones.Load<float4>(at);
    m.y = bones.Load<float4>(at + 16u);
    m.z = bones.Load<float4>(at + 32u);
    return m;
}

void accumulate(inout Transform m, uint start, uint index, float weight, uint bias)
{
    Transform b = bone(start, index, bias);
    m.x = mad(b.x, weight, m.x);
    m.y = mad(b.y, weight, m.y);
    m.z = mad(b.z, weight, m.z);
}

// Influence lists terminate at the first zero. Both palettes use the same
// order, including the initial multiply and the following fused operations.
Transform blend(Skin skin, uint start, uint bias)
{
    Transform m = bone(start, skin.first.x, bias);
    m.x *= skin.w.x;
    m.y *= skin.w.x;
    m.z *= skin.w.x;
    if (!(abs(skin.w.y) > 0)) return m;
    accumulate(m, start, skin.first.y, skin.w.y, bias);
    if (!(abs(skin.w.z) > 0)) return m;
    accumulate(m, start, skin.first.z, skin.w.z, bias);
    if (!(abs(skin.w.w) > 0)) return m;
    accumulate(m, start, skin.first.w, skin.w.w, bias);
    if (!(abs(skin.extra.x) > 0)) return m;
    accumulate(m, start, skin.second.x, skin.extra.x, bias);
    if (!(abs(skin.extra.y) > 0)) return m;
    accumulate(m, start, skin.second.y, skin.extra.y, bias);
    if (!(abs(skin.extra.z) > 0)) return m;
    accumulate(m, start, skin.second.z, skin.extra.z, bias);
    if (!(abs(skin.extra.w) > 0)) return m;
    accumulate(m, start, skin.second.w, skin.extra.w, bias);
    return m;
}

float3 rotate(Transform m, float3 p)
{
    float3 x = float3(m.x.x, m.y.x, m.z.x);
    float3 y = float3(m.x.y, m.y.y, m.z.y);
    float3 z = float3(m.x.z, m.y.z, m.z.z);
    return mad(z, p.z, mad(y, p.y, x * p.x));
}

float3 transformPoint(Transform m, float3 p)
{
    return rotate(m, p) + float3(m.x.w, m.y.w, m.z.w);
}

bool valid(Transform m)
{
    return abs(m.x.x) > 0 && abs(m.y.y) > 0 && abs(m.z.z) > 0;
}

struct Placement
{
    float3 x, y, z, offset;
};

Placement placement(uint at, uint bias)
{
    Placement m;
    m.x = auxiliary.Load<float3>(address(at, bias));
    m.y = auxiliary.Load<float3>(address(at + 16u, bias));
    m.z = auxiliary.Load<float3>(address(at + 32u, bias));
    m.offset = auxiliary.Load<float3>(address(at + 48u, bias));
    return m;
}

float3 placeVector(Placement m, float3 p)
{
    return mad(p.z, m.z, mad(p.y, m.y, m.x * p.x));
}

float3 placePoint(Placement m, float3 p)
{
    return mad(m.z, p.z, mad(m.y, p.y, mad(m.x, p.x, m.offset)));
}

float control(uint at, uint bias) { return auxiliary.Load<float>(address(at, bias)); }

float3 deform(float3 p, Transform m, uint placementOffset, uint at, uint bias)
{
    float start = control(at + 16u, bias);
    float end = control(at + 20u, bias);
    if (0.0f >= end - start) return 0;
    float cutoff = control(at + 80u, bias);
    float radial = asfloat(0x1fbd1df5u + asuint(asint(mad(p.z, p.z, p.y * p.y)) >> 1));
    if (cutoff > radial || cutoff == 0.0f) return p;

    Placement local = placement(placementOffset, bias);
    float3 world = rootData[0].xyz + placePoint(local, transformPoint(m, p));
    float width = control(at + 28u, bias);
    float height = control(at + 32u, bias);
    float origin = control(at + 36u, bias);
    float3 axis = float3(control(at + 48u, bias), control(at + 52u, bias), control(at + 56u, bias));
    float3 plane = float3(control(at + 64u, bias), control(at + 68u, bias), control(at + 72u, bias));
    float depth = height - mad(axis.z, world.z, mad(axis.x, world.x, axis.y * world.y));
    float shrink = min(0.0f, control(at + 76u, bias) - mad(plane.z, world.z, mad(plane.x, world.x, plane.y * world.y)));
    float range = end - origin;
    float inv = 1.0f / width;
    float inside = mad(range, inv, -radial) < 0.0f ? 0.0f : 1.0f;
    float stretch = control(at + 12u, bias) * saturate(scale(max(0.0f, depth) * inside, 1.0f / control(at, bias)));
    float push = 0;
    if (depth >= 0.0f)
    {
        float edge = range - control(at + 44u, bias);
        float a = saturate(scale(width * mad(-edge, inv, radial), 1.0f / (end - edge)));
        float b = saturate(scale(stretch, 1.0f / (control(at + 24u, bias) - origin)));
        float h = mad((a * a) * (control(at + 60u, bias) - height), mad(-2.0f, a, 3.0f), depth);
        float w = mad((b * b) * (0.70000005f * control(at + 40u, bias)), mad(b, -2.0f, 3.0f), 0.5f);
        push = w * saturate(h);
    }
    float2 yz = mad(float2(control(at + 4u, bias), control(at + 8u, bias)), push, p.yz);
    return float3(mad(stretch, p.x, p.x), mad(yz, shrink, yz));
}

uint packMotion(float3 delta)
{
    float3 a = min(max(abs(delta), 0.0f), 65408.0f);
    float largest = max(max(max(1.5258789e-05f, a.x), a.y), a.z);
    uint exponent = (0x07804000u + asuint(largest)) & 0x7f800000u;
    uint3 mantissa = asuint(asfloat(exponent) + a);
    uint sign = (delta.x >= 0 ? 0u : 1u) | (delta.y >= 0 ? 0u : 512u) | (delta.z >= 0 ? 0u : 0x40000u);
    uint yz = (mantissa.z << 18) | (mantissa.y << 9) | ((exponent << 4) + 0x10000000u);
    return sign | (mantissa.x & 510u) | (yz & 0xfffbfc00u);
}

uint motion(uint instance, uint bias, float3 current, float3 previous)
{
    uint a = instance << 7;
    uint b = a + 64u;
    float3 ax = instances.Load<float3>(min(a + bias, 0x7fffffc0u));
    float3 ay = instances.Load<float3>(min(a + 16u + bias, 0x7fffffc0u));
    float3 az = instances.Load<float3>(min(a + 32u + bias, 0x7fffffc0u));
    float3 ao = instances.Load<float3>(min(a + 48u + bias, 0x7fffffc0u));
    float3 bx = instances.Load<float3>(min(b + bias, 0x7fffffc0u));
    float3 by = instances.Load<float3>(min(b + 16u + bias, 0x7fffffc0u));
    float3 bz = instances.Load<float3>(min(b + 32u + bias, 0x7fffffc0u));
    float3 bo = instances.Load<float3>(min(b + 48u + bias, 0x7fffffc0u));
    float3 p = mad(az, current.z, mad(ay, current.y, mad(ax, current.x, ao)));
    float3 d = mad(-by, previous.y, mad(-bx, previous.x, p)) - bo;
    return packMotion(mad(-bz, previous.z, d));
}

[numthreads(32, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint4 job = userData[2];
    uint shifts = userData[3].x;
    uint sectionBias = (shifts >> 26) & 12u;
    uint auxBias = (shifts >> 24) & 12u;
    uint boneBias = (shifts >> 28) & 12u;
    uint id = ((group + job.w) << 5) + lane;

    // Preserve first match for overlapping spans. Carry the winning start
    // through the loop instead of reading the range again.
    uint index = ~0u, vertex = 0;
    uint2 where = 0;
    uint count = min(userData[1].w, 4096u);
    [loop] for (uint i = 0; i < count; ++i)
    {
        uint candidate = userData[1].z + i;
        uint4 span = sections.Load4(address(candidate * 176u + 64u, sectionBias));
        if (span.x <= id && id < span.x + span.y)
        {
            index = candidate;
            vertex = id - span.x;
            where = span.zw;
            break;
        }
    }
    if (index == ~0u) return;

    // The record in whole rows behind one bound, which lies past the end of any buffer: no record is cut by it.
    uint record = address(index * 176u, sectionBias);
    uint4 row0 = sections.Load4(record), row1 = sections.Load4(record + 16u);
    uint4 row2 = sections.Load4(record + 32u), row3 = sections.Load4(record + 48u);
    float2 row6 = sections.Load<float2>(record + 96u);
    uint3 row7 = sections.Load3(record + 116u);
    uint2 pos = row0.xy, normals = row0.zw, tangents = row1.xy, joints = row1.zw, palette = row3.zw;
    uint base = uint(asfloat(row7.x)), objectOffset = row7.z;
    float rigid = row6.y;
    uint view = min(where.x & 0x7ffffffu, 606782u);
    uint outputIndex = id + (where.y & 0xffffffu);
    uint streamBias = viewBias.Load(view * 4u);
    ByteAddressBuffer stream = ResourceDescriptorHeap[NonUniformResourceIndex(view)];

    // Every read of the vertex starts here, and all are unpacked behind the bones: none waits for the work on another.
    // (A packed position has two words. The third is not looked at.)
    bool whole = pos.y == 12u, ownTangent = tangents.y != 0u;
    uint3 placeBits = stream.Load3(address(vertex * pos.y + pos.x, streamBias));
    uint frameBits = stream.Load(address(normals.x + vertex * normals.y, streamBias)), tangentBits = 0;
    if (ownTangent)
        tangentBits = stream.Load(address(tangents.x + vertex * tangents.y, streamBias));
    float4 origin = 0;
    float3 stepSize = 0;
    if (!whole)
    {
        origin = stream.Load<float4>(96u + streamBias);
        stepSize = stream.Load<float3>(112u + streamBias);
    }

    Skin skin = (Skin)0;
    if (rigid > 0 || rigid < 0)
    {
        uint joint = joints.x;
        if (joints.y != 0)
        {
            uint at = joints.x + vertex * joints.y;
            uint word = stream.Load(address(at & ~3u, streamBias));
            joint = (word >> ((at & 3u) * 8u)) & (joints.y == 2u ? 65535u : 255u);
        }
        skin.first.x = joint + base;
        skin.w.x = 1.0f;
    }
    else
    {
        uint2 weights = row2.xy;
        skin.first = indices(stream, view, streamBias, vertex, joints) + base;
        skin.w = float4(bytes(stream.Load(address(weights.x + vertex * weights.y, streamBias)))) * 0.003921569f;
        uint2 extra = row2.zw;
        if (extra.y)
        {
            uint2 more = row3.xy;
            skin.second = indices(stream, view, streamBias, vertex, extra) + base;
            skin.extra = float4(bytes(stream.Load(address(more.x + vertex * more.y, streamBias)))) * 0.003921569f;
        }
    }

    bool hasAux = (job.x & 2u) != 0;
    uint table = ~0u;
    if (hasAux)
        table = uint(row6.x);
    if (table != ~0u)
    {
        // Only the low twelve bits address the palette. A zero weight
        // terminates the list before any subsequent index is consumed.
        [unroll] for (uint j = 0; j < 4; ++j)
            skin.first[j] = remap(skin.first[j], table, auxBias);
        if (skin.extra.x > 0)
        {
            [unroll] for (uint k = 0; k < 4; ++k)
                skin.second[k] = remap(skin.second[k], table, auxBias);
        }
    }

    Transform current = blend(skin, palette.x, boneBias);
    float3 p = unpackPosition(placeBits, whole, origin, stepSize);
    Frame frame = unpackFrame(frameBits, tangentBits, ownTangent);
    bool deforming = hasAux && base == 0u && table == ~0u && job.y != ~0u;
    if (deforming)
        p = deform(p, current, objectOffset, job.y, auxBias);

    float3 result = 0;
    if (valid(current))
    {
        result = transformPoint(current, p);
        frame.n = unitVector(rotate(current, frame.n));
        frame.t = unitVector(rotate(current, frame.t));
    }
    if (hasAux && !deforming && objectOffset != ~0u)
    {
        Placement local = placement(objectOffset, auxBias);
        result = placePoint(local, result);
        frame.n = placeVector(local, frame.n);
        frame.t = placeVector(local, frame.t);
        p = placeVector(local, p) + local.offset;
    }

    positions.Store3(address(outputIndex * 12u, (shifts >> 20) & 12u), asuint(result));
    uint stride = palette.y >> 24;
    uint target = min(palette.y & 0xffffffu, 606782u);
    RWBuffer<float4> packed = ResourceDescriptorHeap[NonUniformResourceIndex(target)];
    uint dst = outputIndex * stride;
    packed[min(dst, 0x7ffffffu)] = asfloat(packFrame(frame)).xxxx;

    // Only two-word output streams consume the previous-pose palette.
    if (stride >= 2u)
    {
        float2 history = sections.Load<float2>(record + 168u);
        Transform prior = blend(skin, uint(history.y), boneBias);
        float3 previous = result;
        if (valid(prior))
            previous = transformPoint(prior, p);
        uint velocity = motion(uint(history.x), (shifts >> 22) & 12u, result, previous);
        packed[min(dst + 1u, 0x7ffffffu)] = asfloat(velocity).xxxx;
    }
}
