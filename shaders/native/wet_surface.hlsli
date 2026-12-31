// What the pass for heat haze (0ae87df57872cddb) and those for weathered surfaces (weathering.hlsli) both have: where a pixel
// lies, which way the ground under it faces by the depths around it, and whether water can stand there at all.

// A driver may join a product with what is added to it, or multiply in another order, and the last bit hangs on that. Where
// form 0 keeps two steps apart, `held` does. `nought` is a word of the user data that is always 0, which no compiler knows.
// (`precise` would do it as well, but spreads to all a value and its branch are made of, and so to steps form 0 does join.)
static uint nought;
float held(float x) { return asfloat(asuint(x) | nought); }
float2 held2(float2 x) { return asfloat(asuint(x) | nought); }
float3 held3(float3 x) { return asfloat(asuint(x) | nought); }
float4 held4(float4 x) { return asfloat(asuint(x) | nought); }

float scale(float x, float k) { return select(x == 0.0f, 0.0f, x * k); }
float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(dot3(v, v), asfloat(0x00800000u))); }
float luminance(float3 c) { return mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)); }
float peak(float3 c) { return max(max(c.x, c.y), c.z); }

float inverseRange(float width)
{
    float k = 1.0f / width;
    return asfloat(select(isinf(k), asuint(k) & 0x7fffffffu, asuint(k)));
}

// Indexed by the low five bits of a material byte. The last two codes have nothing.
static const uint materialFlags[32] = {
    0u, 1u, 4u, 2u, 64u, 16u, 128u, 8u,
    0x1000u, 512u, 0x4000u, 0x8000u, 0x18000u, 5u, 0x8001u, 0x18001u,
    3u, 0x1001u, 12u, 44u, 10u, 1058u, 1570u, 576u,
    0x8040u, 0x8200u, 0x21000u, 0x21010u, 0x40000u, 0x2020u, 0u, 0u
};

struct Camera
{
    float3 x, y, origin;
    float4 viewport;
    float numerator, offset;
};

Camera loadCamera(ByteAddressBuffer view, uint bias)
{
    float4 a = view.Load<float4>(8u + bias);
    float4 b = view.Load<float4>(24u + bias);
    float3 c = view.Load<float3>(40u + bias);
    Camera camera;
    camera.numerator = a.x;
    camera.offset = a.y + 1.0f;
    camera.x = float3(a.z, b.y, c.x);
    camera.y = float3(a.w, b.z, c.y);
    camera.origin = float3(b.x, b.w, c.z);
    camera.viewport = view.Load<float4>(68u + bias);
    return camera;
}

float linearDepth(Camera camera, float z) { return scale(camera.numerator, 1.0f / (camera.offset - z)); }

float extrapolationError(float nearZ, float farZ, float center)
{
    return abs(held(held(nearZ * farZ) * held(1.0f / ((farZ * 2.0f) - nearZ))) - center);
}

// The way the ground faces, from the depths of the pixel and of the two on each side of it. On each axis it takes the side
// that goes on more evenly.
float3 depthNormal(Texture2D<float4> depths, Camera camera, uint2 pixel)
{
    int2 p = int2(pixel);
    int2 limit = max(int2(camera.viewport.xy - 1.0f), 0);
    int2 a = clamp(p - 2, 0, limit), b = clamp(p - 1, 0, limit);
    int2 c = clamp(p + 1, 0, limit), d = clamp(p + 2, 0, limit);
    int2 mid = clamp(p, 0, limit);
    float center = depths.Load(int3(p, 0)).x;
    float left = depths.Load(int3(b.x, mid.y, 0)).x;
    float right = depths.Load(int3(c.x, mid.y, 0)).x;
    float top = depths.Load(int3(mid.x, b.y, 0)).x;
    float bottom = depths.Load(int3(mid.x, c.y, 0)).x;
    bool useLeft = extrapolationError(left, depths.Load(int3(a.x, mid.y, 0)).x, center)
                 < extrapolationError(right, depths.Load(int3(d.x, mid.y, 0)).x, center);
    bool useTop = extrapolationError(top, depths.Load(int3(mid.x, a.y, 0)).x, center)
                < extrapolationError(bottom, depths.Load(int3(mid.x, d.y, 0)).x, center);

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
    // (Once more, as form 0 has it, with the squares added in another order.)
    return -n * rsqrt(max(dot3(n.yxz, n.yxz), asfloat(0x00800000u)));
}

// Water shows where a surface is seen at a flat enough angle: `facing` may be no more than a weight, times `limit`. The
// weight is `most` times two factors from 0 to 1, so here is a bound for it that needs none of the texels it is made of.
// It is a little wide, and the exact test decides on what remains.
bool mayBeWet(float facing, float most, float limit)
{
    float bound = min(1.0001f * abs(most), 1.0f);
    return !(facing > max(1.0001f * (limit * bound), 0.0f));
}
