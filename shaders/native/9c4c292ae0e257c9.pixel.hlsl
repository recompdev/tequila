// 9c4c292ae0e257c9, pixel. Projected decal, six G-buffer targets.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 9c4c292ae0e257c9.pixel.dxil shaders/native/9c4c292ae0e257c9.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 9c4c292ae0e257c9.quad-mask-pixel.dxil shaders/native/9c4c292ae0e257c9.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 5d0047155bd35ac8
#else
// BINDS: 06a36192e6f188fe
#endif

cbuffer User : register(b0) { uint4 userData[5]; }
cbuffer Root : register(b128, space1) { uint4 rootData[4096]; }
SamplerState S0 : register(s0);
SamplerState S1 : register(s1);
ByteAddressBuffer T128 : register(t128, space1);
ByteAddressBuffer T129 : register(t129, space1);
ByteAddressBuffer T0 : register(t0, space2);
ByteAddressBuffer T1 : register(t1, space2);
ByteAddressBuffer T2 : register(t2, space2);
ByteAddressBuffer T3 : register(t3, space2);
Texture2D<uint4> T4 : register(t4, space2);
Texture2D<float4> T5 : register(t5, space2);
Texture2D<float4> T6 : register(t6, space2);
Texture2D<float4> T7 : register(t7, space2);
Texture2D<float4> T8 : register(t8, space2);

struct Input
{
    noperspective float4 position : SV_Position;
    float4 unused1 : TEXCOORD1;
    float3 unused2 : TEXCOORD2;
    float4 ray : TEXCOORD3;
    nointerpolation float4 opacity : TEXCOORD4;
    nointerpolation float4 tint : TEXCOORD5;
    float3 unused6 : TEXCOORD6;
};

struct Targets
{
    float4 color : SV_Target0;
    float4 material : SV_Target1;
    float4 response : SV_Target2;
    float4 surface : SV_Target3;
    float4 normal : SV_Target4;
    float4 mask : SV_Target5;
};

uint address(uint offset, uint bias) { return min(offset, 0x7fffffc0u - bias) + bias; }
uint descriptor(uint word) { return min(word & 0x7ffffffu, 606782u); }
float scale(float x, float factor) { return x == 0.0f ? 0.0f : x * factor; }
float3 scale3(float3 v, float k) { return float3(scale(v.x, k), scale(v.y, k), scale(v.z, k)); }
float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float3 unitVector(float3 v) { return v * rsqrt(max(dot3(v, v), asfloat(0x00800000u))); }

float inverseRange(float width)
{
    float r = 1.0f / width;
    return isinf(r) ? abs(r) : r;
}

float3 sceneNormal(float3 bytes)
{
    uint3 rgb = uint3(255.0f * bytes);
    uint bits = rgb.x | (rgb.y << 8) | (rgb.z << 16);
    float2 xy = mad(0.0004884005f, float2(bits & 4095u, (bits >> 12) & 4095u), -1.0f);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float t = saturate(-z);
    return unitVector(float3(xy.x + (xy.x >= 0 ? -t : t), xy.y + (xy.y >= 0 ? -t : t), z));
}

float2 packNormal(float3 n)
{
    float k = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate(scale(n.z, -k));
    float2 bias = float2(scale(n.x, k) >= 0 ? fold : -fold, scale(n.y, k) >= 0 ? fold : -fold);
    uint2 q = uint2(mad(2047.5f, mad(n.xy, k, bias), 2047.5f));
    return float2(q.x & 255u, ((q.x | (q.y << 12)) >> 8) & 255u) * 0.003921569f;
}

// Keep the local and cell offsets separate when reconstructing a distant decal.
float localAxis(float origin, float view, float ray, float depth, int cell)
{
    float tile = trunc(0.03125f * origin);
    float local = mad(32.0f, tile, view + mad(depth, ray, -origin));
    return mad(-32.0f, tile - float(cell), local);
}

