// BINDS: 6243898db34608ec
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect 321d411b20a35ef9.mesh.hlsl -Fo 321d411b20a35ef9.mesh.dxil

// Meshlet decoding, vegetation deformation and triangle export.
//
// What the wind does to a plant is the same for all of its vertices: the wind at two heights, the fade, the map and the noise of the
// plant as a whole. The first lanes of a group work that out and hand it on through the memory of the group (airOf). The other lanes
// begin with the layers of their own vertex (shiftOf).

cbuffer CB0 : register(b0, space0) { uint4 root[5]; };
SamplerState smp0 : register(s0, space0);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer vertexData : register(t3, space1);
ByteAddressBuffer windData : register(t128, space1);
Texture1D<float4> tex3 : register(t3, space2);
Texture3D<float4> tex11 : register(t11, space2);
Texture3D<float4> tex5 : register(t5, space2);
Texture3D<float4> tex6 : register(t6, space2);
Texture3D<float4> tex9 : register(t9, space2);
Texture3D<float4> tex8 : register(t8, space2);
Texture2D<float4> tex10 : register(t10, space2);
Texture2D<float4> tex7 : register(t7, space2);
ByteAddressBuffer gusts : register(t1, space2);
Texture2D<float4> tex4 : register(t4, space2);
ByteAddressBuffer volumes : register(t0, space2);
Texture2D<float4> tex2 : register(t2, space2);

// Three bits select one of eight wind profiles. Pack the four curves by profile.
static const uint4 windProfiles[8] = {
    uint4(0x3e633333u, 0x3f41080bu, 0x3ee33333u, 0x4041080bu),
    uint4(0x3eaa4a8cu, 0x3ecc3fc4u, 0x3f2a4a8cu, 0x3fcc3fc4u),
    uint4(0x3ebfc7c5u, 0x3e0488c6u, 0x3f3fc7c5u, 0x3f0488c6u),
    uint4(0x3ebac92au, 0x3cc955b4u, 0x3f3ac92au, 0x3dc955b4u),
    uint4(0x3e99999au, 0x00000000u, 0x3f19999au, 0x00000000u),
    uint4(0x3e6147aeu, 0xbc23d70au, 0x3ee147aeu, 0xbd23d70au),
    uint4(0x3df5c28fu, 0xbca3d70au, 0x3e75c28fu, 0x3da3d70au),
    uint4(0x00000000u, 0x00000000u, 0x00000000u, 0x00000000u),
};

uint byteSize(ByteAddressBuffer data)
{
    uint bytes;
    data.GetDimensions(bytes);
    return bytes;
}

uint2 textureSize(Texture2D<float4> data)
{
    uint w, h, levels;
    data.GetDimensions(0, w, h, levels);
    return uint2(w, h);
}

// Both deformation evaluations use the same record layouts. The two lists
// are capped at 256 entries, so even 255 * 144 + 143 + 12 fits a raw offset.
// Keep ties in record order when choosing the largest signed gust vectors.
float3 applyGusts(float3 p, float3 prior, uint shifts, SamplerState state)
{
    uint base = (shifts & 3u) << 2u;
    float4 warp = windData.Load<float4>(base + 184u);
    float3 flow = windData.Load<float3>(base + 200u);
    float3 gains = windData.Load<float3>(base + 212u);
    float3 scale = gains * tex10.SampleLevel(state, flow.z * (p.xy - flow.xy), 0.0f).xyz;
    uint count = min(windData.Load(base + 284u), 256u);
    float3 peaks = 0.0f;
    float3 axis = 0.0f;
    if (count != 0u)
    {
        float3 field = tex7.SampleLevel(state, warp.z * (p.xy - warp.xy), 0.0f).xyz;
        float2 drift = warp.w * mad(field.xy, 2.0f, -1.0f);
        float len2 = mad(field.z, field.z, mad(field.x, field.x, field.y * field.y));
        float3 unit = select(field == 0.0f, 0.0f, rsqrt(len2) * field);
        unit = select(len2 > 0.001f, unit, float3(0, 0, 0));

        [loop] for (uint i = 0u; i < count; ++i)
        {
            uint at = ((shifts >> 26u) & 12u) + i * 60u;
            float4 origin = gusts.Load<float4>(at);
            float4 row0 = gusts.Load<float4>(at + 16u);
            float4 row1 = gusts.Load<float4>(at + 32u);
            float2 factors = gusts.Load<float2>(at + 52u);
            float3 d = p - origin.xyz;
            d.xy += drift;
            float u = mad(row1.w, d.z, mad(row1.y, d.x, row1.z * d.y));
            float v = mad(-row0.y, d.z, -mad(origin.w, d.x, row0.x * d.y));
            float3 gust = (factors.y * scale) * tex4.SampleLevel(state, factors.x * float2(u, v), 0.0f).xyz;
            peaks.xy = max(peaks.xy, gust.xy * unit.xy);
            peaks.z = max(peaks.z, select(gust.z == 0.0f, 0.0f, gust.z * unit.z));
            float3 candidate = float3(row0.zw, row1.x);
            axis = select(abs(candidate) > abs(axis), candidate, axis);
        }
    }
    return mad((peaks.y + peaks.x) + peaks.z, axis, prior);
}

float3 volumeWind(float3 p, float ground, uint count, uint shifts, SamplerState state)
{
    float3 sum = 0.0f;
    [loop] for (uint i = 0u; i < min(count, 256u); ++i)
    {
        uint at = ((shifts >> 28u) & 12u) + i * 144u;
        float4 info = volumes.Load<float4>(at + 128u);
        float3 origin = volumes.Load<float3>(at);
        float2 scale = volumes.Load<float2>(at + 24u);
        float2 uv = float2(scale.x * (p.x - origin.x), mad(-(p.y - origin.y), scale.y, 1.0f));
        Texture2D<float4> field = ResourceDescriptorHeap[min(asuint(info.w) & 0x07ffffffu, 606782u)];
        float3 raw = field.SampleLevel(state, uv, info.y * (p.z - origin.z)).xyz;
        float3 lo = volumes.Load<float3>(at + 64u);
        float3 inv = volumes.Load<float3>(at + 80u);
        float3 start = volumes.Load<float3>(at + 96u);
        float3 span = volumes.Load<float3>(at + 112u);
        float3 d = mad(saturate((raw - lo) * inv), span, start);
        uint mode = asuint(info.z);
        if (mode == 1u || mode == 2u)
        {
            float len2 = mad(d.x, d.x, d.y * d.y);
            if (mode == 2u) len2 = mad(d.z, d.z, len2);
            float invLen = select(0.0001f < len2, rsqrt(len2), 0.0f);
            d.xy = select(d.xy == 0.0f, 0.0f, invLen * d.xy);
            if (mode == 2u) d.z = select(d.z == 0.0f, 0.0f, invLen * d.z);
        }

        // Two vector reads cover all seven consecutive blend coefficients.
        float3 gain = volumes.Load<float3>(at + 36u);
        float4 height = volumes.Load<float4>(at + 48u);
        float above = saturate(((p.z - ground) - height.z) * height.w);
        float below = saturate((height.x + (ground - p.z)) * height.y);
        float weight = info.x * select(1.0f > above, 1.0f, 0.0f);
        float lateral = select(0.0f < above, gain.y * above, gain.x * below);
        sum.xy = mad(lateral * d.xy, weight, sum.xy);
        sum.z = mad((gain.z * d.z) * (1.0f - max(above, below)), weight, sum.z);
    }
    return sum;
}

