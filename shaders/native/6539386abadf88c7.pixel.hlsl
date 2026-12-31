// 6539386abadf88c7, pixel: deferred prop foliage behind 89a622617919c92a.
// BINDS: fe1dde6629a58531
// The other mesh permutation has different table entries, but form 0
// promotes them to the same registers. Compile with QUAD_MASK for .quad.
// Early returns enclosing implicit samples are uniform within each quad.
// 64ea0f3428db6a24 includes this file without LEAVE_OUT and keeps its bytes.
// LEAVE_OUT leaves work out that cannot reach the output, with the same bits:
// boxes a pixel lies well outside of, the facing term of an alpha that passes
// at any angle, and a tint of strength zero.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LEAVE_OUT=1 -Fo 6539386abadf88c7.pixel.dxil shaders/native/6539386abadf88c7.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -D LEAVE_OUT=1 -Fo 6539386abadf88c7.quad-mask-pixel.dxil shaders/native/6539386abadf88c7.pixel.hlsl
#pragma dxc diagnostic ignored "-Winline-asm"

#include "words.hlsli"

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
cbuffer Material : register(b128, space1) { uint4 material[4096]; }
cbuffer View : register(b129, space1) { uint4 camera[4096]; }

ByteAddressBuffer prop      : register(t132, space1);
ByteAddressBuffer config    : register(t128, space1);
ByteAddressBuffer frame     : register(t129, space1);
ByteAddressBuffer dither    : register(t130, space1);
ByteAddressBuffer instance  : register(t131, space1);

ByteAddressBuffer textures  : register(t0, space2); // Texture IDs and voxel bits
ByteAddressBuffer propTable : register(t3, space2);
ByteAddressBuffer objects   : register(t2, space2);
ByteAddressBuffer volumes   : register(t1, space2);
ByteAddressBuffer jitter    : register(t4, space2);

struct Input {
    noperspective float4 pos : SV_Position;
    float4 uv : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float opacity : COLOR3;
    float3 surface : TEXCOORD11;
    float3 tangent : TEXCOORD2;
    float3 bitangent : TEXCOORD3;
    float3 view : TEXCOORD4;
    nointerpolation uint flags : TEXCOORD5;
    nointerpolation uint front : SV_IsFrontFace;
    float4 tint : COLOR1;
    float4 previous : TEXCOORD6;
    float3 bary : SV_Barycentrics;
};

struct Output {
    float4 color : SV_Target0;
    float4 normal : SV_Target1; // Only xyz written in form 0.
    float2 motion : SV_Target2;
};

static const uint LAST = 2147483584u;

uint raw(uint offset, uint shift) { return min(offset, LAST - shift) + shift; }
uint slot(uint id) { return min(id & 0x07ffffffu, 606782u); }

// DXC can reassociate a chain of fast multiplies. Keep a rounded intermediate
// without marking all upstream FMads precise.
float product(float x, float y) { return mad(x, y, -0.0f); }

bool quad_live(bool live) {
    uint v = uint(live);
    v |= QuadReadAcrossX(v);
    v |= QuadReadAcrossY(v);
    return v != 0u;
}

void gradients(float3 v, out float3 x, out float3 y) {
    float3 origin = QuadReadLaneAt(v, 0u);
    x = QuadReadLaneAt(v, 1u) - origin;
    y = QuadReadLaneAt(v, 2u) - origin;
}

float3 direction(float3 v) {
    return v * rsqrt(max(len2(v), TINY));
}

