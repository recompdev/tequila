// 3711fdad456538a1, pixel: two textured layers, detail normals and a tinted overlay.
// BINDS: 29de5d2dc6a5a9cc
// Compile with -DQUAD for the masked pass (quad bindings 2b5a498b7e774c44).
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3711fdad456538a1.pixel.dxil shaders/native/3711fdad456538a1.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD=1 -Fo 3711fdad456538a1.quad-mask-pixel.dxil shaders/native/3711fdad456538a1.pixel.hlsl
// The second layer's branch asks the quad, and its samples need no lane outside it.
#pragma dxc diagnostic ignored "-Winline-asm"
#include "words.hlsli"

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
cbuffer Material : register(b128, space1) { float4 material[4096]; }
cbuffer View : register(b129, space1) { float4 view[4096]; }
ByteAddressBuffer weather : register(t128, space1);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer instance : register(t130, space1);
ByteAddressBuffer jitter : register(t131, space1);
ByteAddressBuffer ids : register(t0, space2);
ByteAddressBuffer ramps : register(t1, space2);
ByteAddressBuffer masks : register(t2, space2);
ByteAddressBuffer indices : register(t3, space2);
ByteAddressBuffer properties : register(t4, space2);
Texture2DArray<float4> noise : register(t5, space2);
Texture2D<float4> ground : register(t6, space2);
SamplerState nearest : register(s0, space2);
SamplerState channels : register(s1, space2);
SamplerState surface : register(s9, space2);

struct In {
    noperspective float4 pos : SV_Position;
    float4 color : COLOR0;
    float4 mixMask : COLOR1;
    float4 tint : COLOR2;
    float4 uv : TEXCOORD0;
    float3 unused : TEXCOORD1;
    float scale : TEXCOORD9;
    float3 eye : TEXCOORD3;
    float3 n : TEXCOORD4;
    float3 u : TEXCOORD5;
    float3 v : TEXCOORD6;
    float3 u2 : TEXCOORD7;
    float3 v2 : TEXCOORD8;
    float4 prev : TEXCOORD19;
    nointerpolation uint face : SV_IsFrontFace;
};
struct Out {
    float4 color : SV_Target0;
    float4 normal : SV_Target1;
    float4 spec : SV_Target2;
    float4 extra : SV_Target3;
    float2 motion : SV_Target4;
};

static const float BYTE_SCALE = 0.00392156886;
static const float MID = 0.494117647;
static const uint LIMIT = 2147483584u;

// NVIDIA mesh pipelines require dynamically addressed constants. The only
// fixed dword read is USER_ZERO, 17 normally and 18 after the quad mask.
#ifdef QUAD
static const uint ZERO = c[4].z;
#else
static const uint ZERO = c[4].y;
#endif
#define M(row) material[ZERO + (row)]

float kept(float a, float b) { return mad(a, b, -0.0); }
float fraction(float a) {
    float f = frac(a);
    return f >= 1 ? 0.99999994 : f;
}
float inv(float x) {
    float r = 1 / x;
    return asuint(r) == 0xff800000u ? asfloat(0x7f800000u) : r;
}
float luma(float3 a) { return mad(0.0720999986, a.z, mad(0.212500006, a.x, 0.715399981 * a.y)); }
float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float facing(float3 v, float3 eye) { return mad(-v.z, eye.z, mad(v.x, -eye.x, -(v.y * eye.y))); }
float2 coords(float4 uv, bool first) { return first ? uv.xy : uv.zw; }
bool isOne(float x) { return asuint(x) == 0x3f800000u; }
uint slot(uint word) { return min(word & 0x07ffffffu, 606782u); }
Texture2D<float4> tex(uint id) { return ResourceDescriptorHeap[slot(id)]; }

// The twelve-word record is draw-uniform. Use three loads for an in-bounds
// record. Preserve the per-word clamp and unsigned wrap on the slow path.
struct Textures { uint4 a, b, d; };
Textures textures(uint at, uint shift) {
    Textures t;
    const uint last = LIMIT - shift;
    [branch]
    if (at <= last - 44) {
        t.a = ids.Load4(at + shift);
        t.b = ids.Load4(at + shift + 16);
        t.d = ids.Load4(at + shift + 32);
    } else {
        [unroll] for (uint j = 0; j < 4; ++j) {
            t.a[j] = ids.Load(min(at + j * 4, last) + shift);
            t.b[j] = ids.Load(min(at + j * 4 + 16, last) + shift);
            t.d[j] = ids.Load(min(at + j * 4 + 32, last) + shift);
        }
    }
    return t;
}