// Reconstruct the height and slope from the same four gathered terrain samples.
// The two coordinates use the low 16 bits of each dimension minus one.
float3 terrainWind(float3 p, uint shifts, uint sceneTable, SamplerState state)
{
    uint view = descriptors.Load(sceneTable + 588u);
    Texture2D<float4> heights = ResourceDescriptorHeap[min(view & 0xfffffffu, 999999u)];
    uint2 size = ((textureSize(heights) - 1u) & 65535u) + 1u;
    uint base = (shifts & 3u) << 2u;
    float3 origin = windData.Load<float3>(base + 236u);
    float3 scale = windData.Load<float3>(base + 256u);
    float3 slope = windData.Load<float3>(base + 268u);
    float2 uv = float2(scale.y * (p.x - origin.x), mad(-(p.y - origin.y), scale.z, 1.0f));
    float4 h = heights.GatherRed(smp0, uv);
    float2 t = frac(mad(float2(size), uv, -0.5f));
    t = select(t >= 1.0f, 0.99999994f, t);

    float dx = h.z - h.w;
    float dy = h.x - h.w;
    float top = mad(dx, t.x, h.w);
    float bottom = mad(h.y - h.x, t.x, h.x);
    float ground = mad(scale.x, mad(bottom - top, t.y, top), origin.z);
    float sx = slope.x + slope.x;
    float sy = slope.y + slope.y;
    float nx = sy * mad(mad(slope.z, h.y, mad(-slope.z, dx, -(slope.z * h.x))), t.y, slope.z * dx);
    float ny = (slope.x * -2.0f) * mad(slope.z * ((h.y - h.z) - dy), t.x, slope.z * dy);
    float nz = -(sy * sx);
    float invLen = rsqrt(mad(nz, nz, mad(nx, nx, ny * ny)));
    float3 n = float3(nx, ny, nz);
    n = select(n == 0.0f, 0.0f, invLen * n);

    float4 flow = windData.Load<float4>(base + 160u);
    float2 range = windData.Load<float2>(base + 176u);
    float strength = mad(range.y - range.x, saturate(flow.w * p.z), range.x);
    float3 wind = volumeWind(p, ground, windData.Load(base), shifts, state) + flow.xyz * strength;
    float projection = -mad(n.z, wind.z, mad(n.x, wind.x, n.y * wind.y));
    float3 tangent = mad(n, projection, wind);
    float len2 = mad(tangent.z, tangent.z, mad(tangent.x, tangent.x, tangent.y * tangent.y));
    float3 unit = select(tangent == 0.0f, 0.0f, rsqrt(len2) * tangent);
    float speed = sqrt(mad(wind.z, wind.z, mad(wind.y, wind.y, wind.x * wind.x)));
    float3 gain = windData.Load<float3>(base + 224u);
    float weight = gain.z * saturate((gain.x + (ground - p.z)) * gain.y);
    return mad(weight, select(len2 > 0.001f, unit * speed, float3(0, 0, 0)) - wind, wind);
}

// Sample each height separately. Preserve the two rounding paths for texture
// coordinates and the fused edge tests at the boundaries of each volume.
float3 sampleWind(float3 p, float blendScale, uint flags, uint shifts, uint sceneTable,
                  SamplerState state, SamplerState gustSampler)
{
    uint base = (shifts & 3u) << 2u;
    bool alternate = (flags & 4u) != 0u;
    uint field = base + (alternate ? 488u : 296u);
    float3 origin = windData.Load<float3>(field);
    float3 scale = windData.Load<float3>(field + 36u);
    float factor = windData.Load<float>(field + 52u);
    float3 local = scale * (p - origin);
    float3 edge = abs(mad(local, factor, -0.5f));
    float3 wind = 0.0f;
    float blend = 0.0f;
    float weight = 0.0f;
    if (all(edge <= 0.5f))
    {
        float3 uvw = factor * local;
        float border = max(max(edge.x, edge.y), edge.z) - 0.5f;
        weight = saturate((alternate ? -10.0f : -5.0f) * border);
        if (alternate)
        {
            float4 sampleValue = tex11.SampleLevel(state, uvw, 0.0f);
            wind = sampleValue.xyz;
            blend = saturate(sampleValue.w * blendScale);
        }
        else
        {
            wind = tex5.SampleLevel(state, uvw, 0.0f).xyz;
            if ((flags & 2u) != 0u && blendScale > 0.0f)
            {
                float opacity = tex6.SampleLevel(state, uvw, 0.0f).x;
                float bias = windData.Load<float>(base + 96u);
                float limit = windData.Load<float>(base + 372u);
                float speed = sqrt(mad(wind.z, wind.z, mad(wind.x, wind.x, wind.y * wind.y)));
                float power = rcp(clamp(mad(-speed, rcp(limit), 2.0f - bias), 0.001f, 1.0f));
                float attenuation = log2(1.0f - opacity);
                float exponent = select(attenuation == 0.0f || power == 0.0f, 0.0f, attenuation * power);
                blend = saturate((1.0f - exp2(exponent)) * blendScale);
            }
        }
    }

    if (blend > 0.0f)
    {
        float gain = windData.Load<float>(base + 292u);
        origin = windData.Load<float3>(base + 584u);
        scale = windData.Load<float3>(base + 620u);
        factor = windData.Load<float>(base + 636u);
        float3 target = gain * tex9.SampleLevel(state, factor * (scale * (p - origin)), 0.0f).xyz;
        return mad(target - wind, blend, wind);
    }
    if (weight < 1.0f)
    {
        origin = windData.Load<float3>(base + 392u);
        scale = windData.Load<float3>(base + 428u);
        factor = windData.Load<float>(base + 444u);
        local = factor * (p - origin);
        edge = abs(mad(local, scale, -0.5f));
        if (all(edge <= 0.5f))
        {
            float3 other = tex8.SampleLevel(state, scale * local, 0.0f).xyz;
            float4 flow = windData.Load<float4>(base + 160u);
            float2 range = windData.Load<float2>(base + 176u);
            float gain = windData.Load<float>(base + 288u);
            float strength = mad(range.y - range.x, saturate(flow.w * p.z), range.x);
            float3 delta = mad(-strength, flow.xyz, other);
            wind = mad(mad(-delta, gain, mad(-strength, flow.xyz, wind)), weight,
                       mad(gain, delta, flow.xyz * strength));
            weight = saturate(-10.0f * (max(max(edge.x, edge.y), edge.z) - 0.5f));
        }
    }
    if (weight < 1.0f || !alternate)
        wind = applyGusts(p, wind, shifts, gustSampler);
    if (weight < 1.0f)
    {
        float3 ground = terrainWind(p, shifts, sceneTable, state);
        wind = mad(wind - ground, weight, ground);
    }
    return wind;
}

