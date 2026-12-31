// 17e736204a05a105, compute: the screen probes' light made ready for its readers. A group is two probes of 8 x 8 octahedral
// texels. It filters each probe's light into 4 x 4, 2 x 2 and 1 texel (8 GGX samples a texel) and projects it onto 9 harmonics.
// BINDS: 06e872320e9d6541
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 17e736204a05a105.compute.dxil shaders/native/17e736204a05a105.compute.hlsl
//
// It stores the bits that the pack's program stores. What differs is which lane works out what:
// - Which texels a filtered texel samples, and with what N.L, is the same for every probe. The pack's program works it out for
//   both probes, and for the 2 x 2 and the 1 with 8 and then 2 of 32 lanes. Here a lane and its twin in the other probe take
//   4 of a texel's 8 samples each, and 20 lanes take the 40 samples of the two small levels.
// - A sample's weight hangs on the texel it reads alone, so it is worked out once for each texel.
// - The harmonics are added up over 16 lanes by pairs, rounded to halves each time. The pack's lanes hand all 14 words on four
//   times, with half as many lanes at work each time. Here lane w takes word w of all 16 and adds it up: the same pairs.
// Every sum keeps its terms and their order.
//
// That lanes without work of their own take on others' is the idea of EngineHook's `ray_jobs.rs` (GPL-3.0-or-later), which has
// it from PengVIn; that a zero the compiler cannot see keeps lines as they are is from its `early_reads.rs`.
//
// Lanes are counted by the wave: a group is one wave of 32, whose lane l is texel (l & 3, l >> 3) of probe (l >> 2) & 1.

