// e819d0b31c213166, pixel. A surface whose picture is a list of atlas rectangles
// over a plain colour, with a normal map, behind a5a65da1ad3cd81a. Six targets.
#ifndef QUAD_MASK
// BINDS: 5ffd2b5aba98ac49
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo e819d0b31c213166.pixel.dxil shaders/native/e819d0b31c213166.pixel.hlsl
#else
// BINDS: c5e2251f43c92423
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -D QUAD_MASK=1 -Fo e819d0b31c213166.quad-mask-pixel.dxil shaders/native/e819d0b31c213166.pixel.hlsl
#endif
// The one implicit sample is behind a branch on a quad vote, which DXC reports as
// sensitive to waves. All four lanes of a quad take it together.
#pragma dxc diagnostic ignored "-Winline-asm"
#include "words.hlsli"

cbuffer Roots    : register(b0) { uint4 root[5]; }
cbuffer Material : register(b128, space1) { float4 material[4096]; }
SamplerState maskSampler  : register(s0);
SamplerState atlasSampler : register(s1);
ByteAddressBuffer tables    : register(t252, space1);
ByteAddressBuffer instance  : register(t129, space1);
ByteAddressBuffer frame     : register(t128, space1);
ByteAddressBuffer instances : register(t3, space2);
ByteAddressBuffer textures  : register(t2, space2);
ByteAddressBuffer clips     : register(t1, space2);
ByteAddressBuffer pages     : register(t0, space2);

static const uint LIMIT = 2147483584u;

struct Input {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    float4 unused : TEXCOORD1;
    float3 normal : TEXCOORD2;
    float3 bitangent : TEXCOORD7;
    float3 tangent : TEXCOORD8;
    float4 clip : TEXCOORD4;
};

struct Output {
    float4 color : SV_Target0;
    float4 normal : SV_Target1;
    float4 cover : SV_Target2;
    float4 dither : SV_Target3;
    float4 world : SV_Target4;
    float4 light : SV_Target5;
};

uint heapSlot(uint word) { return min(word & 134217727u, 606782u); }

