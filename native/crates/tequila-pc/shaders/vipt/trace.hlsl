// Diffuse path tracing over the title's live acceleration structure, with its
// own material records, textures, tint palettes, lights, sun and sky.
#include "shared.hlsli"

#define RS "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), RootConstants(num32BitConstants=16,b0), " \
    "UAV(u0), UAV(u1), UAV(u2), UAV(u3), SRV(t0), SRV(t1), SRV(t2), UAV(u4), " \
    "StaticSampler(s0,filter=FILTER_MIN_MAG_MIP_LINEAR,addressU=TEXTURE_ADDRESS_WRAP,addressV=TEXTURE_ADDRESS_WRAP,addressW=TEXTURE_ADDRESS_WRAP)"

cbuffer Settings : register(b0)
{
    uint bounces, samples;
    float plantsReach; // how far a pixel looks for plants in the picture
    uint shades;       // the title's own shade: 10 bits each of 1/100; per-pixel scramble in the sun passes
    float strength, split;
    uint mode, second; // 8 bits of what is ours, 8 of the merge, 5 of what is cut
    float farFade, clampMax;
    float lampGap, hedge;
    float reach, sunReach;
    uint tune, picks;
};
// "second": whether there is a second scene (bit 0), and from bit 8 on what is put right here (FIX_ROUND and on).
// Runtime switches in the unused low byte of root word 7 (record.rs).
#define CRISP_CARDS ((second & 2u) != 0u)
#define SORT_WAYS ((second & 4u) != 0u)
#define RR_SUN ((second & 8u) != 0u)
#define SUN_HALF ((second & 32u) != 0u)
#define SUN_SKIPPED 0x10000u
#define SECOND ((second & 1u) != 0u)
#define FIX(bit) (((second >> 8) & (bit)) != 0u)
// "tune": for how many frames a way and a lamp are kept (2 to this, 0 none),
// how many pixels around share theirs, then switches.
#define KEEP_PATHS (tune & 7u)
#define SHARED ((tune >> 6) & 7u)
#define GLOSS_BACK (tune & 8u) // mirrors get back what the bound on rare bright finds takes away
#define KNOW_ROOMS (tune & 16u) // SHADE leaves out rooms with a window
#define USE_CACHE (tune & 0x200u)
#define REFERENCE (tune & 0x400u)
#define USE_PICTURE (tune & 0x800u)
#define HALF_OF_THEM (tune & 0x1000u)
#define USE_GRID (tune & 0x2000u)
#define USE_HINTS (tune & 0x4000u)
#define EARLY (tune & 0x8000u) // before the gather has counted the frame: glass.hlsl
#define OUTDOOR (float(tune >> 24) * 0.01)              // how much of the light that bounces outdoors counts, 1 as it is
#define LAMP_LEAST (float((tune >> 16) & 255u) * 0.002) // the least radius of a lamp's shadow edge
#define BUDGET (((picks >> 8) & 4095u) * 64u)           // how many cells are lit anew each frame
#define SHADE (float((picks >> 20) & 255u) * 0.01)      // how much light the shade outdoors gets, 1 as it is
#define SHARP (float(mode >> 26) * 0.02)                // how much narrower than they are mirrors spread, 0 as they are
RWByteAddressBuffer world : register(u0);
RWByteAddressBuffer instances : register(u1);
RWByteAddressBuffer triangles : register(u2);
RWByteAddressBuffer dump : register(u3);
RWByteAddressBuffer instances1 : register(u4);
RaytracingAccelerationStructure scene : register(t0);  // buildings and ground
RaytracingAccelerationStructure scene1 : register(t2); // everything else near
ByteAddressBuffer shifts : register(t1);
SamplerState wrapLinear : register(s0);

static float gLevel; // log average of the last frame's light, exposed
static uint gTick, gRecordView, gRecordShift;
static uint2 gFull;
static Camera gCam;
void materialHeader();

Camera seenFrom(uint a)
{
    uint4 v0 = world.Load4(a), v1 = world.Load4(a + 16), v2 = world.Load4(a + 32), v3 = world.Load4(a + 48);
    Camera c;
    c.x = asfloat(v0.xyz); c.exposure = asfloat(v0.w);
    c.y = asfloat(v1.xyz); c.z = asfloat(v2.xyz); c.position = asfloat(v3.xyz);
    return c;
}
Camera camera(uint parity) { return seenFrom(OFF_CAM + (parity & 1u) * 96u); }
void header()
{
    gTick = world.Load(0);
    gFull = world.Load2(16);
    uint2 r = world.Load2(32);
    gRecordView = r.x; gRecordShift = r.y;
    gLevel = asfloat(world.Load(124));
    if (!(gLevel > 1e-6)) gLevel = 0.05;
    gCam = camera(gTick);
    if (EARLY)
    {
#ifdef WATER
        gCam = seenFrom(OFF_WATER + 32u);
#else
        gCam = seenFrom(OFF_GLASS + 32u);
#endif
        // What the title's sun pass noted in this frame; at night there is none, and
        // what it noted last may be long gone: the last frame's own does then.
        if (world.Load(40) != gTick && world.Load(OFF_SILH + 16u) == gTick) { r = world.Load2(776); gRecordView = r.x; gRecordShift = r.y; }
    }
    materialHeader();
}
float3 viewRay(uint2 full)
{
    float2 uv = (float2(full) + 0.5) / float2(gFull);
    return gCam.x * (uv.x * 2.0 - 1.0) + gCam.y * (1.0 - 2.0 * uv.y) + gCam.z;
}

