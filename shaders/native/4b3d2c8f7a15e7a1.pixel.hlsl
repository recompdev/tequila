#ifndef QUAD_MASK
// BINDS: d96030873f8292b3
#else
// BINDS: 22e13457db6ee132
#endif
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 4b3d2c8f7a15e7a1.pixel.dxil shaders/native/4b3d2c8f7a15e7a1.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 4b3d2c8f7a15e7a1.quad-mask-pixel.dxil shaders/native/4b3d2c8f7a15e7a1.pixel.hlsl
// Layered walls, six-target G-buffer. The quad root has a coverage word before the view shifts.
// Numbered locals are those of the translation. Keep ordered float operations (-Gis) and the
// individual half conversions at sample boundaries.
// Values that only special surfaces need are worked out where those are packed: what is held to
// the end costs every pixel registers.
#include "gbuffer_words.hlsli"

// Neighbouring words in one read. The title caps each address on its own, a little under 2 GiB,
// which no table here comes near, so one cap does for all of them.
uint2 pair(ByteAddressBuffer src, uint base, uint offset) { return src.Load2(base + min(offset, 0x7fffffc0u - base)); }
uint3 triple(ByteAddressBuffer src, uint base, uint offset) { return src.Load3(base + min(offset, 0x7fffffc0u - base)); }

cbuffer CB0 : register(b0, space0) { uint4 cb0[5]; };
cbuffer CB129 : register(b129, space1) { uint4 cb129[4096]; };
cbuffer CB128 : register(b128, space1) { uint4 cb128[4096]; };
ByteAddressBuffer t1_132 : register(t132, space1);
ByteAddressBuffer t1_131 : register(t131, space1);
ByteAddressBuffer t1_130 : register(t130, space1);
ByteAddressBuffer t1_128 : register(t128, space1);
ByteAddressBuffer t1_129 : register(t129, space1);
ByteAddressBuffer t2_8 : register(t8, space2);
ByteAddressBuffer t2_4 : register(t4, space2);
ByteAddressBuffer t2_7 : register(t7, space2);
ByteAddressBuffer t2_5 : register(t5, space2);
ByteAddressBuffer t2_2 : register(t2, space2);
ByteAddressBuffer t2_6 : register(t6, space2);
ByteAddressBuffer t2_3 : register(t3, space2);
ByteAddressBuffer t2_1 : register(t1, space2);
ByteAddressBuffer t2_0 : register(t0, space2);
ByteAddressBuffer t2_9 : register(t9, space2);

// What the material layers leave behind. Both add to it with the same rules.
struct Surface
{
    float3 color, glow, sheen, spark;
    float4 wet;     // rgb and how much of it
    float2 gloss;   // how rough, how much light it keeps
    float lit, flake, spots, density, hue, shade, plain, sheenEdge, halo;
    uint clear, profile, type, detail;
};

float3 low3(uint word) { return float3(float((word & 255u)), float(((word >> 8u) & 255u)), float(((word >> 16u) & 255u))); }
float byteOf(uint word, uint at) { return float(((word >> at) & 255u)); }

// How far a trait has worn in at a weight whose logarithm is l.
float wear(float power, float from, uint whole, float l)
{
    float w = exp2(((power == 0.0f) ? 0.0f : (power * l)));
    return (from < w) ? ((whole == 0u) ? w : 1.0f) : 0.0f;
}

struct Layer { uint material, flags; float weight, ramp, mask; float3 paint; bool blendAlways; };

uint layerFlags(uint material, uint viewShifts)
{
    return t2_3.Load(min((material * 100u) + 48u, 0x7fffffc0u) + ((viewShifts >> 22u) & 12u));
}

// Light that comes through a layer: the way through it at this slant.
float3 through(uint material, uint viewShifts, float slant)
{
    uint at = ((viewShifts >> 28u) & 12u) + min((material * 3u) * 76u, 0x7fffff00u);
    uint depth0 = t2_0.Load(at + 12u);
    uint depth1 = t2_0.Load(at + 88u);
    uint depth2 = t2_0.Load(at + 164u);
    float thick = max(0.0f, f16tof32((depth1 >> 16u)));
    float bend = f16tof32(depth2);
    float way = ((0.0f < bend) ? (1.0f / slant) : slant) * thick;
    float lost = -1.442695f * max(0.0f, mad(abs(bend), (min(f16tof32((depth2 >> 16u)), way) - thick), thick));
    return float3(exp2((lost * f16tof32(depth1))), exp2((lost * f16tof32((depth0 >> 16u)))), exp2((lost * f16tof32(depth0))));
}

void addLayer(inout Surface s, Layer layer, uint viewShifts, uint instance, uint rampMap, float covered, float opacity, float2 noise)
{
    uint shift = (viewShifts >> 28u) & 12u;
    uint flags = layer.flags;
    uint at = shift + min((layer.material * 3u) * 76u, 0x7fffff00u);
    uint3 a0 = t2_0.Load3(at + 16u);        // color, ramp row, gloss
    uint4 z0 = t2_0.Load4(at + 60u);        // hue, spark, traits, sheen
    float4 power = asfloat(t2_1.Load4(instance + 100u));
    float2 power2 = asfloat(t2_1.Load2(instance + 116u));
    float4 from = asfloat(t2_1.Load4(instance + 128u));
    float2 from2 = asfloat(t2_1.Load2(instance + 144u));
    uint4 whole = t2_1.Load4(instance + 156u);
    uint2 whole2 = t2_1.Load2(instance + 172u);

    float3 color = 0.003921569f * low3(a0.x);
    float free = any(0.0f < color) ? 0.0f : 1.0f;
    s.plain = mad(free, layer.weight, s.plain);
    float l = log2((layer.weight * (1.0f - covered)));

    bool ramped = (flags & 0x10000000u) != 0u;
    float middle = -0.5f + layer.ramp;
    float3 part = (ramped || layer.blendAlways) ? float3(saturate(mad(layer.ramp, -2.0f, 1.0f)), saturate(mad(abs(middle), -2.0f, 1.0f)), saturate((middle + middle))) : float3(1.0f, 0.0f, 0.0f);

    float strength = (0.003921569f * wear(power.x, from.x, whole.x, l)) * byteOf(z0.w, 24u);
    if ((flags & 0x100u) != 0u) s.glow = mad(strength, color, s.glow);
    if ((flags & 0x40000000u) != 0u) s.glow = mad(strength, layer.paint, s.glow);
    if ((flags & 0x30000000u) != 0u) {
        float3 blend = low3(t2_0.Load(at + 4u)) * part.x;
        blend = mad(low3(t2_0.Load(at + 80u)), part.y, blend);
        blend = 0.003921569f * mad(low3(t2_0.Load(at + 156u)), part.z, blend);
        if (ramped) color = blend;
        if ((flags & 0x20000000u) != 0u) s.glow = mad(blend, strength, s.glow);
    }
    [branch] if (free != 0.0f) {
        Texture2DArray<float4> ramps = ResourceDescriptorHeap[rampMap];
        SamplerState edge = SamplerDescriptorHeap[64u];
        float3 looked = ramps.SampleLevel(edge, float3(layer.ramp, 0.00390625f * (0.5f + float((a0.y & 255u))), byteOf(a0.y, 8u)), 0.0f).xyz;
        color = mad((looked - color), free, color);
    }
    color = mad((layer.paint - color), layer.mask, color);

    if ((flags & 16u) == 0u) {
        float4 wet = 0.0f;
        if ((flags & 0x400u) != 0u) {
            float3 c = 0.003921569f * low3(t2_0.Load(at + 32u));
            wet = float4(c, any(0.0f < c) ? 1.0f : 0.0f);
        }
        if (ramped) {
            float3 c1 = 0.003921569f * low3(t2_0.Load(at + 108u));
            float3 c2 = 0.003921569f * low3(t2_0.Load(at + 184u));
            wet = wet * part.x;
            wet = mad(float4(c1, any(0.0f < c1) ? 1.0f : 0.0f), part.y, wet);
            wet = mad(float4(c2, any(0.0f < c2) ? 1.0f : 0.0f), part.z, wet);
        }
        s.wet = mad(wet, wear(power.y, from.y, whole.y, l), s.wet);
    }

    float3 spark = low3(z0.y);
    float flake = byteOf(z0.y, 24u);
    float lit = byteOf(z0.z, 16u);
    float4 gloss = float4(low3(a0.z), byteOf(a0.z, 24u));
    float2 shine = ((z0.x & 0x1000000u) != 0u) ? (0.003921569f * byteOf(z0.x, 16u)).xx : (0.003921569f * gloss.zw);
    float2 tone = 0.003921569f * low3(z0.x).xy;
    float2 rough;
    if (ramped) {
        uint gloss1 = t2_0.Load(at + 100u);
        uint3 z1 = t2_0.Load3(at + 136u);
        uint gloss2 = t2_0.Load(at + 176u);
        uint3 z2 = t2_0.Load3(at + 212u);
        spark = mad(low3(z2.y), part.z, mad(low3(z1.y), part.y, (spark * part.x)));
        flake = mad(byteOf(z2.y, 24u), part.z, mad(byteOf(z1.y, 24u), part.y, (flake * part.x)));
        lit = mad(byteOf(z2.z, 16u), part.z, mad(byteOf(z1.z, 16u), part.y, (lit * part.x)));
        float2 shine1 = ((z1.x & 0x1000000u) != 0u) ? (0.003921569f * byteOf(z1.x, 16u)).xx : (0.003921569f * float2(byteOf(gloss1, 16u), byteOf(gloss1, 24u)));
        float2 shine2 = ((z2.x & 0x1000000u) != 0u) ? (0.003921569f * byteOf(z2.x, 16u)).xx : (0.003921569f * float2(byteOf(gloss2, 16u), byteOf(gloss2, 24u)));
        shine = mad(shine2, part.z, mad(shine1, part.y, (shine * part.x)));
        rough = mad(low3(gloss2).xy, part.z, mad(low3(gloss1).xy, part.y, (gloss.xy * part.x)));
        tone = mad(0.003921569f, mad(low3(z2.x).xy, part.z, (low3(z1.x).xy * part.y)), (tone * part.x));
        rough = float2(0.003921569f * rough.x, 0.003921569f * (rough.y - rough.x));
        rough.x = mad(rough.y, noise.x, rough.x);
    } else {
        rough.x = 0.003921569f * mad((gloss.y - gloss.x), noise.x, gloss.x);
    }
    s.spark = mad(0.003921569f, spark, s.spark);
    s.flake = mad((0.003921569f * flake), wear(power.z, from.z, whole.z, l), s.flake);
    s.lit = mad((0.003921569f * lit), wear(power.w, from.w, whole.w, l), s.lit);
    s.gloss.x = mad(layer.weight, rough.x, s.gloss.x);
    s.gloss.y = mad(mad((shine.y - shine.x), noise.y, shine.x), layer.weight, s.gloss.y);
    s.hue = mad(tone.x, layer.weight, s.hue);
    s.shade = mad(tone.y, layer.weight, s.shade);
    s.clear |= (z0.x >> 27u) & 1u;

    float sheen = (0.003921569f * wear(power2.x, from2.x, whole2.x, l)) * float((z0.w & 255u));
    if (0.01f < sheen) {
        float3 tint = low3(t2_0.Load(at + 32u));
        float3 root = sqrt(color);
        float own = ((flags & 16u) != 0u) ? 1.0f : 0.0f;
        s.sheen = mad(mad(own, mad(0.003921569f, tint, (-root)), root), sheen, s.sheen);
        s.halo = mad(0.007843138f, byteOf(z0.w, 16u), -1.0f);
        s.type = 8u;
        color *= 0.003921569f * byteOf(z0.w, 8u);
    }
    float spots = wear(power2.y, from2.y, whole2.y, log2(layer.weight));
    s.spots = mad((0.011764707f * spots), byteOf(z0.z, 8u), s.spots);
    s.density = mad(mad(0.011764707f, float((z0.z & 255u)), (-s.density)), spots, s.density);
    s.profile = z0.z >> 24u;
    s.sheenEdge = (s.profile != 0u) ? (layer.weight * (1.0f - covered)) : 0.0f;
    if ((flags & 0x2000u) != 0u) {
        s.flake = mad((0.003921569f * layer.weight), byteOf(z0.y, 24u), s.flake);
        s.detail = layer.material;
    }
    s.color = mad((layer.weight * opacity), color, s.color);
}

// Glints: the plane is cut into cells with one point each, and the point nearest the pixel says whether it sparkles and where it faces.
static const uint low24 = 0xffffffu;
static const float unit24 = 5.9604645e-08f;

uint stir(uint a, uint b) { return 0xc083c5u * (a & low24) + b; }

// One divided by x, rounded right for all but the smallest and largest x.
float inverseOf(float x)
{
    uint bits = asuint(x);
    uint guess = asuint((1.0f / x));
    uint whole = (bits & 0x7fffffu) | 0x800000u;
    float scale = (asfloat((guess & 0x7fffffffu)) * asfloat((bits & 0x7f800000u))) * 1.1920929e-07f;
    float product = float(asint((whole * ((guess & 0x7fffffu) | 0x800000u))));
    uint better = guess - asuint(int(round((product * scale))));
    int rest = asint((whole * ((better & 0x7fffffu) | 0x800000u)) << 1u);
    better = (better - ((rest > asint(whole)) ? 1u : 0u)) + ((rest < asint((0u - whole))) ? 1u : 0u);
    return asfloat(((((bits >> 23u) & 255u) - 1u) <= 250u) ? better : guess);
}

// The nearest point's cell. Of two as near the later one in the title's order counts.
uint2 nearestCell(float2 at)
{
    float2 base = floor(at);
    float2 inside = frac(at);
    inside = float2((inside.x >= 1.0f) ? 0.99999994f : inside.x, (inside.y >= 1.0f) ? 0.99999994f : inside.y);
    float best = 1.0f;
    uint2 found = 0u;
    [loop] for (uint i = 0u; i < 9u; ++i) {
        float2 off = float2(float(i % 3u), float(i / 3u)) - 1.0f;
        uint2 cell = uint2(off + base);
        uint2 seed = uint2(stir(cell.x, 0x3c6ef35fu), stir(cell.y, 0x3c6ef35fu));
        uint a = stir(seed.y, seed.x);
        uint b = stir(a, seed.y);
        b ^= b >> 12u;
        uint c = stir(b, (a >> 12u) ^ a);
        uint d = stir(c, b);
        float2 point_ = mad(unit24, float2(float((c & low24) ^ (c >> 12u)), float((low24 & d) ^ (d >> 12u))), off - inside);
        float distance = mad(point_.x, point_.x, (point_.y * point_.y));
        if (distance <= best) {
            best = distance;
            found = cell;
        }
    }
    return found;
}

struct Glint { float hit; float3 facing; };

Glint glintAt(float2 at, float density, float roughness, uint frame)
{
    uint2 cell = nearestCell(at);
    uint x = stir(cell.x, 0x3c6ef35fu);
    uint y = stir(cell.y, 0x3c6ef35fu);
    uint a = (y & low24) * 0x4aee8au + x;
    uint b = (a & low24) * 0x4aee8au + y;
    uint c = (a & low24) * (b & low24) + 0xba4aee8au;
    b ^= b >> 12u;
    c ^= c >> 12u;
    uint d = (b & low24) * (c & low24) + ((a >> 12u) ^ a);
    uint e = low24 & ((d & low24) * (c & low24) + b);
    Glint g;
    g.hit = 0.0f;
    g.facing = float3(0.0f, 0.0f, 1.0f);
    if ((unit24 * float((low24 & d))) < density) {
        float2 shape = asfloat(t1_128.Load2((0x67cu + frame)));
        float less = -min(0.0037408713f, ((roughness * roughness) * 0.5f));
        float u = unit24 * float(e);
        float k = mad(shape.x, saturate((shape.y * roughness)), (1.0f - shape.x));
        float v = float((low24 & (d * e + c)));
        float top = mad((-u), k, 1.0f);
        float inv = 1.0f / mad((u * k), (-1.0f + sqrt(mad(roughness, roughness, less))), 1.0f);
        float turn = mad(unit24, v, (-trunc((unit24 * v))));
        float angle = (turn - round(turn)) * 6.2831855f;
        float out_ = sqrt(saturate((((-top) == 0.0f) ? 0.0f : ((-top) * inv)) + 1.0f));
        g.hit = 1.0f;
        g.facing = float3(cos(angle) * out_, sin(angle) * out_, sqrt(saturate(((top == 0.0f) ? 0.0f : (top * inv)))));
    }
    return g;
}

float3 octahedral(float3 n)
{
    float inv = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float x = (n.x == 0.0f) ? 0.0f : (n.x * inv);
    float y = (n.y == 0.0f) ? 0.0f : (n.y * inv);
    uint fold = asuint(saturate(((n.z == 0.0f) ? 0.0f : (n.z * (-inv)))));
    uint unfold = fold ^ 0x80000000u;
    uint px = uint(mad(2047.5f, mad(n.x, inv, asfloat(((0.0f <= x) ? fold : unfold))), 2047.5f));
    uint py = uint(mad(2047.5f, mad(n.y, inv, asfloat(((0.0f <= y) ? fold : unfold))), 2047.5f));
    uint both = (py << 12u) | px;
    return float3(float((px & 255u)), float(((both >> 8u) & 255u)), float(((both >> 16u) & 255u)));
}

// The frame round the stored normal n. All special surfaces give their directions in it.
struct Frame { float3 a, b, n; };

Frame frameOf(float3 n)
{
    float side = (0.0f <= n.z) ? 1.0f : -1.0f;
    float x = n.x * side;
    float inv = 1.0f / (side + n.z);
    float y = (n.y == 0.0f) ? 0.0f : (inv * n.y);
    float xy = y * n.x;
    Frame f;
    f.a = float3(xy, mad(y, n.y, (-side)), n.y);
    f.b = float3(mad((x * n.x), inv, -1.0f), xy * side, x);
    f.n = n;
    return f;
}

float along(float3 v, float3 axis) { return mad(v.z, axis.z, mad(v.x, axis.x, (v.y * axis.y))); }

