// 34fb51b8a0312e82, compute: what the frames before leave of the light that comes from other surfaces (CS_ScreenProbes_TemporalResolve): the matte, the
// glossy and the translucent light and a half-size picture. For the native version alone; Classic's is in `shaders/replace`.
//
// From Beer 0.15.6 (Beer-XOF, https://git.gtahub.st/Beer-XOF/Beer, GPL-3.0-or-later), `shaders/opt-in/34fb51b8a0312e82.compute.hlsl`, in the form Beer
// runs it: the steady floor and the hold, also under a moving view. Its rules and numbers are as they were, and so are the measurements in the comments,
// which are Beer's. Left out are the forms Beer only tests with. Tequila's are
// - the bindings, the same as those of `shaders/replace/34fb51b8a0312e82.compute.hlsl` (views in registers, raw views' shifts in ud[1].w), so it runs
//   with the packs that are there (`render/renewed.rs`);
// - the guards against values that are no numbers, from that same file: what is written here comes back in every frame after;
// - the rules against light and shade that stay behind a vehicle. From Fidelity (808squigg, hustler-8-hotfix-3, GPL-3.0-or-later), which has the hold
//   from Beer and from Darner by Volteone and HissingCat: beside something that moves no history is looked for in the pixels around (6363fa6, 258c7ab),
//   whether a thing moves is told at its own place while the view moves (6363fa6), and the half-size light there is only kept if the pixel that wrote
//   it was this surface (7023461). From Fidelity (808squigg, GPL-3.0-or-later) 07afc49, bbc8af0 and c1687b4: glossy/translucent resets keep stable
//   diffuse GI, foreground occlusion rejects reused history, and nearby-motion parallax plus contact light release stale shadow behind vehicles
//   while same_plane keeps gather fills on the receiver's plane. From Fidelity (808squigg, hustler-10: 09f0495d, adapted from Darner a495e066,
//   ee8dfeb7 by pixzl #1252, and Volteone 8eedc7b, GPL-3.0-or-later): the wide history searches (hold_search over six by six pixels, and steady_search) are foliage-only
//   (surfaceClass == FOLIAGE_CLASS); a hard surface looks one pixel around (`wider`), keeping the foreground veto for class-3 surfaces without the sway bit. Tequila's own: a history grows up
//   slowly (hold_grow), and beside something fast the light keeps no more than with the title's program (HOLD_FAST).
// - the rules against dots and jumps beside small lamps (WIDE_*, NEW_RATIO, GRAIN_*, GLOSS_*). From Darner #1273 (nandakoin, GPL-3.0-or-later),
//   `shaders/replace/gi_steady.hlsli`, with its numbers. Here nothing further off is asked beside something that moves, and a glossy light whose
//   history is whole is not held against pixels further off, which changes nothing for it.
//
// What it is for: the light is gathered by probes 32 drawn pixels apart and is grainy. The title keeps next to no history on small things, and few
// frames wherever the view moves, so soft spots as large as a probe flash on shelves and caps. With DLSS there are fewer probes on the screen, and Ray
// Reconstruction draws the spots out.
//
// The group is the title's, 8x4: the native version dispatches it as the title does.
//
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis 34fb51b8a0312e82.compute.hlsl -Fo 34fb51b8a0312e82.dxil
// Steadier leaves (LARP_STEADY_LEAVES=1; see STEADY_LEAVES below):
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D STEADY_LEAVES=1 34fb51b8a0312e82.compute.hlsl -Fo 34fb51b8a0312e82_leaves.dxil
// The same light, faster on an RTX 50 (see GLOSS_STRAIGHT below):
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D GLOSS_STRAIGHT=1 34fb51b8a0312e82.compute.hlsl -Fo 34fb51b8a0312e82_straight.dxil
// Short-history variant used with Max Ray Tracing when Steady Indirect Light is off (probe_weights without the long GI hold):
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D SHORT_HISTORY=1 34fb51b8a0312e82.compute.hlsl -Fo 34fb51b8a0312e82_short.dxil

#ifndef SHORT_HISTORY
#define SHORT_HISTORY 0
#endif

// Leaves (FOLIAGE_CLASS) and whatever else sways with them (twigs) keep their light as the title has it: no floor, no search and no hold. They sway, so
// what is held of one lies on another a frame later, and whole patches of a tree came and went. LEAVES_HELD=1: as before.
#ifndef LEAVES_HELD
#define LEAVES_HELD 0
#endif

// STEADY_LEAVES=1 (`LARP_STEADY_LEAVES=1`, off by default): what sways keeps at least the floor's frames, is looked for around and is averaged with its
// neighbours like all else, but is still not held. The floor's history is still held against this frame's light around the pixel.
#ifndef STEADY_LEAVES
#define STEADY_LEAVES 0
#endif

// GLOSS_STRAIGHT=1 (`_straight.dxil`, for RTX 50 cards): the same light from the same pixels, with the sixteen near pixels of gloss_smooth read
// four at a time and not one by one with a branch for each. See there.
#ifndef GLOSS_STRAIGHT
#define GLOSS_STRAIGHT 0
#endif

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];
};

cbuffer CbMain : register(b128, space1)
{
    uint4 cbMain_d[33];
};

cbuffer CbTile : register(b129, space1)
{
    uint4 cbTile_d[158];
};

cbuffer CbPrevVP : register(b130, space1)
{
    uint4 cbPrevVP_d[30];
};

cbuffer CbTonemap : register(b131, space1)
{
    uint4 cbTonemap_d[43];
};

ByteAddressBuffer camBuf     : register(t128, space1);
ByteAddressBuffer expBuf     : register(t129, space1);
ByteAddressBuffer prevExpBuf : register(t130, space1);

Texture2D<float4> depthTex       : register(t0,  space2);
Texture2D<float4> tileMaskTex    : register(t1,  space2);
Texture2D<float4> gbufNormTex    : register(t2,  space2);
Texture2D<float4> gbufRoughTex   : register(t3,  space2);
Texture2D<float4> curDiffTex     : register(t4,  space2);
Texture2D<float4> gbufMatTex     : register(t5,  space2);
Texture2D<float4> mvTex          : register(t6,  space2);
Texture2D<float4> prevDepthTex   : register(t7,  space2);
Texture2D<float4> prevNormTex    : register(t8,  space2);
Texture2D<float4> prevMetaTex    : register(t9,  space2);
Texture2D<float4> prevDiffTex    : register(t10, space2);
Texture2D<float4> halfDepthAoTex : register(t11, space2);
Texture2D<float4> giFlagsTex     : register(t12, space2);
Texture2D<float4> expLutTex      : register(t13, space2);
Texture2D<float4> curSpecTex     : register(t14, space2);
Texture2D<float4> prevSpecTex    : register(t15, space2);
Texture2D<float4> curTransTex    : register(t16, space2);
Texture2D<float4> prevTransTex   : register(t17, space2);
Texture2D<float4> curHalfTex     : register(t18, space2);
Texture2D<float4> prevHalfTex    : register(t19, space2);

// Output textures: descriptor-table UAVs (`.tuavs`, space2), one per tab1 entry the
// program stores to (uavTab1_<byte offset of the entry>). The host binds the view the
// title's table names there, or a null UAV of the dimension when it holds none.
RWTexture2D<float4> uavTab1_512 : register(u0, space2);
RWTexture2D<float4> uavTab1_544 : register(u1, space2);
RWTexture2D<float4> uavTab1_576 : register(u2, space2);
RWTexture2D<float4> uavTab1_608 : register(u3, space2);
RWTexture2D<float4> uavTab1_640 : register(u4, space2);
RWTexture2D<float4> uavTab1_672 : register(u5, space2);
RWTexture2D<float4> uavTab1_704 : register(u6, space2);
RWTexture2D<float4> uavTab1_736 : register(u7, space2);
RWTexture2D<float4> uavTab1_768 : register(u8, space2);
RWTexture2D<float4> uavTab1_800 : register(u9, space2);
RWTexture2D<float4> uavTab1_832 : register(u10, space2);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

// Frames of history kept wherever the reprojection holds.
#define STEADY_FRAMES 8

static const float3 LUMA_WEIGHTS = float3(0.212500006f, 0.715399981f, 0.0720999986f);

uint srv_bias(uint biases, uint idx)
{
    return ((biases >> (idx << 1u)) & 3u) << 2u;
}

float3 decode_oct(float2 e)
{
    float nz = 1.0f - abs(e.x) - abs(e.y);
    float t  = saturate(-nz);
    float2 xy = e + select(e >= 0.0f, -t, t);
    return normalize(float3(xy, nz));
}

float2 encode_oct_unorm(float3 n)
{
    float invL1 = 1.0f / (abs(n.x) + abs(n.y) + abs(n.z));
    float2 oct = n.xy * invL1;
    float negZ = saturate(-n.z * invL1);
    oct += select(oct >= 0.0f, negZ, -negZ);
    return oct * 0.5f + 0.5f;
}

uint pack_rgb9e5(float3 rgb)
{
    float3 c = min(max(rgb, 0.0f), 65408.0f);
    float maxC = max(1.52587891e-05f, max(c.x, max(c.y, c.z)));
    uint e = (asuint(maxC) + 125845504u) & 2139095040u;
    float bias = asfloat(e);
    uint r = asuint(bias + c.x) & 511u;
    uint g = asuint(bias + c.y);
    uint b = asuint(bias + c.z);
    return ((e << 4u) + 268435456u) | (b << 18u) | (g << 9u) | r;
}

// Rounding: a threshold in [0, 1) that differs from pixel to pixel and from frame to frame: by the new light's own
// digits and by the pixel's depth. Where the new light is exactly nothing in many frames its digits do not change, and
// one pixel would get one threshold every time; the depth changes with the jitter on every surface that does not face
// the camera squarely, and comes round again with it (after 32 frames with Ray Reconstruction, 18 without at DLSS
// Quality, 16 at DLAA), so such a pixel gets that many thresholds in turn.
float hold_dice(uint2 p, float3 seed, float z)
{
    uint3 s = asuint(seed);
    uint h = (p.x * 2654435761u) ^ (p.y * 2246822519u) ^ (s.x * 3266489917u) ^ (s.y * 668265263u) ^ (s.z * 374761393u);
    h ^= asuint(z) * 2869860233u;
    h ^= h >> 15u;
    h *= 739982445u;
    h ^= h >> 12u;
    h *= 695872825u;
    h ^= h >> 15u;
    return (float)(h >> 8u) * 5.96046448e-08f;
}

// Rounding: pack_rgb9e5 that rounds up or down by the remainder against the threshold u instead of to the nearest
// step, so the mean over the frames is the unrounded value (a step is the 512th of the brightest colour's power of
// two; the largest value stays at 511 steps).
uint pack_rgb9e5_dice(float3 rgb, float u)
{
    float3 c = min(max(rgb, 0.0f), 65408.0f);
    float maxC = max(1.52587891e-05f, max(c.x, max(c.y, c.z)));
    uint e = (asuint(maxC) + 125845504u) & 2139095040u;
    float bias = asfloat(e);
    float step = bias * 1.1920929e-07f;
    c = clamp(mad(u - 0.5f, step, c), 0.0f, 511.25f * step);
    uint r = asuint(bias + c.x) & 511u;
    uint g = asuint(bias + c.y);
    uint b = asuint(bias + c.z);
    return ((e << 4u) + 268435456u) | (b << 18u) | (g << 9u) | r;
}

// Rounding: a colour on the grid of the 11/11/10-bit picture (six, six and five digits under the leading one),
// rounded up or down by the remainder against the threshold u. The picture's own conversion cuts off downward; a
// value on its grid passes unchanged.
float3 hold_round_copy(float3 c, float u)
{
    float3 v = max(c, 0.0f);
    float3 ulp = asfloat(asuint(v) & 2139095040u) * float3(0.015625f, 0.015625f, 0.03125f);
    ulp = max(ulp, float3(9.53674316e-07f, 9.53674316e-07f, 1.90734863e-06f));
    return min(floor(v / ulp + u) * ulp, float3(65024.0f, 65024.0f, 64512.0f));
}

float3 tonemap_fwd(float3 c, float s)
{
    float invD = 1.0f / max(mad(s, dot(c, LUMA_WEIGHTS), 1.0f), 1e-4f);
    return c * invD;
}

float3 tonemap_inv(float3 c, float s)
{
    float invD = 1.0f / max(mad(-dot(c, LUMA_WEIGHTS), s, 1.0f), 1e-4f);
    return c * invD;
}

// v when every channel is finite, else the fallback.
float3 finite_or(float3 v, float3 fallback)
{
    bool ok = all(isfinite(v));
    return ok ? v : fallback;
}

// Radiance for an HDR target: a texel with any non-finite channel is written as 0, finite values are
// clamped to [0, upper] (bit-identical for in-range values).
float3 finite_radiance_max(float3 c, float upper)
{
    bool ok = all(isfinite(c));
    return select(ok, min(max(c, 0.0f), upper), 0.0f);
}

float3 finite_radiance(float3 c)
{
    return finite_radiance_max(c, 65504.0f);
}

float3 weighted_gather_rgb(float4 w, float4 gR, float4 gG, float4 gB)
{
    bool4 pos = (w > 0.0f);
    return float3(
        dot(select(pos, gR, 0.0f), w),
        dot(select(pos, gG, 0.0f), w),
        dot(select(pos, gB, 0.0f), w));
}

// History length up to which a pixel's gather is averaged with its neighbours' (below).
#define STEADY_FILL 3
// The floor where the surface itself moves (motionFactor 1: a car's own pixels, not the road under a
// moving view, whose motion is the view's), and the motion below which the search runs.
#define STEADY_MOVING 2
#define STEADY_STILL 0.5f
// What the rules below take for the surface's own motion. `motionFactor` is 1 from a thousandth of the screen a
// frame: 1.9 pixels across and 1.1 down at 1920x1080, and the rules shut at half of that. A leaf's motion carries
// its sway (the title's leaf programs work the wind out a second time, for the last frame), so a leaf in the wind
// was a moving surface like a car: no search, two frames of floor, and its light is one
// sample of a grainy gather again.
// So a pixel with the leaf mark is judged by its sway in thousandths of the screen's height per frame,
// the same across and down and at every render size, 1 at LEAF_SWAY (`steadyMotion`, where motionFactor is made):
// the rules stay open up to half of it and the floor falls over the whole of it. The history is fetched where the
// leaf's own motion puts it, and the tests of class, depth and normal and both clips hold as before. Every other
// surface and the title's own tests keep motionFactor. Too high a limit shows as light that lags on a frond swinging
// across the edge of a lamp's light, for the floor's frames.
//
// 6 keeps the rules open up to 3.2 pixels a frame at 1080 rows (2.9 at 960, 4.3 at 1440). Measured standing still at
// night (block matching over eight frames of a bug report, 20 to 30 ms apart), nine in ten leaf blocks of a near tree
// swayed under 1.8 pixels a frame at 1080 rows: that passes with room for frames 33 ms apart. Seen in play: less
// boiling light on leaves.
#define LEAF_SWAY 6.0f
#define STEADY_MOTION steadyMotion
// How far the floor's history may lie from this frame's light around the pixel before the title's own
// length is used there: STEADY_CLIP standard errors of the like pixels' mean (their spread over the
// root of their number: the mean of nine gathers is three times surer than one gather, and a range of
// whole spreads let a car's old shade through wherever the grain was strong), plus STEADY_CLIP_REL of
// that mean, in the blend's compressed space. And the like pixels the test needs: with fewer (thin cover such
// as foliage) the floor holds as before.
#define STEADY_CLIP 2.5f
#define STEADY_CLIP_REL 0.1f
#define STEADY_CLIP_MIN 5.0f

// Only foliage can recover a missed match from neighbours in the previous frame.
// The material's sway bit (8) and the class stored in history are distinct.
static const uint FOLIAGE_CLASS = 3u;

uint steady_class(uint m)
{
    uint id3 = m & 7u;
    return select((m & 3u) == 1u, 1u, select(id3 == 2u, 2u, select((id3 == 3u) | ((m & 64u) != 0u), 3u, 0u)));
}

// The blend's compressed space (one bright sample does not spread) and back.
float3 steady_comp(float3 c)
{
    return select(c > 1.0f, sqrt(c), c);
}

float3 steady_expand(float3 m)
{
    return select(m > 1.0f, m * m, m);
}

// Plane distance in camera space for a tap at a pixel offset. Coefficients are zero when depth/class match suffices.
bool same_plane(float3 plane, int2 offset, float z, float nz)
{
    return abs(dot(plane.xy, float2(offset)) * nz + plane.z * (nz - z)) <= 0.012f * z;
}

