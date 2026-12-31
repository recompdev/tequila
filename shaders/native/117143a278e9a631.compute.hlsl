// ScreenSpaceBentConesCheckerboard, 117143a278e9a631.
// BINDS: d71e40b2de2bb58e
// Two Wave32s shade a 16x8 checkerboard tile. Each wave owns one 8x8
// confidence cell, so its packed integer reduction needs no LDS atomics.
// Stage all three neighbors in shared memory and read one tap at a time.
//
// Keep the FP32 evaluation order, including the approximate inverse lengths,
// the two distinct dot orders and the legacy zero products. A one-bit change
// in a rounded sample offset can move a horizon tap to a different texel.
// The octahedral Z, rotation diagonal and neighbor weights below follow
// the RTX 4080 driver's reassociations of the translation's fast math.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 117143a278e9a631.compute.dxil shaders/native/117143a278e9a631.compute.hlsl
cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
cbuffer Occlusion : register(b128, space1) { float4 ao[17]; };
cbuffer Camera : register(b129, space1) { float4 view[11]; };
cbuffer Classification : register(b130, space1) { uint4 tile[158]; };
ByteAddressBuffer params : register(t128, space1);

Texture2D<float4> halfDepth : register(t0, space2);
Texture2D<float4> depth : register(t1, space2);
Buffer<float4> noise : register(t2, space2);
Texture2D<uint4> tileMask : register(t3, space2);
Texture2D<float4> motion : register(t4, space2);
Texture2D<float4> history : register(t5, space2);
Texture2D<float4> normals : register(t6, space2);
Texture2D<uint4> stencil : register(t7, space2);
RWTexture2D<float4> bentOut : register(u0, space2);
RWTexture2D<float4> confidenceOut : register(u1, space2);
SamplerState depthSampler : register(s0);
SamplerState historySampler : register(s1);

static const float HALF_PI = asfloat(0x3fc90fdb);
static const float TAU = asfloat(0x40c90fdb);
static const float INV_TAU = asfloat(0x3e22f983);
static const float MIN_NORMAL = asfloat(0x00800000);

float product(float a, float b)
{
    return a == 0 ? 0 : a * b;
}

float3 product3(float3 a, float b)
{
    return select(a == 0, 0.0f, a * b);
}

float orderedDot(float3 a, float3 b)
{
    return mad(a.z, b.z, mad(a.y, b.y, a.x * b.x));
}

float approxInvLength(float3 v)
{
    return asfloat(0x5f3759dfu - uint(asint(orderedDot(v, v)) >> 1));
}

// All angles except the third harmonic are within one turn. Their
// truncation term is zero, so the original mad reduces to a multiply.
float reduceAngle(float angle)
{
    float turns = angle * INV_TAU;
    return (turns - round(turns)) * TAU;
}

// Inside half a turn the rounded turn count is zero. Keep both
// multiplies: cancelling the constants would change FP32 rounding.
float halfTurnAngle(float angle)
{
    return (angle * INV_TAU) * TAU;
}

float reduceThirdHarmonic(float angle)
{
    float turns = mad(angle, INV_TAU, -trunc(angle * INV_TAU));
    return (turns - round(turns)) * TAU;
}

struct Search
{
    float2 center, invSize, projection;
    float3 origin, eye;
    float scale, bias, falloff;
};

float horizonTap(Search s, float2 uv, float d, float horizon)
{
    float inv = 1.0f / (s.bias - d);
    float z = product(s.scale, inv);
    float2 ray = mad(s.projection + s.projection, uv, -s.projection);
    float3 delta = float3(mad(ray, z, -s.origin.xy), mad(s.scale, inv, -s.origin.z));
    float cosine = orderedDot(delta.yxz, s.eye.yxz);
    float r = approxInvLength(delta.yxz);
    // Squaring removes the sign without changing the rounded magnitude.
    float fade = delta.z * s.falloff;
    return mad(mad(-r, cosine, horizon), saturate(fade * fade), r * cosine);
}

// Issue near depths before the slice plane and angular limits, then
// stagger each far request with a near horizon calculation. This keeps
// the second footprint out of the plane calculation. The ray uses
// precisely the sampled UV.
struct HorizonPair
{
    float2 left, right;
    float leftDepth, rightDepth;
};

