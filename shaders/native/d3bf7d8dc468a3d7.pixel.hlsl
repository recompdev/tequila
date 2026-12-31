// d3bf7d8dc468a3d7, pixel. Two-sided foliage, voxel cutout, G-buffer and motion.
// BINDS: 46fffffea1e2955c
// Compile with -DQUAD_MASK for the quad variant (binding digest 7d501dd3538fddf5).
// 488b335d556ef168 uses this whole program. b0e293b1b8fa5a77 shares the
// table layout, voxel filter and arithmetic below, without the ray march.
// It unrolls the two inner loops of the filter (VOXEL_FADE_ONLY).

#include "words.hlsli"

// DXC flags gradient operations below a quad vote. The only paths that
// bypass any implicit-gradient read drop all four lanes together.
#pragma dxc diagnostic ignored "-Winline-asm"

cbuffer Roots : register(b0, space0) { uint4 root[5]; }
cbuffer Material : register(b128, space1) { float4 material[4096]; }
cbuffer View : register(b129, space1) { float4 view[4096]; }
ByteAddressBuffer voxelParams : register(t128, space1);
ByteAddressBuffer data : register(t0, space2);
ByteAddressBuffer grids : register(t1, space2);
ByteAddressBuffer lists : register(t2, space2);

// NVIDIA mesh pipelines need an indirect row for every read except USER_ZERO,
// including promoted CBVs. In quad mode the mask takes the old zero's place.
uint roots(float2 pos, out uint shifts) {
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint4 last = root[4 + zero];
    uint2 p = uint2(pos) & 1;
    if (((last.y >> (p.x | (p.y << 1))) & 1) == 0) discard;
    shifts = last.w;
#else
    uint zero = root[4].y;
    shifts = root[4 + zero].z;
#endif
    return zero;
}

// Keep the quad complete for subsequent implicit samples and normal differences.
bool quadLive(bool keep) {
    uint mask = (uint)and(keep, !IsHelperLane());
    mask |= QuadReadAcrossX(mask);
    mask |= QuadReadAcrossY(mask);
    return mask != 0;
}

float sat_frac(float x) {
    float f = frac(x);
    return f >= 1 ? asfloat(0x3f7fffffu) : f;
}

float noiseAt(float2 pos, uint seed) {
    float2 p = mad(5.58823776, float(seed & 63), pos);
    return sat_frac(52.9829178 * sat_frac(mad(0.0671105608, p.x, 0.00583714992 * p.y)));
}

// FMad with -0 keeps the product's rounding point through DXC reassociation.
float mul_kept(float a, float b) { return mad(a, b, -0.0); }
float2 mul_kept(float2 a, float2 b) { return mad(a, b, -0.0); }
float3 mul_kept(float3 a, float3 b) { return mad(a, b, -0.0); }
float3 unitNormal(float3 v) { return v * rsqrt(max(len2(v), TINY)); }
float luminance(float3 v) { return mad(0.0720999986, v.z, mad(0.212500006, v.x, 0.715399981 * v.y)); }

float variance(float3 n) {
    float3 q = QuadReadLaneAt(n, 0);
    return len2(QuadReadLaneAt(n, 2) - q) + len2(QuadReadLaneAt(n, 1) - q);
}

float2 octNormal(float3 n, float scale) {
    float r = 1 / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(mul0(n.z, -r));
    float2 xy = mad(n.xy, r, select(mul0(n.xy, r) >= 0, fold, -fold));
    return mad(xy, scale, scale);
}

uint rawAt(uint at, uint shift) { return min(at, 2147483584u - shift) + shift; }
uint textureAt(uint at, uint shift) { return min(data.Load(rawAt(at, shift)) & 0x07ffffffu, 606782u); }

// The common case reads the 80 bytes in five transactions. Keep the per-word
// address clamp (including uint wrap) at the end of the raw address range.
uint4 clampedRow(uint at, uint shift) {
    return uint4(grids.Load(rawAt(at, shift)), grids.Load(rawAt(at + 4, shift)),
                 grids.Load(rawAt(at + 8, shift)), grids.Load(rawAt(at + 12, shift)));
}

// The translation corrects the reciprocal of each cell width before floor()
// chooses a voxel. Keep its signed low-product residual and exponent gate.
float cellReciprocal(float width) {
    float r = 1 / width;
    uint w = asuint(width), u = asuint(r);
    uint m = (w & 0x7fffff) | 0x800000;
    int error = asint(m * ((u & 0x7fffff) | 0x800000));
    float scale = mul_kept(abs(r), asfloat(w & 0x7f800000)) * 1.1920929e-7;
    uint q = u - asuint(int(round(float(error) * scale)));
    int residual = asint((m * ((q & 0x7fffff) | 0x800000)) << 1);
    q = q - uint(residual > int(m)) + uint(residual < -int(m));
    return bits(w, 23, 8) - 1u <= 250u ? asfloat(q) : r;
}