// The gather at `at` and eight neighbours two pixels apart (a 5 x 5 footprint), each taken only
// where it is the same class of surface at a like depth, in the compressed space: their mean, their
// spread (standard deviation) and how many were taken (the centre always is).
void steady_moments(Texture2D<float4> diffTex, Texture2D<float4> zTex, Texture2D<float4> matTex,
                    int2 at, int2 last, float3 centre, float z, float2 zParams, uint cls, float scale,
                    out float3 mean, out float3 spread, out float n, float3 plane = 0.0f)
{
    static const int2 OFFS[8] = {
        int2(-2, -2), int2(0, -2), int2(2, -2), int2(-2, 0),
        int2(2, 0),   int2(-2, 2), int2(0, 2),  int2(2, 2)
    };
    float3 c0 = steady_comp(centre);
    float3 sum = c0;
    float3 sq = c0 * c0;
    n = 1.0f;
    float  invZ = 1.0f / max(9.99999975e-06f, z);
    [unroll]
    for (uint i = 0u; i < 8u; i++)
    {
        int3  p = int3(clamp(at + OFFS[i], int2(0, 0), last), 0);
        float d = zTex.Load(p).x;
        float nz = zParams.x / ((zParams.y + 1.0f) - d);
        bool  ok = (d != 0.0f) & (abs(nz - z) * invZ < 0.0500000007f) &
                   (steady_class(asuint(matTex.Load(p).y)) == cls) &
                   same_plane(plane, p.xy - at, z, nz);
        float3 c = steady_comp(finite_or(diffTex.Load(p).xyz * scale, 0.0f));
        sum += select(ok, c, 0.0f);
        sq += select(ok, c * c, 0.0f);
        n += select(ok, 1.0f, 0.0f);
    }
    mean = sum / n;
    spread = sqrt(max(sq / n - mean * mean, 0.0f));
}

// The gather at `at` averaged with its like neighbours (steady_moments). For pixels with next to no
// history, such as ground a vehicle has just uncovered: there the title's rule shows one sample.
float3 steady_fill(Texture2D<float4> diffTex, Texture2D<float4> zTex, Texture2D<float4> matTex,
                   int2 at, int2 last, float3 centre, float z, float2 zParams, uint cls, float scale, float3 plane = 0.0f)
{
    float3 mean;
    float3 spread;
    float  n;
    steady_moments(diffTex, zTex, matTex, at, last, centre, z, zParams, cls, scale, mean, spread, n, plane);
    return steady_expand(mean);
}

// With none of the reprojection's four taps on this pixel's surface, the last frame's pixels around
// them are looked through for it: six by six, each put to the taps' own three tests (class of
// surface, depth, normal), and of those that pass the one taken that is nearest and has the most
// frames of history. Thin cover whose normal at one pixel turns from frame to frame, foliage above
// all, fails the normal test at its own pixel every frame or two while a like leaf is a pixel or two
// away. Left to the title's rule such a pixel starts over from one sample of the gather each time,
// and that sample is dark at most pixels and very bright at a few: lit foliage pulses.
bool steady_search(Texture2D<float4> zTex, Texture2D<float4> nTex, Texture2D<float4> mTex,
                   int2 base, float2 at, int2 last, float z, float3 N, uint cls,
                   float depthScale, float depthBias,
                   out int2 found, out float foundRelDz, out float foundNdot, out uint foundMeta)
{
    found = base;
    foundRelDz = 0.0f;
    foundNdot = 0.0f;
    foundMeta = 0u;
    float best = 0.0f;
    float invZ = 1.0f / max(9.99999975e-06f, z);
    [loop]
    for (int oy = -2; oy <= 3; oy++)
    {
        [loop]
        for (int ox = -2; ox <= 3; ox++)
        {
            int2 p = base + int2(ox, oy);
            [branch]
            if (all(p >= 0) & all(p < last))
            {
                float  d = abs(zTex.Load(int3(p, 0)).x);
                uint   m = asuint(mTex.Load(int3(p, 0)).x);
                float  dz = d - z;
                float  rel = min(abs(dz), abs(dz + depthBias)) * invZ;
                float2 off = float2(p) - at;
                float  score = (1.0f - saturate(rel * depthScale)) * (1.0f + (float)(m & 15u)) / (1.0f + dot(off, off));
                [branch]
                if ((d != 0.0f) & ((m >> 6u) == cls) & (score > best))
                {
                    float ndot = dot(decode_oct(mad(nTex.Load(int3(p, 0)).xy, 2.0f, -1.0f)), N);
                    if (ndot >= 0.75f)
                    {
                        best = score;
                        found = p;
                        foundRelDz = rel;
                        foundNdot = ndot;
                        foundMeta = m;
                    }
                }
            }
        }
    }
    return best > 0.0f;
}

// The hold: one rule for the matte, the glossy and the translucent light of a pixel the view rests on.
//
// What it is for. Drawn at fewer points than shown, a leaf and what lies behind it take turns under a pixel with the
// jitter. Recorded at a porch at night, standing still (1712 x 960): the history is read at the pixel's own place, and
// there the surface of the last frame is another one in 28 of 100 pixels in every frame (on leaves 38: the normal in
// 27, the class in 7, the depth in 4). Such a pixel took the history of the nearest like pixel, one pixel's worth of
// grain and eight frames of it at the most, and the title's own rule and the floor's guard cut what was left as soon
// as one frame's light lay outside. The probes' light is alike over 32 pixels and changes by a third from frame to
// frame, so with a few frames of memory whole patches go up and down, slowly: the light boils. Held at a constant it
// is gone. With the history kept whatever lay under the pixel it was calmer but dark: a pixel that showed the sky has
// no light to keep, and a leaf took the light of what lies behind it.
//
// The rule, where the view moves less than HOLD_VIEW pixels a frame by the camera's matrices and the surface less
// than HOLD_OWN by its motion vector (so the jitter's own step does not count as motion):
// - a history is only ever taken from the same class of surface at a like depth, as before. With none of the pixel's
//   own taps like it, the six by six pixels around them are looked through and the best like pixel of each quarter is
//   taken: the mean of up to four histories, weighed by likeness, nearness and length, with their own length
//   (hold_search). A pixel of the same class and depth that faces elsewhere counts HOLD_TIER of one that faces alike,
//   so it is only taken where nothing better is in its quarter: a leaf among leaves keeps a memory. No light crosses
//   to another kind of surface or another depth, and none is lost to the sky;
// - a whole history is blended over HOLD_FRAMES frames, in the spaces the title blends in: the matte light, the
//   glossy light on a wide lobe (rough4 from HOLD_ROUGH) and the translucent light. The new light is the pixel's own
//   sample as before (the mean of its like neighbours only while the history is short): nothing is smoothed over
//   points. The title's rule and the floor cut a history by how well it reprojects and by the ambient occlusion; at
//   rest neither says anything about the light, and the cuts are what let the grain through;
// - a light that really changes: the mean new light of the like pixels around (two apart, nine at the most) is held
//   against the mean history of the same pixels, so what differs from pixel to pixel by the surface cancels. With no
//   change the two differ by HOLD_RATIO or more in one frame of six, either way (the probes' stray hits), but seldom
//   for long. A frame brighter by HOLD_RATIO counts one up, a darker one one down, a frame on the other side takes it
//   back, a frame inside begins anew. The rays come round after 32 frames, and a small lamp is hit in few of them: every second frame counts
//   up and every eighth down, so a light is gone when it was away for more than a round. HOLD_UP steps up or HOLD_DOWN down give the history up for all three lights:
//   HOLD_OPEN frames are left, with the neighbours' mean as the new light, and it grows whole again (hold_grow);
//   none are left where the old light was more than HOLD_GONE times the new one.
//   A change by less than HOLD_RATIO is followed at the long blend's own pace;
// - the glossy and the translucent light are held against their own histories in the same way (by HOLD_RATIO_LIGHTS): a dark metal has next to no matte light, so the matte light alone never said that a lamp had
//   gone, and its glare stayed for seconds. A pixel without a like neighbour (a lone leaf) had no guard at all: it
//   gives a light up that is HOLD_LONE times the brightest new one around it, whatever is there;
// - beside something that moves by itself no more than HOLD_BESIDE frames are kept if it is fast (a car) and no more than
//   HOLD_SLOWLY if it is not (a person, the player's own too), and beside a fast one the glossy and the translucent light keep the
//   title's own rule, which is next to nothing: the soft shadow
//   under a car dims the road by less than HOLD_RATIO, so the long blend drew it out behind the car as a smear. Looked
//   for on three rings of up to HOLD_REACH metres, on surfaces not much nearer or farther. Leaves do not count, they
//   sway all the time, and they keep their long blend. The rings reach past the shadow, and behind them the history
//   grows up slowly (hold_grow), so the light is whole again before the long memory comes back.
//
// The count lives in the four bits of the history's length: 1 to 4 frames, 5 and 6 for more (hold_grow),
// 7 whole, 8 to 10 whole with one to three frames up, 11 to 15 with one to five down. The store is one picture, so
// every pixel is counted this way with HOLD_FRAMES, also where the view moves: there the title's rule and the floor
// run as before, on a history that counts as whole from its seventh frame.
// One round of the probes' rays: with less the light comes and goes with them, and more was not seen to be calmer.
#define HOLD_FRAMES 32
#define HOLD_VIEW 1.5f
#define HOLD_OWN 1.5f
// The hold also where the view moves. At rest the light was calm and with the first step of the camera it boiled: 2.7 pixels a frame
// (a slow pan, 1712 x 960) is past HOLD_VIEW, and there the title's rule and the floor keep eight frames at the most
// and one to three in corners, where its ambient occlusion cuts them (caps on a rack, shelves, the wall behind hooks):
// the probes' grain in patches, which Ray Reconstruction draws out into blotches that change with every frame. The
// matte light lies on the surface, so where the last frame's point is found again by the motion vector its memory is as
// good as at rest. So a surface that does not move by itself (HOLD_OWN) is held under a moving view too, with these
// differences:
// - the history is the reprojection's four pixels, or, with none of them like this surface, the like ones one pixel around them (`wider`), never
//   beside something that moves by itself: what that has just uncovered must not take the shade next to it;
// - a whole history is blended over HOLD_MOVING_FRAMES, which is one round of the probes' rays, as at rest;
// - the guard reads the last frame's light where the view's step puts these pixels (to the nearest pixel).
// The glossy and the translucent light keep the title's test of the view's direction (viewAlign) as before.
#define HOLD_MOVING_FRAMES HOLD_FRAMES
#define HOLD_ROUGH 0.8f
// HOLD_GLOSS: the glossy light of every smoother surface too, rough4 from HOLD_GLOSS up to HOLD_ROUGH. A metal shows
// nothing else, the title gathers it with one ray a pixel that lean the same way all over a small thing, and it keeps
// that light for 1 / (1 - 0.94 rough4) frames, next to none on such a metal: in the shop the plates behind the caps'
// hooks changed as a whole by 7 % from frame to frame, before Ray Reconstruction (which gave 8 % on) and with raw
// reflections or without; with this light at nothing the plates are black. It is held for HOLD_MOVING_FRAMES at the
// most, until the view has turned around the point by HOLD_LAG (radians, 14 degrees): what such a surface mirrors
// changes with the view, and a longer memory would show where it was seen from before. With 32 frames in a slow pan the
// jumps before Ray Reconstruction went from 7.3 to 2.4 % and the grain down to the painted wall's (one start each, 27 December).
// What changes by itself is seen by the guard, and beside a car the title's
// own rule holds.
#define HOLD_GLOSS 0.0f
#define HOLD_LAG 0.24f
#define HOLD_GUARD HOLD_GLOSS
// Rounding: where held, the matte light is stored rounded up or down by its remainder (pack_rgb9e5_dice), and on
// a wide lobe the glossy light's 11/11/10-bit copy likewise (hold_round_copy). Measured at a porch roof at night
// (eyes-49, 1712 x 960): the long blend moves a pixel by a 96th of the difference a frame, which on a quiet surface
// is under half a store step in 95 % of the pixel-frames, so the stored matte light did not move (equal to the
// history in 85 %) and sat 15 to 19 steps under the incoming light in every colour: 4.5 % of blue, 16 % of red. The
// glossy history comes back through the 11/11/10-bit copy, which is cut off downward on every write (0.6, 0.7 and
// 1.5 % a frame): 7, 9 and 18 % lost at 15 frames, 37, 38 and 59 % at 96.
// The translucent light has the matte light's nine-bit store and the same long blend, and is stored the same way.
// The threshold is drawn from the pixel's place, the new light's digits and the pixel's depth (hold_dice): without
// the depth, light that is exactly nothing in many frames gave a pixel one threshold every time.
#define HOLD_TIER 0.05f
#define HOLD_UP 4
#define HOLD_DOWN 6
#define HOLD_OPEN 2
#define HOLD_RATIO 2.0f
// Beside something fast (HOLD_FAST metres a frame), beside something slower, and what the first leaves of the count.
// (HOLD_FAST: a car from 13 km/h at 60 frames a second and 26 at 120. Who walks is slower at 30 frames and more, so shelves stay calm around the
// player.)
#define HOLD_BESIDE 2
#define HOLD_BESIDE_STORED 1
#define HOLD_SLOWLY 4
#define HOLD_FAST 0.06f
#define HOLD_REACH 2.4f
// How far such a thing goes in a frame at the least, in pixels, more than the view does here.
#define HOLD_MOVES 2.0f
#define HOLD_RATIO_LIGHTS 3.0f
#define HOLD_LONE 4.0f
#define HOLD_GONE 6.0f
// What a car does to the light of the road goes further than HOLD_REACH: the next lane and the pavement were never beside it, kept a whole history of its
// shade and showed that behind it for a second. The rings of hold_beside also end after 160 pixels, which is less than a metre close to the camera. So
// something fast, and only that, is looked for further out as well (hold_wake): within HOLD_REACH it counts as beside, up to WAKE_REACH metres (or
// WAKE_PIXELS, as the probes are 32 pixels apart and mix what is between them) no more than WAKE_FRAMES frames are kept. The count stays at WAKE_STORED
// there, so that what is left of the shade is halved in each of the first frames after it, as with what was beside it: with a count of 5 or more half of
// it was still there after eight frames. (A lower count than that says that something was beside until just now: then it is two frames, as ever.)
// Eight places on each of two rings, other ones in each of eight frames: with the same places in every frame there were strips of road from which a car
// was never seen, and with these the low count outlasts the frames in between.
#define WAKE_NEAREST 2.9f
#define WAKE_REACH 6.3f
#define WAKE_PIXELS 48.0f
// (Of the picture's width, at the most.)
#define WAKE_SCREEN 0.25f
#ifndef WAKE_STORED
#define WAKE_STORED 2
#endif
#ifndef WAKE_FRAMES
#define WAKE_FRAMES 4
#endif
static const int HOLD_WHOLE = 7;
static const int HOLD_COUNT = 15;

// The stored value of a whole history with `run` failing frames (above 0 up, below 0 down), and back.
int hold_store(int run)
{
    int kept = clamp(run, 1 - HOLD_DOWN, HOLD_UP - 1);
    return HOLD_WHOLE + select(kept < 0, HOLD_UP - 1 - kept, kept);
}

int hold_run(int stored)
{
    int past = max(stored - HOLD_WHOLE, 0);
    return select(past >= HOLD_UP, HOLD_UP - 1 - past, past);
}

// A history grows up slowly. With its seventh frame it was whole and from then on blended over 96 (or 32): what a car's shade had left on the road by
// then, a third of it at 18 frames a second, stayed for seconds, too little for the guard. (Beside the car no more than HOLD_BESIDE frames are kept, but
// a fast one is HOLD_REACH away after three.) So each frame weighs about as much as in a plain mean of all there are: 5 stands for HOLD_FIVE frames and
// 6 for HOLD_SIX, and as there is no room to count them, a pixel goes on from 4, 5 and 6 with the chance that makes it that many frames in the mean.
// 2, 3 and 4 stand for two frames: what is left by then is halved in every one of the first five or so, as with the title's own program.
#define HOLD_FIVE 8
#define HOLD_SIX 16.0f
int hold_grow(int stored, float u)
{
    float chance = select(stored >= 6, 1.0f / 16.0f, select(stored == 5, 1.0f / 8.0f, select(stored == 4, 0.25f, 1.0f)));
    return min(stored + select(u < chance, 1, 0), HOLD_WHOLE);
}

// The frames a stored value stands for.
float4 hold_frames(uint4 stored)
{
    return select(stored >= (uint)HOLD_WHOLE, (float)HOLD_COUNT, (float4)stored);
}