HorizonPair fetchPair(Search s, float2 stepUV)
{
    HorizonPair p;
    p.left = (s.center - stepUV) * s.invSize;
    p.right = (s.center + stepUV) * s.invSize;
    p.leftDepth = halfDepth.SampleLevel(depthSampler, p.left, 0).x;
    p.rightDepth = halfDepth.SampleLevel(depthSampler, p.right, 0).x;
    return p;
}

struct Slice
{
    float3 bent;
    float weight;
    float visibility;
};

// Project the normal into a slice, search both sides of the horizon,
// then integrate the visible arc for the bent direction and visibility.
Slice integrate(Search s, float3 normal, float2 axis, float2 radius)
{
    HorizonPair nearPair = fetchPair(s, round(radius.x * axis));
    float3 eye = s.eye;
    float3 plane = float3(eye.z * axis, mad(axis.x, eye.y, -axis.y * eye.x));
    float along = orderedDot(plane, float3(normal.y, normal.x, -normal.z));
    float invPlane = approxInvLength(plane);
    float3 n = mad(float3(plane.x, -plane.yz) * along, invPlane,
                   float3(-normal.y, normal.x, -normal.z));
    float len2 = orderedDot(n, n);
    float c = saturate(product(orderedDot(n, eye.yxz), rsqrt(len2)));
    float tangent = mad(axis.x, eye.x, axis.y * eye.y);
    float facing = orderedDot(float3(mad(eye.yx, -tangent, axis.yx), -eye.z * tangent), n);
    // The sign is exactly -1, 0 or 1. Its product with the angle
    // rounds exactly, so all the slice bounds can reuse one tilt.
    float side = facing > 0 ? 1 : (facing < 0 ? -1 : 0);
    float p = mad(asfloat(0xbc996e30), c, asfloat(0x3d981627));
    p = mad(c, p, asfloat(0xbe593484));
    p = mad(c, p, asfloat(0x3fc90da4));
    float angle = sqrt(1 - c) * p;
    float tilt = side * angle;

    // On [0,1] the polynomial is positive and at most its constant
    // term (1.5707288). Even tilt +/- HALF_PI stays strictly inside pi.
    float2 bounds = float2(-HALF_PI, HALF_PI);
    float2 limit = cos(float2(halfTurnAngle(tilt + bounds.x),
                              halfTurnAngle(tilt + bounds.y)));
    float2 stepUV = round(radius.y * axis);
    float2 left = (s.center - stepUV) * s.invSize;
    float leftD = halfDepth.SampleLevel(depthSampler, left, 0).x;
    float2 nearH;
    nearH.x = horizonTap(s, nearPair.left, nearPair.leftDepth, limit.x);
    float2 right = (s.center + stepUV) * s.invSize;
    float rightD = halfDepth.SampleLevel(depthSampler, right, 0).x;
    nearH.y = horizonTap(s, nearPair.right, nearPair.rightDepth, limit.y);
    float2 farH = float2(horizonTap(s, left, leftD, limit.x),
                         horizonTap(s, right, rightD, limit.y));
    float2 h = max(max(nearH, -1), farH);

    float2 poly = mad(asfloat(0xbf32b8b7), h * h, asfloat(0xbf5f66e8));
    float2 arc = mad(float2(-poly.x, poly.y), h, bounds - tilt);
    arc = float2(max(bounds.x, arc.x), min(bounds.y, arc.y));
    float2 ends = tilt + arc;
    float2 triple = mad(ends, 3, -tilt);
    float2 a = float2(reduceThirdHarmonic(triple.x), reduceThirdHarmonic(triple.y));
    float sn = sin(halfTurnAngle(tilt));
    float x = mad(16, sn, -sin(a.x)) - sin(a.y);
    float z = mad(8, c, -cos(a.x)) - cos(a.y);
    float2 twice = mad(ends, 2, -tilt);
    float v = -cos(reduceAngle(twice.x)) - cos(reduceAngle(twice.y));

    Slice result;
    result.visibility = mad(2 * (ends.y + ends.x), sn, mad(2, c, v));
    float2 shifted = tilt + ends;
    float2 b = float2(reduceAngle(shifted.x), reduceAngle(shifted.y));
    x = mad(-3, sin(b.y) + sin(b.x), x);
    z = mad(-3, cos(b.y) + cos(b.x), z);
    x = mad(6, sin(reduceAngle(arc.y)) + sin(reduceAngle(arc.x)), x);
    result.bent = float3((x * asfloat(0x3daaaaab)) * axis, z * asfloat(0xbdaaaaab));
    result.weight = mad(0.15f, 1 - sqrt(len2), sqrt(len2));
    return result;
}

