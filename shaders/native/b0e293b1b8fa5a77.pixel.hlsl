// b0e293b1b8fa5a77, pixel. Detail-mapped five-target G-buffer.
// BINDS: a937d07d0dd4171d
// Compile with -DQUAD_MASK for the quad variant (binding digest 690d85ca459f05a4).
// Use the same form-0 root layout, address clamps and voxel filter as the
// foliage pair. This material ends the volume test at the first matching grid.
// It leaves out what cannot reach the output, with the same bits: grids a pixel
// lies well outside of, the projected cover on slopes that take none, and a
// tint of strength zero.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo b0e293b1b8fa5a77.pixel.dxil shaders/native/b0e293b1b8fa5a77.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo b0e293b1b8fa5a77.quad-mask-pixel.dxil shaders/native/b0e293b1b8fa5a77.pixel.hlsl
#define VOXEL_FADE_ONLY
#include "d3bf7d8dc468a3d7.pixel.hlsl"

ByteAddressBuffer projection : register(t129, space1);
ByteAddressBuffer frame : register(t130, space1);
ByteAddressBuffer camera : register(t131, space1);
ByteAddressBuffer draw : register(t132, space1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer invertFade : register(t3, space2);
Texture2D<float4> maskMap : register(t4, space2);
Texture2DArray<float4> offsets : register(t5, space2);
Texture2D<float4> depthMap : register(t6, space2);
Texture2D<float4> compareMap : register(t7, space2);
SamplerComparisonState compareSampler : register(s0, space0);
SamplerState depthSampler : register(s1, space0);

struct Input {
    noperspective float4 pos : SV_Position;
    float4 color : COLOR1;
    float2 uv : TEXCOORD0;
    float scale : TEXCOORD9;
    float3 normal : TEXCOORD1;
    float4 tangent : TEXCOORD4;
    float3 relative : TEXCOORD3;
    float4 tint : COLOR2;
    float4 prev : TEXCOORD10;
    nointerpolation float4 coverage : TEXCOORD17;
};

struct Output {
    float4 color : SV_Target0;
    float4 normal : SV_Target1;
    float4 spec : SV_Target2;
    float4 params : SV_Target3;
    float2 motion : SV_Target4;
};

// The translated divide clears the sign on an infinite reciprocal. A zero
// numerator still maps to zero, including when both ends of the range agree.
float rangeWeight(float x, float span) {
    float r = 1 / span;
    r = select((asuint(r) & 0x7fffffffu) == 0x7f800000u, abs(r), r);
    return saturate(mul0(x, r));
}

float projectedMask(float3 world, uint ps, uint mode, uint packed) {
    if (!(mode & 1)) {
        float3 a = projection.Load<float3>(148 + ps);
        float3 b = projection.Load<float3>(160 + ps);
        float3 uv = mad(a, world, b);
        return compareMap.SampleCmpLevelZero(compareSampler, uv.xy, saturate(uv.z));
    }
    float3 a = projection.Load<float3>(172 + ps);
    float3 b = projection.Load<float3>(184 + ps);
    float3 uv = mad(a, world, b);
    uint2 p = projection.Load2(468 + ps);
    float depth = depthMap.Sample(depthSampler, uv.xy).x;
    float low = f16tof32(p.y >> 16);
    float f = rangeWeight((saturate(uv.z) - depth) - low, f16tof32(p.y) - low);
    float e = exp2(mul_kept(-1.44269502, f) * f16tof32(p.x >> 16));
    float base = f16tof32(packed);
    return rangeWeight(e - base, f16tof32(p.x) - base);
}

float angle(float x, float turns) {
    float a = mad(turns, x, -trunc(turns * x));
    return (a - round(a)) * 6.28318548;
}

float3 detailAt(Input i, float2 mask, uint mat, uint ds, uint zero) {
    float4 tiling = material[13 + zero];
    if (all(tiling.zw == 24)) return float3(0, 0, 0.5);
    float4 params = material[14 + zero];
    float2 uv = i.uv;
    if (asuint(params.w) != 0) {
        float t = angle(params.w, 0.00277777761);
        float s = sin(t), c = cos(t);
        uv = mad(c, uv, float2(-(s * uv.y), s * uv.x));
    }
    float layer = params.y;
    if (!(layer >= 0)) {
        uint bit = (uint(16 * mask.y) << 1) & 31;
        uint3 parts = (asuint(material[17 + zero].xyz) >> bit) & 3;
        layer = float(parts.x | (parts.y << 2) | (parts.z << 4));
    }
    layer = round(trunc(layer));
    uv *= mul_kept(tiling.zw, i.scale);
    Texture2DArray<float4> detail = ResourceDescriptorHeap[textureAt(mat + 12, ds)];
    SamplerState tileSampler = SamplerDescriptorHeap[75];
    float3 tex;
    if (params.z == 0) {
        tex = detail.Sample(tileSampler, float3(uv, layer)).xyz;
    } else {
        SamplerState offsetSampler = SamplerDescriptorHeap[66];
        float tile = 8 * offsets.SampleLevel(offsetSampler, float3(0.02 * uv, 0), 0).x;
        float2 q = QuadReadLaneAt(uv, 0);
        float2 dx = QuadReadLaneAt(uv, 1) - q, dy = QuadReadLaneAt(uv, 2) - q;
        float s = sin(angle(floor(tile), 0.477464795));
        float t = sin(angle(1 + floor(tile), 0.477464795));
        float3 a = detail.SampleGrad(tileSampler, float3(uv + s, layer), dx, dy).xyz;
        float3 b = detail.SampleGrad(tileSampler, float3(uv + t, layer), dx, dy).xyz;
        // Preserve the five rounded additions/subtractions before the blend.
        float one = asfloat(0x3f800000u | zero);
        float diff = mad(one, a.x + a.z, a.y);
        diff = mad(one, diff, -b.z);
        diff = mad(one, diff, -b.x) - b.y;
        float f = saturate(mad(-0.100000001, diff, sat_frac(tile)));
        tex = mad(b - a, f, a);
    }
    float mix = mad(params.x < 0 ? 0.0 : 1.0, params.x - mask.x, mask.x);
    return float3(mul_kept(tiling.y, mix) * mad(tex.xy, 2, -1), mad(tex.z - 0.5, mix, 0.5));
}

float3 mappedNormal(Input i, float2 nm, float2 detail, float strength) {
    float3 n = i.normal, t = i.tangent.xyz;
    float3 b = mad(n.zxy, t.yzx, -(n.yzx * t.zxy)) * i.tangent.w;
    float k = 0.5 * (mad(nm.x, -detail.x, -(nm.y * detail.y)) + 2);
    float2 xy = mad(k, nm, detail);
    float z = sqrt(max(9.99999975e-5, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1))));
    if (or(strength < 1, strength > 1)) xy *= strength;
    return unitNormal(mad(unitNormal(t), xy.x, mad(unitNormal(b), xy.y, mul_kept(unitNormal(n), z))));
}

