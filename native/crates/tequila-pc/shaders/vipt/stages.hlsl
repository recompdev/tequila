// "paths" in small programs that follow each other. A graphics card keeps the
// more rays going at once the less each has to remember: one long program that
// aims, traces, colours and goes on took three times as long for the same rays.
//  - aim: which ways every pixel looks, all of them in one row (OFF_RAYS);
//  - shoot: what each of them meets, nothing else;
//  - shade: its colour and glow, the light the cache has there; of the materials
//    that take long ("heavy") in a second program of its own, "shadeHeavy";
//  - leafSun: the sun behind the leaves that were met;
//  - goOn: the few ways that end on nothing known, the old way ("lead");
//  - settle: what was found, with what was known, for each pixel.
// "tally" says in between how much there is to do. What was met lies in this
// frame's half of the ways and lamps kept, which "settle" and "light" write
// later: room for PIXELS of them, so the row is done in two parts if it must.
#include "path.hlsl"
#define HINT_KEEP 0.97
#define CUT_KEEP 0.99
#define CUT_SOON 0.9
#define CUT_STRAY 2.5
#define CUT_LEAST 256.0
#include "hints.hlsli"

#define PART (((mode >> 24) & 3u) * PIXELS)
#define KNOWN 0x10000000u
#define OF_CELL 0x20000000u                    // not of a pixel: of a cell of the light cache, by its place in OFF_TODO
#define OFF_LEAVES OFF_GLOW                    // the lists of "shade": written
#define OFF_GOING (OFF_GLOW + PIXELS * 4u)     // over by "settle"
// The rays that "shade" leaves to "shadeHeavy", from the end of the same place on. No
// ray is in both lists but one through the holes of a heavy material: there is room.
#define OFF_HEAVY (OFF_GLOW + PIXELS * 4u - 4u)
// The origins, first rays and hints must survive both shade passes. The heavy
// list grows backwards, so keep them after the largest cell continuation list.
// Pixel rays can use that space again once cellsSettle has finished.
#define CELL_RAYS 4u
#define OFF_FROM (OFF_GOING + TODO_MAX * CELL_RAYS * 4u)
#define OFF_FIRST (OFF_FROM + TODO_MAX * 16u)
#define CELL_SHARE 0.5
#define PACK 256u                              // how many rays "shade" puts in order
uint rowOf(uint3 group, uint lane) { return (group.y * 256u + group.x) * 64u + lane; }
uint3 groupsFor(uint n) { uint g = (n + 63u) / 64u; return uint3(min(g, 256u), (g + 255u) / 256u, 1u); }
uint3 packsFor(uint n) { uint g = (n + PACK - 1u) / PACK; return uint3(min(g, 256u), (g + 255u) / 256u, 1u); }
uint inPart() { uint n = min(world.Load(OFF_RAYS), RAYS); return n > PART ? min(n - PART, PIXELS) : 0u; }
void seedFor(uint2 ray, uint stage)
{
    uint own = ray.x & ~KNOWN;
    if (own & OF_CELL) own = (own & 0x3f800000u) | world.Load(OFF_TODO + (own & 0x7fffffu) * 4u); // the same from frame to frame
    gSeed = hash32(own * 0x9e3779b1u + stage) ^ hash32(gTick >> 10u);
    gDimension = 0u;
}
struct Start { uint kind; float3 from, way, face; float begin, spread; }; // "face": of its pixel
// Where a ray starts, from its pixel: as "place" has it.
Start startOfRay(uint2 ray, bool origin = true, bool spreadNow = true)
{
    Start o = (Start)0;
    uint index = ray.x & 0x7fffffu;
    o.way = unpackNormal(ray.y);
#ifndef NO_CELL
    if (ray.x & OF_CELL)
    {
        o.begin = 0.003; o.spread = 0.15;
        if (origin)
        {
            uint4 at = world.Load4(OFF_FROM + index * 16u);
            o.from = asfloat(at.xyz) - gCam.position + unpackNormal(at.w) * 0.012;
        }
        return o;
    }
#endif
    o.kind = (ray.x >> 23) & 3u;
    o.spread = 0.12;
    if (!origin && !(o.kind & 1u)) return o;
    uint2 id = uint2(index % gFull.x, index / gFull.x);
    uint4 g = world.Load4(OFF_FG + index * 16u);
    Outer outer;
    unpackOuter(world.Load(OFF_SUN + index * 4u), outer);
    o.begin = o.kind == 2u ? 0.01 : outer.person ? 0.03 : 0.0;
    if (origin)
    {
        float z = asfloat(g.x);
        float3 p = viewRay(id) * z, n = plane(int2(id), p, z, unpackNormal(g.y));
        o.face = n;
        o.from = o.kind == 2u ? p - n * (0.02 + 0.0014 * z) : startOf(outer, p, n, -normalize(p), z);
    }
    if (spreadNow && (o.kind & 1u))
    {
        bool coat = (g.w >> 31) != 0u && (mode & 4u) && !outer.person;
        float rough = o.kind == 3u ? float((g.w >> 24) & 127u) / 127.0 : coat ? float(g.z & 127u) / 127.0 : roughnessAt(id, float(g.z & 127u) / 127.0);
        o.spread = MIRROR_PIXEL + 0.5 * mirrorSpread(rough);
    }
    return o;
}
uint2 packFound(float3 light, float far, float3 face) { return uint2(pack9(light * gCam.exposure), f32tof16(min(far, 65000.0)) | (packEnd(face) << 16)); }

// How many groups each of the next programs needs: "shoot" and "shade".
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void tally()
{
    dump.Store3(0, groupsFor(inPart()));
    dump.Store3(48, packsFor(inPart()));
    world.Store2(OFF_RAYS + 16u, 0u);
    world.Store(OFF_RAYS + 32u, 0u);
}
// "leafSun" and "goOn"; and before them "shadeHeavy", that adds to their lists.
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void tallyMore()
{
    dump.Store3(16, groupsFor(world.Load(OFF_RAYS + 16u)));
    dump.Store3(32, groupsFor(world.Load(OFF_RAYS + 20u)));
    dump.Store3(64, packsFor(world.Load(OFF_RAYS + 32u)));
}

// The row empty again, for the next to fill it.
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void tallyNone() { world.Store(OFF_RAYS, 0u); }

// ----------------------------------------------------------- the light cache
// The cells that get new light in this frame (cache.hlsli, "cellsFind"): their
// rays go the same way as those of the picture, before them.
struct Cell { float count; uint cell, turns; // "count": for how many turns these rays stand
    float3 p, n; float size, sure; uint4 was, was1; };