float angle(float scale, float x) {
    const float cycles = mad(scale, x, -trunc(scale * x));
    return (cycles - round(cycles)) * 6.28318548;
}
float3 detailMap(uint id, float2 uv, float layer, bool vary) {
    Texture2DArray<float4> detail = ResourceDescriptorHeap[slot(id)];
    if (!vary) return detail.Sample(surface, float3(uv, layer)).xyz;

    const float seed = 8 * noise.SampleLevel(nearest, float3(0.0199999996 * uv, 0), 0).x;
    const float bucket = floor(seed);
    const float2 q0 = QuadReadLaneAt(uv, 0);
    const float2 dx = QuadReadLaneAt(uv, 1) - q0, dy = QuadReadLaneAt(uv, 2) - q0;
    const float2 uv0 = sin(angle(0.477464795, bucket)) + uv;
    const float2 uv1 = sin(angle(0.477464795, bucket + 1)) + uv;
    const float3 a = detail.SampleGrad(surface, float3(uv0, layer), dx, dy).xyz;
    const float3 b = detail.SampleGrad(surface, float3(uv1, layer), dx, dy).xyz;
    // Keep the running sum in order without propagating precise into UVs.
    const float one = asfloat(0x3f800000u | ZERO);
    const float delta = mad(-one, b.x, mad(-one, b.z, mad(one, a.y, a.x + a.z))) - b.y;
    return mad(b - a, saturate(mad(-0.100000001, delta, fraction(seed))), a);
}

float3 detailNormal(uint id, float2 uv, float scale, float2 data, uint row, bool second) {
    const float4 tile = M(row), params = M(row + 1);
    if (all(tile.zw == 24)) return float3(0, 0, 0.5);
    if (asuint(params.w) != 0) {
        const float theta = angle(0.00277777761, params.w);
        const float sn = sin(theta), cs = cos(theta);
        uv = mad(cs, uv, float2(-sn * uv.y, sn * uv.x));
    }
    float layer = params.y;
    if (!(layer >= 0)) {
        const uint shift = (uint(16 * data.y) << 1) & 31;
        const uint3 bits2 = (asuint(M(row + 4).xyz) >> shift) & 3;
        layer = float(bits2.x | (bits2.y << 2) | (bits2.z << 4));
    }
    const float weight = mad(params.x < 0 ? 0.0 : 1.0, params.x - data.x, data.x);
    const float2 scaled = float2(kept(tile.z, scale), kept(tile.w, scale)) * uv;
    const float3 sample0 = detailMap(id, scaled, round(trunc(layer)), params.z != 0);
    const float2 xy = mad(sample0.xy, 2, -1);
    float2 normal = kept(tile.y, weight) * xy;
    if (second) {
        // The second layer stores the opposite sign after an extra UNORM round trip.
        const float2 strength = float2(kept(tile.y, xy.x), kept(tile.y, xy.y)) * weight;
        normal = mad(mad(strength, 0.5, 0.5), -2, 1);
    }
    return float3(normal, mad(sample0.z - 0.5, weight, 0.5));
}

float3 mapped(In i, bool firstUV, float2 base, float2 detail, float strength, bool second) {
    const float2 xy = mad(base, 2, -1);
    const float k = second ? mad(xy.x, detail.x, mad(xy.y, detail.y, 2)) :
                             2 + mad(xy.x, -detail.x, -(xy.y * detail.y));
    float2 n = mad(base - 0.5, k, second ? -detail : detail);
    const float z = sqrt(max(9.99999975e-05, mad(-n.x, n.x, mad(-n.y, n.y, 1))));
    if (strength < 1 || strength > 1) n *= strength;
    const float3 u = firstUV ? i.u : i.u2, v = firstUV ? i.v : i.v2;
    return mad(z, i.n, mad(n.x, u, n.y * v));
}

