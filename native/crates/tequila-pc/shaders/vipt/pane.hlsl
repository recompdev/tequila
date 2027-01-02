// Runs on the root signature of sr_denoising:CS_TemporalResolve1_Alpha
// (34992f2b65a789a5): before it, takes over the glass in front of the picture and
// from where it is seen; after it, puts what glass.hlsl found into the picture of
// what it mirrors. All of it through the title's own registers: the lists of its
// views do not hold what is bound to them. The title goes over its glass before
// its lamps and before the gather counts the frame: "world" still holds the
// camera of the last one, so this one's is kept beside it.
// With -DWATER the same for sr_denoising:CS_TemporalResolve2_Water
// (9a33a94e28209a2f), the last step of what the title's water mirrors.
// Where the host hands the title's reflections on as they were traced, other programs
// stand in their place: 1069ceb574bc92ca for the glass, whose registers get the same
// names (registers.txt), and 441c0b3940ddfa2d for the water (-DWATER -DRAW).
#include "shared.hlsli"
#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
#endif
RWByteAddressBuffer world : register(u247, space1);
#ifdef GIVEN
// A build whose pass has no such constants: the filter of the reflections kept them last frame (putGleam).
uint4 kept(uint row) { return row == 42u ? world.Load(OFF_GLASS + 224u).xxxx : world.Load2(OFF_GLASS + (row == 4u ? 208u : 216u)).xyxy; }
#define MAIN(row) kept(row)
#else
cbuffer CbMain : register(b128, space1) { uint4 cbMain_d[43]; };
#define MAIN(row) cbMain_d[row]
#endif
#ifdef WATER
#define G(at) (OFF_WATER + (at))
ByteAddressBuffer lists : register(t252, space1);
#else
#define G(at) (OFF_GLASS + (at))
#endif

