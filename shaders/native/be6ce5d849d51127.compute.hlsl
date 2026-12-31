// be6ce5d849d51127, compute: the sun's shadow in the tiles of 16 x 16 pixels that are lit in part (CS_ShadowRenderTiledCascadesCB).
// BINDS: 93cffb32b528eb43
//
// A thread shades every second pixel of a tile and gives the pixel beside it the same surface with the shadow's edge taken at
// another angle. Where that pixel shows another surface it is shaded on its own.
//
// The program of shaders/replace is the console's, instruction by instruction: 128 threads each hold up to 116 values over 14
// meetings, and it has the whole shading four times. This is the same arithmetic written as one program:
// - The constants of table 1 that find no room in the root signature are loaded once for a group, a row by each thread,
//   not 40 rows by every thread. Alone that is a fifth of the time.
// - The kind of material is looked up, not found by 27 nested branches (twice).
// - The looks of the contact shadow's walk go out four together. Their places do not hang on what the last one saw.
// - The second pixels that are shaded on their own are shared out anew, so that few waves have them and not all.
// - Five meetings are left. A wave hands on what its lanes have in common, no thread writes where another one does.
//
// The console's wave is two of ours here: 64 lanes. Lanes with the same kind of material (path 0 or 1) compare their light, and
// the second angle is looked at only where one differs. They also agree whether the walk's far part is worth it. Both are kept.
//
// The title's compiler ordered the arithmetic of the pixel shaded on its own another way. `second` keeps that order: the last bit
// of a depth or an angle decides a comparison now and then, and every pixel is meant to be the title's.
// The edge itself is averaged over two or four angles, see shaders/replace/be6ce5d849d51127.compute.hlsl.
// LARP_STEADY_SHADOW_EDGES=0 and LARP_PC_NATIVE_SHADERS=0 return to the other programs.
//
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders/replace -Fo be6ce5d849d51127.compute.dxil shaders/native/be6ce5d849d51127.compute.hlsl

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };          // ud[1].y table 1, ud[1].w group base, ud[2].x byte biases
cbuffer Cb128 : register(b128, space1) { float4 cb128[4096]; };    // table 1 entry 9: the view, the settings of the contact shadow
cbuffer Cb131 : register(b131, space1) { float4 cb131[4096]; };    // table 0 entry 67: the air
cbuffer Cb132 : register(b132, space1) { float4 cb132[4096]; };    // table 0 entry 66: overlays
cbuffer Cb133 : register(b133, space1) { uint4 cb133[4096]; };     // table 0 entry 68: where the depth of the walk is
cbuffer Cb134 : register(b134, space1) { float4 cb134[4096]; };    // table 0 entry 69: the maps of the air
ByteAddressBuffer rs128 : register(t128, space1);                  // table 1 entry 0: the sun
ByteAddressBuffer rs129 : register(t129, space1);                  // table 1 entry 4: projection and size of the picture
ByteAddressBuffer rs130 : register(t130, space1);                  // table 0 entry 10
ByteAddressBuffer rs131 : register(t131, space1);                  // table 0 entry 9
ByteAddressBuffer t0 : register(t0, space2);                       // table 0 entry 3
ByteAddressBuffer t1 : register(t1, space2);                       // table 0 entry 15: frames of decals
ByteAddressBuffer t2 : register(t2, space2);                       // table 0 entry 17
ByteAddressBuffer t3 : register(t3, space2);                       // table 0 entry 19: entities
ByteAddressBuffer t4 : register(t4, space2);                       // table 1 entry 1
Texture2D<float4> cascades : register(t5, space2);                 // table 0 entry 27
Texture2D<uint4> half_light : register(t6, space2);                // table 0 entry 55
Texture2D<float4> half_depth : register(t7, space2);               // table 0 entry 53
Texture2D<float4> depth_signed : register(t8, space2);             // table 0 entry 42: below nought, something thin and near
Texture2D<float4> coarse_depth : register(t9, space2);             // table 0 entry 41
Texture2DArray<float4> noise : register(t10, space2);              // table 0 entry 47
Texture2D<float4> depth_front : register(t11, space2);             // table 0 entry 37
Texture2D<float4> air_near_b : register(t12, space2);              // table 0 entry 26
Texture2D<float4> air_near_a : register(t13, space2);              // table 0 entry 28
Texture2D<float4> air_far_a : register(t14, space2);               // table 0 entry 38
Texture2D<float4> cloud_map : register(t15, space2);               // table 0 entry 39
Texture2D<float4> air_far_b : register(t16, space2);               // table 0 entry 57
Texture2D<float4> softness : register(t17, space2);                // table 0 entry 59
Buffer<float4> overlay_bits : register(t18, space2);               // table 0 entry 5
Texture2D<float4> ripples : register(t19, space2);                 // table 0 entry 22
Texture2D<uint4> stencil : register(t20, space2);                  // table 0 entry 25
Texture2D<float4> gbuffer_material : register(t21, space2);        // table 0 entry 30
Texture2D<float4> tint_color : register(t22, space2);              // table 0 entry 31
Texture2D<float4> tint_depth : register(t23, space2);              // table 0 entry 33
Texture2D<float4> gbuffer_sub : register(t24, space2);             // table 0 entry 34
Texture2D<float4> overlay_normal : register(t25, space2);          // table 0 entry 36
Texture2D<float4> gbuffer_rough : register(t26, space2);           // table 0 entry 43
Texture2D<float4> gbuffer_normal : register(t27, space2);          // table 0 entry 52
Texture2D<float4> overlay_mask : register(t28, space2);            // table 0 entry 58
RWBuffer<uint> tiles : register(u0, space2);                       // table 0 entry 60
RWTexture2D<float4> out_color : register(u1, space2);              // table 0 entry 62
RWTexture2D<float4> out_light : register(u2, space2);              // table 0 entry 63
ByteAddressBuffer t_tables : register(t252, space1);               // the view-heap slots of table 1
SamplerState smp0 : register(s0, space0);
SamplerState smp1 : register(s1, space0);
SamplerState smp2 : register(s2, space0);
SamplerComparisonState smp3 : register(s3, space0);
SamplerState smp4 : register(s4, space0);

static const uint MAX_BYTE = 2147483584u;
static const uint MAX_INDEX = 134217727u;
static const float FAINT = asfloat(0x38d1b717u);   // 0.0001: less light than this is none
static const float PI = asfloat(0x40490fdbu);
static const float PER_TURN = asfloat(0x3e22f983u);

// ---------------------------------------------------------------------------------------------------
// Constants.