// Both branches of the translated grazing test compute the same cross.
// At exponent zero, the power is exactly one even for a degenerate face.
bool passes_cutoff(float3 p, float alpha, float base, float2 grazing, uint zero) {
    float exponent = grazing.x;
    if (!or(abs(exponent) > 0.0f, abs(base) > 0.0f)) return true;
    float threshold = base;
    bool facing = exponent != 0.0f;
#ifdef LEAVE_OUT
    // The threshold is capped. An alpha at the cap passes at any angle.
    [branch]
    if (facing) facing = quad_live(grazing.y > saturate(alpha));
#endif
    [branch]
    if (facing) {
        float3 x, y;
        gradients(p, x, y);
        float3 face = mad(x.yzx, y.zxy, -(x.zxy * y.yzx));
        // The translation normalizes twice. The second reciprocal and the
        // view reciprocal can be infinite, so retain the component guards.
        face = direction(face);
        face = mul0(face, rsqrt(len2(face)));
        float3 v = mul0(p, rsqrt(len2(p)));
        float d = mad(-v.z, face.z, mad(-v.x, face.x, -(v.y * face.y)));
        // The subtraction is rounded before adding the base cutoff.
        float extra = 1.0f - exp2(exponent * log2(abs(d)));
        threshold = mad(extra, asfloat(0x3f800000u | zero), base);
    }
    return !(min(grazing.y, threshold) > saturate(alpha));
}

// Ordinary records need five vector reads in place of twenty scalar reads.
// At the raw-view limit, each dword clamps separately after uint addition.
struct Volume { uint4 a, b, c, d, e; };

uint4 clamped_row(uint row, uint shift) {
    return uint4(volumes.Load(raw(row, shift)), volumes.Load(raw(row + 4u, shift)),
                 volumes.Load(raw(row + 8u, shift)), volumes.Load(raw(row + 12u, shift)));
}

Volume read_volume(uint at, uint shift) {
    Volume v;
    [branch]
    if (at <= LAST - shift - 76u) {
        uint base = at + shift;
        v.a = volumes.Load4(base);
        v.b = volumes.Load4(base + 16u);
        v.c = volumes.Load4(base + 32u);
        v.d = volumes.Load4(base + 48u);
        v.e = volumes.Load4(base + 64u);
    } else {
#ifdef LEAVE_OUT
        // Without the loop below the walk needs fewer registers at its peak,
        // which pixels that never come here pay for as well.
        v.a = clamped_row(at, shift);
        v.b = clamped_row(at + 16u, shift);
        v.c = clamped_row(at + 32u, shift);
        v.d = clamped_row(at + 48u, shift);
        v.e = clamped_row(at + 64u, shift);
#else
        // Keep the exceptional case out of the five independent loads.
        // Shift whole rows to avoid a dynamically indexed local array.
        v = (Volume)0;
        [loop]
        for (uint i = 0u; i < 80u; i += 16u) {
            uint row = at + i;
            v.a = v.b;
            v.b = v.c;
            v.c = v.d;
            v.d = v.e;
            v.e = clamped_row(row, shift);
        }
#endif
    }
    return v;
}

// Correct the hardware reciprocal just as the packed shader does. The
// signed low product gives the residual in significand units. Round once,
// then test the remaining error against half an ulp. The uncorrected result
// is used for zero, denormals, very large values, infinities and NaNs.
float grid_reciprocal(float size) {
    float r = 1.0f / size;
    uint a = asuint(size), b = asuint(r);
    uint m = (a & 0x7fffffu) | 0x800000u;
    int residual = asint(m * ((b & 0x7fffffu) | 0x800000u));
    float scale = product(abs(r), asfloat(a & 0x7f800000u)) * asfloat(0x34000000u);
    uint adjusted = b - uint(int(round(float(residual) * scale)));
    int twice = asint((m * ((adjusted & 0x7fffffu) | 0x800000u)) << 1u);
    adjusted -= uint(twice > int(m));
    adjusted += uint(twice < -int(m));
    return asfloat(((a >> 23u) & 255u) - 1u <= 250u ? adjusted : b);
}

#ifdef LEAVE_OUT
#define NEAR_LOOP [unroll]
#else
#define NEAR_LOOP [loop]
#endif