float3 distortion(uint record, uint bias, float seed, float2 uv)
{
    uint2 maps = T1.Load2(address(record, bias));
    float2 size0 = T1.Load<float2>(address(record + 8u, bias));
    float2 size1 = T1.Load<float2>(address(record + 16u, bias));
    float2 offset0 = T1.Load<float2>(address(record + 24u, bias));
    float2 range0 = T1.Load<float2>(address(record + 32u, bias));
    float2 offset1 = T1.Load<float2>(address(record + 40u, bias));
    float2 range1 = T1.Load<float2>(address(record + 48u, bias));
    float2 scale0 = T1.Load<float2>(address(record + 56u, bias));
    float2 scale1 = T1.Load<float2>(address(record + 64u, bias));
    float2 gain = T1.Load<float2>(address(record + 72u, bias));
    Texture2D<float4> weight = ResourceDescriptorHeap[descriptor(maps.y)];
    Texture2D<float4> noise = ResourceDescriptorHeap[descriptor(maps.x)];
    float mask = weight.Sample(S1, uv).x;

    // The sequence alternates full-width products and 24-bit operands.
    uint key = (asuint(seed) & 0xffffffu) * 0xc083c5u;
    uint a = key + 0x8173c048u;
    uint b = 0xe36b22d5u + ((a & 0xffffffu) * 0xc083c5u);
    b ^= b >> 12;
    uint c = mad(0xc083c5u, b & 0xffffffu, a ^ (a >> 12));
    uint d = mad(0xc083c5u, c & 0xffffffu, b);
    uint2 pair = uint2(c, d);
    float2 shifted = mad(5.9604645e-08f, float2((pair & 0xffffffu) ^ (pair >> 12)), uv);

    uint e = 0x3c6ef35fu + (((0x4cdf5a75u + key) & 0xffffffu) * 0xc083c5u);
    uint f = key + 0x55f63a9du;
    uint g = 0xea83a30au + (f & 0xffffffu) * (e & 0xffffffu);
    uint h = e + (f & 0xffffffu) * (g & 0xffffffu);
    uint j = 0x843d17d3u + (g & 0xffffffu) * (h & 0xffffffu);
    g ^= g >> 12;
    h ^= h >> 12;
    j ^= j >> 12;
    uint x = mad(g, j, f ^ (f >> 12)) & 0xffffffu;
    uint y = mad(x, h, g) & 0xffffffu;
    uint z = mad(x, y, h) & 0xffffffu;
    uint w = mad(y, z, j) & 0xffffffu;
    float4 random = mad(1.1920929e-07f, float4(x, y, z, w), -1.0f);
    float2 n0 = noise.Sample(S1, mad(range0, random.x, mad(shifted, scale0, offset0))).xy;
    float2 n1 = noise.Sample(S1, mad(range1, random.z, mad(shifted, scale1, offset1))).xy;
    float2 first = mad(n0, 2.0f, -1.0f) * mad(gain.x * size0, random.y, size0);
    float2 delta = mad(mad(n1, 2.0f, -1.0f), mad(gain.y * size1, random.w, size1), first);
    return float3(delta.x, -delta.y, mask);
}

float3 heightNormal(uint at, uint bias, float2 uv, float2 detail, float3 u, float3 v, float3 w, out float coverage)
{
    float4 parameters = T3.Load<float4>(min(at + bias, 0x7fffffc0u));
    float4 rect = T3.Load<float4>(min(at + 16u + bias, 0x7fffffc0u));
    Texture2D<float4> map = ResourceDescriptorHeap[descriptor(asuint(parameters.x))];
    uint width, height, levels;
    map.GetDimensions(0u, width, height, levels);
    float2 texel = 1.0f / float2(((uint2(width, height) - 1u) & 65535u) + 1u);
    float2 base = mad(rect.zw, uv, rect.xy);
    float3 samples = float3(map.Sample(S0, base).x, map.Sample(S0, base + float2(0, texel.y)).x,
                            map.Sample(S0, base + float2(texel.x, 0)).x);
    float t = saturate(1.0f - (-0.01f + parameters.y));
    float lo = max(0.5f, t) - 0.5f;
    float hi = min(1.0f, t + t);
    float k = saturate(parameters.z * 0.5f);
    float start = mad(k, mad(-2.0f, lo, hi), lo + lo);
    float end = mad(k, mad(lo, 2.0f, -hi), hi);
    if (start == end) start -= 0.01f;
    float extent = end - start;
    float3 heights = extent > 0 ? saturate(scale3(samples - start, 1.0f / extent)) : 0;
    coverage = heights.x;
    float2 slope = heights.xx - heights.zy;
    float2 q = mad(mad(slope, parameters.w, 0.5f), 2.0f, -1.0f);
    float2 blend = coverage * (1.0f - (detail + detail));
    float m = mad(q.x, blend.x, q.y * blend.y);
    float a = m + 2.0f;
    float3 r = unitVector(float3(mad(parameters.w * slope.x, a, -blend.x), mad(0.5f * a, q.y, -blend.y), 1.0f + m));
    float z = sqrt(max(0.0001f, mad(-r.x, r.x, mad(-r.y, r.y, 1.0f))));
    return unitVector(mad(v, r.y, mad(w, z, u * r.x)));
}

