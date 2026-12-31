// What the passes for weathered surfaces have in common that is about more than water (144249440a4b420e, b3fab6a7f39d1a6a).
// A file that includes this has declared: `weather`, `wind` and `scene`, `depths`, `film`, `noises`, `clamped` and `wrapped`.
#include "wet_surface.hlsli"

float3 linearColor(float3 c)
{
    return held3(select(0.04045f >= c, 0.07739938f * c, exp2(held3(2.4f * log2(0.94786733f * (0.055f + c))))));
}

float3 srgbColor(float3 c)
{
    return select(c > 0.0031308f, mad(exp2(held3(0.41666666f * log2(c))), 1.055f, -0.055f), 12.92f * c);
}

float3 unpackNormal(float4 texel)
{
    uint3 bytes = uint3(255.0f * texel.yzw);
    uint bits = bytes.x | (bytes.y << 8) | (bytes.z << 16);
    float2 xy = mad(0.00024420026f * float2(bits & 4095u, (bits >> 12) & 4095u), 2.0f, -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    return unitVector(float3(xy.x + select(xy.x >= 0.0f, -t, t), xy.y + select(xy.y >= 0.0f, -t, t), z));
}

float3 packNormal(float3 n)
{
    float inverse = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(scale(n.z, -inverse));
    float2 bias = float2(select(scale(n.x, inverse) >= 0.0f, fold, -fold), select(scale(n.y, inverse) >= 0.0f, fold, -fold));
    uint2 q = uint2(mad(2047.5f, mad(n.xy, inverse, bias), 2047.5f));
    uint bits = q.x | (q.y << 12);
    return 0.003921569f * float3(bits & 255u, (bits >> 8) & 255u, (bits >> 16) & 255u);
}

float3 encodeResponse(float3 value) { return sqrt(1.0f - sqrt(1.0f - value)); }

float ramp(float value, uint packed)
{
    float start = f16tof32(packed);
    return saturate(scale(value - start, inverseRange(f16tof32(packed >> 16) - start)));
}

// The colours of a thin film of water on the surface.
float3 filmed(float3 response, float amount, float facing, float gloss, uint sceneBias, uint weatherBias)
{
    float a = 1.0f - facing;
    float b = sqrt(max(0.0f, mad(-0.82644624f, mad(-facing, facing, 1.0f), 1.0f)));
    float width = mad(2.25f, saturate(1.0f - gloss), 2.25f * scene.Load<float>(1216u + sceneBias));
    float uv = 0.33333334f * held(width * b);
    float3 low = mad(film.SampleLevel(clamped, float2(uv, 0), 0).xyz, 2.0f, -1.0f);
    float3 high = mad(film.SampleLevel(clamped, float2(uv, 1), 0).xyz, 2.0f, -1.0f);
    float a2 = a * a;
    float a4 = a2 * a2;
    float f = mad(0.002267575f, mad(-a, a4, 1.0f), a * a4);
    float g = 1.0f - b;
    float g2 = g * g;
    float3 base = mad(1.0f - response, g * (g2 * g2), response);
    float3 middle = sqrt(f * base);
    float t = 1.0f - f;
    float3 x = held3(held3(base * (t * t)) * (1.0f / mad(-f, base, 1.0f)));
    float3 y = middle * (x - t);
    float3 c = mad(middle * y, high + high, mad(y, low + low, x + f));
    float3 rgb;
    rgb.x = mad(-0.4706338f, c.z, mad(-0.9000405f, c.y, 2.3706744f * c.x));
    rgb.y = mad(0.0885814f, c.z, mad(1.4253036f, c.y, -0.513885f * c.x));
    rgb.z = mad(1.0093968f, c.z, mad(-0.0146949f, c.y, 0.0052982f * c.x));
    float k = saturate((0.33333334f * width) * (1.0f / weather.Load<float>(324u + weatherBias)));
    float gain = amount * held(held(k * k) * mad(-2.0f, k, 3.0f));
    return mad(saturate(rgb) - response, gain, response);
}

// What the response's last channel says of a layer the surface has of its own.
void ownLayer(uint flags, float extra, out bool thick, out float amount, out float flatten, out float bias)
{
    uint byteValue = uint(255.0f * extra);
    amount = flatten = bias = 0.0f;
    thick = false;
    if (flags & 1u)
        flatten = (flags & 0x10002u) != 0u ? 0.06666667f * float(byteValue & 15u) : extra;
    else if ((flags & 0x21010u) == 0x21010u)
    {
        amount = 0.06666667f * float((byteValue >> 4) & 15u);
        thick = true;
    }
    else if ((flags & 0x8040u) != 0x8040u && !(flags & 0x7200u))
    {
        if (flags & 144u)
        {
            amount = extra;
            thick = (flags & 16u) != 0u;
        }
        else if (flags == 0u)
            bias = mad(extra, 2.0f, -1.0f);
        else
        {
            amount = max(0.0f, extra);
            thick = extra > 0.0f;
        }
    }
}

// Standing water: whether it covers the pixel, and the way its top faces.
bool standing(uint2 pixel, Camera camera, uint sceneBias, uint windBias, float3 place, float3 albedo, float3 response, float3 view,
              float facing, inout float3 normal)
{
    float2 velocity = wind.Load<float2>(160u + windBias);
    float3 height = wind.Load<float3>(172u + windBias);
    float time = scene.Load<float>(1544u + sceneBias);
    float4 limits = scene.Load<float4>(1684u + sceneBias);
    float4 blend = scene.Load<float4>(1700u + sceneBias);
    float2 tiling = scene.Load<float2>(1716u + sceneBias);
    float speed = mad(height.z - height.y, saturate(height.x * place.z), height.y);
    float2 uv = tiling.x * mad(-(time * held2(velocity * speed)), blend.w, place.xy);
    float noise = noises.SampleLevel(wrapped, float3(uv, 0), 0).x;
    float tone = saturate(scale(luminance(albedo) - blend.y, inverseRange(blend.z - blend.y)));
    float gain = mad(1.0f - limits.w, saturate(2.7027028f * (peak(response) - 0.08f)), limits.w);
    float level = mad(tiling.y, mad(noise, 2.0f, -1.0f), mad(blend.x - 1.0f, tone, 1.0f) * gain);
    float3 n = depthNormal(depths, camera, pixel);
    float weight = saturate(((limits.z * saturate(level)) * saturate(n.z)) * limits.x);
    if (!and(facing <= saturate(limits.y * weight), saturate(dot3(n, view)) <= weight)) return false;

    float t = scene.Load<float>(1724u + sceneBias) * (noise * noise);
    float3 top = held3(unitVector(mad(t, view - n, n)));
    normal = unitVector(held3(top - normal) + normal);
    return true;
}
