// Light in the place of what rays would find (src/render/estimate.rs), while nothing is built for them. From Darner's ambient.rs, mirror.rs and
// light_records.rs (GPL-3.0-or-later), with what its own defaults leave of them.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_<entry>.dxil estimate.hlsl
//   (corner: vs_6_6, mirror: ps_6_6)
#define RS "RootConstants(num32BitConstants=6, b0), DescriptorTable(SRV(t0, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE))," \
           "DescriptorTable(UAV(u0, flags=DESCRIPTORS_VOLATILE)), UAV(u1), UAV(u2)"
#define CX 64
#define CY 36
#define CELLS (CX * CY)
#define PX 160
#define PY 90
cbuffer Set : register(b0) {
    // The share of the estimate.
    float level;
    // Reflections: the share of the sky's light that is kept. Air: the most it scatters, as a multiple of the light around.
    float other;
    // The depth's size.
    uint width; uint height;
    uint count;
    float decode;
};
// The engine's view: its near plane, and half its height at a distance of one.
static const float near = 0.1;
static const float tan_y = 0.45;
// Of the shade in creases, and how far it reaches (metres).
static const float strength = 1.0;
static const float radius = 0.6;
// How much of a frame goes into the slow mean.
static const float follow = 0.04;
Texture2D<float> depth : register(t0);
// Cells: the light they send out (then, at CELLS, the slow mean), from
// CELLS + 1 on where they are.
// From WHERE on, one a cell: the light-weighted sums its place is made of. From
// DEPTHS on, 75 elements a cell: 1/z at 15x15 spots of it, three in an element, as
// `place` saw them in the frame whose light the next keep reads.
#define WHERE (2 * CELLS + 1)
#define DEPTHS (WHERE + CELLS)
// The slow mean of the light before `keep` held the lamps down (and, in w, the luminance of the
// last frame's own mean), then from WHOLE + 1 on that light, one a cell.
#define WHOLE (DEPTHS + 75 * CELLS)
RWStructuredBuffer<float4> cells : register(u1);
// Three a point: red, green and blue, each a mean and a direction.
RWStructuredBuffer<float4> points : register(u2);
// The same as bytes, for the count of the list at MORE.
RWByteAddressBuffer raw_points : register(u2);
void put(uint at, float4 v) { raw_points.Store4(at * 16, asuint(v)); }
#define POINTS_READY (PX * PY * 3)
// From OTHERS on, three a point three times more: the light at the nearest, at the farthest
// and at a surface between them in the point's tile, where they are not the point's own; from
// OTHER_Z on, one a point: how far its own surface and those three are (0: none).
#define OTHERS (POINTS_READY + 1)
#define OTHER_Z (OTHERS + PX * PY * 9)
// The list of those surfaces, for `gather_more`: how many, then for each where it is and
// where its light goes.
#define MORE (OTHER_Z + PX * PY)
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// The keep's share of the new frame in a cell's light (the rest is the frame before).
static const float KEEP_NEW = 0.5;
// A texel counts for no more than this many times the room's slow mean. The title lights what is
// beside a lamp itself; the lamp's light from the cells, coarse as they are, moved over the ground
// and the trees beside it with the view. What this takes is given back evenly (`evenly`).
static const float LAMP_MOST = 3.0;
// The slow mean's share of a point's light, and the mean falls four times slower than it rises, so a lamp
// leaving the view does not darken the room at once.
static const float MEAN_SHARE = 0.5;

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

// The light the lamps were held down by, the same everywhere.
float3 evenly() {
    return max(cells[WHOLE].rgb - cells[CELLS].rgb, 0.0);
}

