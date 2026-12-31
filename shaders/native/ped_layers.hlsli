// The clothes and skin of people: a six-target G-buffer of a material with eight layers. A layer has a
// gradient ramp, a second palette for worn places, four patterns (or one with colours of its own) and a
// fine normal map. Over it lie dirt, two decals, snow, blood and water.
//
// One source for several of the title's programs, which differ in what the mesh program hands on:
//   PED_FRAMES   finished axes for the fine normals, not an angle
//   PED_FLOW     threads may all lie one way (satin, brushed fur); its rows of constants differ too
//   PED_CLIP     holes by a threshold (torn edges, fades); some things lie in other places, and there are
//                no puddles
//   PED_BOUND    with PED_CLIP: the material is bound and not looked up. This one leaves at a hole, the
//                other goes on for the sake of its neighbours' derivatives, as the title's do
//
// Against the title's programs: the material's view is looked up once and not some twenty times, a layer's
// row is read where it lies and not picked out of all eight, a texture that differs from pixel to pixel is
// marked as such and not taken in turns by ballot (up to eight nested loops), a pattern is sampled once,
// and a texture whose share is nought for the whole draw is not sampled.
// In a ballot the pixels of a quad part ways, and a triangle's edge got its mip from stale coordinates.
// There alone the picture differs (and in quads that lose a pixel to a hole, where the title takes a
// derivative from a pixel that has left). Elsewhere the targets are the same to the last bit but for a
// rare single step of a byte. Keep the sums and products in this order.
#include "gbuffer_words.hlsli"

cbuffer CB0 : register(b0, space0) { uint4 root[5]; }
cbuffer CB128 : register(b128, space1) { uint4 cb128[4096]; }
cbuffer CB129 : register(b129, space1) { float4 cb129[4096]; }
SamplerState samp0 : register(s0, space0);
SamplerState samp1 : register(s1, space0);
SamplerState samp2 : register(s2, space0);
#ifdef PED_CLIP
ByteAddressBuffer stream128 : register(t129, space1);
ByteAddressBuffer stream129 : register(t128, space1);
#else
ByteAddressBuffer stream128 : register(t128, space1);
ByteAddressBuffer stream129 : register(t129, space1);
#endif
ByteAddressBuffer stream130 : register(t130, space1);
ByteAddressBuffer stream131 : register(t131, space1);
ByteAddressBuffer stream132 : register(t132, space1);
ByteAddressBuffer views : register(t252, space1);
#ifdef PED_BOUND
ByteAddressBuffer cloth : register(t0, space2);
ByteAddressBuffer decals : register(t1, space2);
ByteAddressBuffer instances : register(t2, space2);
ByteAddressBuffer wrinkles : register(t3, space2);
ByteAddressBuffer drawRecords : register(t4, space2);
ByteAddressBuffer decalList : register(t5, space2);
ByteAddressBuffer slots : register(t6, space2);
Texture2D<float4> bloodShape : register(t7, space2);
Texture2D<float4> snowShape : register(t8, space2);
Texture2D<float4> dirtShape : register(t9, space2);
Texture2D<float4> crust : register(t10, space2);
Texture2D<float4> burnShape : register(t11, space2);
#define SHIFT_DECALS 26u
#define SHIFT_INSTANCES 24u
#define SHIFT_WRINKLES 22u
#define SHIFT_RECORDS 20u
#define SHIFT_SLOTS 16u
#else
#ifdef PED_CLIP
ByteAddressBuffer decals : register(t0, space2);
ByteAddressBuffer instances : register(t1, space2);
#define SHIFT_DECALS 28u
#define SHIFT_INSTANCES 26u
#else
ByteAddressBuffer instances : register(t0, space2);
ByteAddressBuffer decals : register(t1, space2);
#define SHIFT_DECALS 26u
#define SHIFT_INSTANCES 28u
#endif
ByteAddressBuffer wrinkles : register(t2, space2);
ByteAddressBuffer drawRecords : register(t3, space2);
ByteAddressBuffer slots : register(t4, space2);
#ifdef PED_CLIP
Texture2D<float4> bloodShape : register(t5, space2);
Texture2D<float4> snowShape : register(t6, space2);
Texture2D<float4> dirtShape : register(t7, space2);
Texture2D<float4> burnShape : register(t8, space2);
#else
Texture2D<float4> puddleOther : register(t5, space2);
Texture2D<float4> bloodShape : register(t6, space2);
Texture2D<float4> snowShape : register(t7, space2);
Texture2D<float4> puddleOwn : register(t8, space2);
Texture2D<float4> burnShape : register(t9, space2);
Texture2D<float4> dirtNormal : register(t10, space2);
#endif
#define SHIFT_WRINKLES 24u
#define SHIFT_RECORDS 22u
#define SHIFT_SLOTS 20u
#endif
#ifdef PED_CLIP
#define SLOT_AT 0u
#else
#define SLOT_AT 8u
#endif
#ifdef PED_BOUND
#define LEAVE { discard; output = (Output)0; return output; }
#else
#define LEAVE { lost = true; discard; }
#endif

static const float BYTE = 0.003921569f;
static const float LEVEL = 0.49411765f;    // of a relief that is neither raised nor sunk

struct Input {
    float4 pos : SV_Position;
    float4 t0 : TEXCOORD0;
    float4 t1 : TEXCOORD1;
    float4 t2 : TEXCOORD2;
#ifdef PED_FRAMES
    float4 t3 : TEXCOORD3;
    float3 t4 : TEXCOORD4;
    float t7 : TEXCOORD7;
    float3 t5 : TEXCOORD5;
    float t8 : TEXCOORD8;
    float3 t6 : TEXCOORD6;
    float t14 : TEXCOORD14;
    float4 t11 : TEXCOORD11;
    float3 t12 : TEXCOORD12;
    float t15 : TEXCOORD15;
    float3 t13 : TEXCOORD13;
    float t16 : TEXCOORD16;
    float4 t17 : TEXCOORD17;
    float4 t18 : TEXCOORD18;
    float3 t19 : TEXCOORD19;
#else
    float3 t4 : TEXCOORD4;
    float4 t3 : TEXCOORD3;
    float4 t5 : TEXCOORD5;
    float2 t7 : TEXCOORD7;
    float4 t8 : TEXCOORD8;
    float3 t9 : TEXCOORD9;
    float3 t11 : TEXCOORD11;
    float3 t13 : TEXCOORD13;
    float4 t14 : TEXCOORD14;
    float4 t15 : TEXCOORD15;
#endif
    nointerpolation uint color0 : COLOR0;
    nointerpolation uint front : SV_IsFrontFace;
};

struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

// The title's product: nought times anything is nought.
float guarded(float x, float y)
{
    precise float p = x * y;
    return x == 0.0f ? 0.0f : p;
}

float over(float x)
{
    precise float r = 1.0f / x;
    return r;
}

