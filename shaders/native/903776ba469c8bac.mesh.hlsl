// BINDS: 6dcbfb955968451d
// Form 0. Numbered values follow the unmasked DXIL listing.
// Build with -Gis and restore explicit FMad contraction as in build_gbuffer.py.
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 903776ba469c8bac.mesh.dxil shaders/native/903776ba469c8bac.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
//
// The wind is the same for all vertices of an instance. The translated program works it out in every
// lane, up to four times one after the other: at the height of the layers and at the tip, now and in
// the last frame. Here four lanes take one of the four each and share what they find with the group.
// The layers of both frames are then walked together: they read the same records and hash the same
// numbers, and only the wind, the time and the fade differ. What the walk does not need is read behind
// it. After EngineHook's ray_jobs and late_lines.
#include "gbuffer_words.hlsli"

cbuffer CB0 : register(b0, space0) { uint4 root[5]; };
SamplerState smp0 : register(s0, space0);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer vertexData : register(t3, space1);
ByteAddressBuffer windData : register(t128, space1);
ByteAddressBuffer gusts : register(t1, space2);
ByteAddressBuffer volumes : register(t0, space2);
ByteAddressBuffer previousGusts : register(t2, space2);

// How far a layer bends along its length t, by its kind: the turn is (a.w t t + a.z) t, the way
// is a.y t^4 + a.x t t.
static const uint4 bends[8] = {
    uint4(0x3e633333u, 0x3f41080bu, 0x3ee33333u, 0x4041080bu), uint4(0x3eaa4a8cu, 0x3ecc3fc4u, 0x3f2a4a8cu, 0x3fcc3fc4u),
    uint4(0x3ebfc7c5u, 0x3e0488c6u, 0x3f3fc7c5u, 0x3f0488c6u), uint4(0x3ebac92au, 0x3cc955b4u, 0x3f3ac92au, 0x3dc955b4u),
    uint4(0x3e99999au, 0x00000000u, 0x3f19999au, 0x00000000u), uint4(0x3e6147aeu, 0xbc23d70au, 0x3ee147aeu, 0xbd23d70au),
    uint4(0x3df5c28fu, 0xbca3d70au, 0x3e75c28fu, 0x3da3d70au), uint4(0x00000000u, 0x00000000u, 0x00000000u, 0x00000000u),
};

// Use 16-bit limbs for mulhi so this shader needs no 64-bit capability.
uint mulHigh(uint a, uint b)
{
    uint lo = a & 65535u, hi = a >> 16u;
    uint x = b & 65535u, y = b >> 16u;
    uint carry = hi * x + ((lo * x) >> 16u);
    return hi * y + (carry >> 16u) + (((carry & 65535u) + lo * y) >> 16u);
}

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

// What stands at a place of the draw: a piece of the mesh and an instance. A packed draw also says
// how many places it has.
struct Piece { uint meshlet, instance, places; };

Piece pieceOf(uint groupSlot, bool singleGroup, uint4 draw, uint sceneTable, uint listView, uint meshletCount)
{
    uint places = 0u, word = 0xffffffffu;
    if ((draw.y & 268435456u) != 0u) {
        if ((draw.y & 134217728u) == 0u) {
            Buffer<float4> list = ResourceDescriptorHeap[draw.y & 1023u];
            word = asuint(list.Load(min(((draw.y >> 6u) & 2097136u) + groupSlot, 0x7ffffffu)).x);
        } else {
            ByteAddressBuffer lists = ResourceDescriptorHeap[buf(listView).slot];
            uint packed = lists.Load(min(((draw.y << 2u) & 536870908u) + buf(listView).base, 0x7fffffc0u));
            uint place = groupSlot;
            if (!singleGroup) {
                places = packed >> 15u;
                place = min(places + 0xffffffffu, groupSlot);
            }
            if ((packed & 32767u) != 32767u) {
                uint details = descriptors.Load(sceneTable + 200u);
                ByteAddressBuffer detail = ResourceDescriptorHeap[buf(details).slot];
                Buffer<float4> list = ResourceDescriptorHeap[textureSlot(detail.Load(2040u + buf(details).base))];
                word = asuint(list.Load(min(((packed & 32767u) << 4u) + place, 0x7ffffffu)).x);
            }
        }
    }
    Piece p;
    p.places = places;
    if (-1 < int(word)) {
        p.meshlet = 65535u & word;
        p.instance = word >> 16u;
    } else {
        // Keep the translated correction for a zero divisor or a wrapped group id.
        uint quotient;
        p.meshlet = groupRemainder(groupSlot, meshletCount, quotient);
        p.instance = quotient;
    }
    return p;
}

static const float LEAST = asfloat(0x00800000u);
static const float MILLI = asfloat(0x3a83126fu);
static const float TENTH_MILLI = asfloat(0x38d1b717u);

uint view(uint word) { return min(word & 0xfffffffu, 999999u); }
float below1(float x) { return select(x >= 1.0f, asfloat(0x3f7fffffu), x); }
bool inside(float3 p) { return (abs(p.z) <= 0.5f) & ((abs(p.x) <= 0.5f) & (abs(p.y) <= 0.5f)); }
// As len2, with x in y's place.
float len2x(float3 v) { return mad(v.z, v.z, mad(v.y, v.y, v.x * v.x)); }
float farthest(float3 p) { return max(max(abs(p.x), abs(p.y)), abs(p.z)); }

// The translation normalizes the current frame and the last one in two ways, and both are kept.
// They differ in the sign of a zero and for lengths that are no normal number.
float3 scaled(float3 v, float r, bool before) { return before ? v * r : mul0(v, r); }
float inverse(float squared, bool before) { return rsqrt(before ? max(squared, LEAST) : squared); }

// Where an instance stands, now and in the last frame.
struct Place {
    float4 x, y, z;             // Axes of its transform, with the place behind them.
    float3 at;                  // The place seen from the camera's cell.
};

struct Instance {
    Place now, then;
    uint words, more, id;       // Of the transform (its last row) and of the instance list.
    float share, tint;          // v918, v859
    uint seed;                  // v916
    bool windy;                 // As far as the instance decides.
};

// What the draw says of the wind.
struct Scene {
    uint table;                 // Byte offset of the scene's descriptors.
    uint viewBits;
    float3 origin;
    float reach, slope;         // Where the layers fade out, and how fast.
    float gain;
    uint records, recordBase;   // The layers' records, and the last of them.
    uint last;
    uint curveView, eyeView;
};

float3 cellPlace(Place p, float4 eye)
{
    uint cells = asuint(eye.w);
    float2 cell = float2(float(int(asuint(asint(cells << 16u) >> 16u))), float(int(uint(int(cells) >> 16u))));
    float2 w = float2(p.x.w, p.y.w);
    float2 turns = trunc(0.03125f * w);
    return float3(mad(32.0f, turns - cell, mad(-32.0f, turns, w - eye.xy)), p.z.w - eye.z);
}