// Whether something that moves by itself lies beside this pixel (see the rule above). `metre`: a metre here, in pixels.
// `rests`: the view does; else every place's own step with the view is taken from what moved there, as nearer things pass faster.
struct HoldView
{
    float4 cam8, cam24;
    float3 cam40;
    float4 r0, r1, r2, r3;
};
uint hold_beside(Texture2D<float4> mvTex, Texture2D<float4> zTex, Texture2D<float4> matTex, SamplerState s, int2 pix, int2 last,
                 float4 screenParams, float2 mvScale, float2 viewStep, float z, float metre, bool rests, HoldView v,
                 float2 centreOwn, bool inner, inout bool nearbyMotion)
{
    static const float2 AT[8] = { float2(1.0f, 0.0f), float2(0.7071f, 0.7071f), float2(0.0f, 1.0f), float2(-0.7071f, 0.7071f),
                                  float2(-1.0f, 0.0f), float2(-0.7071f, -0.7071f), float2(0.0f, -1.0f), float2(0.7071f, -0.7071f) };
    static const float RING[3] = { 0.2f, 0.5f, 1.0f };
    // Far away the whole reach is a few pixels: one ring sees it. Inner-ring pass only checks close contacts on a local rise.
    uint rings = (inner | (HOLD_REACH * metre < 6.0f)) ? 8u : 24u;
    float2 halfPixel = 0.5f + screenParams.xy * (4.0f * 1.1920929e-07f);
    uint beside = 0u;
#if !SHORT_HISTORY
    // At rest: first which places are worth a closer look at all, eight reads at a time side by side. Mostly none is.
    uint todo = (1u << rings) - 1u;
    [branch]
    if (rests)
    {
        todo = 0u;
        [loop]
        for (uint ring = 0u; ring < rings / 8u; ring++)
        {
            float radius = RING[ring] * HOLD_REACH * metre;
            float reach = clamp(select(inner, 0.5f * radius, radius), 2.0f + 2.0f * (float)ring, 160.0f);
            [unroll]
            for (uint k = 0u; k < 8u; k++)
            {
                int2   p = clamp(pix + int2(round(AT[k] * reach)), 0, last);
                float2 own = mvTex.SampleLevel(s, (float2(p) + 0.5f) * screenParams.zw, 0.0f).xy * mvScale * screenParams.xy - viewStep;
                bool   look = (dot(own, own) > HOLD_MOVES * HOLD_MOVES) | any(abs(own - centreOwn) > halfPixel);
                todo |= select(look, 1u << (8u * ring + k), 0u);
            }
        }
    }
    [loop]
    while ((todo != 0u) & (beside < 2u))
    {
        uint i = firstbitlow(todo);
        todo &= todo - 1u;
#else
    [loop]
    for (uint i = 0u; (i < rings) & (beside < 2u); i++)
    {
#endif
#if SHORT_HISTORY
        // Eight taps total. The near four catch a foot, the far four a car already past the contact patch.
        float reach = clamp(select(i < 4u, 0.1f, 0.65f) * HOLD_REACH * metre, 2.0f, 160.0f);
        int2 p = clamp(pix + int2(round(AT[(2u * i) & 7u] * reach)), 0, last);
#else
        float  radius = RING[i / 8u] * HOLD_REACH * metre;
        float  reach = clamp(select(inner, 0.5f * radius, radius), 2.0f + 2.0f * (float)(i / 8u), 160.0f);
        int2   p = clamp(pix + int2(round(AT[i & 7u] * reach)), 0, last);
#endif
        float2 at = (float2(p) + 0.5f) * screenParams.zw;
        float2 motion = mvTex.SampleLevel(s, at, 0.0f).xy * mvScale;
        float2 own = motion * screenParams.xy - viewStep;
        bool   aboveMoves = dot(own, own) > HOLD_MOVES * HOLD_MOVES;
        [branch]
        if (!rests | aboveMoves | any(abs(own - centreOwn) > halfPixel))
        {
            float d = zTex.Load(int3(p, 0)).x;
            float there = v.cam8.x / ((v.cam8.y + 1.0f) - d);
            bool  near = (d != 0.0f) & (abs(there - z) < 1.5f * HOLD_REACH);
            [branch]
            if (near & !rests)
            {
                float2 ndc = float2(mad(at.x, 2.0f, -1.0f), mad(at.y, -2.0f, 1.0f));
                float3 pos = there * float3(
                    mad(v.cam8.z,  ndc.x, mad(v.cam8.w,  ndc.y, v.cam24.x)),
                    mad(v.cam24.y, ndc.x, mad(v.cam24.z, ndc.y, v.cam24.w)),
                    mad(v.cam40.x, ndc.x, mad(v.cam40.y, ndc.y, v.cam40.z)));
                float3 clip = pos.x * v.r0.xyw + pos.y * v.r1.xyw + pos.z * v.r2.xyw + v.r3.xyw;
                near = clip.z > 0.0f;
                float2 before = clip.xy / max(clip.z, 9.99999975e-06f);
                own = (motion - (float2(mad(0.5f, before.x, 0.5f), mad(-0.5f, before.y, 0.5f)) - at)) * screenParams.xy;
            }
            bool  leaf = (asuint(matTex.Load(int3(p, 0)).y) & 8u) != 0u;
            float ownLenSq = dot(own, own);
            float fast = HOLD_FAST * metre;
            bool  overMoves = ownLenSq > HOLD_MOVES * HOLD_MOVES;
            bool  moved = any(abs(own - centreOwn) > halfPixel) & (ownLenSq > dot(centreOwn, centreOwn));
            if (near & !leaf & (overMoves | moved))
            {
                nearbyMotion = true;
                if (overMoves)
                {
                    beside = max(beside, (ownLenSq >= fast * fast) ? 2u : 1u);
                }
                else if (inner)
                {
                    return beside;
                }
            }
        }
    }
    return beside;
}

#if !SHORT_HISTORY
// Something fast further off than hold_beside sees it: 2 within HOLD_REACH, 1 within WAKE_REACH or WAKE_PIXELS, else 0. The nearest ring that has one says it.
uint hold_wake(Texture2D<float4> mvTex, Texture2D<float4> zTex, Texture2D<float4> matTex, SamplerState s, int2 pix, int2 last,
               float4 screenParams, float2 mvScale, float2 viewStep, float z, float metre, bool rests, HoldView v, uint round)
{
    static const float2 AT[8] = { float2(1.0f, 0.0f), float2(0.7071f, 0.7071f), float2(0.0f, 1.0f), float2(-0.7071f, 0.7071f),
                                  float2(-1.0f, 0.0f), float2(-0.7071f, -0.7071f), float2(0.0f, -1.0f), float2(0.7071f, -0.7071f) };
    // The rings step outward over four frames (first, third, second, fourth place), and by turns one of the two is turned by half the way between two places.
    float step = 0.125f * (WAKE_REACH - WAKE_NEAREST) * (8.0f / 7.0f) * (float)(((round & 1u) << 1u) | ((round >> 1u) & 1u));
    float middle = 0.5f * (WAKE_REACH - WAKE_NEAREST) * (8.0f / 7.0f);
    bool  first = (((round >> 2u) + round) & 1u) != 0u;
    float4 rings = float4(0.5f * HOLD_REACH, HOLD_REACH, WAKE_NEAREST + step, WAKE_NEAREST + middle + step);
    float most = max(160.0f, WAKE_SCREEN * screenParams.x);
    float fast = max(HOLD_MOVES, HOLD_FAST * metre);
    // hold_beside has seen the first two where they are no more than 160 pixels.
    [loop]
    for (uint ring = select(HOLD_REACH * metre > 160.0f, 0u, 2u); ring < 4u; ring++)
    {
        float reach = rings[ring] * metre;
        reach = min(select(ring < 2u, reach, max(reach, WAKE_PIXELS * (rings[ring] / WAKE_REACH))), most);
        float deep = 1.5f * max(HOLD_REACH, reach / metre);
        [loop]
        for (uint k = 0u; k < 8u; k++)
        {
            // (Cosine and sine of 22.5 degrees.)
            bool   turned = (ring >= 2u) & ((ring == 2u) == first);
            float2 way = select(turned, float2(AT[k].x * 0.9239f - AT[k].y * 0.3827f, AT[k].x * 0.3827f + AT[k].y * 0.9239f), AT[k]);
            int2   p = pix + int2(floor(way * reach + 0.5f));
            [branch]
            if (all(p >= 0) & all(p <= last))
            {
                float2 at = (float2(p) + 0.5f) * screenParams.zw;
                float2 motion = mvTex.SampleLevel(s, at, 0.0f).xy * mvScale;
                float2 own = motion * screenParams.xy - viewStep;
                [branch]
                if (!rests | (dot(own, own) >= fast * fast))
                {
                    float d = zTex.Load(int3(p, 0)).x;
                    float there = v.cam8.x / ((v.cam8.y + 1.0f) - d);
                    bool  near = (d != 0.0f) & (abs(there - z) < deep);
                    [branch]
                    if (near & !rests)
                    {
                        float2 ndc = float2(mad(at.x, 2.0f, -1.0f), mad(at.y, -2.0f, 1.0f));
                        float3 pos = there * float3(
                            mad(v.cam8.z,  ndc.x, mad(v.cam8.w,  ndc.y, v.cam24.x)),
                            mad(v.cam24.y, ndc.x, mad(v.cam24.z, ndc.y, v.cam24.w)),
                            mad(v.cam40.x, ndc.x, mad(v.cam40.y, ndc.y, v.cam40.z)));
                        float3 clip = pos.x * v.r0.xyw + pos.y * v.r1.xyw + pos.z * v.r2.xyw + v.r3.xyw;
                        near = clip.z > 0.0f;
                        float2 before = clip.xy / max(clip.z, 9.99999975e-06f);
                        own = (motion - (float2(mad(0.5f, before.x, 0.5f), mad(-0.5f, before.y, 0.5f)) - at)) * screenParams.xy;
                    }
                    [branch]
                    if (near & (dot(own, own) >= fast * fast))
                    {
                        if ((asuint(matTex.Load(int3(p, 0)).y) & 8u) == 0u)
                        {
                            return (reach <= 1.001f * HOLD_REACH * metre) ? 2u : 1u;
                        }
                    }
                }
            }
        }
    }
    return 0u;
}
#endif

// As steady_search, but the best like pixel of each quarter of the six by six is kept (x: left, right; y: upper,
// lower), with its score as its weight.
bool hold_search(Texture2D<float4> zTex, Texture2D<float4> nTex, Texture2D<float4> mTex,
                 int2 base, float2 at, int2 last, float z, float3 N, uint cls,
                 float depthScale, float depthBias, float tier, int around,
                 out int4 foundX, out int4 foundY, out float4 foundW, out float4 foundRelDz, out float4 foundNdot,
                 out uint4 foundMeta)
{
    // (a quarter with no like pixel keeps a place inside the picture and no weight)
    foundX = clamp(base.x, 0, last.x);
    foundY = clamp(base.y, 0, last.y);
    foundW = 0.0f;
    foundRelDz = 0.0f;
    foundNdot = 0.0f;
    foundMeta = 0u;
    float invZ = 1.0f / max(9.99999975e-06f, z);
    [loop]
    for (int oy = -around; oy <= around + 1; oy++)
    {
        [loop]
        for (int ox = -around; ox <= around + 1; ox++)
        {
            int2 p = base + int2(ox, oy);
            [branch]
            if (all(p >= 0) & all(p < last))
            {
                float  d = abs(zTex.Load(int3(p, 0)).x);
                uint   m = asuint(mTex.Load(int3(p, 0)).x);
                float  dz = d - z;
                float  rel = min(abs(dz), abs(dz + depthBias)) * invZ;
                float2 off = float2(p) - at;
                float  score = (1.0f - saturate(rel * depthScale)) * (1.0f + hold_frames(m & 15u).x) / (1.0f + dot(off, off));
                bool4  quarter = (int4(0, 1, 2, 3) == (select(ox >= 1, 1, 0) + select(oy >= 1, 2, 0)));
                float  best = dot(select(quarter, foundW, 0.0f), 1.0f);
                [branch]
                if ((d != 0.0f) & ((m >> 6u) == cls) & (score > best))
                {
                    float ndot = dot(decode_oct(mad(nTex.Load(int3(p, 0)).xy, 2.0f, -1.0f)), N);
                    score = select(ndot >= 0.75f, score, score * tier);
                    if (score > best)
                    {
                        foundW = select(quarter, score, foundW);
                        foundX = select(quarter, p.x, foundX);
                        foundY = select(quarter, p.y, foundY);
                        foundRelDz = select(quarter, rel, foundRelDz);
                        foundNdot = select(quarter, ndot, foundNdot);
                        foundMeta = select(quarter, m, foundMeta);
                    }
                }
            }
        }
    }
    return any(foundW > 0.0f);
}

// The four places the search found as steps from the reprojection's own pixel (-2 to 3), three bits each: one word over the rest of the
// program in place of eight. With eight, the whole program took about a fifth longer, also where nothing is searched (RTX 5080).
uint hold_pack(int4 x, int4 y, int2 base)
{
    uint4 dx = uint4(x - base.x + 2) & 7u;
    uint4 dy = uint4(y - base.y + 2) & 7u;
    return dx.x | (dx.y << 3u) | (dx.z << 6u) | (dx.w << 9u) | (dy.x << 12u) | (dy.y << 15u) | (dy.z << 18u) | (dy.w << 21u);
}

// Along one axis again; `shift`: 0 for x, 12 for y.
int4 hold_places(uint at, float from, float last, uint shift)
{
    return clamp((int)from + int4((at >> (shift + uint4(0u, 3u, 6u, 9u))) & 7u) - 2, 0, (int)last);
}

// Plants at rest and in the wind: the rule for what sways, where neither the hold nor steadier leaves is at work, and for the ground they stand on.
//
// Replayed from ten captured frames of a still field of crops at dusk (2560 x 1440, 15 to 130 m off): the probes' light moves by a tenth from frame to
// frame in patches of 32 pixels, and of the crops' pixels 28 to 47 in 100 had a history of ONE frame. A blade is a pixel or two wide, so with the jitter
// its pixel is another blade, or the ground, in the next frame; the test of the normal or the class fails, the title starts over, and the patches show.
// (The probes' word that their light changed, `rough4`, was not it: 95 in 100 pixels had none.) So:
// - where the four taps have no history, or fewer than LEAF_SHORT frames, the likest pixel of each corner of the six by six around is asked, and theirs
//   is taken if it is longer: the light is alike over far more than that;
// - it is blended over up to LEAF_FRAMES frames, one and a half rounds of the probes' rays;
// - unless the light around has changed: seventeen places up to 110 pixels off, as they are lit now against what is kept of them (LEAF_SURE). One frame
//   says nothing: with a flood light behind trees half of all patches are 1.3 times off in any frame, as few rays meet so small a lamp, and a length cut
//   by that lets just that through (there patches moved by 8 percent, 5 now, 13 with the title's way). Only the fourth frame in a row that is brighter or
//   darker begins the mean anew. A mean still growing has no room for a run in its four bits: there a change of LEAF_FAR is let in at once, over
//   LEAF_QUICK's frames.
// In that field patches of crops then move by 1.3 to 1.6 percent, not 3.5 to 5.1. Light four times as bright is half there after four frames.
#define LEAF_SHORT 4.0f
#define LEAF_FRAMES 48.0f
// Is it another light, or the rays' luck? By the mean of the changes at all places, each in doublings: a lamp that one ray in a hundred meets makes one
// place forty times as bright, which says no more there than three doublings. How far apart the places are tells how much of it is luck: that
// makes the mean of the logarithms too small (LEAF_LEAN times the variance puts it back) and the change it takes to be sure greater. By the plain mean
// of eight places one leaf pixel in ninety began anew in EVERY frame under trees at night, two fifths brighter or darker at once: leaves flashed all over
// the trees. (Captured there: another light by chance in 2 to 4 frames of 100, hardly ever four in a row; one four times as bright or dark is seen in 97.)
#define LEAF_SURE 0.4f
#define LEAF_LUCK 0.4f
#define LEAF_LEAN 0.35f
#define LEAF_FAR 1.6f
// How far apart the places may be, of the change itself, for it to be the same one at all of them.
#define LEAF_AGREE 0.5f
#define LEAF_QUICK 5
#define LEAF_TURNED 0.05f
// How much of a frame's step goes by the light at the seventeen places together, and not by the pixel's own: the probes' grain is another one 64 pixels
// on, so it goes by a quarter where few rays meet a lamp. The rest keeps the pixel's own light right. Only for a whole history, in a frame whose light is no
// other one, and not by places that have just begun anew: where a lamp in a room fades, a pixel that is there already would go on darker with those around
// it that are not, and rooms were full of dark spots as far apart as the places are, for seconds.
// Never more than a half: what is kept at a place moves those around it, which move it in turn. At three quarters stripes 16 pixels apart fed each other
// and doubled every 130 frames wherever the view stood still. Up to 0.53 every pattern fades, whatever the places weigh: a pixel's own part, 1 - 0.75 then
// and its seventeenth of the rest, has to outweigh the other sixteen.
#define LEAF_LEVEL 0.4f
// Leaves that the title counts as walls: a green wall in a bar has the class of the wallpaper beside it. There 1 pixel in 100 had a whole history, 96 on the
// plants of the ceiling, which have the class, and patches moved by 10 percent from picture to picture, not 3. What tells them is how they face: of two
// quads of the last frame's normals, six pixels off to either side, both have one that is turned away from this pixel's, or one has and the normals of a quad
// are not alike (their mean is shorter than LEAF_LOOSE). A straight edge has one side like itself and the other all alike, so few of its pixels pass. Not
// beside people and vehicles: what they uncover would take the shade next to them.
#define LEAF_LOOSE 0.98f

// What the four bits of a plant's count stand for: up to 8 the frames of leaf_length, 15 a whole history, and 9 to 14 a whole one that this frame's
// light has not matched for some frames in a row: 12, 13, 14 for one to three frames of brighter light, 9, 10, 11 of darker.
// (5 to 8 stand for 6, 10, 16 and 28 frames.)
float leaf_length(int stored)
{
    return select(stored > 8, LEAF_FRAMES, select(stored <= 4, (float)stored, (float)((0x1C100A06u >> (((uint)stored - 5u) * 8u & 31u)) & 255u)));
}

// Of each corner of the six by six pixels around, the likest of the last frame (class, depth, length), weighed down if it faces elsewhere.
bool leaf_search(Texture2D<float4> zTex, Texture2D<float4> nTex, Texture2D<float4> mTex, float2 texel, int2 base, int2 last, float z, float3 N, uint cls,
                 float depthScale, float depthBias, out int4 foundX, out int4 foundY, out float4 foundW, out float4 foundRelDz, out uint4 foundMeta)
{
    static const int2 CORNER[4] = { int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2) };
    static const int2 TAP[4] = { int2(0, 1), int2(1, 1), int2(1, 0), int2(0, 0) };
    foundX = base.x;
    foundY = base.y;
    foundW = 0.0f;
    foundRelDz = 0.0f;
    foundMeta = 0u;
    float invZ = 1.0f / max(9.99999975e-06f, z);
    [unroll]
    for (uint i = 0u; i < 4u; i++)
    {
        int2   at = clamp(base + CORNER[i], int2(0, 0), last - 1);
        float2 uv = (float2(at) + 1.0f) * texel;
        float4 d = abs(zTex.GatherRed(s0, uv));
        uint4  m = asuint(mTex.GatherRed(s0, uv));
        float4 rel = min(abs(d - z), abs(d - z + depthBias)) * invZ;
        float4 score = select(and((m >> 6u) == cls, d != 0.0f), (1.0f - saturate(rel * depthScale)) * (1.0f + (float4)(m & 15u)), 0.0f);
        float  best = max(max(score.x, score.y), max(score.z, score.w));
        uint   k = select(score.w == best, 3u, select(score.z == best, 2u, select(score.x == best, 0u, 1u)));
        int2   p = at + TAP[k];
        float  ndot = dot(decode_oct(mad(nTex.Load(int3(p, 0)).xy, 2.0f, -1.0f)), N);
        foundX[i] = p.x;
        foundY[i] = p.y;
        foundW[i] = select(ndot >= 0.75f, best, best * LEAF_TURNED);
        foundRelDz[i] = rel[k];
        foundMeta[i] = m[k];
    }
    return any(foundW > 0.0f);
}

