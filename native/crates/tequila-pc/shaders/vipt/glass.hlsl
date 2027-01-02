// What the glass in front of the picture mirrors: windows, windscreens, shop
// fronts. The title keeps the nearest of it in a layer of its own and draws it
// over the picture later, with a small filtered picture of its reflections. Ours
// is as fine as the picture itself: one way out of each pixel, off the pane, to
// what is there. ("glassInputs" and "glassPut", pane.hlsl, fetch the one and bring the other.)
//  glassFind   the pixels that show glass, in one row (and "grid", trace.hlsl)
//  glassTally  how many groups those are
//  glassTrace  what each mirrors
//  glassMix    that with the last few frames', for the title's picture
// With -DWATER the same for the sea, rivers and pools (waterFind and so on):
// the low two bits of "samples" are then 1 for a way out of every pixel in every
// frame, 2 for one out of every other, in turn; the next six say how much of what
// lies under it is ours (in 63rds), the eight after them how much stronger it mirrors
// than the title has it, then eight how strong the sun's glints are, and the last
// eight how dark the shadows in it (these three in sixteenths).
#ifndef WATER
#define SHOWS_SEA
#endif
#include "path.hlsl"
#ifdef WATER
#define G(at) (OFF_WATER + (at))
#define glassFind waterFind
#define glassTally waterTally
#define glassTrace waterTrace
#define glassMix waterMix
#ifndef WATER_MORE
#define WATER_MORE (float((samples >> 8) & 255u) / 16.0)
#endif
#ifndef WATER_SHADE
#define WATER_SHADE 0.75
#endif
// How much of what lies under the water is ours; how much a metre of it takes of
// red, green and blue, and how much its murk takes of all.
#ifndef WATER_SEE
#define WATER_SEE (float((samples >> 2) & 63u) / 63.0)
#endif
#ifndef WATER_TAKES
#define WATER_TAKES float3(0.50, 0.07, 0.08)
#endif
// (as wide a ray as takes the light it finds there from the cells: cheaper, and
// a shadow on the ground is soft through water)
#ifndef WATER_CONE
#define WATER_CONE 0.1
#endif
#ifndef WATER_MURK
#define WATER_MURK 0.40
#endif
#ifndef WATER_RIPPLE
#define WATER_RIPPLE 4.5
#endif
// How dark a wave's far side gets at most, and how strongly the near one glows.
#ifndef WATER_FLOOR
#define WATER_FLOOR 0.2
#endif
#ifndef WATER_CREST
#define WATER_CREST 0.8
#endif
#ifndef WATER_GLINTS
#define WATER_GLINTS (float((samples >> 16) & 255u) / 16.0)
#endif
#ifndef WATER_DARK
#define WATER_DARK (float((samples >> 24) & 255u) / 16.0)
#endif
#else
#define G(at) (OFF_GLASS + (at))
#endif
#define G_LIST (OFF_GLASS + 256u)
#define G_PANE (G_LIST + PIXELS * 4u)
#define G_RAW (G_PANE + PIXELS * 8u)
#define NO_GLASS 0xffffffffu
// How many frames a pane that rests remembers, and how much further than its
// neighbours of this frame what it remembers may be off.
#ifndef GLASS_TURNS
#define GLASS_TURNS 14u
#endif
#ifndef GLASS_LOOSE
#define GLASS_LOOSE 1.0
#endif
uint rawAt(uint i) { return G_RAW + i * 8u; }
#ifdef WATER
// How far away what it mirrors is; above it, for rr/convert.rs, how much of the
// light in the water itself the sun's shadow leaves (8 bits), 1 if known, and the
// root of its mirror's share (7 bits).
float awayOf(uint v) { return f16tof32(v & 0x7fffu); }
// Most of a pixel's light comes from a thing that the sun or a lamp lights, not from one that shines
// itself nor from the sun off the wave: those are dots on their own by right ("glassMix").
#define LIT 0x8000u
static uint gLitThing = 0u;
uint oldAt(uint i, uint side) { return G(256u) + (side * PIXELS + i) * 8u; }
#else
float awayOf(uint v) { return asfloat(v); }
uint oldAt(uint i, uint side) { return G_RAW + PIXELS * 8u + (side * PIXELS + i) * 8u; }
#endif
static uint2 gOut;
static uint gTurn;
void glassHeader()
{
    header();
    gOut = world.Load2(G(16)); gTurn = world.Load(G(0));
}
float3 outRay(uint2 p)
{
    float2 uv = (float2(p) + 0.5) / float2(gOut);
    return gCam.x * (uv.x * 2.0 - 1.0) + gCam.y * (1.0 - 2.0 * uv.y) + gCam.z;
}
// The pane at a pixel of the title's reflections: how far, which way it faces.
bool pane(uint2 p, out float z, out float3 n, out float rough)
{
    z = 0.0; n = 0.0; rough = 0.0;
#ifdef WATER
    uint2 t = world.Load2(oldAt(p.y * gOut.x + p.x, gTurn & 1u));
#else
    uint2 t = world.Load2(G_PANE + (p.y * gOut.x + p.x) * 8u);
#endif
    uint v = t.x;
    float d = asfloat(t.y);
    if (!(v & 0xffffffu) || !(d > 0.0)) return false;
    float2 near = asfloat(world.Load2(G(160)));
    z = near.x / ((near.y + 1.0) - d);
    n = oct24(v & 0xffffffu);
#ifdef WATER
    rough = float((v >> 24) & 63u) / 63.0;
#else
    rough = float((v >> 24) & 31u) / 31.0;
#endif
    return z > 0.0 && z < farFade && isfinite(z);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void glassFind(uint3 id : SV_DispatchThreadID)
{
    glassHeader();
    if (any(id.xy >= gOut)) return;
    uint index = id.y * gOut.x + id.x;
    float z, rough; float3 n;
    // (the picture's other half, if the title is to be seen beside ours)
    bool here = float(id.x) >= split * float(gOut.x) && pane(id.xy, z, n, rough);
#ifdef WATER
    // Those without a ray in this frame are listed from the end.
    bool waits = here && (samples & 3u) > 1u && ((id.x ^ id.y ^ gTurn) & 1u);
    here = here && !waits;
    uint rest = WaveActiveCountBits(waits), beforeRest = WavePrefixCountBits(waits), last = 0u;
    if (rest && WaveIsFirstLane()) world.InterlockedAdd(G(180), rest, last);
    last = WaveReadLaneFirst(last) + beforeRest;
#endif
    uint many = WaveActiveCountBits(here), before_ = WavePrefixCountBits(here), first = 0u;
    if (many && WaveIsFirstLane()) world.InterlockedAdd(G(176), many, first);
    first = WaveReadLaneFirst(first) + before_;
    world.Store(rawAt(index), NO_GLASS);
#ifdef WATER
    if (waits) world.Store(G_LIST + (PIXELS - 1u - last) * 4u, index);
    if (!here && !waits)
#endif
    world.Store(oldAt(index, gTurn & 1u) + 4u, 0u);
    if (here) world.Store(G_LIST + first * 4u, index);
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void glassTally()
{
    uint g = (min(world.Load(G(176)), PIXELS) + 63u) / 64u;
    dump.Store3(0, uint3(min(g, 256u), (g + 255u) / 256u, 1u));
#ifdef WATER
    g = (min(world.Load(G(176)) + world.Load(G(180)), PIXELS) + 63u) / 64u;
    dump.Store3(16, uint3(min(g, 256u), (g + 255u) / 256u, 1u));
#endif
}

#ifdef WATER
float fresnel(float c) { float k = 1.0 - saturate(c), q = k * k; return 0.02 + 0.98 * q * q * k; }
// What the water sends on, for the title to take its own share of (fresnel(nv)):
// more of what it mirrors, never more than all of it; and the sun, off each wave
// that is turned the right way, if nothing stands between.
float3 watery(Pixel s, float3 light)
{
    float own = fresnel(s.nv), top = clampMax * gLevel / max(gCam.exposure, 1e-20);
    light = bounded(light, top) * min(max(WATER_MORE, 0.0), 1.0 / own);
    float3 l = asfloat(world.Load3(48));
    float nl = dot(s.n, l);
    if (WATER_GLINTS > 0.0 && world.Load(60) && nl > 0.0 && l.z > 0.0)
    {
        float3 h = normalize(l + s.back);
        float a = max(s.rough * s.rough, 0.008), a2 = a * a, nh = saturate(dot(s.n, h)), k = nh * nh * (a2 - 1.0) + 1.0;
        float lobe = a2 / (PI * k * k) * 0.25 / max(s.nv, 0.05) * fresnel(dot(s.back, h)) / own;
        float3 sun = asfloat(world.Load3(64)) * (lobe * WATER_GLINTS);
        if (lum(sun) > 0.02 * lum(light) && lum(sun) > 1e-4 * top)
        {
            gRays++;
            if (clear(s.p + s.n * (0.01 + 0.001 * s.z), l, sunReach))
            {
                sun = bounded(sun * cloudAt(s.p + gCam.position - asfloat(world.Load3(80))), 4.0 * top);
                if (lum(sun) > lum(light)) gLitThing = 0u;
                light += sun;
            }
        }
    }
    return light;
}
// What lies under the water: a ray of its own goes there, and the water takes the
// more of it the longer the way is, red first. "part" is how much of the title's
// water that stands for.
float3 under(Pixel s, uint index, out float part)
{
    part = 0.0;
    // (the picture knows how far the ground is: too deep is not worth a ray)
    float ground = asfloat(world.Load(OFF_FG + index * 16u)), long_ = length(s.p) / s.z;
    float deep_ = (ground - s.z) * long_;
    if (!(ground > s.z) || deep_ > 4.0 || s.z > 60.0 || WATER_SEE <= 0.0) return 0.0;
    // As good as straight on, as the title has it: legs would be seen twice else.
    float3 d = normalize(-s.back - float3(s.n.xy, 0.0) * 0.15), face;
    float away;
    float3 light = follow(s.p + d * (0.01 + 0.001 * s.z), d, 0.0, WATER_CONE, away, face);
    if (!(away > 0.0) || away > 6.0) return 0.0;
    float3 left = exp(-(WATER_TAKES + WATER_MURK) * (away * (1.0 + max(-d.z, 0.0))));
    float fade = WATER_SEE * (1.0 - smoothstep(2.0, 4.0, deep_)) * (1.0 - smoothstep(30.0, 60.0, s.z)) * (1.0 - fresnel(s.nv)) * (1.0 - smoothstep(0.15, 0.35, s.rough)); // (foam is rough)
    // The rays' ground is coarser than the picture's: where it comes up through the water
    // or ends, its straight edges were seen. It counts as far as it lies where the ground
    // is drawn, and leaves the water's edge to the title, that shows the drawn one there.
    float drawn_ = deep_ * max(s.back.z, 0.0), lies = away * max(-d.z, 0.0);
    fade *= (1.0 - smoothstep(0.25, 0.75, abs(lies - drawn_) / max(drawn_, 0.05))) * smoothstep(0.02, 0.15, drawn_);
    // The waves gather the sun on the ground here and spread it there.
    float3 l = asfloat(world.Load3(48));
    if (world.Load(60) && l.z > 0.01) left *= clamp(1.0 + 0.6 * WATER_RIPPLE * (dot(s.n, l) / max(l.z, 0.25) - 1.0), 0.55, 1.35);
    part = fade * lum(left);
    return bounded(light, clampMax * gLevel / max(gCam.exposure, 1e-20)) * left * fade;
}
// Foam is no water: it is white, dull and lies on top. Waves neither light it from
// inside nor shade it by how steep they are.
float foamy(Pixel s) { return smoothstep(0.15, 0.35, s.rough); }
// Remembers where there is water and how much sun gets to it ("putWaves").
void tide(uint a, uint tag, float z, float open_)
{
    uint2 had = world.Load2(a);
    bool same = (had.x & 255u) == tag && (had.x >> 24) != 0u;
    uint now_ = gTick & 255u;
    if (same && ((had.x >> 8) & 255u) == now_) return; // seen in this frame already
    float many = same ? float(had.x >> 24) : 0.0, level = asfloat(had.y), sun = float((had.x >> 16) & 255u) / 255.0;
    if (many > 1.0 && abs(z - level) > 1.0) { many -= 1.0; z = level; open_ = sun; } // a pool beside the sea
    else
    {
        many = min(many + 1.0, 24.0);
        if (many > 1.5) { z = lerp(level, z, 1.0 / many); open_ = lerp(sun, open_, 1.0 / many); }
    }
    uint word_ = tag | now_ << 8 | uint(round(saturate(open_) * 255.0)) << 16 | uint(many) << 24, was;
    world.InterlockedCompareExchange(a, had.x, word_, was);
    if (was == had.x) world.Store(a + 4u, asuint(z));
}
void tides(Pixel s, float open_)
{
    float3 at = s.p + gCam.position;
    if (dot(s.p.xy, s.p.xy) > 3600.0 || !all(isfinite(at))) return;
    int2 c = int2(floor(at.xy)), wide = int2(floor(at.xy / SHORE_WIDE));
    tide(shoreAt(c), shoreTag(c), at.z, open_);
    tide(wideAt(wide), wideTag(wide), at.z, open_);
}
// Sun that enters a wave on the side towards it and comes out again green.
float3 crest(Pixel s)
{
    float3 l = asfloat(world.Load3(48));
    if (WATER_CREST <= 0.0 || !world.Load(60) || l.z < 0.01 || s.z > 300.0) return 0.0;
    float lean = saturate(dot(s.n, l) / max(l.z, 0.25) - 1.0);
    return asfloat(world.Load3(64)) * cloudAt(s.p + gCam.position - asfloat(world.Load3(80)))
        * float3(0.05, 0.16, 0.13) * (l.z / PI * WATER_CREST * (1.0 - foamy(s)) * min(3.0 * lean, 1.0) * (1.0 - smoothstep(150.0, 300.0, s.z)));
}
// What a shadow leaves of the light that comes out of the water: the title has none
// there. The sky's part stays. Water is not clear: its shadows have soft edges.
float drowned(Pixel s, inout float open_)
{
    float3 l = asfloat(world.Load3(48));
    if (!world.Load(60) || l.z < 0.01 || s.z > 600.0) return 1.0;
    float3 at = s.p + gCam.position - asfloat(world.Load3(80));
    float sun = lum(asfloat(world.Load3(64))) * l.z * (1.0 - fresnel(l.z)) * cloudAt(at);
    float sky = PI * 0.5 * (lum(skyLight(float3(0.0, 0.0, 1.0))) + lum(skyLight(normalize(float3(-l.xy, 0.5)))));
    float part = saturate(sun / max(sun + sky, 1e-6) * WATER_DARK);
    if (part < 0.02) return 1.0;
    float2 u = rnd2();
    float r = 0.02 * sqrt(u.x), a = 2.0 * PI * u.y;
    float3 x = normalize(cross(l, abs(l.z) < 0.9 ? float3(0.0, 0.0, 1.0) : float3(1.0, 0.0, 0.0))), y = cross(l, x);
    gRays++;
    if (!clear(s.p + float3(0.0, 0.0, 0.02 + 0.001 * s.z), normalize(l + (x * cos(a) + y * sin(a)) * r), sunReach)) { open_ = 0.0; return 1.0 - part; }
    // The title lights the water as if it were level. A wave's side towards the sun
    // takes in more of its light than the one behind: that shows the ripples where
    // they mirror nothing but sky. (Not foam: it would look dirty.)
    float lit = lerp(clamp(0.85 + WATER_RIPPLE * (dot(s.n, l) / max(l.z, 0.25) - 1.0), WATER_FLOOR, 1.0), 1.0, foamy(s));
    return 1.0 - part * (1.0 - lit);
}
#endif
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void glassTrace(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    glassHeader();
    uint first = (group.y * 256u + group.x) * 64u, many = min(world.Load(G(176)), PIXELS);
    if (first >= many) return;
    loadLamps();
    if (first + lane < many)
    {
        uint index = world.Load(G_LIST + (first + lane) * 4u);
        uint2 id = uint2(index % gOut.x, index / gOut.x);
        Pixel s = (Pixel)0;
        if (pane(id, s.z, s.n, s.rough))
        {
            axes(gCam);
            s.p = outRay(id) * s.z; s.back = -normalize(s.p);
#ifndef WATER
            // Seen from inside as from outside.
            if (dot(s.n, s.back) < 0.0) s.n = -s.n;
#endif
            s.nv = dot(s.n, s.back);
            if (s.nv < 0.02) { s.n = normalize(s.n + s.back * (0.02 - s.nv)); s.nv = max(dot(s.n, s.back), 0.02); }
            gSeed = hash32(index * 0x9e3779b1u + 0x61a550u) ^ hash32(gTurn >> 10u); gDimension = 0u;
            float3 d = mirrorWay(s, rnd2()), face;
#ifdef WATER
            // Off a wave turned away it goes up all the same, as the title has it; but
            // there it meets the next wave, which is darker than the sky.
            float hollow = 1.0 - smoothstep(-0.15, 0.0, reflect(-s.back, s.n).z);
            d = normalize(float3(d.xy, max(abs(d.z), 0.002)));
#endif
            float away, spread = min(MIRROR_PIXEL + 0.5 * mirrorSpread(s.rough), 0.09);
#ifndef WATER
            gSea = true;
#endif
            float3 light = follow(s.p + s.n * (0.004 + 0.0006 * s.z), d, 0.0, spread, away, face);
#ifdef WATER
            if (lum(gLitThere) > 0.5 * lum(light)) gLitThing = LIT;
            light = watery(s, light * (1.0 - WATER_SHADE * hollow * (1.0 - foamy(s))));
#else
            light = bounded(light, clampMax * gLevel / max(gCam.exposure, 1e-20));
#endif
#ifdef WATER
            // (one pixel of two in turn: its neighbours know the rest)
            uint dark = 0u;
            float part;
            float3 more = under(s, index, part);
            float open_ = 1.0;
            if (WATER_DARK > 0.0 && ((samples & 3u) > 1u || ((id.x ^ id.y ^ gTurn) & 1u)))
            {
                dark = 256u | uint(round(saturate(drowned(s, open_) * (1.0 - part)) * 255.0));
                tides(s, open_);
            }
            light += (more + crest(s) * open_) / fresnel(s.nv);
            // ("waterPut" knows by it that the ray met nothing: 10000 then, "lead". Without that no more than 5000,
            // still farther than any place that is met, so that for "glassMix" both are the same.)
            away = min(away, FIX(FIX_SHORE) ? 65000.0 : 5000.0);
            world.Store2(rawAt(index), uint2(pack9(light * gCam.exposure), f32tof16(away) | gLitThing | dark << 16 | uint(round(sqrt(fresnel(s.nv)) * 127.0)) << 25));
#else
            world.Store2(rawAt(index), uint2(pack9(light * gCam.exposure), asuint(away)));
#endif
        }
    }
    uint rays = WaveActiveSum(gRays), unused;
    if (rays && WaveIsFirstLane()) world.InterlockedAdd(OFF_CNT, rays, unused);
}

// Into a few steps of brightness, so that one bright dot does not rule.
float3 even_(float3 c) { return c / (1.0 + lum(c) / gLevel); }
float3 uneven(float3 c) { return c / max(1.0 - lum(c) / gLevel, 1e-3); }
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void glassMix(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    glassHeader();
    uint k = (group.y * 256u + group.x) * 64u + lane;
    uint firsts = min(world.Load(G(176)), PIXELS);
#ifdef WATER
    if (k >= min(firsts + world.Load(G(180)), PIXELS)) return;
    uint index = world.Load(G_LIST + (k < firsts ? k : PIXELS - 1u - (k - firsts)) * 4u), side = gTurn & 1u;
#else
    if (k >= firsts) return;
    uint index = world.Load(G_LIST + k * 4u), side = gTurn & 1u;
#endif
    int2 id = int2(index % gOut.x, index / gOut.x);
    uint2 raw = world.Load2(rawAt(index));
    float z, rough; float3 n;
    if (!pane(uint2(id), z, n, rough)) return;
    bool own = raw.x != NO_GLASS;
#ifdef WATER
    if (!own) raw.y = 0x7bffu;
#else
    if (!own) return;
#endif
    float3 now = own ? even_(unpack9(raw.x)) : 0.0, sum = 0.0, squares = 0.0;
    float many = 0.0, most = 0.0;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++)
    {
        int2 q = id + int2(x, y);
        if (any(q < 0) || any(q >= int2(gOut))) continue;
        uint2 v = world.Load2(rawAt(uint(q.y) * gOut.x + uint(q.x)));
        if (v.x == NO_GLASS) continue;
        float3 c = even_(unpack9(v.x));
        sum += c; squares += c * c; many += 1.0;
        if (x || y) most = max(most, lum(c));
#ifdef WATER
        if (!own) raw.y = f32tof16(min(awayOf(raw.y), awayOf(v.y)));
#endif
    }
#ifdef WATER
    // No ray of its own, nor beside it: it waits for the next frame.
    if (many < 1.0) { world.Store2(oldAt(index, side), 0u); return; }
    if (!own) now = sum / many;
    // No brighter than the brightest beside it: from the lit side of a bridge far off here and there
    // one ray comes back, on its own, and Ray Reconstruction kept each as a dot on dark water.
    // (Windows and signs far off are met as seldom, but their streaks are made of nothing else.)
    else if (many > 1.0 && (raw.y & LIT)) now *= min(1.0, most / max(lum(now), 1e-20));
#endif
    float3 mean = sum / many, wide = sqrt(max(squares / many - mean * mean, 0.0)) * 1.5 + 0.01 * mean;
    // What a pane mirrors lies as far behind it as it is before it: there the
    // last frame saw it as well.
    float3 p = outRay(uint2(id)) * z, v = normalize(p);
    Camera old = seenFrom(G(96));
    float3 step_ = asfloat(world.Load3(G(192))), far = p + v * min(awayOf(raw.y), 2000.0) + step_;
    float turns = 0.0;
    float3 light = now;
    float3 yz = cross(old.y, old.z), zx = cross(old.z, old.x), xy = cross(old.x, old.y);
    float det = 1.0 / dot(old.x, yz), c = dot(far, xy) * det;
    if (c > 1e-4 && world.Load(G(204)))
    {
        int2 q = int2(floor((float2(dot(far, yz), -dot(far, zx)) * det / c * 0.5 + 0.5) * float2(gOut)));
        if (all(q >= 0) && all(q < int2(gOut)))
        {
            uint2 had = world.Load2(oldAt(uint(q.y) * gOut.x + uint(q.x), side ^ 1u));
            float2 uv = (float2(q) + 0.5) / float2(gOut);
            // The same pane?
            float3 there = (old.x * (uv.x * 2.0 - 1.0) + old.y * (1.0 - 2.0 * uv.y) + old.z) * f16tof32(had.y) - step_;
            uint few = had.y >> 26;
            float3 m = unpackNormal(((had.y >> 16) & 31u) << 11 | 1024u | ((had.y >> 21) & 31u) << 27 | 0x4000000u);
            if (few > 0u && abs(dot(there - p, n)) < 0.02 + 0.01 * z && abs(dot(m, n)) > 0.9)
            {
                turns = float(min(few, GLASS_TURNS));
#ifdef WATER
                // Waves never stay: with the last frames' in it, ripples run into one
                // another. Only what spreads so far that its rays differ needs them.
                if (own) turns *= smoothstep(0.2, 0.45, rough);
#endif
#ifndef WATER
                // A lamp far away is smaller than a pixel: one frame's ray meets it, the
                // next one's does not. What was there stays then, as long as the pane's
                // rays lead to the same place: else such lamps blink.
                float still_ = 1.0 - smoothstep(0.25, 1.5, length((float2(dot(far, yz), -dot(far, zx)) * det / c * 0.5 + 0.5) * float2(gOut) - (float2(id) + 0.5)));
                wide *= 1.0 + GLASS_LOOSE * still_;
                wide += GLASS_LOOSE * still_ * 0.25 * even_(unpack9(had.x));
                turns = min(turns, lerp(5.0, float(GLASS_TURNS), still_));
#endif
                light = lerp(clamp(even_(unpack9(had.x)), mean - wide, mean + wide), now, (own ? 1.0 : 0.35) / (turns + 1.0));
            }
        }
    }
    light = max(uneven(light), 0.0);
    if (!all(isfinite(light))) light = 0.0;
    uint e = packNormal(n);
    world.Store2(oldAt(index, side), uint2(pack9(light), f32tof16(min(z, 65000.0)) | ((e >> 11) & 31u) << 16 | ((e >> 27) & 31u) << 21 | uint(turns + 1.0) << 26));
}