float finite(float x) { return asfloat(isinf(x) ? 0x7fffffffu & asuint(x) : asuint(x)); }
float byteOf(uint w, uint at) { return float((w >> at) & 255u); }
float3 bytes(uint w) { return float3(byteOf(w, 0u), byteOf(w, 8u), byteOf(w, 16u)); }
float along(float3 row, float2 p) { return mad(row.y, p.y, mad(row.x, p.x, row.z)); }
float dotAs(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float inverseLength(float3 v) { return rsqrt(max(dotAs(v, v), 1.1754944e-38f)); }

// A ramp is three words: dark, middle with the opacity on top, light. (Picked, not branched: up to ten of
// them stand in a row, and a branch in each cost a tenth of the whole program. Whether words or colours are
// picked is the same arithmetic. Each form is the faster one on an RTX 4080 where it stands.)
float3 ramp(uint3 stops, float x)
{
#ifdef PED_CLIP
    bool dark = 0.5f > x;
    float3 from = bytes(dark ? stops.x : stops.y);
    return mad(bytes(dark ? stops.y : stops.z) - from, dark ? x + x : (x + -0.5f) * 2.0f, from);
#else
    float3 middle = bytes(stops.y);
    bool dark = 0.5f > x;
    float3 end = bytes(dark ? stops.x : stops.z);
    return mad(dark ? middle - end : end - middle, dark ? x + x : (x + -0.5f) * 2.0f, dark ? end : middle);
#endif
}

float3 firstRamp(uint3 stops, float x)
{
    float3 c = ramp(stops, x);
    float alpha = float(stops.y >> 24u);
    return mad(BYTE * c, BYTE * alpha, mad(-BYTE, alpha, 1.0f) * x);
}

float3 rampOver(float3 under, uint3 stops, float x, float weight)
{
    float3 c = ramp(stops, x);
    float alpha = BYTE * float(stops.y >> 24u);
    return mad(mad(-weight, alpha, 1.0f), under, (BYTE * c) * (weight * alpha));
}

// One pattern that has colours of its own, or takes them from up to three ramps.
float3 colouredPattern(ByteAddressBuffer cloth, uint row, float shade, float4 pattern)
{
    uint3 stops = cloth.Load3(row);
    bool dark = 0.5f > shade;
    float3 c;
    [branch] if (0xffffffu < stops.y) {
        float x = dark ? shade * (pattern.y + pattern.y) : mad(-2.0f * (1.0f - shade), 1.0f - pattern.y, 1.0f);
        float3 own = ramp(stops, x);
        float alpha = float(stops.y >> 24u);
        float a = BYTE * alpha, rest = mad(-BYTE, alpha, 1.0f);
        c.r = mad(rest, pattern.x, (BYTE * own.r) * a);
        c.g = mad(rest, pattern.y, (BYTE * own.g) * a);
        c.b = mad(BYTE * own.b, a, rest * pattern.z);
        c = rampOver(c, cloth.Load3(row + 128u), x, pattern.x);
        c = rampOver(c, cloth.Load3(row + 256u), x, pattern.z);
    } else {
        float twice = shade + shade, down = mad(1.0f - shade, -2.0f, -0.0f);
        c = dark ? twice * pattern.xyz : mad(down, 1.0f - pattern.xyz, 1.0f);
    }
    return c;
}

float3 laidOver(float3 under, float3 c, float opacity, float alpha)
{
    return mad(saturate(mad(-opacity, alpha, 1.0f)), under, saturate(opacity * alpha) * c);
}

float4 sampleOwn(uint slot, SamplerState s, float2 uv)
{
    Texture2D<float4> t = ResourceDescriptorHeap[textureSlot(slot)];
    return t.Sample(s, uv);
}

float4 samplePattern(uint slot, uint state, float2 uv)
{
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(slot))];
    SamplerState s = SamplerDescriptorHeap[NonUniformResourceIndex(min((state << 4u) >> 4u, 2047u))];
    return t.Sample(s, uv);
}

struct Surface {
    float3 colour;
    float metal, gloss, occlusion, relief;
};

// The normal of a decal, in the axes of the fine normals (x, y, z up).
float3 decalNormal(uint record, float2 uv, float3 n, float3 plain)
{
    uint3 w = decals.Load3(record);
    [branch] if (w.y != 0u && (w.x | w.z) != 0u) {
        uint strength = decals.Load(record + 32u), flags = decals.Load(record + 80u);
        float alpha;
        [branch] if ((flags & 0x100000u) == 0u) alpha = sampleOwn(w.x, samp2, uv).w;
        else alpha = BYTE * float(w.x >> 24u);
        alpha = (BYTE * alpha) * float(strength >> 24u);
        [branch] if (0.0f < alpha) {
            float2 p;
            [branch] if ((flags & 0x200000u) == 0u) p = sampleOwn(w.y, samp2, uv).xy;
            else p = float2(BYTE * byteOf(w.y, 0u), BYTE * byteOf(w.y, 8u));
            p = mad(p, 2.0f, -1.0f);
            float3 d = float3(p, sqrt(max(0.0001f, mad(-p.x, p.x, mad(-p.y, p.y, 1.0f)))));
            if ((flags & 512u) != 0u) n = mad(d - n, alpha, n);
            if ((flags & 32768u) != 0u) n = mad(d - plain, alpha, plain);
            else n.xy = mad(d.xy, alpha, n.xy);
        }
    }
    return n;
}

float3 saturated(float3 c, float amount)
{
    bool g = c.g < c.b;
    float high = max(c.g, c.b), low = min(c.g, c.b), third = min(c.r, high);
    float from = c.r < high ? (g ? 0.6666667f : -0.33333334f) : (g ? -1.0f : 0.0f);
    float value = max(c.r, high), range = value - min(third, low);
    float s = amount * (range * over(1e-10f + value));
    float hue = abs(mad(third - low, over(mad(6.0f, range, 1e-10f)), from));
    float3 k;
    k.b = mad(-1.0f + saturate(2.0f - abs(mad(6.0f, hue, -4.0f))), s, 1.0f);
    k.g = mad(-1.0f + saturate(2.0f - abs(mad(6.0f, hue, -2.0f))), s, 1.0f);
    k.r = mad(-1.0f + saturate(abs(mad(hue, 6.0f, -3.0f)) + -1.0f), s, 1.0f);
    return k * value;
}

Surface decal(uint record, uint layer, float2 uv, Surface s)
{
    uint3 w = decals.Load3(record);
    uint last = decals.Load(record + 96u), part = last & 255u;
    [branch] if ((w.x | w.z) != 0u && (part == 255u || part == layer)) {
        uint flags = decals.Load(record + 80u);
        float alpha = 0.0f;
        [branch] if (w.x != 0u) {
            float4 t;
            [branch] if ((flags & 0x100000u) == 0u) t = sampleOwn(w.x, SamplerDescriptorHeap[80u], uv);
            else t = float4(BYTE * byteOf(w.x, 0u), BYTE * byteOf(w.x, 8u), BYTE * byteOf(w.x, 16u), BYTE * float(w.x >> 24u));
            float whole = (BYTE * t.w) * float(decals.Load(record + 32u) >> 24u);
            alpha = whole;
            [branch] if ((flags & 4096u) == 0u) {
                uint4 a = decals.Load4(record + 52u);
                uint3 b = decals.Load3(record + 68u), e = decals.Load3(record + 84u);
                float3 c = t.xyz, sum = 0.0f;
                float reach = 0.0f;
                [branch] if (a.y >= 0x1000000u) {
                    c = sum = (BYTE * ramp(a.xyz, t.y)) * (BYTE * float(a.y >> 24u));
                    reach = whole;
                }
                [branch] if (b.y >= 0x1000000u) {
                    c = sum = rampOver(sum, b, t.y, t.x);
                    alpha = reach = min(max(reach, t.x), whole);
                }
                [branch] if (e.y >= 0x1000000u) {
                    c = rampOver(sum, e, t.y, t.z);
                    alpha = min(max(reach, t.z), whole);
                }
                [branch] if (asfloat(a.w) != 1.0f) c = saturated(c, asfloat(a.w));
                float tint = float((last >> 8u) & 255u);
                c = c * mad(BYTE * tint, s.colour, mad(-BYTE, tint, 1.0f));
                if ((flags & 0x10000u) == 0u) c = c * alpha;
                s.colour = mad(1.0f - alpha, s.colour, c);
            }
        }
        // A decal without a picture covers nothing. (Not alpha itself: that would split the four pixels a sample needs.)
        [branch] if (w.z != 0u && w.x != 0u) {
            float3 m;
            [branch] if ((flags & 0x400000u) == 0u) m = sampleOwn(w.z, samp2, uv).xyz;
            else m = BYTE * bytes(w.z);
            float rest = 1.0f - alpha;
            s.metal = mad(m.x, alpha, rest * s.metal);
            s.gloss = mad(m.y, alpha, rest * s.gloss);
            s.occlusion = mad(m.z, alpha, rest * s.occlusion);
            s.relief = 0.1f >= alpha ? s.relief : LEVEL;
        }
    }
    return s;
}