float linearChannel(float v) {
    if (v > 0.0404499993)
        return exp2(2.4000001 * log2(0.947867334 * (0.0549999997 + v)));
    return 0.0773993805 * v;
}

float3 tinted(Input i, float3 albedo, float blend, uint zero) {
    // Both strengths are the draw's constants and mostly zero.
    float3 shade = i.color.xyz;
    [branch] if (blend != 0) {
        float3 c = material[10 + zero].xyz;
        float3 tint = float3(linearChannel(c.x), linearChannel(c.y), linearChannel(c.z));
        shade = mad(blend, tint - shade, shade);
    }
    float3 base = albedo * shade;
    float2 k = material[2 + zero].xy;
    [branch] if (k.x == 0) return base;
    return mad(mad(k.y * luminance(base), i.tint.xyz, -base), k.x * i.tint.w, base);
}

float distanceCurve(float w, float4 params, float one) {
    float f = rangeWeight(w - params.x, params.y - params.x);
    float a = 1 - sqrt(abs(params.z));
    if (params.z > 0) a = 1 / a;
    float k = mul_kept(params.w - f, a);
    float lo = mul0(params.w * f, 1 / (k + f));
    float hi = mad((1 - params.w) * (f - 1), 1 / (mad(-one, f, 1.00000095) - k), 1);
    return saturate(params.w > f ? lo : hi);
}

