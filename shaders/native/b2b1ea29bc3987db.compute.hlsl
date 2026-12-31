// Native temporal resolve for 8x8 output tiles.
// BINDS: fa5a6bc03b9325fb
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo b2b1ea29bc3987db.compute.dxil shaders/native/b2b1ea29bc3987db.compute.hlsl
cbuffer UserData : register(b0) { uint4 ud[2]; };
cbuffer Lens : register(b128, space1) { float4 lens[15]; };
cbuffer Frame : register(b129, space1) { float4 size; uint4 flags; };
ByteAddressBuffer focus : register(t128, space1);
ByteAddressBuffer exposure : register(t129, space1);
ByteAddressBuffer previousExposure : register(t130, space1);
ByteAddressBuffer motionScale : register(t131, space1);

// Promotion ranks textures by use. Table 1 byte offsets for depth, current,
// history, velocity and reactive are 0x40, 0xc0, 0x60, 0x80 and 0xa0.
// Meter comes from table 0 at 0x240. Each descriptor occupies 0x20 bytes.
Texture2D<float4> depth : register(t0, space2);
Texture2D<float4> current : register(t1, space2);
Texture2D<float4> history : register(t2, space2);
Texture2D<float4> meter : register(t3, space2);
Texture2D<float4> velocity : register(t4, space2);
Texture2D<float4> reactive : register(t5, space2);
SamplerState filter0 : register(s0);
SamplerState filter1 : register(s1);

RWTexture2D<float4> color0 : register(u0, space2);
RWTexture2D<float4> color1 : register(u1, space2);
RWTexture2D<float4> packed0 : register(u2, space2);
RWTexture2D<float4> luminance : register(u3, space2);
RWTexture2D<float4> packed1 : register(u4, space2);

float luma(float3 c)
{
    return mad(asfloat(0x3d93a92a), c.b,
           mad(asfloat(0x3e59999a), c.r, asfloat(0x3f372474) * c.g));
}

// Keep the translator's zero-numerator cases even for infinite reciprocals.
float scale(float x, float r) { return x == 0 ? 0 : x * r; }
float3 scale3(float3 x, float r) { return select(x == 0, 0.0.xxx, x * r); }

float blurMask(float2 uv, float3 f)
{
    if (f.x >= f.z) return 0;
    // Limit precise to the depth calculation so later MADs can still fuse.
    precise float z = scale(lens[0].z, rcp(lens[0].w + (1 - depth.SampleLevel(filter1, uv, 0).x)));
    float4 bounds = lens[5];
    float2 strength = lens[9].xy;
    bool manual = asuint(lens[14].z) != 0;
    float radius = 0;
    if (!manual)
    {
        precise float invMm = rcp(1000.0 * z);
        float delta = scale(mad(1000.0, z, -f.z), invMm);
        float ratio = scale(f.x, rcp(f.z - f.x));
        precise float aperture = f.y * lens[10].z;
        // MAD with -0 keeps these products in order across the mask threshold.
        float coc = mad(aperture, delta, -0.0) * ratio;
        radius = lens[11].y * mad(0.5, mad(lens[13].w, clamp(coc, -1.0, 1.0), -0.0), -0.0);
    }
    if (manual || any(strength > 0))
    {
        float a = saturate(scale(z - bounds.x, rcp(bounds.y - bounds.x)));
        float b = saturate(scale(z - bounds.z, rcp(bounds.w - bounds.z)));
        float n = strength.x * mad(a * a, mad(-2.0, a, 3.0), -1.0);
        float h = (strength.y * (b * b)) * mad(-2.0, b, 3.0);
        radius = bounds.y > z ? (manual ? n : min(radius, n)) :
                 bounds.z < z ? (manual ? h : max(radius, h)) : radius;
    }
    return abs(clamp(radius, -23.0, 23.0)) < 0.5 ? 0 : 1;
}

