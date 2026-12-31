// 84fa3f0e36ec63f4, pixel. Five G-buffer targets behind adb3ace598f95ee2.
// BINDS: 452d6c98eec1dfd0
// Build the coverage-masked form with -DQUAD_MASK=1 (quad bindings 0a57d7f7de663c1c).
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 84fa3f0e36ec63f4.pixel.dxil shaders/native/84fa3f0e36ec63f4.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 84fa3f0e36ec63f4.quad-mask-pixel.dxil shaders/native/84fa3f0e36ec63f4.pixel.hlsl
#include "words.hlsli"

// Rebuild with -D LARP_PC_84FA_FLOW=0 for the previous native program.
#ifndef LARP_PC_84FA_FLOW
#define LARP_PC_84FA_FLOW 1
#endif

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
cbuffer View : register(b128, space1) { uint4 view[4096]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer surface : register(t128, space1);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer wind : register(t130, space1);
ByteAddressBuffer flags : register(t131, space1);
ByteAddressBuffer jitter : register(t132, space1);
ByteAddressBuffer volumes : register(t0, space2);
ByteAddressBuffer textures : register(t1, space2);
Texture2D<float4> noise : register(t2, space2);
Texture2D<float4> detail : register(t3, space2);
Texture2D<float4> mask : register(t4, space2);
Texture2D<float4> field : register(t5, space2);
SamplerState gatherState : register(s0);
SamplerState materialState : register(s1);
SamplerState colorState : register(s2);
SamplerState fieldState : register(s3);
SamplerState detailState : register(s4);

struct In {
    noperspective float4 pos : SV_Position;
    float4 plane : SV_ClipDistance0;
    float2 uv : TEXCOORD0;
    float3 at : TEXCOORD3;
    float3 normal : TEXCOORD4;
    float4 prev : TEXCOORD8;
};
struct Out {
    float4 color : SV_Target0;
    float4 normal : SV_Target1;
    float4 specular : SV_Target2;
    float4 height : SV_Target3;
    float2 motion : SV_Target4;
};

float fraction(float v) {
    float x = frac(v);
    return x >= 1 ? asfloat(0x3f7fffffu) : x;
}
float3 unit(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float along(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }

// The title takes the absolute value only for infinite reciprocals in these ramps.
float ramp(float x, float range) {
    precise float r = 1 / range;
    const uint mag = asuint(r) & 0x7fffffffu;
#if LARP_PC_84FA_FLOW
    // Saturate already maps both zero and 0 * infinity (NaN) to zero.
    precise float f = x * (mag == 0x7f800000u ? asfloat(mag) : r);
#else
    precise float f = mul0(x, mag == 0x7f800000u ? asfloat(mag) : r);
#endif
    return saturate(f);
}

// Keep the integer correction to the two reciprocals used before floor. A
// one-ulp change at a tile boundary would address a different detail texel.
float tileReciprocal(float x) {
    precise float r = 1 / x;
    uint a = asuint(x), b = asuint(r);
    if (bits(a, 23, 8) - 1u <= 250u) {
        uint m = (a & 0x7fffff) | 0x800000;
        int residual = (int)(m * ((b & 0x7fffff) | 0x800000));
        precise float scale = (abs(r) * asfloat(a & 0x7f800000u)) * 1.1920929e-07;
        b -= (int)round((float)residual * scale);
        int delta = (int)((m * ((b & 0x7fffff) | 0x800000)) << 1);
        b -= (uint)(delta > (int)m);
        b += (uint)(delta < -(int)m);
    }
    return asfloat(b);
}

uint titleSlot(uint w) { return min(w & 134217727u, 606782u); }
uint4 textureIds(uint at, uint shift) {
    const uint limit = 2147483584u - shift;
    [branch] if (at <= limit - 12) return textures.Load4(at + shift);
    return uint4(textures.Load(min(at, limit) + shift), textures.Load(min(at + 4, limit) + shift),
                 textures.Load(min(at + 8, limit) + shift), textures.Load(min(at + 12, limit) + shift));
}

// One gather supplies the height and the two slopes. Keep the separate
// multiply-add chains for the slopes, even though they share differences.
#if LARP_PC_84FA_FLOW
void groundAt(uint word, uint shift, float3 p, out float height, out float3 normal, float3 k) {
#else
void groundAt(uint word, uint shift, float3 p, out float height, out float3 normal, out float strength) {
#endif
    Texture2D<float4> ground = ResourceDescriptorHeap[min(word & 268435455u, 999999u)];
    uint2 size;
    ground.GetDimensions(size.x, size.y);
    size = ((size - 1) & 65535u) + 1;
    const float3 origin = wind.Load<float3>(shift + 236), scale = wind.Load<float3>(shift + 256);
#if !LARP_PC_84FA_FLOW
    const float4 k = wind.Load<float4>(shift + 268);
#endif
    const float2 uv = float2(scale.y * (p.x - origin.x), mad(-(p.y - origin.y), scale.z, 1));
    const float4 h = ground.GatherRed(gatherState, uv);
    const float2 texel = mad(float2(size), uv, -0.5);
    const float fx = fraction(texel.x), fy = fraction(texel.y);
    const float a = mad(h.z - h.w, fx, h.w), b = mad(h.y - h.x, fx, h.x);
    height = mad(scale.x, mad(b - a, fy, a), origin.z);
    const float dy = mad(k.z * ((h.y - h.z) - (h.x - h.w)), fx, k.z * (h.x - h.w));
    const float dx = mad(mad(k.z, h.y, mad(-k.z, h.z - h.w, -(k.z * h.x))), fy, k.z * (h.z - h.w));
    const float2 span = k.xy + k.xy;
    normal = unit(float3(span.y * dx, (-2 * k.x) * dy, -(span.y * span.x)));
#if !LARP_PC_84FA_FLOW
    strength = 0.25 * k.w;
#endif
}

float2 flowAt(uint ws, uint vs, float3 p, float height, float3 normal) {
    // At most 128 records, 144 bytes apart. Even the final Load4 at
    // 127*144 + 128 + vs is below the translated raw-address clamp.
    const uint count = min(wind.Load(ws), 128u);
    float3 sum = 0;
    [loop] for (uint j = 0; j < count; ++j) {
        const uint at = j * 144 + vs;
        const float4 m = volumes.Load<float4>(at + 128);
        const float3 d = p - volumes.Load<float3>(at);
        const float2 scale = volumes.Load<float2>(at + 24);
        Texture2D<float4> tex = ResourceDescriptorHeap[titleSlot(asuint(m.w))];
        const float3 sample_ = tex.SampleLevel(fieldState, float2(scale.x * d.x, mad(-d.y, scale.y, 1)), m.y * d.z).xyz;
        const float3 lo = volumes.Load<float3>(at + 64), inv = volumes.Load<float3>(at + 80);
        const float3 low = volumes.Load<float3>(at + 96), range = volumes.Load<float3>(at + 112);
        const float4 a = volumes.Load<float4>(at + 36);
        const float3 b = volumes.Load<float3>(at + 52);
        float3 v = mad(saturate((sample_ - lo) * inv), range, low);
        const uint kind = asuint(m.z);
        if (kind == 1 || kind == 2) {
            const float l = kind == 1 ? mad(v.x, v.x, v.y * v.y) : len2(v);
            const float3 n = mul0(v, l > 9.99999975e-05 ? rsqrt(l) : 0);
            v = float3(n.xy, kind == 2 ? n.z : v.z);
        }
        const float up = saturate(((p.z - height) - b.y) * b.z);
        const float down = saturate((a.w + (height - p.z)) * b.x);
        const float amount = m.x * (up < 1 ? 1.0 : 0.0);
        const float flat = up > 0 ? a.y * up : a.x * down;
        sum = mad(float3(flat * v.xy, (a.z * v.z) * (1 - max(up, down))), amount, sum);
    }
    const float4 base = wind.Load<float4>(ws + 160);
    const float2 levels = wind.Load<float2>(ws + 176);
    const float3 v = sum + base.xyz * mad(levels.y - levels.x, saturate(base.w * p.z), levels.x);
    const float3 tangent = mad(normal, -along(normal, v), v);
    const float l = len2(tangent);
    const float speed = sqrt(mad(v.z, v.z, mad(v.y, v.y, v.x * v.x)));
    const float2 flat = l > 0.00100000005 ? (tangent.xy * rsqrt(max(l, TINY))) * speed : float2(0, 0);
    const float3 k = wind.Load<float3>(ws + 224);
    return mad(k.z * saturate((k.x + (height - p.z)) * k.y), flat - v.xy, v.xy);
}

// Construct the two axes in the same order as the two detail passes.
void axes(float3 n, float s, out float3 x, out float3 y) {
    const float sx = s * n.x, q = 1 / (s + n.z);
    const float yq = mul0(n.y, q), xyq = n.x * yq;
    x = float3(mad(n.x * sx, q, -1), s * xyq, sx);
    y = float3(xyq, mad(yq, n.y, -s), n.y);
}

float distanceScale(float d, float4 sizes, float2 shape) {
    const float t = ramp(d - sizes.z, sizes.w - sizes.z);
    const float f = 1 - sqrt(abs(shape.x));
    const float z = (shape.y - t) * (shape.x > 0 ? 1 / f : f);
    const float lower = mul0(shape.y * t, 1 / (z + t));
    const float upper = mad((1 - shape.y) * (t - 1), 1 / ((1.00000095 - t) - z), 1);
    return mad(sizes.y - sizes.x, saturate(shape.y > t ? lower : upper), sizes.x);
}

float3 tiltedNormal(uint fs, float d, float3 p, float3 eye, float3 n, float ndv, float wet, float fade) {
    const float4 k = frame.Load<float4>(fs + 1940);
    const float tile = k.x * (1 + floor(mul0(k.x * d, tileReciprocal(k.y))));
    const float3 h = detail.SampleLevel(detailState, mul0(p.xy + p.z, 1 / tile), 0).xyz;
    float3 x, y;
    axes(n, n.z >= 0 ? 1 : -1, x, y);
    const float2 local = mad(float2(x.z, y.z), eye.z,
                         mad(float2(x.y, y.y), eye.y, float2(x.x, y.x) * eye.x));
    const float3 v = unit(float3(local, ndv));
    const float turns = h.y - trunc(h.y);
    const float angle = (turns - round(turns)) * 6.28318548;
    const float sn = sin(angle), cs = cos(angle);
    const float a = mad(cs, v.x, sn * v.y), a2 = a * a;
    const float r = 1 / mad(v.z, v.z, a2);
    const float fraction_ = mad(mad(-a2, r, 1), h.x, mul0(a2, r));
    const float width = sqrt(1 - fraction_);
    const float3 tilted = mad(sqrt(fraction_), n, mad(width * sn, y, (width * cs) * x));
    const float blend = k.w * ((h.z * fade) * ramp(wet - k.z, -k.z));
    return mad(mad(rsqrt(len2(tilted)), tilted, -n), blend, n);
}

struct Material {
    float3 normal;
    float rough, wet, height, fresnel, farScale;
};
Material mapped(uint fs, float3 p, float3 eye, float d, float3 n, float2 flow, float strength,
                float3 properties, float3 layer, float2 tuning) {
    const float4 k = frame.Load<float4>(fs + 1852);
    const float4 blend = frame.Load<float4>(fs + 1868), bump = frame.Load<float4>(fs + 1884);
    const float4 sizes = frame.Load<float4>(fs + 304);
    const float2 shape = frame.Load<float2>(fs + 320);
    const float depth = ramp(tuning.y + layer.x, tuning.y + 1);
    const float level = 4 * depth;
    const float tile = k.w * (1 + floor(mul0(k.z * d, tileReciprocal(k.w))));
    const float2 uv = mul0(mad(strength * max(0.100000001, 0.25 * floor(level)), flow, p.xy), 1 / tile);
    const float3 h = detail.SampleLevel(detailState, uv, 0).xyz;
    const float lo = mad(blend.y - blend.x, saturate(level), blend.x);
    const float low = saturate(lo * h.z), high = saturate((blend.z + lo) * h.z);
    const float weight = ramp(layer.y - low, high - low);
    const float fade = saturate(mad(d, k.x, k.y));

    float3 x, y;
    axes(eye, eye.z >= 0 ? 1 : -1, x, y);
    const float2 off = bump.z * mad(h.xy, 2, -1);
    const float3 v = mad(off.y, y, mad(off.x, x, eye));
    const float3 a = mad(mad(v, rsqrt(len2(v)), -n), weight, n);
    const float3 b = mad(mad(a, rsqrt(len2(a)), -n), ramp(depth, bump.y) * fade, n);
    n = unit(b);
    const float ndv = along(eye, n);
    const float amount = (mad(h.z, 2, -1) * fade) * weight;
    const float extra = mad(bump.x - blend.w, saturate(1.33333337 * (depth - 0.25)), blend.w);
    const float height = (properties.x - 0.494117647) + extra * weight;
    Material m;
    m.farScale = sizes.y;
    m.height = ((distanceScale(d, sizes, shape) * height) * (1 / max(0.173639998, ndv))) * fade;
    m.rough = saturate(mad(tuning.x, amount, 1 - properties.y));
    m.wet = saturate(mad(amount, bump.w, layer.y));
    const float2 tilt = frame.Load<float2>(fs + 1932);
    const float tiltFade = saturate(mad(d, tilt.x, tilt.y));
    float facing = ndv;
    [branch] if (abs(tiltFade) > 0) {
        n = tiltedNormal(fs, d, p, eye, n, ndv, m.wet, tiltFade);
        facing = along(eye, n);
    }
    m.normal = n;
    const float f = saturate(1 - facing), f2 = f * f, f4 = f2 * f2;
    m.fresnel = (f4 * f4) * (f2 * mad(properties.z + properties.z, m.rough, -m.rough));
    return m;
}

float medianHalf(float x, uint pair) {
    const float a = f16tof32(pair), b = f16tof32(pair >> 16);
    return max(min(x, a), min(max(x, a), b));
}

// The surface masks and noise only affect the second height channel.
float surfaceHeight(uint ss, float2 p, float nz, float layer, uint flags_) {
    const uint2 limits = surface.Load2(ss + 500);
    const uint4 packed = surface.Load4(ss + 536);
    const float2 k = asfloat(packed.xy);
    const float4 slope = surface.Load<float4>(ss + 764);
    const float2 thresholds = surface.Load<float2>(ss + 780);
    const float freq = surface.Load<float>(ss + 800);
    const float4 a = surface.Load<float4>(ss + 384), b = surface.Load<float4>(ss + 400);
    const float2 xy = mask.SampleLevel(detailState, mad(k.x, p, 0.5), 0).xy;
    precise float2 noiseUV = (p * freq) * 2;
    const float detail_ = noise.SampleLevel(detailState, noiseUV, 0).x;
    const float h = field.SampleLevel(fieldState, mad(a.yz, p, float2(a.w, b.x)), 0).x;
    const float m = ramp(medianHalf(xy.y, packed.z) - k.y, 1 - k.y);
    const float t = saturate(8 * (layer - 0.125));
    const float height = mad(b.w, mad(detail_, 2, -1), mad(b.z - b.y, h, b.y));
    const float strength = mad(a.x, max(0, mad(t, 2, -1)) * m, height);
    const float multiplier = saturate(thresholds.y * 0.5);
    const float weight = max(ramp(nz - slope.x, 1 - slope.x), multiplier * ramp(nz - slope.y, 1 - slope.y));
    // Keep the three-factor products in order before applying the coverage limit.
    precise float masked = (mad(mad(-m, m, sqrt(m)), t, m * m) * saturate(strength * saturate(20 * h))) * weight;
    const float range = 0.503921568 - f16tof32(limits.y >> 16);
    precise float base = (saturate(5 * (nz - f16tof32(limits.x >> 16))) * medianHalf(xy.x, packed.w)) * range;
    float cover = 1;
    [branch] if (0.125 >= layer) {
        const uint pair = surface.Load(ss + 860);
        const float radius = f16tof32(pair), mask_ = saturate(8 * layer);
        const float sample_ = noise.SampleLevel(detailState, f16tof32(pair >> 16) * p, 0).x;
        cover = max(mask_, saturate(mad(sample_, ramp((mask_ - 1) + radius, radius), mask_)));
    }
    const float3 z = surface.Load<float3>(ss + 824);
    const float2 widths = surface.Load<float2>(ss + 836);
    const uint2 pairs = surface.Load2(ss + 852);
    const float2 lo = f16tof32(pairs), hi = f16tof32(pairs >> 16);
    const float2 band = saturate(1.33333337 * (layer - 0.25)) - z.yz;
#if LARP_PC_84FA_FLOW
    const float2 bands = saturate(band * (1 / widths));
#else
    const float2 bands = saturate(float2(mul0(band.x, 1 / widths.x), mul0(band.y, 1 / widths.y)));
#endif
    const float top = saturate((slope.z + saturate(mad(nz, 64, -63))) * slope.w);
    const float slopeWeight = max(top, multiplier * ramp(nz - thresholds.x, 1 - thresholds.x));
    const float low = saturate(max(lo.x, mad(hi.x - lo.x, bands.x, lo.x)));
    const float high = saturate(z.x * ramp(bands.y - lo.y, hi.y - lo.y));
    const float lowRange = range * low;
    const float mixed = slopeWeight * mad(mad(low, -range, high), high, lowRange);
    const float combined = saturate(max(saturate(max(base, lowRange) * cover), min(cover, max(masked, mixed))));
    const float flagValue = (float)(flags_ & 255) * 0.00392156886;
    const bool invert = (flags_ & 2048) != 0;
    const float amount = max(combined, invert ? 0 : flagValue * range);
    const float bias = max(surface.Load<float>(ss + 352), invert ? flagValue : 0);
    return min(max(mad(-saturate(mad(-10, amount, 1)), bias, amount), -1), 1);
}

float dither(uint index, float2 pos) {
    precise float2 v = mad(5.58823776, (float)((index + 19) & 63), pos);
    precise float h = fraction(52.9829178 * fraction(mad(0.0671105608, v.x, 0.00583714992 * v.y)));
    return mad(h, 0.00784313772, -0.00392156886);
}

float3 packNormal(float3 n) {
    precise float inv = 1 / ((abs(n.y) + abs(n.x)) + abs(n.z));
    precise float2 xy = mul0(n.xy, inv);
    precise float fold = saturate(mul0(n.z, -inv));
    precise float2 oct = mad(n.xy, inv, select(xy >= 0, fold, -fold));
    const uint2 code = (uint2)mad(2047.5, oct, 2047.5);
    const uint packed = code.x | (code.y << 12);
    return float3(code.x & 255, bits(packed, 8, 8), bits(packed, 16, 8)) * 0.00392156886;
}

Out main(In i) {
    // NVIDIA mesh pipelines need USER_ZERO in every other cbuffer row index.
    // The extra coverage dword moves both USER_ZERO and the raw shifts by one.
#ifdef QUAD_MASK
    const uint zero = c[4].y;
    const uint mask_ = c[4 + zero].x, shifts = c[4 + zero].z;
    const uint bit = ((uint)i.pos.x & 1) | (((uint)i.pos.y & 1) << 1);
    if (((mask_ >> bit) & 1) == 0) discard;
#else
    const uint zero = c[4].x;
    const uint shifts = c[4 + zero].y;
#endif
    const uint a0 = (c[2 + zero].x >> 5) << 2, mat = c[3 + zero].z;
    const uint ss = (shifts & 3) << 2, fs = shifts & 12, ws = (shifts >> 2) & 12;
    const uint vs = (shifts >> 28) & 12, ts = (shifts >> 26) & 12;
    const uint4 ids = textureIds(mat, ts);
    const uint ground = tables.Load(a0 + 588);
    const float3 p = i.at - asfloat(view[12 + zero].xyz);
#if !LARP_PC_84FA_FLOW
    Texture2D<float4> propTex = ResourceDescriptorHeap[titleSlot(ids.x)];
    Texture2D<float4> colorTex = ResourceDescriptorHeap[titleSlot(ids.y)];
#endif
    Texture2D<float4> normalTex = ResourceDescriptorHeap[titleSlot(ids.z)];
    Texture2D<float4> layerTex = ResourceDescriptorHeap[titleSlot(ids.w)];
#if !LARP_PC_84FA_FLOW
    const float3 properties = propTex.Sample(materialState, i.uv).xyz;
    const float3 color = colorTex.Sample(colorState, i.uv).xyz;
#endif
    const float3 norm = normalTex.Sample(materialState, i.uv).xyz;
    const float3 layer = layerTex.Sample(materialState, i.uv).xyz;

#if LARP_PC_84FA_FLOW
    // Strength is draw-uniform. At zero the detail UV has no wind offset.
    const float4 groundParams = wind.Load<float4>(ws + 268);
    const float strength = 0.25 * groundParams.w;
    float2 flow = 0;
    [branch] if (strength != 0) {
        float height;
        float3 groundNormal;
        groundAt(ground, ws, p, height, groundNormal, groundParams.xyz);
        flow = flowAt(ws, vs, p, height, groundNormal);
    }

    // Keep all implicit samples outside the branch. Start the normal and layer
    // reads early, but avoid keeping six more channels live across the loop.
    Texture2D<float4> propTex = ResourceDescriptorHeap[titleSlot(ids.x)];
    Texture2D<float4> colorTex = ResourceDescriptorHeap[titleSlot(ids.y)];
    const float3 properties = propTex.Sample(materialState, i.uv).xyz;
    const float3 color = colorTex.Sample(colorState, i.uv).xyz;
#else
    float height, strength;
    float3 groundNormal;
    groundAt(ground, ws, p, height, groundNormal, strength);
    const float2 flow = flowAt(ws, vs, p, height, groundNormal);
#endif
    const float3 falloff = frame.Load<float3>(fs + 1956);
    const float2 tuning = frame.Load<float2>(fs + 1900);
    precise float d2 = mad(i.at.z, i.at.z, mad(i.at.y, i.at.y, i.at.x * i.at.x));
    const float d = sqrt(d2), r = rsqrt(d2);
    precise float3 eye = -mul0(i.at, r);
    precise float3 bias = mul0((layer.y * i.at) * saturate(mad(falloff.x, d, falloff.y)), r);
    const float3 n = unit(mad(-bias, falloff.z, mad(norm, 2, -1)));
    const Material m = mapped(fs, p, eye, d, n, flow, strength, properties, layer, tuning);

    // Lane 0 is the origin for both derivatives. All four lanes also contribute
    // to the material flag, including helper lanes in the masked form.
    const float2 remap = frame.Load<float2>(fs + 1728);
    const float aa = frame.Load<float>(fs + 1568);
    const float wetPair = QuadReadAcrossX(m.wet) + m.wet;
    const bool wet = 0 < wetPair + QuadReadAcrossY(wetPair);
    const float3 q0 = QuadReadLaneAt(m.normal, 0);
    const float3 dx = QuadReadLaneAt(m.normal, 1) - q0, dy = QuadReadLaneAt(m.normal, 2) - q0;
    precise float variance = (0.159154937 * (len2(dy) + len2(dx))) * (aa + 1);
    const float specAA = sqrt(min(0.180000007, variance));
    const float peak = max(max(color.x, color.y), color.z);
    precise float spec = sqrt(1 - sqrt(mad(-0.0399999991, ramp(peak - remap.x, remap.y - remap.x), 1)));

    const uint flags_ = flags.Load(12 + ((shifts >> 4) & 12));
    const float surface_ = surfaceHeight(ss, p.xy, m.normal.z, layer.z, flags_);
    const float noise_ = dither(frame.Load(fs + 1520), i.pos.xy);
    precise float displacement = mul0(m.height, 1 / (2.87952089 * m.farScale));
    const float signedRoot = asfloat((asuint(displacement) & 0x80000000u) | (asuint(sqrt(abs(displacement))) & 0x7fffffffu));
    const float2 offset = jitter.Load<float2>(68 + ((shifts >> 6) & 12));
    precise float2 previous = mul0(i.prev.xy, 1 / i.prev.w);
    Out o;
    o.color = float4(color, wet ? 0.521568656 : 0.501960814);
    precise float gloss = saturate(1 - ((m.fresnel + m.rough) + specAA));
    o.normal = float4(gloss, packNormal(m.normal));
    o.specular = float4(spec.xxx, wet ? m.wet : 0.5);
    o.height = float4(saturate(saturate(mad(signedRoot, 0.5, 0.5)) + noise_), saturate(surface_ + noise_), 1, 1);
    o.motion = mad(offset, 0.5, previous - i.pos.xy);
    return o;
}