struct Grid {
    uint mask;
    uint3 size;
    float3 axis, pointLocal, lo, hi, width, invWidth;
};

Grid gridAt(uint base, uint shift, float3 world) {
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
    Grid g;
    g.mask = a.x;
    g.size = (d.y >> uint3(0, 10, 20)) & 1023;
    g.axis = c.yzw;
    float3 v = world - float3(b.x, c.x, asfloat(d.x));
    g.pointLocal = mad(g.axis, v.z, mad(b.yzw, v.y, asfloat(a.yzw) * v.x));
    g.lo = float3(asfloat(d.zw), e.x);
    g.hi = e.yzw;
    float3 span = g.hi - g.lo;
    float3 width = select(span == 0, 0, span * (1.0 / float3(g.size)));
    g.width = width;
    g.invWidth = float3(cellReciprocal(width.x), cellReciprocal(width.y), cellReciprocal(width.z));
    return g;
}

float3 voxelAt(float3 offset, Grid g) {
    return select(offset == 0, 0, offset * g.invWidth);
}

float gridDistance(float3 p, Grid g) {
    float3 n = float3(g.size);
    if (and(all(p >= 0), all(p < n))) {
        float3 d = min(n - p, p) * g.width;
        return 0.0 - min(min(d.x, d.y), d.z);
    }
    float3 closest = max(min(p, 0), min(max(p, 0), n));
    float3 d = (p - closest) * g.width;
    return sqrt(mad(d.z, d.z, mad(d.y, d.y, d.x * d.x)));
}

bool occupied(uint3 cell, Grid g, uint shift) {
    uint bit = (cell.z * g.size.y + cell.y) * g.size.x + cell.x;
    uint word = data.Load(rawAt(g.mask + ((bit >> 5) << 2), shift));
    return (word & (1u << (bit & 31))) != 0;
}

#ifdef VOXEL_FADE_ONLY
#define NEAR_LOOP [unroll]
#else
#define NEAR_LOOP [loop]
#endif
float filteredFade(Grid g, float3 p, float power, uint shift) {
    int3 center = int3(floor(p));
    float3 delta = 0.5 - p;
    float weight = 0, covered = 0;
    // All 27 weights count, even outside the mask. Preserve x/y/z sum order.
    [loop] for (int x = -1; x <= 1; ++x) {
        int ix = center.x + x;
        float dx = delta.x + float(ix);
        NEAR_LOOP for (int y = -1; y <= 1; ++y) {
            int iy = center.y + y;
            float dy = delta.y + float(iy);
            float xy = mad(dy, dy, dx * dx);
            NEAR_LOOP for (int z = -1; z <= 1; ++z) {
                int iz = center.z + z;
                float dz = delta.z + float(iz);
                float radial = saturate(-0.666666687 * (sqrt(mad(dz, dz, xy)) - 1.5));
                float w = exp2(mul0(power, log2(radial)));
                uint3 cell = uint3(ix, iy, iz);
                if (all(cell < g.size) && occupied(cell, g, shift)) covered += w;
                weight += w;
            }
        }
    }
    return mad(-covered, 1 / weight, 1);
}

#ifndef VOXEL_FADE_ONLY
ByteAddressBuffer draw : register(t131, space1);

// Both paths through the flag test march the same ray. Use the reciprocals
// from the list search again. Only the gate needs the extra draw flag.
float tracedFade(Grid g, float distance, float fade, uint params, uint shift) {
    uint4 settings = voxelParams.Load4(24 + params);
    if (settings.w == 0) return fade;
    float3 lo = g.pointLocal - g.lo, hi = g.hi - g.pointLocal;
    float3 a = select(lo == 0, 0, lo * (1 / g.axis));
    float3 b = select(hi == 0, 0, hi * (1 / -g.axis));
    float3 reach = max(float3(b > 0) * b, float3(a > 0) * a) * float3(abs(g.axis) > 0);
    float stepSize = mul0(min(min(reach.x, reach.y), reach.z), 1 / float(settings.w));
    float3 stepLocal = -g.axis * stepSize, at = g.pointLocal;
    float lengthAlong = 0;
    [loop] for (uint j = 0; j < min(settings.w, 128u); ++j) {
        at += stepLocal;
        lengthAlong += stepSize;
        float3 p = voxelAt(at - g.lo, g);
        if (0 >= gridDistance(p, g)) {
            uint3 cell = uint3(int3(floor(p)));
            if (all(cell < g.size) && occupied(cell, g, shift)) {
                lengthAlong = 0.0 - lengthAlong;
                break;
            }
        }
    }
    if (!(0 > lengthAlong)) return fade;
    float2 range = asfloat(settings.xy);
    float2 ramp = voxelParams.Load<float2>(16 + params);
    float f = saturate(mul0(distance - range.x, 1 / (range.y - range.x)));
    float t = saturate(mul0(-lengthAlong - ramp.x, 1 / (ramp.y - ramp.x)));
    float k = max(0, 0.600000024 - abs(mad(f, -t, fade)));
    float s = 1.66666663 * k;
    return mad(s * s, -0.166666672 * k, min(fade, t * f));
}
#endif