float displayToLinear(float x)
{
    return 0.04045f < BYTE * x ? exp2(2.4f * log2(mad(x, 0.003717127f, 0.052132703f))) : 0.000303527f * x;
}

// Snow or blood of one colour: it covers dark cloth fully and leaves some of a lighter one.
float3 covered(float3 colour, float3 c, float amount)
{
    float own = mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)), under = mad(0.0721f, colour.b, mad(0.2125f, colour.r, 0.7154f * colour.g));
    float part = saturate((own * amount) * over(max(1e-06f, under)));
    float some = ((0.5f * amount) * saturate(10.0f * mad(amount, -own, under))) * mad(saturate(under), 2.0f, 1.0f);
    float k = mad(-1.0f + part, saturate(some), 1.0f);
    return mad(mad(-k, colour, c), amount, k * colour);
}

float3 coverNormal(float2 p, float3 normal, float3 tangent, float3 bitangent)
{
    float up = sqrt(max(0.0001f, mad(-p.x, p.x, mad(-p.y, p.y, 1.0f))));
    return mad(up, normal, mad(p.x, tangent, p.y * bitangent));
}

float band(float height, float depth, float span, float above, float below)
{
    float wide = over(mad(0.0f < height ? 0.0f : 1.0f, above - below, below));
    float x = 1.0f - saturate(guarded(abs(height), wide));
    return ((x * x) * saturate(guarded(depth, over(span)))) * x;
}

#ifdef PED_FLOW
// The direction of the threads and how strongly they lie in it: two numbers of seven bits in the frame of the normal
// that was written, the smaller of them as it is, the larger one as a choice.
float2 flowWords(float2 written, float3 flow, float strength, float noise)
{
    float3 n;
    n.z = (1.0f - abs(written.x)) - abs(written.y);
    uint below = asuint(saturate(-n.z)), other = below ^ 0x80000000u;
    n.x = asfloat(0.0f <= written.x ? other : below) + written.x;
    n.y = asfloat(0.0f <= written.y ? other : below) + written.y;
    float l = inverseLength(n);
    n = n * l;
    float side = 0.0f <= n.z ? 1.0f : -1.0f, k = over(side + n.z), y = guarded(n.y, k), z = y * n.x, x = n.x * side;
    float shake = mad(noise, 0.015748031f, -0.007874016f);
    float2 p = float2(mad(flow.z, n.y, mad(flow.x, z, flow.y * mad(y, n.y, -side))), mad(flow.z, x, mad(flow.x, mad(x * n.x, k, -1.0f), flow.y * (z * side))));
    p = 0.007874016f * float2(int2(127.0f * min(max(mad(1.4142135f, p, shake), -1.0f), 1.0f)));
    float2 size = abs(p);
    bool more = size.x < size.y, against = 0.0f > p.y * p.x;
    return float2(min(size.x, size.y), mad(0.5019608f, (against ? !more : more) ? 1.0f : 0.0f, mad(0.24901961f, against ? -strength : strength, 0.24901961f)));
}

float fiveBits(float x)
{
    return 31.0f * (0.0031308f < x ? mad(exp2(0.41666666f * log2(x)), 1.055f, -0.055f) : 12.92f * x);
}

#define COVER_TILE cb129[8u + zero].xy
#define BUMP_SCALE cb129[5u + zero].x
#define SOFTEN cb129[6u + zero].x
#define SOLID cb129[6u + zero].y
#else
#if defined(PED_CLIP) && !defined(PED_BOUND)
#define COVER_TILE cb129[5u + zero].zw
#else
#define COVER_TILE cb129[7u + zero].xy
#endif
#define BUMP_SCALE cb129[3u + zero].w
#define SOFTEN cb129[4u + zero].w
#define SOLID cb129[5u + zero].x
#endif

Output main(Input input)
{
    Output output;
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint2 pixel = uint2(input.pos.xy);
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1u);
    if (((root[4u + zero].y >> lane) & 1u) == 0u) discard;
    uint shifts = root[4u + zero].w;
#else
    uint zero = root[4].y;
    uint shifts = root[4u + zero].z;
#endif
#ifdef PED_CLIP
    const uint s129 = (shifts & 3u) << 2u, s128 = shifts & 12u;
#else
    const uint s128 = (shifts & 3u) << 2u, s129 = shifts & 12u;
#endif
    float3 normal = input.t1.xyz, tangent = input.t5.xyz;
#ifdef PED_FRAMES
    float3 bitangent = input.t6, across = input.t13, upward = input.t19;
    float4 patterns01 = input.t11, patterns23 = input.t17, sheet = input.t18;
    float2 blood = float2(input.t7, input.t8);
    float3 place = input.t12, before = float3(input.t14, input.t15, input.t16);
#else
    float3 side = float3(mad(normal.z, tangent.y, -(normal.y * tangent.z)), mad(normal.x, tangent.z, -(normal.z * tangent.x)),
                         mad(normal.y, tangent.x, -(normal.x * tangent.y)));
    float3 bitangent = side * input.t5.w;
    float3 across = mad(side, input.t11.y, tangent * input.t11.x);
    float3 upward = mad(side, input.t11.z * input.t11.x, tangent * (input.t11.z * -input.t11.y));
    float4 patterns01 = input.t8, patterns23 = input.t14, sheet = input.t15;
    float2 blood = input.t7;
    float3 place = input.t9, before = input.t13;
#endif

    // The material. The title caps every address a little under 2 GiB; one cap does for the whole record.
    uint view = (root[2u + zero].x >> 5u) << 2u;
#ifdef PED_BOUND
    uint at = min(cb128[1u + zero].w, 0x7fffffc0u) + ((shifts >> 28u) & 12u);
#else
    Buf record = buf(views.Load(view + 80u));
    ByteAddressBuffer cloth = ResourceDescriptorHeap[record.slot];
    uint at = min(cb128[1u + zero].w, 0x7fffffc0u - record.base) + record.base;
#endif
    uint2 draw = stream131.Load2(20u + ((shifts >> 4u) & 12u));
    uint kind = cloth.Load(at + 3600u);
    uint4 own = cloth.Load4(at);
    float4 dirty = cloth.Load<float4>(at + 3820u);    // threshold of the sheen, wear of the gloss, dirt, glow

    // Which layer: the triangle's, or the one a texture names.
    bool named = ((1u << ((draw.y + 1u) & 31u)) & kind) != 0u;
    uint layer = input.color0;
    float2 uv = input.t0.zw;
    float4 uv01 = patterns01, uv23 = patterns23;
