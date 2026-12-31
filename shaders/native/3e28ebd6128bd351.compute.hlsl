// 3e28ebd6128bd351, compute. Accumulate projected influences along packed strands.
// BINDS: d4d08c5482fc8bc2
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3e28ebd6128bd351.compute.dxil shaders/native/3e28ebd6128bd351.compute.hlsl

#ifndef LARP_PC_3E28_MASKS
#define LARP_PC_3E28_MASKS 1
#endif

cbuffer User : register(b0) { uint4 userData[3]; }
SamplerState atlasSampler : register(s0);
ByteAddressBuffer viewInfo : register(t255, space1);
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer projectors : register(t0, space2);
ByteAddressBuffer volumes : register(t1, space2);
ByteAddressBuffer atlases : register(t2, space2);
ByteAddressBuffer jobs : register(t3, space2);
ByteAddressBuffer enabled : register(t4, space2);
Texture2D<uint4> centers : register(t5, space2);
RWByteAddressBuffer strands : register(u0, space2);

struct StreamHeader { uint4 data[4096]; };

static uint shifts;
uint bias(uint shift) { return (shifts >> shift) & 12u; }
uint address(uint offset, uint base) { return min(offset, 0x7fffffc0u - base) + base; }
uint jobAddress(uint field) { return address(userData[2].x * 336u + field, bias(22)); }
uint streamAddress(uint offset) { return address(offset, bias(18)); }
uint descriptor(uint word) { return min(word & 0x7ffffffu, 606782u); }

float3 pointAt(ByteAddressBuffer stream, uint base, uint offset)
{
    uint2 p = stream.Load2(address(offset, base));
    return f16tof32(uint3(p.x, p.x >> 16, p.y));
}

float3 interpolatePoint(ByteAddressBuffer stream, uint base, uint3 offsets, uint sampleIndex, float3 w)
{
    uint3 at = offsets + sampleIndex * 8u;
    float3 a = pointAt(stream, base, at.x);
    float3 b = pointAt(stream, base, at.y);
    float3 c = pointAt(stream, base, at.z);
    return mad(w.z, c, mad(w.y, b, a * w.x));
}

// Keep the zero numerator rule even for a zero denominator.
float scale(float value, float inverse)
{
    return value == 0.0f ? 0.0f : value * inverse;
}

float ramp(float value, uint lo, uint hi)
{
    float width = f16tof32(lo);
    float start = f16tof32(lo >> 16);
    precise float x = saturate(scale((width - 1.0f) + value, 1.0f / width));
    return saturate(scale(x - start, 1.0f / (f16tof32(hi) - start)));
}

float2 atlasUV(float2 uv, uint tile, uint layout)
{
    uint bits = layout & 31u;
    float2 origin = float2(tile & ((1u << bits) - 1u), tile >> bits);
    float2 stepUV = float2((layout >> 16) & 255u, layout >> 24) * 0.003921569f;
    return stepUV * (uv + origin);
}

float sampleMask(uint descriptorWord, float2 uv)
{
    Texture2D<float4> tex = ResourceDescriptorHeap[descriptor(descriptorWord)];
    return tex.SampleLevel(atlasSampler, uv, 0.0f).x;
}

// Near the translated address ceiling each dword clamps independently.
// Share one bounds test across the axes, material and mask parameters.
uint4 clampedWords(uint offset, uint base)
{
    return uint4(projectors.Load(address(offset, base)), projectors.Load(address(offset + 4u, base)),
                 projectors.Load(address(offset + 8u, base)), projectors.Load(address(offset + 12u, base)));
}

struct Volume
{
    uint row;
    uint first;
    uint mask;
    float3 origin;
    float3 stepSize;
};