bool cellAsked(uint at, bool aimed, out Cell c)
{
    c = (Cell)0;
    if (at >= min(world.Load(OFF_CACHE), TODO_MAX)) return false;
    c.cell = world.Load(OFF_TODO + at * 4u);
    uint4 where = world.Load4(aimed ? OFF_FROM + at * 16u : OFF_PLACE + c.cell * 16u);
    if (!aimed) world.Store4(OFF_FROM + at * 16u, where);
    c.was = world.Load4(OFF_LIT + c.cell * 32u); c.was1 = world.Load4(OFF_LIT + c.cell * 32u + 16u);
    c.p = asfloat(where.xyz) - gCam.position; c.n = unpackNormal(where.w);
    uint level;
    c.size = cellSize(length(c.p), level);
    c.sure = f16tof32(c.was.w);
    if (!all(isfinite(asfloat(c.was.xyz))) || !all(isfinite(asfloat(c.was1.xyz)))) c.sure = 0.0;
    // One that was not lit for long has forgotten most of it.
    if (((gTick - (c.was.w >> 16)) & 65535u) > 90u) c.sure = min(c.sure, 2.0);
    // Four rays each time, that count as one turn: less noise, not later.
    c.turns = CELL_RAYS; c.count = c.sure < CELL_SURE ? 4.0 : 1.0;
    return all(isfinite(c.p));
}
groupshared float3 gsWay[64]; // the middle of each way of a hint
// What two ways of a hint, one beside the other, are worth to a surface.
float2 worthOf(uint hint, uint pair, float3 n)
{
    return asfloat(world.Load4(OFF_HINT_WAY + hint * 512u + pair * 16u).xz) * float2(hintFaces(gsWay[pair * 2u], n), hintFaces(gsWay[pair * 2u + 1u], n));
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void cellsAim(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    header();
    uint at = (group.y * 64u + group.x) * 64u + lane;
    if (at - lane >= min(world.Load(OFF_CACHE), TODO_MAX)) return;
    gsWay[lane] = hintWay(lane, 0.5);
    GroupMemoryBarrierWithGroupSync();
    Cell c;
    uint n = cellAsked(at, false, c) ? c.turns : 0u;
    uint all_ = WaveActiveSum(n), first = 0u, before = WavePrefixSum(n);
    if (all_ && WaveIsFirstLane()) world.InterlockedAdd(OFF_RAYS, all_, first);
    first = WaveReadLaneFirst(first) + before;
    if (!n) return;
    world.Store(OFF_FIRST + at * 4u, first);
    gSeed = hash32(c.cell * 0x9e3779b1u + 0x3c6ef372u) ^ hash32(gTick >> 10u);
    gDimension = 0u;
    uint level, hint = USE_HINTS ? hintAt(asfloat(world.Load3(OFF_FROM + at * 16u)), c.n, length(c.p), false) : NO_HINT;
    if (hint != NO_HINT && !(hintKnows(world.Load(OFF_HINT + hint * 16u + 8u)) >= HINT_LEAST)) hint = NO_HINT;
    float sum_ = 0.0;
    if (hint != NO_HINT) [loop] for (uint b = 0; b < 32u; b++) { float2 its = worthOf(hint, b, c.n); sum_ += its.x; sum_ += its.y; }
    uint hinted = 0u;
    if (hint != NO_HINT && sum_ > 1e-12 && isfinite(sum_)) { hinted = hint << 18 | asuint(sum_) >> 13; sum_ = hintTotal(hinted); }
    world.Store(OFF_FIRST + TODO_MAX * 4u + at * 4u, hinted);
    // All its rays choose in one walk through the table, which is read once more for that: each cell
    // kept its 64 numbers before, and most of the time went there.
    float4 left = -1.0;
    uint4 way = 0u; // how many ways lie before the one each takes
    uint i;
    if (hinted) [unroll] for (i = 0; i < CELL_RAYS; i++) { rnd2(); if (rnd() < CELL_SHARE) left[i] = rnd() * sum_; }
    [loop] for (uint k = 0; k < 32u && any(left >= 0.0); k++)
    {
        float2 its = worthOf(hint, k, c.n);
        left -= its.x; way += select(left >= 0.0, 1u, 0u);
        left -= its.y; way += select(left >= 0.0, 1u, 0u);
    }
    uint ways = dot(min(way, 63u), uint4(1u, 1u << 8, 1u << 16, 1u << 24));
    gDimension = 0u; // the same numbers again
    [loop] for (i = 0; i < CELL_RAYS; i++)
    {
        float2 u = rnd2();
        float3 d;
        if (hinted && rnd() < CELL_SHARE) { rnd(); d = hintWay((ways >> (8u * i)) & 63u, u); }
        else d = cosineSample(c.n, u);
        world.Store2(rayAt(first + i), uint2(at | i << 25 | OF_CELL, packNormal(d)));
    }
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void cellsSettle(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    header();
    uint at = (group.y * 64u + group.x) * 64u + lane;
    if (at - lane >= min(world.Load(OFF_CACHE), TODO_MAX)) return;
    loadLamps();
    Cell c;
    if (!cellAsked(at, true, c)) return;
    gSeed = hash32(c.cell * 0x9e3779b1u + 0x1b873593u) ^ hash32(gTick >> 10u);
    gDimension = 0u;
    float3 before = asfloat(c.was.xyz), before1 = asfloat(c.was1.xyz), sun = 0.0, rest = 0.0;
    float sure = c.sure, turns = float(c.turns);
    // Only what no light is gets cut: beside a lamp close to its wall rays often find a
    // thousand times what is usual, and all places that wall lights went without it.
    float top = 8.0 * clampMax * gLevel / max(gCam.exposure, 1e-20);
    uint first = world.Load(OFF_FIRST + at * 4u), hinted = USE_HINTS ? world.Load(OFF_FIRST + TODO_MAX * 4u + at * 4u) : 0u;
    gWorth = 0.5 * INV_PI * gCam.exposure / gLevel;
    sun = direct<4>(c.p, c.n, c.n, c.turns, min(0.09 * c.size * c.size, 1.0), false);
    float3 peak = 0.0;
    [loop] for (uint i = 0; i < c.turns; i++)
    {
        float3 came = unpack9(world.Load(foundAt(first + i))) / gCam.exposure;
        peak = max(peak, came);
        if (hinted)
        {
            float3 d = unpackNormal(world.Load(rayAt(first + i) + 4u));
            float even = max(dot(d, c.n), 0.0) * INV_PI;
            came *= even / max(lerp(even, hintChance(hinted, d, c.n), CELL_SHARE), 1e-20);
        }
        rest += bounded(came, top + 8.0 * INV_PI * lum(before1)) * PI;
    }
    // A guided sample can weigh twice as much as a cosine sample. In a closed
    // room the rays can all read the cache itself. Keep the diffuse average
    // within the incident range in each channel before feeding it back.
    rest = min(rest / turns, peak * PI);
    // What bounces is much the same on the cells beside: they share what they
    // know, so that each stands for many rays and still follows at once. Far
    // brighter or darker ones lie behind a wall.
    if (sure > 0.0)
    {
        float3 t, k, all_ = before1; float parts = 1.0;
        uint level; cellSize(length(c.p), level);
        frame(c.n, t, k);
        [unroll] for (uint j = 0u; j < 4u; j++)
        {
            Lit q = cellLight(cellAt(c.p + gCam.position + (j < 2u ? t : k) * (j & 1u ? c.size : -c.size), c.n, c.size, level, false));
            if (!q.known) continue;
            float its = lum(q.rest), own = lum(before1), w = saturate(4.0 - max(its, own) / max(min(its, own), 1e-20));
            all_ += q.rest * w; parts += w;
        }
        before1 = all_ / parts;
    }
    if (!all(isfinite(sun + rest))) return;
    // Lately other than for long, by more than chance: a lamp or a door. Less
    // of what was before counts then. What is found now has no say in it yet:
    // a rare bright find would count for more than it stands for.
    float long_ = lum(before) + lum(before1), value = lum(sun) + lum(rest), quick = f16tof32(c.was1.w) * 16.0, strays = f16tof32(c.was1.w >> 16) * 16.0;
    if (sure < CELL_SURE) { quick = value; strays = value; }
    else
    {
        if (abs(quick - long_) > 1.5 * strays + 0.05 * long_) sure = min(sure, 5.0);
        strays = lerp(strays, abs(value - quick), 1.0 / 8.0);
        quick = lerp(quick, value, 1.0 / 6.0);
    }
    // What comes straight has less noise: it follows sooner.
    turns = c.count;
    float next = min(sure + turns, clamp(0.5 / max(asfloat(world.Load(992)), 1e-3), 2.0, CELL_OLD)), part = saturate(turns / next);
    world.Store4(OFF_LIT + c.cell * 32u, uint4(asuint(lerp(sure > 0.0 ? before : 0.0, sun, saturate(turns / min(next, 12.0)))), f32tof16(max(next, CELL_SURE)) | gTick << 16));
    world.Store4(OFF_LIT + c.cell * 32u + 16u, uint4(asuint(lerp(sure > 0.0 ? before1 : 0.0, rest, part)), f32tof16(min(quick / 16.0, 60000.0)) | f32tof16(min(strays / 16.0, 60000.0)) << 16));
}

// How many ways a pixel looks for each kind of light.
#define HINT_SHARE 0.7
#define HINT_BOUND 4.0
// Whether the sun shines, 0 to 1: the moon is a hundred thousand times weaker.
float daylight() { return world.Load(60) ? smoothstep(100.0, 5000.0, lum(asfloat(world.Load3(64)))) : 0.0; }
float hintedChance(uint hinted, float3 d, float3 n, float else_) { return hinted ? lerp(else_, hintChance(hinted, d, n), HINT_SHARE) : else_; }
// Fewer if there was no room for all of them in the last frame: a face that
// fills the picture, or more ways than this card's build has room for. What does
// not come out even is shared between the pixels, others in each frame: rounded
// down, a profile that asks for two or four ways had one everywhere.
uint waysAsked(Pixel s) { return min(samples * (s.person && s.z < 14.0 ? 2u : 1u), 4u); }
// How many rays all the picture gets: what there is room for. The larger ones have
// room for more, but no pixel gets more there than the most thorough profile has
// at 1712 x 960, where that room is its bound (2.6): a finer picture needs fewer
// for each, not more.
#if defined(WIDE) || defined(LARGE) || defined(UHD)
uint rayShare() { return clamp(gFull.x * gFull.y / 8u * 21u, 4194304u, RAYS); }
#else
uint rayShare() { return RAYS; }
#endif
// What has just come into the picture has no past to be smoothed with: from few rays
// its light is one large stain beside another, until enough frames went by. Such a
// tile of 8 x 8 gets more of them for its first frames ("evenFind" counts them).
uint evenStray(uint2 tile, uint width, uint side) { return evenAt(tile, width, 2u) + 8u + side * 4u; }
groupshared uint gsFresh;
uint freshWays(uint2 tile)
{
    uint2 mid = min(tile * 8u + 3u, gFull - 1u);
    float z = asfloat(world.Load(OFF_FG + (mid.y * gFull.x + mid.x) * 16u));
    if (!(z > 0.0 && z < farFade)) return 0u;
    Camera old = camera(gTick ^ 1u);
    float3 p = viewRay(mid) * z + gCam.position - old.position;
    axes(old);
    float deep = dot(p, gZ);
    int2 q = int2(floor((float2(dot(p, gX), -dot(p, gY)) / max(deep, 1e-4) * 0.5 + 0.5) * float2(gFull) / 8.0));
    axes(gCam);
    uint age = 0u;
    if (deep > 0.05 && all(q >= 0) && all(q < int2((gFull + 7u) >> 3))) age = world.Load(evenStray(uint2(q), gFull.x, gTick & 1u ^ 1u)) >> 16;
    return age < 2u ? 4u : age < 4u ? 3u : age < 6u ? 2u : 0u;
}
// How many ways each there is still room for, by what the tiles before this one took: when the
// view turns quickly much comes in at once, and what the last frame asked for says nothing of
// it. The row was full before the last tiles had their turn then: the bottom of the picture was
// black. One way is kept for each pixel still to come, and for the tiles at work right now.
groupshared float gsRoom;
#define ONCE world.Load(OFF_RAYS + 40u) // the rays of the last frame, had each pixel looked one way
float roomFor(uint2 tile)
{
    uint used, tiles = ((gFull.x + 7u) >> 3) * ((gFull.y + 7u) >> 3), before = tile.y * ((gFull.x + 7u) >> 3) + tile.x;
    world.InterlockedAdd(OFF_RAYS, 0u, used);
    float once = ONCE ? float(ONCE) : 2.2 * float(gFull.x * gFull.y), all_ = float(rayShare());
    float left = all_ - float(used) - once * (1.0 - float(before) / float(tiles));
    return 1.0 + 3.0 * saturate((left - 0.05 * all_) / (0.05 * all_));
}
float turnOf(uint2 at) { return frac(52.9829189 * frac(dot(float2(at), float2(0.06711056, 0.00583715))) + float(gTick & 1023u) * 0.61803399); }
// Where nearly every pixel needs all three of its rays (a room of glossy things, up close) even
// one way each does not fit. Those too many are not left to the last tiles, which would never
// get any: they are taken from pixels all over the picture, others in each frame, that go by
// the way they still know for once, as in the profile where every other one rests.
bool sparedNow(uint2 at)
{
    float over = float(ONCE) - 0.95 * float(rayShare());
    return over > 0.0 && turnOf(at) < min(over / float(gFull.x * gFull.y), 0.66);
}
uint waysOf(Pixel s, uint2 at)
{
    uint n = max(waysAsked(s), gsFresh), all_ = world.Load(OFF_RAYS + 28u);
    if (all_ == 0u) return 1u;
    float ways = float(n), share = float(rayShare());
    if (all_ > rayShare() / 32u * 31u)
    {
        // Where most look one way there is nothing to take from them: only from who looks more.
        if (samples == 1u && ONCE) ways = 1.0 + float(n - 1u) * saturate((0.92 * share - float(ONCE)) / max(float(all_) - float(ONCE), 1.0));
        else ways *= 0.92 * share / float(all_);
    }
    ways = min(ways, gsRoom);
    if (ways >= float(n)) return n;
    return clamp(uint(ways + turnOf(at)), 1u, n);
}
// Of a pixel: where its rays are (24 bits), how many (4), how many ways it looks (4).
#define NO_ROOM 0xff000000u // in place of that
bool beamsAsked() { return world.Load(OFF_SLOT + 4112u) + 1u == gTick && world.Load(896) == 1u && all(world.Load2(900) == gFull); }
groupshared uint gsWant, gsFrom, gsAsked, gsOnce;
groupshared uint gsHintPick[2], gsHint[2];
groupshared float3 gsHintAt[2], gsHintNormal[2];
// The middle of each way, and what it is worth in each of the two hints: four of them in a row, that are read at once. Every
// pixel goes through all 64 for their sum, and for each ray once more.
groupshared float4 gsHintX[16], gsHintY[16], gsHintZ[16], gsHintWorth[32];
float4 hintFour(uint which, uint k, float3 n)
{
    float4 x = gsHintX[k], y = gsHintY[k], z = gsHintZ[k];
    return gsHintWorth[which * 16u + k] * float4(hintFaces(float3(x.x, y.x, z.x), n), hintFaces(float3(x.y, y.y, z.y), n), hintFaces(float3(x.z, y.z, z.z), n), hintFaces(float3(x.w, y.w, z.w), n));
}
bool hintFits(uint which, float3 p, float3 n, float z) { return gsHint[which] != NO_HINT && dot(n, gsHintNormal[which]) > 0.5 && abs(dot(p - gsHintAt[which], gsHintNormal[which])) < 0.02 * z + 0.1; }
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void aim(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    leaves(group.xy, lane);
    if (lane == 0u) { gsFresh = freshWays(group.xy); gsRoom = roomFor(group.xy); gsWant = 0u; gsAsked = 0u; gsOnce = 0u; gsHintPick[0] = gsHintPick[1] = 0xffffffffu; gsHint[0] = gsHint[1] = NO_HINT; }
    GroupMemoryBarrierWithGroupSync();
    uint index = id.y * gFull.x + id.x, n = 0u, at = 0u;
    uint4 g = all(id.xy < gFull) ? world.Load4(OFF_FG + index * 16u) : 0u;
    float z = asfloat(g.x);
    bool known = z > 0.0 && z < farFade;
    // The hint for these 64 pixels: that of one of them, each time another, or
    // one beside it, so that no edge of a box shows. A second for those of them
    // that lie on something else; where all lie on the same, for every other
    // one: 64 that all share one table are as noisy as each other, and show as
    // a square.
    uint turn = hash32(group.y * 4099u + group.x + gTick * 0x9e3779b9u);
    float3 its = known ? viewRay(id.xy) * z : 0.0, itsNormal = unpackNormal(g.y);
    bool open_ = known && USE_HINTS != 0u;
    [unroll] for (uint w = 0; w < 2u; w++)
    {
        if (open_) InterlockedMin(gsHintPick[w], ((lane + turn) & 63u) << 8 | lane);
        GroupMemoryBarrierWithGroupSync();
        if (gsHintPick[w] != 0xffffffffu && (gsHintPick[w] & 255u) == lane)
        {
            gsHintAt[w] = its; gsHintNormal[w] = itsNormal;
            gsHint[w] = hintNear(its, itsNormal, length(its), hash32(turn + w));
        }
        GroupMemoryBarrierWithGroupSync();
        if (hintFits(w, its, itsNormal, z)) open_ = false;
    }
    if (lane == 0u && gsHint[0] != NO_HINT && gsHintPick[1] == 0xffffffffu)
    {
        gsHintAt[1] = gsHintAt[0]; gsHintNormal[1] = gsHintNormal[0];
        gsHint[1] = hintNear(gsHintAt[0], gsHintNormal[0], length(gsHintAt[0]), hash32(turn + 7u));
    }
    GroupMemoryBarrierWithGroupSync();
    float3 middle = hintWay(lane, 0.5);
    gsHintX[lane >> 2][lane & 3u] = middle.x; gsHintY[lane >> 2][lane & 3u] = middle.y; gsHintZ[lane >> 2][lane & 3u] = middle.z;
    [unroll] for (uint v = 0; v < 2u; v++) gsHintWorth[v * 16u + (lane >> 2)][lane & 3u] = gsHint[v] == NO_HINT ? 0.0 : asfloat(world.Load(OFF_HINT_WAY + gsHint[v] * 512u + lane * 8u));
    GroupMemoryBarrierWithGroupSync();
    uint2 mine[9];
    uint ways = 1u;
    uint2 done = 0u; // what plants of the picture alone gave, for the last ray that met some
    uint2 dones[4] = { done, done, done, done };
    if (known)
    {
        // The sun's pass came before the frame was counted.
        Place o = place(id.xy, index, g, z, beamsAsked());
        Pixel s = o.s, c = o.c;
        float2 facetAt = 0;
        axes(gCam);
        // Every other pixel may rest while it still knows a way.
        bool rest = false, spared = o.keep && sparedNow(id.xy);
        if (spared || ((HALF_OF_THEM || o.spare) && o.keep && ((id.x ^ id.y ^ gTick) & 1u)))
        {
            float3 way, had, face;
            float far, stands, age;
            gSeed = hash32(index + 0x2f6b2c1du) ^ hash32(gTick >> 10u); gDimension = 0u;
            rest = recallPath(s, way, far, face, had, stands, age);
        }
        ways = waysOf(s, id.xy);
        uint count = 2u * ways, hinted = 0u;
        float all_ = 0.0;
        uint which = hash32(index ^ gTick * 0x9e3779b9u) >> 31;
        if (!hintFits(which, its, itsNormal, z)) which = hintFits(which ^ 1u, its, itsNormal, z) ? which ^ 1u : 2u;
        if (which < 2u)
        {
            [loop] for (uint b = 0; b < 16u; b++) { float4 four = hintFour(which, b, s.n); all_ += four.x; all_ += four.y; all_ += four.z; all_ += four.w; }
            if (all_ > 1e-12 && isfinite(all_)) { hinted = gsHint[which] << 18 | asuint(all_) >> 13; all_ = hintTotal(hinted); }
        }
        if (USE_HINTS) world.Store(OFF_HINTED + index * 4u, hinted);
        bool plants = plantsReach > 0.0 && !s.person && z < 150.0;
        [loop] for (uint k = 0; k < count + (o.around || o.coatRay ? 1u : 0u); k++)
        {
            uint kind = k == count ? (o.coatRay ? 3u : 2u) : k & 1u;
            if ((o.one && kind == 1u) || (kind == 0u && rest)) continue;
            float3 d;
            bool go;
            uint seen = 0u;
            if (kind < 2u)
            {
                gSeed = hash32(index + (k >> 1) * 0x51ed270bu) ^ hash32(gTick >> 10u);
                gDimension = 0u;
                float2 u = rnd2();
                facetAt = rnd2();
                // All around, by how much each way counts; or the way it mirrors.
                bool mirror = kind == 1u || (o.one && rnd() < 0.5);
                if (mirror)
                {
                    d = mirrorWay(s, facetAt, o.one);
                }
                else d = cosineSample(s.n, u);
                if (kind == 0u && hinted && rnd() < HINT_SHARE)
                {
                    float left = rnd() * all_;
                    uint b = 63u;
                    [loop] for (uint j = 0; j < 16u; j++)
                    {
                        float4 four = hintFour(which, j, s.n), past;
                        past.x = left - four.x; past.y = past.x - four.y; past.z = past.y - four.z; past.w = past.z - four.w;
                        left = past.w;
                        if (left < 0.0) { b = j * 4u + (past.x < 0.0 ? 0u : past.y < 0.0 ? 1u : past.z < 0.0 ? 2u : 3u); break; }
                    }
                    d = hintWay(b, u);
                }
                float nl = dot(d, s.n), low = dot(d, s.g);
                // Relief leans some of the mirrors into their own surface: along it then, as for what is on
                // top. Without a ray they were black dots, others in each frame.
                if (kind == 1u && nl > 0.0 && low < 0.01) { d = normalize(d + s.g * (0.01 - low)); nl = dot(d, s.n); }
                go = nl > 0.0 && (kind == 0u ? dot(d, s.g) > 0.0 : (mode & 4u) && dot(d, s.g) > -0.02);
                uint which;
                if (go && kind == 0u && plants && among(s, s.from, d, rnd(), which))
                {
                    seen = KNOWN;
                    dones[k >> 1] = packFound(plantLight(which, o.leaf), 0.2, -d);
                }
            }
            else if (kind == 3u)
            {
                d = mirrorWay(c, rnd2());
                float low = dot(d, s.g);
                go = dot(d, c.n) > 0.0;
                // Never into the car itself: that would be a black dot.
                if (low < 0.01) d = normalize(d + s.g * (0.01 - low));
            }
            else
            {
                // Through leaves, from behind.
                d = cosineSample(-s.n, rnd2());
                go = dot(d, s.g) < 0.0;
            }
            if (go) mine[n++] = uint2(index | kind << 23 | (k >> 1) << 25 | seen, packNormal(d));
        }
        if (n) InterlockedAdd(gsWant, n, at);
        InterlockedAdd(gsAsked, (2u * n * max(waysAsked(s), gsFresh) + ways) / (2u * ways));
        InterlockedAdd(gsOnce, (n + ways - 1u) / ways + (spared && rest ? 1u : 0u));
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0u) { uint from = 0u; if (gsWant) world.InterlockedAdd(OFF_RAYS, gsWant, from); gsFrom = from; if (gsAsked) { world.InterlockedAdd(OFF_RAYS + 24u, gsAsked, from); world.InterlockedAdd(OFF_RAYS + 36u, gsOnce, from); } }
    GroupMemoryBarrierWithGroupSync();
    if (!known) return;
    // No room for more: this pixel does without in this frame. "settle" has to know
    // it from one whose rays found nothing, or it learns that it is dark there.
    if (gsFrom + gsWant > RAYS) { world.Store(OFF_THRU + index * 4u, NO_ROOM); return; }
    at += gsFrom;
    world.Store(OFF_THRU + index * 4u, at | n << 24 | ways << 28);
    [loop] for (uint i = 0; i < n; i++)
    {
        world.Store2(rayAt(at + i), mine[i]);
        if (mine[i].x & KNOWN) world.Store2(foundAt(at + i), dones[(mine[i].x >> 25) & 3u]);
    }
}

// What the title says of a pane a ray went through, for the log: which colour it
// gives the light is not known yet.
void paneNote(uint record)
{
#ifdef NOTES
    uint constants = recordWord(record, 96), at;
    if (!newRow(OFF_PANES, 256u, 8u, (recordWord(record, 0) ^ constants * 0x9e3779b1u) | 1u, at)) return;
    [loop] for (uint i = 0; i < 28u; i += 4u) world.Store4(at + 8u + i * 4u, recordWord4(record, i * 4u));
    if (gKnown && constants && constants < 0x4000000u) [loop] for (uint j = 0; j < 32u; j++) world.Store(at + 120u + j * 4u, matWord(constants + j * 4u));
    uint list = recordWord(record, 64);
    [loop] for (uint k = 0; k < 2u; k++)
    {
        uint slot = viewOf(k ? recordWord(record, 52) : (gKnown && list && list < 0x4000000u ? matWord(list) : 0u));
        if (slot == 0u || slot >= 606782u) { world.Store(at + 248u + k * 4u, 0u); continue; }
        Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        uint4 c = uint4(saturate(t.SampleLevel(wrapLinear, 0.5, 20.0)) * 255.0 + 0.5);
        world.Store(at + 248u + k * 4u, c.r | c.g << 8 | c.b << 16 | c.a << 24);
    }
#endif
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void shoot(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    header();
    uint i = rowOf(group, lane);
    if (i >= inPart()) return;
    uint2 ray = world.Load2(rayAt(PART + i));
    if (ray.x & KNOWN) return;
#ifdef NO_CELL
    const bool cell = false;
#else
    bool cell = (ray.x & OF_CELL) != 0u;
#endif
    Start s = startOfRay(ray, true, false);
    gSea = (s.kind & 1u) != 0u; // (what a floor or a car mirrors)
    gMirror = gSea && !cell;
    uint lift;
    Hit h = fromFloor(s.from, s.way, float3(s.face.xy, 0.0), s.begin, reach, s.kind != 2u && !cell ? SOLE : 0.0, lift);
    gSea = false; gMirror = false;
    if (gPane != 0xffffffffu && ((i ^ gTick) & 63u) == 0u) paneNote(gPane);
    // Behind a surface: nothing shines inside of a wall, nor under the ground,
    // where the rays' scene has nothing at all and the sky would come in.
    // A cell of the cache lies a centimetre off a wall, or in the next one where two meet:
    // sky seen from there came in as light in rooms. That it finds nothing below is no proof
    // for it, though, high over the sea: only with something just around it.
    bool below = !h.kind && s.way.z < 0.0;
    // Moss is no leaf either: what it grows on lets nothing through ("grownOn").
    bool moss = false;
    if (s.kind == 2u && leafAt(ray.x & 0x7fffffu))
    {
        float z = asfloat(world.Load(OFF_FG + (ray.x & 0x7fffffu) * 16u));
        moss = grownOn(s.from + s.face * (0.02 + 0.0014 * z), s.face, 0.04 + 0.0015 * z);
    }
    if (moss || ((s.kind == 2u || cell) && ((below && (!cell || !clear(s.from + float3(0.0, 0.0, 0.125), s.way, 1.5)))
        || buried(s.from, s.way, s.begin, h.kind ? min(h.t, 0.5) : 0.5, h.kind && h.t < 0.5)))) { h = (Hit)0; h.prim = 1u; }
    [branch] if (h.kind && (s.kind & 1u))
    {
        s.spread = startOfRay(ray, false).spread;
        if (s.spread < 0.1) h.normal = rounded(h, s.way);
    }
    uint side = gTick & 1u, area = f32tof16(clamp(h.worldArea, 0.0, 65000.0));
    world.Store4(pathAt(i, side), uint4(h.kind ? (asuint(max(h.t, 1e-6)) & ~15u) | lift : 0u, h.kind ? packNormal(h.normal) : 0u, ((h.record / 116u) & 0xffffffu) | (area << 24), (h.prim & 0xffffffu) | ((area >> 8) << 24)));
    if (h.kind) world.Store2(heldAt(i, side), uint2(uint(h.bary.x * 65535.0 + 0.5) | uint(h.bary.y * 65535.0 + 0.5) << 16, (h.instance & 0xffffffu) | (h.shaped ? 1u << 24 : 0u) | (h.mirrored ? 1u << 25 : 0u)));
}
Hit loadHit(uint i, Start s, bool whole_, uint4 a)
{
    Hit h = (Hit)0;
    uint side = gTick & 1u;
    h.t = asfloat(a.x & ~15u);
    h.kind = a.x ? 1u : 0u;
    h.normal = unpackNormal(a.y);
    h.position = s.from + s.way * h.t;
    h.position.z += float(a.x & 15u) * 0.01; // ("fromFloor")
    if (!whole_) return h;
    h.prim = a.w & 0xffffffu;
    if (!a.x) return h;
    uint2 b = world.Load2(heldAt(i, side));
    h.record = (a.z & 0xffffffu) * 116u; h.instance = b.y & 0xffffffu;
    h.worldArea = f16tof32((a.z >> 24) | ((a.w >> 24) << 8));
    h.shaped = ((b.y >> 24) & 1u) != 0u;
    h.mirrored = ((b.y >> 25) & 1u) != 0u;
    h.bary = float2(b.x & 65535u, b.x >> 16) / 65535.0;
    return h;
}
uint listed(uint counter, bool mine)
{
    uint n = WaveActiveCountBits(mine), at = 0u, before = WavePrefixCountBits(mine);
    if (n && WaveIsFirstLane()) world.InterlockedAdd(counter, n, at);
    return WaveReadLaneFirst(at) + before;
}
// A pack of the row in the order of a key below 128, so that what is alike runs side
// by side: each material finds its colour its own way, and a card that has to take
// them all by turns is slow. "gsOrder" says which of the pack each lane takes; the
// last key is for those that are not there.
// Preserve all 62 material buckets. Split each by the sign of octahedral
// X, already encoded in ray.y. Misses and inactive lanes sort last.
#define NOT_HERE 127u
uint shadeKey(uint head, uint direction)
{
    uint material = (head >> 22) % 62u;
    return SORT_WAYS ? material * 2u + ((direction >> 15) & 1u) : material;
}
groupshared uint gsMany[128], gsStart[128], gsOrder[PACK];
#ifdef LIGHT_ONES
groupshared float4 gsHitPos[PACK];
#endif
void inOrder(uint lane, uint key)
{
    uint unused, to;
    uint bins = SORT_WAYS ? 128u : 64u;
    if (lane < bins) gsMany[lane] = 0u;
    GroupMemoryBarrierWithGroupSync();
    bool absentLane = key == NOT_HERE;
    // Initialize the unused tail before any lane scatters a live index.
    gsOrder[lane] = 0x80000000u;
    if (!absentLane) InterlockedAdd(gsMany[key], 1u, unused);
    GroupMemoryBarrierWithGroupSync();
    // One wave adds up for all, as many keys at a time as it has lanes, however many those are.
    if (WaveActiveAnyTrue(lane == 0u))
    {
        uint lanes = WaveActiveCountBits(true), own = WavePrefixCountBits(true), before = 0u;
        [loop] for (uint from = 0u; from < bins; from += lanes)
        {
            uint k = from + own, many = k < bins ? gsMany[k] : 0u, start = before + WavePrefixSum(many);
            before += WaveActiveSum(many);
            if (k < bins) gsStart[k] = start;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (!absentLane)
    {
        InterlockedAdd(gsStart[key], 1u, to);
        gsOrder[to] = lane;
    }
    GroupMemoryBarrierWithGroupSync();
}
[RootSignature(RS)]
[numthreads(PACK, 1, 1)]
#ifdef HEAVY
void shadeHeavy(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
#else
void shade(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
#endif
{
    header();
    uint first = (group.y * 256u + group.x) * PACK, i = first + lane, side = gTick & 1u, key = NOT_HERE;
    // By material; those that met nothing come after them all.
#ifdef HEAVY
    uint many = world.Load(OFF_RAYS + 32u);
    if (i < many)
    {
        uint index = world.Load(OFF_HEAVY - i * 4u);
        uint4 met = world.Load4(pathAt(index, side));
        uint direction = SORT_WAYS ? world.Load(rayAt(PART + index) + 4u) : 0u;
        key = met.x ? shadeKey(recordWord((met.z & 0xffffffu) * 116u, 0), direction) : (SORT_WAYS ? 126u : 62u);
    }
#else
    // (and the sea in a mirror: what it shows has to be coloured too, whatever it is, behind rays
    // of its own. Here all that glows was black in it, and each of the other rays paid for them.)
    bool later = false, missed = false;
    uint2 its = i < inPart() ? world.Load2(rayAt(PART + i)) : KNOWN;
    if (!(its.x & KNOWN))
    {
        uint4 met = world.Load4(pathAt(i, side));
        uint head = met.x ? recordWord((met.z & 0xffffffu) * 116u, 0) : 0u;
        bool mirrors = !(its.x & OF_CELL) && ((its.x >> 23) & 1u);
        later = met.x ? heavy(head) || (mirrors && isWater(head)) : mirrors && !(met.w & 0xffffffu) && unpackNormal(its.y).z < 0.0;
        if (!later && !met.x)
        {
            missed = !(met.w & 0xffffffu);
            Start s = startOfRay(its, false);
            float3 light = 0.0;
            if (missed) light = s.spread < 0.1 ? skyFine(s.way) : skyLight(s.way);
            world.Store2(foundAt(PART + i), packFound(light, missed ? 10000.0 : 5000.0, -s.way));
        }
        else if (!later)
        {
            key = shadeKey(head, its.y);
#ifdef LIGHT_ONES
            // Reuse loadHit's distance and centimetre lift before material sorting.
            Start s = startOfRay(its);
            Hit h = loadHit(i, s, false, met);
            gsHitPos[lane] = float4(h.position, s.spread);
#endif
        }
    }
    uint sky = WaveActiveCountBits(missed), unused;
    if (sky && WaveIsFirstLane()) world.InterlockedAdd(OFF_CNT + 4u, sky, unused);
    uint c = listed(OFF_RAYS + 32u, later);
    if (later) world.Store(OFF_HEAVY - c * 4u, i);
#endif
    inOrder(lane, key);
    i = first + (gsOrder[lane] & 0xffffu);
    bool here = !(gsOrder[lane] >> 31), leaf = false, goes = false;
#ifdef HEAVY
    if (here) i = world.Load(OFF_HEAVY - i * 4u);
#elif defined(LIGHT_ONES)
    gFigures = world.Load(OFF_READY + 32780u);
    if (gFigures) gLampMove = asfloat(world.Load3(80)) - gCam.position;
#endif
    if (here)
    {
        uint2 ray = world.Load2(rayAt(PART + i));
        uint4 a = world.Load4(pathAt(i, side));
#ifdef LIGHT_ONES
        float4 cached = gsHitPos[gsOrder[lane]];
        Start s = (Start)0;
        s.way = unpackNormal(ray.y);
        s.spread = cached.w;
        Hit h = loadHit(i, s, true, a);
        h.position = cached.xyz;
#else
        Start s = startOfRay(ray);
        Hit h = loadHit(i, s, true, a);
        loadLamps();
#endif
        seedFor(ray, 0x5ade0000u);
        float3 light = 0.0, through = 1.0, behind = 0.0, face = -s.way;
        float far = 10000.0;
        gCoarse = (ray.x & OF_CELL) != 0u;
#ifdef HEAVY
        if (!h.kind || ((s.kind & 1u) && ofWater(h.record)))
        {
            light = sea(h.kind ? h.position : s.from + s.way * reach, s.way, h.t, h.kind != 0u);
            if (h.kind) { far = h.t; face = h.normal; }
        }
        else
#endif
        {
            goes = !meet(h, s.way, 0u, s.spread, through, light, behind);
            leaf = any(behind > 0.0);
            far = h.t; face = h.normal;
            if (leaf || goes) world.Store2(heldAt(i, side), uint2(pack9(behind * gCam.exposure), pack9(through)));
        }
        world.Store2(foundAt(PART + i), packFound(light, far, face));
    }
    uint a = listed(OFF_RAYS + 16u, leaf), b = listed(OFF_RAYS + 20u, goes);
    if (leaf) world.Store(OFF_LEAVES + a * 4u, i);
    if (goes) world.Store(OFF_GOING + b * 4u, i);
}
void addTo(uint i, float3 light)
{
    uint at = foundAt(PART + i);
    world.Store(at, pack9(unpack9(world.Load(at)) + light));
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void leafSun(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    header();
    uint k = rowOf(group, lane);
    if (k >= world.Load(OFF_RAYS + 16u)) return;
    uint i = world.Load(OFF_LEAVES + k * 4u);
    Hit h = loadHit(i, startOfRay(world.Load2(rayAt(PART + i))), false, world.Load4(pathAt(i, gTick & 1u)));
    if (clear(h.position - h.normal * 0.012, asfloat(world.Load3(48)), sunReach)) addTo(i, unpack9(world.Load(heldAt(i, gTick & 1u))));
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void goOn(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    header();
    uint k = rowOf(group, lane), many = world.Load(OFF_RAYS + 20u);
    if (rowOf(group, 0u) >= many) return;
    loadLamps();
    if (k < many)
    {
        uint i = world.Load(OFF_GOING + k * 4u);
        uint2 ray = world.Load2(rayAt(PART + i));
        Start s = startOfRay(ray);
        Hit h = loadHit(i, s, false, world.Load4(pathAt(i, gTick & 1u)));
        axes(gCam);
        gSoft = SOFT_MIRROR;
        seedFor(ray, 0x60e50000u);
        float away; float3 face;
        float3 more = lead(h, true, unpack9(world.Load(heldAt(i, gTick & 1u) + 4u)), h.position, s.way, 0.003, s.spread, away, face);
        if (all(isfinite(more))) addTo(i, more * gCam.exposure);
    }
    uint rays = WaveActiveSum(gRays), unused;
    if (rays && WaveIsFirstLane()) world.InterlockedAdd(OFF_CNT, rays, unused);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void settle(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    leaves(group.xy, lane);
    GroupMemoryBarrierWithGroupSync();
    if (all(group.xy == 0u) && lane == 0u)
    {
        MARK(3u)
        world.Store(OFF_PATH + 400u, gTick);
        if (KEEP_PATHS) world.Store(OFF_SLOT + 4104u + 4u * (gTick & 1u), gTick);
        uint unused;
        world.InterlockedAdd(OFF_CNT, min(world.Load(OFF_RAYS), RAYS), unused);
    }
    if (any(id.xy >= gFull)) return;
    uint index = id.y * gFull.x + id.x, side = gTick & 1u;
    uint4 g = world.Load4(OFF_FG + index * 16u);
    float z = asfloat(g.x);
    if (!(z > 0.0 && z < farFade)) { if (KEEP_PATHS) world.Store(pathAt(index, side) + 12u, 0u); return; }
    Place o = place(id.xy, index, g, z, true);
    Pixel s = o.s, c = o.c;
    float top = clampMax * gLevel / max(gCam.exposure, 1e-20), away = 0.0, ends = 0.0, alone = 0.0, coatAway = 0.0;
    float3 light = 0, gleam = 0, other = 0;
    axes(gCam);
    gSeed = hash32(index + 0x2f6b2c1du) ^ hash32(gTick >> 10u); gDimension = 0u;
    float3 way = s.n, had = 0.0, face = -s.n;
    float far = 0.0, stands = 0.0, age = 0.0;
    bool past = o.keep && recallPath(s, way, far, face, had, stands, age);
    uint row = world.Load(OFF_THRU + index * 4u), many = max(row >> 28, 1u), first = row & 0xffffffu, count = (row >> 24) & 15u;
    bool rest = past && (((HALF_OF_THEM || o.spare) && ((id.x ^ id.y ^ gTick) & 1u)) || sparedNow(id.xy));
    if (row == NO_ROOM) { rest = true; many = 1u; count = 0u; }
    uint hinted = USE_HINTS ? world.Load(OFF_HINTED + index * 4u) : 0u;
    // What is known of the place: each pixel asks for itself, here or right
    // beside. The hint its rays went by is that of all its tile, and would
    // show as a square ("mix" asks the same).
    uint turn = hash32(index ^ gTick * 0x9e3779b9u);
    uint here = USE_HINTS ? hintNear(s.p, unpackNormal(g.y), length(s.p), turn) : NO_HINT;
    float open_ = here != NO_HINT ? smoothstep(0.03, 0.12, openThere(here)) : 0.0, outdoors = lerp(1.0, OUTDOOR, open_), shaded = lerp(1.0, SHADE, here != NO_HINT ? outThere(here) * daylight() : 0.0);
    float tried = 0.0, sentFar = 0.0;
    float3 cut = 0.0;
    float3 sentWay = s.n, sentLight = 0.0, sentFace = -s.n;
    uint taught = NO_HINT;
    if (USE_HINTS && !rest && (turn & 1u))
    {
        taught = hintAt(s.p + gCam.position, unpackNormal(g.y), hintFar(length(s.p), turn), true);
        if (taught != NO_HINT && world.Load(OFF_HINT + taught * 16u + 4u) != gTick) world.Store(OFF_HINT + taught * 16u + 4u, gTick);
    }
    // One in eight tells the wide ones too, one in eight of those the widest.
    uint wide_ = NO_HINT, dice = hash32(index * 0x9e3779b1u ^ gTick * 0x85ebca77u);
    float wideLimit = top;
    if (USE_HINTS && !rest && !(dice & 7u))
    {
        wide_ = hintOf(s.p + gCam.position, unpackNormal(g.y), hintFar(length(s.p), turn), (dice >> 3) & 7u ? 1u : 2u, true);
        if (wide_ != NO_HINT)
        {
            if (world.Load(OFF_HINT + wide_ * 16u + 4u) != gTick) world.Store(OFF_HINT + wide_ * 16u + 4u, gTick);
            uint v = world.Load(OFF_HINT + wide_ * 16u + 8u);
            wideLimit = hintKnows(v) >= HINT_LEAST ? min(top, HINT_BOUND * hintUsual(v) * gLevel / max(gCam.exposure, 1e-20)) : -1.0;
        }
    }
    float3 wideCut = 0.0;
    // A place that is known has a bound of its own on what one ray may bring:
    // a few times what usually comes. What that cuts is given back in "mix".
    // Until it is known how much that is nothing is cut, only counted.
    // It is the bound of what goes on that light alone. Rays sent for a mirror are all
    // that is known of it, and nothing says what was cut of them: they keep the one of all.
    float limit = top, most = top;
    if (here != NO_HINT)
    {
        float3 unused_;
        limit = min(top, HINT_BOUND * hintUsual(world.Load(OFF_HINT + here * 16u + 8u)) * gLevel / max(gCam.exposure, 1e-20));
        if (cutKnown(here, unused_)) top = limit;
    }
    if (!GLOSS_BACK) most = top;
    [loop] for (uint k = 0; k < count; k++)
    {
        uint2 ray = world.Load2(rayAt(first + k)), found = world.Load2(foundAt(first + k));
        uint kind = (ray.x >> 23) & 3u;
        float3 d = unpackNormal(ray.y), came = unpack9(found.x) / gCam.exposure;
        float dist = f16tof32(found.y & 65535u);
        if (taught != NO_HINT && kind < 2u) teach(taught, d, came);
        if (wide_ != NO_HINT && kind < 2u) teach(wide_, d, came);
        if (taught != NO_HINT && kind < 2u && dist > 5000.0)
        {
            uint old_;
            world.InterlockedAdd(OFF_HINT + taught * 16u + 12u, 1u, old_);
            if (goesUp(hintBin(d))) world.InterlockedAdd(OFF_HINT_UP + taught * 8u, 1u, old_);
        }
        // Outdoors what bounces may count for more than it is, and all that
        // the shade gets for less.
        if (kind == 0u) came *= dist < 5000.0 ? outdoors * shaded : shaded;
        if (kind == 0u)
        {
            float lobe;
            float2 part = counts(s, d, o.one, lobe);
            float even = max(dot(d, s.n), 0.0) * INV_PI, chance = hintedChance(hinted, d, s.n, o.one ? 0.5 * (even + lobe) : even), weight = part.x / max(chance, 1e-20), shiny = part.y / max(chance, 1e-20);
            if (!(part.x > 0.0)) continue;
            float3 seen = bounded(came * weight, s.person ? 0.4 * top : top);
            if (all(isfinite(came * weight))) cut += max(came * weight - bounded(came * weight, s.person ? 0.4 * limit : limit), 0.0);
            if (wide_ != NO_HINT && wideLimit > 0.0 && all(isfinite(came * weight))) wideCut += max(came * weight - bounded(came * weight, s.person ? 0.4 * wideLimit : wideLimit), 0.0);
            float value = lum(came) > 0.0 && weight > 0.0 ? lum(seen) / lum(came * weight) : 0.0; // what the bound left of it
            light += seen;
            gleam += bounded(came * shiny, 4.0 * top);
            // (Only where one ray does for both. A floor that shines had this one's way added to that of
            // what it mirrors: Ray Reconstruction moved its mirror as if that lay elsewhere.)
            if (o.one) { away += 1.0 / max(dist, 1e-3); ends += 1.0; } else alone = dist;
            if (o.keep && value > 0.0)
            {
                float3 whole_ = came * value;
                float its = worth(whole_, part) / chance;
                tried += its;
                if (rnd() * tried < its)
                {
                    sentWay = d; sentFar = dist; sentLight = whole_; sentFace = endFace(found.y >> 16);
                    // Its end as seen from the surface itself, not from where the ray began.
                    if (dist < 5000.0) { float3 to = s.from + d * dist - s.p; sentFar = max(length(to), 1e-3); sentWay = to / sentFar; }
                }
            }
        }
        else if (kind == 1u) { gleam += bounded(came * shadowing(s, d), 4.0 * most); away += 1.0 / max(dist, 1e-3); ends += 1.0; }
        else if (kind == 3u) { other = bounded(came * shadowing(c, d), 4.0 * most); coatAway = dist; }
        // Under low plants it is dark: the bare ground there is not.
        else { other = bounded(came * (plantsReach > 0.0 && z < 150.0 ? lerp(1.0, saturate(dist / 0.6), saturate(plantsReach)) : 1.0), top); coatAway = dist; }
    }
    // Without a ray nor a past: what the cells there know, not black. Mirrors of
    // their own have no past to go by: about what comes to the place, as dull coats.
    bool lost = row == NO_ROOM && !past;
    if (row == NO_ROOM && (!past || !o.one || o.coatRay))
    {
        uint level; float size = cellSize(length(s.p), level);
        Lit q = cellLight(cellAt(s.p + gCam.position, s.n, size, level, false));
        if (q.known)
        {
            float3 about = q.rest * INV_PI;
            if (lost) light = about * outdoors * shaded;
            if ((lost || !o.one) && (mode & 4u)) gleam = about * whole(s.rough, s.nv);
            if (o.coatRay) other = about * whole(c.rough, c.nv);
        }
    }
    if (taught != NO_HINT && here != NO_HINT) teachCut(here, cut, many);
    if (wide_ != NO_HINT && wideLimit > 0.0 && wide_ != here) teachCut(wide_, wideCut, many);
    light /= float(many); gleam /= float(many);
    // How near, not how far, is what may be averaged: of two ways one of which ends in the sky, half
    // of ten kilometres was made, and what is mirrored two metres away was taken for the sky.
    // (Where its mirror sent no ray, having gone into the surface, that of its light has to do.)
    away = away > 0.0 ? ends / away : alone;
    // (the hint is done with: its place tells "evenFind" what was found here)
    world.Store(OFF_HINTED + index * 4u, rest || s.person || o.leaf || !all(isfinite(light)) ? 0u : max(pack9(light * gCam.exposure), 1u));
    if (rest && o.one) away = far;
    if (o.keep)
    {
        float lobe, parts = rest ? 0.0 : float(many);
        bool fresh = true;
        if (past)
        {
            // Where lamps blink less is kept.
            age = min(age, min(float(1u << KEEP_PATHS), max(0.25 * asfloat(world.Load(996)), 2.0)));
            float2 part = counts(s, way, o.one, lobe);
            float had_ = 0.0;
            if (stands > 0.0 && dot(way, s.g) > 0.0 && part.x > 0.0)
            {
                stands = min(stands, 2.0 * top / max(lum(had) * part.x, 1e-20));
                had_ = age * stands * worth(had, part);
            }
            parts += age;
            tried += had_;
            if (had_ > 0.0 && rnd() * tried < had_) { sentWay = way; sentFar = far; sentLight = had; sentFace = face; fresh = false; }
        }
        float aim_ = worth(sentLight, counts(s, sentWay, o.one, lobe)), stand = aim_ > 0.0 && parts > 0.0 ? tried / (parts * aim_) : 0.0;
        if (!isfinite(stand)) stand = 0.0;
        uint n = packNormal(s.n);
        world.Store4(pathAt(index, side), uint4(packNormal(sentWay), pack9(sentLight * gCam.exposure), f32tof16(sentFar) | (f32tof16(min(stand, 60000.0)) << 16),
            f32tof16(z) | (((n >> 11) & 31u) << 16) | (((n >> 27) & 31u) << 21) | (clamp(uint(parts + 0.5), 1u, 63u) << 26)));
        world.Store(endAt(index, side), packEnd(sentFace) | (fresh ? 0x10000u : 0u));
        // Nothing was looked for: no way is kept, not one that found it dark.
        if (lost) world.Store(pathAt(index, side) + 12u, 0u);
        // A resting pixel has no fresh ray to fall back on if mix rejects the chosen way.
        // Keep this estimate out of OFF_HINTED so evenFind sees only fresh samples.
        float3 heldLight = light;
        if (rest && o.one && !lost)
        {
            if (past && stands > 0.0 && dot(way, s.g) > 0.0)
            {
                float lobeRest;
                float2 partRest = counts(s, way, o.one, lobeRest);
                float sRest = min(stands, 2.0 * top / max(lum(had) * partRest.x, 1e-20));
                heldLight = bounded(had * (partRest.x * sRest), 2.0 * top);
                gleam = bounded(had * (partRest.y * sRest), 4.0 * top);
            }
            else
            {
                uint level; float size = cellSize(length(s.p), level);
                Lit q = cellLight(cellAt(s.p + gCam.position, s.n, size, level, false));
                if (q.known)
                {
                    float3 about = q.rest * INV_PI;
                    heldLight = about * outdoors * shaded;
                    if (mode & 4u) gleam = about * whole(s.rough, s.nv);
                }
            }
        }
        world.Store2(heldAt(index, side), packHalf4(heldLight * gCam.exposure, 0.0));
    }
    else
    {
        world.Store2(looseAt(index), packHalf4(light * gCam.exposure, 0.0));
        if (KEEP_PATHS) world.Store(pathAt(index, side) + 12u, 0u);
    }
    world.Store2(OFF_GLOW + index * 8u, packHalf4(gleam * gCam.exposure, o.coatRay ? coatAway : away));
    world.Store(OFF_THRU + index * 4u, pack9(other * gCam.exposure));
}

// ------------------------------------------------------- "light" in three steps
//  - choose: of the ways kept around a pixel one, of the lamps a few;
//  - look: whether anything stands before them, nothing else;
//  - mix: what they give, and all the light put together.
// In between lies in the place of the rays, for each pixel: the way; how far it
// goes (half) and the spot on the lamp known from before (2 x 8 bits); its light
// times what it stands for; CHOICE_ bits; then the lamps: which (8 bits), for how
// much it stands (a float without its last bits), "slots" of them for each side.
#define CHOICE_WAY 1u        // there is one
#define CHOICE_LOOK 2u       // it has to be looked at again
#define CHOICE_LOST 4u       // it is this pixel's own
#define CHOICE_OPEN 23u      // from this bit on what "look" found: the way, 4 + 4 lamps
uint slots()
{
    // As many as there is room for. (written so: other ways cost 0.3 ms)
    uint n = clamp(picks & 255u, 2u, 4u);
    return (16u + 8u * n) * (gFull.x * gFull.y) > PIXELS * 32u ? (n == 4u && 40u * (gFull.x * gFull.y) <= PIXELS * 32u ? 3u : 2u) : n;
}
uint choiceAt(uint index) { return OFF_RAYS + 64u + index * (16u + 8u * slots()); }
uint packLamp(uint i, float w) { return (i & 1023u) | ((asuint(clamp(w, 0.0, 1e30)) >> 9) << 10); }
float lampWeight(uint v) { return asfloat((v >> 10) << 9); }
// The spot on a lamp that a pixel looks at, for its shadow's edge.
float2 spotFor(uint index, uint slot)
{
    gSeed = hash32(index * 0x9e3779b1u + slot * 0x3c6ef372u + 0x51075107u) ^ hash32(gTick >> 10u);
    gDimension = 0u;
    return rnd2();
}
uint lampTurns(Pixel s)
{
    uint turns = (mode & 2u) ? picks & 255u : 0u;
    return s.person && s.z < 14.0 ? min(turns * 2u, 4u) : min(turns, slots());
}
// The way kept for this pixel, or one of a few around it, as the light and the
// mirror of the surface. Each stands for as much as it would be found from all
// the places it could have come from.
uint chooseWay(uint2 id, uint index, Place o, float top, out float3 way, out float far, out float3 light)
{
    Pixel s = o.s;
    uint side = gTick & 1u;
    uint4 v = world.Load4(pathAt(index, side));
    uint end = world.Load(endAt(index, side));
    light = 0.0;
    way = unpackNormal(v.x);
    float3 had = unpack9(v.y) / gCam.exposure;
    float stands = f16tof32(v.z >> 16), own = float(v.w >> 26), lobe;
    far = f16tof32(v.z & 65535u);
    float2 part = counts(s, way, o.one, lobe);
    float sum = own * stands * worth(had, part);
    if (!(sum > 0.0) || !isfinite(sum)) sum = 0.0;
    bool sure = (end & 0x10000u) != 0u;
    int from = -1;
    float3 at[4], n[4];
    float many[4];
    uint count = min(SHARED, 4u), i;
    [unroll] for (i = 0; i < 4u; i++) { at[i] = 0.0; n[i] = 0.0; many[i] = 0.0; }
    [loop] for (i = 0; i < count; i++)
    {
        // The same step for all of a tile: they read what lies together, and none
        // of the ways beside is taken by many of them at once.
        uint h_ = hash32(((id.y >> 3) << 16 | (id.x >> 3)) ^ hash32(gTick * 0x9e3779b9u + i * 0x632be5abu)), h2_ = hash32(h_);
        float a = 6.28318530718 * (float(h_ >> 8) * 0x1p-24), r = lerp(2.5, 30.0, float(h2_ >> 8) * 0x1p-24) * float(gFull.y) / 1080.0;
        int2 q = int2(id) + int2(round(float2(cos(a), sin(a)) * r));
        if (any(q < 0) || any(q >= int2(gFull))) continue;
        uint j = uint(q.y) * gFull.x + uint(q.x);
        uint4 w = world.Load4(pathAt(j, side));
        uint tries = w.w >> 26;
        if (tries == 0u) continue;
        uint2 f = world.Load2(OFF_FG + j * 16u);
        float3 p = viewRay(uint2(q)) * asfloat(f.x), m = unpackNormal(f.y);
        // Only surfaces that lie and face about the same.
        if (dot(m, s.n) < 0.88 || abs(dot(p - s.p, s.n)) > 0.01 + 0.006 * s.z) continue;
        at[i] = p; n[i] = m; many[i] = float(tries);
        float stand = f16tof32(w.z >> 16), length_ = f16tof32(w.z & 65535u);
        if (!(stand > 0.0)) continue;
        float3 d = unpackNormal(w.x), light_ = unpack9(w.y) / gCam.exposure;
        if (length_ < 5000.0)
        {
            // (many: 0 where it can't be seen as from there: it had no part in this)
            float3 to = p + d * length_ - s.p;
            float r2 = dot(to, to);
            stand *= bent(d, length_, to, r2, endFace(world.Load(endAt(j, side))));
            if (!(stand > 0.0)) { many[i] = 0.0; continue; }
            d = to * rsqrt(max(r2, 1e-10)); length_ = sqrt(r2);
        }
        float2 c = counts(s, d, o.one, lobe);
        if (!(dot(d, s.g) > 0.0)) continue;
        stand = min(stand, 2.0 * top / max(lum(light_) * c.x, 1e-20));
        float value = many[i] * stand * worth(light_, c);
        if (!(value > 0.0) || !isfinite(value)) continue;
        sum += value;
        if (rnd() * sum < value) { way = d; far = length_; had = light_; part = c; from = int(i); }
    }
    float aim_ = worth(had, part);
    if (!(sum > 0.0) || !(aim_ > 0.0)) return 0u;
    // How likely each of them is to have found it.
    bool sky = far > 5000.0;
    float3 end_ = s.p + way * far;
    float mine = max(dot(way, s.n), 0.0), whole_ = own * mine, its = mine;
    [loop] for (i = 0; i < count; i++)
    {
        if (!(many[i] > 0.0)) continue;
        float3 to = sky ? way : normalize(end_ - at[i]);
        float c = max(dot(to, n[i]), 0.0);
        whole_ += many[i] * c;
        if (int(i) == from) its = c;
    }
    float stand = sum / aim_ * its / max(whole_, 1e-6);
    if (!(stand > 0.0) || !isfinite(stand)) return 0u;
    light = had * stand;
    return CHOICE_WAY | (from >= 0 || !sure ? CHOICE_LOOK : 0u) | (from < 0 ? CHOICE_LOST : 0u);
}
// Lamps whose own bulb this tile shows: the title goes on lighting it with those.
groupshared uint gsNear[8], gsNearN, gsFit, gsFitCount[8];
#define CLOSE_BY 32u
groupshared uint gsClose[CLOSE_BY]; // how far the eye passes it by, and its number
bool fitted(uint i)
{
    uint n = min(gsNearN, 8u);
    [unroll] for (uint k = 0; k < 8u; k++) if (k < n && gsNear[k] == i && ((gsFit >> k) & 1u)) return true;
    return false;
}
// Where on the lamp it comes nearest to the eye's way "d" (a metre deep each).
float3 lampBy(uint i, float3 d)
{
    float3 c = lampA(i).xyz;
    if (lampC(i).y != 2u) return c;
    float3 a = lampB(i).xyz;
    float len = 0.5 * f16tof32(lampC(i).x >> 16), dd = dot(d, d), ad = dot(a, d), x = dd - ad * ad;
    return c + a * clamp((ad * dot(c, d) - dd * dot(c, a)) / max(x, 1e-4 * dd), -len, len);
}
// The place on the lamp nearest to a point.
float3 lampNear(uint i, float3 p)
{
    float3 c = lampA(i).xyz, a = lampB(i).xyz;
    if (lampC(i).y != 2u) return c;
    float len = 0.5 * f16tof32(lampC(i).x >> 16);
    return c + a * clamp(dot(p - c, a), -len, len);
}
// Whether p is right around a tube that throws no shadow in the title: it is made to shine through
// what it is built in, a shelf with bottles or the frame of a wall lamp, where our rays stop. From
// 30 cm to 60 cm off, less and less of them do without a ray ("chance", 0 to 1).
bool builtIn(uint i, float3 p, float chance)
{
    if (!(lampClip(i) & LAMP_PLAIN) || lampC(i).y != 2u) return false;
    return length(lampNear(i, p) - p) < 0.6 - 0.3 * chance;
}
// How deep the glass in front of this pixel is, 0 if there is none, and which way it faces.
float glassIn(uint index, out float3 m)
{
    uint2 t = world.Load2(OFF_GLASS + 256u + PIXELS * 4u + index * 8u);
    float2 near = asfloat(world.Load2(OFF_GLASS + 160u));
    float g = near.x / ((near.y + 1.0) - asfloat(t.y));
    m = oct24(t.x & 0xffffffu);
    return (t.x & 0xffffffu) && asfloat(t.y) > 0.0 && g > 0.0 && isfinite(g) ? g : 0.0;
}
// Whether the bulb of lamp i shows at this pixel: what is around the lamp and
// turned away from it, solid or glass. Not the wall it hangs on, that it lights.
// "lets": light from behind is asked for here.
bool bulb(uint i, float3 d, float z, float3 n, uint index, bool lets)
{
    float3 l = lampBy(i, d);
    float deep = dot(l, gZ);
    if (inFigure(i)) { l -= d * z; return z > 0.0 && dot(l, l) < FIGURE_WIDE * FIGURE_WIDE && thinEnough(thinAt(index)); }
    if (deep < 0.1 || deep > 80.0) return false;
    // What belongs to a tube is right around it, be it glass or cloth.
    bool tube = lampC(i).y == 2u && 0.5 * f16tof32(lampC(i).x >> 16) > 0.3;
    if (z > 0.0)
    {
        float3 in_ = lampNear(i, d * z) - d * z;
        float far2 = dot(in_, in_), behind = -dot(in_, n);
        // What lets light through is ours at every distance: left to the title up to some way
        // off, a blind, a curtain or a plant that goes on past that was cut in steps of 8 pixels.
        // So is what faces the lamp, a tube's too: all within 30 cm of one was the title's, for
        // the dark that our rays found there ("onThisLamp"), and the wall beside a tube, the tiles
        // under a cooker hood and a window's sill had those steps. But what is turned away from
        // the lamp and right around it is its own casing: the panes of a lantern are solid to
        // us, and glow by the title's lamp behind them.
        if (!lets && behind > 0.0 && behind * behind > 0.36 * far2 && far2 < 0.0625) return true;
    }
    if (any(world.Load2(OFF_GLASS + 16u) != gFull)) return false;
    float3 m;
    float g = glassIn(index, m);
    if (!(g > 0.0)) return false;
    float3 to = l - d * g;
    float off = dot(to, m);
    if (!(dot(to, to) < 0.25) || !(off < 0.0)) return false;
    if (tube && !(dot(to, to) < 0.09)) return false;
    // It may be a lantern, but not a window that a lamp stands behind: that goes on
    // well past the lamp, and what shows through it is lit as everything else.
    float3 foot = l - m * off, a, b;
    frame(m, a, b);
    // (A tube's own glass goes on along it: asked is what lies aside.)
    if (tube) b = normalize(cross(m, lampB(i).xyz) + 1e-4 * b);
    [loop] for (uint k = tube ? 2u : 0u; k < 4u; k++)
    {
        float3 p = foot + (k < 2u ? a : b) * (k & 1u ? 0.7 : -0.7), o;
        float at = dot(p, gZ);
        if (at < 0.05) continue;
        float2 uv = float2(dot(p, gX), -dot(p, gY)) / at * 0.5 + 0.5;
        if (any(uv < 0.0) || any(uv >= 1.0)) continue;
        uint2 q = min(uint2(uv * float2(gFull)), gFull - 1u);
        float far = glassIn(q.y * gFull.x + q.x, o);
        if (far > 0.0 && dot(o, m) > 0.98 && abs(dot(viewRay(q) * far - foot, m)) < 0.05 + 0.01 * at) return false;
    }
    return true;
}
groupshared uint2 gsPast[4u * SEEN_N];
groupshared uint gsLow[1024]; // by its number: the least that is seen of it around
groupshared uint gsIn[16];
groupshared float gsNeed[MAX_LAMPS];
// Of what comes through a thing that is no leaf, as the title has it: as much as the lamp is made to
// send through, and the more it lets through the more of it goes straight on. A lamp's own pane is
// brightest where the eye looks at the lamp through it.
static float gThrough = 0.0, gLeaf = 0.0; // (0: none of that; how sure it is a leaf)
static bool gFarSide = false; // whether it is the other side's light that is worked out
// A leaf has as much of each lamp as that is made to send through as well. (Not what "straightOn" gives: that has it.)
float leafSends(uint i) { return FIX(FIX_SENDS) ? lampSends(i) : 1.0; }
float straightOn(uint i, float thin, float c)
{
    float s = saturate(2.0 * thin - 1.0), g = 0.9 * s;
    return lampSends(i) * (1.0 - 0.828 * s)
        * ((1.0 - g * g) / pow(max(1.0 + g * g + 2.0 * g * c, 1e-4), 1.5) + 2.0) / 3.0;
}
// Returns how many there are (3 bits), from bit 4 on.
// "both": of those behind too, which go "beyond" the others' places.
uint chooseLamps(Pixel s, uint wanted, bool two, Pixel c, bool front, uint at, float both, uint beyond)
{
    float3 r = 2.0 * s.nv * s.n - s.back, rc = 2.0 * c.nv * c.n - c.back;
    float u[4], chosen[4], total = 0.0;
    uint pick[4];
    uint many = min(gsListed, MAX_LAMPS), fresh = wanted;
    gClose = 1e-4;
    [unroll] for (uint z = 0; z < 4u; z++) { pick[z] = 0xffffffffu; chosen[z] = 0.0; u[z] = 0.0; }
    if (many == 0u) return 0u;
    [unroll] for (uint j = 0; j < 4u; j++) if (j < fresh) u[j] = min((float(j) + rnd()) / float(fresh), 0.99999994);
    for (uint k = 0; k < many; k++)
    {
        uint i = gsList[k];
        float w = gsNeed[i];
        Pixel t_ = s;
        if (both > 0.0 && dot(lampNear(i, s.p) - s.p, s.n) < 0.0) { t_.n = -s.n; w *= both * leafSends(i); }
        w *= weigh(i, t_, r, two, c, rc);
        if (w > 0.0 && gThrough > 0.0) w *= straightOn(i, gThrough, dot(normalize(lampNear(i, s.p) - s.p), s.back));
        else if (!front) w *= leafSends(i);
        if (w <= 0.0) continue;
        total += w;
        float q = w / total;
        // (Two divisions for each: those that nobody asked for go without.)
        [unroll] for (uint t = 0; t < 4u; t++)
        {
            [branch] if (t >= fresh) break;
            if (u[t] < q) { pick[t] = i; chosen[t] = w; u[t] = u[t] / q; }
            else u[t] = (u[t] - q) / max(1.0 - q, 1e-6);
            u[t] = min(u[t], 0.99999994);
        }
    }
    if (total <= 0.0) return 0u;
    [unroll] for (uint m = 0; m < 4u; m++)
        if (m < fresh) world.Store(at + (m + (both > 0.0 && pick[m] != 0xffffffffu && dot(lampNear(pick[m], s.p) - s.p, s.n) < 0.0 ? beyond : 0u)) * 4u, pick[m] == 0xffffffffu ? 0u : packLamp(pick[m], total / (chosen[m] * float(fresh))));
    return fresh << 4;
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void choose(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    leaves(group.xy, lane);
    loadLamps();
    if (lane == 0u) { gsZlo = 0x7f7fffffu; gsZhi = 0u; gsListed = 0u; gsNearN = 0u; gsFit = 0u; }
    if (lane < 8u) gsFitCount[lane] = 0u;
    if (lane < 16u) gsIn[lane] = 0u;
    GroupMemoryBarrierWithGroupSync();
    uint index = id.y * gFull.x + id.x;
    uint4 g = all(id.xy < gFull) ? world.Load4(OFF_FG + index * 16u) : 0u;
    float z = asfloat(g.x);
    bool known = z > 0.0 && z < farFade;
    if (known) { InterlockedMin(gsZlo, asuint(z)); InterlockedMax(gsZhi, asuint(z)); }
    axes(gCam);
    // Lamps the eye passes close by in this tile, then whether their bulbs show.
    float3 middle = 0.5 * (viewRay(group.xy * 8u + 3u) + viewRay(group.xy * 8u + 4u));
    if (gCount != 0u)
    {
        float broad = length(viewRay(group.xy * 8u) - middle);
        [unroll] for (uint m = 0; m < 8u; m++)
        {
            uint i = lane + 64u * m;
            if (i >= gCount || i >= MAX_LAMPS || lampR(i).y < 0.0) continue;
            float3 l = lampBy(i, middle), off = l - middle * (dot(l, middle) / dot(middle, middle));
            float deep = dot(l, gZ), wide = (inFigure(i) ? FIGURE_WIDE : 0.8) + broad * deep;
            // (Of a figure right here the skin is in the picture with the lamp beside the eye or behind it.)
            bool here = inFigure(i) && dot(l, l) < 4.0 * FIGURE_WIDE * FIGURE_WIDE;
            if (!here && (deep < 0.1 || deep > (inFigure(i) ? 150.0 : 80.0) || dot(off, off) > wide * wide)) continue;
            uint to;
            InterlockedAdd(gsNearN, 1u, to);
            if (FIX(FIX_CLOSE)) { if (to < CLOSE_BY) gsClose[to] = uint(saturate(sqrt(dot(off, off)) / max(wide, 1e-3)) * 65535.0) << 10 | i; }
            else if (to < 8u) gsNear[to] = i;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    // (After Cobalt 1.0.5.) Of more than eight those it passes closest. The ones that came first are others in each
    // frame: their light changed hands, and blinked.
    uint closeBy = min(gsNearN, CLOSE_BY);
    if (gCount != 0u && FIX(FIX_CLOSE) && lane < closeBy)
    {
        uint before = 0u;
        [loop] for (uint b = 0u; b < closeBy; b++) before += gsClose[b] < gsClose[lane] ? 1u : 0u;
        if (before < 8u) gsNear[before] = gsClose[lane] & 1023u;
    }
    // What the last frame knew of the lamps where this tile was then, there and in
    // the three tiles next to it.
    uint side_ = gTick & 1u, closest = 0u;
    int2 first_ = 0;
    bool knew = false;
    float2 deeps = 0.0;
    if (gCount != 0u && gsZhi != 0u && all(world.Load3(OFF_SEEN + (side_ ^ 1u) * 16u) == uint3(gTick - 1u, gFull)))
    {
        Camera old = camera(side_ ^ 1u);
        float3 p = middle * asfloat(gsZlo) + gCam.position - old.position;
        axes(old);
        float deep = dot(p, gZ);
        float2 was = (float2(dot(p, gX), -dot(p, gY)) / max(deep, 1e-4) * 0.5 + 0.5) * float2(gFull) / 8.0 - 0.5;
        deeps = float2(deep, dot(middle * asfloat(gsZhi) + gCam.position - old.position, gZ));
        axes(gCam);
        knew = deep > 0.05 && all(was > -1.0) && all(was < float2(gFull) / 8.0);
        first_ = int2(floor(was));
        closest = (was.x - floor(was.x) >= 0.5 ? 1u : 0u) + (was.y - floor(was.y) >= 0.5 ? 2u : 0u);
    }
    if (lane < 4u * SEEN_N)
    {
        int2 t = first_ + int2((lane / SEEN_N) & 1u, lane / (2u * SEEN_N));
        uint2 e = knew && all(t >= 0) && all(t < int2((gFull + 7u) >> 3)) ? world.Load2(seenAt(uint2(t), gFull.x, side_ ^ 1u) + (lane % SEEN_N) * 8u) : uint2(NO_LAMP, 0u);
        // (After Cobalt 1.0.5.) What a tile knew of the lamps is of the place it showed. Another place's, taken over when the
        // camera turns or something moves away, lit or darkened whole squares. ("evenFind" has left there how far off that
        // was. It knows none where too few pixels lie together: such a tile is believed for the less.)
        if (FIX(FIX_TILES) && (e.x & 1023u) != NO_LAMP)
        {
            float there = asfloat(world.Load(evenAt(uint2(t), gFull.x, side_ ^ 1u) + 8u));
            bool depthSplit = asfloat(gsZhi) > asfloat(gsZlo) * 1.15 + 0.12;
            if (depthSplit) e.y = (e.y & 0xffffff00u) | min(e.y & 255u, 4u);
            else if (!(there > 0.0)) e.y = (e.y & 0xffffff00u) | min(e.y & 255u, 6u);
            else if (there < deeps.x * 0.95 - 0.1 || there > deeps.y * 1.05 + 0.1) e = uint2(NO_LAMP, 0u);
        }
        gsPast[lane] = e;
        gsLow[e.x & 1023u] = 2047u;
    }
    GroupMemoryBarrierWithGroupSync(); // (the eight are whole from here on)
    if (gsNearN)
    {
        uint shows = 0u, nears = min(gsNearN, 8u);
        if (all(id.xy < gFull))
        {
            float3 d = viewRay(id.xy);
            // (As in "place": nothing comes through people, nor through what is wet or varnished.)
            Outer outer;
            unpackOuter(world.Load(OFF_SUN + index * 4u), outer);
            bool sharp_ = (g.w >> 31) != 0u && (mode & 4u) && float((g.w >> 24) & 127u) / 127.0 < 0.55 && !(world.Load(stuffAt(index)) & STUFF_VELVET);
            bool lets = !outer.person && !sharp_ && thinEnough(thinAt(index));
            [loop] for (uint k = 0; k < nears; k++) if (bulb(gsNear[k], d, known ? z : 0.0, known ? unpackNormal(g.y) : 0.0, index, lets)) shows |= 1u << k;
        }
        [loop] for (uint k = 0; k < nears; k++)
        {
            uint nHit = WaveActiveCountBits((shows >> k) & 1u);
            if (nHit != 0u && WaveIsFirstLane()) InterlockedAdd(gsFitCount[k], nHit);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0u)
    {
        // Allow jitter at casing borders, but require 48 pixels on depth splits
        // so thin lampshade rings/wires hanging over a lit wall never hand the whole 8x8 tile back to vanilla lighting.
        bool depthSplit = asfloat(gsZhi) > asfloat(gsZlo) * 1.15 + 0.12;
        uint minPixels = depthSplit ? 48u : 4u, fitMask = 0u, nears = min(gsNearN, 8u);
        uint4 fit = 0xffffffffu;
        [unroll] for (uint k = 0; k < 8u; k++)
        {
            if (k < nears && gsFitCount[k] >= minPixels)
            {
                fitMask |= 1u << k;
                fit[k >> 1] ^= (0xffffu ^ gsNear[k]) << ((k & 1u) * 16u);
            }
        }
        gsFit = fitMask;
        world.Store4(fitAt(group.xy, gFull.x), fit);
        uint unused_, many = countbits(fitMask);
        if (many) world.InterlockedAdd(OFF_PATH + 636u, 1u, unused_);
    }
    GroupMemoryBarrierWithGroupSync();
    // For the log: the lamp nearest to what the middle of the picture shows.
    if (all(id.xy == gFull / 2u) && known)
    {
        float3 p = viewRay(id.xy) * z, n = unpackNormal(g.y);
        float best = 1e9, lean = 0.0;
        uint sort = 0u;
        [loop] for (uint k = 0; k < min(gCount, MAX_LAMPS); k++)
        {
            float3 to = lampNear(k, p) - p;
            float a = length(to);
            if (a < best) { best = a; lean = dot(to, n) / max(a, 1e-6); sort = lampC(k).y | (lampR(k).y < 0.0 ? 256u : 0u); }
        }
        world.Store4(OFF_MIDDLE, uint4(asuint(thinAt(index)), asuint(best), asuint(lean), sort));
    }
    if (gCount != 0u && gsZhi != 0u)
    {
        // The lamps that reach the box this tile's surfaces are in.
        float3 lo = 3e38, hi = -3e38;
        [unroll] for (uint c = 0; c < 8u; c++)
        {
            float3 p = viewRay(group.xy * 8u + uint2((c & 1u) * 7u, ((c >> 1) & 1u) * 7u)) * asfloat((c & 4u) ? gsZhi : gsZlo);
            lo = min(lo, p); hi = max(hi, p);
        }
        [unroll] for (uint k = 0; k < 8u; k++)
        {
            uint i = lane + 64u * k;
            if (i >= gCount || lampR(i).y < 0.0 || fitted(i)) continue;
            float3 v = lampA(i).xyz - clamp(lampA(i).xyz, lo, hi);
            float d = max(length(v) - 0.05 - (lampC(i).y == 2u ? 0.5 * f16tof32(lampC(i).x >> 16) : 0.0), 0.0);
            if (d * d * lampA(i).w >= 1.0) continue;
            uint at;
            InterlockedAdd(gsListed, 1u, at);
            gsList[at] = i;
            gsNeed[i] = 1.0;
            InterlockedOr(gsIn[i >> 5], 1u << (i & 31u));
        }
    }
    if ((gsPast[lane].y & 255u) >= 12u) InterlockedMin(gsLow[gsPast[lane].x & 1023u], (gsPast[lane].x >> 10) & 2047u);
    GroupMemoryBarrierWithGroupSync();
    if (lane < SEEN_N)
    {
        uint2 e = gsPast[closest * SEEN_N + lane];
        uint number = e.x & 1023u, i = number != NO_LAMP ? world.Load(OFF_SLOT + number * 4u) : NO_LAMP;
        if (number == NO_LAMP || i >= gCount || !(gsIn[i >> 5] & (1u << (i & 31u)))) e = uint2(NO_LAMP, 0u);
        else
        {
            e.x = (e.x & 0x1fffffu) | min(gsLow[number], (e.x >> 10) & 2047u) << 21;
            gsNeed[i] = seenNeed(e);
        }
        world.Store2(seenAt(group.xy, gFull.x, side_) + lane * 8u, e);
    }
    GroupMemoryBarrierWithGroupSync();
    if (!known) return;
    Place o = place(id.xy, index, g, z, true);
    gSeed = hash32(index + 0x7a3d5e91u) ^ hash32(gTick >> 10u);
    gDimension = 0u;
    uint at = choiceAt(index), n = slots(), what = 0u;
    [unroll] for (uint k = 0; k < 4u; k++) if (k < n) world.Store2(at + 16u + k * 8u, 0u);
    float3 way = o.s.n, light = 0.0;
    float far = 0.0;
    if (o.keep) what = chooseWay(id.xy, index, o, clampMax * gLevel / max(gCam.exposure, 1e-20), way, far, light);
    uint turns = lampTurns(o.s);
    gBall = FIX(FIX_BALL);
    if (turns > 0u)
    {
        [loop] for (uint side = 0; side < (o.behind && !(o.both > 0.0) ? 2u : 1u); side++)
        {
            Pixel s = o.s;
            if (side == 1u) { s.n = -s.n; s.g = -s.g; gThrough = o.thin; }
            uint got = chooseLamps(s, turns, o.coat && side == 0u, o.c, side == 0u, at + 16u + side * n * 4u, o.both, n);
            if (side == 0u) what |= got;
        }
    }
    world.Store4(at, uint4(packNormal(way), f32tof16(far), pack9(light * gCam.exposure), what));
}

// How large a lamp is for its shadows: the title's own word for it ("lampKeep"), at least a centimetre.
uint shadowSize(uint i)
{
    uint g = world.Load(OFF_BEAM + i * 32u + 24u), whole = world.Load(OFF_LAMP + i * LAMP_SIZE + 64u);
    float2 size = float2(f16tof32(g & 65535u), f16tof32(g >> 16)), all_ = float2(f16tof32(whole & 65535u), f16tof32(whole >> 16));
    // (None given: the other one. A tube without its length would lose its ends.)
    size = max(select(and(isfinite(size), size > 0.0), size, all_), 0.01);
    return f32tof16(size.x) | f32tof16(size.y) << 16;
}
// Somewhere on a lamp, without all the others at hand. "own": how much of the way there, before
// its end, is the lamp's own housing, that a ray is not to ask for.
#define TUBE_WIDE min(0.15, LAMP_GAP) // from the middle of a tube to the edge of its fitting
float3 onThisLamp(uint i, float3 p, float2 u, out float own)
{
    own = LAMP_GAP;
    uint a = OFF_LAMP + i * LAMP_SIZE;
    float3 c = asfloat(world.Load3(a)) + asfloat(world.Load3(80)) - gCam.position, axis = asfloat(world.Load3(a + 32));
    uint type = world.Load(a + 28), g = shadowSize(i);
    if (type == 3u)
    {
        float3 side = asfloat(world.Load3(a + 80)), up = cross(axis, side);
        float hw = f16tof32(g & 65535u), hh = f16tof32(g >> 16);
        float3 hit = c + side * ((2.0 * u.x - 1.0) * hw) + up * ((2.0 * u.y - 1.0) * hh);
        float3 to = p - c;
        float3 near_ = c + side * clamp(dot(to, side), -hw, hw) + up * clamp(dot(to, up), -hh, hh);
        own = LAMP_GAP + length(hit - near_);
        return hit;
    }
    if (type == 2u)
    {
        // Each stretch of a tube by what it gives this place, which is as much for the same step of the
        // sine of the angle from the tube's nearest point. Evenly along it, the wall beside the end of a
        // tube was asked for the far end most of the time, that gives it next to nothing: whatever stood
        // on that way, the shelf or the fitting, laid its shade where the light is brightest.
        float3 to = c - p;
        float half_ = 0.5 * f16tof32(g >> 16), dd = dot(to, to), mid = dot(to, axis), first = mid - half_, last = mid + half_;
        float off2 = max(dd - mid * mid, 1e-4 * dd + 1e-6);
        float s = lerp(first * rsqrt(first * first + off2), last * rsqrt(last * last + off2), u.x);
        float x = clamp(s * sqrt(off2 / max(1.0 - s * s, 1e-6)), first, last), way = sqrt(off2 + x * x), past = max(max(first, -last), 0.0);
        // Its fitting goes all along it, not only around the spot looked at. (From beyond one of its
        // ends: as far as the tube goes, and as much again as that is wide.)
        own = max(LAMP_GAP, min(TUBE_WIDE * way * rsqrt(off2), way * (1.0 - past / max(abs(x), 1e-4)) + TUBE_WIDE));
        c += axis * (x - mid);
    }
    float3 v = c - p;
    float d = length(v);
    float3 t, k; frame(v / max(d, 1e-4), t, k);
    float r = min(max(f16tof32(g), LAMP_LEAST), 0.4 * d) * sqrt(type == 2u ? frac(u.x * 97.0) : u.x), phi = 6.28318530718 * u.y;
    return c + t * (r * cos(phi)) + k * (r * sin(phi));
}
// What is drawn close by on the way to a lamp. The title takes small things out of the
// rays' scene a few steps off: a cup on a table still stands in the picture, and its
// shade was gone. (The first hand's breadths only: the rays do the rest.)
// Only of what that scene has not ("absent"): the picture tells how far a thing is, not
// how thick, and beside the shade that rays find of a cup there lay a second, wider one,
// that went with the eye.
// People too: under their hair that scene has a bare head. There a hand's breadth is
// looked at, strands are thin, and whatever is drawn of somebody counts (as for the sun).
#define DRAWN_LONG 0.3
bool drawnInWay(float3 p, float3 n, float z, float3 d, float far, float turn, bool person)
{
    float pixel = 2.0 * z * length(gCam.y) / float(gFull.y), off = 0.003 + 0.0008 * z, thick = person ? 0.05 + 0.005 * z : 0.12 + 0.01 * z;
    float to = min(person ? 0.12 : DRAWN_LONG, far), from = max(0.004, 1.5 * pixel);
    if (z > 40.0 || from >= to) return false;
    float3 start = p + n * off;
    [loop] for (uint i = 0; i < 10u; i++)
    {
        float t = from * pow(to / from, (float(i) + turn) / 10.0);
        float3 q = start + d * t;
        float deep = dot(q, gZ);
        if (!(deep > 0.05)) return false;
        float2 at = (float2(dot(q, gX), -dot(q, gY)) / deep * 0.5 + 0.5) * float2(gFull);
        if (any(at < 0.0) || any(at >= float2(gFull))) return false;
        uint2 c = uint2(at);
        float there = asfloat(world.Load(OFF_FG + (c.y * gFull.x + c.x) * 16u));
        uint v = world.Load(OFF_SUN + (c.y * gFull.x + c.x) * 4u);
        if (there > 0.0 && there < deep - off - 0.02 * t && there > deep - thick && (absent(v) || (person && (v >> 29) == 7u))) return true;
    }
    return false;
}
#define ROUND_FACE 0.12 // how large such a face is thought to be
// Whether a lamp's ball stands on the horizon of the surface at p: its middle above, a part of it below. "middle": where
// that is, of a tube the nearest of its length ("lampLight").
bool ballOver(uint i, float3 p, float3 n, out float3 middle)
{
    uint a = OFF_LAMP + i * LAMP_SIZE, type = world.Load(a + 28);
    float3 v = asfloat(world.Load3(a)) + asfloat(world.Load3(80)) - gCam.position - p;
    if (type == 2u)
    {
        float3 axis = asfloat(world.Load3(a + 32));
        float half_ = 0.5 * f16tof32(world.Load(a + 64) >> 16);
        v += axis * clamp(dot(-v, axis), -half_, half_);
    }
    middle = p + v;
    float d2 = dot(v, v), c = dot(n, v), r2 = asfloat(world.Load(a + 44));
    // ((c / d)^2 below the share of the sky it covers: of a spot with its size added, as "lampLight" has it.)
    return type != 3u && c > 0.0 && c * c * (type == 1u ? d2 + r2 : d2) < r2 * d2;
}
// (After Cobalt 1.0.5.) What a person wears is in flat faces for the rays. Where the cloth turns away from a lamp, the faces
// next to a pixel stand in the lamp's way one by one, each wholly or not at all: the edge of the light on a round shoulder is
// drawn in corners. The title's own lamps go by the smooth normal there, and their shadows leave out what lies this near. So
// do these: a lamp that comes in flat counts where the smooth normal faces it, and on the first stretch of its way only what
// is nobody's stands in it. A lamp from further up is met as before: the hand on a chest.
#define OWN_NEAR 0.15 // the stretch for the flattest lamps
#define OWN_FLAT 0.2  // the sine of how high a lamp stands over the cloth: up to here all of the stretch,
#define OWN_UP 0.5    // from here on none of it
// What stands first in a way through the scene of all that is near: how far (below 0: nothing), the family of its
// material, and whether the way meets it from behind.
float firstNear(float3 o, float3 d, float tmin, float tmax, uint flags, out uint family, out bool back)
{
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<RAY_FLAG_NONE> q;
    q.TraceRayInline(scene1, flags, 218u, r);
    WALK(q, 48u)
    family = 0u; back = false;
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return -1.0;
    family = recordWord(((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u, 0) & 7u;
    back = !q.CommittedTriangleFrontFace();
    return q.CommittedRayT();
}
// Whether that stretch is free of all but people. Their faces lie one behind the other, a sleeve before a chest, and a thing
// may stand behind them: the way goes on behind each face of theirs, a few times at most. (A thing met from behind is the
// inside of a shell, as in "clear1".)
bool clearButOwn(float3 o, float3 d, float tmin, float tmax)
{
    uint flags = RAY_FLAG_NONE;
    [loop] for (uint turn = 0u; turn < 6u; turn++)
    {
        uint family; bool back;
        float t = firstNear(o, d, tmin, tmax, flags, family, back);
        if (t < 0.0) return true;
        if (family == 1u)
        {
            tmin = t + 0.002;
            if (tmin >= tmax) return true;
        }
        else if (back && family == 0u && flags == RAY_FLAG_NONE) flags = RAY_FLAG_CULL_BACK_FACING_TRIANGLES;
        else return false;
    }
    return true;
}
groupshared uint gsLookAny;
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void look(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    bool valid = all(id.xy < gFull);
    uint index = id.y * gFull.x + id.x;
    float z = 0.0;
    if (valid) z = asfloat(world.Load(OFF_FG + index * 16u));
    uint at = choiceAt(index), n = slots(), todo = 0u;
    uint4 c = 0u;
    uint a[8] = { 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u };
    if (z > 0.0 && z < farFade)
    {
        c = world.Load4(at);
        todo = (c.w & CHOICE_LOOK) ? 1u : 0u;
        [unroll] for (uint k = 0; k < 4u; k++)
        {
            if (k >= n) continue;
            uint2 v = world.Load2(at + 16u + k * 8u);
            a[2u * k] = v.x; a[2u * k + 1u] = v.y;
        }
        [unroll] for (uint m = 0; m < 8u; m++) if (a[m] >> 10) todo |= 2u << m;
    }
    if (lane == 0u) gsLookAny = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (WaveActiveAnyTrue(todo != 0u) && WaveIsFirstLane()) InterlockedOr(gsLookAny, 1u);
    GroupMemoryBarrierWithGroupSync();
    if (gsLookAny == 0u) return;
    leaves(group.xy, lane);
    GroupMemoryBarrierWithGroupSync();
    if (todo == 0u) return;
    uint4 g = world.Load4(OFF_FG + index * 16u);
    float3 p = viewRay(id.xy) * z, back = -normalize(p), facing_ = plane(int2(id.xy), p, z, unpackNormal(g.y));
    Outer outer;
    unpackOuter(world.Load(OFF_SUN + index * 4u), outer);
    float3 from = startOf(outer, p, facing_, back, z);
    bool leaf = false, person = outer.person;
    gFirst = outer.found && !person ? 0.0 : 0.004;
    [unroll] for (uint l = 0; l < 9u; l++) leaf = leaf || gsLeaf[l];
    // As in "place": what lets light through is asked for its lamps behind too.
    bool coat = (g.w >> 31) != 0u && (mode & 4u) && !person;
    leaf = leaf && !person && !coat && ownLeaf(g);
    bool two = leaf || (!person && !(coat && float((g.w >> 24) & 127u) / 127.0 < 0.55 && !(world.Load(stuffAt(index)) & STUFF_VELVET)) && thinEnough(thinAt(index)));
    float2 inTile = (float2(id.xy & 7u) + 0.5) / 8.0 - 0.5;
    int2 step_ = int2(inTile.x < 0.0 ? -1 : 1, inTile.y < 0.0 ? -1 : 1);
    inTile = abs(inTile);
    float green = person ? 0.0 : lerp(lerp(gsLeaf[4], gsLeaf[uint(4 + step_.x)], inTile.x),
        lerp(gsLeaf[uint(4 + 3 * step_.y)], gsLeaf[uint(4 + 3 * step_.y + step_.x)], inTile.x), inTile.y);
    float hedged = max(0.004, HEDGE * (ownLeaf(g) ? green : 0.0));
    uint open = 0u, rays = 0u;
    axes(gCam);
    float turn = evenly(id.xy, gTick, uint2(0x51ed270bu, 0x2127599bu)).x;
    [loop] while (todo)
    {
        uint k = firstbitlow(todo);
        todo &= todo - 1u;
        float3 o = from, d, gn = facing_;
        float far, far1 = -1.0;
        bool round_ = false;
        if (k == 0u)
        {
            float length_ = f16tof32(c.y & 65535u);
            bool sky = length_ > 5000.0;
            float3 way = unpackNormal(c.x), to = sky ? way * reach : p + way * length_ - o;
            float span = max(length(to), 1e-4);
            d = to / span; far = sky ? reach : max(0.98 * span - 0.03, 0.002);
            gSkip = 0.004;
        }
        else
        {
            uint slot = k - 1u;
            bool behind = two && slot >= n;
            float own;
            float3 on = onThisLamp(a[slot] & 1023u, p, spotFor(index, slot), own);
            if (builtIn(a[slot] & 1023u, p, spotFor(index, slot + 8u).x)) { open |= 1u << k; continue; }
            // (Never past the lamp: seen from some way off, a blind right before one was not lit by it.)
            if (behind) { gn = -facing_; o = p + gn * min(0.02 + 0.0014 * z, 0.8 * max(dot(on - p, gn), 0.0)); }
            float3 to = on - o;
            float span = max(length(to), 1e-4);
            // (A tube's fitting goes all along it, farther than the title's rays leave out: "onThisLamp".)
            uint which = a[slot] & 1023u;
            float ends = !FIX(FIX_NEAR) ? own : world.Load(OFF_LAMP + which * LAMP_SIZE + 28u) == 2u ? max(own, lampGapOf(which)) : lampGapOf(which);
            d = to / span; far = max(span - ends, 0.01); far1 = lampGap1(span, own);
            gSkip = hedged;
            // Round things are made of flat faces, and shaded as if they were round. One
            // that is just turned away from the lamp would be black among lit ones: from
            // a little above it, the ray tells whether something is in the way.
            float lean = dot(d, gn);
            round_ = !behind && lean <= 0.0 && lean > -0.3 && dot(d, unpackNormal(g.y)) > 0.0;
            if (round_) o += gn * (0.003 - ROUND_FACE * lean);
            // What of the lamp's ball lies below the surface's own horizon is left out of its light already ("roundFaces"). A
            // ray to there would start into the surface and tell nothing: the ball's middle is asked in its place.
            float3 middle;
            if (FIX(FIX_BALL) && !behind && !round_ && lean <= 0.0 && ballOver(which, p, gn, middle))
            {
                to = middle - o;
                span = max(length(to), 1e-4);
                d = to / span; far = max(span - ends, 0.01); far1 = lampGap1(span, own);
            }
        }
        rays++;
        // How much of a lamp that comes in flat over what a person wears this is, 0 to 1 ("OWN_NEAR").
        float high = dot(d, unpackNormal(g.y)), flat_ = FIX(FIX_CLOTH) && k != 0u && person && z < 14.0 ? 1.0 - smoothstep(OWN_FLAT, OWN_UP, high) : 0.0;
        if (flat_ > 0.0)
        {
            if (!(high > 0.0)) continue;
            // The way in two parts: the near one, where people's own faces do not count, and what is left of it. Buildings and
            // the ground are asked once for both.
            float far2 = far1 > 0.0 ? min(far, far1) : far, near_ = min(OWN_NEAR * flat_, far2), skip = min(gSkip, 0.5 * far2);
            gInTheWay = LAMPS_NEAR; gToLamp = true;
            bool goes = clear1(0u, o, d, far);
            if (goes && SECOND && near_ > skip) goes = clearButOwn(o, d, skip, near_);
            gSkip = max(skip - near_, 0.0);
            if (goes && SECOND && far2 > near_) goes = clear1(1u, o + d * near_, d, far2 - near_);
            gInTheWay = FOR_LIGHT; gToLamp = false;
            if (goes) open |= 1u << k;
            continue;
        }
        // Stop the screen-space march at the same fixture gap as scene1.
        if ((round_ || dot(d, gn) > 0.0) && (k == 0u ? clear(o, d, far) : clearToLamp(o, d, far, far1)
            && (two || !drawnInWay(p, facing_, z, d, (far1 > 0.0 ? min(far, far1) : far), turn, person)))) open |= 1u << k;
    }
    world.Store(at + 12u, c.w | open << CHOICE_OPEN);
    uint sum = WaveActiveSum(rays), unused;
    if (WaveIsFirstLane()) world.InterlockedAdd(OFF_CNT + 8u, sum, unused);
}
// What the lamps chosen give, those that are seen.
// Where this pixel's light comes from: each part by how much it would bring to
// what faces it. That of the lamps by itself ("raised"), and asked of a pixel in
// four only ("gTells"), those too that lean away from the lamp.
#define LAMP_FACES 0.05
static float3 gFrom, gLampsFrom;
static bool gTells;
void cameFrom(float3 way, float3 n, float3 light) { gFrom += way * (lum(light) / max(dot(way, n), 0.15)); }
groupshared float3 gsCameFrom[16], gsLampsFrom[16];
groupshared uint gsTally[MAX_LAMPS], gsNew[4]; // rays to each lamp, those that got there above
void lampGives(uint i, float much, Pixel s, float3 r, bool two, Pixel c, float3 rc, inout float3 light, inout float3 gleam, inout float3 over)
{
    if (lampBarred(i)) return;
    float3 l; float away, cosine;
    // (A tube's highlight has a place of its own on it: how much its nearest one is faced is not in that.)
    bool tube = lampC(i).y == 2u;
    float3 e = lampLight(i, s.p, s.n, tube ? 1.0 : gTells ? LAMP_FACES : 0.0, l, away, cosine) * much;
    if (!any(e != 0.0) || !all(isfinite(e))) return;
    float by = tube ? 1.0 : gGleamBy; // (a tube's light has no cosine in it here)
    float3 soft, sharp = inside(i, s, r, l, soft);
    if (gTells)
    {
        float faces = tube ? 1.0 : max(cosine, LAMP_FACES);
        gLampsFrom += l * (lum(e * soft) * INV_PI / faces);
        if (!tube)
        {
            if (!(cosine > 0.0)) return;
            e *= cosine / faces;
        }
    }
    float3 fell = e * soft * (INV_PI * spread(s, saturate(dot(s.n, l)), saturate(dot(normalize(l + s.back), s.back))));
    if (gFarSide) fell *= leafSends(i);
    if (gThrough > 0.0) fell = lerp(e * soft * (INV_PI * straightOn(i, gThrough, dot(l, s.back))), fell, gLeaf);
    light += tube ? fell * cosine : fell;
    gleam += e * by * sharp * shine(i, s, r);
    if (two)
    {
        float3 unused, clearly = inside(i, c, rc, l, unused);
        over += e * by * clearly * ((tube ? 1.0 : saturate(dot(c.n, l)) / max(saturate(dot(s.n, l)), 0.05)) * shine(i, c, rc));
    }
}
// "front": by what is known of them too (OFF_SEEN).
void lampsLit(Pixel s, uint open, uint at, uint count, bool two, Pixel c, bool front, inout float3 light, inout float3 gleam, inout float3 over)
{
    float3 r = 2.0 * s.nv * s.n - s.back, rc = 2.0 * c.nv * c.n - c.back;
    gClose = 1e-4;
    if (front)
    {
        [loop] for (uint k = 0; k < SEEN_N; k++)
        {
            uint i = gsRecAt[k];
            float sure = i < gCount ? seenSure(gsRec[k]) : 0.0;
            if (sure > 0.0 && !(lampClip(i) & (s.person ? 512u : 1024u))) lampGives(i, sure, s, r, two, c, rc, light, gleam, over);
        }
    }
    [loop] for (uint t = 0; t < count; t++)
    {
        uint v = world.Load(at + t * 4u);
        if (!(v >> 10)) continue;
        uint i = v & 1023u;
        bool seen = ((open >> t) & 1u) != 0u;
        float much = seen ? 1.0 : 0.0;
        if (front)
        {
            InterlockedAdd(gsTally[i], seen ? 65537u : 1u);
            uint k = recordOf(i);
            if (k < SEEN_N) much -= seenSure(gsRec[k]);
        }
        if (much != 0.0) lampGives(i, much * lampWeight(v), s, r, two, c, rc, light, gleam, over);
    }
    light = max(light, 0.0); gleam = max(gleam, 0.0); over = max(over, 0.0);
}
// What this frame's rays say of the lamps, for the next one: every record by a
// pixel of its own.
void seenTell(uint k)
{
    uint2 e = gsRec[k];
    uint i = gsRecAt[k];
    if (i >= gCount) { gsRec[k] = uint2(NO_LAMP, 0u); return; }
    uint tally = gsTally[i];
    float rays = float(tally & 65535u), got = float(tally >> 16), mean = seenMean(e), many = float(e.y & 255u), could = f16tof32(e.y >> 16);
    could = lerp(could, rays / seenNeed(e), 0.2);
    // Something came between, or went away.
    if (rays >= 3.0 && abs(got / rays - mean) > 0.4) many = min(many, 6.0);
    if (rays > 0.0) mean = (mean * many + got) / (many + rays);
    many = min(many + rays, 160.0);
    gsRec[k] = uint2((e.x & 1023u) | uint(saturate(mean) * 2047.0 + 0.5) << 10, uint(many) | f32tof16(could) << 16);
}
float seenWorth(uint k) { return (gsRec[k].x & 1023u) == NO_LAMP ? -1.0 : f16tof32(gsRec[k].y >> 16); }
// Then each lamp without one takes the least of four.
void seenKeep(uint k, uint at)
{
    uint2 e = gsRec[k];
    uint new_ = gsNew[k & 3u];
    if (new_ != 0u)
    {
        uint i = new_ & 1023u, tally = gsTally[i], to = k & 3u;
        float rays = float(tally & 65535u), least = seenWorth(to);
        [unroll] for (uint n = 1u; n < 4u; n++) { float worth = seenWorth((k & 3u) + 4u * n); if (worth < least) { least = worth; to = (k & 3u) + 4u * n; } }
        if (to == k && rays * 0.7 > least)
            e = uint2((world.Load(OFF_LAMP + i * LAMP_SIZE + 72u) & 1023u) | uint(float(tally >> 16) / rays * 2047.0 + 0.5) << 10, min(uint(rays), 160u) | f32tof16(rays) << 16);
    }
    world.Store2(at + k * 8u, e);
}
// ---------------------------------------------------- the light of whole tiles
// What bounces is found by few rays: from one frame to the next all of a tile of
// 8 x 8 pixels is a little too bright or too dark, and Ray Reconstruction, that
// takes away what differs from pixel to pixel, lets such squares through. How much
// falls on a tile is known better from the last frames: the pixels keep what makes
// them different from one another, and all together give that much.
#define EVEN_LONG 14.0
#define STRAY_LONG 8.0
// Where "mix" leaves that for both: 8 bytes, one pixel right beside the other. ("mix" is done with what this pixel has there,
// and whoever reads it later looks for people alone, for whom "skin" writes it anew. In the place of the choices, 32 bytes
// apart and more, four times as much had to be fetched.)
uint evenPart(uint index) { return heldAt(index, gTick & 1u); }
bool evenFlat(float3 p, float3 at, float3 facing_) { return abs(dot(p - at, facing_)) < 0.01 + 0.004 * length(at); }
bool evenLike(float3 p, float3 n, float3 at, float3 facing_) { return dot(n, facing_) > 0.94 && evenFlat(p, at, facing_); }
groupshared float4 gsFound[64]; // what the rays of this frame found; how many
groupshared float4 gsGiven[64]; // what the pixels give; the square of the first
groupshared float3 gsAt, gsFacing;
groupshared float gsDeep;
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void evenFind(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS || REFERENCE) return;
    uint2 mid = min(group.xy * 8u + 3u, gFull - 1u);
    uint side = gTick & 1u, i;
    if (lane == 0u)
    {
        uint2 g = world.Load2(OFF_FG + (mid.y * gFull.x + mid.x) * 16u);
        float z = asfloat(g.x);
        gsDeep = z > 0.0 && z < farFade ? z : 0.0; gsAt = 0.0; gsFacing = 0.0;
        if (gsDeep > 0.0) { gsAt = viewRay(mid) * z; gsFacing = plane(int2(mid), gsAt, z, unpackNormal(g.y)); }
    }
    gsFound[lane] = 0.0; gsGiven[lane] = 0.0;
    GroupMemoryBarrierWithGroupSync();
    if (gsDeep > 0.0 && all(id.xy < gFull))
    {
        uint index = id.y * gFull.x + id.x, own = world.Load(OFF_HINTED + index * 4u), given = world.Load(evenPart(index));
        float z = asfloat(world.Load(OFF_FG + index * 16u));
        if (own && given && z > 0.0 && z < farFade && evenFlat(viewRay(id.xy) * z, gsAt, gsFacing))
        {
            float3 x = unpack9(own);
            gsFound[lane] = float4(x, 1.0); gsGiven[lane] = float4(unpack9(given), lum(x) * lum(x));
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane < 8u) [unroll] for (i = 1u; i < 8u; i++) { gsFound[lane] += gsFound[lane + 8u * i]; gsGiven[lane] += gsGiven[lane + 8u * i]; }
    GroupMemoryBarrierWithGroupSync();
    if (lane != 0u) return;
    float4 found = gsFound[0], given_ = gsGiven[0];
    [unroll] for (i = 1u; i < 8u; i++) { found += gsFound[i]; given_ += gsGiven[i]; }
    uint to = evenAt(group.xy, gFull.x, side), by_ = evenAt(group.xy, gFull.x, 2u);
    float n = found.w;
    // The same place in the last frame.
    Camera old = camera(side ^ 1u);
    axes(old);
    float3 moved = gCam.position - old.position, p = gsAt + moved, before = 0.0;
    float deep = dot(p, gZ), all_ = 0.0, frames = 0.0, strays = 0.0;
    uint young = 0u;
    float2 was = (float2(dot(p, gX), -dot(p, gY)) / max(deep, 1e-4) * 0.5 + 0.5) * float2(gFull) / 8.0 - 0.5, f = frac(was);
    int2 first = int2(floor(was)), same = int2(floor(was + 0.5));
    if (n < (HALF_OF_THEM ? 12.0 : 24.0) || !all(isfinite(found)) || !all(isfinite(given_)))
    {
        // Leaves, people, the sky: only for how long it has been in the picture.
        uint age = gsDeep > 0.0 ? 1u : 14u;
        if (gsDeep > 0.0 && deep > 0.05 && all(same >= 0) && all(same < int2((gFull + 7u) >> 3))) age = min((world.Load(evenStray(uint2(same), gFull.x, side ^ 1u)) >> 16) + 1u, 14u);
        world.Store4(to, 0u); world.Store2(by_, 0u); world.Store(evenStray(group.xy, gFull.x, side), age << 16);
        return;
    }
    float3 now = found.rgb / n, have = given_.rgb / n;
    float l = lum(now), chance = sqrt(max(given_.w / n - l * l, 0.0) / n);
    if (deep > 0.05)
        [unroll] for (i = 0u; i < 4u; i++)
        {
            int2 q = first + int2(i & 1u, i >> 1);
            if (any(q < 0) || any(q >= int2((gFull + 7u) >> 3))) continue;
            uint4 v = world.Load4(evenAt(uint2(q), gFull.x, side ^ 1u));
            float many = f16tof32(v.y >> 16), z = asfloat(v.z);
            // For how long it has been in the picture: new is what lay behind something nearer in all four. Not what
            // is another face each time (an edge), nor where the light changed: those would be new for good.
            if (!(z > 0.0) || z > 0.8 * deep) young = max(young, world.Load(evenStray(uint2(q), gFull.x, side ^ 1u)) >> 16);
            if (!(many > 0.0) || !(z > 0.0)) continue;
            float2 ndc = (float2(min(uint2(q) * 8u + 3u, gFull - 1u)) + 0.5) / float2(gFull) * 2.0 - 1.0;
            float3 there = (old.z + old.x * ndc.x - old.y * ndc.y) * z - moved;
            if (!evenLike(gsAt, gsFacing, there, unpackNormal(v.w))) continue;
            float w = ((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y) + 1e-3;
            before += float3(f16tof32(v.x & 65535u), f16tof32(v.x >> 16), f16tof32(v.y & 65535u)) * w; frames += many * w; all_ += w;
            strays += f16tof32(world.Load(evenStray(uint2(q), gFull.x, side ^ 1u)) & 65535u) * w;
        }
    if (all_ > 0.0)
    {
        float as_ = gCam.exposure / (all_ * max(old.exposure, 1e-20));
        before *= as_; strays *= as_; frames /= all_;
        // More than chance makes: the light changed. A light that few rays find is not
        // in most frames, and those 64 pixels alike look sure of it: by how much this
        // tile strays from one frame to the next has to be remembered. A real change
        // adds no more to that than what was allowed, and is still followed at once.
        float off = abs(lum(before) - l), free = 3.0 * max(chance, strays) + 0.08 * l;
        if (off > free) frames = min(frames, 2.0);
        strays = lerp(strays, min(off, free), 1.0 / STRAY_LONG);
        now = lerp(before, now, 1.0 / (frames + 1.0));
        frames = min(frames + 1.0, EVEN_LONG);
    }
    else frames = 1.0;
    uint aged = min(young + 1u, 14u);
    uint3 h = f32tof16(min(now, 65000.0));
    world.Store4(to, uint4(h.x | h.y << 16, h.z | f32tof16(frames) << 16, asuint(gsDeep), packNormal(gsFacing)));
    world.Store(evenStray(group.xy, gFull.x, side), f32tof16(min(strays, 60000.0)) | aged << 16);
    // By how much the pixels have to change to give that.
    float3 least = 0.02 * (lum(now) + lum(have)) + 1e-9, by = clamp((now + least) / (have + least), 0.4, 2.5);
    h = f32tof16(lerp(1.0, by, saturate((frames - 1.0) / 4.0)));
    world.Store2(by_, uint2(h.x | h.y << 16, h.z | (frames > 1.0 ? 0x3c000000u : 0u)));
}
// From one tile to the next without a step.
groupshared float4 gsBy[9]; // by how much; whether it is known
groupshared float3 gsTile[9]; // where it is, seen from here
groupshared float3 gsTurned[9];
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void even(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS || REFERENCE) return;
    if (lane < 9u)
    {
        int2 q = int2(group.xy) + int2(lane % 3u, lane / 3u) - 1;
        gsBy[lane] = 0.0; gsTile[lane] = 0.0; gsTurned[lane] = 0.0;
        if (all(q >= 0) && all(q < int2((gFull + 7u) >> 3)))
        {
            uint2 by = world.Load2(evenAt(uint2(q), gFull.x, 2u));
            if (by.y >> 16)
            {
                uint2 v = world.Load2(evenAt(uint2(q), gFull.x, gTick & 1u) + 8u);
                gsBy[lane] = float4(f16tof32(by.x & 65535u), f16tof32(by.x >> 16), f16tof32(by.y & 65535u), 1.0);
                gsTile[lane] = viewRay(min(uint2(q) * 8u + 3u, gFull - 1u)) * asfloat(v.x); gsTurned[lane] = unpackNormal(v.y);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (any(id.xy >= gFull) || gsBy[4].w == 0.0) return;
    uint index = id.y * gFull.x + id.x;
    uint2 given = world.Load2(evenPart(index));
    if (!given.x || !evenFlat(viewRay(id.xy) * depthAt(int2(id.xy)), gsTile[4], gsTurned[4])) return;
    float3 part = unpack9(given.x) * asfloat(given.y);
    float2 at = (float2(id.xy & 7u) - 3.0) / 8.0;
    int2 step_ = int2(at.x < 0.0 ? -1 : 1, at.y < 0.0 ? -1 : 1);
    at = abs(at);
    float3 by = 0.0; float all_ = 0.0;
    [unroll] for (uint j = 0; j < 4u; j++)
    {
        uint t = uint(4 + ((j & 1u) ? step_.x : 0) + ((j >> 1) ? 3 * step_.y : 0));
        if (gsBy[t].w == 0.0 || (t != 4u && !evenLike(gsTile[t], gsTurned[t], gsTile[4], gsTurned[4]))) continue;
        float w = ((j & 1u) ? at.x : 1.0 - at.x) * ((j >> 1) ? at.y : 1.0 - at.y);
        by += gsBy[t].rgb * w; all_ += w;
    }
    float4 light = unpackHalf4(world.Load2(OFF_LIGHT + index * 8u));
    if (light.w > 0.5 || !(all_ > 0.0)) return;
    light.rgb = max(light.rgb + part * (by / all_ - 1.0), 0.0);
    if (all(isfinite(light.rgb))) world.Store2(OFF_LIGHT + index * 8u, packHalf4(light.rgb, light.w));
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void mix(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    if (lane < 4u) gsSum[lane] = 0u;
    leaves(group.xy, lane);
    loadLamps();
    gFrom = 0.0; gLampsFrom = 0.0; gTells = ((id.x + 2u * id.y + gTick) & 3u) == 0u;
    gBall = FIX(FIX_BALL);
    if (lane == 0u) { gsMirrored = 0u; gsPeople = 0u; }
    if (lane < 4u) gsNew[lane] = 0u;
    if (lane < SEEN_N)
    {
        gsRec[lane] = world.Load2(seenAt(group.xy, gFull.x, gTick & 1u) + lane * 8u);
        uint number = gsRec[lane].x & 1023u;
        gsRecAt[lane] = number != NO_LAMP ? min(world.Load(OFF_SLOT + number * 4u), 0xffffu) : 0xffffu;
    }
    [unroll] for (uint blank = 0; blank < 8u; blank++) gsTally[lane + 64u * blank] = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (all(group.xy == 0u) && lane == 0u) world.Store3(OFF_SEEN + 16u * (gTick & 1u), uint3(gTick, gFull));
    uint index = id.y * gFull.x + id.x, side = gTick & 1u;
    uint4 g = all(id.xy < gFull) ? world.Load4(OFF_FG + index * 16u) : 0u;
    float z = asfloat(g.x), away = 0.0;
    bool known = z > 0.0 && z < farFade;
    Place o = (Place)0;
    float3 lit = 0, gleam = 0, lampLit = 0, lampSpots = 0, lampBack = 0, coatSpots = 0, open = 0;
    uint bounced = 0u;
    bool lacks = false;
    float shade_ = 1.0, wide = 1.0, top = clampMax * gLevel / max(gCam.exposure, 1e-20);
    if (known)
    {
        o = place(id.xy, index, g, z, true);
        Pixel s = o.s;
        gSeed = hash32(index + 0x35b1c0e7u) ^ hash32(gTick >> 10u);
        gDimension = 0u;
        float4 mirror = unpackHalf4(world.Load2(OFF_GLOW + index * 8u));
        away = mirror.w;
        uint at = choiceAt(index), n = slots();
        uint4 c = world.Load4(at);
        uint seen = c.w >> CHOICE_OPEN;
        if (o.keep)
        {
            // (Without any way too: "settle" had no room for its rays, and has put there about what comes.)
            if (!(c.w & CHOICE_WAY) || ((c.w & CHOICE_LOOK) && !(seen & 1u)))
            {
                // What came between since makes its own way worth nothing: from the
                // next frame on it looks anew. For now the one just found does.
                if (c.w & CHOICE_LOST) world.Store(pathAt(index, side) + 12u, 0u);
                lit = unpackHalf4(world.Load2(heldAt(index, side))).rgb / gCam.exposure;
                gleam = mirror.rgb / gCam.exposure;
                cameFrom(s.n, s.n, lit);
            }
            else if (c.w & CHOICE_WAY)
            {
                float lobe;
                float2 part = counts(s, unpackNormal(c.x), o.one, lobe);
                float3 had = unpack9(c.z) / gCam.exposure;
                lit = bounded(had * part.x, 2.0 * top);
                cameFrom(unpackNormal(c.x), s.n, lit);
                gleam = bounded(had * part.y, 4.0 * top);
                // How far away it is goes with it: what "settle" kept is of the ray it sent itself.
                if (o.one && !o.coatRay) away = f16tof32(c.y & 65535u);
            }
        }
        else
        {
            lit = unpackHalf4(world.Load2(looseAt(index))).rgb / gCam.exposure;
            cameFrom(s.n, s.n, lit);
        }
        if (!o.keep || !o.one) gleam = mirror.rgb / gCam.exposure;
        // "even": all but people and leaves, whose light is not that of a surface.
        if (!s.person && !o.leaf && all(isfinite(lit))) bounced = max(pack9(lit * gCam.exposure), 1u);
        if (USE_HINTS)
        {
            // Of this place or the next, each pixel by itself, as in "settle".
            uint here = hintNear(s.p, unpackNormal(g.y), length(s.p), hash32(index ^ gTick * 0x9e3779b9u));
            float3 back;
            if (here != NO_HINT && cutKnown(here, back))
            {
                lit += back; cameFrom(s.n, s.n, back);
                // One ray does for both where a surface is rough: what was cut of it
                // is missing in what it mirrors too, dull neon on a wet road at night.
                if (GLOSS_BACK && o.keep && o.one) gleam += back * whole(s.rough, s.nv);
            }
        }
        shade_ = opened(int2(id.xy), s.n, wide, open);
        // What narrows a place the rays find by themselves, of all that their scene has: the
        // title's measure, taken from the picture, darkens it a second time. It counts for
        // what they do not meet: folds and hair, blades of grass, small things.
        lacks = s.person || (z < 40.0 && absent(world.Load(OFF_SUN + index * 4u)));
        shade_ = pow(max(shade_, 0.02), lerp(lacks ? max(float(shades & 1023u), 55.0) : float(shades & 1023u), float((shades >> 10) & 1023u), s.green) / 100.0);
        if (lampTurns(s) > 0u)
        {
            float3 ahead = 0.0;
            [loop] for (uint k = 0; k < (o.behind ? 2u : 1u); k++)
            {
                float3 lights = 0, spots = 0;
                if (k == 1u) { s.n = -s.n; gFarSide = true; gThrough = o.green < 1.0 ? o.thin : 0.0; gLeaf = o.green; }
                lampsLit(s, seen >> (1u + k * n), at + 16u + k * n * 4u, o.behind ? n : min(2u * n, 4u), o.coat && k == 0u, o.c, k == 0u, lights, spots, coatSpots);
                if (k == 0u) { lampLit = bounded(lights, 8.0 * top); lampSpots = bounded(spots, 32.0 * top); }
                else lampBack = bounded(lights, 8.0 * top);
                if (k == 0u) ahead = gLampsFrom;
            }
            gLampsFrom = ahead; // what comes from behind lights the other side
        }
        if (o.s.person)
        {
            InterlockedAdd(gsMirrored, uint(min(lum(gleam) * gCam.exposure / gLevel, 1000.0) * 256.0));
            InterlockedAdd(gsPeople, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    // One pixel of four a frame tells where its light comes from: it is a mean,
    // and kept. The lamps are done with: their place does for it.
    if (gTells)
    {
        gsCameFrom[lane >> 2] = clamp(gFrom * (gCam.exposure / gLevel), -64.0, 64.0);
        gsLampsFrom[lane >> 2] = clamp(gLampsFrom * (gCam.exposure / gLevel), -4096.0, 4096.0);
    }
    if (all(id.xy < gFull)) together(index, o, known, lit, gleam, away, lampLit, lampSpots, lampBack, coatSpots, open, shade_, wide, top, lacks);
    [unroll] for (uint m = 0; m < 8u; m++)
    {
        uint i = lane + 64u * m;
        if (i < gCount && (gsTally[i] & 65535u) && recordOf(i) == SEEN_N) InterlockedMax(gsNew[i & 3u], (gsTally[i] & 65535u) << 10 | i);
    }
    // How much of its light "even" may change.
    if (all(id.xy < gFull) && !REFERENCE) world.Store2(evenPart(index), uint2(bounced, asuint(shade_ * strength)));
    GroupMemoryBarrierWithGroupSync();
    if (lane < SEEN_N) seenTell(lane);
    if (lane == 0u)
    {
        weighLevel();
        if (all(group.xy == 0u)) world.Store(OFF_RISE, asuint(world.Load(60) ? lum(asfloat(world.Load3(64))) * gCam.exposure * strength * INV_PI : 0.0));
        // (After Cobalt 1.0.5.) After a fast turn this tile shows another surface: with the old one's way kept for ten frames the
        // relief that Ray Reconstruction is told of shook until it had died out. ("evenFind" comes later: the last frame's half
        // of OFF_EVEN still stands. A tile that it knew nothing of, people, leaves, many edges, is no other for that: it keeps
        // what it had, or its light would shake for good.)
        bool same = true;
        if (FIX(FIX_SAME))
        {
            uint2 mid = min(group.xy * 8u + 3u, gFull - 1u), fg = world.Load2(OFF_FG + (mid.y * gFull.x + mid.x) * 16u);
            uint4 had = world.Load4(evenAt(group.xy, gFull.x, side ^ 1u));
            float here = asfloat(fg.x), there = asfloat(had.z);
            if (here > 0.0 && here < farFade && f16tof32(had.y >> 16) > 0.0 && there > 0.0)
            {
                Camera old = camera(side ^ 1u);
                float2 ndc = (float2(mid) + 0.5) / float2(gFull) * 2.0 - 1.0;
                float3 p = viewRay(mid) * here;
                same = evenLike(p, plane(int2(mid), p, here, unpackNormal(fg.y)), (old.z + old.x * ndc.x - old.y * ndc.y) * there - (gCam.position - old.position), unpackNormal(had.w));
            }
        }
        uint tile = OFF_RISE + 16u + (group.y * ((gFull.x + 7u) >> 3) + group.x) * 16u;
        [unroll] for (uint two = 0u; two < 2u; two++)
        {
            float3 now = 0.0;
            [unroll] for (uint k = 0; k < 16u; k++) now += (two ? gsCameFrom[k] : gsLampsFrom[k]) / 16.0;
            float4 was = unpackHalf4(world.Load2(tile + two * 8u));
            if (same && was.w == 1.0 && all(isfinite(was.rgb))) now = lerp(was.rgb, now, 0.15);
            uint3 h = f32tof16(now); // (both signs: not packHalf4)
            world.Store2(tile + two * 8u, uint2(h.x | h.y << 16, h.z | 0x3c000000u));
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane < SEEN_N) seenKeep(lane, seenAt(group.xy, gFull.x, gTick & 1u));
}
