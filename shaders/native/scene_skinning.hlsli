// What the programs that skin vertices for the ray tracing scene share (3cf39f4495b908d0, e06a21f3cea46973). Sections, vertices and
// arithmetic are those of 8f9eb68d0c6dd5cf.compute.hlsl.
//
// The title walks: it looks at one section after another until it has that of its vertex, and at one bone after another until one has no
// weight, and waits for each. Here four sections and four bones are asked for at a time.
//
// The includer declares rootData, sections, auxiliary and bones.
static const uint SECTION = 176u;
static const uint SPANS = 4u;

// One bound for a whole record. It lies past the end of any buffer.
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

// Three floats, or 24, 24 and 16 bits of a box whose axes stand in one of three orders.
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

uint4 indices(ByteAddressBuffer stream, uint bias, uint vertex, uint2 attr)
{
    uint at = address(attr.x + vertex * attr.y, bias);
    if (attr.y == 16u)
        return stream.Load4(at);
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
    uint at = address((start + (index & 4095u)) * 48u, bias);
    Transform m;
    m.x = bones.Load<float4>(at);
    m.y = bones.Load<float4>(at + 16u);
    m.z = bones.Load<float4>(at + 32u);
    return m;
}

struct Four
{
    Transform a, b, c, d;
};

Four four(uint start, uint4 index, uint bias)
{
    Four f;
    f.a = bone(start, index.x, bias);
    f.b = bone(start, index.y, bias);
    f.c = bone(start, index.z, bias);
    f.d = bone(start, index.w, bias);
    return f;
}

void accumulate(inout Transform m, Transform b, float weight, bool on)
{
    m.x = on ? mad(b.x, weight, m.x) : m.x;
    m.y = on ? mad(b.y, weight, m.y) : m.y;
    m.z = on ? mad(b.z, weight, m.z) : m.z;
}

// A list of influences ends at its first zero, whatever stands behind it.
bool4 upTo(float4 w, bool on)
{
    bool4 any = abs(w) > 0.0f;
    any.x = on && any.x;
    any.y = any.x && any.y;
    any.z = any.y && any.z;
    any.w = any.z && any.w;
    return any;
}

Transform blendFirst(Four f, float4 w, bool4 on)
{
    Transform m = f.a;
    m.x *= w.x;
    m.y *= w.x;
    m.z *= w.x;
    accumulate(m, f.b, w.y, on.y);
    accumulate(m, f.c, w.z, on.z);
    accumulate(m, f.d, w.w, on.w);
    return m;
}

Transform blendMore(Transform m, Four f, float4 w, bool4 on)
{
    accumulate(m, f.a, w.x, on.x);
    accumulate(m, f.b, w.y, on.y);
    accumulate(m, f.c, w.z, on.z);
    accumulate(m, f.d, w.w, on.w);
    return m;
}

// The first influence counts even with a weight of nought.
bool4 firstOf(float4 w)
{
    bool4 any = abs(w) > 0.0f;
    any.x = true;
    any.z = any.y && any.z;
    any.w = any.z && any.w;
    return any;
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

// at: a record of 84 bytes. 0 depth reach, 4 and 8 push of y and z, 12 stretch, 16 start, 20 end, 24 stretch end, 28 width, 32 height,
// 36 origin, 40 push, 44 edge, 48 axis, 60 height end, 64 plane, 76 shrink, 80 cutoff.
float3 deform(float3 p, Transform m, uint placementOffset, uint at, uint bias)
{
    at = address(at, bias);
    float4 c0 = auxiliary.Load<float4>(at), c1 = auxiliary.Load<float4>(at + 16u), c2 = auxiliary.Load<float4>(at + 32u);
    float4 c3 = auxiliary.Load<float4>(at + 48u), c4 = auxiliary.Load<float4>(at + 64u);
    float cutoff = auxiliary.Load<float>(at + 80u);
    float start = c1.x, end = c1.y;
    if (0.0f >= end - start) return 0;
    float radial = asfloat(0x1fbd1df5u + asuint(asint(mad(p.z, p.z, p.y * p.y)) >> 1));
    if (cutoff > radial || cutoff == 0.0f) return p;

    Placement local = placement(placementOffset, bias);
    float3 world = rootData[0].xyz + placePoint(local, transformPoint(m, p));
    float width = c1.w, height = c2.x, origin = c2.y;
    float depth = height - mad(c3.z, world.z, mad(c3.x, world.x, c3.y * world.y));
    float shrink = min(0.0f, c4.w - mad(c4.z, world.z, mad(c4.x, world.x, c4.y * world.y)));
    float range = end - origin;
    float inv = 1.0f / width;
    float inside = mad(range, inv, -radial) < 0.0f ? 0.0f : 1.0f;
    float stretch = c0.w * saturate(scale(max(0.0f, depth) * inside, 1.0f / c0.x));
    float push = 0;
    if (depth >= 0.0f)
    {
        float edge = range - c2.w;
        float a = saturate(scale(width * mad(-edge, inv, radial), 1.0f / (end - edge)));
        float b = saturate(scale(stretch, 1.0f / (c1.z - origin)));
        float h = mad((a * a) * (c3.w - height), mad(-2.0f, a, 3.0f), depth);
        float w = mad((b * b) * (0.70000005f * c2.z), mad(b, -2.0f, 3.0f), 0.5f);
        push = w * saturate(h);
    }
    float2 yz = mad(c0.yz, push, p.yz);
    return float3(mad(stretch, p.x, p.x), mad(yz, shrink, yz));
}

// The section of a vertex: the first whose span has it. Four spans are asked for at a time.
bool findSection(uint first, uint count, uint id, uint bias, out uint index, out uint vertex, out uint2 view)
{
    index = 0u;
    vertex = 0u;
    view = 0u;
    count = min(count, 4096u);
    [loop] for (uint i = 0u; i < count; i += SPANS)
    {
        // Behind the last one it stands again: nothing past the title's own is read.
        uint4 span[SPANS];
        uint k;
        [unroll] for (k = 0u; k < SPANS; ++k)
            span[k] = sections.Load4(address((first + min(i + k, count - 1u)) * SECTION + 64u, bias));
        bool found = false;
        [unroll] for (k = 0u; k < SPANS; ++k)
        {
            if (!found && span[k].x <= id && id < span[k].x + span[k].y)
            {
                found = true;
                index = first + min(i + k, count - 1u);
                vertex = id - span[k].x;
                view = span[k].zw;
            }
        }
        if (found) return true;
    }
    return false;
}
