// CS_TAA2_Resolve. Keep the 8x8 tile, single sync and Wave32 flicker votes.
// BINDS: 9772f888c069e84f
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -enable-16bit-types -Fo df11dcd012cd7382.compute.dxil shaders/native/df11dcd012cd7382.compute.hlsl

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
cbuffer Resolve : register(b128, space1) { float4 params[12]; };
cbuffer Camera : register(b129, space1) { float4 transform[30]; };

ByteAddressBuffer exposure : register(t128, space1);
ByteAddressBuffer cameraRay : register(t129, space1);
ByteAddressBuffer historyExposure : register(t130, space1);

Texture2D<float4> depthTex       : register(t0, space2);
Texture2D<float4> colourTex      : register(t1, space2);
Texture2D<float4> currentMask2   : register(t2, space2);
Texture2D<float4> currentMask4   : register(t3, space2);
Texture2D<float4> historyTex     : register(t4, space2);
Texture2D<uint4>  maskFlags      : register(t5, space2);
Texture2D<float4> motionTex      : register(t6, space2);
Texture2D<uint4>  materialFlags  : register(t7, space2);
Texture2D<uint4>  packedMask4    : register(t8, space2);
Texture2D<float4> flickerHistory : register(t9, space2);
Texture2D<float4> reactiveTex    : register(t10, space2);
Texture2D<uint4>  packedMask2    : register(t11, space2);
Texture2D<float4> toneTex        : register(t12, space2);
Texture2D<float4> edgeTex        : register(t13, space2);
Texture2D<float4> confidenceTex  : register(t14, space2);

RWTexture2D<float4> mask4Out   : register(u0, space2);
RWTexture2D<float4> mask2Out   : register(u1, space2);
RWTexture2D<float4> historyOut : register(u2, space2);
RWTexture2D<float4> flickerOut : register(u3, space2);
RWTexture2D<float4> packedOut  : register(u4, space2);
RWTexture2D<float4> colourOut  : register(u5, space2);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

// An 8x4 wave reads (x + dx, y + dy) at every tap. A 12-word column
// stride visits eight distinct multiples of four modulo 32. The four
// rows fill all 32 banks, even at the halo. Keep RGBA in separate planes
// so each scalar load has this layout. All six planes occupy 2880 bytes.
static const uint PITCH = 12u;
static const uint PLANE = 10u * PITCH;
groupshared float tileDepth[PLANE];
groupshared float tileColour[4u * PLANE];
groupshared float tileLight[PLANE];

static const float LIMIT = asfloat(0x7f7fffffu);
static const float NINTH = asfloat(0x3de38e39u);
static const float2 REFERENCE_SIZE = float2(2560.0f, 1440.0f);

static float4 sourceSize;
static float4 outputSize;
static uint biases;

uint srv_bias(uint i)
{
    return ((biases >> (2u * i)) & 3u) << 2u;
}

// v_mul_legacy with a reciprocal. Guards 0 * infinity explicitly.
float legacy(float x, float inv)
{
    precise float product = x * inv;
    return x == 0.0f ? 0.0f : product;
}

// v_med3_f32, preserving original ordering for NaNs and crossed bounds.
float3 median3(float3 a, float3 b, float3 c)
{
    return max(min(a, b), min(max(a, b), c));
}

float magnitude(float2 v)
{
    return sqrt(mad(v.x, v.x, v.y * v.y));
}

float lab_curve(float normalized)
{
    float exponent = asfloat(0x3eaaaaabu) * log2(abs(normalized));
    return select(normalized > asfloat(0x3c1118c2u), exp2(exponent),
                  mad(asfloat(0x40f92f1bu), normalized, asfloat(0x3e0d3dcbu)));
}