uint bias(uint at) { return ((ud[2].x >> at) & 3u) << 2u; }
ByteAddressBuffer heap_raw(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
Texture2D<float4> heap_tex2d(uint i) { Texture2D<float4> t = ResourceDescriptorHeap[i]; return t; }
Texture2D<uint4> heap_tex2du(uint i) { Texture2D<uint4> t = ResourceDescriptorHeap[i]; return t; }
uint table1_word(uint entry) { return t_tables.Load(((ud[1].y + entry * 32u) >> 5u) << 2u); }

// A row of a constant view of table 1 (shaders/replace/README.md): with the top bit set it lies in the heap view at byte e << 4.
uint4 view_row(uint e, uint at)
{
    bool placed = (e >> 31u) != 0u;
    return heap_raw(min(placed ? HEAP_VIEW_SLOT : e, NULL_SLOT)).Load4(min((placed ? e << 4u : 0u) + at, MAX_BYTE));
}

groupshared uint4 kept[32];
static const uint CLOUDS = 22u;    // rows 0 to 21 of entry 7 (the cascades) come first, then its rows 33 to 35
static const uint ORIGIN = 25u;    // row 12 of entry 8
static const uint TO_DEPTH = 26u;  // rows 22 to 25 of entry 8
static const uint SUN = 30u;       // where its light goes; w: entry 7 at 452
static const uint LEVELS = 31u;    // the clouds' levels; z: entry 7 at 396; w: whether all of the first cascade is drawn

float4 constant(uint r) { return asfloat(kept[r]); }

void keep_constants(uint gi)
{
    uint seven = table1_word(7u), eight = table1_word(8u);
    if (gi < ORIGIN) kept[gi] = view_row(seven, (gi < CLOUDS ? gi : gi + 11u) * 16u);
    else if (gi < SUN) kept[gi] = view_row(eight, (gi == ORIGIN ? 12u : gi - 4u) * 16u);
    else if (gi == SUN) kept[gi] = uint4(rs128.Load3(272u + bias(0u)), view_row(seven, 448u).y);
    else if (gi == LEVELS) kept[gi] = uint4(rs131.Load2(580u + bias(6u)), view_row(seven, 384u).w, rs130.Load(1324u + bias(4u)));
}

// ---------------------------------------------------------------------------------------------------
// Arithmetic of the console that is not the card's.

float med3(float a, float b, float c)
{
    float lo = min(a, b), hi = max(a, b);
    return or(isnan(a), or(isnan(b), isnan(c))) ? min(lo, c) : max(lo, min(hi, c));
}
float hwfract(float a) { float r = frac(a); return r >= 1.0f ? asfloat(0x3f7fffffu) : r; }
float hwsin(float x)
{
    float part = x - round(x);
    part = x == 0.0f ? x : part;
    float r = sin(part * 6.28318548f);
    return abs(part) == 0.5f ? 0.0f : r;
}
float hwcos(float x)
{
    float part = x - round(x);
    part = x == 0.0f ? x : part;
    float r = cos(part * 6.28318548f);
    return abs(part) == 0.25f ? 0.0f : r;
}
uint field(uint a, uint at, uint bits) { return (a >> at) & ((1u << bits) - 1u); }

// A product of the first pixel's, which the card may join with the sum it goes into, or of the second's: the console's legacy
// multiply, nought where a factor is, which stands alone.
float times(float a, float b, bool second) { return second ? (or(a == 0.0f, b == 0.0f) ? 0.0f : a * b) : a * b; }
float2 times(float2 a, float b, bool second) { return float2(times(a.x, b, second), times(a.y, b, second)); }
float3 times(float3 a, float b, bool second) { return float3(times(a.x, b, second), times(a.y, b, second), times(a.z, b, second)); }

float3 unit(float3 v, bool second)
{
    return times(v, rsqrt(mad(v.z, v.z, mad(v.x, v.x, v.y * v.y))), second);
}

float octahedral_part(uint v, bool second)
{
    return second ? mad(0.000488400517f, float(v), -1.0f) : mad(asfloat(0x39800801u) * float(v), 2.0f, -1.0f);
}

float3 octahedral(float3 rgb, bool second)
{
    uint lo = (uint(255.0f * rgb.y) << 8u) | uint(255.0f * rgb.x);
    uint all = (uint(255.0f * rgb.z) << 16u) | lo;
    float x = octahedral_part(lo & 0xfffu, second), y = octahedral_part(field(all, 12u, 12u), second);
    float z = (1.0f - abs(x)) - abs(y);
    float fold = saturate(-z);
    float fy = 0.0f <= y ? -fold : fold, fx = 0.0f <= x ? -fold : fold;
    y = y + fy;
    x = x + fx;
    return unit(float3(x, y, z), second);
}

// ---------------------------------------------------------------------------------------------------
// The shadow map's edge, as in shaders/replace/be6ce5d849d51127.compute.hlsl.

// The eight samples of the search (sin and cos parts of the offset, distance, weight) and their rings.
static const float4 EDGE_TAPS[8] = {
    asfloat(uint4(0xbf6c835eu, 0x3ec3ef15u, 0x3da646e2u, 0x3f6b3724u)),
    asfloat(uint4(0x3ec3ef15u, 0xbf6c835eu, 0x3e32e2adu, 0x3f534755u)),
    asfloat(uint4(0x3ec3ef06u, 0x3f6c8362u, 0x3e94297eu, 0x3f35eb41u)),
    asfloat(uint4(0xbf6c835bu, 0xbec3ef25u, 0x3ed80000u, 0x3f140000u)),
    asfloat(uint4(0x3f6c835cu, 0xbec3ef23u, 0x3f11ee76u, 0x3edc2314u)),
    asfloat(uint4(0xbec3ef25u, 0x3f6c835bu, 0x3f3b7d19u, 0x3e8905ceu)),
    asfloat(uint4(0xbec3ef05u, 0xbf6c8362u, 0x3f686106u, 0x3dbcf7d0u)),
    asfloat(uint4(0x3f6c835bu, 0x3ec3ef25u, 0x3f8c2f83u, 0xbdc2f830u)),
};
static const float2 EDGE_RINGS[8] = {
    asfloat(uint2(0xba800000u, 0x3bd80001u)),
    asfloat(uint2(0xbbd80001u, 0x3cfa0003u)),
    asfloat(uint2(0xbcfa0003u, 0x3dab8001u)),
    asfloat(uint2(0xbdab8001u, 0x3e364000u)),
    asfloat(uint2(0xbe364000u, 0x3ea66000u)),
    asfloat(uint2(0xbea66000u, 0x3f095000u)),
    asfloat(uint2(0xbf095000u, 0x3f52f000u)),
    asfloat(uint2(0xbf52f000u, 0x3f998800u)),
};

struct ShadowEdge
{
    float2 at;       // the receiver's place in the cascades' depth
    float2 texel;    // a texel across, a quarter of one down
    float depth;     // the receiver's
    float pen_r;     // the search's radius in texels
    float z_mul;     // from a difference in depth to a penumbra
    float blend;
    float z_step;    // the search's step in depth
    float slope;     // the depth bias at the end of its dither
    float dither;    // where in its dither the depth of the receiver stands
    bool wide;       // the title searches here
    bool away;       // the surface is turned away from the sun
};

float edge_compare(ShadowEdge e, float2 d, float z) { return cascades.SampleCmpLevelZero(smp3, mad(e.texel, d, e.at), z); }

// The title's three compares and, for a wide penumbra, its search with 8 samples and their rings, at the angle s = sin,
// c = cos (light.x) and half a turn on (light.y). z: the depth to compare at each. Returns whether the two hold more than
// light alone or shadow alone.
bool edge_pair(ShadowEdge e, float s, float c, float2 z, out float2 light)
{
    float2 d0 = float2(2.0f * s, 2.0f * c), d1 = float2(-c, s), d2 = float2(0.5f * s, -0.5f * c);
    float2 cmp_sum = float2(edge_compare(e, d0, z.x) + edge_compare(e, d1, z.x) + edge_compare(e, d2, z.x),
                            edge_compare(e, -d0, z.y) + edge_compare(e, -d1, z.y) + edge_compare(e, -d2, z.y));
    light = asfloat(0x3eaaaaabu) * cmp_sum;
    uint hit_mask = 0u;
    bool2 lit = or(!e.away, FAINT <= light);
    if (e.wide && any(lit)) {
        float2 across = e.texel.x * (e.pen_r * float2(s, c)), down = e.texel.y * (e.pen_r * float2(s, c));
        float dz = e.pen_r * (mad(e.blend, 0.5f, 0.5f) * (e.z_step + e.z_step));
        float2 sum_wd = 0.0f, sum_w = 0.0f;
        [loop]
        for (uint k = 0u; k < 8u; ++k) {
            float4 tap = EDGE_TAPS[k];
            float2 d = float2(mad(tap.y, across.y, tap.x * across.x), mad(tap.y, down.x, -(tap.x * down.y)));
            float2 depth = float2(cascades.SampleLevel(smp2, mad(tap.z, d, e.at), 0.0f).x, cascades.SampleLevel(smp2, mad(-tap.z, d, e.at), 0.0f).x);
            bool2 hit = mad(-tap.z, dz, z) > depth;
            hit_mask |= (hit.x ? 1u << k : 0u) | (hit.y ? 0x100u << k : 0u);
            float2 w = select(hit, tap.w, 0.0f);
            sum_wd = mad(w, depth, sum_wd);
            sum_w += w;
        }
        float2 pen = select(sum_w != 0.0f, e.z_mul * mad(-(1.0f / max(asfloat(0x3727c5acu), sum_w)), sum_wd, z), 0.0f);
        pen = max(0.03125f, saturate(pen * (1.0f / e.pen_r)));
        float2 pen2 = pen * pen;
        float2 seen = e.away ? (float2)asfloat(0x3a800000u) : asfloat(0x3a800000u) * light;
        [loop]
        for (uint n = 0u; n < 8u; ++n)
            seen += select(bool2(hit_mask & (1u << n), hit_mask & (0x100u << n)), 0.0f, saturate(EDGE_RINGS[n].x + min(EDGE_RINGS[n].y, pen2)));
        seen *= 1.0f / pen2;
        if (e.away) seen *= light;
        float2 sq = seen * seen;
        light = mad(e.blend * saturate(3.0f * pen), mad(sq, mad(-2.0f, seen, 3.0f), -sq), sq);
    }
    if (e.wide) light = select(lit, light, 0.0f);
    return any(light != 0.0f) && (hit_mask != 0u || any(cmp_sum != 3.0f));
}

// Angles a quarter turn apart, averaged in the frame itself: two where they find nothing but light or nothing but shadow, else four.
float edge_light(ShadowEdge e, float turn)
{
    float s = hwsin(turn), c = hwcos(turn), mean = 0.0f;
    [loop]
    for (uint q = 0u; q < 2u; ++q) {
        // The angle and the dither of the depth bias are one number: turn both.
        float2 turned = float2(hwfract(e.dither + 0.25f * q), hwfract(e.dither + 0.25f * q + 0.5f));
        float2 light;
        bool mixed = edge_pair(e, q == 0u ? s : c, q == 0u ? c : -s, mad(-e.slope, turned - e.dither, e.depth), light);
        float half_q = 0.5f * (light.x + light.y);
        if (q == 0u) mean = half_q;
        else if (mixed) mean = 0.5f * (mean + half_q);
        if (!mixed) break;
    }
    return mean;
}

// ---------------------------------------------------------------------------------------------------
// The surface.

static const uint MATERIAL[32] = {
    0x0u,     0x1u,     0x4u,     0x2u,     0x40u,    0x10u,    0x80u,    0x8u,
    0x1000u,  0x200u,   0x4000u,  0x8000u,  0x18000u, 0x5u,     0x8001u,  0x18001u,
    0x3u,     0x1001u,  0xcu,     0x2cu,    0xau,     0x422u,   0x622u,   0x240u,
    0x8040u,  0x8200u,  0x21000u, 0x21010u, 0x40000u, 0x2020u,  0x0u,     0x0u,
};
static const uint BOTH_SIDES = 0x490u;    // materials that are shaded turned away from the sun too: path 1
static const uint THROUGH = 1u << 24u;    // light comes through it; a bit the title's flags leave free

struct Surface
{
    uint2 at;
    float3 n;
    float z;          // along the view, of depth_signed
    float z_light;    // of the layer the light falls on
    float slope;      // the bias its roughness calls for
    uint flags;       // MATERIAL and what is added to it
    uint stencil;
    uint entity;
    uint material;
    float dither;     // of the noise texture
    float soft;       // of the softness map
};

struct Frame
{
    float4 target;    // size of the picture, one over it
    float proj_a, proj_b1;
    float slope_unit;
    uint number;
    uint tile_flags;
};

float linear_depth(float d, Frame f) { return f.proj_a * (1.0f / (f.proj_b1 - d)); }

float2 screen(uint2 p, Frame f) { return float2(f.target.z * (0.5f + float(p.x)), f.target.w * (0.5f + float(p.y))); }

float3 view_ray(uint2 p, Frame f, bool second)
{
    float2 uv = screen(p, f);
    float x = cb128[0].w * (cb128[4].x + mad(uv.x, 2.0f, -1.0f));
    if (second) {
        // (It is never below -1. The max keeps dxc from adding the 1 to the jitter first.)
        float y = cb128[1].w * (cb128[4].y + max(1.0f - mad(0.5f + float(p.y), f.target.w, uv.y), -2.0f));
        return mad(cb128[1].xyz, y, mad(cb128[0].xyz, x, -cb128[2].xyz));
    }
    float y = cb128[1].w * (cb128[4].y - mad(uv.y, 2.0f, -1.0f));
    return mad(cb128[1].xyz, y, cb128[0].xyz * x) - cb128[2].xyz;
}

// A second layer over the material: decals with frames of their own, wetness.
void overlay(float width, float rough, float4 sub, bool second, inout Surface s, inout float gloss, out float through)
{
    uint lin = uint(mad(width, float(s.at.y), float(s.at.x)));
    float4 on = overlay_normal.Load(int3(s.at, 0));
    float4 mask = overlay_mask.Load(int3(s.at, 0));
    uint bit = (1u << (lin & 31u)) & asuint(overlay_bits[min(lin >> 5u, MAX_INDEX)].x);
    float3 o = octahedral(on.xyz, second);
    float weight = 1.0f - on.w, blend = 0.0f;
    uint apply = 0u;
    through = 0.0f;
    if ((s.flags & 0x2000u) == 0u) {
        if (((s.flags >> 10u) & 1u) != 0u) {
            apply = field(uint(255.0f * rough), 6u, 1u);
            uint b = uint(255.0f * mask.y);
            uint index = ((b << 8u) & 0x700u) | uint(255.0f * mask.x);
            float share = (b & 8u) == 0u ? mask.z : 0.0f;
            float3 N = float3(0.0f, 0.0f, 1.0f), T = float3(1.0f, 0.0f, 0.0f), B = float3(0.0f, 1.0f, 0.0f), bent = s.n;
            if (index != 0x7ffu) {
                float4 r = asfloat(t1.Load4(min(index * 32u + bias(28u), MAX_BYTE)));
                N = float3(r.w, asfloat(t1.Load(min(index * 32u + 16u + bias(28u), MAX_BYTE))), asfloat(t1.Load(min(index * 32u + 20u + bias(28u), MAX_BYTE))));
                float d = mad(r.z, N.z, mad(r.x, N.x, r.y * N.y));
                T = unit(mad(-N, d, r.xyz), second);
                B = unit(float3(mad(r.y, N.z, -(r.z * N.y)), mad(r.z, N.x, -(r.x * N.z)), mad(r.x, N.y, -(r.y * N.x))), second);
                if (1.0f > mask.z) {
                    float2 q = ripples.SampleLevel(smp0, cb132[3].w * sub.yz, 0.0f).xy;
                    float dy = cb132[3].z * mad(q.y, 2.0f, -1.0f), dx = cb132[3].z * mad(q.x, 2.0f, -1.0f);
                    bent = unit(mad(1.0f - mask.z, mad(T, dx, B * dy), s.n), second);
                }
            }
            o = unit(mad(weight, o - bent, bent), second);
            uint flags = s.flags | 1u;
            if (index != 0x7ffu && asfloat(0x3ca0a0a1u) < share) {
                float uy = mad(sub.z, 2.0f, -1.0f), ux = mad(sub.y, 2.0f, -1.0f);
                float3 w = mad(ux, T, uy * B);
                float power = saturate(sqrt(mad(ux, ux, uy * uy)) * cb132[5].x);
                float r = rsqrt(mad(w.z, w.z, mad(w.x, w.x, w.y * w.y)));
                power = exp2(cb132[5].z * log2(power));
                w = mad(w, -r, -N);
                if (second) {
                    w = mad(-power, cb132[5].y * w, mad(cb132[5].y, w, N));
                } else {
                    w = mad(cb132[5].y, w, N);
                    w = mad(N - w, power, w);
                }
                r = rsqrt(mad(w.z, w.z, mad(w.x, w.x, w.y * w.y)));
                w = mad(w, r, -s.n);
                gloss = cb132[4].x;
                s.n = unit(mad(share, w, s.n), second);
                flags = s.flags | 0x805u;
            }
            s.flags = flags;
            blend = weight;
            s.slope = 0.0f;
        }
    } else {
        s.flags |= 16u;
        if (((uint(255.0f * mask.x) & 0x80u) | bit) != 0u) apply = field(uint(255.0f * rough), 6u, 1u);
        if (bit != 0u) {
            blend = weight;
            o = unit(mad(o - s.n, weight, s.n), second);
        }
        s.slope = 0.0f;
        through = mask.w;
    }
    if (apply != 0u && ((s.flags & 0x400u) | bit) != 0u) s.n = unit(mad(o - s.n, blend, s.n), second);
}

// Reads the surface. False: the sun has nothing to do with it.
bool read_surface(uint2 p, Frame f, bool second, out Surface s, out float gloss)
{
    int3 at = int3(p, 0);
    float4 g27 = gbuffer_normal.Load(at);
    float g21 = gbuffer_material.Load(at).w;
    float4 g26 = gbuffer_rough.Load(at);
    float d = depth_signed.Load(at).x;
    float4 g24 = gbuffer_sub.Load(at);
    s.stencil = stencil.Load(at).y;
    s.at = p;
    // Not wanted before the constants are there, but they can come beside the rest.
    s.dither = noise.Load(int4(p & 63u, 0, 0)).x;
    s.soft = softness.Load(at).x;
    gloss = 1.0f - g27.x;
    s.n = octahedral(g27.yzw, second);
    s.z = linear_depth(abs(d), f);
    s.z_light = s.z;
    s.entity = (uint(255.0f * g26.w) << 8u) | uint(255.0f * g26.z);
    s.material = uint(255.0f * g21) & 31u;
    s.flags = MATERIAL[s.material];
    float r2 = mad(g26.x, 2.0f, -1.0f);
    s.slope = second ? f.slope_unit * (mad(g26.x, asfloat(0x40b84a12u), -2.87952089f) * abs(r2)) : (r2 * abs(r2)) * (asfloat(0x40b84a12u) * (f.slope_unit * 0.5f));
    float through = g24.w;   // as it is for material 6
    if ((s.flags & 0x80u) == 0u) {
        if ((s.flags & 0x2400u) == 0u) {
            // A positive w lets light through the materials 2, 3, 4, 5, 7, 11, 12, 18, 19, 20 and 28; 27 keeps it in four bits.
            bool positive = ((0x101c18bcu >> s.material) & 1u) != 0u && 0.0f < g24.w;
            s.flags |= positive ? 16u : 0u;
            through = s.material == 27u ? asfloat(0x3d888889u) * float(field(uint(255.0f * g24.w), 4u, 4u)) : positive ? g24.w : 0.0f;
        } else {
            overlay(f.target.x, g26.x, g24, second, s, gloss, through);
        }
    }
    s.flags |= 0.0f < through ? THROUGH : 0u;
    if ((s.stencil & 7u) == 7u) return false;
    if ((s.flags & BOTH_SIDES) != 0u) return true;
    float3 sun = asfloat(rs128.Load3(272u + bias(0u)));
    return !(0.0f > asfloat(0x3c23d70au) + mad(sun.z, -s.n.z, mad(s.n.x, -sun.x, -(sun.y * s.n.y))));
}

// ---------------------------------------------------------------------------------------------------
// The way of the light: clouds, air, the cascade.

struct Sunlight
{
    ShadowEdge edge;
    float cloud;       // what the clouds leave of the light
    float shade;       // what a thin material leaves of it
    float fade_add;    // behind the last cascade all is lit
    float fade;
    bool on;           // there are cascades
    bool tinted;       // something coloured stands in the way
};

// Air between the sun and the surface makes the edge softer.
float softer(float3 world, float soft, float down, bool second)
{
    uint how = asuint(cb131[115].w);
    float3 origin = constant(ORIGIN).xyz;
    float up = world.z - origin.z;
    if ((how & 3u) == 0u || !(cb131[116].w > up)) return soft;
    float3 a = cb131[115].xyz, b = cb131[116].xyz;
    if ((how & 8u) != 0u) {
        float2 q = world.xy - origin.xy;
        float4 near = cb134[0], far = cb134[1];
        float2 off = second ? mad(-0.5f, far.zw, q) - far.xy : q - mad(0.5f, far.zw, far.xy);
        float2 edge = saturate(abs(off) * (1.0f / (far.zw * 0.5f)));
        float k = saturate(5.00000048f * (-0.800000012f + max(edge.x, edge.y)));
        float2 uf = float2((q.x - far.x) * (1.0f / far.z), mad(-(q.y - far.y), 1.0f / far.w, 1.0f));
        float2 un = float2((q.x - near.x) * (1.0f / near.z), mad(-(q.y - near.y), 1.0f / near.w, 1.0f));
        k = second ? (k * k) * mad(-2.0f, k, 3.0f) : k * (k * mad(-2.0f, k, 3.0f));
        float4 m = air_far_a.SampleLevel(smp1, uf, 0.0f);
        m = mad(air_near_a.SampleLevel(smp1, un, 0.0f) - m, k, m);
        float4 n = air_far_b.SampleLevel(smp1, uf, 0.0f);
        n = mad(air_near_b.SampleLevel(smp1, un, 0.0f) - n, k, n);
        a = times(m.xyz, m.w, second);
        b = times(n.xyz, n.w, second);
    }
    if ((how & 40u) == 40u) {
        a = cb131[115].xyz * a;
        b = cb131[116].xyz * b;
    }
    if ((how & 16u) != 0u) {
        a = mad(cb131[112].w, cb131[112].xyz - a, a);
        b = mad(cb131[112].w, cb131[113].xyz - b, b);
    }
    float path = max(0.0f, (cb131[116].w - up) * (1.0f / max(FAINT, -down)));
    float3 m = max(b, a);
    float sum = (m.x + m.y) + m.z, per_step = constant(4u).w;
    float thick = second ? per_step * ((-1.44269502f * sum) * path) : -1.44269502f * (per_step * (sum * path));
    return max(soft, 1.0f - exp2(thick));
}

// How near a cascade's end a place is; `deep`: along the light too.
float off_middle(float3 p, bool deep)
{
    float m = max(abs(p.x), abs(p.y));
    return deep ? max(5.00000048f * max(0.0f, -0.400000006f + abs(-0.5f + p.z)), m) : m;
}

// Everything up to the look into the shadow map. jitter: the pixel's own dither in this frame.
Sunlight sunlight(inout Surface s, float gloss, Frame f, bool second, out float jitter)
{
    Sunlight l = (Sunlight)0;
    float3 ray = view_ray(s.at, f, second);
    if (0.0f == gloss && (s.flags & 0x40u) != 0u) s.z_light = linear_depth(depth_front.Load(int3(s.at, 0)).x, f);
    float3 world = mad(ray, s.z_light, cb128[3].xyz);

    l.cloud = 1.0f;
    if ((f.tile_flags & 8u) != 0u) {
        float2 levels = constant(LEVELS).xy;
        float4 m0 = constant(CLOUDS), m1 = constant(CLOUDS + 1u), m2 = constant(CLOUDS + 2u);
        float cx = m0.w + mad(m0.z, world.z, mad(m0.y, world.y, m0.x * world.x));
        float cy = m1.w + mad(m1.z, world.z, mad(m1.y, world.y, m1.x * world.x));
        float cz = m2.w + mad(m2.z, world.z, mad(m2.y, world.y, m2.x * world.x));
        float ax = abs(mad(cx, 2.0f, -1.0f)), ay = abs(mad(cy, 2.0f, -1.0f)), out_of = 1.0f;
        float3 c = 0.0f;
        if (!(ax > 1.0f) && !(ay > 1.0f)) {
            c = cloud_map.SampleLevel(smp1, float2(cx, cy), 1.0f).xyz;
            out_of = saturate(10.0f * (-0.899999976f + max(ax, ay)));
        }
        float seen = saturate(levels.y + exp2(-1.44269502f * min(c.z, max(0.0f, mad(cz, c.y, -c.x)))));
        l.cloud = mad(out_of, levels.x - seen, seen);
    }

    jitter = hwfract(mad(0.618034005f, float(f.number & 63u), s.dither));
    uint thin = 0u;
    if ((s.flags & THROUGH) != 0u && (s.stencil & 7u) == 0u) {
        uint link = t3.Load(min(s.entity * 48u + 12u + bias(24u), MAX_BYTE)) >> 16u;
        uint w = t0.Load(min(link * 32u + 24u + bias(30u), MAX_BYTE));
        thin = field(w, 20u, 1u) | ((w & 0x300000u) == 0x200000u ? 2u : 0u);
    }
    float3 sun = constant(SUN).xyz;
    float facing = mad(sun.z, s.n.z, mad(sun.x, s.n.x, sun.y * s.n.y));
    l.shade = 1.0f;
    if ((thin & 1u) != 0u) {
        float t = saturate(5.0f * facing), u = mad(-2.0f, t, 3.0f);
        l.shade = saturate(second ? mad(-(t * t), u, 1.0f) : mad(-t, t * u, 1.0f));
    }
    l.on = kept[3u].w != 0u;
    if (!l.on) return l;

    float3 x_to = constant(0u).xyz, y_to = constant(1u).xyz;
    float4 z_to = constant(2u);
    float3 ls = mad(z_to.xyz, ray.z, mad(y_to, ray.y, x_to * ray.x)) * s.z_light;

    uint2 fading = kept[8u].zw;
    float4 texel = constant(21u);
    bool deep = kept[SUN].w != 0u;
    float half_unit = f.slope_unit * 0.5f;
    float lean = s.slope * mad(ray.z, -s.n.z, mad(s.n.x, -ray.x, -(s.n.y * ray.y)));
    float receiver = mad(1.5f, abs(med3(lean, f.slope_unit * -0.5f, half_unit)), s.material != 6u ? 0.5f * min(abs(s.slope), half_unit) : 0.0f);
    float4 pen0 = constant(5u), pen1 = constant(6u);
    float3 reach = second ? mad(pen1.xyz, -texel.z, mad(-z_to.w, jitter, 0.5f)) : 0.5f - mad(texel.z, pen1.xyz, z_to.w * jitter);

    float3 p0 = mad(constant(9u).xyz, ls, constant(13u).xyz), p1 = mad(constant(10u).xyz, ls, constant(14u).xyz);
    float3 p2 = mad(constant(11u).xyz, ls, constant(15u).xyz), p3 = mad(constant(12u).xyz, ls, constant(16u).xyz);
    float m0 = off_middle(p0, deep), m1 = off_middle(p1, deep), m2 = off_middle(p2, deep), m3 = off_middle(p3, deep);
    uint fits = 8u;
    if (m0 < reach.x) {
        bool drawn = true;
        if (kept[LEVELS].w != 0x3f800000u) {
            uint i = uint(f.target.x) * s.at.y + s.at.x;
            drawn = (t2.Load(min((i >> 5u) * 4u + bias(26u), MAX_BYTE)) & (1u << (i & 31u))) != 0u;
        }
        fits = drawn ? 9u : 8u;
    }
    fits |= (m1 < reach.y ? 2u : 0u) | (m2 < reach.z ? 4u : 0u);
    uint c = firstbitlow(fits);
    float cf = float(c);
    float3 p = c == 0u ? p0 : c == 1u ? p1 : c == 2u ? p2 : p3;

    l.fade = 1.0f;
    if (fading.x != 0u) {
        float m = min(1.0f, min(min(m0, m1), m2));
        if (uint(int(asfloat(fading.y))) != 3u) m = min(m, m3);
        float t = mad(m, asfloat(0x41855556u), -7.0f), a = saturate(t);
        l.fade = saturate(second ? mad(m, asfloat(0x41855556u), -6.0f) : t + 1.0f);
        l.fade_add = a * a;
    }

    float far = saturate(-0.0500000007f * (-35.0f + s.z_light));
    float shrink = 1.0f / mad(cf, far + far, 1.0f);
    float z_scale = constant(9u + c).z;
    float tilt = saturate(facing + 1.0f) * (1.0f / texel.x);
    float least = constant(17u)[c], more = constant(18u)[c], most = constant(19u)[c];
    bool away = 0.0f < facing, bent = (thin & 2u) != 0u && away && c == 0u;
    float slope = min(mad(more, tilt, least), most);
    float k = mad(7.0f, 1.0f - abs(facing), 2.0f);
    float z = mad(-(receiver * shrink), z_scale, p.z), extra = bent ? times(k, least, second) : least;
    if (second) z = mad(-slope, bent ? k + jitter : jitter, z - extra);
    else z = z - (extra + (bent ? mad(slope, k, jitter * slope) : jitter * slope));

    float soft = saturate(softer(world, saturate(1.33333337f * (1.0f - l.cloud)), z_to.z, second));
    float pen_r = pen1[c];
    float z_mul = constant(7u)[c] * mad(pen0.y, soft, pen0.x);
    float how_soft = (s.stencil & 8u) == 0u ? s.soft : 1.0f;
    float blend = 0.0f;
    if (0.0f < how_soft) {
        blend = how_soft;
        pen_r = pen_r * mad(how_soft, pen0.z + -1.0f, 1.0f);
    }
    float2 at = float2(0.5f + p.x, second ? 0.25f * ((0.5f + cf) + p.y) : mad(0.25f, p.y, 0.25f * (0.5f + cf)));
    l.tinted = !second && tint_depth.SampleLevel(smp2, at, 0.0f).x < z;
    // The coarse map knows where there is nothing but light or nothing but shadow.
    bool narrow = c == 3u || 2.0f > pen_r;
    if (!narrow && asuint(cb128[18].y) != 0u) {
        float2 around = coarse_depth.SampleLevel(smp2, at, 0.0f).xy;
        narrow = z > mad(0.5f, z_scale, around.y) || !(2.0f < z_mul * (z - around.x));
    }
    l.edge.at = at;
    l.edge.texel = float2(texel.z, 0.25f * texel.w);
    l.edge.depth = z;
    l.edge.pen_r = pen_r;
    l.edge.z_mul = z_mul;
    l.edge.blend = blend;
    l.edge.z_step = least;
    l.edge.slope = slope;
    l.edge.dither = jitter;
    l.edge.wide = !narrow;
    l.edge.away = away;
    return l;
}

// The angle a dither stands for, in turns. The first pixel's goes through radians and back.
float turn_of(float jitter, bool second)
{
    if (second) return jitter - trunc(jitter);
    float a = PI * (jitter + jitter);
    return mad(a, PER_TURN, -trunc(PER_TURN * a));
}

// The dither of the pixel beside this one.
float turn_beside(uint2 at, Frame f, bool second)
{
    return turn_of(hwfract(times(float(f.number & 63u), 0.618034005f, true) + noise.Load(int4((at.x & 63u) ^ 1u, at.y & 63u, 0, 0)).x), second);
}

// ---------------------------------------------------------------------------------------------------
// The light of the half-size pass, for the tiles that have some.

float half_size_light(uint2 p, float z, float faded, Frame f, bool second)
{
    uint how = asuint(cb128[17].z);
    float add = ((how >> 1u) & 1u) != 0u ? 0.0f : faded;
    if ((how & 2u) != 0u) {
        float v = asfloat(0x3b808081u) * float(half_light.Load(int3(p, 0)).x & 0xffu);
        return saturate(mad(v, v, add));
    }
    uint2 shift = rs130.Load2(1532u + bias(4u));
    float fy = hwfract(asfloat(0x3eaaaaabu) * float(shift.y + p.y)), fx = hwfract(asfloat(0x3eaaaaabu) * float(shift.x + p.x));
    uint i = (f.number + uint(int(second ? mad(9.0f, fy, 3.0f * fx) : mad(3.0f, fx, 3.0f * (3.0f * fy))))) % 9u;
    float a = asfloat(0x3f666666u);
    if (i != 0u) a = 0.100000001f * float(field(0x18476352u, (i * 4u + 28u) & 28u, 4u));
    float t = second ? mad(a, 0.5f, -trunc(0.5f * a)) : mad(PI * a, PER_TURN, -trunc(PER_TURN * (PI * a)));
    float c = hwcos(t), s = hwsin(t), x = float(p.x), y = float(p.y);
    uint y_p = uint(mad(1.04999995f, c, y)) >> 1u, x_m = uint(mad(1.04999995f, -c, x)) >> 1u, x_p = uint(mad(1.04999995f, c, x)) >> 1u;
    uint x_s = uint(mad(1.04999995f, s, x)) >> 1u, y_s = uint(mad(1.04999995f, s, y)) >> 1u, y_m = uint(mad(1.04999995f, -s, y)) >> 1u;
    int3 q0 = int3(x_s, y_p, 0), q1 = int3(x_m, y_s, 0), q2 = int3(x_p, y_m, 0), q3 = int3(x_m, y_m, 0);
    float4 d = float4(half_depth.Load(q0).x, half_depth.Load(q1).x, half_depth.Load(q2).x, half_depth.Load(q3).x);
    uint4 h = uint4(half_light.Load(q0).x, half_light.Load(q1).x, half_light.Load(q2).x, half_light.Load(q3).x);
    uint own = half_light.Load(int3(p >> 1u, 0)).x;
    float4 w = select(asfloat(0x3d99999au) > abs(mad(-abs(z), 1.0f / abs(d), 1.0f)), 1.0f, 0.0f);
    float4 v = asfloat(0x3b808081u) * float4(h & 0xffu);
    v = v * v;
    float sum_w = ((w.x + w.y) + w.z) + w.w;
    float sum = mad(w.w, v.w, mad(w.z, v.z, mad(w.y, v.y, w.x * v.x)));
    bool marked = ((h.x | h.y | h.z | h.w | own) & 0x2000u) != 0u;
    float o = asfloat(0x3b808081u) * float(own & 0xffu);
    o = marked ? 0.0f : o * o;
    float r = sum_w == 0.0f ? o : (1.0f / sum_w) * sum;
    return marked ? r : saturate(add + r);
}

// ---------------------------------------------------------------------------------------------------
// The contact shadow: a walk towards the sun through the depth of the picture.

struct Walk
{
    float3 pos, step;       // on the screen and in depth
    float t, grow, jitter;
    float near_op, far_op, near_bias, far_bias;
    float thick;
    float light;
    float ground, share;    // how the light is put to use
    uint how;               // IN_DEPTH and so on
};
static const uint IN_DEPTH = 1u;    // compare in depth, not with the thickness of a step
static const uint IN_PARTS = 2u;    // the far steps only if somebody sees something there
static const uint FAR_TOO = 4u;     // what is not marked as near counts in the far steps
static const uint SEEN = 8u;        // something near stands at the far end

// Four steps. Their places follow from each other without the picture, so the four looks at it go out together.
float four_steps(inout Walk w, bool far_part, bool from_start, bool second)
{
    Texture2D<float4> map = heap_tex2d(min(cb133[33].z & 0x07ffffffu, TITLE_LIMIT));
    float zb = cb128[3].w;
    float4 d, z, t;
    [unroll]
    for (uint i = 0u; i < 4u; ++i) {
        if (i != 0u || !from_start) {
            w.pos += w.step;
            w.step = times(w.step, w.grow, second);
            w.t = times(w.t, w.grow, second);
        }
        float3 q = mad(w.step, w.jitter, w.pos);
        d[i] = map.SampleLevel(smp4, q.xy, 0.0f).x;
        z[i] = q.z;
        t[i] = w.t;
    }
    bool4 near = 0.0f > d;
    d = abs(d);
    float4 op = select(near, w.near_op, (!far_part || (w.how & FAR_TOO) != 0u) ? w.far_op : 0.0f), v;
    if ((w.how & IN_DEPTH) != 0u) {
        float4 rest = second ? (zb + 1.0f) - d : zb + (1.0f - d), mine = second ? (zb + 1.0f) - z : zb + (1.0f - z);
        v = select(mine < select(near, w.near_bias, w.far_bias) * rest, mad(select(d < z, 0.0f, -1.0f), op, 1.0f), 1.0f);
    } else {
        v = select(abs(mad(t, w.thick, z) - d) < t * w.thick, 1.0f - op, 1.0f);
    }
    return from_start ? ((v.x * v.y) * v.z) * v.w : (((w.light * v.x) * v.y) * v.z) * v.w;
}

// The normal the depth of the picture gives.
float3 depth_normal(uint2 p, float3 own, Frame f, bool second)
{
    int2 last = int2(int(f.target.x + -1.0f), int(f.target.y + -1.0f));
    int dy = float(p.y) == f.target.y + -1.0f ? -1 : 1, dx = f.target.x + -1.0f == float(p.x) ? -1 : 1;
    int2 q = int2(clamp(int(p.x), 0, last.x), clamp(int(p.y), 0, last.y));
    int qx = clamp(int(p.x) + dx, 0, last.x), qy = clamp(int(p.y) + dy, 0, last.y);
    float d1 = depth_signed.Load(int3(qx, q.y, 0)).x, d2 = depth_signed.Load(int3(q.x, qy, 0)).x;
    float4 r0 = asfloat(rs129.Load4(8u + bias(2u))), r1 = asfloat(rs129.Load4(24u + bias(2u)));
    float3 r2 = asfloat(rs129.Load3(40u + bias(2u)));
    float3 to_x = float3(r0.z, r1.y, r2.x), to_y = float3(r0.w, r1.z, r2.y), to_z = float3(r1.x, r1.w, r2.z);
    float2 xy = 0.5f + float2(p), ab, two = float2(dx, dy) * 2.0f;
    float3 a, b;
    if (second) {
        ab = float2(mad(xy.x * 2.0f, f.target.z, -1.0f), mad(-(xy.y + xy.y), f.target.w, 1.0f));
        a = mad(to_x, mad(two.x, f.target.z, ab.x), mad(to_y, ab.y, to_z));
        b = mad(to_x, ab.x, mad(to_y, ab.y - f.target.w * two.y, to_z));
    } else {
        ab = float2(mad(f.target.z * xy.x, 2.0f, -1.0f), mad(f.target.w * xy.y, -2.0f, 1.0f));
        a = mad(to_x, mad(f.target.z, two.x, ab.x), to_y * ab.y) + to_z;
        b = mad(to_x, ab.x, to_y * mad(f.target.w, -two.y, ab.y)) + to_z;
    }
    a = mad(linear_depth(abs(d1), f), a, -own);
    b = mad(linear_depth(abs(d2), f), b, -own);
    float3 n = float3(mad(a.z, b.y, -(a.y * b.z)), mad(a.x, b.z, -(a.z * b.x)), mad(a.y, b.x, -(a.x * b.y)));
    float r = rsqrt(mad(n.z, n.z, mad(n.x, n.x, n.y * n.y)));
    return unit(times(n, dx != dy ? -r : r, second), second);
}

Walk start_walk(Surface s, float jitter, float faded, Frame f, bool second)
{
    Walk w;
    float2 uv = screen(s.at, f);
    float3 own = times(view_ray(s.at, f, second), s.z, second), from = mad(cb128[6].w, s.z * s.n, own);
    float use = second ? saturate(mad(faded, -2.0f, 1.0f)) : 1.0f - saturate(faded + faded);
    bool near_one = (s.stencil & 8u) != 0u, whole = use == 0.0f;
    bool special = (near_one || (s.stencil & 3u) == 1u) && whole;
    float near_bias, opacity, far_bias, length;
    if (special) {
        near_bias = cb128[11].z;
        opacity = cb128[9].z;
        far_bias = cb128[15].z;
        length = cb128[11].y;
    } else {
        near_bias = mad(cb128[7].y, use, cb128[6].y);
        opacity = mad(cb128[7].z, use, cb128[6].z);
        far_bias = mad(use, cb128[15].y, cb128[15].x);
        length = mad(cb128[7].x, use, cb128[6].x);
    }
    if (!whole) {
        float4 far = cb128[16];
        float t = saturate((s.z - far.x) * (1.0f / (far.y - far.x)));
        t = second ? (t * t) * mad(-2.0f, t, 3.0f) : t * (t * mad(-2.0f, t, 3.0f));
        opacity = mad(t, cb128[17].x - opacity, opacity);
        length = mad(t, far.w - length, length);
        far_bias = mad(far.z - far_bias, t, far_bias);
    }
    // Away from the surface, along the normal of the picture's depth where the surface's own says little.
    if (((s.stencil >> 6u) & 1u) != 0u || special || ((s.flags & THROUGH) != 0u && (s.flags & 0xc20u) == 0u && (s.stencil & 7u) != 5u)) {
        float3 g = depth_normal(s.at, own, f, second);
        float c = mad(g.z, s.n.z, mad(g.x, s.n.x, g.y * s.n.y));
        c = c * c;
        from = mad(g, mad(0.00499999989f, jitter, asfloat(0x3ba3d70au)) * saturate(mad(-c, c, 1.0f)), from);
    }
    float reach = length * max(s.z, special ? asfloat(0x3ecccccdu) : 2.5f), full = sqrt(opacity), len;
    uint how = asuint(cb128[15].w);
    if (whole) {
        len = min(special ? asfloat(0x3e4ccccdu) : 8.0f, reach);
    } else {
        len = mad(use, mad(mad(0.649999976f, use, 1.0f), reach, -8.0f), 8.0f);
        how = use > jitter ? how & ~16u : how;
    }
    float3 sun = constant(SUN).xyz;
    w.ground = -0.0f > mad(sun.z, s.n.z, mad(sun.x, s.n.x, sun.y * s.n.y)) ? 1.0f : 0.0f;
    w.share = saturate(s.z * (1u < (s.stencil & 7u) - 3u && !special ? cb128[9].w : asfloat(0x3c4ccccdu)));

    float3 to = from - times(sun, len, second);
    float4 clip = mad(cb128[33], to.z, mad(cb128[32], to.y, cb128[31] * to.x));
    float2 zw = mad(constant(TO_DEPTH + 2u).zw, from.z, mad(constant(TO_DEPTH + 1u).zw, from.y, constant(TO_DEPTH).zw * from.x));
    zw = constant(TO_DEPTH + 3u).zw + zw;
    float steps = special ? 6.0f : 32.0f, part = 1.0f / steps, rz = 1.0f / zw.y, z0 = times(zw.x, rz, second);
    float2 half_c;
    float clip_y = -cb128[34].y - clip.y;
    clip = cb128[34] + clip;
    float rw = 1.0f / clip.w;
    if (second) half_c = float2((clip.x + clip.w) * 0.5f, (clip_y + clip.w) * 0.5f);
    else half_c = float2(mad(0.5f, clip.x, 0.5f * clip.w), mad(0.5f, clip.w, -0.5f * clip.y));
    float3 end = times(float3(half_c, clip.z), rw, second);
    w.step = float3(mad(half_c, rw, -uv), second ? mad(rz, -zw.x, end.z) : mad(clip.z, rw, -z0));
    w.step = times(w.step, part, second);
    float px = f.target.x * w.step.x, py = f.target.y * w.step.y;
    float pixels = mad(px, px, py * py);
    float one = second ? rsqrt(pixels) : 1.0f / sqrt(pixels);
    w.pos = mad((asuint(cb128[18].z) != 0u ? 2.0f : 1.0f) * w.step, one, float3(uv, z0));
    w.t = part;
    w.grow = special ? asfloat(0x3f933333u) : 1.25f;
    w.jitter = jitter;
    w.near_op = full;
    w.far_op = (how & 4u) == 0u ? full : near_one ? asfloat(0x3f666666u) : cb128[17].y;
    w.near_bias = (how & 4u) != 0u ? far_bias : near_bias;
    w.far_bias = near_bias;
    w.thick = 1.0f;
    w.how = IN_DEPTH;
    if ((how & 0x200u) != 0u) {
        float rest = end.z - w.pos.z;
        w.thick = max(abs(rest), w.pos.z - rest);
        w.how = 0u;
    }
    w.how |= (how & 0x20u) != 0u ? IN_PARTS : (how & 0x10u) == 0u ? FAR_TOO : 0u;

    w.light = four_steps(w, false, true, second);
    if ((w.how & IN_PARTS) == 0u) {
        if (w.light != 0.0f) w.light = four_steps(w, true, false, second);
        if (w.light != 0.0f) w.light = four_steps(w, true, false, second);
    } else {
        float2 next = w.pos.xy + w.step.xy;
        w.how |= 0.0f > depth_signed.SampleLevel(smp4, mad(jitter, end.xy - next, next), 0.0f).x ? SEEN : 0u;
    }
    return w;
}

float end_walk(Walk w, bool further, bool second)
{
    if ((w.how & IN_PARTS) != 0u && further) {
        if (w.light != 0.0f) w.light = four_steps(w, true, false, second);
        if (w.light != 0.0f) w.light = four_steps(w, true, false, second);
    }
    float a = mad(w.ground, -1.0f + w.light, 1.0f);
    return saturate(mad(w.share, w.light - a, a));
}

// ---------------------------------------------------------------------------------------------------

// What the waves tell each other, a slot for each: the bits their lanes' light has together and in common for each path, the depths' ends...
groupshared uint first_light[4][6];
groupshared uint first_walks[4];       // ...for whom something near stands at the walks' far end, and whether a lane has searched
groupshared uint second_light[4][8];   // the same for the pixels shared out anew, by the console's wave and path
groupshared uint second_walks[4];
groupshared uint left_count;
groupshared uint left[128];            // the threads whose second pixel shows another surface

[numthreads(8, 16, 1)]
[WaveSize(32)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID, uint gi : SV_GroupIndex)
{
    const uint wave = gi >> 5u, sister = wave ^ 1u;
    if (gi == 0u) left_count = 0u;
    keep_constants(gi);
    Frame f;
    uint tile = tiles[min(gid.x + ud[1].w + t4.Load(((view_row(table1_word(6u), 0u).x & 31u) << 3u) + bias(22u)), MAX_INDEX)];
    uint2 tile_at = uint2((tile & 0xffu) << 4u, ((tile >> 8u) & 0xffu) << 4u);
    f.tile_flags = tile >> 16u;
    f.target = asfloat(rs129.Load4(68u + bias(2u)));
    f.number = rs130.Load(1520u + bias(4u));
    f.slope_unit = asfloat(rs130.Load(308u + bias(4u)));
    float2 proj = asfloat(rs129.Load2(8u + bias(2u)));
    f.proj_a = proj.x;
    f.proj_b1 = proj.y + 1.0f;
    const uint column = ((f.number + gtid.y) & 1u) | (gtid.x << 1u);
    uint2 p = tile_at + uint2(column, gtid.y), beside = tile_at + uint2(column ^ 1u, gtid.y);
    const bool in_picture = f.target.y > float(p.y) && f.target.x > float(p.x);

    // ---- the first pixel, up to its shadow's edge
    Surface s = (Surface)0;
    Sunlight l = (Sunlight)0;
    float gloss = 0.0f, jitter = 0.0f, first = 0.0f;
    float2 z2 = 0.0f;
    bool lit = false;
    if (in_picture) {
        lit = read_surface(p, f, false, s, gloss);
        z2 = float2(linear_depth(depth_front.Load(int3(p, 0)).x, f), linear_depth(depth_front.Load(int3(beside, 0)).x, f));
    }
    GroupMemoryBarrierWithGroupSync();   // the constants are there
    if (lit) {
        l = sunlight(s, gloss, f, false, jitter);
        if (l.on) first = edge_light(l.edge, turn_of(jitter, false));
    }
    const bool votes = lit && l.on;
    const uint path = (s.flags & BOTH_SIDES) != 0u ? 1u : 0u;
    const bool2 on_path = bool2(votes && path == 0u, votes && path == 1u);
    uint2 any_bits = WaveActiveBitOr(select(on_path, asuint(first), 0u)), all_bits = WaveActiveBitAnd(select(on_path, asuint(first), 0xffffffffu));
    float z_least = min(z2.y, z2.x), z_most = max(z2.y, z2.x);
    z_least = WaveActiveMin(in_picture && !isnan(z_least) ? z_least : asfloat(0x7f800000u));
    z_most = WaveActiveMax(in_picture && !isnan(z_most) ? z_most : asfloat(0xff800000u));
    if (WaveIsFirstLane()) {
        first_light[wave][0] = any_bits.x;
        first_light[wave][1] = any_bits.y;
        first_light[wave][2] = all_bits.x;
        first_light[wave][3] = all_bits.y;
        first_light[wave][4] = asuint(z_least);
        first_light[wave][5] = asuint(z_most);
    }
    GroupMemoryBarrierWithGroupSync();

    // ---- does the pixel beside show another surface?
    z_least = min(z_least, asfloat(first_light[sister][4]));
    z_most = max(z_most, asfloat(first_light[sister][5]));
    bool other = in_picture && !(0.00999999978f > abs(mad(-abs(z_most), 1.0f / abs(z_least), 1.0f)))
        && 0.00999999978f < abs(mad(-abs(z2.y), 1.0f / abs(z2.x), 1.0f));
    if (kept[LEVELS].z != 0u && (heap_tex2du(min(table1_word(5u), NULL_SLOT)).Load(int3(tile_at >> 4u, 0)).x & 0x40u) == 0u) other = false;
    {
        const uint n = WaveActiveCountBits(other), at = WavePrefixCountBits(other);
        if (n != 0u) {
            uint base = 0u;
            if (WaveIsFirstLane()) InterlockedAdd(left_count, n, base);
            base = WaveReadLaneFirst(base);
            if (other) left[base + at] = gi;
        }
    }

    // ---- the rest of the first pixel's light; y: that of the pixel beside
    float3 color = 0.0f;
    float2 light = 0.0f;
    Walk w = (Walk)0;
    bool walked = false;
    if (lit) {
        light = first;
        color = 1.0f;
        float faded = 1.0f;
        if (l.on) {
            if ((any_bits[path] | first_light[sister][path]) != (all_bits[path] & first_light[sister][2u + path])) light.y = edge_light(l.edge, turn_beside(p, f, false));
            if (l.tinted) color = tint_color.SampleLevel(smp1, l.edge.at, 0.0f).xyz;
            light = saturate(light + l.fade_add) * saturate(l.fade_add + 1.0f) * l.shade;
            color = saturate(l.fade_add + color);
            faded = 1.0f - l.fade;
        }
        if (any(FAINT < light)) light = l.cloud * light;
        if (any(FAINT < light) && (f.tile_flags & 0x2004u) != 0u) light = light * half_size_light(p, s.z_light, faded, f, false);
        if (any(FAINT < light)) {
            walked = true;
            w = start_walk(s, jitter, faded, f, false);
        }
    }
    const uint walks = WaveActiveBitOr((walked && (w.how & SEEN) != 0u ? 1u << path : 0u) | (votes && l.edge.wide ? 4u : 0u));
    if (WaveIsFirstLane()) first_walks[wave] = walks;
    GroupMemoryBarrierWithGroupSync();
    const uint both_walks = walks | first_walks[sister];
    if (walked) light = light * end_walk(w, ((both_walks >> path) & 1u) != 0u, false);
    if (lit) {
        light = mad(cb128[5].z, 1.0f - light, light);
        color = mad(cb128[5].z, 1.0f - color, color);
    }
    if (in_picture) {
        light = sqrt(light);
        out_light[p] = light.x;
        out_color[p] = color.xyzx;
        if (!other) out_light[beside] = light.y;
        out_color[beside] = color.xyzx;
    }
    if ((gi & 63u) == 0u && (both_walks & 4u) != 0u) {
        // Mark the tile: its shadow's edge was searched for.
        const uint2 size = (uint2(f.target.xy) + 15u) >> 4u;
        InterlockedOr(tiles[min((size.x * (tile_at.y >> 4u) + (tile_at.x >> 4u)) + ((size.y * size.x) << 1u), MAX_INDEX)], 0x4000u);
    }

    // ---- the pixels beside that show another surface
    const bool mine = gi < left_count;
    uint key = 0u;
    lit = false;
    walked = false;
    first = 0.0f;
    l.on = false;
    if (mine) {
        const uint thread = left[gi];
        const uint2 t = uint2(thread & 7u, thread >> 3u);
        p = tile_at + uint2((((f.number + t.y) & 1u) | (t.x << 1u)) ^ 1u, t.y);
        lit = read_surface(p, f, true, s, gloss);
        if (lit) {
            l = sunlight(s, gloss, f, true, jitter);
            if (l.on) first = edge_light(l.edge, turn_of(jitter, true));
        }
        key = ((thread >> 6u) << 1u) | ((s.flags & BOTH_SIDES) != 0u ? 1u : 0u);
    }
    const bool4 on_key = and(lit && l.on, key == uint4(0u, 1u, 2u, 3u));
    const uint4 any_key = WaveActiveBitOr(select(on_key, asuint(first), 0u)), all_key = WaveActiveBitAnd(select(on_key, asuint(first), 0xffffffffu));
    if (WaveIsFirstLane()) {
        [unroll]
        for (uint i = 0u; i < 4u; ++i) {
            second_light[wave][i] = any_key[i];
            second_light[wave][4u + i] = all_key[i];
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lit) {
        light = first;
        float faded = 1.0f;
        if (l.on) {
            // The second angle is not shown here. The title only asks whether it has light where the first has none.
            uint any_of = 0u, all_of = 0xffffffffu;
            [unroll]
            for (uint i = 0u; i < 4u; ++i) {
                any_of |= second_light[i][key];
                all_of &= second_light[i][4u + key];
            }
            if (any_of != all_of) light.y = edge_light(l.edge, turn_beside(p, f, true));
            light = saturate(light + l.fade_add) * saturate(l.fade_add + 1.0f) * l.shade;
            faded = 1.0f - l.fade;
        }
        if (any(FAINT < light)) light = l.cloud * light;
        if (any(FAINT < light) && (f.tile_flags & 0x2004u) != 0u) light = light * half_size_light(p, s.z_light, faded, f, true);
        if (any(FAINT < light)) {
            walked = true;
            w = start_walk(s, jitter, faded, f, true);
        }
    }
    const uint walks2 = WaveActiveBitOr(walked && (w.how & SEEN) != 0u ? 1u << key : 0u);
    if (WaveIsFirstLane()) second_walks[wave] = walks2;
    GroupMemoryBarrierWithGroupSync();
    if (mine) {
        float r = 0.0f;
        if (lit) {
            r = light.x;
            const uint all_walks = second_walks[0] | second_walks[1] | second_walks[2] | second_walks[3];
            if (walked) r = r * end_walk(w, ((all_walks >> key) & 1u) != 0u, true);
            r = mad(cb128[5].z, 1.0f - r, r);
        }
        out_light[p] = sqrt(r);
    }
}