Instance instanceOf(uint instanceIndex, uint tableOffset, uint4 meshViews, uint4 transformViews, uint cameraView)
{
    Instance it;
    uint list = buf(transformViews.w).base;
    ByteAddressBuffer lists = ResourceDescriptorHeap[buf(transformViews.w).slot];
    it.id = lists.Load(min(instanceIndex << 2u, 0x7fffffc0u - list) + list);
    uint row = (65535u & it.id) << 6u;
    uint base = buf(transformViews.x).base;
    ByteAddressBuffer rows = ResourceDescriptorHeap[buf(transformViews.x).slot];
    it.now.x = rows.Load<float4>(min(row + base, 0x7fffffc0u));
    it.now.y = rows.Load<float4>(min(row + 16u + base, 0x7fffffc0u));
    it.now.z = rows.Load<float4>(min(row + 32u + base, 0x7fffffc0u));
    it.words = rows.Load(min((row + 52u) + base, 0x7fffffc0u));
    it.more = rows.Load(min((row + 60u) + base, 0x7fffffc0u));
    uint oldBase = buf(meshViews.x).base;
    ByteAddressBuffer oldRows = ResourceDescriptorHeap[buf(meshViews.x).slot];
    it.then.x = oldRows.Load<float4>(min(row + oldBase, 0x7fffffc0u));
    it.then.y = oldRows.Load<float4>(min(row + 16u + oldBase, 0x7fffffc0u));
    it.then.z = oldRows.Load<float4>(min(row + 32u + oldBase, 0x7fffffc0u));
    ByteAddressBuffer camera = ResourceDescriptorHeap[buf(cameraView).slot];
    float4 eye = camera.Load<float4>(cbv(cameraView).base + 208u);
    it.now.at = cellPlace(it.now, eye);
    it.then.at = cellPlace(it.then, eye);

    ByteAddressBuffer meshData = ResourceDescriptorHeap[buf(meshViews.y).slot];
    uint meshBase = buf(meshViews.y).base;
    uint3 seeds = meshData.Load3(meshBase + 36u);
    uint tint = asuint(asfloat(0x3b808081u) * float(it.more >> 24u));
    it.tint = asfloat(tint);
    it.share = asfloat(0x3b808081u) * float((it.more >> 16u) & 0xffu);
    if (seeds.x == 0u) {
        uint a = 1013904223u + uint(int(10.0f * it.now.y.w)) * 2438952949u;
        uint b = 1013904223u + uint(int(10.0f * it.now.z.w)) * 2438952949u;
        uint c = ((a * b) + uint(int(10.0f * it.now.x.w)) * 2438952949u) + 1013904223u;
        uint d = (c * b) + a;
        uint e = (c * d) + b;
        it.seed = select((1u & seeds.y) == 1u, seeds.z, ((c >> 16u) ^ c) + (((d >> 16u) ^ d) * ((e >> 16u) ^ e)));
    } else {
        it.seed = tint;
    }
    it.windy = !((seeds.x != 0u) & (abs(it.share) > 0.0f));
    return it;
}

Scene sceneOf(uint sceneTable, uint meshTable, uint constantsView, uint curveView, uint cameraView, uint eyeView, uint viewBits, uint kind)
{
    Scene s;
    s.curveView = curveView;
    s.eyeView = eyeView;
    s.table = sceneTable;
    s.viewBits = viewBits;
    ByteAddressBuffer camera = ResourceDescriptorHeap[buf(cameraView).slot];
    s.origin = camera.Load<float3>(cbv(cameraView).base + 192u);
    uint detail = descriptors.Load(sceneTable + 200u), kinds = descriptors.Load(sceneTable + 100u);
    ByteAddressBuffer details = ResourceDescriptorHeap[buf(detail).slot];
    ByteAddressBuffer kindData = ResourceDescriptorHeap[buf(kinds).slot];
    uint kindBase = buf(kinds).base;
    s.reach = details.Load<float>(2032u + buf(detail).base) * kindData.Load<float>(min((kind + 52u) + kindBase, 0x7fffffc0u));
    s.slope = kindData.Load<float>(min((kind + 60u) + kindBase, 0x7fffffc0u));
    uint constants = descriptors.Load(constantsView);
    ByteAddressBuffer gains = ResourceDescriptorHeap[buf(constants).slot];
    s.gain = gains.Load<float>(cbv(constants).base + 72u);
    uint records = descriptors.Load(meshTable);
    ByteAddressBuffer recordData = ResourceDescriptorHeap[buf(records).slot];
    s.records = records;
    s.recordBase = buf(records).base;
    s.last = ((max(dimensions(recordData).x, s.recordBase) - s.recordBase) / 80u) + 0xffffffffu;
    return s;
}

// How much of the layers is left at the instance's distance.
float fadeOf(float3 at, bool before, Scene scene)
{
    if (0.0f >= scene.reach)
        return 1.0f;
    ByteAddressBuffer eyes = ResourceDescriptorHeap[buf(scene.eyeView).slot];
    float3 away = at - eyes.Load<float3>(84u + buf(scene.eyeView).base);
    float left = -(sqrt(len2(away)) - scene.reach);
    float ramp = before ? mad(left, scene.slope, 1.0f) : left * scene.slope + 1.0f;
    Texture1D<float4> curve = ResourceDescriptorHeap[view(scene.curveView)];
    SamplerState clamped = SamplerDescriptorHeap[65u];
    return 1.0f - curve.SampleLevel(clamped, saturate(ramp), 0.0f).z;
}

// The part of the first layer that the map under the instance leaves.
float shownOf(float3 at, Scene scene)
{
    uint tiles = descriptors.Load(scene.table + 296u);
    ByteAddressBuffer tileData = ResourceDescriptorHeap[buf(tiles).slot];
    uint tileBase = buf(tiles).base;
    float2 uv = 0.001953125f * ((at.xy - scene.origin.xy) - tileData.Load<float2>(tileBase));
    float hidden = 0.0f;
    if (all(0.0f <= uv) && all(2.0f > uv)) {
        uint word = min(8u + (((uint(uv.y) << 1u) + uint(uv.x)) << 2u), 0x7fffffc0u - tileBase);
        Texture2D<float4> tile = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(tileData.Load(word + tileBase)))];
        SamplerState clamped = SamplerDescriptorHeap[65u];
        hidden = tile.SampleLevel(clamped, float2(below1(frac(uv.x)), 1.0f - below1(frac(uv.y))), 0.0f).y;
    }
    return 1.0f - hidden;
}

// One of the four winds of an instance. xyz: along its axes and normalized; w: how strong it is.
// Bit 0 of the job: at the tip, for the plant as a whole. Bit 1: where it stood in the last frame.
static const uint TIP = 1u, THEN = 2u;