RWTexture2D<float3> radiance : register(u0);
// One group a cell, one thread for each of its 25 places: a thread for the whole cell waited
// for some 900 texels one after the other.
groupshared float3 part_light[25];
groupshared float4 part_place[25];
groupshared float3 part_whole[25];
[RootSignature(RS)]
[numthreads(5, 5, 1)]
void keep(uint3 at : SV_GroupID, uint3 part : SV_GroupThreadID, uint one : SV_GroupIndex) {
    uint w, h;
    radiance.GetDimensions(w, h);
    uint cell = at.y * CX + at.x;
    float4 place_sum = 0;
    float2 spots = float2(CX, CY) * 15.0 / float2(w, h);
    uint x = part.x, y = part.y;
    // Every texel of the place, not one: a lamp of a texel or two, which the
    // frame's jitter moves by part of a texel, stays in the sum. A single
    // sample found it in one frame and missed it in the next, and at night
    // the cell's light, and the light the estimate gives the street around
    // it, jumped by ten times and more (`place_span`).
    uint2 a = (uint2(at.x * 5 + x, at.y * 5 + y) * uint2(w, h)) / uint2(CX * 5, CY * 5);
    uint2 b = max((uint2(at.x * 5 + x + 1, at.y * 5 + y + 1) * uint2(w, h)) / uint2(CX * 5, CY * 5), a + 1);
    float2 first = float2(at.x * 5 + x, at.y * 5 + y) * 3.0;
    uint from = DEPTHS + cell * 75 + (y * 5 + x) * 3;
    float3x3 away = float3x3(cells[from].xyz, cells[from + 1].xyz, cells[from + 2].xyz);
    float3 place = 0, whole = 0;
    // By the last frame's own mean where that is more: a dark picture that turns bright at once
    // is not held down until the slow mean has followed.
    float4 room_cell = WaveReadLaneFirst(cells[CELLS]);
    float room_whole = WaveReadLaneFirst(cells[WHOLE].w);
    float room = max(dot(room_cell.rgb, LUMA), room_whole);
    float held = room_cell.a > 0.0 ? clamp(LAMP_MOST * room, 1e-3, 20.0) : 20.0;
    for (uint ty = a.y; ty < b.y; ty++) {
        float down = (float(ty) + 0.5) * spots.y - first.y;
        float3 row = down < 1.0 ? away[0] : down < 2.0 ? away[1] : away[2];
        uint tx = a.x;
        for (; tx + 4u <= b.x; tx += 4u) {
            float3 raw[4];
            [unroll] for (uint k0 = 0; k0 < 4; k0++) raw[k0] = radiance[uint2(tx + k0, ty)];
            [unroll] for (uint k1 = 0; k1 < 4; k1++) {
                float3 t = max(raw[k1], 0.0);
                t = any(isnan(t)) || any(isinf(t)) ? 0.0 : t;
                t /= max(1.0, dot(t, LUMA) / 20.0);
                whole += t;
                t /= max(1.0, dot(t, LUMA) / held);
                place += t;
                uint cur_x = tx + k1;
                float across = (float(cur_x) + 0.5) * spots.x - first.x;
                float lit = dot(t, LUMA) + 1e-6;
                place_sum += lit * float4(cur_x, ty, 1.0, across < 1.0 ? row.x : across < 2.0 ? row.y : row.z);
            }
        }
        for (; tx < b.x; tx++) {
            float3 t = max(radiance[uint2(tx, ty)], 0.0);
            t = any(isnan(t)) || any(isinf(t)) ? 0.0 : t;
            t /= max(1.0, dot(t, LUMA) / 20.0);
            whole += t;
            t /= max(1.0, dot(t, LUMA) / held);
            place += t;
            float across = (float(tx) + 0.5) * spots.x - first.x;
            float lit = dot(t, LUMA) + 1e-6;
            place_sum += lit * float4(tx, ty, 1.0, across < 1.0 ? row.x : across < 2.0 ? row.y : row.z);
        }
    }
    float own = 1.0 / float((b.x - a.x) * (b.y - a.y));
    part_light[one] = place * own;
    part_whole[one] = whole * own;
    part_place[one] = place_sum;
    GroupMemoryBarrierWithGroupSync();
    if (one != 0) return;
    float3 sum = 0, whole_sum = 0;
    place_sum = 0;
    for (uint i = 0; i < 25; i++) {
        sum += part_light[i];
        whole_sum += part_whole[i];
        place_sum += part_place[i];
    }
    cells[WHOLE + 1 + cell] = float4(whole_sum / 25.0, 1.0);
    // Half of the frame before: a lamp so small that the jitter shows it in one
    // frame's radiance and not in the next still pumps a little otherwise.
    float4 was = cells[at.y * CX + at.x];
    float3 now = sum / 25.0;
    cells[at.y * CX + at.x] = float4(was.a > 0.0 && all(isfinite(was.rgb)) ? lerp(was.rgb, now, KEEP_NEW) : now, 1.0);
    // From the texels' sums to the directions'.
    float2 ndc = (place_sum.xy + 0.5 * place_sum.z) * 2.0 / float2(w, h) - place_sum.z;
    place_sum.xy = float2(ndc.x * tan_y * float(w) / float(h), -ndc.y * tan_y);
    // The place follows at the same rate as the light.
    float4 before = cells[WHERE + cell];
    if (was.a > 0.0 && before.w > 0.0 && all(isfinite(before))) place_sum = lerp(before, place_sum, KEEP_NEW);
    cells[WHERE + cell] = place_sum;
    float3 p = place_sum.xyz / max(place_sum.w, 1e-12);
    cells[CELLS + 1 + cell] = float4(p, p.z * p.z);
}
// One thread a column of the cells: one thread for them all waited for each in turn.
groupshared float3 column[CX];
groupshared float3 column_whole[CX];
[RootSignature(RS)]
[numthreads(CX, 1, 1)]
void mean(uint one : SV_GroupIndex) {
    float3 sum = 0, whole = 0;
    for (uint i = one; i < CELLS; i += CX) {
        sum += cells[i].rgb;
        whole += cells[WHOLE + 1 + i].rgb;
    }
    column[one] = sum;
    column_whole[one] = whole;
    GroupMemoryBarrierWithGroupSync();
    if (one != 0) return;
    for (uint c = 1; c < CX; c++) {
        sum += column[c];
        whole += column_whole[c];
    }
    float4 was = cells[CELLS];
    float3 now = sum / CELLS;
    float rate = dot(now, LUMA) < dot(was.rgb, LUMA) ? follow * 0.25 : follow;
    cells[CELLS] = float4(was.a > 0.0 ? lerp(was.rgb, now, rate) : now, 1.0);
    // At the same rate, so that their difference is only what the lamps were held down by.
    cells[WHOLE] = float4(was.a > 0.0 ? lerp(cells[WHOLE].rgb, whole / CELLS, rate) : whole / CELLS, dot(now, LUMA));
}