float3 reconstruct(float2 uv)
{
    float2 base = floor(mad(size.xy, uv, -0.5));
    float2 t = mad(size.xy, uv, -(base + 0.5));
    float2 q = t * t;
    float2 d = mad(t, t, -t);
    float2 h = 0.5 * t;
    float2 left = mad(t, t, -0.5 * mad(t, q, t));
    float2 right = h * d;
    float2 mid = mad(-h, d, 1.0) - left;
    float2 w = 1.0 + mad(1.5, q * t, -2.5 * q);
    // Negate the rounded weight by sign bit. Otherwise DXC reassociates
    // mid - (1 + polynomial) and changes the history sample coordinates.
    float2 p = mad(mid + asfloat(asuint(w) ^ 0x80000000u), rcp(mid), base + 0.5);
    float2 inv = rcp(size.xy);
    float2 c = float2(scale(p.x, inv.x), scale(p.y, inv.y));
    float2 lo = (base - 0.5) * inv;
    float2 hi = (base + 2.5) * inv;

    float west = mid.y * left.x;
    float norm = mad(mid.x, mad(h.y, d.y, left.y), west);
    norm = mad(mid.y, mid.x, norm);
    norm = mad(mid.y, right.x, norm);
    float3 rgb = history.SampleLevel(filter0, float2(c.x, lo.y), 0).rgb * (mid.x * left.y);
    rgb = mad(history.SampleLevel(filter0, float2(lo.x, c.y), 0).rgb, west, rgb);
    rgb = mad(history.SampleLevel(filter0, c, 0).rgb, mid.y * mid.x, rgb);
    rgb = mad(history.SampleLevel(filter0, float2(hi.x, c.y), 0).rgb, mid.y * right.x, rgb);
    rgb = mad(history.SampleLevel(filter0, float2(c.x, hi.y), 0).rgb, mid.x * right.y, rgb);
    return scale3(rgb, rcp(norm));
}

float packColor(float3 rgb)
{
    float3 c = clamp(rgb, 0.0, 65408.0);
    float m = max(max(max(asfloat(0x37800000), c.r), c.g), c.b);
    uint e = (asuint(m) + 0x07804000u) & 0x7f800000u;
    uint3 bits = asuint(asfloat(e) + c);
    return asfloat(((e << 4) + 0x10000000u) | (bits.b << 18) | (bits.g << 9) | (bits.r & 511));
}