// Keep the two separately rounded terms in the packed attribute conversions.
float4 unpackWeights(uint packed)
{
    uint4 bytes = (packed >> uint4(0, 8, 16, 24)) & 255u;
    precise float4 weights = float4(bytes) * 0.00390625f + float4(bytes) * 1.5318628e-05f;
    return select(bytes == 255u, 1.0f, weights);
}

uint2 unpackUV(uint packed, float scale)
{
    int2 value = asint(uint2(packed << 16u, packed)) >> 16;
    float2 mag = float2(abs(value));
    precise float2 uv = mag * 3.0517578e-05f + mag * 9.31351e-10f;
    uv = select(abs(value) >= 32767, 1.0f, uv);
    return asuint(scale * select(value < 0, -uv, uv));
}

uint streamAddress(uint format, uint index)
{
    return mad((format >> 3u) & 60u, index, (format >> 7u) & 0x01fffffcu);
}

// Bone rows are stored in X, Y, Z order. The first influence starts the
// product, and each remaining nonzero influence contributes one FMad.
struct Bone
{
    float4 x, y, z;
};

Bone readBone(ByteAddressBuffer data, uint base, uint first, uint index)
{
    uint at = (first + (index & 4095u)) * 48u;
    uint limit = 0x7fffffc0u - base;
    Bone b;
    b.x = data.Load<float4>(base + min(at, limit));
    b.y = data.Load<float4>(base + min(at + 16u, limit));
    b.z = data.Load<float4>(base + min(at + 32u, limit));
    return b;
}

void addBone(inout Bone sum, Bone b, float weight)
{
    sum.x = mad(b.x, weight, sum.x);
    sum.y = mad(b.y, weight, sum.y);
    sum.z = mad(b.z, weight, sum.z);
}

float3 skinPosition(ByteAddressBuffer data, uint base, uint first, uint4 joints, float4 weights, float3 p)
{
    Bone b = readBone(data, base, first, joints.x);
    b.x *= weights.x;
    b.y *= weights.x;
    b.z *= weights.x;
    if (weights.y > 0.0f)
    {
        addBone(b, readBone(data, base, first, joints.y), weights.y);
        if (weights.z > 0.0f)
        {
            addBone(b, readBone(data, base, first, joints.z), weights.z);
            if (weights.w > 0.0f)
                addBone(b, readBone(data, base, first, joints.w), weights.w);
        }
    }
    float3 x = float3(b.x.x, b.y.x, b.z.x);
    float3 y = float3(b.x.y, b.y.y, b.z.y);
    float3 z = float3(b.x.z, b.y.z, b.z.z);
    return mad(z, p.z, mad(y, p.y, x * p.x)) + float3(b.x.w, b.y.w, b.z.w);
}

// A descriptor can point near the raw-view boundary. Only combine the
// four scalar reads when no component would be clamped or wrap around.
uint4 layerParams(ByteAddressBuffer data, uint base, uint record)
{
    uint limit = 0x7fffffc0u - base;
    uint at = record + 12u;
    if (at <= min(limit, ~base) && min(limit, ~base) - at >= 12u)
        return data.Load4(base + at);
    return uint4(data.Load(base + min(at, limit)), data.Load(base + min(at + 4u, limit)),
                 data.Load(base + min(at + 8u, limit)), data.Load(base + min(at + 12u, limit)));
}

struct Vertex
{
    float4 position : SV_Position;
    float3 tex0 : TEXCOORD0;
    float2 uv : TEXCOORD1;
};

// A word of a table names a buffer: a place in the heap with a small shift, or a byte offset in the one that holds them all.
uint slotOf(uint view) { return min(select(asint(view) < 0, 606783u, view & 0xfffffffu), 999999u); }
uint baseOf(uint view) { return select(asint(view) < 0, view << 4u, (view >> 26u) & 12u); }
uint constantsOf(uint view) { return select(asint(view) < 0, view << 4u, 0u); }