#ifdef PED_CLIP
    SamplerState sharp = SamplerDescriptorHeap[82u], normals = SamplerDescriptorHeap[75u];
    float4 masks = sampleOwn(own.z, sharp, input.t0.xy);
    bool lost = false;
    if (0.5f > masks.w) LEAVE
    {
        // The threshold is the draw's. (Where a texture names the layer, the title asks it at its corner here.)
        uint first = layer;
        if (named) {
            Texture2D<float4> names = ResourceDescriptorHeap[textureSlot(own.x)];
            first = min(7u, uint(63.0f * names.SampleLevel(samp0, 0.0f, 0.0f).x));
        }
        float whole = min(masks.w, sampleOwn(cloth.Load(at + (first << 4u) + 1936u), normals, input.t0.zw).w);
        float2 edge = cb129[4u + zero].xy;
        float fade = stream128.Load<float>(4u + s128), soft = max(0.0001f, 1.0f - edge.y), low = saturate(fade - soft);
        float left = saturate(guarded(whole - low, finite(over(saturate(fade + soft) - low))));
        if (stream130.Load<float>(76u + ((shifts >> 2u) & 12u)) > mad(edge.y, left - whole, whole)) LEAVE
    }
#endif
    [branch] if (named) {
        Texture2D<float4> names = ResourceDescriptorHeap[textureSlot(own.x)];
        layer = min(7u, uint(63.0f * names.SampleBias(samp0, input.t0.xy, -1.0f).x));
        uint row = at + (layer << 4u);
        uv = float2(along(cloth.Load<float3>(row + 528u), input.t0.zw), along(cloth.Load<float3>(row + 656u), input.t0.zw));
        uv01.x = along(cloth.Load<float3>(row + 784u), input.t0.zw);
        uv01.y = along(cloth.Load<float3>(row + 912u), input.t0.zw);
        uv01.z = along(cloth.Load<float3>(row + 1040u), input.t0.zw);
        uv01.w = along(cloth.Load<float3>(row + 1168u), input.t0.zw);
        uv23.x = along(cloth.Load<float3>(row + 1296u), input.t0.zw);
        uv23.y = along(cloth.Load<float3>(row + 1424u), input.t0.zw);
        uv23.z = along(cloth.Load<float3>(row + 1552u), input.t0.zw);
        uv23.w = along(cloth.Load<float3>(row + 1680u), input.t0.zw);
    }
    const uint row = at + (layer << 4u);
    const uint picked = at + (layer < 8u ? layer << 4u : 0u);

    // What one layer says of itself, and its own textures.
#ifndef PED_CLIP
    SamplerState sharp = SamplerDescriptorHeap[82u], normals = SamplerDescriptorHeap[75u];
#endif
    uint3 basic = cloth.Load3(row + 16u);
    float glossScale = cloth.Load<float>(row + 144u);
    float3 effects = cloth.Load<float3>(row + 272u);
    uint2 maps = cloth.Load2(row + 1936u);
    uint4 fit = cloth.Load4(row + 3648u);
    uint3 stops = cloth.Load3(row + 2320u), wornStops = cloth.Load3(row + 2448u);
    float worn = cloth.Load<float>(at + 3616u);
    Texture2D<float4> weave = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(maps.x))];
    float2 weaveOwn = weave.Sample(samp1, uv).xz;
    float shade = weave.Sample(sharp, uv).y;
#ifndef PED_CLIP
    float4 masks = sampleOwn(own.z, sharp, input.t0.xy);
#endif
    float4 wear = sampleOwn(own.w, sharp, input.t0.xy);
    float2 bump = sampleOwn(own.y, normals, input.t0.xy).xy;

#ifdef PED_FLOW
    // Threads that all lie one way.
    bool flows = (basic.x & 4u) != 0u;
    float3 flow = float3(0.0f, 0.0f, 1.0f);
    float strength = 0.0f;
    [branch] if (flows) {
        float3 d = cloth.Load<float3>(row + 400u);
        float2 turned = float2(1.0f, 0.0f);
        [branch] if ((basic.x & 0x40000u) != 0u) {
            Texture2D<float4> lay = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(cloth.Load(picked + 1944u)))];
            float3 t = lay.Sample(normals, uv).xyz;
            turned = d.xy;
            d = float3(t.xy, mad(-0.5f + t.z, d.z, 0.5f));
        }
        d = mad(d, 2.0f, -1.0f);
        float l = mad(d.x, d.x, d.y * d.y);
        float2 way = 0.0001f < l ? rsqrt(max(l, 1.1754944e-38f)) * d.xy : float2(1.0f, 0.0f);
        way = float2(mad(way.x, turned.x, -(way.y * turned.y)), mad(way.y, turned.x, way.x * turned.y));
        flow = mad(way.x, across, way.y * upward);
        flow = inverseLength(flow) * flow;
        strength = d.z;
    }