// A tangent as the smaller of its two rounded parts and which one that is.
float2 roundedTangent(Frame f, float3 tangent, float steps, float unit, float noise)
{
    float a = unit * float(int((steps * min(max(mad(1.4142135f, along(tangent, f.a), noise), -1.0f), 1.0f))));
    float b = unit * float(int((steps * min(max(mad(1.4142135f, along(tangent, f.b), noise), -1.0f), 1.0f))));
    return float2(a, b);
}

float2 coatDirection(Frame f, float3 coat)
{
    float a = along(coat, f.a);
    float b = along(coat, f.b);
    float inv = 1.0f / ((abs(b) + along(coat, f.n)) + abs(a));
    return float2(mad(((b - a) * 0.5f), inv, 0.5f), mad(((a + b) * 0.5f), inv, 0.5f));
}

float2 flakes(Frame f, float3 tangent, float dither, uint amount)
{
    float2 t = roundedTangent(f, tangent, 127.0f, 0.007874016f, mad(dither, 0.015748031f, -0.007874016f));
    bool crossed = 0.0f > (t.y * t.x);
    bool swapped = abs(t.x) < abs(t.y);
    float signedAmount = asfloat(crossed ? (amount ^ 0x80000000u) : amount);
    return float2(mad(0.5019608f, ((crossed != swapped) ? 1.0f : 0.0f), mad(0.24901961f, signedAmount, 0.24901961f)), min(abs(t.x), abs(t.y)));
}

float2 anisotropy(Frame f, float3 tangent, float dither, uint profile)
{
    float2 t = roundedTangent(f, tangent, 255.0f, 0.003921569f, mad(dither, 0.007843138f, -0.003921569f));
    uint bits = profile | ((abs(t.x) < abs(t.y)) ? 1u : 0u) | ((0.0f > t.x) ? 2u : 0u) | ((0.0f > t.y) ? 4u : 0u);
    return float2((0.003921569f * float(bits)), min(abs(t.x), abs(t.y)));
}

float toDisplay(float x)
{
    return (0.0031308f < x) ? mad(exp2((0.41666666f * log2(x))), 1.055f, -0.055f) : (12.92f * x);
}

float twoNibbles(float low, float high, float dither)
{
    float noise = mad(dither, 0.13333334f, -0.06666667f);
    uint l = uint((15.0f * saturate((noise + low))));
    return 0.003921569f * float((((uint((15.0f * saturate((high + noise)))) << 4u) | l) & 255u));
}

float halfToSmall(float x) { return max(min(x, 0.0f), min(max(min(6.5e+04f, x), 0.0f), 65408.0f)); }

struct Input {
    noperspective float4 position : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    nointerpolation uint color3 : COLOR3;
    nointerpolation uint t20 : TEXCOORD20;
    nointerpolation uint front : SV_IsFrontFace;
    float4 t0 : TEXCOORD0;
    float2 t1 : TEXCOORD1;
    float2 t2 : TEXCOORD2;
    float3 t3 : TEXCOORD3;
    float3 t4 : TEXCOORD4;
    float3 t13 : TEXCOORD13;
    float4 t5 : TEXCOORD5;
    float4 t6 : TEXCOORD6;
    float3 t10 : TEXCOORD10;
    // The mesh also hands on TEXCOORD22, which nothing here reads. Declared, dxc puts it into another
    // register than the mesh does and the two no longer fit.
    float4 t19 : TEXCOORD19;
};

// How high along its material's ramp a layer stands here.
float rampAt(uint material, float seen, uint viewShifts, float3 position, float facing)
{
    uint flags = layerFlags(material, viewShifts);
    if ((flags & 128u) == 0u)
        return ((flags & 64u) != 0u) ? saturate(facing) : seen;
    uint at = ((viewShifts >> 28u) & 12u) + min((material * 3u) * 76u, 0x7fffff00u);
    uint way = t2_0.Load(at + 8u);
    uint range = t2_0.Load(at + 84u);
    float3 eye = asfloat(t1_130.Load3(((viewShifts >> 2u) & 12u)));
    float3 up = mad(0.007874016f, low3(way), -1.0f);
    float height = mad((eye.z + position.z), up.z, mad((eye.x + position.x), up.x, ((eye.y + position.y) * up.y)));
    return saturate(mad(height, f16tof32(range), f16tof32((range >> 16u))));
}

float2 layerSet(uint which, Input input) { return (which == 1u) ? input.t0.xy : ((which == 2u) ? input.t0.zw : input.t1); }

struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