float3 positionAt(float4 pos, float2 invSize, uint cs) {
    float3 a = camera.Load<float3>(16 + cs);
    float3 b = camera.Load<float3>(28 + cs);
    float3 c = camera.Load<float3>(40 + cs);
    float u = mad(pos.x + pos.x, invSize.x, -1);
    float v = mad(-(pos.y + pos.y), invSize.y, 1);
    float3 ray = mad(float3(a.x, b.x, c.x), u, mad(v, float3(a.y, b.y, c.y), float3(a.z, b.z, c.z)));
    return mul_kept(ray, pos.w);
}

// gridAt() for a point that may lie within the radius of the grid. A point
// farther out than that along one axis is told from the corners alone, before
// the corrected reciprocals. The thousandth of the box taken off is far more
// than the rounding of the distance.
bool gridWithin(uint base, uint shift, float3 world, float radius, out Grid g) {
    uint4 a, d;
    float4 b, c, e;
    [branch] if (base <= 2147483584u - shift - 76) {
        uint at = base + shift;
        a = grids.Load4(at);
        b = grids.Load<float4>(at + 16);
        c = grids.Load<float4>(at + 32);
        d = grids.Load4(at + 48);
        e = grids.Load<float4>(at + 64);
    } else {
        a = clampedRow(base, shift);
        b = asfloat(clampedRow(base + 16, shift));
        c = asfloat(clampedRow(base + 32, shift));
        d = clampedRow(base + 48, shift);
        e = asfloat(clampedRow(base + 64, shift));
    }
    g = (Grid)0;
    g.mask = a.x;
    g.axis = c.yzw;
    float3 v = world - float3(b.x, c.x, asfloat(d.x));
    g.pointLocal = mad(g.axis, v.z, mad(b.yzw, v.y, asfloat(a.yzw) * v.x));
    g.lo = float3(asfloat(d.zw), e.x);
    g.hi = e.yzw;
    float3 span = g.hi - g.lo;
    float3 outside = 0.5 * abs((g.pointLocal - g.lo) + (g.pointLocal - g.hi)) - abs(span) * 0.501;
    bool beyond = max(max(outside.x, outside.y), outside.z) > radius * 1.001;
    if (or(g.mask == 0xffffffffu, beyond)) return false;
    g.size = (d.y >> uint3(0, 10, 20)) & 1023;
    float3 width = select(span == 0, 0, span * (1.0 / float3(g.size)));
    g.width = width;
    g.invWidth = float3(cellReciprocal(width.x), cellReciprocal(width.y), cellReciprocal(width.z));
    return true;
}

// The walk of voxelFade().
float gridFade(uint list, float3 world, uint shifts) {
    uint params = (shifts & 3) << 2, ls = (shifts >> 24) & 12;
    uint gs = (shifts >> 26) & 12, ds = (shifts >> 28) & 12;
    uint count = min(lists.Load(list + ls), 128u);
    float radius = max(voxelParams.Load<float>(32 + params), 0);
    [loop] for (uint j = 0; j < count; ++j) {
        // list is a 16-bit index times 76, j < 128. The clamp cannot fire.
        uint base = lists.Load(list + ls + 4 + 4 * j) * 84;
        Grid g;
        if (!gridWithin(base, gs, world, radius, g)) continue;
        float3 p = voxelAt(g.pointLocal - g.lo, g);
        float distance = gridDistance(p, g);
        if (distance <= radius)
            return 0 >= distance ? filteredFade(g, p, voxelParams.Load<float>(12 + params), ds) : 1;
    }
    return 1;
}

