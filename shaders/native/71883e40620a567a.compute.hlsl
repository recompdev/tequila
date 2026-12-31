// Temporal reflection resolve. Four groups cover a 16x16 tile from the input list.
// Group lanes are consecutive 2x2 quads. Only lane zero can append a tile.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 71883e40620a567a.compute.dxil shaders/native/71883e40620a567a.compute.hlsl
#ifndef LARP_PC_7188_TILE
#define LARP_PC_7188_TILE 1
#endif
#ifndef LARP_PC_7188_STAGING
#define LARP_PC_7188_STAGING 1
#endif
#ifndef LARP_PC_7188_RADIANCE
#define LARP_PC_7188_RADIANCE 1
#endif
#ifndef LARP_PC_7188_OCT_NORMAL
#define LARP_PC_7188_OCT_NORMAL 1
#endif
#ifndef LARP_PC_7188_HISTORY_DEPTH
#define LARP_PC_7188_HISTORY_DEPTH 1
#endif
#ifndef LARP_PC_7188_REPROJECTION
#define LARP_PC_7188_REPROJECTION 1
#endif

cbuffer UserData : register(b0) { uint4 ud[3]; };
cbuffer Resolve : register(b128, space1) { float4 cfg[49]; };
cbuffer PreviousView : register(b129, space1) { float4 prev[30]; };

ByteAddressBuffer exposure : register(t128, space1);
ByteAddressBuffer camera : register(t129, space1);
ByteAddressBuffer prevExposure : register(t130, space1);

Texture2D<float4> radiance : register(t0, space2);
Texture2D<float4> depth : register(t1, space2);
Texture2D<float4> sampleMap : register(t2, space2);
Texture2D<float4> prevDepth : register(t3, space2);
Texture2D<float4> prevNormal : register(t4, space2);
Texture2D<uint4> material : register(t5, space2);
Texture2D<float4> motion : register(t6, space2);
Texture2D<float4> meter : register(t7, space2);
Buffer<float4> tiles : register(t8, space2);
Texture2D<float4> hit : register(t9, space2);
Texture2D<uint4> prevMeta : register(t10, space2);
Texture2D<uint4> mask : register(t11, space2);
Texture2D<float4> prevColor : register(t12, space2);
Texture2D<float4> normal : register(t13, space2);

RWByteAddressBuffer tileCount : register(u0, space2);
RWBuffer<float4> nextTiles : register(u1, space2);
RWTexture2D<float4> outMeta : register(u2, space2);
RWTexture2D<float4> outColor : register(u3, space2);
RWTexture2D<float4> outPacked : register(u4, space2);

static const float4 screen = cfg[3];
static const float2 sampleSize = cfg[0].xy;
static const uint biases = ud[2].w;

// Preserve the legacy multiply's zero result, including 0 * infinity when
// the neighborhood has no samples or its luminance variance is zero.
float product(float a, float b)
{
    float p = a * b;
    return select((a == 0) | (b == 0), 0.0f, p);
}

float3 scale3(float3 v, float s)
{
    return float3(product(v.x, s), product(v.y, s), product(v.z, s));
}

bool hasColor(float3 c)
{
    return any(abs(c) > 0.0f);
}

float luma(float3 c)
{
    return mad(0.0721f, c.b, mad(0.2125f, c.r, 0.7154f * c.g));
}

float3 compress(float3 rgb, float gain, float tone)
{
    float3 c = scale3(rgb, gain);
    float inv = 1.0f / mad(luma(c), tone, 1.0f);
    // The sum and difference are formed before exposure in the source.
    float rb = product(inv, product(gain, rgb.b + rgb.r));
    float co = product(product(gain, (rgb.r - rgb.b) * 0.5f), inv);
    c = scale3(c, inv);
    // Flip the sign by bits to keep DXC from moving the quarter scale
    // ahead of the red channel's reciprocal multiply.
    return float3(mad(0.25f, rb, 0.5f * c.g), co,
                  mad(-0.25f, c.b, mad(c.g, 0.5f, 0.25f * asfloat(asuint(c.r) ^ 0x80000000u))));
}