float3 rotateSlice(float3 v, float3 eye)
{
    float r2 = mad(eye.y, eye.y, eye.x * eye.x);
    float2 axis = float2(eye.y, -eye.x) * rsqrt(max(r2, MIN_NORMAL));
    float scaledX = axis.x * (eye.z + 1);
    float2 diag = float2(mad(scaledX, axis.x, -eye.z),
                         mad(axis.y * axis.y, eye.z + 1, -eye.z));
    float crossTerm = scaledX * axis.y;
    float2 edge = axis * sqrt(r2);
    if (!(eye.z > -1))
    {
        diag = 1;
        crossTerm = 0;
        edge = 0;
    }
    float3 rowX = float3(diag.x, crossTerm, -edge.y);
    float3 rowY = float3(crossTerm, diag.y, edge.x);
    float3 rowZ = float3(edge.y, -edge.x, min(-eye.z, 1));
    return mad(v.z, rowZ, mad(v.y, rowY, v.x * rowX));
}

float3 bentNormal(uint2 pixel, float2 invSize, uint frame, float scale, float bias, float z)
{
    uint4 bytes = uint4(255 * normals.Load(int3(pixel, 0)));
    uint index = (pixel.x & 127) | ((pixel.y & 127) << 7) | ((frame & 7) << 14);
    uint bits = asuint(noise.Load(index).x);

    Search s;
    s.center = float2(pixel) + 0.5f;
    s.invSize = invSize;
    s.projection = 1.0f / float2(view[4].x, view[5].y);
    s.scale = scale;
    s.bias = bias;
    s.falloff = product(ao[15].w, 1.0f / z);
    s.origin = float3(mad(s.projection + s.projection, s.center * s.invSize, -s.projection) * z, z);
    s.eye = -s.origin * rsqrt(max(orderedDot(s.origin, s.origin), MIN_NORMAL));

    uint packed = (bytes.z << 16) | (bytes.y << 8) | bytes.x;
    float2 oct = mad(asfloat(0x3a000801), float2(packed & 4095, (packed >> 12) & 4095), -1);
    float nz = 1 - (abs(oct.x) + abs(oct.y));
    float fold = saturate(-nz);
    oct += select(oct >= 0, -fold, fold);
    float3 n = float3(oct, nz);
    n *= rsqrt(max(orderedDot(n.yxz, n.yxz), MIN_NORMAL));
    float3 normal = float3(orderedDot(view[8].xyz, n), orderedDot(view[9].xyz, n), orderedDot(view[10].xyz, n));

    float material = (bytes.w & 128) ? ao[12].w : ao[12].z;
    float radius = ao[12].y * material;
    float base = max(min(radius, 1), min(max(radius, 1), ao[13].x));
    float t = min(10, 0.02f * z);
    float pos = exp2(asfloat(0x3fb8aa3b) * t);
    float neg = exp2(asfloat(0xbfb8aa3b) * t);
    float blend = saturate((pos - neg) * (1.0f / (pos + neg)));
    radius = mad(blend * blend, mad(ao[12].y, material, -base), base);

    float rotation = (bits & 255) + 0.5f;
    // Fold the half-step into the binary scale. Both the jitter and
    // its second tap are exact for all 256 byte values.
    float jitter = (((bits >> 8) & 255) + 0.5f) / 512;
    float2 taps = float2(jitter, jitter + 0.5f);
    float2 radii = mad(taps * taps, radius, 1.3f);
    float a = rotation * (TAU / 1024);
    Slice first = integrate(s, normal, float2(cos(a), sin(a)), radii);
    // The last rotation is 255.5 steps, just below another quarter turn.
    float b = halfTurnAngle(mad(asfloat(0x3bc90fdb), rotation, HALF_PI));
    Slice second = integrate(s, normal, float2(cos(b), sin(b)), radii);

    float3 p = rotateSlice(first.bent, s.eye);
    float3 q = rotateSlice(second.bent, s.eye);
    float3 dir;
    dir.x = mad(q.x, second.weight, p.x * first.weight);
    dir.yz = mad(p.yz, first.weight, q.yz * second.weight);
    float visibility = mad(second.visibility, second.weight, first.visibility * first.weight);
    float len = max(0.01f, 0.125f * visibility);
    float3 world = mad(-float3(view[0].z, view[1].z, view[2].z), dir.z,
                   mad(float3(view[0].x, view[1].x, view[2].x), dir.x,
                      -float3(view[0].y, view[1].y, view[2].y) * dir.y));
    return product3(len * world, rsqrt(orderedDot(world.yxz, world.yxz)));
}