// Colour and weight of a texel lie side by side, so the driver can bring all four with one load.
// The masks stand apart: they say which of the sums below are wanted.
static const uint pitch = 12;
groupshared float4 texels[120];
groupshared float mask[120];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint shifts = ud[1].z;
    float2 expPair = asfloat(exposure.Load2(shifts & 12));
    float3 f = asfloat(focus.Load3(4 + ((shifts & 3) << 2)));
    float gain = meter.Load(int3(0,0,0)).x;
    int2 last = int2(size.xy) - 1;
    uint2 origin = group.xy * 8;
    [loop] for (uint i = lane; i < 100; i += 64)
    {
        uint2 xy = uint2(i % 10, i / 10);
        int2 pos = int2(origin + xy) - 1;
        uint2 pixel = max(min(0, last), min(max(0, last), pos));
        float2 uv = size.zw * (float2(pixel) + 0.5);
        float3 rgb = expPair.x * current.SampleLevel(filter0, uv, 0).rgb;
        uint index = xy.y * pitch + xy.x;
        mask[index] = blurMask(uv, f);
        texels[index] = float4(rgb, rcp(mad(luma(rgb), gain, 1.0)));
    }
    GroupMemoryBarrierWithGroupSync();

    uint2 local = uint2(lane & 7, ((lane >> 2) & 6) | (lane >> 5));
    uint2 pixel = origin + local;
    uint center = pitch + 1 + local.y * pitch + local.x;
    float4 s = float4(texels[center].rgb, mask[center]);
    float r = texels[center].w;
    float4 value = float4(scale3(s.rgb, r), r);
    float4 masked = float4(value.rgb * s.w, scale(s.w, r));
    float4 sum = value, squares = value * value;
    float4 selected = masked, selectedSq = masked * masked;
    float count = s.w;

    // Console LDS is transposed. Visit columns from left to right, center first.
    static const int offsets[8] = {-13, -1, 11, -12, 12, -11, 1, 13};
    [unroll] for (uint n = 0; n < 8; ++n) count += mask[center + offsets[n]];
    [branch] if (count > 0)
    {
        [unroll] for (uint k = 0; k < 8; ++k)
        {
            uint j = center + offsets[k];
            float4 t = texels[j];
            float4 v = float4(scale3(t.rgb, t.w), t.w);
            // A mask is 0 or 1, so the product is exact. Where the weight is no finite number and
            // the mask 0, selected.w is no number either, and none of the selected sums is used.
            precise float4 m = v * mask[j];
            sum.rgb = mad(t.w, t.rgb, sum.rgb);
            sum.w += t.w;
            squares = mad(v, v, squares);
            selected += m;
            selectedSq = mad(m, m, selectedSq);
        }
    }
    else
    {
        // All masks are 0: selected.w would be 0 or no number, so the plain sums are taken.
        [unroll] for (uint k = 0; k < 8; ++k)
        {
            float4 t = texels[center + offsets[k]];
            // Without scale3's zero case: it differs only beside a weight that is no finite number.
            // The sum of that channel is no number then, and the square of it is not seen.
            precise float4 v = float4(t.rgb * t.w, t.w);
            sum.rgb = mad(t.w, t.rgb, sum.rgb);
            sum.w += t.w;
            squares = mad(v, v, squares);
        }
    }

    bool useMask = count > 0 && selected.w > 0;
    float4 src = useMask ? masked : value;
    sum = useMask ? selected : sum;
    squares = useMask ? selectedSq : squares;
    float invCount = rcp(useMask ? count : 9.0);
    float4 mean = select(sum == 0, 0.0.xxxx, sum * invCount);
    float4 result = mean;
    float3 reference = 0;
    float2 uv = size.zw * (float2(pixel) + 0.5);
    float2 mv = velocity.SampleLevel(filter0, uv, 0).xy;
    float2 motion = asfloat(motionScale.Load2(76 + ((shifts >> 4) & 12)));
    float2 prev = mad(motion, mv, uv);
    if (all(prev > 0) && all(prev < 1) && flags.x == 0)
    {
        float3 rgb = asfloat(previousExposure.Load((shifts >> 2) & 12)) * reconstruct(prev);
        float a = rcp(mad(luma(rgb), gain, 1.0));
        float4 old = float4(scale3(rgb, a), a);
        float4 g = reactive.GatherRed(filter1, uv);
        float peak = max(max(max(g.x, g.y), g.z), g.w);
        float speed = saturate(0.1 * sqrt(mad(mv.x, mv.x, mv.y * mv.y)));
        float slope = asfloat(0x3d4cccd0);
        float blend = mad(peak, mad(speed, slope, -0.7), mad(speed, -slope, 0.95));
        float width = mad(-0.75, speed, 1.5);
        float4 sigma = sqrt(abs(mad(invCount, squares, -(mean * mean))));
        float4 upper = mad(sigma, width, mean);
        float4 lower = mad(invCount, sum, -(sigma * width));
        float4 clipped = max(min(old, lower), min(max(old, lower), upper));
        result = mad(clipped - src, blend, src);
        reference = useMask && count < 9 ? result.rgb : old.rgb;
    }

    float y = luma(result.rgb) * gain;
    luminance[pixel] = float4(y, luma(reference) * gain, y, y);
    float3 outColor = expPair.y * scale3(result.rgb, rcp(result.w));
    if (flags.z != 0)
    {
        float bits = packColor(outColor);
        packed0[pixel] = bits.xxxx;
        packed1[pixel] = bits.xxxx;
    }
    else
    {
        color0[pixel] = float4(outColor, 0);
        color1[pixel] = float4(outColor, 0);
    }
}