#endif

    Surface s;
    s.occlusion = (basic.x & 0x20000u) != 0u ? weaveOwn.y : BYTE * float(fit.y >> 24u);
    s.metal = (basic.x & 0x10000u) != 0u ? weaveOwn.y : asfloat(basic.z);
    s.gloss = glossScale * weaveOwn.x;
    float raise = cloth.Load<float>(at + 3836u), raised = raise * (-LEVEL + wear.w);
    s.relief = mad(raise, -LEVEL + wear.w, LEVEL);
    [branch] if (dirty.y != 0.0f) {
        float pivot = cloth.Load<float>(at + 3604u);
        float g = pivot > s.gloss ? (wear.y * s.gloss) * over(pivot) : mad(-((1.0f - wear.y) * (1.0f - s.gloss)), over(1.0f - pivot), 1.0f);
        s.gloss = mad(dirty.y, g - s.gloss, s.gloss);
    }

    float3 colour = firstRamp(stops, shade), second = 0.0f;
    float wornAmount = worn * masks.x;
    bool two = wornStops.y != 0u && 0.0f < wornAmount;
    [branch] if ((kind & 1u) == 0u) {
        uint4 slot = cloth.Load4(row + 2064u), state = cloth.Load4(picked + 2192u);
        uint4 a = cloth.Load4(row + 2576u), b = cloth.Load4(row + 2704u), c = cloth.Load4(row + 2832u), d = cloth.Load4(row + 2960u);
        uint4 invert = uint4(cloth.Load(row + 796u), cloth.Load(row + 1052u), cloth.Load(row + 1308u), cloth.Load(row + 1564u));
        float4 opacity = float4(cloth.Load<float>(row + 924u), cloth.Load<float>(row + 1180u), cloth.Load<float>(row + 1436u), cloth.Load<float>(row + 1692u));
        uint4 lift = uint4(cloth.Load(row + 3100u), cloth.Load(row + 3228u), cloth.Load(row + 3356u), cloth.Load(row + 3484u)) & 255u;
        float4 p = float4(samplePattern(slot.x, state.x, uv01.xy).x, samplePattern(slot.y, state.y, uv01.zw).x,
                          samplePattern(slot.z, state.z, uv23.xy).x, samplePattern(slot.w, state.w, uv23.zw).x);
        float4 turn = select((invert & 4u) != 0u, 1.0f, 0.0f);
        float4 q = mad(mad(turn, -2.0f, 1.0f), p, turn);
        float4 k = q * opacity;
        colour = rampOver(colour, a.xyz, shade, k.x);
        colour = rampOver(colour, b.xyz, shade, k.y);
        colour = rampOver(colour, c.xyz, shade, k.z);
        colour = rampOver(colour, d.xyz, shade, k.w);
        [branch] if (two) {
            second = firstRamp(wornStops, shade);
            second = rampOver(second, cloth.Load3(row + 3088u), shade, k.x);
            second = rampOver(second, cloth.Load3(row + 3216u), shade, k.y);
            second = rampOver(second, cloth.Load3(row + 3344u), shade, k.z);
            second = rampOver(second, cloth.Load3(row + 3472u), shade, k.w);
        }
        // Gloss, metal and relief take the patterns where the mesh program put them, also when a texture names the layer.
        [branch] if (named) {
            p = float4(samplePattern(slot.x, state.x, patterns01.xy).x, samplePattern(slot.y, state.y, patterns01.zw).x,
                       samplePattern(slot.z, state.z, patterns23.xy).x, samplePattern(slot.w, state.w, patterns23.zw).x);
            q = mad(mad(turn, -2.0f, 1.0f), p, turn);
        }
        s.relief = mad(BYTE * float(lift.x), mad(q.x, -0.5f, -raised), s.relief);
        s.relief = mad(BYTE * (mad(q.y, -0.5f, LEVEL) - s.relief), float(lift.y), s.relief);
        s.relief = mad(BYTE * (mad(q.z, -0.5f, LEVEL) - s.relief), float(lift.z), s.relief);
        s.relief = mad(BYTE * (mad(q.w, -0.5f, LEVEL) - s.relief), float(lift.w), s.relief);
        float3 r = BYTE * q.yzw;
        s.gloss = mad((BYTE * byteOf(a.w, 8u)) * mad(BYTE, byteOf(a.w, 0u), -s.gloss), q.x, s.gloss);
        s.gloss = mad(r.x * byteOf(b.w, 8u), mad(BYTE, byteOf(b.w, 0u), -s.gloss), s.gloss);
        s.gloss = mad(r.y * byteOf(c.w, 8u), mad(BYTE, byteOf(c.w, 0u), -s.gloss), s.gloss);
        s.gloss = mad(r.z * byteOf(d.w, 8u), mad(BYTE, byteOf(d.w, 0u), -s.gloss), s.gloss);
        s.metal = mad((BYTE * float(a.w >> 24u)) * q.x, mad(BYTE, byteOf(a.w, 16u), -s.metal), s.metal);
        s.metal = mad(r.x * float(b.w >> 24u), mad(BYTE, byteOf(b.w, 16u), -s.metal), s.metal);
        s.metal = mad(r.y * float(c.w >> 24u), mad(BYTE, byteOf(c.w, 16u), -s.metal), s.metal);
        s.metal = mad(r.z * float(d.w >> 24u), mad(BYTE, byteOf(d.w, 16u), -s.metal), s.metal);
    } else {
        float4 p = samplePattern(cloth.Load(picked + 2064u), cloth.Load(picked + 2192u), uv01.xy);
        float opacity = cloth.Load<float>(row + 924u);
        colour = laidOver(colour, colouredPattern(cloth, row + 2576u, shade, p), opacity, p.w);
        [branch] if (two) {
            second = firstRamp(wornStops, shade);
            second = laidOver(second, colouredPattern(cloth, row + 3088u, shade, p), opacity, p.w);
        }
    }
    if (two) colour = mad(second - colour, wornAmount, colour);

    // Shading painted into the colour.
    [branch] if (abs(effects.y) > 0.0f) {
        bool dark = 0.5f > masks.y;
        float power = cloth.Load<float>(row + 148u), pivot = cloth.Load<float>(at + 3608u);
        float x = dark ? masks.y : 1.0f - masks.y;
        x = exp2(guarded(power, log2(x + x)));
        x = dark ? 0.5f * x : mad(x, -0.5f, 1.0f);
        x = 0.04045f < x ? exp2(2.4f * log2(0.94786733f * (0.055f + x))) : 0.07739938f * x;
        float3 lit = select(pivot > colour, (x * colour) * over(pivot), mad(-((1.0f - x) * (1.0f - colour)), over(1.0f - pivot), 1.0f));
        colour = mad(lit - colour, effects.y, colour);
    }
    [branch] if (abs(effects.z) > 0.0f)
        colour = mad(saturate(mad(cloth.Load<float>(at + 3612u), -2.0f, mad(2.0f, masks.z, colour))) - colour, effects.z, colour);

    // The fold of the body and the fine normal of the layer.
    uint4 folds = cb128[2u + zero];
    [branch] if (asint(folds.x) >= 0) {
        uint count = (cb128[zero].z >> 8u) & 255u;
        [branch] if (count != 0u) {
            Texture2DArray<float4> weights = ResourceDescriptorHeap[textureSlot(folds.y)];
            float3 weight = weights.Sample(samp1, float3(sheet.zw, 0.0f)).xyz;
            float taken = 0.0f;
            float2 amount = 0.0f;
            [branch] if ((0.0f < weight.z) || ((0.0f < weight.x) || (0.0f < weight.y))) {
                Texture2DArray<float4> which = ResourceDescriptorHeap[textureSlot(folds.z)];
                int3 id = min(int(count - 1u), int3(mad(255.0f, which.SampleLevel(samp0, float3(sheet.zw, 0.0f), 0.0f).xyz, -1.0f)));
                uint3 i = uint3(max(0, id));
                uint shift = (shifts >> SHIFT_WRINKLES) & 12u, limit = 0x7fffffc0u - shift;
                uint3 lows = uint3(wrinkles.Load(min(i.x << 2u, limit) + shift), wrinkles.Load(min(i.y << 2u, limit) + shift), wrinkles.Load(min(i.z << 2u, limit) + shift));
                uint3 highs = uint3(wrinkles.Load(min((count + (i.x >> 1u)) << 2u, limit) + shift), wrinkles.Load(min((count + (i.y >> 1u)) << 2u, limit) + shift),
                                    wrinkles.Load(min((count + (i.z >> 1u)) << 2u, limit) + shift));
                weight = select(id < 0, 0.0f, 1.0f) * weight;
                uint3 halfAt = 16u & (i << 4u);
                float3 rest = mad(mad(-BYTE, weight, -0.0f), float3((highs >> (8u | halfAt)) & 255u), 1.0f);
                float3 share = BYTE * (rest * weight), part = BYTE * float3((highs >> halfAt) & 255u);
                taken = mad(part.z, weight.z, mad(part.x, weight.x, part.y * weight.y));
                float3 xs = float3(lows & 255u), ys = float3((lows >> 8u) & 255u);
                amount.x = saturate(mad(share.z, xs.z, mad(share.x, xs.x, share.y * xs.y)));
                amount.y = saturate(mad(share.z, ys.z, mad(share.x, ys.x, share.y * ys.y)));
            }
            Texture2DArray<float4> creases = ResourceDescriptorHeap[textureSlot(folds.w)];
            float2 a = creases.Sample(samp1, float3(sheet.zw, 0.0f)).xy, b = creases.Sample(samp1, float3(sheet.zw, 1.0f)).xy;
            bump = mad(-0.5f + b, amount.y, mad(-0.5f + a, amount.x, mad(saturate(1.0f - taken), -0.5f + bump, 0.5f)));
        }
    }
    bump = mad(bump, 2.0f, -1.0f);
    float up = sqrt(max(0.0001f, mad(-bump.x, bump.x, mad(-bump.y, bump.y, 1.0f))));
    bump = BUMP_SCALE * bump;
    float3 facing = inverseLength(normal) * normal;
    float3 bent = mad(inverseLength(bitangent) * bitangent, bump.y, mad(up, facing, (inverseLength(tangent) * tangent) * bump.x));
    bent = bent * inverseLength(bent);
    float3 plain = float3(dotAs(bent, across), dotAs(bent, upward), dotAs(bent, facing));

    float2 fine = 0.0f;
    [branch] if (named || effects.x != 0.0f) {
        Texture2D<float4> threads = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(maps.y))];
        float2 t = mad(threads.Sample(normals, uv).xy, 2.0f, -1.0f);
        float2 u = cloth.Load<float2>(row + 528u), v = cloth.Load<float2>(row + 656u);
        if (0.0f > mad(v.y, u.x, -(v.x * u.y))) u = -u;
        float2 r = rsqrt(mad(u, u, v * v));
        fine.x = mad(guarded(v.x, r.x), t.y, guarded(t.x, r.x) * u.x);
        fine.y = mad(guarded(v.y, r.y), t.y, guarded(t.x, r.y) * u.y);
    }
    float upper = 1.0f + plain.z;
    float tall = mad(plain.x, -(effects.x * fine.x), -(plain.y * (effects.x * fine.y))) + upper;
    float down = over(upper);
    float3 n;
    n.x = mad(effects.x, fine.x, guarded(tall * plain.x, down));
    n.y = mad(effects.x, fine.y, guarded(tall * plain.y, down));
    n.z = -1.0f + tall;

    // Dirt. A material without it need not look.
    float dirt = dirty.z;
    [branch] if (dirty.z != 0.0f) {
#ifdef PED_CLIP
        Texture2D<float4> dirtNormal = ResourceDescriptorHeap[min(views.Load(view + 720u) & 0xfffffffu, 999999u)];
#else
        Texture2D<float4> dirtShape = ResourceDescriptorHeap[min(views.Load(view + 572u) & 0xfffffffu, 999999u)];
#endif
        float4 d = dirtShape.Sample(sharp, sheet.xy);
        float3 t = dirtNormal.Sample(normals, sheet.xy).xyz;
        float amount = dirty.z * d.w;
        n.z = mad(mad(t.z, 2.0f, -tall), amount, n.z);
        n.x = mad(mad(2.0f, t.x, -1.0f - n.x), amount, n.x);
        n.y = mad(mad(2.0f, t.y, -1.0f - n.y), amount, n.y);
        [branch] if (dirty.z > 0.0f) {
            dirt = amount;
            [branch] if (0.0f < amount) {
                uint3 stopsOf = cloth.Load3(at + 3776u);
                [branch] if (stopsOf.y >= 0x1000000u) {
                    float3 c = firstRamp(stopsOf, d.y);
                    c = rampOver(c, cloth.Load3(at + 3792u), d.y, d.x);
                    c = rampOver(c, cloth.Load3(at + 3808u), d.y, d.z);
                    colour = mad(c, amount, (1.0f - amount) * colour);
                }
            }
        }
    }

    // The two decals of this part of this body.
    uint decalAt = 0xffffffffu;
    {
        const uint shift = (shifts >> SHIFT_RECORDS) & 12u;
        uint2 found = uint2(drawRecords.Load(min((draw.x * 48u) | 4u, 0x7fffffc0u - shift) + shift), stream130.Load(72u + ((shifts >> 2u) & 12u)));
#ifdef PED_BOUND
        const uint base = (shifts >> 18u) & 12u;
#else
        Buf t = buf(views.Load(view + 328u));
        ByteAddressBuffer decalList = ResourceDescriptorHeap[t.slot];
        const uint base = t.base;
#endif
        decalAt = decalList.Load(min(((found.x & 65535u) << 8u) + (found.y << 2u), 0x7fffffc0u - base) + base);
    }
    const uint decalShift = (shifts >> SHIFT_DECALS) & 12u;
    [branch] if (asint(decalAt) >= 0) {
        n = decalNormal(decalAt * 100u + decalShift, input.t2.xy, n, plain);
        n = decalNormal((decalAt + 1u) * 100u + decalShift, input.t2.zw, n, plain);
    }
    float3 world = mad(n.z, facing, mad(n.y, upward, n.x * across));

    // A second tint where the wear is strongest.
    {
        uint3 t = cloth.Load3(at + 3636u);
        float amount = cloth.Load<float>(at + 3632u) * wear.x;
        [branch] if (amount > BYTE * byteOf(t.z, 16u)) {
            float from = byteOf(t.z, 0u);
            float x = saturate(guarded(mad(-BYTE, from, wear.x), over(BYTE * (byteOf(t.z, 8u) - from))));
            x = (x * x) * mad(-2.0f, x, 3.0f);
            float3 a = bytes(t.x), b = bytes(t.y);
            colour = mad(mad(BYTE, mad(x, b - a, a), -colour), amount, colour);
        }
    }

    float glow = dirty.w * (asfloat(fit.x) * wear.z);
    [branch] if (0.0f < dirt) {
#ifndef PED_BOUND
        Texture2D<float4> crust = ResourceDescriptorHeap[min(views.Load(view + 640u) & 0xfffffffu, 999999u)];
#endif
        float3 d = crust.Sample(sharp, sheet.xy).xyz;
        float rest = 1.0f - dirt;
        s.metal = mad(d.x, dirt, s.metal * rest);
        s.gloss = mad(d.y, dirt, s.gloss * rest);
        s.occlusion = mad(mad(d.z, s.occlusion, -s.occlusion), dirt, s.occlusion);
        s.relief = mad(LEVEL - s.relief, dirt, s.relief);
    }
    s.colour = colour;
    [branch] if (asint(decalAt) >= 0) {
        s = decal(decalAt * 100u + decalShift, input.color0, input.t2.xy, s);
        s = decal((decalAt + 1u) * 100u + decalShift, input.color0, input.t2.zw, s);
    }

    // Snow, then blood or wetness, each with its own colour, gloss and normal.
    const uint recordShift = (shifts >> SHIFT_RECORDS) & 12u;
    const uint body = (drawRecords.Load(min(draw.x * 48u + 28u, 0x7fffffc0u - recordShift) + recordShift) >> 16u) * 416u + ((shifts >> SHIFT_INSTANCES) & 12u);
    [branch] if ((instances.Load(body + 364u) & 2u) != 0u) {
        float2 tile = COVER_TILE;
        if (tile.x == 0.0f || tile.y == 0.0f) tile = 2.0f;
        float2 coverUv = tile * input.t0.xy;
        float3 shape = snowShape.Sample(samp1, coverUv).xyz;
        float snow = input.t3.w, cover = 0.0f;
        float3 lying = 0.0f;
        [branch] if (0.0f < snow) {
            float3 c = instances.Load<float3>(body + 20u);
            float2 depth = instances.Load<float2>(body + 260u), gloss = instances.Load<float2>(body + 228u);
            s.colour = covered(s.colour, c, snow);
            float some = saturate(snow);
            s.gloss = mad(some, mad(gloss.y - gloss.x, shape.z, gloss.x - s.gloss), s.gloss);
            s.occlusion = mad(-some, s.occlusion, s.occlusion);
            lying = coverNormal(depth.x * mad(shape.xy, 2.0f, -1.0f), normal, tangent, bitangent);
            cover = saturate(snow * depth.y);
        }
        float3 part = instances.Load<float3>(body + 196u);
        float amount = 0.0f;
        [branch] if (abs(mad(part.z, saturate(100.0f * blood.y), mad(part.x, blood.x, part.y * blood.y))) > 0.0f) {
            float4 t = bloodShape.Sample(samp1, coverUv);
            uint which = uint(instances.Load<float>(body + 176u));
            float4 edge = instances.Load<float4>(body + 292u);
            float x = saturate(1.14f * (-0.125f + (which == 3u ? t.w : which == 2u ? t.z : which == 1u ? t.y : t.x)));
            float3 rest = mad(-x, part, 1.0f);
            rest = mad(rest, rest, -rest);
            float sum = mad(mad(x, part.x, -(edge.x * rest.x)), blood.x, part.z * x);
            sum = mad(mad(x, part.y, -(edge.y * rest.y)), blood.y, sum);
            sum = saturate(mad(-edge.x, rest.z, sum));
            sum = saturate(guarded(sum, over(edge.z)));
            amount = edge.w < sum ? sum : 0.0f;
        }
        [branch] if (amount != 0.0f) {
            float3 c = instances.Load<float3>(body + 164u), gloss = instances.Load<float3>(body + 228u);
            float2 depth = instances.Load<float2>(body + 260u);
            s.colour = covered(s.colour, c, amount);
            float some = saturate(gloss.z * amount);
            s.gloss = mad(some, mad(gloss.y - gloss.x, shape.z, gloss.x - s.gloss), s.gloss);
            s.occlusion = mad(-some, s.occlusion, s.occlusion);
            float3 wet = coverNormal(depth.x * mad(shape.xy, 2.0f, -1.0f), normal, tangent, bitangent);
            float mine = saturate(depth.y * amount), both = mine + cover;
            if (abs(cover) > 0.0f) {
                wet = mad(guarded(mine, over(both)), wet - lying, lying);
                wet = wet * inverseLength(wet);
            }
            lying = wet;
            cover = saturate(both);
        }
        world = mad(cover, lying - world, world);
    }
    world = world * inverseLength(world);

    // Wet up to a line, and a band of dirt along it.
    float4 waterline = instances.Load<float4>(body);
    [branch] if ((asuint(waterline.x) & 1u) != 0u) {
        uint2 w = stream129.Load2(1492u + s129);
        float below = 1.5259022e-06f * float(int(w.y & 65535u)), above = 3.051851e-06f * float(int((w.y >> 16u) & 32767u));
        float reach = max(above, below), low = asfloat(asuint(waterline.x) & 0xfffffffeu);
        [branch] if ((0.0f > abs(place.z - waterline.y) - reach) || (0.0f > abs(place.z - low) - reach)) {
            Texture2D<float4> noise = ResourceDescriptorHeap[min(views.Load(view + 440u) & 0xfffffffu, 999999u)];
            uint2 size;
            noise.GetDimensions(size.x, size.y);
            float2 p = 100.0f * place.xy;
            float height = mad(0.02f, noise.SampleLevel(samp1, float2(guarded(p.x, over(float(size.x))), guarded(p.y, over(float(size.y)))), 0.0f).x, -0.01f + place.z);
            float span = 1.5259022e-05f * float(int(w.x & 65535u)), start = 3.051851e-05f * float(int((w.x >> 16u) & 32767u));
            float first = 0.0f, last = 0.0f, whole = waterline.z - waterline.w;
            if (0.0f < whole) first = band(height - low, whole - start, span, above, below);
            if (waterline.y < 1.0f) last = band(height - waterline.y, waterline.w - start, span, above, below);
            float amount = instances.Load<float>(body + 104u) * (0.1f * max(first, last));
            s.colour = mad(stream129.Load<float3>(884u + s129) - s.colour, amount, s.colour);
        }
    }

    // Cloth that shines at its edges keeps a second colour.
    float3 sheen = 0.0f;
    float sheenGloss = 0.0f;
    bool shines = dirty.x < s.occlusion;
    [branch] if (shines) {
        uint2 w = cloth.Load2(row + 3652u);
        float3 r = sqrt(s.colour);
        sheen = mad(mad(BYTE, bytes(w.x), -r), BYTE * byteOf(w.y, 8u), r) * s.occlusion;
#ifdef PED_FLOW
        sheenGloss = stream128.Load<float>(308u + s128);
#else
        sheenGloss = BYTE * byteOf(w.y, 0u);
#endif
        s.colour = (BYTE * byteOf(w.y, 16u)) * s.colour;
    }
    s.colour = instances.Load<float>(body + 32u) * s.colour;

    // How deep the relief may look at this distance.
    float4 curve = stream129.Load<float4>(312u + s129);
    float2 depths = stream129.Load<float2>(304u + s129);
    float far = saturate(guarded(input.pos.w - curve.x, finite(over(curve.y - curve.x))));
    float steep = 1.0f - sqrt(abs(curve.z));
    if (curve.z > 0.0f) steep = over(steep);
    float bend = (curve.w - far) * steep;
    far = curve.w > far ? guarded(curve.w * far, over(bend + far)) : mad((1.0f - curve.w) * (-1.0f + far), over((1.000001f - far) - bend), 1.0f);
    float relief = mad(depths.y - depths.x, saturate(far), depths.x) * (-LEVEL + s.relief);
    float away2 = dotAs(input.t4, input.t4);
    float3 away = rsqrt(max(away2, 1.1754944e-38f)) * input.t4;
    float slope = mad(-normal.z, away.z, mad(normal.x, -away.x, -(normal.y * away.y)));

    // Rain that ran down, and puddles that were stepped in.
    float wetness = input.t1.w;
