// 983a4ff5b7f5e8b6, pixel. Deferred surface resolve, in-place G-buffer updates.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 983a4ff5b7f5e8b6.pixel.dxil shaders/native/983a4ff5b7f5e8b6.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 983a4ff5b7f5e8b6.quad-mask-pixel.dxil shaders/native/983a4ff5b7f5e8b6.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 901e7579600f1d27
#else
// BINDS: f194a2880e21e106
#endif

#ifdef QUAD_MASK
cbuffer User : register(b0) { uint4 userData[4]; }
#else
cbuffer User : register(b0) { uint4 userData[3]; }
#endif
cbuffer Root : register(b128, space1) { uint4 rootData[4096]; }
SamplerState S0 : register(s0);
SamplerComparisonState S1 : register(s1);
SamplerState S2 : register(s2);
SamplerState S3 : register(s3);
ByteAddressBuffer T128 : register(t128, space1);
ByteAddressBuffer T129 : register(t129, space1);
ByteAddressBuffer T130 : register(t130, space1);
ByteAddressBuffer T0 : register(t0, space2);
Texture2D<float4> T1 : register(t1, space2);
Texture2D<float4> T2 : register(t2, space2);
Texture2D<float4> T3 : register(t3, space2);
Texture2DArray<float4> T4 : register(t4, space2);
Texture2D<float4> T5 : register(t5, space2);
Texture2D<float4> T6 : register(t6, space2);
Texture2D<float4> T7 : register(t7, space2);
RWTexture2D<float4> U0 : register(u0, space2);
RWTexture2D<float4> U1 : register(u1, space2);
RWTexture2D<float4> U2 : register(u2, space2);
RWTexture2D<float4> U3 : register(u3, space2);
RWTexture2D<float4> U4 : register(u4, space2);
RWTexture2D<float4> U5 : register(u5, space2);

// Indexed by the low five material bits. The final two codes use the
// default response. The table replaces a ladder of 26 material tests.
static const uint materialFlags[32] = {
    0u, 1u, 4u, 2u, 64u, 16u, 128u, 8u,
    0x1000u, 512u, 0x4000u, 0x8000u, 0x18000u, 5u, 0x8001u, 0x18001u,
    3u, 0x1001u, 12u, 44u, 10u, 1058u, 1570u, 576u,
    0x8040u, 0x8200u, 0x21000u, 0x21010u, 0x40000u, 0x2020u, 0u, 0u
};

float scale(float x, float k) { return select(x == 0.0f, 0.0f, x * k); }
float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(dot3(v, v), asfloat(0x00800000u))); }

float linearChannel(float c)
{
    return select(0.04045f >= c, 0.07739938f * c, exp2(2.4f * log2(0.94786733f * (0.055f + c))));
}

float srgbChannel(float c)
{
    return select(c > 0.0031308f, mad(exp2(0.41666666f * log2(c)), 1.055f, -0.055f), 12.92f * c);
}