uint packRGB9E5(float3 c)
{
    c = min(max(c, 0.0f), 65408.0f);
    float peak = max(max(max(0.0000152587890625f, c.r), c.g), c.b);
    uint bias = (asuint(peak) + 0x07804000u) & 0x7f800000u;
    uint3 m = asuint(asfloat(bias) + c);
    return ((bias << 4) + 0x10000000u) | (m.b << 18) | (m.g << 9) | (m.r & 511u);
}

// Correct the reciprocal before rounding the resolution ratio. A one-ulp
// error at a half-integer would move the entire group's sample footprint.
float widthReciprocal(float width)
{
    precise float r = 1.0f / width;
    uint w = asuint(width);
    uint u = asuint(r);
    if (((w >> 23) & 255u) - 1u <= 250u)
    {
        uint m = (w & 0x7fffffu) | 0x800000u;
        int err = asint(m * ((u & 0x7fffffu) | 0x800000u));
        precise float factor = (abs(r) * asfloat(w & 0x7f800000u)) * exp2(-23.0f);
        u -= (int)round(float(err) * factor);
        err = asint((m * ((u & 0x7fffffu) | 0x800000u)) << 1);
        u -= int(err > int(m));
        u += int(err < -int(m));
    }
    return asfloat(u);
}

// Up to 16x12 samples including the border. A 24-element pitch gives the
// eight columns of each of four adjacent rows distinct banks on Ada.
static const int pitch = 24;
groupshared float red[pitch * 12];
groupshared float green[pitch * 12];
groupshared float blue[pitch * 12];
groupshared uint coords[pitch * 12];
groupshared uint filterTile;

float3 stagedColor(int k)
{
    return float3(red[k], green[k], blue[k]);
}

void stageSample(uint i, int2 origin, uint stepSize, float gain, float tone)
{
    int2 p = int2(i & 15u, i >> 4);
    int index = p.x + pitch * p.y;
    int2 samplePos = int2(clamp(float2(origin + p), 0.0f, sampleSize.xy - 1.0f));
    uint code = asuint(sampleMap[samplePos].x);
    uint2 source = uint2(samplePos) * stepSize;
    float3 rgb = 0;
#if LARP_PC_7188_RADIANCE
    // Reconverge before reading radiance so a wave containing both kinds
    // of samples issues one texture instruction. Empty sky still reads none.
    bool fetch = true;
    if (code == 0xffffffffu)
        fetch = abs(depth[source].x) > 0.0f;
    else
        source += uint2(code >> 24, code >> 25) & 1u;
    if (fetch)
        rgb = radiance[source].rgb;
#else
    if (code == 0xffffffffu)
    {
        if (abs(depth[source].x) > 0.0f)
            rgb = radiance[source].rgb;
    }
    else
    {
        source += uint2(code >> 24, code >> 25) & 1u;
        rgb = radiance[source].rgb;
    }
#endif
    uint2 h = f32tof16(float2(source));
    float3 c = compress(rgb, gain, tone);
    // Unsigned source coordinates leave the half-y sign bit clear.
    // Mark empty samples once so only populated taps need the three planes.
    coords[index] = h.x | (h.y << 16) | (hasColor(c) ? 0u : 0x80000000u);
    red[index] = c.x;
    green[index] = c.y;
    blue[index] = c.z;
}