// Exact half-angle reduction of the console CIE LCH H-K lightness:
// (deg - 90) / 720 * 2*pi == (ang - pi/2) / 2, so
// C * |sin((ang - pi/2) / 2)| == sqrt(0.5 * C * (C - b)).
// Xn (1.0521885), Zn (0.9184423), and 1/500 are pre-folded into the matrix
// and H-K weights so all three Lab curves share slope 7.787 (0x40f92f1b).
float compute_lch_luma(float3 rgb, float tone)
{
    float3 c = rgb * tone;
    float Xn = mad(asfloat(0x3e426928u), c.b, mad(asfloat(0x3ec0a233u), c.g, asfloat(0x3ede32dfu) * c.r));
    float Y  = mad(asfloat(0x3d93d07du), c.b, mad(asfloat(0x3f371437u), c.g, asfloat(0x3e59c6edu) * c.r));
    float Zn = mad(asfloat(0x3f5f6fcau), c.b, mad(asfloat(0x3de03252u), c.g, asfloat(0x3c917748u) * c.r));
    float fX = lab_curve(Xn);
    float fY = lab_curve(Y);
    float fZ = lab_curve(Zn);
    float a = fX - fY;
    float b = 0.4f * (fY - fZ);
    float C = sqrt(mad(b, b, a * a));
    float hs = sqrt(max(0.0f, C * (C - b)));
    float hkScale = max(0.0f, 1.0f - fY);
    return mad(hkScale, mad(C, asfloat(0x3f9dc290u), hs * asfloat(0x3f983cbdu)), mad(fY, 1.16f, -0.16f));
}

float3 rgb_to_ycocg(float3 c)
{
    float qRB = 0.25f * (c.r + c.b);
    float halfG = 0.5f * c.g;
    return float3(halfG + qRB, 0.5f * (c.r - c.b), halfG - qRB);
}

float preload(uint tid, uint2 lane, int2 origin, float gain, float tone, bool useLight)
{
    // Retain centre depth in a register. Only threads 0..35 loop back.
    float centre = 0.0f;
    uint2 xy = lane + 1u;
    bool halo = false;
    [loop]
    do
    {
        int3 p = int3(origin - 1 + int2(xy), 0);
        uint slot = PITCH * xy.x + xy.y;
        float depth = depthTex.Load(p).x;
        float4 c = max(0.0f, gain * colourTex.Load(p));
        float3 yc = rgb_to_ycocg(c.rgb);
        float invTone = 1.0f / mad(yc.x, tone, 1.0f);
        tileDepth[slot] = depth;
        float3 mapped = yc * invTone;
        tileColour[slot + 0u * PLANE] = mapped.x;
        tileColour[slot + 1u * PLANE] = mapped.y;
        tileColour[slot + 2u * PLANE] = mapped.z;
        tileColour[slot + 3u * PLANE] = c.a;
        [branch]
        if (useLight)
            tileLight[slot] = compute_lch_luma(c.rgb, tone);

        if (halo) break;
        centre = depth;
        halo = true;
        // Threads 0..15 cover top and bottom rows; 16..35 cover side columns.
        xy = select(tid < 16u, uint2(lane.x + 1u, lane.y * 9u),
                    uint2((tid & 1u) * 9u, (tid - 16u) >> 1u));
    } while (tid < 36u);
    return centre;
}

uint neighbour(uint i)
{
    return PITCH * (i / 3u) + (i % 3u);
}

int2 dilate(uint start, int2 src, float centre, out float best)
{
    // Strict greater keeps the first sample on ties (x outer, y inner).
    best = -LIMIT;
    uint winner = 12u;
    [unroll]
    for (uint x = 0u; x < 3u; ++x)
    {
        [unroll]
        for (uint y = 0u; y < 3u; ++y)
        {
            float d = (x == 1u && y == 1u) ? centre : tileDepth[start + PITCH * x + y];
            winner = select(d > best, 4u * x + y, winner);
            best = max(d, best);
        }
    }
    int2 p = src + int2(winner >> 2u, winner & 3u) - 1;
    int2 end = int2(sourceSize.xy - 1.0f);
    return select(winner == 12u, int2(0, 0), clamp(p, min(int2(0, 0), end), max(int2(0, 0), end)));
}

float2 motion(int2 p)
{
    float2 v = motionTex.Load(int3(p, 0)).xy;
    return ((abs(v.x) > 0.01f) | (abs(v.y) > 0.01f)) ? v : float2(0.0f, 0.0f);
}

float4 read_colour(uint base, uint tap)
{
    uint i = base + tap;
    return float4(tileColour[i], tileColour[i + PLANE],
                  tileColour[i + 2u * PLANE], tileColour[i + 3u * PLANE]);
}