float3 unpackOct(uint bits, bool quantized)
{
    float2 q = float2(bits & 4095u, (bits >> 12) & 4095u);
    float2 xy = quantized ? mad(0.0004884005f, q, -1.0f) : mad(0.00024420026f * q, 2.0f, -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    float3 v = float3(xy.x + (xy.x >= 0 ? -t : t), xy.y + (xy.y >= 0 ? -t : t), z);
    if (!quantized) return unitVector(v);
    float inv = rsqrt(dot3(v, v));
    return float3(scale(v.x, inv), scale(v.y, inv), scale(v.z, inv));
}

uint packOct(float3 n)
{
    float inv = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(scale(n.z, -inv));
    float2 bias = float2(scale(n.x, inv) >= 0 ? fold : -fold, scale(n.y, inv) >= 0 ? fold : -fold);
    uint2 q = uint2(mad(2047.5f, mad(n.xy, inv, bias), 2047.5f));
    return q.x | (q.y << 12);
}

float3 normalBytes(uint bits)
{
    return 0.003921569f * float3(bits & 255u, (bits >> 8) & 255u, (bits >> 16) & 255u);
}

// Material channels are expressed in the frame of the decoded 12+12-bit
// normal. Reproject them against the quantized normal written to the UAV.
struct Basis
{
    float3 n;
    float side, sx, xx, yy, xy;
};

Basis makeBasis(float3 n)
{
    Basis b;
    b.n = n;
    b.side = n.z >= 0 ? 1.0f : -1.0f;
    b.sx = b.side * n.x;
    float inv = 1.0f / (b.side + n.z);
    float y = scale(n.y, inv);
    b.xy = y * n.x;
    b.xx = mad(b.sx * n.x, inv, -1.0f);
    b.yy = mad(y, n.y, -b.side);
    return b;
}

float2 project(Basis b, float3 v)
{
    return float2(mad(v.z, b.sx, mad(v.x, b.xx, v.y * (b.xy * b.side))),
                  mad(v.z, b.n.y, mad(v.x, b.xy, v.y * b.yy)));
}

float2 rotateDirection(Basis old, Basis next, float2 direction, bool normalizeFirst)
{
    float3 v;
    v.x = mad(old.xy, direction.y, old.xx * direction.x);
    v.y = mad(old.yy, direction.y, (direction.x * old.side) * old.xy);
    v.z = mad(direction.y, old.n.y, direction.x * old.sx);
    if (normalizeFirst) v = unitVector(v);
    return project(next, v);
}

float2 rotateDetail(Basis old, Basis next, float2 packed)
{
    float2 uv = mad(packed, 2.0f, -1.0f);
    float2 xy = float2(uv.x + uv.y, uv.x - uv.y) * 0.5f;
    float3 n = unitVector(float3(xy, (1.0f - abs(xy.x)) - abs(xy.y)));
    float3 v;
    v.x = mad(old.xx, n.x, mad(old.xy, n.y, n.z * old.n.x));
    v.y = mad(n.x * old.side, old.xy, mad(old.yy, n.y, n.z * old.n.y));
    v.z = mad(n.z, old.n.z, mad(n.x, old.sx, n.y * old.n.y));
    float2 d = project(next, v);
    float inv = 1.0f / ((abs(d.x) + dot3(v, next.n)) + abs(d.y));
    return mad(float2(d.y + d.x, d.x - d.y) * 0.5f, inv, 0.5f);
}

float2 quantizeDirection(float2 v, float levels, float stepSize)
{
    return stepSize * float2(int2(levels * clamp(1.4142135f * v, -1.0f, 1.0f)));
}

float2 direction(float a, uint flags, bool clampRoot)
{
    float d = mad(-a, a, 1.0f);
    float b = sqrt(clampRoot ? saturate(d) : d);
    return (flags & 1u) ? float2(b, a) : float2(a, b);
}

float4 updateMaterial(float4 data, uint flags, float3 original, float3 quantized, inout float extra)
{
    Basis old = makeBasis(original);
    Basis next = makeBasis(quantized);
    if ((flags & 5u) == 5u)
    {
        uint code = uint(mad(3.9843748f, data.x, 0.003921569f));
        float a = 0.70710677f * saturate(4.047619f * mad(-0.2509804f, float(code), data.x));
        float2 v = rotateDirection(old, next, direction(a, code, false), false);
        float2 q = quantizeDirection(v, 63.0f, 0.015873017f);
        bool opposite = q.x * q.y < 0.0f;
        uint tag = uint((abs(q.y) < abs(q.x)) != opposite) | ((code & 2u) ^ (opposite ? 2u : 0u));
        data.x = mad(0.2509804f, float(tag), 0.24705882f * min(abs(q.y), abs(q.x)));
        data.zw = rotateDetail(old, next, data.zw);
    }
    else if (flags & 4u)
    {
        uint code = uint(mad(data.y, 1.9921874f, 0.003921569f));
        float value = mad(saturate(2.007874f * mad(-0.5019608f, float(code), data.y)), 2.0f, -1.0f);
        float2 v = rotateDirection(old, next, direction(0.70710677f * data.x, code, false), false);
        float2 q = quantizeDirection(v, 127.0f, 0.007874016f);
        bool opposite = q.x * q.y < 0.0f;
        float tag = (abs(q.y) < abs(q.x)) != opposite ? 1.0f : 0.0f;
        data.x = min(abs(q.y), abs(q.x));
        data.y = mad(0.5019608f, tag, mad(0.24901961f, opposite ? -value : value, 0.24901961f));
    }
    else if ((flags & 0x8040u) == 0x8040u)
    {
        uint code = uint(mad(extra, 7.9687495f, 0.003921569f));
        float a = 0.70710677f * saturate(8.225806f * mad(-0.1254902f, float(code), extra));
        float2 d = direction(a, code, false);
        d.x = (code & 4u) ? -d.x : d.x;
        d.y = (code & 2u) ? -d.y : d.y;
        float2 q = quantizeDirection(rotateDirection(old, next, d, false), 31.0f, 0.032258064f);
        uint tag = uint(abs(q.y) < abs(q.x)) | (q.y < 0 ? 2u : 0u) | (q.x < 0 ? 4u : 0u);
        extra = mad(0.1254902f, float(tag), 0.12156863f * min(abs(q.y), abs(q.x)));
    }
    else if ((flags & 0x10001u) == 0x10001u)
    {
        data.zw = rotateDetail(old, next, data.zw);
    }
    else if (flags & 0x8000u)
    {
        uint code = uint(255.0f * data.y);
        float2 d = direction(0.70710677f * data.z, code, false);
        d.x = (code & 4u) ? -d.x : d.x;
        d.y = (code & 2u) ? -d.y : d.y;
        float2 q = quantizeDirection(rotateDirection(old, next, d, false), 255.0f, 0.003921569f);
        data.z = min(abs(q.x), abs(q.y));
    }
    else if (flags & 128u)
    {
        uint code = uint(255.0f * data.y);
        float2 d = direction(0.70710677f * data.x, code >> 4, true);
        d.x = (code & 32u) ? -d.x : d.x;
        d.y = (code & 64u) ? -d.y : d.y;
        float2 q = rotateDirection(old, next, d, true);
        uint tag = uint(abs(q.y) < abs(q.x)) | (q.x < 0 ? 2u : 0u) | (q.y < 0 ? 4u : 0u);
        data.x = 1.4142135f * min(abs(q.y), abs(q.x));
        data.y = 0.003921569f * float((tag << 4) | (code & 143u));
    }
    else if ((flags & 3u) == 3u || (flags & 0x1001u) == 0x1001u)
    {
        data.zw = rotateDetail(old, next, data.zw);
    }
    return data;
}

float encodeResponse(float value) { return sqrt(1.0f - sqrt(1.0f - value)); }

float inverseRange(float width)
{
    float k = 1.0f / width;
    return select(isinf(k), abs(k), k);
}

float ramp(float value, uint packed)
{
    float start = f16tof32(packed);
    return saturate(scale(value - start, inverseRange(f16tof32(packed >> 16) - start)));
}

float luminance(float3 c) { return mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)); }
float peak(float3 c) { return max(max(c.x, c.y), c.z); }

