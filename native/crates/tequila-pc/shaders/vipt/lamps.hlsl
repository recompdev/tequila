// Runs on the root signature of indirect_light_probes:CS_IrradianceCache_Shade
// (a53a7977fe762268): copies the title's live lights, sun and sky, with the
// title's own bindings and constants, into the private buffer.
// (Not as VIPT 0.4.2 has it: "lampsMask" reads several cells at a time.)
#include "shared.hlsli"

#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
#endif
cbuffer CbView : register(b134, space1) { uint4 cbView[13]; };
cbuffer CbSky : register(b129, space1) { uint4 cbSky[181]; };
cbuffer CbCloud : register(b130, space1) { uint4 cbCloud[36]; };
ByteAddressBuffer expBuf : register(t128, space1);
ByteAddressBuffer sunBuf : register(t131, space1);
ByteAddressBuffer envBuf : register(t130, space1);
ByteAddressBuffer lightBuf : register(t0, space2);
ByteAddressBuffer frameBuf : register(t2, space2);
ByteAddressBuffer colourBuf : register(t3, space2);
Buffer<float4> gridBuf : register(t10, space2);
Texture2D<float4> skyAtlas : register(t19, space2);
Texture2D<float4> cloudMap : register(t20, space2);
Texture1D<float4> airLut : register(t21, space2);
TextureCube<float4> skyCube : register(t33, space2);
SamplerState linearClamp : register(s2, space0);
RWByteAddressBuffer world : register(u247, space1);

#ifdef NUMBERS
uint bias(uint shift) { return startOf((shift >> 1) + 1u); }
uint expBias() { return startOf(0u); }
#else
uint bias(uint shift) { return (ud[2].y >> shift) & 12u; }
uint expBias() { return (ud[2].y & 3u) << 2; }
#endif
#define FRAME(o) (frameBuf.Load((o) + bias(24)))
#define FRAMEF(o) (asfloat(FRAME(o)))

[numthreads(1, 1, 1)]
void lampsBegin()
{
    world.Store4(OFF_MASK, 0);
    world.Store4(OFF_MASK + 16, 0);
    world.Store(76, 0);
    world.Store(OFF_FAR + 4u, 0u);
    [unroll] for (uint i = 0; i < 28; i++) world.Store4(OFF_LOOK + i * 16u, 0);
}

// Union of the light masks of every cell of the title's world light grid.
[numthreads(64, 1, 1)]
void lampsMask(uint3 id : SV_DispatchThreadID)
{
    uint n = min(FRAME(1772), 64u);
    uint cells = 6u * n * n * n;
    uint used[8] = { 0, 0, 0, 0, 0, 0, 0, 0 };
    // (Few threads run here, and each only waits for memory: so it asks for four cells at once, and then for all their words, which lie side by side.)
    for (uint c = id.x; c < cells; c += 4u * 4096u)
    {
        uint4 first;
        uint i;
        [unroll] for (i = 0u; i < 4u; i++) first[i] = c + i * 4096u < cells ? asuint(gridBuf[(c + i * 4096u) * 8u].x) : 0u;
        [unroll] for (i = 0u; i < 4u; i++)
        {
            used[0] |= first[i] & 0xffffff00u;
            if (first[i] & 127u)
                [unroll] for (uint j = 0u; j < 7u; j++)
                {
                    uint more = asuint(gridBuf[(c + i * 4096u) * 8u + j + 1u].x);
                    used[j + 1u] |= (first[i] >> j) & 1u ? more : 0u;
                }
        }
    }
    [unroll] for (uint k = 0; k < 8; k++)
        if (used[k]) world.InterlockedOr(OFF_MASK + 4u * k, used[k]);
}

uint lightWord(uint at) { return lightBuf.Load(at + bias(28)); }
#include "lamp.hlsli"