float3 tinted(In i, float3 base, float which, float amount, float alpha, float3 addend, float cutoff) {
    const float3 tint = mad(0.100000001 > which - 1 ? 0.0 : 1.0, i.tint.xyz - i.color.xyz, i.color.xyz);
    return mad(amount * mad(-cutoff, 1 - alpha, 1), mad(base, tint, -base), addend);
}
float relief(float z, float h, float strength) {
    const float twice = z + z;
    const float k = mad(mad(1 - z, -2, -0.0), 1 - h, mad(-twice, h, 1));
    return mad(strength, mad(k, z < 0.5 ? 0.0 : 1.0, mad(twice, h, -z)), z - MID);
}
float roughness(float y, float h, float4 factors) {
    return saturate(mad(0.5 * saturate(mad(h, 2, -1)), factors.z,
                        mad(factors.y, saturate(mad(h, -2, 1)), y)));
}
float fresnel(float3 n, float3 eye, float rough, float gain, float base) {
    const float f = saturate(1 - facing(n, eye)), f2 = f * f, f4 = f2 * f2;
    return mad(f4 * f4, f2 * mad(rough, gain + 1, -rough), base);
}

struct Surface {
    float3 color, n;
    float metal, rough, coat, alpha, spec, height, detail;
    uint kind;
};

Surface layers(In i, Textures ids0, uint mask, float cutoff) {
    const float4 m1 = M(1), m3 = M(3), m4 = M(4), m5 = M(5);
    const float4 m7 = M(7), m8 = M(8), m9 = M(9), m17 = M(17), m23 = M(23);
    const bool firstUV = isOne(m1.y), secondUV = isOne(m4.z);
    const float2 uv = coords(i.uv, firstUV), raw = coords(i.uv, secondUV);
    const float2 uv2 = float2(m5.x * raw.x, mad(-m5.y, 1 - raw.y, 1));
    const float4 weights = tex(ids0.d.w).Sample(channels, coords(i.uv, isOne(m7.y)));
    const float4 base = tex(ids0.a.x).Sample(surface, uv);
    // One sample supplies both the optional alpha multiplier and the second layer.
    const float4 upper = tex(ids0.b.x).Sample(surface, uv2);
    const float byte0 = float(mask >> 24), alpha = BYTE_SCALE * byte0;
    const float z = select(and(isOne(m9.y), alpha < 1), alpha, m8.z);
    const float sum = mad(z, weights.z, mad(m8.w, weights.w, mad(m8.x, weights.x, m8.y * weights.y)));
    const float f = saturate(mad(abs(m7.z) > 0 ? 1 - sum : sum, i.mixMask.x, i.mixMask.x));
    const float r = 1.0 / max(0.00100000005, m9.x * m9.x);
    const float ramp = saturate(f * (1.0 / max(0.00999999978, mad(1 - r, f, r))));
    const float factor = select(mad(BYTE_SCALE, byte0, m9.y) < 1, alpha, min(m9.z, 0.011764707 * byte0));
    const bool independent = abs(m17.y) > 0;
    const float blend = saturate(mad(ramp, factor, m9.w));
    const float w = independent ? blend : upper.w * blend;
    const float3 eye = unit(i.eye);
    Surface a = (Surface)0;

    [branch]
    if (base.w != 0) {
        const float4 data = tex(ids0.b.w).Sample(channels, uv);
        const float2 normal = tex(ids0.b.z).Sample(surface, uv).xy;
        const float2 spec = tex(ids0.d.y).Sample(channels, uv).xy;
        const float3 detail = detailNormal(ids0.a.w, uv, i.scale, data.xy, 21, false);
        a.color = tinted(i, base.xyz, m3.y, m1.x, data.w, base.xyz, cutoff);
        a.n = unit(mapped(i, firstUV, normal, detail.xy, M(0).w, false));
        a.metal = spec.x;
        const float rough = roughness(spec.y, detail.z, m23);
        a.rough = fresnel(a.n, eye, rough, M(2).w, rough);
        a.coat = saturate(saturate((1 - data.w) - cutoff) + m3.x);
        a.alpha = data.w;
        a.kind = uint(m3.z);
        a.spec = M(0).z;
        a.height = mad(M(2).y, relief(data.z, detail.z, M(24).w), M(2).z + MID);
        a.detail = detail.z;
    }

    // Where the second layer has no weight, all that stays of it is the light on
    // the first and one more normalization. Its samples take their slopes from the
    // quad, so a quad leaves it out only where none of its four lanes needs it.
    const bool covers = (m17.z != 0 || !independent ? upper.w : base.w) != 0;
    uint adds = covers && (w != 0 || i.mixMask.y < 0);
    adds |= QuadReadAcrossX(adds);
    adds |= QuadReadAcrossY(adds);
    [branch]
    if (covers && adds == 0) {
        a.n = unit(a.n);
        a.color = mad(mad(saturate(a.detail), 2, -1), m23.x, 1) * a.color;
    }
    [branch]
    if (covers && adds != 0) {
        const float2 normal = tex(ids0.d.z).Sample(surface, uv2).xy;
        const float4 data = tex(ids0.b.y).Sample(channels, uv2);
        const float2 spec = tex(ids0.a.z).Sample(channels, uv2).xy;
        const float3 detail = detailNormal(ids0.a.w, uv2, i.scale, data.xy, 26, true);
        const float3 v = mapped(i, secondUV, normal, detail.xy, m4.x, true);
        const float invLen = rsqrt(len2(v));
        const float nw = select(i.mixMask.y < w, w - i.mixMask.y, max(0.0, w - i.mixMask.y));
        a.n = unit(mad(mad(v, invLen, -a.n), nw, a.n));
        const float rough = roughness(spec.y, detail.z, M(28));
        const float delta = fresnel(mul0(v, invLen), eye, rough, M(6).y, rough - a.rough);
        a.rough = mad(delta, w, a.rough);
        const float3 change = tinted(i, upper.xyz, M(6).w, m4.y, data.w, -0.0, cutoff);
        const float lo = mad(saturate(a.detail), 2, -1), hi = mad(saturate(detail.z), 2, -1);
        const float multiplier = mad(mad(hi, M(28).x, -(m23.x * lo)), w, mad(lo, m23.x, 1));
        a.color = multiplier * mad((upper.xyz - a.color) + change, w, a.color);
        const float coat = saturate(saturate((1 - data.w) - cutoff) + M(6).z);
        a.coat = mad(coat - a.coat, w, a.coat);
        a.alpha = mad(data.w - a.alpha, w, a.alpha);
        a.metal = mad(spec.x - a.metal, w, a.metal);
        a.spec = mad(m3.w - a.spec, w, a.spec);
        a.kind = select(w > 0.5, uint(m7.x), a.kind);
        const float baseHeight = mad(asfloat(0x3f800000u | ZERO), M(6).x, MID);
        const float h = mad(m5.w, relief(data.z, detail.z, M(29).w), baseHeight - a.height);
        a.height = mad(h, w, a.height);
    }
    return a;
}