float4 neighbourhood(uint start, float w0, out float3 mean, out float3 sigma)
{
    float4 first = read_colour(start, 0u);
    float3 low = min(LIMIT, first.xyz);
    float3 high = max(-LIMIT, first.xyz);
    float3 sum = first.xyz;
    float3 square = sum * sum;

    // Consume one coefficient row at a time. The second row need not
    // stay live through the first four taps.
    float total = w0;
    float4 filtered = w0 * first;
    [unroll]
    for (uint row = 7u; row < 9u; ++row)
    {
        float4 weights = params[row];
        total += weights.x + weights.y + weights.z + weights.w;
        [unroll]
        for (uint j = 0u; j < 4u; ++j)
        {
            uint offset = row == 7u ? neighbour(1u + j) : neighbour(5u + j);
            float4 c = read_colour(start, offset);
            low = min(low, c.xyz);
            high = max(high, c.xyz);
            sum += c.xyz;
            square = mad(c.xyz, c.xyz, square);
            filtered = mad(weights[j], c, filtered);
        }
    }
    mean = NINTH * sum;
    sigma = sqrt(abs(mad(NINTH, square, -(mean * mean))));
    filtered *= 1.0f / max(1.0f, total);
    return float4(median3(filtered.xyz, low, high), filtered.a);
}

// Five bilinear Catmull-Rom taps with simplified exact weights:
// w12 = 1 - 0.5*t, norm = 1 - (0.5*t.x)*(0.5*t.y), offset = w2 / w12.
// Batch-inverts w12.x, w12.y, and norm via one reciprocal and reuses outputSize.zw.
float4 history_raw(float2 uv, out float invNorm)
{
    float2 p = mad(outputSize.xy, uv, -0.5f);
    float2 base = floor(p);
    float2 f = p - base;
    float2 oneMinusF = 1.0f - f;
    float2 halfT = -0.5f * f * oneMinusF;
    float2 w12 = 1.0f - halfT;
    float wc = w12.x * w12.y;
    float norm = mad(-halfT.x, halfT.y, 1.0f);
    float invAll = 1.0f / (wc * norm);
    invNorm = invAll * wc;
    float2 inv = outputSize.zw;
    float2 invW12 = float2(w12.y, w12.x) * ((invAll * norm) * inv);
    float2 bInv = (base + 0.5f) * inv;
    float2 mid = mad(f * mad(f, mad(-1.5f, f, 2.0f), 0.5f), invW12, bInv);
    float2 lo = bInv - inv;
    float2 hi = mad(2.0f, inv, bInv);
    float hx = halfT.x * w12.y;
    float hy = halfT.y * w12.x;

    // Stagger the five reads so each reduction has later taps in flight.
    float4 top = historyTex.SampleLevel(s0, float2(mid.x, lo.y), 0);
    float4 left = historyTex.SampleLevel(s0, float2(lo.x, mid.y), 0);
    float4 centre = historyTex.SampleLevel(s0, mid, 0);
    float4 c = top * (oneMinusF.y * hy);
    c = mad(left, oneMinusF.x * hx, c);
    float4 right = historyTex.SampleLevel(s0, float2(hi.x, mid.y), 0);
    float4 bottom = historyTex.SampleLevel(s0, float2(mid.x, hi.y), 0);
    c = mad(centre, wc, c);
    c = mad(right, f.x * hx, c);
    c = mad(bottom, f.y * hy, c);
    return max(0.0f, c);
}

float2 project(float3 v, uint row)
{
    float3 clip = transform[row].xyw * v.x;
    clip = mad(transform[row + 1u].xyw, v.y, clip);
    clip = mad(transform[row + 2u].xyw, v.z, clip);
    clip = transform[row + 3u].xyw + clip;
    float invZ = 1.0f / clip.z;
    return float2(legacy(clip.x, invZ), legacy(clip.y, invZ));
}

float reprojection(float2 uv, float2 prev, float depth, float3 camOff,
                   out float linearDepth, out float2 deltaUV)
{
    uint offset = srv_bias(1u);
    float4 a = asfloat(cameraRay.Load4(offset + 8u));
    float4 b = asfloat(cameraRay.Load4(offset + 24u));
    linearDepth = legacy(a.x, 1.0f / ((a.y + 1.0f) - depth));
    float2 ndc = mad(uv, float2(2.0f, -2.0f), float2(-1.0f, 1.0f));
    float3 ray;
    ray.x = mad(a.z, ndc.x, mad(a.w, ndc.y, b.x));
    ray.y = mad(b.y, ndc.x, mad(b.z, ndc.y, b.w));
    float3 c = asfloat(cameraRay.Load3(offset + 40u));
    ray.z = mad(c.x, ndc.x, mad(c.y, ndc.y, c.z));
    float3 world = ray * linearDepth;
    float2 old = project(world, 26u);
    float reproj = max(1.0e-6f, magnitude(REFERENCE_SIZE * (prev - mad(old, float2(0.5f, -0.5f), 0.5f))));
    float2 here = project(world + camOff, 22u);
    deltaUV = mad(float2(-0.5f, 0.5f), here, uv - 0.5f);
    return reproj;
}