[RootSignature(RS)]
[numthreads(8, 4, 1)]
void place(uint3 at : SV_DispatchThreadID) {
    // The gather that follows starts its list anew.
    if (all(at.xy == 0)) points[MORE] = 0;
    float2 size = float2(width, height);
    // The depth now, for the keep that comes later in the frame: it reads the light of
    // this frame, which the gather only uses in the next. Put at the next frame's depth,
    // a lamp's light was on the tree, the grass or the sky that had come to its texel
    // as the camera turned, and jumped between them.
    uint cell = at.y * CX + at.x;
    for (uint i = 0; i < 75; i += 3) {
        // The nine spots of one of the 5x5 places the keep goes through, read together.
        uint2 first = uint2(i / 3 % 5, i / 15) * 3;
        float3 d[3];
        [unroll] for (uint k = 0; k < 9; k++) {
            float2 in_cell = (float2(first.x + k % 3, first.y + k / 3) + 0.5) / 15.0;
            int2 q = int2((float2(at.xy) + in_cell) * size / float2(CX, CY));
            d[k / 3][k % 3] = depth.Load(int3(clamp(q, int2(0, 0), int2(size) - 1), 0));
        }
        // As 1/z, which is what the keep adds up.
        [unroll] for (uint j = 0; j < 3; j++) cells[DEPTHS + cell * 75 + i + j] = float4(max(max(d[j], 1e-7) / near, 0.001), 0.0);
    }
}

