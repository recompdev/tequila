// 48426bae580a080c, compute. Build the hair index buffer.
// BINDS: d6361943a3669e39
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 48426bae580a080c.compute.dxil shaders/native/48426bae580a080c.compute.hlsl

cbuffer User : register(b0) { uint4 words[4]; }
ByteAddressBuffer records : register(t0, space2);
RWBuffer<float4> indices : register(u0, space2);

uint address(uint record, uint field)
{
    uint bias = (words[3].x >> 28) & 12u;
    return min(record * 24u + field, 0x7fffffc0u - bias) + bias;
}

uint recordStart(uint record)
{
    return records.Load(address(record, 8u)) & 0x0fffffffu;
}

// EngineHook hair_search::by_halves (GPL-3.0-or-later). This pass consumes
// disjoint ranges appended in index order. Empty ranges can share a start.
uint2 waveRange(uint first, uint count, uint index)
{
    // A 64-thread group can span multiple waves. Rank the participating
    // lanes independently of the order in which they received indices.
    uint lane = WavePrefixCountBits(true);
    uint width = WaveActiveCountBits(true);
    uint low = WaveActiveMin(index);
    uint high = WaveActiveMax(index);
    uint shift = firstbithigh(width);
    uint begin = 0u;
    uint left = count;

    // Keep the last block starting at or before low, or block zero if
    // none qualify. At 32 or 64 lanes this takes two rounds for 1024.
    [loop] while (left > 1u && width > 1u)
    {
        uint step = ((left - 1u) >> shift) + 1u;
        uint at = lane * step;
        uint start = recordStart(first + begin + min(at, left - 1u));
        uint blocks = WaveActiveCountBits(lane != 0u && at < left && start <= low);
        uint skipped = blocks * step;
        begin += skipped;
        left = min(step, left - skipped);
    }

    // Bound the per-index search. If every probe qualified, there could
    // be arbitrarily many more empty records before the last index.
    uint next = begin + lane;
    uint start = recordStart(first + min(next, count - 1u));
    uint more = WaveActiveCountBits(lane != 0u && next < count && start <= high);
    return uint2(begin, more == width - 1u ? count - begin : more + 1u);
}

uint findRecord(uint first, uint count, uint index)
{
    if (count <= 2u)
        return first + uint(count == 2u && recordStart(first + 1u) <= index);

    // For up to eight records, at most three local probes are cheaper
    // than setting up the two wave votes.
    uint2 span = uint2(0u, count);
    [branch] if (count > 8u)
        span = waveRange(first, count, index);
    uint begin = span.x;
    uint left = span.y;
    [loop] while (left > 1u)
    {
        uint halfCount = left >> 1;
        uint mid = begin + halfCount;
        if (recordStart(first + mid) <= index)
            begin = mid;
        left -= halfCount;
    }
    return first + begin;
}

uint mulHigh(uint a, uint b)
{
    return uint((uint64_t(a) * b) >> 32);
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    uint first = words[1].z;
    uint count = min(words[1].w, 4096u); // form 0's loop limit
    if (count == 0u)
        return;
    uint index = ((group.x + words[2].w) << 6) + thread;
    uint record = findRecord(first, count, index);
    uint2 range = records.Load2(address(record, 8u));
    uint start = range.x & 0x0fffffffu;
    if (record == 0xffffffffu || index < start || index >= start + (range.y & 0x01ffffffu))
        return;

    // Form 0 subtracts the full packed word here. Preserve the reciprocal
    // estimate, wrapping products and both quotient corrections.
    uint local = index - range.x;
    uint points = records.Load(address(record, 20u)) & 255u;
    uint divisor = points * 6u - 6u;
    precise float inverse = 1.0f / float(divisor);
    uint factor = uint(4294966784.0f * inverse);
    factor += mulHigh(factor, (0u - divisor) * factor);
    uint strand = mulHigh(local, factor);
    uint offset = local - strand * divisor;
    [unroll] for (uint i = 0u; i < 2u; ++i)
    {
        if (offset >= divisor)
        {
            offset -= divisor;
            ++strand;
        }
    }

    static const uint corners[6] = { 0u, 1u, 2u, 1u, 3u, 2u };
    uint vertex = 2u * (strand * points + offset / 6u) + corners[offset % 6u];
    indices[min(index, 0x07ffffffu)] = asfloat(vertex);
}