[numthreads(64, 1, 1)]
void lampsCopy(uint3 id : SV_DispatchThreadID)
{
    uint bit = id.x;
    if (bit == 0)
    {
        world.Store(OFF_FAR + 8u, FRAME(1788));
        float3 cam = -asfloat(cbView[12].xyz);
        world.Store4(80, uint4(asuint(cam), world.Load(0)));
        uint sb = bias(4);
        float3 dir = -asfloat(sunBuf.Load3(288 + sb));
        float3 col = asfloat(sunBuf.Load3(316 + sb));
        float factor = asfloat(envBuf.Load(180 + bias(2)));
        float3 air = airLut.SampleLevel(linearClamp, exp2(0.25 * log2(0.000125 * max(cam.z, 1.0))), 0.0).xyz;
        float3 e = col * factor * air * FRAMEF(1808);
        bool ok = all(isfinite(dir)) && abs(dot(dir, dir) - 1.0) < 0.05 && all(isfinite(e)) && any(e > 0.0);
        world.Store4(48, uint4(asuint(ok ? normalize(dir) : float3(0, 0, 1)), ok ? 1u : 0u));
        world.Store3(64, asuint(ok ? max(e, 0.0) : float3(0, 0, 0)));
        world.Store4(320, cbCloud[33]); world.Store4(336, cbCloud[34]); world.Store4(352, cbCloud[35]);
        float2 thick = asfloat(frameBuf.Load2(580u + bias(24)));
        bool known = all(isfinite(asfloat(cbCloud[33]))) && all(isfinite(asfloat(cbCloud[34]))) && all(isfinite(asfloat(cbCloud[35])))
                  && any(asfloat(cbCloud[33].xyz) != 0.0) && all(isfinite(thick));
        world.Store3(368, uint3(asuint(thick), known ? 1u : 0u));
    }
    if (bit < 8u || !(world.Load(OFF_MASK + 4u * (bit >> 5)) & (1u << (bit & 31u)))) return;
    uint at = (bit - 8u) << 9;
    uint w24 = lightWord(at + 24), w44 = lightWord(at + 44), w72 = lightWord(at + 72), type = w24 >> 30;
    // The light it gives, and the share of it the title lets bounce.
    float4 colour = asfloat(colourBuf.Load4(((lightWord(at + 16) & 511u) << 4) + bias(22)));
    float3 pos = lampPlace(at), rgb = lampColour(at, colour);
    float r2 = lampSize2(at), bounce = lampBounce(at, FRAMEF(1788));
    if (!all(isfinite(rgb)) || !all(isfinite(pos)) || !(lum(rgb) * r2 > 0.0)) return;
    // The same lamp in the last frame: was it as bright? (The same by its kind, size and reach too: the
    // title's list changes its order, and of two lamps a foot apart one stood where the other had been.
    // The bright one seemed to have gone out, and all the light known around was forgotten, over and over.)
    uint its = type ^ (lightWord(at + 12) & 65535u) * 0x9e3779b1u ^ w44 * 0x85ebca77u;
    float3 whole = pos + asfloat(cbView[12].xyz) * -1.0;
    uint kept = OFF_OLD + (bit - 8u) * 32u;
    uint4 was = world.Load4(kept), glow = world.Load4(kept + 16u);
    world.Store4(kept, uint4(asuint(whole), world.Load(0)));
    world.Store4(kept + 16u, uint4(asuint(max(rgb, 0.0)), its));
    // (not those of vehicles: a car that passes changes nothing on most of what is
    // in sight, and all the light known there was forgotten each time one did)
    if (!(w24 & 0xC20000u) && glow.w == its && was.w + 1u >= world.Load(0) && distance(asfloat(was.xyz), whole) < 0.5)
    {
        float3 old = asfloat(glow.xyz);
        float part = lum(max(old, rgb)) * r2 / (dot(pos, pos) + 9.0), gone = lum(abs(old - rgb)) * r2 / (dot(pos, pos) + 9.0);
        // Each counts by its share, in steps that cannot overflow.
        float shown = part * asfloat(world.Load(28)) / max(asfloat(world.Load(124)), 1e-6);
        uint size = isfinite(shown) ? uint(clamp(shown * 4096.0, 0.0, 1e6)) : 0u;
        world.InterlockedAdd(984, uint(saturate(gone / max(part, 1e-20)) * float(size)));
        world.InterlockedAdd(988, size);
    }
    // The picture of its beam is ours to read, but for the flat ones. Those of
    // vehicles, by the title's own mark, stay with it: their beams are made to
    // reach far, and their own bodies must not shade them.
    uint beam = lightWord(at + 48) & 0xffffffu;
    bool keep = (beam != 0u && type == 3u) || (w24 & 0xC20000u);
    uint slot;
    world.InterlockedAdd(76, 1u, slot);
    world.InterlockedAdd(OFF_FAR + 4u, 1u);
    lampKeep(at, OFF_LAMP + slot * LAMP_SIZE, OFF_BEAM + slot * 32u, OFF_CLIP + slot * 256u, pos, rgb, r2, bounce, bit - 8u, keep);
    [unroll] for (uint f = 0; f < 11u; f++)
        if (w24 & (0x20000u << f)) world.InterlockedAdd(OFF_LOOK + f * 4u, 1u);
    if (w72 & 1023u) world.InterlockedAdd(OFF_LOOK + 44u, 1u);
    if (keep) world.InterlockedAdd(OFF_LOOK + 48u, 1u);
    if (bounce <= 0.0) world.InterlockedAdd(OFF_LOOK + 52u, 1u);
    if (!(lightWord(at + 96) >> 24)) world.InterlockedAdd(OFF_LOOK + 56u, 1u);
    if (type == 3u) world.InterlockedAdd(OFF_LOOK + 60u, 1u);
    if (slot < 12u)
    {
        world.Store4(OFF_LOOK + 64u + slot * 32u, uint4(type | (w24 & 0xffff0000u & 0x3fffffffu), asuint(f16tof32(w44 & 65535u)), asuint(f16tof32(w44 >> 16)), lightWord(at + 88)));
        world.Store4(OFF_LOOK + 80u + slot * 32u, uint4(asuint(f16tof32(w72 >> 16)), asuint(bounce), w72 & 1023u, asuint(length(pos))));
    }
}