#ifndef PED_CLIP
    [branch] if (1.0f > wetness) {
        uint w = instances.Load(body + 408u);
        float amount = f16tof32(w >> 16u);
        [branch] if (0.001f < amount) {
            float found = 0.0f;
            [branch] if ((stream128.Load(532u + s128) & 4u) != 0u) {
                float r = f16tof32(stream128.Load(492u + s128) >> 16u);
                float near = saturate(mad(-finite(over(mad(r + 1.0f, r + 1.0f, -(r * r)))), mad(-r, r, away2), 1.0f));
                [branch] if (0.001f < near) {
                    uint2 h = stream128.Load2(480u + s128);
                    float2 p = mad(f16tof32(h.x), input.t0.xy, f16tof32(h.y >> 16u));
                    float shape;
                    [branch] if (stream129.Load(1812u + s129) == draw.x) shape = puddleOwn.SampleLevel(samp1, p, 0.0f).x;
                    else {
                        float2 t = puddleOther.SampleLevel(samp1, p, 0.0f).xw;
                        shape = mad(f16tof32(w), t.x - t.y, t.y);
                    }
                    float dry = f16tof32(stream128.Load(504u + s128) >> 16u);
                    found = (((near * amount) * shape) * saturate(20.0f * mad(0.50392157f - dry, amount, -0.05f))) * saturate(10.000001f * (0.5f + normal.z));
                }
            }
            wetness = max(found, wetness);
        }
    }