void moments(int center, uint2 pixel, out float3 mean, out float3 sigma, out bool populated)
{
    float2 pos = f16tof32(f32tof16(float2(pixel)));
    float3 sum = 0, squares = 0;
    uint weight = 0;
    // Match the column-major accumulation and round only the running
    // weight to half. Each contribution uses the full fp32 reciprocal.
    [loop]
    for (int x = -2; x <= 2; ++x)
    {
        // Issue the five independent shared reads before testing the first tap.
        uint column[5];
        [unroll]
        for (int j = 0; j < 5; ++j)
            column[j] = coords[center + x + (j - 2) * pitch];

        [unroll]
        for (int y = -2; y <= 2; ++y)
        {
            int k = center + x + y * pitch;
            uint xy = column[y + 2];
            if ((xy & 0x80000000u) == 0u)
            {
                float3 c = stagedColor(k);
                float2 d = f16tof32(uint2(xy, xy >> 16)) - pos;
                float w = 1.0f / mad(mad(d.x, d.x, d.y * d.y), 5.0f, 1.0f);
                sum = mad(w, c, sum);
                squares = mad(c * c, w, squares);
                weight = f32tof16(w + f16tof32(weight));
            }
        }
    }
    float total = f16tof32(weight);
    populated = total > 0;
    float inv = 1.0f / total;
    mean = scale3(sum, inv);
    sigma = sqrt(abs(mad(inv, squares, -(mean * mean))));
}

bool selectedSample(uint2 pixel)
{
    uint2 q = pixel & ~1u;
    uint a = q.y * 1664525u + 1013904223u;
    uint b = (a + q.x) * 1664525u + 1013904223u;
    uint c = b * 1664525u + a;
    c ^= c >> 16;
    uint d = c * 1664525u + (b ^ (b >> 16));
    uint e = d * 1664525u + c;
    uint2 seed = uint2(d ^ (d >> 16), e ^ (e >> 16)) + asuint(cfg[32].xy);
    return all(pixel == (q | (seed & 1u))) | (screen.x == sampleSize.x);
}

float lengthSquared(float3 v)
{
    return mad(v.z, v.z, mad(v.y, v.y, v.x * v.x));
}

float dotYXZ(float3 a, float3 b)
{
    return mad(a.z, b.z, mad(a.x, b.x, product(a.y, b.y)));
}

float3 decodeNormal(float3 packed, out float signedZ)
{
    uint3 bytes = uint3(255.0f * packed);
    uint bits = bytes.x | (bytes.y << 8) | (bytes.z << 16);
    float2 n = mad(0.000488400517f, float2(uint2(bits, bits >> 12) & 4095u), -1.0f);
    float z = (1.0f - abs(n.x)) - abs(n.y);
    float fold = saturate(-z);
    n += select(n >= 0.0f, -fold.xx, fold.xx);
    float inv = rsqrt(lengthSquared(float3(n.yx, z)));
#if LARP_PC_7188_OCT_NORMAL
    // The two 12-bit fields decode to a folded octahedron. Its L1
    // norm is one (up to rounding), so inv is finite and strictly
    // positive. A zero component already multiplies to zero.
    float3 unit = float3(n, z) * inv;
    signedZ = mad(inv, z, select(unit.z >= 0.0f, 1.0f, -1.0f));
    return unit;
#else
    float nz = product(z, inv);
    signedZ = mad(inv, z, select(nz >= 0.0f, 1.0f, -1.0f));
    return float3(product(n.x, inv), product(n.y, inv), nz);
#endif
}

float3 reflectedRay(float3 ray, float3 n)
{
    float inv = rsqrt(lengthSquared(ray.yxz));
    float twice = 2.0f * dotYXZ(scale3(ray, inv), n);
    return mad(inv, ray, -scale3(n, twice));
}

float invDistance(float3 delta)
{
    return 1.0f / max(0.0002f, sqrt(lengthSquared(delta)));
}

float curvature(float3 n, float3 pos)
{
    float sx = invDistance(pos - QuadReadAcrossX(pos));
    float sy = invDistance(pos - QuadReadAcrossY(pos));
    float sd = invDistance(pos - QuadReadAcrossDiagonal(pos));
    float dx = sqrt(lengthSquared(n - QuadReadAcrossX(n)));
    float dy = sqrt(lengthSquared(n - QuadReadAcrossY(n)));
    float dd = sqrt(lengthSquared(n - QuadReadAcrossDiagonal(n)));
    float sum = mad(dy, sy, select(sx == 0.0f, 0.0f, dx * sx));
    return mad(dd, sd, sum) * 0.333333343f;
}