float filter_voxels(uint field, uint shift, uint3 dims, float3 grid, float power) {
    const int3 origin = int3(floor(grid));
    const float3 center = 0.5f - grid;
    const uint slice = dims.x * dims.y;
    const bool compact = power > 0.0f;
    float occupied = 0.0f, total = 0.0f;
    // X, Y, Z accumulation order is visible in the dither threshold.
    // Out-of-bounds cells contribute to the denominator. Only positive
    // powers have zero weight everywhere outside the radius of 1.5.
    [loop]
    for (int i = -1; i <= 1; ++i) {
        int x = origin.x + i;
        float dx = center.x + float(x);
        float xx = dx * dx;
        NEAR_LOOP
        for (int j = -1; j <= 1; ++j) {
            int y = origin.y + j;
            float dy = center.y + float(y);
            float xy = mad(dy, dy, xx);
            if (and(compact, xy >= 2.25f)) continue;
            uint row = uint(y) * dims.x + uint(x);
            bool inRow = and(uint(x) < dims.x, uint(y) < dims.y);
            NEAR_LOOP
            for (int k = -1; k <= 1; ++k) {
                int z = origin.z + k;
                float weight = 1.0f;
                [branch]
                if (power != 0.0f) {
                    float dz = center.z + float(z);
                    float d2 = mad(dz, dz, xy);
                    if (and(compact, d2 >= 2.25f)) continue;
                    float t = saturate((sqrt(d2) - 1.5f) * asfloat(0xbf2aaaabu));
                    weight = exp2(power * log2(t));
                }
                if (and(inRow, uint(z) < dims.z)) {
                    uint bit = uint(z) * slice + row;
                    uint word = textures.Load(raw(field + ((bit >> 5u) << 2u), shift));
                    if ((word & (1u << (bit & 31u))) != 0u) occupied += weight;
                }
                total += weight;
            }
        }
    }
    return mad(-occupied, rcp(total), 1.0f);
}

float visibility(uint objectAt, float3 position, uint shifts, uint zero, float maxDistance) {
    uint count = min(objects.Load(objectAt), 128u);
    if (count == 0u) return 1.0f;

    float3 relative = position - asfloat(camera[12u + zero].xyz);
    uint shift = (shifts >> 26u) & 12u;
    [loop]
    for (uint i = 0u; i < count; ++i) {
        // A 16-bit object index and at most 128 entries fit below LAST.
        uint at = objects.Load(objectAt + 4u + (i << 2u)) * 84u;
        Volume vol = read_volume(at, shift);
#ifndef LEAVE_OUT
        if (vol.a.x == 0xffffffffu) continue;
#endif
        uint4 a = vol.a, b = vol.b, c2 = vol.c, d = vol.d, e = vol.e;
        float3 local = asfloat(a.yzw) * (relative.x - asfloat(b.x));
        local = mad(asfloat(b.yzw), relative.y - asfloat(c2.x), local);
        local = mad(asfloat(c2.yzw), relative.z - asfloat(d.x), local);
        uint3 dims = (d.y >> uint3(0u, 10u, 20u)) & 1023u;
        float3 n = float3(dims);
        float3 low = asfloat(uint3(d.zw, e.x));
        float3 extent = asfloat(e.yzw) - low;
#ifdef LEAVE_OUT
        // How far out the point lies along each axis, less a thousandth of the
        // box. That is far more than the rounding below: where this is beyond
        // the reach, the distance is too, and no reciprocal is needed.
        float3 outside = 0.5f * abs((local - low) + (local - asfloat(e.yzw))) - abs(extent) * 0.501f;
        bool beyond = max(max(outside.x, outside.y), outside.z) > maxDistance * 1.001f;
        if (or(a.x == 0xffffffffu, beyond)) continue;
#endif
        float3 cell = select(extent == 0.0f, 0.0f, mad(extent, rcp(n), -0.0f));
        float3 inv = float3(grid_reciprocal(cell.x), grid_reciprocal(cell.y), grid_reciprocal(cell.z));
        float3 delta = local - low;
        float3 grid = select(delta == 0.0f, 0.0f, delta * inv);
        float distance;
        if (and(all(grid >= 0.0f), all(grid < n))) {
            float3 edges = min(n - grid, grid) * cell;
            distance = -min(min(edges.x, edges.y), edges.z);
        } else {
            float3 nearest = max(min(grid, 0.0f), min(max(grid, 0.0f), n));
            float3 v = (grid - nearest) * cell;
            distance = sqrt(mad(v.z, v.z, mad(v.y, v.y, v.x * v.x)));
        }
        // First match wins. A point within the exterior margin stops the
        // search too, even though it needs no bitfield reads.
        if (!(distance <= maxDistance)) continue;
        if (!(distance <= 0.0f)) return 1.0f;
        float power = asfloat(config.Load(12u + ((shifts & 3u) << 2u)));
        return filter_voxels(a.x, (shifts >> 28u) & 12u, dims, grid, power);
    }
    return 1.0f;
}