// Three contiguous RGB entries. Keep the title's clamping even for an index
// at the end of the raw view or one whose byte address wraps.
float3 rampColor(float3 color, uint prop, uint shifts) {
    const uint ps = (shifts >> 20) & 12, is = (shifts >> 22) & 12, rs = (shifts >> 26) & 12;
    const uint ix = properties.Load(min(prop + 4, LIMIT - ps) + ps) & 65535;
    const uint row = indices.Load((ix << 3) + is);
    if (int(row) < 0) return color;
    const uint at = row * 36, last = LIMIT - rs;
    uint4 a, b;
    if (at <= last - 28) {
        a = ramps.Load4(at + rs);
        b = ramps.Load4(at + rs + 16);
    } else {
        [unroll] for (uint j = 0; j < 4; ++j) {
            a[j] = ramps.Load(min(at + j * 4, last) + rs);
            b[j] = ramps.Load(min(at + j * 4 + 16, last) + rs);
        }
    }
    const float3 low = asfloat(a.xyz), mid = asfloat(uint3(a.w, b.xy));
    const float3 high = asfloat(uint3(b.zw, ramps.Load(min(at + 32, last) + rs)));
    const float3 levels = M(14).xyz;
    const float2 weights = saturate(max(0.0, luma(color) - levels.xy) * (1.0 / max(9.99999975e-05, levels.yz - levels.xy)));
    const float3 tint = mad(mid - low, weights.x, low);
    return mad(high - tint, weights.y, tint);
}