#define LIGHT_TILE 64u
groupshared float4 gs_where[LIGHT_TILE];
groupshared float3 gs_light[LIGHT_TILE];
// Cooperative tile load across all 32 lanes keeps every cell read shared across the wave
// and keeps the exact 0..CELLS-1 accumulation order for bit-exact parity.
void light_at_shared(float3 p, uint at0, bool active, uint lid) {
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0;
    float3 toward = 0, light = 0, red = 0, green = 0, blue = 0;
    for (uint i = 0; i < CELLS; i += LIGHT_TILE) {
        float4 w0 = cells[CELLS + 1 + i + lid];
        float4 w1 = cells[CELLS + 1 + i + lid + 32u];
        float3 l0 = cells[i + lid].rgb;
        float3 l1 = cells[i + lid + 32u].rgb;
        gs_where[lid] = w0;
        gs_where[lid + 32u] = w1;
        gs_light[lid] = l0;
        gs_light[lid + 32u] = l1;
        GroupMemoryBarrierWithGroupSync();
        if (active) {
            [unroll] for (uint j = 0; j < LIGHT_TILE; j++) {
                float4 c = gs_where[j];
                float3 L = gs_light[j];
                float3 d = c.xyz - p;
                float dd = dot(d, d);
                float w = c.w / (dd + r2);
                float3 dir = d / sqrt(dd + 0.25 * r2);
                whole += w;
                toward += w * dir;
                light += w * L;
                red += w * L.r * dir;
                green += w * L.g * dir;
                blue += w * L.b * dir;
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (!active) return;
    whole = max(whole, 1e-6);
    light /= whole;
    toward /= whole;
    put(at0, float4(red / whole - light.r * toward, light.r));
    put(at0 + 1, float4(green / whole - light.g * toward, light.g));
    put(at0 + 2, float4(blue / whole - light.b * toward, light.b));
}
[RootSignature(RS)]
[numthreads(32, 1, 1)]
void gather(uint3 at : SV_DispatchThreadID, uint lid : SV_GroupIndex) {
    // Uniform across the dispatch: safe before shared-memory barriers.
    if (WaveReadLaneFirst(cells[CELLS].a) == 0.0) return;
    float2 size = float2(width, height);
    uint point_at = at.y * PX + at.x;
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size);
    light_at_shared(p, point_at * 3, true, lid);
    float3 nearest = p, farthest = p;
    float bend = 0.0;
    float before[18];
    float3 tile[36];
    for (uint i = 0; i < 36; i++) {
        float2 in_tile = (float2(i % 6, i / 6) + 0.5) / 6.0;
        float3 o = seen(int2((float2(at.xy) + in_tile) * size / float2(PX, PY)), size);
        tile[i] = o;
        if (o.z < nearest.z) nearest = o;
        if (o.z > farthest.z) farthest = o;
        // 1/z is even across a flat surface however it leans: two spots on opposite sides of
        // the point then make twice the point's. Where they do not, an edge runs through.
        float d = p.z / o.z;
        if (i < 18) before[i] = d;
        else bend = max(bend, abs(before[35 - i] + d - 2.0));
    }
    // With an edge in the tile, a desk close behind a door's bar is a surface of its own too.
    float apart = bend > 0.03 ? 1.02 : 1.1;
    float3 others = float3(nearest.z * apart < p.z ? nearest.z : 0.0, farthest.z > p.z * apart ? farthest.z : 0.0, 0.0);
    // Trunks one behind the other: one between the nearest and the farthest surface took their
    // light wherever no point showed it. Of the surfaces between, the one most apart from the
    // point's own, the nearest and the farthest.
    float3 between = p;
    float most_apart = apart;
    for (uint j = 0; j < 36; j++) {
        float z = tile[j].z;
        float off = min(max(z, p.z) / min(z, p.z), min(z / nearest.z, farthest.z / z));
        if (off > most_apart) {
            most_apart = off;
            between = tile[j];
            others.z = z;
        }
    }
    uint slot;
    if (others.x > 0.0) {
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(nearest), OTHERS + point_at * 3));
    }
    if (others.y > 0.0) {
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(farthest), OTHERS + (PX * PY + point_at) * 3));
    }
    if (others.z > 0.0) {
        raw_points.InterlockedAdd(MORE * 16, 1, slot);
        raw_points.Store4((MORE + 1 + slot) * 16, uint4(asuint(between), OTHERS + (2 * PX * PY + point_at) * 3));
    }
    put(OTHER_Z + point_at, float4(p.z, others));
    // The UAV barrier after this dispatch makes the points and flag visible together.
    if (point_at == 0) put(POINTS_READY, float4(1, 0, 0, 0));
}

[RootSignature(RS)]
[numthreads(32, 1, 1)]
void gather_more(uint3 gid : SV_GroupID, uint lid : SV_GroupIndex) {
    uint count = WaveReadLaneFirst(raw_points.Load(MORE * 16));
    for (uint base = gid.x * 32u; base < count; base += PX * PY) {
        uint i = base + lid;
        bool active = i < count;
        float3 p = 0;
        uint dst = 0;
        if (active) {
            uint4 one = raw_points.Load4((MORE + 1 + i) * 16);
            p = asfloat(one.xyz);
            dst = one.w;
        }
        light_at_shared(p, dst, active, lid);
    }
}