float3 ripple(uint at, uint bias, uint frameBias, float2 uv, float3 n, float3 u, float3 v, float3 w)
{
    float4 shape;
    float3 wave;
    uint limit = 0x7fffffc0u - bias;
    if (at <= limit - 24u)
    {
        shape = T2.Load<float4>(at + bias);
        wave = T2.Load<float3>(at + bias + 16u);
    }
    else
    {
        shape = float4(T2.Load<float>(address(at, bias)), T2.Load<float>(address(at + 4u, bias)),
                       T2.Load<float>(address(at + 8u, bias)), T2.Load<float>(address(at + 12u, bias)));
        wave = float3(T2.Load<float>(address(at + 16u, bias)), T2.Load<float>(address(at + 20u, bias)),
                      T2.Load<float>(address(at + 24u, bias)));
    }
    float2 d = uv - shape.xy;
    float r = sqrt(mad(d.x, d.x, d.y * d.y));
    float frequency = 10.0f * wave.y;
    float time = T128.Load<float>(1544u + frameBias);
    float phase = mad(frequency, r, -(time * wave.x));
    float strength = shape.w * saturate(scale(-r, 1.0f / shape.z) + 1.0f);
    float turns = mad(phase, 0.15915494f, -trunc(0.15915494f * phase));
    precise float s = ((-0.1f * wave.z) * (frequency * r)) * cos((turns - round(turns)) * 6.2831855f);
    float k = rsqrt(mad(s, s, 1.0f));
    float3 delta = mad(float3(u.y, v.y, w.y), scale(s, k), scale3(float3(u.z, v.z, w.z), k));
    return unitVector(mad(delta, strength, n));
}

float depthOffset(uint record, uint bias, uint frameBias, float channel, float depth, float3 n, float3 ray)
{
    float pivot = T0.Load<float>(address(record + 312u, bias));
    float high = T0.Load<float>(address(record + 320u, bias));
    float low = T0.Load<float>(address(record + 316u, bias));
    float a = scale(pivot - channel, 1.0f / pivot);
    float b = scale(channel - pivot, 1.0f / (1.0f - pivot));
    float value = pivot > channel ? 0.49411765f * a : mad(b, 0.5058824f, 0.49411765f);
    float4 limits = T128.Load<float4>(304u + frameBias);
    float2 curve = T128.Load<float2>(320u + frameBias);
    float x = saturate(inverseRange(limits.w - limits.z) * (depth - limits.z));
    float t = 1.0f - sqrt(abs(curve.x));
    float y = (curve.y - x) * (curve.x > 0.0f ? 1.0f / t : t);
    float fade = curve.y > x ? scale(curve.y * x, 1.0f / (y + x))
                             : mad((1.0f - curve.y) * (x - 1.0f), 1.0f / ((1.000001f - x) - y), 1.0f);
    float facing = max(0.17364f, mad(-n.z, ray.z, mad(n.x, -ray.x, -(n.y * ray.y))));
    float gain = mad(limits.y - limits.x, saturate(fade), limits.x);
    return (gain * (-0.49411765f + max(low, min(high, value)))) * (1.0f / facing);
}

float3 reorient(float3 axis, float3 scene, float3 detail, float strength)
{
    // Preserve the two-stage blend and the zero component rules at antipodal normals.
    float3 crossTerm = mad(scene.zxy, axis.yzx, -(axis.zxy * scene.yzx));
    float w = 1.0f + dot3(axis, scene);
    float k = rsqrt(w + w);
    float3 q = scale3(crossTerm, k);
    float s = scale(w, k);
    float a = mad(s, s, -dot3(q, q));
    float b = mad(w, k, s);
    float c = dot3(q, detail);
    float3 d = mad(q.yzx, detail.zxy, -(q.zxy * detail.yzx));
    float3 rotated = mad(a, detail, mad(mad(crossTerm, k, q), c, b * d));
    float3 halfNormal = mad(rsqrt(dot3(rotated, rotated)) * 0.5f, rotated, 0.5f);
    float3 base = mad(scene, 0.5f, 0.5f);
    float3 target = mad(detail, 0.5f, 0.5f);
    float3 change = mad(target - halfNormal, saturate(mad(strength, 2.0f, -1.0f)), halfNormal - base);
    return mad(change, saturate(strength + strength), base);
}