float4 overlayMap(In i, uint id) {
    const float4 m12 = M(12), m13 = M(13);
    return tex(id).Sample(surface, float2(mad(m12.y, i.uv.z, m13.x), m13.y + mad(-m12.z, 1 - i.uv.w, 1)));
}
void overlay(inout Surface a, In i, float4 map, uint prop, uint mask, uint shifts) {
    const float4 m10 = M(10), m12 = M(12), m13 = M(13);
    const float opacity = float((mask >> 16) & 255) * BYTE_SCALE;
    const float k = opacity < 1 ? opacity : m10.x;
    const float alpha = map.w * i.color.w;
    const float offset = mad(asfloat(0x3f800000u | ZERO), alpha, -1);
    const float w = select(m10.y == 0, k * alpha, saturate(m10.z * (offset + k)));
    // Nothing downstream differentiates these lanes until the quad reconverges.
    if (w > 0 || w < 0) {
        float3 color = map.xyz;
        if (m13.z != 0) color = rampColor(color, prop, shifts);
        const float strength = M(11).x * w;
        if (m10.w != 0) {
            const float3 base = mad(luma(a.color) - a.color, strength, a.color);
            color = select(color < 0.5, color * (base + base), mad(mad(1 - color, -2, -0.0), 1 - base, 1));
        }
        a.color = mad(color - a.color, strength, a.color);
        a.rough = saturate(mad(M(11).y, w, a.rough));
        a.metal = saturate(mad(-m12.x, w, a.metal));
        a.coat *= mad(-M(11).z, w, 1);
        a.alpha *= 1 - w;
    }
}

float dither(float2 pos, uint seed) {
    const float2 p = mad(5.58823776, float((seed + 19) & 63), pos);
    return fraction(52.9829178 * fraction(mad(0.0671105608, p.x, 0.00583714992 * p.y)));
}
float weatherAt(In i, uint zero, uint w, uint inst) {
    const uint4 grid = weather.Load4(w + 536);
    const float2 uv = mad(asfloat(grid.x), i.eye.xy - view[zero + 12].xy, 0.5);
    const float g = ground.SampleLevel(nearest, uv, 0).x;
    const float lo = f16tof32(grid.w), hi = f16tof32(grid.w >> 16);
    const float h = max(min(g, lo), min(max(g, lo), hi));
    const float height = saturate(1.53846157 * (i.n.z - asfloat(weather.Load(w + 232))));
    const float level = 0.503921568 - f16tof32(weather.Load(w + 504) >> 16);
    const uint flags = instance.Load(inst + 12);
    const float amount = float(flags & 255) * BYTE_SCALE;
    const bool subtract = (flags & 2048) != 0;
    const float value = kept(kept(h, 1 - asfloat(instance.Load(inst))), height) * level;
    const float lower = max(value, subtract ? 0.0 : amount * level);
    const float upper = max(asfloat(weather.Load(w + 352)), subtract ? amount : 0.0);
    return min(max(mad(-saturate(mad(-10, lower, 1)), upper, lower), -1.0), 1.0);
}

float parallax(In i, float height, uint f) {
    const float4 range = asfloat(frame.Load4(f + 304));
    const float2 curve = asfloat(frame.Load2(f + 320));
    precise float span = range.w - range.z;
    const float t = saturate(mul0(i.pos.w - range.z, inv(span)));
    const float k = 1 - sqrt(abs(curve.x));
    const float offset = (curve.y - t) * (curve.x > 0 ? 1 / k : k);
    const float ramp = curve.y > t ? mul0(curve.y * t, 1 / (offset + t)) :
        mad((1 - curve.y) * (t - 1), 1 / ((1.00000095 - t) - offset), 1);
    const float scale = mad(range.y - range.x, saturate(ramp), range.x);
    const float nv = facing(i.n, unit(i.eye));
    const float r = 1 / (range.y * kept(2.87952089, max(0.173639998, nv)));
    const float h = mul0(scale * (height - MID), r);
    const float signedRoot = asfloat((asuint(h) & 0x80000000u) | (asuint(sqrt(abs(h))) & 0x7fffffffu));
    return saturate(mad(signedRoot, 0.5, 0.5));
}