// A history's four values: of the reprojection's four pixels (a gather), or of the four the search found.
void hold_taps(Texture2D<float4> tex, float2 gatherUV, bool spread, int4 x, int4 y,
               out float4 r, out float4 g, out float4 b)
{
    [branch]
    if (spread)
    {
        float3 t0 = tex.Load(int3(x.x, y.x, 0)).xyz;
        float3 t1 = tex.Load(int3(x.y, y.y, 0)).xyz;
        float3 t2 = tex.Load(int3(x.z, y.z, 0)).xyz;
        float3 t3 = tex.Load(int3(x.w, y.w, 0)).xyz;
        r = float4(t0.x, t1.x, t2.x, t3.x);
        g = float4(t0.y, t1.y, t2.y, t3.y);
        b = float4(t0.z, t1.z, t2.z, t3.z);
    }
    else
    {
        r = tex.GatherRed(s1, gatherUV);
        g = tex.GatherGreen(s1, gatherUV);
        b = tex.GatherBlue(s1, gatherUV);
    }
}

// Adapted from luoshengjin's Darner #1161 (1ceb03e0) via Fidelity v1.7.0 (cb003eb0, GPL-3.0-or-later).
// The sign written into uavTab1_512 is negative only for the probe route. Preserve the original
// geometric weights when all taps are probes. Never mix previous raw/RT ray color into a probe,
// even if both belong to the same surface.
float4 probe_weights(float4 w, float4 signedDepth)
{
    bool4 keep = signedDepth < 0.0f;
    if (all(keep)) return w;
    float4 valid = select(keep, w, 0.0f);
    float sum = valid.x + valid.y + valid.z + valid.w;
    return valid / (sum > 0.0f ? sum : 1.0f);
}

// Signed previous depth at the exact same footprint and sampler as hold_taps.
float4 hold_signed_depths(Texture2D<float4> tex, float2 gatherUV, bool spread, int4 x, int4 y)
{
    [branch]
    if (spread)
    {
        return float4(
            tex.Load(int3(x.x, y.x, 0)).x,
            tex.Load(int3(x.y, y.y, 0)).x,
            tex.Load(int3(x.z, y.z, 0)).x,
            tex.Load(int3(x.w, y.w, 0)).x);
    }
    return tex.GatherRed(s1, gatherUV);
}

// The like neighbours the guard looks at, two pixels away: the four corners first, then the four sides.
#define HOLD_NEAR 8
static const int2 HOLD_OFFS[8] = {
    int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2),
    int2(0, -2),  int2(-2, 0), int2(2, 0),  int2(0, 2)
};

// As steady_moments, and beside the new light's mean the mean of the last frame's light (`histTex`, at the same
// pixels where the view rests, `shift` pixels on where it moves) over the neighbours that were this depth then too (a leaf's neighbour may have shown the
// sky), and this pixel's own history. `mask` has a bit for each like neighbour.
void hold_moments(Texture2D<float4> diffTex, Texture2D<float4> histTex, Texture2D<float4> zTex, Texture2D<float4> matTex,
                  Texture2D<float4> histZTex, int2 at, int2 last, float3 centre, float3 centreHist, float z, float2 zParams,
                  uint cls, float scale, float histScale,
                  int2 shift, float3 plane,
                  out float3 mean, out float3 spread, out float3 nowMean, out float3 histMean, out float n, out uint mask)
{
    float3 c0 = steady_comp(centre);
    float3 sum = c0;
    float3 sq = c0 * c0;
    float3 now = c0;
    float3 hist = steady_comp(centreHist);
    float  both = 1.0f;
    n = 1.0f;
    mask = 0u;
    float  invZ = 1.0f / max(9.99999975e-06f, z);
    [unroll]
    for (uint i = 0u; i < (uint)HOLD_NEAR; i++)
    {
        int3  p = int3(clamp(at + HOLD_OFFS[i], int2(0, 0), last), 0);
        float d = zTex.Load(p).x;
        float nz = zParams.x / ((zParams.y + 1.0f) - d);
        bool  ok = (d != 0.0f) & (abs(nz - z) * invZ < 0.0500000007f) &
                   (steady_class(asuint(matTex.Load(p).y)) == cls) &
                   same_plane(plane, p.xy - at, z, nz);
        int3  q = int3(clamp(p.xy + shift, int2(0, 0), last), 0);
        bool  was = ok & (abs(abs(histZTex.Load(q).x) - z) * invZ < 0.0500000007f);
        float3 c = steady_comp(finite_or(diffTex.Load(p).xyz * scale, 0.0f));
        float3 h = steady_comp(finite_or(histTex.Load(q).xyz * histScale, 0.0f));
        sum += select(ok, c, 0.0f);
        sq += select(ok, c * c, 0.0f);
        n += select(ok, 1.0f, 0.0f);
        now += select(was, c, 0.0f);
        hist += select(was, h, 0.0f);
        both += select(was, 1.0f, 0.0f);
        mask |= select(ok, 1u << i, 0u);
    }
    mean = sum / n;
    spread = sqrt(max(sq / n - mean * mean, 0.0f));
    nowMean = now / both;
    histMean = hist / both;
}

// A light's level in the guard's space.
float hold_level(float3 c)
{
    return dot(steady_comp(c), LUMA_WEIGHTS);
}

// Every pixel lets go of an old light in a frame of its own: a door opened, and for half a second old and new light stood side by side on plants as grain
// and as a checkerboard. So where STEP_ANEW of the like pixels around have let go lately, one whose light has changed too goes on from their history
// and not its own, with the frames of STEP_COUNT; and one that has let go itself is drawn towards theirs a little.
// After Denny's "47-even-fade" (GPL-3.0-or-later), which draws what is held towards all those around; that only who has let go is followed is Tequila's own.
// Never past what this frame's light says: what a pixel takes from those around comes back to it, and with a factor for each one's own shading leaves
// under a flood light were three hundred times too bright after 160 frames.
#define STEP_ANEW 0.4f
#define STEP_DRAWN 0.25f
#define STEP_COUNT 4
#define STEP_YOUNG 5u
#define STEP_LIKES 4.0f
// `way`: 1 where the light has come up, -1 where it has gone down, 0 where it has not changed or is not known to.
// `follows`: this history was an old one, and is theirs now.
float3 in_step(Texture2D<float4> histTex, Texture2D<float4> histZTex, Texture2D<float4> metaTex, int2 at, int2 last, float3 fresh, float3 kept, float z,
               uint cls, float histScale, uint count, int way, out bool follows)
{
    float  invZ = 1.0f / max(9.99999975e-06f, z);
    float3 hist = 0.0f;
    float  n = 0.0f, begun = 0.0f;
    [unroll]
    for (uint i = 0u; i < 8u; i++)
    {
        int2  q = clamp(at + HOLD_OFFS[i], int2(0, 0), last);
        uint  meta = asuint(metaTex.Load(int3(q, 0)).x);
        bool  like = ((meta >> 6u) == cls) & ((meta & 15u) != 0u) & (abs(abs(histZTex.Load(int3(q, 0)).x) - z) * invZ < 0.0500000007f);
        bool  anew = like & ((meta & 15u) <= STEP_YOUNG);
        hist += select(anew, steady_comp(finite_or(histTex.Load(int3(q, 0)).xyz * histScale, 0.0f)), 0.0f);
        n += select(like, 1.0f, 0.0f);
        begun += select(anew, 1.0f, 0.0f);
    }
    float3 own = steady_comp(kept);
    float3 wanted = hist / max(begun, 1.0f);
    float  was = dot(own, LUMA_WEIGHTS), here = hold_level(fresh), around = dot(wanted, LUMA_WEIGHTS);
    bool   may = (n >= STEP_LIKES) & (begun >= STEP_ANEW * n);
    bool   old = count > STEP_YOUNG;
    follows = may & old & ((around - was) * (float)way > 0.0f);
    wanted *= clamp(around, min(was, here), max(was, here)) / max(around, 1.0e-7f);
    return steady_expand(lerp(own, wanted, select(follows, 1.0f, select(may & !old, STEP_DRAWN, 0.0f))));
}

// How many times twice as bright a place of a plant is (LEAF_SURE), of two such levels.
float leaf_doublings(float now, float was)
{
    float2 lights = float2(now, was);
    lights = select(lights > 1.0f, lights * lights, lights) + 1.0e-4f;
    return clamp(log2(lights.x / lights.y), -3.0f, 3.0f);
}

// Fidelity bbc8af0: a valid match on pavement can still carry a moved shadow when both
// the centre and its like neighbours are brighter than the old lighting.
bool local_rise(float3 fresh, float3 mean, float3 spread, float n, float old, out float2 limits)
{
    float3 room = mad(STEADY_CLIP * rsqrt(n), spread, mad(STEADY_CLIP_REL, mean, 9.99999975e-05f));
    float tolerance = dot(room, LUMA_WEIGHTS);
    limits = float2(old + tolerance, dot(mean, LUMA_WEIGHTS) - tolerance);
    return (n >= STEADY_CLIP_MIN) & (min(hold_level(fresh), dot(mean, LUMA_WEIGHTS)) > limits.x);
}

// Fidelity c1687b4: confirm a local rise just outside the 5x5 filter (8 taps, 2x HOLD_OFFS)
// before releasing stale mature history behind a nearby moving caster.
bool contact_light(Texture2D<float4> lightTex, Texture2D<float4> depthTex, Texture2D<float4> matTex,
                   int2 at, int2 last, float z, float2 zParams, uint cls, float scale, float2 limits, float3 plane)
{
    uint votes = 0u;
    [loop]
    for (uint i = 0u; i < 8u; ++i)
    {
        int2 q = at + 2 * HOLD_OFFS[i];
        if (any(q < 0) | any(q > last)) continue;
        int3 p = int3(q, 0);
        float d = depthTex.Load(p).x;
        float nz = zParams.x / ((zParams.y + 1.0f) - d);
        bool like = (d != 0.0f) & (abs(nz - z) < 0.05f * z) & (steady_class(asuint(matTex.Load(p).y)) == cls);
        float luma = hold_level(finite_or(lightTex.Load(p).xyz * scale, 0.0f));
        votes += uint(like & same_plane(plane, q - at, z, nz) & (luma > limits.x) & (luma >= limits.y));
        if (votes >= 2u) return true;
    }
    return false;
}

// One light's mean level over this pixel and the like neighbours in `mask`: new (x) and as the last frame left it (y).
float2 hold_levels(Texture2D<float4> tex, Texture2D<float4> histTex, int2 at, int2 last, uint mask, float scale, float histScale,
                   int2 shift)
{
    float2 sum = float2(hold_level(finite_or(tex.Load(int3(at, 0)).xyz * scale, 0.0f)),
                        hold_level(finite_or(histTex.Load(int3(clamp(at + shift, int2(0, 0), last), 0)).xyz * histScale, 0.0f)));
    float  n = 1.0f;
    [unroll]
    for (uint i = 0u; i < (uint)HOLD_NEAR; i++)
    {
        [branch]
        if (((mask >> i) & 1u) != 0u)
        {
            int3 p = int3(clamp(at + HOLD_OFFS[i], int2(0, 0), last), 0);
            int3 q = int3(clamp(p.xy + shift, int2(0, 0), last), 0);
            sum += float2(hold_level(finite_or(tex.Load(p).xyz * scale, 0.0f)), hold_level(finite_or(histTex.Load(q).xyz * histScale, 0.0f)));
            n += 1.0f;
        }
    }
    return sum / n;
}

// The brightest new level of one light at this pixel and all neighbours, like it or not.
float hold_top(Texture2D<float4> tex, int2 at, int2 last, float scale)
{
    float top = hold_level(finite_or(tex.Load(int3(at, 0)).xyz * scale, 0.0f));
    [unroll]
    for (uint i = 0u; i < (uint)HOLD_NEAR; i++)
    {
        top = max(top, hold_level(finite_or(tex.Load(int3(clamp(at + HOLD_OFFS[i], int2(0, 0), last), 0)).xyz * scale, 0.0f)));
    }
    return top;
}

// 1: this light has come up by `ratio` (x new, y old), -1: it has gone down by it, 0: neither.
int hold_way(float2 level, float ratio)
{
    return select(level.x > mad(ratio, level.y, 9.99999975e-05f), 1, select(level.y > mad(ratio, level.x, 9.99999975e-05f), -1, 0));
}

// The mean of `tex` over this pixel (`centre`, already in the blend's space) and the like neighbours in `mask` that
// have this light at all, in the space the glossy and the translucent light are blended in.
float3 hold_fill(Texture2D<float4> tex, int2 at, int2 last, float3 centre, uint mask, float scale, float tonemapScale)
{
    float3 sum = centre;
    float  n = 1.0f;
    [unroll]
    for (uint i = 0u; i < (uint)HOLD_NEAR; i++)
    {
        float3 c = finite_or(tex.Load(int3(clamp(at + HOLD_OFFS[i], int2(0, 0), last), 0)).xyz * scale, 0.0f);
        bool   ok = (((mask >> i) & 1u) != 0u) & ((c.x + c.y + c.z) > 0.0f);
        sum += select(ok, tonemap_fwd(c, tonemapScale), 0.0f);
        n += select(ok, 1.0f, 0.0f);
    }
    return sum / n;
}

// Beside a small lamp the probes find it in few frames, and one patch passes the test for a light that changes again and again while its neighbours do
// not. So where the near pixels differ by WIDE_RATIO, the like pixels up to 48 away are asked too, and only a change they share counts. The history is
// then not given up but brought to the new brightness, by the ratio of those pixels' means: a start from two frames would show one patch's chance light
// for seconds. Past WIDE_MOST (a lamp goes on in the dark) it is given up. With fewer than WIDE_MIN like pixels (a small far ceiling) it is not given
// up either, only blended over HOLD_COUNT frames while the difference lasts.
#define WIDE_RATIO 1.6f
#define WIDE_MOST 8.0f
#define WIDE_MIN 4.0f
// A pixel with next to no history shows little more than this frame's light, so that is kept within this of the light further off.
#define NEW_RATIO 1.3f
static const int2 WIDE_OFFS[12] = {
    int2(-24, -24), int2(0, -24), int2(24, -24), int2(-24, 0), int2(24, 0), int2(-24, 24), int2(0, 24), int2(24, 24),
    int2(-48, 0), int2(48, 0), int2(0, -48), int2(0, 48)
};

// The new light and the last frame's over the like pixels further off, with the near ones' means as one more; how many were alike in both. `shift` is
// from this frame's pixels to the last frame's. `fresh` is the new light's mean over all that are alike now, and `alike` how many those are.
float hold_wide(Texture2D<float4> tex, Texture2D<float4> histTex, Texture2D<float4> zTex, Texture2D<float4> matTex,
                Texture2D<float4> histZTex, int2 at, int2 last, float z, float2 zParams, uint cls, float scale,
                float histScale, int2 shift, inout float now, inout float hist, out float fresh, out float alike)
{
    float n = 0.0f;
    fresh = now;
    alike = 0.0f;
    [loop]
    for (uint i = 0u; i < 12u; i++)
    {
        int2 q = at + WIDE_OFFS[i];
        [branch]
        if (all(q >= 0) & all(q <= last))
        {
            int3  p = int3(q, 0);
            float d = zTex.Load(p).x;
            float nz = zParams.x / ((zParams.y + 1.0f) - d);
            [branch]
            if ((d != 0.0f) & (abs(nz - z) < 0.05f * z) & (steady_class(asuint(matTex.Load(p).y)) == cls))
            {
                float c = hold_level(finite_or(tex.Load(p).xyz * scale, 0.0f));
                fresh += c;
                alike += 1.0f;
                int3 o = int3(q + shift, 0);
                [branch]
                if (all(o.xy >= 0) & all(o.xy <= last) & (abs(abs(histZTex.Load(o).x) - z) < 0.05f * z))
                {
                    now += c;
                    hist += hold_level(finite_or(histTex.Load(o).xyz * histScale, 0.0f));
                    n += 1.0f;
                }
            }
        }
    }
    now /= n + 1.0f;
    hist /= n + 1.0f;
    fresh /= alike + 1.0f;
    return n;
}

