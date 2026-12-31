// The wind that takes plants along: what it is at a place, how plants sway in it layer by layer, and
// how their leaves flutter. For mesh programs whose views of it lie in registers. Such a program first
// declares those by these names:
//
//   descriptors, windData, volumes, gusts                      raw
//   curve, noise, gustMap, waveMap, swellMap                   1D, then 2D
//   nearFlow, turbulence, midFlow, fineFlow, wideFlow          3D
//   nearest                                                    the sampler for the ground's heights
//
// and with LAST_FRAME (it hands on where a vertex was in the last frame, too)
//
//   nearFlowThen, midFlowThen, fineFlowThen, wideFlowThen      3D
//
// then where in the scene's table the other views stand: DETAILS, KINDS, TIMES, TILES, GROUND and, with
// LAST_FRAME, GUSTS_THEN. FLUTTERS: its vertices have leaves that flutter. SHARERS: how many instances of
// a group share their wind, 4 if not said.
//
// The wind is the same for all vertices of an instance. The translated programs work it out in every
// lane, up to four times one after the other: at the height of the layers and at the tip, now and in
// the last frame. Here a lane takes one of them each and shares what it finds with its group. The
// layers of both frames are then walked together: they read the same records and hash the same numbers,
// and only the wind, the time and the fade differ. As in 903776ba469c8bac, after EngineHook's ray_jobs
// and late_lines (GPL-3.0-or-later).
#include "gbuffer_words.hlsli"

// How far a layer bends along its length t, by its kind: the turn is (a.w t t + a.z) t, the way
// is a.y t^4 + a.x t t.
static const uint4 bends[8] = {
    uint4(0x3e633333u, 0x3f41080bu, 0x3ee33333u, 0x4041080bu), uint4(0x3eaa4a8cu, 0x3ecc3fc4u, 0x3f2a4a8cu, 0x3fcc3fc4u),
    uint4(0x3ebfc7c5u, 0x3e0488c6u, 0x3f3fc7c5u, 0x3f0488c6u), uint4(0x3ebac92au, 0x3cc955b4u, 0x3f3ac92au, 0x3dc955b4u),
    uint4(0x3e99999au, 0x00000000u, 0x3f19999au, 0x00000000u), uint4(0x3e6147aeu, 0xbc23d70au, 0x3ee147aeu, 0xbd23d70au),
    uint4(0x3df5c28fu, 0xbca3d70au, 0x3e75c28fu, 0x3da3d70au), uint4(0x00000000u, 0x00000000u, 0x00000000u, 0x00000000u),
};

static const float LEAST = asfloat(0x00800000u);
static const float MILLI = asfloat(0x3a83126fu);
static const float TENTH_MILLI = asfloat(0x38d1b717u);
static const float CENTI = asfloat(0x3c23d70au);
static const float PER_TURN = asfloat(0x3e22f983u);
static const float FULL = asfloat(0x33800000u);     // 2^-24
static const uint MASK = 16777215u;

// ---- Which piece of the mesh, and of which instance.

// Use 16-bit limbs for mulhi so this shader needs no 64-bit capability.
uint mulHigh(uint a, uint b)
{
    uint lo = a & 65535u, hi = a >> 16u;
    uint x = b & 65535u, y = b >> 16u;
    uint carry = hi * x + ((lo * x) >> 16u);
    return hi * y + (carry >> 16u) + (((carry & 65535u) + lo * y) >> 16u);
}

// Keep the translated correction for a zero divisor or a wrapped group id.
uint groupRemainder(uint index, uint count, out uint quotient)
{
    uint r = uint(4294966784.0f * (1.0f / float(count)));
    r += mulHigh(r, (0u - count) * r);
    quotient = mulHigh(index, r);
    uint rem = index - quotient * count;
    [unroll] for (uint step = 0; step < 2; ++step)
    {
        quotient += uint(rem >= count);
        rem = rem >= count ? rem - count : rem;
    }
    return rem;
}

// Where an instance stands: the axes of its transform with the place behind them, and that place as
// seen from the camera's cell.
struct Place { float4 x, y, z; float3 at; };

// Two numbers of 16 bits in one: which cell of 32 m.
float2 cellOf(float packed)
{
    int cells = asint(packed);
    return float2(float((cells << 16) >> 16), float(cells >> 16));
}

float3 cellPlace(Place p, float4 eye)
{
    float2 w = float2(p.x.w, p.y.w);
    float2 turns = trunc(0.03125f * w);
    return float3(mad(32.0f, turns - cellOf(eye.w), mad(-32.0f, turns, w - eye.xy)), p.z.w - eye.z);
}

Place placeOf(uint rowsView, uint id, float4 eye)
{
    uint row = (65535u & id) << 6u, base = buf(rowsView).base;
    ByteAddressBuffer rows = ResourceDescriptorHeap[buf(rowsView).slot];
    Place p;
    p.x = rows.Load<float4>(min(row + base, 0x7fffffc0u));
    p.y = rows.Load<float4>(min(row + 16u + base, 0x7fffffc0u));
    p.z = rows.Load<float4>(min(row + 32u + base, 0x7fffffc0u));
    p.at = cellPlace(p, eye);
    return p;
}

// What the layers draw their numbers from, and whether the instance is one that sways.
uint seedOf(Place p, uint more, uint meshView, out bool windy)
{
    ByteAddressBuffer meshData = ResourceDescriptorHeap[buf(meshView).slot];
    uint3 seeds = meshData.Load3(buf(meshView).base + 36u);
    float share = asfloat(0x3b808081u) * float((more >> 16u) & 0xffu);
    windy = !((seeds.x != 0u) & (abs(share) > 0.0f));
    uint seed = asuint(asfloat(0x3b808081u) * float(more >> 24u));
    if (seeds.x == 0u) {
        uint a = 1013904223u + uint(int(10.0f * p.y.w)) * 2438952949u;
        uint b = 1013904223u + uint(int(10.0f * p.z.w)) * 2438952949u;
        uint c = ((a * b) + uint(int(10.0f * p.x.w)) * 2438952949u) + 1013904223u;
        uint d = (c * b) + a;
        uint e = (c * d) + b;
        seed = select((1u & seeds.y) == 1u, seeds.z, ((c >> 16u) ^ c) + (((d >> 16u) ^ d) * ((e >> 16u) ^ e)));
    }
    return seed;
}