float voxelFade(uint list, uint flags, float3 world, uint shifts) {
    uint params = (shifts & 3) << 2, ls = (shifts >> 24) & 12;
    uint gs = (shifts >> 26) & 12, ds = (shifts >> 28) & 12;
    uint count = min(lists.Load(list + ls), 128u);
    float radius = voxelParams.Load<float>(32 + params);
    [loop] for (uint j = 0; j < count; ++j) {
        // list is a 16-bit index times 76, j < 128. The clamp cannot fire.
        uint base = lists.Load(list + ls + 4 + 4 * j) * 84;
        Grid g = gridAt(base, gs, world);
        float3 p = voxelAt(g.pointLocal - g.lo, g);
        float distance = gridDistance(p, g);
        if (and(g.mask != 0xffffffffu, distance <= max(radius, 0))) {
            float fade = 1;
            if (0 >= distance) fade = filteredFade(g, p, voxelParams.Load<float>(12 + params), ds);
#ifndef VOXEL_FADE_ONLY
            if ((flags & 2) && distance < radius && (grids.Load(rawAt(base + 80, gs)) & 1)) {
                if (!(flags & 4) || (draw.Load(40 + ((shifts >> 4) & 12)) & 1))
                    fade = tracedFade(g, distance, fade, params, ds);
            }
#endif
            return fade;
        }
    }
    return 1;
}

#ifndef VOXEL_FADE_ONLY
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer opacity : register(t130, space1);
ByteAddressBuffer invertFade : register(t132, space1);
ByteAddressBuffer properties : register(t3, space2);
ByteAddressBuffer jitter : register(t4, space2);

struct Input {
    noperspective float4 pos : SV_Position;
    float4 uv : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float coverage : COLOR3;
    float3 eye : TEXCOORD11;
    float3 tangent : TEXCOORD2;
    float3 bitangent : TEXCOORD3;
    float3 relative : TEXCOORD4;
    nointerpolation uint unused : TEXCOORD5;
    nointerpolation uint front : SV_IsFrontFace;
    float4 tint : COLOR1;
    float4 prev : TEXCOORD6;
    float3 bary : SV_Barycentrics;
};

struct Output {
    float4 color : SV_Target0;
    float4 normal : SV_Target1; // w unwritten
    float2 motion : SV_Target2;
};

// The two edge-test paths differ only in their enable condition. Keep the
// second normalization and the zero guards for degenerate projected faces.
bool edgePass(float3 eye, float alpha, float bias, float2 edge, float2 bary, uint zero) {
    if (!(or(abs(edge.x) > 0, abs(bias) > 0))) return true;
    float exponent = 0;
    if ((asuint(edge.x) << 1) != 0) {
        float3 q = QuadReadLaneAt(eye, 0);
        float3 dx = QuadReadLaneAt(eye, 1) - q, dy = QuadReadLaneAt(eye, 2) - q;
        float3 face = unitNormal(mad(dx.yzx, dy.zxy, -(dx.zxy * dy.yzx)));
        face = mul0(face, rsqrt(len2(face)));
        float3 v = mul0(eye, rsqrt(len2(eye)));
        float facing = mad(-v.z, face.z, mad(-v.x, face.x, -(v.y * face.y)));
        exponent = edge.x * log2(abs(facing));
    }
    // Match the signature's barycentric yz use. USER_ZERO makes this exactly
    // one and the mad keeps DXC from rounding (bias + 1) first.
    float one = asfloat(0x3f800000u | ((asuint(bary.x) | asuint(bary.y)) & zero));
    float threshold = bias + mad(-one, exp2(exponent), 1);
    return !(min(edge.y, threshold) > saturate(alpha));
}

