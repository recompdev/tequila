// Puts the path traced light in the places the title's own final shading
// reads. Each entry runs on the root signature of one of the title's passes,
// right after it:
//  putLight    34fb51b8a0312e82, its filter of the indirect light
//  putWaves    the same pass, the light that waves throw on what is above them
//  putGleam    71883e40620a567a, its filter of the reflections
//  putGleamB   dce085c07b9414b6, the blur after that (-DBLUR)
//  putGleamR   4031c6c05fa7ec48, in place of both where the host hands the reflections
//              on as they were traced (-DRAW)
//  gleamForm   2cc4c197ee29e291, how large and in what form its mirrors are, for putGleamR
//              and "waterFacing"
//  lampsKnown, lampsTaken  307e048e4cdd99d4, its lamps of each tile
//  wideCone    117143a278e9a631, what it takes to hide a pixel's mirror
//  noProbes    b538852f58c99307, where it puts its light probes
//  noTiles     2cc4c197ee29e291, its lists of the tiles that mirror
// (Not as VIPT 0.4.2 has it: "putLight" and "wideCone" read before they write, "lampsKnown" and "lampsSame" look at four lamps at a time.)
#include "shared.hlsli"
#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
#endif
cbuffer CbMain : register(b128, space1) { uint4 cbMain_d[43]; };
RWByteAddressBuffer world : register(u247, space1);
#ifdef TABLES
ByteAddressBuffer lists : register(t252, space1);
#endif

uint pack9e5(float3 rgb)
{
    float3 c = min(max(rgb, 0.0), 65408.0);
    float m = max(1.52587891e-05, max(c.x, max(c.y, c.z)));
    uint e = (asuint(m) + 125845504u) & 2139095040u;
    float b = asfloat(e);
    uint r = asuint(b + c.x) & 511u;
    return ((e << 4) + 268435456u) | (asuint(b + c.z) << 18) | ((asuint(b + c.y) & 511u) << 9) | r;
}
float3 unpack9e5(uint v)
{
    float s = exp2(float(v >> 27) - 24.0);
    return float3(v & 511u, (v >> 9) & 511u, (v >> 18) & 511u) * s;
}
// Whether this pixel takes ours: by how much, 0 where the title's stays.
uint edgeOf(uint width) { return splitEdge(width, asfloat(world.Load(108))); }
float share(uint2 id, uint2 full)
{
    uint2 f = world.Load2(16);
    float amount = asfloat(world.Load(104)), farFade = asfloat(world.Load(116));
    if (world.Load(4) != MAGIC || amount <= 0.0 || world.Load(OFF_PATH + 392u) == 0u || any(full != f.xy) || any(id >= f.xy) || f.x * f.y > PIXELS) return 0.0;
    if (id.x < edgeOf(f.x)) return 0.0; // (The line between the halves is the menu's to draw, over the finished picture.)
    float z = asfloat(world.Load(OFF_FG + (id.y * f.x + id.x) * 16u));
    return z > 0.0 ? saturate((farFade - z) / (0.2 * farFade)) : 0.0;
}

// What of the title's own work was left out: its places hold nothing then.
uint cut() { return world.Load(112) >> 16; }
bool bare(uint2 id, uint2 full)
{
    uint2 f = world.Load2(16);
    return all(full == f.xy) && all(id < f.xy) && !(asfloat(world.Load(OFF_FG + (id.y * f.x + id.x) * 16u)) > 0.0);
}