RWTexture3D<float3> scattered : register(u0);
// No more than a multiple of the light around: of the room as the last
// seconds showed it, and of the surface seen in this direction (towards a
// window the air outside may be as bright as the sky is).
[RootSignature(RS)]
[numthreads(8, 8, 2)]
void clear_air(uint3 at : SV_DispatchThreadID) {
    uint w, h, d;
    scattered.GetDimensions(w, h, d);
    if (at.x >= w || at.y >= h || at.z >= d) return;
    float4 room = cells[CELLS];
    if (room.a == 0.0) return;
    uint2 q = min(uint2((float2(at.xy) + 0.5) / float2(w, h) * float2(PX, PY)), uint2(PX - 1, PY - 1));
    uint at0 = (q.y * PX + q.x) * 3;
    float3 seen_there = room.rgb;
    if (points[POINTS_READY].x > 0.0) {
        seen_there = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
    }
    float far = float(at.z) / float(d);
    float cap = other * lerp(dot(room.rgb, LUMA), dot(seen_there, LUMA), far);
    float3 c = scattered[at];
    float has = dot(c, LUMA);
    if (has > cap) scattered[at] = c * (cap / has);
}

RWTexture2D<float3> reflected : register(u0);
// Each texel of the reflections' image (half the picture's size): the light
// the points around send along the reflected direction, as `raise` takes it
// along the normal; `level` is the share, `other` the share of the
// title's sky kept, made no brighter than that.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void reflect_light(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(w, h));
    float3 c = seen(p, size);
    // Nothing is reflected by the sky.
    if (c.z >= 999.0) return;
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    float3 v = normalize(c);
    float3 ray = v - 2.0 * dot(v, n) * n;
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float wgt = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += wgt * points[at0];
        sg += wgt * points[at0 + 1];
        sb += wgt * points[at0 + 2];
        sum += wgt;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    // Radiance from the first moments: three times the direction's share
    // for an even spread of directions, a little less for a smooth image.
    float3 found = all + 2.0 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / sum;
    found = clamp(found, 0.1 * all, 3.0 * all);
    found = lerp(found, cells[CELLS].rgb, MEAN_SHARE) * level;
    found = any(isnan(found)) || any(isinf(found)) ? 0.0 : max(found, 0.0);
    float3 was = reflected[at.xy];
    was = any(isnan(was)) || any(isinf(was)) ? 0.0 : max(was, 0.0);
    float has = dot(was, LUMA);
    was *= min(1.0, dot(found, LUMA) / max(has, 1e-6));
    reflected[at.xy] = lerp(found, was, other);
}

// The same image where the scene's depth was not among the program's tables
// (no point, no normal, so no reflected direction): each texel takes the
// light the points around the surface seen there hold, whatever its
// direction, and the room's slow mean before any point was gathered.
// `level` and `other` as above.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void bound_light(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float4 room = cells[CELLS];
    if (room.a == 0.0) return;
    float3 found = room.rgb;
    if (points[POINTS_READY].x > 0.0) {
        uint2 q = min(uint2((float2(at.xy) + 0.5) / float2(w, h) * float2(PX, PY)), uint2(PX - 1, PY - 1));
        uint at0 = (q.y * PX + q.x) * 3;
        float3 seen_there = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
        found = lerp(seen_there, found, 0.2);
    }
    found *= level;
    found = any(isnan(found)) || any(isinf(found)) ? 0.0 : max(found, 0.0);
    float3 was = reflected[at.xy];
    was = any(isnan(was)) || any(isinf(was)) ? 0.0 : max(was, 0.0);
    float has = dot(was, LUMA);
    was *= min(1.0, dot(found, LUMA) / max(has, 1e-6));
    reflected[at.xy] = lerp(found, was, other);
}