float influence(Volume volume, uint index, float3 p, out float radius)
{
    uint record = (volume.first + index) * 420u;
    int column = int(projectors.Load<float>(address(record, bias(28))));
    uint packed = WaveReadLaneFirst(centers.Load(int3(column, volume.row, 0)).x);
    float3 cell = float3(packed >> 21, (packed >> 11) & 1023u, packed & 2047u);
    float3 center = mad(volume.stepSize, 0.5f + cell, volume.origin);
    uint base = bias(28);
    uint radiusBits = projectors.Load(address(record + 376u, base));
    radius = f16tof32(radiusBits) * projectors.Load<float>(address(record + 12u, base));
    float3 d = p - center;
    float inv = 1.0f / radius;
    float3 q = float3(scale(d.x, inv), scale(d.y, inv), scale(d.z, inv));
    float dist2 = mad(q.z, q.z, mad(q.x, q.x, q.y * q.y));
    if (!(dist2 < 1.0f))
        return 0.0f;

    float3 u, v;
    float4 rect;
    uint4 material, limits;
    uint3 params;
    uint strength;
    if (record + 32u <= 0x7fffffc0u - base - 384u)
    {
        uint at = record + base;
        u = projectors.Load<float3>(at + 32u);
        v = projectors.Load<float3>(at + 48u);
        rect = projectors.Load<float4>(at + 404u);
        material = projectors.Load4(at + 328u);
        limits = projectors.Load4(at + 360u);
        params = projectors.Load3(at + 380u);
        strength = projectors.Load(at + 348u);
    }
    else
    {
        u = asfloat(clampedWords(record + 32u, base).xyz);
        v = asfloat(clampedWords(record + 48u, base).xyz);
        rect = asfloat(clampedWords(record + 404u, base));
        material = clampedWords(record + 328u, base);
        limits = clampedWords(record + 360u, base);
        params = clampedWords(record + 380u, base).xyz;
        strength = projectors.Load(address(record + 348u, base));
    }
    float3 r = p - mad(rect.x, v, mad(-rect.y, u, center));
    float2 uv = saturate(rect.zw * float2(mad(u.z, r.z, mad(u.x, r.x, u.y * r.y)),
                                          mad(v.z, -r.z, -mad(v.x, r.x, v.y * r.y))));
    uint table = material.x << 5;
    uint colorMap = atlases.Load(min(table + bias(24), 0x7fffffc0u));
    uint4 maps = atlases.Load4(address(table + 16u, bias(24)));
    float2 colorUV = atlasUV(uv, material.z & 255u, maps.z);
    Texture2D<float4> color = ResourceDescriptorHeap[descriptor(colorMap)];
    float alpha = color.SampleLevel(atlasSampler, colorUV, 0.0f).w;

    bool useAlpha = (material.y & 1u) != 0;
    float coverage = alpha;
    if (!useAlpha)
        coverage = sampleMask(maps.x, atlasUV(uv, (material.z >> 8) & 255u, maps.w));
    float primary = ramp(coverage, limits.x, limits.y);
    float secondary = 1.0f;
    if (f16tof32(limits.w >> 16) != 0.0f)
    {
        float mask = sampleMask(maps.x, atlasUV(uv, (material.z >> 16) & 255u, maps.w));
        secondary = ramp(mask, limits.z, limits.w);
    }
    float edge = alpha;
    if (!useAlpha)
        edge = sampleMask(maps.x, atlasUV(uv, material.z >> 24, maps.w));
    float threshold = f16tof32(params.x);
    precise float fade = 1.0f;
    if (!(threshold <= 0.95f * threshold))
        fade = saturate(scale(threshold - edge, 1.0f / (0.050000012f * threshold)));

    // Preserve the product order through the final 16-bit position quantization.
    precise float weight = (f16tof32(limits.y >> 16) * f16tof32(strength >> 16)) * f16tof32(params.x >> 16);
    weight = (((weight * f16tof32(params.y)) * alpha) * primary) * secondary;
    weight *= mad(-fade, f16tof32(params.z >> 16), 1.0f);
    weight *= saturate(mad(-2.857143f, dist2 - 0.65f, 1.0f));
    return scale(weight, 1.0f / mad(dist2, asfloat(material.w), 1.0f)) * (1.0f - sampleMask(maps.y, colorUV));
}

uint enabledWord(Volume volume, uint word)
{
    return enabled.Load(address(volume.mask + word * 4u, bias(20)));
}

uint mix24(uint a, uint b) { return mad(a & 0xffffffu, 0xc083c5u, b); }
uint scramble(uint a) { return a ^ (a >> 12); }
float strandThreshold(uint seed)
{
    uint a = mix24(seed + 0xe86395a6u, 0x3c6ef35fu);
    uint b = mix24(scramble(a), 0x4cdf5a75u);
    return float(scramble(mix24(scramble(b), 0x61c88639u)) & 0xffffffu) * 5.9604645e-08f;
}

