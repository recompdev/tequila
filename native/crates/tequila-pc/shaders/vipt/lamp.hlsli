// One of the title's lamps as ours are kept. "lightWord" reads its 512 bytes.
float3 lampPlace(uint at) { return float3(asfloat(lightWord(at)), asfloat(lightWord(at + 4)), asfloat(lightWord(at + 8))); }
float3 lampColour(uint at, float4 colour) { return colour.rgb * colour.a * asfloat(lightWord(at + 88)); }
float lampSize2(uint at)
{
    uint w44 = lightWord(at + 44);
    float a = f16tof32(w44 & 65535u), b = f16tof32(w44 >> 16);
    return lightWord(at + 24) >> 30 == 3u ? 4.0 * a * b : a * a;
}
// The share of its light the title lets bounce.
float lampBounce(uint at, float all_)
{
    float bounce = f16tof32(32736u & (lightWord(at + 16) >> 17)) * all_;
    return (lightWord(at + 24) & 0x20000u) || (lightWord(at + 108) & 0x1000000u) || !(bounce > 0.0) || !isfinite(bounce) ? 0.0 : bounce;
}
// Its 96 bytes to "to", those of OFF_BEAM to "beam_", those of OFF_CLIP to "clip". "keep": the
// title goes on lighting the picture with it.
void lampKeep(uint at, uint to, uint beam_, uint clip, float3 pos, float3 rgb, float r2, float bounce, uint number, bool keep)
{
    uint w12 = lightWord(at + 12), w16 = lightWord(at + 16), w20 = lightWord(at + 20), w24 = lightWord(at + 24), w28 = lightWord(at + 28);
    uint w32 = lightWord(at + 32), w36 = lightWord(at + 36), w44 = lightWord(at + 44), type = w24 >> 30;
    float3 dir = float3(f16tof32(w20), f16tof32(w20 >> 16), f16tof32(w24 & 65535u));
    float3 side = float3(f16tof32(w32), f16tof32(w32 >> 16), f16tof32(w36 & 65535u));
    dir *= rsqrt(max(dot(dir, dir), 1e-20));
    side *= rsqrt(max(dot(side, side), 1e-20));
    world.Store4(to, uint4(asuint(pos), asuint(f16tof32(w12 & 65535u))));
    world.Store4(to + 16, uint4(asuint(max(rgb, 0.0)), type));
    world.Store4(to + 32, uint4(asuint(dir), asuint(r2)));
    world.Store4(to + 48, uint4(lightWord(at + 56), asuint(f16tof32(lightWord(at + 60) & 65535u)), w28, lightWord(at + 92)));
    // Its number, its gleam's strength; a mark to know it by, the lowest bit
    // for those that throw a picture: the title keeps those. The next bit is
    // for the others it kept this frame ("lampsSame").
    world.Store4(to + 64, uint4(w44, lightWord(at + 68), number,
                                lampMark(w12, w16, w24, w28, w44) | (keep ? 1u : 0u)));
    world.Store4(beam_, uint4(lightWord(at + 48) & 0xffffffu, lightWord(at + 52), lightWord(at + 100), lightWord(at + 64)));
    world.Store2(beam_ + 16u, uint2(lightWord(at + 40), lightWord(at + 112)));
    // How large it is for its shadows (two halves, as the size at 44). The title keeps two sizes: that at 44
    // is for how its light grows close by, up to twenty times as large, and shadows made with it were a blur.
    // Then how much of it goes through what is thin, in parts of 255, and above that (a half) how far before
    // it the title's own rays to it end (559d9f0184e15fe3: the way to the lamp less the lower half at 104).
    world.Store2(beam_ + 24u, uint2(lightWord(at + 128), ((lightWord(at + 60) >> 16) & 255u) | (lightWord(at + 104) & 65535u) << 8));
    world.Store4(to + 80, uint4(asuint(side), asuint(lum(rgb) * r2)));
    // Rooms keep their lamps in by planes, not by walls: the title's own rule.
    uint planes = (w24 & 0x1000000u) ? min(lightWord(at + 60) >> 24, 11u) : 0u;
    uint w64 = lightWord(at + 64), w72 = lightWord(at + 72), w76 = lightWord(at + 76);
    world.Store3(clip, uint3(planes | ((w24 & 0x9000000u) == 0x9000000u ? 256u : 0u) | ((w24 & 0x4000000u) ? 512u : 0u)
                             | ((w24 & 0x20000u) ? 1024u : 0u) | ((w24 & 0x40000u) ? 2048u : 0u) | ((w24 & 0x200000u) ? LAMP_OUTDOORS : 0u) | (f32tof16(min(bounce, 1000.0)) << 16),
                             asuint(1.0 / max(asfloat(lightWord(at + 88)) * r2, 1e-12)), (w72 >> 16) | ((w76 >> 24) << 16) | (w64 & 0xff000000u)));
    // The picture of what shines in it, seen in its highlight: which, how much
    // the light itself takes of it, how many sizes of it; where it lies on it.
    uint seen = w76 & 0xffffffu;
    world.Store4(clip + 192u, uint4(seen, ((lightWord(at + 84) >> 9) & 255u) | (((w16 >> 18) & 15u) << 8), lightWord(at + 116), lightWord(at + 120)));
    [loop] for (uint k = 0; k < planes; k++)
        world.Store4(clip + 16u + k * 16u, uint4(lightWord(at + 160u + k * 32u), lightWord(at + 164u + k * 32u), lightWord(at + 168u + k * 32u), lightWord(at + 172u + k * 32u)));
}