#ifdef LIGHT
Texture2D<uint4> giFlags : register(t12, space2);
Texture2D<uint4> sorts : register(t5, space2); // the title's stencil: 8 lets light through
RWTexture2D<float4> lightFloat : register(u6, space2);
RWTexture2D<float4> lightPacked : register(u7, space2);
RWTexture2D<float4> thruPacked : register(u4, space2);
RWTexture2D<float4> thruFloat : register(u5, space2);
cbuffer CbTone : register(b131, space1) { uint4 cbTone_d[43]; };
Texture2D<float4> moves : register(t6, space2); // where each pixel was in the last picture
ByteAddressBuffer viewBuf : register(t128, space1);
#ifdef NUMBERS
uint viewBias() { return startOf(0u); }
#else
uint viewBias() { return (ud[1].w & 3u) << 2; }
#endif
// People move, and keep no ways from frame to frame: which lamp shines on them and what
// comes from around was found anew each time, a fourth more or less than before, and
// crawled on skin and cloth where many lamps give little. It is evened with what the same
// spot of them had, which the title's own motion says.
#define PEOPLE_KEEP 0.8
bool people(uint4 v, uint tick) { return (v.w & 0xfc7f0000u) == peopleMark(tick) && (v.w & 0xffffu) != 0u; }
float3 evened(uint2 id, uint2 full, uint index, float3 ours)
{
    uint tick = world.Load(0), side = tick & 1u, i;
    uint4 own = world.Load4(pathAt(index, side));
    if (!people(own, tick)) return ours;
    // What there is around here in this frame.
    float z = f16tof32(own.w), mean = lum(ours), square = mean * mean, count = 1.0;
    float3 near_ = ours, glow = unpack9e5(world.Load(heldAt(index, side))), nearGlow = glow;
    float meanGlow = lum(glow), squareGlow = meanGlow * meanGlow;
    [loop] for (i = 0u; i < 8u; i++)
    {
        int2 q = int2(id) + int2(i < 3u ? int(i) - 1 : i < 5u ? int(i) * 2 - 7 : int(i) - 6, i < 3u ? -1 : i < 5u ? 0 : 1) * 2;
        if (any(q < 0) || any(q >= int2(full))) continue;
        uint j = uint(q.y) * full.x + uint(q.x);
        uint4 v = world.Load4(pathAt(j, side));
        if (!people(v, tick) || abs(f16tof32(v.w) - z) > 0.04 + 0.01 * z) continue;
        float3 c = unpack9e5(v.x);
        float l = lum(c);
        near_ += c; mean += l; square += l * l; count += 1.0;
        c = unpack9e5(world.Load(heldAt(j, side))); l = lum(c);
        nearGlow += c; meanGlow += l; squareGlow += l * l;
    }
    mean /= count;
    float apart = 1.5 * sqrt(max(square / count - mean * mean, 0.0)) + 0.05 * mean;
    meanGlow /= count;
    float apartGlow = 1.5 * sqrt(max(squareGlow / count - meanGlow * meanGlow, 0.0)) + 0.05 * meanGlow;
    // Where it was, and what it had there. How far that was from the camera: as far as now
    // but for the camera's own way (a run is half a metre a frame), and a step of theirs.
    uint now_ = OFF_CAM + side * 96u, then_ = OFF_CAM + (side ^ 1u) * 96u;
    float2 ndc = (float2(id) + 0.5) / float2(full) * float2(2.0, -2.0) + float2(-1.0, 1.0);
    float3 p = (asfloat(world.Load3(now_ + 32u)) + asfloat(world.Load3(now_)) * ndc.x + asfloat(world.Load3(now_ + 16u)) * ndc.y) * z
             + asfloat(world.Load3(now_ + 48u)) - asfloat(world.Load3(then_ + 48u)), ahead = asfloat(world.Load3(then_ + 32u));
    float deep = dot(p, ahead) / max(dot(ahead, ahead), 1e-6);
    float3 past = 0.0, pastGlow = 0.0, n = unpackNormal(own.y);
    float sum = 0.0;
    uint many = 7u;
    float2 at = float2(id) + asfloat(viewBuf.Load2(76u + viewBias())) * moves.Load(int3(id, 0)).xy * float2(full), f = frac(at);
    if (all(isfinite(at)) && all(at >= 0.0) && all(at < float2(full) - 1.0))
        [loop] for (i = 0u; i < 4u; i++)
        {
            uint2 k = uint2(i & 1u, i >> 1), q = uint2(at) + k;
            uint j = q.y * full.x + q.x;
            uint4 had = world.Load4(pathAt(j, side ^ 1u));
            if (!people(had, tick - 1u) || abs(f16tof32(had.w) - deep) > 0.2 + 0.02 * z || dot(unpackNormal(had.y), n) < 0.7) continue;
            float2 w = lerp(1.0 - f, f, float2(k));
            past += w.x * w.y * unpack9e5(had.z); sum += w.x * w.y;
            pastGlow += w.x * w.y * unpack9e5(world.Load(heldAt(j, side ^ 1u) + 4u));
            many = min(many, (had.w >> 23) & 7u);
        }
    float was = asfloat(world.Load(then_ + 12u));
    float3 both, bothGlow;
    // Just come into sight: what is around stands for the frames there are not.
    if (!(sum > 0.2) || !(was > 0.0)) { both = near_ / count; bothGlow = nearGlow / count; many = 0u; }
    else
    {
        float turned = asfloat(world.Load(now_ + 12u)) / (was * sum);
        past *= turned; pastGlow *= turned;
        // No further from what there is now than that differs around here: where it is
        // found the same by all, a shadow that comes or goes does so at once.
        float l = lum(past);
        past *= clamp(l, max(mean - apart, 0.0), mean + apart) / max(l, 1e-9);
        l = lum(pastGlow);
        pastGlow *= clamp(l, max(meanGlow - apartGlow, 0.0), meanGlow + apartGlow) / max(l, 1e-9);
        many = min(many + 1u, 7u);
        float keep = min(float(many) / float(many + 1u), PEOPLE_KEEP);
        both = lerp(ours, past, keep); bothGlow = lerp(glow, pastGlow, keep);
    }
    if (!all(isfinite(both)) || !all(isfinite(bothGlow))) return ours;
    // What shines keeps its own: that does not move as the surface does.
    // (All reads before the first write: a read of a memory this lane has written to waits until that is done, and half of this pass was that.)
    uint shines = world.Load(OFF_FG + index * 16u + 8u) & 127u, mirror = world.Load(OFF_GLOW + index * 8u + 4u);
    if (shines <= 31u) bothGlow = glow;
    world.Store(heldAt(index, side) + 4u, pack9e5(bothGlow));
    world.Store2(OFF_GLOW + index * 8u, uint2(f32tof16(bothGlow.r) | f32tof16(bothGlow.g) << 16, f32tof16(bothGlow.b) | (mirror & 0xffff0000u)));
    world.Store2(pathAt(index, side) + 8u, uint2(pack9e5(both), own.w | many << 23));
    return both;
}
[numthreads(8, 8, 1)]
void putLight(uint3 id : SV_DispatchThreadID)
{
    uint2 full = uint2(asfloat(cbMain_d[1].xy) + 0.5);
    if (all(id.xy == 0u)) { MARK(4u) world.Store2(OFF_PATH + 404u, full); }
    float part = share(id.xy, full);
    bool packed = cbMain_d[2].w != 0u;
    bool tight = cbTone_d[42].x != 0u, empty = (cut() & 4u) != 0u;
    if (empty && bare(id.xy, full))
    {
        if (packed) lightPacked[id.xy] = asfloat(pack9e5(0.0)).xxxx; else lightFloat[id.xy] = 0.0;
        if (tight) thruPacked[id.xy] = asfloat(pack9e5(0.0)).xxxx; else thruFloat[id.xy] = 0.0;
    }
    if (part <= 0.0) return;
    float3 was = packed ? unpack9e5(asuint(lightPacked[id.xy].x)) : lightFloat[id.xy].rgb;
    float4 kept = unpackHalf4(world.Load2(OFF_LIGHT + (id.y * full.x + id.x) * 8u));
    uint beside = world.Load(OFF_THRU + (id.y * full.x + id.x) * 4u);
    // People's was smoothed ("skin"), and lies in the other place.
    bool skin = kept.w > 0.5 && beside != 0xffffffffu;
    // (Before "evened" writes: see there.)
    uint lies = world.Load(OFF_FG + (id.y * full.x + id.x) * 16u + 12u), cuts = cut(), tick = world.Load(0);
    float3 under_ = asfloat(world.Load3(928));
    float3 ours = skin ? evened(id.xy, full, id.y * full.x + id.x, unpack9e5(beside)) : kept.rgb;
    float3 woods = (lies >> 31) ? 1.0 : 1.0 - float(lies >> 24) / 127.0 * saturate(1.0 - under_);
    ours *= woods;
    if (all((id.xy & 15u) == 7u))
    {
        world.InterlockedAdd(OFF_PATH + 440u, uint(min(lum(was) * 4096.0, 262143.0)));
        world.InterlockedAdd(OFF_PATH + 444u, uint(min(lum(ours) * 4096.0, 262143.0)));
        world.InterlockedAdd(OFF_PATH + 448u, 1u);
    }
    if (empty) was = ours;
    // What lets light through, and what lies under a varnish or water.
    uint gi = giFlags.Load(int3(id.xy, 0)).y;
    if (gi & 8u)
    {
        float3 behind = tight ? unpack9e5(asuint(thruPacked[id.xy].x)) : thruFloat[id.xy].rgb;
        if (transmitsLight(sorts.Load(int3(id.xy, 0)).y, gi))
        {
            uint tile = OFF_LEAF + ((id.y >> 3) * ((full.x + 7u) >> 3) + (id.x >> 3)) * 4u;
            world.Store(tile, (world.Load(tile) & 0xffff0000u) | leafStamp(tick));
        }
        uint v = skin ? 0xffffffffu : beside;
        // Not known before this frame: about what comes to its front.
        float3 far_ = v != 0xffffffffu ? unpack9e5(v) * woods : cuts & 5u ? 0.6 * ours : behind;
        behind = lerp(behind, far_, part);
        if (tight) thruPacked[id.xy] = asfloat(pack9e5(behind)).xxxx; else thruFloat[id.xy] = float4(behind, 0.0);
    }
    else if (empty) { if (tight) thruPacked[id.xy] = asfloat(pack9e5(0.0)).xxxx; else thruFloat[id.xy] = 0.0; }
    ours = lerp(was, ours, part);
    if (packed) lightPacked[id.xy] = asfloat(pack9e5(ours)).xxxx;
    else lightFloat[id.xy] = float4(ours, 0.0);
}
#endif

