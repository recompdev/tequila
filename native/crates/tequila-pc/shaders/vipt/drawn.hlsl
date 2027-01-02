// The lamps the title draws one by one on the picture, each as a body with a program of its own: those of
// what is further off than its lists of tiles go, or that it keeps apart from them. Its rays know none of
// them, so a quay across the water was lit to look at and dark in the water. Run where the title draws them,
// with the constants and tables of its draw: "drawn" of them, of one kind.
#include "shared.hlsli"
// (All of what the host sets for a draw may still change until the list is run.)
// (The sampler is the one the others of ours have.)
#define SAMPLER "StaticSampler(s0,filter=FILTER_MIN_MAG_MIP_LINEAR,addressU=TEXTURE_ADDRESS_WRAP,addressV=TEXTURE_ADDRESS_WRAP,addressW=TEXTURE_ADDRESS_WRAP)"
#define RS_DRAWN "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), RootConstants(num32BitConstants=5, b0), " \
    "SRV(t0, flags=DATA_VOLATILE), SRV(t1, flags=DATA_VOLATILE), " \
    "DescriptorTable(SRV(t0, space=2, numDescriptors=22, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE)), UAV(u247, space=1), " \
    "DescriptorTable(SRV(t0, space=3, numDescriptors=22, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE)), " SAMPLER
// How many lamps, their kind, and where three buffers begin in their views.
cbuffer Draw : register(b0) { uint drawn, kind, listAt, animAt, countAt; };
ByteAddressBuffer firstOf : register(t0), counts : register(t1);
ByteAddressBuffer lampList : register(t0, space2), anims : register(t1, space2);
Texture2D<float4> weights : register(t8, space2), huesOfPlates : register(t14, space2), hues : register(t15, space2);
// The pictures that lamps throw, by kind (the same views again, as another shape).
Texture2DArray<float4> thrown : register(t20, space2), thrownByPlates : register(t19, space2);
TextureCubeArray<float4> thrownAround : register(t20, space3);
SamplerState wrapLinear : register(s0);
RWByteAddressBuffer world : register(u247, space1);

uint3 at3(uint at) { return lampList.Load3(at); }
uint4 at4(uint at) { return lampList.Load4(at); }
float3 texel(Texture2D<float4> t, float2 uv)
{
    uint2 size;
    t.GetDimensions(size.x, size.y);
    return size.x ? t.Load(int3(min(uint2(frac(uv) * float2(size)), size - 1u), 0)).rgb : 1.0;
}
// How much light such a picture lets through, all in all: what it lights is a few pixels large from here.
float3 middle(Texture2DArray<float4> t, uint slice)
{
    uint w, h, slices, levels;
    t.GetDimensions(0u, w, h, slices, levels);
    if (w == 0u || slice >= slices) return 1.0;
    float3 sum = 0.0;
    // (Within its cone: not the corners.)
    [loop] for (uint i = 0; i < 16u; i++)
    {
        uint2 c = uint2(i & 3u, i >> 2);
        if ((c.x == 0u || c.x == 3u) && (c.y == 0u || c.y == 3u)) continue;
        sum += t.SampleLevel(wrapLinear, float3((float2(c) + 0.5) * 0.25, slice), max(float(levels) - 3.0, 0.0)).rgb;
    }
    return all(isfinite(sum)) ? max(sum / 12.0, 0.0) : 1.0;
}
float3 middle(TextureCubeArray<float4> t, uint slice)
{
    uint w, h, slices, levels;
    t.GetDimensions(0u, w, h, slices, levels);
    if (w == 0u || slice >= slices) return 1.0;
    float3 sum = 0.0;
    [loop] for (uint i = 0; i < 8u; i++)
        sum += t.SampleLevel(wrapLinear, float4(float3(i & 1u, (i >> 1) & 1u, i >> 2) * 2.0 - 1.0, slice), max(float(levels) - 2.0, 0.0)).rgb;
    return all(isfinite(sum)) ? max(sum / 8.0, 0.0) : 1.0;
}
#include "pens.hlsli"