// ------------------------------------------------------------- random numbers
uint hash32(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; return x ^ (x >> 16); }
static uint gSeed;
static uint gDimension;
float rnd()
{
    // One low-discrepancy sequence in time per pixel and dimension.
    uint base = hash32(gSeed + gDimension * 0x9e3779b9u);
    gDimension++;
    uint v = base + (gTick & 1023u) * 0x9e3779b9u;
    if (gDimension > 4u) v = hash32(base ^ hash32(gTick * 0x2c1b3c6du + gDimension));
    return float(v >> 8) * (1.0 / 16777216.0);
}
float2 rnd2()
{
    uint a = hash32(gSeed + gDimension * 0x9e3779b9u);
    uint b = hash32(a ^ 0x5bd1e995u);
    gDimension += 2u;
    uint t = gTick & 4095u;
    return float2(a + t * 3242174889u, b + t * 2447445414u) * (1.0 / 4294967296.0);
}
// The first ray of each pixel: neighbours in the picture take neighbouring
// places of one even sequence, so a few pixels together see all around.
uint hilbert(uint2 p)
{
    uint i = 0;
    p &= 63u;
    [unroll] for (uint s = 32u; s > 0u; s >>= 1)
    {
        uint rx = (p.x & s) ? 1u : 0u, ry = (p.y & s) ? 1u : 0u;
        i += s * s * ((3u * rx) ^ ry);
        if (ry == 0u)
        {
            if (rx == 1u) p = 63u - p;
            p = p.yx;
        }
    }
    return i;
}
float2 evenly(uint2 p, uint t, uint2 shift = 0u)
{
    uint i = hilbert(p) + 288u * (t & 1023u);
    return float2(i * 3242174889u + shift.x, i * 2447445414u + shift.y) * (1.0 / 4294967296.0);
}
float3 cosineSample(float3 n, float2 u)
{
    float phi = 6.28318530718 * u.y, r = sqrt(u.x);
    float s = n.z >= 0.0 ? 1.0 : -1.0;
    float a = -1.0 / (s + n.z), b = n.x * n.y * a;
    float3 t = float3(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    float3 k = float3(b, s + n.y * n.y * a, -n.y);
    return normalize(t * (r * cos(phi)) + k * (r * sin(phi)) + n * sqrt(max(0.0, 1.0 - u.x)));
}

void frame(float3 n, out float3 t, out float3 k)
{
    float s = n.z >= 0.0 ? 1.0 : -1.0, a = -1.0 / (s + n.z), b = n.x * n.y * a;
    t = float3(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    k = float3(b, s + n.y * n.y * a, -n.y);
}

// ------------------------------------------------------------ title materials
// Where the renderer keeps no triangles for an instance (src/render/rays.rs): all ones where nothing was built, one less
// where something was but its corners are not known. Neither is a place: the pool is read by its address, without an end.
#define NOBODY 0xfffffffeu
uint viewOf(uint handle) { return min(handle & 0x7ffffffu, 606782u); }
// (After Cobalt 1.0.5.) What names no view of the title's: nothing at all, or past the last of its places. Such a one was
// read as the empty view: every texel a hole, every colour black, a lamp's own picture dark.
#define NO_VIEW(slot) (FIX(FIX_VIEWS) && ((slot) == 0u || (slot) >= 606782u))
uint shiftOf(uint slot) { return shifts.Load(slot << 2); }
uint recordWord(uint record, uint at)
{
    ByteAddressBuffer b = ResourceDescriptorHeap[gRecordView];
    return b.Load(record + at + gRecordShift);
}
uint4 recordWord4(uint record, uint at)
{
    ByteAddressBuffer b = ResourceDescriptorHeap[gRecordView];
    return b.Load4(record + at + gRecordShift);
}
uint3 corners(uint handle, uint prim)
{
    uint slot = viewOf(handle);
    if (NO_VIEW(slot)) return 0u;
    uint s = shiftOf(slot);
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    uint2 h = b.Load2(s);
    uint base = ((h.x << 4) & 0x1ffff0u) | 12u;
    uint t = b.Load(s + base + prim * 4u);
    uint2 m = b.Load2(s + 12u + (32752u & (t >> 17)));
    uint ib = (base + (h.y << 2)) + ((((m.x << 2) & 65536u) | (m.y & 65535u)) << 1);
    uint3 at = ib + uint3(254u & (t << 1), 254u & (t >> 6), 254u & (t >> 13));
    uint3 v;
    [unroll] for (uint k = 0; k < 3; k++)
    {
        uint w = b.Load((at[k] & 0x7ffffffcu) + s);
        v[k] = (at[k] & 2u) ? w >> 16 : w & 65535u;
    }
    return v;
}
// Full TLAS index-buffer decoder matching pt_scene.hlsli::PtReadCorners:
// supports packed 53-bit cluster IBs (dw6 bit 31 set), typed Buffer<uint> IBs
// (used by dynamic/wind-deformed foliage meshes), unindexed sequential meshes,
// and flipped triangle winding (dw1 bit 6).
uint3 recordCorners(uint record, uint handle, uint dw1, uint prim)
{
    uint dw6 = recordWord(record, 24);
    bool swap_ = (dw1 & 64u) != 0u;
    if ((dw6 & 0x80000000u) != 0u)
    {
        uint3 v = corners(handle, prim);
        return swap_ ? v.zyx : v;
    }
    uint firstIdx = dw6 & 0x7fffffffu;
    uint3 at = firstIdx + 3u * prim + (swap_ ? uint3(2u, 1u, 0u) : uint3(0u, 1u, 2u));
    uint slot = viewOf(handle);
    if (slot == 0u) return at;
    if (NO_VIEW(slot)) return 0u;
    Buffer<uint> typed = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    return uint3(typed.Load(at.x), typed.Load(at.y), typed.Load(at.z));
}
void texcoords(uint slot, uint3 v, out float2 a, out float2 b, out float2 c, uint which = 12u)
{
    if (NO_VIEW(slot)) { a = 0.0; b = 0.0; c = 0.0; return; }
    ByteAddressBuffer buf = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    uint s = shiftOf(slot), w = buf.Load(which + s);
    uint3 at = ((w >> 3) & 60u) * v + ((w >> 7) & 0x1fffffcu) + s;
    if ((w & 15u) == 2u)
    {
        a = asfloat(buf.Load2(at.x)); b = asfloat(buf.Load2(at.y)); c = asfloat(buf.Load2(at.z));
    }
    else
    {
        float scale = asfloat(buf.Load(124u + s));
        int3 q = int3(buf.Load(at.x), buf.Load(at.y), buf.Load(at.z));
        a = max(float2((q.x << 16) >> 16, q.x >> 16) / 32767.0, -1.0) * scale;
        b = max(float2((q.y << 16) >> 16, q.y >> 16) / 32767.0, -1.0) * scale;
        c = max(float2((q.z << 16) >> 16, q.z >> 16) / 32767.0, -1.0) * scale;
    }
}
// How the rays go. They find the very same things whichever of these is set, bit by bit ("programs.rs" has the test):
//  - what is no triangle (the title has boxes among its things) is left out by the card itself: the walk only passed it by,
//    but counted it. (So a few rays in a million, through very many things, now get to their end where they were given up before it.)
//  - ONE_WALK, which the build gives the longest programs (build_vipt.rs): a walk over what a ray meets holds all of "solid", and stood in
//    such a program up to seventy times. The card waited longer for its code than for the rays. There every ray to a light goes by one
//    walk, and "solid" looks once for leaves and for what has holes. Short programs are a little faster with a walk for each;
//  - RAYS_BEFORE: as all of it was (LARP_VIPT_RAYS=0 when the crate is built).
#ifdef RAYS_BEFORE
#undef ONE_WALK
#define TRIANGLES RAY_FLAG_NONE
#define A_TRIANGLE(q) (q.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE)
#else
#define TRIANGLES RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES
#define A_TRIANGLE(q) true
#endif
// Fences, grilles, railings: the title's rays take them for walls. Ours look
// for the holes.
bool cutOut(uint head, uint record) { return (head & 256u) && ((head & 7u) == 0u || (head & 7u) == 2u) && asfloat(recordWord(record, 84)) > 0.0; }
// Panes, water and the like: light goes through.
#define SEE_THROUGH (4096u | 2048u | 245760u | 512u)
// The sea, rivers and pools. What a mirror shows ends there ("sea", path.hlsl): through them it
// showed the bare ground below, and farther out nothing at all.
// (The title asks for the other kinds first: what is one of them too is no water to it.)
#define OF_WATER 512u
bool isWater(uint head) { return (head & SEE_THROUGH) == OF_WATER; }
static bool gSea = false;
// A mirror shows other things than those the light bounces off: the title asks for 0xD5 there
// (0x05 in the place of 0x0A). Hair is only for mirrors: with the probes' things all were bald.
static bool gMirror = false;
// Type 3 always carries a leaf atlas. Other cutouts can have a zeroed
// transform. Reject degenerate scales and non-finite coordinates.
float2 cardUV(float2 uv, uint record)
{
    float4 xform = asfloat(recordWord4(record, 68));
    float2 at = uv * xform.xy + xform.zw;
    return all(isfinite(xform)) && all(abs(xform.xy) >= 1e-5) && all(isfinite(at)) ? at : uv;
}
bool cardAlpha(uint slot, float2 uv, uint record, bool leaf)
{
    if (!all(isfinite(uv))) return !leaf;
    Texture2D<float4> card = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    if (!leaf) return card.SampleLevel(wrapLinear, uv, 0.0).w >= max(asfloat(recordWord(record, 84)), 0.1);
    float cutoff = max(asfloat(recordWord(record, 84)), 0.35);
    return card.SampleLevel(wrapLinear, cardUV(uv, record), 0.0).w >= cutoff;
}
bool holeless(uint indices, uint record, uint prim, float2 bary)
{
    uint slot = viewOf(recordWord(record, 52));
    if (slot == 0u || NO_VIEW(slot)) return true;
    uint3 v = recordCorners(record, indices, recordWord(record, 4), prim);
    float2 a, b, c;
    texcoords(viewOf(recordWord(record, 16)), v, a, b, c);
    float2 uv = a + (b - a) * bary.x + (c - a) * bary.y;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    if (CRISP_CARDS) return cardAlpha(slot, uv, record, false);
    return !all(isfinite(uv)) || t.SampleLevel(wrapLinear, uv, 1.0).w >= max(asfloat(recordWord(record, 84)), 0.1);
}
// The cut-out test of the title's own resolve: type 3, alpha at least 0.1.
static uint gPane = 0xffffffffu; // the last one gone through, for the log
#ifdef ONE_WALK
bool solid(uint record, uint prim, float2 bary)
{
    uint4 head = recordWord4(record, 0);
    if (head.x & SEE_THROUGH)
    {
        if (gSea && isWater(head.x)) return true;
        gPane = record;
        return false;
    }
    bool leaf = (head.x & 7u) == 3u;
    if (!leaf && !cutOut(head.x, record)) return true;
    // One look for both, leaves and what has holes ("holeless").
    uint view = viewOf(recordWord(record, 52));
    // Trees far off, without a texture of their own: about half of them holes.
    if (view == 0u || NO_VIEW(view)) return !leaf || (hash32(prim * 0x9e3779b1u ^ uint(bary.x * 48.0) * 0x85ebca77u ^ uint(bary.y * 48.0) * 0xc2b2ae3du) & 255u) < 140u;
    uint3 v = recordCorners(record, head.w, head.y, prim);
    float2 a, b, c;
    texcoords(viewOf(recordWord(record, 16)), v, a, b, c);
    float2 uv = a + (b - a) * bary.x + (c - a) * bary.y;
    if (CRISP_CARDS && gMirror) return cardAlpha(view, uv, record, leaf);
    float least = 0.1;
    if (leaf)
    {
        float4 xform = asfloat(recordWord4(record, 68));
        uv = uv * xform.xy + xform.zw;
    }
    else
    {
        if (!all(isfinite(uv))) return true;
        least = max(asfloat(recordWord(record, 84)), 0.1);
    }
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(view)];
    return t.SampleLevel(wrapLinear, uv, 1.0).w >= least;
}
#else
bool solid(uint record, uint prim, float2 bary)
{
    uint4 head = recordWord4(record, 0);
    if (head.x & SEE_THROUGH)
    {
        if (gSea && isWater(head.x)) return true;
        gPane = record;
        return false;
    }
    if ((head.x & 7u) != 3u) return !cutOut(head.x, record) || holeless(head.w, record, prim, bary);
    // Trees far off, without a texture of their own: about half of them holes.
    uint leaf_ = viewOf(recordWord(record, 52));
    if (leaf_ == 0u || NO_VIEW(leaf_)) return (hash32(prim * 0x9e3779b1u ^ uint(bary.x * 48.0) * 0x85ebca77u ^ uint(bary.y * 48.0) * 0xc2b2ae3du) & 255u) < 140u;
    uint3 v = recordCorners(record, head.w, head.y, prim);
    float2 a, b, c;
    texcoords(viewOf(recordWord(record, 16)), v, a, b, c);
    float2 uv = a + (b - a) * bary.x + (c - a) * bary.y;
    if (CRISP_CARDS && gMirror) return cardAlpha(leaf_, uv, record, true);
    float4 atlas = asfloat(recordWord4(record, 68));
    uv = uv * atlas.xy + atlas.zw;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(viewOf(recordWord(record, 52)))];
    return t.SampleLevel(wrapLinear, uv, 1.0).w >= 0.1;
}
#endif
struct Hit
{
    uint kind;      // 0 sky, 1 hit
    float t;
    float3 position, normal;
    uint record, prim, instance;
    float2 bary;
    float worldArea; // twice the triangle's
    bool shaped;     // normal from real positions
    bool mirrored;   // a window whose pictures run the other way along its wall ("roomLight")
};
#define WALK(q, limit) \
    { uint n = 0; while (q.Proceed()) { \
        if (++n > limit) { q.Abort(); break; } \
        if (A_TRIANGLE(q)) { \
            uint r = ((q.CandidateInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CandidateGeometryIndex()) * 116u; \
            if (solid(r, q.CandidatePrimitiveIndex(), q.CandidateTriangleBarycentrics())) q.CommitNonOpaqueTriangleHit(); } } }

static float3x3 gTurned; // how the thing hit last stands in the world
// What the title lets its probes meet (0xDA), but for the things of the kinds 5 and 6
// alone: plain shapes that stand for others. Close by nothing of the kind is drawn, and a
// plate over a terrace left the ground below in the dark. Far off they are the towers
// across the water: from SHAPES_FROM metres on the way they count (0x40).
#define FOR_LIGHT 0x9Au
#define SHAPES 0x40u
#define SHAPES_FROM 60.0
// Keep the triangle reference with the hit across the two queries. Only
// the winner needs vertices, a world-space normal and an area.
struct HitMesh { uint sceneIndex, geometry, instanceIndex; float3x3 transform; };
Hit intersect1(uint which, float3 o, float3 d, float tmin, float tmax, out HitMesh mesh)
{
    mesh = (HitMesh)0;
    Hit h = (Hit)0;
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_BACK_FACING_TRIANGLES> q;
    uint kinds = gMirror ? 0x0Fu : 0u;
    if (which) q.TraceRayInline(scene1, RAY_FLAG_NONE, 218u ^ kinds, r);
    else q.TraceRayInline(scene, RAY_FLAG_NONE, FOR_LIGHT ^ kinds, r);
    WALK(q, 96u)
    uint g = 0u, which_ = 0u;
    float3x3 m = (float3x3)0;
    if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
    {
        h.kind = 1;
        h.t = q.CommittedRayT();
        h.bary = q.CommittedTriangleBarycentrics();
        h.prim = q.CommittedPrimitiveIndex();
        h.instance = q.CommittedInstanceID();
        g = q.CommittedGeometryIndex();
        h.record = q.CommittedInstanceContributionToHitGroupIndex();
        which_ = q.CommittedInstanceIndex();
        m = (float3x3)q.CommittedObjectToWorld3x4();
        r.TMax = h.t;
    }
    if (!which && r.TMax > SHAPES_FROM)
    {
        r.TMin = max(tmin, SHAPES_FROM);
        RayQuery<TRIANGLES | RAY_FLAG_CULL_BACK_FACING_TRIANGLES> s;
        s.TraceRayInline(scene, RAY_FLAG_NONE, SHAPES, r);
        WALK(s, 96u)
        if (s.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
        {
            h.kind = 1;
            h.t = s.CommittedRayT();
            h.bary = s.CommittedTriangleBarycentrics();
            h.prim = s.CommittedPrimitiveIndex();
            h.instance = s.CommittedInstanceID();
            g = s.CommittedGeometryIndex();
            h.record = s.CommittedInstanceContributionToHitGroupIndex();
            which_ = s.CommittedInstanceIndex();
            m = (float3x3)s.CommittedObjectToWorld3x4();
        }
    }
    if (h.kind == 0u) return h;
    h.record = ((h.record & 0xffffffu) + g) * 116u;
    mesh.sceneIndex = which;
    mesh.geometry = g;
    mesh.instanceIndex = which_;
    mesh.transform = m;
    return h;
}
#include "kept_triangle.hlsli"
Hit withGeometry(Hit h, HitMesh mesh, float3 o, float3 d)
{
    if (!h.kind) return h;
    h.position = o + d * h.t;
    h.normal = -d;
    uint g = mesh.geometry;
    float3x3 m = mesh.transform;
    uint off = mesh.sceneIndex ? instances1.Load(4u * mesh.instanceIndex) : instances.Load(4u * mesh.instanceIndex);
    if (off >= NOBODY) return h;
    float3 b, c;
    bool exact;
    if (!keptEdges(off, g, h.prim, b, c, exact)) return h;
    gTurned = m;
    float3 n = cross(mul(m, b), mul(m, c));
    float l = length(n);
    if (!(l > 1e-12) || !isfinite(l)) return h;
    n /= l;
    h.normal = dot(n, d) > 0.0 ? -n : n;
    h.worldArea = l;
    h.shaped = true;
    return h;
}
#ifdef RAYS_BEFORE
Hit intersect(float3 o, float3 d, float tmin, float tmax, out HitMesh mesh)
{
    Hit h = (Hit)0;
    mesh = (HitMesh)0;
    if (SECOND) h = intersect1(1u, o, d, tmin, tmax, mesh);
    HitMesh nearMesh;
    Hit g = intersect1(0u, o, d, tmin, h.kind ? h.t : tmax, nearMesh);
    if (g.kind) { mesh = nearMesh; return g; }
    return h;
}
#else
Hit intersect(float3 o, float3 d, float tmin, float tmax, out HitMesh mesh)
{
    Hit h = (Hit)0;
    mesh = (HitMesh)0;
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_BACK_FACING_TRIANGLES> q;
    uint kinds = gMirror ? 0x0Fu : 0u;
    // One walk for all three: what is near in the second scene, the first, and its plain shapes far off.
    [loop] for (uint step_ = SECOND ? 0u : 1u; step_ < 3u; step_++)
    {
        if (step_ == 2u) { if (!(r.TMax > SHAPES_FROM)) break; r.TMin = max(tmin, SHAPES_FROM); }
        if (step_ == 0u) q.TraceRayInline(scene1, RAY_FLAG_NONE, 218u ^ kinds, r);
        else q.TraceRayInline(scene, RAY_FLAG_NONE, step_ == 1u ? FOR_LIGHT ^ kinds : SHAPES, r);
        WALK(q, 96u)
        if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) continue;
        h.kind = 1;
        h.t = q.CommittedRayT();
        h.bary = q.CommittedTriangleBarycentrics();
        h.prim = q.CommittedPrimitiveIndex();
        h.instance = q.CommittedInstanceID();
        mesh.geometry = q.CommittedGeometryIndex();
        h.record = ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + mesh.geometry) * 116u;
        mesh.sceneIndex = step_ == 0u ? 1u : 0u;
        mesh.instanceIndex = q.CommittedInstanceIndex();
        mesh.transform = (float3x3)q.CommittedObjectToWorld3x4();
        r.TMax = h.t;
    }
    return h;
}
#endif
// The rays' models are coarse: what a mirror shows of them is as round as their
// maker meant it, by the normals of their corners, read as the title reads them.
// Right after the ray that found it.
float3 cornerNormal(uint w, uint rule)
{
    if (rule == 0u) return float3(w & 1023u, (w >> 10) & 1023u, (w >> 20) & 1023u) * (2.0 / 1023.0) - 1.0;
    // ("octDecode" takes 0 to 1 and spreads it itself: spread twice, every such normal was wrong. Found by Cobalt 1.0.5.)
    if (FIX(FIX_ROUND))
    {
        if (rule == 1u || int(w) < 0) return octDecode(float2(w & 1023u, (w >> 10) & 1023u) / 1023.0);
        return octDecode(float2(w & 255u, (w >> 8) & 255u) / 255.0);
    }
    if (rule == 1u || int(w) < 0) return octDecode(float2(w & 1023u, (w >> 10) & 1023u) * (2.0 / 1023.0) - 1.0);
    return octDecode(float2(w & 255u, (w >> 8) & 255u) * (2.0 / 255.0) - 1.0);
}
float3 rounded(Hit h, float3 d)
{
    uint4 place = recordWord4(h.record, 28); // first corner, step; where, step
    uint2 form = recordWord4(h.record, 44).xy;
    uint apart = recordWord(h.record, 20) & 0x7ffffffu, slot = viewOf(recordWord(h.record, 16));
    bool own = form.y == 0u && apart != 0u;
    if (!h.shaped || (own ? place.y : place.w) == 0u || (!own && form.y == 0u && form.x == 1u)) return h.normal;
    uint rule = form.y != 0u ? 0u : (own ? (form.x == 2u ? 2u : 1u) : (form.x == 0u ? 0u : 2u));
    uint3 v = corners(recordWord(h.record, 12), h.prim), w;
    if (own)
    {
        if (NO_VIEW(viewOf(apart))) return h.normal;
        Buffer<uint> b = ResourceDescriptorHeap[NonUniformResourceIndex(viewOf(apart))];
        w = uint3(b[(place.x + v.x) * place.y], b[(place.x + v.y) * place.y], b[(place.x + v.z) * place.y]);
    }
    else
    {
        if (NO_VIEW(slot)) return h.normal;
        ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        uint3 at = place.z + v * place.w + shiftOf(slot);
        w = uint3(b.Load(at.x), b.Load(at.y), b.Load(at.z));
    }
    float3 n = cornerNormal(w.x, rule) * (1.0 - h.bary.x - h.bary.y) + cornerNormal(w.y, rule) * h.bary.x + cornerNormal(w.z, rule) * h.bary.y;
    n = mul(gTurned, n);
    float l = dot(n, n);
    if (!(l > 1e-8) || !isfinite(l)) return h.normal;
    n *= rsqrt(l);
    if (dot(n, h.normal) < 0.0) n = -n;
    // Too far from how the triangle lies: read wrongly, or not to be seen so.
    return dot(n, h.normal) > 0.5 && dot(n, d) < -0.01 ? n : h.normal;
}
bool backwards(Hit h); // below, with the colours
// The same, through the holes of what the scene holds as one solid sheet.
Hit beyond(float3 o, float3 d, float tmin, float tmax)
{
    Hit h;
    HitMesh mesh;
    [loop] for (uint i = 0; i < 4u; i++)
    {
        h = intersect(o, d, tmin, tmax, mesh);
        if (!h.kind || i == 3u) break;
        uint4 head = recordWord4(h.record, 0);
        if (!cutOut(head.x, h.record) || holeless(head.w, h.record, h.prim, h.bary)) break;
        tmin = h.t + 0.002;
    }
    // The alpha test only used the record, primitive and barycentrics.
    h = withGeometry(h, mesh, o, d);
    // Only primary picture mirrors can see rooms in shoot. Secondary varnish
    // rays can inherit gRooms even with gMirror off, so keep their orientation.
#ifdef SHOOT
    if (h.kind && gMirror) h.mirrored = backwards(h);
#else
    if (h.kind) h.mirrored = backwards(h);
#endif
    return h;
}
// How near a lamp things are its own housing, and how near a pixel its own
// surroundings: hedges are thicker for the rays than they are drawn.
#define LAMP_GAP lampGap
#define HEDGE hedge
static float gSkip = 0.004;
// What is wound around a thing, a string of lights on a trunk, is a closed shell
// for the rays, a little off it. From the trunk they all run into its inside: that
// does not count. (Not of people, vehicles nor leaves.) Nor does the ground from
// below (4): where it is soft, mud or gravel, the picture has it some centimetres under
// the rays' own, and it was black there in the sun.
#define SHELL 0.4
bool inShell(bool front, float t, uint record)
{
    uint sort = recordWord(record, 0) & 7u;
    return !front && t < SHELL && (sort == 0u || sort == 4u);
}
// Which things of the rays' scene are in the way. A lamp's shadow is only made by
// those that the title lets make it (0xC0): the rest are plain volumes that stand
// for whole rooms in the light that bounces, or parts that only a mirror shows.
#define FOR_LAMPS 0xC0u
// (Of those the plain shapes, 0x40 alone, only from SHAPES_FROM on, as for all light: near by
// none of them is drawn.) The rooms around the player are in the second scene alone, and the rule
// has to hold there too. Nor do back faces count for a lamp, as for the title: a wall that is
// drawn a little within a plain body beside it starts its rays inside of that body, and all of
// the body's outline lay on the wall and the floor in black.
#define LAMPS_NEAR 0x80u
#define LAMPS_ROOM 0xC0u
static uint gInTheWay = FOR_LIGHT;
static bool gToLamp = false;
// What a way to the light leaves out at its beginning. Nothing, from where the start is known to lie
// free ("startOf"): the foot of a can stood in those 4 mm, and the table right under it was lit.
static float gFirst = 0.004;
// Leaves, by the title's own word: what is cut out of a picture, or lets light through.
bool ofLeaves(uint record) { uint2 head = uint2(recordWord(record, 0), recordWord(record, 4)); return (head.y & 32u) || (head.x & 7u) == 3u; }
bool clear1(uint which, float3 o, float3 d, float tmax)
{
    RayDesc r = { o, min(gFirst, 0.5 * tmax), d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
    // Leaves close by do not count ("gSkip"), all else does: the title has carpets
    // and curtains for leaves too, and a table on one had no shade under it.
    [loop] for (uint turn = 0; turn < 2u; turn++)
    {
        // The ground of the rays' scene is rougher than the picture's and here and
        // there above it: from below it does not count, as for the sun.
        if (which) q.TraceRayInline(scene1, gToLamp ? RAY_FLAG_CULL_BACK_FACING_TRIANGLES : RAY_FLAG_NONE, gToLamp ? LAMPS_ROOM : 218u, r);
        else q.TraceRayInline(scene, RAY_FLAG_CULL_BACK_FACING_TRIANGLES, gInTheWay, r);
        WALK(q, 48u)
        if (gSkip <= 0.004 || q.CommittedStatus() == COMMITTED_NOTHING || q.CommittedRayT() >= gSkip) break;
        if (!ofLeaves(((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u)) break;
        r.TMin = min(gSkip, 0.5 * tmax);
    }
    if (q.CommittedStatus() == COMMITTED_NOTHING)
    {
        if (which || tmax <= SHAPES_FROM) return true;
        r.TMin = SHAPES_FROM;
        q.TraceRayInline(scene, RAY_FLAG_CULL_BACK_FACING_TRIANGLES, SHAPES, r);
        WALK(q, 48u)
        return q.CommittedStatus() == COMMITTED_NOTHING;
    }
    if (!which || !inShell(q.CommittedTriangleFrontFace(), q.CommittedRayT(), ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u)) return false;
    q.TraceRayInline(scene1, RAY_FLAG_CULL_BACK_FACING_TRIANGLES, gToLamp ? LAMPS_ROOM : 218u, r);
    WALK(q, 48u)
    return q.CommittedStatus() == COMMITTED_NOTHING;
}
// How far a ray goes in the second scene, if not as far as in the first ("lampGap1").
static float gFar1 = -1.0;
#ifdef ONE_WALK
bool clear(float3 o, float3 d, float tmax)
{
    float first = min(gFirst, 0.5 * tmax);
    RayQuery<TRIANGLES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
    // One walk for all of them: the near things, those of the second scene, and what is asked again of either.
    RayDesc r = { o, first, d, tmax };
    bool which = false, again = false, last = false;
    uint mask = gInTheWay, flags = RAY_FLAG_CULL_BACK_FACING_TRIANGLES;
    [loop] while (true)
    {
        if (which) q.TraceRayInline(scene1, flags, mask, r);
        else q.TraceRayInline(scene, RAY_FLAG_CULL_BACK_FACING_TRIANGLES, mask, r);
        WALK(q, 48u)
        bool open = q.CommittedStatus() == COMMITTED_NOTHING;
        if (!last)
        {
            if (!open)
            {
                float t = q.CommittedRayT();
                uint record = ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u;
                // Leaves close by do not count ("gSkip"), all else does: the title has carpets
                // and curtains for leaves too, and a table on one had no shade under it.
                if (!again && gSkip > 0.004 && t < gSkip && ofLeaves(record)) { r.TMin = min(gSkip, 0.5 * tmax); again = true; continue; }
                if (!which || !inShell(q.CommittedTriangleFrontFace(), t, record)) return false;
                flags = RAY_FLAG_CULL_BACK_FACING_TRIANGLES; last = true;
                continue;
            }
            if (!which && tmax > SHAPES_FROM) { r.TMin = SHAPES_FROM; mask = SHAPES; last = true; continue; }
        }
        if (!open) return false;
        if (which || !SECOND) return true;
        // The ground of the rays' scene is rougher than the picture's and here and
        // there above it: from below it does not count, as for the sun.
        which = true; again = false; last = false;
        mask = gToLamp ? LAMPS_ROOM : 218u; flags = gToLamp ? RAY_FLAG_CULL_BACK_FACING_TRIANGLES : RAY_FLAG_NONE;
        if (gFar1 > 0.0) { tmax = min(tmax, gFar1); r.TMax = tmax; }
        r.TMin = min(gFirst, 0.5 * tmax);
    }
    return false;
}
#else
bool clear(float3 o, float3 d, float tmax)
{
    return clear1(0u, o, d, tmax) && (!SECOND || clear1(1u, o, d, gFar1 > 0.0 ? min(tmax, gFar1) : tmax));
}
#endif
bool clearToLamp(float3 o, float3 d, float tmax, float far1)
{
    gInTheWay = LAMPS_NEAR; gToLamp = true; gFar1 = far1;
    bool open = clear(o, d, tmax);
    gInTheWay = FOR_LIGHT; gToLamp = false; gFar1 = -1.0;
    return open;
}
#include "colour.hlsli"
// Whether the pictures of the room behind a window run the other way along its wall: as
// its corners say, while it is known how the thing stands.
bool backwards(Hit h)
{
    uint4 head = recordWord4(h.record, 0);
    if (!h.shaped || !roomy(head.x >> 22)) return false;
    gVb = viewOf(recordWord(h.record, 16));
    if (NO_VIEW(gVb)) return false;
    gVs = shiftOf(gVb);
    gV = corners(head.w, h.prim);
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    uint w = b.Load(vertexAt(44u).x);
    float3 along = mul(gTurned, float3(w & 1023u, (w >> 10) & 1023u, (w >> 20) & 1023u) * (2.0 / 1023.0) - 1.0);
    return dot(along, float3(-h.normal.y, h.normal.x, 0.0)) < 0.0;
}
// The title's generic GI colour: diffuse texture times the tint palette row
// picked by the vertex colour. Filtered at the footprint of a diffuse ray.
bool family0(uint head) { uint f = head & 7u; return f == 0u || f == 3u || f == 4u; }
static bool gCut; // whether it is a sheet with holes: leaves, or a fence
static uint2 gHead; // its record's first and fourth word, for "glow"
float3 hairColour(float3 p);
float3 albedo(Hit h, float footprint, out uint what)
{
    what = 0; gVarnish = false;
    uint4 head = recordWord4(h.record, 0);
    gHead = head.xw;
    gCut = cutOut(head.x, h.record) || (head.x & 7u) == 3u;
    bool generic = ((head.x >> 16) & 1u) || family0(head.x);
    uint family = head.x & 7u;
    if (gKnown && !NO_VIEW(viewOf(recordWord(h.record, 16))))
    {
        gVb = viewOf(recordWord(h.record, 16)); gVs = shiftOf(gVb);
        gV = corners(head.w, h.prim);
        gW3 = float3(1.0 - h.bary.x - h.bary.y, h.bary);
        gArea = h.worldArea; gFoot = footprint; gShaped = h.shaped;
        float3 own;
        float u = float(hash32(gSeed ^ (gTick * 0x9e3779b9u) ^ (h.prim * 0x85ebca6bu)) >> 8) * (1.0 / 16777216.0);
        if (titleColour(head, h.record, h.instance, u, own))
        {
            what = 2;
            if (all(isfinite(own))) return clamp(own, 0.01, 0.9);
            what = 3;
            return 0.32;
        }
    }
    if (family == 2u) { what = 1; return 0.28; } // vehicles: a paint mask, not a colour
    if (head.x >> 22 == 84u) { what = 1; return hairColour(h.position); }
    if (recordWord(h.record, 52) == 0u)          // far trees: impostors
    {
        if (family == 3u) { what = 1; return float3(0.09, 0.12, 0.04); }
        return 0.32;
    }
    uint slot = viewOf(recordWord(h.record, 16));
    uint3 v = recordCorners(h.record, head.w, head.y, h.prim);
    float2 a, b, c;
    texcoords(slot, v, a, b, c);
    float2 uv = a + (b - a) * h.bary.x + (c - a) * h.bary.y;
    if (CRISP_CARDS && ((head.x & 7u) == 3u || cutOut(head.x, h.record))) uv = cardUV(uv, h.record);
    else if ((head.x & 7u) == 3u)
    {
        float4 xform = asfloat(recordWord4(h.record, 68));
        uv = uv * xform.xy + xform.zw;
    }
    if (!all(isfinite(uv)) || NO_VIEW(viewOf(recordWord(h.record, 52)))) return 0.32;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(viewOf(recordWord(h.record, 52)))];
    float2 size; float mips;
    t.GetDimensions(0, size.x, size.y, mips);
    if (size.x < 1.0) return 0.32;
    float2 e = (b - a) * size, f = (c - a) * size;
    float density = sqrt(abs(e.x * f.y - e.y * f.x) / max(h.worldArea, 1e-6));
    float lod = h.shaped ? log2(max(density * footprint, 1.0)) : mips - 5.0;
    float3 colour = t.SampleLevel(wrapLinear, uv, clamp(lod, 0.0, max(mips - 1.0, 0.0))).rgb;
    if (family == 1u) colour = lerp(clamp(lum(colour), 0.08, 0.45), colour, 0.25); // people: tint masks
    what = 1;
    uint palette = recordWord(h.record, 60) & 0x7ffffffu;
    if (generic && palette != 0u && !NO_VIEW(palette) && !NO_VIEW(slot))
    {
        Texture1D<float4> p = ResourceDescriptorHeap[NonUniformResourceIndex(min(palette, 606782u))];
        uint w; p.GetDimensions(w);
        uint k = w & 7u, rows = w >> (8u - k);
        ByteAddressBuffer buf = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        uint s = shiftOf(slot), format = buf.Load(4u + s);
        uint3 at = ((format >> 3) & 60u) * v + ((format >> 7) & 0x1fffffcu) + s;
        float picked = max(f16tof32(recordWord(h.record, 112) & 65535u), 0.0);
        if (rows > 0u)
        {
            uint row = min(uint(picked), rows - 1u) * (256u >> k);
            float3 tint = p.Load(int2(row + ((buf.Load(at.x) >> 16) & 255u), 0)).rgb
                        + p.Load(int2(row + ((buf.Load(at.y) >> 16) & 255u), 0)).rgb
                        + p.Load(int2(row + ((buf.Load(at.z) >> 16) & 255u), 0)).rgb;
            colour *= tint / 3.0;
            what = 2;
        }
    }
    if (!all(isfinite(colour))) { what = 3; return 0.32; }
    return clamp(colour, 0.02, 0.9);
}

// How much of the rooms behind windows counts: all of it in what a mirror shows, none in what
// lights a surface. Ways that go anywhere find so small a pane by luck, and balconies flickered.
static float gRooms = 0.0;
// What a surface gives off by itself, before the exposure. Only right after "albedo" of the same hit
// ("gHead"): nearly nothing glows, and of what does not nothing is read again.
float3 glow(Hit h, float3 d, float footprint)
{
#ifdef LIGHT_ONES
    return 0.0; // left to "shadeHeavy"
#else
    if (!gKnown || (mode & 8u) == 0u) return 0.0;
    int row = glowRow(gHead.x >> 22), room = roomRow(gHead.x >> 22);
    if (room < 0 ? row < 0 : gRooms <= 0.0) return 0.0;
    gVb = viewOf(recordWord(h.record, 16));
    if (NO_VIEW(gVb)) return 0.0;
    gVs = shiftOf(gVb);
    gV = corners(gHead.y, h.prim);
    gW3 = float3(1.0 - h.bary.x - h.bary.y, h.bary);
    gArea = h.worldArea; gFoot = footprint; gShaped = h.shaped;
    float3 light = row < 0 ? 1.0 : titleGlow(uint(row), h.record, h.instance, saturate(-dot(d, h.normal)));
    if (room >= 0 && any(light > 0.0)) light *= gRooms * roomLight(uint(room), h.record, h.normal, d, h.mirrored);
    return light;
#endif
}

// ------------------------------------------------------------- title lights
// Read from their list, not held by each group of pixels: 14 kB each of them kept
// most of the card waiting for room.
static uint gFigures, gCount, gKept, gFarN; // how many; whether the title keeps any; those whose light bounces
static float3 gLampMove;
uint readyAt(uint i) { return OFF_READY + i * 64u; }
float4 lampA(uint i) { return asfloat(world.Load4(readyAt(i))) + float4(gLampMove, 0.0); } // position now, 1/radius^2
float4 lampB(uint i) { return asfloat(world.Load4(readyAt(i) + 16u)); } // direction, brightness * size^2
uint2 lampC(uint i) { return world.Load2(readyAt(i) + 32u); } // cone, type
float2 lampR(uint i) { return asfloat(world.Load2(readyAt(i) + 40u)); } // size; strength of its gleam, below 0 if the title keeps it
uint lampClip(uint i) { return world.Load(readyAt(i) + 48u); } // where it may shine, OFF_CLIP
uint lampMore(uint i) { return world.Load(readyAt(i) + 52u); } // its size for highlights, roughening, start of its cone
// How much of this lamp goes through what is thin, and how far before it the title's own rays to it end ("lampKeep").
// Ours end LAMP_GAP before every lamp, or there. That is for the scene the title's rays have: what the second one has
// of a lamp's own fitting theirs never meet, so in there ours stay as they were ("lampGap1"; below 0: nothing of its own).
float lampSends(uint i) { return float(world.Load(OFF_BEAM + i * 32u + 28u) & 255u) / 255.0; }
float lampGapOf(uint i)
{
    if (!FIX(FIX_NEAR)) return LAMP_GAP;
    float ends = f16tof32((world.Load(OFF_BEAM + i * 32u + 28u) >> 8) & 65535u);
    return ends >= 0.0 && ends < 100.0 ? max(ends, 0.005) : LAMP_GAP;
}
float lampGap1(float span, float own) { return FIX(FIX_NEAR) ? max(span - own, 0.01) : -1.0; }
// Whether this pixel is indoors by the title's stencil ("place"), where the lamp lights the outdoors alone: the title's
// lighting has nothing left of it there ("light_mask" of tiled_lighting.hlsli).
static bool gIndoor = false;
bool lampBarred(uint i) { return gIndoor && (lampClip(i) & LAMP_OUTDOORS) != 0u; }
uint lampFar(uint j) { return world.Load(OFF_READY + 32784u + j * 4u); }
void loadLamps()
{
    uint4 v = world.Load4(OFF_READY + 32768u);
    gCount = v.x; gFarN = v.y; gKept = v.z; gFigures = v.w;
    gLampMove = asfloat(world.Load3(80)) - gCam.position;
}
// Whether a lamp stands inside of a large lit figure, a bear of thin skin or a great lantern: all
// around it, further off than any lampshade, the first thing met is seen from its inside. The title
// lights such a skin by a colour and a peak of its own; ours found its coarse faces in the way.
#define FIGURE_WIDE 5.0
float faceAt(bool away, float3 o, float3 d, float tmax)
{
    float t = -1.0;
    RayDesc r = { o, 0.0, d, tmax };
    uint flags = away ? RAY_FLAG_CULL_FRONT_FACING_TRIANGLES : RAY_FLAG_CULL_BACK_FACING_TRIANGLES;
    [loop] for (uint which = 0; which < (SECOND ? 2u : 1u); which++)
    {
        RayQuery<TRIANGLES> q;
        if (which) q.TraceRayInline(scene1, flags, 218u, r);
        else q.TraceRayInline(scene, flags, FOR_LAMPS, r);
        WALK(q, 48u)
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) { t = q.CommittedRayT(); r.TMax = t; }
    }
    return t;
}
// Whether there is any face: the first one met will do.
bool facesAt(float3 o, float3 d, float tmax)
{
#if defined(RAYS_BEFORE) || defined(ONE_WALK)
    return faceAt(false, o, d, tmax) >= 0.0;
#else
    RayDesc r = { o, 0.0, d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
    [loop] for (uint which = 0; which < (SECOND ? 2u : 1u); which++)
    {
        if (which) q.TraceRayInline(scene1, RAY_FLAG_NONE, 218u, r);
        else q.TraceRayInline(scene, RAY_FLAG_NONE, FOR_LAMPS, r);
        WALK(q, 48u)
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) return true;
    }
    return false;
#endif
}
bool figureAround(float3 o)
{
    if (dot(o, o) > 22500.0) return false;
    // (Such a skin may have no floor: five of the ways go down. And near by some holds things of its own.)
    uint open = 0u, other = 0u;
    float sum = 0.0;
    [loop] for (uint k = 0; k < 14u; k++)
    {
        float3 d = k < 6u ? float3((k >> 1) == 0u, (k >> 1) == 1u, (k >> 1) == 2u) * (k & 1u ? 1.0 : -1.0)
            : float3(k & 1u ? 1.0 : -1.0, k & 2u ? 1.0 : -1.0, k & 4u ? 1.0 : -1.0) * 0.57735;
        float t = faceAt(true, o, d, FIGURE_WIDE);
        if ((t >= 0.0 && t < 0.3) || facesAt(o, d, t < 0.0 ? FIGURE_WIDE : t)) { if (++other > 4u) return false; }
        else if (t < 0.0) { if (++open > 5u) return false; }
        else sum += t;
    }
    return open + other <= 8u && sum > 0.6 * float(14u - open - other);
}
// Whether a place is that skin: from the lamp nothing else is met on the way there. (The rays' scene has it
// a little beside where the picture does.)
bool onFigure(float3 lamp, float3 way, float far)
{
    float t = faceAt(true, lamp, way, far + 0.1);
    return t < 0.0 || t > far - 0.35;
}
bool inFigure(uint i) { return world.Load(readyAt(i) + 56u) != 0u; }
#define FIGURES 32u
uint figureAt(uint k) { return OFF_READY + 34832u + k * 4u; }
bool besideFigure(float3 p)
{
    [loop] for (uint k = 0; k < gFigures; k++)
    {
        float3 v = lampA(world.Load(figureAt(k))).xyz - p;
        if (dot(v, v) < FIGURE_WIDE * FIGURE_WIDE) return true;
    }
    return false;
}
groupshared uint gsFarSoFar, gsKeeps, gsFigures;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void ready(uint lane : SV_GroupIndex)
{
    header();
    float3 moved = asfloat(world.Load3(80)) - gCam.position; // (over glass the lamps are still the last frame's)
    // Publish only after farAdd finished resetting the previous pens.
    if (lane == 0u) world.Store(OFF_LOT, gTick);
    if (lane == 0u) { gsFarSoFar = 0u; gsKeeps = 0u; gsFigures = 0u; }
    GroupMemoryBarrierWithGroupSync();
    uint known = min(world.Load(76), MAX_LAMPS);
    [loop] for (uint k = 0; k < 8u; k++)
    {
        uint i = lane + 64u * k, a = OFF_LAMP + i * LAMP_SIZE, to = readyAt(i);
        if (i >= known) break;
        uint4 p = world.Load4(a), d = world.Load4(a + 32);
        float3 rgb = asfloat(world.Load3(a + 16));
        uint type = world.Load(a + 28), half_ = world.Load(a + 64), flags = world.Load(a + 76);
        uint3 own = world.Load3(OFF_CLIP + i * 256u);
        float gleam = (flags & 3u) ? -1.0 : max(asfloat(own.y), 0.0);
        world.Store4(to, p);
        world.Store4(to + 16u, uint4(d.xyz, asuint(asfloat(world.Load(a + 92)) * felt(rgb) / max(lum(rgb), 1e-12))));
        world.Store4(to + 32u, uint4(type == 2u ? half_ : world.Load(a + 56), type, asuint(f16tof32(half_)), asuint(gleam)));
        // (Asked of a lamp that is new here or has moved, and of each again now and then: what is around
        // it may have come later.)
        uint2 before = world.Load2(to + 56u);
        int3 stands = int3(floor((asfloat(p.xyz) + asfloat(world.Load3(80))) * 8.0));
        uint name = hash32(uint(stands.x) ^ hash32(uint(stands.y) ^ hash32(uint(stands.z)))) | 1u, within = before.x;
        // (The picture's own list alone asks again, and never goes by what the glass or the water found.)
        bool anew = name != before.y;
        if (anew || (!EARLY && ((world.Load(0) + i) & 31u) == 0u)) within = type != 2u && figureAround(asfloat(p.xyz) + moved) ? 1u : 0u;
        world.Store4(to + 48u, uint4(own.x, own.z, within, EARLY && anew ? 0u : name));
        if (within)
        {
            uint f;
            InterlockedAdd(gsFigures, 1u, f);
            if (f < FIGURES) world.Store(figureAt(f), i);
        }
        if (!(own.x >> 16) && (own.x & 1024u)) continue;
        if (gleam < 0.0 && (own.x >> 16)) gsKeeps = 1u;
        uint at;
        InterlockedAdd(gsFarSoFar, 1u, at);
        world.Store(OFF_READY + 32784u + at * 4u, i);
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0u) world.Store4(OFF_READY + 32768u, uint4(known, gsFarSoFar, gsKeeps, min(gsFigures, FIGURES)));
}
static float gNear = 0.0;     // how near a lamp counts as not nearer (squared)
// And at least so near: 10 cm, for paths that may end anywhere. What the eye
// sees itself takes 1 cm ("chooseLamps", "lampsLit"): with 10 the wall beside a
// strip of light had a quarter of the title's light, and the strip looked out.
static float gClose = 0.01;

float window(float d2, float inv)
{
    float x = d2 * inv, w = saturate(1.0 - x * x);
    return w * w;
}
// How much of the lamp its bounds let through at p. ("c": its "lampClip", as for "share".)
float clipped(uint i, float3 p, uint c)
{
    if ((c & 256u) == 0u && (c & 255u) == 0u) return 1.0;
    float3 v = p - lampA(i).xyz;
    float open = 1.0;
    [loop] for (uint k = 0; k < min(c & 255u, 11u); k++)
    {
        float4 f = asfloat(world.Load4(OFF_CLIP + i * 256u + 16u + k * 16u));
        float x = saturate(dot(v, f.xyz) + f.w);
        open *= x * x;
    }
    return (c & 256u) ? 1.0 - open : open;
}
// A flat lamp's four doors: from its edges the light opens by their angle.
float doors(uint i, float3 v, float3 axis)
{
    uint a = OFF_LAMP + i * LAMP_SIZE, half_ = world.Load(a + 64), w28 = world.Load(a + 56), w40 = world.Load(OFF_BEAM + i * 32u + 16u);
    float3 side = asfloat(world.Load3(a + 80)), up = cross(axis, side);
    float x = -dot(v, side), y = -dot(v, up), sx = x >= 0.0 ? 1.0 : -1.0, sy = y >= 0.0 ? 1.0 : -1.0;
    float3 e = -v - up * y - side * (sx * f16tof32(half_)), k = -v - side * x - up * (sy * f16tof32(half_ >> 16));
    float p = saturate(-sx * dot(side, e) * rsqrt(max(dot(e, e), 1e-12)) * f16tof32(w28) + f16tof32(w28 >> 16));
    float q = saturate(-sy * dot(up, k) * rsqrt(max(dot(k, k), 1e-12)) * f16tof32(w40) + f16tof32(w40 >> 16));
    return p * p * (3.0 - 2.0 * p) * q * q * (3.0 - 2.0 * q);
}
// A surface near a lamp has its light as from a ball, not from a point: what is around a bulb and turned away from its
// middle is lit too, as the title has it ("round_light_at" of tiled_lighting.hlsli). "gBall": in this program, for what the
// eye sees; "gGleamBy": what "lampLight" multiplied too much by then for the lamp's highlight, which stays as it was.
static bool gBall = false;
static float gGleamBy = 1.0;
// How much a surface gets of that, as a cosine. "c": the cosine to its middle, below 0 if that lies behind the surface;
// "s2": its size over its distance, squared (1 where the surface touches it).
float roundFaces(float c, float s2)
{
    s2 = clamp(s2, 1e-4, 0.9999);
    if (c > 0.0 && c * c > s2) return min(c, 1.0);
    float sine = sqrt(max(1.0 - c * c, 1e-6));
    float x = sqrt(1.0 / s2 - 1.0), y = clamp(-x * c / sine, -1.0, 1.0), k = sine * sqrt(max(1.0 - y * y, 0.0));
    float e = (c * acos(y) - x * k) * s2 + atan(k / max(x, 1e-4));
    return max(e, 0.0) * INV_PI / s2;
}
// How much of a lamp counts: of what bounces, the share the title lets it have, none for
// many of them. A mirror shows what stands there as it looks, with all that shines on it
// ("gPlain"): by their shares alone trees lit from below were black in the water.
static bool gPlain = false;
float share(uint c) { return gPlain ? ((c & 1024u) ? 0.0 : 1.0) : f16tof32(c >> 16); }
// Cheap bound used only to choose; the chosen light is evaluated in full. (0: it does not reach this
// place. What its bounds let through, "clipped", is left to who asks.)
// "leans": how much the surface faces a tube, which is not in the value; 1 for the others.
float guessed(uint i, float3 p, float3 n, out float leans)
{
    leans = 1.0;
    float3 v = lampA(i).xyz - p;
    if (lampC(i).y == 2u) { float len = 0.5 * f16tof32(lampC(i).x >> 16); v += lampB(i).xyz * clamp(-dot(v, lampB(i).xyz), -len, len); }
    float d2 = dot(v, v), w = window(d2, lampA(i).w);
    if (w <= 0.0) return 0.0;
    float3 l = v * rsqrt(max(d2, 1e-8));
    float side = saturate(dot(n, l));
    if (lampC(i).y == 2u) { leans = saturate(dot(n, l) + 0.3); side = 1.0; }
    // (By what it will be worth, or a lamp that the surface is turned away from is never asked.)
    if (gBall && lampC(i).y != 3u)
    {
        float faces = roundFaces(dot(n, l), lampR(i).x * lampR(i).x / max(d2, 1e-8));
        if (lampC(i).y == 2u) leans = max(leans, faces); else side = max(side, faces);
    }
    float value = lampB(i).w * w * side / (d2 + gClose + gNear);
    if (lampC(i).y == 1u)
    {
        float c = saturate(-dot(l, lampB(i).xyz) * f16tof32(lampC(i).x & 65535u) + f16tof32(lampC(i).x >> 16));
        value *= c * c;
    }
    else if (lampC(i).y == 3u) { value *= saturate(-dot(l, lampB(i).xyz)); if (value > 0.0) value *= doors(i, v, lampB(i).xyz); }
    return value > 0.0 ? value : 0.0;
}
float guess(uint i, float3 p, float3 n) { float leans, value = guessed(i, p, n, leans); return value * leans; }
// The beam as its maker measured it: a picture all around the lamp, or across
// a spot's cone, and a colour that turns with the distance.
float3 beam(uint i, uint type, float3 axis, float3 v, float3 l, float d2)
{
    uint4 b = world.Load4(OFF_BEAM + i * 32u);
    if (b.x == 0u || type == 3u) return 1.0;
    float3 side = asfloat(world.Load3(OFF_LAMP + i * LAMP_SIZE + 80u)), across = cross(axis, side), t;
    uint slot = min(b.x, 606782u);
    if (NO_VIEW(slot)) return 1.0; // (no picture of its own: all of the beam)
    if (type == 1u)
    {
        uint2 w = world.Load2(OFF_BEAM + i * 32u + 16u);
        float along = dot(axis, v), scale = 0.5 * f16tof32(w.x & 65535u) / max(f16tof32(w.x >> 16), 1e-6);
        if (!(along < -1e-5)) return 0.0;
        float2 uv = scale * float2(f16tof32(w.y & 65535u) * dot(across, v), -f16tof32(w.y >> 16) * dot(side, v)) / along + 0.5;
        Texture2D<float4> flat_ = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        t = flat_.SampleLevel(wrapLinear, saturate(uv), 0.0).rgb;
    }
    else
    {
        TextureCube<float4> round_ = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        t = round_.SampleLevel(wrapLinear, float3(dot(across, l), -dot(side, l), dot(axis, l)), 0.0).rgb;
    }
    if (!all(isfinite(t))) return 1.0;
    if (b.w & 0xffffffu) t = saturate(float3(b.w & 255u, (b.w >> 8) & 255u, (b.w >> 16) & 255u) / 255.0 + 1.0 - t.y) * t.x;
    return lerp(t, 1.0, saturate(f16tof32(b.y & 65535u) * d2 + asfloat(b.z)));
}
// "least": from there on it is worked out for surfaces that face it less, or not
// at all, as if they did that much; "cosine" is how much they do.
float3 lampLight(uint i, float3 p, float3 n, float least, out float3 l, out float distance, out float cosine)
{
    uint a = OFF_LAMP + i * LAMP_SIZE;
    float3 centre = lampA(i).xyz, axis = lampB(i).xyz;
    float3 rgb = asfloat(world.Load3(a + 16));
    float r2 = asfloat(world.Load(a + 44));
    uint4 e = world.Load4(a + 48), g = world.Load4(a + 64);
    uint type = lampC(i).y;
    float3 v = centre - p;
    if (type == 2u)
    {
        float len = f16tof32(g.x >> 16);
        float s = clamp(dot(p - centre, axis), -0.5 * len, 0.5 * len);
        v += axis * s;
    }
    float d2 = dot(v, v);
    distance = sqrt(d2);
    l = v / max(distance, 1e-4);
    cosine = saturate(dot(n, l));
    gGleamBy = 1.0;
    if (gBall && type != 3u)
    {
        // (Of a spot as "value" has it below: from its tip, with its size added.)
        float3 o = type == 1u ? v + axis * (float(lampMore(i) >> 24) / 255.0) : v;
        float plain = cosine;
        cosine = roundFaces(dot(n, l), r2 / max(dot(o, o) + (type == 1u ? r2 : 0.0), 1e-8));
        gGleamBy = plain / max(cosine, 1e-4);
    }
    float faces = max(cosine, least);
    float fade = saturate(d2 * asfloat(e.y) + asfloat(e.x));
    float near = gClose + gNear, value = window(d2, lampA(i).w) * fade * faces * r2 / (d2 + near);
    if (type == 1u)
    {
        float3 o = v + axis * (float(lampMore(i) >> 24) / 255.0);
        value = window(d2, lampA(i).w) * fade * faces * r2 / (dot(o, o) + r2 + near);
        float c = saturate(-dot(l, axis) * f16tof32(e.z & 65535u) + f16tof32(e.z >> 16));
        float c2 = c * c;
        value *= c * (c2 * c2 * (3.0 - 2.0 * c2) + c - c2);
        float along = -dot(v, axis);
        float t = saturate(max(0.0, along - f16tof32(e.w >> 16)) * f16tof32(e.w & 65535u));
        float width = lerp(f16tof32(g.y >> 16), f16tof32(g.y & 65535u), t * t * (3.0 - 2.0 * t));
        float x = saturate(width * length(v + axis * along));
        value *= 1.0 - x * x * (3.0 - 2.0 * x);
    }
    else if (type == 3u)
    {
        // Solid angle of the rectangle, kept below a hemisphere.
        float facing = saturate(-dot(l, axis));
        value = window(d2, lampA(i).w) * fade * faces * min(r2 * facing / (d2 + 0.25 * r2 + near), 6.2831853) * INV_PI;
        if (value > 0.0) value *= doors(i, v, axis);
    }
    if (!(value > 0.0)) return 0.0;
    uint clip_ = lampClip(i);
    value *= clipped(i, p, clip_);
    // In pools: only from below, and through the water.
    if (clip_ & 2048u) { float b = max(-l.z, 0.0); rgb *= b * b * b * exp(-float3(0.35, 0.07, 0.04) * distance); }
    return rgb * value * max(beam(i, type, axis, v, l, d2), 0.0);
}
float3 lampLight(uint i, float3 p, float3 n, out float3 l, out float distance) { float cosine; return lampLight(i, p, n, 0.0, l, distance, cosine); }
// How much of the sun the clouds let through at p, as the title's own passes
// have it; p from the camera the lamps were copied with.
float cloudAt(float3 p)
{
    uint3 k = world.Load3(368);
    if (k.z == 0u) return 1.0;
    float4 q = float4(p, 1.0);
    float2 uv = float2(dot(asfloat(world.Load4(320)), q), dot(asfloat(world.Load4(336)), q));
    float cz = dot(asfloat(world.Load4(352)), q), edge = 1.0;
    float3 s = 0;
    float2 side = abs(uv * 2.0 - 1.0);
    if (all(side <= 1.0))
    {
        float2 at = uv * float(CLOUD_N) - 0.5, f = frac(at);
        int2 base = int2(floor(at));
        [unroll] for (uint i = 0; i < 4; i++)
        {
            uint2 c = uint2(clamp(base + int2(i & 1u, i >> 1), 0, int(CLOUD_N) - 1));
            uint2 v = world.Load2(OFF_CLOUD + (c.y * CLOUD_N + c.x) * 8u);
            s += float3(f16tof32(v.x), f16tof32(v.x >> 16), f16tof32(v.y)) * (((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y));
        }
        edge = saturate(10.0 * (max(side.x, side.y) - 0.9));
    }
    float depth = min(s.z, max(0.0, s.y * cz - s.x));
    float through = lerp(saturate(exp2(-1.442695 * depth) + asfloat(k.y)), asfloat(k.x), edge);
    return isfinite(through) ? saturate(through) : 1.0;
}
static uint gLit;
// Whether the lamp can shine anywhere in the block around c.
bool reaches(uint i, float3 c)
{
    const float r = 0.8661 * GRID_M;
    float3 v = c - lampA(i).xyz, axis = lampB(i).xyz;
    uint type = lampC(i).y;
    if (type == 2u) { float len = 0.5 * f16tof32(lampC(i).x >> 16); v -= axis * clamp(dot(v, axis), -len, len); }
    float d2 = dot(v, v), d = max(sqrt(d2) - r, 0.0), along = dot(v, axis);
    if (d * d * lampA(i).w >= 1.0) return false;
    if (type == 1u)
    {
        float a = f16tof32(lampC(i).x & 65535u), cut = a > 0.0 ? -f16tof32(lampC(i).x >> 16) / a : 0.0;
        if (cut > 0.0 && cut < 1.0 && sqrt(max(d2 - along * along, 0.0)) * cut - along * sqrt(1.0 - cut * cut) > r) return false;
    }
    else if (type == 3u && along < -r) return false;
    return true;
}
// Of more lamps than a block has room for, the GRID_SURE that can give the most
// there are always held; the others take turns in what is left. All by turns, a
// whole mirror went dark each time the lamp that lights what it shows was out.
#define GRID_HELD 31u
#define GRID_SURE 24u
float promise(uint i, float3 c)
{
    float3 v = c - lampA(i).xyz, axis = lampB(i).xyz;
    if (lampC(i).y == 2u) { float len = 0.5 * f16tof32(lampC(i).x >> 16); v -= axis * clamp(dot(v, axis), -len, len); }
    float d = max(length(v) - 0.8661 * GRID_M, 0.0);
    return lampB(i).w * max(share(lampClip(i)), 0.25) * window(d * d, lampA(i).w) / (d * d + 0.25);
}
void hold(inout uint held[16], uint at, uint i)
{
    uint k = at + 1u, bit = (k & 1u) * 16u;
    held[k >> 1] = (held[k >> 1] & ~(0xffffu << bit)) | (i << bit);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void grid(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex)
{
    header();
    loadLamps();
    if (id.x >= uint(GRID_N.x) || id.y >= uint(GRID_N.y * GRID_N.z)) return;
    uint3 c = uint3(id.x, id.y % uint(GRID_N.y), id.y / uint(GRID_N.y));
    float3 middle = (float3(int3(c) - GRID_N / 2) + 0.5) * GRID_M;
    uint index = id.y * uint(GRID_N.x) + id.x, seed = hash32(index ^ hash32(gTick)), n = 0u;
    uint held[16] = (uint[16])0;
    [loop] for (uint i = 0; i < gCount; i++)
    {
        if ((!(lampClip(i) >> 16) && (lampClip(i) & 1024u)) || !reaches(i, middle)) continue;
        if (n < GRID_HELD) hold(held, n, i);
        n++;
    }
    if (n > GRID_HELD)
    {
        float most[GRID_SURE];
        uint who[GRID_SURE], have = 0u, least_ = 0u, rest = 0u, j;
        [unroll] for (j = 0u; j < GRID_SURE; j++) { most[j] = 0.0; who[j] = 0u; }
        [loop] for (uint i = 0; i < gCount; i++)
        {
            if ((!(lampClip(i) >> 16) && (lampClip(i) & 1024u)) || !reaches(i, middle)) continue;
            float gives = promise(i, middle);
            uint other = i;
            bool full = have == GRID_SURE;
            if (!full || gives > most[least_])
            {
                uint to = full ? least_ : have;
                other = who[to];
                who[to] = i; most[to] = gives;
                if (!full) have++;
                least_ = 0u;
                [loop] for (j = 1u; j < GRID_SURE; j++) if (most[j] < most[least_]) least_ = j;
            }
            if (!full) continue;
            uint at = rest;
            if (rest >= GRID_HELD - GRID_SURE) { seed = hash32(seed); at = seed % (rest + 1u); }
            rest++;
            if (at < GRID_HELD - GRID_SURE) hold(held, GRID_SURE + at, other);
        }
        [loop] for (j = 0u; j < GRID_SURE; j++) hold(held, j, who[j]);
    }
    held[0] |= n;
    [unroll] for (uint word = 0u; word < 16u; word += 4u)
        world.Store4(OFF_GRID + index * 64u + word * 4u, uint4(held[word], held[word + 1u], held[word + 2u], held[word + 3u]));
}
// What the light asked for counts for in the picture, for lamps too weak to be
// seen: a ray is sent to them now and then, for all the times it was not. 0:
// always. WORTH_LEAST of the picture's usual light is far below one step of it.
static float gWorth = 0.0;
#define WORTH_LEAST 0.004
// MOST: no more lamps than so many are asked for ("turns").
template<uint MOST> float3 direct(float3 p, float3 n, float3 geometric, uint turns, float near, bool kept)
{
    gNear = near;
    uint count = min(gFarN, MAX_LAMPS), pair = 0u; // "pair": of a block's lamps those that lie in one word
    float many = 1.0;
    uint cell = USE_GRID ? gridAt(p) : 0u;
    if (cell)
    {
        pair = world.Load(cell);
        uint n = pair & 0xffffu;
        count = min(n, GRID_HELD);
        if (n > GRID_HELD) many = float(n - GRID_SURE) / float(GRID_HELD - GRID_SURE);
    }
    float3 e = 0;
    float3 o = p + geometric * 0.012;
    uint4 sun = world.Load4(48);
    float3 s = asfloat(sun.xyz);
    float c = dot(n, s);
    if (!kept && sun.w && c > 0.0 && clear(o, s, sunReach))
    {
        e += asfloat(world.Load3(64)) * (c * cloudAt(p + gCam.position - asfloat(world.Load3(80))));
        gLit |= 1u;
    }
    // All that are asked for are picked in one walk over the lamps.
    float total = 0.0, u[MOST], chosen[MOST], stands[MOST];
    uint pick[MOST], t;
    [unroll] for (t = 0u; t < MOST; t++) { pick[t] = 0xffffffffu; chosen[t] = 0.0; stands[t] = 1.0; u[t] = t < turns ? min((float(t) + rnd()) / float(turns), 0.99999994) : 1.0; }
    for (uint j = 0u; j < count; j++)
    {
        // (A word is read once for its pair, and "lampClip" once, of those alone that reach this place:
        // here each read is waited for, lamp by lamp.)
        if (cell && !((j + 1u) & 1u)) pair = world.Load(cell + (j + 1u) * 2u);
        uint i = cell ? (pair >> (((j + 1u) & 1u) * 16u)) & 0xffffu : lampFar(j);
        if (kept && lampR(i).y >= 0.0) continue; // only those the title keeps
        float for_ = j >= GRID_SURE ? many : 1.0, w = guess(i, p, n); // how many it stands for
        if (w <= 0.0) continue;
        uint c_ = lampClip(i);
        w = w * clipped(i, p, c_) * share(c_) * for_;
        if (w <= 0.0) continue;
        total += w;
        float q = w / total;
        [unroll] for (t = 0u; t < MOST; t++)
        {
            if (u[t] < q) { pick[t] = i; chosen[t] = w; stands[t] = for_; u[t] = u[t] / q; }
            else u[t] = (u[t] - q) / max(1.0 - q, 1e-6);
            u[t] = min(u[t], 0.99999994);
        }
    }
    [loop] for (t = 0u; t < min(turns, MOST); t++)
    {
        if (pick[t] == 0xffffffffu) continue;
        float3 l; float dist;
        float3 v = lampLight(pick[t], p, n, l, dist) * (share(lampClip(pick[t])) * total * stands[t] / (chosen[t] * float(turns)));
        gLit |= 4u;
        if (!any(v > 0.0) || !all(isfinite(v))) continue;
        float often = gWorth > 0.0 ? min(lum(v) * gWorth / WORTH_LEAST, 1.0) : 1.0;
        if (often < 1.0 && rnd() >= often) continue;
        if (clearToLamp(o, l, max(dist - lampGapOf(pick[t]), 0.01), lampGap1(dist, LAMP_GAP))) { e += v / often; gLit |= 2u; }
    }
    gNear = 0.0;
    return e;
}
// What the lamps give that the title draws one by one ("lampsDrawn"), as its own programs for them have it: what
// stands far off, for what a mirror shows. All that reach this place are added up, there are few; one of them,
// picked by what it gives, is asked whether anything stands before it, for all. (Picked for its own light alone
// the water had dots that came and went.)
float3 drawnLamp(uint at, float3 p, float3 n, out float3 l, out float distance)
{
    uint4 a = world.Load4(at), b = world.Load4(at + 16u), c = world.Load4(at + 32u);
    float3 v = asfloat(a.xyz) - p, axis = asfloat(c.xyz);
    uint2 more = world.Load2(at + 48u);
    b.w &= 3u;
    if (b.w == 2u) v += axis * clamp(-dot(v, axis), -f16tof32(more.y >> 16), f16tof32(more.y >> 16));
    float d2 = dot(v, v), value = window(d2, asfloat(a.w)), r2 = asfloat(c.w);
    distance = sqrt(d2);
    l = v / max(distance, 1e-4);
    value *= saturate(dot(n, l));
    if (!(value > 0.0)) return 0.0;
    float near = gClose + gNear;
    if (b.w == 1u)
    {
        float t = saturate(-dot(l, axis) * f16tof32(more.x) + f16tof32(more.x >> 16)), t2 = t * t;
        value *= t * (t2 * t2 * (3.0 - 2.0 * t2) + t - t2);
    }
    if (b.w == 3u) value *= min(r2 * saturate(-dot(l, axis)) / (d2 + 0.25 * r2 + near), 6.2831853) * INV_PI;
    else value *= r2 / (d2 + near);
    float4 plane = asfloat(world.Load4(at + 64u));
    if (any(plane.xyz != 0.0)) { float x = saturate(dot(p - asfloat(a.xyz), plane.xyz) + plane.w); value *= x * x; }
    return asfloat(b.xyz) * value;
}
// "skin" is what the lamp within a lit figure ("figureAround") gives this place from behind.
float3 drawnLight(float3 p, float3 n, out float3 skin)
{
    uint side = ~gTick & 1u, pick = 0u, within = 0u;
    skin = 0.0;
    if (world.Load(OFF_LOT + 4u + side * 4u) == 0u) return 0.0;
    float3 there = p + gCam.position, l;
    float3 all_ = 0.0;
    float total = 0.0, u = rnd(), dist;
    [loop] for (uint level = 0; level < PEN_LEVELS; level++)
    {
        uint key = penKey(level, int3(floor(there / penWide(level)))), pen = 0u, many = 0u;
        [loop] for (uint k = 0; k < PEN_TRIES; k++)
        {
            uint at = penAt(side, (key + k) % PENS);
            uint2 have = world.Load2(at);
            if (have.x == key) { pen = at; many = have.y; }
            if (have.x == key || have.x == 0u) break;
        }
        float stands = max(float(many) / float(PEN_HELD), 1.0);
        [loop] for (uint j = 0; j < min(many, PEN_HELD); j++)
        {
            uint at = lotAt(side, min(world.Load(pen + 8u + j * 4u), LOTS - 1u));
            float3 e = drawnLamp(at, there, n, l, dist) * stands;
            if (dist < FIGURE_WIDE && dot(n, l) < 0.0 && (world.Load(at + 28u) & 3u) != 2u)
            {
                e = drawnLamp(at, there, -n, l, dist);
                if (all(isfinite(e)) && lum(e) > lum(skin)) { skin = e; within = at; }
                continue;
            }
            float w = lum(e);
            if (!(w > 0.0) || !all(isfinite(e))) continue;
            all_ += e;
            total += w;
            float q = w / total;
            if (u < q) { pick = at; u /= q; } else u = (u - q) / max(1.0 - q, 1e-6);
            u = min(u, 0.99999994);
        }
    }
    if (within)
    {
        drawnLamp(within, there, -n, l, dist);
        float3 lamp = p + l * dist;
        // (Whether a figure is around it is asked once a frame, by the first that needs it: 4 asked, 8 it is.)
        uint said = world.Load(within + 28u);
        if (!(said & 4u))
        {
            said = 4u | (!besideFigure(lamp) && figureAround(lamp) ? 8u : 0u);
            world.InterlockedOr(within + 28u, said);
        }
        if (!(said & 8u) || !onFigure(lamp, -l, dist)) skin = 0.0;
    }
    if (!pick) return 0.0;
    drawnLamp(pick, there, n, l, dist);
    return clearToLamp(p + n * 0.012, l, max(dist - LAMP_GAP, 0.01), -1.0) ? all_ : 0.0;
}
float3 skyLight(float3 d)
{
    float2 at = octEncode(normalize(float3(d.xy, max(d.z, 0.012)))) * float(SKY_N) + rnd2() - 1.0;
    uint2 q = (uint2)clamp(int2(floor(at + 0.5)), 0, int(SKY_N) - 1);
    float3 v = unpackHalf4(world.Load2(OFF_SKY + (q.y * SKY_N + q.x) * 8u)).rgb;
    return d.z >= 0.0 ? v : v * 0.35;
}

// ------------------------------------------------------------ once per frame
// A comparison toggle can keep the allocation. Restarting the tick alone
// leaves spatial keys live and makes old frame numbers valid again. Drop
// their indices and pending sums, keeping this frame's surfaces and lamps.
void forgetRange(uint i, uint first, uint end)
{
    for (uint at = first + i * 16u; at < end; at += CELLS * 16u) world.Store4(at, 0u);
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void forget(uint i : SV_DispatchThreadID)
{
    forgetRange(i, OFF_LIGHT, OFF_GLOW);
    forgetRange(i, OFF_CACHE, OFF_PLACE); // header, keys and requests
    forgetRange(i, OFF_HINT, OFF_HINT_WAY);
    forgetRange(i, OFF_HINT_NEW, OFF_HINTED);
    forgetRange(i, OFF_HINT_CUT, OFF_SEEN + 32u);
    forgetRange(i, OFF_EVEN, OFF_SHORE);
    forgetRange(i, OFF_FAR_HEAD, OFF_FAR_BODY);
    forgetRange(i, OFF_LOT, lotAt(0u, 0u)); // counts and both sets of pens
    if (i != 0u) return;
    // Tick one reads side zero. Zero itself would be a valid previous tick.
    world.Store4(OFF_SLOT + 4096u, 0xffffffffu);
    world.Store2(OFF_FOG, 0xffffffffu);
    world.Store(OFF_CAM + 12u, 0u);
    world.Store(76, world.Load(OFF_FAR + 4u));
    world.Store2(704, 0u);
    world.Store2(120, 0u);
    world.Store3(984, 0u);
    world.Store4(OFF_RAYS + 24u, 0u);
}

[RootSignature(RS)]
[numthreads(64, 1, 1)]
void settings(uint lane : SV_GroupIndex)
{
    [unroll] for (uint page = 0u; page < 16u; page++) world.Store(OFF_SLOT + (lane + 64u * page) * 4u, 0xffffffffu);
    DeviceMemoryBarrierWithGroupSync();
    uint ours = min(world.Load(76), MAX_LAMPS);
    [loop] for (uint o = lane; o < ours; o += 64u) world.Store(OFF_SLOT + (world.Load(OFF_LAMP + o * LAMP_SIZE + 72u) & 1023u) * 4u, o);
    if (lane != 0u) return;
    header();
    world.Store2(104, uint2(asuint(strength), asuint(split)));
    world.Store(380, asuint(cloudAt(0.0)));
    world.Store(OFF_PATH + 392u, mode & 255u);
    world.Store4(OFF_PATH + 464u, world.Load4(OFF_PATH + 440u));
    world.Store(OFF_PATH + 480u, world.Load(OFF_PATH + 456u));
    world.Store4(OFF_PATH + 440u, 0);
    world.Store(OFF_PATH + 456u, 0);
    uint2 sum = world.Load2(704);
    float level = sum.y > 16u ? exp2(float(sum.x) / (256.0 * float(sum.y)) - 24.0) : 0.05;
    // The hints count in steps of how bright the picture was ("gLevel"). By how much such a step is another
    // now: else what they give back on a wall went up and down with whatever else came into the picture.
    float step_ = gLevel * gCam.exposure / max(level * camera(gTick ^ 1u).exposure, 1e-20);
    world.Store4(112, uint4(mode, asuint(farFade), asuint(step_ > 0.01 && step_ < 100.0 ? step_ : 1.0), asuint(level)));
    world.Store2(720, sum);
    world.Store2(704, 0);
    [unroll] for (uint i = 0; i < 4; i++) world.Store4(OFF_CNT + 16u * i, 0);
    // How much of the light around changed since the last frame, lamps that
    // blink or a sun that jumps, decides how long light may be remembered.
    uint2 lamps = world.Load2(984);
    float change = lamps.y > 0u ? float(lamps.x) / float(lamps.y) : 0.0, before = asfloat(world.Load(992));
    // One near lamp that never stops flickering is no reason to forget all the
    // light there is, frame after frame: what counts is more change than usual.
    // Around the lamp itself each cell sees for itself that its light changed.
    float usual = asfloat(world.Load(OFF_CACHE + 64u));
    if (!(usual >= 0.0) || usual > 1.0) usual = 0.0;
    world.Store(OFF_CACHE + 64u, asuint(lerp(usual, change, 1.0 / 24.0)));
    change = max(change - 1.5 * usual, 0.0);
    uint4 sun = world.Load4(48), old = world.Load4(OFF_CACHE + 32u);
    float3 rgb = sun.w ? asfloat(world.Load3(64)) : 0.0, was = old.w ? asfloat(world.Load3(OFF_CACHE + 48u)) : 0.0;
    float most = lum(max(rgb, was)), jump = most > 0.0 ? lum(abs(rgb - was)) / most : 0.0;
    if (sun.w && old.w) jump = max(jump, 8.0 * distance(asfloat(sun.xyz), asfloat(old.xyz)));
    if (jump > 0.05) change = max(change, saturate(jump));
    world.Store4(OFF_CACHE + 32u, sun);
    world.Store3(OFF_CACHE + 48u, asuint(rgb));
    if (!(before >= 0.0) || before > 4.0) before = 0.0;
    change = max(change, before * 0.85);
    world.Store(992, asuint(change));
    world.Store2(984, 0);
    world.Store(996, asuint(clamp(0.5 / max(change, 1e-3), 4.0, 512.0)));
    world.Store4(OFF_CACHE, uint4(0u, 0u, world.Load2(OFF_CACHE)));
    world.Store2(OFF_RAYS, uint2(0u, world.Load(OFF_RAYS)));
    Camera c = camera(gTick), k = camera(gTick ^ 1u);
    float moved = max(length(c.x - k.x) / length(c.x), max(length(c.y - k.y) / length(c.y), length(c.z - k.z) / length(c.z)));
    // How many rays the last frame asked for says nothing of another picture: 0,
    // not known ("waysOf").
    bool other = !(moved < 0.5) || !(distance(c.position, k.position) < 5.0);
    world.Store4(OFF_RAYS + 16u, uint4(0u, 0u, 0u, other ? 0u : world.Load(OFF_RAYS + 24u)));
    world.Store2(OFF_RAYS + 36u, uint2(0u, other ? 0u : world.Load(OFF_RAYS + 36u)));
    // The reference adds up the frames for as long as the camera rests. Its sums lie
    // where the other way keeps its paths and lamps: the first frame after that, or in
    // a picture of another size, starts them anew.
    bool rests = REFERENCE && gTick > 1u && moved < 0.003 && distance(c.position, k.position) < 0.003 && jump <= 0.05;
    world.Store(24, rests ? world.Load(24) + 1u : REFERENCE ? 0u : 0xffffffffu);
}

// ----------------------------------------------------------- the sun's shadow
static uint2 gSize;
static float4 gView8, gView24;
static float3 gView40;
static uint4 gSlots;
// Before the gather, which counts the frame: the tick is the last one's.
void sunHeader()
{
    gTick = world.Load(0);
    gSize = world.Load2(800);
    gView8 = asfloat(world.Load4(816)); gView24 = asfloat(world.Load4(832)); gView40 = asfloat(world.Load3(848));
    gSlots = world.Load4(864);
}
float3 sunRay(uint2 p)
{
    float2 ndc = float2(2.0 * (float(p.x) + 0.5) / float(gSize.x) - 1.0, 1.0 - 2.0 * (float(p.y) + 0.5) / float(gSize.y));
    return float3(gView8.z * ndc.x + gView8.w * ndc.y + gView24.x, gView24.y * ndc.x + gView24.z * ndc.y + gView24.w,
                  gView40.x * ndc.x + gView40.y * ndc.y + gView40.z);
}
float sunDepth(uint2 p)
{
    Texture2D<float4> t = ResourceDescriptorHeap[gSlots.x];
    float d = abs(t.Load(int3(p, 0)).x);
    return d > 0.0 ? gView8.x / ((gView8.y + 1.0) - d) : 0.0;
}
// Hair is only in the picture: the rays' scene has a bare head under it.
bool hair(uint2 p)
{
    uint slot = world.Load(892);
    if (slot == 0u || slot >= 999999u) return false;
    Texture2D<float4> t = ResourceDescriptorHeap[slot];
    return (uint(255.0 * t[p].w) & 31u) == 6u;
}
// The title's number for the kind of matter a pixel is of (5 and 27: what is thin and lets light through), 255 if not known.
uint kindAt(uint2 p)
{
    uint slot = world.Load(892);
    if (slot == 0u || slot >= 999999u) return 255u;
    Texture2D<float4> t = ResourceDescriptorHeap[slot];
    return uint(255.0 * t[p].w) & 31u;
}
float3 sunNormal(uint2 p)
{
    Texture2D<float4> t = ResourceDescriptorHeap[gSlots.y];
    uint3 q = uint3(255.0 * t.Load(int3(p, 0)).yzw);
    return oct24(q.x | (q.y << 8) | (q.z << 16));
}
// How much of a simplified tree is in the way at a place: the title holds its
// picture as the sun sees it. Below 0: not known.
float silhouette(uint instance, float3 p)
{
    uint4 v = world.Load4(OFF_SILH);
    if (v.x == 0u || v.z == 0u || gTick - world.Load(OFF_SILH + 16u) > 2u) return -1.0;
    ByteAddressBuffer kinds = ResourceDescriptorHeap[v.x], rows = ResourceDescriptorHeap[v.z];
    uint kind = ((instance >> 10) & 8191u) * 68u + v.y;
    uint row = ((kinds.Load(kind + 60u) >> 16) + (instance & 1023u)) * 32u + v.w;
    float2 uv = float2(dot(asfloat(rows.Load4(row)), float4(p, 1.0)), dot(asfloat(rows.Load4(row + 16u)), float4(p, 1.0)));
    if (!all(isfinite(uv))) return -1.0;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(viewOf(kinds.Load(kind + 48u)))];
    return t.SampleLevel(wrapLinear, uv, 0.0).y;
}
#define SECONDS farFade // for the sun's rays, which fade nowhere: the time, for the wind
// Each branch swings in its own way, and each leaf trembles by itself: under a tree the
// spots of light open and close one by one. The rays' scene has them all still. So a leaf
// is looked up where it would be hit had it moved: its sheet slides under the ray.
#define BRANCHES 0.034 // metres
#define LEAVES 0.014
#define CALM 0.25       // how much of that there is without any wind to speak of,
#define STORM 3.0       // and where trees lean by
#define LEAN_STORM 0.15 // so many metres, six metres off
static bool gWind = false;
static uint gInstance, gPart;
static float3 gWay;
static float3x4 gPlace;
static float gBlow = 1.0;
// In a light wind they go slowly, in a strong one quickly: one is mixed into the other,
// for a speed that itself changed would make them jump.
float3 flutter(float3 at, uint leaf)
{
    float t = SECONDS, fast = saturate((gBlow - 0.8) / 1.6);
    float3 k = float3(dot(at, float3(4.1, 2.3, 3.2)), dot(at, float3(-2.9, 4.6, -2.2)) + 1.7, dot(at, float3(5.3, -3.9, 4.4)) + 4.1);
    float3 of = lerp(sin(k + t * float3(0.9, 1.7, 2.9)), sin(k.yzx + t * float3(2.3, 3.7, 5.9)), fast);
    float3 w = float3(0.80, 0.50, 0.33) * of.x + float3(-0.55, 0.80, -0.20) * of.y + float3(0.30, -0.50, 0.80) * of.z;
    uint h = hash32(leaf);
    float3 phase = float3(h & 1023u, (h >> 10) & 1023u, h >> 22) * (6.2831853 / 1024.0);
    float3 own = lerp(sin(phase + t * float3(3.1, 4.3, 3.7)), sin(2.0 * phase.zxy + t * float3(9.1, 7.3, 11.3)), 0.35 + 0.65 * fast);
    return (BRANCHES * w + LEAVES * own) * gBlow;
}
float2 blown(uint record, uint prim, float2 bary, float3 p)
{
    uint off = instances1.Load(4u * gInstance);
    if (off >= NOBODY) return bary;
    // (Of what was there before this light was turned on only the direction is kept: it stands still.)
    float3 b, c;
    bool exact;
    if (!keptEdges(off, gPart, prim, b, c, exact) || !exact) return bary;
    float3 u = mul((float3x3)gPlace, b), v = mul((float3x3)gPlace, c), n = cross(u, v);
    float3 w = flutter(p + camera(gTick ^ 1u).position, (prim >> 1) * 0x9e3779b1u ^ record ^ gInstance * 0x85ebca77u);
    // Seen from its edge a sheet would slide without end.
    float area = dot(n, n), k = dot(gWay, n);
    if (!(area > 1e-16)) return bary;
    w -= gWay * (dot(w, n) * k / max(k * k, 0.06 * area));
    float2 by = float2(dot(cross(w, v), n), dot(cross(u, w), n)) / area;
    return all(isfinite(by)) ? bary - by : bary;
}
// The title's own test of shadow casters: only cut-outs let light through.
// Matches pt_sun_shadow.hlsl::SunCandidate: supports packed + typed/unindexed
// TLAS index buffers (dynamic wind-deformed foliage), corner winding swap,
// layered/no-shadow/single-sided cutout flags, and distance-aware crisp mip.
bool solidShadow(uint record, uint prim, float2 bary, uint instance, float3 p, bool front = true, float rayT = 1.0)
{
    uint4 head = recordWord4(record, 0);
    if (head.y & 32u)
    {
        float s = silhouette(instance, p), cutoff = asfloat(recordWord(record, 84));
        return s >= 0.0 && s >= cutoff;
    }
    if (head.x & SEE_THROUGH) return false;
    bool leaf = (head.x & 7u) == 3u;
    if (!leaf)
    {
        if (!cutOut(head.x, record)) return true;
        if ((head.x & 0x200u) != 0u || (!front && (head.x & 0x100u) == 0u)) return false;
        return holeless(head.w, record, prim, bary);
    }
    // Trees far off as the eye sees them: the ones above cast their shade.
    uint leaf_ = viewOf(recordWord(record, 52));
    if (leaf_ == 0u || NO_VIEW(leaf_)) return false;
    float cutoff = asfloat(recordWord(record, 84));
    if (!(cutoff > 0.0)) return true;
    if (gWind) bary = blown(record, prim, bary, p);
    uint3 v = recordCorners(record, head.w, head.y, prim);
    float2 a, b, c;
    texcoords(viewOf(recordWord(record, 16)), v, a, b, c);
    float2 uv = a + (b - a) * bary.x + (c - a) * bary.y;
    if (!all(isfinite(uv))) return false;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(leaf_)];
    uint wide, high;
    t.GetDimensions(wide, high);
    if (CRISP_CARDS)
    {
        float coarsest = max(log2(float(min(wide, high))) - 6.0, 0.0);
        float mip = min(max(log2(max(rayT, 0.1) * 0.00925) + 7.0, 0.0), coarsest);
        return t.SampleLevel(wrapLinear, frac(cardUV(uv, record)), mip).w >= cutoff;
    }
    float4 atlas = asfloat(recordWord4(record, 68));
    uv = uv * atlas.xy + atlas.zw;
    return t.SampleLevel(wrapLinear, uv, max(wide, high) > 512u ? log2(float(max(wide, high))) - 7.75 : 0.0).w >= max(cutoff, 0.05);
}
// Distance to the first thing on the way, or a negative number.
static uint gBlocker; // its material record
static uint gPrim;    // its triangle, and where on it
static float2 gBary;
static bool gInside;  // whether that is the inside of a shell around where the way starts
static bool gSolid = false; // trees do not count
static bool gTree;    // whether it is a leaf, or the wood of something with leaves
// A tree is one thing in the rays' scene, its wood beside its leaves.
bool ofTree(uint first, uint which)
{
    [loop] for (uint k = 0; k < which + 3u && k < 8u; k++) if (ofLeaves((first + k) * 116u)) return true;
    return false;
}
float block(uint which, uint mask, float3 o, float3 d, float tmin, float tmax, uint flags = RAY_FLAG_NONE)
{
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<TRIANGLES> q;
    if (which) q.TraceRayInline(scene1, flags, mask, r);
    else q.TraceRayInline(scene, RAY_FLAG_CULL_BACK_FACING_TRIANGLES, mask, r);
    uint n = 0;
    while (q.Proceed())
    {
        if (++n > 64u) { q.Abort(); break; }
        if (A_TRIANGLE(q))
        {
            uint record = ((q.CandidateInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CandidateGeometryIndex()) * 116u;
            if (gSolid && ofTree(q.CandidateInstanceContributionToHitGroupIndex() & 0xffffffu, q.CandidateGeometryIndex())) continue;
            if (gWind) { gInstance = q.CandidateInstanceIndex(); gPart = q.CandidateGeometryIndex(); gPlace = q.CandidateObjectToWorld3x4(); gWay = d; }
            float candT = q.CandidateTriangleRayT();
            if (solidShadow(record, q.CandidatePrimitiveIndex(), q.CandidateTriangleBarycentrics(), q.CandidateInstanceID(), o + d * candT, q.CandidateTriangleFrontFace(), candT)) q.CommitNonOpaqueTriangleHit();
        }
    }
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return -1.0;
    gBlocker = ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u;
    gPrim = q.CommittedPrimitiveIndex(); gBary = q.CommittedTriangleBarycentrics();
    gInside = which && inShell(q.CommittedTriangleFrontFace(), q.CommittedRayT(), gBlocker);
    gTree = which && ofTree(q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu, q.CommittedGeometryIndex());
    return q.CommittedRayT();
}
// Whether what is in the way, of a tree, is its trunk: its texture has no hole there far and wide.
bool ofWood()
{
    uint4 head = recordWord4(gBlocker, 0);
    if (head.y & 32u) return false;
    if ((head.x & 7u) != 3u) return true;
    uint view = viewOf(recordWord(gBlocker, 52));
    if (view == 0u || NO_VIEW(view)) return false;
    uint3 v = recordCorners(gBlocker, head.w, head.y, gPrim);
    float2 a, b, c;
    texcoords(viewOf(recordWord(gBlocker, 16)), v, a, b, c);
    float2 uv = a + (b - a) * gBary.x + (c - a) * gBary.y;
    float4 xform = asfloat(recordWord4(gBlocker, 68));
    uv = uv * xform.xy + xform.zw;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(view)];
    uint wide, high;
    t.GetDimensions(wide, high);
    return t.SampleLevel(wrapLinear, uv, max(log2(float(max(wide, high))) - 5.0, 0.0)).w > 0.97;
}
bool isPerson() { return (recordWord(gBlocker, 0) & 7u) == 1u; }
// What is known of a shadow by what casts it: 1 all, 0.8 leaves, 0.6 a tree so
// far off that the rays' scene has it as a solid lump without holes.
float castBy()
{
    uint4 head = recordWord4(gBlocker, 0);
    if (head.y & 32u) return 0.8;
    if ((head.x & 7u) != 3u) return 1.0;
    uint leaf_ = viewOf(recordWord(gBlocker, 52));
    return leaf_ == 0u || NO_VIEW(leaf_) ? 0.6 : 0.8;
}
// Things in the rays' scene are simpler than in the picture: they stand a
// little before or behind it. How far before the pixel its rays must start to
// be outside, whether it belongs to somebody, and whether the rays' scene has
// this surface at all: they start right on it then, and what touches the
// ground is dark where it does.
struct Outer { float before; bool person, found, front; };
#define OUTER_FAR 0.499 // what "packOuter" has room for
// Between the eye and what the picture shows there is nothing. A sheet that the
// rays' scene has there with its face to the surface, and as it lies, is not
// real: the back of a simplified wall, that came to lie before the wall as it is
// drawn. From behind it all would be black. The rays start before the sheet
// then, straight out from the surface.
#define PHANTOM 0.4
Hit phantom(float3 p, float3 back, float reach_)
{
    HitMesh mesh;
    Hit h = intersect1(0u, p, back, 0.0, reach_, mesh);
    if (SECOND)
    {
        HitMesh otherMesh;
        Hit other = intersect1(1u, p, back, 0.0, h.kind ? h.t : reach_, otherMesh);
        if (other.kind) { h = other; mesh = otherMesh; }
    }
    return withGeometry(h, mesh, p, back);
}
// Which pixel the start of a ray is looked for, and by which of the two depths:
// the sun's pass comes before the paths have theirs.
static uint2 gHere;
static bool gBySun = false;
float3 drawnAt(uint2 q)
{
    if (gBySun) return sunRay(q) * sunDepth(q);
    return viewRay(q) * asfloat(world.Load(OFF_FG + (q.y * gFull.x + q.x) * 16u));
}
// What stands before a surface is a real thing if it is drawn right beside: a shirt
// on a wall, a little larger for the rays than in the picture, so that the wall
// next to it lies behind it for them. That is its shade. A false sheet shows nowhere.
// ("gap": how far before the surface it is, "deep": how far from the eye.)
bool drawnBeside(float3 p, float3 n, float gap, float deep)
{
    uint2 size = gBySun ? gSize : gFull;
    float pixels = float(size.y) / max(2.0 * deep * length(gBySun ? float3(gView8.w, gView24.z, gView40.y) : gCam.y), 1e-3), least = max(0.5 * gap, 0.004 + 0.001 * deep);
    [loop] for (uint i = 0; i < 18u; i++)
    {
        float a = 1.04719755 * float(i) + 0.35 * float(i / 6u), r = max((i < 6u ? 0.012 : i < 12u ? 0.03 : 0.06) * pixels, 1.0 + float(i / 6u));
        int2 q = int2(gHere) + int2(round(float2(cos(a), sin(a)) * r));
        if (any(q < 0) || any(q >= int2(size))) continue;
        float3 to = drawnAt(uint2(q)) - p;
        float high = dot(to, n);
        if (high > least && high < gap + 0.4 && dot(to, to) < 4.0 * (gap + 0.4) * (gap + 0.4)) return true;
    }
    return false;
}
// How far before the pixel the rays' scene has the surface itself, or -1.
float surfaceAt(float3 p, float3 back, float z, float near)
{
    float e = 0.03 + 0.0015 * z, ahead = min(e, 0.5 * near);
    Hit h = phantom(p + back * ahead, -back, ahead + e);
    return h.kind ? max(ahead - h.t, 0.0) : -1.0;
}
void beforeAll(inout Outer o, float3 p, float3 n, float3 back, float z)
{
    if (o.person || z > 150.0) return;
    float begin = o.before + 0.004 + 0.0004 * z;
    float3 from = p + back * begin, t, k;
    Hit h = phantom(from, back, min(PHANTOM / max(dot(n, back), 0.02), 4.0));
    if (!h.kind || !h.shaped || dot(n, h.normal) > -0.6) return;
    uint4 head = recordWord4(h.record, 0);
    uint family = head.x & 7u;
    // People and leaves are never where they are drawn; those are no walls.
    if (family == 1u || family == 3u || cutOut(head.x, h.record)) return;
    float steep = -dot(back, h.normal), gap = (begin + h.t) * steep;
    if (gap > PHANTOM || steep < 0.01) return;
    // It is broad: right beside it goes on. The edge of a post that is a
    // little thicker for the rays than drawn does not, and keeps its shade.
    frame(back, t, k);
    uint u = hash32(asuint(p.x) ^ hash32(asuint(p.y) ^ hash32(asuint(p.z) + gTick * 0x9e3779b9u)));
    float a = 6.2831853 * float(u >> 8) / 16777216.0;
    float3 aside = (t * cos(a) + k * sin(a)) * ((0.06 + 0.002 * z) * max(steep, 0.2));
    float where = h.t - dot(aside, h.normal) / dot(back, h.normal);
    if (where <= 0.0) aside = -aside, where = 2.0 * h.t - where;
    Hit next = phantom(from + aside, back, where + 0.1 / steep);
    if (!next.kind || abs(next.t - where) * steep > 0.03) return;
    if (drawnBeside(p, n, gap, z))
    {
        float at = surfaceAt(p, back, z, begin + h.t);
        if (at >= 0.0) { o.before = at; o.found = true; }
        return;
    }
    o.before = min(gap, OUTER_FAR);
    o.found = false;
    o.front = true;
}
Outer outsideNear(float3 p, float3 back, float z)
{
    Outer o = (Outer)0;
    if (!SECOND || z > 40.0) return o;
    float r = 0.1 + 0.001 * z, t = block(1u, 218u, p + back * r, -back, 0.0, 2.0 * r);
    o.person = t >= 0.0 && isPerson();
    if (!o.person)
    {
        float g = block(0u, 218u, p + back * r, -back, 0.0, t >= 0.0 ? t : 2.0 * r);
        if (g >= 0.0) t = g;
    }
    if (t < 0.0) return o;
    float before = r - t;
    o.found = o.person || abs(before) < 0.03 + 0.0015 * z;
    if (o.found) o.before = max(before, 0.0);
    return o;
}
Outer outside(float3 p, float3 n, float3 back, float z)
{
    Outer o = outsideNear(p, back, z);
    beforeAll(o, p, n, back, z);
    return o;
}
// Whether a way that starts right behind a surface lies inside of something
// solid: marble and the like let light through as leaves do, but behind a wall
// or a floor it is dark. It leaves such a thing through a face that looks away.
#define SHEET 0.15
// Where a way leaves something solid it is in, through a face that looks away
// (below 0: nowhere, or that thing lets light through anyhow).
float leaves_(float3 o, float3 d, float tmin, float tmax)
{
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_FRONT_FACING_TRIANGLES | RAY_FLAG_CULL_NON_OPAQUE> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 218u, r);
    q.Proceed();
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return -1.0;
    uint record = ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u;
    uint2 head = recordWord4(record, 0).xy;
    return (head.x & 7u) != 3u && !(head.x & SEE_THROUGH) && !(head.y & 32u) ? q.CommittedRayT() : -1.0;
}
// "met": where the way meets the next thing, if it does before "tmax".
bool buried(float3 o, float3 d, float tmin, float tmax, bool met)
{
    float t = leaves_(o, d, tmin, tmax);
    if (t < 0.0) return false;
    // A curtain with a front and a back is no wall: a sheet that is soon left,
    // with air behind it. A slab that lies on something, or in it, stays dark.
    if (t > SHEET || (met && tmax - t < 0.03)) return true;
    return leaves_(o, d, t + 0.003, tmax) >= 0.0;
}
// How far up the floor is, for a way that starts under it (0: it does not). What stands on the
// ground has its foot a little deep in that of the rays' scene, and a way down from there left
// the world from below: the sky came into rooms, a bright rim around all that stands on a floor.
// The first face on the way up has to be a back: under a plate it is its front.
float underFloor(float3 o, float sole)
{
    RayDesc r = { o, 0.0, float3(0.0, 0.0, 1.0), sole };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_NON_OPAQUE> q;
    float up = 0.0;
    // The rooms around the player are in the second scene alone.
    [loop] for (uint which = 0; which < (SECOND ? 2u : 1u); which++)
    {
        if (which) q.TraceRayInline(scene1, RAY_FLAG_NONE, 218u, r);
        else q.TraceRayInline(scene, RAY_FLAG_NONE, FOR_LIGHT, r);
        q.Proceed();
        if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) continue;
        r.TMax = q.CommittedRayT();
        uint2 head = recordWord4(((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u, 0).xy;
        up = !q.CommittedTriangleFrontFace() && (head.x & 7u) != 3u && !(head.x & SEE_THROUGH) && !(head.y & 32u) ? max(r.TMax, 1e-4) : 0.0;
    }
    return up;
}
// "beyond", for a way down that may start under a floor, no more than "sole" of it: if it met
// nothing, or a room below, once more from above the floor. "face": which way the place faces.
// The floor is looked for a little before it: there it lies free, and before a curtain, whose
// folds are none, or what hangs from a ceiling, there is air. "lift": centimetres "o" went up.
#define SOLE 0.145
Hit fromFloor(inout float3 o, float3 d, float3 face, float tmin, float tmax, float sole, out uint lift)
{
    Hit h;
    lift = 0u;
    [loop] for (uint k = 0; k < 2u; k++)
    {
        h = beyond(o, d, tmin, tmax);
        if (k || sole <= 0.0 || d.z >= 0.0 || (h.kind && h.t * d.z > -2.0)) break;
        float up = underFloor(o + face * 0.05, sole);
        if (up <= 0.0) break;
        lift = uint(ceil((up + 0.004) * 100.0)); // (15 at most: "loadHit")
        o.z += float(lift) * 0.01;
    }
    return h;
}
// Whether something solid lies right where a leaf is drawn: moss or dirt on a wall, a
// ceiling or a door, that the title has for leaves too. A real leaf has itself there in
// the rays' scene, or nothing; the wood of its own plant does not count.
bool grownOn(float3 p, float3 n, float near)
{
    RayDesc r = { p + n * near, 0.0, -n, 2.0 * near };
    RayQuery<TRIANGLES | RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_CULL_NON_OPAQUE> q;
    // The rooms around the player are in the second scene alone.
    [loop] for (uint which = 0; which < (SECOND ? 2u : 1u); which++)
    {
        if (which) q.TraceRayInline(scene1, RAY_FLAG_NONE, 218u, r);
        else q.TraceRayInline(scene, RAY_FLAG_NONE, 218u, r);
        q.Proceed();
        if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) continue;
        uint first = q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu, part = q.CommittedGeometryIndex(), record = (first + part) * 116u, head = recordWord(record, 0);
        if (!ofLeaves(record) && (head & 7u) != 1u && !(head & SEE_THROUGH) && !ofTree(first, part)) return true;
    }
    return false;
}
float3 startOf(Outer o, float3 p, float3 n, float3 back, float z)
{
    // (Normal maps lean: a little more than the way straight out.)
    if (o.front) return p + n * (1.2 * o.before + 0.006 + 0.001 * z);
    if (!o.found || o.person) return p + n * (0.008 + 0.0014 * z) + back * (o.before + 0.006 + 0.0012 * z);
    // Straight out from a table, right under the rounded foot of a can, a start lay within the can: its
    // rays met nothing but backs, which do not count, and a bright line ran between it and its shade.
    // Only the way to the eye is known to be free, by the ray that found the surface ("outsideNear"): the
    // start goes up along it, and straight out for no more than that way lacks where it is flat. Close by
    // it goes less high, as the title's own (a four hundredth of the distance), but by as much
    // more as the rays' surface lies off the one drawn: rough plaster needs that.
    float leans = saturate(dot(n, back)), high = min(0.003 + 0.0006 * z + (0.002 + 0.0004 * z) * leans, max(0.0015, 0.0025 * z) + o.before);
    float along = min(high / max(leans, 0.001), 3.0 * high);
    return p + back * (o.before + along) + n * (high - along * leans);
}
// Whether a building is in the way: any will do. The title asks for 0xA0: with the
// plain shapes that only stand for things far off in its own shadows there (0x20).
// Near by they are in nobody's way, a plate over a terrace; and far off its shade
// counts beside ours anyhow ("sunCompose").
float building(float3 o, float3 d, float tmin, float tmax)
{
    RayDesc r = { o, tmin, d, tmax };
    RayQuery<TRIANGLES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_CULL_BACK_FACING_TRIANGLES> q;
    q.TraceRayInline(scene, RAY_FLAG_NONE, 0x80u, r);
    uint n = 0;
    while (q.Proceed())
    {
        if (++n > 64u) { q.Abort(); break; }
        if (A_TRIANGLE(q))
        {
            uint record = ((q.CandidateInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CandidateGeometryIndex()) * 116u;
            float candT = q.CandidateTriangleRayT();
            if (solidShadow(record, q.CandidatePrimitiveIndex(), q.CandidateTriangleBarycentrics(), q.CandidateInstanceID(), o + d * candT, q.CandidateTriangleFrontFace(), candT)) q.CommitNonOpaqueTriangleHit();
        }
    }
    if (q.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return -1.0;
    gBlocker = ((q.CommittedInstanceContributionToHitGroupIndex() & 0xffffffu) + q.CommittedGeometryIndex()) * 116u;
    return q.CommittedRayT();
}
// What "outside" found is kept beside the sun, for the passes after it.
uint packOuter(Outer o)
{
    return 0x80000000u | (o.person || o.front ? 0x40000000u : 0u) | (o.found ? 0x20000000u : 0u) | min(uint(o.before * 16384.0), 8191u) << 16;
}
bool unpackOuter(uint v, out Outer o)
{
    o.before = float((v >> 16) & 8191u) / 16384.0; o.found = (v & 0x20000000u) != 0u; o.person = (v & 0x40000000u) != 0u && o.found; o.front = (v & 0x40000000u) != 0u && !o.found;
    return (v & 0x80000000u) != 0u;
}
// Whether the picture shows something there that the rays' scene has not.
bool absent(uint v) { return (v >> 29) == 4u; }
#define WOOD 0.714 // the trunk of a tree: as leaves, but no light goes through
// Bit 0 the sun, 1 to 3 what is in its way ("castBy"), 8 to 15 the title's own
// mask before ours lay over it.
// Bits 4 to 7: how far off the tree in the way is, 0 for no tree.
uint packSun(float sun, float cast) { return uint(sun > 0.5) | uint(round(saturate(cast) * 7.0)) << 1; }
uint packTree(float t) { return clamp(uint(2.0 * log2(max(t, 0.7) / 0.7) + 1.5), 1u, 15u) << 4; }
float treeAt(uint v) { uint k = (v >> 4) & 15u; return k ? 0.7 * exp2(0.5 * float(k - 1u)) : 0.0; }
float2 unpackSun(uint v) { return float2(v & 1u, float((v >> 1) & 7u) / 7.0); }

#define SUN_DISC 0.0047
// Two rotated interleaved gradients, advanced by the R2 vector each frame.
// Use full pixel coordinates and wrap the temporal phase in integer space.
float2 sunSample(uint2 p, uint2 shift)
{
    if (shades == 0u) return evenly(p, gTick, shift);
    float2 q = float2(p);
    float2 phase = frac(52.9829189 * frac(float2(dot(q, float2(0.06711056, 0.00583715)),
                                                 dot(q, float2(-0.00583715, 0.06711056)))));
    uint2 step_ = gTick * uint2(3242174889u, 2447445414u) + shift;
    return frac(phase + float2(step_ >> 8u) * (1.0 / 16777216.0));
}
// Whose shade it is, in the sun's two passes. The rays' alone ("fine" at 0), or no light
// where the title's own mask has less than one part of that. The title's is drawn from
// other shapes, at another edge: where both have the shade of one thing it is seen twice.
// Then what may be the title's all the same, each by a bit of "trees": people (4), what
// the rays' scene has not (8); and no search in the picture for such things (16).
// All that is for comparing alone: SUN_ASKED has it, else the card is not asked it for every pixel.
#ifdef SUN_ASKED
#define ALONE (!(asfloat(bounces) >= 1.0))
#define TREES (samples & 3u)
#define PEOPLE_THEIRS (samples & 4u)
#define ABSENT_THEIRS (samples & 8u)
#define NO_SEARCH (samples & 16u)
#define NO_FAR (samples & 32u)
#define MOVING (!(samples & 64u))
#define LEANING (samples & 64u)
#else
#define ALONE true
#define TREES 1u
#define PEOPLE_THEIRS false
#define ABSENT_THEIRS false
#define NO_SEARCH false
#define NO_FAR false
#define MOVING true
#define LEANING false
#endif
#define FAR_FROM 40.0 // metres: how far the picture is searched for what the rays' scene has not

// Whether the title's own mask lets light through somewhere around: under a
// tree the sun's disc reaches a little into what a sharp shadow has all dark.
bool lightBeside(RWTexture2D<float4> mask, int2 id)
{
    static const int2 around[12] = { int2(6, 2), int2(-2, 6), int2(-6, -2), int2(2, -6), int2(14, -9), int2(9, 14), int2(-14, 9), int2(-9, -14), int2(30, 8), int2(-8, 30), int2(-30, -8), int2(8, -30) };
    [loop] for (uint k = 0; k < 12u; k++)
    {
        int2 q = id + around[k];
        if (all(q >= 0) && all(q < int2(gSize)) && mask[uint2(q)].x > 0.1) return true;
    }
    return false;
}

// Trees stand still in the rays' scene; in the picture and in the title's own shade
// they lean in the wind, each in its own way. Our shade is of our rays alone, but by
// how much it is off is seen beside the title's: that is measured, square by square of
// the ground, and the way to the trees leans by as much ("lean", "learn").
void across(float3 s, out float3 side, out float3 up)
{
    side = normalize(cross(abs(s.z) < 0.9 ? float3(0, 0, 1) : float3(1, 0, 0), s)); up = cross(s, side);
}
// And how hard the wind blows there: the title bends its trees and swings their branches
// by one and the same strength, so how far they lean says how much they move.
float3 leanAt(float3 at)
{
    float2 c = at.xy / SWAY_M - 0.5, f = frac(c);
    float3 sum = 0.0;
    int2 i = int2(floor(c));
    float total = 0.0;
    [unroll] for (int k = 0; k < 4; k++)
    {
        int2 q = i + int2(k & 1, k >> 1);
        uint4 v = world.Load4(swayAt(q));
        if (v.x != swayTag(q)) continue;
        float hard = asfloat(world.Load(swayAt(q) + 28u));
        float w = ((k & 1) ? f.x : 1.0 - f.x) * ((k >> 1) ? f.y : 1.0 - f.y);
        sum += float3(asfloat(v.zw), hard) * w; total += w;
    }
    return total > 0.0 && all(isfinite(sum)) ? sum / total : 0.0;
}
// The title's picture of what casts a shade ("OFF_CASTERS"), around the way from a place to the
// sun: where in it, how many of its squares a metre is, how deep that place lies, what a metre
// of depth is, how wide a square is. False where that picture does not reach.
struct Casts { uint slot, part; float2 at, squares, lowest, most; float deep, metre, grain; };
// Four pictures, each some five times coarser than the one within it. Towards the edge of one the
// next is taken by chance, the more often the nearer the edge: a shade grew sharp at a stroke, at a
// line on the wall, as one walked up to it.
bool castsAt(float3 p, float dice, out Casts k)
{
    k = (Casts)0;
    uint4 head = world.Load4(OFF_CASTERS);
    if (head.x >= 999999u || gTick - head.y > 1u) return false;
    float3 at = asfloat(world.Load3(OFF_CASTERS + 16u)) * p.x + asfloat(world.Load3(OFF_CASTERS + 32u)) * p.y + asfloat(world.Load3(OFF_CASTERS + 48u)) * p.z;
    [loop] for (uint i = 0; i < 4u; i++)
    {
        float3 scale = asfloat(world.Load3(OFF_CASTERS + 64u + 16u * i)), c = scale * at + asfloat(world.Load3(OFF_CASTERS + 128u + 16u * i));
        float side = max(abs(c.x), abs(c.y));
        if (!(side < 0.49) || !(abs(scale.z) > 1e-9)) continue;
        // Behind the last depth of a picture its empty squares would be in the way of everything.
        if (!(c.z < 1.0)) continue;
        if (i < 3u && side > lerp(i < 2u ? 0.27 : 0.41, 0.49, dice)) continue;
        Texture2D<float4> t = ResourceDescriptorHeap[head.x];
        float2 size;
        t.GetDimensions(size.x, size.y);
        size.y *= 0.25;
        k.slot = head.x; k.part = i;
        k.lowest = float2(0.0, float(i) * size.y);
        k.most = k.lowest + size - 1.0;
        k.at = k.lowest + (c.xy + 0.5) * size - 0.5;
        k.squares = scale.xy * size;
        k.deep = c.z; k.metre = scale.z; k.grain = 1.0 / abs(k.squares.x);
        return true;
    }
    return false;
}
// How far before that place, in metres, it has something, so many of its squares beside.
float castBefore(Casts k, float2 beside)
{
    Texture2D<float4> t = ResourceDescriptorHeap[k.slot];
    return (k.deep - t.Load(int3(int2(clamp(round(k.at + beside), k.lowest, k.most)), 0)).x) / k.metre;
}
// How much of the sun is seen from there. The sun is no point: sixteen ways to its disc, each
// followed into that picture. A way is the farther aside the farther it has gone, so it is looked
// where the last thing in the way was found, then as far off as what lies there: it is in the way
// if it is about where it was looked for. Every branch has the edge of its own distance that way.
// The picture has the highest thing alone: where two hide one another, each found where the other
// was looked for, the lower one goes on underneath (the sun came through awnings under a palm).
// (One way only was black or white, and before the picture was made clean of that a branch in the
// wind was elsewhere: its shade had neither gaps nor tips.)
#define CAST_WAYS 16u
#define CAST_SURE 6u
#define CAST_FAR 60.0
#define CAST_CLEAR 25.0 // metres
// Nearer than this to its shade, in metres, what the rays do not find is not taken from that picture:
// chairs and posts, that both have, had two shades side by side.
#ifndef CAST_OWN
#define CAST_OWN 2.0
#endif
#ifndef PLANT_LIGHT
#define PLANT_LIGHT 0.99
#endif
// The coarser pictures have a branch full where the finest shows every leaf and the gaps between: far
// off its shade was black, near by grey, as light as it is. Measured on one palm that both had at a
// time: where the coarse one says full, a fifth of the sun goes through. The trunk is full in both.
#define LEAF_GAPS 0.2
static float gCastAt = 0.0; // how far off the last thing was that it found in the way
float castPast(Casts k, float far, float least, float2 turn, float2 grid, bool leaves)
{
    float tree = far, gaps = leaves ? LEAF_GAPS * smoothstep(0.01, 0.03, k.grain) * (1.0 - smoothstep(0.08, 0.16, k.grain)) : 0.0, through = 0.0;
    float first = castBefore(k, 0.0);
    far = first > least ? min(first, CAST_FAR) : clamp(far, 1.0, CAST_FAR);
    bool shut = first > least;
    uint seen = 0u, opens = 0u;
    [loop] for (uint j = 0; j < CAST_WAYS; j++)
    {
        // Six ways all over the disc and the middle say the same: so do the others.
        if (j == CAST_SURE && (shut ? opens == 0u : opens == j)) break;
        uint i = (j * 5u) % CAST_WAYS;
        seen++;
        float2 way;
        sincos(2.3999632 * float(i) + 6.2831853 * turn.x, way.y, way.x);
        way *= SUN_DISC * sqrt((float(i) + turn.y) / float(CAST_WAYS));
        float2 beside = frac(grid + float(i) * float2(0.7548777, 0.5698403)) - 0.5;
        float wide = length(way), look = far;
        bool there = false, open = false;
        [loop] for (uint m = 0; m < 2u && !there && !open; m++)
        {
            float found = castBefore(k, beside + way * look * k.squares);
            open = !(found > least);
            there = !open && abs(found - look) * wide <= 0.5 * k.grain + 0.25 * wide;
            if (!open) look = min(found, CAST_FAR);
        }
        if (there) far = look;
        // (What is as far off as the tree: an awning before it is no leaf.)
        if (there && look > 0.5 * tree && look < 2.0 * tree) through += gaps;
        if (open) opens++;
    }
    gCastAt = far;
    return (float(opens) + through) / float(seen);
}
// Whether nothing at all is in the way, there and as far around as the sun's disc is wide so far off.
bool castClear(Casts k, float least, float2 turn, float2 grid)
{
    static const float2 to[CAST_SURE] = { float2(1.000000, 0.000000), float2(0.843755, -0.536728), float2(0.423846, -0.905734), float2(-0.128511, -0.991708), float2(-0.984714, -0.174182), float2(-0.924345, 0.381557) };
    float2 a; sincos(6.2831853 * turn.x, a.y, a.x);
    float most = castBefore(k, 0.0);
    // (All at once, not one after the other: that is most of what they cost.)
    [unroll] for (uint j = 0; j < CAST_SURE; j++)
    {
        uint i = (j * 5u) % CAST_WAYS;
        float2 way = float2(to[j].x * a.x - to[j].y * a.y, to[j].x * a.y + to[j].y * a.x) * (SUN_DISC * CAST_CLEAR * sqrt((float(i) + turn.y) / float(CAST_WAYS)));
        most = max(most, castBefore(k, frac(grid + float(i) * float2(0.7548777, 0.5698403)) - 0.5 + way * k.squares));
    }
    return !(most > least);
}
// Whether that picture has something about as far off as that tree, around where a ray met it: the
// farther off, the farther the wind may have it from there. Plants on the walls of a building are not
// drawn into the coarser ones: what a ray met of them had no shade.
bool castKnown(Casts k, float tree, float least, float turn)
{
    float wide = clamp(0.5 * tree + 0.8, 1.5, 4.0);
    [loop] for (uint i = 0; i < 12u; i++)
    {
        float2 to; sincos(2.3999632 * float(i) + 6.2831853 * turn, to.x, to.y);
        float found = castBefore(k, to * (wide * sqrt((float(i) + 0.5) / 12.0)) * k.squares);
        if (found > least && found > 0.4 * tree && found < 2.5 * tree) return true;
    }
    return false;
}
// Whether the rays' scene has something where that picture has what is in the way of the sun: around
// that place, at right angles to the way, as far as the two may have one thing apart. (Not as far as the
// ground the shade falls on.) A hedge, plants in a pot and what hangs from a stand are drawn and cast a
// shade there, but no ray ever meets them.
#define CAST_APART 0.12 // metres
bool castMet(float3 p, float3 n, float3 s, float far, float turn)
{
    float room = min(CAST_APART, 0.7 * far * dot(s, n)), along = min(CAST_APART, 0.3 * far);
    if (!(room > 0.0)) return false; // turned away from the sun
    float3 side, up, at = p + s * far;
    across(s, side, up);
    // Two across the way, and one on each side of it that goes along: those across run beside the top of a
    // table or a cloth in the sun, that is as good as nothing seen from its edge.
    [loop] for (uint i = 0; i < 4u; i++)
    {
        float2 to; sincos(1.5707963 * (float(i < 2u ? i : 2u * i) + turn), to.x, to.y);
        float3 d = side * to.x + up * to.y;
        RayDesc r = { at - d * room, 0.0, d, 2.0 * room };
        // (Half as far aside: lower, they met the ground that the shade falls on.)
        if (i >= 2u) { r.Origin = at + d * (0.5 * room) - s * along; r.Direction = s; r.TMax = 2.0 * along; }
        RayQuery<TRIANGLES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_FORCE_OPAQUE> q;
        [loop] for (uint which = 0; which < (SECOND ? 2u : 1u); which++)
        {
            if (which) q.TraceRayInline(scene, RAY_FLAG_NONE, 0x80u, r);
            else if (SECOND) q.TraceRayInline(scene1, RAY_FLAG_NONE, 0xE5u, r);
            else q.TraceRayInline(scene, RAY_FLAG_NONE, 0x80u, r);
            q.Proceed();
            if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) return true;
        }
    }
    return false;
}
// Power lines are in the title's picture of what casts a shade, but in dashes a square wide, and not in
// the rays' scene at all: searched as above, three quarters of their shade were lost. How far off the
// highest such thing is, there or a hand's breadth around, more than some metres up; 0 for none.
#define WIRE_UP 4.0 // metres
#define WIRE_WAYS 24u
float wireOver(float3 p, float least, float2 turn, float2 grid)
{
    Casts k;
    if (!castsAt(p, 1.0, k)) return 0.0;
    float most = castBefore(k, 0.0), wide = max(SUN_DISC * CAST_CLEAR * abs(k.squares.x), 1.5);
    [loop] for (uint i = 0; i < WIRE_WAYS; i++)
    {
        float2 to; sincos(2.3999632 * float(i) + 6.2831853 * turn.x, to.y, to.x);
        most = max(most, castBefore(k, frac(grid + float(i) * float2(0.7548777, 0.5698403)) - 0.5 + to * (wide * sqrt((float(i) + turn.y) / float(WIRE_WAYS)))));
    }
    return most > max(least, WIRE_UP) ? min(most, CAST_FAR) : 0.0;
}
// Whether the shade here, or a hand's breadth away, is a trunk's.
bool woodNear(uint2 id, float z)
{
    float wide = min(0.2 / max(z * length(sunRay(id + uint2(1, 0)) - sunRay(id)), 1e-5), 60.0);
    [loop] for (uint a = 0; a < 5u; a++)
    {
        float2 to = 0.0;
        if (a) sincos(1.5707963 * float(a), to.x, to.y);
        int2 q = int2(id) + int2(round(to * wide));
        if (any(q < 0) || any(q >= int2(gSize))) continue;
        uint v = world.Load(OFF_SUN + (uint(q.y) * gSize.x + uint(q.x)) * 4u);
        if (treeAt(v) > 0.0 && ((v >> 1) & 7u) == 5u) return true;
    }
    return false;
}
// Whether the title has some shade here or around.
bool shadeBeside(RWTexture2D<float4> mask, int2 id)
{
    static const int2 around[9] = { int2(0, 0), int2(6, 2), int2(-2, 6), int2(-6, -2), int2(2, -6), int2(22, -14), int2(14, 22), int2(-22, 14), int2(-14, -22) };
    [loop] for (uint k = 0; k < 9u; k++)
    {
        int2 q = id + around[k];
        if (all(q >= 0) && all(q < int2(gSize)) && mask[uint2(q)].x < 0.95) return true;
    }
    return false;
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void sunTrace(uint3 id : SV_DispatchThreadID)
{
    sunHeader();
    // Fewer groups than the picture has (another size than the last frame's): the
    // title's shadows stay, and the paths ask for the sun themselves.
    bool part = any(uint2(picks & 65535u, picks >> 16) * 8u < gSize);
    bool ours = strength > 0.0;
    if (all(id.xy == 0u)) world.Store(OFF_SLOT + 4112u, part || !ours ? 0u : gTick);
    if (part || any(id.xy >= gSize) || gSize.x * gSize.y > PIXELS) return;
    uint index = id.y * gSize.x + id.x;
    float z = sunDepth(id.xy);
    RWTexture2D<float4> mask = ResourceDescriptorHeap[gSlots.z];
    float had = mask[id.xy].x;
    uint aside = uint(round(saturate(had) * 255.0)) << 8;
    // With the title's shadows alone, those are what the rest goes by: plants, the relief that Ray
    // Reconstruction is told of. (What lies around a pixel, the upper half, the paths find themselves.)
    if (!ours) { world.Store(OFF_SUN + index * 4u, packSun(had, 1.0) | aside); return; }
    if (!(z > 0.0) || z > sunReach) { world.Store(OFF_SUN + index * 4u, packSun(1.0, 1.0) | aside); return; }
    if (SUN_HALF && (((id.x ^ id.y ^ gTick) & 1u) != 0u)) { world.Store(OFF_SUN + index * 4u, packSun(1.0, 1.0) | aside | SUN_SKIPPED); return; }
    uint2 fresh = world.Load2(776);
    gRecordView = fresh.x; gRecordShift = fresh.y;
    float3 n = sunNormal(id.xy), p = sunRay(id.xy) * z, back = -normalize(p);
    float3 s = -normalize(asfloat(world.Load3(880)));
    float sun = 1.0, cast = 1.0, tree = 0.0;
    bool wood = false;
    Outer place = (Outer)0;
    bool known = false;
    // Where the title's own passes found shade there is nothing to add, but
    // under leaves: theirs are ours ("sunCompose").
    if (!ALONE && had < 0.02 && (TREES >= 2u || !lightBeside(mask, int2(id.xy)))) sun = 0.0;
    else
    {
        gHere = id.xy; gBySun = true;
        place = outside(p, n, back, z);
        known = true;
        float3 o = startOf(place, p, n, back, z);
        float2 u = sunSample(id.xy, uint2(0x9e3779b9u, 0x7f4a7c15u));
        float3 side, up;
        across(s, side, up);
        float r = SUN_DISC * sqrt(u.x), a = 6.2831853 * u.y;
        float3 d = normalize(s + side * (r * cos(a)) + up * (r * sin(a)));
        // Hair and skin are finer in the picture than in the scene of the rays.
        float skip = place.found && !place.person ? 0.0 : 0.012 + 0.001 * z;
        float t = building(o, d, skip, sunReach);
        if (t < 0.0 && SECOND)
        {
            bool sways = LEANING && TREES < 2u && !place.person && (ALONE || shadeBeside(mask, int2(id.xy)));
            float3 wind = sways ? leanAt(p + camera(gTick ^ 1u).position) : 0.0;
            float2 lean = wind.xy / 6.0;
            float3 way = sways ? normalize(d + side * lean.x + up * lean.y) : d;
            gWind = sways;
            gBlow = CALM + (STORM - CALM) * saturate(wind.z / LEAN_STORM);
            t = block(1u, 0xE5u, o, way, place.person ? 0.03 : skip, sunReach);
            gWind = false;
            // Walls and posts stand as they are: only trees are asked aside.
            if (sways && any(lean != 0.0) && (t >= 0.0 ? !gTree : ALONE || had < 0.9))
            {
                gSolid = true;
                t = block(1u, 0xE5u, o, d, skip, sunReach, RAY_FLAG_FORCE_NON_OPAQUE);
                gSolid = false;
            }
            if (t >= 0.0 && gTree && !place.person) { tree = t; wood = ofWood(); }
            if (t >= 0.0 && gInside && !place.person) t = block(1u, 0xE5u, o, d, skip, sunReach, RAY_FLAG_CULL_BACK_FACING_TRIANGLES);
            // The tree itself is looked for as it stands in the wind ("sunCompose"); what else is in the way?
            if (tree > 0.0 && !CRISP_CARDS)
            {
                uint leaf = gBlocker;
                gSolid = true;
                float wall = block(1u, 0xE5u, o, d, skip, sunReach, RAY_FLAG_FORCE_NON_OPAQUE);
                gSolid = false;
                if (wall >= 0.0) { t = wall; tree = 0.0; } else gBlocker = leaf;
            }
            // Somebody's own folds and arms: the title's shadow has them as
            // they are drawn, the rays' scene only roughly.
            if (t >= 0.0 && t < 0.8 && place.person && isPerson() && !(ALONE && !PEOPLE_THEIRS)) t = block(1u, 0xE5u, o, d, 0.8, sunReach);
        }
        if (t >= 0.0) { sun = 0.0; cast = castBy(); if (tree > 0.0 && cast > 0.7) cast = wood ? WOOD : 0.8; }
    }
    // Of trees somebody has the title's shade, not both one upon the other: a
    // quarter says so.
    bool leafy = known && sun == 0.0 && ((cast > 0.5 && cast < 0.7 && TREES >= 1u) || (cast > 0.7 && cast < 0.9));
    if (place.person && leafy && !(ALONE && !PEOPLE_THEIRS)) sun = 1.0;
    world.Store(OFF_SUN + index * 4u, packSun(sun, place.person ? (leafy ? 0.25 : 0.0) : cast) | (tree > 0.0 ? packTree(tree) : 0u) | aside | (known ? packOuter(place) : 0u));
}

// Ours in place of the title's, as far as it is known.
float maskAt(uint2 q) { float v = float((world.Load(OFF_SUN + (q.y * gSize.x + q.x) * 4u) >> 8) & 255u) / 255.0; return v * v; }
// Real leaves, which our own rays go through as they are.
bool leavesAt(int2 q)
{
    if (any(q < 0) || any(q >= int2(gSize))) return false;
    float y = unpackSun(world.Load(OFF_SUN + (uint(q.y) * gSize.x + uint(q.x)) * 4u)).y;
    return y > 0.7 && y < 0.9;
}
static const int2 beside[8] = { int2(5, 2), int2(-2, 5), int2(-5, -2), int2(2, -5), int2(11, -8), int2(8, 11), int2(-11, 8), int2(-8, -11) };
// How far the tree is whose shade is there, on about the same place; 0 without one.
float treeNear(int2 q, float z)
{
    if (any(q < 0) || any(q >= int2(gSize))) return 0.0;
    float t = treeAt(world.Load(OFF_SUN + (uint(q.y) * gSize.x + uint(q.x)) * 4u));
    return t > 0.0 && abs(sunDepth(uint2(q)) - z) < 1.5 + 0.1 * z ? t : 0.0;
}
bool leafyAt(int2 q)
{
    if (any(q < 0) || any(q >= int2(gSize))) return false;
    float y = unpackSun(world.Load(OFF_SUN + (uint(q.y) * gSize.x + uint(q.x)) * 4u)).y;
    return (y > 0.1 && y < 0.4) || (y > 0.5 && y < 0.9);
}
// The title draws the soft edge of its shadows as a fine raster, another one
// each frame. Under a tree that is most of the shade, and it moves: a denoiser
// makes smears of it. So the raster is taken out first, over the pixels around
// that lie on the same surface.
float smooth(uint2 id, float z, float theirs)
{
    bool leafy = leafyAt(int2(id));
    [loop] for (uint k = 0; k < 8u && !leafy; k++) leafy = leafyAt(int2(id) + beside[k]);
    if (!leafy) return theirs;
    float3 n = sunNormal(id), p = sunRay(id) * z;
    float sum = theirs, total = 1.0, room = 0.004 + 0.0015 * z;
    [loop] for (int y = -2; y <= 2; y++) [loop] for (int x = -2; x <= 2; x++)
    {
        int2 q = int2(id) + int2(x, y);
        if ((x == 0 && y == 0) || any(q < 0) || any(q >= int2(gSize))) continue;
        float far = sunDepth(uint2(q));
        if (!(far > 0.0) || abs(dot(sunRay(uint2(q)) * far - p, n)) > room) continue;
        float w = (3.0 - abs(float(x))) * (3.0 - abs(float(y))) / 9.0;
        sum += maskAt(uint2(q)) * w; total += w;
    }
    return sum / total;
}
// Filter only the binary ray result. Never read the shade UAV being composed.
// Leave silhouettes, hair and simplified trees to their original fallbacks.
float sunVisibility(uint2 id, float z, uint own)
{
    float center = float(own & 1u);
    if (shades == 0u || z > sunReach) return center;
    float3 n = sunNormal(id), p = sunRay(id) * z;
    static const int2 taps[16] = {
        int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1),
        int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1),
        int2(2, 0), int2(-2, 0), int2(0, 2), int2(0, -2),
        int2(2, 2), int2(-2, 2), int2(2, -2), int2(-2, -2)
    };
    float sum = center * 2.0, total = 2.0, room = 0.004 + 0.0015 * z;
    bool edge = false;
    [loop] for (uint k = 0u; k < 16u; ++k)
    {
        // Test before loading the first diagonal, even if the last cardinal was invalid.
        [branch] if (k == 4u && !edge) return center;
        int2 q = int2(id) + taps[k];
        if (any(q < 0) || any(q >= int2(gSize))) continue;
        uint2 at = uint2(q);
        uint v = world.Load(OFF_SUN + (at.y * gSize.x + at.x) * 4u);
        if ((v & SUN_SKIPPED) != 0u || ((v ^ own) >> 29) != 0u || ((v >> 1) & 7u) == 4u) continue;
        float depth = sunDepth(at);
        if (!(depth > 0.0 && depth <= sunReach)) continue;
        float plane = abs(dot(sunRay(at) * depth - p, n));
        float w = saturate(1.0 - plane / room);
        if (w <= 0.0) continue;
        w *= smoothstep(0.88, 0.98, dot(n, sunNormal(at)));
        float visibility = float(v & 1u);
        edge = edge || (w > 0.0 && visibility != center);
        w *= k < 4u ? 1.5 : (k < 8u ? 1.0 : 0.75);
        sum += w * visibility;
        total += w;
    }
    return sum / total;
}
// The title's shade at a place on a surface, from the pixels that show it, or -1.
float theirsAt(float3 q)
{
    float3 x = float3(gView8.z, gView24.y, gView40.x), y = float3(gView8.w, gView24.z, gView40.y), z = float3(gView24.x, gView24.w, gView40.z);
    float whole = dot(q, cross(x, y));
    if (abs(whole) < 1e-9) return -1.0;
    float2 at = (float2(dot(q, cross(y, z)), -dot(q, cross(z, x))) / whole * 0.5 + 0.5) * float2(gSize) - 0.5, f = frac(at);
    int2 i = int2(floor(at));
    if (any(i < 0) || any(i + 1 >= int2(gSize))) return -1.0;
    float far = sunDepth(uint2(i)), here = dot(q, z) / dot(z, z);
    if (!(far > 0.0) || length(sunRay(uint2(i)) * far - q) > 0.06 + 0.004 * here) return -1.0;
    return lerp(lerp(maskAt(uint2(i)), maskAt(uint2(i + int2(1, 0))), f.x), lerp(maskAt(uint2(i + int2(0, 1))), maskAt(uint2(i + int2(1, 1))), f.x), f.y);
}
#define SWAY_ONE 64.0
// Our shade and the title's of the same leaves: how it changes from here to beside
// says how far one lies from the other. A quarter of the pixels in turn.
void learn(uint2 id, float z, float cloud, uint kept)
{
    if (z > 60.0 || ((id.x + 2u * id.y + gTick) & 3u)) return;
    float far = treeAt(kept);
    [loop] for (uint k = 0; k < 8u && !(far > 0.0); k++)
    {
        int2 q = int2(id) + beside[k];
        if (all(q >= 0) && all(q < int2(gSize))) far = treeAt(world.Load(OFF_SUN + (uint(q.y) * gSize.x + uint(q.x)) * 4u));
    }
    float cast = unpackSun(kept).y;
    if (!(far > 0.0) || cast < 0.5) return;
    float3 n = sunNormal(id), p = sunRay(id) * z, s = -normalize(asfloat(world.Load3(880))), side, up;
    float high = dot(s, n);
    if (high < 0.12) return;
    across(s, side, up);
    float3 to[2] = { side - s * (dot(side, n) / high), up - s * (dot(up, n) / high) };
    float g[2], pixel = z * length(sunRay(id + uint2(1, 0)) - sunRay(id));
    [unroll] for (uint a = 0; a < 2u; a++)
    {
        float l = length(to[a]), h = max(0.10, 3.0 * pixel);
        float3 step = to[a] * (h / l);
        float more = theirsAt(p + step), less = theirsAt(p - step);
        if (more < 0.0 || less < 0.0) return;
        g[a] = clamp((more - less) / (2.0 * h * max(cloud, 0.05)) * l * far / 6.0, -6.0, 6.0);
    }
    float theirs = saturate(maskAt(id) / max(cloud, 0.05)), ours = float(kept & 1u);
    int2 c = int2(floor((p + camera(gTick ^ 1u).position).xy / SWAY_M));
    uint at = swayAt(c), sums = at + 32u + (gTick % 3u) * 64u;
    if (world.Load(at) != swayTag(c)) return;
    float v[14] = { g[0] * g[0], g[0] * g[1], g[1] * g[1], g[0], g[1], theirs, ours, theirs * theirs, theirs * ours, g[0] * theirs, g[1] * theirs, g[0] * ours, g[1] * ours, 1.0 };
    [unroll] for (uint i = 0; i < 14u; i++) world.InterlockedAdd(sums + i * 4u, asuint(int(round(v[i] * SWAY_ONE))));
}
#define LEAN_MOST 0.3 // metres, six metres off
// One square of the ground: by how much the last frame's sums say its trees lean more.
// Grass darkens the title's shade alone, and some trees have none there: what both have
// in common alone counts, and where they do not look alike the trees stand as they are.
void lean(uint slot)
{
    int2 middle = int2(floor(camera(gTick ^ 1u).position.xy / SWAY_M)), c = int2(slot % uint(SWAY_N), slot / uint(SWAY_N));
    c = middle + ((c - middle + SWAY_N / 2) & (SWAY_N - 1)) - SWAY_N / 2;
    uint at = swayAt(c), last = 32u + ((gTick + 2u) % 3u) * 64u, next = 32u + ((gTick + 1u) % 3u) * 64u, i;
    bool known = world.Load(at) == swayTag(c);
    float v[14] = { 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0 };
    float2 around = 0.0; float many = 0.0;
    [loop] for (int k = 0; k < 9; k++)
    {
        int2 to = int2(k % 3, k / 3) - 1, q = c + to;
        uint there = swayAt(q);
        uint4 head = world.Load4(there);
        if (head.x != swayTag(q)) continue;
        float w = (to.x ? 0.5 : 1.0) * (to.y ? 0.5 : 1.0);
        [unroll] for (i = 0; i < 14u; i++) v[i] += float(asint(world.Load(there + last + i * 4u))) * w / SWAY_ONE;
        if (k != 4 && all(isfinite(asfloat(head.zw)))) { around += asfloat(head.zw) * w; many += w; }
    }
    float2 now = asfloat(world.Load2(at + 8u)), speed = asfloat(world.Load2(at + 16u));
    around = many > 0.0 ? around / many : 0.0;
    if (!known || any(!isfinite(now)) || any(!isfinite(speed))) { now = around; speed = 0.0; }
    float trust = 0.0;
    float2 more = 0.0;
    if (known && v[13] > 150.0)
    {
        float n = v[13], theirs = v[5] / n, ours = v[6] / n;
        float both = v[8] / n - theirs * ours, one = v[7] / n - theirs * theirs, two = ours - ours * ours;
        trust = smoothstep(0.1, 0.35, both / sqrt(max(one * two, 1e-6)));
        float xx = v[0] - v[3] * v[3] / n, xy = v[1] - v[3] * v[4] / n, yy = v[2] - v[4] * v[4] / n;
        float2 r = float2(v[9] - v[11], v[10] - v[12]) - float2(v[3], v[4]) * (theirs - ours);
        float hold = 6.0 + 0.05 * (xx + yy);
        xx += hold; yy += hold;
        more = float2(yy * r.x - xy * r.y, xx * r.y - xy * r.x) / max(xx * yy - xy * xy, 1e-3);
        more *= min(1.0, 0.05 / max(length(more), 1e-6)) * trust;
    }
    speed = clamp(speed * 0.98 + 0.04 * more, -0.02, 0.02) * trust;
    now = lerp(now + speed + 0.35 * more, around, 0.04) * (1.0 - 0.03 * (1.0 - trust) - 0.003);
    now *= min(1.0, LEAN_MOST / max(length(now), 1e-6));
    // Over a second, however many frames that is.
    float hard = asfloat(world.Load(at + 28u)), since = SECONDS - asfloat(world.Load(at + 4u));
    if (!known || !(hard >= 0.0 && hard < 1.0)) hard = length(now);
    else if (since > 0.0) hard = lerp(length(now), hard, exp(-min(since, 5.0)));
    world.Store(at + 28u, asuint(hard));
    world.Store4(at, uint4(swayTag(c), asuint(SECONDS), asuint(now)));
    world.Store2(at + 16u, asuint(speed));
    if (known) { [unroll] for (i = 0; i < 14u; i++) world.Store(at + next + i * 4u, 0u); }
    else { [unroll] for (i = 0; i < 48u; i++) world.Store(at + 32u + i * 4u, 0u); }
}
// What the picture shows close by on the way to the sun, of what the rays' scene has not:
// strands of hair, blades of grass, small things. Each is as thick as such things are.
bool drawnToSun(uint2 id, float3 p, float3 n, float z, bool person)
{
    float3 x = float3(gView8.z, gView24.y, gView40.x), y = float3(gView8.w, gView24.z, gView40.y), f = float3(gView24.x, gView24.w, gView40.z);
    float3 s = -normalize(asfloat(world.Load3(880))), yz = cross(y, f), zx = cross(f, x);
    float whole = dot(yz, x), pixel = z * 2.0 * length(y) / float(gSize.y), to = person ? 0.12 : 0.5, from = max(0.004, 1.5 * pixel);
    if (z > 40.0 || from >= to || abs(whole) < 1e-9 || dot(s, n) <= 0.0) return false;
    float off = 0.003 + 0.0008 * z, thick = 0.05 + 0.005 * z, turn = sunSample(id, uint2(0x51ed270bu, 0x2127599bu)).x;
    float3 start = p + n * off;
    [loop] for (uint i = 0; i < 10u; i++)
    {
        float t = from * pow(to / from, (float(i) + turn) / 10.0);
        float3 q = start + s * t;
        float deep = dot(q, cross(x, y)) / whole;
        if (!(deep > 0.05)) return false;
        float2 at = (float2(dot(q, yz), -dot(q, zx)) / (whole * deep) * 0.5 + 0.5) * float2(gSize);
        if (any(at < 0.0) || any(at >= float2(gSize))) return false;
        uint2 c = uint2(at);
        uint v = world.Load(OFF_SUN + (c.y * gSize.x + c.x) * 4u);
        if (!absent(v) && !(person && (v >> 29) == 7u)) continue;
        float there = sunDepth(c);
        if (there > 0.0 && there < deep - off - 0.02 * t && there > deep - thick) return true;
    }
    return false;
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void sunCompose(uint3 id : SV_DispatchThreadID)
{
    sunHeader();
    if (any(id.xy >= gSize) || gSize.x * gSize.y > PIXELS || any(uint2(picks & 65535u, picks >> 16) * 8u < gSize)) return;
    if (LEANING && id.x < uint(SWAY_N) && id.y < uint(SWAY_N)) lean(id.y * uint(SWAY_N) + id.x);
    if (split > 0.0 && float(id.x) < split * float(gSize.x)) return;
    float z = sunDepth(id.xy);
    if (all(id.xy == 0u)) MARK(2u)
    if (!(z > 0.0)) return;
    RWTexture2D<float4> shade = ResourceDescriptorHeap[gSlots.z];
    uint own = world.Load(OFF_SUN + (id.y * gSize.x + id.x) * 4u);
    bool skippedSun = (own & SUN_SKIPPED) != 0u;
    float reconVis = 1.0;
    if (skippedSun)
    {
        static const int2 cross4[4] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
        float3 n0 = sunNormal(id.xy), p0 = sunRay(id.xy) * z;
        float room0 = 0.004 + 0.0015 * z;
        float sum = 0.0, total = 0.0, bestW = -1.0, fallbackDiff = 1e9;
        uint bestOwn = own & ~SUN_SKIPPED, fallbackOwn = bestOwn;
        [unroll] for (uint c4 = 0u; c4 < 4u; c4++)
        {
            int2 q = int2(id.xy) + cross4[c4];
            if (any(q < 0) || any(q >= int2(gSize))) continue;
            uint2 at = uint2(q);
            uint v = world.Load(OFF_SUN + (at.y * gSize.x + at.x) * 4u);
            if ((v & SUN_SKIPPED) != 0u) continue;
            float d = sunDepth(at);
            if (!(d > 0.0)) continue;
            float diff = abs(d - z);
            if (diff < fallbackDiff) { fallbackDiff = diff; fallbackOwn = v; }
            float plane = abs(dot(sunRay(at) * d - p0, n0));
            float w = saturate(1.0 - plane / room0) * smoothstep(0.80, 0.98, dot(n0, sunNormal(at)));
            if (w > 0.0)
            {
                sum += w * float(v & 1u);
                total += w;
                if (w > bestW) { bestW = w; bestOwn = v; }
            }
        }
        own = (bestW > 0.0) ? bestOwn : fallbackOwn;
        reconVis = (total > 0.0) ? (sum / total) : float(own & 1u);
    }
    float2 kept = unpackSun(own);
    float cloud = cloudAt(sunRay(id.xy) * z), was = shade[id.xy].x;
    if (LEANING && TREES < 2u) learn(id.xy, z, cloud, own);
    // The sun's shade is what our rays find. The title's own counts for three things alone,
    // that their scene has not: hair, strand upon strand, the leaves of trees so far off
    // that they are a solid lump there, and what is taken out of it some way off ("FAR_FROM"). (With "bounces" at 1 or more, to compare, it
    // counts as it did: somebody's shade on themselves, and all that is surely in the dark.)
    bool person = (own >> 29) == 7u, strands = ALONE && hair(id.xy);
    float gone = ALONE && !NO_FAR ? smoothstep(FAR_FROM, 1.5 * FAR_FROM, z) : 0.0;
    bool theirOwn = !ALONE || strands || gone > 0.0 || (person && PEOPLE_THEIRS) || (absent(own) && z < 40.0 && ABSENT_THEIRS) || (kept.y > 0.5 && kept.y < 0.7 && TREES >= 1u);
    float theirs = theirOwn ? saturate(smooth(id.xy, z, saturate(was * was)) / max(cloud, 0.02)) : 1.0;
    // Of trees the title's has every leaf as drawn, near the eye: a lump
    // in the rays' scene (or, asked so, any leaf) leaves the shade to it.
    bool lump = kept.y > 0.5 && kept.y < 0.7, leaves = kept.y > 0.7 && kept.y < 0.9;
    float visibility = skippedSun ? reconVis : kept.x;
    [branch] if (!skippedSun && !RR_SUN && !person && !strands && !lump && !absent(own))
        visibility = sunVisibility(id.xy, z, own);
    float ours = ALONE ? (lump && TREES >= 1u ? theirs : min(visibility, strands || (person && PEOPLE_THEIRS) || (absent(own) && ABSENT_THEIRS) ? theirs : 1.0))
        : kept.y < 0.5 ? min(visibility, theirs) : (lump && TREES >= 1u) || (leaves && TREES >= 2u) ? theirs : min(visibility, saturate(theirs * asfloat(bounces)));
    // Trees stand still in the rays' scene, and some way off hedges, posts and plants are drawn but
    // no longer in it: whole streets stood there without a shade. Where a tree has its shade, or near
    // by, and some way off, the way to the sun is looked along in the title's picture of what casts
    // one: there they stand as one sees them, every branch where the wind has it.
    // Near by, the rays have what is solid, and what stands close to where its shade falls. All that is
    // farther off than a few metres is asked of that picture too, wherever a ray found the way free: a
    // palm that their scene had not at all had no shade, and one that they met by chance only had two,
    // in turns. So who says it does not hang on what a ray met in this frame.
    float tree = treeAt(own);
    bool told = false, coarse = false;
    Casts k;
    if (ALONE && MOVING && !person && !(lump && TREES >= 1u) && (kept.x > 0.5 || tree > 0.0)
        && castsAt(sunRay(id.xy) * z, sunSample(id.xy, uint2(0x510e527fu, 0x9b05688cu)).x, k))
    {
        float3 n = sunNormal(id.xy), s = -normalize(asfloat(world.Load3(880)));
        float c = max(dot(n, s), 0.15), least = 0.05 + 2.0 * k.grain * sqrt(1.0 - c * c) / c, met = tree;
        float2 turn = sunSample(id.xy, uint2(0x6a09e667u, 0xbb67ae85u)), grid = sunSample(id.xy, uint2(0x9e3779b9u, 0x7f4a7c15u));
        // (The coarsest of its pictures has buildings and the crowns of trees, but no ledge, no plant
        // on a wall and no pole: farther off than the third one reaches, the title follows rays of its
        // own and what is drawn. There the title's own shade counts too, further down. Which one it is
        // is asked, not how wide its squares are: they are twice that where the sun's shadows are set low.)
        coarse = k.part == 3u;
        told = !coarse;
        float far_ = NO_FAR ? 0.0 : smoothstep(0.5 * FAR_FROM, 0.75 * FAR_FROM, z);
        // On sunlit pixels with nothing nearby in CSM, skip the 20-tap treeNear
        // neighborhood search when CRISP_CARDS would ignore CSM under trees anyway.
        bool clearCast = !(tree > 0.0) && !(far_ > 0.0) && castClear(k, least, turn, grid);
        if (!clearCast || !CRISP_CARDS)
        {
            [loop] for (uint a = 0; a < 8u && !(tree > 0.0); a++) tree = treeNear(int2(id.xy) + beside[a], z);
            float metre = min(1.2 / max(z * length(sunRay(id.xy + uint2(1, 0)) - sunRay(id.xy)), 1e-5), 200.0);
            [loop] for (uint b = 0; b < 12u && !(tree > 0.0); b++)
            {
                float2 to; sincos(2.3999632 * float(b) + 0.7, to.x, to.y);
                tree = treeNear(int2(id.xy) + int2(round(to * metre * sqrt((float(b) + 1.0) / 12.0))), z);
            }
        }
        // (Most of what lies in the sun near by is done with here. Not beside the shade of a tree nor some
        // way off: with a low sun what casts it is a hundred metres away, its edge wider than what this
        // looks through.)
        if (tree > 0.0 || far_ > 0.0 || !clearCast)
        {
            bool near = tree > 0.0;
            // Under leaves close by, keep our crisp Mip-0 ray-traced leaf shadow
            // directly and skip the expensive 16-tap CSM castPast lookup.
            if (!(near && CRISP_CARDS))
            {
                float light = castPast(k, near ? tree : 12.0, least, turn, grid, near && !woodNear(id.xy, z));
                // The picture has no such plant: the ray's word stands, however much of the sun it shows.
                if (k.grain > 0.03 && kept.x < 0.5 && met > 0.0 && light > PLANT_LIGHT && !castKnown(k, met, least, sunSample(id.xy, uint2(0x3c6ef372u, 0xa54ff53au)).x)) light = 0.0;
                // (Sooner than "gone": ledges and awnings are not in the rays' scene from twenty metres on.)
                float mapped = NO_FAR ? 0.0 : max(far_, smoothstep(CAST_OWN, 2.0 * CAST_OWN, gCastAt));
                // CAST_OWN measures caster distance. Camera depth controls foliage coverage separately.
                if (!near && CRISP_CARDS && (z < 20.0 || (z < 24.0 && far_ == 0.0))) mapped = far_;
                else if (!near && mapped < 1.0 && light < ours && !castMet(sunRay(id.xy) * z, n, s, gCastAt, turn.x)) mapped = 1.0;
                float fine = near && FIX(FIX_CRISP) ? smoothstep(0.65, 0.85, 2.0 * SUN_DISC * tree / max(k.grain, 1e-4)) : 1.0;
                ours = near ? (fine < 1.0 ? lerp(ours, light, fine) : light) : lerp(ours, min(ours, light), mapped);
            }
        }
        // A wire's shade is the title's own, as wide and as dark as it draws it.
        float drawn = saturate(was * was / max(cloud, 0.02));
        if (!(tree > 0.0) && kept.x > 0.5 && drawn < 0.95 && drawn < ours)
        {
            float up = wireOver(sunRay(id.xy) * z, least, turn, grid);
            if (up > 0.0 && !castMet(sunRay(id.xy) * z, n, s, up, turn.x)) ours = drawn;
        }
    }
    if (ALONE && ours > 0.0 && !NO_SEARCH && !strands && drawnToSun(id.xy, sunRay(id.xy) * z, sunNormal(id.xy), z, person)) ours = 0.0;
    // Farther than that picture reaches, the title's own shade has them; under leaves, that rays do
    // go through, both together would be too dark.
    // (Not within the coarsest picture: so far off nothing is too dark beside leaves any more. Of the
    // raster that the title draws on walls in full sun, half dark at the most, nothing is taken, there
    // or beyond: it was a grey veil on them, and would end at a line where that picture does.)
    if (ALONE && !told) theirs = saturate(2.0 * theirs);
    if (gone > 0.0 && !person && !lump && !leaves && !told && theirs < ours)
    {
        bool shaded = false;
        [loop] for (uint j = 0; j < 8u && !shaded && !coarse; j++) shaded = leavesAt(int2(id.xy) + beside[j]);
        if (!shaded) ours = lerp(ours, theirs, gone);
    }
    // Under leaves the rays alone say it, with the soft edge that the sun's disc
    // gives: the title's is as sharp as a knife or, softened, one dark patch.
    if (!ALONE && TREES < 2u && kept.y > 0.7)
    {
        bool under = leaves;
        [loop] for (uint k = 0; k < 8u && !under; k++) under = leavesAt(int2(id.xy) + beside[k]);
        // As far as a metre around: the title's leaves are not where the rays have
        // them, and one shade beside the other would be seen.
        if (!under && theirs < 0.7)
        {
            float metre = min(1.0 / max(z * length(sunRay(id.xy + uint2(1, 0)) - sunRay(id.xy)), 1e-5), 160.0);
            [loop] for (uint m = 0; m < 16u && !under; m++)
            {
                float2 to; sincos(2.3999632 * float(m) + 0.7, to.x, to.y);
                int2 q = int2(id.xy) + int2(round(to * metre * sqrt((float(m) + 1.0) / 16.0)));
                under = leavesAt(q) && abs(sunDepth(uint2(q)) - z) < 1.5 + 0.1 * z;
            }
        }
        if (under) ours = visibility;
    }
    ours = sqrt(ours * cloud);
    ours = lerp(ours, was, saturate((z - 0.8 * sunReach) / (0.2 * sunReach)));
    // A ray to the sun starts on the eye's side of a surface. Of one that is turned away from the sun it has to go through
    // that very surface, and says nothing there. Of what is solid that is all one, but blinds and curtains that the sun
    // shines through had our shade in rough blocks: the title lets it through what is thin by a rule of its own.
    float theirsBy = 0.0;
    if (FIX(FIX_BACK)) theirsBy = smoothstep(0.0, 0.15, dot(sunNormal(id.xy), normalize(asfloat(world.Load3(880)))));
    if (FIX(FIX_SHEER)) { uint kind = kindAt(id.xy); if (kind == 5u || kind == 27u) theirsBy = 1.0; }
    shade[id.xy] = (theirsBy > 0.0 ? lerp(ours, was, theirsBy) : ours).xxxx;
}

// ------------------------------------------------------------ for the log
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void notes(uint3 group : SV_GroupID)
{
    // (The groups after the first are only asked for where shaders come from a folder:
    // what one of those wrote down frame by frame.)
    if (group.x > 0u)
    {
        uint from = (group.x - 1u) * 4096u;
        [loop] for (uint r = 0; r < 4096u; r += 16u) dump.Store4(8192u + from + r, world.Load4(OFF_RECORD + from + r));
        return;
    }
    [loop] for (uint i = 0; i < 64u; i++) dump.Store4(i * 16u, world.Load4(i * 16u));
    [loop] for (uint j = 0; j < 72u; j++) dump.Store4(1024u + j * 16u, world.Load4(OFF_PATH + j * 16u));
    dump.Store4(2176u, world.Load4(OFF_CACHE));
    // Told once: the next ones may be of another place.
    [loop] for (uint k = 0; k < 217u; k++) dump.Store4(4096u + k * 16u, world.Load4(OFF_PANES + k * 16u));
    [loop] for (uint m = 0; m < 8u; m++) { world.Store(OFF_PANES + m * 256u, 0u); world.Store(OFF_STRANGE + m * 32u, 0u); }
    [loop] for (uint c = 0; c < 12u; c++) world.Store(OFF_CARS + c * 96u, 0u);
}