groupshared float normalX[64], normalY[64], normalZ[64], linearZ[64];
groupshared float invDepth[64], normalLen[64], invNormalLen[64];

struct Filter
{
    float3 dir;
    float lengthSum, weight;
    float lo, hi;
};

float tapWeight(float z, float pairZ, float invZ)
{
    float rel = abs(z - pairZ) * invZ;
    return saturate(mad(asfloat(0xc0d55555), rel, 1));
}

void addNeighbor(inout Filter f, uint i, float pairZ, float threshold)
{
    float z = linearZ[i];
    if (threshold > z)
    {
        float3 n = float3(normalX[i], normalY[i], normalZ[i]);
        float w = tapWeight(z, pairZ, invDepth[i]);
        float len = normalLen[i];
        f.dir = mad(w * invNormalLen[i], n, f.dir);
        f.lengthSum = mad(len, w, f.lengthSum);
        f.weight = w + f.weight;
        f.lo = min(f.lo, len);
        f.hi = max(f.hi, len);
    }
}

float maxAbs(float4 v)
{
    return max(max(max(abs(v.x), abs(v.y)), abs(v.z)), abs(v.w));
}

float historyConfidence(float2 prev, float2 prevScale, float2 screen, float z, float invZ, float threshold, Filter f)
{
    int2 ij = int2(prev);
    if (any(ij < 0) || !all(screen > float2(ij)))
        return 1;
    float4 depths = abs(history.GatherRed(historySampler, prevScale * prev));
    if (!all(threshold > depths))
        return 1;
    float4 delta = depths - z;
    float err = min(maxAbs(delta) * invZ, maxAbs(ao[16].w + delta) * invZ);
    if (!(err < 0.125f))
        return 1;
    float level = float((stencil.Load(int3(ij, 0)).x >> 4) & 3);
    float v = level * (1.0f / 3);
    // Both bounds start at the center length and only expand.
    float clamped = min(max(v, f.lo), f.hi);
    float diff = abs(mad(1.0f / 3, level, -clamped)) - ao[11].w;
    float r = 1.0f / (ao[11].z - ao[11].w);
    return saturate(product(diff, select(isinf(r), abs(r), r)));
}