// ---- What the draw says of the wind.

struct Scene {
    uint table;                 // Byte offset of the scene's descriptors.
    uint viewBits;
    uint eyeView;
    float3 origin;
    float reach, slope;         // Where the layers fade out, and how fast.
    float gain;
#ifdef FLUTTERS
    float2 breeze;              // From which wind to which the leaves flutter more.
#endif
    float tall;                 // How high the plant is, as its last layer says.
};

Scene sceneOf(uint sceneTable, uint recordView, uint constantsView, uint cameraView, uint eyeView, uint viewBits, uint kind)
{
    Scene s;
    s.table = sceneTable;
    s.viewBits = viewBits;
    s.eyeView = eyeView;
    ByteAddressBuffer camera = ResourceDescriptorHeap[buf(cameraView).slot];
    s.origin = camera.Load<float3>(cbv(cameraView).base + 192u);
    uint detail = descriptors.Load(sceneTable + DETAILS), kinds = descriptors.Load(sceneTable + KINDS);
    ByteAddressBuffer details = ResourceDescriptorHeap[buf(detail).slot];
    ByteAddressBuffer kindData = ResourceDescriptorHeap[buf(kinds).slot];
    uint kindBase = buf(kinds).base;
    s.reach = details.Load<float>(2032u + buf(detail).base) * kindData.Load<float>(min((kind + 52u) + kindBase, 0x7fffffc0u));
    s.slope = kindData.Load<float>(min((kind + 60u) + kindBase, 0x7fffffc0u));
    uint constants = descriptors.Load(constantsView);
    ByteAddressBuffer numbers = ResourceDescriptorHeap[buf(constants).slot];
    s.gain = numbers.Load<float>(cbv(constants).base + 72u);
#ifdef FLUTTERS
    s.breeze = numbers.Load<float2>(cbv(constants).base + 80u);
#endif
    ByteAddressBuffer records = ResourceDescriptorHeap[buf(recordView).slot];
    uint recordBase = buf(recordView).base;
    uint last = ((max(dimensions(records).x, recordBase) - recordBase) / 80u) + 0xffffffffu;
    s.tall = f16tof32(records.Load(min(last * 80u, 0x7fffffc0u - recordBase) + recordBase) >> 16u);
    return s;
}

float below1(float x) { return select(x >= 1.0f, asfloat(0x3f7fffffu), x); }
bool inside(float3 p) { return (abs(p.z) <= 0.5f) & ((abs(p.x) <= 0.5f) & (abs(p.y) <= 0.5f)); }
// As len2, with x in y's place.
float len2x(float3 v) { return mad(v.z, v.z, mad(v.y, v.y, v.x * v.x)); }
float farthest(float3 p) { return max(max(abs(p.x), abs(p.y)), abs(p.z)); }
float ratio(float d, float span) { return select(d == 0.0f, 0.0f, d * (1.0f / span)); }

// The translation normalizes the current frame and the last one in two ways, and both are kept.
// They differ in the sign of a zero and for lengths that are no normal number.
float3 scaled(float3 v, float r, bool before) { return before ? v * r : mul0(v, r); }
float inverse(float squared, bool before) { return rsqrt(before ? max(squared, LEAST) : squared); }

// How much of the layers is left at the instance's distance.
float fadeOf(float3 at, bool before, Scene scene)
{
    if (0.0f >= scene.reach)
        return 1.0f;
    ByteAddressBuffer eyes = ResourceDescriptorHeap[buf(scene.eyeView).slot];
    float3 away = at - eyes.Load<float3>(84u + buf(scene.eyeView).base);
    float left = -(sqrt(len2(away)) - scene.reach);
    float ramp = before ? mad(left, scene.slope, 1.0f) : left * scene.slope + 1.0f;
    SamplerState clamped = SamplerDescriptorHeap[65u];
    return 1.0f - curve.SampleLevel(clamped, saturate(ramp), 0.0f).z;
}

// The part of the first layer that the map under the instance leaves.
float shownOf(float3 at, bool before, Scene scene)
{
    uint tiles = descriptors.Load(scene.table + TILES);
    ByteAddressBuffer tileData = ResourceDescriptorHeap[buf(tiles).slot];
    uint tileBase = buf(tiles).base;
    float2 corner = tileData.Load<float2>(tileBase);
    // (As the driver does it: see `wayThen`.)
    float2 uv = 0.001953125f * (before ? at.xy - (scene.origin.xy + corner) : (at.xy - scene.origin.xy) - corner);
    float hidden = 0.0f;
    if (all(0.0f <= uv) && all(2.0f > uv)) {
        uint word = min(8u + (((uint(uv.y) << 1u) + uint(uv.x)) << 2u), 0x7fffffc0u - tileBase);
        Texture2D<float4> tile = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(tileData.Load(word + tileBase)))];
        SamplerState clamped = SamplerDescriptorHeap[65u];
        hidden = tile.SampleLevel(clamped, float2(below1(frac(uv.x)), 1.0f - below1(frac(uv.y))), 0.0f).y;
    }
    return 1.0f - hidden;
}

// ---- The wind of an instance.

// Bit 0 of the job: at the tip, for the plant as a whole. Bit 1: where it stood in the last frame.
static const uint TIP = 1u, THEN = 2u;

struct Wind {
    float4 way;                 // Along the instance's axes and normalized; w: how strong it is.
    float open;                 // How strong it is in the world.
};

#ifdef LAST_FRAME
#define EITHER(map, at) (last ? map##Then.SampleLevel(clamped, at, 0.0f) : map.SampleLevel(clamped, at, 0.0f))
#else
#define EITHER(map, at) map.SampleLevel(clamped, at, 0.0f)
#endif