float noise(float2 pos, uint seed) {
    float2 xy = mad(asfloat(0x40b2d2d8u), float(seed & 63u), pos);
    float r = frac(mad(asfloat(0x3d897143u), xy.x, asfloat(0x3bbf4590u) * xy.y));
    r = frac(asfloat(0x4253ee82u) * (r >= 1.0f ? asfloat(0x3f7fffffu) : r));
    return r >= 1.0f ? asfloat(0x3f7fffffu) : r;
}

Output main(Input p) {
    Output o;
    precise float previousInvW = 1.0f / p.previous.w;
    // NVIDIA mesh pipelines require USER_ZERO on every other root row.
    // The quad form inserts its screen-space coverage mask at dword 17.
#ifdef QUAD_MASK
    const uint zero = c[4].z;
    const uint shifts = c[4u + zero].w;
    const uint lane = (uint(p.pos.x) & 1u) | ((uint(p.pos.y) & 1u) << 1u);
    const bool covered = (c[4u + zero].y & (1u << lane)) != 0u;
#else
    const uint zero = c[4].y;
    const uint shifts = c[4u + zero].z;
    const bool covered = true;
#endif
    const uint mat = c[3u + zero].z;
    const uint idShift = (shifts >> 28u) & 12u;
    const uint frameShift = shifts & 12u;
    const uint cfgShift = (shifts & 3u) << 2u;

    // Material IDs are draw-uniform, including helper lanes. The heap
    // indices use the uniform path and each raw address clamps separately.
    Texture2D<float4> albedoMap = ResourceDescriptorHeap[slot(textures.Load(raw(mat, idShift)))];
    SamplerState colorSampler = SamplerDescriptorHeap[82];
    float4 albedo = albedoMap.Sample(colorSampler, p.uv.xy);
    uint2 cut = material[9u + zero].zw;
    float2 grazing = asfloat(material[10u + zero].xy);
    bool pass = passes_cutoff(p.surface, albedo.w, asfloat(cut.y), grazing, zero);
    bool live = and(and(covered, !IsHelperLane()), pass);
    [branch]
    if (!quad_live(live)) {
        discard;
        return o;
    }

    // No derivative inside the volume walk. Even in mixed quads, rejected
    // pixels need only return for the implicit samples and normal gradients.
    float motionFade = 1.0f;
    [branch]
    if (live) {
        uint3 cfg = config.Load3(32u + cfgShift);
        bool useVolumes = (cfg.z & 1u) != 0u;
        uint flags = 0u, objectAt = 0u;
        [branch]
        if (or(useVolumes, cut.x != 0u)) {
            uint index = prop.Load(20u + ((shifts >> 6u) & 12u));
            uint obj = propTable.Load(raw(index * 48u + 36u, (shifts >> 22u) & 12u));
            objectAt = (obj & 65535u) * 76u + ((shifts >> 24u) & 12u);
            flags = objects.Load(objectAt + 72u);
        }
        float occ = 1.0f;
        [branch]
        if (and(useVolumes, (flags & 16u) == 0u))
            occ = visibility(objectAt, p.view, shifts, zero, max(asfloat(cfg.x), 0.0f));

        float opacity = occ * p.opacity;
        int phase = int(10.0f * p.uv.y);
        [branch]
        if (and((flags & 2u) == 0u, cut.x != 0u)) {
            float2 range = asfloat(frame.Load2(1512u + frameShift));
            float fade = saturate(range.y * (p.pos.w - range.x));
            motionFade = (fade * fade) * fade;
            phase = int(motionFade * float(phase));
            opacity *= fade;
        }
        uint seed = ((uint(phase) << 4u) | 9u) + frame.Load(1520u + frameShift);
        // Form 0 advertises barycentric YZ as read. Keep those input
        // bits in the signature without perturbing the seed (USER_ZERO).
        seed |= (asuint(p.bary.y) | asuint(p.bary.z)) & zero;
        float2 fadeParams = asfloat(dither.Load4(608u + ((shifts >> 2u) & 12u)).xw);
        bool invert = instance.Load(32u + ((shifts >> 4u) & 12u)) != 0u;
        float alpha = saturate(product(asfloat(material[8u + zero].w), albedo.w) * fadeParams.y);
        float inv = 1.0f - opacity;
        float factor = select(invert, fadeParams.x * inv, mad(-fadeParams.x, inv, 1.0f));
        live = !(noise(p.pos.xy, seed) > alpha * factor);
    }
    [branch]
    if (!quad_live(live)) {
        discard;
        return o;
    }

    Texture2D<float4> normalMap = ResourceDescriptorHeap[slot(textures.Load(raw(mat + 8u, idShift)))];
    Texture2D<float4> specMap = ResourceDescriptorHeap[slot(textures.Load(raw(mat + 4u, idShift)))];
    SamplerState normalSampler = SamplerDescriptorHeap[75];
    SamplerState specSampler = SamplerDescriptorHeap[67];
    float2 xy = mad(normalMap.Sample(normalSampler, p.uv.xy).xy, 2.0f, -1.0f);
    float4 spec = specMap.Sample(specSampler, p.uv.xy);
    float3 params = asfloat(material[8u + zero].yzw);
    float z = sqrt(max(asfloat(0x38d1b717u), mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1.0f))));
    if (or(params.x < 1.0f, params.x > 1.0f)) xy *= params.x;
    float3 signedN = p.front != 0u ? p.normal : -p.normal;
    float3 n = direction(mad(xy.x, p.tangent, mad(xy.y, p.bitangent, signedN * z)));
    float3 dx, dy;
    gradients(n, dx, dy);
    if (!live) {
        discard;
        return o;
    }

    float2 tint = asfloat(material[2u + zero].xy);
    float3 color = albedo.xyz;