float clip_width(uint flags, float edge, float3 reactive, bool active, float speed,
                 float reproj, float2 deltaUV, float linearDepth, float tpX, uint mpW)
{
    float invDiv = (flags & 23u) == 16u ? 10.0f : 0.2f;
    float amount = saturate(max(reproj * invDiv, magnitude(float2(128.0f, 72.0f) * deltaUV)));
    float start = select(active, 1.0f, (mpW & 4u) ? 2.5f : 2.0f);
    float width = mad(amount, (active ? 0.5f : 1.0f) - start, start);

    width = mad(edge, 0.5f - width, width);
    width = mad(min(tpX, width) - width, reactive.y, width);
    width = mad(0.25f - width, saturate(magnitude(sourceSize.xy * deltaUV)) * float(active), width);
    float fade = saturate(mad(asfloat(0xbd888889u), linearDepth, 1.0f));
    return mad(saturate(0.01f * speed) * (0.25f - width), fade, width);
}

float flicker_edge(uint start, out float edge)
{
    float samples[9];
    float first = tileLight[start];
    samples[0] = first;
    float low = min(LIMIT, first), high = max(-LIMIT, first);
    float sum = first, square = first * first;
    [unroll]
    for (uint i = 1u; i < 9u; ++i)
    {
        float l = tileLight[start + neighbour(i)];
        samples[i] = l;
        low = min(low, l);
        high = max(high, l);
        sum += l;
        square = mad(l, l, square);
    }

    // Compare |s - c| > 0.75 * (high - low) directly to avoid 1 / (high - low)
    // and 8 multiplies; zero-range and NaN results match identically.
    float thresh = 0.75f * (high - low);
    // Each possible 2x2 square includes the centre. Build its other
    // three votes directly, retaining unordered comparisons as matches.
    bool matches[9];
    [unroll]
    for (uint i = 0u; i < 9u; ++i)
        matches[i] = !(abs(samples[i] - samples[4]) > thresh);
    bool anyNear = matches[0] | matches[1] | matches[2] | matches[3] | matches[5] | matches[6] | matches[7] | matches[8];
    bool squareLeft  = matches[1] & ((matches[0] & matches[3]) | (matches[2] & matches[5]));
    bool squareRight = matches[7] & ((matches[6] & matches[3]) | (matches[8] & matches[5]));
    bool isEdge = anyNear & !(squareLeft | squareRight);
    edge = float(isEdge);
    return isEdge ? saturate(sqrt(abs(mad(-NINTH, sum * sum, square)))) : 0.0f;
}

float3 flicker_samples(uint start, float2 centreUV, float centreDepth, float centreSpeed,
                       float3 reactive, bool active, float edge, float4 camOff)
{
    bool movingSky = (centreDepth == 0.0f) & any(abs(camOff) > 0.0f);
    bool rejectAll = movingSky | (reactive.x > 0.0f) | (edge > 0.0f)
                   | (centreSpeed >= 1.0f) | (reactive.y >= 0.1f);
    if (rejectAll)
        return float3(0.0f, 0.0f, 0.0f);

    float previous = flickerHistory.SampleLevel(s0, centreUV, 0).x;
    // Active pixels use only the previous sample. Neither the edge
    // vote nor the nine lightness reads can affect their result.
    float pattern = 0.0f, current = 0.0f;
    [branch] if (!active)
        current = flicker_edge(start, pattern);
    float reject = max(max(0.1f * pattern, saturate(10.0f * reactive.y)), centreSpeed);
    return float3(previous, current, 1.0f - reject);
}