Wind windOf(uint job, Place place, Scene scene)
{
    const bool tip = (job & TIP) != 0u, before = (job & THEN) != 0u;
    // At the tip even the last frame's place is in this frame's wind.
    const bool last = job == THEN;
    float3 p = mad(tip ? scene.tall : scene.tall * asfloat(0x3f4ccccdu), place.z.xyz, place.at) - scene.origin;

    SamplerState clamped = SamplerDescriptorHeap[64u];
    SamplerState repeated = SamplerDescriptorHeap[66u];
    // The last frame's wind stands behind this one's.
    const uint w = ((scene.viewBits & 3u) << 2u) + (last ? 680u : 0u);
    float2 power = windData.Load<float2>(92u + w);
    uint flags = windData.Load(140u + w);
    float strength = power.x * scene.gain;
    bool wide = ((flags >> 2u) & 1u) == 1u;

    float3 flow = 0.0f;         // The wind,
    float covered = 0.0f;       // how much of it the grids say,
    float mixed = 0.0f;         // and how much of it the finer one.
    {
        float3 corner = windData.Load<float3>((wide ? 488u : 296u) + w);
        float3 size = windData.Load<float3>((wide ? 524u : 332u) + w);
        float unit = windData.Load<float>((wide ? 540u : 348u) + w);
        float3 cell = size * (p - corner);
        float3 middle = mad(cell, unit, -0.5f);
        if (inside(middle)) {
            covered = saturate((wide ? -10.0f : -5.0f) * (-0.5f + farthest(middle)));
            float3 spot = unit * cell;
            if (wide) {
                float4 found = EITHER(wideFlow, spot);
                flow = found.xyz;
                mixed = saturate(found.w * strength);
            } else {
                flow = EITHER(nearFlow, spot).xyz;
                if ((((flags >> 1u) & 1u) == 1u) & (0.0f < strength)) {
                    float rough = turbulence.SampleLevel(clamped, spot, 0.0f).x;
                    float bound = 2.0f - power.y;
                    float speed = mad(-sqrt(len2(flow)), 1.0f / windData.Load<float>(372u + w), bound);
                    float a = log2(1.0f - rough);
                    float b = 1.0f / min(max(speed, MILLI), 1.0f);
                    mixed = saturate((1.0f - exp2(select((a == 0.0f) | (b == 0.0f), 0.0f, a * b))) * strength);
                }
            }
        }
    }
    if (0.0f < mixed) {
        float scale = windData.Load<float>(292u + w);
        float3 corner = windData.Load<float3>(584u + w);
        float3 size = windData.Load<float3>(620u + w);
        float unit = windData.Load<float>(636u + w);
        float3 spot = unit * (size * (p - corner));
        float3 found = scale * EITHER(fineFlow, spot).xyz;
        flow = mad(found - flow, mixed, flow);
        covered = 1.0f;
    }
    if (1.0f > covered) {
        float3 corner = windData.Load<float3>(392u + w);
        float unit = windData.Load<float>(444u + w);
        float3 size = windData.Load<float3>(428u + w);
        float3 cell = unit * (p - corner);
        float3 middle = mad(cell, size, -0.5f);
        if (inside(middle)) {
            float3 spot = size * cell;
            float3 found = EITHER(midFlow, spot).xyz;
            float4 base = windData.Load<float4>(160u + w);
            float2 range = windData.Load<float2>(176u + w);
            float held = windData.Load<float>(288u + w);
            float speed = mad(range.y - range.x, saturate(base.w * p.z), range.x);
            float3 rest = mad(-speed, base.xyz, flow);
            float3 more = mad(-speed, base.xyz, found);
            flow = mad(mad(-more, held, rest), covered, mad(held, more, base.xyz * speed));
            covered = saturate(-10.0f * (-0.5f + farthest(middle)));
        }
    }
    if (0.0f == mixed) {
        const bool partly = 1.0f > covered;
        if (partly | !wide) {
            float4 waves = windData.Load<float4>(184u + w);
            float3 swell = windData.Load<float3>(200u + w);
            float3 swells = windData.Load<float3>(212u + w);
            uint count = windData.Load(284u + w);
            float3 push = 0.0f, way = 0.0f;
            if (count != 0u) {
                float3 swollen = swells * swellMap.SampleLevel(repeated, swell.z * (p.xy - swell.xy), 0.0f).xyz;
                float3 wave = waveMap.SampleLevel(repeated, waves.z * (p.xy - waves.xy), 0.0f).xyz;
                float2 lean = waves.w * mad(wave.xy, 2.0f, -1.0f);
                float squared = len2(wave);
                float3 heading = select(MILLI < squared, scaled(wave, inverse(squared, before), before), 0.0f);
#ifdef LAST_FRAME
                const uint oldView = last ? descriptors.Load(scene.table + GUSTS_THEN) : 0u;
#endif
                // At most 256 records from the first on. The last dword including the view shift is below 16 KiB.
                uint gust = 0u;
                [loop] do {
                    float4 r0, r1, r2;
                    float2 r3;
#ifdef LAST_FRAME
                    if (last) {
                        uint o = gust * 60u + buf(oldView).base;
                        ByteAddressBuffer previousGusts = ResourceDescriptorHeap[NonUniformResourceIndex(buf(oldView).slot)];
                        r0 = previousGusts.Load<float4>(o);
                        r1 = previousGusts.Load<float4>(o + 16u);
                        r2 = previousGusts.Load<float4>(o + 32u);
                        r3 = previousGusts.Load<float2>(o + 52u);
                    } else
#endif
                    {
                        uint o = gust * 60u + ((scene.viewBits >> 26u) & 12u);
                        r0 = gusts.Load<float4>(o);
                        r1 = gusts.Load<float4>(o + 16u);
                        r2 = gusts.Load<float4>(o + 32u);
                        r3 = gusts.Load<float2>(o + 52u);
                    }
                    float3 q = p - r0.xyz;
                    q.xy = q.xy + lean;
                    float along = mad(r0.w, q.x, r1.x * q.y);
                    float across = mad(r2.w, q.z, mad(r2.y, q.x, r2.z * q.y));
                    float3 sampled = gustMap.SampleLevel(repeated, float2(r3.x * across, r3.x * mad(-r1.y, q.z, -along)), 0.0f).xyz;
                    float3 blow = (r3.y * swollen) * sampled;
                    float3 blown = blow * heading;
                    if (!before)
                        blown.z = select(blow.z == 0.0f, 0.0f, blown.z);
                    push = max(push, blown);
                    float3 to = float3(r1.zw, r2.x);
                    way = select(abs(to) > abs(way), to, way);
                    ++gust;
                } while (!((gust >= count) | (gust >= 256u)));
            }
            flow = mad((push.y + push.x) + push.z, way, flow);
        }
        if (partly) {
            Texture2D<float4> ground = ResourceDescriptorHeap[min(descriptors.Load(scene.table + GROUND) & 0xfffffffu, 999999u)];
            uint2 last2 = dimensions(ground).xy - 1u;
            uint packed = ((last2.x >> 2u) & 0x3fffu) | (last2.y << 14u);
            float2 range = windData.Load<float2>(176u + w);
            float3 corner = windData.Load<float3>(236u + w);
            float3 size = windData.Load<float3>(256u + w);
            float3 rise = windData.Load<float3>(268u + w);
            uint count = windData.Load(w);
            float4 base = windData.Load<float4>(160u + w);
            float2 uv = float2(size.y * (p.x - corner.x), mad(-(p.y - corner.y), size.z, 1.0f));
            float4 near = ground.GatherRed(nearest, uv);
            float2 texels = float2(float(int((((last2.x & 3u) | (packed << 2u)) & 65535u) + 1u)), float(int(((packed >> 14u) & 0xffffu) + 1u)));
            float2 part = frac(mad(texels, uv, -0.5f));
            part = float2(below1(part.x), below1(part.y));
            float speed = mad(range.y - range.x, saturate(base.w * p.z), range.x);
            float3 still = base.xyz * speed;
            float left = near.x - near.w, upper = near.z - near.w;
            float row = mad(upper, part.x, near.w);
            float twice = rise.y + rise.y;
            float3 normal = float3(
                twice * mad(mad(rise.z, near.y, mad(-rise.z, upper, -(rise.z * near.x))), part.y, rise.z * upper),
                (rise.x * -2.0f) * mad(rise.z * ((near.y - near.z) - left), part.x, rise.z * left),
                twice * (rise.x + rise.x));
            float level = mad(size.x, mad(mad(near.y - near.x, part.x, near.x) - row, part.y, row), corner.z);
            float r = inverse(len2(normal), before);
            normal = scaled(float3(normal.xy, -normal.z), r, before);

            float3 volume = 0.0f;
            // The last frame's volumes stand behind the current ones, of which its count says how many.
            const uint first = last ? count : 0u;
            if (last ? count < (count << 1u) : count != 0u) {
                float over = p.z - level, under = level - p.z;
                const uint shift = (scene.viewBits >> 28u) & 12u, limit = 0x7fffffc0u - shift;
                uint n = 0u;
                [loop] do {
                    uint o = min((first + n) * 144u, limit) + shift;
                    float3 corner3 = volumes.Load<float3>(o);
                    float2 size2 = volumes.Load<float2>(o + 24u);
                    float4 ends = volumes.Load<float4>(o + 36u);
                    float3 edge = volumes.Load<float3>(o + 52u);
                    float3 dark = volumes.Load<float3>(o + 64u);
                    float3 span = volumes.Load<float3>(o + 80u);
                    float3 lowest = volumes.Load<float3>(o + 96u);
                    float3 most = volumes.Load<float3>(o + 112u);
                    float4 how = volumes.Load<float4>(o + 128u);
                    uint form = asuint(how.z);
                    Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(asuint(how.w)))];
                    float2 at2 = float2(size2.x * (p.x - corner3.x), mad(-(p.y - corner3.y), size2.y, 1.0f));
                    float3 blow = map.SampleLevel(clamped, at2, how.y * (p.z - corner3.z)).xyz;
                    blow = mad(saturate((blow - dark) * span), most, lowest);
                    if ((form == 1u) | (form == 2u)) {
                        float squared = mad(blow.x, blow.x, blow.y * blow.y);
                        if (form == 2u)
                            squared = mad(blow.z, blow.z, squared);
                        float s = select(TENTH_MILLI < squared, rsqrt(squared), 0.0f);
                        float3 unit = mul0(blow, s);
                        blow = float3(unit.xy, form == 2u ? unit.z : blow.z);
                    }
                    float top = saturate((over - edge.y) * edge.z);
                    float bottom = saturate((ends.w + under) * edge.x);
                    float amount = how.x * select(1.0f > top, 1.0f, 0.0f);
                    float level2 = select(0.0f < top, ends.y * top, ends.x * bottom);
                    volume = float3(mad(level2 * blow.xy, amount, volume.xy), mad((ends.z * blow.z) * (1.0f - max(top, bottom)), amount, volume.z));
                    ++n;
                } while (!((n == count) | (n >= 256u)));
            }
            float3 sum = volume + still;
            float into = -mad(normal.z, sum.z, mad(normal.x, sum.x, normal.y * sum.y));
            float3 slid = mad(normal, into, sum);
            float squared = len2(slid);
            float3 bent = select(MILLI < squared, scaled(slid, inverse(squared, before), before) * sqrt(len2x(sum)), 0.0f) - sum;
            float3 low = windData.Load<float3>(224u + w);
            float much = low.z * saturate((low.x + (level - p.z)) * low.y);
            float3 lower = mad(much, bent, sum);
            flow = mad(flow - lower, covered, lower);
        }
    }

    flow = windData.Load<float>(280u + w) * flow;
    float3 local = float3(mad(place.x.z, flow.z, mad(place.x.y, flow.y, flow.x * place.x.x)),
                          mad(place.y.z, flow.z, mad(place.y.y, flow.y, flow.x * place.y.x)),
                          mad(place.z.z, flow.z, mad(place.z.y, flow.y, flow.x * place.z.x)));
    float3 lengths = float3(len2(place.x.xyz), len2(place.y.xyz), len2(place.z.xyz));
    local = select(0.0f < lengths, select(local == 0.0f, 0.0f, rsqrt(lengths) * local), 0.0f);
    float squared = len2x(local);
    float full = sqrt(squared);
    Wind found;
    found.way = float4(select(TENTH_MILLI < full, scaled(local, inverse(squared, before), before), 0.0f), full);
    found.open = sqrt(len2(flow));
    return found;
}