// What a history is multiplied by in the blend's space to be as bright as the new light (x new, y old).
float hold_brought(float2 level)
{
    return clamp(level.x / max(level.y, 9.99999975e-06f), 1.0f / WIDE_MOST, WIDE_MOST);
}

// What a light in the blend's space is multiplied by to lie within NEW_RATIO of the light further off.
float wide_limit(float near, float fresh, float alike)
{
    return select((alike >= WIDE_MIN) & (near > 9.99999975e-06f),
                  clamp(near, fresh / NEW_RATIO, fresh * NEW_RATIO) / max(near, 9.99999975e-06f), 1.0f);
}

// Beside a small lamp each pixel's light is chance, and a part of the chance comes round again with the jitter: no number of frames takes it away, and
// it stands on far ceilings as dots of a pixel. So the more the like pixels of the 5 x 5 around differ (from GRAIN_FROM of their mean on, whole at
// GRAIN_FULL), the more of their mean is taken in place of the pixel's own. Even light keeps every pixel's own.
#define GRAIN_FROM 0.15f
#define GRAIN_FULL 0.4f
float grain_part(float spread, float mean)
{
    return saturate((spread / max(mean, 9.99999975e-06f) - GRAIN_FROM) / (GRAIN_FULL - GRAIN_FROM));
}

float3 grain_smooth(float3 own, float3 mean, float3 spread, float n)
{
    float part = grain_part(dot(spread, LUMA_WEIGHTS), dot(mean, LUMA_WEIGHTS));
    return select(n >= STEADY_CLIP_MIN, steady_expand(lerp(steady_comp(own), mean, part)), own);
}

// The glossy light of a rough surface. Each pixel takes it from one probe of those around it, by chance: far ceilings beside a lit window stood full of
// dots. From GLOSS_ROUGH on, the mean of the like pixels (two rings around, that face about the same way: a rough wall's bumps differ) stands in for a
// pixel's own where they differ, and wholly while the history is short (`young`). Such a pixel also begins within NEW_RATIO of the light the like
// pixels further off have had. A view at rest takes the same probes for the same pixel again and again, so its dots stood in the history until the view
// moved: GLOSS_MIX of the neighbours' history (`beside`, below 0 with too few) is mixed in every frame.
#define GLOSS_ROUGH 0.25f
#define GLOSS_MIX 0.15f
#define GLOSS_FACING 0.7f
float3 gloss_smooth(Texture2D<float4> tex, Texture2D<float4> histTex, Texture2D<float4> zTex, Texture2D<float4> matTex,
                    Texture2D<float4> normTex, Texture2D<float4> histZTex, int2 at, int2 last, float3 own, float3 N, float z,
                    float2 zParams, uint cls, float scale, float histScale, float tonemapScale, int2 shift, bool kept,
                    bool young, out float3 beside)
{
    float3 sum = own;
    float  l0 = dot(own, LUMA_WEIGHTS);
    float  lum = l0;
    float  sq = l0 * l0;
    float  n = 1.0f;
    float  had = 0.0f;
    float  hadBy = 0.0f;
    float  besideBy = 0.0f;
    beside = 0.0f;
    // (Those further off only say what light there was, which nobody asks for a whole history.)
    uint count = (young & kept) ? 40u : 16u;
    // GLOSS_STRAIGHT: the sixteen near ones first, four at a time side by side with no branch between them, each one's bit saying that it is alike; then
    // what the last frame had at the nearest eight. The loop below, which has all of them otherwise, goes on with those further off. The sums are the
    // same, term for term. (All sixteen at once are no faster on an RTX 5070 Ti, and want more registers.)
    // Which form is faster is a matter of the card, so only an RTX 50 gets this one by itself (`renewed.rs`), and all others the loop.
#if GLOSS_STRAIGHT
    uint alike = 0u;
    [loop]
    for (uint four = 0u; four < 16u; four += 4u)
    [unroll]
    for (uint e = 0u; e < 4u; e++)
    {
        uint   k = four + e;
        int2   q = at + HOLD_OFFS[k & 7u] * select(k < 8u, 1, 3);
        int3   p = int3(q, 0);
        float  d = zTex.Load(p).x;
        float  nz = zParams.x / ((zParams.y + 1.0f) - d);
        float3 c = finite_or(tex.Load(p).xyz * scale, 0.0f);
        uint3  n8 = uint3(255.0f * normTex.Load(p).xyz);
        uint   n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
        float3 facing = decode_oct(mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f));
        bool   ok = all(q >= 0) & all(q <= last) & (d != 0.0f) & (abs(nz - z) < 0.05f * z) &
                    (steady_class(asuint(matTex.Load(p).y)) == cls) & (dot(facing, N) >= GLOSS_FACING) & ((c.x + c.y + c.z) > 0.0f);
        float3 t = tonemap_fwd(c, tonemapScale);
        float  l = dot(t, LUMA_WEIGHTS);
        sum += select(ok, t, 0.0f);
        lum += select(ok, l, 0.0f);
        sq += select(ok, l * l, 0.0f);
        n += select(ok, 1.0f, 0.0f);
        alike |= select(ok, 1u << k, 0u);
    }
    [branch]
    if (kept & ((alike & 255u) != 0u))
    {
        [unroll]
        for (uint j = 0u; j < 8u; j++)
        {
            int3  o = int3(at + HOLD_OFFS[j] + shift, 0);
            // (Below 0: the light there was the probes', not a ray's.)
            float oz = histZTex.Load(o).x;
            bool  was = (((alike >> j) & 1u) != 0u) & all(o.xy >= 0) & all(o.xy <= last) & (oz < 0.0f) & (abs(-oz - z) < 0.05f * z);
            float3 h = finite_or(tonemap_fwd(histTex.Load(o).xyz * histScale, tonemapScale), 0.0f);
            beside += select(was, h, 0.0f);
            besideBy += select(was, 1.0f, 0.0f);
        }
    }
    [loop]
    for (uint i = 16u; i < count; i++)
    {
        const bool near = false;
#else
    [loop]
    for (uint i = 0u; i < count; i++)
    {
        bool near = i < 16u;
#endif
        int2 q = at + select(near, HOLD_OFFS[i & 7u] * select(i < 8u, 1, 3), WIDE_OFFS[select(near, 0u, (i - 16u) % 12u)] * select(i < 28u, 1, 2));
        [branch]
        if (all(q >= 0) & all(q <= last))
        {
            int3   p = int3(q, 0);
            float  d = zTex.Load(p).x;
            float  nz = zParams.x / ((zParams.y + 1.0f) - d);
            float3 c = finite_or(tex.Load(p).xyz * scale, 0.0f);
            uint3  n8 = uint3(255.0f * normTex.Load(p).xyz);
            uint   n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
            float3 facing = decode_oct(mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f));
            [branch]
            if ((d != 0.0f) & (abs(nz - z) < 0.05f * z) & (steady_class(asuint(matTex.Load(p).y)) == cls) &
                (dot(facing, N) >= GLOSS_FACING) & ((c.x + c.y + c.z) > 0.0f))
            {
                if (near)
                {
                    float3 t = tonemap_fwd(c, tonemapScale);
                    float  l = dot(t, LUMA_WEIGHTS);
                    sum += t;
                    lum += l;
                    sq += l * l;
                    n += 1.0f;
                }
                [branch]
                if (kept & ((i < 8u) | !near))
                {
                    int3  o = int3(q + shift, 0);
                    // (Below 0: the light there was the probes', not a ray's.)
                    float oz = histZTex.Load(o).x;
                    [branch]
                    if (all(o.xy >= 0) & all(o.xy <= last) & (oz < 0.0f) & (abs(-oz - z) < 0.05f * z))
                    {
                        float3 h = finite_or(tonemap_fwd(histTex.Load(o).xyz * histScale, tonemapScale), 0.0f);
                        beside += select(near, h, 0.0f);
                        besideBy += select(near, 1.0f, 0.0f);
                        had += select(near, 0.0f, dot(h, LUMA_WEIGHTS));
                        hadBy += select(near, 0.0f, 1.0f);
                    }
                }
            }
        }
    }
    beside = select(besideBy >= 3.0f, beside / max(besideBy, 1.0f), -1.0f);
    float  mean = lum / n;
    float  part = grain_part(sqrt(max(sq / n - mean * mean, 0.0f)), mean);
    float3 light = select(n >= STEADY_CLIP_MIN, lerp(own, sum / n, select(young, 1.0f, part)), own);
    return light * select(young, wide_limit(dot(light, LUMA_WEIGHTS), had / max(hadBy, 1.0f), hadBy), 1.0f);
}