float3 map_history(float3 hRgb, float invNorm, float tone, float historyGain)
{
    float histGain = historyGain * invNorm;
    float3 yc = rgb_to_ycocg(hRgb);
    float inv = histGain / mad(yc.x, histGain * tone, 1.0f);
    return yc * inv;
}

float3 blend_history(float3 histMapped, float3 mean, float3 sigma, float3 filtered,
                     bool inBounds, float4 bp, uint filterFlag, float limitBase,
                     float reprojFade, float width, float conf, float flickerValue)
{
    float3 extent = mad(bp.z * sigma, width, 1.0e-8f);
    float3 delta = histMapped - mean;
    float3 ad = abs(delta);
    // Single-reciprocal variance clip via cross-multiplication against e.x * e.y * e.z.
    float e01 = extent.x * extent.y;
    float e02 = extent.x * extent.z;
    float e12 = extent.y * extent.z;
    float e012 = e01 * extent.z;
    float num = max(max(ad.x * e12, ad.y * e02), ad.z * e01);
    float invR = select(num > e012, e012 / num, 1.0f);

    bool isFlicker = flickerValue > 0.1f;
    float blend = max(float(filterFlag), float(isFlicker));
    float w = bp.w * conf;
    float limit = isFlicker ? (0.98f * w) : limitBase;
    float amount = max(min(w, 0.0f), min(max(w, 0.0f), limit));
    float restore = (blend * conf) * reprojFade;
    float kHist = amount * mad(restore, 1.0f - invR, invR);
    float kCurr = w * (1.0f - amount);
    // Select at the end so DXC accumulates squares alongside the filter.
    // Branching around sigma keeps all 27 colour components live until here.
    return select(inBounds, mad(kHist, delta, mad(kCurr, filtered - mean, mean)), mean);
}

float4 unpack_mask(uint bits, uint format)
{
    bool is4 = asint(format) < 0;
    uint4 codes = select(is4, (bits.xxxx >> uint4(0u, 4u, 8u, 12u)) & 15u, (bits & 255u).xxxx);
    float scale = is4 ? asfloat(0x3d888889u) : asfloat(0x3b808081u);
    return float4(codes) * scale;
}

float2 unpack_mask2(uint bits, uint format)
{
    bool is4 = asint(format) < 0;
    uint2 codes = select(is4, uint2(bits, bits >> 4u) & 15u, (bits & 255u).xx);
    float scale = is4 ? asfloat(0x3d888889u) : asfloat(0x3b808081u);
    return float2(codes) * scale;
}

// Taps are the centre, top, left, right and bottom. Only the centre is read
// when the factor is zero.
float4 filter_mask4(float4 taps[5], float4 value, float factor)
{
    float4 low  = min(min(min(min(taps[0], taps[1]), taps[2]), taps[3]), taps[4]);
    float4 high = max(max(max(max(taps[0], taps[1]), taps[2]), taps[3]), taps[4]);
    // Both bounds reduce the same five samples, so they cannot cross.
    // The packed value is finite even if every sample is NaN.
    return factor == 0.0f ? taps[0] : mad(factor, min(max(value, low), high) - taps[0], taps[0]);
}

float2 filter_mask2(float2 taps[5], float2 value, float factor)
{
    float2 low  = min(min(min(min(taps[0], taps[1]), taps[2]), taps[3]), taps[4]);
    float2 high = max(max(max(max(taps[0], taps[1]), taps[2]), taps[3]), taps[4]);
    return factor == 0.0f ? taps[0] : mad(factor, min(max(value, low), high) - taps[0], taps[0]);
}