#ifdef WAVES
// The title lets moving patches of light play on hulls, piers and quays where water
// lies below. How strong they are its light probes tell: how high above the water
// a place is, how much of the sun and of the sky the waves send there (6, 5 and 5
// bits, for every other pixel). Those probes are left out while ours is the light
// (CUT 1), and what they last knew would be read again at places that change with
// each frame: that flickers. This works the same out from where water was seen
// ("tides", glass.hlsl), with the same ways for every pixel in every frame.
RWTexture2D<float4> waves : register(u10, space2);
cbuffer CbAll : register(b129, space1) { uint4 cbAll_d[181]; };
cbuffer CbTone : register(b131, space1) { uint4 cbTone_d[43]; };
// How surely there is water of this level around here, and how much of it has sun.
float2 waterAt(float2 at, float level)
{
    float2 f = at - 0.5;
    int2 base = int2(floor(f));
    f -= float2(base);
    float2 sum = 0.0;
    [unroll] for (uint i = 0u; i < 4u; i++)
    {
        int2 c = base + int2(i & 1u, i >> 1);
        uint2 had = world.Load2(shoreAt(c));
        if ((had.x & 255u) != shoreTag(c) || !(abs(asfloat(had.y) - level) < 1.0)) continue;
        float w = ((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y) * saturate(float(had.x >> 24) / 12.0);
        sum += float2(w, w * float((had.x >> 16) & 255u) / 255.0);
    }
    return sum;
}
bool levelAt(float2 at, out float level)
{
    float2 f = at / SHORE_WIDE;
    int2 mid = int2(floor(f));
    float best = 0.0;
    level = 0.0;
    [loop] for (int i = 0; i < 9; i++)
    {
        int2 c = mid + int2(i % 3 - 1, i / 3 - 1);
        uint2 had = world.Load2(wideAt(c));
        if ((had.x & 255u) != wideTag(c) || (had.x >> 24) < 4u) continue;
        float w = saturate(1.6 - length(float2(c) + 0.5 - f));
        if (w > best) { best = w; level = asfloat(had.y); }
    }
    float near_ = level, sum = 0.0, all_ = 0.0;
    if (!(best > 0.0)) return false;
    [loop] for (int j = 0; j < 9; j++)
    {
        int2 c = mid + int2(j % 3 - 1, j / 3 - 1);
        uint2 had = world.Load2(wideAt(c));
        if ((had.x & 255u) != wideTag(c) || (had.x >> 24) < 4u || !(abs(asfloat(had.y) - near_) < 1.0)) continue;
        float w = saturate(1.6 - length(float2(c) + 0.5 - f));
        sum += w * asfloat(had.y); all_ += w;
    }
    level = all_ > 0.0 ? sum / all_ : near_;
    return isfinite(level);
}
// How strong the title has them here: a map of the world tells.
float wavesHere(float2 at)
{
    uint3 had = world.Load3(OFF_WORN + 48u); // "materials"
    if (world.Load(976) != 1u || had.x == 0u || had.x >= 606783u || int(had.z) <= 0) return 0.0;
    ByteAddressBuffer about = ResourceDescriptorHeap[had.x];
    Texture2D<float4> tells = ResourceDescriptorHeap[min(had.z & 0xfffffffu, 606782u)];
    float3 b = asfloat(about.Load3(836u + had.y));
    float2 uv = (at - b.xy) / (b.z - b.x), size;
    if (!all(uv >= 0.0) || !all(uv <= 1.0)) return 0.0;
    tells.GetDimensions(size.x, size.y);
    float2 p = uv * size - 0.5, f = frac(p);
    int2 q = int2(floor(p));
    float v = 0.0;
    [unroll] for (uint i = 0u; i < 4u; i++)
        v += tells.Load(int3(clamp(q + int2(i & 1u, i >> 1), 0, int2(size) - 1), 0)).z * ((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y);
    v *= asfloat(cbAll_d[118].x);
    return isfinite(v) ? saturate(v) : 0.0;
}
[numthreads(8, 8, 1)]
void putWaves(uint3 id : SV_DispatchThreadID)
{
    uint2 full = uint2(asfloat(cbMain_d[1].xy) + 0.5), p = id.xy * 2u;
    if (!(cut() & 1u) || any(p >= full)) return;
    uint2 known = world.Load2(16);
    if (any(known != full)) return;
    uint found = 63u;
    uint2 g = world.Load2(OFF_FG + (p.y * full.x + p.x) * 16u);
    float z = asfloat(g.x), level = 0.0, range = asfloat(cbAll_d[172].w);
    if (z > 0.0 && z < 80.0 && range > 0.0)
    {
        uint a = OFF_CAM + (world.Load(0) & 1u) * 96u;
        float2 uv = (float2(p) + 0.5) / float2(full);
        float3 at = (asfloat(world.Load3(a)) * (uv.x * 2.0 - 1.0) + asfloat(world.Load3(a + 16u)) * (1.0 - 2.0 * uv.y) + asfloat(world.Load3(a + 32u))) * z + asfloat(world.Load3(a + 48u));
        if (levelAt(at.xy, level) && at.z > level - 0.05 && at.z < level + range)
        {
            float3 n = unpackNormal(g.y), l = asfloat(world.Load3(48));
            float high = max(at.z - level, 0.02), lobe = asfloat(cbTone_d[29].w), sky = 0.0, sun = 0.0;
            if (!(lobe >= 0.0 && lobe < 0.98)) lobe = 0.6;
            [loop] for (uint i = 0u; i < 12u; i++)
            {
                float down = (float(i) + 0.5) / 12.0, wide = sqrt(1.0 - down * down), turn = 2.39996323 * float(i);
                float3 d = float3(cos(turn) * wide, sin(turn) * wide, -down);
                float front = saturate(0.5 + 4.0 * dot(n, d)), away = high / down;
                if (front <= 0.0 || away * wide > 60.0) continue;
                float2 has = waterAt(at.xy + d.xy * away, level);
                float k = 1.0 + lobe * lobe - 2.0 * lobe * dot(l, float3(d.xy, down));
                sky += front * has.x;
                sun += front * has.y * (1.0 - lobe * lobe) / (k * sqrt(k));
            }
            if (sky > 0.0)
            {
                float much = wavesHere(at.xy) / 12.0;
                found = uint(63.0 * saturate(high / range)) | uint(31.0 * saturate(sun * much) + 0.5) << 6 | uint(31.0 * saturate(sky * much) + 0.5) << 11;
            }
        }
    }
    waves[id.xy] = asfloat(found).xxxx;
}
#endif

#ifdef GLEAM
#ifdef BLUR
RWTexture2D<float4> gleamFloat : register(u0, space2);
RWTexture2D<float4> gleamPacked : register(u1, space2);
#elif defined(GIVEN)
// (Names of our own, `registers.txt`: a build that hands the filter its two textures and no list.)
RWTexture2D<float4> gleamFloat : register(u3, space2);
RWTexture2D<float4> gleamPacked : register(u4, space2);
#endif
[numthreads(8, 8, 1)]
void putGleam(uint3 id : SV_DispatchThreadID)
{
#ifdef RAW
    // (A build may not hand that pass the constants that say so: "gleamForm".)
    uint4 form = world.Load4(OFF_FORM);
    if (form.w != MAGIC) return;
    uint2 full = form.xy;
    bool packed = form.z != 0u;
#else
    uint2 full = uint2(asfloat(cbMain_d[3].xy) + 0.5);
    bool packed = cbMain_d[42].x != 0u;
#endif
#ifdef BLUR
    packed = packed && cbMain_d[40].z != 0u;
    if (all(id.xy == 0u)) { MARK(6u) world.Store3(OFF_PATH + 424u, uint3(full, packed)); }
#else
    if (all(id.xy == 0u)) { MARK(5u) world.Store3(OFF_PATH + 412u, uint3(full, packed)); }
#ifdef GIVEN
    // (For the glass, whose pass lacks them on such a build: pane.hlsl.)
    if (all(id.xy == 0u)) { world.Store4(OFF_GLASS + 208u, uint4(cbMain_d[4].xy, cbMain_d[6].xy)); world.Store(OFF_GLASS + 224u, cbMain_d[42].x); }
#endif
#ifndef GIVEN
#ifdef RAW
    // (The same two pictures, each one place earlier in that pass's list.)
    uint slot = lists.Load(((ud[1].y >> 5) << 2) + (packed ? 68u : 60u)) & 0xfffffffu;
#else
    uint slot = lists.Load(((ud[1].y >> 5) << 2) + (packed ? 72u : 64u)) & 0xfffffffu;
#endif
    if (slot == 0u || slot >= 999999u) return;
    RWTexture2D<float4> gleamFloat = ResourceDescriptorHeap[slot], gleamPacked = ResourceDescriptorHeap[slot];
#endif
#endif
    float part = share(id.xy, full);
#if defined(BLUR) || defined(GIVEN)
    // CUT_BLUR / CUT_RAW. No vanilla color exists to blend with, even in the far fade.
#ifdef BLUR
    const uint resolveCut = 8u;
#else
    const uint resolveCut = 16u;
#endif
    [branch] if ((cut() & (2u | resolveCut)) == (2u | resolveCut))
    {
        if (any(id.xy >= full)) return;
        float3 color = 0.0;
        if (part > 0.0 && (world.Load(OFF_PATH + 392u) & 4u))
            color = part * unpackHalf4(world.Load2(OFF_GLOW + (id.y * full.x + id.x) * 8u)).rgb;
        if (packed) gleamPacked[id.xy] = asfloat(pack9e5(color)).xxxx;
        else gleamFloat[id.xy] = float4(color, 0.0);
        return;
    }
#endif
    if ((cut() & 2u) && bare(id.xy, full)) { if (packed) gleamPacked[id.xy] = asfloat(pack9e5(0.0)).xxxx; else gleamFloat[id.xy] = 0.0; }
    if (part <= 0.0) return;
    float3 was = packed ? unpack9e5(asuint(gleamPacked[id.xy].x)) : gleamFloat[id.xy].rgb;
    if (part >= 1.0) was = max(was, 0.0);
    float3 ours = unpackHalf4(world.Load2(OFF_GLOW + (id.y * full.x + id.x) * 8u)).rgb;
#ifndef BLUR
    if ((world.Load(OFF_PATH + 392u) & 4u) == 0u) return;
    if (all((id.xy & 15u) == 7u))
    {
        world.InterlockedAdd(OFF_PATH + 452u, uint(min(lum(was) * 4096.0, 262143.0)));
        world.InterlockedAdd(OFF_PATH + 456u, uint(min(lum(ours) * 4096.0, 262143.0)));
    }
#endif
    ours = lerp(was, ours, part);
    if (packed) gleamPacked[id.xy] = asfloat(pack9e5(ours)).xxxx;
    else gleamFloat[id.xy] = float4(ours, 0.0);
}
#endif

#ifdef CONE
// The final shading darkens the mirrors by how narrow this cone is. Ours come
// from rays that already met what is in the way: a full cone leaves them be.
RWTexture2D<float4> cone : register(u0, space2);
[numthreads(8, 8, 1)]
void wideCone(uint3 id : SV_DispatchThreadID)
{
    uint2 full; cone.GetDimensions(full.x, full.y);
    if (all(id.xy == 0u)) { MARK(8u) }
    if (any(id.xy >= full) || (world.Load(OFF_PATH + 392u) & 4u) == 0u) return;
    float4 v = cone[id.xy];
    uint2 f = world.Load2(16);
    float part = share(id.xy, full); // (before anything is written: "evened")
    if (world.Load(4) == MAGIC && all(full == f.xy) && f.x * f.y <= PIXELS)
    {
        // As it was, for "light": it has the grass, the rays' scene has not.
        uint3 c = uint3(saturate(v.xyz) * 255.0 + 0.5);
        world.Store(OFF_FG + (id.y * f.x + id.x) * 16u + 12u, c.x | c.y << 8 | c.z << 16);
    }
    if (part <= 0.0) return;
    float3 way = v.xyz * 2.0 - 1.0;
    float size = length(way);
    way = size > 0.02 ? way / size : float3(0.0, 0.0, 1.0);
    cone[id.xy] = float4(way * lerp(size, 1.01, part) * 0.5 + 0.5, v.w);
}
#endif

#ifdef LAMPS
ByteAddressBuffer lampBuf : register(t0, space2);
#ifdef NUMBERS
uint4 lampWords(uint at) { return lampBuf.Load4(at + startOf(15u)); }
#else
uint4 lampWords(uint at) { return lampBuf.Load4(at + ((ud[1].w >> 28) & 12u)); }
#endif
[numthreads(32, 1, 1)]
void lampsNone(uint3 id : SV_DispatchThreadID)
{
    world.Store(OFF_PATH + id.x * 4u, 0u); world.Store(OFF_FAR + 16u + id.x * 4u, 0u);
    if (id.x == 0u) { MARK(7u) world.Store(OFF_FAR + 12u, world.Load(0)); world.Store(OFF_PATH + 396u, 0u); world.Store(OFF_PATH + 436u, 0x7f7fffffu); world.Store(OFF_PATH + 508u, 0u); world.Store(OFF_PATH + 504u, 0u); world.Store(OFF_PATH + 556u, 0u); }
}
// Which of the lamps the title lights the picture with are on our list.
[numthreads(64, 1, 1)]
void lampsKnown(uint3 id : SV_DispatchThreadID)
{
    uint size, i = id.x, at = i << 9;
    lampBuf.GetDimensions(size);
    if (i >= 1024u || at + 512u > size || (world.Load(OFF_PATH + 392u) & 2u) == 0u) return;
    uint4 first = lampWords(at), second = lampWords(at + 16u), third = lampWords(at + 32u);
    float3 place = asfloat(first.xyz);
    if (all(place == 0.0) || !all(isfinite(place))) return;
    world.InterlockedAdd(OFF_PATH + 508u, 1u);
    uint count = min(world.Load(76), MAX_LAMPS);
    float nearest = 3e38;
    // The two lists name the same lamp differently: its reach, cone and size tell.
    uint3 own = uint3(asuint(f16tof32(first.w & 65535u)), second.w, third.w);
    uint mark = 0u, which = 0xffffu, type = second.z >> 30;
    bool beside = false;
    // Both lists are of this frame: the same lamp lies in the very same place.
    // (Four at a time: few threads run here, and each waited for the memory once for every lamp there is.)
    [loop] for (uint from = 0; from < count; from += 4u)
    {
        uint4 bodies[4];
        uint n;
        [unroll] for (n = 0u; n < 4u; n++) bodies[n] = world.Load4(OFF_LAMP + (from + n) * LAMP_SIZE);
        [unroll] for (n = 0u; n < 4u; n++)
        {
            uint k = from + n, a = OFF_LAMP + k * LAMP_SIZE;
            uint4 body = bodies[n];
            float away = distance(asfloat(body.xyz), place);
            // (Almost all: no nearer than the nearest, whatever else it is.)
            if (k >= count || (!(away < 0.02) && !(away < nearest))) continue;
            uint v = world.Load(a + 76u);
            uint4 its = world.Load4(a + 56u);
            // Two lamps may share a place, a long one that makes a fitting shine and
            // a small one that lights the room: ours may have only one of them, and
            // the other is not to go with it.
            if (away < 0.02 && (world.Load(a + 28u) != type || its.z != own.z || (body.w != own.x && its.x != own.y))) { beside = true; continue; }
            away += body.w == own.x && its.x == own.y ? 0.0 : 0.01;
            if (away < 0.02 && away < nearest) { mark = v; which = k; }
            nearest = min(nearest, away);
        }
    }
    world.InterlockedMin(OFF_PATH + 436u, asuint(nearest));
    if (mark != 0u) world.InterlockedAdd(OFF_PATH + 504u, 1u);
    else if (beside) world.InterlockedAdd(OFF_PATH + 556u, 1u);
    world.Store(OFF_NAME + i * 4u, which);
    if (mark == 0u || (mark & 1u)) return;
    uint slot;
    world.InterlockedAdd(OFF_PATH + 396u, 1u, slot);
    if (slot >= MAX_LAMPS) return;
    // Its place in the world, for the next frame's light to shine with it. The
    // title stops only once ours did: neither both nor none, or it flickers.
    // (The lowest bit: it throws no shadow in the title. Only this list says so.)
    world.Store4(OFF_GONE + slot * 16u, uint4(asuint(place + asfloat(world.Load3(80))), (mark & ~3u) | (second.z & 0x10000000u ? 0u : 1u)));
    if ((mark & 2u) == 0u) world.InterlockedOr(OFF_PATH + (i >> 5) * 4u, 1u << (i & 31u));
}
// Takes them out of every tile's lamps: ours light the pixel already.
[numthreads(8, 8, 1)]
void lampsTaken(uint3 id : SV_DispatchThreadID)
{
    uint slot = lists.Load(((ud[1].y >> 5) << 2) + 4u) & 0xfffffffu;
    if (slot == 0u || slot >= 999999u || (world.Load(OFF_PATH + 392u) & 2u) == 0u || asfloat(world.Load(104)) <= 0.0) return;
    RWTexture3D<float4> tiles = ResourceDescriptorHeap[slot];
    uint3 size; tiles.GetDimensions(size.x, size.y, size.z);
    if (any(id.xy >= size.xy) || id.x * 8u < edgeOf(world.Load(16))) return;
    uint range = asuint(tiles[uint3(id.xy, 0u)].x);
    if (range == 0xffffffffu) return;
    uint last = min(range >> 16, 31u);
    uint4 fit = world.Load4(fitAt(id.xy, world.Load(16)));
    [loop] for (uint k = range & 65535u; k <= last; k++)
    {
        if (k + 1u >= size.z) return;
        uint3 at = uint3(id.xy, k + 1u);
        uint v = asuint(tiles[at].x);
        if (v & ~world.Load(OFF_FAR + 16u + k * 4u)) world.InterlockedOr(OFF_FAR + 16u + k * 4u, v);
        uint taken = v & world.Load(OFF_PATH + k * 4u);
        // But for the lamp of a bulb this tile shows: ours leaves that one out here.
        if (any(fit != 0xffffffffu)) for (uint rest = taken; rest; rest &= rest - 1u)
        {
            uint bit = firstbitlow(rest), name = world.Load(OFF_NAME + (k * 32u + bit) * 4u);
            [unroll] for (uint f = 0u; f < 8u; f++) if (name < MAX_LAMPS && ((fit[f >> 1] >> ((f & 1u) * 16u)) & 0xffffu) == name) taken &= ~(1u << bit);
        }
        uint left = v & ~taken;
        if (left != v) tiles[at] = asfloat(left).xxxx;
    }
}
#endif

#ifdef SAME
// Before our light: which of our lamps the title had in the last frame. Those
// are ours to shine on what the picture shows; it leaves them out in this one.
[numthreads(64, 1, 1)]
void lampsSame(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= min(world.Load(76), MAX_LAMPS)) return;
    uint a = OFF_LAMP + id.x * LAMP_SIZE, v = world.Load(a + 76u);
    float3 p = asfloat(world.Load3(a)) + asfloat(world.Load3(80));
    bool plain;
    world.Store(a + 76u, lampHandoff(world, p, v, world.Load(OFF_PATH + 396u), plain));
    if (plain) world.Store(OFF_CLIP + id.x * 256u, world.Load(OFF_CLIP + id.x * 256u) | LAMP_PLAIN);
}
#endif

#ifdef PROBES
// Every pixel has light of its own: none of the title's probes is worth its
// rays. They are marked as it marks those that look at the sky.
cbuffer CbTile : register(b129, space1) { uint4 cbTile_d[32]; };
RWByteAddressBuffer probes : register(u0, space2);
[numthreads(8, 8, 1)]
void noProbes(uint3 id : SV_DispatchThreadID)
{
    uint2 count = cbTile_d[4].xy;
    if (all(id.xy == 0u)) { MARK(9u) }
    if (count.x == 0u || count.y == 0u) return;
    // The probe buffer holds count.x * count.y * layers (4x at 1920x1088 = 8160),
    // not just count.x * count.y (2040). Clear every 12-byte probe record in bounds
    // so 100% of vanilla screen probes exit immediately and OF_PROBES can be pruned.
    uint totalBytes;
    probes.GetDimensions(totalBytes);
#ifdef NUMBERS
    uint shift = startOf(11u);
#else
    uint shift = (ud[1].z >> 20) & 12u;
#endif
    uint p = id.y * 512u + id.x;
    uint at = p * 12u + shift + 4u;
    if (at + 4u <= totalBytes) probes.Store(at, 0xbf800000u);
}
#endif

#ifdef FORM
// How large the title's pictures of what surfaces mirror are, and in which of its two forms it keeps them;
// and how large that of its water is.
[numthreads(1, 1, 1)]
void gleamForm()
{
    uint2 water = uint2(asfloat(cbMain_d[5].xy) + 0.5);
    world.Store4(OFF_FORM, uint4(uint2(asfloat(cbMain_d[3].xy) + 0.5), cbMain_d[42].x != 0u, MAGIC));
    world.Store(OFF_FORM + 16u, water.x | water.y << 16);
    // (For the glass, as putGleamG notes it where the title filters its mirrors itself: pane.hlsl.)
    world.Store4(OFF_GLASS + 208u, uint4(cbMain_d[4].xy, cbMain_d[6].xy)); world.Store(OFF_GLASS + 224u, cbMain_d[42].x);
}
#endif

#ifdef TILES
// No tile left for its rays and filters of what the picture mirrors.
RWByteAddressBuffer tilesA : register(u0, space2);
RWByteAddressBuffer tilesB : register(u1, space2);
[numthreads(4, 1, 1)]
void noTiles(uint3 id : SV_DispatchThreadID)
{
    if (id.x == 0u) { MARK(10u) }
#ifdef NUMBERS
    tilesA.Store(id.x * 32u + startOf(15u), 0u);
    tilesB.Store(id.x * 32u + startOf(14u), 0u);
#else
    tilesA.Store(id.x * 32u + ((ud[2].z >> 28) & 12u), 0u);
    tilesB.Store(id.x * 32u + ((ud[2].z >> 26) & 12u), 0u);
#endif
}
#endif

#ifdef FAR
// Each lamp of the title's lists of the picture that its rays do not know (OFF_FAR), on its last
// pass over the lamps that shine in the haze, which has them all and their colours.
ByteAddressBuffer pictured : register(t0, space2);
ByteAddressBuffer hues : register(t2, space2);
#ifdef NUMBERS
uint lightWord(uint at) { return pictured.Load(at + startOf(15u)); }
uint hueShift() { return startOf(14u); }
#else
uint lightWord(uint at) { return pictured.Load(at + ((ud[2].x >> 28) & 12u)); }
uint hueShift() { return (ud[2].x >> 24) & 12u; }
#endif
#include "lamp.hlsli"
uint mixed(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; return x ^ (x >> 16); }
[numthreads(64, 1, 1)]
void farLamps(uint3 id : SV_DispatchThreadID)
{
    uint i = id.x, at = i << 9, now = world.Load(0);
    if (i >= 1024u || world.Load(4) != MAGIC || world.Load(OFF_FAR + 12u) != now || !((world.Load(OFF_FAR + 16u + (i >> 5) * 4u) >> (i & 31u)) & 1u)) return;
    if (world.Load(OFF_NAME + i * 4u) < world.Load(OFF_FAR + 4u)) return;
    float4 colour = asfloat(hues.Load4(((lightWord(at + 16) & 511u) << 4) + hueShift()));
    float3 pos = lampPlace(at), rgb = lampColour(at, colour);
    float r2 = lampSize2(at), bounce = lampBounce(at, asfloat(world.Load(OFF_FAR + 8u)));
    if (!all(isfinite(rgb)) || !all(isfinite(pos)) || !(lum(rgb) * r2 > 0.0) || (lightWord(at + 24) & 0x20000u)) return;
    float3 place = pos + asfloat(world.Load3(80));
    int3 q = int3(floor(place * 10.0));
    uint what = mixed(lightWord(at + 12) ^ mixed(lightWord(at + 28) ^ mixed(lightWord(at + 44) ^ lightWord(at + 24) >> 30)));
    uint key = mixed(uint(q.x) ^ mixed(uint(q.y) ^ mixed(uint(q.z) ^ what))) | 1u;
    [loop] for (uint k = 0; k < 8u; k++)
    {
        uint slot = (key + k) % FAR_N, head = OFF_FAR_HEAD + slot * 32u, was;
        world.InterlockedCompareExchange(head, 0u, key, was);
        if (was != 0u && was != key) continue;
        uint2 past = world.Load2(head + 4u);
        uint seen = was == 0u ? 1u : min(past.y + 1u, 255u);
        world.Store2(head + 4u, uint2(now, seen));
        world.Store4(head + 16u, uint4(asuint(place), what));
        uint body = OFF_FAR_BODY + slot * FAR_SIZE;
        uint w24 = lightWord(at + 24), type = w24 >> 30, beam = lightWord(at + 48) & 0xffffffu;
        // Leave moving lights with the title until their cell is stable.
        bool keep = seen < 4u || (beam != 0u && type == 3u) || (w24 & 0xC20000u);
        lampKeep(at, body, body + LAMP_SIZE, body + 128u, pos, rgb, r2, bounce, 256u + slot, keep);
        return;
    }
}
#endif

#ifdef FOG
// The haze in the title's own picture of it, on its last pass over the lamps
// that shine in it: how much of the light all around each stretch of air
// sends to the eye, by how much the title lets through before and after it.
ByteAddressBuffer farBuf : register(t128, space1);
Texture3D<float4> letThrough : register(t9, space2);
Texture2D<float4> ends : register(t15, space2);
Texture2D<float4> nearEnds : register(t18, space2);
RWTexture2D<float4> airNear : register(u1, space2);
RWTexture2D<float4> airAll : register(u2, space2);
uint mixed(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; return x ^ (x >> 16); }
[numthreads(8, 8, 1)]
void fogLight(uint3 id : SV_DispatchThreadID)
{
    uint2 made = world.Load2(OFF_FOG), size;
    // By their age: the count starts anew with another size of the picture.
    uint2 old = world.Load(0) - made;
    uint side = old.y < old.x ? 1u : 0u, tick = side ? made.y : made.x;
    float amount = asfloat(world.Load(OFF_FOG + 8u)) * asfloat(world.Load(104));
    if (all(id.xy == 0u)) { MARK(12u) }
    airAll.GetDimensions(size.x, size.y);
    if (any(id.xy >= size) || world.Load(4) != MAGIC || tick == 0u || min(old.x, old.y) > 3u || !(amount > 0.0)) return;
    float2 uv = (float2(id.xy) + 0.5) * 2.0 * asfloat(cbMain_d[27].xy);
    if (any(uv >= 1.0) || uint(uv.x * float(world.Load(16))) < edgeOf(world.Load(16))) return;
#ifdef NUMBERS
    uint shift = startOf(0u);
#else
    uint shift = (ud[2].x & 3u) << 2;
#endif
    float2 rule = asfloat(farBuf.Load2(592u + shift));
    float reach = asfloat(farBuf.Load(576u + shift)), end = min(ends.Load(int3(id.xy, 0)).y, FOG_FAR), close = nearEnds.Load(int3(id.xy, 0)).x;
    if (!(end > FOG_NEAR) || !(reach > 0.0)) return;
    bool split = asuint(close) != 0xffffffffu;
    uint3 deep; letThrough.GetDimensions(deep.x, deep.y, deep.z);
    uint seed = mixed(id.x + id.y * 4096u + mixed(world.Load(0)));
    float2 u = float2(seed & 65535u, seed >> 16) / 65536.0;
    int2 column = clamp(int2(floor(uv * float2(deep.xy) - 0.5 + u)), 0, int2(deep.xy) - 1);
    int2 cell = clamp(int2(floor(uv * float2(FOG_X, FOG_Y) - 0.5 + u.yx)), 0, int2(FOG_X, FOG_Y) - 1);
    float3 sum = 0, part = 0, before = 1.0;
    [loop] for (uint k = 0u; k <= FOG_Z; k++)
    {
        // The first step is all the air before the first cell.
        float z = min(fogDepth(float(k)), end);
        float w = saturate(rule.x * log2(saturate(z / reach) * rule.y + 1.0)) * float(deep.z) - 0.5;
        int s = int(floor(w));
        float3 t = lerp(letThrough.Load(int4(column, clamp(s, 0, int(deep.z) - 1), 0)).rgb, letThrough.Load(int4(column, clamp(s + 1, 0, int(deep.z) - 1), 0)).rgb, w - floor(w));
        if (!all(isfinite(t))) break;
        t = min(t, before);
        float4 light = unpackHalf4(world.Load2(fogCell(uint3(cell, k > 0u ? k - 1u : 0u), side)));
        float3 add = all(isfinite(light)) ? light.rgb * (before - t) : 0.0;
        sum += add;
        if (split && z <= close) part += add;
        before = t;
        if (z >= end) break;
    }
    amount *= 0.9;
    if (all((id.xy & 7u) == 3u))
    {
        world.InterlockedAdd(OFF_PATH + 516u, uint(min(lum(airAll[id.xy].rgb) * 4096.0, 65535.0)));
        world.InterlockedAdd(OFF_PATH + 520u, uint(min(lum(sum) * amount * 4096.0, 65535.0)));
        world.InterlockedAdd(OFF_PATH + 524u, 1u);
    }
    airAll[id.xy] += float4(sum * amount, 0.0);
    if (split) airNear[id.xy] += float4(part * amount, 0.0);
}
#endif