[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    const uint2 pix = dtid.xy;
    const float2 pixF = float2(pix);
    const uint biases = ud[1].w;
    const uint camBias = srv_bias(biases, 0u);

    // 1. Load main CBV and screen-bounds early-out.
    float4 screenParams = asfloat(cbMain_d[1]);
    float2 maxCoord = screenParams.xy - 1.0f;
    if ((pixF.x > maxCoord.x) | (pixF.y > maxCoord.y))
    {
        return;
    }

    uint4 cbMain32 = cbMain_d[2];
    const uint enableReproj = cbMain32.x;
    const uint packFlag     = cbMain32.w;

    // 2. Depth == 0 or optional 16x16 tile skip mask -> unified early clear.
    float depth = depthTex.Load(int3(pix, 0)).x;
    bool doClear = (depth == 0.0f);
    if (!doClear)
    {
        uint2 tileEnable = cbTile_d[157].zw; // +2512 .zw
        if ((tileEnable.x != 0u) & (tileEnable.y != 0u))
        {
            doClear = (asuint(tileMaskTex.Load(int3(pix >> 4u, 0)).x) != 0u);
        }
    }

    if (doClear)
    {
        if (packFlag != 0u)
        {
            uavTab1_736[pix] = 0.0f;
            uavTab1_640[pix] = 0.0f;
        }
        else
        {
            uavTab1_704[pix] = 0.0f;
            uavTab1_672[pix] = 0.0f;
        }

        float clearDepth = asfloat(camBuf.Load(camBias + 56u));
        uavTab1_512[pix] = clearDepth.xxxx;
        uavTab1_576[pix] = 0.0f;
        return;
    }

    const float2 uv = saturate((pixF + 0.5f) * screenParams.zw);

    // 3. Load current G-buffer, exposure, camera basis, and motion vector.

    float2 expCur = asfloat(expBuf.Load2(srv_bias(biases, 1u)));

    float3 normRGB   = gbufNormTex.Load(int3(pix, 0)).xyz;
    uint   roughWord = asuint(gbufRoughTex.Load(int3(pix, 0)).x);
    uint   matFlags  = asuint(gbufMatTex.Load(int3(pix, 0)).y);
    float3 curDiff   = finite_or(curDiffTex.Load(int3(pix, 0)).xyz * expCur.x, 0.0f);
    float2 mv        = mvTex.SampleLevel(s0, uv, 0.0f).xy;

    float4 cam8    = asfloat(camBuf.Load4(camBias + 8u));
    float4 cam24   = asfloat(camBuf.Load4(camBias + 24u));
    float3 cam40   = asfloat(camBuf.Load3(camBias + 40u));
    float2 mvScale = asfloat(camBuf.Load2(camBias + 76u));

    // Decode 24-bit packed 12+12 octahedral normal.
    uint3 n8 = uint3(255.0f * normRGB);
    uint n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
    float2 octRaw = mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f);
    float3 N = decode_oct(octRaw);

    // Decode roughness and material surface class (branchless).
    uint roughBits3 = (roughWord >> 4u) & 7u;
    uint roughBits4 = roughWord & 15u;
    bool roughBit7  = ((roughWord >> 7u) & 1u) != 0u;
    float rough3 = (float)roughBits3 * 0.142857149f;
    float rough4 = (float)roughBits4 * 0.0666666701f;

    uint matId3 = matFlags & 7u;
    uint matId2 = matFlags & 3u;
    bool isMat1 = (matId2 == 1u);
    bool isMat2 = (matId3 == 2u);
    bool isMat1Or2 = isMat1 | isMat2;
    uint surfaceClass = select(isMat1, 1u,
        select(isMat2, 2u,
        select((matId3 == 3u) | ((matFlags & 64u) != 0u), 3u, 0u)));
    const bool foliage = surfaceClass == FOLIAGE_CLASS;
    const bool sways = foliage | ((matFlags & 8u) != 0u);
    const bool asTitle = sways & !LEAVES_HELD & !STEADY_LEAVES;

    // Reconstruct linear depth and view/world-relative position.
    float2 ndc = float2(mad(uv.x, 2.0f, -1.0f), mad(uv.y, -2.0f, 1.0f));
    float linearZ = cam8.x / ((cam8.y + 1.0f) - depth);
    float3 rayDir = float3(
        mad(cam8.z,  ndc.x, mad(cam8.w,  ndc.y, cam24.x)),
        mad(cam24.y, ndc.x, mad(cam24.z, ndc.y, cam24.w)),
        mad(cam40.x, ndc.x, mad(cam40.y, ndc.y, cam40.z)));
    float3 pos = rayDir * linearZ;

    // Reprojected UV and gather coordinates.
    float2 prevUV = mad(mvScale, mv, uv);
    float2 prevPixF = mad(screenParams.xy, prevUV, -0.5f);
    float2 gatherUV = (floor(prevPixF) + 1.0f) * screenParams.zw;

    // 4. Temporal reprojection and diffuse GI accumulation.
    float4 reprojW = 0.0f;
    float3 diffOut = curDiff;
    bool   steadyBlended = false;
    bool   held = false;
    bool   beside = false;
    bool   besideFast = false;
    bool   nearbyMotion = false;
    bool   wake = false;
    int    secondaryReset = 0;
    // Where a change of light brought the history to the new brightness (WIDE_RATIO): what the glossy and the translucent one are multiplied by.
    float2 lightsToNew = 1.0f;
    float3 plane = 0.0f;
    // The view rests on this pixel (HOLD_VIEW); where it moves, how far the last frame's pixels lie from this one's.
    bool   holdRests = true;
    int2   holdShift = int2(0, 0);
    bool   holdSpread = false;
    uint   holdAt = 0u;
    // A plant, or the ground it stands on (LEAF_FRAMES).
    bool   keeps = false;
    int    holdStored = 1;
    uint   holdMask = 0u;
    float  holdBlend = 0.0f;
    float  blendFactor = 0.0f;
    float  specHistFactor = 1.0f;
    int    effHistCount = 1;
    float  negMaxPrevDepth = asfloat(0x80000000u);
    float  prevExp = 0.0f;

    bool reprojInBounds = (enableReproj != 0u) &
        (abs(mad(prevUV.x, 2.0f, -1.0f)) < 1.0f) &
        (abs(mad(prevUV.y, -2.0f, 1.0f)) < 1.0f);

    if (reprojInBounds)
    {

        float4 gPrevDepth = abs(prevDepthTex.GatherRed(s0, gatherUV));
        float4 gPrevNormX = prevNormTex.GatherRed(s0, gatherUV);
        float4 gPrevNormY = prevNormTex.GatherGreen(s0, gatherUV);
        uint4  gPrevMeta  = asuint(prevMetaTex.GatherRed(s0, gatherUV));

        // Reproject current position through previous view-projection to gauge parallax speed.
        float4 r0 = asfloat(cbPrevVP_d[26]);
        float4 r1 = asfloat(cbPrevVP_d[27]);
        float4 r2 = asfloat(cbPrevVP_d[28]);
        float4 r3 = asfloat(cbPrevVP_d[29]);

        float3 clipXYW = pos.x * r0.xyw + pos.y * r1.xyw + pos.z * r2.xyw + r3.xyw;
        float2 clipNdc = clipXYW.xy / clipXYW.z;
        float du = mad(-0.5f, clipNdc.x, prevUV.x - 0.5f);
        float dv = prevUV.y - mad(clipNdc.y, -0.5f, 0.5f);
        float uvDiff = sqrt(du * du + dv * dv);
        float motionFactor = saturate(999.999939f * uvDiff);
        float normalMotionTerm = saturate(250.0f * uvDiff);
        // A leaf by its sway in thousandths of the screen's height (see STEADY_MOTION above); never stricter than
        // motionFactor.
        float swayRows = length(float2(du, dv) * screenParams.xy) * screenParams.w;
        float steadyMotion = select((matFlags & 8u) != 0u,
                                    min(motionFactor, saturate(swayRows * (1000.0f / LEAF_SWAY))), motionFactor);
        // The view rests on this pixel: by the camera's matrices its point lay within HOLD_VIEW pixels of it in the
        // last frame, and the motion vector puts it within HOLD_OWN pixels of where the matrices do.
        float2 viewStep = (float2(mad(0.5f, clipNdc.x, 0.5f), mad(clipNdc.y, -0.5f, 0.5f)) - uv) * screenParams.xy;
        float2 ownStep = float2(du, dv) * screenParams.xy;
        holdRests = dot(viewStep, viewStep) < HOLD_VIEW * HOLD_VIEW;
        bool receiver = dot(ownStep, ownStep) < HOLD_OWN * HOLD_OWN;
        held = !SHORT_HISTORY & receiver & !asTitle & !(STEADY_LEAVES & sways);
        holdShift = select(holdRests, int2(0, 0), int2(round(prevPixF - pixF)));
        float covers = 2.0f * screenParams.w * length(float3(cam8.w, cam24.z, cam40.y)) * linearZ;
        float metre = 1.0f / max(covers, 1.0e-5f);
        HoldView view;
        view.cam8 = cam8; view.cam24 = cam24; view.cam40 = cam40;
        view.r0 = r0; view.r1 = r1; view.r2 = r2; view.r3 = r3;
        [branch]
        if (held & ((matFlags & 8u) == 0u))
        {
            uint moves = hold_beside(mvTex, depthTex, gbufMatTex, s0, int2(pix), int2(maxCoord), screenParams, mvScale,
                                     viewStep, linearZ, metre, holdRests, view, ownStep, false, nearbyMotion);
            beside = moves != 0u;
            besideFast = moves == 2u;
#if !SHORT_HISTORY
            [branch]
            if (!besideFast)
            {
                uint further = hold_wake(mvTex, depthTex, gbufMatTex, s0, int2(pix), int2(maxCoord), screenParams, mvScale,
                                         viewStep, linearZ, metre, holdRests, view, cbMain_d[2].z);
                besideFast = further == 2u;
                beside = beside | besideFast;
                nearbyMotion = nearbyMotion | besideFast;
                wake = further == 1u;
            }
#endif
        }

        float maxPrevDepth = max(max(gPrevDepth.w, gPrevDepth.z), max(gPrevDepth.x, gPrevDepth.y));
        negMaxPrevDepth = -maxPrevDepth;

        float2 cbMain256 = asfloat(cbMain_d[16].zw); // +256 .zw
        float  depthRejSlow = asfloat(cbMain_d[7].w); // +112 .w
        float  depthRejScale = select(motionFactor > 0.5f, cbMain256.x, depthRejSlow);
        float  depthBias = cbMain256.y;

        uint3 cbMain128 = cbMain_d[8].yzw; // +128 .yzw
        int   maxHistA = asint(cbMain128.x);
        int   maxHistB = asint(cbMain128.y);
        float normalRejParam = asfloat(cbMain128.z);

        // Vectorized 4-tap bilateral reprojection weights (Gather order: .w=(0,0), .z=(1,0), .x=(0,1), .y=(1,1)).
        int2 basePos = int2(prevPixF);
        int2 maxCoordI = int2(maxCoord);
        bool x0Ok = (basePos.x >= 0) & (basePos.x < maxCoordI.x);
        bool x1Ok = ((basePos.x + 1) >= 0) & ((basePos.x + 1) < maxCoordI.x);
        bool y0Ok = (basePos.y >= 0) & (basePos.y < maxCoordI.y);
        bool y1Ok = ((basePos.y + 1) >= 0) & ((basePos.y + 1) < maxCoordI.y);
        bool4 tapValid = and(bool4(x0Ok & y1Ok, x1Ok & y1Ok, x1Ok & y0Ok, x0Ok & y0Ok), (gPrevDepth != 0.0f));

        float invSafeZ = 1.0f / max(9.99999975e-06f, linearZ);
        float4 dz = gPrevDepth - linearZ;
        float4 relDz = min(abs(dz), abs(dz + depthBias)) * invSafeZ;
        uint4  tapClass = gPrevMeta >> 6u;
        float4 tapRough2 = (float4)((gPrevMeta >> 4u) & 3u) * 0.333333343f;
        float4 tapHist = (float4)(gPrevMeta & 15u);

        float4 disocc = select(tapClass == surfaceClass, saturate(relDz * depthRejScale), 1.0f);
        float accNormalConf = 0.0f;

        if (normalRejParam > 0.0f)
        {
            float4 ex = mad(gPrevNormX, 2.0f, -1.0f);
            float4 ey = mad(gPrevNormY, 2.0f, -1.0f);
            float4 nz = 1.0f - abs(ex) - abs(ey);
            float4 t  = saturate(-nz);
            float4 ox = ex + select(ex >= 0.0f, -t, t);
            float4 oy = ey + select(ey >= 0.0f, -t, t);
            float4 invL = rsqrt(ox * ox + oy * oy + nz * nz);
            float4 ndot = (ox * N.x + oy * N.y + nz * N.z) * invL;
            disocc = select(ndot < 0.75f, 1.0f, disocc);

            float normalMotionScale = normalRejParam * normalMotionTerm;
            float4 nConf = select(tapValid, saturate(100.0f * ((0.00999999978f - normalMotionScale) + ndot)), 0.0f);
            float maxNConf = max(max(nConf.x, nConf.y), max(nConf.z, nConf.w));
            accNormalConf = select((surfaceClass - 1u) < 2u, maxNConf, select(any(tapValid), 1.0f, 0.0f));
        }

        float2 f = frac(prevPixF);
        float2 omf = 1.0f - f;
        float4 bilinW = float4(omf.x * f.y, f.x * f.y, f.x * omf.y, omf.x * omf.y);
        reprojW = select(tapValid, bilinW * (1.0f - disocc), 0.0f);

        float wSum = reprojW.x + reprojW.y + reprojW.z + reprojW.w;
        // Fidelity bbc8af0 + c1687b4: a nearer foreground rejected for its class or normal still
        // passed depth near contact; do not keep a sliver of background or revive it via search.
        bool4 nearer = and(tapValid, and(gPrevDepth < linearZ, disocc >= 1.0f));
        float covered = dot(select(nearer, bilinW, 0.0f), 1.0f);
        bool solid = (matFlags & 8u) == 0u;
        if (held & solid & nearbyMotion)
        {
            covered = dot(select(and(tapValid, gPrevDepth < linearZ), bilinW * disocc, 0.0f), 1.0f);
        }
        // A thin edge keeps its light, at rest or not: where none of the four pixels is this surface, the like ones right around them stand in.
        // The picture is shifted within a pixel every frame and the motion vectors do not say so, so on anything thin the four often are
        // another surface, though nothing moved. Only where something does move close by may what is behind it be newly seen, and dark from its shade.
        bool wider = solid & held & !beside & !nearbyMotion;
        if (receiver & solid & !wider & (covered > 1.0f - covered))
        {
            wSum = 0.0f;
        }
        bool uncovered = (covered > 0.0f) & solid & !wider;
        if (nearbyMotion & held & solid)
        {
            plane = float3(dot(float3(cam8.z, cam24.y, cam40.x), N) * (2.0f * screenParams.z),
                           dot(float3(cam8.w, cam24.z, cam40.y), N) * (-2.0f * screenParams.w), dot(rayDir, N));
        }
        // None of the four taps is this surface: the pixels around them are looked through
        // (steady_search). The one found stands in for the taps: the gathers below move to it with
        // all their weight on it, so the diffuse, specular and translucent histories and the
        // history's length are all that pixel's own.
        bool searched = false;
        // Not while the view moves on (driving): the road a car has just uncovered would take
        // the history of the shade beside it, and the shade would trail behind the car.
        // Under the hold the like pixels of all four quarters stand in for the taps (hold_search): the gathers below
        // read these four pixels, weighed by their scores.
        // Neither beside something that moves: what it has just uncovered would take the shade next to it.
        keeps = asTitle;
#if SHORT_HISTORY
        // (Elsewhere the hold has the ground.)
        [branch]
        if (!keeps & receiver & !isMat1Or2)
        {
            uint4 above = asuint(prevMetaTex.GatherRed(s0, gatherUV + float2(-6.0f, -5.0f) * screenParams.zw)) >> 6u;
            uint4 below = asuint(prevMetaTex.GatherRed(s0, gatherUV + float2(5.0f, 6.0f) * screenParams.zw)) >> 6u;
            keeps = any(above == FOLIAGE_CLASS) | any(below == FOLIAGE_CLASS);
            // Leaves with the class of a wall (LEAF_LOOSE).
            [branch]
            if (!keeps & !(any(and(above >= 1u, above <= 2u)) | any(and(below >= 1u, below <= 2u))))
            {
                const float2 up = gatherUV + float2(-6.0f, -5.0f) * screenParams.zw;
                const float2 low = gatherUV + float2(5.0f, 6.0f) * screenParams.zw;
                float4 upX = prevNormTex.GatherRed(s0, up), upY = prevNormTex.GatherGreen(s0, up);
                float4 lowX = prevNormTex.GatherRed(s0, low), lowY = prevNormTex.GatherGreen(s0, low);
                float3 upSum = 0.0f, lowSum = 0.0f;
                bool   upTurned = false, lowTurned = false;
                [unroll]
                for (uint i = 0u; i < 4u; i++)
                {
                    float3 upN = decode_oct(mad(float2(upX[i], upY[i]), 2.0f, -1.0f));
                    float3 lowN = decode_oct(mad(float2(lowX[i], lowY[i]), 2.0f, -1.0f));
                    upTurned = upTurned | (dot(upN, N) < 0.75f);
                    lowTurned = lowTurned | (dot(lowN, N) < 0.75f);
                    upSum += upN;
                    lowSum += lowN;
                }
                const float loose = 16.0f * LEAF_LOOSE * LEAF_LOOSE;
                keeps = (upTurned & lowTurned) | ((upTurned | lowTurned) & ((dot(upSum, upSum) < loose) | (dot(lowSum, lowSum) < loose)));
            }
        }
#endif
        [branch]
        if (keeps & (normalRejParam > 0.0f) & ((wSum <= 0.0f) | (dot(reprojW, tapHist) < LEAF_SHORT * wSum)))
        {
            int4   foundX, foundY;
            float4 foundW, foundRelDz;
            uint4  foundMeta;
            if (leaf_search(prevDepthTex, prevNormTex, prevMetaTex, screenParams.zw, basePos, maxCoordI, linearZ, N, surfaceClass,
                            depthRejScale, depthBias, foundX, foundY, foundW, foundRelDz, foundMeta))
            {
                float4 foundHist = (float4)(foundMeta & 15u);
                float  total = dot(foundW, 1.0f);
                if ((wSum <= 0.0f) | (dot(foundW, foundHist) * wSum > dot(reprojW, tapHist) * total))
                {
                    holdSpread = true;
                    holdAt = hold_pack(foundX, foundY, basePos);
                    reprojW = foundW;
                    wSum = total;
                    relDz = foundRelDz;
                    tapHist = foundHist;
                    tapRough2 = (float4)((foundMeta >> 4u) & 3u) * 0.333333343f;
                    accNormalConf = 1.0f;
                    negMaxPrevDepth = min(negMaxPrevDepth, -1.0f);
                }
            }
        }
        // Leaves apart (LEAVES_HELD), only `wider` looks around: one pixel, and only at what faces alike.
        bool canSearch = ((foliage & !asTitle) | wider) & !beside & !uncovered & (wSum <= 0.0f) & (normalRejParam > 0.0f);
        [branch]
        if (((held & holdRests) | wider) & canSearch)
        {
            int4   holdX;
            int4   holdY;
            float4 foundW;
            float4 foundRelDz;
            float4 foundNdot;
            uint4  foundMeta;
            if (hold_search(prevDepthTex, prevNormTex, prevMetaTex, basePos, prevPixF, maxCoordI, linearZ, N, surfaceClass,
                            depthRejScale, depthBias, select(wider, 0.0f, HOLD_TIER), select(wider, 1, 2), holdX, holdY, foundW, foundRelDz, foundNdot, foundMeta))
            {
                holdSpread = true;
                holdAt = hold_pack(holdX, holdY, basePos);
                reprojW = foundW;
                wSum = foundW.x + foundW.y + foundW.z + foundW.w;
                relDz = foundRelDz;
                tapHist = (float4)(foundMeta & 15u);
                tapRough2 = (float4)((foundMeta >> 4u) & 3u) * 0.333333343f;
                float4 foundNConf = select(foundW > 0.0f,
                                           saturate(100.0f * ((0.00999999978f - normalRejParam * normalMotionTerm) + foundNdot)), 0.0f);
                accNormalConf = select((surfaceClass - 1u) < 2u,
                                       max(max(foundNConf.x, foundNConf.y), max(foundNConf.z, foundNConf.w)), 1.0f);
                negMaxPrevDepth = min(negMaxPrevDepth, -1.0f);
            }
        }
        [branch]
        if (!SHORT_HISTORY & !(held & holdRests) & !wider & canSearch & (STEADY_MOTION < STEADY_STILL))
        {
            int2  foundAt;
            float foundRelDz;
            float foundNdot;
            uint  foundMeta;
            searched = steady_search(prevDepthTex, prevNormTex, prevMetaTex, basePos, prevPixF, maxCoordI, linearZ, N, surfaceClass,
                                     depthRejScale, depthBias, foundAt, foundRelDz, foundNdot, foundMeta);
            if (searched)
            {
                gatherUV = (float2(foundAt) + 1.0f) * screenParams.zw;
                reprojW = float4(0.0f, 0.0f, 0.0f, 1.0f);
                wSum = 1.0f;
                relDz = foundRelDz;
                tapHist = (float)(foundMeta & 15u);
                tapRough2 = (float)((foundMeta >> 4u) & 3u) * 0.333333343f;
                float foundNConf = saturate(100.0f * ((0.00999999978f - normalRejParam * normalMotionTerm) + foundNdot));
                accNormalConf = select((surfaceClass - 1u) < 2u, foundNConf, 1.0f);
                // (only its direction is used, by the view alignment below: never a zero length)
                negMaxPrevDepth = min(negMaxPrevDepth, -1.0f);
            }
        }
        if (wSum > 0.0f)
        {
            float invWSum = 1.0f / wSum;
            reprojW *= invWSum;

            // Only the steady program encodes the hold's state in the count.
#if SHORT_HISTORY
            int histCount = (int)(dot(reprojW, tapHist) + 0.5f) + 1;
#else
            // A count cannot be averaged over the four pixels: the one with the most weight gives it.
            float  topW = max(max(reprojW.x, reprojW.y), max(reprojW.z, reprojW.w));
            int    holdTop = (int)select(reprojW.w == topW, tapHist.w,
                                  select(reprojW.z == topW, tapHist.z, select(reprojW.x == topW, tapHist.x, tapHist.y)));
            int    histCount = select(asTitle, (int)(dot(reprojW, tapHist) + 0.5f) + 1, select(holdTop + 1 >= HOLD_WHOLE, HOLD_COUNT, holdTop + 1));
#endif

            // (A plant's count is a state and no number: that of the pixel with the most weight.)
            float leafTop = max(max(reprojW.x, reprojW.y), max(reprojW.z, reprojW.w));
            int   leafStored = (int)select(reprojW.w == leafTop, tapHist.w, select(reprojW.z == leafTop, tapHist.z, select(reprojW.x == leafTop, tapHist.x, tapHist.y)));

            float4 depthPenalty = mad(-0.5f * saturate(64.0f * relDz), motionFactor, 1.0f);
            float reprojConf = dot(reprojW, depthPenalty) * accNormalConf;

            // Load previous exposure, previous diffuse history, and half-res bilateral AO.
            prevExp = asfloat(prevExpBuf.Load(srv_bias(biases, 2u)));

            float4 gDiffR;
            float4 gDiffG;
            float4 gDiffB;
            hold_taps(prevDiffTex, gatherUV, holdSpread, hold_places(holdAt, prevPixF.x, maxCoord.x, 0u), hold_places(holdAt, prevPixF.y, maxCoord.y, 12u), gDiffR, gDiffG, gDiffB);
            float3 prevDiff = finite_or(weighted_gather_rgb(reprojW, gDiffR, gDiffG, gDiffB) * prevExp, curDiff);

            float3 cbMain512 = asfloat(cbMain_d[32].xyz);
            float  useRoughDisocc = asfloat(cbMain_d[13].w); // +208 .w
            float  specHistScale  = asfloat(cbMain_d[30].z); // +480 .z

            float conf = reprojConf;
            if (((matFlags & 23u) != 3u) & (useRoughDisocc > 0.0f) & !roughBit7 & (matId3 != 5u))
            {
                float4 gHalfZ = halfDepthAoTex.GatherGreen(s1, uv);
                float2 halfF = frac(mad(cbMain512.xy, uv, -0.5f));
                float2 halfOmf = 1.0f - halfF;
                float invSafeZ2 = 1.0f / max(0.00100000005f, linearZ);

                float4 halfPass = select(abs(gHalfZ - linearZ) * invSafeZ2 < 0.0500000007f, 1.0f, 0.0f);
                float4 hw = halfPass * float4(
                    halfF.y * halfOmf.x,
                    halfF.x * halfF.y,
                    halfF.x * halfOmf.y,
                    halfOmf.x * halfOmf.y);

                float halfAo = 1.0f;
                if (any(hw > 0.0f))
                {
                    float4 gHalfAo = halfDepthAoTex.GatherRed(s1, uv);
                    halfAo = dot(gHalfAo, hw) / (hw.x + hw.y + hw.z + hw.w);
                }

                float ao1 = saturate(halfAo);
                float ao2 = ao1 * ao1;
                float ao4 = ao2 * ao2;
                float prevRough2 = dot(reprojW, tapRough2);
                float2 cbMain176 = asfloat(cbMain_d[11].zw); // +176 .zw
                float invDenom = 1.0f / (cbMain176.x - cbMain176.y);
                invDenom = select(isinf(invDenom), abs(invDenom), invDenom);
                float roughRamp = saturate((abs(rough3 - prevRough2) - cbMain176.y) * invDenom);
                float roughMod = mad(cbMain512.z, rough3 - 1.0f, 1.0f);
                conf = (reprojConf * ao4) * roughRamp * roughMod;
            }

            float2 cbMain400 = asfloat(cbMain_d[25].xy);
            float roughMod4 = select(isMat1Or2 & (cbMain400.x > 0.0f), mad(cbMain400.y, 1.0f - rough4, rough4), rough4);

            specHistFactor = specHistScale * roughMod4;
            // rough4 is no roughness on matte surfaces: the final gather (2dc364df5d3278b8) stores there what the pixel's probe says, 15 for steady
            // light down to 0 where it says that its light just changed, and the history is cut to a frame. Far away one step of the probes' jitter
            // lands on another tree, or on the sky behind it: the same false alarm every 32 frames, and a patch of light that drops and builds up
            // again. So there the matte light keeps its history through the alarm. The rule is the classic version's (`shaders/replace`, nbidal18,
            // Ememas07/tequila#26).
            float pixelMetres = linearZ * (2.0f * screenParams.z) * length(float3(cam8.z, cam24.y, cam40.x));
            float farAway = select(isMat1Or2, 0.0f, saturate((pixelMetres - 0.05f) * 12.5f));
            float histKeep = (16.0f * conf) * lerp(specHistFactor, specHistScale, farAway);
            effHistCount = select(keeps, (int)min(leaf_length(leafStored) + 1.0f, 16.0f), min((int)max(1.0f, histKeep), histCount));
            float3 curUse = curDiff;
            float3 prevUse = prevDiff;
            bool holdLong = false;
            steadyBlended = true;
#if SHORT_HISTORY
            // The pack's ordinary history can still blend a dark footprint into bright road. Only
            // look for close motion when the pixel has history and has actually brightened.
            float old = hold_level(prevDiff);
            [branch]
            if (receiver & solid & (effHistCount > 1) & (hold_level(curDiff) > 1.1f * old + 0.0001f))
            {
                hold_beside(mvTex, depthTex, gbufMatTex, s0, int2(pix), int2(maxCoord), screenParams, mvScale,
                            viewStep, linearZ, metre, holdRests, view, ownStep, true, nearbyMotion);
                [branch]
                if (nearbyMotion)
                {
                    plane = float3(dot(float3(cam8.z, cam24.y, cam40.x), N) * (2.0f * screenParams.z),
                                   dot(float3(cam8.w, cam24.z, cam40.y), N) * (-2.0f * screenParams.w), dot(rayDir, N));
                    float3 mean, spread;
                    float n;
                    float2 limits;
                    steady_moments(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), curDiff, linearZ, cam8.xy,
                                   surfaceClass, expCur.x, mean, spread, n, plane);
                    if (local_rise(curDiff, mean, spread, n, old, limits) &&
                        contact_light(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), linearZ, cam8.xy,
                                      surfaceClass, expCur.x, limits, plane))
                    {
                        effHistCount = 1;
                    }
                }
            }
            holdStored = effHistCount;