float pack_rgb9e5(float3 rgb)
{
    float3 c = clamp(rgb, 0.0f, 65408.0f);
    float peak = max(max(max(asfloat(0x37800000u), c.r), c.g), c.b);
    uint exponent = (asuint(peak) + 125845504u) & 0x7f800000u;
    uint3 m = asuint(asfloat(exponent) + c);
    return asfloat(((exponent << 4) + 0x10000000u) | (m.b << 18) | (m.g << 9) | (m.r & 511u));
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint tid : SV_GroupIndex)
{
    float4 mp = params[10];
    float4 tp = params[11];
    float tpX = tp.x;
    biases = ud[1].z;
    bool useLight = asuint(mp.y) != 0u;
    float toneSample = toneTex.Load(int3(0, 0, 0)).x;
    float2 gains = asfloat(exposure.Load2(srv_bias(0u)));

    outputSize = params[2];
    sourceSize = params[0];
    float2 velScale = REFERENCE_SIZE * sourceSize.zw;

    // Only one wave contains group index zero. Assign disjoint 8x4
    // halves without relying on group indices being in lane order.
    uint index = (WaveActiveAnyTrue(tid == 0u) ? 0u : 32u) | WaveGetLaneIndex();
    uint2 lane = uint2(index & 7u, index >> 3u);
    int2 origin = int2(group.xy << 3u);
    int2 pixel = origin + int2(lane);

    float2 pos = float2(uint2(pixel)) + 0.5f;
    precise float2 uv = outputSize.zw * pos;
    precise float2 coord = sourceSize.xy * uv;
    int2 src = int2(floor(coord));

    float3 reactive = reactiveTex.SampleLevel(s0, uv, 0).xzw;
    float2 centreMotion = motion(src);
    float tone = mad(tp.y, toneSample, tp.z);

    // These places are known already. Start the reads before the preload so
    // that its own reads and the barrier cover their latency.
    uint material = materialFlags.Load(int3(src, 0)).y;
    float4 g = edgeTex.GatherRed(s0, uv);
    uint filterFlag = asuint(params[6].x);
    bool useMasks = asuint(params[4].z) != 0u;
    bool need4 = (filterFlag != 0u) | (params[5].y != 0.0f);
    bool need2 = (filterFlag != 0u) | (params[5].z != 0.0f);
    uint flags = 0u;
    [branch]
    if (useMasks & (need4 | need2))
        flags = maskFlags.Load(int3(src, 0)).y;

    float centre = preload(index, lane, origin, gains.x, tone, useLight);

    GroupMemoryBarrierWithGroupSync();

    uint start = PITCH * lane.x + lane.y;

    float edge = saturate(10.0f * max(max(max(g.x, g.y), g.z), g.w));

    float best;
    int2 dilated = dilate(start, src, centre, best);
    bool active = reactive.z > 0.0f;
    float2 nearMotion = motion(dilated);
    float2 scaledNear = sourceSize.zw * nearMotion;
    bool useCentre = active | (dot(scaledNear, scaledNear) > mp.x * mp.x);
    float2 mv = useCentre ? centreMotion : nearMotion;
    float depth = useCentre ? centre : best;
    float2 prev = mad(sourceSize.zw, mv, uv);
    float2 chosen = float2(useCentre ? src : dilated) * sourceSize.zw;
    float trust = confidenceTex.SampleLevel(s0, chosen, 0).x;
    float speed = max(1.0e-6f, magnitude(velScale * mv));

    float linearDepth;
    float2 deltaUV;
    float reproj = reprojection(uv, prev, depth, params[3].xyz, linearDepth, deltaUV);
    float width = clip_width(material, edge, reactive, active, speed, reproj, deltaUV, linearDepth, tpX, asuint(params[5].w));

    float bg = saturate(mad(-10.0f, speed, 1.0f)) * saturate(mad(asfloat(0xc3f9ffffu), depth, 1.0f));
    float reprojFade = saturate(mad(reproj, -2.0f, 1.0f));

    // The translated shader votes independently in each host wave. The
    // slow and non-sky predicates may be satisfied by different lanes.
    float3 samples = 0.0f;
    [branch]
    if (useLight)
    {
        float centreSpeed = saturate(max(1.0e-6f, magnitude(velScale * centreMotion)));
        bool useFlicker = WaveActiveAnyTrue(!(centreSpeed >= 1.0f)) & WaveActiveAnyTrue(centre != 0.0f);
        [branch]
        if (useFlicker)
        {
            float2 centreUV = mad(sourceSize.zw, centreMotion, uv);
            samples = flicker_samples(start, centreUV, centre, centreSpeed, reactive, active, edge, params[3]);
        }
    }

    // Issue history taps before neighbourhood so texture latency overlaps LDS
    // reads and history temporaries never collide with mean/sigma/filtered.
    bool inBounds = all(saturate(prev) == prev);
    bool hasFlick = samples.z > 0.0f;
    bool needHist = inBounds | hasFlick;
    float3 histMapped = 0.0f;
    float flickNext = 0.0f;
    if (needHist)
    {
        float historyGain = asfloat(historyExposure.Load(srv_bias(2u)));
        float invNorm;
        float4 h = history_raw(prev, invNorm);
        histMapped = map_history(h.rgb, invNorm, tone, historyGain);
        flickNext = select(hasFlick, samples.z * (asfloat(0x3eaaaaabu) + h.a * invNorm), 0.0f);
    }

    float3 mean, sigma;
    float4 filtered = neighbourhood(start, params[6].w, mean, sigma);

    float4 bp = params[9];
    float limitBase = mad(bg, bp.y - bp.x, bp.x);
    float3 diff = histMapped - filtered.xyz;
    float weight = mad(-0.5f * reactive.x, saturate(sqrt(dot(diff, diff)) * (4.0f * abs(toneSample))), 1.0f);
    float cVal = weight * trust;
    float conf = min(select(active, bp.x, cVal), cVal);
    float acc = mad(clamp(conf, 0.0f, 0.95f), samples.x - samples.y, samples.y);
    float flickVal = saturate(flickNext) * acc;

    float3 yc = blend_history(histMapped, mean, sigma, filtered.xyz, inBounds, bp, filterFlag,
                              limitBase, reprojFade, width, conf, flickVal);
    float outScale = gains.y / mad(-yc.x, tone, 1.0f);
    float xz = yc.x - yc.z;
    float3 output = float3(xz + yc.y, yc.z + yc.x, xz - yc.y) * outScale;

    colourOut[pixel] = float4(output, filtered.a);
    if (useLight)
        flickerOut[pixel] = flickVal.xxxx;
    if (asuint(params[6].z) != 0u)
        packedOut[pixel] = pack_rgb9e5(output).xxxx;
    else
        historyOut[pixel] = float4(output, flickNext);

    // Keep the mask addresses, bits and decode constants out of the
    // reprojection and neighbourhood live sets. Only the flags cross them.
    // The mask inputs are SRVs.
    float4 mp4 = params[4];
    float4 mp5 = params[5];
    float4 mask4 = 0.0f;
    float2 mask2 = 0.0f;
    [branch]
    if (useMasks)
    {
        uint bits4 = 0u, bits2 = 0u;
        [branch]
        if (need4 | need2)
        {
            int3 p = int3(int2(sourceSize.xy * ((flags & 128u) ? uv : prev)), 0);
            [branch] if (need4)
                bits4 = packedMask4.Load(p).x;
            [branch] if (need2)
                bits2 = packedMask2.Load(p).x;
        }

        // The taps do not depend on the packed masks. Issue them all before
        // the first use of either.
        float4 taps4[5] = { mask4, mask4, mask4, mask4, mask4 };
        float2 taps2[5] = { mask2, mask2, mask2, mask2, mask2 };
        [branch]
        if (filterFlag == 0u)
        {
            taps4[0] = currentMask4.SampleLevel(s1, uv, 0);
            taps2[0] = currentMask2.SampleLevel(s1, uv, 0).xy;
            [branch]
            if (mp5.y != 0.0f)
            {
                taps4[1] = currentMask4.SampleLevel(s1, uv, 0, int2(0, -1));
                taps4[2] = currentMask4.SampleLevel(s1, uv, 0, int2(-1, 0));
                taps4[3] = currentMask4.SampleLevel(s1, uv, 0, int2(1, 0));
                taps4[4] = currentMask4.SampleLevel(s1, uv, 0, int2(0, 1));
            }
            [branch]
            if (mp5.z != 0.0f)
            {
                taps2[1] = currentMask2.SampleLevel(s1, uv, 0, int2(0, -1)).xy;
                taps2[2] = currentMask2.SampleLevel(s1, uv, 0, int2(-1, 0)).xy;
                taps2[3] = currentMask2.SampleLevel(s1, uv, 0, int2(1, 0)).xy;
                taps2[4] = currentMask2.SampleLevel(s1, uv, 0, int2(0, 1)).xy;
            }
        }

        mask4 = unpack_mask(bits4, asuint(mp4.w));
        float2 aux = unpack_mask2(bits2, asuint(mp5.x));
        if (filterFlag == 0u)
        {
            mask4 = filter_mask4(taps4, mask4, mp5.y);
            mask2 = filter_mask2(taps2, aux, mp5.z);
        }
        else
        {
            mask2 = aux;
        }
    }

    mask4Out[pixel] = mask4;
    mask2Out[pixel] = mask2.xyxx;
}