// Transform the reflected hit to the tangent frame, apply the curvature
// correction along the normal, and undo the reflected surface motion.
float3 virtualPoint(float3 pos, float3 n, float signedZ, float3 offset,
                    float3 velocity, float bend)
{
    float s = select(n.z >= 0.0f, 1.0f, -1.0f);
    float inv = 1.0f / signedZ;
    float a = product(n.y, inv);
    float xy = product(a, n.x);
    float3 t = float3(mad(product(n.x, inv), n.x * s, -1.0f), xy * s, n.x * s);
    float3 b = float3(xy, product(a, n.y) - s, n.y);
    float3 local;
    local.x = mad(t.z, offset.z, mad(t.y, offset.y, product(offset.x, t.x)));
    local.y = mad(n.y, offset.z, mad(b.y, offset.y, product(offset.x, b.x)));
    local.z = mad(n.z, offset.z, mad(n.y, offset.y, product(offset.x, n.x)));
    local = scale3(local, 1.0f / mad(bend + bend, local.z, 1.0f));
    float3 adjusted = mad(-local.z, n, mad(local.y, b, scale3(t, local.x)));
    float3 reflectedVelocity = mad(n, -2.0f * dotYXZ(velocity, n), velocity);
    return (adjusted + pos) - reflectedVelocity;
}

int2 previousPixel(float2 uv)
{
    return int2(round(mad(uv, screen.xy, -0.5f)));
}

int2 project(float3 p)
{
    float3 clip = scale3(prev[26].xyw, p.x);
    clip = mad(prev[27].xyw, p.y, clip);
    clip = mad(prev[28].xyw, p.z, clip) + prev[29].xyw;
    float inv = 1.0f / clip.z;
    float2 ndc = float2(product(clip.x, inv), product(clip.y, inv));
    return previousPixel(mad(ndc, float2(0.5f, -0.5f), 0.5f));
}

bool inBounds(int2 p)
{
    return all(p >= 0) & all(float2(p) < screen.xy);
}

float previousRay(float3 row, float2 ndc)
{
    return mad(row.x, ndc.x, mad(row.y, ndc.y, row.z));
}

float reprojectionError(int2 p, float3 target, out float signedDepth)
{
    float unused;
    float3 packed = prevNormal[p].xyz;
    signedDepth = prevDepth[p].x;
    float z = abs(signedDepth);
    float3 n = decodeNormal(packed, unused);
    float2 ndc = mad((float2(p) + 0.5f) * float2(2, -2), screen.zw, float2(-1, 1));
    float3 ray = float3(previousRay(cfg[27].xyz, ndc), previousRay(cfg[28].xyz, ndc),
                        previousRay(cfg[29].xyz, ndc));
    float3 d = mad(-ray, z, target);
    float along = dotYXZ(reflectedRay(ray, n), d);
    float d2 = lengthSquared(d.yxz);
    return abs(mad(-sqrt(d2), along, d2));
}

// A negative y records an alternate projection. Row zero deliberately
// still gets the normal and roughness test.
void alternate(int2 p, float3 target, inout int2 best, inout float error, inout float signedDepth)
{
#if LARP_PC_7188_REPROJECTION
    // A tie cannot replace the incumbent (strict <). Recover its actual
    // pixel from the alternate marker. The (-1,-1) sentinel is not (1,1).
    if (and(inBounds(p), any(p != int2(best.x, abs(best.y)))))
#else
    if (inBounds(p))
#endif
    {
        float candidateDepth;
        float e = reprojectionError(p, target, candidateDepth);
        signedDepth = select(e < error, candidateDepth, signedDepth);
        best = select(e < error, int2(p.x, -p.y), best);
        error = min(e, error);
    }
}