float3 direction(uint seed, uint stepIndex)
{
    uint a = mix24(stepIndex + 0x34b412c6u, 0x3c6ef35fu);
    uint b = mix24(a, mix24(seed, 0x3c6ef35fu));
    uint c = scramble(mix24(b, a));
    uint d = mix24(c, scramble(b));
    uint e = mix24(d, c);
    float z = mad(1.1920929e-07f, float(scramble(e) & 0xffffffu), -1.0f);
    float lengthXY = sqrt(max(0.0f, mad(-z, z, 1.0f)));
    float phase = float(scramble(d) & 0xffffffu);
    float turns = mad(5.9604645e-08f, phase, -trunc(5.9604645e-08f * phase));
    float angle = (turns - round(turns)) * 6.2831855f;
    return float3(cos(angle) * lengthXY, sin(angle) * lengthXY, z);
}

uint packPosition(float value, float extent)
{
    float x = saturate(scale(value, 1.0f / extent));
    return uint(mad(65535.0f, x, x >= 0.5f ? 0.5f : 0.0f));
}

[numthreads(64, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    shifts = userData[2].w;
    uint strand = ((group + userData[2].z) << 6) + lane;
    uint2 range = jobs.Load2(jobAddress(256u));
    if (strand >= range.y + jobs.Load(jobAddress(268u)))
        return;

    uint format = jobs.Load(jobAddress(84u));
    uint count = (format >> 16) & 255u;
    uint start = jobs.Load(jobAddress(108u)) + strand * count * 16u;
    uint last = start + ((count - 1u) << 4) + 12u;
    if (count == 1u)
        return;
    if (!(0.0001f <= f16tof32(strands.Load(streamAddress(last)))))
        return;

    uint3 ref = strands.Load3(streamAddress(range.x + strand * 12u));
    uint view = descriptor(jobs.Load(jobAddress(288u)));
    uint base = viewBias.Load(view * 4u);
    ByteAddressBuffer stream = ResourceDescriptorHeap[view];
    uint2 header;
    if ((viewInfo.Load(view * 4u) & 0x3fffffffu) != 0)
        header = stream.Load2(64u + base);
    else
    {
        ConstantBuffer<StreamHeader> cb = ResourceDescriptorHeap[view];
        header = cb.data[4].xy;
    }

    uint2 tri = stream.Load2(address(header.x + ((6u * (ref.x & 0xffffu)) & 0x7fffcu), base));
    uint3 vertices = (ref.x & 1u) ? uint3(tri.x >> 16, tri.y & 0xffffu, tri.y >> 16)
                                  : uint3(tri.x & 0xffffu, tri.x >> 16, tri.y & 0xffffu);
    uint payload = ref.y & 0xffffffu;
    uint samples = format & 255u;
    bool single = (ref.y & 0x1000000u) != 0;
    if (single)
        vertices = payload.xxx;
    uint3 offsets = header.y + vertices * samples * 8u;
    float2 xy = float2(ref.y & 4095u, (ref.y >> 12) & 4095u);
    float3 w = single ? float3(1, 0, 0) : float3(xy * 0.00024420026f, mad(-0.00024420026f, xy.y + xy.x, 1.0f));
    float3 previous = interpolatePoint(stream, base, offsets, 0u, w);

    uint key = jobs.Load(jobAddress(312u));
    Volume volume;
    volume.row = (key & 0xffffu) - 1u;
    uint row = volume.row * 1472u;
    uint4 candidates = volumes.Load4(address(row + (key >> 16) * 16u + 448u, bias(26)));
    volume.first = volumes.Load(address(row + 160u, bias(26)));
    volume.mask = jobs.Load(jobAddress(156u));
    volume.origin = volumes.Load<float3>(address(row + 128u, bias(26)));
    volume.stepSize = volumes.Load<float3>(address(row + 144u, bias(26))) * float3(0.0004885198f, 0.0009775171f, 0.0004885198f);

    // Both masks are uniform. Intersect before scanning so disabled entries
    // cost no per-bit work. Visit set bits in ascending accumulation order.
#if LARP_PC_3E28_MASKS
    // Issue the four independent reads together. Keep each address clamp,
    // including when a word crosses the translated buffer ceiling.
    uint4 active = candidates & uint4(enabledWord(volume, 0u), enabledWord(volume, 1u),
                                      enabledWord(volume, 2u), enabledWord(volume, 3u));
#endif
    float sum = 0.0f;
    [loop] for (uint word = 0; word < 4u; ++word)
    {
#if LARP_PC_3E28_MASKS
        uint bits = active.x;
        active = active.yzww;
#else
        uint mask = (word < 2u) ? (word == 0u ? candidates.x : candidates.y)
                                : (word == 2u ? candidates.z : candidates.w);
        uint bits = mask & enabledWord(volume, word);
#endif
        [loop] while (bits)
        {
            float radius;
            sum += influence(volume, word * 32u + firstbitlow(bits), previous, radius);
            bits &= bits - 1u;
        }
    }
    uint seed = 0x2c9277b5u * ref.z + payload;
    float threshold = strandThreshold(seed);
    if (sum > threshold)
    {
        strands.Store(streamAddress(start + count * 16u - 4u), 0u);
        return;
    }

    if (count < 2u)
        return;
    uint limit = min(4096u, volumes.Load(address(row + 164u, bias(26))));
#if LARP_PC_3E28_MASKS
    // The root test above can still clip a strand. Past it, an empty
    // projector range leaves the accumulator at zero and writes nothing.
    if (limit == 0u)
        return;
#endif
    float stepSize = scale(float(samples) - 1.0f, 1.0f / (float(count) - 1.0f));
    uint3 quant = uint3(jobs.Load(jobAddress(96u)), jobs.Load(jobAddress(100u)), jobs.Load(jobAddress(104u)));
    float3 origin = f16tof32(quant);
    float3 extent = f16tof32(quant >> 16);
    float4 accum = 0;
    float total = 0;
    [loop] for (uint i = 1u; i < count; ++i)
    {
        uint sampleIndex = uint(mad(float(i), stepSize, 0.5f));
        float3 p = interpolatePoint(stream, base, offsets, sampleIndex, w);
        float3 d = p - previous;
        float distance = max(1e-06f, sqrt(mad(d.z, d.z, mad(d.y, d.y, d.x * d.x))));
        float decay = exp2(-14.42695f * distance);
        float3 midpoint = (p + previous) * 0.5f;
        float3 dir = direction(seed, i);
        [loop] for (uint first = 0; first < limit; first += 32u)
        {
            uint bits = enabledWord(volume, first >> 5);
            uint remaining = limit - first;
            if (remaining < 32u)
                bits &= (1u << remaining) - 1u;
            [loop] while (bits)
            {
                float radius;
                float amount = influence(volume, first + firstbitlow(bits), midpoint, radius);
                float factor = radius * (1.0f - decay);
                accum.xyz = mad(dir, factor * amount, accum.xyz);
                accum.w = mad(factor, amount, accum.w);
                bits &= bits - 1u;
            }
        }

        total += accum.w;
        if (accum.w > 0.001f)
        {
            uint at = streamAddress(start + i * 16u);
            uint4 old = strands.Load4(at);
            float cutoff = f16tof32(old.w) * threshold;
            bool clipped = accum.w > cutoff;
            if (clipped)
                accum.xyz *= scale(cutoff, 1.0f / accum.w);
            float3 shifted = mad(1.5259022e-05f * float3(old.xyz & 0xffffu), extent, origin) + accum.xyz;
            precise float3 delta = shifted - origin;
            uint3 low = uint3(packPosition(delta.x, extent.x), packPosition(delta.y, extent.y), packPosition(delta.z, extent.z));
            if (total > cutoff || clipped)
            {
                // The tail is duplicated with a half round trip. Preserve the
                // top flags even when a half contains a non-canonical NaN.
                uint3 high = f32tof16(f16tof32(old.xyz >> 16)) << 16;
                uint meta = (old.w & 0xffff0000u) | (f32tof16(f16tof32(old.w)) & 0xffffu);
                [loop] for (uint j = i; j < count; ++j)
                    strands.Store4(streamAddress(start + j * 16u), uint4(high | low, meta));
                return;
            }
            strands.Store4(at, uint4((old.xyz & 0xffff0000u) | low, old.w));
        }
        previous = p;
        accum *= decay;
    }
}