#endif
    wetness = min(1.0f, wetness);
    float lit = cloth.Load<float>(picked + 3660u);
    float soak = saturate(2.5f * wetness);
    soak = stream129.Load<float>(1488u + s129) * (mad(mad(soak, -0.23f, 0.36f), soak, 0.57f) * soak);
    [branch] if (0.0f < soak) {
        float holds = saturate(lit + 1.0f), grey = mad(0.0721f, s.colour.b, mad(0.2125f, s.colour.r, 0.7154f * s.colour.g));
        [branch] if ((cb128[zero].z & 0x4000000u) == 0u) {
            float x = mad(max(-relief, 0.0f), over(depths.x * -0.5f), 1.0f);
            uint2 h = stream128.Load2(440u + s128);
            float least = f16tof32(stream128.Load(376u + s128));
            float2 darkness = stream128.Load<float2>(416u + s128);
            float by = f16tof32(h.x >> 16u);
            float k = mad(grey, darkness.x - darkness.y, darkness.y - by);
            float reach = saturate(mad(1.0f - least, saturate(1.25f * x), least) * soak), low = f16tof32(h.y);
            s.colour = mad(saturate(guarded(reach - low, finite(over(f16tof32(h.y >> 16u) - low)))), mad(k, holds, by + -1.0f), 1.0f) * s.colour;
        } else {
            uint w = instances.Load(body + 128u);
            float x = saturate(1.333333f * (-0.1f + wetness));
            x = mad(mad(x, 0.25f, -1.02f), x, 1.5f) * x;
            float4 h = stream128.Load<float4>(452u + s128);
            float3 burnt = float3(displayToLinear(byteOf(w, 0u)), displayToLinear(byteOf(w, 8u)), displayToLinear(byteOf(w, 16u)));
            float k = mad(grey, h.x - h.y, h.y + -1.0f);
            float keep = mad(k * holds, saturate(guarded(x - h.w, finite(over(h.z - h.w)))), 1.0f) * (1.0f - burnShape.Sample(samp2, input.t0.xy).x);
            s.colour = mad(keep, s.colour - burnt, burnt);
        }
    }

    // What glows or lets light through has a word of its own, for all four pixels when one has it.
    float through = glow;
    [branch] if (dirty.w == 0.0f) {
        const uint shift = (shifts >> SHIFT_SLOTS) & 12u;
        uint slot = slots.Load(min(root[3u + zero].z + SLOT_AT, 0x7fffffc0u - shift) + shift);
        through = saturate((1.0f - SOLID) - sampleOwn(slot, samp1, uv).w);
    }
    float quad = QuadReadAcrossX(through) + through;
    bool special = 0.0f < quad + QuadReadAcrossY(quad);