// The dither depends on the grid and one flat input only. Do the search
// before issuing any texture reads, keeping surviving quads intact through AA.
Output main(Input i) {
    Output o;
    precise float invW = 1 / i.prev.w;
    precise float2 prev = mul0(i.prev.xy, invW);
    uint shifts;
    uint zero = roots(i.pos.xy, shifts);
    uint ps = shifts & 12, fs = (shifts >> 2) & 12, cs = (shifts >> 4) & 12;
    uint drawShift = (shifts >> 6) & 12, ds = (shifts >> 28) & 12;
    uint id = draw.Load(20 + drawShift);
    float3 origin = view[12 + zero].xyz;
    float3 world = i.relative - origin;
    uint index = frame.Load(1520 + fs);
    uint flags = voxelParams.Load(40 + ((shifts & 3) << 2));
    float visibility = 1;
    if (flags & 1) {
        uint table = (root[2 + zero].x >> 5) << 2;
        Buf prop = buf(tables.Load(table + 356));
        ByteAddressBuffer properties = ResourceDescriptorHeap[prop.slot];
        uint list = (properties.Load(rawAt(id * 48 + 36, prop.base)) & 65535) * 76;
        if (!(lists.Load(list + 72 + ((shifts >> 24) & 12)) & 16))
            visibility = gridFade(list, world, shifts);
    }
    bool invert = invertFade.Load(32 + ((shifts >> 22) & 12)) != 0;
    float alpha = invert ? mad(-visibility, i.coverage.x, 1) : visibility * i.coverage.x;
    bool live = !(noiseAt(i.pos.xy, index + 9) > alpha);
    [branch] if (!quadLive(live)) {
        discard;
        return o;
    }

    float4 screen = camera.Load<float4>(68 + cs);
    float3 pointView = positionAt(i.pos, screen.zw, cs);
    // The draw-uniform select is the only user of either projected sample.
    // Its zero arm needs neither texture, nor the projection constants.
    float amount = 0;
    [branch] if (draw.Load<float>(drawShift) <= 0) {
        // Walls and undersides have a slope of zero, which multiplies the rest.
        // One sample needs its neighbours, so a whole quad has to agree.
        float slope = saturate(1.53846157 * (i.normal.z - projection.Load<float>(232 + ps)));
        uint covers = (uint)(slope > 0);
        covers |= QuadReadAcrossX(covers);
        covers |= QuadReadAcrossY(covers);
        [branch] if (covers != 0) {
            uint2 proj = projection.Load2(532 + ps);
            uint packed = projection.Load(504 + ps);
            float projected = projectedMask(world, ps, proj.x, packed);
            SamplerState maskSampler = SamplerDescriptorHeap[66];
            float2 uv = mad(asfloat(proj.y), pointView.xy - origin.xy, 0.5);
            float sampleMask = maskMap.SampleLevel(maskSampler, uv, 0).x;
            uint bounds = projection.Load(548 + ps);
            float low = f16tof32(bounds), high = f16tof32(bounds >> 16);
            float m = max(min(sampleMask, low), min(max(sampleMask, low), high));
            float strength = 0.503921568 - f16tof32(packed >> 16);
            amount = mul_kept(mul_kept(m, projected), slope) * strength;
        }
    }

    uint mat = root[3 + zero].z;
    Texture2D<float4> masks = ResourceDescriptorHeap[textureAt(mat + 4, ds)];
    Texture2D<float4> specular = ResourceDescriptorHeap[textureAt(mat + 16, ds)];
    Texture2D<float4> albedo = ResourceDescriptorHeap[textureAt(mat, ds)];
    Texture2D<float4> normalMap = ResourceDescriptorHeap[textureAt(mat + 20, ds)];
    SamplerState surfaceSampler = SamplerDescriptorHeap[67];
    SamplerState colorSampler = SamplerDescriptorHeap[82];
    SamplerState normalSampler = SamplerDescriptorHeap[75];
    float3 mask = masks.Sample(surfaceSampler, i.uv).xyz;
    float2 spec = specular.Sample(surfaceSampler, i.uv).xy;
    float3 alb = albedo.Sample(colorSampler, i.uv).rgb;
    float2 nm = mad(normalMap.Sample(normalSampler, i.uv).xy, 2, -1);
    float3 detail = detailAt(i, mask.xy, mat, ds, zero);
    float3 n = mappedNormal(i, nm, detail.xy, material[7 + zero].y);
    float aaStrength = material[8 + zero].y;
    float aa = 0;
    if (!(aaStrength <= 0)) {
        float bias = frame.Load<float>(1568 + fs) + 1;
        float var = mul_kept(mul_kept(aaStrength, 0.159154937), variance(n));
        aa = sqrt(min(0.180000007, var * bias));
    }
    if (!live) discard;

    float3 v = mul0(pointView, -rsqrt(len2(pointView)));
    float4 surf = material[5 + zero], tint = material[9 + zero];
    float3 response = material[15 + zero].xyz;
    float brightness = mad(mad(saturate(detail.z), 2, -1), response.x, 1);
    float3 color = tinted(i, mul_kept(brightness, alb), tint.w, zero);
    float base = mad(response.y, saturate(mad(detail.z, -2, 1)), spec.y);
    base = saturate(mad(0.5 * saturate(mad(detail.z, 2, -1)), response.z, base));
    float ndv = mad(n.z, v.z, mad(n.x, v.x, mul_kept(n.y, v.y)));
    float f = saturate(1 - ndv), f2 = f * f, f4 = f2 * f2;
    float fresnel = mul_kept(f4 * f4, f2) * mad(surf.z + 1, base, -base);
    float rough = fresnel + base;
    if (!(aaStrength <= 0)) rough = saturate(aa + rough);
    float2 enc = octNormal(n, 2047.5);
    uint normalBits = uint(enc.x) | (uint(enc.y) << 12);

    float2 range = frame.Load<float2>(1728 + fs);
    float peak = max(max(color.x, color.y), color.z);
    float dielectric = saturate(mad(surf.w, 0.0399999991, 0.0399999991));
    float attenuation = -rangeWeight(peak - range.x, range.y - range.x);
    float3 shifted = mad(attenuation, dielectric, color);
    float3 reflection = mad(spec.x, -shifted, mad(attenuation, dielectric, 1));
    float channel = saturate(material[6 + zero].x + saturate(-tint.z));
    bool enabled = channel + channel > 0;

    float one = asfloat(0x3f800000u | zero);
    float curve = distanceCurve(i.pos.w, frame.Load<float4>(312 + fs), one);
    float2 limits = frame.Load<float2>(304 + fs);
    float d = mask.z + mask.z;
    float dark = mad(mul_kept(1 - mask.z, -2), 1 - detail.z, mad(-d, detail.z, 1));
    float variation = mad(dark, mask.z < 0.5 ? 0.0 : 1.0, mad(d, detail.z, -mask.z));
    float offset = mad(one, mask.z, -0.494117647) + material[16 + zero].z * variation;
    float size = surf.x + material[4 + zero].w * offset;
    float extent = mad(limits.y - limits.x, curve, limits.x) * size;
    float facing = mad(i.normal.z, v.z, mad(i.normal.x, v.x, i.normal.y * v.y));
    float denom = mul_kept(2.87952089, max(0.173639998, facing)) * limits.y;
    float value = mul0(extent, 1 / denom);
    float signedRoot = asfloat((asuint(value) & 0x80000000u) | (asuint(sqrt(abs(value))) & 0x7fffffffu));
    float noise = mad(noiseAt(i.pos.xy, index + 19), 0.00784313772, -0.00392156886);
    float wet = mad(-saturate(mad(-10, amount, 1)), surf.y, amount);

    o.color = float4(saturate(1 - spec.x) * color, enabled ? 0.0196078438 : 0);
    o.normal = float4(1 - rough, float3((normalBits >> uint3(0, 8, 16)) & 255) * 0.00392156886);
    o.spec = float4(sqrt(1 - sqrt(reflection)), enabled ? channel : 0.5);
    o.params = float4(saturate(saturate(mad(signedRoot, 0.5, 0.5)) + noise),
                      saturate(noise + clamp(wet, -1, 1)), float2(id & 255, bits(id, 8, 8)) * 0.00392156886);
    o.motion = (prev - i.pos.xy) + screen.xy * 0.5;
    return o;
}