RWTexture2D<uint> light : register(u0);
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
// How much a surface counts for a texel by how far off in depth it is: a tenth of the way off
// half of what it would by 1 / off, farther off next to nothing. A thin bar beside a lamp took
// some of the light of the room behind it, and changed as it moved among the points.
float at_depth(float z, float at) {
    float off = abs(z - at) / at;
    return 1.0 / ((0.02 + off) * (1.0 + 100.0 * off * off));
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    // How open it is.
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963 + noise * 6.2831853;
            float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
            float3 v = seen(p + int2(round(o)), size) - c;
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    float3 found;
    // Preserve the title's light until a keep and gather have executed.
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    // Between the four points around, those at its own depth first; which
    // four is dithered a little.
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float4 zs = points[OTHER_Z + q.y * PX + q.x];
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) * at_depth(zs.x, c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += w * points[at0];
        sg += w * points[at0 + 1];
        sb += w * points[at0 + 2];
        sum += w;
        // The other surfaces of the point's tile, where it has them.
        float3 others = zs.yzw;
        for (uint j = 0; j < 3; j++) {
            if (others[j] <= 0.0) continue;
            uint at1 = OTHERS + j * PX * PY * 3 + at0;
            w = (b.x * b.y + 1e-3) * at_depth(others[j], c.z);
            sr += w * points[at1];
            sg += w * points[at1 + 1];
            sb += w * points[at1 + 2];
            sum += w;
        }
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    found = all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
    found = clamp(found, 0.2 * all, 2.5 * all);
    found = (lerp(found, cells[CELLS].rgb, MEAN_SHARE) + evenly()) * level * open;
    found = (isnan(found) || isinf(found)) ? 0.0 : max(found, 0.0);
    // Nothing of what the program left: it is the sky's light where it is true, and else blocks of what its memory held.
    light[p] = pack(found);
}

// The same light everywhere, whatever there is.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void neutral(uint3 at : SV_DispatchThreadID) {
    light[at.xy] = pack(float3(1.0, 0.98, 0.94) * level);
}

// Rays that found nothing reflect nothing: what is in the image is of another frame, or of another picture.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void nothing(uint3 at : SV_DispatchThreadID) {
    reflected[at.xy] = 0.0;
}

// The light the engine measures at places of its choosing, by which it lights a phone's screen among others: 56 bytes each, nine
// coefficients of three colours as halves, the first three the mean. The mean is no less than the light around.
RWByteAddressBuffer records : register(u2);
[RootSignature(RS)]
[numthreads(32, 1, 1)]
void measured(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    float3 room = cells[WHOLE].rgb;
    if (cells[CELLS].a == 0.0 || any(isnan(room)) || any(isinf(room))) return;
    // The first coefficient of light that is the same from everywhere: the light over
    // the first harmonic, 1 / (2 * sqrt(pi)).
    float3 least = min(max(room, 0.0) * level * 3.5449077, 65000.0);
    uint2 was = records.Load2(id.x * 56);
    float3 mean = float3(f16tof32(was.x), f16tof32(was.x >> 16), f16tof32(was.y));
    mean = float3(isnan(mean.x) ? 0.0 : mean.x, isnan(mean.y) ? 0.0 : mean.y, isnan(mean.z) ? 0.0 : mean.z);
    uint3 now = f32tof16(max(mean, least));
    records.Store2(id.x * 56, uint2(now.x | now.y << 16, now.z | (was.y & 0xffff0000)));
}

// What a mirror shows is drawn as a view of its own; its surfaces' colours get the light around.
Texture2D<float4> colour : register(t0);
struct Corner {
    float4 at : SV_Position;
    nointerpolation float3 around : AROUND;
};
// The light around, once for the triangle: the mean of one
// point in a hundred with a fifth of the picture's slow mean (as the
// resolve's stand-in mixes them for a texel).
[RootSignature(RS)]
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.at = float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
    float4 room = cells[CELLS];
    if (room.a == 0.0) {
        c.around = 0.0;
        return c;
    }
    float3 mean = room.rgb;
    mean = any(isnan(mean)) || any(isinf(mean)) ? 0.0 : max(mean, 0.0);
    if (points[POINTS_READY].x == 0.0) {
        c.around = mean * level;
        return c;
    }
    float3 sum = 0.0;
    for (uint y = 0; y < 9; y++) for (uint x = 0; x < 16; x++) {
        uint at0 = ((y * 10 + 5) * PX + x * 10 + 5) * 3;
        float3 l = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
        sum += any(isnan(l)) || any(isinf(l)) ? 0.0 : max(l, 0.0);
    }
    c.around = lerp(sum / 144.0, mean, 0.2) * level;
    return c;
}
[RootSignature(RS)]
float4 mirror(Corner at) : SV_Target {
    float3 c = max(colour.Load(int3(int2(at.at.xy), 0)).rgb, 0.0);
    if (decode > 0.0) c = pow(c, 2.2);
    return float4(c * at.around, 0.0);
}