// The sky a ray that leaves the scene finds. The title has two pictures of it:
// one in all directions, and one for each stretch of the world, which it takes
// only for what lies more than 100 m away. Ours start near the camera: the first
// alone, or the light would jump as the camera goes from one stretch to the next.
float3 skyFrom(float3 d)
{
    // The title's picture goes black over the last two degrees above the horizon, where the sky it
    // draws is at its brightest: what lies just over that stands for it.
    d.z = max(d.z, 0.045 * max(abs(d.x), abs(d.y)));
    float3 v = skyCube.SampleLevel(linearClamp, d, 0.0).rgb * (asfloat(expBuf.Load(8 + expBias())) * FRAMEF(1832));
    return all(isfinite(v)) ? max(v, 0.0) : 0.0;
}
// For the log: what the other picture has overhead where the camera is.
float skyHere()
{
    uint tiles = cbSky[173].w, res = cbSky[177].x;
    float reach = asfloat(cbSky[174].x);
    if (tiles == 0u || res == 0u || !(reach > 0.0)) return 0.0;
    int2 cell = int2(floor(float(tiles) * (-asfloat(cbView[12].xy) / reach + 1.0)));
    cell -= int2(floor(float2(cell) / float(tiles))) * int(tiles);
    return lum(skyAtlas.SampleLevel(linearClamp, (float2(cell) + 0.5) / float(tiles), 0.0).rgb) * asfloat(expBuf.Load(8 + expBias())) * FRAMEF(1832);
}

// Fine enough for a mirror.
[numthreads(8, 8, 1)]
void skyFine(uint3 id : SV_DispatchThreadID)
{
    float3 d = octDecode((float2(id.xy) + 0.5) / float(FINE_N));
    if (d.z < -0.05) return;
    world.Store2(OFF_FINE + (id.y * FINE_N + id.x) * 8u, packHalf4(skyFrom(normalize(float3(d.xy, max(d.z, 0.004)))), 0.0));
}

[numthreads(8, 8, 1)]
void sky(uint3 id : SV_DispatchThreadID)
{
    float3 d = octDecode((float2(id.xy) + 0.5) / float(SKY_N));
    float3 v = skyFrom(normalize(float3(d.xy, max(d.z, 0.01))));
    world.Store2(OFF_SKY + (id.y * SKY_N + id.x) * 8u, packHalf4(v, 0.0));
    if (any(id.xy != 0u)) return;
    world.Store(96, world.Load(0));
    world.Store4(OFF_PATH + 620u, uint4(min(cbSky[173].w, 65535u) | min(cbSky[177].x, 65535u) << 16, cbSky[174].x,
        f32tof16(lum(skyFrom(float3(0.0, 0.0, 1.0)))) | f32tof16(skyHere()) << 16, f32tof16(FRAMEF(1820)) | f32tof16(FRAMEF(1824) * 0.01) << 16));
}

// The shadow the clouds throw, as the title's own light passes sample it.
[numthreads(8, 8, 1)]
void clouds(uint3 id : SV_DispatchThreadID)
{
    float3 v = cloudMap.SampleLevel(linearClamp, (float2(id.xy) + 0.5) / float(CLOUD_N), 1.0).xyz;
    v = clamp(all(isfinite(v)) ? v : 0.0, -65000.0, 65000.0);
    world.Store2(OFF_CLOUD + (id.y * CLOUD_N + id.x) * 8u, uint2(f32tof16(v.x) | (f32tof16(v.y) << 16), f32tof16(v.z)));
}