struct Camera
{
    float3 x, y, origin;
    float4 viewport;
    float numerator, offset;
};

Camera loadCamera(uint bias)
{
    float4 a = T129.Load<float4>(8u + bias);
    float4 b = T129.Load<float4>(24u + bias);
    float3 c = T129.Load<float3>(40u + bias);
    Camera camera;
    camera.numerator = a.x;
    camera.offset = a.y + 1.0f;
    camera.x = float3(a.z, b.y, c.x);
    camera.y = float3(a.w, b.z, c.y);
    camera.origin = float3(b.x, b.w, c.z);
    camera.viewport = T129.Load<float4>(68u + bias);
    return camera;
}

float linearDepth(Camera camera, float z)
{
    return scale(camera.numerator, 1.0f / (camera.offset - z));
}

float3 applyRamps(float3 response, float amount, float facing, float alpha, uint sceneBias, uint frameBias)
{
    float a = 1.0f - facing;
    float b = sqrt(max(0.0f, mad(-0.82644624f, mad(-facing, facing, 1.0f), 1.0f)));
    float width = mad(2.25f, saturate(1.0f - alpha), 2.25f * T0.Load<float>(1216u + sceneBias));
    precise float uv = 0.33333334f * (width * b);
    float3 low = mad(T3.SampleLevel(S0, float2(uv, 0), 0).xyz, 2.0f, -1.0f);
    float3 high = mad(T3.SampleLevel(S0, float2(uv, 1), 0).xyz, 2.0f, -1.0f);
    float a2 = a * a;
    float a4 = a2 * a2;
    float f = mad(0.002267575f, mad(-a, a4, 1.0f), a * a4);
    float g = 1.0f - b;
    float g2 = g * g;
    float3 base = mad(1.0f - response, g * (g2 * g2), response);
    float3 root = sqrt(f * base);
    float t = 1.0f - f;
    float3 x = (base * (t * t)) * (1.0f / mad(-f, base, 1.0f));
    float3 y = root * (x - t);
    float3 c = mad(root * y, high + high, mad(y, low + low, x + f));
    float3 rgb;
    rgb.x = mad(-0.4706338f, c.z, mad(-0.9000405f, c.y, 2.3706744f * c.x));
    rgb.y = mad(0.0885814f, c.z, mad(1.4253036f, c.y, -0.513885f * c.x));
    rgb.z = mad(1.0093968f, c.z, mad(-0.0146949f, c.y, 0.0052982f * c.x));
    float k = saturate((0.33333334f * width) * (1.0f / T128.Load<float>(324u + frameBias)));
    precise float gain = amount * (k * (k * mad(-2.0f, k, 3.0f)));
    return mad(saturate(rgb) - response, gain, response);
}