#else
            // Steadier indirect light: where the last frame reprojects onto this surface, at least
            // STEADY_FRAMES frames of it are kept (scaled by how well it reprojects, and never more
            // than the frames there are). The title's own rule leaves a frame or two beside vehicles
            // (probe responsiveness, occlusion change), and its one-sample gather shows as grain there.
            // On a surface that itself moves (a car), only STEADY_MOVING frames.
            int titleHist = effHistCount;
            float steadyFrames = lerp((float)STEADY_FRAMES, (float)STEADY_MOVING, saturate(STEADY_MOTION));
            int steady = (int)(steadyFrames * saturate(reprojConf));
            effHistCount = select(asTitle, effHistCount, max(effHistCount, min(histCount, steady)));
            // A history the search found is a pixel or two off: the floor's frames of it at most.
            effHistCount = select(searched, min(effHistCount, STEADY_FRAMES), effHistCount);
            // The floor holds only a history that still matches this frame's light. The title shortens
            // the history where the light changes, and on the road a moving car's shade has just left
            // the floor kept the old shade as a trail: the road is still while the car drives on, so
            // its own motion cannot tell this. Where the history lies outside the like pixels' gathers
            // around this one (their mean, give or take STEADY_CLIP of its standard errors), the title's own length
            // is used, with the history drawn into that range. A grainy gather has a wide spread, so
            // the grain the floor is for is not taken for a change.
            bool floorUp = effHistCount > titleHist;
            [branch]
            if (!held & !asTitle & (floorUp | (effHistCount <= STEADY_FILL)))
            {
                float3 mean;
                float3 spread;
                float  n;
                steady_moments(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), curDiff, linearZ, cam8.xy, surfaceClass, expCur.x,
                               mean, spread, n);
                float3 prevC = steady_comp(prevDiff);
                float3 room = mad(STEADY_CLIP * rsqrt(n), spread, mad(STEADY_CLIP_REL, mean, 9.99999975e-05f));
                if (floorUp & (n >= STEADY_CLIP_MIN) & any(abs(prevC - mean) > room))
                {
                    effHistCount = titleHist;
                    prevUse = steady_expand(clamp(prevC, mean - room, mean + room));
                }
                // With next to no history even so, the gather is averaged over its neighbours.
                if (effHistCount <= STEADY_FILL)
                {
                    curUse = steady_expand(mean);
                }
            }
            [branch]
            if (held)
            {
                // A light that changes (see HOLD_FRAMES above): the like pixels' new light against their history.
                float3 mean;
                float3 spread;
                float3 nowMean;
                float3 histMean;
                float  n;
                hold_moments(curDiffTex, prevDiffTex, depthTex, gbufMatTex, prevDepthTex, int2(pix), int2(maxCoord), curDiff, prevDiff,
                             linearZ, cam8.xy, surfaceClass, expCur.x, prevExp,
                             holdShift, plane,
                             mean, spread, nowMean, histMean, n, holdMask);
                float2 level = float2(dot(nowMean, LUMA_WEIGHTS), dot(histMean, LUMA_WEIGHTS));
                int    way = (n >= 2.0f) ? hold_way(level, HOLD_RATIO) : 0;
                // Whether the like pixels further off say the same (WIDE_RATIO). Not beside something that moves: its shade is a change of few pixels.
                bool  agreed = false;
                bool  alone = false;
                float toNew = 1.0f;
                float fresh;
                float alike;
                [branch]
                if ((n >= 2.0f) & !nearbyMotion & (hold_way(level, WIDE_RATIO) != 0))
                {
                    float2 wide = level;
                    float  likes = hold_wide(curDiffTex, prevDiffTex, depthTex, gbufMatTex, prevDepthTex, int2(pix), int2(maxCoord), linearZ,
                                             cam8.xy, surfaceClass, expCur.x, prevExp, holdShift, wide.x, wide.y, fresh, alike);
                    alone = likes < WIDE_MIN;
                    if (!alone)
                    {
                        level = wide;
                        way = hold_way(level, WIDE_RATIO);
                        agreed = hold_way(level, WIDE_MOST) == 0;
                        toNew = hold_brought(level);
                    }
                }
                // Fidelity bbc8af0 + c1687b4: a moving shadow cleared behind a nearby caster shows up as a local rise.
                float2 contactLimits = 0.0f;
                bool directSurface = held & !searched & !holdSpread & solid;
                bool contact = directSurface & local_rise(curDiff, mean, spread, n, hold_level(prevDiff), contactLimits);
                [branch]
                if (contact && !nearbyMotion)
                {
                    hold_beside(mvTex, depthTex, gbufMatTex, s0, int2(pix), int2(maxCoord), screenParams, mvScale,
                                viewStep, linearZ, metre, holdRests, view, ownStep, true, nearbyMotion);
                    // Motion only the inner ring found: the plane is still 0 here, and every offset would count as on it.
                    [branch]
                    if (nearbyMotion)
                    {
                        plane = float3(dot(float3(cam8.z, cam24.y, cam40.x), N) * (2.0f * screenParams.z),
                                       dot(float3(cam8.w, cam24.z, cam40.y), N) * (-2.0f * screenParams.w), dot(rayDir, N));
                    }
                }
                contact = contact & nearbyMotion;
                [branch]
                if (contact)
                {
                    contact = contact_light(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), linearZ,
                                            cam8.xy, surfaceClass, expCur.x, contactLimits, plane);
                }
                // One bright frame does not say that a shadow went: the grain is alike over a whole probe's patch, so the pixels around show no
                // spread and agree with it, and beside somebody who only breathes every such frame threw a whole history away. So it is counted
                // like the other changes: twice where the light has come up by HOLD_RATIO, which gives the history up with the second frame.
                // Beside something that does move by itself the history is short already (HOLD_BESIDE, HOLD_SLOWLY) and one frame is enough.
                if (contact)
                {
                    way = select(way > 0, 2, 1);
                }
                // Fidelity 07afc49: keep stable diffuse GI when only glossy or translucent history resets.
                bool secondaryOnly = way == 0;
                [branch]
                if (secondaryOnly)
                {
                    uint flags = asuint(giFlagsTex.Load(int3(pix, 0)).y);
                    bool lone = n < 2.0f;
                    [branch]
                    if (lone)
                    {
                        level = float2(hold_top(curDiffTex, int2(pix), int2(maxCoord), expCur.x), hold_level(prevDiff));
                        way = min(hold_way(level, HOLD_LONE), 0);
                    }
                    [branch]
                    if ((way == 0) & ((flags & 4u) != 0u) & (rough4 >= HOLD_GUARD))
                    {
                        level = hold_levels(curSpecTex, prevSpecTex, int2(pix), int2(maxCoord), holdMask, expCur.x, prevExp, holdShift);
                        level.x = lone ? hold_top(curSpecTex, int2(pix), int2(maxCoord), expCur.x) : level.x;
                        way = hold_way(level, lone ? HOLD_LONE : HOLD_RATIO_LIGHTS);
                        way = lone ? min(way, 0) : way;
                        // One patch's chance light, as for the matte light.
                        [branch]
                        if ((way != 0) & !lone & !nearbyMotion & (rough4 >= GLOSS_ROUGH))
                        {
                            float2 wide = level;
                            float  likes = hold_wide(curSpecTex, prevSpecTex, depthTex, gbufMatTex, prevDepthTex, int2(pix), int2(maxCoord), linearZ,
                                                     cam8.xy, surfaceClass, expCur.x, prevExp, holdShift, wide.x, wide.y, fresh, alike);
                            level = select(likes >= WIDE_MIN, wide, level);
                            way = select(likes >= WIDE_MIN, hold_way(level, HOLD_RATIO_LIGHTS), way);
                        }
                    }
                    [branch]
                    if ((way == 0) & ((flags & 8u) != 0u))
                    {
                        level = hold_levels(curTransTex, prevTransTex, int2(pix), int2(maxCoord), holdMask, expCur.x, prevExp, holdShift);
                        level.x = lone ? hold_top(curTransTex, int2(pix), int2(maxCoord), expCur.x) : level.x;
                        way = hold_way(level, lone ? HOLD_LONE : HOLD_RATIO_LIGHTS);
                        way = lone ? min(way, 0) : way;
                    }
                }
                bool  fails = way != 0;
                int   run = hold_run(holdTop);
                // The probes' rays come round after 32 frames, and a small lamp is hit in a few of those: all the others are far darker than
                // the mean, which says nothing. So a light is gone when it stays away for longer than a round: a step in every eighth frame,
                // and one frame that is not dark begins anew. A rise needs its frames one after the other too, eight of them: with four, a
                // few pixels in every round were made brighter by chance, up to eight times, and stood there as dots.
                uint  round = cbMain_d[2].z;
                int   up = select(contact, way, select((round & 1u) == 0u, 1, 0));
                int   down = select((round & 7u) == 0u, 1, 0);
                run = select(way > 0, max(run, 0) + up, select(way < 0, min(run, 0) - down, 0));
                bool  whole = holdTop >= HOLD_WHOLE;
                bool  opened = whole & fails & ((run >= HOLD_UP) | (run <= -HOLD_DOWN));
                bool  brought = opened & agreed & !secondaryOnly & !contact;
                bool  eased = opened & alone & !secondaryOnly & !contact;
                opened = opened & !eased;
                contact = contact & (opened | (!whole & beside));

                // The history's own length, whatever the title's rule made of it (at rest its cuts are the grain's).
                int left = select(level.y > HOLD_GONE * level.x, 1, HOLD_OPEN);
                // (The threshold is another one than that of the rounding below: half a turn on.)
                int grown = hold_grow(holdTop, frac(hold_dice(uint2(pix), curDiff + 3.0f * prevDiff, linearZ) + 0.5f));
                bool keepDiffuse = opened & secondaryOnly & !holdSpread & (holdMask != 0u);
                [branch]
                if (brought)
                {
                    holdStored = HOLD_WHOLE;
                    effHistCount = HOLD_COUNT;
                    // The lamp lights these too, by a share of their own.
                    uint flags = asuint(giFlagsTex.Load(int3(pix, 0)).y);
                    [branch]
                    if ((flags & 4u) != 0u)
                    {
                        lightsToNew.x = hold_brought(hold_levels(curSpecTex, prevSpecTex, int2(pix), int2(maxCoord), holdMask, expCur.x, prevExp, holdShift));
                    }
                    [branch]
                    if ((flags & 8u) != 0u)
                    {
                        lightsToNew.y = hold_brought(hold_levels(curTransTex, prevTransTex, int2(pix), int2(maxCoord), holdMask, expCur.x, prevExp, holdShift));
                    }
                }
                else if (keepDiffuse)
                {
                    secondaryReset = left;
                    holdStored = HOLD_WHOLE;
                    effHistCount = HOLD_COUNT;
                }
                else
                {
                    holdStored = select(opened, left, select(whole, hold_store(run), grown));
                    effHistCount = select(holdStored >= 6, HOLD_COUNT, select(holdStored == 5, HOLD_FIVE, clamp(holdStored, 1, 2)));
                }
                if (contact)
                {
                    effHistCount = 1;
                    holdStored = 1;
                }
                int besideFrames = select(besideFast, min(effHistCount, HOLD_BESIDE),
                                          select(holdStored >= HOLD_SLOWLY, HOLD_SLOWLY, effHistCount));
                effHistCount = select(beside, besideFrames, effHistCount);
                // (only where the view moves: a history the nearest like pixel gave, a pixel or two off)
                effHistCount = select(searched, min(effHistCount, STEADY_FRAMES), effHistCount);
                holdStored = select(beside, min(holdStored, select(besideFast, HOLD_BESIDE_STORED, HOLD_SLOWLY)), holdStored);
                // Further off from something fast (hold_wake).
                effHistCount = select(wake & !contact & (holdTop >= WAKE_STORED), WAKE_FRAMES, effHistCount);
                holdStored = select(wake, min(holdStored, WAKE_STORED), holdStored);
                holdLong = (effHistCount >= HOLD_COUNT) & !eased;
                prevUse = brought ? steady_expand(steady_comp(prevDiff) * toNew) : prevDiff;
                // With next to no history the gather is averaged over its neighbours, as above.
                bool few = (effHistCount <= STEADY_FILL) | contact;
                [branch]
                if (few & !nearbyMotion)
                {
                    float2 near = dot(mean, LUMA_WEIGHTS);
                    float  a = near.x;
                    hold_wide(curDiffTex, prevDiffTex, depthTex, gbufMatTex, prevDepthTex, int2(pix), int2(maxCoord), linearZ, cam8.xy, surfaceClass,
                              expCur.x, prevExp, holdShift, near.x, near.y, fresh, alike);
                    mean *= wide_limit(a, fresh, alike);
                }
                curUse = few ? steady_expand(mean) : grain_smooth(curDiff, mean, spread, n);
            }
            else
            {
                holdStored = select(asTitle, effHistCount, min(effHistCount, HOLD_WHOLE));
            }