// ---- The layers a plant sways in.

// Three numbers of 24 bits stirred with each other.
uint3 stirred(uint3 v)
{
    v.x += (v.y & MASK) * (v.z & MASK);
    v.y += (v.x & MASK) * (v.z & MASK);
    v.z += (v.x & MASK) * (v.y & MASK);
    v ^= v >> 12u;
    v.x = (v.y * (v.z & MASK) + v.x) & MASK;
    v.y = (v.x * (v.z & MASK) + v.y) & MASK;
    v.z = (v.x * v.y + v.z) & MASK;
    return v;
}
uint3 drawn(uint3 s) { return (s & MASK) * 12616645u + 1013904223u; }

// Where the noise starts for an instance, and the first seed of its layers: numbers of 24 bits.
uint3 seedsOf(uint seed)
{
    uint3 v;
    v.x = (seed & MASK) * 12616645u + 1013904223u;
    v.y = 12616645u * (v.x & MASK) + 1013904223u;
    v.z = 12616645u * (((v.x & MASK) * 12616645u + 1289706101u) & MASK) + 1013904223u;
    return stirred(v);
}

struct Layer {
    uint4 head;                 // Count, kind and length; the layers below; where it ends and how strong it is.
    uint3 ramps;                // Of the wind, the time and the noise, each from and to as halves.
    float scale;
    float3 a, b;
    float3 pivot, axis;
};