// The title adds y, x, z here and x, y, z there. The order decides the last bit.
float sumOf(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float rowOf(float3 a, float3 b) { return mad(a.z, b.z, mad(a.y, b.y, a.x * b.x)); }
float3 scaled(float3 v, float by) { return select(v == 0.0f, 0.0f, v * by); }

// Byte offsets of the tables, the shifts of the bound views and the kind of the mesh.
struct Tables { uint mesh, scene, stream, bits, kind; };

// Where an instance stands, seen from the tile of the camera.
struct Place { float4 x, y, z; uint word; float3 at, eye; float2 tile; };

Place placeOf(uint instance, Tables t)
{
    Place p;
    uint rowsView = descriptors.Load(t.mesh + 12u);
    uint eyeView = descriptors.Load(t.mesh + 48u);
    ByteAddressBuffer rows = ResourceDescriptorHeap[slotOf(rowsView)];
    ByteAddressBuffer eyes = ResourceDescriptorHeap[slotOf(eyeView)];
    uint at = (instance << 6u) + baseOf(rowsView);
    p.x = rows.Load<float4>(min(at, 0x7fffffc0u));
    p.y = rows.Load<float4>(min(at + 16u, 0x7fffffc0u));
    p.z = rows.Load<float4>(min(at + 32u, 0x7fffffc0u));
    p.word = rows.Load(min(at + 60u, 0x7fffffc0u));
    float4 eye = eyes.Load<float4>(constantsOf(eyeView) + 208u);
    p.eye = eye.xyz;
    p.tile = float2(float(asint(asuint(eye.w) << 16u) >> 16), float(asint(eye.w) >> 16));
    float2 whole = float2(trunc(0.03125f * p.x.w), trunc(0.03125f * p.y.w));
    p.at = float3(mad(32.0f, whole.x - p.tile.x, mad(-32.0f, whole.x, p.x.w - eye.x)),
                  mad(32.0f, whole.y - p.tile.y, mad(-32.0f, whole.y, p.y.w - eye.y)), p.z.w - eye.z);
    return p;
}

// Numbers of 24 bits, each drawn from the one before.
uint drawn(uint from, uint add) { return mad(0xc083c5u, from & 0xffffffu, add); }
uint folded(uint a) { return (a >> 12u) ^ a; }

struct Noise { float2 at, way; uint next; };

Noise noiseOf(uint seed, float2 start)
{
    uint a = drawn(seed, 0x3c6ef35fu), b = drawn(a, 0x3c6ef35fu), c = drawn(b, a), d = folded(drawn(c, b));
    uint e = drawn(d, folded(c)), f = drawn(e, d), first = folded(e) & 0xffffffu;
    Noise n;
    n.at = 5.9604645e-08f * (float2(float(first), float((0xffffffu & f) ^ (f >> 12u))) + start);
    a = drawn(first, 0x3c6ef35fu);
    b = drawn(a, 0x3c6ef35fu);
    c = drawn(b, a);
    d = folded(drawn(c, b));
    e = drawn(d, folded(c));
    f = drawn(e, d);
    n.next = folded(e);
    float2 way = float2(mad(1.1920929e-07f, float(0xffffffu & n.next), -1.0f),
                        mad(1.1920929e-07f, float((0xffffffu & f) ^ (f >> 12u)), -1.0f));
    float by = rsqrt(mad(way.x, way.x, way.y * way.y));
    n.way = select(way == 0.0f, 0.0f, way * by);
    return n;
}

// The noise at the slow and at the fast rate, mixed by the strength of the wind.
float2 shaken(Noise n, uint rates, uint range, float strength, float phase, SamplerState state)
{
    float slow = (f16tof32(rates) * 0.01f) * phase, fast = (f16tof32(rates >> 16u) * 0.01f) * phase;
    float2 a = tex2.SampleLevel(state, float2(mad(slow, n.way.x, n.at.x), mad(slow, n.way.y, n.at.y)), 0.0f).xy;
    float2 b = tex2.SampleLevel(state, float2(mad(fast, n.way.x, n.at.x), mad(fast, n.way.y, n.at.y)), 0.0f).xy;
    float least = f16tof32(range);
    float size = mad(strength, f16tof32(range >> 16u) - least, least);
    return mad((b - a) * 2.0f, strength, mad(a, 2.0f, -1.0f)) * size;
}

// How far the speed is between the two ends of a ramp.
float rampOf(float speed, uint ramp)
{
    float from = f16tof32(ramp), over = speed - from;
    return saturate(select(over == 0.0f, 0.0f, over * rcp(f16tof32(ramp >> 16u) - from)));
}

// How a layer that bends along its axes a and b moves what stands on it at this height.
struct Turn { float3 shift, across; float2 slope; };

Turn turnOf(float3 a, float3 b, float2 bend, float height, uint head)
{
    float4 curve = asfloat(windProfiles[(head >> 8u) & 7u]);
    float h2 = height * height;
    float rise = mad(h2, curve.w, curve.z) * height;
    float2 slope = select(rise == 0.0f, 0.0f, rise * rcp(max(0.0001f, f16tof32(head >> 16u)))) * bend;
    float2 away = mad(curve.y, h2 * h2, h2 * curve.x) * bend;
    float2 square = mad(slope, slope, 1.0f), by = rsqrt(square);
    float2 sink = select(0.001f < abs(slope), select(away == 0.0f, 0.0f, away * rcp(slope)) * (-1.0f + sqrt(square)), 0.0f);
    Turn t;
    t.slope = slope;
    t.across = mad(b.zxy, a.yzx, -(b.yzx * a.zxy));
    float3 first = mad(sink.x, t.across, -(away.x * a));
    float3 second = -mad(sink.y, t.across, -(away.y * b));
    t.shift = mad(second, by.y, -scaled(first, by.x));
    return t;
}

// What the wind does to an instance: the same for all of its vertices.
struct Air
{
    float4 wind;    // At the height of the layers: its way along the axes of the instance, and its speed.
    float2 bend;    // Of the plant as a whole.
    float fade;     // How much of the layers is left at this distance. Below one the plant bends as a whole too.
    float open;     // How much of the first layer the map lets through.
    uint3 seeds;
    bool meets;     // The mesh is one that the wind moves, and so
    bool blows;     // is this instance.
};

struct Layers { uint slot, base, last; };

Layers layersOf(Tables t)
{
    uint view = descriptors.Load(t.mesh);
    Layers l;
    l.slot = slotOf(view);
    l.base = baseOf(view);
    ByteAddressBuffer data = ResourceDescriptorHeap[l.slot];
    l.last = (max(byteSize(data), l.base) - l.base) / 80u + 0xffffffffu;
    return l;
}

float clockOf(Tables t)
{
    uint view = descriptors.Load(t.scene + 220u);
    ByteAddressBuffer clock = ResourceDescriptorHeap[slotOf(view)];
    return clock.Load<float>(1544u + baseOf(view)) * 0.15915494f;
}

// The last record stands for the plant as a whole. Its words are clamped one by one, as the title does.
struct Plant { float3 a, b, pivot, span; uint head; };

float3 clamped3(ByteAddressBuffer data, uint base, uint at)
{
    uint limit = 0x7fffffc0u - base;
    return float3(data.Load<float>(min(at, limit) + base), data.Load<float>(min(at + 4u, limit) + base), data.Load<float>(min(at + 8u, limit) + base));
}

Plant plantOf(Layers l)
{
    ByteAddressBuffer data = ResourceDescriptorHeap[l.slot];
    uint at = l.last * 80u, limit = 0x7fffffc0u - l.base;
    Plant p;
    p.a = clamped3(data, l.base, at + 32u);
    p.b = clamped3(data, l.base, at + 44u);
    p.pivot = float3(data.Load<float2>(min(at + 56u, limit) + l.base), data.Load<float>(min(at + 64u, limit) + l.base));
    p.span = float3(data.Load<float2>(min(at + 68u, limit) + l.base), data.Load<float>(min(at + 76u, limit) + l.base));
    p.head = data.Load(min(at, limit) + l.base);
    return p;
}

float mapOf(float2 at, Tables t, SamplerState state)
{
    uint view = descriptors.Load(t.scene + 296u);
    ByteAddressBuffer map = ResourceDescriptorHeap[slotOf(view)];
    uint base = baseOf(view);
    float2 p = 0.001953125f * (at - map.Load<float2>(base));
    if (!(all(0.0f <= p) && all(2.0f > p)))
        return 0.0f;
    float2 f = frac(p);
    f = select(f >= 1.0f, 0.99999994f, f);
    uint tile = map.Load(min(8u + (((uint(p.y) << 1u) + uint(p.x)) << 2u), 0x7fffffc0u - base) + base);
    Texture2D<float4> field = ResourceDescriptorHeap[NonUniformResourceIndex(min(tile & 0x7ffffffu, 606782u))];
    return field.SampleLevel(state, float2(f.x, 1.0f - f.y), 0.0f).y;
}

// Two turns: the wind at the height of the layers, and the wind at the tip with what it does to the plant.
Air airOf(uint instanceIndex, uint turn, uint last, Tables t)
{
    Air air = (Air)0;
    uint infoView = descriptors.Load(t.mesh + 8u), listView = descriptors.Load(t.mesh + 28u);
    uint constantsView = descriptors.Load(t.mesh + 44u), kindsView = descriptors.Load(t.scene + 100u);
    ByteAddressBuffer info = ResourceDescriptorHeap[slotOf(infoView)];
    ByteAddressBuffer list = ResourceDescriptorHeap[slotOf(listView)];
    ByteAddressBuffer constants = ResourceDescriptorHeap[slotOf(constantsView)];
    ByteAddressBuffer kinds = ResourceDescriptorHeap[slotOf(kindsView)];
    uint kind = t.kind * 76u, kindsBase = baseOf(kindsView);
    float still = info.Load<float>(baseOf(infoView));
    uint3 own = info.Load3(baseOf(infoView) + 36u);
    float off = constants.Load<float>(constantsOf(constantsView) + 420u);
    uint flags = kinds.Load(min((kind + 72u) + kindsBase, 0x7fffffc0u));
    air.meets = !or(or(off < 0.0f, abs(still) > 0.0f), (1u & flags) == 1u);
    if (!air.meets)
        return air;
    uint instance = 65535u & list.Load(min(instanceIndex << 2u, 0x7fffffc0u - baseOf(listView)) + baseOf(listView));
    Place p = placeOf(instance, t);
    air.blows = !and(own.x != 0u, abs(0.003921569f * float((p.word >> 16u) & 255u)) > 0.0f);
    if (!air.blows)
        return air;

    uint seed = asuint(0.003921569f * float(p.word >> 24u));
    if (own.x == 0u)
    {
        uint a = 0x3c6ef35fu + asuint(int(10.0f * p.y.w)) * 0x915f77f5u;
        uint b = 0x3c6ef35fu + asuint(int(10.0f * p.z.w)) * 0x915f77f5u;
        uint c = ((a * b) + asuint(int(10.0f * p.x.w)) * 0x915f77f5u) + 0x3c6ef35fu;
        uint d = c * b + a, e = c * d + b;
        seed = (1u & own.y) == 1u ? own.z : ((c >> 16u) ^ c) + ((d >> 16u) ^ d) * ((e >> 16u) ^ e);
    }
    {
        uint a = drawn(seed, 0x3c6ef35fu), a24 = a & 0xffffffu;
        uint b = drawn(a, 0x3c6ef35fu), c = drawn(mad(a24, 0xc083c5u, 0x4cdf5a75u), 0x3c6ef35fu), c24 = c & 0xffffffu;
        uint d = mad(b & 0xffffffu, c24, a), d24 = d & 0xffffffu;
        uint e = mad(d24, c24, b), f = folded(mad(d24, e & 0xffffffu, c)), f24 = f & 0xffffffu;
        e = folded(e);
        air.seeds.x = mad(e, f24, folded(d)) & 0xffffffu;
        air.seeds.y = mad(air.seeds.x, f24, e) & 0xffffffu;
        air.seeds.z = asuint(5.9604645e-08f * float(0xffffffu & mad(air.seeds.x, air.seeds.y, f)));
    }

    SamplerState mapSampler = SamplerDescriptorHeap[65u];
    uint rangeView = descriptors.Load(t.scene + 200u), streamView = descriptors.Load(t.stream);
    uint eyeView = descriptors.Load(t.mesh + 48u), fromView = descriptors.Load(t.mesh + 20u);
    ByteAddressBuffer ranges = ResourceDescriptorHeap[slotOf(rangeView)];
    ByteAddressBuffer stream = ResourceDescriptorHeap[slotOf(streamView)];
    ByteAddressBuffer eyes = ResourceDescriptorHeap[slotOf(eyeView)];
    ByteAddressBuffer froms = ResourceDescriptorHeap[slotOf(fromView)];
    float range = ranges.Load<float>(2032u + baseOf(rangeView)) * kinds.Load<float>(min((kind + 52u) + kindsBase, 0x7fffffc0u));
    float3 eye = eyes.Load<float3>(constantsOf(eyeView) + 192u);
    float3 from = p.at - froms.Load<float3>(84u + baseOf(fromView));
    air.open = 1.0f - mapOf(p.at.xy - eye.xy, t, mapSampler);
    air.fade = 1.0f;
    if (!(0.0f >= range))
    {
        float over = -(sqrt(sumOf(from, from)) - range);
        float left = over * kinds.Load<float>(min((kind + 60u) + kindsBase, 0x7fffffc0u)) + 1.0f;
        air.fade = 1.0f - tex3.SampleLevel(mapSampler, saturate(left), 0.0f).z;
    }

    Layers l = layersOf(t);
    ByteAddressBuffer layers = ResourceDescriptorHeap[l.slot];
    uint lastOffset = l.last * 80u, limit = 0x7fffffc0u - l.base;
    uint windOffset = (t.bits & 3u) << 2u;
    float blendScale = windData.Load<float>(92u + windOffset) * stream.Load<float>(constantsOf(streamView) + 72u);
    uint windFlags = windData.Load(140u + windOffset);
    float force = windData.Load<float>(280u + windOffset);
    float height = f16tof32(layers.Load(min(lastOffset, limit) + l.base) >> 16u);
    float3 size = float3(sumOf(p.x.xyz, p.x.xyz), sumOf(p.y.xyz, p.y.xyz), sumOf(p.z.xyz, p.z.xyz)), by = rsqrt(size);

    [loop] for (; turn <= last; ++turn)
    {
        const bool tip = turn != 0u;
        if (tip && !(1.0f > air.fade))
            break;
        float3 at = mad(tip ? height : height * 0.8f, p.z.xyz, p.at) - eye;
        float3 wind = force * sampleWind(at, blendScale, windFlags, t.bits, t.scene, SamplerDescriptorHeap[64u], SamplerDescriptorHeap[66u]);
        float3 along = float3(rowOf(p.x.xyz, wind), rowOf(p.y.xyz, wind), rowOf(p.z.xyz, wind));
        along = select(0.0f < size, select(along == 0.0f, 0.0f, by * along), 0.0f);
        float square = rowOf(along, along), speed = sqrt(square);
        along = select(0.0001f < speed, scaled(along, rsqrt(square)), 0.0f);
        if (!tip)
            air.wind = float4(along, speed);
        else
        {
            uint4 values = layerParams(layers, l.base, lastOffset);
            Plant plant = plantOf(l);
            float strength = f16tof32(values.x >> 16u) * rampOf(speed, values.y);
            float follow = layers.Load<float>(min(lastOffset + 28u, limit) + l.base) * strength;
            Noise n = noiseOf(l.last + air.seeds.z, float2(air.seeds.xy));
            float2 noise = shaken(n, values.z, values.w, strength, clockOf(t), SamplerDescriptorHeap[67u]);
            air.bend = mad(float2(sumOf(plant.a, along), sumOf(plant.b, along)), follow, noise);
        }
    }
    return air;
}

// What the first lanes hand on to their group: the counts, the last record with the clock, and what the wind does to up to sixteen
// instances. Two lanes take the two turns of one of them, so 32 lanes do, a whole wave on NVIDIA. More would take from the room that
// a card has for the outputs of its groups. In groups of more instances each lane works for its own vertex.
static const uint PLACES = 16u;
groupshared uint2 sharedCounts;
groupshared float4 sharedPlant[4];
groupshared float4 sharedWind[PLACES];
groupshared float4 sharedBend[PLACES];
groupshared uint4 sharedSeeds[PLACES];

struct Axes { float3 x, y, z; };

// The axes that a layer hands on to those that stand on it.
Axes nextOf(float3 a, float3 b, Turn turn)
{
    float3 c0 = mad(turn.across, -turn.slope.x, a), c1 = mad(turn.across, -turn.slope.y, b);
    float3 c2 = mad(turn.slope.y, b, mad(turn.slope.x, a, turn.across));
    c0 = scaled(c0, rsqrt(sumOf(c0, c0)));
    c1 = scaled(c1, rsqrt(sumOf(c1, c1)));
    c2 = scaled(c2, rsqrt(sumOf(c2, c2)));
    Axes n = { float3(c0.x, c1.x, c2.x), float3(c0.y, c1.y, c2.y), float3(c0.z, c1.z, c2.z) };
    return n;
}

float3 turnedBy(float3 v, Axes axes) { return float3(rowOf(v, axes.x), rowOf(v, axes.y), rowOf(v, axes.z)); }

// The shift of a vertex: by its layer and those which that one stands on, and by the plant as a whole.
float3 shiftOf(float3 local, uint id, Air air, Tables t)
{
    SamplerState curves = SamplerDescriptorHeap[65u], noises = SamplerDescriptorHeap[67u];
    uint view = descriptors.Load(t.mesh);
    ByteAddressBuffer layers = ResourceDescriptorHeap[slotOf(view)];
    const uint base = baseOf(view), record = id * 80u, limit = 0x7fffffc0u - base;
    const float2 start = float2(air.seeds.xy);
    const float phase = sharedPlant[0].w;
    float3 pivot = layers.Load<float3>(min(record + 56u, limit) + base);
    float3 span = layers.Load<float3>(min(record + 68u, limit) + base);
    uint head = layers.Load(min(record, limit) + base);
    uint2 below = layers.Load2(min(record + 4u, limit) + base);
    uint4 values = layerParams(layers, base, record);
    const uint count = head & 255u;
    float3 d = local - pivot;
    const float height = saturate(mad(d.z, span.z, mad(d.x, span.x, d.y * span.y)));

    float3 shift = 0.0f;
    Axes axes = { float3(1, 0, 0), float3(0, 1, 0), float3(0, 0, 1) };
    uint seed = air.seeds.z, chain = below.x;
    [loop] for (uint i = 0u; i < count; ++i)
    {
        const uint name = 255u & chain, at = name * 80u;
        uint4 one = layers.Load4(at + base);
        uint4 two = layers.Load4((at + 16u) + base);
        float3 a = turnedBy(layers.Load<float3>((at + 32u) + base), axes);
        float3 b = turnedBy(layers.Load<float3>((at + 44u) + base), axes);
        float up = f16tof32(values.x);
        if (i + 1u < count)
        {
            chain = i + 1u == 4u ? below.y : chain >> 8u;
            up = f16tof32(layers.Load(((255u & chain) * 80u + 12u) + base));
        }
        Noise n = noiseOf(seed + name, start);
        seed = n.next;
        float strength = (f16tof32(one.w >> 16u) * air.fade) * tex3.SampleLevel(curves, rampOf(air.wind.w, two.x), 0.0f).x;
        float2 noise = shaken(n, two.y, two.z, strength, phase, noises);
        float2 bend = mad(float2(sumOf(a, air.wind.xyz), sumOf(b, air.wind.xyz)), strength * asfloat(two.w), noise);
        Turn turn = turnOf(a, b, bend, up, one.x);
        shift = mad(turn.shift, i == 0u ? air.open : 1.0f, shift);
        axes = nextOf(a, b, turn);
    }
    {
        float follow = layers.Load<float>(min(record + 28u, limit) + base);
        float3 a = turnedBy(layers.Load<float3>(min(record + 32u, limit) + base), axes);
        float3 b = turnedBy(layers.Load<float3>(min(record + 44u, limit) + base), axes);
        Noise n = noiseOf(seed + id, start);
        float strength = (f16tof32(values.x >> 16u) * air.fade) * tex3.SampleLevel(curves, rampOf(air.wind.w, values.y), 0.0f).x;
        float2 noise = shaken(n, values.z, values.w, strength, phase, noises);
        float2 bend = mad(float2(sumOf(a, air.wind.xyz), sumOf(b, air.wind.xyz)), strength * follow, noise);
        shift = mad(turnOf(a, b, bend, height, head).shift, count == 0u ? air.open : 1.0f, shift);
    }
    if (1.0f > air.fade)
    {
        const float4 a = sharedPlant[0], b = sharedPlant[1], from = sharedPlant[2], to = sharedPlant[3];
        d = local - from.xyz;
        float whole = saturate(mad(d.z, to.z, mad(to.x, d.x, to.y * d.y)));
        float3 bent = turnOf(a.xyz, b.xyz, air.bend, whole, asuint(b.w)).shift;
        shift = mad(shift - bent, air.fade, bent);
    }
    return shift;
}

uint instanceIndexOf(uint meshlet, uint count)
{
    // Preserve the two unconditional corrections for the degenerate zero count.
    return count == 0u ? max(meshlet, 1u) + 1u : meshlet / max(count, 1u);
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128])
{
    uint rootOffset = root[4u].y;
    uint4 tables = root[2u + rootOffset];
    uint4 draw = root[3u + rootOffset];
    uint groupIndex = group.x & 0x1ffffffu, groupShift = draw.y >> 29u;
    Tables t;
    t.mesh = (tables.y >> 5u) << 2u;
    t.scene = (tables.x >> 5u) << 2u;
    t.stream = (tables.z >> 5u) << 2u;
    t.bits = root[4u + rootOffset].z;
    uint3 meshViews = descriptors.Load3(t.mesh + 8u);
    uint thingsView = descriptors.Load(t.scene + 356u);
    ByteAddressBuffer meshData = ResourceDescriptorHeap[slotOf(meshViews.z)];
    ByteAddressBuffer info = ResourceDescriptorHeap[slotOf(meshViews.x)];
    ByteAddressBuffer things = ResourceDescriptorHeap[slotOf(thingsView)];
    uint meshBase = baseOf(meshViews.z), thingsBase = baseOf(thingsView);
    uint2 meshHeader = meshData.Load2(meshBase);
    uint thing = info.Load(20u + baseOf(meshViews.x));
    t.kind = things.Load(min(thing * 48u + 36u, 0x7fffffc0u - thingsBase) + thingsBase) & 65535u;
    const bool singleGroup = groupShift == 0u;
    const uint meshletCount = meshHeader.x & 0x1ffffu;

    uint firstMeshlet = groupIndex, vertexBatch = 0u, primitiveBatch = 0u, places = 1u;
    if (!singleGroup)
    {
        // Each seven-bit count encodes 1..128. Use integer quotients for both batches.
        uint counts = meshData.Load(12u + meshBase);
        firstMeshlet = groupIndex << groupShift;
        vertexBatch = tid / ((counts & 127u) + 1u);
        primitiveBatch = tid / (((counts >> 7u) & 127u) + 1u);
        uint batchEnd = 0u;
        if ((draw.y & 0x8000000u) != 0u)
        {
            uint endsView = descriptors.Load(t.scene + 344u);
            ByteAddressBuffer ends = ResourceDescriptorHeap[slotOf(endsView)];
            batchEnd = ends.Load(min(((draw.y << 2u) & 0x1ffffffcu) + baseOf(endsView), 0x7fffffc0u)) >> 15u;
        }
        places = min(firstMeshlet + (1u << groupShift), batchEnd) - firstMeshlet;
    }
    const uint meshlet = firstMeshlet + vertexBatch;
    const uint instanceIndex = instanceIndexOf(meshlet, meshletCount);
    const uint localMeshlet = meshlet - instanceIndex * meshletCount;
    uint2 meshRecord = meshData.Load2(min(12u + (localMeshlet << 4u), 0x7fffffc0u - meshBase) + meshBase);
    uint triangleBase = ((meshHeader.x << 4u) & 0x1ffff0u) | 12u;
    uint vertexStart = ((meshRecord.x << 2u) & 0x10000u) | (65535u & meshRecord.y);
    uint verticesPerMeshlet = 1u + (127u & meshRecord.x);
    uint trianglesPerMeshlet = 1u + ((meshRecord.x >> 7u) & 127u);
    uint indexBase = (vertexStart << 1u) + (triangleBase + (meshHeader.y << 2u));

    uint vertexBase = 0u, triangleCount = trianglesPerMeshlet, localTriangle = tid, fallbackTriangle = 127u & meshRecord.x;
    uint vertexCount = verticesPerMeshlet, localVertex = tid;
    if (!singleGroup)
    {
        fallbackTriangle = trianglesPerMeshlet * primitiveBatch;
        vertexBase = verticesPerMeshlet * primitiveBatch;
        triangleCount = places * trianglesPerMeshlet;
        localTriangle = tid - fallbackTriangle;
        vertexCount = places * verticesPerMeshlet;
        localVertex = tid - verticesPerMeshlet * vertexBatch;
    }
    uint indexAt = (localVertex << 1u) + indexBase;
    uint pair = meshData.Load(min((0x7ffffffcu & indexAt) + meshBase, 0x7fffffc0u));
    uint word = meshData.Load(min(((localTriangle + (((meshRecord.x << 1u) & 0x10000u) | (meshRecord.y >> 16u))) << 2u) + triangleBase, 0x7fffffc0u - meshBase) + meshBase);
    uint2 attributes = vertexData.Load2(0u);
    uint uvFormat = vertexData.Load(12u);
    uint3 formats = vertexData.Load3(24u);
    float4 bias = vertexData.Load<float4>(96u);
    float4 scale = vertexData.Load<float4>(112u);
    // Where a mesh has several pieces, their sizes do not say which of these places have a vertex.
    // Keep select() and and() below: with ?: and && the compiler threads the branches on "shares" through one another, and NVIDIA's
    // driver 621.14 then loses the counts in the lanes that work for the group.
    const bool shares = or(singleGroup, and(meshletCount == 1u, places <= PLACES));
    const uint slot = tid >> 1u, turn = tid & 1u;
    Air air = (Air)0;
    if (select(shares, slot < places, tid < vertexCount))
        air = airOf(instanceIndexOf(firstMeshlet + select(shares, slot, vertexBatch), meshletCount), select(shares, turn, 0u), select(shares, turn, 1u), t);
    if (tid == 0u)
    {
        // One lane speaks for all: pieces of several sizes in a group must not leave its waves at odds over the counts.
        sharedCounts = uint2(vertexCount, triangleCount);
        if (air.meets)
        {
            Plant plant = plantOf(layersOf(t));
            sharedPlant[0] = float4(plant.a, clockOf(t));
            sharedPlant[1] = float4(plant.b, asfloat(plant.head));
            sharedPlant[2] = float4(plant.pivot, 0.0f);
            sharedPlant[3] = float4(plant.span, 0.0f);
        }
    }
    if (and(shares, slot < places))
    {
        if (turn == 0u)
        {
            sharedWind[slot] = air.wind;
            sharedSeeds[slot] = uint4(air.seeds, air.blows ? 1u : 0u);
        }
        else
            sharedBend[slot] = float4(air.bend, air.fade, air.open);
    }
    GroupMemoryBarrierWithGroupSync();

    Vertex vertex = (Vertex)0;
    vertex.uv = asfloat(uint2(primitiveBatch, vertexStart));
    if (tid < vertexCount)
    {
        // Fetch and decode the active vertex stream.
        uint swizzle = asuint(bias.w);
        uint vertexIndex = select(1u == ((indexAt >> 1u) & 1u), pair >> 16u, 65535u & pair);
        uint2 positionBits = vertexData.Load2(streamAddress(attributes.x, vertexIndex));
        uint packedWeights = vertexData.Load(streamAddress(formats.x, vertexIndex));
        uint layerWord = vertexData.Load(streamAddress(attributes.y, vertexIndex));
        uint3 quantized = uint3(positionBits.x >> 8u, (positionBits.x & 255u) | ((positionBits.y << 8u) & 0xffff00u), positionBits.y >> 16u);
        float3 decoded = mad(float3(quantized), scale.xyz, bias.xyz);
        float3 local = swizzle == 0u ? decoded.zyx : (swizzle == 1u ? decoded.yzx : decoded.xyz);
        float layerValue = (attributes.y & 15u) == 6u ? unpackWeights(layerWord).x : asfloat(layerWord);
        uint layerID = uint(mad(255.0f, layerValue, 0.5f));
        uint2 lists = descriptors.Load2(t.mesh + 24u);
        ByteAddressBuffer list = ResourceDescriptorHeap[slotOf(lists.y)];
        uint listed = list.Load(min(instanceIndex << 2u, 0x7fffffc0u - baseOf(lists.y)) + baseOf(lists.y));
        uint instance = 65535u & listed;
        uint jointAddress = streamAddress(formats.z, vertexIndex);
        uint4 joints;
        if ((formats.z & 15u) == 5u)
            joints = (vertexData.Load(jointAddress) >> uint4(0, 8, 16, 24)) & 255u;
        else
            joints = vertexData.Load4(jointAddress);
        uint usualView = descriptors.Load(t.mesh + 4u), bonesView = descriptors.Load(t.scene + 20u);
        ByteAddressBuffer firsts = ResourceDescriptorHeap[slotOf(lists.x)];
        ByteAddressBuffer usuals = ResourceDescriptorHeap[slotOf(usualView)];
        ByteAddressBuffer bones = ResourceDescriptorHeap[slotOf(bonesView)];
        uint first = firsts.Load(min((instance << 2u) + baseOf(lists.x), 0x7fffffc0u));
        uint usual = usuals.Load(48u + baseOf(usualView));
        float3 skinned = skinPosition(bones, baseOf(bonesView), select(0xffffffffu == first, usual, first), joints, unpackWeights(packedWeights), local);
        float3 shift = 0.0f;
        if (shares)
            air.blows = sharedSeeds[vertexBatch].w != 0u;
        if (air.blows)
        {
            if (shares)
            {
                const float4 bend = sharedBend[vertexBatch];
                air.wind = sharedWind[vertexBatch];
                air.seeds = sharedSeeds[vertexBatch].xyz;
                air.bend = bend.xy;
                air.fade = bend.z;
                air.open = bend.w;
            }
            shift = shiftOf(local, layerID, air, t);
        }
        float3 moved = skinned + shift;

        uint uvAddress = streamAddress(uvFormat, vertexIndex);
        if ((uvFormat & 15u) == 2u)
            vertex.uv = asfloat(vertexData.Load2(uvAddress));
        else
            vertex.uv = asfloat(unpackUV(vertexData.Load(uvAddress), scale.w));
        Place p = placeOf(instance, t);
        uint hiddenView = descriptors.Load(t.mesh + 32u), projectionView = descriptors.Load(t.mesh + 44u);
        ByteAddressBuffer hidden = ResourceDescriptorHeap[slotOf(hiddenView)];
        ByteAddressBuffer projection = ResourceDescriptorHeap[slotOf(projectionView)];
        uint projectionBase = constantsOf(projectionView);
        uint hideVertex = hidden.Load(((instance >> 5u) << 2u) + baseOf(hiddenView)) & (1u << (listed & 31u));
        float3 origin = projection.Load<float3>(projectionBase + 400u);
        float4 clipX = projection.Load<float4>(projectionBase + 464u);
        float4 clipY = projection.Load<float4>(projectionBase + 480u);
        float4 clipZ = projection.Load<float4>(projectionBase + 496u);
        float4 clipW = projection.Load<float4>(projectionBase + 512u);
        float3 world = mad(moved.z, p.z.xyz, mad(moved.y, p.y.xyz, moved.x * p.x.xyz)) + p.at;
        float2 whole = trunc(0.03125f * origin.xy);
        float2 seen = mad(-32.0f, whole - p.tile, mad(32.0f, whole, (p.eye.xy + world.xy) - origin.xy));
        vertex.tex0 = float3(seen, world.z - (origin.z - p.eye.z));
        float4 clip = clipW + mad(clipZ, vertex.tex0.z, mad(clipY, vertex.tex0.y, clipX * vertex.tex0.x));
        fallbackTriangle = hideVertex;
        vertex.position = hideVertex != 0u ? float4(0, 0, 0, 1) : clip;
    }

    uint packedTriangle = fallbackTriangle;
    if (tid < triangleCount)
    {
        // Read three packed seven-bit indices and add the batch vertex offset.
        packedTriangle = (((127u & word) + vertexBase) | ((((word >> 7u) & 127u) + vertexBase) << 10u)) | ((((word >> 14u) & 127u) + vertexBase) << 20u);
    }

    // A malformed batch emits one degenerate primitive, as in the original count fallback.
    const uint2 counts = sharedCounts;
    bool invalid = any(counts - 1u >= 128u);
    uint numVertices = invalid ? 1u : counts.x;
    uint numTriangles = invalid ? 1u : counts.y;
    SetMeshOutputCounts(numVertices, numTriangles);
    if (tid < numTriangles)
    {
        uint3 corners = (packedTriangle >> uint3(0, 10, 20)) & 1023u;
        bool reject = invalid || asint(packedTriangle) < 0 || any(corners >= numVertices);
        tris[tid] = reject ? uint3(0, 0, 0) : corners;
    }
    if (!invalid && tid < numVertices)
        verts[tid] = vertex;
}