void layerParameters(inout uint flags, float extra, out float amount, out float flatten, out float bias)
{
    amount = flatten = bias = 0.0f;
    uint byteValue = uint(255.0f * extra);
    if (flags & 1u)
        flatten = (flags & 0x10002u) ? 0.06666667f * float(byteValue & 15u) : extra;
    else if ((flags & 0x21010u) == 0x21010u)
        amount = 0.06666667f * float((byteValue >> 4) & 15u);
    else if ((flags & 0x8040u) != 0x8040u && !(flags & 0x7200u))
    {
        if (flags & 144u)
            amount = extra;
        else if (flags == 0)
            bias = mad(extra, 2.0f, -1.0f);
        else
        {
            amount = max(0.0f, extra);
            if (extra > 0) flags |= 16u;
        }
    }
}

float layerAlpha(float value, float blend, float gain, uint frameBias)
{
    float2 limits = T128.Load<float2>(424u + frameBias);
    float weight = ramp(value, T128.Load(448u + frameBias));
    return max(0.0f, gain * saturate(weight * mad(limits.y - limits.x, blend, limits.x)));
}

// The projected map stores tangent-space components in y,z. Retain the
// normalization sequence before encoding, including zero-length gradients.
float3 projectedNormal(float3 dx, float3 dy, float2 xy, float gain)
{
    dx = unitVector(dx);
    dy = unitVector(dy);
    float3 raw = unitVector(mad(dy.zyx, dx.xzy, -(dy.xzy * dx.zyx)).yxz);
    float inv = rsqrt(dot3(raw, raw));
    float3 n = float3(scale(raw.x, inv), scale(raw.y, inv), scale(raw.z, inv));
    float side = n.z >= 0 ? 1.0f : -1.0f;
    float sx = side * n.x;
    float k = 1.0f / mad(raw.z, inv, side);
    float y = scale(n.y, k);
    float crossTerm = y * n.x;
    float3 v = unitVector(float3(crossTerm, mad(y, n.y, -side), n.y));
    float3 u = unitVector(float3(mad(scale(n.x, k), sx, -1.0f), side * crossTerm, sx));
    float z = sqrt(max(0.0001f, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1.0f))));
    if (gain > 1.0f || gain < 1.0f) xy *= gain;
    float3 mapped = mad(unitVector(n), z, mad(u, xy.x, v * xy.y));
    return unitVector(unitVector(unitVector(mapped)));
}