Layer layerAt(ByteAddressBuffer records, uint at)
{
    Layer l;
    l.head = records.Load4(at);
    uint4 w = records.Load4(at + 16u);
    l.ramps = w.xyz;
    l.scale = asfloat(w.w);
    float4 v0 = records.Load<float4>(at + 32u), v1 = records.Load<float4>(at + 48u), v2 = records.Load<float4>(at + 64u);
    l.a = v0.xyz;
    l.b = float3(v0.w, v1.xy);
    l.pivot = float3(v1.zw, v2.x);
    l.axis = v2.yzw;
    return l;
}

struct Basis { float3 x, y, z; };
float3 turned(Basis b, float3 v) { return mad(v.z, b.z, mad(v.y, b.y, v.x * b.x)); }
float3 across(float3 a, float3 b) { return mad(b.zxy, a.yzx, -(b.yzx * a.zxy)); }
float along(float3 v, float3 w) { return mad(v.z, w.z, mad(v.x, w.x, v.y * w.y)); }

uint2 scatter(uint seed)
{
    uint b = 12616645u * (seed & MASK) + 1013904223u;
    uint c = 12616645u * (b & MASK) + 1013904223u;
    uint d = 12616645u * (c & MASK) + b;
    uint e = 12616645u * (d & MASK) + c;
    uint f = (e >> 12u) ^ e;
    uint g = 12616645u * (f & MASK) + ((d >> 12u) ^ d);
    uint h = 12616645u * (g & MASK) + f;
    return uint2((g >> 12u) ^ g, (MASK & h) ^ (h >> 12u));
}

// Multiples of 2^-23 below one: no length here is so small that the two ways to normalize differ.
float2 headingOf(uint2 n)
{
    float2 d = mad(asfloat(0x34000000u), float2(n), -1.0f);
    return mul0(d, rsqrt(mad(d.x, d.x, d.y * d.y)));
}

// A walk through the noise: from where, and in which direction the time leads.
struct Walk { float2 from, to; uint next; };
Walk walkOf(uint seed, float2 start)
{
    Walk w;
    uint2 first = scatter(seed);
    uint2 second = scatter(first.x);
    w.from = FULL * (float2(uint2(first.x & MASK, first.y)) + start);
    w.to = headingOf(uint2(second.x & MASK, second.y));
    w.next = second.x;
    return w;
}

float rampOf(uint range, float x)
{
    float from = f16tof32(range);
    return ratio(x - from, f16tof32(range >> 16u) - from);
}

struct Bend { float turnNow, turnThen, way, wayThen; };
Bend bendOf(uint head, float t)
{
    Bend b;
    float4 k = asfloat(bends[(head >> 8u) & 7u]);
    float tt = t * t;
    float turn = mad(tt, k.w, k.z) * t;
    b.turnThen = turn * (1.0f / max(TENTH_MILLI, f16tof32(head >> 16u)));
    b.turnNow = select(turn == 0.0f, 0.0f, b.turnThen);
    b.way = mad(k.y, tt * tt, tt * k.x);
    // The translation leaves the last frame's sums and products to the driver. NVIDIA's (621.14) takes this
    // one apart like that, and `shownOf` has another. So written, both programs hand on the same bits.
    b.wayThen = tt * mad(k.y, tt, k.x);
    return b;
}

float2 pushOf(float3 a, float3 b, float3 wind, float amount, float scale, uint range, float2 from, float2 to)
{
    float least = f16tof32(range);
    float level = mad(amount, f16tof32(range >> 16u) - least, least);
    return mad(float2(along(a, wind), along(b, wind)), amount * scale, mad((to - from) * 2.0f, amount, mad(from, 2.0f, -1.0f)) * level);
}

float3 shiftOf(float3 a, float3 b, float3 c, float2 turn, float2 way)
{
    float2 l = mad(turn, turn, 1.0f), r = rsqrt(l);
    float2 s = select(MILLI < abs(turn), select(way == 0.0f, 0.0f, way * (1.0f / turn)) * (-1.0f + sqrt(l)), 0.0f);
    float3 g = mad(s.x, c, -(way.x * a));
    return mad(-mad(s.y, c, -(way.y * b)), r.y, -mul0(g, r.x));
}

Basis turnOf(float3 a, float3 b, float3 c, float2 turn, bool before)
{
    Basis n;
    n.x = mad(c, -turn.x, a);
    n.y = mad(c, -turn.y, b);
    n.z = mad(turn.y, b, mad(turn.x, a, c));
    n.x = scaled(n.x, inverse(len2(n.x), before), before);
    n.y = scaled(n.y, inverse(len2(n.y), before), before);
    n.z = scaled(n.z, inverse(len2(n.z), before), before);
    return n;
}