Output main(Input input)
{
#ifdef QUAD_MASK
    const uint zero = root[4].y;
    const uint2 user = root[4u + zero].xz;
    const uint2 pixel = uint2(input.position.xy) & 1u;
    if (((user.x >> (pixel.x | (pixel.y << 1))) & 1u) == 0u) discard;
    const uint shifts = user.y;
#else
    const uint zero = root[4].x;
    const uint shifts = root[4u + zero].y;
#endif

    // The same for the whole draw.
    const float4 m3 = material[3u + zero], m6 = material[6u + zero], m7 = material[7u + zero];
    const float specular = material[8u + zero].x;
    const Buf list = buf(tables.Load((root[2u + zero].y >> 5) * 4u + 12u));
    ByteAddressBuffer rects = ResourceDescriptorHeap[list.slot];
    uint size;
    rects.GetDimensions(size);
    const uint last = ((max(size, list.base) - list.base) >> 6) - 1u;

    const uint object = instance.Load(20u + (shifts & 12u));
    const uint objectShift = (shifts >> 22) & 12u;
    const uint clip = instances.Load(min(object * 48u + 44u, LIMIT - objectShift) + objectShift) & 65535u;
    const uint2 span = clips.Load2(clip * 12u + ((shifts >> 26) & 12u));
    const float time = m3.w;
    const float pageAt = max(min(time, 0.0f), min(max(time, 0.0f), float(span.y))) + float(span.x);
    // The page is below 5999, so all three rows of it are far below the limit.
    const uint page = uint(min(max(pageAt, 0.0f), 5999.0f)) * 48u + ((shifts >> 28) & 12u);
    const uint4 head = pages.Load4(page);
    const float4 bands = pages.Load<float4>(page + 16u);
    const float3 plain = pages.Load<float3>(page + 32u);
    const uint count = min(head.x & 65535u, 128u);
    const uint first = head.x >> 16;

    const float2 uv = input.uv;
    float mask = 0.0f;
    [branch]
    if (material[4u + zero].x != 0.0f)
    {
        const float4 window = material[5u + zero];
        const uint textureShift = (shifts >> 24) & 12u;
        const uint at = min(root[3u + zero].z, LIMIT - textureShift) + textureShift;
        Texture2D<float4> maskMap = ResourceDescriptorHeap[heapSlot(textures.Load(at))];
        mask = maskMap.SampleLevel(maskSampler, mad(window.zw, uv, -window.xy), 0.0f).x;
    }

    // The first rectangle of this time that holds the point. Its number is the
    // same for all pixels in a round, so form 0's WaveReadLaneFirst of it gives
    // the number itself. Time and corners share a line and are read together.
    // `last` ends the buffer, so no address here needs the clamp of form 0.
    // Two a round: their reads are under way together, and the first of the two
    // wins as before. (Three or four hold so much that they are slower than one.)
    bool hit = false;
    uint rectAt = 0u;
    float4 corners = 0.0f;
    [loop]
    for (uint i = 0u; i < count; i += 2u)
    {
        const uint at = (min(first + i, last) << 6) + list.base;
        const uint next = (min(first + i + 1u, last) << 6) + list.base;
        const float4 r = rects.Load<float4>(at), r2 = rects.Load<float4>(next);
        const float when = rects.Load<float>(at + 52u), when2 = rects.Load<float>(next + 52u);
        const bool here = and(when == time, !any(or(r.xy > uv, r.zw < uv)));
        const bool there = and(and(when2 == time, i + 1u < count), !any(or(r2.xy > uv, r2.zw < uv)));
        [branch]
        if (or(here, there))
        {
            hit = true;
            rectAt = here ? at : next;
            corners = here ? r : r2;
            break;
        }
    }

    // Quads enter together, so both implicit and quad derivatives are defined.
    float cover = 0.0f;
    float3 color = 0.0f;
    float2 bump = -1.0f;
    const bool hitX = QuadReadAcrossX(uint(hit)) != 0u;
    const bool hitY = QuadReadAcrossY(uint(hit)) != 0u;
    const bool hitD = QuadReadAcrossDiagonal(uint(hit)) != 0u;
    [branch]
    if (hit || hitX || hitY || hitD)
    {
        float2 atlasUV = 0.0f;
        float2 scale = 0.0f;
        uint3 maps = 0u;
        float4 tint = 0.0f;
        [branch]
        if (hit)
        {
            const float4 to = rects.Load<float4>(rectAt + 16u);
            tint = rects.Load<float4>(rectAt + 32u);
            // Pictures and signs are in different maps of the page.
            maps.x = rects.Load(rectAt + 60u) == 0u ? head.y : head.z;
            const float2 inside = uv - corners.xy;
            const float2 inv = rcp(corners.zw - corners.xy);
            const float2 extent = to.zw - to.xy;
            atlasUV = mad(select(inside == 0.0f, 0.0f, inside * inv), extent, to.xy);
            scale = inv * extent;
        }

        // Form 0 leaves the coordinates of the other pixels of such a quad
        // undefined. Continue the map of a neighbour for the derivatives.
        [branch]
        if (!(hit && hitX && hitY && hitD))
        {
            const float4 own = float4(atlasUV - uv * scale, scale);
            const float4 x = QuadReadAcrossX(own), y = QuadReadAcrossY(own), d = QuadReadAcrossDiagonal(own);
            const uint own1 = maps.x;
            const uint mapX = QuadReadAcrossX(own1), mapY = QuadReadAcrossY(own1), mapD = QuadReadAcrossDiagonal(own1);
            if (!hit)
            {
                const float4 near = hitX ? x : hitY ? y : d;
                atlasUV = mad(uv, near.zw, near.xy);
                maps.x = hitX ? mapX : hitY ? mapY : mapD;
            }
        }

        const float2 uv0 = QuadReadLaneAt(uv, 0u);
        const float2 dx = (QuadReadLaneAt(uv, 1u) - uv0) * 0.5f;
        const float2 dy = (QuadReadLaneAt(uv, 2u) - uv0) * 0.5f;
        Texture2D<float4> shape = ResourceDescriptorHeap[NonUniformResourceIndex(heapSlot(maps.x))];
        const float inkAt = shape.Sample(atlasSampler, atlasUV).x;

        // The threshold falls with the distance. All four pixels use the sample:
        // were it needed only where `hit` is set, DXC would sink it in there.
        const float4 p = input.clip;
        const float away = sqrt(mad(p.w, p.w, mad(p.z, p.z, mad(p.y, p.y, p.x * p.x))));
        const float s = saturate(0.0714285746f * (away - 1.0f));
        const float ramp = ((s * s) * away) * mad(-2.0f, s, 3.0f);
        const float soft = min(1.0f, mul0(ramp, rcp(m3.z)));
        const bool inked = and(hit, !(inkAt < max(0.0199999996f, m3.x - min(m3.y, soft))));
        color = tint.w * tint.xyz;
        [branch]
        if (inked)
        {
            cover = 1.0f;
            Texture2D<float4> bumps = ResourceDescriptorHeap[heapSlot(head.w)];
            bump = mad(bumps.SampleGrad(atlasSampler, atlasUV, dx, dy).xy, 2.0f, -1.0f);
        }
    }

    // Four lines across the surface show the plain colour.
    const bool band = any(!(0.00499999989f < abs(bands - uv.y)));
    color = mad(plain - color, band ? 1.0f : 0.0f, color);
    cover = band ? 1.0f : cover;

    const float alpha = mad(1.0f - cover, mask, cover);
    const float alpha2 = alpha * alpha;
    const float level = log2(alpha2);
    const float luma = mad(0.0720999986f, color.z, mad(0.212500006f, color.x, 0.715399981f * color.y));

    const float up = sqrt(max(9.99999975e-05f, mad(-bump.x, bump.x, mad(-bump.y, bump.y, 1.0f))));
    const float3 n = mad(up, input.normal, mad(bump.y, input.bitangent, bump.x * input.tangent));

    // An octahedron in two numbers of twelve bits, of which two bytes are kept.
    const float inv = rcp((abs(n.y) + abs(n.x)) + abs(n.z));
    const float fold = saturate(n.z * -inv);
    const float2 e = mad(n.xy, inv, select(n.xy >= 0.0f, fold, -fold));
    const uint2 q = uint2(mad(2047.5f, e, 2047.5f));
    const uint2 kept = uint2(q.x, (q.x >> 8) | (q.y << 4)) & 255u;

    const float tick = float((frame.Load(1520u + ((shifts & 3u) << 2)) + 19u) & 63u);
    const float2 dot2 = mad(5.58823776f, tick, input.position.xy);
    const float noise0 = min(frac(mad(0.0671105608f, dot2.x, 0.00583714992f * dot2.y)), 0.99999994f);
    const float noise1 = min(frac(52.9829178f * noise0), 0.99999994f);
    const float offset = mad(noise1, 0.00784313772f, -0.00392156886f);

    Output o;
    o.color = float4(color, alpha);
    o.normal = float4(0.0f, 0.00392156886f * float2(kept), mul0(m7.y, exp2(mul0(m7.z, level))));
    o.cover = float4(0.0f, 0.0f, 0.0f, alpha);
    o.dither = float4(saturate(0.5f + offset), saturate(offset), 1.0f, mul0(m7.w, exp2(mul0(specular, level))));
    o.world = float4(mad(n, 0.5f, 0.5f), mul0(m6.w, exp2(mul0(m7.x, level))));
    o.light = float4(0.0f, 0.0f, 0.0f, (m6.x * alpha2) * (1.0f - luma));
    return o;
}