[WaveSize(32)]
[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint index : SV_GroupIndex)
{
    // Exactly one wave contains thread zero. This assigns one half to
    // each wave without assuming a mapping from group index to lane.
    uint column = WaveActiveAnyTrue(index == 0) ? 0 : 4;
    uint lane = WaveGetLaneIndex();
    uint x = column + (lane & 3);
    uint y = lane >> 2;
    uint2 pixel = group.xy * uint2(16, 8) + uint2(2 * x + (y & 1), y);

    uint shift = (ud[1].z & 3) << 2;
    float2 depthParams = asfloat(params.Load2(shift + 8));
    float scale = depthParams.x;
    float bias = depthParams.y + 1;
    float4 sizes = asfloat(params.Load4(shift + 68));
    float threshold = asfloat(params.Load(shift + 56));
    float4 screen = ao[1];
    uint2 flags = asuint(ao[2].xz);
    uint2 coord = uint2(sizes.xy * (screen.zw * float2(pixel)));
    // The pair's depth and the tile's mask go out with the pixel's own depth.
    const bool masked = all(tile[157].zw != 0);
    uint covered = 0;
    [branch] if (masked) covered = tileMask.Load(int3(coord >> 4, 0)).x;
    uint2 pair = pixel ^ uint2(1, 0);
    uint pairX = uint(sizes.x * (screen.z * float(pair.x)));
    float d = abs(depth.Load(int3(coord, 0)).x);
    float pairD = abs(depth.Load(int3(pairX, coord.y, 0)).x);
    precise float z = product(scale, 1.0f / (bias - d));
    bool active = d != 0;
    if (masked) active = active && covered == 0;

    precise float pairZ = 0;
    precise float3 n = 0;
    [branch]
    if (active)
    {
        pairZ = product(scale, 1.0f / (bias - pairD));
        n = bentNormal(pixel, screen.zw, flags.y, scale, bias, z);
    }

    // Column-major storage gives each wave 32 distinct LDS banks.
    uint i = x * 8 + y;
    normalX[i] = n.x;
    normalY[i] = n.y;
    normalZ[i] = n.z;
    linearZ[i] = z;
    // All three neighbors use the same FP32 results. Keep sqrt and
    // rsqrt independent, including for zero normals in inactive lanes.
    precise float invZ = 1.0f / max(1e-5f, z);
    precise float centerLen2 = orderedDot(n, n);
    precise float lenCenter = sqrt(centerLen2);
    precise float invLenCenter = rsqrt(centerLen2);
    invDepth[i] = invZ;
    normalLen[i] = lenCenter;
    invNormalLen[i] = invLenCenter;
    GroupMemoryBarrierWithGroupSync();

    // An inactive lane zero always writes confidence one for this cell.
    bool needHistory = WaveReadLaneFirst(active) && flags.x != 0;
    precise float3 other = n;
    precise float confidence = 1;
    [branch]
    if (active)
    {
        // Overlap the motion lookup with all three shared-memory taps.
        float2 prev = 0;
        [branch] if (needHistory)
            prev = (float2(pixel) + 0.5f) + motion.Load(int3(pixel, 0)).xy;

        Filter f = (Filter)0;
        f.lo = f.hi = lenCenter;
        // The first tap uses zero-preserving products, the rest use mad.
        if (threshold > z)
        {
            f.weight = tapWeight(z, pairZ, invZ);
            f.dir = product3(f.weight * n, invLenCenter);
            f.lengthSum = f.lo * f.weight;
        }
        // One column spans eight entries. Both unsigned underflow and
        // overflow past the last column select the center at tile edges.
        uint adjacent = i + 8u - ((i & 1u) << 4);
        uint side = adjacent < 64u ? adjacent : i;
        addNeighbor(f, side, pairZ, threshold);
        addNeighbor(f, i + uint(y < 7), pairZ, threshold);
        addNeighbor(f, i - uint(y > 0), pairZ, threshold);
        if (f.weight > 0)
        {
            float inv = 1.0f / f.weight;
            // A positive tap weight is at least 2^-48: near cancellation
            // the two FP32 factors in tapWeight have at most 48 product
            // bits. The sum's reciprocal is finite, so zero needs no guard
            // until the final rsqrt, where a zero vector is possible.
            float3 mean = f.dir * inv;
            float len = f.lengthSum * inv;
            other = product3(len * mean, rsqrt(orderedDot(mean.yxz, mean.yxz)));
        }
        if (needHistory)
            confidence = historyConfidence(prev, sizes.zw, screen.xy, z, invZ, threshold, f);
    }
    bentOut[pixel] = float4(mad(n, 0.5f, 0.5f), 0);
    bentOut[pair] = float4(mad(other, 0.5f, 0.5f), 0);

    // Confidence is either one or saturated. An active lane zero thus
    // contributes at least one count, and its reciprocal is finite.
    uint packed = select(active, 0xff0000u | uint(255 * confidence), 0u);
    uint sum = WaveActiveSum(packed);
    if (lane == 0)
    {
        if (active)
        {
            float count = float(sum >> 16) * (1.0f / 255);
            float total = float(sum & 65535) * (1.0f / 255);
            confidence = total * (1.0f / count);
        }
        confidenceOut[pixel >> 3] = float4(saturate(confidence), z, 0, 0);
    }
}