// The wind of an instance as its vertices want it: at the height of the layers and at the tip, how much
// of the first layer is shown, how much of the layers is left and how much the leaves flutter.
struct Swayed {
    uint3 seeds;
    float4 now, tipNow;
    float shownNow, fadeNow, stirNow;
#ifdef LAST_FRAME
    float4 then, tipThen;
    float shownThen, fadeThen, stirThen;
#endif
};

// How far it takes a vertex.
struct Shifts {
    float3 now;
#ifdef LAST_FRAME
    float3 then;
#endif
};

// The layers below the vertex's own one after the other, and then that.
Shifts layersOf(float3 place, uint number, Swayed wind, uint recordView, uint sceneTable)
{
    const float2 start = float2(wind.seeds.xy & MASK);
    SamplerState clamped = SamplerDescriptorHeap[65u], repeated = SamplerDescriptorHeap[67u];
    uint recordBase = buf(recordView).base;
    ByteAddressBuffer records = ResourceDescriptorHeap[buf(recordView).slot];
    uint timeView = descriptors.Load(sceneTable + TIMES);
    ByteAddressBuffer times = ResourceDescriptorHeap[buf(timeView).slot];
    const float2 phases = times.Load<float2>(1544u + buf(timeView).base) * PER_TURN;

    const uint ownAt = min(number * 80u, 0x7fffffc0u - recordBase) + recordBase;
    const uint4 ownHead = records.Load4(ownAt);
    const uint count = ownHead.x & 255u;
    Shifts s;
    s.now = 0.0f;
    Basis now;
    now.x = float3(1, 0, 0);
    now.y = float3(0, 1, 0);
    now.z = float3(0, 0, 1);
#ifdef LAST_FRAME
    s.then = 0.0f;
    Basis then = now;
#endif
    uint seed = asuint(FULL * float(wind.seeds.z));
    uint link = ownHead.y;
    [loop] for (uint n = 0u; n < count; ++n) {
        const uint below = 255u & link;
        const uint at = below * 80u + recordBase;
        uint4 head = records.Load4(at);
        uint4 ramps = records.Load4(at + 16u);
        float4 v0 = records.Load<float4>(at + 32u);
        float2 v1 = records.Load<float2>(at + 48u);
        // It ends where the next one says.
        float t = f16tof32(ownHead.w);
        if (n + 1u < count) {
            link = select(n == 3u, ownHead.z, link >> 8u);
            t = f16tof32(records.Load((255u & link) * 80u + 12u + recordBase));
        }
        Walk walk = walkOf(seed + below, start);
        seed = walk.next;
        Bend bend = bendOf(head.x, t);
        float2 speeds = float2(f16tof32(ramps.y), f16tof32(ramps.y >> 16u)) * CENTI;
        float strong = f16tof32(head.w >> 16u);
        float2 stepNow = speeds * phases.x;
        float amountNow = (strong * wind.fadeNow) * curve.SampleLevel(clamped, saturate(rampOf(ramps.x, wind.now.w)), 0.0f).x;
        float2 now0 = noise.SampleLevel(repeated, mad(stepNow.x, walk.to, walk.from), 0.0f).xy;
        float2 now1 = noise.SampleLevel(repeated, mad(stepNow.y, walk.to, walk.from), 0.0f).xy;
#ifdef LAST_FRAME
        float2 stepThen = speeds * phases.y;
        float amountThen = (strong * wind.fadeThen) * curve.SampleLevel(clamped, saturate(rampOf(ramps.x, wind.then.w)), 0.0f).x;
        float2 then0 = noise.SampleLevel(repeated, mad(stepThen.x, walk.to, walk.from), 0.0f).xy;
        float2 then1 = noise.SampleLevel(repeated, mad(stepThen.y, walk.to, walk.from), 0.0f).xy;
#endif
        {
            float3 a = turned(now, v0.xyz), b = turned(now, float3(v0.w, v1)), c = across(a, b);
            float2 push = pushOf(a, b, wind.now.xyz, amountNow, asfloat(ramps.w), ramps.z, now0, now1);
            float2 turn = bend.turnNow * push;
            s.now = mad(shiftOf(a, b, c, turn, bend.way * push), select(n == 0u, wind.shownNow, 1.0f), s.now);
            now = turnOf(a, b, c, turn, false);
        }
#ifdef LAST_FRAME
        {
            float3 a = turned(then, v0.xyz), b = turned(then, float3(v0.w, v1)), c = across(a, b);
            float2 push = pushOf(a, b, wind.then.xyz, amountThen, asfloat(ramps.w), ramps.z, then0, then1);
            float2 turn = bend.turnThen * push;
            s.then = mad(shiftOf(a, b, c, turn, bend.wayThen * push), select(n == 0u, wind.shownThen, 1.0f), s.then);
            then = turnOf(a, b, c, turn, true);
        }
#endif
    }
    {
        // The layer the vertex itself is on.
        const Layer own = layerAt(records, ownAt);
        Walk walk = walkOf(seed + number, start);
        Bend bend = bendOf(own.head.x, saturate(along(place - own.pivot, own.axis)));
        float2 speeds = float2(f16tof32(own.ramps.y), f16tof32(own.ramps.y >> 16u)) * CENTI;
        float strong = f16tof32(own.head.w >> 16u);
        float2 stepNow = speeds * phases.x;
        float amountNow = (strong * wind.fadeNow) * curve.SampleLevel(clamped, saturate(rampOf(own.ramps.x, wind.now.w)), 0.0f).x;
        float2 now0 = noise.SampleLevel(repeated, mad(stepNow.x, walk.to, walk.from), 0.0f).xy;
        float2 now1 = noise.SampleLevel(repeated, mad(stepNow.y, walk.to, walk.from), 0.0f).xy;
#ifdef LAST_FRAME
        float2 stepThen = speeds * phases.y;
        float amountThen = (strong * wind.fadeThen) * curve.SampleLevel(clamped, saturate(rampOf(own.ramps.x, wind.then.w)), 0.0f).x;
        float2 then0 = noise.SampleLevel(repeated, mad(stepThen.x, walk.to, walk.from), 0.0f).xy;
        float2 then1 = noise.SampleLevel(repeated, mad(stepThen.y, walk.to, walk.from), 0.0f).xy;
#endif
        {
            float3 a = turned(now, own.a), b = turned(now, own.b), c = across(a, b);
            float2 push = pushOf(a, b, wind.now.xyz, amountNow, own.scale, own.ramps.z, now0, now1);
            s.now = mad(shiftOf(a, b, c, bend.turnNow * push, bend.way * push), select(count == 0u, wind.shownNow, 1.0f), s.now);
        }
#ifdef LAST_FRAME
        {
            float3 a = turned(then, own.a), b = turned(then, own.b), c = across(a, b);
            float2 push = pushOf(a, b, wind.then.xyz, amountThen, own.scale, own.ramps.z, then0, then1);
            s.then = mad(shiftOf(a, b, c, bend.turnThen * push, bend.wayThen * push), select(count == 0u, wind.shownThen, 1.0f), s.then);
        }
#endif
    }
    return s;
}