// Quad-wide material classification uses sums, including unsigned wrap.
float tag(Surface a, float noiseValue, out float encoded) {
    const uint kind = a.alpha > 0.5 ? a.kind : 0;
    const uint pair = QuadReadAcrossX(kind) + kind;
    const float coat = QuadReadAcrossX(a.coat) + a.coat;
    const bool hasKind = pair + QuadReadAcrossY(pair) != 0;
    const bool hasCoat = coat + QuadReadAcrossY(coat) > 0;
    const uint id = hasKind ? (hasCoat ? 27 : 26) : (hasCoat ? 5 : 0);
    const uint quantized = uint(15 * saturate(mad(0.13333334, noiseValue, a.coat - 0.0666666701)));
    const uint packed = select(hasCoat, ((quantized << 4) | kind) & 255, kind);
    encoded = select(hasKind, float(packed) * BYTE_SCALE, select(hasCoat, a.coat, 0.5));
    return float(id) * BYTE_SCALE;
}

float filterRoughness(float3 n, float rough, uint f, float strength) {
    if (strength <= 0) return rough;
    const float3 q0 = QuadReadLaneAt(n, 0);
    const float3 dx = QuadReadLaneAt(n, 1) - q0, dy = QuadReadLaneAt(n, 2) - q0;
    const float sum = len2(dy) + len2(dx);
    const float bias = asfloat(frame.Load(f + 1568)) + 1;
    const float variance = kept(kept(strength, 0.159154937), sum) * bias;
    return saturate(sqrt(min(0.180000007, variance)) + rough);
}
float3 packNormal(float3 n) {
    const float r = 1 / ((abs(n.y) + abs(n.x)) + abs(n.z));
    const float w = saturate(mul0(n.z, -r));
    const float2 e = mad(n.xy, r, select(mul0(n.xy, r) >= 0, w, -w));
    const uint2 q = uint2(mad(2047.5, e, 2047.5));
    const uint packed = q.x | (q.y << 12);
    return float3(packed & 255, (packed >> 8) & 255, (packed >> 16) & 255) * BYTE_SCALE;
}

Out main(In i) {
    const uint zero = ZERO;
#ifdef QUAD
    const uint2 p = uint2(i.pos.xy);
    const uint lane = (p.x & 1) | ((p.y & 1) << 1);
    if (((c[4 + zero].y >> lane) & 1) == 0) discard;
    const uint shifts = c[4 + zero].w;
#else
    const uint shifts = c[4 + zero].z;
#endif
    const uint inst = (shifts >> 2) & 12, f = shifts & 12, w = (shifts & 3) << 2;
    const uint ps = (shifts >> 20) & 12;
    const uint index = instance.Load(inst + 20), prop = (index * 48) | 12;
    const uint head = properties.Load(min(prop, LIMIT - ps) + ps);
    const Textures t = textures(c[3 + zero].z, (shifts >> 28) & 12);
    const uint mask = masks.Load(((head >> 16) << 5) + ((shifts >> 24) & 12));
    const float4 params = M(16);
    // Its place is known here, so it starts with the samples of the layers.
    const float4 map = overlayMap(i, t.d.x);
    Surface a = layers(i, t, mask, params.x);
    overlay(a, i, map, prop, mask, shifts);

    const float rand = dither(i.pos.xy, frame.Load(f + 1520));
    const float grain = mad(rand, 0.00784313772, -BYTE_SCALE);
    const float2 limits = asfloat(frame.Load2(f + 1728));
    precise float span = limits.y - limits.x;
    const float peak = max(max(a.color.r, a.color.g), a.color.b);
    const float maskSpec = saturate(mul0(peak - limits.x, inv(span)));
    const float reflectivity = saturate(mad(0.0399999991, a.spec, 0.0399999991));
    const float3 spec = mad(a.metal, -mad(-maskSpec, reflectivity, a.color), mad(-maskSpec, reflectivity, 1));
    const float2 jit = asfloat(jitter.Load2(((shifts >> 4) & 12) + 68));
    precise float rw = 1.0 / i.prev.w;
    precise float2 prev = select(i.prev.xy == 0.0, 0.0, i.prev.xy * rw);
    float alpha;
    Out o;
    o.color = float4(saturate(1 - a.metal) * a.color, tag(a, rand, alpha));
    o.normal = float4(1 - filterRoughness(a.n, a.rough, f, params.w), packNormal(a.n));
    o.spec = float4(sqrt(1 - sqrt(spec)), alpha);
    o.extra = float4(saturate(parallax(i, a.height, f) + grain), saturate(weatherAt(i, zero, w, inst) + grain),
                     float2(index & 255, (index >> 8) & 255) * BYTE_SCALE);
    o.motion = (prev - i.pos.xy) + jit * 0.5;
    return o;
}