#if defined(PUT) && defined(WATER)
#ifdef RAW
// (That one writes as the glass's does, not through the list.)
RWTexture2D<float4> itsFloat : register(u0, space2);
RWTexture2D<float4> itsPacked : register(u1, space2);
#else
#define itsFloat its
#define itsPacked its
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
float3 unpack9e5(uint v) { return float3(v & 511u, (v >> 9) & 511u, (v >> 18) & 511u) * exp2(float(v >> 27) - 24.0); }
// A ray that met nothing says that it went 10000 far ("lead", path.hlsl), and none goes half as far
// to a place that it meets (PROFILES, settings.rs). Without FIX_SHORE "glassTrace" says less than this.
#define MET_NOTHING 9000.0
[numthreads(8, 8, 1)]
void waterPut(uint3 id : SV_DispatchThreadID)
{
    uint2 size = world.Load2(G(16));
    if (any(id.xy >= size)) return;
    uint index = id.y * size.x + id.x, side = world.Load(G(0)) & 1u;
    // The glass goes over what the rays found (they share its place) before
    // rr/convert.rs asks for the shadows: those move to the last frame's half,
    // which nothing reads any more.
    uint2 raw = world.Load2(OFF_GLASS + 256u + PIXELS * 12u + index * 8u);
    world.Store(G(256) + ((side ^ 1u) * PIXELS + index) * 8u, raw.x == 0xffffffffu ? 0u : raw.y);
    uint2 v = world.Load2(G(256) + (side * PIXELS + index) * 8u);
    if (v.y >> 26 == 0u) return;
    bool packed = MAIN(42).x != 0u;
#ifndef RAW
    uint slot = lists.Load(((ud[1].y >> 5) << 2) + (packed ? 72u : 64u)) & 0xfffffffu;
    if (slot == 0u || slot >= 999999u) return;
    RWTexture2D<float4> its = ResourceDescriptorHeap[slot];
#endif
    // Trees, houses and shores far off are in what the title mirrors, but not in the rays' scene: ours
    // found the bare sky there and laid it over them. Where a ray met nothing the title's stays then.
    // (Close by ours does, as it is finer. The bit above how far it went is LIT, glass.hlsl.)
    float z = f16tof32(v.y & 65535u), away = raw.x == 0xffffffffu ? 0.0 : f16tof32(raw.y & 0x7fffu);
    float theirs = away >= MET_NOTHING ? smoothstep(10.0, 40.0, z) : 0.0;
    if (theirs > 0.0)
    {
        float3 was = packed ? unpack9e5(asuint(itsPacked[id.xy].x)) : itsFloat[id.xy].rgb;
        if (all(isfinite(was))) v.x = pack9e5(lerp(unpack9e5(v.x), max(was, 0.0), theirs));
    }
    if (packed) itsPacked[id.xy] = asfloat(v.x).xxxx;
    else
    {
        float s = exp2(float(v.x >> 27) - 24.0);
        itsFloat[id.xy] = float4(float3(v.x & 511u, (v.x >> 9) & 511u, (v.x >> 18) & 511u) * s, 0.0);
    }
}
#elif defined(PUT)
RWTexture2D<float4> itsFloat : register(u0, space2);
RWTexture2D<float4> itsPacked : register(u1, space2);
[numthreads(8, 8, 1)]
void glassPut(uint3 id : SV_DispatchThreadID)
{
    uint2 size = world.Load2(G(16));
    if (any(id.xy >= size)) return;
    uint2 v = world.Load2(G(256) + PIXELS * 20u + ((world.Load(G(0)) & 1u) * PIXELS + id.y * size.x + id.x) * 8u);
    if (v.y >> 26 == 0u) return;
    if (MAIN(42).x != 0u) itsPacked[id.xy] = asfloat(v.x).xxxx;
    else
    {
        float s = exp2(float(v.x >> 27) - 24.0);
        itsFloat[id.xy] = float4(float3(v.x & 511u, (v.x >> 9) & 511u, (v.x >> 18) & 511u) * s, 0.0);
    }
}
#elif defined(TILES)
// Behind sr_tracing:CS_Tiling_Generate_Alpha (a14c1da4be7b9837): no tile left
// for the title's own rays through this glass.
RWByteAddressBuffer tilesA : register(u0, space2);
[numthreads(4, 1, 1)]
#ifdef NUMBERS
void noPanes(uint3 id : SV_DispatchThreadID) { tilesA.Store(id.x * 32u + startOf(15u), 0u); }
#else
void noPanes(uint3 id : SV_DispatchThreadID) { tilesA.Store(id.x * 32u + ((ud[2].z >> 28) & 12u), 0u); }
#endif
#else
cbuffer CbView : register(b129, space1) { uint4 cbView_d[30]; };
ByteAddressBuffer tone : register(t128, space1);
ByteAddressBuffer view : register(t129, space1);
void newFrame(uint2 size, uint2 its);
#ifdef WATER
Texture2D<float4> facing : register(t6, space2);
Texture2D<float4> deep : register(t5, space2);
uint2 outSize()
{
    uint2 size = uint2(asfloat(MAIN(5).xy) + 0.5);
    return any(size == 0u) || size.x * size.y > PIXELS ? 0u : size;
}
// First on its own: which half is this frame's.
[numthreads(1, 1, 1)]
void waterBegin()
{
    uint2 size = outSize();
    newFrame(size, size);
    world.Store(G(180), 0u);
    world.Store(G(184), world.Load(0)); // whose frame it is, for rr/convert.rs
}
#ifdef RAW
// The water's last step is not given which way it faces there. The title reads that where it
// readies the water's own rays (049459e0c78e0d50, 11276d0c8bbe180a): behind those it is kept
// in the half that is this frame's once waterBegin has counted it. 208: which count that is,
// and the picture's size, so that none of another frame or view is taken for it. (A build may not
// hand those passes the constants that say the size: "gleamForm", instead.hlsl.)
[numthreads(8, 8, 1)]
void waterFacing(uint3 id : SV_DispatchThreadID)
{
    uint2 form = world.Load2(OFF_FORM + 12u), size = uint2(form.y & 65535u, form.y >> 16);
    if (form.x != MAGIC || size.x * size.y > PIXELS) size = 0u;
    uint turn = world.Load(G(0)) + 1u;
    if (all(id.xy == 0u)) world.Store2(G(208), uint2(turn, size.x | size.y << 16));
    if (any(id.xy >= size)) return;
    uint4 v = uint4(facing.Load(int3(id.xy, 0)) * 255.0 + 0.5);
    world.Store(G(256) + ((turn & 1u) * PIXELS + id.y * size.x + id.x) * 8u, v.x | v.y << 8 | v.z << 16 | v.w << 24);
}
#endif
[numthreads(8, 8, 1)]
void waterInputs(uint3 id : SV_DispatchThreadID)
{
    uint2 size = outSize();
    if (any(id.xy >= size)) return;
    float d = deep.Load(int3(id.xy, 0)).x;
#ifdef RAW
    uint turn = world.Load(G(0)), at = G(256) + ((turn & 1u) * PIXELS + id.y * size.x + id.x) * 8u, v = world.Load(at);
    bool here = d > 0.0 && (v >> 31) && all(world.Load2(G(208)) == uint2(turn, size.x | size.y << 16));
    world.Store2(at, here ? uint2(v & 0x3fffffffu, asuint(d)) : 0u);
#else
    uint4 v = uint4(facing.Load(int3(id.xy, 0)) * 255.0 + 0.5);
    // (128: its upper side; from below the title's stays)
    bool here = d > 0.0 && (v.w & 128u);
    world.Store2(G(256) + ((world.Load(G(0)) & 1u) * PIXELS + id.y * size.x + id.x) * 8u,
        here ? uint2(v.x | v.y << 8 | v.z << 16 | (v.w & 63u) << 24, asuint(d)) : 0u);
#endif
}
#else
Texture2D<float4> layer : register(t6, space2);
[numthreads(8, 8, 1)]
void glassInputs(uint3 id : SV_DispatchThreadID)
{
    uint2 size = uint2(asfloat(MAIN(4).xy) + 0.5), its = uint2(asfloat(MAIN(6).xy) + 0.5);
    if (any(size == 0u) || any(its == 0u) || size.x * size.y > PIXELS) size = 0u;
    if (all(id.xy == 0u)) newFrame(size, its);
    if (any(id.xy >= size)) return;
    float2 v = layer.Load(int3((float2(id.xy) + 0.5) / float2(size) * float2(its), 0)).xy;
    world.Store2(G(256) + PIXELS * 4u + (id.y * size.x + id.x) * 8u, asuint(v));
}
#endif
void newFrame(uint2 size, uint2 its)
{
#ifdef NUMBERS
        uint at = startOf(0u), s = startOf(1u);
#else
        uint at = (ud[2].w & 3u) << 2u, s = ud[2].w & 12u;
#endif
        uint4 c8 = view.Load4(s + 8u), c24 = view.Load4(s + 24u); uint3 c40 = view.Load3(s + 40u);
        // The last frame's, to find again what it showed.
        float3 x = asfloat(world.Load3(G(32))), y = asfloat(world.Load3(G(48))), z = asfloat(world.Load3(G(64)));
        [unroll] for (uint i = 0; i < 4u; i++) world.Store4(G(96) + i * 16u, world.Load4(G(32) + i * 16u));
        // The title's way from this frame's places to the last one's picture
        // says how far the camera went in between.
        float4 went = asfloat(cbView_d[29]);
        float3 step_ = x * went.x + y * went.y + z * went.w;
        bool known = all(isfinite(step_)) && dot(step_, step_) < 400.0;
        if (!known) step_ = 0.0;
        bool lampsNow = world.Load(92) == world.Load(0);
        world.Store4(G(32), uint4(c8.z, c24.y, c40.x, tone.Load(at + 4u)));
        world.Store4(G(48), uint4(c8.w, c24.z, c40.y, 0u));
        world.Store4(G(64), uint4(c24.x, c24.w, c40.z, 0u));
        uint3 at_ = asuint(asfloat(world.Load3(80)) + (lampsNow ? 0.0 : step_));
#ifdef WATER
        // The gather may have counted this frame before the water: then its
        // camera is this one, to the bit.
        uint had = OFF_CAM + (world.Load(0) & 1u) * 96u;
        bool counted = all(world.Load3(had) == uint3(c8.z, c24.y, c40.x)) && all(world.Load3(had + 16u) == uint3(c8.w, c24.z, c40.y))
            && all(world.Load3(had + 32u) == uint3(c24.x, c24.w, c40.z));
        if (counted) at_ = world.Load3(had + 48u);
#endif
        world.Store4(G(80), uint4(at_, 0u));
        world.Store4(G(192), uint4(asuint(step_), known));
        world.Store2(G(160), c8.xy);
        world.Store(G(0), world.Load(G(0)) + 1u);
        world.Store2(G(16), size);
        // How many of its pixels are glass; the last frame's for the log.
        uint many = world.Load(G(176));
        world.Store(G(176), 0u);
#ifdef WATER
        world.Store(OFF_PATH + 460u, many + world.Load(G(180)));
        world.Store(OFF_PATH + 500u, size.x | size.y << 16 | uint(counted) << 15 | uint(lampsNow) << 31);
        MARK(14u)
#else
        world.Store4(OFF_PATH + 600u, uint4(many, size.x | size.y << 16, its.x | its.y << 16,
            uint(MAIN(42).x != 0u) | uint(known) << 1 | uint(world.Load(40) == world.Load(0)) << 2 | uint(lampsNow) << 3));
        world.Store(OFF_PATH + 616u, asuint(length(step_)));
        MARK(13u)
#endif
}
#endif