float4 windOf(uint job, Instance it, Scene scene)
{
    const bool tip = (job & TIP) != 0u, before = (job & THEN) != 0u;
    // At the tip even the last frame's place is in this frame's wind.
    const bool last = job == THEN;
    float4 axisX = before ? it.then.x : it.now.x;
    float4 axisY = before ? it.then.y : it.now.y;
    float4 axisZ = before ? it.then.z : it.now.z;
    float3 at = before ? it.then.at : it.now.at;

    ByteAddressBuffer records = ResourceDescriptorHeap[buf(scene.records).slot];
    float height = f16tof32(records.Load(min(scene.last * 80u, 0x7fffffc0u - scene.recordBase) + scene.recordBase) >> 16u);
    float3 p = mad(tip ? height : height * asfloat(0x3f4ccccdu), axisZ.xyz, at) - scene.origin;

    SamplerState clamped = SamplerDescriptorHeap[64u];
    SamplerState repeated = SamplerDescriptorHeap[66u];
    // The last frame's wind stands behind this one's.
    const uint w = ((scene.viewBits & 3u) << 2u) + (last ? 680u : 0u);
    float2 power = windData.Load<float2>(92u + w);
    uint flags = windData.Load(140u + w);
    float strength = power.x * scene.gain;
    bool global = ((flags >> 2u) & 1u) == 1u;

    float3 flow = 0.0f;         // The wind,
    float covered = 0.0f;       // how much of it the grids say,
    float mixed = 0.0f;         // and how much of it the global one.
    {
        float3 corner = windData.Load<float3>((global ? 488u : 296u) + w);
        float3 size = windData.Load<float3>((global ? 524u : 332u) + w);
        float unit = windData.Load<float>((global ? 540u : 348u) + w);
        float3 cell = size * (p - corner);
        float3 middle = mad(cell, unit, -0.5f);
        if (inside(middle)) {
            covered = saturate((global ? -10.0f : -5.0f) * (-0.5f + farthest(middle)));
            uint grid = descriptors.Load(scene.table + (global ? (last ? 500u : 736u) : (last ? 540u : 492u)));
            Texture3D<float4> flows = ResourceDescriptorHeap[NonUniformResourceIndex(view(grid))];
            float4 found = flows.SampleLevel(clamped, unit * cell, 0.0f);
            flow = found.xyz;
            if (global) {
                mixed = saturate(found.w * strength);
            } else if ((((flags >> 1u) & 1u) == 1u) & (0.0f < strength)) {
                Texture3D<float4> turbulence = ResourceDescriptorHeap[view(descriptors.Load(scene.table + 432u))];
                float rough = turbulence.SampleLevel(clamped, unit * cell, 0.0f).x;
                float bound = 2.0f - power.y;
                float speed = mad(-sqrt(len2(flow)), 1.0f / windData.Load<float>(372u + w), bound);
                float a = log2(1.0f - rough);
                float b = 1.0f / min(max(speed, MILLI), 1.0f);
                mixed = saturate((1.0f - exp2(select((a == 0.0f) | (b == 0.0f), 0.0f, a * b))) * strength);
            }
        }
    }
    if (0.0f < mixed) {
        float scale = windData.Load<float>(292u + w);
        float3 corner = windData.Load<float3>(584u + w);
        float3 size = windData.Load<float3>(620u + w);
        float unit = windData.Load<float>(636u + w);
        Texture3D<float4> flows = ResourceDescriptorHeap[NonUniformResourceIndex(view(descriptors.Load(scene.table + (last ? 704u : 664u))))];
        float3 found = scale * flows.SampleLevel(clamped, unit * (size * (p - corner)), 0.0f).xyz;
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
            Texture3D<float4> flows = ResourceDescriptorHeap[NonUniformResourceIndex(view(descriptors.Load(scene.table + (last ? 388u : 620u))))];
            float3 found = flows.SampleLevel(clamped, size * cell, 0.0f).xyz;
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
        if (partly | !global) {
            float4 waves = windData.Load<float4>(184u + w);
            float3 swell = windData.Load<float3>(200u + w);
            float3 swells = windData.Load<float3>(212u + w);
            uint count = windData.Load(284u + w);
            float3 push = 0.0f, way = 0.0f;
            if (count != 0u) {
                Texture2D<float4> swellMap = ResourceDescriptorHeap[view(descriptors.Load(scene.table + 732u))];
                Texture2D<float4> waveMap = ResourceDescriptorHeap[view(descriptors.Load(scene.table + 612u))];
                Texture2D<float4> gustMap = ResourceDescriptorHeap[view(descriptors.Load(scene.table + 724u))];
                float3 swollen = swells * swellMap.SampleLevel(repeated, swell.z * (p.xy - swell.xy), 0.0f).xyz;
                float3 wave = waveMap.SampleLevel(repeated, waves.z * (p.xy - waves.xy), 0.0f).xyz;
                float2 lean = waves.w * mad(wave.xy, 2.0f, -1.0f);
                float squared = len2(wave);
                float3 heading = select(MILLI < squared, scaled(wave, inverse(squared, before), before), 0.0f);
                // At most 256 records from the first on. The last dword including the view shift is below 16 KiB.
                uint gust = 0u;
                [loop] do {
                    float4 r0, r1, r2;
                    float2 r3;
                    if (last) {
                        uint o = gust * 60u + ((scene.viewBits >> 24u) & 12u);
                        r0 = previousGusts.Load<float4>(o);
                        r1 = previousGusts.Load<float4>(o + 16u);
                        r2 = previousGusts.Load<float4>(o + 32u);
                        r3 = previousGusts.Load<float2>(o + 52u);
                    } else {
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
            Texture2D<float4> ground = ResourceDescriptorHeap[view(descriptors.Load(scene.table + 588u))];
            uint2 last2 = dimensions(ground).xy - 1u;
            uint packed = ((last2.x >> 2u) & 0x3fffu) | (last2.y << 14u);
            float2 range = windData.Load<float2>(176u + w);
            float3 corner = windData.Load<float3>(236u + w);
            float3 size = windData.Load<float3>(256u + w);
            float3 rise = windData.Load<float3>(268u + w);
            uint count = windData.Load(w);
            float4 base = windData.Load<float4>(160u + w);
            float2 uv = float2(size.y * (p.x - corner.x), mad(-(p.y - corner.y), size.z, 1.0f));
            float4 near = ground.GatherRed(smp0, uv);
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
    float3 local = float3(mad(axisX.z, flow.z, mad(axisX.y, flow.y, flow.x * axisX.x)),
                          mad(axisY.z, flow.z, mad(axisY.y, flow.y, flow.x * axisY.x)),
                          mad(axisZ.z, flow.z, mad(axisZ.y, flow.y, flow.x * axisZ.x)));
    float3 lengths = float3(len2(axisX.xyz), len2(axisY.xyz), len2(axisZ.xyz));
    local = select(0.0f < lengths, select(local == 0.0f, 0.0f, rsqrt(lengths) * local), 0.0f);
    float squared = len2x(local);
    float full = sqrt(squared);
    return float4(select(TENTH_MILLI < full, scaled(local, inverse(squared, before), before), 0.0f), full);
}


// What the first lanes of a group hand on for its instances: the four winds, how much of the first layer
// is shown and how much of the layers is left (now, then), and what the layers draw their numbers from.
// A card holds few mesh groups at a time, and what they share takes from the room for their outputs:
// 49152 bytes for both on a pair of clusters of an RTX 4080. So only groups of up to four share.
static const uint PLACES = 4u;
static const uint WINDY = 0x80000000u;
groupshared float4 sharedWinds[PLACES * 4u];
groupshared float sharedWeights[PLACES * 4u];
groupshared uint3 sharedSeeds[PLACES];

// Where the noise starts for an instance, and the first seed of its layers: numbers of 24 bits.
uint3 seedsOf(uint seed)
{
    uint v2250 = (seed & 16777215u) * 12616645u + 1013904223u;
    uint v2254 = v2250 & 16777215u;
    uint v2256 = 12616645u * v2254 + 1013904223u;
    uint v2260 = 12616645u * ((v2254 * 12616645u + 1289706101u) & 16777215u) + 1013904223u;
    uint v2265 = v2260 & 16777215u;
    uint v2266 = (v2256 & 16777215u) * v2265 + v2250;
    uint v2334 = v2266 & 16777215u;
    uint v2335 = v2334 * v2265 + v2256;
    uint v2341 = v2334 * (v2335 & 16777215u) + v2260;
    uint v2347 = (v2335 >> 12u) ^ v2335;
    uint v2351 = (v2341 >> 12u) ^ v2341;
    uint v2355 = v2351 & 16777215u;
    uint v2360 = (v2347 * v2355 + ((v2266 >> 12u) ^ v2266)) & 16777215u;
    uint v2367 = (v2360 * v2355 + v2347) & 16777215u;
    return uint3(v2360, v2367, 16777215u & (v2360 * v2367 + v2351));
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
    uint b = 12616645u * (seed & 16777215u) + 1013904223u;
    uint c = 12616645u * (b & 16777215u) + 1013904223u;
    uint d = 12616645u * (c & 16777215u) + b;
    uint e = 12616645u * (d & 16777215u) + c;
    uint f = (e >> 12u) ^ e;
    uint g = 12616645u * (f & 16777215u) + ((d >> 12u) ^ d);
    uint h = 12616645u * (g & 16777215u) + f;
    return uint2((g >> 12u) ^ g, (16777215u & h) ^ (h >> 12u));
}

// A walk through the noise: from where, and in which direction the time leads.
struct Walk { float2 from, to; uint next; };
Walk walkOf(uint seed, float2 start)
{
    Walk w;
    uint2 first = scatter(seed);
    uint2 second = scatter(first.x);
    w.from = asfloat(0x33800000u) * (float2(uint2(first.x & 16777215u, first.y)) + start);
    // Multiples of 2^-23 below one: no length here is so small that the two ways to normalize differ.
    float2 d = mad(asfloat(0x34000000u), float2(uint2(second.x & 16777215u, second.y)), -1.0f);
    w.to = mul0(d, rsqrt(mad(d.x, d.x, d.y * d.y)));
    w.next = second.x;
    return w;
}

float rampOf(uint range, float x)
{
    float from = f16tof32(range), d = x - from;
    return select(d == 0.0f, 0.0f, d * (1.0f / (f16tof32(range >> 16u) - from)));
}

struct Bend { float turnNow, turnThen, way; };
Bend bendOf(uint head, float t)
{
    Bend b;
    float4 k = asfloat(bends[(head >> 8u) & 7u]);
    float tt = t * t;
    float turn = mad(tt, k.w, k.z) * t;
    b.turnThen = turn * (1.0f / max(TENTH_MILLI, f16tof32(head >> 16u)));
    b.turnNow = select(turn == 0.0f, 0.0f, b.turnThen);
    b.way = mad(k.y, tt * tt, tt * k.x);
    return b;
}

float2 pushOf(float3 a, float3 b, float3 wind, float amount, float scale, uint range, float2 from, float2 to)
{
    float least = f16tof32(range);
    float noise = mad(amount, f16tof32(range >> 16u) - least, least);
    return mad(float2(along(a, wind), along(b, wind)), amount * scale, mad((to - from) * 2.0f, amount, mad(from, 2.0f, -1.0f)) * noise);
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

// How far the wind takes a vertex, now and in the last frame.
struct Shifts { float3 now, then; };

// The layers below the vertex's own one after the other, and then that.
Shifts layersOf(float3 place, uint number, uint3 seeds, float4 windNow, float4 windThen, float2 shown, float2 fade,
                uint tableOffset, uint sceneTable, uint curveView)
{
    const float2 start = float2(seeds.xy & 16777215u);
    const uint firstSeed = asuint(asfloat(0x33800000u) * float(seeds.z));
    SamplerState clamped = SamplerDescriptorHeap[65u], repeated = SamplerDescriptorHeap[67u];
    Shifts s;
    s.now = s.then = 0.0f;
    uint recordView = descriptors.Load(tableOffset);
    uint recordBase = buf(recordView).base;
    ByteAddressBuffer records = ResourceDescriptorHeap[buf(recordView).slot];
    uint timeView = descriptors.Load(sceneTable + 220u);
    ByteAddressBuffer times = ResourceDescriptorHeap[buf(timeView).slot];
    const float2 phases = times.Load<float2>(1544u + buf(timeView).base) * asfloat(0x3e22f983u);
    Texture1D<float4> curve = ResourceDescriptorHeap[view(curveView)];
    Texture2D<float4> noise = ResourceDescriptorHeap[view(descriptors.Load(sceneTable + 480u))];

    const uint ownAt = min(number * 80u, 0x7fffffc0u - recordBase) + recordBase;
    const uint4 ownHead = records.Load4(ownAt);
    const uint count = ownHead.x & 255u;
    Basis now;
    now.x = float3(1, 0, 0);
    now.y = float3(0, 1, 0);
    now.z = float3(0, 0, 1);
    Basis then = now;
    uint seed = firstSeed;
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
        float2 speeds = float2(f16tof32(ramps.y), f16tof32(ramps.y >> 16u)) * asfloat(0x3c23d70au);
        float strong = f16tof32(head.w >> 16u);
        float2 stepNow = speeds * phases.x, stepThen = speeds * phases.y;
        float amountNow = (strong * fade.x) * curve.SampleLevel(clamped, saturate(rampOf(ramps.x, windNow.w)), 0.0f).x;
        float amountThen = (strong * fade.y) * curve.SampleLevel(clamped, saturate(rampOf(ramps.x, windThen.w)), 0.0f).x;
        float2 now0 = noise.SampleLevel(repeated, mad(stepNow.x, walk.to, walk.from), 0.0f).xy;
        float2 now1 = noise.SampleLevel(repeated, mad(stepNow.y, walk.to, walk.from), 0.0f).xy;
        float2 then0 = noise.SampleLevel(repeated, mad(stepThen.x, walk.to, walk.from), 0.0f).xy;
        float2 then1 = noise.SampleLevel(repeated, mad(stepThen.y, walk.to, walk.from), 0.0f).xy;
        {
            float3 a = turned(now, v0.xyz), b = turned(now, float3(v0.w, v1)), c = across(a, b);
            float2 push = pushOf(a, b, windNow.xyz, amountNow, asfloat(ramps.w), ramps.z, now0, now1);
            float2 turn = bend.turnNow * push;
            s.now = mad(shiftOf(a, b, c, turn, bend.way * push), select(n == 0u, shown.x, 1.0f), s.now);
            now = turnOf(a, b, c, turn, false);
        }
        {
            float3 a = turned(then, v0.xyz), b = turned(then, float3(v0.w, v1)), c = across(a, b);
            float2 push = pushOf(a, b, windThen.xyz, amountThen, asfloat(ramps.w), ramps.z, then0, then1);
            float2 turn = bend.turnThen * push;
            s.then = mad(shiftOf(a, b, c, turn, bend.way * push), select(n == 0u, shown.y, 1.0f), s.then);
            then = turnOf(a, b, c, turn, true);
        }
    }
    {
        // The layer the vertex itself is on.
        const Layer own = layerAt(records, ownAt);
        Walk walk = walkOf(seed + number, start);
        Bend bend = bendOf(own.head.x, saturate(along(place - own.pivot, own.axis)));
        float2 speeds = float2(f16tof32(own.ramps.y), f16tof32(own.ramps.y >> 16u)) * asfloat(0x3c23d70au);
        float strong = f16tof32(own.head.w >> 16u);
        float2 stepNow = speeds * phases.x, stepThen = speeds * phases.y;
        float amountNow = (strong * fade.x) * curve.SampleLevel(clamped, saturate(rampOf(own.ramps.x, windNow.w)), 0.0f).x;
        float amountThen = (strong * fade.y) * curve.SampleLevel(clamped, saturate(rampOf(own.ramps.x, windThen.w)), 0.0f).x;
        float2 now0 = noise.SampleLevel(repeated, mad(stepNow.x, walk.to, walk.from), 0.0f).xy;
        float2 now1 = noise.SampleLevel(repeated, mad(stepNow.y, walk.to, walk.from), 0.0f).xy;
        float2 then0 = noise.SampleLevel(repeated, mad(stepThen.x, walk.to, walk.from), 0.0f).xy;
        float2 then1 = noise.SampleLevel(repeated, mad(stepThen.y, walk.to, walk.from), 0.0f).xy;
        {
            float3 a = turned(now, own.a), b = turned(now, own.b), c = across(a, b);
            float2 push = pushOf(a, b, windNow.xyz, amountNow, own.scale, own.ramps.z, now0, now1);
            s.now = mad(shiftOf(a, b, c, bend.turnNow * push, bend.way * push), select(count == 0u, shown.x, 1.0f), s.now);
        }
        {
            float3 a = turned(then, own.a), b = turned(then, own.b), c = across(a, b);
            float2 push = pushOf(a, b, windThen.xyz, amountThen, own.scale, own.ramps.z, then0, then1);
            s.then = mad(shiftOf(a, b, c, bend.turnThen * push, bend.way * push), select(count == 0u, shown.y, 1.0f), s.then);
        }
    }
    return s;
}

// Far away the plant bends as a whole, as its last record says. Both frames take this one's time, so
// they read the noise at the same places.
float3 wholeOf(float3 place, uint3 seeds, float4 wind, bool before, uint tableOffset, uint sceneTable)
{
    SamplerState repeated = SamplerDescriptorHeap[67u];
    uint recordView = descriptors.Load(tableOffset);
    uint recordBase = buf(recordView).base;
    ByteAddressBuffer records = ResourceDescriptorHeap[buf(recordView).slot];
    uint timeView = descriptors.Load(sceneTable + 220u);
    ByteAddressBuffer times = ResourceDescriptorHeap[buf(timeView).slot];
    const float phase = times.Load<float>(1544u + buf(timeView).base) * asfloat(0x3e22f983u);
    Texture2D<float4> noise = ResourceDescriptorHeap[view(descriptors.Load(sceneTable + 480u))];
    uint last = ((max(dimensions(records).x, recordBase) - recordBase) / 80u) + 0xffffffffu;
    const Layer whole = layerAt(records, min(last * 80u, 0x7fffffc0u - recordBase) + recordBase);
    Walk walk = walkOf(last + asuint(asfloat(0x33800000u) * float(seeds.z)), float2(seeds.xy & 16777215u));
    Bend bend = bendOf(whole.head.x, saturate(along(place - whole.pivot, whole.axis)));
    float2 steps = (float2(f16tof32(whole.ramps.y), f16tof32(whole.ramps.y >> 16u)) * asfloat(0x3c23d70au)) * phase;
    float2 from = noise.SampleLevel(repeated, mad(steps.x, walk.to, walk.from), 0.0f).xy;
    float2 to = noise.SampleLevel(repeated, mad(steps.y, walk.to, walk.from), 0.0f).xy;
    float amount = f16tof32(whole.head.w >> 16u) * saturate(rampOf(whole.ramps.x, wind.w));
    float2 push = pushOf(whole.a, whole.b, wind.xyz, amount, whole.scale, whole.ramps.z, from, to);
    return shiftOf(whole.a, whole.b, across(whole.a, whole.b), (before ? bend.turnThen : bend.turnNow) * push, bend.way * push);
}

struct Output {
    precise float4 pos : SV_Position;
    float4 color1 : COLOR1;
    float2 t0 : TEXCOORD0;
    float t9 : TEXCOORD9;
    float3 t1 : TEXCOORD1;
    float4 t4 : TEXCOORD4;
    float3 t3 : TEXCOORD3;
    float4 color2 : COLOR2;
    float4 t10 : TEXCOORD10;
    nointerpolation float4 t17 : TEXCOORD17;
};

// NVIDIA uses 32 lanes. DXC permits WaveSize only on compute and node entries.
[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Output verts[128], out indices uint3 tris[128])
{
    uint rootOffset = root[4u].y;
    uint4 tables = root[(2u + rootOffset)];
    uint groupIndex = group.x & 33554431u;
    uint4 draw = root[(3u + rootOffset)];
    uint groupShift = draw.y >> 29u;
    uint v21 = tables.x >> 5u;
    uint4 sceneViews = descriptors.Load4(((v21 << 2u) + 344u));
    ByteAddressBuffer v34 = ResourceDescriptorHeap[buf(sceneViews.x).slot];
    uint v37 = buf(sceneViews.x).base;
    uint v41 = v34.Load(((min((draw.z + 8u), (0x7fffffc0u - v37))) + v37));
    uint tableOffset = (tables.y >> 5u) << 2u;
    uint4 meshViews = descriptors.Load4(tableOffset + 8u);
    ByteAddressBuffer v54 = ResourceDescriptorHeap[buf(meshViews.y).slot];
    uint v59 = v54.Load((20u + (buf(meshViews.y).base)));
    bool singleGroup = groupShift == 0u;
    ByteAddressBuffer v71 = ResourceDescriptorHeap[buf(sceneViews.w).slot];
    uint v74 = buf(sceneViews.w).base;
    uint v78 = v71.Load(((min(((v59 * 48u) + 36u), (0x7fffffc0u - v74))) + v74));
    uint v85 = buf(meshViews.w).slot;
    ByteAddressBuffer mesh = ResourceDescriptorHeap[v85];
    uint meshBase = buf(meshViews.w).base;
    uint2 meshHeader = mesh.Load2(meshBase);
    SamplerState v97 = SamplerDescriptorHeap[65u];
    uint viewBits = (root[(4u + rootOffset)]).z;
    SamplerState v114 = SamplerDescriptorHeap[67u];
    uint firstGroup, groupSlot, vertexSlot, primitiveSlot, slotLanes;
    if (singleGroup) {
        firstGroup = groupIndex;
        groupSlot = groupIndex;
        vertexSlot = 0u;
        slotLanes = 128u;
        primitiveSlot = 0u;
    } else {
        uint v118 = groupIndex << groupShift;
        uint v135 = mesh.Load((12u + meshBase));
        uint v138 = (v135 >> 7u) & 0x7fu;
        uint v139 = (v135 & 127u) + 1u;
        // Both divisors are seven-bit counts plus one; tid is below 128.
        uint v162 = tid / v139;
        firstGroup = v118;
        groupSlot = (v118 + v162);
        vertexSlot = v162;
        slotLanes = v139;
        primitiveSlot = (tid / (v138 + 1u));
    }
    uint meshletCount = meshHeader.x & 131071u;
    uint v192 = v78 & 65535u;
    const uint sceneTable = v21 << 2u;
    Piece piece = pieceOf(groupSlot, singleGroup, draw, sceneTable, sceneViews.x, meshletCount);
    const uint meshletIndex = piece.meshlet, instanceIndex = piece.instance;
    uint v302 = meshletIndex << 4u;
    uint2 meshlet = mesh.Load2(((min((12u + v302), (0x7fffffc0u - meshBase))) + meshBase));
    uint indexStart = ((meshHeader.x << 4u) & 2097136u) | 12u;
    uint v335 = 127u & meshlet.x;
    uint vertexStart = ((meshlet.x << 2u) & 65536u) | (65535u & meshlet.y);
    uint verticesPerMeshlet = 1u + v335;
    uint trisPerMeshlet = 1u + ((meshlet.x >> 7u) & 0x7fu);
    uint v342 = (vertexStart << 1u) + (indexStart + (meshHeader.y << 2u));
    uint slots, vertexBias, primitiveLimit, v360, primitiveLane, vertexLimit, vertexLane;
    if (singleGroup) {
        slots = 1u;
        vertexBias = 0u;
        primitiveLimit = trisPerMeshlet;
        v360 = v335;
        primitiveLane = tid;
        vertexLimit = verticesPerMeshlet;
        vertexLane = tid;
    } else {
        uint v344 = verticesPerMeshlet * vertexSlot;
        uint v346 = verticesPerMeshlet * primitiveSlot;
        uint v347 = firstGroup + (1u << groupShift);
        uint v350 = min(v347, piece.places) - firstGroup;
        // Pieces of several sizes do not say which of these places have a vertex.
        slots = min(meshletCount > 1u ? 128u : v350, 127u / slotLanes + 1u);
        uint v352 = trisPerMeshlet * primitiveSlot;
        vertexBias = v346;
        primitiveLimit = (v350 * trisPerMeshlet);
        v360 = v352;
        primitiveLane = (tid - v352);
        vertexLimit = (v350 * verticesPerMeshlet);
        vertexLane = (tid - v344);
    }
    uint waveVertices = WaveReadLaneFirst(vertexLimit);
    uint waveTriangles = WaveReadLaneFirst(primitiveLimit);

    // Resolve the three indices now. Only their packed word and validity
    // need to survive vertex deformation and its two bounded walks.
    bool hasTriangle = tid < primitiveLimit;
    uint packedTriangle = 0u;
    if (hasTriangle) {
        uint v8529 = primitiveLane + (((meshlet.x << 1u) & 65536u) | (meshlet.y >> 16u));
        uint v8551 = mesh.Load(min(((v8529 << 2u) + indexStart), 0x7fffffc0u - meshBase) + meshBase);
        uint v8555 = ((v8551 >> 7u) & 0x7fu) + vertexBias;
        uint v8557 = (127u & v8551) + vertexBias;
        uint v8558 = ((v8551 >> 14u) & 0x7fu) + vertexBias;
        packedTriangle = ((v8557 | (v8555 << 10u)) | (v8558 << 20u));
    }
    bool hasVertex = tid < vertexLimit;

    uint4 transformViews = descriptors.Load4(tableOffset + 16u);
    uint2 maps = descriptors.Load2(tableOffset + 40u);
    const uint kind = v192 * 76u;
    // Some meshes and kinds of them have no wind at all. The whole group agrees on that.
    ByteAddressBuffer meshData = ResourceDescriptorHeap[buf(meshViews.y).slot];
    uint kinds = descriptors.Load(sceneTable + 100u);
    ByteAddressBuffer kindData = ResourceDescriptorHeap[buf(kinds).slot];
    const bool blows = !(abs(meshData.Load<float>(buf(meshViews.y).base)) > 0.0f)
        & ((1u & kindData.Load(min((kind + 72u) + buf(kinds).base, 0x7fffffc0u))) == 0u);
    // The first four lanes take the four winds of the first instance, the next four those of the second.
    // In a packed group of more instances each lane works for its own vertex.
    const bool shares = blows & (slots <= PLACES);
    if (shares) {
        const uint slot = tid >> 2u, job = tid & 3u;
        if (slot < slots) {
            const uint instance = singleGroup ? instanceIndex
                : pieceOf(firstGroup + slot, singleGroup, draw, sceneTable, sceneViews.x, meshletCount).instance;
            Instance it = instanceOf(instance, tableOffset, meshViews, transformViews, maps.y);
            if (job == 0u)
                sharedSeeds[slot] = seedsOf(it.seed) | uint3(it.windy ? WINDY : 0u, 0u, 0u);
            if (it.windy) {
                Scene scene = sceneOf(sceneTable, tableOffset, (tables.z >> 5u) << 2u, maps.x, maps.y, transformViews.z, viewBits, kind);
                const bool tip = (job & TIP) != 0u, before = (job & THEN) != 0u;
                const float3 at = before ? it.then.at : it.now.at;
                float weight;
                if (tip)
                    weight = fadeOf(at, before, scene);
                else
                    weight = shownOf(at, scene);
                sharedWeights[tid] = weight;
                // Where the layers do not fade nobody asks for the wind at the tip.
                float4 wind = 0.0f;
                if (!tip || 1.0f > weight)
                    wind = windOf(job, it, scene);
                sharedWinds[tid] = wind;
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }

    Output vertex = (Output)0;
    uint fallbackIndices;
    if (hasVertex) {
        uint v369 = vertexLane << 1u;
        uint v370 = v369 + v342;
        uint4 streams = vertexData.Load4(0u);
        uint v394 = mesh.Load(min((2147483644u & v370) + meshBase, 0x7fffffc0u));
        float4 v397 = vertexData.Load<float4>(96u);
        uint v402 = asuint(v397.w);
        float4 v403 = vertexData.Load<float4>(112u);
        bool v413 = v402 == 0u;
        uint vertexIndex = select((1u == ((v370 >> 1u) & 0x1u)), (v394 >> 16u), (65535u & v394));
        uint2 v418 = vertexData.Load2((streamAddress(streams.x, vertexIndex)));
        float v428 = mad((float((v418.y >> 16u))), v403.z, v397.z);
        float v431 = mad((float(((v418.x & 255u) | ((v418.y << 8u) & 16776960u)))), v403.y, v397.y);
        float v432 = mad((float((v418.x >> 8u))), v403.x, v397.x);
        float v440, v441, v442;
        if (v413) {
            v440 = v432;
            v441 = v431;
            v442 = v428;
        } else {
            bool v434 = v402 == 1u;
            v440 = (select(v434, v432, v428));
            v441 = (select(v434, v428, v431));
            v442 = (select(v434, v431, v432));
        }
        uint v447 = streamAddress(streams.y, vertexIndex);
        bool v449 = (streams.y & 15u) != 6u;
        float v472, v473;
        if (v449) {
            float3 v468 = vertexData.Load<float3>(v447);
            v472 = v468.x;
            v473 = v468.z;
        } else {
            uint v451 = vertexData.Load(v447);
            uint v453 = v451 & 255u;
            float v459 = unorm8(v453);
            uint v460 = (v451 >> 16u) & 0xffu;
            float v466 = unorm8(v460);
            v472 = v459;
            v473 = v466;
        }

        // Normals, texture coordinates and the transforms are read behind the walk: their registers would
        // keep other groups from running.
        const float3 place = float3(v442, v441, v440);
        const uint number = uint(mad(255.0f, v472, 0.5f));
        Shifts moved = (Shifts)0;
        if (shares) {
            const uint3 seeds = sharedSeeds[vertexSlot];
            const uint k = vertexSlot * 4u;
            if ((seeds.x & WINDY) != 0u) {
                const float2 fade = float2(sharedWeights[k + TIP], sharedWeights[k + (TIP | THEN)]);
                moved = layersOf(place, number, seeds, sharedWinds[k], sharedWinds[k + THEN], float2(sharedWeights[k], sharedWeights[k + THEN]),
                                 fade, tableOffset, sceneTable, maps.x);
                if (any(1.0f > fade)) {
                    const float3 now = wholeOf(place, seeds, sharedWinds[k + TIP], false, tableOffset, sceneTable);
                    const float3 then = wholeOf(place, seeds, sharedWinds[k + (TIP | THEN)], true, tableOffset, sceneTable);
                    if (1.0f > fade.x)
                        moved.now = mad(moved.now - now, fade.x, now);
                    if (1.0f > fade.y)
                        moved.then = mad(moved.then - then, fade.y, then);
                }
            }
        } else if (blows) {
            Instance it = instanceOf(instanceIndex, tableOffset, meshViews, transformViews, maps.y);
            if (it.windy) {
                const uint3 seeds = seedsOf(it.seed);
                Scene scene = sceneOf(sceneTable, tableOffset, (tables.z >> 5u) << 2u, maps.x, maps.y, transformViews.z, viewBits, kind);
                const float2 fade = float2(fadeOf(it.now.at, false, scene), fadeOf(it.then.at, true, scene));
                // First the plant as a whole: then the walk has no wind to keep but its own. Each frame has
                // its own question, for a pixel program that does not ask for the last one.
                float3 now = 0.0f, then = 0.0f;
                if (1.0f > fade.x)
                    now = wholeOf(place, seeds, windOf(TIP, it, scene), false, tableOffset, sceneTable);
                if (1.0f > fade.y)
                    then = wholeOf(place, seeds, windOf(TIP | THEN, it, scene), true, tableOffset, sceneTable);
                moved = layersOf(place, number, seeds, windOf(0u, it, scene), windOf(THEN, it, scene),
                                 float2(shownOf(it.now.at, scene), shownOf(it.then.at, scene)), fade, tableOffset, sceneTable, maps.x);
                if (1.0f > fade.x)
                    moved.now = mad(moved.now - now, fade.x, now);
                if (1.0f > fade.y)
                    moved.then = mad(moved.then - then, fade.y, then);
            }
        }

        uint v478 = streamAddress(streams.w, vertexIndex);
        bool v480 = (streams.w & 15u) != 2u;
        uint v526, v527;
        if (v480) {
            uint v486 = vertexData.Load(v478);
            uint lo = asuint(asint(v486 << 16u) >> 16u);
            uint hi = asuint(asint(v486) >> 16u);
            v526 = asuint(v403.w * unpackSigned(lo));
            v527 = asuint(v403.w * unpackSigned(hi));
        } else {
            uint2 uv = vertexData.Load2(v478);
            v526 = uv.x;
            v527 = uv.y;
        }
        uint v533 = vertexData.Load((streamAddress(streams.z, vertexIndex)));
        bool v535 = 0 > int(v533);
        float v673, v674, v675, v676, v678;
        uint v677;
        if (v535) {
            float v605 = mad(asfloat(0x3b002008u), (float((1023u & v533))), -1.0f);
            float v606 = mad(asfloat(0x3b002008u), (float(((v533 >> 10u) & 0x3ffu))), -1.0f);
            float v611 = (1.0f - abs(v605)) - abs(v606);
            uint v614 = asuint((saturate((-v611))));
            uint v615 = v614 ^ 0x80000000u;
            float v619 = (asfloat((select((0.0f <= v606), v615, v614)))) + v606;
            float v621 = mad((float(((v533 >> 20u) & 0x3ffu))), asfloat(0x3bc9422cu), asfloat(0xc0490fdbu));
            float v623 = (asfloat((select((0.0f <= v605), v615, v614)))) + v605;
            float v629 = rsqrt((mad(v611, v611, (mad(v623, v623, (v619 * v619))))));
            float v632 = select((v611 == 0.0f), 0.0f, (v629 * v611));
            float v635 = select((v619 == 0.0f), 0.0f, (v619 * v629));
            float v637 = mad(v621, asfloat(0x3e22f983u), (-(trunc((asfloat(0x3e22f983u) * v621)))));
            float v640 = select((v623 == 0.0f), 0.0f, (v623 * v629));
            float v644 = (v637 - round(v637)) * asfloat(0x40c90fdbu);
            float v645 = cos(v644);
            float v646 = select((0.0f <= v632), 1.0f, -1.0f);
            float v648 = sin(v644);
            float v649 = v646 * v640;
            float v650 = 1.0f / mad(v629, v611, v646);
            float v653 = select((v635 == 0.0f), 0.0f, (v635 * v650));
            float v657 = v653 * v640;
            float v666 = mad((mad((select((v640 == 0.0f), 0.0f, (v650 * v640))), v649, -1.0f)), v645, (-(v657 * v648)));
            v673 = (mad(v649, v645, (-(v635 * v648))));
            v674 = v632;
            v675 = v635;
            v676 = v640;
            v677 = (asuint((mad((v646 * v657), v645, (-((mad(v653, v635, (-v646))) * v648))))));
            v678 = v666;
        } else {
            float v544 = mad(asfloat(0x3c008081u), (float((v533 & 255u))), -1.0f);
            float v546 = mad(asfloat(0x3c008081u), (float(((v533 >> 8u) & 0xffu))), -1.0f);
            float v547 = mad(asfloat(0x3c810204u), (float(((v533 >> 16u) & 0x7fu))), -1.0f);
            float v550 = mad(asfloat(0x3c810204u), (float(((v533 >> 23u) & 0x7fu))), -1.0f);
            float v555 = (1.0f - abs(v544)) - abs(v546);
            float v557 = (1.0f - abs(v547)) - abs(v550);
            uint v560 = asuint((saturate((-v555))));
            uint v563 = asuint((saturate((-v557))));
            uint v564 = v560 ^ 0x80000000u;
            float v568 = (asfloat((select((0.0f <= v546), v564, v560)))) + v546;
            uint v569 = v563 ^ 0x80000000u;
            float v574 = (asfloat((select((0.0f <= v550), v569, v563)))) + v550;
            float v578 = (asfloat((select((0.0f <= v544), v564, v560)))) + v544;
            float v582 = (asfloat((select((0.0f <= v547), v569, v563)))) + v547;
            float v586 = max((mad(v555, v555, (mad(v578, v578, (v568 * v568))))), asfloat(0x00800000u));
            float v587 = rsqrt(v586);
            float v589 = max((mad(v557, v557, (mad(v582, v582, (v574 * v574))))), asfloat(0x00800000u));
            float v590 = rsqrt(v589);
            v673 = (v590 * v557);
            v674 = (v587 * v555);
            v675 = (v568 * v587);
            v676 = (v578 * v587);
            v677 = (asuint((v574 * v590)));
            v678 = (v582 * v590);
        }
        uint v679 = (v533 >> 30u) & 0x1u;
        Instance it = instanceOf(instanceIndex, tableOffset, meshViews, transformViews, maps.y);
        float4 v734 = it.now.x, v742 = it.now.y, v797 = it.now.z;
        float4 v789 = it.then.x, v782 = it.then.y, v804 = it.then.z;
        float v845 = it.now.at.x, v850 = it.now.at.y, v861 = it.now.at.z;
        float v863 = it.then.at.x, v862 = it.then.at.y, v853 = it.then.at.z;
        uint v699 = it.id, v718 = it.words;
        uint v701 = 65535u & v699;
        uint v702 = (v699 >> 16u) & 0xffu;
        uint v725 = v718 >> 24u;
        bool v727 = 0u == (128u & v725);
        float v731 = select(v727, 1.0f, (asfloat(0x3c010204u) * (float(((v718 >> 24u) & 0x7fu)))));
        uint v764 = (v718 >> 16u) & 0xffu;
        uint v765 = (v718 >> 8u) & 0xffu;
        float v840 = len2(v734.xyz);
        float v859 = it.tint, v918 = it.share;
        float v4705 = moved.now.z + v440;
        float v4706 = moved.now.x + v442;
        float v4707 = moved.now.y + v441;
        uint v8232 = asuint(moved.then.z);
        float v8233 = moved.then.y, v8234 = moved.then.x;
        uint v8240 = select(v727, (uint(float(v725))), 0u);
        Texture1D<float4> v8253 = ResourceDescriptorHeap[textureSlot(v41)];
        uint4 v8254 = dimensions(v8253);
        uint v8256 = v8254.x - 1u;
        float v8258 = asfloat(v8232);
        float v8259 = v8258 + v440;
        float v8260 = v675 * v675;
        float v8261 = v734.x * v678;
        float v8262 = v734.y * v678;
        float v8263 = v734.z * v678;
        float v8264 = mad(v676, v676, v8260);
        float v8265 = v8233 + v441;
        float v8266 = asfloat(v677);
        float v8270 = mad(v674, v674, v8264);
        float v8271 = mad(255.0f, v473, 0.5f);
        float v8272 = mad(v673, v797.x, mad(v8266, v742.x, v8261));
        float v8275 = v8234 + v442;
        bool v8276 = asfloat(0x3dcccccdu) > v8270;
        float v8281 = select(v8276, 0.0f, v676);
        uint v8282 = ((v8256 & 3u) | (((v8256 >> 2u) & 0x3fffu) << 2u)) + 1u;
        uint maskView = descriptors.Load(tableOffset + 32u);
        ByteAddressBuffer v8299 = ResourceDescriptorHeap[buf(maskView).slot];
        uint v8300 = v8299.Load((((v701 >> 5u) << 2u) + (buf(maskView).base)));
        uint v8302 = v8282 & 7u;
        float v8305 = select(v8276, 0.0f, v675);
        uint v8307 = v8282 >> (8u - v8302);
        float v8310 = mad(v673, v797.y, mad(v8266, v742.y, v8262));
        uint v8317 = ((select((v8240 >= v8307), (0xffffffffu + v8307), v8240)) * (256u >> v8302)) + uint(v8271);
        float4 v8319 = v8253.Load(int2(v8317, 0u));
        float v8324 = select(v8276, 1.0f, v674);
        uint v8331 = cbv(maps.y).base;
        ByteAddressBuffer v8334 = ResourceDescriptorHeap[buf(maps.y).slot];
        float4 v8336 = v8334.Load<float4>((v8331 + 352u));
        float4 v8342 = v8334.Load<float4>((v8331 + 368u));
        float4 v8348 = v8334.Load<float4>((v8331 + 384u));
        float4 v8354 = v8334.Load<float4>((v8331 + 400u));
        float4 v8370 = v8334.Load<float4>((v8331 + 416u));
        float4 v8376 = v8334.Load<float4>((v8331 + 432u));
        float4 v8382 = v8334.Load<float4>((v8331 + 448u));
        float4 v8388 = v8334.Load<float4>((v8331 + 464u));
        float v8393 = mad(v8324, v797.y, (mad(v8305, v742.y, (v8281 * v734.y))));
        float v8394 = (mad(v4705, v797.x, (mad(v4707, v742.x, (v4706 * v734.x))))) + v845;
        float v8396 = (mad(v4705, v797.y, (mad(v4707, v742.y, (v4706 * v734.y))))) + v850;
        float v8397 = mad(v8324, v797.x, (mad(v8305, v742.x, (v8281 * v734.x))));
        float v8399 = mad(v8324, v797.z, (mad(v8305, v742.z, (v8281 * v734.z))));
        float v8400 = (mad(v4705, v797.z, (mad(v4707, v742.z, (v4706 * v734.z))))) + v861;
        float v8417 = (mad(v8259, v804.x, (mad(v8265, v782.x, (v8275 * v789.x))))) + v863;
        float v8418 = (mad(v8259, v804.y, (mad(v8265, v782.y, (v8275 * v789.y))))) + v862;
        precise float4 clip = v8354 + mad(v8348, v8400, mad(v8342, v8396, v8336 * v8394));
        float v8427 = (mad(v8259, v804.z, (mad(v8265, v782.z, (v8275 * v789.z))))) + v853;
        ByteAddressBuffer v8438 = ResourceDescriptorHeap[buf(transformViews.z).slot];
        float2 v8443 = v8438.Load<float2>((68u + (buf(transformViews.z).base)));
        float v8448 = max((mad(v8399, v8399, (mad(v8397, v8397, (v8393 * v8393))))), asfloat(0x00800000u));
        float v8449 = rsqrt(v8448);
        float v8465 = ((mad(v8382.x, v8427, (mad(v8376.x, v8418, (v8370.x * v8417))))) + v8388.x) * 0.5f;
        float v8466 = mad(v673, v797.z, mad(v8266, v742.z, v8263));
        float v8470 = -0.5f * (v8388.y + (mad(v8382.y, v8427, (mad(v8376.y, v8418, (v8370.y * v8417))))));
        bool v8482 = 0u != (v8300 & (1u << (v699 & 31u)));

        // Current clip position remains full precision. Round the two
        // direction vectors once at the original half output boundary.
        vertex.pos = select(v8482, float4(0, 0, 0, 1), clip);
        vertex.color1 = v8319;
        vertex.t0 = asfloat(uint2(v526, v527));
        vertex.t9 = sqrt(v840);
        vertex.t1 = halves(v8449 * float3(v8397, v8393, v8399));
        vertex.t4 = float4(halves(float3(v8272, v8310, v8466)), v679 == 1u ? -1.0f : 1.0f);
        vertex.t3 = float3(v8394, v8396, v8400);
        vertex.color2 = float4(asfloat(0x3b808081u) * float3(v718 & 255u, v765, v764), v731);
        vertex.t10.xy = v8443 * float2(v8465, v8470);
        vertex.t10.zw = v8388.zw + mad(v8382.zw, v8427, mad(v8376.zw, v8418, v8370.zw * v8417));
        vertex.t17 = float4(asfloat(0x3b808081u) * float(v702), float(v701), v918, v859);
        fallbackIndices = asuint(clip.z);
    } else {
        vertex.t0 = asfloat(uint2(vertexSlot, primitiveSlot));
        vertex.t9 = asfloat(vertexStart);
        fallbackIndices = v360;
    }

    // Retain form 0's one-degenerate-triangle fallback for invalid counts.
    uint packedIndices = select(hasTriangle, packedTriangle, fallbackIndices);
    bool invalid = (waveVertices == 0u) | (waveTriangles == 0u) | (waveVertices > 128u) | (waveTriangles > 128u);
    uint vertexCount = select(invalid, 1u, waveVertices);
    uint triangleCount = select(invalid, 1u, waveTriangles);
    SetMeshOutputCounts(vertexCount, triangleCount);
    if (tid < triangleCount) {
        uint3 indices = (packedIndices >> uint3(0, 10, 20)) & 1023u;
        bool valid = !invalid & (asint(packedIndices) >= 0) & all(indices < vertexCount);
        tris[tid] = valid ? indices : uint3(0, 0, 0);
    }
    if (!invalid & (tid < vertexCount))
        verts[tid] = vertex;
}