// Far away the plant bends as a whole, as its last record says. Both frames take this one's time.
float3 wholeOf(float3 place, uint3 seeds, float4 wind, bool before, uint recordView, uint sceneTable)
{
    SamplerState repeated = SamplerDescriptorHeap[67u];
    uint recordBase = buf(recordView).base;
    ByteAddressBuffer records = ResourceDescriptorHeap[buf(recordView).slot];
    uint timeView = descriptors.Load(sceneTable + TIMES);
    ByteAddressBuffer times = ResourceDescriptorHeap[buf(timeView).slot];
    const float phase = times.Load<float>(1544u + buf(timeView).base) * PER_TURN;
    uint last = ((max(dimensions(records).x, recordBase) - recordBase) / 80u) + 0xffffffffu;
    const Layer whole = layerAt(records, min(last * 80u, 0x7fffffc0u - recordBase) + recordBase);
    Walk walk = walkOf(last + asuint(FULL * float(seeds.z)), float2(seeds.xy & MASK));
    Bend bend = bendOf(whole.head.x, saturate(along(place - whole.pivot, whole.axis)));
    float2 steps = (float2(f16tof32(whole.ramps.y), f16tof32(whole.ramps.y >> 16u)) * CENTI) * phase;
    float2 from = noise.SampleLevel(repeated, mad(steps.x, walk.to, walk.from), 0.0f).xy;
    float2 to = noise.SampleLevel(repeated, mad(steps.y, walk.to, walk.from), 0.0f).xy;
    float amount = f16tof32(whole.head.w >> 16u) * saturate(rampOf(whole.ramps.x, wind.w));
    float2 push = pushOf(whole.a, whole.b, wind.xyz, amount, whole.scale, whole.ramps.z, from, to);
    return shiftOf(whole.a, whole.b, across(whole.a, whole.b), (before ? bend.turnThen : bend.turnNow) * push, (before ? bend.wayThen : bend.way) * push);
}

// ---- The leaves.

// How much they flutter in a wind.
float stirOf(float open, Scene scene)
{
#ifdef FLUTTERS
    SamplerState clamped = SamplerDescriptorHeap[65u];
    return curve.SampleLevel(clamped, saturate(ratio(open - scene.breeze.x, scene.breeze.y - scene.breeze.x)), 0.0f).y;
#else
    return 0.0f;
#endif
}

float3 shakeOf(float3 from, float3 to, float amount, float size, float3 least, float3 most)
{
    float3 s = size * mad(amount, (to - from) * 2.0f, mad(from, 2.0f, -1.0f));
    return s * mad(amount, most - least, least);
}

// They shake along the vertex's three directions, by its colour: green says how it differs from its
// neighbours, blue how much it moves. Added to what the layers do.
Shifts flutterOf(Shifts s, float green, float blue, float3 tangent, float3 bitangent, float3 normal, Swayed wind, uint constantsView, uint sceneTable)
{
    SamplerState repeated = SamplerDescriptorHeap[67u];
    uint numbersView = descriptors.Load(constantsView), timeView = descriptors.Load(sceneTable + TIMES);
    ByteAddressBuffer numbers = ResourceDescriptorHeap[buf(numbersView).slot], times = ResourceDescriptorHeap[buf(timeView).slot];
    const float2 speeds = CENTI * numbers.Load<float2>(cbv(numbersView).base + 88u);
    const float4 k96 = numbers.Load<float4>(cbv(numbersView).base + 96u);
    const float3 k112 = numbers.Load<float3>(cbv(numbersView).base + 112u);
    const float3 least = float3(k96.xz, k112.x), most = float3(k96.yw, k112.y);
    const float2 phases = times.Load<float2>(1544u + buf(timeView).base) * PER_TURN;
    uint3 first = stirred(drawn(uint3(asuint(FULL * float2(wind.seeds.xy & MASK)), asuint(green))));
    uint3 second = stirred(drawn(first));
    const float2 from = FULL * float2(first.xy), to = headingOf(second.xy);
    const float size = CENTI * blue;
    const float2 stepNow = speeds * mad(k112.z, blue, phases.x);
    const float3 now0 = noise.SampleLevel(repeated, mad(to, stepNow.x, from), 0.0f).xyz;
    const float3 now1 = noise.SampleLevel(repeated, mad(to, stepNow.y, from), 0.0f).xyz;
#ifdef LAST_FRAME
    const float2 stepThen = speeds * mad(k112.z, blue, phases.y);
    const float3 then0 = noise.SampleLevel(repeated, mad(to, stepThen.x, from), 0.0f).xyz;
    const float3 then1 = noise.SampleLevel(repeated, mad(to, stepThen.y, from), 0.0f).xyz;
#endif
    const float3 a = shakeOf(now0, now1, saturate(wind.stirNow * wind.fadeNow), size, least, most);
    s.now = mad(a.z, normal, mad(a.x, tangent, mad(a.y, bitangent, s.now)));
#ifdef LAST_FRAME
    const float3 b = shakeOf(then0, then1, saturate(wind.stirThen * wind.fadeThen), size, least, most);
    s.then = mad(b.z, normal, mad(b.x, tangent, mad(b.y, bitangent, s.then)));
#endif
    return s;
}