cbuffer UserData : register(b0) { uint4 ud[2]; }
cbuffer Settings : register(b128, space1) { float4 settings[4096]; }
ByteAddressBuffer scene : register(t128, space1);
ByteAddressBuffer view : register(t129, space1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer probes : register(t0, space2);
Texture2D<float4> light : register(t1, space2);
Texture2D<float4> exposure : register(t2, space2);
RWByteAddressBuffer harmonics : register(u0, space2);
SamplerState nearest : register(s0);

// First the light of both probes, w: the weight of a sample there. Then their harmonics, 14 words of 16 lanes each.
groupshared float4 cells[128];

// The samples' half vectors about the normal, as bits, 8 for each level. The pack's program has loops of known length here and
// the driver works these out as it compiles them: they are those numbers, not what the card's own sine gives.
static const uint3 half_vectors[24] = {
    // 4x4 texels
    uint3(0x00000000u, 0x00000000u, 0x3f800000u), uint3(0xbd414cdfu, 0xb18dc1ffu, 0x3f7fb6fbu),
    uint3(0xb1583872u, 0x3d936b2bu, 0x3f7f55ffu), uint3(0xb190beccu, 0xbdc55fbfu, 0x3f7ecef1u),
    uint3(0x3db39f19u, 0x3db39f19u, 0x3f7e05ecu), uint3(0xbde6b5d7u, 0xbde6b5d7u, 0x3f7cbafbu),
    uint3(0xbe1937acu, 0x3e1937acu, 0x3f7a33f9u), uint3(0x3e635aedu, 0xbe635aedu, 0x3f730d8au),
    // 2x2 texels
    uint3(0x39ddb3d7u, 0x00000000u, 0x3f7ffffeu), uint3(0xbe0fb3b3u, 0xb252c4eau, 0x3f7d7779u),
    uint3(0xb21ee7b3u, 0x3e58aea6u, 0x3f7a33f9u), uint3(0xb2517988u, 0xbe8ed1c3u, 0x3f75d6b4u),
    uint3(0x3e7e3d94u, 0x3e7e3d94u, 0x3f6fb345u), uint3(0xbe9dc1a5u, 0xbe9dc1a5u, 0x3f666b02u),
    uint3(0xbec53445u, 0x3ec53445u, 0x3f56b051u), uint3(0x3efefd79u, 0xbefefd79u, 0x3f35bb09u),
    // 1 texel
    uint3(0x3a66c15au, 0x00000000u, 0x3f7ffff9u), uint3(0xbea0c3afu, 0xb2ebcb7cu, 0x3f730d8au),
    uint3(0xb2a94e7eu, 0x3ee6dd9eu, 0x3f647f72u), uint3(0xb2d2a949u, 0xbf0fa0dcu, 0x3f53e998u),
    uint3(0x3eee6775u, 0x3eee6775u, 0x3f40a8deu), uint3(0xbf078a39u, 0xbf078a39u, 0x3f29b000u),
    uint3(0xbf1717a3u, 0x3f1717a3u, 0x3f0cfd7au), uint3(0x3f262db2u, 0xbf262db2u, 0x3ecb07fbu),
};

// Nought times anything is nought, as on the console.
float mul0(float a, float b) { return a == 0.0f || b == 0.0f ? 0.0f : a * b; }
float3 mul0(float a, float3 b) { return float3(mul0(a, b.x), mul0(a, b.y), mul0(a, b.z)); }

float with_sign(float size, float of)
{
    uint bits = asuint(size) & 0x7fffffffu;
    return asfloat(0.0f > of ? bits ^ 0x80000000u : bits);
}

// The direction of a place of the octahedral map, -1 to 1.
float3 direction(float2 at)
{
    float u = (at.x + at.y) * 0.5f, v = (at.x - at.y) * 0.5f;
    float up = 1.0f - abs(u) - abs(v);
    float r = 1.0f - abs(up);
    float turn = asfloat(0x3f490fdbu) * mad(abs(v) - abs(u), 1.0f / r, 1.0f);
    turn = abs(r) > 0.0f ? turn : 0.0f;
    float whole = trunc(asfloat(0x3e22f983u) * turn);
    float part = mad(turn, asfloat(0x3e22f983u), -whole);
    float angle = (part - round(part)) * asfloat(0x40c90fdbu);
    float flat = mul0(sqrt(mad(-r, r, 2.0f)), r);
    return float3(mul0(with_sign(sin(angle), v), flat), mul0(with_sign(cos(angle), u), flat), with_sign(mad(-r, r, 1.0f), up));
}

struct Frame { float3 n, t, s; };

// The normal of a filtered texel with two directions across it. Texels 0 to 15, 16 to 19 and 20 are the three levels.
Frame frame_of(uint texel)
{
    float2 at = 0.0f;
    if (texel < 16u) at = mad(0.5f + float2(texel & 3u, texel >> 2), 0.5f, -1.0f);
    else if (texel < 20u) at = float2(texel & 1u, (texel >> 1) & 1u) - 0.5f;
    Frame f;
    float3 n = f.n = direction(at);
    bool level = asfloat(0x3f7d70a4u) > abs(n.z);
    float a = level ? 0.0f : 1.0f, b = level ? 1.0f : 0.0f;
    float3 t = float3(mad(b, n.y, -(a == 0.0f ? 0.0f : a * n.z)), b == 0.0f ? 0.0f : n.x * b, a == 0.0f ? 0.0f : a * n.x);
    float by = rsqrt(mad(t.z, t.z, mad(t.x, t.x, t.y * t.y)));
    f.t = t = float3(mul0(t.x, by), mul0(by, -t.y), mul0(t.z, by));
    f.s = float3(mad(t.y, n.z, -mul0(t.z, n.y)), mad(t.z, n.x, -mul0(t.x, n.z)), mad(t.x, n.y, -mul0(t.y, n.x)));
    return f;
}

// Sample i of a filtered texel: the texel of the probe that it reads, and N.L (nought: it is left out).
uint2 sample_of(Frame f, uint texel, uint i)
{
    float3 about = asfloat(half_vectors[(texel < 16u ? 0u : texel < 20u ? 8u : 16u) + i]);
    float3 h = mad(about.z, f.n, mad(about.x, f.t, mul0(about.y, f.s)));
    float3 v = 0.0f - f.n;
    float twice = mad(v.z, h.z, mad(v.y, h.y, mul0(v.x, h.x))) * 2.0f;
    float3 l = mad(twice, -h, v);
    float nl = saturate(mad(f.n.z, l.z, mad(f.n.y, l.y, mul0(f.n.x, l.x))));

    float ax = abs(l.x), ay = abs(l.y);
    float ratio = mul0(min(ay, ax), 1.0f / (asfloat(0x1f800000u) + max(ay, ax)));
    float p = mad(asfloat(0xbccdf082u), ratio, asfloat(0x3d2ba368u));
    p = mad(p, ratio, asfloat(0x3db4962eu));
    p = mad(p, ratio, asfloat(0xbe7d450eu));
    p = mad(p, ratio, asfloat(0x3bc9c25au));
    p = mad(p, ratio, asfloat(0x3f22dfbeu));
    float turned = ay < ax ? mad(-p, ratio, asfloat(0x3f7fffbcu)) : mad(p, ratio, asfloat(0x36887c4bu));
    float r = sqrt(1.0f - abs(l.z));
    float a = mad(r, -turned, r), b = mul0(turned, r);
    bool below = 0.0f > l.z;
    uint2 folded = asuint(below ? float2(1.0f - a, mad(-turned, r, 1.0f)) : float2(b, a)) ^ (asuint(l.xy) & 0x80000000u);
    float x = asfloat(folded.x), y = asfloat(folded.y);
    int column = max(0, min(7, int(mad(x + y, 4.0f, 4.0f)))), row = max(0, min(7, int(mad(y - x, 4.0f, 4.0f))));
    return uint2(uint(column) << 3 | uint(row), asuint(nl));
}

void take(inout float4 sum, uint which, uint2 of)
{
    float nl = asfloat(of.y);
    float4 c = cells[which << 6 | of.x];
    sum = 0.0f < nl ? float4(mad(c.w * nl, c.xyz, sum.xyz), mad(c.w, nl, sum.w)) : sum;
}

// The mean as the texture has it: plain, or in 9 bits a colour with one exponent.
float4 stored(float4 sum, float unscale, bool plain)
{
    float3 c = mul0(unscale, mul0(1.0f / sum.w, sum.xyz));
    if (plain) return float4(c, 0.0f);
    c = min(max(c, 0.0f), 65408.0f);
    uint top = 0x7f800000u & (125845504u + asuint(max(max(max(asfloat(0x37800000u), c.x), c.y), c.z)));
    uint3 m = asuint(asfloat(top) + c);
    return asfloat(m.z << 18 | (top << 4) + 268435456u | m.y << 9 | (511u & m.x)).xxxx;
}

RWTexture2D<float4> level_at(uint table) { return ResourceDescriptorHeap[min(tables.Load(table) & 0x0fffffffu, 999999u)]; }

uint half_of(float x) { return f32tof16(min(max(x, -65504.0f), 65504.0f)); }
uint pair(float low, float high) { return half_of(high) << 16 | (half_of(low) & 0xffffu); }
float2 halves(uint word) { return float2(f16tof32(word), f16tof32(word >> 16)); }
float2 rounded(float2 x) { return float2(f16tof32(half_of(x.x)), f16tof32(half_of(x.y))); }

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID)
{
    uint lane = WaveGetLaneIndex(), twin = lane ^ 4u;
    uint x = lane & 3u, which = (lane >> 2) & 1u, y = lane >> 3;
    uint texel = y << 2 | x;
    uint shifts = ud[1].w, scene_shift = (shifts & 3u) << 2;
    uint probe = (group.x + ud[1].z) * 2u + which;

    uint2 grid = scene.Load2(1796u + scene_shift);
    bool wanted = grid.y * grid.x * asuint(settings[31].y) > probe;
    float2 record = 0.0f; // its depth (below nought: none) and its normal
    if (wanted)
    {
        uint shift = (shifts >> 28) & 12u;
        record = probes.Load<float2>(min(probe * 12u + 4u, 2147483584u - shift) + shift);
        wanted = 0.0f <= record.x;
    }
    if (!WaveActiveAnyTrue(wanted)) return;

    // Four texels of the probe's light for a lane: (0, 0), (0, 1), (1, 0) and (1, 1).
    uint2 place = uint2(probe & 255u, probe >> 8);
    float2 at = scene.Load<float2>(1812u + scene_shift) * (1.0f + float2(place * 8u + uint2(x, y) * 2u));
    float4 green = light.GatherGreen(nearest, at), red = light.GatherRed(nearest, at), blue = light.GatherBlue(nearest, at);
    float2 scale = view.Load<float2>(shifts & 12u); // and one over it
    float dim = mul0(settings[29].x, exposure.Load(int3(0, 0, 0)).x);
    float4 own[4] = {
        float4(mul0(scale.x, float3(red.w, green.w, blue.w)), 0.0f), float4(mul0(scale.x, float3(red.x, green.x, blue.x)), 0.0f),
        float4(mul0(scale.x, float3(red.z, green.z, blue.z)), 0.0f), float4(mul0(scale.x, float3(red.y, green.y, blue.y)), 0.0f)
    };
    [unroll] for (uint i0 = 0u; i0 < 4u; ++i0)
    {
        float4 c = own[i0];
        own[i0].w = 1.0f / mad(mad(asfloat(0x3d93a92au), c.z, mad(asfloat(0x3e59999au), c.x, asfloat(0x3f372474u) * c.y)), dim, 1.0f);
    }

    [unroll] for (uint i3 = 0u; i3 < 4u; ++i3) cells[which << 6 | (x * 2u + (i3 >> 1)) << 3 | y * 2u + (i3 & 1u)] = own[i3];
    GroupMemoryBarrierWithGroupSync();

    bool plain = asuint(settings[2].w) == 0u;
    uint table = (ud[1].y >> 5) << 2;
    {
        // 4 x 4: samples 0 to 3 from the lane of the first probe, 4 to 7 from that of the second.
        Frame f = frame_of(texel);
        uint2 mine[4], others[4];
        [unroll] for (uint i = 0u; i < 4u; ++i) mine[i] = sample_of(f, texel, which << 2 | i);
        [unroll] for (uint i4 = 0u; i4 < 4u; ++i4) others[i4] = WaveReadLaneAt(mine[i4], twin);
        float4 sum = 0.0f;
        [unroll] for (uint i5 = 0u; i5 < 4u; ++i5) take(sum, which, which ? others[i5] : mine[i5]);
        [unroll] for (uint i6 = 0u; i6 < 4u; ++i6) take(sum, which, which ? mine[i6] : others[i6]);
        if (wanted) level_at(table + (plain ? 24u : 28u))[place * 4u + uint2(x, y)] = stored(sum, scale.y, plain);
    }
    {
        // 2 x 2 and 1: five texels. Lanes q and q + 5 of both probes work out two samples each of texel q, lane q adds them up.
        uint q = texel % 5u, r = (texel / 5u) << 1 | which;
        uint2 even = 0u, odd = 0u;
        if (texel < 10u)
        {
            Frame f = frame_of(16u + q);
            even = sample_of(f, 16u + q, r * 2u);
            odd = sample_of(f, 16u + q, r * 2u + 1u);
        }
        float4 sum = 0.0f;
        [unroll] for (uint i = 0u; i < 4u; ++i)
        {
            uint of = q + (i >> 1) * 5u;
            uint from = (of >> 2) << 3 | (i & 1u) << 2 | (of & 3u);
            uint2 first = WaveReadLaneAt(even, from), second = WaveReadLaneAt(odd, from);
            take(sum, which, first);
            take(sum, which, second);
        }
        if (wanted && texel < 5u)
        {
            float4 c = stored(sum, scale.y, plain);
            if (texel < 4u) level_at(table + (plain ? 12u : 20u))[place * 2u + uint2(texel & 1u, texel >> 1)] = c;
            else level_at(table + (plain ? 16u : 32u))[place] = c;
        }
    }

    // The surface of the probe.
    uint bytes = asuint(record.y);
    float3 b = mad(asfloat(0x3c008081u), float3((bytes >> 8) & 255u, bytes & 255u, (bytes >> 16) & 255u), -1.0f);
    float by = rsqrt(mad(b.z, b.z, mad(b.y, b.y, b.x * b.x)));
    float nx = b.x == 0.0f ? 0.0f : by * b.x, ny = b.y == 0.0f ? 0.0f : by * b.y, nz = b.z == 0.0f ? 0.0f : b.z * by;
    float side = 0.0f <= nz ? 1.0f : -1.0f;
    float side_y = side * ny, under = 1.0f / mad(b.z, by, side);
    float px = mul0(nx, under), py = mul0(under, ny), pxy = mul0(px, ny);
    float3 across = float3(nx, mad(px, nx, -side), pxy), along = float3(side_y, side * pxy, mad(py, side_y, -1.0f));

    // The directions of the four texels, two from the twin: the other probe has the same.
    float3 ds[4];
    {
        float3 d0 = direction(mad(0.25f, 0.5f + float2(x * 2u + which, y * 2u), -1.0f));
        float3 d1 = direction(mad(0.25f, 0.5f + float2(x * 2u + which, y * 2u + 1u), -1.0f));
        float3 e0 = WaveReadLaneAt(d0, twin), e1 = WaveReadLaneAt(d1, twin);
        ds[0] = which ? e0 : d0;
        ds[1] = which ? e1 : d1;
        ds[2] = which ? d0 : e0;
        ds[3] = which ? d1 : e1;
    }
    // Nought, but the compiler does not know it. A sum that began with its first product would keep the sign of a black texel's.
    float3 none = asfloat(probe * (probe + 1u) & 1u);
    float3 sh[9] = { none, none, none, none, none, none, none, none, none };
    [unroll] for (uint i1 = 0u; i1 < 4u; ++i1)
    {
        float3 d = ds[i1];
        float w1 = mad(d.z, nz, mad(d.x, across.x, mul0(d.y, along.x)));
        float w2 = mad(d.z, nx, mad(d.x, across.y, mul0(along.y, d.y)));
        float w3 = mad(d.z, ny, mad(d.x, across.z, mul0(d.y, along.z)));
        float3 c = mul0(scale.y, own[i1].xyz), e = asfloat(0x3dc90fdbu) * c;
        float g2 = asfloat(0x3f8bd89du) * w2, g3 = asfloat(0x3f8bd89du) * w3;
        sh[0] = mad(asfloat(0x3ce2dfcfu), c, sh[0]);
        sh[1] = mad(e, asfloat(0x3efa2a2cu) * w2, sh[1]);
        sh[2] = mad(e, asfloat(0x3efa2a2cu) * w1, sh[2]);
        sh[3] = mad(e, asfloat(0x3efa2a2cu) * w3, sh[3]);
        sh[4] = mad(e, mul0(g3, w1), sh[4]);
        sh[5] = mad(e, mul0(g2, w1), sh[5]);
        sh[6] = mad(e, mul0(g3, w2), sh[6]);
        sh[7] = mad(e, mad(asfloat(0x3f723897u), w1 * w1, asfloat(0xbea17b0fu)), sh[7]);
        sh[8] = mad(e, asfloat(0x3f0bd89du) * mad(w3, w3, -(w2 * w2)), sh[8]);
    }
    uint words[14] = {
        pair(sh[0].x, sh[0].y), pair(sh[0].z, sh[3].x), pair(sh[1].x, sh[1].y), pair(sh[1].z, sh[3].y),
        pair(sh[2].x, sh[2].y), pair(sh[2].z, sh[3].z), pair(sh[4].x, sh[4].y), pair(sh[4].z, sh[8].x),
        pair(sh[5].x, sh[5].y), pair(sh[5].z, sh[8].y), pair(sh[6].x, sh[6].y), pair(sh[6].z, sh[8].z),
        pair(sh[7].x, sh[7].y), pair(sh[7].z, 0.0f)
    };
    GroupMemoryBarrierWithGroupSync();
    [unroll] for (uint i2 = 0u; i2 < 14u; ++i2) cells[(which * 14u + i2) << 2 | texel >> 2][texel & 3u] = asfloat(words[i2]);
    GroupMemoryBarrierWithGroupSync();
    if (wanted && texel < 14u)
    {
        // Lanes l and l + 8, then l + 4, l + 2 and l + 1, rounded to halves each time.
        uint from = (which * 14u + texel) << 2;
        uint4 q0 = asuint(cells[from]), q1 = asuint(cells[from + 1u]), q2 = asuint(cells[from + 2u]), q3 = asuint(cells[from + 3u]);
        float2 a0 = rounded(halves(q2.x) + halves(q0.x)), a1 = rounded(halves(q2.y) + halves(q0.y));
        float2 a2 = rounded(halves(q2.z) + halves(q0.z)), a3 = rounded(halves(q2.w) + halves(q0.w));
        float2 a4 = rounded(halves(q3.x) + halves(q1.x)), a5 = rounded(halves(q3.y) + halves(q1.y));
        float2 a6 = rounded(halves(q3.z) + halves(q1.z)), a7 = rounded(halves(q3.w) + halves(q1.w));
        float2 b0 = rounded(a4 + a0), b1 = rounded(a5 + a1), b2 = rounded(a6 + a2), b3 = rounded(a7 + a3);
        float2 all = rounded(b3 + b1) + rounded(b2 + b0);
        uint shift = (shifts >> 26) & 12u;
        harmonics.Store(min(probe * 56u + ((texel & 12u) << 2), 2147483584u - shift) + shift + ((texel & 3u) << 2), pair(all.x, all.y));
    }
}