#if defined(PED_CLIP) && !defined(PED_BOUND)
    // With a hole among the four, each speaks for itself.
    float holes = lost ? 1.0f : 0.0f;
    holes = QuadReadAcrossX(holes) + holes;
    if (holes + QuadReadAcrossY(holes) != 0.0f) special = 0.0f < through;
#endif

    // A normal that turns within a pixel makes the surface rougher.
    float soften = SOFTEN;
    [branch] if (soften > 0.0f) {
        float3 y = ddy_coarse(world), x = ddx_coarse(world);
        float more = sqrt(min(0.18f, ((soften * 0.15915494f) * (dotAs(y, y) + dotAs(x, x))) * (stream129.Load<float>(1568u + s129) + 1.0f)));
        if (shines) sheenGloss = saturate(more + sheenGloss);
        else s.gloss = saturate(more + s.gloss);
    }

    uint frame = stream129.Load(1520u + s129);
    float dither = float((frame + 19u) & 63u);
    dither = frac(mad(0.06711056f, mad(5.588238f, dither, input.pos.x), 0.00583715f * mad(5.588238f, dither, input.pos.y)));
    dither = frac(52.982918f * (dither >= 1.0f ? 0.99999994f : dither));
    float noise = dither >= 1.0f ? 0.99999994f : dither;
    dither = mad(noise, 0.007843138f, -BYTE);
    uint type = shines ? 7u : special ? 5u : 0u;

    float2 range = stream129.Load<float2>(1728u + s129);
    float bright = saturate(guarded(max(max(s.colour.r, s.colour.g), s.colour.b) - range.x, finite(over(range.y - range.x))));
    float shine = saturate(mad(0.04f, cloth.Load<float>(row + 20u), 0.04f)), rest = mad(-bright, shine, 1.0f);
    output.rt0.xyz = saturate(1.0f - s.metal) * s.colour;
    // The normal in two times twelve bits.
    float scale = over((abs(world.y) + abs(world.x)) + abs(world.z));
    uint fold = asuint(saturate(guarded(world.z, -scale))), other = fold ^ 0x80000000u;
    float2 e;
    e.x = mad(world.x, scale, asfloat(0.0f <= guarded(world.x, scale) ? fold : other));
    e.y = mad(world.y, scale, asfloat(0.0f <= guarded(world.y, scale) ? fold : other));
    uint word = uint(mad(2047.5f, e.x, 2047.5f));
    output.rt1.x = 1.0f - s.gloss;
    output.rt1.y = BYTE * float(word & 255u);
    word |= uint(mad(2047.5f, e.y, 2047.5f)) << 12u;
    output.rt1.z = BYTE * float((word >> 8u) & 255u);
    output.rt1.w = BYTE * float((word >> 16u) & 255u);
    output.rt5 = shines ? float4(sheen, sheenGloss) : 0.0f;
    float extra = special ? through : shines ? 0.0f : mad(lit, 0.5f, 0.5f);
#ifdef PED_FLOW
    float any = QuadReadAcrossX(abs(strength)) + abs(strength);
    any = any + QuadReadAcrossY(any);
    [branch] if (flows) {
        float2 written = mad(0.0004884005f, float2(uint2(word, word >> 12u) & 4095u), -1.0f);
        if (shines) {
            float3 c = saturate(mad(noise, 0.019354839f, -0.009677419f) + sheen);
            uint green = uint(fiveBits(c.g)) << 5u;
            uint five = (uint(fiveBits(c.b)) << 10u) | green | uint(fiveBits(c.r));
            output.rt5 = float4(flowWords(written, flow, strength, noise), BYTE * float(five & 255u), BYTE * float((five >> 8u) & 255u));
            type = 18u;
        } else if (0.0f < any) {
            output.rt5 = float4(flowWords(written, flow, strength, noise), 0.0f, 0.0f);
            type = 2u;
        }
        extra = type == 0u ? 0.5f : special ? through : 0.0f;
    }
#endif
    output.rt0.w = BYTE * float((instances.Load(body + 372u) != 0u ? 32u : 0u) | type);

    output.rt2.xyz = sqrt(1.0f - sqrt(mad(s.metal, -mad(-bright, shine, s.colour), rest)));
    output.rt2.w = extra;
    float parallax = guarded(relief, over((2.879521f * max(0.17364f, slope)) * depths.y));
    parallax = asfloat((0x80000000u & asuint(parallax)) | (0x7fffffffu & asuint(sqrt(abs(parallax)))));
    output.rt3.x = saturate(saturate(mad(parallax, 0.5f, 0.5f)) + dither);
    output.rt3.y = saturate(dither + (0.50392157f - f16tof32(stream128.Load(504u + s128) >> 16u)) * wetness);
    output.rt3.z = BYTE * float(draw.x & 255u);
    output.rt3.w = BYTE * float((draw.x >> 8u) & 255u);
    float depth = over(before.z);
    output.rt4 = (float2(guarded(before.x, depth), guarded(before.y, depth)) - input.pos.xy) + (stream132.Load<float2>(68u + ((shifts >> 6u) & 12u)) * 0.5f);
    return output;
}