float confidence(int2 p, float3 n, float rough, float distance, float error)
{
    float4 surface = prevNormal[p];
    float unused;
    float3 prevN = decodeNormal(surface.rgb, unused);
    float similarity = saturate((dotYXZ(n, prevN) - 0.99f) * 100.000099f);
    float match = saturate((abs(rough - surface.a) - 0.02f) * -50.0f) * similarity;
    if ((distance < 10000.0f) | (distance > 10000.0f))
    {
        float f = saturate(((error - 0.05f) + saturate(5.0f * rough)) * 1.05263162f);
        match = mad(f, 1.0f - match, match);
    }
    return f16tof32(f32tof16(match));
}

float3 median3(float3 x, float3 a, float3 b)
{
    return max(min(x, a), min(max(x, a), b));
}

struct ResolveResult
{
    float3 color;
    float variability;
    uint frames;
};

ResolveResult resolvePixel(uint2 pixel, float2 uv, int2 low, int center,
                           bool fullQuad, float tone, uint surfaceClass, float4 surface)
{
    float3 mean, sigma;
    bool populated;
    moments(center, pixel, mean, sigma, populated);
    float3 current = selectedSample(pixel) ? stagedColor(center) : 0.0f;
    bool present = hasColor(current);
    if (!present && populated)
        current = mean;

    uint bias = biases & 12u;
    float4 c0 = asfloat(camera.Load4(bias + 8u));
    float4 c1 = asfloat(camera.Load4(bias + 24u));
    float3 c2 = asfloat(camera.Load3(bias + 40u));
    float4 sampleHit = hit[low];
    precise float z = product(c0.x, 1.0f / ((c0.y + 1.0f) - depth[pixel].x));
    float2 ndc = mad(float2(uv.x, 1.0f - uv.y), 2.0f, -1.0f);
    float3 ray = float3(previousRay(float3(c0.zw, c1.x), ndc),
                        previousRay(c1.yzw, ndc), previousRay(c2, ndc));
    float3 pos = scale3(ray, z);
    float signedZ;
    float3 n = decodeNormal(surface.rgb, signedZ);
    float bend = 0;
    if (fullQuad)
        bend = curvature(n, pos);

    float distance = abs(sampleHit.x);
    float3 velocity = sampleHit.yzw;
    float3 direction = reflectedRay(ray, n);
    float3 target = mad(direction, distance, cfg[30].xyz + (pos - velocity));
    float3 virtualPos = virtualPoint(pos, n, signedZ, scale3(direction, distance), velocity, bend);
    int2 best = project(virtualPos);
    float error = asfloat(0x7f7fffffu);
    // Carry the signed depth of the winning candidate through both
    // strict comparisons. The history test needs its original sign.
    float signedDepth = 0;
    if (inBounds(best))
        error = reprojectionError(best, target, signedDepth);
    else
        best = -1;

    float2 motionScale = asfloat(camera.Load2(bias + 76u));
    alternate(previousPixel(mad(motionScale, motion[pixel].xy, uv)), target, best, error, signedDepth);
    alternate(project(scale3(ray, distance + z)), target, best, error, signedDepth);

    ResolveResult result;
    result.color = mean;
    result.variability = product(tone, sigma.x);
    result.frames = 1;
    int2 p = abs(best);
    float3 history = prevColor[p].rgb;
    if (best.x != -1 && hasColor(history) && asuint(cfg[39].y) != 0u)
    {
#if !LARP_PC_7188_HISTORY_DEPTH
        signedDepth = prevDepth[p].x;
#endif
        uint meta = prevMeta[p].x;
        float dz = dotYXZ(prev[10].xyz, velocity);
        float adjusted = cfg[48].y + ((-z - dz) + abs(signedDepth));
        float difference = min(abs(abs(signedDepth) - z), abs(adjusted));
        if ((difference < 0.15f * max(1e-5f, z)) && (((meta >> 13) & 7u) == surfaceClass))
        {
            float gain = asfloat(prevExposure.Load((biases >> 2) & 12u));
            history = compress(history, gain, tone);
            float trust = 1.0f;
            if (best.y >= 0)
                trust = confidence(p, n, surface.w, distance, error);

            int cap = min(asint(cfg[8].x), 31);
            int frames = (meta >> 10) & 7u;
            if (frames == 0 || signedDepth < 0)
                frames = cap;
            int next = min(cap, frames + 1);
            int count = min(cap, asint(1u << ((next - 1) & 31)));
            float old = select(signedDepth < 0, 0.0f, float(meta & 127u) * 0.00787401572f);
            float variability = mad(0.9f, old - result.variability, result.variability);

            float inner = mad(trust, 1.0f, 1.0f);
#if LARP_PC_7188_TILE
            // Trust is in [0, 1]. Scaling the rounded sum by two is
            // exact, so mad(trust, 2, 2) - inner is just inner.
            float width = inner;
#else
            float width = mad(trust, 2.0f, 2.0f) - inner;
#endif
            float excess = mad(-inner, sigma.x, abs(history.x - mean.x));
            float accept = saturate(product(-excess, 1.0f / product(width, sigma.x)) + 1.0f);
            float fraction = select(present, 1.0f - 1.0f / float(count), 0.98f);
            float blend = select(accept == 0.0f, 0.0f, accept * fraction);

            if (asuint(cfg[10].x) != 0u)
            {
                float2 delta = mad(float2(p) + 0.5f, screen.zw, -uv);
                float dist = sqrt(mad(delta.x, delta.x, delta.y * delta.y));
                float radius = mad(cfg[8].w - cfg[8].z, saturate(variability + variability), cfg[8].z);
                float3 limited = median3(history, mad(-radius, sigma, mean), mad(radius, sigma, mean));
                float motionWeight = -50.0f * dist;
                float restore = saturate(motionWeight + 1.0f) * accept;
                history = mad(history - limited, restore, limited);
            }
            result.color = mad(history - current, max(0.25f, blend), current);
            result.variability = variability;
            result.frames = uint(next);
            return result;
        }
    }

    result.variability = max(cfg[25].y, max(max(result.variability, 0.4f), cfg[40].y));
    return result;
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint groupIndex = group.x + ud[2].z;
    uint tileData = asuint(tiles[min(groupIndex >> 2, 0x7ffffffu)].x);
    float meterValue = meter[int2(0, 0)].x;
    float2 gains = asfloat(exposure.Load2((biases & 3u) << 2));
    uint tile = WaveReadLaneFirst(tileData);
    uint2 pixel = uint2(tile & 65535u, tile >> 16);
    pixel += uint2((groupIndex << 3) & 8u, (groupIndex << 2) & 8u);
    pixel += uint2(((lane >> 1) & 6u) | (lane & 1u), ((lane >> 3) & 6u) | ((lane >> 1) & 1u));

#if LARP_PC_7188_TILE
    // Overlap the independent mask fetch with staging. All lanes
    // still participate in both barriers and the quad vote.
    uint flags = mask[pixel].y;
#endif
    if (lane == 0)
        filterTile = 0;
    uint stepSize = uint(round(product(screen.x, widthReciprocal(sampleSize.x))));
    int2 origin = int2((pixel & ~7u) / stepSize) - 2;
    float tone = WaveReadLaneFirst(product(cfg[9].x, meterValue));
#if LARP_PC_7188_STAGING
    // Project the last pixel with exactly the same two multiplies as low.
    // For aligned groups, both axes are monotone and the origin is common.
    // The inclusive last tap is low + 2. Keep the original 16x12 layout
    // for unaligned tiles and for any footprint larger than 12x12.
    precise float2 lastUV = (float2(pixel | 7u) + 0.5f) * screen.zw;
    precise float2 lastLow = lastUV * sampleSize;
    int2 end = int2(lastLow) - origin + 3;
    bool aligned = (tile & 0x00070007u) == 0;
    bool small = and(aligned, all(end <= 8));
    bool medium = and(aligned, all(end <= 12));
    uint count = small ? 64u : (medium ? 144u : 192u);
    [loop]
    for (uint i = lane; i < count; i += 64u)
    {
#if LARP_PC_7188_TILE
        // With pitch 24, each 8x4 stripe writes 32 distinct banks.
        // Fill the left 8 columns first, then the right 4 at full size.
        // Keep the 16x12 fallback in its original lane order.
        uint index = (i & 7u) + 16u * (i >> 3);
        if (i >= 96u)
            index = 8u + (i & 3u) + 16u * ((i - 96u) >> 2);
        stageSample(medium ? index : i, origin, stepSize, gains.x, tone);
#else
        // Map the compact row-major index back to stageSample's pitch 16.
        uint gap = small ? (i & ~7u) : (medium ? 4u * (i / 12u) : 0u);
        stageSample(i + gap, origin, stepSize, gains.x, tone);
#endif
    }
#else
    [loop]
    for (uint i = lane; i < 192u; i += 64u)
        stageSample(i, origin, stepSize, gains.x, tone);
#endif
    GroupMemoryBarrierWithGroupSync();

#if !LARP_PC_7188_TILE
    uint flags = mask[pixel].y;
#endif
    bool eligible = (flags != 0u) & ((flags & 4u) == 0u);
    bool valid = eligible & all(int2(pixel) < int2(screen.xy));
    uint active = uint(valid);
    bool fullQuad = (QuadReadAcrossX(active) & QuadReadAcrossY(active) & QuadReadAcrossDiagonal(active)) != 0u;
    bool enqueue = false;
    // The leader participates even when masked, including the filter vote
    // for a zero mask. An empty mask suppresses both texture stores.
    if (valid || lane == 0)
    {
        precise float2 uv = (float2(pixel) + 0.5f) * screen.zw;
        int2 low = int2(product(sampleSize.x, uv.x), product(sampleSize.y, uv.y));
        int2 local = low - origin;
        float4 surface = normal[pixel];
        uint surfaceClass = material[pixel].y & 7u;
        ResolveResult r = resolvePixel(pixel, uv, low, local.x + pitch * local.y,
                                       fullQuad, tone, surfaceClass, surface);
        if (eligible)
        {
            float3 c = r.color;
            float3 rgb = float3((c.x + c.y) - c.z, c.z + c.x, (c.x - c.y) - c.z);
            float inv = 1.0f / mad(-luma(rgb), tone, 1.0f);
            rgb = scale3(scale3(rgb, inv), gains.y);
            if (asuint(cfg[42].x) != 0u)
                outPacked[pixel] = asfloat(packRGB9E5(rgb)).xxxx;
            else
                outColor[pixel] = float4(rgb, 0);
            uint meta = (surfaceClass << 13) | (min(7u, r.frames) << 10)
                      | uint(127.0f * saturate(r.variability));
            outMeta[pixel] = asfloat(meta).xxxx;
        }
        float ramp = saturate((surface.w - 0.01f) * 200.0f);
        enqueue = ((flags & 4u) == 0u) & (cfg[40].y < select(ramp == 0, 0.0f, ramp * r.variability));
    }

    // One flag per group, one counter increment per emitted tile.
    bool vote = WaveActiveAnyTrue(enqueue);
    if (vote && WaveIsFirstLane())
        InterlockedOr(filterTile, 1u);
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0 && (filterTile != 0u || asuint(cfg[40].z) == 0u))
    {
        uint slot;
        tileCount.InterlockedAdd((biases >> 28) & 12u, 1u, slot);
        uint index = uint(0.125f * screen.x) * (pixel.y >> 3) + (pixel.x >> 3);
        nextTiles[min(slot, 0x7ffffffu)] = asfloat((filterTile << 24) | index).xxxx;
    }
}