// Only whole quads return before the implicit texture samples.
Output main(Input i) {
    Output o;
    uint shifts;
    uint zero = roots(i.pos.xy, shifts);
    uint mat = root[3 + zero].z, ds = (shifts >> 28) & 12;
    uint fs = shifts & 12;
    uint prop = draw.Load(20 + ((shifts >> 4) & 12));
    uint flags = voxelParams.Load(40 + ((shifts & 3) << 2));
    Texture2D<float4> albedo = ResourceDescriptorHeap[textureAt(mat, ds)];
    SamplerState colorSampler = SamplerDescriptorHeap[82];
    float4 alb = albedo.Sample(colorSampler, i.uv.xy);
    uint list = (properties.Load(rawAt(prop * 48 + 36, (shifts >> 22) & 12)) & 65535) * 76;
    uint listFlags = lists.Load(list + 72 + ((shifts >> 24) & 12));
    float4 cut = material[9 + zero];
    bool live = edgePass(i.eye, alb.w, cut.w, material[10 + zero].xy, i.bary.yz, zero);
    [branch] if (!quadLive(live)) {
        discard;
        return o;
    }

    float visibility = 1;
    if ((flags & 1) && !(listFlags & 16))
        visibility = voxelFade(list, flags, i.relative - view[12 + zero].xyz, shifts);
    float coverage = mul_kept(visibility, i.coverage);
    float motionScale = 1;
    int band = int(10 * i.uv.y);
    if (!(listFlags & 2) && asuint(cut.z) != 0) {
        float2 range = frame.Load<float2>(1512 + fs);
        float f = saturate(range.y * (i.pos.w - range.x));
        motionScale = (f * f) * f;
        coverage *= f;
        band = int(motionScale * float(band));
    }
    float4 surface = material[8 + zero];
    float4 alphaParams = opacity.Load<float4>(608 + ((shifts >> 2) & 12));
    bool invert = invertFade.Load(32 + ((shifts >> 6) & 12)) != 0;
    float weight = invert ? alphaParams.x * (1 - coverage) : mad(-alphaParams.x, 1 - coverage, 1);
    float alpha = saturate(mul_kept(surface.w, alb.w) * alphaParams.w);
    float noise = noiseAt(i.pos.xy, frame.Load(1520 + fs) + ((asuint(band) << 4) | 9));
    live = and(live, !(noise > alpha * weight));
    [branch] if (!quadLive(live)) {
        discard;
        return o;
    }

    Texture2D<float4> normalMap = ResourceDescriptorHeap[textureAt(mat + 8, ds)];
    Texture2D<float4> specular = ResourceDescriptorHeap[textureAt(mat + 4, ds)];
    SamplerState normalSampler = SamplerDescriptorHeap[75];
    SamplerState specSampler = SamplerDescriptorHeap[67];
    float2 xy = mad(normalMap.Sample(normalSampler, i.uv.xy).xy, 2, -1);
    float4 spec = specular.Sample(specSampler, i.uv.xy);
    float z = sqrt(max(9.99999975e-5, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1))));
    if (or(surface.y < 1, surface.y > 1)) xy *= surface.y;
    float3 base = i.front ? i.normal : -i.normal;
    float3 n = unitNormal(mad(xy.x, i.tangent, mad(xy.y, i.bitangent, base * z)));
    float var = variance(n);
    if (!live) discard;

    float3 v = mul_kept(i.relative, rsqrt(max(len2(i.relative), TINY)));
    float f = saturate(1 - mad(-n.z, v.z, mad(n.x, -v.x, -(n.y * v.y))));
    float f2 = f * f, f4 = f2 * f2;
    float rough = mad((f4 * f4) * f2, mad(surface.z + 1, spec.y, -spec.y), spec.y);
    float bias = frame.Load<float>(1568 + fs) + 1;
    float aa = sqrt(min(0.180000007, mul_kept(0.159154937, var) * bias));
    float2 tint = material[2 + zero].xy;
    float3 delta = mad(tint.y * luminance(alb.rgb), i.tint.rgb, -alb.rgb);
    float3 color = mad(delta, tint.x * mul_kept(spec.w, i.tint.w), alb.rgb);
    float2 j = jitter.Load<float2>(68 + ((shifts >> 20) & 12));
    float2 motion = mad(j, 0.5, mad(i.prev.xy, 1 / i.prev.w, -i.pos.xy));
    o.color = float4(color, 1 - saturate(rough + aa));
    o.normal.xyz = float3(octNormal(n, 0.5), 1 - spec.x);
    o.motion = motionScale * motion;
    return o;
}
#endif