#endif
            int clampedHist = min(select(isMat1Or2, maxHistB, maxHistA), effHistCount);
            blendFactor = 1.0f - (1.0f / (float)clampedHist);
            float3 prevComp = select(prevUse  > 1.0f, sqrt(prevUse),  prevUse);
            float3 curComp  = select(curUse   > 1.0f, sqrt(curUse),   curUse);
            [branch]
            if (keeps)
            {
                static const int2 WIDE[16] = { int2(-18, -18), int2(20, -16), int2(-16, 20), int2(18, 18), int2(-44, 6), int2(46, -8), int2(8, -44), int2(-6, 46),
                                               int2(-70, -62), int2(66, -72), int2(-64, 70), int2(72, 64), int2(-108, 10), int2(110, -14), int2(12, -108), int2(-10, 110) };
                float ownWas = hold_level(prevDiff);
                float moved = hold_level(curDiff) - ownWas;
                float likes = 1.0f;
                float step = leaf_doublings(hold_level(curDiff), ownWas);
                float steps = step;
                float squares = step * step;
                float places = 1.0f;
                [unroll]
                for (uint i = 0u; i < 16u; i++)
                {
                    int2 at = clamp(int2(pix) + WIDE[i], int2(0, 0), maxCoordI);
                    int2 was = clamp(at + basePos - int2(pix), int2(0, 0), maxCoordI);
                    float nowThere = hold_level(finite_or(curDiffTex.Load(int3(at, 0)).xyz * expCur.x, 0.0f));
                    float wasThere = hold_level(finite_or(prevDiffTex.Load(int3(was, 0)).xyz * prevExp, 0.0f));
                    // A place counts by how alike the light kept there is. (By that alone, and as a difference: a ratio of the two leans to the bright.)
                    float like = min(wasThere, ownWas) / max(max(wasThere, ownWas), 1.0e-7f);
                    // The sky has no light, and to a whole history a place that has just begun anew says nothing.
                    int   stored = (int)(asuint(prevMetaTex.Load(int3(was, 0)).x) & 15u);
                    float lit = (float)((wasThere > 0.0f) & ((leafStored <= 8) | (stored > 8)));
                    moved += lit * like * (nowThere - wasThere);
                    likes += lit * like;
                    step = leaf_doublings(nowThere, wasThere) * lit;
                    steps += step;
                    squares += step * step;
                    places += lit;
                }
                float length = min(leaf_length(leafStored) + 1.0f, LEAF_FRAMES);
                float dice = hold_dice(uint2(pix.yx), curDiff, linearZ);
                int   ups = select((leafStored >= 12) & (leafStored <= 14), leafStored - 11, 0);
                int   downs = select((leafStored >= 9) & (leafStored <= 11), leafStored - 8, 0);
                float change = steps / places;
                float apart = max(squares / places - change * change, 0.0f);
                change += LEAF_LEAN * apart;
                float sure = LEAF_SURE + LEAF_LUCK * sqrt(apart);
                bool  up = change > sure;
                bool  down = -change > sure;
                bool  follows = false;
                // The places agree: a door or a lamp, and not the luck of a few rays. (Without this a flood light moved a fifth more patches of leaves.)
                bool  agree = (up | down) & (sqrt(apart) < LEAF_AGREE * abs(change));
                [branch]
                if (agree)
                {
                    prevUse = in_step(prevDiffTex, prevDepthTex, prevMetaTex, basePos, maxCoordI, curDiff, prevUse, linearZ, surfaceClass, prevExp,
                                      (uint)leafStored, (int)up - (int)down, follows);
                    prevComp = select(prevUse > 1.0f, sqrt(prevUse), prevUse);
                }
                if (leafStored > 8)
                {
                    int run = select(up, ups, select(down, downs, 0));
                    holdStored = select(up, 12 + run, select(down, 9 + run, 15));
                    // The fourth in a row: the light is another one, and its mean begins anew.
                    if ((up | down) & (run >= 3))
                    {
                        // (Below LEAF_SHORT it would have the old light back from the first one around that has not let go yet. By chance that is right.)
                        length = agree ? 2.25f : 3.0f;
                        holdStored = agree ? 4 : 3;
                    }
                }
                else
                {
                    float grown = leaf_length(select(leafStored >= 8, 15, leafStored + 1)) - leaf_length(leafStored);
                    holdStored = select(dice * grown < 1.0f, select(leafStored >= 8, 15, leafStored + 1), leafStored);
                    holdStored = max(holdStored, 1);
                    // A mean still growing has no room for a run: a change by far is let in at once.
                    if ((leafStored > LEAF_QUICK) & (abs(change) > max(sure, LEAF_FAR)))
                    {
                        length = min(length, leaf_length(LEAF_QUICK));
                        holdStored = LEAF_QUICK;
                    }
                }
                if (follows)
                {
                    length = min(length, leaf_length(STEP_COUNT));
                    holdStored = min(holdStored, STEP_COUNT);
                }
                blendFactor = 1.0f - 1.0f / length;
                [flatten]
                if ((leafStored > 8) & (holdStored == 15))
                {
                    // (All of it in the compressed light, as the levels are.)
                    curComp = lerp(curComp, prevComp * clamp(1.0f + moved / (likes * max(ownWas, 1.0e-7f)), 0.0f, 8.0f), LEAF_LEVEL);
                }
            }
            // The half-size picture of section 8 keeps this length; the three lights of a whole history at rest are
            // blended over HOLD_FRAMES.
            holdBlend = blendFactor;
            blendFactor = select(holdLong, max(blendFactor, 1.0f - 1.0f / select(holdStored < HOLD_WHOLE, HOLD_SIX,
                                                                                         (float)HOLD_FRAMES)),
                                 blendFactor);

            // Perceptually compressed HDR temporal blend for diffuse GI.
            float3 blended  = lerp(curComp, prevComp, blendFactor);
            diffOut = select(blended > 1.0f, blended * blended, blended);

            // Diffuse and its packed half-resolution weight are final; apply the short reset to glossy/translucent only.
            if (secondaryReset > 0)
            {
                effHistCount = min(effHistCount, secondaryReset);
                blendFactor = 1.0f - 1.0f / (float)min(clampedHist, secondaryReset);
            }
        }
    }

    // No history at all (off screen last frame, or just uncovered): the same average.
    [branch]
    if (!SHORT_HISTORY & !asTitle & !steadyBlended)
    {
        diffOut = steady_fill(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), curDiff, linearZ, cam8.xy, surfaceClass, expCur.x, plane);
    }

    // 5. Store diffuse GI, signed linear depth, octahedral normal, and packed history metadata.
    float3 diffFinal = finite_radiance_max(diffOut * expCur.y, packFlag != 0u ? 65408.0f : 65504.0f);
    uint giFlags = asuint(giFlagsTex.Load(int3(pix, 0)).y);
    bool hasSpec  = ((giFlags >> 2u) & 1u) != 0u;
    bool hasTrans = (giFlags & 8u) != 0u;

    if (packFlag != 0u)
    {
        // Where held or kept: up or down by the remainder, so that a move of less than half a step a frame is not lost.
        uavTab1_736[pix] = asfloat(select(held | keeps, pack_rgb9e5_dice(diffFinal, hold_dice(uint2(pix), curDiff, linearZ)),
                                       pack_rgb9e5(diffFinal))).xxxx;
    }
    else
    {
        uavTab1_704[pix] = float4(diffFinal, 0.0f);
    }

    uavTab1_512[pix] = select(hasSpec, -linearZ, linearZ).xxxx;
    uavTab1_576[pix] = float4(encode_oct_unorm(N), 0.0f, 0.0f);

    uint rough2Packed = (uint)(0.428571463f * (float)roughBits3);
    uint metaWord = (surfaceClass << 6u) | (rough2Packed << 4u) | (uint)clamp(holdStored, 1, 15);
    uavTab1_544[pix] = asfloat(metaWord).xxxx;

    // Lazily compute shared tonemap parameters and view-ray alignment only when needed.
    uint packSpecFlag = cbTonemap_d[42].x;

    float tonemapScale = 0.0f;
    float viewAlign = 0.0f;
    // How far the view turned around this point since the last frame, in radians.
    float viewTurn = 1.0f;
    if (hasSpec | (hasTrans & (blendFactor > 0.0f)))
    {
        tonemapScale = asfloat(cbTonemap_d[9].x) * expLutTex.Load(int3(0, 0, 0)).x;

        if (blendFactor > 0.0f)
        {
            float3 pr0 = asfloat(cbMain_d[21].xyz);
            float3 pr1 = asfloat(cbMain_d[22].xyz);
            float3 pr2 = asfloat(cbMain_d[23].xyz);
            float2 prevNdc = float2(mad(prevUV.x, 2.0f, -1.0f), mad(prevUV.y, -2.0f, 1.0f));
            float3 prevRay = float3(
                mad(pr0.x, prevNdc.x, mad(pr0.y, prevNdc.y, pr0.z)),
                mad(pr1.x, prevNdc.x, mad(pr1.y, prevNdc.y, pr1.z)),
                mad(pr2.x, prevNdc.x, mad(pr2.y, prevNdc.y, pr2.z)));
            float3 prevDir = normalize(prevRay * negMaxPrevDepth);
            float3 curDir  = normalize(pos);
            viewAlign = saturate((-dot(curDir, prevDir) - 0.995000005f) * 200.000198f);
            viewTurn = length(curDir + prevDir);
        }
    }

    // 6. Specular GI temporal accumulation.
    if (hasSpec)
    {
        float3 curSpec = finite_or(curSpecTex.Load(int3(pix, 0)).xyz * expCur.x, 0.0f);
        float3 tmSpec  = tonemap_fwd(curSpec, tonemapScale);

        // Under the hold, on a wide lobe: the like neighbours' mean while the history is short, as the matte light.
        bool holdGloss = held & (rough4 >= HOLD_GUARD);
        bool gloss = !SHORT_HISTORY & (held | !steadyBlended) & !asTitle & (rough4 >= GLOSS_ROUGH);
        float3 specBeside = -1.0f;
        [branch]
        if (gloss)
        {
            tmSpec = gloss_smooth(curSpecTex, prevSpecTex, depthTex, gbufMatTex, gbufNormTex, prevDepthTex, int2(pix), int2(maxCoord), tmSpec, N,
                                  linearZ, cam8.xy, surfaceClass, expCur.x, prevExp, tonemapScale, holdShift,
                                  steadyBlended & !nearbyMotion, (holdStored < HOLD_WHOLE) | (secondaryReset > 0), specBeside);
        }
        [branch]
        if (!gloss & holdGloss & (effHistCount <= STEADY_FILL) & (holdMask != 0u))
        {
            tmSpec = hold_fill(curSpecTex, int2(pix), int2(maxCoord), tmSpec, holdMask, expCur.x, tonemapScale);
        }
        if (blendFactor > 0.0f)
        {
            float4 gSpecR;
            float4 gSpecG;
            float4 gSpecB;
            hold_taps(prevSpecTex, gatherUV, holdSpread, hold_places(holdAt, prevPixF.x, maxCoord.x, 0u), hold_places(holdAt, prevPixF.y, maxCoord.y, 12u), gSpecR, gSpecG, gSpecB);
            float4 specW = probe_weights(reprojW, hold_signed_depths(prevDepthTex, gatherUV, holdSpread, hold_places(holdAt, prevPixF.x, maxCoord.x, 0u), hold_places(holdAt, prevPixF.y, maxCoord.y, 12u)));
            // With no compatible probe history leave the current probe intact.
            if (any(specW > 0.0f))
            {
                float3 prevSpec = weighted_gather_rgb(specW, gSpecR, gSpecG, gSpecB) * prevExp;
                // (Not the neighbours' history then, which is as dark as it was.)
                specBeside = select(lightsToNew.x != 1.0f, -1.0f, specBeside);
                prevSpec = select(lightsToNew.x != 1.0f, steady_expand(steady_comp(prevSpec) * lightsToNew.x), prevSpec);
                float3 tmPrevSpec = finite_or(tonemap_fwd(prevSpec, tonemapScale), tmSpec);
                tmPrevSpec = select(specBeside.x >= 0.0f, lerp(tmPrevSpec, specBeside, GLOSS_MIX), tmPrevSpec);
                // The matte light's own length, not cut by the title's factor for the glossy history.
                float specKeep = (select(secondaryReset > 0, blendFactor, holdBlend) * specHistFactor) * viewAlign;
                // Under a wide lobe as long as the matte light, else until the view has turned by HOLD_LAG.
                float glossFrames = clamp(HOLD_LAG / max(viewTurn, 0.0000099999997f), 1.0f, (float)HOLD_MOVING_FRAMES);
                float glossKeep = select(rough4 >= HOLD_ROUGH, blendFactor, min(blendFactor, 1.0f - 1.0f / glossFrames));
                specKeep = select(holdGloss & !besideFast, max(specKeep, glossKeep * viewAlign), specKeep);
                tmSpec = lerp(tmSpec, tmPrevSpec, specKeep);
            }
        }

        float3 specFinal = finite_radiance(tonemap_inv(tmSpec, tonemapScale) * expCur.y);
        // Where the glossy light is held: onto the 11/11/10-bit copy's grid by the remainder. The copy is what comes
        // back as next frame's history, and its own conversion would cut the value off downward every frame.
        specFinal = select(holdGloss, hold_round_copy(specFinal, hold_dice(uint2(pix), curSpec, linearZ)), specFinal);

        if (packSpecFlag != 0u)
        {
            uavTab1_608[pix] = asfloat(pack_rgb9e5(specFinal)).xxxx;
        }
        else
        {
            uavTab1_800[pix] = float4(specFinal, 0.0f);
        }

        uavTab1_768[pix] = float4(specFinal, 0.0f);
    }

    // 7. Secondary specular / translucent GI temporal accumulation.
    float3 transFinal = 0.0f;
    float  transDice = 0.5f;
    if (hasTrans)
    {
        float3 transVal = finite_or(curTransTex.Load(int3(pix, 0)).xyz * expCur.x, 0.0f);
        transDice = hold_dice(uint2(pix), transVal, linearZ);

        [branch]
        if (held & (effHistCount <= STEADY_FILL) & (holdMask != 0u) & (blendFactor > 0.0f))
        {
            transVal = tonemap_inv(hold_fill(curTransTex, int2(pix), int2(maxCoord), tonemap_fwd(transVal, tonemapScale), holdMask,
                                             expCur.x, tonemapScale), tonemapScale);
        }
        if (blendFactor > 0.0f)
        {
            float4 gTR;
            float4 gTG;
            float4 gTB;
            hold_taps(prevTransTex, gatherUV, holdSpread, hold_places(holdAt, prevPixF.x, maxCoord.x, 0u), hold_places(holdAt, prevPixF.y, maxCoord.y, 12u), gTR, gTG, gTB);
            float4 tw = select((gTR + gTG + gTB) > 0.0f, reprojW, 0.0f);
            float twSum = tw.x + tw.y + tw.z + tw.w;
            if (twSum > 0.0f)
            {
                float3 prevTransRaw = weighted_gather_rgb(tw, gTR, gTG, gTB) / twSum;
                prevTransRaw = select(lightsToNew.y != 1.0f, steady_expand(steady_comp(prevTransRaw * prevExp) * lightsToNew.y) / max(prevExp, 9.99999975e-06f),
                                      prevTransRaw);
                if (any(prevTransRaw > 0.0f))
                {
                    float3 tmTrans     = tonemap_fwd(transVal, tonemapScale);
                    float3 tmPrevTrans = finite_or(tonemap_fwd(prevTransRaw * prevExp, tonemapScale), tmTrans);
                    float transKeep = (select(secondaryReset > 0, blendFactor, holdBlend) * specHistFactor) * viewAlign;
                    tmTrans = lerp(tmTrans, tmPrevTrans, select(held & !besideFast, max(transKeep, blendFactor * viewAlign), transKeep));
                    transVal = tonemap_inv(tmTrans, tonemapScale);
                }
            }
        }

        transFinal = finite_radiance_max(transVal * expCur.y, packSpecFlag != 0u ? 65408.0f : 65504.0f);
    }

    if (packSpecFlag != 0u)
    {
        // Where held: by the remainder, as the matte light.
        uint transPacked = select(held, pack_rgb9e5_dice(transFinal, transDice), pack_rgb9e5(transFinal));
        uavTab1_640[pix] = select(hasTrans, asfloat(transPacked).xxxx, 0.0f);
    }
    else
    {
        uavTab1_672[pix] = float4(transFinal, 0.0f);
    }

    // 8. Half-resolution 6-5-5 temporal accumulation (even pixels only).
    if (((pix.x | pix.y) & 1u) == 0u)
    {
        uint2 halfPix = pix >> 1u;
        uint cur16 = asuint(curHalfTex.Load(int3(halfPix, 0)).x);
        float3 c = float3(
            saturate((float)(cur16 & 63u) * 0.0158730168f),
            saturate((float)((cur16 >> 6u) & 31u) * 0.0322580636f),
            saturate((float)((cur16 >> 11u) & 31u) * 0.0322580636f));

        uint2 prevHalfPix = uint2(round(prevPixF * 0.5f));
        // A half texel comes from one even full-size pixel, not the bilinear footprint. It can be
        // on the other side of a silhouette even when the caster has already left the motion rings.
        uint2 writer = prevHalfPix * 2u;
        bool halfKept = (holdBlend > 0.0f) & all(writer <= uint2(maxCoord));
        [branch]
        if (halfKept & !asTitle & (nearbyMotion | holdSpread | any(float2(writer) != prevPixF)))
        {
            float was = abs(prevDepthTex.Load(int3(writer, 0)).x);
            halfKept = (was != 0.0f) & (abs(was - linearZ) < 0.0500000007f * linearZ) &
                       ((asuint(prevMetaTex.Load(int3(writer, 0)).x) >> 6u) == surfaceClass);
        }
        if (halfKept)
        {
            uint prev16 = asuint(prevHalfTex.Load(int3(prevHalfPix, 0)).x);
            float3 p = float3(
                saturate((float)(prev16 & 63u) * 0.0158730168f),
                saturate((float)((prev16 >> 6u) & 31u) * 0.0322580636f),
                saturate((float)((prev16 >> 11u) & 31u) * 0.0322580636f));
            c = lerp(c, p, holdBlend);
        }

        uint p0 = (uint)(63.0f * saturate(c.x));
        uint p1 = (uint)(31.0f * saturate(c.y));
        uint p2 = (uint)(31.0f * saturate(c.z));
        uint packed16 = p0 | (p1 << 6u) | (p2 << 11u);

        uavTab1_832[halfPix] = asfloat(packed16).xxxx;
    }
}