float applyProjection(Camera camera, uint2 pixel, float3 world, float3 local, float depth,
                      float coverage, uint frameBias, inout float3 n)
{
    uint2 packed = T128.Load2(480u + frameBias);
    float3 stretch = T128.Load<float3>(148u + frameBias);
    float3 offset = T128.Load<float3>(160u + frameBias);
    float3 shadow = mad(local, stretch, offset);
    float test = T5.SampleCmpLevelZero(S1, shadow.xy, saturate(shadow.z));
    float2 uv = mad(local.xy, f16tof32(packed.x), f16tof32(packed.y >> 16));
    float3 texel = T6.SampleLevel(S2, uv, 0).xyz;
    float weight = texel.x * test;
    if (weight == 0) return 0;
    float factor = (weight * saturate(4.9999995f * (abs(n.z) - 0.4f))) * (1.0f - saturate(0.1f * (depth - 10.0f)));
    float threshold = f16tof32(T128.Load(496u + frameBias));
    float cutoff = mad(-0.95f, threshold >= 0 ? threshold : coverage, 1.0f);
    if (!(factor > 0) || factor < cutoff) return 0;

    float2 stepSize = camera.viewport.zw;
    float x = mad((1.5f + float(pixel.x)) * 2.0f, stepSize.x, -1.0f);
    float y = mad(1.0f - stepSize.y * (0.5f + float(pixel.y)), 2.0f, -1.0f);
    float x0 = mad((0.5f + float(pixel.x)) * 2.0f, stepSize.x, -1.0f);
    float y1 = mad(mad(-stepSize.y, 1.5f + float(pixel.y), 1.0f), 2.0f, -1.0f);
    float depthY = linearDepth(camera, T2.Load(int3(pixel + uint2(0, 1), 0)).x);
    float depthX = 0;
    if (camera.numerator != 0)
        depthX = linearDepth(camera, T2.Load(int3(pixel + uint2(1, 0), 0)).x);
    float3 dx = mad(depthX, mad(camera.x, x, mad(camera.y, y, camera.origin)), -world);
    float3 dy = mad(depthY, mad(camera.x, x0, mad(camera.y, y1, camera.origin)), -world);
    n = projectedNormal(dx, dy, mad(texel.yz, 2.0f, -1.0f), f16tof32(packed.y));
    return 0.5f;
}

float extrapolationError(float nearZ, float farZ, float center)
{
    return abs(((nearZ * farZ) * (1.0f / ((farZ * 2.0f) - nearZ))) - center);
}

// Pick the less discontinuous derivative on each axis. Only the depth
// fetches are clamped, the ray coordinates still use the true neighbor.
float3 depthNormal(Camera camera, uint2 pixel)
{
    int2 p = int2(pixel);
    int2 limit = max(int2(camera.viewport.xy - 1.0f), 0);
    int2 a = clamp(p - 2, 0, limit);
    int2 b = clamp(p - 1, 0, limit);
    int2 c = clamp(p + 1, 0, limit);
    int2 d = clamp(p + 2, 0, limit);
    int2 mid = clamp(p, 0, limit);
    float center = T1.Load(int3(p, 0)).x;
    float left = T1.Load(int3(b.x, mid.y, 0)).x;
    float right = T1.Load(int3(c.x, mid.y, 0)).x;
    float top = T1.Load(int3(mid.x, b.y, 0)).x;
    float bottom = T1.Load(int3(mid.x, c.y, 0)).x;
    bool useLeft = extrapolationError(left, T1.Load(int3(a.x, mid.y, 0)).x, center)
                 < extrapolationError(right, T1.Load(int3(d.x, mid.y, 0)).x, center);
    bool useTop = extrapolationError(top, T1.Load(int3(mid.x, a.y, 0)).x, center)
                < extrapolationError(bottom, T1.Load(int3(mid.x, d.y, 0)).x, center);

    float2 stepSize = camera.viewport.zw;
    float2 xy = float2(p) + 0.5f;
    float x = mad(xy.x * 2.0f, stepSize.x, -1.0f);
    float y = mad(xy.y * -2.0f, stepSize.y, 1.0f);
    float3 origin = linearDepth(camera, center) * (camera.origin + mad(camera.x, x, camera.y * y));
    float sx = useLeft ? -1.0f : 1.0f;
    float sy = useTop ? -1.0f : 1.0f;
    float u = mad((xy.x + sx) * 2.0f, stepSize.x, -1.0f);
    float v = mad((xy.y + sy) * -2.0f, stepSize.y, 1.0f);
    float3 rayX = camera.origin + mad(camera.x, u, camera.y * y);
    float3 rayY = camera.origin + mad(camera.y, v, camera.x * x);
    float3 dx = mad(sx * linearDepth(camera, useLeft ? left : right), rayX, -(sx * origin));
    float3 dy = mad(sy * linearDepth(camera, useTop ? top : bottom), rayY, -(sy * origin));
    float3 n = unitVector(mad(dy.zxy, dx.yzx, -(dy.yzx * dx.zxy)));
    return -unitVector(n);
}