// ---- Who works out what.

// What the first lanes of a group hand on for its instances. A card holds few mesh groups at a time, and
// what they share takes from the room for their outputs: 49152 bytes for both on a pair of clusters of an
// RTX 4080. So not every group shares: with eight instances the programs that hand on 30 values would keep
// two groups there, not three.
#ifndef SHARERS
#define SHARERS 4u
#endif
static const uint PLACES = SHARERS;
#ifdef LAST_FRAME
static const uint JOBS = 4u;
#else
static const uint JOBS = 2u;
#endif
static const uint WINDY = 0x80000000u;
groupshared float4 sharedWinds[PLACES * JOBS];
groupshared float sharedWeights[PLACES * JOBS];     // Shown at the height of the layers, left at the tip.
#ifdef FLUTTERS
groupshared float sharedStirs[PLACES * JOBS / 2u];
#endif
groupshared uint3 sharedSeeds[PLACES];
// How many vertices and triangles the group has. Form 0 lets each wave say it for itself, and where they
// disagree a card may hang. They do so only for a group of pieces of several sizes, whose triangles form 0
// takes from the wrong piece as well. Here the first lane speaks for all.
groupshared uint2 sharedCounts;

struct Standing {
    Place now;
#ifdef LAST_FRAME
    Place then;
#endif
    uint seed;
    bool windy;                 // As far as the instance decides.
};

// Job `job` of the instance at place `slot` of the group.
void shareWind(uint slot, uint job, Standing it, Scene scene)
{
    if (job == 0u)
        sharedSeeds[slot] = seedsOf(it.seed) | uint3(it.windy ? WINDY : 0u, 0u, 0u);
    if (!it.windy)
        return;
    const bool tip = (job & TIP) != 0u, before = (job & THEN) != 0u;
    Place place = it.now;
#ifdef LAST_FRAME
    if (before)
        place = it.then;
#endif
    float weight;
    if (tip)
        weight = fadeOf(place.at, before, scene);
    else
        weight = shownOf(place.at, before, scene);
    sharedWeights[slot * JOBS + job] = weight;
    // Where the layers do not fade nobody asks for the wind at the tip.
    Wind wind = (Wind)0;
    if (!tip || 1.0f > weight)
        wind = windOf(job, place, scene);
    sharedWinds[slot * JOBS + job] = wind.way;
#ifdef FLUTTERS
    if (!tip)
        sharedStirs[(slot * JOBS + job) >> 1u] = stirOf(wind.open, scene);
#endif
}

Swayed sharedWind(uint slot)
{
    const uint k = slot * JOBS;
    Swayed s;
    s.seeds = sharedSeeds[slot];
    s.now = sharedWinds[k];
    s.tipNow = sharedWinds[k + TIP];
    s.shownNow = sharedWeights[k];
    s.fadeNow = sharedWeights[k + TIP];
#ifdef FLUTTERS
    s.stirNow = sharedStirs[k >> 1u];
#endif
#ifdef LAST_FRAME
    s.then = sharedWinds[k + THEN];
    s.tipThen = sharedWinds[k + (TIP | THEN)];
    s.shownThen = sharedWeights[k + THEN];
    s.fadeThen = sharedWeights[k + (TIP | THEN)];
    s.stirThen = sharedStirs[(k + THEN) >> 1u];
#endif
    return s;
}

// What the layers do to a vertex, and the plant as a whole where they fade out.
Shifts swayedBy(Swayed wind, float3 place, uint number, uint recordView, uint sceneTable)
{
    Shifts s = layersOf(place, number, wind, recordView, sceneTable);
#ifdef LAST_FRAME
    const float2 fade = float2(wind.fadeNow, wind.fadeThen);
#else
    const float fade = wind.fadeNow;
#endif
    if (any(1.0f > fade)) {
        const float3 now = wholeOf(place, wind.seeds, wind.tipNow, false, recordView, sceneTable);
        if (1.0f > wind.fadeNow)
            s.now = mad(s.now - now, wind.fadeNow, now);
#ifdef LAST_FRAME
        const float3 then = wholeOf(place, wind.seeds, wind.tipThen, true, recordView, sceneTable);
        if (1.0f > wind.fadeThen)
            s.then = mad(s.then - then, wind.fadeThen, then);
#endif
    }
    return s;
}

// The same for a lane that works for its own vertex alone. First the plant as a whole: then the walk has
// no wind to keep but its own. Each frame has its own question, for a pixel program that does not ask for
// the last one. `wind` is what the leaves want of it.
Shifts swayedAlone(Standing it, Scene scene, float3 place, uint number, uint recordView, uint sceneTable, out Swayed wind)
{
    wind = (Swayed)0;
    wind.seeds = seedsOf(it.seed);
    wind.fadeNow = fadeOf(it.now.at, false, scene);
    float3 now = 0.0f;
    if (1.0f > wind.fadeNow)
        now = wholeOf(place, wind.seeds, windOf(TIP, it.now, scene).way, false, recordView, sceneTable);
#ifdef LAST_FRAME
    wind.fadeThen = fadeOf(it.then.at, true, scene);
    float3 then = 0.0f;
    if (1.0f > wind.fadeThen)
        then = wholeOf(place, wind.seeds, windOf(TIP | THEN, it.then, scene).way, true, recordView, sceneTable);
    const Wind old = windOf(THEN, it.then, scene);
    wind.then = old.way;
    wind.stirThen = stirOf(old.open, scene);
    wind.shownThen = shownOf(it.then.at, true, scene);
#endif
    const Wind fresh = windOf(0u, it.now, scene);
    wind.now = fresh.way;
    wind.stirNow = stirOf(fresh.open, scene);
    wind.shownNow = shownOf(it.now.at, false, scene);
    Shifts s = layersOf(place, number, wind, recordView, sceneTable);
    if (1.0f > wind.fadeNow)
        s.now = mad(s.now - now, wind.fadeNow, now);
#ifdef LAST_FRAME
    if (1.0f > wind.fadeThen)
        s.then = mad(s.then - then, wind.fadeThen, then);
#endif
    return s;
}