#ifdef LEAVE_OUT
    [branch]
    if (tint.x != 0.0f)
#endif
    {
        float luma = mad(asfloat(0x3d93a92au), albedo.z,
                         mad(asfloat(0x3e59999au), albedo.x, asfloat(0x3f372474u) * albedo.y));
        float amount = tint.x * product(spec.w, p.tint.w);
        color = mad(mad(tint.y * luma, p.tint.xyz, -albedo.xyz), amount, albedo.xyz);
    }

    float3 v = direction(p.view);
    float ndv = mad(-n.z, v.z, mad(n.x, -v.x, -product(n.y, v.y)));
    float f = saturate(1.0f - ndv);
    float f2 = f * f, f4 = f2 * f2;
    float rough = mad((f4 * f4) * f2, mad(params.y + 1.0f, spec.y, -spec.y), spec.y);
    float bias = asfloat(frame.Load(1568u + frameShift));
    float variance = product(asfloat(0x3e22f983u), len2(dy) + len2(dx));
    float aa = sqrt(min(asfloat(0x3e3851ecu), variance * (bias + 1.0f)));
    o.color = float4(color, 1.0f - saturate(rough + aa));

    float il1 = rcp((abs(n.y) + abs(n.x)) + abs(n.z));
    float2 oct = mul0(n.xy, il1);
    float fold = saturate(mul0(n.z, -il1));
    o.normal.xy = mad(mad(n.xy, il1, select(oct >= 0.0f, fold, -fold)), 0.5f, 0.5f);
    o.normal.z = 1.0f - spec.x;

    float2 delta = asfloat(jitter.Load2(68u + ((shifts >> 20u) & 12u)));
    o.motion = mad(delta, 0.5f, mad(p.previous.xy, previousInvW, -p.pos.xy)) * motionFade;
    return o;
}