[RootSignature(RS_DRAWN)]
[numthreads(64, 1, 1)]
void lampsDrawn(uint3 id : SV_DispatchThreadID)
{
    uint now = world.Load(0);
    if (id.x >= drawn || kind > 3u || world.Load(4) != MAGIC) return;
    // How long one is, by kind.
    const uint4 size = uint4(80u, 92u, 84u, 88u);
    uint at = listAt + (firstOf.Load(0u) + id.x) * size[kind];
    uint4 a = at4(at), b = at4(at + 16u), c = at4(at + 32u), d = at4(at + 48u), e = at4(at + 64u);
    float3 place = asfloat(a.xyz), axis = asfloat(b.xyz), side = asfloat(c.xyz);
    float reach = abs(asfloat(a.w)), power, across = 0.0, up = 0.0, lean = 0.0, start = 1.0;
    float4 plane;
    float2 turn;
    uint look, hue;
    if (kind == 0u) { power = asfloat(b.w); look = c.w; plane = asfloat(uint4(at3(at + 52u), e.x)); hue = e.y; turn = asfloat(e.zw); }
    else if (kind == 1u)
    {
        look = b.w; lean = asfloat(d.y); start = -asfloat(c.w) * lean; power = asfloat(d.z); plane = asfloat(e);
        uint3 l = at3(at + 80u); hue = l.x; turn = asfloat(l.yz);
    }
    else if (kind == 2u) { look = b.w; up = asfloat(c.w); power = asfloat(d.x); plane = asfloat(uint4(d.zw, e.xy)); hue = e.z; turn = asfloat(uint2(e.w, at3(at + 72u).z)); }
    else
    {
        across = 0.5 * asfloat(b.w); up = 0.5 * asfloat(c.w); plane = asfloat(d); power = asfloat(e.x); hue = e.z; look = e.w;
        turn = asfloat(at3(at + 76u).yz);
    }
    float3 rgb = float3(hue & 255u, (hue >> 8) & 255u, (hue >> 16) & 255u) * (power / 255.0);
    // Some change by a picture of colours over time, each from a place of its own in it.
    uint which = (look >> 8) & 0xffffu;
    if (which < counts.Load(556u + countAt))
    {
        uint4 g = anims.Load4(which * 16u + animAt);
        float2 uv = asfloat(g.xy) + turn;
        Texture2D<float4> h = ResourceDescriptorHeap[min(g.z & 0x7ffffffu, 0x9423eu)], w = ResourceDescriptorHeap[min(g.w & 0x7ffffffu, 0x9423eu)];
        rgb *= texel(h, uv) * texel(w, uv).x;
    }
    else if (any(asuint(turn)))
    {
        if (kind == 3u) rgb *= texel(huesOfPlates, turn); else rgb *= texel(hues, turn);
        rgb *= texel(weights, turn).x;
    }
    uint picture = look & 255u;
    if (picture != 255u)
    {
        if (kind == 1u) rgb *= middle(thrown, picture);
        else if (kind == 3u) rgb *= middle(thrownByPlates, picture);
        else rgb *= middle(thrownAround, picture);
    }
    // What it gives a place 1 m off, over a size that only plates have.
    float r2 = kind == 3u ? 4.0 * across * up : 1.0;
    rgb *= kind == 3u ? 6.2831853 / max(r2, 1e-6) : 1.0;
#ifdef SHOW
    uint nth;
    world.InterlockedAdd(OFF_RECORD, 1u, nth);
    if (nth == 0u) world.Store4(OFF_RECORD + 16u, uint4(now, listAt, animAt, counts.Load(556u + countAt)));
    if (nth < 16000u)
    {
        world.Store4(OFF_RECORD + 64u + nth * 64u, a);
        world.Store4(OFF_RECORD + 80u + nth * 64u, uint4(asuint(rgb * r2), kind | id.x << 2));
        world.Store4(OFF_RECORD + 96u + nth * 64u, uint4(b.xyz, look));
        world.Store4(OFF_RECORD + 112u + nth * 64u, uint4(asuint(across), asuint(up), hue, now));
    }
#endif
    if (!all(isfinite(rgb)) || !all(isfinite(place)) || !(reach > 0.0) || !(lum(rgb) * r2 > 0.0)) return;
    // What it lights is smaller than a pixel from here.
    if (reach + up < 0.0015 * distance(place, asfloat(world.Load3(80)))) return;
    axis *= rsqrt(max(dot(axis, axis), 1e-20));
    uint half_ = now & 1u, n;
    world.InterlockedAdd(OFF_LOT + 4u + half_ * 4u, 1u, n);
    if (n >= LOTS) return;
    uint to = lotAt(half_, n);
    world.Store4(to, uint4(a.xyz, asuint(1.0 / (reach * reach))));
    world.Store4(to + 16u, uint4(asuint(rgb), kind));
    world.Store4(to + 32u, uint4(asuint(axis), asuint(r2)));
    world.Store4(to + 48u, uint4(f32tof16(lean) | f32tof16(start) << 16, f32tof16(across) | f32tof16(0.5 * up * (kind == 2u ? 1.0 : 2.0)) << 16, 0u, 0u));
    world.Store4(to + 64u, asuint(plane));
    intoPens(half_, n, place, reach + (kind == 2u ? 0.5 * up : 0.0), mixed(n ^ mixed(now)));
}