// Whether applySurface can accept a pixel with this facing at all. Its weight is
// limits.z * limits.x times two factors in [0, 1], so it never exceeds the bound
// here. Most pixels fail on that alone, before the noise and the nine depths are
// read. The bound is a little wide: the exact test decides on what remains.
bool reachesSurface(float facing, float weight, float limit)
{
    float bound = min(1.0001f * abs(weight), 1.0f);
    return !(facing > max(1.0001f * (limit * bound), 0.0f));
}

bool applySurface(Camera camera, uint2 pixel, uint sceneBias, uint motionBias, float3 local,
                  float3 albedo, float3 response, float3 view, float facing, inout float3 normal)
{
    float2 velocity = T130.Load<float2>(160u + motionBias);
    float3 height = T130.Load<float3>(172u + motionBias);
    float time = T0.Load<float>(1544u + sceneBias);
    float4 limits = T0.Load<float4>(1684u + sceneBias);
    float4 blend = T0.Load<float4>(1700u + sceneBias);
    float2 tiling = T0.Load<float2>(1716u + sceneBias);
    float speed = mad(height.z - height.y, saturate(height.x * local.z), height.y);
    precise float2 uv = tiling.x * mad(-(time * (velocity * speed)), blend.w, local.xy);
    float noise = T4.SampleLevel(S3, float3(uv, 0), 0).x;
    float tone = scale(luminance(albedo) - blend.y, inverseRange(blend.z - blend.y));
    float gain = mad(1.0f - limits.w, saturate(2.7027028f * (peak(response) - 0.08f)), limits.w);
    float level = mad(tiling.y, mad(noise, 2.0f, -1.0f), mad(blend.x - 1.0f, saturate(tone), 1.0f) * gain);
    float3 n = depthNormal(camera, pixel);
    float weight = saturate(((limits.z * saturate(level)) * saturate(n.z)) * limits.x);
    if (!(facing <= saturate(limits.y * weight) && saturate(dot3(n, view)) <= weight)) return false;

    float t = T0.Load<float>(1724u + sceneBias) * (noise * noise);
    float3 target = unitVector(mad(t, view - n, n));
    precise float3 adjusted = mad(1.0f, target - normal, normal);
    normal = unitVector(adjusted);
    return true;
}

