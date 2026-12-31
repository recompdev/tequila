// The plants of the ground cover: what a6a6702e5c2a8ba9 and df4b2c7798c14c90 have in common, and under TOUCHED what the second does besides
// (it flutters, is pressed flat by the mask, and gives way to what walks through it). Each program's own file has its bindings' digest and names.
#include "words.hlsli"
#ifdef TOUCHED
#define MORE 4                  // (Its second table has one entry more, before the last five.)
#else
#define MORE 0
#endif

cbuffer Roots : register(b0, space0) { uint4 c[5]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
#ifdef TOUCHED
ByteAddressBuffer volumes_ : register(t0, space2);
ByteAddressBuffer touchThen_ : register(t1, space2);
ByteAddressBuffer touchNow_ : register(t2, space2);
ByteAddressBuffer types_ : register(t3, space2);
ByteAddressBuffer wind_ : register(t4, space2);
#else
ByteAddressBuffer wind_ : register(t128, space1);
ByteAddressBuffer volumes_ : register(t0, space2);
ByteAddressBuffer gustsNow_ : register(t1, space2);
ByteAddressBuffer gustsThen_ : register(t2, space2);
#endif
SamplerState nearest : register(s0, space0);

// (The place is `precise`, the same bits as the translated program's. It costs nothing. Both frames go through the same loops, so the place in
// the frame before, t4 and t7, is worked out as exactly as this one's: where nothing moves the two are the same bits. The translated program works
// part of it out a second time, free to be fused, and is a little off at one vertex in a thousand. Loops written out one by one do the same.)
struct Out {
    float clip : SV_ClipDistance0;
    precise float4 pos : SV_Position;
    nointerpolation uint4 t0 : TEXCOORD0;
    HALF4 t1 : TEXCOORD1;
    HALF4 t2 : TEXCOORD2;
    float2 t4 : TEXCOORD4;
    float2 t5 : TEXCOORD5;
    float3 t6 : TEXCOORD6;
    float t7 : TEXCOORD7;
};

// Row `n` of what the lanes of a wave loaded, each another one.
#define ROW(rows, n) WaveReadLaneAt(rows, n)

#ifdef TOUCHED
struct Kinds {
    uint base;
    uint L(uint at) { return types_.Load(base + at); }
    uint4 L4(uint at) { return types_.Load4(base + at); }
};
#endif
uint tex(uint w) { return min(w & 268435455u, 999999u); }
uint bindless(uint w) { return min(w & 134217727u, 606782u); }

float len2yx(float3 v) { return mad(v.z, v.z, mad(v.y, v.y, v.x * v.x)); }
float edge(float3 d) { return max(max(abs(d.x), abs(d.y)), abs(d.z)); }
bool within(float3 d) { return all(abs(d) <= 0.5); }

uint4 scrambled(uint4 s) {
    const uint M = 16777215u;
    uint4 v = (s & M) * 12616645u + 1013904223u;
    v.x += (v.y & M) * (v.w & M); v.y += (v.x & M) * (v.z & M); v.z += (v.x & M) * (v.y & M); v.w += (v.y & M) * (v.z & M);
    v ^= v >> 12;
    v.x = (v.x + v.y * v.w) & M; v.y = (v.y + v.x * v.z) & M; v.z = (v.z + v.x * v.y) & M; v.w = (v.w + v.y * v.z) & M;
    return v;
}

// The wind's numbers are loaded where they are used. They are the same for the whole group, and a lane that has all of both frames' from the start
// holds 130 of them through every wait for a sample, half of what it holds at its fullest. `o`: where the frame's begin (680 bytes each).
float wf(uint at) { return asfloat(wind_.Load(at)); }
float2 wf2(uint at) { return asfloat(wind_.Load2(at)); }
float3 wf3(uint at) { return asfloat(wind_.Load3(at)); }
float4 wf4(uint at) { return asfloat(wind_.Load4(at)); }
// One of the wind's four boxes, 96 bytes apart: 296 the one round the player, 392 the middle one, 488 the other, 584 the finer.
struct Box { float3 o, s; float k; };
Box boxOf(uint at) { Box b; b.o = wf3(at); b.s = wf3(at + 36); b.k = wf(at + 52); return b; }

struct Gust { float4 a, b, d; float2 e; };
#ifdef TOUCHED
Gust gustIn(Buf from, uint i) { Gust g; uint o = i * 60; g.a = asfloat(from.L4(o)); g.b = asfloat(from.L4(o + 16)); g.d = asfloat(from.L4(o + 32)); g.e = asfloat(from.L2(o + 52)); return g; }
#else
Gust gustNow(uint i, uint shift) { Gust g; uint o = i * 60 + shift; g.a = asfloat(gustsNow_.Load4(o)); g.b = asfloat(gustsNow_.Load4(o + 16)); g.d = asfloat(gustsNow_.Load4(o + 32)); g.e = asfloat(gustsNow_.Load2(o + 52)); return g; }
Gust gustThen(uint i, uint shift) { Gust g; uint o = i * 60 + shift; g.a = asfloat(gustsThen_.Load4(o)); g.b = asfloat(gustsThen_.Load4(o + 16)); g.d = asfloat(gustsThen_.Load4(o + 32)); g.e = asfloat(gustsThen_.Load2(o + 52)); return g; }
#endif

Gust gustOf(float4 a, float4 b, float4 c_, float4 d) { Gust g; g.a = a; g.b = b; g.d = c_; g.e = d.zw; return g; }

float2 gustAt(Gust g, float3 p, float2 off) {
    float3 r = float3((p.x - g.a.x) + off.x, (p.y - g.a.y) + off.y, p.z - g.a.z);
    return float2(g.e.x * mad(g.d.w, r.z, mad(g.d.y, r.x, g.d.z * r.y)), g.e.x * mad(-g.b.y, r.z, -mad(g.a.w, r.x, g.b.x * r.y)));
}

struct Volume { float3 a; float2 b; float4 d, e, m; float3 lo, inv, rng, low; };
Volume volume(uint i, uint shift) {
    Volume v; uint o = i * 144 + shift;
    v.a = asfloat(volumes_.Load3(o)); v.b = asfloat(volumes_.Load2(o + 24)); v.d = asfloat(volumes_.Load4(o + 36)); v.e = asfloat(volumes_.Load4(o + 48));
    v.lo = asfloat(volumes_.Load3(o + 64)); v.inv = asfloat(volumes_.Load3(o + 80)); v.low = asfloat(volumes_.Load3(o + 96)); v.rng = asfloat(volumes_.Load3(o + 112));
    v.m = asfloat(volumes_.Load4(o + 128));
    return v;
}
Volume volumeOf(float4 a, float4 b, float4 c_, float4 d, float4 e, float4 f, float4 g, float4 h, float4 i) {
    Volume v; v.a = a.xyz; v.b = b.zw; v.d = float4(c_.yzw, d.x); v.e = d; v.lo = e.xyz; v.inv = f.xyz; v.low = g.xyz; v.rng = h.xyz; v.m = i; return v;
}
float3 volumeAt(Volume v, float3 p) { return float3(v.b.x * (p.x - v.a.x), mad(-(p.y - v.a.y), v.b.y, 1), v.m.y * (p.z - v.a.z)); }
float3 volumeAdds(Volume v, float3 t, float z, float ground, float3 sum) {
    float3 d = mad(saturate((t - v.lo) * v.inv), v.rng, v.low);
    uint kind = asuint(v.m.z);
    float l = kind == 2 ? len2(d) : mad(d.x, d.x, d.y * d.y);
    float r = 9.99999975e-05 < l ? rsqrt(l) : 0;
    float3 n = mul0(d, r);
    d.xy = kind == 1 || kind == 2 ? n.xy : d.xy; d.z = kind == 2 ? n.z : d.z;
    float up = saturate(((z - ground) - v.e.z) * v.e.w), down = saturate((v.e.x + (ground - z)) * v.e.y);
    float much = v.m.x * (1 > up ? 1.0 : 0.0), flat = 0 < up ? v.d.y * up : v.d.x * down;
    return float3(mad(flat * d.x, much, sum.x), mad(flat * d.y, much, sum.y), mad((v.d.z * d.z) * (1 - max(up, down)), much, sum.z));
}

#ifdef TOUCHED
// What walks through the plants: 60 bytes each, of this frame and of the one before.
struct Touch { float3 at; float2 way; float len, rad, much; float2 turn; float2 fall; float high; uint flags; };
Touch touchOf(uint4 a, uint4 b, uint4 c_, uint4 d) {
    Touch t; t.at = asfloat(a.xyz); t.way = asfloat(uint2(a.w, b.x)); t.len = asfloat(b.y); t.rad = asfloat(b.z); t.much = asfloat(b.w);
    t.turn = asfloat(c_.xy); t.fall = asfloat(d.xy); t.high = asfloat(d.z); t.flags = d.w; return t;
}
// The plant as they meet it: where it stands, which way is up, the vertex laid on the ground, and how it takes it.
struct Stand { float3 base, axis, flatAt, ip; float lz, soft, thin, tall, wet, low, turn; bool all_, spotted; };
struct Near { float far, much; float2 dir; bool away; };
float along(float3 p, float3 axis) { return mad(p.z, axis.z, mad(p.x, axis.x, p.y * axis.y)); }

void strongest(inout Near s, Touch t, Stand h) {
    const float2 d = t.at.xy - h.base.xy; const float d2 = mad(d.x, d.x, d.y * d.y);
    const bool below = t.at.z <= h.base.z, lone = (t.flags & 8) == 0;
    const float len = t.len - (lone ? h.thin : 0), z1 = below ? 0 : t.at.z - h.base.z, z2 = (below ? 0.0 : 1.0) * (h.base.z - t.at.z);
    const float q = saturate(mad(len, 1 / t.rad, -1)), lim = abs(mad(-mad(q, -0.5, 0.75), t.rad, len));
    float on = mad(-t.at.x, t.way.x, mad(-t.at.y, t.way.y, mad(t.way.x, h.base.x, t.way.y * h.base.y)));
    on = abs(on) > lim ? (on < 0 ? -lim : lim) : on;
    const float2 e = float2(mad(-on, t.way.x, h.base.x - t.at.x), mad(-on, t.way.y, h.base.y - t.at.y));
    const float l = sqrt(mad(e.x, e.x, mad(e.y, e.y, z2 * z2))); const float2 g = mul0(e, 1 / l);
    const float x = mad(-mad(abs(mad(t.way.x, g.x, t.way.y * g.y)), -0.25 + -0.5 * q, 1), t.rad, l);
    const float a = t.much * (0 < l ? 1 - saturate(mul0(x, 1 / (h.spotted ? t.fall.y : t.fall.x))) : 1), b = (t.flags & 4) == 0 ? a : (t.much * a) * h.wet;
    const bool is = (t.flags & 2) == 0 || (h.all_ && -0.200000003 <= along(t.at, h.axis) - along(h.flatAt, h.axis)), more = is && !(s.much > b);
    s.far = more ? sqrt(mad(z1, z1, d2)) : s.far; s.dir = more ? mul0(d, rsqrt(d2)) : s.dir; s.away = more ? (t.flags & 1) != 0 : s.away; s.much = is ? max(s.much, b) : s.much;
}
// A direction, across the way that is up for the plant.
float3 across(float2 u, float3 axis) { const float a = mad(axis.x, u.x, axis.y * u.y); return float3(mad(-a, axis.x, u.x), mad(-a, axis.y, u.y), axis.z * a); }
float3 pushed(float3 p, Touch t, Stand h) {
    const bool lone = (t.flags & 8) == 0;
    const float2 d = t.at.xy - h.base.xy; const float d2 = mad(d.x, d.x, d.y * d.y); const float2 n = mul0(d, rsqrt(d2));
    const float rad = lone ? t.rad : t.rad * h.tall, len = lone ? t.len : t.len * h.tall, c_ = mad(t.way.x, n.x, t.way.y * n.y);
    const float2 o = mad(n, -h.turn, t.turn); float2 u = mul0(o, rsqrt(mad(o.x, o.x, o.y * o.y))); u = t.much < 0 ? -u : u;
    const float much = ((saturate(mad(-sqrt(d2), 1 / mad(c_ * c_, len - rad, rad), 1)) * h.soft) * abs(t.much)) * saturate(mul0(-(t.at.z - h.base.z), 1 / t.high) + 1);
    const float3 q = across(u, h.axis); const float r = rsqrt(mad(q.z, q.z, mad(q.x, q.x, q.y * q.y))), g = mul0(h.lz, r);
    const float m = mad(saturate(1.33333337 * much), -0.5, 1), w = saturate((t.flags & 4) == 0 ? much : (t.much * much) * h.wet);
    const bool is = ((t.flags & 2) == 0 || h.all_) && 0 < much;
    return is ? float3(mad(w, mad(g * q.x, m, h.flatAt.x - p.x), p.x), mad(w, mad(g * q.y, m, h.flatAt.y - p.y), p.y), mad(w, mad(-(h.lz * q.z), r, (0.0500000007 + h.flatAt.z) - p.z), p.z)) : p;
}
// Laid down that way, by so much.
float3 laid(float3 p, float2 dir, float much, float ground, float z, Stand h) {
    const float3 q = across(dir, h.axis); const float r = rsqrt(mad(q.z, q.z, mad(q.x, q.x, q.y * q.y))), m = mad(saturate(1.33333337 * much), -0.5, 1);
    const float over = along(p - h.ip, h.axis), foot = mad(h.axis.z, -over, p.z), least = min(h.ip.z, foot);
    const float2 to = mad(mul0(q.xy * h.lz, r), m, -(over * h.axis.xy));
    return float3(mad(to, much, p.xy), mad(mad(foot - least, h.low, mad(-(h.lz * q.z), r, (ground - p.z) + least)), much, z));
}
#endif

// What the wind does to the plant in one frame, up to its strongest gust: everything that needs samples placed by the plant's place alone.
struct Asked { float4 box; float turb; float3 over, mid, wide, push; float4 ground; };

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    // ---- What needs nothing: the tables' words, the vertex buffer's head, the wind's numbers.
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, a2 = (c[2].z >> 5) << 2;
    const uint cmd = c[3].y, sh = c[4].z;
    const uint gid = group.x & 33554431u, pack = cmd >> 29;
    const uint wRot = tables.Load(a0 + 32), wTime = tables.Load(a0 + 220), wTypes = tables.Load(a0 + 240), wGlob = tables.Load(a0 + 316), wList = tables.Load(a0 + 344), wProp = tables.Load(a0 + 356);
    const uint wPatch = tables.Load(a0 + 116), wMidThen = tables.Load(a0 + 388), wTurb = tables.Load(a0 + 432), wNoise = tables.Load(a0 + 480), wBoxNow = tables.Load(a0 + 492), wAltThen = tables.Load(a0 + 500);
    const uint wWave = tables.Load(a0 + 508), wBoxThen = tables.Load(a0 + 540), wGround = tables.Load(a0 + 588), wPush = tables.Load(a0 + 612), wMidNow = tables.Load(a0 + 620);
    const uint wOverNow = tables.Load(a0 + 664), wOverThen = tables.Load(a0 + 704);
    const uint4 w181 = tables.Load4(a0 + 724);          // gusts' texture, -, the wide one, this frame's other box
    const uint4 w1 = tables.Load4(a1 + 4), w5 = tables.Load4(a1 + 20 + MORE); const uint wCam = tables.Load(a1 + 36 + MORE);
    const uint wK = tables.Load(a2);
    const uint4 vbHead = vertices_.Load4(0), vbMin = vertices_.Load4(96); const float4 vbScale = asfloat(vertices_.Load4(112)); const uint vbCol1 = vertices_.Load(48);
#ifdef TOUCHED
    const uint ws = (sh >> 20) & 12, vs = (sh >> 28) & 12, ts1 = (sh >> 26) & 12, ts0 = (sh >> 24) & 12;
    const Buf gustsNow = buf(tables.Load(a0 + 128)), gustsThen = buf(tables.Load(a0 + 248));
    const uint wSpot = tables.Load(a1 + 20);
#define GUST_NOW(i) gustIn(gustsNow, i)
#define GUST_THEN(i) gustIn(gustsThen, i)
#define GUST4_NOW(at, part) gustsNow.L4((at) + (part))
#define GUST4_THEN(at, part) gustsThen.L4((at) + (part))
#define KINDS
#else
    const uint ws = (sh & 3) << 2, vs = (sh >> 28) & 12, gs0 = (sh >> 26) & 12, gs1 = (sh >> 24) & 12;
#define GUST_NOW(i) gustNow(i, gs0)
#define GUST_THEN(i) gustThen(i, gs1)
#define GUST4_NOW(at, part) gustsNow_.Load4((at) + gs0 + (part))
#define GUST4_THEN(at, part) gustsThen_.Load4((at) + gs1 + (part))
#define KINDS types = buf(wTypes),
#endif
    const uint windBase[2] = {ws, ws + 680};

    // ---- What needs a word.
    const Buf mesh = buf(w1.z), props = buf(wProp), KINDS glob = buf(wGlob), patches = buf(wPatch), insts = buf(w1.y), meta = buf(w5.x), rots = buf(wRot), world = buf(w5.y), cam = cbv(wCam), k = cbv(wK);
#ifdef TOUCHED
    Kinds types; types.base = (sh >> 22) & 12;
#endif
    const uint4 head = mesh.L4(0);
    const uint prop = buf(w1.x).L(20);
    const uint flags = glob.L(0);
    const float g128 = asfloat(glob.L(128)); const float4 g132 = asfloat(glob.L4(132));
    const float k160x = asfloat(k.L(160));
    const uint listed = pack != 0 && (cmd & 134217728u) != 0 ? buf(wList).L((cmd << 2) & 536870908u) >> 15 : 0;
    const Texture2D<float4> ground = ResourceDescriptorHeap[tex(wGround)];
    uint2 groundSize; ground.GetDimensions(groundSize.x, groundSize.y);

    // ---- Which piece of which plant.
    uint first = gid, slotAt = gid, subV = 0, subP = 0;
    if (pack != 0) { first = gid << pack; subV = tid / ((head.w & 127) + 1); subP = tid / (bits(head.w, 7, 7) + 1); slotAt = first + subV; }
    const uint pieces = head.x & 131071u, inst = slotAt / pieces, piece = slotAt - inst * pieces;
    const uint2 desc = mesh.L2(12 + (piece << 4));
    const uint metaWord = meta.L(inst << 2);
    const uint patchAt = (props.L(prop * 48 + 8) >> 16) << 6, typeAt = (props.L(prop * 48 + 24) >> 16) * 912;

    const uint idxHead = ((head.x << 4) & 2097136u) | 12u;
    const uint nv = 1 + (desc.x & 127), np = 1 + bits(desc.x, 7, 7), vList = ((desc.x << 2) & 65536u) | (desc.y & 65535u), pList = ((desc.x << 1) & 65536u) | (desc.y >> 16);
    uint allV = nv, allP = np, v_ = tid, p_ = tid, baseV = 0;
    if (pack != 0) { uint many = min(first + (1u << pack), listed) - first; allV = many * nv; allP = many * np; v_ = tid - nv * subV; p_ = tid - np * subP; baseV = nv * subP; }
    const uint outV = WaveReadLaneFirst(allV), outP = WaveReadLaneFirst(allP);
    const bool none = 128 < outP || 128 < outV || outP == 0 || outV == 0;

    // ---- The plant, its kind, the vertex' number, the triangle.
    const uint4 plant = insts.L4((metaWord & 65535u) << 4);
    const float3 size = asfloat(patches.L3(patchAt + 12)), least = asfloat(patches.L3(patchAt)); const float2 scales = asfloat(patches.L2(patchAt + 28));
    const uint4 kind = types.L4(typeAt + 124);
    const uint vAt = (v_ << 1) + ((vList << 1) + (idxHead + (head.y << 2)));
    const uint vWord = mesh.L(vAt & 2147483644u), vtx = (vAt & 2) != 0 ? vWord >> 16 : vWord & 65535u;
    const uint tri = mesh.L(((p_ + pList) << 2) + idxHead);

    SetMeshOutputCounts(none ? 1 : outV, none ? 1 : outP);
    if (tid < (none ? 1 : outP)) {
        uint3 t = uint3(tri & 127, bits(tri, 7, 7), bits(tri, 14, 7)) + baseV;
        tris[tid] = !none && tid < allP && all(t < outV) ? t : uint3(0, 0, 0);
    }
    // (Every lane of a wave stays to its end, also those without a vertex: the rows below are shared among them.)
    if (none || WaveActiveAllTrue(tid >= outV)) return;
    const uint lane = WaveGetLaneIndex(); const bool wide = WaveGetLaneCount() >= 32;

    // ---- The vertex, and how the plant is turned.
    const uint2 posWord = vertices_.Load2(((vbHead.x >> 3) & 60) * vtx + ((vbHead.x >> 7) & 33554428u));
    const uint4 col = vertices_.Load4(((vbHead.y >> 3) & 60) * vtx + ((vbHead.y >> 7) & 33554428u));
    const uint col1 = vertices_.Load(((vbCol1 >> 3) & 60) * vtx + ((vbCol1 >> 7) & 33554428u));
    const uint rotAt = (bits(plant.w, 8, 8) % 72) * 48;
    const float3 r0 = asfloat(rots.L3(rotAt)), r1 = asfloat(rots.L3(rotAt + 16)), r2 = asfloat(rots.L3(rotAt + 32));

    const float px = mad((float)(posWord.x >> 8), vbScale.x, asfloat(vbMin.x)), py = mad((float)((posWord.x & 255) | ((posWord.y << 8) & 16776960u)), vbScale.y, asfloat(vbMin.y)), pz = mad((float)(posWord.y >> 16), vbScale.z, asfloat(vbMin.z));
    const float3 local = vbMin.w == 0 ? float3(pz, py, px) : vbMin.w == 1 ? float3(py, pz, px) : float3(px, py, pz);

    const float tx = mad(0.00784313772, (float)bits(plant.y, 16, 8), -1), ty = mad(0.00784313772, (float)(plant.y >> 24), -1);
    const float3 ip = float3(mad(1.52590219e-05 * (float)(plant.x & 65535u), size.x, least.x), mad(1.52590219e-05 * (float)(plant.x >> 16), size.y, least.y), mad(1.52590219e-05 * (float)(plant.y & 65535u), size.z, least.z));
    const float t2 = mad(tx, tx, ty * ty), up2 = max(9.99999975e-05, mad(-tx, tx, mad(-ty, ty, 1))), rt = rsqrt(t2), up = sqrt(up2), st = sqrt(t2);
    const float ax = mul0(-ty, rt), ay = mul0(tx, rt), less = 1 - up;
    const bool tilts = 1 > up;
    const float sy = st * ay, sx = ax * st;
    const float t00 = tilts ? mad(ax * ax, less, up) : 1, t01 = tilts ? (ax * less) * ay : 0, t11 = tilts ? mad(ay * ay, less, up) : 1, t02 = tilts ? sy : 0, t12 = -(tilts ? sx : -0.0), t20 = -(tilts ? sy : -0.0), t21 = tilts ? sx : 0, t22 = min(1, up);
#define TURNED(r) float3(mad(r.z, t02, mad(r.y, t01, t00 * r.x)), mad(r.z, t12, mad(r.y, t11, t01 * r.x)), mad(r.z, t22, mad(r.y, t21, t20 * r.x)))
    const float3 bx = TURNED(r0), by = TURNED(r1), bz = TURNED(r2);
    const float scale = max(0, mad(0.00392156886 * (float)(plant.z >> 24), scales.y - scales.x, scales.x));
    const float flat = kind.x == 0 ? scale : 1;
    const float lx = flat * local.x, ly = flat * local.y, lz = scale * local.z;
    const float3 foot = mad(ly, by, lx * bx);
    const float3 at = float3(foot.x + ip.x, foot.y + ip.y, mad(lz, bz.z, foot.z) + ip.z);

#ifdef TOUCHED
    // Where it stands, as the mask and what touches it have it: its own place, or one of the mesh's corners' (by the vertex' alpha).
    const float2 k64 = asfloat(k.L2(64)), k192 = asfloat(k.L2(192));
    const bool flutters = asuint(k64.y) != 0, spotted = asuint(k192.x) != 0;
    const float4 colS = asfloat(col);
    const bool packedS = (vbHead.y & 15) == 6;
    const float red = packedS ? unorm8(col.x & 255) : colS.x;
    float3 stands = at;
    [branch] if (spotted) {
        Buffer<float4> spots = ResourceDescriptorHeap[tex(wSpot)];
        const float2 s = flat * spots[min((uint)(int)mad(255, packedS ? unorm8(col.x >> 24) : colS.w, 0.5), 134217727u)].xy;
        stands = float3(mad(s.y, by.x, mad(s.x, bx.x, ip.x)), mad(s.y, by.y, mad(s.x, bx.y, ip.y)), mad(s.y, by.z, mad(s.x, bx.z, lz * bz.z)) + ip.z);
    }
#else
#define stands at
#endif

    // ---- The ground's part under it.
    uint2 maps = 0; float2 mapXY = 0; bool found = false;
    [loop] for (int i = 0; i < min((int)kind.w, 256) && !found; i += TILES) {
        uint4 t[TILES]; uint j;
        [unroll] for (j = 0; j < TILES; j++) t[j] = types.L4(typeAt + 140 + ((i + j) << 4));
        [unroll] for (j = 0; j < TILES; j++) {
            float2 xy = float2(mad(-512, (float)(int)t[j].x, at.x), mad(-512, (float)(int)t[j].y, at.y));
            float u = 0.001953125 * xy.x, v = mad(-0.001953125, xy.y, 1);
            bool here = !found && (int)(i + j) < (int)kind.w && (t[j].z | t[j].w) != 0 && saturate(v) == v && saturate(u) == u;
            maps = here ? t[j].zw : maps; mapXY = here ? xy : mapXY; found = found || here;
        }
    }

    // ---- All samples whose place is known now.
    const SamplerState s64 = SamplerDescriptorHeap[64], s65 = SamplerDescriptorHeap[65], s66 = SamplerDescriptorHeap[66], s67 = SamplerDescriptorHeap[67];
    const float half_ = 1 / (g128 * 0.5), whole = 1 / g128, border = mad(10, whole, -1), rim = 1 / (10 * whole);
    const float2 rel = float2(mul0(stands.x - g132.x, half_), mul0(stands.y - g132.y, half_));
    const float inside = min(saturate(mul0(-(border + abs(rel.x)), rim) + 1), saturate(mul0(-(border + abs(rel.y)), rim) + 1));
    const bool cleared = 0 < inside;
    const uint maskSlot = tex(w5.z);
    const Texture2D<float4> maskTex = ResourceDescriptorHeap[maskSlot];
    const float4 mask = maskTex.SampleLevel(s66, float2(mad(0.5, rel.x, g132.z + 0.5), mad(-0.5, rel.y, 0.5 - g132.w)), 0);
    // (A part without one of the two maps shows the other, without a part the mask: only what is there is looked at.)
    const float2 mapUV = float2(mad(0.00194549561, mapXY.x, 0.001953125), mad(-0.00194549561, mapXY.y, 0.998046875));
    const Texture2D<float4> mapA = ResourceDescriptorHeap[NonUniformResourceIndex(!found ? maskSlot : bindless(maps.x != 0 ? maps.x : maps.y))];
    const Texture2D<float4> mapB = ResourceDescriptorHeap[NonUniformResourceIndex(!found ? maskSlot : bindless(maps.y != 0 ? maps.y : maps.x))];
    const float2 sA = mapA.SampleLevel(s65, mapUV, 0).xy, sB = mapB.SampleLevel(s65, mapUV, 0).xy;

    // The wind of both frames.
    const uint windFlags[2] = {wind_.Load(windBase[0] + 140), wind_.Load(windBase[1] + 140)};
    const float strength[2] = {wf(windBase[0] + 92) * k160x, wf(windBase[1] + 92) * k160x}; float boxK[2], k196[2];
    float3 boxAt[2], midAt[2], overAt[2]; bool other[2], stirred[2]; Asked got[2]; float2 gU[2]; uint f;
    const Texture3D<float4> turbTex = ResourceDescriptorHeap[tex(wTurb)];
    const Texture2D<float4> wideTex = ResourceDescriptorHeap[tex(w181.z)], pushTex = ResourceDescriptorHeap[tex(wPush)], gustTex = ResourceDescriptorHeap[tex(w181.x)];
    const uint boxSlot[2] = {(windFlags[0] & 4) != 0 ? tex(w181.w) : tex(wBoxNow), (windFlags[1] & 4) != 0 ? tex(wAltThen) : tex(wBoxThen)};
    const uint midSlot[2] = {tex(wMidNow), tex(wMidThen)}, overSlot[2] = {tex(wOverNow), tex(wOverThen)};
    [unroll] for (f = 0; f < 2; f++) {
        other[f] = (windFlags[f] & 4) != 0; stirred[f] = !other[f] && (windFlags[f] & 2) != 0 && 0 < strength[f];
        // (The place is chosen and one box loaded: the same bits as loading two and choosing between them.)
        const Box here_ = boxOf(windBase[f] + (other[f] ? 488u : 296u)), finer = boxOf(windBase[f] + 584), middle = boxOf(windBase[f] + 392); const float kk = here_.k; boxK[f] = kk;
        const float4 a184 = wf4(windBase[f] + 184); const float3 b200 = wf3(windBase[f] + 200); const float2 o236 = wf2(windBase[f] + 236), s260 = wf2(windBase[f] + 260); k196[f] = a184.w;
        boxAt[f] = here_.s * (at - here_.o);
        Texture3D<float4> box = ResourceDescriptorHeap[boxSlot[f]], over = ResourceDescriptorHeap[other[f] || stirred[f] ? overSlot[f] : boxSlot[f]], mid = ResourceDescriptorHeap[midSlot[f]];
        got[f].box = box.SampleLevel(s64, kk * boxAt[f], 0);
        got[f].turb = turbTex.SampleLevel(s64, kk * boxAt[f], 0).x;
        got[f].over = over.SampleLevel(s64, finer.k * (finer.s * (at - finer.o)), 0).xyz;
        midAt[f] = middle.k * (at - middle.o);
        got[f].mid = mid.SampleLevel(s64, middle.s * midAt[f], 0).xyz;
        got[f].wide = wideTex.SampleLevel(s66, b200.z * (at.xy - b200.xy), 0).xyz;
        got[f].push = pushTex.SampleLevel(s66, a184.z * (at.xy - a184.xy), 0).xyz;
        gU[f] = float2(s260.x * (at.x - o236.x), mad(-(at.y - o236.y), s260.y, 1));
        got[f].ground = ground.GatherRed(nearest, gU[f]);
    }

    // The sway: where in its noise the plant is, and the great waves.
    const float4 k128 = asfloat(k.L4(128)), k144 = asfloat(k.L4(144)); const float3 g220h = asfloat(glob.L3(220));
    const float2 time = asfloat(buf(wTime).L2(1544)) * 0.159154937;
    const float3 colF = asfloat(col.yzw);
    const bool packed = (vbHead.y & 15) == 6;
    const float cg = packed ? unorm8(bits(col.x, 8, 8)) : colF.x, cb = packed ? unorm8(bits(col.x, 16, 8)) : colF.y, ca = packed ? unorm8(col.x >> 24) : colF.z;
    const bool byAlpha = (flags & 2) != 0;
    const float seed = byAlpha ? ca : cg, soft = byAlpha ? unorm8(bits(col1, 16, 8)) : cb;
    const uint4 h1 = scrambled(uint4(asuint(bz.x + ip.x), asuint(bz.y + ip.y), asuint(bz.z + ip.z), asuint(seed))), h2 = scrambled(h1);
    const float2 way = float2(mad(1.1920929e-07, (float)h2.x, -1), mad(1.1920929e-07, (float)h2.y, -1)), dir = mul0(way, rsqrt(mad(way.x, way.x, way.y * way.y))), from = 5.96046448e-08 * (float2)h1.xy;
    const float f0 = 0.00999999978 * k128.z, f1 = 0.00999999978 * k128.w, stiff = 1 - soft;
    const Texture2D<float4> noise = ResourceDescriptorHeap[tex(wNoise)], wave = ResourceDescriptorHeap[tex(wWave)];
    float na[2], nb[2]; float3 wv[2];
    [unroll] for (f = 0; f < 2; f++) {
        float a = mad(k144.z, f0 * stiff, f0 * time[f]), b = mad(k144.z, f1 * stiff, f1 * time[f]), g = g220h.z * time[f]; const float2 b160 = wf2(windBase[f] + 160);
        na[f] = noise.SampleLevel(s67, mad(a, dir, from), 0).z;
        nb[f] = noise.SampleLevel(s67, mad(b, dir, from), 0).z;
        wv[f] = wave.SampleLevel(s66, float2(mad(g220h.y, ip.x, -(b160.x * g)), mad(g220h.y, ip.y, -(b160.y * g))), 0).xyz;
    }
#ifdef TOUCHED
    // The flutter: the same, by another hash and another noise.
    const float4 k80 = asfloat(k.L4(80)); const float k120 = asfloat(k.L(120));
    float3 fa[2] = {(float3)0, (float3)0}, fb[2] = {(float3)0, (float3)0};
    [branch] if (flutters) {
        const uint4 i1 = scrambled(uint4(asuint(ip.x), asuint(ip.y), asuint(ip.z), asuint(seed))), i2 = scrambled(i1);
        const float2 way2 = float2(mad(1.1920929e-07, (float)i2.x, -1), mad(1.1920929e-07, (float)i2.y, -1)), dir2 = mul0(way2, rsqrt(mad(way2.x, way2.x, way2.y * way2.y))), from2 = 5.96046448e-08 * (float2)i1.xy;
        const float e0 = 0.00999999978 * k80.z, e1 = 0.00999999978 * k80.w;
        [unroll] for (f = 0; f < 2; f++) {
            fa[f] = noise.SampleLevel(s67, mad(mad(k120, e0 * red, e0 * time[f]), dir2, from2), 0).xyz;
            fb[f] = noise.SampleLevel(s67, mad(mad(k120, e1 * red, e1 * time[f]), dir2, from2), 0).xyz;
        }
    }
#endif

    // ---- What they say. The box round the player, the finer one in it, the middle one.
    float3 wind[2], windAt[2]; float cover[2], over_[2]; float2 off[2]; float3 much[2];
    [unroll] for (f = 0; f < 2; f++) {
        const float kk = boxK[f], k372 = wf(windBase[f] + 372), k96w = wf(windBase[f] + 96); const float2 k288 = wf2(windBase[f] + 288), height176 = wf2(windBase[f] + 176); const float4 base160 = wf4(windBase[f] + 160); const float3 midS = wf3(windBase[f] + 428);
        float3 d = mad(boxAt[f], kk, -0.5); bool in_ = within(d);
        float3 g = got[f].box.xyz;
        float ex = 1 / min(max(mad(-sqrt(len2(g)), 1 / k372, 2 - k96w), 0.00100000005), 1), lg = log2(1 - got[f].turb);
        float ov = other[f] ? saturate(got[f].box.w * strength[f]) : stirred[f] ? saturate((1 - exp2(lg == 0 || ex == 0 ? 0 : lg * ex)) * strength[f]) : 0;
        float cv = saturate((other[f] ? -10.0 : -5.0) * (-0.5 + edge(d)));
        g = in_ ? g : 0; ov = in_ ? ov : 0; cv = in_ ? cv : 0;
        g = 0 < ov ? mad(mad(got[f].over, k288.y, -g), ov, g) : g; cv = 0 < ov ? 1 : cv;
        float high = mad(height176.y - height176.x, saturate(base160.w * at.z), height176.x);
        float3 b = base160.xyz, m = mad(midAt[f], midS, -0.5), e = mad(-high, b, got[f].mid);
        bool im = 1 > cv && within(m);
        wind[f] = im ? mad(mad(-e, k288.x, mad(-high, b, g)), cv, mad(k288.x, e, b * high)) : g;
        cover[f] = im ? saturate(-10 * (-0.5 + edge(m))) : cv; over_[f] = ov;
        windAt[f] = b * high;
        float3 q = got[f].push; float l = len2(q);
        off[f] = float2(k196[f] * mad(q.x, 2, -1), k196[f] * mad(q.y, 2, -1));
        much[f] = 0.00100000005 < l ? mul0(q, rsqrt(l)) : 0;
    }

    // ---- The gusts, and the wind's volumes over the ground.
    const float3 amp0 = wf3(windBase[0] + 212) * got[0].wide, amp1 = wf3(windBase[1] + 212) * got[1].wide;
    float3 top[2] = {(float3)0, (float3)0}, blow[2] = {(float3)0, (float3)0}, add[2] = {(float3)0, (float3)0}, nor[2]; float gz[2];
    [unroll] for (f = 0; f < 2; f++) {
        float4 g = got[f].ground; const float3 t = wf3(windBase[f] + 268); const float s256x = wf(windBase[f] + 256), o236z = wf(windBase[f] + 244);
        float fx = frac(mad((float)groundSize.x, gU[f].x, -0.5)), fy = frac(mad((float)groundSize.y, gU[f].y, -0.5));
        fx = fx >= 1 ? 0.99999994 : fx; fy = fy >= 1 ? 0.99999994 : fy;
        float dx = g.x - g.w, dz = g.z - g.w, y2 = t.y + t.y, row = mad(dz, fx, g.w), nz = y2 * (t.x + t.x);
        float nx = (t.x * -2) * mad(t.z * ((g.y - g.z) - dx), fx, t.z * dx);
        float ny = y2 * mad(mad(t.z, g.y, mad(-t.z, dz, -(t.z * g.x))), fy, t.z * dz);
        gz[f] = mad(s256x, mad(mad(g.y - g.x, fx, g.x) - row, fy, row), o236z);
        float r = rsqrt(max(mad(nz, nz, mad(ny, ny, nx * nx)), TINY));
        nor[f] = float3(mul0(ny, r), mul0(nx, r), mul0(-nz, r));
    }
    const uint2 gustsAll = uint2(wind_.Load(windBase[0] + 284), wind_.Load(windBase[1] + 284)), volumesAll = uint2(wind_.Load(windBase[0]), wind_.Load(windBase[1]));
    const uint2 gustsOf = uint2(over_[0] == 0 ? min(gustsAll.x, 256) : 0, over_[1] == 0 ? min(gustsAll.y, 256) : 0);
    const uint2 volumesOf = uint2(over_[0] == 0 && 1 > cover[0] ? min(volumesAll.x, 256) : 0, over_[1] == 0 && 1 > cover[1] ? min(volumesAll.y, 256) : 0);
    const uint turnsG = max(gustsOf.x, gustsOf.y), turnsV = max(volumesOf.x, volumesOf.y);
    [loop] for (uint b = 0; b < WaveActiveMax(turnsV); b++) {
        float3 t[2]; uint j;
        const uint row = lane % 9, whose = min(lane / 9, 1);
        float4 r = 0; if (wide) r = asfloat(volumes_.Load4(((b + whose * volumesAll.y) * 9 + row) * 16 + vs));
        [unroll] for (j = 0; j < 2; j++) {
            // (Where to look: three of its nine rows.)
            Volume v; if (wide) v = volumeOf(ROW(r, j * 9), ROW(r, j * 9 + 1), 0, 0, 0, 0, 0, 0, ROW(r, j * 9 + 8)); else v = volume(b + j * volumesAll.y, vs);
            float3 w = volumeAt(v, at);
            Texture2D<float4> vt = ResourceDescriptorHeap[b < volumesAll[j] ? bindless(asuint(v.m.w)) : tex(wGround)];
            t[j] = vt.SampleLevel(s64, w.xy, w.z).xyz;
        }
        [unroll] for (j = 0; j < 2; j++) {
            const uint of = j;
            Volume v; if (wide) v = volumeOf(0, 0, ROW(r, j * 9 + 2), ROW(r, j * 9 + 3), ROW(r, j * 9 + 4), ROW(r, j * 9 + 5), ROW(r, j * 9 + 6), ROW(r, j * 9 + 7), ROW(r, j * 9 + 8)); else v = volume(b + j * volumesAll.y, vs);
            add[of] = b < volumesOf[of] ? volumeAdds(v, t[j], at.z, gz[of], add[of]) : add[of];
        }
    }
    float3 low_[2];
    [unroll] for (f = 0; f < 2; f++) {
        float3 a = add[f] + windAt[f], N = nor[f];
        float along = -mad(N.z, a.z, mad(N.x, a.x, N.y * a.y));
        float3 d = mad(N, along, a);
        float l = len2(d), r = rsqrt(max(l, TINY)), sp = sqrt(len2(a));
        const float3 k224 = wf3(windBase[f] + 224);
        float how = k224.z * saturate((k224.x + (gz[f] - at.z)) * k224.y);
        low_[f] = mad(how, (0.00100000005 < l ? mul0(d, r) * sp : 0) - a, a);
    }
    [loop] for (uint a_ = 0; a_ < WaveActiveMax(turnsG); a_ += GUSTS) {
        float3 e[2 * GUSTS]; uint j;
        const uint part = min(lane & 3, 3) << 4, one = min(lane >> 2, GUSTS - 1);
        float4 now_ = 0, then_ = 0; if (wide) { now_ = asfloat(GUST4_NOW((a_ + one) * 60, min(part, 44))); then_ = asfloat(GUST4_THEN((a_ + one) * 60, min(part, 44))); }
#define GUST_ROW(j, n) ROW((j) < GUSTS ? now_ : then_, 4 * ((j) % GUSTS) + (n))
        [unroll] for (j = 0; j < 2 * GUSTS; j++) {
            Gust g; if (wide) g = gustOf(GUST_ROW(j, 0), GUST_ROW(j, 1), GUST_ROW(j, 2), GUST_ROW(j, 3)); else if (j < GUSTS) g = GUST_NOW(a_ + j); else g = GUST_THEN(a_ + j - GUSTS);
            e[j] = gustTex.SampleLevel(s66, gustAt(g, at, off[j / GUSTS]), 0).xyz;
        }
        [unroll] for (j = 0; j < 2 * GUSTS; j++) {
            const uint of = j / GUSTS; const bool is = a_ + j % GUSTS < gustsOf[of];
            Gust g; if (wide) g = gustOf(0, GUST_ROW(j, 1), GUST_ROW(j, 2), GUST_ROW(j, 3)); else if (j < GUSTS) g = GUST_NOW(a_ + j); else g = GUST_THEN(a_ + j - GUSTS);
            float3 way3 = float3(g.b.zw, g.d.x);
            float3 m = ((g.e.y * (of == 0 ? amp0 : amp1)) * e[j]) * much[of];
            top[of] = is ? max(top[of], m) : top[of];
            blow[of] = is ? select(abs(way3) > abs(blow[of]), way3, blow[of]) : blow[of];
        }
    }

    // ---- The wind there, and how strong.
    float3 vel[2]; float l2[2], len[2];
    [unroll] for (f = 0; f < 2; f++) {
        float3 w = mad((top[f].y + top[f].x) + top[f].z, blow[f], wind[f]);
        const float3 t = low_[f];
        w = 1 > cover[f] ? mad(w - t, cover[f], t) : w;
        vel[f] = wf(windBase[f] + 280) * (over_[f] == 0 ? w : wind[f]);
        l2[f] = len2(vel[f]); len[f] = sqrt(l2[f]);
        vel[f] = mul0(vel[f], 0.00100000005 < l2[f] ? rsqrt(l2[f]) : 0);
    }

    // ---- How far it bends.
    const float span = k128.y - k128.x;
    const Texture1D<float4> curve = ResourceDescriptorHeap[tex(w5.w)];
    // (What only the end needs is asked for here, beside a sample that is waited for anyway: nothing of it is held through the loops.)
    const float2 jitter = asfloat(buf(w1.w).L2(68));
    const float3 m0 = asfloat(world.L3(0)), m1 = asfloat(world.L3(16)), m2 = asfloat(world.L3(32)), m3 = asfloat(world.L3(48));
    const float3 v0 = asfloat(cam.L3(0)), v1 = asfloat(cam.L3(16)), v2 = asfloat(cam.L3(32)), v3 = asfloat(cam.L3(48));
    const uint windOn = k.L(124); const float4 k160 = asfloat(k.L4(160));
    const float2 g164 = asfloat(glob.L2(164)); const float4 g204 = asfloat(glob.L4(204)), g220 = asfloat(glob.L4(220)); const float3 g236 = asfloat(glob.L3(236));
    const uint2 uvWord = vertices_.Load2(((vbHead.w >> 3) & 60) * vtx + ((vbHead.w >> 7) & 33554428u));
    const uint nrm = vertices_.Load(((vbHead.z >> 3) & 60) * vtx + ((vbHead.z >> 7) & 33554428u));
    const float2 cu = float2(curve.SampleLevel(s65, saturate(mul0(len[0] - k128.x, 1 / span)), 0).x, curve.SampleLevel(s65, saturate(mul0(len[1] - k128.x, 1 / span)), 0).x);
#ifdef TOUCHED
    float3 flutter[2];
    {
        const float r = 1 / (k80.y - k80.x);
        const float4 k96 = asfloat(k.L4(96)); const float2 k112 = asfloat(k.L2(112));
        float2 cy = 0;
        [branch] if (flutters) cy = float2(curve.SampleLevel(s65, saturate(mul0(len[0] - k80.x, r)), 0).y, curve.SampleLevel(s65, saturate(mul0(len[1] - k80.x, r)), 0).y);
        const float s = 0.00999999978 * red;
        [unroll] for (f = 0; f < 2; f++) {
            const float3 lo = float3(k96.z, k112.x, k96.x), hi = float3(k96.w, k112.y, k96.y);
            const float3 m = (s * mad(cy[f], hi - lo, lo)) * mad(cy[f], (fb[f] - fa[f]) * 2, mad(fa[f], 2, -1));
            flutter[f] = flutters ? mad(m.z, bz, mad(m.x, bx, m.y * by)) : 0;
        }
    }
#endif
    float bend[2]; float3 lean[2];
    [unroll] for (f = 0; f < 2; f++) {
        float a = k144.x * na[f];
        float b = mul0(((k144.w + 1) * soft) * mad(cu[f], mad(nb[f], k144.y, -a), a), 1 / (k144.w + soft));
        float ang = mad(time[f], 0.159154937, -trunc(0.159154937 * time[f])); ang = (ang - round(ang)) * 6.28318548;
        float start = mad(g220.x, span, k128.x), lo = asfloat(kind.y), hi = asfloat(kind.z);
        float3 s = wv[f]; const float3 bw = wf3(windBase[f] + 160);
        float w = mad(mad(mad(sin(ang), 0.5, 0.5), s.z - s.y, s.y - s.x), mad(cos(ang), 0.5, 0.5), s.x);
        float pw = mad(g236.x, w, 1), am = w * saturate(mul0(len[f] - start, 1 / (k128.y - start)));
        float big = mul0(am, exp2(mul0(pw, log2(saturate(mul0(local.z - lo, 1 / (hi - lo)))))));
        float3 d = mad(g236.y, vel[f] - bw, bw);
        const bool waves = (flags & 4) == 0;
        lean[f] = windOn != 0 && waves ? mul0(d, rsqrt(max(len2(d), TINY))) : vel[f];
        bend[f] = windOn == 0 ? 0 : waves ? mad(g236.z, mad(-big, g220.w, b), g220.w * big) : b;
    }

    // ---- The ground's direction.
    float3 nA = float3(mad(sA.x, 2, -1), mad(sA.y, 2, -1), 0), nB = float3(mad(sB.x, 2, -1), mad(sB.y, 2, -1), 0);
    nA.z = sqrt(max(9.99999975e-05, mad(-nA.x, nA.x, mad(-nA.y, nA.y, 1)))); nB.z = sqrt(max(9.99999975e-05, mad(-nB.x, nB.x, mad(-nB.y, nB.y, 1))));
    const float3 wo = mad(m2, at.z, mad(m1, at.y, mad(m0, at.x, m3)));
    const float3 ve = mad(v0, wo.x, mad(v1, wo.y, mad(v2, wo.z, v3)));
    const float far = sqrt(mad(ve.z, ve.z, mad(ve.x, ve.x, ve.y * ve.y)));
    const float mixed = saturate(mul0(far - g164.x, 1 / g164.y));
    float3 gn = float3(nA.x, -nA.y, nA.z);
    if (maps.x == 0) gn = nB; else if (maps.y != 0 && !(g164.y <= 0)) gn = float3(mad(mixed, nB.x - nA.x, nA.x), mad(mixed, nB.y + nA.y, -nA.y), mad(mixed, nB.z - nA.z, nA.z));
    if (!found) gn = float3(0, 0, 1);

    // ---- All of it together.
    float3 uv3 = float3(mad(k160.z, gn.x, bz.x), mad(k160.z, gn.y, bz.y), bz.z);
    uv3 = uv3 * rsqrt(max(len2yx(uv3.yxz), TINY));
    const float3 s1 = float3(mad(uv3.y, bx.z, -(uv3.z * bx.y)), mad(uv3.z, bx.x, -(uv3.x * bx.z)), mad(uv3.x, bx.y, -(uv3.y * bx.x)));
    const float3 s0 = float3(mad(s1.y, uv3.z, -(s1.z * uv3.y)), mad(s1.z, uv3.x, -(s1.x * uv3.z)), mad(s1.x, uv3.y, -(s1.y * uv3.x)));

    float3 N, T;
    if ((int)nrm < 0) {
        float2 e = float2(mad(0.00195503421, (float)(nrm & 1023), -1), mad(0.00195503421, (float)bits(nrm, 10, 10), -1));
        float ang = mad((float)bits(nrm, 20, 10), 0.00614192151, -3.14159274), z = (1 - abs(e.x)) - abs(e.y);
        float2 xy = folded(e, z); float r = rsqrt(mad(z, z, mad(xy.x, xy.x, xy.y * xy.y)));
        N = mul0(float3(xy, z), r);
        float s = 0 <= N.z ? 1 : -1, a = mad(ang, 0.159154937, -trunc(0.159154937 * ang)); a = (a - round(a)) * 6.28318548;
        float sn = sin(a), cs = cos(a), q = 1 / mad(r, z, s), sx1 = s * N.x, yq = mul0(N.y, q), xyq = yq * N.x;
        T = float3(mad(mad(mul0(N.x, q), sx1, -1), cs, -(xyq * sn)), mad(s * xyq, cs, -(mad(yq, N.y, -s) * sn)), mad(sx1, cs, -(N.y * sn)));
    } else {
        float2 e = float2(mad(0.00784313772, (float)(nrm & 255), -1), mad(0.00784313772, (float)bits(nrm, 8, 8), -1)), g = float2(mad(0.0157480314, (float)bits(nrm, 16, 7), -1), mad(0.0157480314, (float)bits(nrm, 23, 7), -1));
        float z = (1 - abs(e.x)) - abs(e.y), y = (1 - abs(g.x)) - abs(g.y);
        float2 a = folded(e, z), b = folded(g, y);
        N = rsqrt(max(mad(z, z, mad(a.x, a.x, a.y * a.y)), TINY)) * float3(a, z); T = rsqrt(max(mad(y, y, mad(b.x, b.x, b.y * b.y)), TINY)) * float3(b, y);
    }
    float3 on = mad(N.z, uv3, mad(N.y, s1, s0 * N.x)), ot = mad(T.z, uv3, mad(T.y, s1, s0 * T.x));
    on = rsqrt(max(len2yx(on.yxz), TINY)) * on; ot = rsqrt(max(len2yx(ot.yxz), TINY)) * ot; ot = rsqrt(max(len2yx(ot.yxz), TINY)) * ot;

#ifndef TOUCHED
    float3 now = mad(bend[0], lean[0], bz), then = mad(bend[1], lean[1], bz);
    now = mul0(now, rsqrt(len2(now))); then = rsqrt(max(len2(then), TINY)) * then;
    now = mad(lz, now, foot) + ip; then = mad(lz, then, foot) + ip;
    const bool gone = cleared && !((mask.w != 0 || abs(1 - mask.z) > 0 || abs(1 - mask.y) > 0 || abs(1 - mask.x) > 0) && (abs(mask.w) > 0 || abs(mask.y) > 0 || abs(mask.x) > 0));
    now.z = gone ? -5001 : now.z;

#else
    // ---- What the mask says: gone, or pressed flat, and which way.
    const float soft2 = unorm8(bits(col1, 16, 8));
    float2 aim = 1; float press = 0; bool gone = false, level = false;
    if (cleared) {
        const bool any_ = abs(mask.w) > 0 || abs(mask.y) > 0 || abs(mask.x) > 0;
        const uint M = 16777215u; const uint3 s = (asuint(ip) & M) * 12616645u + 1013904223u;
        uint x = (s.y & M) * (s.z & M) + s.x, y = (x & M) * (s.z & M) + s.y, z = (x & M) * (y & M) + s.z; x ^= x >> 12; y ^= y >> 12; z ^= z >> 12;
        x = (y * (z & M) + x) & M; y = (x * (z & M) + y) & M;
        const float2 w = float2(mad(1.1920929e-07, (float)x, -1), mad(1.1920929e-07, (float)y, -1));
        press = saturate(asfloat(kind.z) * scale >= mask.w ? 8 * mask.z : 0) * inside;
        aim = abs(press) > 0 ? mad(any_ ? mask.xy : mul0(w, rsqrt(mad(w.x, w.x, w.y * w.y))), 2, -1) : 1;
        level = !any_ && mask.z == 1;
        gone = !(mask.w != 0 || abs(1 - mask.z) > 0 || abs(1 - mask.y) > 0 || abs(1 - mask.x) > 0);
    }

    // ---- Bent and fluttering.
    const float hard = 0.850000024 >= press ? 1 : 0, high = mad(asfloat(kind.z), scale, -0.100000001);
    const float3 bent = mad(bend[0] * hard, lean[0], bz);
    float3 now = mul0(bent, rsqrt(len2(bent))), then = mad(bend[1] * hard, lean[1], bz); then = rsqrt(max(len2(then), TINY)) * then;
    now = (flutter[0] + ip) + mad(lz, now, foot); then = (flutter[1] + ip) + mad(lz, then, foot);

    // ---- What walks through it.
    Stand h; h.base = stands; h.axis = float3(tx, ty, up); h.ip = ip; h.lz = lz; h.soft = soft2; h.spotted = spotted;
    const float tall = saturate(2.85714269 * mad(asfloat(kind.z), scale, -0.25));
    h.thin = 0.100000001 * (1 - tall); h.tall = mad(tall, 0.5, 1); h.wet = max(0.200000003, min(1, 1 - k192.y)); h.low = saturate(high * -4.99999952 + 1); h.turn = asfloat(glob.L(148)); h.all_ = asuint(asfloat(k.L(252))) << 1 != 0;
    const float3 lies = mad(lz, bz, foot); const float over = -along(lies, h.axis);
    h.flatAt = float3(mad(over, tx, lies.x + ip.x), mad(over, ty, lies.y + ip.y), mad(over, up, at.z));
    const float ground0 = mad(h.low, -0.00999999978, 0.0299999993);
    const int4 lists = int4(types.L(typeAt + 20), types.L(typeAt + 60), types.L(typeAt), types.L(typeAt + 40));
    const bool gives = 1 > h.low;
    if (WaveActiveAnyTrue(any(lists > 0))) {
        const uint4 many = gives ? (uint4)clamp(lists, 0, 256) : 0;
        Near near_[2]; [unroll] for (f = 0; f < 2; f++) { near_[f].far = 0.150000006; near_[f].much = 0; near_[f].dir = 1; near_[f].away = false; }
        const uint word = (lane & 3) << 4, which = (lane >> 2) & 3;
        [unroll] for (uint list = 0; list < 2; list++) {
            const uint mine = list == 0 ? 24 : 4; const uint2 n = list == 0 ? many.xy : many.zw;
            [loop] for (uint i_ = 0; i_ < WaveActiveMax(max(n.x, n.y)); i_ += 4) {
                uint j;
                const uint2 at4 = uint2(types.L(typeAt + mine + i_), types.L(typeAt + mine + 40 + i_));
                uint4 r0_ = 0, r1_ = 0;
                if (wide) { const uint2 o = ((at4 >> (which << 3)) & 255) * 60 + min(word, 44) + uint2(ts0, ts1); r0_ = touchNow_.Load4(o.x); r1_ = touchThen_.Load4(o.y); }
                [unroll] for (j = 0; j < 8; j++) {
                    // (One at a time: eight of them are 112 numbers, and each is done with before the next.)
                    Touch one_;
                    if (wide) { const uint4 r_ = j < 4 ? r0_ : r1_; const uint q = 4 * (j & 3); one_ = touchOf(ROW(r_, q), ROW(r_, q + 1), ROW(r_, q + 2), ROW(r_, q + 3)); }
                    else { const uint o = ((at4[j >> 2] >> ((j & 3) << 3)) & 255) * 60 + (j < 4 ? ts0 : ts1); one_ = touchOf((j < 4 ? touchNow_.Load4(o) : touchThen_.Load4(o)), (j < 4 ? touchNow_.Load4(o + 16) : touchThen_.Load4(o + 16)), (j < 4 ? touchNow_.Load4(o + 32) : touchThen_.Load4(o + 32)), (j < 4 ? touchNow_.Load4(o + 44) : touchThen_.Load4(o + 44))); }
                    const uint of = j >> 2; const bool is = i_ + (j & 3) < n[of];
                    if (list == 0) { Near s = near_[of]; strongest(s, one_, h); near_[of].far = is ? s.far : near_[of].far; near_[of].much = is ? s.much : near_[of].much; near_[of].dir = is ? s.dir : near_[of].dir; near_[of].away = is ? s.away : near_[of].away; }
                    else { if (of == 0) now = is ? pushed(now, one_, h) : now; else then = is ? pushed(then, one_, h) : then; }
                }
            }
        }
        // Down it goes, away from the nearest of them, or any way.
        const float g = unorm8(bits(col1, 8, 8));
        float2 a = float2(mad(1298.9801, g, -7823.30029 * g), mad(78.2330017, g, -(12.9898005 * g))); a = mad(a, 0.159154937, -trunc(0.159154937 * a));
        float2 any2 = frac(43758.5469 * sin((a - round(a)) * 6.28318548)); any2 = spotted ? 0.5 - select(any2 >= 1, 0.99999994, any2) : N.xy;
        const float firm = 0.99000001 * saturate(4.99999952 * high);
        [unroll] for (f = 0; f < 2; f++) {
            const float much_ = firm * near_[f].much; const float3 p = f == 0 ? now : then;
            const float3 q = laid(p, near_[f].away && !spotted ? -near_[f].dir : any2, much_, ground0, (-1 + p.z) + saturate(6.66666651 * near_[f].far), h);
            const float3 to = gives && 0 < much_ ? q : p;
            if (f == 0) now = to; else then = to;
        }
    }
    const float flatten = (k64.x * press) * saturate(2.0999999 * soft2);
    if (!gone && flatten != 0) { now = laid(now, aim, flatten, level ? 0 : ground0, now.z, h); then = laid(then, aim, flatten, level ? 0 : ground0, then.z, h); }
    now.z = gone ? -5001 : now.z;
#endif

    // (44 numbers nothing before here reads.)
    const float3 n0 = asfloat(world.L3(64)), n1 = asfloat(world.L3(80)), n2 = asfloat(world.L3(96)), n3 = asfloat(world.L3(112));
    const float4 p0 = asfloat(cam.L4(352)), p1 = asfloat(cam.L4(368)), p2 = asfloat(cam.L4(384)), p3 = asfloat(cam.L4(400)), q0 = asfloat(cam.L4(416)), q1 = asfloat(cam.L4(432)), q2 = asfloat(cam.L4(448)), q3 = asfloat(cam.L4(464));
    const float3 c0 = mad(m2, now.z, mad(m1, now.y, mad(m0, now.x, m3))), c1 = mad(n2, then.z, mad(n1, then.y, mad(n0, then.x, n3)));
    const float4 clipNow = p3 + mad(p2, c0.z, mad(p1, c0.y, p0 * c0.x)), clipThen = mad(q2, c1.z, mad(q1, c1.y, q0 * c1.x)) + q3;

    float3 tilt = float3((k160.z * gn.x) + tx, (k160.z * gn.y) + ty, up);
    tilt = mul0(tilt, rsqrt(mad(tilt.x, tilt.x, mad(tilt.y, tilt.y, up2))));
    const float il = 1 / ((abs(tilt.y) + abs(tilt.x)) + abs(tilt.z)), fo = saturate(mul0(tilt.z, -il));
    const float ox = mad(mad(tilt.x, il, 0 <= mul0(tilt.x, il) ? fo : -fo), 0.5, 0.5), oy = mad(mad(tilt.y, il, 0 <= mul0(tilt.y, il) ? fo : -fo), 0.5, 0.5);
    const float tr = 0.00392156886 * (float)(plant.z & 255), tg = 0.00392156886 * (float)bits(plant.z, 8, 8), tb = 0.00392156886 * (float)bits(plant.z, 16, 8), tw = unorm8(col1 & 255);
    float2 uv = asfloat(uvWord);
    if ((vbHead.w & 15) != 2) uv = float2(vbScale.w * snorm16((int)(uvWord.x << 16) >> 16), vbScale.w * snorm16((int)uvWord.x >> 16));

#ifdef TOUCHED
    float shines = 1;
    if ((flags & 8) != 0) {
        const float angle = 90 - g204.z; float a = mad(0.00277777761, angle, -trunc(0.00277777761 * angle)); a = (a - round(a)) * 6.28318548;
        const float3 w = rsqrt(max(len2(flutter[0]), TINY)) * flutter[0];
        shines = saturate(abs(mad(w.z, bent.z, mad(w.x, bent.x, w.y * bent.y))) * (1 / max(0.00100000005, abs(cos(a)))));
    }
#define SHINES shines
#else
#define SHINES ((flags & 8) != 0 ? 0 : 1)
#endif

    Out o;
    o.clip = -5000 > now.z ? -1 : 0;
    o.pos = clipNow;
    o.t0 = uint4((f32tof16(mad(mad(tg, tg, -1), tw, 1)) << 16) | f32tof16(mad(mad(tr, tr, -1), tw, 1)), (f32tof16(0.00392156886 * (float)bits(metaWord, 16, 8)) << 16) | f32tof16(mad(mad(tb, tb, -1), tw, 1)), (f32tof16(oy) << 16) | f32tof16(ox), f32tof16((nrm & 1073741824u) != 0 ? -1.0 : 1.0) << 16);
    o.t1 = halves(float4(on, ((k160.w * g204.w) * saturate(mul0(len[0] - g204.x, 1 / (g204.y - g204.x)))) * SHINES));
    o.t2 = halves(float4(ot, k160.y * (-0.5 + gn.z)));
    o.t4 = float2(jitter.x * (clipThen.x * 0.5), jitter.y * (-0.5 * clipThen.y));
    o.t5 = uv;
    o.t6 = now;
    o.t7 = clipThen.w;
    if (tid >= allV) o = (Out)0;
    if (tid < outV) verts[tid] = o;
}