Targets main(Input input)
{
    uint2 pixel = uint2(input.position.xy);
#ifdef QUAD_MASK
    uint base = userData[4].x;
    uint bit = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if ((userData[base + 3u].w & (1u << bit)) == 0u) discard;
    uint shifts = userData[base + 4u].y;
#else
    uint base = userData[3].w;
    uint shifts = userData[base + 4u].x;
#endif
    uint record = userData[base + 2u].z * 384u;
    uint bias = (shifts >> 28) & 12u;
    uint frameBias = (shifts & 3u) << 2;
    uint4 origin = rootData[base + 13u];
    // Words that lie side by side and are needed at one place come in one read.
    // Those needed far apart stay apart: held that long they cost more than the read.
    float4 row336 = T0.Load<float4>(address(record + 336u, bias));
    float4 row352 = T0.Load<float4>(address(record + 352u, bias));
    float4 row368 = T0.Load<float4>(address(record + 368u, bias));
    float3 u = row336.xyz;
    float3 v = float3(row336.w, row352.xy);
    float3 axis = float3(row352.zw, row368.x);
    float2 span = row368.yz;
    float extent = row368.w;
    float ox = T0.Load<float>(address(record + 12u, bias));
    float oy = T0.Load<float>(address(record + 28u, bias));
    float oz = T0.Load<float>(address(record + 44u, bias));
    float3 scene = sceneNormal(T8.Load(int3(pixel, 0)).yzw);
    float z = T6.Load(int3(pixel, 0)).x;
    float4 curve = T128.Load<float4>(1312u + frameBias);
    float2 clip = T129.Load<float2>(8u + (shifts & 12u));
    float mapped = curve.w < z ? mad(curve.y, z, curve.z) : curve.x * z;
    float depth = scale(clip.x, 1.0f / ((clip.y + 1.0f) - mapped));
    float3 ray = scale3(input.ray.xyz, 1.0f / input.ray.w);
    float3 local;
    local.x = localAxis(ox, asfloat(origin.x), ray.x, depth, asint(origin.w << 16) >> 16);
    local.y = localAxis(oy, asfloat(origin.y), ray.y, depth, asint(origin.w) >> 16);
    local.z = mad(depth, ray.z, -(oz - asfloat(origin.z)));
    float2 plane = float2(dot3(u, local), mad(-v.z, local.z, mad(-v.x, local.x, -(v.y * local.y))));
    float2 projected = mad(plane, span, 0.5f);
    float slice = mad(dot3(axis, local), extent, 0.5f);
    bool outside = any(float3(projected, slice) < 0.0f);
    if (!outside)
    {
        float cutoff = T0.Load<float>(address(record + 192u, bias));
        uint flags = T4.Load(int3(pixel, 0)).y;
        outside = ((flags & 64u) != 0) | any(float3(projected, slice) > 1.0f) | (cutoff > dot3(axis, unitVector(scene)));
    }
    uint mode = T0.Load(address(record + 144u, bias));
    float zoom = T0.Load<float>(address(record + 196u, bias));
    bool flipX = (mode & 2u) != 0, flipY = (mode & 4u) != 0;
    float2 uv = float2(flipX ? 0.5f - span.x * plane.x : projected.x, flipY ? 0.5f - span.y * plane.y : projected.y);
    uv = mad(uv - 0.5f, zoom, 0.5f);
    outside = outside | any(uv < 0.0f) | any(uv > 1.0f);

    // The hardware retains discarded lanes as helpers for the following
    // implicit gradients. No wave vote or divergent early return is needed.
    if (outside) discard;

    float4 mapTile = T0.Load<float4>(address(record + 220u, bias));
    float2 mapUV = mad(mapTile.zw, uv, mapTile.xy);
    if (mode & 8u)
    {
        Texture2D<float4> warp = ResourceDescriptorHeap[descriptor(T0.Load(address(record + 288u, bias)))];
        float gain = T0.Load<float>(address(record + 184u, bias));
        float2 delta = mad(warp.Sample(S0, mapUV).xy, 2.0f, -1.0f);
        mapUV = mad(float2(-delta.x, delta.y), gain, mapUV);
    }
    if (mode & 1024u)
    {
        uint index = T0.Load(address(record + 296u, bias));
        float3 delta = distortion(index * 88u, (shifts >> 26) & 12u, ox, mapUV);
        mapUV = mad(delta.xy, delta.z, mapUV);
        projected = mad(delta.xy, delta.z, projected);
    }

    float4 surfaceTile = T0.Load<float4>(address(record + 236u, bias));
    float4 maskTile = T0.Load<float4>(address(record + 252u, bias));
    uint4 maps = T0.Load4(address(record + 268u, bias));
    Texture2D<float4> colorMap = ResourceDescriptorHeap[descriptor(maps.x)];
    Texture2D<float4> normals = ResourceDescriptorHeap[descriptor(maps.y)];
    Texture2D<float4> surfaceMap = ResourceDescriptorHeap[descriptor(maps.z)];
    Texture2D<float4> masks = ResourceDescriptorHeap[descriptor(maps.w)];
    Texture2D<float4> opacityMap = ResourceDescriptorHeap[descriptor(T0.Load(address(record + 292u, bias)))];
    float2 detail = normals.Sample(S0, mapUV).xy;
    float4 mask = masks.Sample(S0, mad(maskTile.zw, uv, maskTile.xy));
    float4 color = colorMap.Sample(S0, mapUV);
    float2 surface = surfaceMap.Sample(S0, mad(surfaceTile.zw, uv, surfaceTile.xy)).xy;
    float opacity = opacityMap.Sample(S0, mapUV).x;
    u = flipX ? -u : u;
    v = flipY ? v : -v;
    float2 xy = mad(detail, 2.0f, -1.0f);
    float nz = sqrt(max(0.0001f, mad(-xy.x, xy.x, mad(-xy.y, xy.y, 1.0f))));
    float3 normal = unitVector(mad(unitVector(axis), nz, mad(unitVector(u), xy.x, unitVector(v) * xy.y)));
    float threshold = T0.Load<float>(address(record + 204u, bias));
    if (!(threshold <= 0.0f))
    {
        float3 lit = T5.Load(int3(pixel, 0)).xyz;
        float floorValue = T0.Load<float>(address(record + 208u, bias));
        float luma = saturate(mad(0.0721f, lit.z, mad(0.2125f, lit.x, 0.7154f * lit.y)));
        float factor = saturate(scale(luma, 1.0f / threshold));
        color.xyz *= mad(factor, 1.0f - floorValue, floorValue);
    }
    if (mode & 1u)
    {
        uint index = T0.Load(address(record + 304u, bias));
        float coverage;
        normal = heightNormal(index * 32u, (shifts >> 22) & 12u, uv, detail, u, v, axis, coverage);
        color.w *= coverage;
    }

    if (mode & 512u)
    {
        uint index = T0.Load(address(record + 300u, bias));
        normal = ripple(index * 28u, (shifts >> 24) & 12u, frameBias, projected, normal, u, v, axis);
    }
    float alpha = color.w * input.opacity.w;
    float tintMask = mad(-(1.0f - mask.w), (mode & 256u) ? 1.0f : 0.0f, 1.0f);
    float3 tinted = color.xyz * mad(tintMask, input.tint.xyz - 1.0f, 1.0f);
    float normalStrength = T0.Load<float>(address(record + 172u, bias));
    float3 encoded = reorient(axis, scene, normal, normalStrength);
    precise float blend = (T0.Load<float>(address(record + 176u, bias)) * alpha) * opacity;
    precise float intensity = (T0.Load<float>(address(record + 168u, bias)) * alpha) * opacity;
    float gain = T128.Load<float>(308u + frameBias);
    float2 src = T7.Load(int3(pixel, 0)).xy;
    precise float displacement = gain * (mad(src.x, 5.759042f, -2.879521f) * abs(mad(src.x, 2.0f, -1.0f)));
    if (mode & 0x4000u)
    {
        float offsetZ = depthOffset(record, bias, frameBias, mask.z, depth, scene, ray);
        displacement = mad(1.0f - blend, displacement, blend * offsetZ);
    }
    precise float h = scale(displacement, 1.0f / (2.879521f * gain));
    float signedRoot = asfloat((asuint(h) & 0x80000000u) | (asuint(sqrt(abs(h))) & 0x7fffffffu));
    float shadow = saturate(-src.y);
    float2 ends = T0.Load<float2>(address(record + 212u, bias));
    float shading = mad(ends.x, intensity, max(mad(shadow, intensity, -shadow), src.y));
    float specular = saturate(mad(T0.Load<float>(address(record + 200u, bias)), 0.04f, 0.04f));
    float2 range = T128.Load<float2>(1728u + frameBias);
    float peak = max(max(tinted.x, tinted.y), tinted.z);
    float factor = -saturate(inverseRange(range.y - range.x) * (peak - range.x));
    float3 response = sqrt(1.0f - sqrt(mad(surface.x, -mad(factor, specular, tinted), mad(factor, specular, 1.0f))));
    Targets output;
    output.color = float4(saturate(1.0f - surface.x) * tinted, intensity);
    output.material = float4(1.0f - surface.y, packNormal(encoded), blend);
    output.response = float4(response, blend);
    output.surface = float4(saturate(mad(signedRoot, 0.5f, 0.5f)), shading, 1.0f, alpha > 0.0f ? 1.0f : 0.0f);
    output.normal = float4(encoded, alpha);
    output.mask = float4(0, 0, 0, ends.y * alpha);
    return output;
}