void main(noperspective float4 position : SV_Position)
{
    uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    uint base = userData[2].w;
    uint bit = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if ((userData[base + 2u].z & (1u << bit)) == 0u) discard;
    uint shifts = userData[base + 3u].x;
#else
    uint base = userData[2].z;
    uint shifts = userData[base + 2u].w;
#endif
    uint frameBias = (shifts & 3u) << 2;
    uint sceneBias = (shifts >> 28) & 12u;
    Camera camera = loadCamera(shifts & 12u);
    float2 center = float2(pixel) + 0.5f;
    float2 ndc = mad(camera.viewport.zw * center, float2(2, -2), float2(-1, 1));
    float3 ray = camera.origin + mad(camera.x, ndc.x, camera.y * ndc.y);
    float3 view = ray * -rsqrt(dot3(ray, ray));

    float4 source = U2[pixel];
    float4 encodedNormal = U0[pixel];
    uint3 bytes = uint3(255.0f * encodedNormal.yzw);
    float3 original = unpackOct(bytes.x | (bytes.y << 8) | (bytes.z << 16), false);
    float facing = saturate(dot3(original, view));
    uint surfaceBits = asuint(T7.Load(int3(pixel, 0)).y);
    uint layer = surfaceBits & 7u;
    uint materialByte = uint(255.0f * source.w);
    uint material = materialByte & 31u;
    uint flags = materialFlags[material];
    float2 strength = T0.Load<float2>(1208u + sceneBias);
    float4 tint = T0.Load<float4>(1080u + 16u * layer + sceneBias);

    // The coverage is the same for the whole draw. With the reach of the surface
    // it decides which of the reads and terms below a pixel needs.
    float gain = 0.50392157f - f16tof32(T128.Load(504u + frameBias) >> 16);
    float strengthBase = saturate(-0.02f * inverseRange(gain - 0.02f));
    float2 size = T0.Load<float2>(304u + sceneBias);
    float halfWidth = size.y * -0.5f;
    float edge = max(min(0.0f, halfWidth), min(max(0.0f, halfWidth), size.y * 0.5f));
    float inverse = 1.0f / (size.x * 0.5f);
    float floorValue = f16tof32(T128.Load(376u + frameBias));
    float fade = saturate(1.25f * ((-max(-edge, 0.0f) * inverse) + 1.0f));
    precise float coverage = saturate(strengthBase * mad(fade, 1.0f - floorValue, floorValue));
    bool covered = coverage > 0.02f;

    bool applyLayer = (surfaceBits & 136u) == 0 && (surfaceBits & 3u) != 1u && layer != 3u;
    float3 limits = T0.Load<float3>(1684u + sceneBias);
    bool eligible = applyLayer && ((material | layer) != 0u || !(materialByte & 128u) || layer == 2u)
                 && reachesSurface(facing, limits.z * limits.x, limits.y);
    bool writeColor = strength.x > 0 || tint.w > 0 || covered;
    bool writeResponse = strength.x > 0 || strength.y > 0;

    float depth = camera.numerator * (1.0f / (camera.offset - T2.Load(int3(pixel, 0)).x));
    float3 world = ray * depth;
    float3 local = world - asfloat(rootData[base + 12u].xyz);
    float3 rgb = float3(linearChannel(source.x), linearChannel(source.y), linearChannel(source.z));
    precise float3 mixed = (tint.w * (tint.xyz - rgb)) + rgb;
    float3 color = mixed;

    float4 stored = 0;
    float3 response = 0;
    [branch] if (strength.x > 0 || (applyLayer && (strength.y > 0 || covered || eligible)))
    {
        stored = U1[pixel];
        response = (stored.xyz * stored.xyz) * mad(-stored.xyz, stored.xyz, 2.0f);
        if ((flags & 44u) == 44u) response = response.xxx;
    }
    if (strength.x > 0)
    {
        float3 combined = saturate(color + response);
        response = strength.x * combined;
        color = saturate(1.0f - strength.x) * combined;
    }
    if (strength.y > 0)
        response = applyRamps(response, strength.y, facing, encodedNormal.x, sceneBias, frameBias);

    float amount = 0, flatten = 0, bias = 0;
    [branch] if (applyLayer && (covered || eligible)) layerParameters(flags, stored.w, amount, flatten, bias);
    float3 layerNormal = original;
    float alpha = 0;
    [branch] if (covered) layerNormal = unitVector(mad(-original, flatten, original));
    [branch] if (covered && layer != 2u)
    {
        float3 limits = T128.Load<float3>(432u + frameBias);
        uint packedLimit = asuint(limits.z);
        float k = saturate((peak(response) - 0.04f) * inverseRange(0.04f * f16tof32(packedLimit) - 0.04f));
        float baseWeight = (1.0f - k) * saturate(((1.0f - encodedNormal.x) - limits.y) * inverseRange(limits.x - limits.y));
        bool special = layer == 3u || layer == 4u;
        if (special && (flags & 16u)) baseWeight = mad(saturate(amount + amount), -baseWeight, baseWeight);
        if ((flags & 0x2400u) || ((flags & 1u) && flatten > 0)) baseWeight = 0;
        float blend = saturate(bias + ((flags & 8u) ? 1.0f : baseWeight));
        uint range = T128.Load(380u + frameBias);
        float farDistance = f16tof32(range);
        float nearDistance = f16tof32(range >> 16);
        float invRange = inverseRange(mad(farDistance, farDistance, -(nearDistance * nearDistance)));
        float dist = mad(-nearDistance, nearDistance, dot3(world, world));
        float falloff = max(0.0f, edge * -saturate(mad(-invRange, dist, 1.0f)));
        float attenuation = saturate(1.25f * mad(-falloff, inverse, 1.0f));
        float value = saturate(mad(1.0f - floorValue, attenuation, floorValue) * strengthBase);

        if ((surfaceBits & 3u) == 1u)
        {
            if (flags & 128u) alpha = gain * strengthBase;
            else if (flags & 1024u) alpha = 0;
            else if ((flags & 0x2000u) || (flags & 44u) == 44u)
            {
                float x = saturate(1.428571f * strengthBase);
                alpha = (mad(mad(x, 0.36f, -0.9f), x, 1.5f) * x) * gain;
            }
            else
            {
                float x = (flags & 8u) ? value : strengthBase;
                float f = mad(mad(x, 0.07f, 0.06f), x, 0.27f) * x;
                alpha = (flags & 8u) ? gain * f : layerAlpha(f, blend, gain, frameBias);
            }
        }
        else
        {
            float threshold = f16tof32(T128.Load(476u + frameBias) >> 16);
            if (blend < threshold && !(surfaceBits & 72u) && !special)
                alpha = applyProjection(camera, pixel, world, local, depth, strengthBase, frameBias, layerNormal);
            else
            {
                if (!(flags & 0x2480u))
                {
                    float2 curve = T128.Load<float2>(416u + frameBias);
                    float level = f16tof32(packedLimit >> 16);
                    float luma = mad(luminance(color), curve.x - curve.y, curve.y - level);
                    float w = ramp(value, T128.Load(444u + frameBias));
                    color *= mad(w, mad(luma, blend, level - 1.0f), 1.0f);
                }
                alpha = (flags & 8u) ? gain * coverage : layerAlpha(value, blend, gain, frameBias);
            }
        }
    }

    eligible = eligible && (!(amount > 0) || layer != 4u);
    float3 normal = original;
    bool changed = false;
    [branch] if (eligible)
        changed = applySurface(camera, pixel, sceneBias, (shifts >> 2) & 12u, local, color, response, view, facing, normal);
    float extra = stored.w;
    float normalAlpha = encodedNormal.x;
    if (changed)
    {
        // The accepted layer has unit opacity. Keep the original blend
        // operations for the values carried to the response channels.
        response = mad(1.0f, 1.0f - response, response);
        normalAlpha = mad(1.0f, 1.0f - normalAlpha, normalAlpha);
        material = 0;
        color = mad(-1.0f, color, color);
        alpha = mad(-1.0f, alpha, alpha);
    }
    if (writeColor || changed)
    {
        precise float3 encoded = float3(srgbChannel(color.x), srgbChannel(color.y), srgbChannel(color.z));
        U2[pixel] = float4(encoded, 0.003921569f * float((materialByte & 224u) | material));
    }
    if (changed)
    {
        uint bits = packOct(normal);
        U3[pixel] = updateMaterial(U3[pixel], flags, original, unpackOct(bits, true), extra);
        U0[pixel] = float4(normalAlpha, normalBytes(bits));
    }

    if (!(flags & 0x2480u) && (writeResponse || changed))
    {
        precise float2 yz = (flags & 44u) == 44u ? stored.yz : float2(encodeResponse(response.y), encodeResponse(response.z));
        U1[pixel] = float4(encodeResponse(response.x), yz, extra);
    }
    float4 mask = U4[pixel];
    mask.y = changed ? 1.0f : 0.0f;
    U4[pixel] = mask;
    if (!changed && covered)
        U5[pixel] = float4(normalBytes(packOct(layerNormal)), 1.0f - alpha);
}