Output main(Input input)
{
    Output output = (Output)0;
#ifdef QUAD_MASK
    uint rootOffset = cb0[4].z;
    uint4 masked = cb0[rootOffset + 4u];
    uint mask = masked.y;
    uint bit = (uint(input.position.x) & 1u) | ((uint(input.position.y) & 1u) << 1u);
    clip((mask & (1u << bit)) != 0u ? 1.0f : -1.0f);
    uint viewShifts = masked.w;
#else
    uint rootOffset = cb0[4].y;
    uint viewShifts = cb0[rootOffset + 4u].z;
#endif

    // Fetch descriptor words in the uniform prologue.
    uint4 materialRoot = cb0[(3u + rootOffset)];
    uint v27 = t2_8.Load((20u + ((viewShifts >> 12u) & 12u)));
    uint textureShift = (viewShifts >> 20u) & 12u;
    uint textureLimit = 0x7fffffc0u - textureShift;
    uint2 baseTextures = pair(t2_4, textureShift, materialRoot.z + 48u);
    uint3 layerTextures = triple(t2_4, textureShift, materialRoot.z + 68u);
    uint3 detailTextures = triple(t2_4, textureShift, materialRoot.z + 32u);
    uint v60 = v27 * 48u;
    uint v64 = t2_4.Load((min(materialRoot.z, textureLimit) + textureShift));
    uint v69 = (viewShifts >> 14u) & 12u;
    uint v70 = 0x7fffffc0u - v69;
    uint v73 = t2_7.Load((min((v60 + 36u), v70) + v69));
    uint4 v78 = cb129[(0u + rootOffset)];
    uint4 v83 = cb128[(0u + rootOffset)];
    uint v91 = t2_7.Load((min((v60 | 12u), v70) + v69));
    bool v93 = (cb128[(1u + rootOffset)]).y == 0x3f800000u;
    Texture2D<float4> v97 = ResourceDescriptorHeap[textureSlot(baseTextures.x)];
    SamplerState surfaceSampler = SamplerDescriptorHeap[75u];
    float v102 = v93 ? input.t0.x : input.t0.z;
    float v105 = v93 ? input.t0.y : input.t0.w;
    float4 v106 = v97.Sample(surfaceSampler, float2(v102, v105));
    Texture2D<float4> v112 = ResourceDescriptorHeap[textureSlot(layerTextures.x)];
    SamplerState detailSampler = SamplerDescriptorHeap[67u];
    float4 v115 = v112.Sample(detailSampler, float2(v102, v105));
    Texture2D<float4> v123 = ResourceDescriptorHeap[textureSlot(v64)];
    float4 v124 = v123.Sample(surfaceSampler, float2(v102, v105));
    Texture2D<float4> v131 = ResourceDescriptorHeap[textureSlot(baseTextures.y)];
    float4 v132 = v131.Sample(detailSampler, float2(v102, v105));
    uint v136 = t2_4.Load((min((materialRoot.z + 84u), textureLimit) + textureShift));
    uint v148 = t2_4.Load((min((materialRoot.z + 60u), textureLimit) + textureShift));
    uint3 overlayTextures = triple(t2_4, textureShift, materialRoot.z + 12u);
    uint v170 = (input.color3.x >> 8u) & 255u;
    float v172 = mad(input.t6.w, 0.5f, (-trunc((input.t6.w * 0.5f))));
    float v176 = v172 - round(v172);
    float v183 = asfloat(v83.w);
    float v184 = v183 * mad(saturate((-0.0019607844f + v106.y)), 2.0f, -1.0f);
    float v185 = v183 * mad(saturate((-0.0019607844f + v106.x)), 2.0f, -1.0f);
    SamplerState layerSampler = SamplerDescriptorHeap[64u];
    float v339, v340;
    if ((v78.x & 0x2000u) != 0u) {
        v339 = 0.0f;
        v340 = 0.0f;
    } else {
        uint v197 = v170 << 4u;
        uint v200 = (viewShifts >> 18u) & 12u;
        uint v202 = t2_5.Load(((v197 + 8u) + v200));
        uint v204 = v202 >> 16u;
        float v266, v267;
        if (0u != v204) {
            uint v211 = (viewShifts >> 24u) & 12u;
            uint v213 = t2_2.Load((((v204 << 6u) + 36u) + v211));
            if (0u != v213) {
                uint4 v10219 = t2_2.Load4((v204 << 6u) + v211);
                uint v221 = v10219.x & 255u;
                bool v222 = v221 > 2u;
                bool v223 = v221 > 3u;
                bool v226 = v221 == 1u;
                float v228 = v222 ? (v223 ? input.t2.x : input.t1.x) : (v226 ? input.t0.x : input.t0.z);
                float v230 = v222 ? (v223 ? input.t2.y : input.t1.y) : (v226 ? input.t0.y : input.t0.w);
                float v246 = mad(v230, f16tof32((v10219.z >> 16u)), f16tof32(v10219.y));
                float v251 = mad(v230, f16tof32((v10219.w >> 16u)), f16tof32((v10219.y >> 16u)));
                float v255 = mad(v228, f16tof32(v10219.w), v251);
                Texture2D<float4> v259 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v213))];
                float4 v260 = v259.Sample(layerSampler, float2(mad(v228, f16tof32(v10219.z), v246), v255));
                float v263 = mad(v260.x, 2.0f, -1.0f);
                v266 = mad(v260.y, 2.0f, -1.0f);
                v267 = v263;
            } else {
                v266 = 0.0f;
                v267 = 0.0f;
            }
        } else {
            v266 = 0.0f;
            v267 = 0.0f;
        }
        uint v269 = t2_5.Load((v197 + v200));
        uint v271 = v269 >> 16u;
        float v335, v336;
        if (0u != v271) {
            uint v278 = (viewShifts >> 24u) & 12u;
            uint v280 = t2_2.Load((((v271 << 6u) + 36u) + v278));
            if (0u != v280) {
                uint4 v10286 = t2_2.Load4((v271 << 6u) + v278);
                uint v288 = v10286.x & 255u;
                bool v289 = v288 > 2u;
                bool v290 = v288 > 3u;
                bool v293 = v288 == 1u;
                float v295 = v289 ? (v290 ? input.t2.x : input.t1.x) : (v293 ? input.t0.x : input.t0.z);
                float v297 = v289 ? (v290 ? input.t2.y : input.t1.y) : (v293 ? input.t0.y : input.t0.w);
                float v313 = mad(v297, f16tof32((v10286.z >> 16u)), f16tof32(v10286.y));
                float v318 = mad(v297, f16tof32((v10286.w >> 16u)), f16tof32((v10286.y >> 16u)));
                float v322 = mad(v295, f16tof32(v10286.w), v318);
                Texture2D<float4> v326 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v280))];
                float4 v327 = v326.Sample(layerSampler, float2(mad(v295, f16tof32(v10286.z), v313), v322));
                float v332 = mad(2.0f, v327.x, (-1.0f + v267));
                v335 = mad(2.0f, v327.y, (-1.0f + v266));
                v336 = v332;
            } else {
                v335 = v266;
                v336 = v267;
            }
        } else {
            v335 = v266;
            v336 = v267;
        }
        v339 = v335;
        v340 = v336;
    }
    uint instanceIndex = v73 >> 16u;
    uint localMaterial = 255u & input.color3.x;
    uint instanceOffset = instanceIndex * 0x62cu;
    uint instanceShift = (viewShifts >> 26u) & 12u;
    float instanceScale = asfloat(t2_1.Load(((instanceOffset + 0x3bcu) + instanceShift)));
    uint firstMaterial = t1_131.Load((0x400u + ((viewShifts >> 4u) & 12u)));
    uint materialIndex = firstMaterial + localMaterial;
    uint materialOffset = materialIndex * 100u;
    uint materialShift = (viewShifts >> 22u) & 12u;
    uint materialLimit = 0x7fffffc0u - materialShift;
    // The flags at byte 48 are consumed by every material path, including velocity.
    uint materialFlags = t2_3.Load(min(materialOffset + 48u, materialLimit) + materialShift);
    float v357 = (1.0f - asfloat(cb128[(15u + rootOffset)]).y) - v132.w;
    uint v358 = v91 >> 16u;
    float v362 = asfloat(t1_132.Load((0x134u + ((viewShifts >> 6u) & 12u))));
    float v762, v763;
    if ((v78.x & 0x10014u) == 0x10014u) {
        v762 = 0.0f;
        v763 = 0.0f;
    } else {
        uint v373 = t2_5.Load((((v170 << 4u) + 4u) + ((viewShifts >> 18u) & 12u)));
        uint v375 = 0xffffu & v373;
        uint v376 = v375 << 6u;
        uint v378 = (viewShifts >> 24u) & 12u;
        uint v380 = t2_2.Load((v376 + v378));
        uint v382 = v380 & 255u;
        bool v383 = v382 > 2u;
        bool v384 = v382 > 3u;
        bool v387 = v382 == 1u;
        float v389 = v383 ? (v384 ? input.t2.x : input.t1.x) : (v387 ? input.t0.x : input.t0.z);
        float v391 = v383 ? (v384 ? input.t2.y : input.t1.y) : (v387 ? input.t0.y : input.t0.w);
        uint v397 = t2_6.Load((((v358 << 5u) | 24u) + ((viewShifts >> 16u) & 12u)));
        bool suppressLayer = (v397 & 0x20000u) != 0u && (materialFlags & 8u) != 0u;
        float2 layerScales = asfloat(t2_1.Load2(instanceOffset + 0x1e4u + instanceShift));
        float v434 = instanceScale * layerScales.x;
        Texture2D<float4> v440 = ResourceDescriptorHeap[textureSlot(layerTextures.y)];
        float4 v441 = v440.Sample(detailSampler, float2((v434 * input.t0.z), (v434 * input.t0.w)));
        uint v445 = v78.x & 0x10000u;
        float v465, v466, v467;
        if (v445 != 0u) {
            v465 = 0.0f;
            v466 = 0.0f;
            v467 = 0.0f;
        } else {
            float v452 = instanceScale * layerScales.y;
            Texture2D<float4> v458 = ResourceDescriptorHeap[textureSlot(detailTextures.y)];
            float4 v459 = v458.Sample(detailSampler, float2((v452 * input.t1.x), (v452 * input.t1.y)));
            v465 = v459.x;
            v466 = v459.y;
            v467 = v459.z;
        }
        uint v468 = v78.x & 4u;
        float v481, v482, v483;
        if (v468 != 0u) {
            v481 = 0.0f;
            v482 = 0.0f;
            v483 = 0.0f;
        } else {
            Texture2D<float4> v474 = ResourceDescriptorHeap[textureSlot(overlayTextures.z)];
            float4 v475 = v474.Sample(detailSampler, float2(input.t2.x, input.t2.y));
            v481 = v475.x;
            v482 = v475.y;
            v483 = v475.z;
        }
        bool v484 = v445 == 0u;
        float3 v487 = asfloat(t2_1.Load3(((instanceOffset + 0x210u) + instanceShift)));
        float4 v493 = asfloat(t2_1.Load4(((instanceOffset + 0x200u) + instanceShift)));
        float v500 = v441.x * (suppressLayer ? 0.0f : 1.0f);
        bool v501 = v441.x == 0.0f;
        float v503 = input.color1.x - v487.x;
        float v507 = input.color1.x - v493.x;
        float v508 = input.color1.x - v493.z;
        float4 v511 = asfloat(t2_1.Load4(((instanceOffset + 0x33cu) + instanceShift)));
        float4 v518 = asfloat(t2_1.Load4(((instanceOffset + 0x34cu) + instanceShift)));
        float v528 = saturate(((v503 == 0.0f) ? 0.0f : (v503 * (1.0f / (v487.y - v487.x)))));
        float v535 = saturate(((v508 == 0.0f) ? 0.0f : (v508 * (1.0f / (v493.w - v493.z)))));
        float v540 = saturate(((v507 == 0.0f) ? 0.0f : (v507 * (1.0f / (v493.y - v493.x)))));
        float v550 = (v511.y == 0.0f) ? 0.0f : (v511.y * log2(((v528 * v528) * mad(v528, -2.0f, 3.0f))));
        float v551 = log2(((v535 * v535) * mad(v535, -2.0f, 3.0f)));
        float4 v554 = asfloat(t2_1.Load4(((instanceOffset + 0x188u) + instanceShift)));
        float v560 = asfloat(t2_1.Load(((instanceOffset + 0x160u) + instanceShift)));
        float v562 = log2(((v540 * v540) * mad(v540, -2.0f, 3.0f)));
        float v583;
        if (!(v518.w == 0.0f)) {
            float2 v567 = asfloat(t2_1.Load2(((instanceOffset + 0x1f0u) + instanceShift)));
            float v571 = input.color1.x - v567.x;
            float v576 = saturate(((v571 == 0.0f) ? 0.0f : (v571 * (1.0f / (v567.y - v567.x)))));
            v583 = (v518.w * log2(((v576 * v576) * mad(-2.0f, v576, 3.0f))));
        } else {
            v583 = 0.0f;
        }
        float v596 = exp2(((v518.y == 0.0f) ? 0.0f : (v518.y * v562)));
        bool v598 = v441.z == 0.0f;
        float v603 = (v441.y == 0.0f) ? 0.0f : (exp2(((v511.w == 0.0f) ? 0.0f : (v511.w * v551))) * v441.y);
        float v609 = v554.w * (v518.z * (v598 ? 0.0f : (exp2(v583) * v441.z)));
        float v610 = max((v554.x * (v511.x * (v501 ? 0.0f : (exp2(v550) * v441.x)))), (v560 * v500));
        float v612 = v554.y * (v511.z * v603);
        float v613 = v554.z * (v518.x * (v598 ? 0.0f : (v596 * v441.z)));
        float v633, v634, v635;
        if (v484) {
            float v629 = saturate(((0.5f - input.color1.y) * 2.0f)) * (-0.5f + v465);
            float v630 = saturate(((-0.75f + input.color1.y) * 4.0f)) * (-0.5f + v466);
            v633 = (saturate(((input.color1.y + -0.5f) * 2.0f)) * (-0.5f + v467));
            v634 = v629;
            v635 = v630;
        } else {
            v633 = 0.0f;
            v634 = 0.0f;
            v635 = 0.0f;
        }
        float v664, v665;
        if (v468 == 0u) {
            uint2 v642 = t2_1.Load2(((instanceOffset + 0x2e0u) + instanceShift));
            float v651 = (v642.x == 2u) ? v483 : ((v642.x == 1u) ? v482 : v481);
            float v655 = (v642.y == 2u) ? v483 : ((v642.y == 1u) ? v482 : v481);
            float v661 = (-0.5f + v651) * saturate(((input.color1.z + -0.5f) * 2.0f));
            v664 = ((-0.5f + v655) * saturate(((0.5f - input.color1.z) * 2.0f)));
            v665 = v661;
        } else {
            v664 = 0.0f;
            v665 = 0.0f;
        }
        float v669 = asfloat(t2_1.Load(((instanceOffset + 0x228u) + instanceShift)));
        float2 v674 = asfloat(t2_1.Load2(((instanceOffset + 0x1b8u) + instanceShift)));
        float4 v679 = asfloat(t2_1.Load4(((instanceOffset + 0x19cu) + instanceShift)));
        float v686 = mad((1.0f - v124.y), input.color1.z, (-v669));
        float v691 = saturate(((v686 == 0.0f) ? 0.0f : (v686 * (1.0f / (1.0f - v669)))));
        float v696 = mad(v679.x, v665, max(max(v610, (v674.y * v691)), max(v612, v613)));
        float v703 = saturate(mad(v679.w, v633, mad(v679.z, v635, mad(v679.y, v634, mad(v674.x, v664, v696)))));
        float v749;
        if (((v78.x & 0x20000u) == 0u) && (0u != v375)) {
            uint v709 = t2_2.Load(((v376 + 36u) + v378));
            if (0u != v709) {
                uint3 v10716 = t2_2.Load3((v375 << 6u) + v378 + 4u);
                float v729 = mad(v391, f16tof32((v10716.y >> 16u)), f16tof32(v10716.x));
                float v734 = mad(v391, f16tof32((v10716.z >> 16u)), f16tof32((v10716.x >> 16u)));
                float v738 = mad(v389, f16tof32(v10716.z), v734);
                Texture2D<float4> v742 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v709))];
                float4 v743 = v742.Sample(layerSampler, float2(mad(v389, f16tof32(v10716.y), v729), v738));
                v749 = saturate(mad(v743.x, 2.0f, (-1.0f + v703)));
            } else {
                v749 = v703;
            }
        } else {
            v749 = v703;
        }
        float2 v753 = asfloat(t2_1.Load2(((instanceOffset + 0x2bcu) + instanceShift)));
        float v759 = v487.z * mad((v753.y - v753.x), max(v749, v609), v753.x);
        v762 = (v487.z * v609);
        v763 = v759;
    }
    float v855, v856, v857, v858;
    if ((v78.x & 0x4000u) != 0u) {
        v855 = v339;
        v856 = v340;
        v857 = 0.0f;
        v858 = 0.0f;
    } else {
        uint v772 = t2_5.Load((((v170 << 4u) + 4u) + ((viewShifts >> 18u) & 12u)));
        uint v774 = v772 >> 16u;
        float v849, v850, v851, v852;
        if (0u != v774) {
            uint v781 = (viewShifts >> 24u) & 12u;
            uint v783 = t2_2.Load((((v774 << 6u) + 36u) + v781));
            if (0u != v783) {
                uint4 v10789 = t2_2.Load4((v774 << 6u) + v781);
                uint v791 = v10789.x & 255u;
                bool v792 = v791 > 2u;
                bool v793 = v791 > 3u;
                bool v796 = v791 == 1u;
                float v798 = v792 ? (v793 ? input.t2.x : input.t1.x) : (v796 ? input.t0.x : input.t0.z);
                float v800 = v792 ? (v793 ? input.t2.y : input.t1.y) : (v796 ? input.t0.y : input.t0.w);
                float v816 = mad(v800, f16tof32((v10789.z >> 16u)), f16tof32(v10789.y));
                float v821 = mad(v800, f16tof32((v10789.w >> 16u)), f16tof32((v10789.y >> 16u)));
                float v825 = mad(v798, f16tof32(v10789.w), v821);
                Texture2D<float4> v829 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v783))];
                float4 v830 = v829.Sample(layerSampler, float2(mad(v798, f16tof32(v10789.z), v816), v825));
                float v836 = saturate(((v830.z + -0.5f) * 2.0f));
                float v838 = saturate((v830.z + v830.z));
                bool v841 = (0.9f > v836) && (0.1f < v836);
                float v845 = v841 ? mad(2.0f, v830.x, (-1.0f + v340)) : v340;
                v849 = (v841 ? mad(2.0f, v830.y, (-1.0f + v339)) : v339);
                v850 = v845;
                v851 = v836;
                v852 = v838;
            } else {
                v849 = v339;
                v850 = v340;
                v851 = 0.0f;
                v852 = 0.0f;
            }
        } else {
            v849 = v339;
            v850 = v340;
            v851 = 0.0f;
            v852 = 0.0f;
        }
        v855 = v849;
        v856 = v850;
        v857 = v851;
        v858 = v852;
    }
    uint v866 = v78.x & 0x200u;
    uint4 v874 = cb128[(13u + rootOffset)];
    bool v879 = abs(asfloat(v874.y)) > 0.0f;
    uint v887 = t2_3.Load((min((materialOffset + 20u), materialLimit) + materialShift));
    uint v892 = t2_3.Load((min((materialOffset + 36u), materialLimit) + materialShift));
    float v894 = v879 ? v185 : 0.0f;
    float v895 = v879 ? v184 : 0.0f;
    float v897 = instanceScale * f16tof32(v887);
    float v899 = instanceScale * f16tof32(v892);
    float v912 = mad(0.003921569f, float(((v887 >> 16u) & 255u)), (v897 * input.t0.z));
    float v913 = mad(0.003921569f, float(((v892 >> 16u) & 255u)), (v899 * input.t0.z));
    float v914 = mad(0.003921569f, float((v892 >> 24u)), (v899 * input.t0.w));
    float v915 = mad(0.003921569f, float((v887 >> 24u)), (v897 * input.t0.w));
    float v1343, v1344, v1345, v1346, v1348, v1349, v1350;
    uint v1347;
    if (v866 != 0u) {
        v1343 = v855;
        v1344 = v856;
        v1345 = v894;
        v1346 = v895;
        v1347 = 0u;
        v1348 = v857;
        v1349 = 0.0f;
        v1350 = 0.0f;
    } else {
        uint v922 = 0x7fffffc0u - materialShift;
        float v1333, v1334, v1335, v1336, v1338, v1339, v1340;
        uint v1337;
        if ((1u == (1u & materialFlags)) && (1.0f > v763)) {
            uint3 v10936 = triple(t2_3, materialShift, materialOffset + 24u);
            uint v951 = t2_3.Load((min((materialOffset + 52u), v922) + materialShift));
            uint2 v10956 = pair(t2_3, materialShift, materialOffset + 64u);
            uint3 v10966 = triple(t2_3, materialShift, materialOffset + 80u);
            uint v978 = detailTextures.z & 0x7ffffffu;
            Texture2D<float4> v981 = ResourceDescriptorHeap[min(v978, 606782u)];
            float4 v982 = v981.Sample(detailSampler, float2(v913, v914));
            float v989 = asfloat(t2_1.Load(((instanceOffset + 0x220u) + instanceShift)));
            float v992 = float(((v10936.x >> 8u) & 255u));
            float v994 = float(((v10936.y >> 8u) & 255u));
            float v996 = float(((v10936.z >> 8u) & 255u));
            float v998 = float((v10936.z & 255u));
            float v1000 = float(((v10936.z >> 16u) & 255u));
            float v1002 = float(((v10936.y >> 16u) & 255u));
            float v1004 = float((v10936.y & 255u));
            float v1008 = float((v10936.x & 255u));
            float v1014 = float(((v10936.x >> 16u) & 255u));
            float v1026 = (input.color0.y * 0.003921569f) * mad(v992, v982.y, v994);
            float v1028 = (input.color0.x * 0.003921569f) * mad(v1008, v982.x, v1004);
            float v1032 = (input.color0.z * 0.003921569f) * mad(v1014, v982.z, v1002);
            float v1054 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v998 * v998))));
            float v1055 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v996 * v996))));
            float v1062 = float((v10966.y & 255u));
            float v1064 = 1.0f / float((v10966.z & 255u));
            float v1068 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v1000 * v1000))));
            bool v1070 = v1055 == 0.0f;
            bool v1077 = v1054 == 0.0f;
            float v1082 = saturate(exp2((v1070 ? 0.0f : (log2(saturate(v1026)) * v1055))));
            float v1083 = 1.0f / float(((v10956.y >> 8u) & 255u));
            bool v1087 = v1068 == 0.0f;
            float v1089 = 1.0f / float(((v10956.x >> 8u) & 255u));
            float v1091 = saturate(exp2((v1077 ? 0.0f : (log2(saturate(v1028)) * v1054))));
            float v1098 = saturate(exp2((v1087 ? 0.0f : (log2(saturate(v1032)) * v1068))));
            float v1112 = (254.99998f * v1089) * mad(-0.003921569f, float((v10956.x & 255u)), v1091);
            float v1114 = mad(-0.003921569f, float(((v10956.y >> 16u) & 255u)), v1098);
            float v1115 = (254.99998f * v1083) * mad(-0.003921569f, float((v10956.y & 255u)), v1082);
            float v1119 = mad(-0.003921569f, float((v10966.x & 255u)), v1091);
            float v1120 = f16tof32(v951);
            float v1121 = mad(-0.003921569f, float(((v10956.x >> 16u) & 255u)), -0.0f);
            float v1123 = saturate(v1115) + saturate(v1112);
            float v1128 = saturate(((v1082 + v1091) + v1098));
            float v1130 = mad(-0.003921569f, float(((v10966.y >> 16u) & 255u)), v1098);
            float v1133 = mad(v1120, v124.z, v1121) * (254.99998f * (1.0f / float((v10956.x >> 24u))));
            float v1135 = v1123 + saturate((v1114 * (254.99998f * (1.0f / float((v10956.y >> 24u))))));
            float v1140 = (254.99998f * (1.0f / float(((v10966.y >> 8u) & 255u)))) * mad(-0.003921569f, v1062, v1082);
            float v1141 = mad(-0.003921569f, float(((v10966.x >> 16u) & 255u)), -0.0f);
            float v1143 = 254.99998f * (1.0f / float((v10966.x >> 24u)));
            float v1147 = v1130 * (254.99998f * (1.0f / float((v10966.y >> 24u))));
            float v1150 = ((254.99998f * (1.0f / float(((v10966.x >> 8u) & 255u)))) * v1119) * (254.99998f * v1064);
            float v1151 = saturate(v1150);
            float v1154 = 254.99998f * (1.0f / float((v10966.z >> 24u)));
            float v1157 = saturate((v1140 * (254.99998f * (1.0f / float(((v10966.z >> 8u) & 255u)))))) + v1151;
            float v1158 = v989 * max(v857, saturate((saturate(v1133) + saturate(v1135))));
            float v1161 = v1157 + saturate((v1147 * (254.99998f * (1.0f / float(((v10966.z >> 16u) & 255u))))));
            float v1163 = max(saturate(v1161), saturate(((mad(v1120, v124.z, v1141) * v1143) * v1154)));
            float v1164 = saturate(v1158);
            if (0u != asuint(v1128)) {
                uint v1168 = 0x20000u & materialFlags;
                bool v1169 = 0u == v1168;
                float v1305, v1306, v1307, v1308, v1310;
                uint v1309;
                if (v1169) {
                    float v1172 = input.color0.x * 0.003921569f;
                    float v1173 = input.color0.y * 0.003921569f;
                    float v1174 = input.color0.z * 0.003921569f;
                    // The offset is constant over the quad. Use the hardware coarse
                    // differences (lanes 1 - 0 and 2 - 0) of the original UV.
                    float2 uv = float2(v913, v914);
                    float2 footprint = max(abs(ddx_coarse(uv)), abs(ddy_coarse(uv)));
                    float v1201 = sqrt(mad(footprint.y, footprint.y, footprint.x * footprint.x));
                    Texture2D<float4> v1205 = ResourceDescriptorHeap[min(v978, 606782u)];
                    float4 v1206 = v1205.Sample(detailSampler, float2((v1201 + v913), v914));
                    float4 v1212 = v1205.Sample(detailSampler, float2(v913, (v1201 + v914)));
                    uint v1219 = t2_3.Load((min((materialOffset + 40u), v922) + materialShift));
                    float v1221 = 1.0f / (0.0001f + v1201);
                    float v1242 = float(((v1219 >> 16u) & 255u));
                    float v1244 = mad(-0.003921569f, v1242, v1128);
                    float v1262 = exp2((v1070 ? 0.0f : (log2(saturate((v1173 * mad(v992, v1206.y, v994)))) * v1055)));
                    float v1266 = exp2((v1077 ? 0.0f : (log2(saturate((v1172 * mad(v1008, v1206.x, v1004)))) * v1054)));
                    float v1268 = exp2((v1087 ? 0.0f : (log2(saturate((v1174 * mad(v1014, v1206.z, v1002)))) * v1068)));
                    float v1270 = exp2((v1070 ? 0.0f : (log2(saturate((v1173 * mad(v992, v1212.y, v994)))) * v1055)));
                    float v1273 = exp2((v1077 ? 0.0f : (log2(saturate((v1172 * mad(v1008, v1212.x, v1004)))) * v1054)));
                    float v1276 = exp2((v1087 ? 0.0f : (log2(saturate((v1174 * mad(v1014, v1212.z, v1002)))) * v1068)));
                    float v1281 = 254.99998f * (1.0f / (float((v1219 >> 24u)) - v1242));
                    float v1282 = mad(-0.003921569f, v1242, saturate(((saturate(v1262) + saturate(v1266)) + saturate(v1268))));
                    float v1286 = saturate((v1244 * v1281));
                    float v1289 = mad(-0.003921569f, v1242, saturate(((saturate(v1270) + saturate(v1273)) + saturate(v1276))));
                    float v1297 = (0.010000001f * v1221) * (saturate((v1289 * v1281)) - v1286);
                    float v1298 = (1e+01f * (saturate((v1282 * v1281)) - v1286)) * (0.001f * v1221);
                    float v1299 = f16tof32(v1219);
                    float v1300 = mad(v1297, v1299, v895);
                    float v1302 = mad(v1298, v1299, v894);
                    float v1303 = mad(v1298, v1299, v856);
                    v1305 = mad(v1297, v1299, v855);
                    v1306 = v1303;
                    v1307 = v1302;
                    v1308 = v1300;
                    v1309 = 0u;
                    v1310 = v1244;
                } else {
                    v1305 = v855;
                    v1306 = v856;
                    v1307 = v894;
                    v1308 = v895;
                    v1309 = v1168;
                    v1310 = v1128;
                }
                if (v1169) {
                    v1333 = v1305;
                    v1334 = v1306;
                    v1335 = v1307;
                    v1336 = v1308;
                    v1337 = v1309;
                    v1338 = v1158;
                    v1339 = v1163;
                    v1340 = v1164;
                } else {
                    uint v1315 = t2_3.Load((min((materialOffset + 40u), v922) + materialShift));
                    float v1318 = float(((v1315 >> 16u) & 255u));
                    float v1325 = mad(-0.003921569f, v1318, v1310) * (254.99998f * (1.0f / (float((v1315 >> 24u)) - v1318)));
                    uint v1330 = asuint((saturate(v1325) * (-f16tof32(v1315))));
                    v1333 = v1305;
                    v1334 = v1306;
                    v1335 = v1307;
                    v1336 = v1308;
                    v1337 = v1330;
                    v1338 = v1158;
                    v1339 = v1163;
                    v1340 = v1164;
                }
            } else {
                v1333 = v855;
                v1334 = v856;
                v1335 = v894;
                v1336 = v895;
                v1337 = 0u;
                v1338 = v1158;
                v1339 = v1163;
                v1340 = v1164;
            }
        } else {
            v1333 = v855;
            v1334 = v856;
            v1335 = v894;
            v1336 = v895;
            v1337 = 0u;
            v1338 = v857;
            v1339 = 0.0f;
            v1340 = 0.0f;
        }
        v1343 = v1333;
        v1344 = v1334;
        v1345 = v1335;
        v1346 = v1336;
        v1347 = v1337;
        v1348 = v1338;
        v1349 = v1339;
        v1350 = v1340;
    }
    uint v1351 = v78.x & 0x100u;
    float v1503, v1504;
    if (v1351 != 0u) {
        v1503 = v858;
        v1504 = 0.0f;
    } else {
        uint v1356 = 0x7fffffc0u - materialShift;
        float v1499, v1500;
        if ((1u == (1u & materialFlags)) && (1.0f > v1350)) {
            uint3 v11370 = triple(t2_3, materialShift, materialOffset + 8u);
            uint v1388 = t2_3.Load((min((materialOffset + 72u), v1356) + materialShift));
            bool v1392 = 1u == ((materialFlags >> 1u) & 1u);
            float v1395 = asfloat(t2_1.Load(((instanceOffset + 0x224u) + instanceShift)));
            Texture2D<float4> v1401 = ResourceDescriptorHeap[textureSlot(layerTextures.z)];
            float4 v1402 = v1401.Sample(detailSampler, float2(v912, v915));
            Texture2D<float4> v1409 = ResourceDescriptorHeap[textureSlot(detailTextures.z)];
            float4 v1410 = v1409.Sample(detailSampler, float2(v913, v914));
            float v1419 = float((v11370.z & 255u));
            float v1421 = float(((v11370.z >> 8u) & 255u));
            float v1423 = float(((v11370.z >> 16u) & 255u));
            float v1435 = mad(float((v11370.x & 255u)), (v1392 ? v1410.x : v1402.x), float((v11370.y & 255u)));
            float v1440 = v1392 ? v1410.y : v1402.y;
            float v1441 = mad(float(((v11370.x >> 8u) & 255u)), v1440, float(((v11370.y >> 8u) & 255u)));
            float v1443 = mad(-0.003921569f, (input.color0.z + input.color0.y), -0.0f);
            float v1444 = mad(v1443, float(((v1388 >> 16u) & 255u)), input.color0.x);
            float v1453 = saturate(((input.color0.y * 0.003921569f) * v1441));
            float v1456 = v1392 ? v1410.z : v1402.z;
            float v1457 = mad(float(((v11370.x >> 16u) & 255u)), v1456, float(((v11370.y >> 16u) & 255u)));
            float v1460 = saturate(((input.color0.z * 0.003921569f) * v1457));
            float v1462 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v1419 * v1419))));
            float v1464 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v1421 * v1421))));
            float v1466 = 1e+02f * (1.0f / max(0.001f, (0.0015378703f * (v1423 * v1423))));
            float v1470 = (v1462 == 0.0f) ? 0.0f : (log2(saturate(((0.003921569f * v1435) * saturate(v1444)))) * v1462);
            float v1480 = saturate(exp2(((v1464 == 0.0f) ? 0.0f : (log2(v1453) * v1464))));
            float v1482 = saturate(exp2(((v1466 == 0.0f) ? 0.0f : (log2(v1460) * v1466))));
            float v1488 = max(v858, saturate(((v1480 + saturate(exp2(v1470))) + v1482)));
            float v1492 = mad(-0.003921569f, float((v1388 & 255u)), v1488);
            float v1496 = saturate((v1492 * (254.99998f * (1.0f / float(((v1388 >> 8u) & 255u)))))) * (1.0f - v1348);
            float v1497 = v1395 * v1496;
            v1499 = v1488;
            v1500 = v1497;
        } else {
            v1499 = v858;
            v1500 = 0.0f;
        }
        v1503 = v1499;
        v1504 = v1500;
    }
    SamplerState v1506 = SamplerDescriptorHeap[71u];
    uint v1508 = v78.x & 0x1000u;
    bool v1510 = v1508 == 0u;
    float v1511 = (1.0f - v1348) - v1504;
    float v1845, v1846, v1847, v1848, v1849, v1850, v1851, v1852, v1853, v1854;
    float v1855, v1856, v1857, v2194, v2195, v2196, v2197, v2198, v2199, v2200;
    float v2201, v2202, v2203, v2204;
    uint v1841, v1842, v1843, v1844, v2190, v2191, v2192, v2193;
    if (v1508 != 0u) {
        v1841 = 0u;
        v1842 = 0u;
        v1843 = 0u;
        v1844 = 0u;
        v1845 = 0.0f;
        v1846 = v115.z;
        v1847 = 0.0f;
        v1848 = v1511;
        v1849 = 1.0f;
        v1850 = v763;
        v1851 = v1348;
        v1852 = v1511;
        v1853 = v1504;
        v1854 = 0.0f;
        v1855 = 0.0f;
        v1856 = 0.0f;
        v1857 = 1.0f;
        v2190 = 0u;
        v2191 = 0u;
        v2192 = 0u;
        v2193 = 0u;
        v2194 = 0.0f;
        v2195 = v115.z;
        v2196 = 0.0f;
        v2197 = v763;
        v2198 = v1348;
        v2199 = v1511;
        v2200 = v1504;
        v2201 = 0.0f;
        v2202 = 0.0f;
        v2203 = 0.0f;
        v2204 = 1.0f;
    } else {
        uint v1518 = t2_5.Load((((v170 << 4u) + 8u) + ((viewShifts >> 18u) & 12u)));
        uint v1520 = 0xffffu & v1518;
        float v1822, v1823, v1824, v1825, v1826, v1827, v1828, v1829, v1830, v1831;
        float v1832, v1833, v1834;
        uint v1818, v1819, v1820, v1821;
        if (0u != v1520) {
            uint v1524 = v1520 << 6u;
            uint v1526 = (viewShifts >> 24u) & 12u;
            uint4 v11528 = t2_2.Load4((v1520 << 6u) + v1526);
            uint v1530 = v11528.x & 255u;
            bool v1531 = v1530 > 2u;
            bool v1532 = v1530 > 3u;
            bool v1535 = v1530 == 1u;
            float v1537 = v1531 ? (v1532 ? input.t2.x : input.t1.x) : (v1535 ? input.t0.x : input.t0.z);
            float v1539 = v1531 ? (v1532 ? input.t2.y : input.t1.y) : (v1535 ? input.t0.y : input.t0.w);
            float v1560 = mad(v1539, f16tof32((v11528.w >> 16u)), f16tof32((v11528.y >> 16u)));
            float v1562 = mad(v1537, f16tof32(v11528.z), mad(v1539, f16tof32((v11528.z >> 16u)), f16tof32(v11528.y)));
            float v1564 = mad(v1537, f16tof32(v11528.w), v1560);
            if ((1.0f > v1564) && ((0.0f < v1564) && ((1.0f > v1562) && (0.0f < v1562)))) {
                uint v1576 = t2_2.Load(((v1524 + 36u) + v1526));
                bool v1578 = 0u != v1576;
                float v1785, v1786, v1787, v1788, v1789, v1790, v1791, v1792, v1793, v1794;
                uint v1781, v1782, v1783, v1784;
                if (v1578) {
                    Texture2D<float4> v1584 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v1576))];
                    float4 v1585 = v1584.Sample(v1506, float2(v1562, v1564));
                    float v1592 = asfloat(t2_2.Load(((v1524 + 48u) + v1526)));
                    float v1753, v1754, v1755, v1756;
                    uint v1749, v1750, v1751, v1752;
                    if (abs(v1592) > 0.0f) {
                        uint4 v11625 = t2_2.Load4((v1520 << 6u) + v1526 + 16u);
                        uint v1641 = t2_2.Load(((v1524 + 32u) + v1526));
                        float v1643 = 0.003921569f * v1585.x;
                        float v1644 = 0.003921569f * v1585.y;
                        float v1665 = 0.003921569f * float((v11625.y >> 24u));
                        float v1669 = 0.003921569f * float((v11625.z >> 24u));
                        float v1670 = v1644 * float((v11625.z & 255u));
                        float v1671 = v1644 * float(((v11625.z >> 8u) & 255u));
                        float v1672 = v1644 * float(((v11625.z >> 16u) & 255u));
                        float v1673 = (v1643 * float((v11625.y & 255u))) * v1665;
                        float v1674 = (v1643 * float(((v11625.y >> 8u) & 255u))) * v1665;
                        float v1675 = 0.003921569f * float((v1641 & 255u));
                        float v1676 = v1665 * v1585.x;
                        float v1677 = (v1643 * float(((v11625.y >> 16u) & 255u))) * v1665;
                        float v1702 = mad(float(((v11625.x >> 8u) & 255u)), (v1669 * v1585.y), (float((v11625.x & 255u)) * v1676));
                        float v1705 = 0.003921569f * float((v11625.w >> 24u));
                        float v1706 = 0.003921569f * v1585.z;
                        float v1707 = 0.003921569f * float(((v1641 >> 8u) & 255u));
                        float v1709 = v1706 * float((v11625.w & 255u));
                        float v1710 = v1706 * float(((v11625.w >> 8u) & 255u));
                        float v1711 = v1706 * float(((v11625.w >> 16u) & 255u));
                        float v1717 = mad(float(((v11625.x >> 16u) & 255u)), (v1705 * v1585.z), v1702);
                        uint v1726 = asuint(((0.003921569f * v1511) * (v1585.w * v1717)));
                        float v1729 = 0.003921569f * float(((v1641 >> 16u) & 255u));
                        float v1731 = v1511 * v1585.w;
                        float v1735 = saturate((mad(v1709, v1705, mad(v1670, v1669, v1673)) * v1585.w));
                        float v1737 = saturate((mad(v1710, v1705, mad(v1671, v1669, v1674)) * v1585.w));
                        float v1739 = saturate((mad(v1711, v1705, mad(v1672, v1669, v1677)) * v1585.w));
                        uint v1741 = asuint((v1731 * mad(v1729, (v1709 * v1705), mad(v1707, (v1670 * v1669), (v1675 * v1673)))));
                        uint v1745 = asuint((v1731 * mad(v1729, (v1711 * v1705), mad(v1707, (v1672 * v1669), (v1675 * v1677)))));
                        float v1747 = saturate((mad(v1705, v1585.z, mad(v1669, v1585.y, v1676)) * v1585.w));
                        v1749 = asuint((v1731 * mad(v1729, (v1710 * v1705), mad(v1707, (v1671 * v1669), (v1675 * v1674)))));
                        v1750 = v1741;
                        v1751 = v1745;
                        v1752 = v1726;
                        v1753 = v1735;
                        v1754 = v1737;
                        v1755 = v1739;
                        v1756 = v1747;
                    } else {
                        uint v1599 = t2_2.Load(((v1524 + 16u) + v1526));
                        uint v1603 = t2_2.Load(((v1524 + 32u) + v1526));
                        float v1606 = v1585.x * v1585.w;
                        float v1607 = v1585.y * v1585.w;
                        float v1608 = v1585.z * v1585.w;
                        uint v1614 = asuint(((0.003921569f * v1585.w) * float((v1599 & 255u))));
                        float v1615 = 0.003921569f * float((v1603 & 255u));
                        uint v1617 = asuint((v1615 * v1606));
                        uint v1621 = asuint((v1615 * v1608));
                        v1749 = asuint((v1615 * v1607));
                        v1750 = v1617;
                        v1751 = v1621;
                        v1752 = v1614;
                        v1753 = v1606;
                        v1754 = v1607;
                        v1755 = v1608;
                        v1756 = v1585.w;
                    }
                    float v1757 = 1.0f - v1756;
                    uint v1759 = (v11528.x >> 8u) & 255u;
                    float v1763 = (v1759 > 2u) ? (v1757 * v763) : v763;
                    bool v1765 = v1759 > 1u;
                    float v1766 = v1765 ? (v1757 * v1348) : v1348;
                    float v1767 = v1765 ? (v1757 * v1504) : v1504;
                    bool v1768 = v1759 != 0u;
                    float v1770 = v1768 ? 1.0f : v1757;
                    float v1771 = (1.0f - v1766) - v1767;
                    float v1772 = (v1756 * v1753) * v1771;
                    float v1774 = (v1756 * v1754) * v1771;
                    float v1776 = v1768 ? v1757 : 1.0f;
                    float v1777 = (v1756 * v1755) * v1771;
                    float v1779 = v1768 ? (v1771 * v1757) : v1771;
                    v1781 = v1749;
                    v1782 = v1750;
                    v1783 = v1751;
                    v1784 = v1752;
                    v1785 = v1771;
                    v1786 = v1776;
                    v1787 = v1763;
                    v1788 = v1766;
                    v1789 = v1779;
                    v1790 = v1767;
                    v1791 = v1777;
                    v1792 = v1772;
                    v1793 = v1774;
                    v1794 = v1770;
                } else {
                    v1781 = 0u;
                    v1782 = 0u;
                    v1783 = 0u;
                    v1784 = 0u;
                    v1785 = v1511;
                    v1786 = 1.0f;
                    v1787 = v763;
                    v1788 = v1348;
                    v1789 = v1511;
                    v1790 = v1504;
                    v1791 = 0.0f;
                    v1792 = 0.0f;
                    v1793 = 0.0f;
                    v1794 = 1.0f;
                }
                uint v1797 = t2_2.Load(((v1524 + 40u) + v1526));
                if (0u != v1797) {
                    Texture2D<float4> v1805 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v1797))];
                    float4 v1806 = v1805.Sample(layerSampler, float2(v1562, v1564));
                    float v1813 = (v1578 ? v1794 : v1806.w) * v1785;
                    float v1814 = v1813 * v1806.x;
                    float v1815 = v1813 * v1806.y;
                    float v1816 = mad(v1813, (v1806.z - v115.z), v115.z);
                    v1818 = v1781;
                    v1819 = v1782;
                    v1820 = v1783;
                    v1821 = v1784;
                    v1822 = v1815;
                    v1823 = v1816;
                    v1824 = v1814;
                    v1825 = v1785;
                    v1826 = v1786;
                    v1827 = v1787;
                    v1828 = v1788;
                    v1829 = v1789;
                    v1830 = v1790;
                    v1831 = v1791;
                    v1832 = v1792;
                    v1833 = v1793;
                    v1834 = v1794;
                } else {
                    v1818 = v1781;
                    v1819 = v1782;
                    v1820 = v1783;
                    v1821 = v1784;
                    v1822 = 0.0f;
                    v1823 = v115.z;
                    v1824 = 0.0f;
                    v1825 = v1785;
                    v1826 = v1786;
                    v1827 = v1787;
                    v1828 = v1788;
                    v1829 = v1789;
                    v1830 = v1790;
                    v1831 = v1791;
                    v1832 = v1792;
                    v1833 = v1793;
                    v1834 = v1794;
                }
            } else {
                v1818 = 0u;
                v1819 = 0u;
                v1820 = 0u;
                v1821 = 0u;
                v1822 = 0.0f;
                v1823 = v115.z;
                v1824 = 0.0f;
                v1825 = v1511;
                v1826 = 1.0f;
                v1827 = v763;
                v1828 = v1348;
                v1829 = v1511;
                v1830 = v1504;
                v1831 = 0.0f;
                v1832 = 0.0f;
                v1833 = 0.0f;
                v1834 = 1.0f;
            }
        } else {
            v1818 = 0u;
            v1819 = 0u;
            v1820 = 0u;
            v1821 = 0u;
            v1822 = 0.0f;
            v1823 = v115.z;
            v1824 = 0.0f;
            v1825 = v1511;
            v1826 = 1.0f;
            v1827 = v763;
            v1828 = v1348;
            v1829 = v1511;
            v1830 = v1504;
            v1831 = 0.0f;
            v1832 = 0.0f;
            v1833 = 0.0f;
            v1834 = 1.0f;
        }
        v1841 = v1818;
        v1842 = v1819;
        v1843 = v1820;
        v1844 = v1821;
        v1845 = v1822;
        v1846 = v1823;
        v1847 = v1824;
        v1848 = v1825;
        v1849 = v1826;
        v1850 = v1827;
        v1851 = v1828;
        v1852 = v1829;
        v1853 = v1830;
        v1854 = v1831;
        v1855 = v1832;
        v1856 = v1833;
        v1857 = v1834;
        v2190 = v1818;
        v2191 = v1819;
        v2192 = v1820;
        v2193 = v1821;
        v2194 = v1822;
        v2195 = v1823;
        v2196 = v1824;
        v2197 = v1827;
        v2198 = v1828;
        v2199 = v1829;
        v2200 = v1830;
        v2201 = v1831;
        v2202 = v1832;
        v2203 = v1833;
        v2204 = v1834;
    }
    if (v1510) {
        uint v1862 = t2_5.Load(((v170 << 4u) + ((viewShifts >> 18u) & 12u)));
        uint v1864 = 0xffffu & v1862;
        float v2178, v2179, v2180, v2181, v2182, v2183, v2184, v2185, v2186, v2187;
        float v2188;
        uint v2174, v2175, v2176, v2177;
        if (0u != v1864) {
            uint v1868 = v1864 << 6u;
            uint v1870 = (viewShifts >> 24u) & 12u;
            uint4 v11872 = t2_2.Load4((v1864 << 6u) + v1870);
            uint v1874 = v11872.x & 255u;
            bool v1875 = v1874 > 2u;
            bool v1876 = v1874 > 3u;
            bool v1879 = v1874 == 1u;
            float v1881 = v1875 ? (v1876 ? input.t2.x : input.t1.x) : (v1879 ? input.t0.x : input.t0.z);
            float v1883 = v1875 ? (v1876 ? input.t2.y : input.t1.y) : (v1879 ? input.t0.y : input.t0.w);
            float v1904 = mad(v1883, f16tof32((v11872.w >> 16u)), f16tof32((v11872.y >> 16u)));
            float v1906 = mad(v1881, f16tof32(v11872.z), mad(v1883, f16tof32((v11872.z >> 16u)), f16tof32(v11872.y)));
            float v1908 = mad(v1881, f16tof32(v11872.w), v1904);
            if ((1.0f > v1908) && ((0.0f < v1908) && ((1.0f > v1906) && (0.0f < v1906)))) {
                uint v1920 = t2_2.Load(((v1868 + 36u) + v1870));
                bool v1922 = 0u != v1920;
                float v2141, v2142, v2143, v2144, v2145, v2146, v2147, v2148, v2149, v2150;
                uint v2137, v2138, v2139, v2140;
                if (v1922) {
                    Texture2D<float4> v1928 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v1920))];
                    float4 v1929 = v1928.Sample(v1506, float2(v1906, v1908));
                    float v1936 = asfloat(t2_2.Load(((v1868 + 48u) + v1870)));
                    float v2091, v2092, v2093, v2094, v2095, v2096, v2097, v2098;
                    if (abs(v1936) > 0.0f) {
                        uint4 v11965 = t2_2.Load4((v1864 << 6u) + v1870 + 16u);
                        uint v1981 = t2_2.Load(((v1868 + 32u) + v1870));
                        float v1983 = 0.003921569f * v1929.x;
                        float v1984 = 0.003921569f * v1929.y;
                        float v2002 = 0.003921569f * float((v11965.y >> 24u));
                        float v2006 = v1984 * float((v11965.z & 255u));
                        float v2007 = v1984 * float(((v11965.z >> 8u) & 255u));
                        float v2008 = (v1983 * float(((v11965.y >> 8u) & 255u))) * v2002;
                        float v2012 = 0.003921569f * float((v11965.z >> 24u));
                        float v2013 = v1984 * float(((v11965.z >> 16u) & 255u));
                        float v2014 = (v1983 * float((v11965.y & 255u))) * v2002;
                        float v2015 = (v1983 * float(((v11965.y >> 16u) & 255u))) * v2002;
                        float v2016 = 0.003921569f * float((v1981 & 255u));
                        float v2019 = v2002 * v1929.x;
                        float v2044 = mad(float(((v11965.x >> 8u) & 255u)), (v2012 * v1929.y), (float((v11965.x & 255u)) * v2019));
                        float v2045 = 0.003921569f * float((v11965.w >> 24u));
                        float v2046 = 0.003921569f * v1929.z;
                        float v2047 = 0.003921569f * float(((v1981 >> 8u) & 255u));
                        float v2049 = v2046 * float((v11965.w & 255u));
                        float v2050 = v2046 * float(((v11965.w >> 8u) & 255u));
                        float v2051 = v2046 * float(((v11965.w >> 16u) & 255u));
                        float v2057 = mad(float(((v11965.x >> 16u) & 255u)), (v2045 * v1929.z), v2044);
                        float v2064 = 0.003921569f * float(((v1981 >> 16u) & 255u));
                        float v2068 = saturate((mad(v2049, v2045, mad(v2006, v2012, v2014)) * v1929.w));
                        float v2074 = saturate((mad(v2051, v2045, mad(v2013, v2012, v2015)) * v1929.w));
                        float v2080 = saturate((mad(v2045, v1929.z, mad(v2012, v1929.y, v2019)) * v1929.w));
                        float v2082 = v1852 * (v1857 * mad(v2064, (v2049 * v2045), mad(v2047, (v2006 * v2012), (v2016 * v2014))));
                        float v2083 = v1852 * (v1857 * mad(v2064, (v2050 * v2045), mad(v2047, (v2007 * v2012), (v2016 * v2008))));
                        float v2084 = v1852 * (v1857 * mad(v2064, (v2051 * v2045), mad(v2047, (v2013 * v2012), (v2016 * v2015))));
                        float v2086 = saturate((mad(v2050, v2045, mad(v2007, v2012, v2008)) * v1929.w));
                        float v2087 = v2082 * v1929.w;
                        float v2088 = v2083 * v1929.w;
                        float v2089 = v2084 * v1929.w;
                        v2091 = ((v1857 * (0.003921569f * (v1852 * v2057))) * v1929.w);
                        v2092 = v2080;
                        v2093 = v2068;
                        v2094 = v2087;
                        v2095 = v2086;
                        v2096 = v2074;
                        v2097 = v2088;
                        v2098 = v2089;
                    } else {
                        uint v1943 = t2_2.Load(((v1868 + 16u) + v1870));
                        uint v1947 = t2_2.Load(((v1868 + 32u) + v1870));
                        float v1949 = v1929.x * v1929.w;
                        float v1950 = v1929.y * v1929.w;
                        float v1951 = v1929.z * v1929.w;
                        float v1958 = 0.003921569f * float((v1947 & 255u));
                        float v1959 = v1958 * v1949;
                        float v1960 = v1958 * v1950;
                        float v1961 = v1958 * v1951;
                        v2091 = ((0.003921569f * v1929.w) * float((v1943 & 255u)));
                        v2092 = v1929.w;
                        v2093 = v1949;
                        v2094 = v1959;
                        v2095 = v1950;
                        v2096 = v1951;
                        v2097 = v1960;
                        v2098 = v1961;
                    }
                    float v2099 = 1.0f - v2092;
                    uint v2102 = asuint((v2091 + asfloat(v1844)));
                    uint v2103 = (v11872.x >> 8u) & 255u;
                    bool v2104 = v2103 > 1u;
                    uint v2110 = asuint((v2098 + asfloat(v1843)));
                    uint v2116 = asuint((v2094 + asfloat(v1842)));
                    float v2117 = v2104 ? (v2099 * v1851) : v1851;
                    float v2118 = v2104 ? (v2099 * v1853) : v1853;
                    float v2122 = v2099 * v1857;
                    float v2123 = (v2103 > 2u) ? (v2099 * v1850) : v1850;
                    float v2126 = ((1.0f - v2117) - v2118) * v1849;
                    float v2128 = mad((v2092 * v2093), v2126, v1855);
                    float v2129 = mad((v2092 * v2095), v2126, v1856);
                    float v2130 = mad((v2092 * v2096), v2126, v1854);
                    bool v2131 = v2103 == 0u;
                    float v2133 = v2131 ? (v2122 * v2099) : v2122;
                    float v2135 = v2131 ? v2126 : (v2126 * v2099);
                    v2137 = asuint((v2097 + asfloat(v1841)));
                    v2138 = v2116;
                    v2139 = v2110;
                    v2140 = v2102;
                    v2141 = v2126;
                    v2142 = v2123;
                    v2143 = v2117;
                    v2144 = v2092;
                    v2145 = v2135;
                    v2146 = v2118;
                    v2147 = v2130;
                    v2148 = v2128;
                    v2149 = v2129;
                    v2150 = v2133;
                } else {
                    v2137 = v1841;
                    v2138 = v1842;
                    v2139 = v1843;
                    v2140 = v1844;
                    v2141 = v1848;
                    v2142 = v1850;
                    v2143 = v1851;
                    v2144 = 0.0f;
                    v2145 = v1852;
                    v2146 = v1853;
                    v2147 = v1854;
                    v2148 = v1855;
                    v2149 = v1856;
                    v2150 = v1857;
                }
                uint v2153 = t2_2.Load(((v1868 + 40u) + v1870));
                if (0u != v2153) {
                    Texture2D<float4> v2161 = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(v2153))];
                    float4 v2162 = v2161.Sample(layerSampler, float2(v1906, v1908));
                    float v2169 = (v1922 ? v2144 : v2162.w) * v2141;
                    float v2170 = mad(v2169, v2162.x, v1847);
                    float v2171 = mad(v2169, v2162.y, v1845);
                    float v2172 = mad(v2169, (v2162.z - v1846), v1846);
                    v2174 = v2137;
                    v2175 = v2138;
                    v2176 = v2139;
                    v2177 = v2140;
                    v2178 = v2171;
                    v2179 = v2172;
                    v2180 = v2170;
                    v2181 = v2142;
                    v2182 = v2143;
                    v2183 = v2145;
                    v2184 = v2146;
                    v2185 = v2147;
                    v2186 = v2148;
                    v2187 = v2149;
                    v2188 = v2150;
                } else {
                    v2174 = v2137;
                    v2175 = v2138;
                    v2176 = v2139;
                    v2177 = v2140;
                    v2178 = v1845;
                    v2179 = v1846;
                    v2180 = v1847;
                    v2181 = v2142;
                    v2182 = v2143;
                    v2183 = v2145;
                    v2184 = v2146;
                    v2185 = v2147;
                    v2186 = v2148;
                    v2187 = v2149;
                    v2188 = v2150;
                }
            } else {
                v2174 = v1841;
                v2175 = v1842;
                v2176 = v1843;
                v2177 = v1844;
                v2178 = v1845;
                v2179 = v1846;
                v2180 = v1847;
                v2181 = v1850;
                v2182 = v1851;
                v2183 = v1852;
                v2184 = v1853;
                v2185 = v1854;
                v2186 = v1855;
                v2187 = v1856;
                v2188 = v1857;
            }
        } else {
            v2174 = v1841;
            v2175 = v1842;
            v2176 = v1843;
            v2177 = v1844;
            v2178 = v1845;
            v2179 = v1846;
            v2180 = v1847;
            v2181 = v1850;
            v2182 = v1851;
            v2183 = v1852;
            v2184 = v1853;
            v2185 = v1854;
            v2186 = v1855;
            v2187 = v1856;
            v2188 = v1857;
        }
        v2190 = v2174;
        v2191 = v2175;
        v2192 = v2176;
        v2193 = v2177;
        v2194 = v2178;
        v2195 = v2179;
        v2196 = v2180;
        v2197 = v2181;
        v2198 = v2182;
        v2199 = v2183;
        v2200 = v2184;
        v2201 = v2185;
        v2202 = v2186;
        v2203 = v2187;
        v2204 = v2188;
    }
    uint v2208 = v78.x & 2u;
    float v2216 = rsqrt(mad(input.t3.z, input.t3.z, mad(input.t3.x, input.t3.x, (input.t3.y * input.t3.y))));
    float v2217 = v2216 * input.t3.x;
    float v2218 = v2216 * input.t3.y;
    float v2219 = v2216 * input.t3.z;
    float v7559 = mad((-input.t4.z), v2219, mad(input.t4.x, (-v2217), (-(input.t4.y * v2218))));
    // Up to two materials take the place of the wall's own: the second one's share comes off first.
    float v2721 = v2199, v2727 = 0.0f, v2730 = 0.5f, v2732 = 0.5f;
    uint v2722 = localMaterial, v2726 = 0u, v2728 = v874.x, v2729 = 0u, v2731 = 0u;
    float3 paint = float3(1.0f, 0.0f, 0.5f);
    if (v2208 == 0u) {
        uint layerA = input.color3.x >> 24u;
        uint layerB = (input.color3.x >> 16u) & 255u;
        uint layerBase = 0u;
        if (layerA != 255u || layerB != 255u)
            layerBase = t2_1.Load(instanceOffset + 0x3a8u + instanceShift);
        uint primaryLayer = layerA != 255u && layerBase != 0u ? layerBase + layerA : 0u;
        uint secondaryLayer = layerB != 255u && layerBase != 0u ? layerBase + layerB : 0u;
        if (0u != (secondaryLayer | primaryLayer)) {
            uint layerShift = (viewShifts >> 24u) & 12u;
            uint primaryAt = min((primaryLayer << 6u), 0x7fffffc0u) + layerShift;
            uint4 row = t2_2.Load4(primaryAt);
            float2 set = layerSet(((row.x >> 8u) & 255u), input);
            float2 place = mad(set.x, f16tof32(row.zw), mad(set.y, f16tof32((row.zw >> 16u)), float2(f16tof32(row.y), f16tof32((row.y >> 16u)))));
            if ((1.0f >= place.y) && ((saturate(place.x) == place.x) && (0.0f <= place.y))) {
                uint4 views = t2_2.Load4(primaryAt + 32u);
                float bias = asfloat(t2_1.Load(((instanceOffset + 212u) + instanceShift)));
                bool painted = 0u != views.y;
                if (painted) {
                    float scale = asfloat(t2_2.Load(primaryAt + 48u));
                    Texture2D<float4> tex = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(views.y))];
                    paint = tex.Sample(detailSampler, (scale * place)).xyz;
                }
                float2 held = 0.0f;
                if (0u != secondaryLayer) {
                    uint secondaryAt = min((secondaryLayer << 6u), 0x7fffffc0u) + layerShift;
                    uint4 views2 = t2_2.Load4(secondaryAt + 32u);
                    if (0u != views2.w) {
                        uint kind = t2_2.Load(secondaryAt);
                        float scale = asfloat(t2_2.Load(secondaryAt + 56u));
                        Texture2D<float4> tex = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(views2.w))];
                        float3 seen = tex.SampleBias(detailSampler, (scale * layerSet((kind & 255u), input)), bias).xyz;
                        uint cell = uint((16.0f * seen.z));
                        uint4 masks = t2_2.Load4(secondaryAt + 16u);
                        uint bit = 1u << (cell & 31u);
                        uint high = 1u << ((16u + cell) & 31u);
                        float narrow = saturate((2.084f * (-0.52f + seen.x)));
                        float wide = saturate((2.5f * (-0.1f + seen.x)));
                        float mask = (painted && (0u != (masks.x & bit))) ? narrow : 0.0f;
                        float share = (0u == (masks.y & bit)) ? ((0u != (masks.w & high)) ? narrow : mask) : wide;
                        held = float2((0u != (masks.z & bit)) ? wide : 0.0f, (0u != (masks.z & high)) ? wide : 0.0f);
                        v2732 = rampAt((views2.x + cell), seen.y, viewShifts, input.t10, v7559);
                        v2726 = (views2.x - firstMaterial) + cell;
                        v2731 = asuint(mask);
                        v2727 = share * v2199;
                        v2721 = mad(v2199, (-share), v2199);
                    }
                }
                if (0u != primaryLayer && 0u != views.z) {
                    float scale = asfloat(t2_2.Load(primaryAt + 52u));
                    Texture2D<float4> tex = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(views.z))];
                    float3 seen = tex.SampleBias(detailSampler, (scale * layerSet((row.x & 255u), input)), bias).xyz;
                    uint cell = uint((16.0f * seen.z));
                    uint4 masks = t2_2.Load4(primaryAt + 16u);
                    uint bit = 1u << (cell & 31u);
                    float mask = (painted && (0u != (masks.x & bit))) ? (saturate((2.084f * (-0.52f + seen.x))) - held.x) : 0.0f;
                    float share = saturate(((0u != (masks.y & bit)) ? (saturate((2.5f * (-0.1f + seen.x))) - held.y) : mask));
                    float ramp = rampAt((views.x + cell), seen.y, viewShifts, input.t10, v7559);
                    uint material = (views.x - firstMaterial) + cell;
                    float mine = share * v2721;
                    float left = mad((-share), v2721, v2721);
                    // The two heaviest of the three stay.
                    if (left > v2727) {
                        if (mine > v2727) {
                            v2726 = material;
                            v2731 = asuint(mask);
                            v2732 = ramp;
                        }
                        v2727 = max(mine, v2727);
                        v2721 = left;
                    } else {
                        if (mine > left) {
                            v2722 = material;
                            v2728 = asuint(mask);
                            v2729 = 1u;
                            v2730 = ramp;
                        }
                        v2721 = max(mine, left);
                    }
                }
            }
        }
    }
    float v2723 = paint.x, v2724 = paint.y, v2725 = paint.z;
    float v2821, v2822, v2823, v2824, v2825, v2826, v2827;
    if ((0.0f < v2198) && (v866 == 0u)) {
        float v2743 = v2198 * v1349;
        uint3 v12768 = triple(t2_0, ((viewShifts >> 28u) & 12u), ((2u + ((materialIndex << 1u) + materialIndex)) * 76u) + 16u);
        uint v2763 = t2_3.Load((min((materialOffset + 56u), (0x7fffffc0u - materialShift)) + materialShift));
        uint v2772 = (v12768.y >> 8u) & 255u;
        float v2775 = float((v12768.z & 255u));
        float v2779 = float((v12768.x & 255u));
        float v2782 = float(((v12768.x >> 8u) & 255u));
        float v2784 = float(((v12768.x >> 16u) & 255u));
        float v2786 = float(((v12768.z >> 16u) & 255u));
        float v2789 = 0.00390625f * (0.5f + float((v12768.y & 255u)));
        Texture2DArray<float4> v2797 = ResourceDescriptorHeap[textureSlot(detailTextures.x)];
        float4 v2798 = v2797.SampleLevel(layerSampler, float3(saturate(v124.x), v2789, float(v2772)), 0.0f);
        float v2805 = 0.003921569f * v2198;
        float v2808 = (-0.039215688f * v2198) * float((v2763 >> 24u));
        float v2809 = mad(v2805, mad((float(((v12768.z >> 8u) & 255u)) - v2775), v115.x, v2775), v2196);
        float v2817 = mad(mad(mad(-0.003921569f, v2779, v2798.x), v1349, (0.003921569f * v2779)), v2198, v2202);
        float v2818 = mad(mad(mad(-0.003921569f, v2782, v2798.y), v1349, (0.003921569f * v2782)), v2198, v2203);
        float v2819 = mad(mad(mad(-0.003921569f, v2784, v2798.z), v1349, (0.003921569f * v2784)), v2198, v2201);
        v2821 = mad(v2805, mad((float((v12768.z >> 24u)) - v2786), v115.y, v2786), v2194);
        v2822 = v2809;
        v2823 = v2808;
        v2824 = v2819;
        v2825 = v2817;
        v2826 = v2818;
        v2827 = v2743;
    } else {
        v2821 = v2194;
        v2822 = v2196;
        v2823 = 0.0f;
        v2824 = v2201;
        v2825 = v2202;
        v2826 = v2203;
        v2827 = 0.0f;
    }
    float v2908, v2909, v2910, v2911, v2912, v2913;
    if ((0.0f < v2200) && (v1351 == 0u)) {
        uint v2837 = 0x7fffffc0u - materialShift;
        uint v2840 = t2_3.Load((min((materialOffset + 56u), v2837) + materialShift));
        uint v2845 = t2_3.Load((min((materialOffset + 76u), v2837) + materialShift));
        float v2848 = 0.003921569f * v2200;
        uint2 v12857 = pair(t2_0, ((viewShifts >> 28u) & 12u), ((1u + ((materialIndex << 1u) + materialIndex)) * 76u) + 20u);
        float v2870 = mad((-0.039215688f * v2200), float((v2840 >> 24u)), v2823);
        float v2872 = mad(-0.003921569f, float((v2845 & 255u)), v1503);
        float v2881 = 0.00390625f * (0.5f + float((v12857.x & 255u)));
        float v2883 = saturate((v2872 * (254.99998f * (1.0f / float(((v2845 >> 8u) & 255u))))));
        float v2885 = float((v12857.y & 255u));
        Texture2DArray<float4> v2889 = ResourceDescriptorHeap[textureSlot(detailTextures.x)];
        float4 v2890 = v2889.SampleLevel(layerSampler, float3(v2883, v2881, float(((v12857.x >> 8u) & 255u))), 0.0f);
        float v2897 = float(((v12857.y >> 16u) & 255u));
        float v2902 = mad(v2848, mad((float(((v12857.y >> 8u) & 255u)) - v2885), v115.x, v2885), v2822);
        float v2904 = mad(v2890.z, v2200, v2824);
        float v2905 = mad(v2890.y, v2200, v2826);
        float v2906 = mad(v2890.x, v2200, v2825);
        v2908 = mad(v2848, mad((float((v12857.y >> 24u)) - v2897), v115.y, v2897), v2821);
        v2909 = v2902;
        v2910 = v2870;
        v2911 = v2904;
        v2912 = v2906;
        v2913 = v2905;
    } else {
        v2908 = v2821;
        v2909 = v2822;
        v2910 = v2823;
        v2911 = v2824;
        v2912 = v2825;
        v2913 = v2826;
    }
    Surface s = (Surface)0;
    s.color = float3(v2912, v2913, v2911);
    s.glow = asfloat(uint3(v2191, v2190, v2192));
    s.lit = asfloat(v2193);
    s.gloss = float2(v2909, v2908);
    s.hue = v2910;
    s.plain = v2827;
    s.density = 1.0f;
    s.detail = firstMaterial;
    s.halo = asfloat(v83.z);
    uint instance = instanceOffset + instanceShift;
    uint rampMap = textureSlot(detailTextures.x);
    if ((0.0f < v2727) && (v2208 == 0u)) {
        Layer b;
        b.material = firstMaterial + v2726;
        b.flags = layerFlags(b.material, viewShifts);
        b.weight = v2727;
        b.ramp = v2732;
        b.mask = asfloat(v2731);
        b.paint = float3(v2723, v2724, v2725);
        b.blendAlways = false;
        addLayer(s, b, viewShifts, instance, rampMap, v2197, v2204, v115.xy);
    }
    if (0.0f < v2721) {
        Layer a;
        a.material = firstMaterial + v2722;
        a.flags = layerFlags(a.material, viewShifts);
        a.weight = v2721;
        a.ramp = v2730;
        if (0u == v2729) {
            a.ramp = v124.y;
            if ((a.flags & 0x8000000u) != 0u) {
                float3 v3939 = asfloat(t2_1.Load3(instance + 64u));
                float2 v3945 = asfloat(t2_1.Load2(instance + 56u));
                float v3949 = mad(v3939.x, input.t10.x, (v3939.y * input.t10.y));
                a.ramp = mad(v3945.x, mad(v3939.z, input.t10.z, v3949), v3945.y);
            }
            a.ramp = saturate(a.ramp);
        }
        a.mask = asfloat(v2728);
        a.paint = (0u != v2729) ? float3(v2723, v2724, v2725) : v124.xyz;
        a.blendAlways = true;
        addLayer(s, a, viewShifts, instance, rampMap, v2197, v2204, v115.xy);
    }
    uint v4939 = asuint(s.glow.y), v4940 = asuint(s.glow.x), v4941 = asuint(s.glow.z), v4942 = asuint(s.lit);
    float v4943 = s.gloss.y, v4944 = s.gloss.x;
    uint v4945 = asuint(s.flake), v4946 = asuint(s.sheen.y), v4947 = asuint(s.spots), v4948 = asuint(s.sheen.x), v4949 = s.clear, v4950 = asuint(s.sheen.z);
    float v4951 = s.density, v4952 = s.hue;
    uint v4953 = asuint(s.sheenEdge);
    float v4954 = s.wet.w, v4955 = s.wet.z, v4956 = s.wet.y, v4957 = s.wet.x;
    uint v4958 = s.profile;
    float v4959 = s.color.z, v4960 = s.color.x, v4961 = s.color.y, v4962 = s.shade;
    uint v4966 = asuint(s.halo), v4967 = s.type;
    float v4968 = s.spark.z, v4969 = s.spark.x, v4970 = s.spark.y, v4971 = s.plain;
    uint v4972 = s.detail;
    float v5122, v5123, v5124, v5125;
    if ((v78.x & 64u) != 0u) {
        v5122 = 0.0f;
        v5123 = 0.0f;
        v5124 = 0.0f;
        v5125 = 0.0f;
    } else {
        uint v4978 = (viewShifts >> 22u) & 12u;
        uint v4979 = 0x7fffffc0u - v4978;
        uint v4982 = t2_3.Load((min((materialOffset + 92u), v4979) + v4978));
        uint v4986 = (viewShifts >> 26u) & 12u;
        float2 v4988 = asfloat(t2_1.Load2(((instanceOffset + 76u) + v4986)));
        float v4994 = instanceScale * (0.19607845f * float((v4982 >> 24u)));
        float v4996 = mad(v4994, input.t0.w, v4988.y);
        Texture2D<float4> v5000 = ResourceDescriptorHeap[textureSlot(v136)];
        float4 v5001 = v5000.Sample(detailSampler, float2(mad(v4994, input.t0.z, v4988.x), v4996));
        uint2 v15007 = pair(t2_3, v4978, materialOffset);
        uint v5022 = t2_3.Load((min((materialOffset + 60u), v4979) + v4978));
        float2 v5026 = asfloat(t2_1.Load2(((instanceOffset + 44u) + v4986)));
        float v5037 = -v5026.x;
        float v5044 = mad(float((v15007.y & 255u)), input.color0.w, float(((v15007.y >> 8u) & 255u)));
        float v5047 = mad(float((v15007.x & 255u)), input.color0.w, float(((v15007.x >> 8u) & 255u)));
        float v5053 = 0.003921569f * saturate((v5026.y * mad(v5037, (1.0f - v5001.x), 1.0f)));
        float v5055 = saturate((v5026.y * mad(v5037, (1.0f - v5001.y), 1.0f)));
        float v5059 = mad(0.007843138f, float(((v5022 >> 8u) & 255u)), -1.0f);
        float v5060 = v5053 * float(((v4982 >> 8u) & 255u));
        float v5064 = 0.003921569f * saturate((v5026.y * mad(v5037, (1.0f - v5001.z), 1.0f)));
        float v5069 = v5064 * float(((v4982 >> 16u) & 255u));
        float v5071 = saturate(((0.003921569f * v5044) * v5055));
        float v5072 = mad(0.007843138f, float((v5022 >> 24u)), -1.0f);
        float v5076 = mad(v5072, v5069, mad(v5059, v5060, ((0.003921569f * v5047) * v5055)));
        float v5083 = (1u == ((materialFlags >> 18u) & 1u)) ? v5060 : 0.0f;
        float v5087 = (1u == ((materialFlags >> 24u) & 1u)) ? v5071 : 0.0f;
        float v5092 = 0.039215688f * saturate(((((1u == ((materialFlags >> 21u) & 1u)) ? v5069 : 0.0f) + v5083) + v5087));
        float v5093 = v5092 * float((v5022 & 255u));
        float v5098 = (1u == ((materialFlags >> 19u) & 1u)) ? v5060 : 0.0f;
        float v5102 = (1u == ((materialFlags >> 25u) & 1u)) ? v5071 : 0.0f;
        float v5107 = 0.039215688f * saturate(((((1u == ((materialFlags >> 22u) & 1u)) ? v5069 : 0.0f) + v5098) + v5102));
        float v5108 = v5107 * float(((v5022 >> 16u) & 255u));
        float v5115 = (1u == ((materialFlags >> 20u) & 1u)) ? v5060 : 0.0f;
        float v5117 = (1u == ((materialFlags >> 26u) & 1u)) ? v5071 : 0.0f;
        float v5119 = saturate(((((1u == ((materialFlags >> 23u) & 1u)) ? v5069 : 0.0f) + v5115) + v5117));
        v5122 = min(max(v5076, -1.0f), 1.0f);
        v5123 = v5093;
        v5124 = v5119;
        v5125 = v5108;
    }
    float v5126 = max(v4961, v4959);
    float v5127 = min(v4961, v4959);
    bool v5128 = v4961 < v4959;
    uint v5131 = (viewShifts >> 22u) & 12u;
    uint v5132 = 0x7fffffc0u - v5131;
    uint v5135 = t2_3.Load((min((materialOffset + 56u), v5132) + v5131));
    float v5137 = min(v4960, v5126);
    float v5138 = max(v4960, v5126);
    float v5140 = 0.003921569f * v2199;
    float v5144 = v5138 - min(v5137, v5127);
    float v5149 = (v4960 < v5126) ? (v5128 ? 0.6666667f : -0.33333334f) : (v5128 ? -1.0f : 0.0f);
    float v5152 = mad((v5137 - v5127), (1.0f / mad(6.0f, v5144, 1e-10f)), v5149);
    float v5156 = float(((v5135 >> 8u) & 255u));
    float v5158 = float((v5135 & 255u));
    float v5162 = float(((v5135 >> 16u) & 255u)) * v2198;
    uint v5165 = (materialIndex << 1u) + materialIndex;
    float v5166 = (-0.5f + v124.y) * ((1.0f - v4971) * 2.0f);
    float v5170 = (v5144 == 0.0f) ? 0.0f : (v5144 * (1.0f / (1e-10f + v5138)));
    float v5172 = mad((-(v5140 * v5123)), v5158, v4952);
    float v5173 = mad((v5140 * v5125), v5158, v4962);
    float v5176 = mad((0.003921569f * mad(v5158, v2199, mad(v5156, v2200, v5162))), v5124, v4943);
    // Lighter above the middle of the mask, darker below, and once more by the brush.
    uint toneAt = ((viewShifts >> 28u) & 12u) + min((v5165 * 76u), 0x7fffff00u) + 28u;
    uint tone0 = t2_0.Load(toneAt);
    uint tone2 = t2_0.Load(toneAt + 152u);
    bool darker = 0.0f > v5166;
    float reach = darker ? mad(byteOf(tone0, 16u), (v2200 + v2199), (byteOf(tone2, 16u) * v2198)) : mad(byteOf(tone0, 24u), (v2200 + v2199), (byteOf(tone2, 24u) * v2198));
    float keep = mad((-0.003921569f * reach), saturate(abs(v5166)), 1.0f);
    float v5285 = darker ? (keep * v5138) : mad((-keep), (1.0f - v5138), 1.0f);
    float v5286 = darker ? mad((-keep), (1.0f - v5170), 1.0f) : (keep * v5170);
    if ((0.0f < v5122) || (0.0f > v5122)) {
        float v5270 = (v5162 + (v5158 * v2199)) + (v5156 * v2200);
        float v5278 = mad(byteOf(tone2, 8u), v2198, (byteOf(tone0, 8u) * (v2199 + v2200)));
        float v5280 = mad(mad(-0.003921569f, v5278, -0.0f), ((0.003921569f * v5122) * v5270), 1.0f);
        v5286 = v5280 * v5286;
        v5285 = mad((-v5280), (1.0f - v5285), 1.0f);
    }
    float v5288 = saturate(v5172);
    float v5289 = saturate(v5173);
    uint v5291 = asuint(v5288);
    uint v5292 = asuint(v5289);
    float v5293 = saturate(v5176);
    float v5294 = asfloat((0x7fffffffu & asuint(v5152)));
    float v5315 = mad((-1.0f + saturate((2.0f - abs(mad(6.0f, v5294, -2.0f))))), v5286, 1.0f) * v5285;
    float v5316 = mad((-1.0f + saturate((2.0f - abs(mad(6.0f, v5294, -4.0f))))), v5286, 1.0f) * v5285;
    float v5317 = mad((-1.0f + (saturate((abs(mad(v5294, 6.0f, -3.0f)) + -1.0f)))), v5286, 1.0f) * v5285;
    float v5849, v5850, v5851, v5852, v5853, v5854, v5856, v5857, v5858, v5859;
    float v5860, v5861, v5866;
    uint v5855, v5862, v5863, v5864, v5865, v5867, v5868, v5869;
    if ((v78.x & 4u) != 0u) {
        v5849 = v184;
        v5850 = v185;
        v5851 = v1343;
        v5852 = v1344;
        v5853 = v1345;
        v5854 = v1346;
        v5855 = v1347;
        v5856 = v5293;
        v5857 = v2195;
        v5858 = v4944;
        v5859 = v5315;
        v5860 = v5317;
        v5861 = v5316;
        v5862 = v4946;
        v5863 = v4948;
        v5864 = v4950;
        v5865 = v5291;
        v5866 = v2199;
        v5867 = v5292;
        v5868 = v4966;
        v5869 = v4967;
    } else {
        float v5603, v5604, v5605, v5606, v5607, v5608, v5610, v5611, v5612, v5613;
        float v5614, v5615, v5617;
        uint v5609, v5616, v5618;
        if (0.0f < (v2197 + v762)) {
            uint v5326 = (viewShifts >> 26u) & 12u;
            float v5328 = asfloat(t2_1.Load(((instanceOffset + 0x1e0u) + v5326)));
            uint v5331 = t2_1.Load(((instanceOffset + 0x2c8u) + v5326));
            float4 v5336 = asfloat(t2_1.Load4(((instanceOffset + 0x2ecu) + v5326)));
            float4 v5346 = asfloat(t2_1.Load4(((instanceOffset + 0x144u) + v5326)));
            float4 v5352 = asfloat(t2_1.Load4(((instanceOffset + 0x294u) + v5326)));
            float2 v5358 = asfloat(t2_1.Load2(((instanceOffset + 0x2b4u) + v5326)));
            float v5362 = asfloat(t2_1.Load(((instanceOffset + 0x368u) + v5326)));
            float4 v5366 = asfloat(t2_1.Load4(((instanceOffset + 0x250u) + v5326)));
            float v5372 = asfloat(t2_1.Load(((instanceOffset + 0x26cu) + v5326)));
            float v5374 = max(v2197, v762);
            uint4 v5376 = cb128[(21u + rootOffset)];
            float v5380 = instanceScale * v5328;
            float2 v5382 = asfloat(t2_1.Load2(((instanceOffset + 0x2fcu) + v5326)));
            float2 v5386 = asfloat(t2_1.Load2(((instanceOffset + 0x22cu) + v5326)));
            float3 v5395 = asfloat(t2_1.Load3(((instanceOffset + 240u) + v5326)));
            float v5399 = input.color1.x - (v5336.y - v5336.z);
            float v5401 = asfloat(t2_1.Load(((instanceOffset + 40u) + v5326)));
            float v5404 = asfloat(t2_1.Load(((instanceOffset + 200u) + v5326)));
            float v5406 = float(v5331);
            float v5411 = saturate(((v5399 == 0.0f) ? 0.0f : (v5399 * (1.0f / v5336.z))));
            float v5412 = v5380 * input.t0.z;
            bool v5414 = asfloat(v5376.y) >= 0.0f;
            float v5415 = v5380 * input.t0.w;
            uint v5416 = v5414 ? v5376.y : asuint(v5406);
            Texture2DArray<float4> v5420 = ResourceDescriptorHeap[textureSlot(overlayTextures.y)];
            float4 v5421 = v5420.Sample(surfaceSampler, float3(v5412, v5415, v5406));
            uint v5426 = overlayTextures.x & 0x7ffffffu;
            Texture2DArray<float4> v5429 = ResourceDescriptorHeap[min(v5426, 606782u)];
            float4 v5430 = v5429.Sample(surfaceSampler, float3(v5412, v5415, round(trunc(asfloat(v5416)))));
            float v5433 = v5374 - v5362;
            float v5440 = saturate(((v5433 == 0.0f) ? 0.0f : (v5433 * (1.0f / (1.0f - v5362)))));
            float v5441 = v5440 * v5440;
            float v5442 = mad(v5440, -2.0f, 3.0f);
            uint v5448 = asuint(saturate(mad((-(v5401 * v5441)), v5442, v5288)));
            uint v5451 = asuint(saturate(mad((v5404 * v5441), v5442, v5289)));
            float v5453 = v5374 - v5358.x;
            float v5458 = saturate(((v5453 == 0.0f) ? 0.0f : (v5453 * (1.0f / (v5358.y - v5358.x)))));
            float v5464 = ((v5411 * v5411) * mad(v5411, -2.0f, 3.0f)) * max(v5336.x, (v5372 * v762));
            float v5467 = (v5458 * v5458) * mad(v5458, -2.0f, 3.0f);
            float v5469 = mad((-v5336.w), v5464, 1.0f);
            float v5472 = mad(mad(v5469, v5395.x, (-v5317)), v5467, v5317);
            float v5477 = mad(mad(v5469, v5395.y, (-v5315)), v5467, v5315);
            float v5478 = mad(mad(v5469, v5395.z, (-v5316)), v5467, v5316);
            float v5482 = (-0.5f + v5421.z) * (v5366.x + v5366.x);
            float v5486 = mad((v5346.y - v5346.x), v5482, v5346.x);
            float v5490 = v5374 - v5352.x;
            float v5495 = saturate(((v5490 == 0.0f) ? 0.0f : (v5490 * (1.0f / (v5352.y - v5352.x)))));
            float v5498 = (v5495 * v5495) * mad((v5346.w - v5346.z), v5482, (v5346.z - v4944));
            float v5499 = mad(v5498, mad(v5495, -2.0f, 3.0f), v4944);
            float v5501 = v5374 - v5352.z;
            float v5502 = v5374 - v5366.z;
            float v5503 = mad(v5464, mad((v5382.y - v5382.x), v5482, (v5382.x - v5486)), (v5486 - v5293));
            float v5509 = saturate(((v5501 == 0.0f) ? 0.0f : (v5501 * (1.0f / (v5352.w - v5352.z)))));
            float v5513 = mad(((v5509 * v5509) * v5503), mad(v5509, -2.0f, 3.0f), v5293);
            float v5515 = v762 - v5386.x;
            float v5516 = 1.0f / (v5386.y - v5386.x);
            float v5520 = saturate(((v5515 == 0.0f) ? 0.0f : (v5515 * v5516)));
            float v5521 = -v5515;
            float v5526 = saturate((((v5521 == 0.0f) ? 0.0f : (v5521 * v5516)) + 1.0f));
            float v5529 = asfloat(v1347);
            uint v5531 = asuint(mad((-v5520), v5529, v5529));
            float v5532 = v5526 * v185;
            float v5534 = v5526 * v184;
            float v5535 = v5526 * v1345;
            float v5536 = v5526 * v1346;
            float v5540 = saturate(((v5502 == 0.0f) ? 0.0f : (v5502 * (1.0f / (v5366.w - v5366.z)))));
            float v5550 = mad(mad((v5366.y * mad(v5430.x, 2.0f, -1.0f)), v5540, (-v1344)), v5374, v1344);
            float v5552 = mad(v5520, (1.0f - v2195), v2195);
            float v5553 = mad(mad((v5366.y * mad(v5430.y, 2.0f, -1.0f)), v5540, (-v1343)), v5374, v1343);
            float v5554 = (1.0f - v5374) * v2199;
            if (0.0f < v762) {
                uint v5560 = t2_1.Load(((instanceOffset + 0x2d0u) + v5326));
                float v5564 = asfloat(t2_1.Load(((instanceOffset + 0x2d8u) + v5326)));
                float v5568 = instanceScale * v5564;
                float3 v5572 = asfloat(t2_1.Load3(((instanceOffset + 0x278u) + v5326)));
                float v5579 = trunc(asfloat((v5414 ? v5376.y : asuint(float(v5560)))));
                Texture2DArray<float4> v5583 = ResourceDescriptorHeap[min(v5426, 606782u)];
                float4 v5584 = v5583.Sample(surfaceSampler, float3((v5568 * input.t0.z), (v5568 * input.t0.w), round(v5579)));
                float v5588 = v762 - v5572.y;
                float v5593 = saturate(((v5588 == 0.0f) ? 0.0f : (v5588 * (1.0f / (v5572.z - v5572.y)))));
                float v5596 = v5572.x * mad(v5584.x, 2.0f, -1.0f);
                float v5597 = v5572.x * mad(v5584.y, 2.0f, -1.0f);
                float v5598 = mad(v5596, v5593, v5532);
                float v5600 = mad(v5596, v5593, v5535);
                float v5601 = mad(v5597, v5593, v5536);
                v5603 = mad(v5597, v5593, v5534);
                v5604 = v5598;
                v5605 = v5553;
                v5606 = v5550;
                v5607 = v5600;
                v5608 = v5601;
                v5609 = v5531;
                v5610 = v5513;
                v5611 = v5552;
                v5612 = v5499;
                v5613 = v5477;
                v5614 = v5472;
                v5615 = v5478;
                v5616 = v5448;
                v5617 = v5554;
                v5618 = v5451;
            } else {
                v5603 = v5534;
                v5604 = v5532;
                v5605 = v5553;
                v5606 = v5550;
                v5607 = v5535;
                v5608 = v5536;
                v5609 = v5531;
                v5610 = v5513;
                v5611 = v5552;
                v5612 = v5499;
                v5613 = v5477;
                v5614 = v5472;
                v5615 = v5478;
                v5616 = v5448;
                v5617 = v5554;
                v5618 = v5451;
            }
        } else {
            v5603 = v184;
            v5604 = v185;
            v5605 = v1343;
            v5606 = v1344;
            v5607 = v1345;
            v5608 = v1346;
            v5609 = v1347;
            v5610 = v5293;
            v5611 = v2195;
            v5612 = v4944;
            v5613 = v5315;
            v5614 = v5317;
            v5615 = v5316;
            v5616 = v5291;
            v5617 = v2199;
            v5618 = v5292;
        }
        uint v5621 = (viewShifts >> 26u) & 12u;
        float4 v5623 = asfloat(t2_1.Load4(((instanceOffset + 0x110u) + v5621)));
        float v5628 = saturate(v5623.w);
        if (0.0f >= v5628) {
            v5849 = v5603;
            v5850 = v5604;
            v5851 = v5605;
            v5852 = v5606;
            v5853 = v5607;
            v5854 = v5608;
            v5855 = v5609;
            v5856 = v5610;
            v5857 = v5611;
            v5858 = v5612;
            v5859 = v5613;
            v5860 = v5614;
            v5861 = v5615;
            v5862 = v4946;
            v5863 = v4948;
            v5864 = v4950;
            v5865 = v5616;
            v5866 = v5617;
            v5867 = v5618;
            v5868 = v4966;
            v5869 = v4967;
        } else {
            uint v5636 = t2_6.Load((((v358 << 5u) | 24u) + ((viewShifts >> 16u) & 12u)));
            uint v5651;
            if ((v5636 & 0x20000u) == 0u) {
                v5651 = 0u;
            } else {
                v5651 = ((1u == ((materialFlags >> 3u) & 1u)) ? 0xffffffffu : 0u);
            }
            float v5833, v5834, v5835, v5836, v5837, v5838, v5839, v5843;
            uint v5840, v5841, v5842, v5844, v5845;
            if (0xffffffffu == v5651) {
                float4 v5657 = asfloat(t2_1.Load4(((instanceOffset + 0x120u) + v5621)));
                float v5662 = input.t10.y - v5657.y;
                float v5663 = input.t10.x - v5657.x;
                float v5664 = input.t10.z - v5657.z;
                float v5671 = mad((-sqrt(mad(v5664, v5664, mad(v5663, v5663, (v5662 * v5662))))), (1.0f / v5657.w), 1.0f);
                float v5674 = saturate((3.3333333f * v5671)) * v5628;
                if (0.0f < v5674) {
                    uint v5681 = t2_1.Load(((instanceOffset + 0x2c8u) + v5621));
                    float v5687 = mad((-v5674), v5612, v5612);
                    float v5688 = v5617 - v5674;
                    float v5689 = mad((v5623.z - v5615), v5674, v5615);
                    float v5690 = mad(v5674, (1.0f - v5610), v5610);
                    uint4 v5692 = cb128[(21u + rootOffset)];
                    float v5695 = asfloat(t2_1.Load(((instanceOffset + 0x1e0u) + v5621)));
                    float v5701 = instanceScale * v5695;
                    float v5706 = trunc(asfloat(((asfloat(v5692.y) >= 0.0f) ? v5692.y : asuint(float(v5681)))));
                    Texture2DArray<float4> v5711 = ResourceDescriptorHeap[textureSlot(overlayTextures.x)];
                    float4 v5712 = v5711.Sample(surfaceSampler, float3((v5701 * input.t0.z), (v5701 * input.t0.w), round(v5706)));
                    float3 v5718 = asfloat(t2_1.Load3(((instanceOffset + 0x254u) + v5621)));
                    float v5725 = asfloat(t2_1.Load(((instanceOffset + 116u) + v5621)));
                    float v5727 = mad((v5623.x - v5614), v5674, v5614);
                    float v5728 = mad((v5623.y - v5613), v5674, v5613);
                    float v5731 = v5674 - v5718.y;
                    float v5733 = asfloat(t2_1.Load(((instanceOffset + 144u) + v5621)));
                    float v5742 = saturate(((v5731 == 0.0f) ? 0.0f : (v5731 * (1.0f / (v5718.z - v5718.y)))));
                    float v5743 = exp2(((v5725 == 0.0f) ? 0.0f : (v5725 * log2(v5674))));
                    float v5752 = mad(mad((v5718.x * mad(v5712.x, 2.0f, -1.0f)), v5742, (-v5606)), v5674, v5606);
                    float v5753 = mad(mad((v5718.x * mad(v5712.y, 2.0f, -1.0f)), v5742, (-v5605)), v5674, v5605);
                    float v5764;
                    if (v5733 < v5743) {
                        uint v5759 = t2_1.Load(((instanceOffset + 172u) + v5621));
                        v5764 = ((v5759 == 0u) ? v5743 : 1.0f);
                    } else {
                        v5764 = 0.0f;
                    }
                    float v5765 = saturate(v5688);
                    uint v5766 = v5165 * 76u;
                    uint v5769 = (viewShifts >> 28u) & 12u;
                    uint v5770 = 0x7fffffc0u - v5769;
                    uint v5773 = t2_0.Load((min((v5766 + 72u), v5770) + v5769));
                    float v5778 = (0.003921569f * v5764) * float((v5773 & 255u));
                    if (0.01f < v5778) {
                        uint v5790 = t2_0.Load((min((v5766 + 32u), v5770) + v5769));
                        float v5796 = sqrt(v5727);
                        float v5797 = 0.003921569f * float(((v5773 >> 8u) & 255u));
                        uint v5799 = asuint(mad(0.007843138f, float(((v5773 >> 16u) & 255u)), -1.0f));
                        float v5800 = sqrt(v5728);
                        float v5801 = v5797 * v5727;
                        float v5802 = v5797 * v5728;
                        float v5803 = sqrt(v5689);
                        float v5804 = v5797 * v5689;
                        float v5813 = mad(0.003921569f, float((v5790 & 255u)), (-v5796));
                        float v5815 = mad(0.003921569f, float(((v5790 >> 8u) & 255u)), (-v5800));
                        float v5817 = mad(0.003921569f, float(((v5790 >> 16u) & 255u)), (-v5803));
                        float v5819 = (1u == ((materialFlags >> 4u) & 1u)) ? 1.0f : 0.0f;
                        uint v5825 = asuint(mad(mad(v5819, v5813, v5796), v5778, asfloat(v4948)));
                        uint v5828 = asuint(mad(mad(v5819, v5815, v5800), v5778, asfloat(v4946)));
                        uint v5831 = asuint(mad(mad(v5819, v5817, v5803), v5778, asfloat(v4950)));
                        v5833 = v5753;
                        v5834 = v5752;
                        v5835 = v5690;
                        v5836 = v5687;
                        v5837 = v5802;
                        v5838 = v5801;
                        v5839 = v5804;
                        v5840 = v5828;
                        v5841 = v5825;
                        v5842 = v5831;
                        v5843 = v5765;
                        v5844 = v5799;
                        v5845 = 8u;
                    } else {
                        v5833 = v5753;
                        v5834 = v5752;
                        v5835 = v5690;
                        v5836 = v5687;
                        v5837 = v5728;
                        v5838 = v5727;
                        v5839 = v5689;
                        v5840 = v4946;
                        v5841 = v4948;
                        v5842 = v4950;
                        v5843 = v5765;
                        v5844 = v4966;
                        v5845 = v4967;
                    }
                } else {
                    v5833 = v5605;
                    v5834 = v5606;
                    v5835 = v5610;
                    v5836 = v5612;
                    v5837 = v5613;
                    v5838 = v5614;
                    v5839 = v5615;
                    v5840 = v4946;
                    v5841 = v4948;
                    v5842 = v4950;
                    v5843 = v5617;
                    v5844 = v4966;
                    v5845 = v4967;
                }
            } else {
                v5833 = v5605;
                v5834 = v5606;
                v5835 = v5610;
                v5836 = v5612;
                v5837 = v5613;
                v5838 = v5614;
                v5839 = v5615;
                v5840 = v4946;
                v5841 = v4948;
                v5842 = v4950;
                v5843 = v5617;
                v5844 = v4966;
                v5845 = v4967;
            }
            v5849 = v5603;
            v5850 = v5604;
            v5851 = v5833;
            v5852 = v5834;
            v5853 = v5607;
            v5854 = v5608;
            v5855 = v5609;
            v5856 = v5835;
            v5857 = v5611;
            v5858 = v5836;
            v5859 = v5837;
            v5860 = v5838;
            v5861 = v5839;
            v5862 = v5840;
            v5863 = v5841;
            v5864 = v5842;
            v5865 = v5616;
            v5866 = v5843;
            v5867 = v5618;
            v5868 = v5844;
            v5869 = v5845;
        }
    }
    uint v5870 = v78.x & 0x400u;
    float v5918, v5919;
    uint v5917, v5920;
    if (v5870 != 0u) {
        v5917 = 0u;
        v5918 = 1.0f;
        v5919 = 0.0f;
        v5920 = v5869;
    } else {
        bool v5874 = 0.0f < asfloat(v4945);
        float v5912, v5913;
        uint v5911, v5914;
        if ((0.0f < asfloat(v4953)) || v5874) {
            uint v5880 = v4972;
            uint v5886 = (viewShifts >> 28u) & 12u;
            uint v5890 = t2_0.Load((min(((((v5880 << 1u) + v5880) * 76u) + 44u), (0x7fffffc0u - v5886)) + v5886));
            float v5893 = instanceScale * f16tof32(v5890);
            Texture2DArray<float4> v5901 = ResourceDescriptorHeap[textureSlot(v148)];
            float4 v5902 = v5901.Sample(surfaceSampler, float3((v5893 * input.t0.z), (v5893 * input.t0.w), float((v5890 >> 24u))));
            uint v5907 = v5874 ? (4u | v5869) : v5869;
            float v5908 = mad(v5902.x, 2.0f, -1.0f);
            float v5909 = mad(v5902.y, 2.0f, -1.0f);
            v5911 = (v5874 ? 1u : 0u);
            v5912 = v5908;
            v5913 = v5909;
            v5914 = v5907;
        } else {
            v5911 = 0u;
            v5912 = 1.0f;
            v5913 = 0.0f;
            v5914 = v5869;
        }
        v5917 = v5911;
        v5918 = v5912;
        v5919 = v5913;
        v5920 = v5914;
    }
    float v7267 = v5851, v7268 = v5852, v7269 = v5856;
    uint v7270 = v5920;
    // The size of a pixel in cells. Taken for the whole quad, before pixels part ways.
    float2 cellSpan = 0.0f;
    [branch] if ((v78.x & 128u) == 0u) {
        float2 place = mad(instanceScale, input.t0.zw, 256.0f);
        cellSpan = abs(ddy_coarse(place)) + abs(ddx_coarse(place));
    }
    if (((v78.x & 128u) == 0u) && (0.0f < v4969)) {
        float power = asfloat(t2_1.Load(instance + 96u));
        float from = asfloat(t2_1.Load(instance + 124u));
        uint whole = t2_1.Load(instance + 152u);
        float strength = wear(power, from, whole, log2(v5866));
        uint frame = (viewShifts & 3u) << 2u;
        float detail = asfloat(t1_128.Load((0x678u + frame)));
        float size = 1.0f / float(uint(ceil(sqrt(max(1.0f, (7698.0044f * (1.0f / max(0.0001f, (v4970 * v4970)))))))));
        float2 span = float2((cellSpan.x == 0.0f) ? 0.0f : (cellSpan.x * (1.0f / size)), (cellSpan.y == 0.0f) ? 0.0f : (cellSpan.y * (1.0f / size)));
        float level = max(0.0f, log2(max(0.0001f, (detail * max(span.x, span.y)))));
        float density = (v4969 * v4969) * v4969;
        float roughness = v4968 * v4968;
        bool near = 0.0001f > level;
        if (!near) {
            float left = exp2((-level));
            v7269 = sqrt(mad((roughness * density), (1.0f - left), (v5856 * v5856)));
            roughness = (v4968 == 0.0f) ? 0.0f : (left * v4968);
            roughness = roughness * roughness;
        }
        // At no strength, or seen from too far for a single glint, the normal stays.
        if (0.0f < strength && (near || (0.0001f <= roughness))) {
            float2 place = mad(instanceScale, input.t0.zw, 256.0f);
            float floor_ = near ? 0.0f : floor(level);
            float share = frac(level);
            share = near ? 0.0f : ((share >= 1.0f) ? 0.99999994f : share);
            Glint g = (Glint)0;
            [loop] for (uint i = 0u; i < (near ? 1u : 2u); ++i) {
                float grow = exp2((float(i) + floor_));
                float cells = ((grow == 0.0f) || (size == 0.0f)) ? 0.0f : (grow * size);
                float inv = inverseOf(cells);
                Glint one = glintAt(float2((place.x == 0.0f) ? 0.0f : (place.x * inv), (place.y == 0.0f) ? 0.0f : (place.y * inv)), density, roughness, frame);
                if (i == 0u) {
                    g = one;
                } else {
                    g.facing = mad((one.facing - g.facing), share, g.facing);
                    g.hit = (0.5f > share) ? g.hit : one.hit;
                    g.facing *= rsqrt(max(mad(g.facing.z, g.facing.z, mad(g.facing.x, g.facing.x, (g.facing.y * g.facing.y))), 1.1754944e-38f));
                }
            }
            if (0.0f < g.hit) {
                v7267 = mad(g.facing.y, strength, v5851);
                v7268 = mad(g.facing.x, strength, v5852);
            }
        }
        v7270 = 0x100u | v5920;
    }
    float v7271 = v176 * 6.2831855f;
    float v7272 = cos(v7271);
    float v7273 = sin(v7271);
    float v7316, v7317, v7318;
    if (v5870 == 0u) {
        float v7312, v7313, v7314;
        if ((0.0f < asfloat(v4953)) || (0.0f < asfloat(v4945))) {
            float v7291 = v5919 * input.t5.w;
            float v7294 = mad(v7291, v7272, (v5918 * v7273));
            float v7296 = mad(v5918, v7272, (-(v7291 * v7273)));
            float v7300 = mad(v7296, input.t5.y, (v7294 * input.t6.y));
            float v7301 = mad(v7296, input.t5.x, (v7294 * input.t6.x));
            float v7302 = mad(v7296, input.t5.z, (v7294 * input.t6.z));
            float v7307 = rsqrt(max(mad(v7302, v7302, mad(v7301, v7301, (v7300 * v7300))), 1.1754944e-38f));
            float v7308 = v7307 * v7300;
            float v7309 = v7307 * v7301;
            v7312 = (v7307 * v7302);
            v7313 = v7308;
            v7314 = v7309;
        } else {
            v7312 = 1.0f;
            v7313 = 0.0f;
            v7314 = 0.0f;
        }
        v7316 = v7312;
        v7317 = v7313;
        v7318 = v7314;
    } else {
        v7316 = 1.0f;
        v7317 = 0.0f;
        v7318 = 0.0f;
    }
    float v7319 = v7267 * input.t5.w;
    float v7328 = mad(v7319, v7272, mad(v7268, v7273, v5849));
    float v7331 = asfloat(v4939);
    float v7334 = asfloat(v4941);
    float v7338 = asfloat(v4947);
    float v7340 = mad(v7268, v7272, (-(v7319 * v7273))) + v5850;
    uint v7342 = (0.01f >= v7338) ? ((0u != v5917) ? v7270 : (0x1fbu & v7270)) : 2u;
    float v7345 = asfloat(v4942);
    bool v7346 = 0.0f < v7345;
    float v7352 = asfloat(v4940);
    uint v7356 = v7346 ? 0x8200u : ((0.0f < asfloat(v4953)) ? ((32u < v4958) ? 0x18000u : 0x8000u) : v7342);
    bool v7362 = (abs(v7352) > 0.0f) || ((abs(v7334) > 0.0f) || (abs(v7331) > 0.0f));
    uint v7363 = v7362 ? 0u : (1u ^ (v7346 ? 1u : 0u));
    uint v7364 = v7362 ? 64u : v7356;
    float v7365 = sqrt(max(0.0001f, mad((-v7340), v7340, mad((-v7328), v7328, 1.0f))));
    bool v7367 = 0u != v7363;
    float v7370 = mad(v7365, input.t4.x, mad(v7340, input.t5.x, (v7328 * input.t6.x)));
    uint v7371 = v7367 ? v5865 : 0u;
    float v7372 = mad(v7365, input.t4.z, mad(v7340, input.t5.z, (v7328 * input.t6.z)));
    float v7374 = mad(v7365, input.t4.y, mad(v7340, input.t5.y, (v7328 * input.t6.y)));
    uint v7375 = v7367 ? v5867 : 0u;
    float v7376 = asfloat(v7371);
    uint v7379 = v7367 ? v7364 : (0x183feu & v7364);
    uint v7410, v7411, v7412, v7413;
    if ((!(0.0f < v7376)) || (0u == v7363)) {
        v7410 = v7379;
        v7411 = 0u;
        v7412 = 0x3f800000u;
        v7413 = 0u;
    } else {
        float v7383 = v5854 * input.t5.w;
        float v7387 = mad(v7383, v7272, (v5853 * v7273));
        float v7389 = mad(v5853, v7272, (-(v7383 * v7273)));
        float v7401 = sqrt(max(0.0001f, mad((-v7389), v7389, mad((-v7387), v7387, 1.0f))));
        uint v7403 = asuint(mad(v7401, input.t4.x, mad(v7389, input.t5.x, (v7387 * input.t6.x))));
        uint v7405 = asuint(mad(v7401, input.t4.y, mad(v7389, input.t5.y, (v7387 * input.t6.y))));
        uint v7407 = asuint(mad(v7401, input.t4.z, mad(v7389, input.t5.z, (v7387 * input.t6.z))));
        v7410 = (1u | v7379);
        v7411 = v7403;
        v7412 = v7407;
        v7413 = v7405;
    }
    uint v7415 = (viewShifts & 3u) << 2u;
    float2 v7417 = asfloat(t1_128.Load2((0x6c0u + v7415)));
    float v7427 = max(max(v5860, v5859), v5861) - v7417.x;
    float v7428 = 1.0f / (v7417.y - v7417.x);
    uint v7429 = asuint(v7428);
    float v7435 = saturate(mad(0.04f, asfloat(v5868), 0.04f));
    float v7443 = (v7427 == 0.0f) ? 0.0f : (asfloat((isinf(v7428) ? (0x7fffffffu & v7429) : v7429)) * v7427);
    float v7444 = saturate(v7443);
    float v7445 = v7444 * v7435;
    float v7446 = -v7444;
    float v7451 = saturate((1.0f - v5858));
    float v7452 = mad(mad(v7435, v7446, v5860), v5858, v7445);
    float v7453 = mad(mad(v7435, v7446, v5859), v5858, v7445);
    float v7454 = mad(mad(v7435, v7446, v5861), v5858, v7445);
    bool v7457 = (abs(v4954) > 0.0f) || ((abs(v4955) > 0.0f) || ((abs(v4956) > 0.0f) || (abs(v4957) > 0.0f)));
    float v7464 = saturate((1.0f - max(max(v4957, v4956), v4955)));
    float v7473 = v7457 ? mad((v7464 - v7451), v4954, v7451) : v7451;
    float4 v7475 = asfloat(t1_128.Load4((0x130u + v7415)));
    float2 v7481 = asfloat(t1_128.Load2((0x140u + v7415)));
    float v7487 = (v7457 ? mad((v4957 - v7452), v4954, v7452) : v7452) * v5857;
    float v7488 = (v7457 ? mad((v4956 - v7453), v4954, v7453) : v7453) * v5857;
    float v7489 = (v7473 * v5861) * v5857;
    float v7490 = (v7473 * v5859) * v5857;
    float v7491 = (v7473 * v5860) * v5857;
    float v7492 = (v7457 ? mad((v4955 - v7454), v4954, v7454) : v7454) * v5857;
    float v7495 = input.position.w - v7475.z;
    float v7497 = 1.0f / (v7475.w - v7475.z);
    uint v7498 = asuint(v7497);
    float v7505 = (v7495 == 0.0f) ? 0.0f : (asfloat((isinf(v7497) ? (0x7fffffffu & v7498) : v7498)) * v7495);
    float v7508 = 1.0f - sqrt(abs(v7481.x));
    float v7513;
    if (v7481.x > 0.0f) {
        v7513 = (1.0f / v7508);
    } else {
        v7513 = v7508;
    }
    float v7516 = saturate(v357);
    float v7521 = saturate(v7505);
    float v7523 = (v7481.y - v7521) * v7513;
    float v7526 = v7481.y * v7521;
    float v7530 = (v7526 == 0.0f) ? 0.0f : (v7526 * (1.0f / (v7523 + v7521)));
    float v7537 = mad(((1.0f - v7481.y) * (-1.0f + v7521)), (1.0f / ((1.000001f - v7521) - v7523)), 1.0f);
    uint v7540 = t1_128.Load((0x5f0u + v7415));
    float v7545 = mad((v7475.y - v7475.x), saturate(((v7481.y > v7521) ? v7530 : v7537)), v7475.x);
    float v7547 = v7545 * (-0.49411765f + ((asfloat(v5855) + 1.0f) * 0.5f));
    float2 v7554 = asfloat(t2_9.Load2((68u + ((viewShifts >> 10u) & 12u))));
    float v7561 = float(((v7540 + 19u) & 63u));
    float v7566 = 0.00583715f * mad(5.588238f, v7561, input.position.y);
    float v7568 = frac(mad(0.06711056f, mad(5.588238f, v7561, input.position.x), v7566));
    float v7573 = 1.0f / input.t19.w;
    float v7574 = frac((52.982918f * ((v7568 >= 1.0f) ? 0.99999994f : v7568)));
    float v7576 = (v7574 >= 1.0f) ? 0.99999994f : v7574;
    float v7580 = (input.t19.x == 0.0f) ? 0.0f : (input.t19.x * v7573);
    float v7584 = (input.t19.y == 0.0f) ? 0.0f : (input.t19.y * v7573);
    // One word a pixel, one for the quad: what the sums over the quad were asked for is whether any of the four has it.
    uint type = v7410;
    uint word = type | ((0.0f < v7516) ? 0x80000000u : 0u) | ((0.0f < v7376) ? 0x40000000u : 0u) | ((0.0f < abs(asfloat(v4945))) ? 0x20000000u : 0u)
        | ((0u != v4958) ? 0x10000000u : 0u) | ((0.0f < v7338) ? 0x8000000u : 0u);
    word |= QuadReadAcrossX(word);
    word |= QuadReadAcrossY(word);
    bool anyClear = (word & 0x80000000u) != 0u;
    bool anyCoat = (word & 0x40000000u) != 0u;
    bool anyFlake = (word & 0x20000000u) != 0u;
    bool anyProfile = (word & 0x10000000u) != 0u;
    bool anyGlow = (word & 0x8000000u) != 0u;
    bool anyLit = false;
    bool anyGlowing = false;
    // These two may have parts below nought, so they stay sums.
    [branch] if ((word & 0x240u) != 0u) {
        float4 sum = float4(v7331, v7352, v7334, v7345);
        sum += QuadReadAcrossX(sum);
        sum += QuadReadAcrossY(sum);
        anyGlowing = any(0.0f < sum.xyz);
        anyLit = 0.0f < sum.w;
    }
    // How far the normal turns within the quad widens the roughness of the layer on top: the sheen's if there is one.
    // The translation asked the quad's lanes for this inside the branch of the pixels that need it, so where only some
    // of the four do it read lanes that were not running. Here, for the coat below and for the glints above, all four are.
    float curvature = asfloat(t1_128.Load((0x620u + v7415))) + 1.0f;
    float3 normal = float3(v7370, v7374, v7372);
    float3 turnX = ddx_coarse(normal);
    float3 turnY = ddy_coarse(normal);
    float turn = mad(turnY.z, turnY.z, mad(turnY.x, turnY.x, (turnY.y * turnY.y)));
    turn += mad(turnX.z, turnX.z, mad(turnX.x, turnX.x, (turnX.y * turnX.y)));
    float widened = sqrt(min(0.18f, ((0.15915494f * turn) * curvature)));
    bool sheen = (type & 8u) != 0u;
    float v7761 = sheen ? v7269 : saturate((widened + v7269));
    float sheenRoughness = sheen ? saturate((widened + v362)) : v362;
    float3 coat = asfloat(uint3(v7411, v7413, v7412));
    float coatRoughness = asfloat(v7375);
    [branch] if ((word & 1u) != 0u) {
        float3 coatX = ddx_coarse(coat);
        float3 coatY = ddy_coarse(coat);
        float coatTurn = mad(coatY.z, coatY.z, mad(coatY.x, coatY.x, (coatY.y * coatY.y)));
        coatTurn += mad(coatX.z, coatX.z, mad(coatX.x, coatX.x, (coatX.y * coatX.y)));
        if ((type & 1u) != 0u)
            coatRoughness = saturate((sqrt(min(0.18f, ((0.15915494f * coatTurn) * curvature))) + coatRoughness));
    }
    float3 bytes = octahedral(normal);
    uint both = (uint(bytes.y) << 8u) | uint(bytes.x);
    float2 folded = float2(mad(0.0004884005f, float((0xfffu & both)), -1.0f), mad(0.0004884005f, float(((((uint(bytes.z) << 16u) | both) >> 12u) & 0xfffu)), -1.0f));
    float3 stored;
    stored.z = (1.0f - abs(folded.x)) - abs(folded.y);
    uint under = asuint(saturate((-stored.z)));
    uint over = under ^ 0x80000000u;
    stored.x = asfloat(((0.0f <= folded.x) ? over : under)) + folded.x;
    stored.y = asfloat(((0.0f <= folded.y) ? over : under)) + folded.y;
    stored *= rsqrt(max(mad(stored.z, stored.z, mad(stored.x, stored.x, (stored.y * stored.y))), 1.1754944e-38f));
    float3 tangent = float3(v7318, v7317, v7316);
    // The type word is 0x40 or 0x8200, or one of 2, 0x8000, 0x18000 and any of 4, 8 and 0x100 together,
    // each with or without the coat's bit 0. No other can arise above. The title's own tests, for all bits
    // in all orders, come down to this list for those words.
    bool coated = (type & 1u) != 0u && anyCoat;
    bool lit = (type & 0x200u) != 0u && anyLit;
    float extra = lit ? asfloat(v4942) : (anyClear ? v7516 : 0.0f);
    uint mode = lit ? 25u : (anyClear ? 5u : 0u);
    float4 special = 0.0f;
    if (type != 0u) {
        float clearBit = 0.5019608f * ((0u != v4949) ? 1.0f : 0.0f);
        uint profile = 248u & ((v4958 << 3u) + 248u);
        Frame frame = frameOf(stored);
        if ((type & 5u) == 5u && anyFlake && coated) {
            float2 t = roundedTangent(frame, tangent, 63.0f, 0.015873017f, mad(v7576, 0.031746034f, -0.015873017f));
            float2 s = abs(t);
            bool crossed = 0.0f > (t.y * t.x);
            float order = float((((crossed != (s.x < s.y)) ? 1u : 0u) | (crossed ? 2u : 0u)));
            float2 coatAt = coatDirection(frame, coat);
            special = float4(mad(0.2509804f, order, (0.24705882f * min(s.x, s.y))), coatRoughness, coatAt.y, coatAt.x);
            extra = mad(0.49803922f, v7376, clearBit);
            mode = 13u;
        } else if ((type & 0x8001u) == 0x8001u && anyProfile && coated) {
            if ((type & 0x10000u) != 0u) {
                float2 coatAt = coatDirection(frame, coat);
                special = float4(asfloat(v4953), (0.003921569f * float((profile | ((0u != v4949) ? 1u : 0u)))), coatAt.y, coatAt.x);
                extra = twoNibbles(v7376, coatRoughness, v7576);
                mode = 15u;
            } else {
                float2 t = anisotropy(frame, tangent, v7576, profile);
                special = float4(asfloat(v4953), t.x, t.y, coatRoughness);
                extra = mad(0.49803922f, v7376, clearBit);
                mode = 14u;
            }
        } else if ((type & 3u) == 3u && anyGlow && coated) {
            float2 coatAt = coatDirection(frame, coat);
            special = float4((0.33333334f * v7338), mad(0.49803922f, saturate(((v4951 + -1.0f) * 0.5f)), clearBit), coatAt.y, coatAt.x);
            extra = twoNibbles(v7376, coatRoughness, v7576);
            mode = 16u;
        } else if ((type & 12u) == 12u) {
            float2 t = flakes(frame, tangent, v7576, v4945);
            float noise = mad(v7576, 0.019354839f, -0.009677419f);
            uint g = uint((31.0f * toDisplay(saturate((noise + asfloat(v5862))))));
            uint r = uint((31.0f * toDisplay(saturate((noise + asfloat(v5863))))));
            uint b = uint((31.0f * toDisplay(saturate((noise + asfloat(v5864))))));
            uint both = (g << 5u) | r;
            special = float4(t.y, t.x, (0.003921569f * float((both & 255u))), (0.003921569f * float(((((b << 10u) | both) >> 8u) & 255u))));
            mode = 18u;
        } else if (coated) {
            float3 bytes = octahedral(coat);
            special = float4(coatRoughness, (0.003921569f * bytes.x), (0.003921569f * bytes.y), (0.003921569f * bytes.z));
            extra = mad(0.49803922f, v7376, clearBit);
            mode = 1u;
        } else if ((type & 8u) != 0u) {
            special = float4(asfloat(v5863), asfloat(v5862), asfloat(v5864), sheenRoughness);
            mode = 7u;
        } else if ((type & 4u) != 0u && anyFlake) {
            float2 t = flakes(frame, tangent, v7576, v4945);
            special = float4(t.y, t.x, 0.0f, 0.0f);
            mode = 2u;
        } else if ((type & 2u) != 0u && anyGlow) {
            special = float4(1.0f, (0.33333334f * v7338), saturate(((v4951 + -1.0f) * 0.5f)), 1.0f);
            mode = 3u;
        } else if ((type & 0x8000u) != 0u && anyProfile) {
            if ((type & 0x10000u) == 0u) {
                float2 t = anisotropy(frame, tangent, v7576, profile);
                special = float4(asfloat(v4953), t.x, t.y, sheenRoughness);
                mode = 11u;
            } else {
                special = float4(asfloat(v4953), (0.003921569f * float(profile)), asfloat(v5864), sheenRoughness);
                mode = 12u;
            }
        } else if ((type & 64u) != 0u && anyGlowing) {
            float gain = asfloat(t1_129.Load((4u + (viewShifts & 12u))));
            float r = halfToSmall(gain * asfloat(v4940));
            float g = halfToSmall(gain * asfloat(v4939));
            float b = halfToSmall(gain * asfloat(v4941));
            uint top = 0x7f800000u & (0x7804000u + asuint(max(max(max(1.5258789e-05f, r), g), b)));
            float step = asfloat(top);
            uint word = ((((asuint((step + b)) << 18u) | ((top << 4u) + 0x10000000u)) | (asuint((step + g)) << 9u)) & 0xfffbfc00u) | (0x1feu & asuint((step + r)));
            special = float4((0.003921569f * float((word & 255u))), (0.003921569f * float(((word >> 8u) & 255u))), (0.003921569f * float(((word >> 16u) & 255u))), (0.003921569f * float((word >> 24u))));
            mode = 4u;
        }
    }
    if (mode == 0u)
        extra = 0.5f;
    float v9405, v9406, v9407, v9408, v9409, v9410;
    if (coated) {
        float slant = max(0.0001f, abs(v7559));
        float3 trans = 1.0f;
        if ((0.0f < v2727) && (v2208 == 0u))
            trans = mad((through((firstMaterial + v2726), viewShifts, slant) - trans), v2727, trans);
        if (0.0f < v2721)
            trans = mad((through((firstMaterial + v2722), viewShifts, slant) - trans), v2721, trans);
        float v9382 = mad(v7576, 2.0f, -1.0f);
        float v9389 = (0.003921569f * (1.0f - trans.z)) * v9382;
        float v9390 = (0.003921569f * (1.0f - trans.y)) * v9382;
        float v9391 = (0.003921569f * (1.0f - trans.x)) * v9382;
        float v9395 = saturate(mad(v7487, trans.z, v9389));
        float v9397 = saturate(mad(trans.y, v7490, v9390));
        float v9399 = saturate(mad(v7488, trans.y, v9390));
        float v9401 = saturate(mad(trans.x, v7489, v9391));
        float v9403 = saturate(mad(v7492, trans.x, v9391));
        v9405 = saturate(mad(trans.z, v7491, v9389));
        v9406 = v9397;
        v9407 = v9401;
        v9408 = v9403;
        v9409 = v9399;
        v9410 = v9395;
    } else {
        v9405 = v7491;
        v9406 = v7490;
        v9407 = v7489;
        v9408 = v7492;
        v9409 = v7488;
        v9410 = v7487;
    }
    uint v9416 = t1_128.Load((0x70cu + v7415));
    float v9423 = float((mode & 255u));
    float v9424 = (v7580 - input.position.x) + (v7554.x * 0.5f);
    float v9427 = (v7547 == 0.0f) ? 0.0f : (v7547 * (1.0f / (v7475.y * (2.879521f * max(0.17364f, v7559)))));
    float v9437 = asfloat(((0x80000000u & asuint(v9427)) | (0x7fffffffu & asuint(sqrt(abs(v9427))))));
    float v9438 = (v7584 - input.position.y) + (v7554.y * 0.5f);
    float v9466;
    if ((v9416 & 0x200000u) == 0u) {
        v9466 = v9423;
    } else {
        uint v9445 = t2_6.Load((((v358 << 5u) | 24u) + ((viewShifts >> 16u) & 12u)));
        uint v9459;
        if ((v9445 & 0x20000u) == 0u) {
            v9459 = 0u;
        } else {
            v9459 = (128u & (materialFlags << 4u));
        }
        v9466 = float(((uint(v9423) & 127u) | v9459));
    }
    float v9473 = mad(v7576, 0.007843138f, -0.003921569f);
    output.rt0.x = v9405;
    output.rt0.y = v9406;
    output.rt0.z = v9407;
    output.rt0.w = (0.003921569f * v9466);
    output.rt1.x = (1.0f - v7761);
    output.rt1.y = (0.003921569f * bytes.x);
    output.rt1.z = (0.003921569f * bytes.y);
    output.rt1.w = (0.003921569f * bytes.z);
    output.rt2.x = sqrt((1.0f - sqrt((1.0f - v9410))));
    output.rt2.y = sqrt((1.0f - sqrt((1.0f - v9409))));
    output.rt2.z = sqrt((1.0f - sqrt((1.0f - v9408))));
    output.rt2.w = extra;
    output.rt3.x = (saturate((saturate(mad(v9437, 0.5f, 0.5f)) + v9473)));
    output.rt3.y = saturate(v9473);
    output.rt3.z = (0.003921569f * float((v27 & 255u)));
    output.rt3.w = (0.003921569f * float(((v27 >> 8u) & 255u)));
    output.rt4.x = v9424;
    output.rt4.y = v9438;
    output.rt5.x = special.x;
    output.rt5.y = special.y;
    output.rt5.z = special.z;
    output.rt5.w = special.w;
    return output;
}
