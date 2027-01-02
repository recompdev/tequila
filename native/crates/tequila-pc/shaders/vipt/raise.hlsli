// How much brighter a pixel is than the surface around it, for the way its own
// normal leans in the light that is there: the sun, and ours from where it
// comes ("mix" keeps that for each tile). Goes to Ray Reconstruction with the
// colour of the surface: what is known of the relief is none of the noise. Of
// itself it takes a wall's plaster for noise and evens it out.
// RAISE is the buffer; RAISE_FACE, _LIGHT, _SUN and _FROM the areas in it.
float3 raiseNormal(uint v)
{
    float2 e = float2(v & 65535u, v >> 16) / 32767.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.xy += float2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}
float3 raiseHalf3(uint2 v) { return float3(f16tof32(v.x), f16tof32(v.x >> 16), f16tof32(v.y)); }
// From where the light comes there, evenly from tile to tile: "of" 0 what the lamps
// send, 1 all that bounces.
float3 raiseWay(int2 q, int2 size, uint of)
{
    int2 tiles = (size + 7) >> 3;
    float2 at = (float2(q) + 0.5) / 8.0 - 0.5, f = frac(at);
    int2 base = int2(floor(at));
    float3 v = 0.0;
    [unroll] for (uint i = 0u; i < 4u; i++)
    {
        int2 t = clamp(base + int2(i & 1u, i >> 1), 0, tiles - 1);
        float3 one = raiseHalf3(RAISE.Load2(RAISE_FROM + 16u + uint(t.y * tiles.x + t.x) * 16u + of * 8u));
        v += one * (((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y));
    }
    return v;
}
#ifndef RAISE_REACH
#define RAISE_REACH 2
#define RAISE_STEP 2
#endif
#ifndef RAISE_LEAST
#define RAISE_LEAST 0.25
#define RAISE_MOST 4.0
#endif
#ifndef RAISE_PART
#define RAISE_PART 1.0
#endif
float raised(int2 q, int2 size)
{
    uint2 own = RAISE.Load2(RAISE_FACE + uint(q.y * size.x + q.x) * 16u);
    float z = asfloat(own.x), sun = 0.0, light = 0.0, many = 0.0;
    if (!(z > 0.0)) return 1.0;
    float3 n = raiseNormal(own.y), l = asfloat(RAISE.Load3(48)), lamps = raiseWay(q, size, 0u), rest = raiseWay(q, size, 1u);
    float sunny = 0.0, ours = 0.0;
    [loop] for (int y = -RAISE_REACH; y <= RAISE_REACH; y++) [loop] for (int x = -RAISE_REACH; x <= RAISE_REACH; x++)
    {
        int2 p = q + int2(x, y) * RAISE_STEP;
        if (any(p < 0) || any(p >= size)) continue;
        uint i = uint(p.y * size.x + p.x);
        uint2 g = RAISE.Load2(RAISE_FACE + i * 16u);
        float3 m = raiseNormal(g.y);
        if (!(abs(asfloat(g.x) - z) < 0.02 * z) || dot(m, n) < 0.6) continue;
        // By the mean of what they get, not what their mean would: where a lamp
        // shines along a wall half of its plaster gets nothing at all.
        sunny += max(dot(m, l), 0.0); ours += max(dot(m, lamps), 0.0) + max(dot(m, rest), 0.0); many += 1.0;
        sun += float(RAISE.Load(RAISE_SUN + i * 4u) & 1u);
        light += dot(raiseHalf3(RAISE.Load2(RAISE_LIGHT + i * 8u)), float3(0.2126, 0.7152, 0.0722));
    }
    if (many < 6.0) return 1.0;
    sun *= asfloat(RAISE.Load(RAISE_FROM)) / many;
    // Of ours only the ways matter; how much there is, is measured right here.
    float own_ = max(dot(n, lamps), 0.0) + max(dot(n, rest), 0.0);
    float here = sun * max(dot(n, l), 0.0) + light * (ours > 0.0 ? own_ / ours : 1.0 / many), around = (sun * sunny + light) / many;
    if (!(around > 1e-9) || !isfinite(here / around)) return 1.0;
    return pow(clamp(here / around, RAISE_LEAST, RAISE_MOST), RAISE_PART);
}
