// 34fb51b8a0312e82, compute: Temporal GI reprojection & accumulation (diffuse, specular, translucent, half-res RGB565).
// Runs every frame in 23/24 windows (0.207 ms avg / 0.318 ms max).
//
// Promoted bindings: ud[1].w carries raw view biases. The .cbvs, .srvs,
// .tsrvs and .tuavs sidecars declare the registers used below.
//
// Optimizations vs translated DXIL (2,110 IR insts, 83 raw loads, 155 selects, 98 branches):
// - Native [WaveSize(32)] [numthreads(8, 8, 1)]: two 8x4 waves per host group (see "Group shape").
// - Four bilateral taps share a depth/class test before either normal gather.
// - Skips 5 history/AO texture gathers + HDR blend when disoccluded (wSum <= 0).
// - Replaces branchy gather/shift/surface-class logic with branchless select+dot4.
// - Eliminates redundant CBV/raw/texture re-loads (cbMain+32 4x->1x, cbMain+256 5x->1x,
//   prevExp 3x->1x, cbTonemap+672 3x->1x, expLut/cbTonemap+144 2x->1x).
// - Unifies early-clear path and lazily skips view-ray alignment math unless specular/translucent blends.
//
// Delay exposure and history reads until their consumers. The current view-relative position
// feeds both reprojection and view alignment, so the camera basis is read just once.
// When blendFactor == 0, diffuse/specular/translucent skip history blending and tonemap round-trips.
//
// NaN/Inf guards (history written here is fed back every frame, so one non-finite texel persists and
// spreads into GI, specular and bloom):
// - tonemap_fwd / tonemap_inv floor their denominators at 1e-4 (tonemap_inv's 1 - s * luma reaches 0 for
//   bright history and returned +Inf).
// - Current inputs with a non-finite channel are taken as 0; a non-finite history sample falls back to
//   the current value before the lerp (lerp(cur, NaN, 0) is NaN).
// - Every radiance store is finite and in [0, 65504] (a non-finite texel is written as 0). Finite in-range
//   results are bit-identical.
//
// Group shape. The console group is 8x4 (one wave). Ada (SM 8.9) keeps at most 24
// resident thread groups per SM, so one-wave groups cap the SM at 24 of its 48 warps whatever the
// register count. Each host group here is 8x8 (two waves, each the same 8x4 footprint a console group
// had), and a pixel is SV_DispatchThreadID.xy as before, so host group (x, y) does the work of console
// groups (x, 2y) and (x, 2y + 1). The tile mask is uniform across that footprint (no group-shared
// memory or implicit derivatives) and every output it writes is its own pixel's (or, for even pixels,
// its half-res pixel's), so each pixel is computed by one thread exactly as before. The host dispatches
// half the console's groups in y (`MERGED`, crates/larp-gpu/src/shader_replace.rs); at 2160 rows, 540
// console groups in y, 270 host groups. With LARP_MERGED_GROUPS=0 it dispatches them all, and those with
// 8y >= 4 * (console groups in y) see only rows past the screen and return at the bounds test below: the
// program has no group base, runs once a frame (LARP_CARD_TIMES: 1.0 dispatch a frame) and its
// full-screen outputs are read whole, so its one dispatch covers the screen.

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

float3 unpack_655(uint word)
{
    // Saturate each endpoint before lerp. Otherwise DXC can factor out the
    // reciprocal and change the final 5-bit truncation by one.
    return saturate(float3((float)(word & 63u) * 0.0158730168f,
                           (float)((word >> 6u) & 31u) * 0.0322580636f,
                           (float)((word >> 11u) & 31u) * 0.0322580636f));
}

uint pack_rgb9e5(float3 c)
{
    // Callers pass finite values already clamped to [0, 65408].
    float maxC = max(1.52587891e-05f, max(c.x, max(c.y, c.z)));
    uint e = (asuint(maxC) + 125845504u) & 2139095040u;
    float bias = asfloat(e);
    uint r = asuint(bias + c.x) & 511u;
    uint g = asuint(bias + c.y);
    uint b = asuint(bias + c.z);
    return ((e << 4u) + 268435456u) | (b << 18u) | (g << 9u) | r;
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

// cos(angle) between N and one previous-frame tap's 8:8 octahedral normal.
float tap_ndot(float gx, float gy, float3 N)
{
    float ex = mad(gx, 2.0f, -1.0f);
    float ey = mad(gy, 2.0f, -1.0f);
    float nz = 1.0f - abs(ex) - abs(ey);
    float t  = saturate(-nz);
    float ox = ex + select(ex >= 0.0f, -t, t);
    float oy = ey + select(ey >= 0.0f, -t, t);
    // Keep the scalar products in this order. A dot3 rewrite can change
    // which side of the 0.75 rejection threshold a tap lands on.
    float invL = rsqrt(ox * ox + oy * oy + nz * nz);
    return (ox * N.x + oy * N.y + nz * N.z) * invL;
}

float3 weighted_gather_rgb_mask(float4 w, bool4 pos, float4 gR, float4 gG, float4 gB)
{
    return float3(
        dot(select(pos, gR, 0.0f), w),
        dot(select(pos, gG, 0.0f), w),
        dot(select(pos, gB, 0.0f), w));
}

float3 weighted_gather_rgb(float4 w, float4 gR, float4 gG, float4 gB)
{
    return weighted_gather_rgb_mask(w, w > 0.0f, gR, gG, gB);
}

// Issue all three channel gathers together so the texture unit can overlap them
// instead of stalling on a scoreboard wait between each channel reduction.
float3 gather_history(Texture2D<float4> tex, float2 uv, float4 w)
{
    float4 gR = tex.GatherRed(s1, uv);
    float4 gG = tex.GatherGreen(s1, uv);
    float4 gB = tex.GatherBlue(s1, uv);
    return weighted_gather_rgb(w, gR, gG, gB);
}

float half_ao4(float2 uv, float2 halfSize, float linearZ)
{
    // Issue both gathers on the same RG texels together so they overlap in flight.
    float4 gHalfZ = halfDepthAoTex.GatherGreen(s1, uv);
    float4 gHalfAo = halfDepthAoTex.GatherRed(s1, uv);
    float thresh = 0.0500000007f * max(0.00100000005f, linearZ);
    float2 f = frac(mad(halfSize, uv, -0.5f));
    bool4 pass = abs(gHalfZ - linearZ) < thresh;
    float2 omf = 1.0f - f;
    float4 hw = select(pass, float4(f.y * omf.x, f.x * f.y, f.x * omf.y, omf.x * omf.y), 0.0f);

    // All weights are nonnegative. Reuse the denominator for the empty test.
    float sum = hw.x + hw.y + hw.z + hw.w;
    float ao = saturate(dot(gHalfAo, hw) / sum);
    float ao2 = ao * ao;
    return select(sum > 0.0f, ao2 * ao2, 1.0f);
}

[WaveSize(32)]
[numthreads(8, 8, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    const uint2 pix = dtid.xy;
    const float2 pixF = float2(pix);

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

    const uint biases = ud[1].w;
    const uint camBias = srv_bias(biases, 0u);

    // 2. Depth == 0 or optional 16x16 tile skip mask -> unified early clear. The mask texel (one per
    //    16x16 tile, so one line per wave) is fetched with depth rather than after it.
    float depth = depthTex.Load(int3(pix, 0)).x;

    uint tileSkip = 0u;
    uint2 tileEnable = cbTile_d[157].zw; // +2512 .zw
    [branch]
    if ((tileEnable.x != 0u) & (tileEnable.y != 0u))
    {
        tileSkip = WaveReadLaneFirst(asuint(tileMaskTex.Load(int3(pix >> 4u, 0)).x));
    }

    [branch]
    if ((depth == 0.0f) | (tileSkip != 0u))
    {
        float clearDepth = asfloat(camBuf.Load(camBias + 56u));
        if (packFlag != 0u)
        {
            RWTexture2D<float4> outDiffP = uavTab1_736;
            RWTexture2D<float4> outSpecP = uavTab1_640;
            outDiffP[pix] = 0.0f;
            outSpecP[pix] = 0.0f;
        }
        else
        {
            RWTexture2D<float4> outDiffU = uavTab1_704;
            RWTexture2D<float4> outSpecU = uavTab1_672;
            outDiffU[pix] = 0.0f;
            outSpecU[pix] = 0.0f;
        }

        RWTexture2D<float4> outLinearDepth = uavTab1_512;
        RWTexture2D<float4> outNormalOct   = uavTab1_576;
        outLinearDepth[pix] = clearDepth.xxxx;
        outNormalOct[pix]   = 0.0f;
        return;
    }

    // 3. Current G-buffer, camera basis and motion vector.
    const float2 uv = saturate((pixF + 0.5f) * screenParams.zw);

    float3 normRGB   = gbufNormTex.Load(int3(pix, 0)).xyz;
    uint   roughBits = asuint(gbufRoughTex.Load(int3(pix, 0)).x);
    uint   matFlags  = asuint(gbufMatTex.Load(int3(pix, 0)).y);

    uint giFlags = asuint(giFlagsTex.Load(int3(pix, 0)).y);
    float2 mv = mvTex.SampleLevel(s0, uv, 0.0f).xy;
    float2 mvScale = asfloat(camBuf.Load2(camBias + 76u));
    // Launch cam8 alongside G-buffer/MV loads (wave-uniform; needed for linearZ below).
    float4 cam8 = asfloat(camBuf.Load4(camBias + 8u));

    // Pack 24-bit 12+12 octahedral normal and write uavTab1_576 via exact 12-bit seam flip;
    // defer decode_oct(n24) until the normal-rejection branch actually needs N.
    uint3 n8 = uint3(255.0f * normRGB);
    uint n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
    {
        uint u12 = n24 & 4095u;
        uint v12 = (n24 >> 12u) & 4095u;
        uint eu = select(((v12 - 1u) >= 4094u) & (u12 < 2048u), 4095u - u12, u12);
        uint ev = select(((u12 - 1u) >= 4094u) & (v12 < 2048u), 4095u - v12, v12);
        uavTab1_576[pix] = float4(float2(eu, ev) * (1.0f / 4095.0f), 0.0f, 0.0f);
    }

    // Two bits per material (low three flag bits), low index first.
    // Bit 6 clear: 0,1,2,3,0,1,0,0. Bit 6 set: 3,1,2,3,3,1,3,3.
    // Shift both tables by six so the class already occupies metadata bits 6..7.
    uint classTable = select((matFlags & 64u) != 0u, 0xf7e7u << 6u, 0x04e4u << 6u);
    uint classBits = (classTable >> ((matFlags & 7u) * 2u)) & 0xc0u;

    // Carry the roughness byte, exclusion mask, GI flags and class in one word.
    // Bit 4 selects the 16-bit table, bits 0..2 select the material.
    // Only bit 0 of this byte is tested. Material 5 is always excluded,
    // material 3 only with bit 4 clear.
    uint exclusions = 0x00200028u >> (matFlags & 0x17u);
    uint material = pack_u8(uint4(roughBits, exclusions, giFlags, classBits));

    // Linear depth is also an output. The rest of the camera basis is
    // needed only when a previous-frame tap matches.
    float linearZ = cam8.x / ((cam8.y + 1.0f) - depth);

    float2 prevUV = mad(mvScale, mv, uv);
    // 4. Temporal reprojection and diffuse GI accumulation.
    bool   didHistBlend = false;
    float2 expCur = 0.0f;
    float3 diffOut = 0.0f;
    float  blendFactor = 0.0f;
    int    effHistCount = 1;
    float  specBlend = 0.0f;
    float  prevExp = 0.0f;
    float2 prevPixF = mad(screenParams.xy, prevUV, -0.5f);
    float4 outReprojW = 0.0f;
    float2 outGUV = 0.0f;

    bool reprojInBounds = (enableReproj != 0u) &
        (prevUV.x > 0.0f) & (prevUV.x < 1.0f) &
        (prevUV.y > 0.0f) & (prevUV.y < 1.0f);

    float normalRejParam = asfloat(cbMain_d[8].w);
    float maxDot = -1.0f;
    uint history = 0xc0c0c0c0u; // four invalid taps
    float4 gPrevDepth = 0.0f;
    float2 gUV = 0.0f;
    [branch]
    if (reprojInBounds)
    {
        gUV = (floor(prevPixF) + 1.0f) * screenParams.zw;
        float4 prevDepth = prevDepthTex.GatherRed(s0, gUV);
        uint4 gPrevMeta = asuint(prevMetaTex.GatherRed(s0, gUV));
        gPrevDepth = abs(prevDepth);

        // Vectorized 4-tap bilateral reprojection weights (Gather order: .w=(0,0), .z=(1,0), .x=(0,1), .y=(1,1)).
        // A negative tap wraps above any nonnegative signed limit. Add the
        // neighbor offset in uint so a base of -1 still admits tap zero.
        uint2 basePos = asuint(int2(prevPixF));
        uint2 limit = uint2(maxCoord); // Nonnegative after the screen-bounds test.
        bool2 lo = basePos < limit;
        bool2 hi = (basePos + 1u) < limit;
        bool4 tapValid = and(bool4(lo.x & hi.y, hi.x & hi.y, hi.x & lo.y, lo.x & lo.y), (gPrevDepth != 0.0f));

        // Matching taps retain their six payload bits. A class mismatch
        // sets bit 6. Invalid taps also set bit 7, since only those must
        // be excluded from normal confidence. Clamp before packing so
        // arbitrary high metadata bits cannot alias a matching class.
        uint4 classified = min(gPrevMeta ^ (material >> 24u), 64u);
        history = pack_u8(select(tapValid, classified, 192u));

        // Test the packed rejection bits both before and after normal rejection.
        // An empty set at either point implies wSum == 0, so there is no need
        // to reconstruct the camera ray or project it into the previous frame.
        [branch]
        if (((history & 0x40404040u) != 0x40404040u) & (normalRejParam > 0.0f))
        {
            float4 gPrevNormX = prevNormTex.GatherRed(s0, gUV);
            float4 gPrevNormY = prevNormTex.GatherGreen(s0, gUV);

            // Decode N while both normal gathers are in flight.
            float3 N = decode_oct(mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f));

            // One tap at a time (the same per-tap expressions the float4 form had), so a tap's decoded
            // normal dies before the next is decoded.
            float4 ndot = float4(
                tap_ndot(gPrevNormX.x, gPrevNormY.x, N),
                tap_ndot(gPrevNormX.y, gPrevNormY.y, N),
                tap_ndot(gPrevNormX.z, gPrevNormY.z, N),
                tap_ndot(gPrevNormX.w, gPrevNormY.w, N));
            // Include valid class mismatches here, just as in the original.
            bool4 valid = (history & uint4(0x80u, 0x8000u, 0x800000u, 0x80000000u)) == 0u;
            // The shared ramp is monotone and maps -1 to zero.
            float4 validDot = select(valid, ndot, -1.0f);
            maxDot = max(max(validDot.x, validDot.y), max(validDot.z, validDot.w));
            // Normal rejection sets the same exclusion bit as a class mismatch.
            history |= pack_u8(select(ndot < 0.75f, 64u, 0u));
        }
    }

    [branch]
    if ((history & 0x40404040u) != 0x40404040u)
    {
        // Keep the rest of the camera basis out of the normal decode.
        float4 cam24 = asfloat(camBuf.Load4(camBias + 24u));
        float3 cam40 = asfloat(camBuf.Load3(camBias + 40u));
        // Compute NDC directly from pixF and uniform screenParams.zw so uv is not kept live across peak blocks.
        float2 spZW = screenParams.zw;
        float2 ndc = float2(
            mad(pixF.x, spZW.x + spZW.x, spZW.x - 1.0f),
            mad(pixF.y, -(spZW.y + spZW.y), 1.0f - spZW.y));
        float3 rayDir = float3(
            mad(cam8.z,  ndc.x, mad(cam8.w,  ndc.y, cam24.x)),
            mad(cam24.y, ndc.x, mad(cam24.z, ndc.y, cam24.w)),
            mad(cam40.x, ndc.x, mad(cam40.y, ndc.y, cam40.z)));
        float3 pos = rayDir * linearZ;

        // Reproject current position through previous view-projection to gauge parallax speed.
        float4 r0 = asfloat(cbPrevVP_d[26]);
        float4 r1 = asfloat(cbPrevVP_d[27]);
        float4 r2 = asfloat(cbPrevVP_d[28]);
        float4 r3 = asfloat(cbPrevVP_d[29]);

        float3 clipXYW = mad(pos.x, r0.xyw, r3.xyw);
        clipXYW = mad(pos.y, r1.xyw, clipXYW);
        clipXYW = mad(pos.z, r2.xyw, clipXYW);
        float halfInvW = 0.5f / clipXYW.z;
        // Derive prevUV - 0.5 directly from prevPixF so prevUV dies after the bounds check.
        float du = mad(-halfInvW, clipXYW.x, mad(prevPixF.x, spZW.x, 0.5f * spZW.x - 0.5f));
        float dv = mad( halfInvW, clipXYW.y, mad(prevPixF.y, spZW.y, 0.5f * spZW.y - 0.5f));
        float uvDiff = sqrt(mad(du, du, dv * dv));
        // Only classes 1 and 2 use the motion-dependent confidence.
        float normalMotionScale = normalRejParam * saturate(250.0f * uvDiff);
        float confidence = saturate(100.0f * ((0.00999999978f - normalMotionScale) + maxDot));
        bool isMat1Or2 = (material - 0x40000000u) < 0x80000000u;
        float accNormalConf = select(normalRejParam > 0.0f, select(isMat1Or2, confidence, 1.0f), 0.0f);

        float negMaxPrevDepth = -max(max(gPrevDepth.w, gPrevDepth.z), max(gPrevDepth.x, gPrevDepth.y));
        float motionFactor = saturate(999.999939f * uvDiff);
        float2 cbMain256 = asfloat(cbMain_d[16].zw); // +256 .zw
        float  depthRejSlow = asfloat(cbMain_d[7].w); // +112 .w
        float  depthRejScale = select(motionFactor > 0.5f, cbMain256.x, depthRejSlow);
        float  depthBias = cbMain256.y;

        float invSafeZ = 1.0f / max(9.99999975e-06f, linearZ);
        float4 dz = gPrevDepth - linearZ;
        float4 minDz = min(abs(dz), abs(dz + depthBias));

        float4 dzScaled = saturate(minDz * (invSafeZ * depthRejScale));
        // Invalid taps already have bit 6 set. Keep history packed across depth filtering.
        bool4 accepted = (history & uint4(0x40u, 0x4000u, 0x400000u, 0x40000000u)) == 0u;
        float4 weight = select(accepted, 1.0f - dzScaled, 0.0f);

        float2 f = frac(prevPixF);
        float2 omf = 1.0f - f;
        // Preserve the original DXIL multiply order before summing weights.
        float4 reprojW = (weight * float4(f.y, f.x, f.x, omf.x)) * float4(omf.x, f.y, omf.y, omf.y);

        // Only the scalar penalty crosses the wSum branch.
        float depthPenSum = dot(reprojW, saturate(minDz * (64.0f * invSafeZ)));

        float wSum = reprojW.x + reprojW.y + reprojW.z + reprojW.w;
        [branch]
        if (wSum > 0.0f)
        {
            float invWSum = 1.0f / wSum;
            reprojW *= invWSum;

            // Rejected taps have zero weight regardless of their payload.
            uint4 histBytes = uint4(history, history >> 8u, history >> 16u, history >> 24u);
            float4 tapHist = (float4)(histBytes & 15u);
            float histSum = dot(reprojW, tapHist);
            int histCount = (int)mad(histSum, 1.0f, 0.5f) + 1;

            // sum(reprojW) == 1, so dot(w, mad(p, -0.5*m, 1)) == mad(-0.5*m, dot(w, p), 1).
            float reprojConf = mad(-0.5f * motionFactor, depthPenSum * invWSum, 1.0f) * accNormalConf;

            float useRoughDisocc = asfloat(cbMain_d[13].w); // +208 .w
            float conf = reprojConf;
            // Bits 7 and 8 disable roughness rejection. A one-frame cap or
            // zero confidence already forces the effective count to one.
            if ((useRoughDisocc > 0.0f) & ((material & 0x180u) == 0u) &
                (histCount > 1) & (reprojConf > 0.0f))
            {
                // Extract the 2-bit roughness code from bits 4..5 of each packed metadata byte.
                float4 tapRough2 = (float4)(uint4(history >> 4u, history >> 12u, history >> 20u, history >> 28u) & 3u) * 0.333333343f;
                float rough3 = (float)(material & 0x70u) * (0.142857149f / 16.0f);
                float prevRough2 = dot(reprojW, tapRough2);
                float2 cbMain176 = asfloat(cbMain_d[11].zw); // +176 .zw
                float invDenom = 1.0f / (cbMain176.x - cbMain176.y);
                invDenom = select(isinf(invDenom), abs(invDenom), invDenom);
                float roughRamp = saturate((abs(rough3 - prevRough2) - cbMain176.y) * invDenom);
                // Finish consuming tap metadata before either half-resolution
                // gather. A zero ramp makes both gathers unnecessary.
                conf = 0.0f;
                [branch]
                if (roughRamp > 0.0f)
                {
                    float3 cbMain512 = asfloat(cbMain_d[32].xyz);
                    float roughMod = mad(cbMain512.z, rough3 - 1.0f, 1.0f);
                    float roughScale = (reprojConf * roughRamp) * roughMod;
                    float2 aoUv = float2(pix * 2u + 1u) * (0.5f * screenParams.zw);
                    float ao4 = half_ao4(aoUv, cbMain512.xy, linearZ);
                    conf = roughScale * ao4;
                }
            }

            float2 cbMain400 = asfloat(cbMain_d[25].xy);
            float rough4 = (float)(material & 15u) * 0.0666666701f;
            float roughMod4 = select(isMat1Or2 & (cbMain400.x > 0.0f), mad(cbMain400.y, 1.0f - rough4, rough4), rough4);

            float specHistScale = asfloat(cbMain_d[30].z); // +480 .z
            float specHistFactor = specHistScale * roughMod4;

            // rough4 is not a roughness here: the final gather (2dc364df5d3278b8) stores the pixel's probe there, 15 for
            // steady light down to 0 where the probe says its light just changed, and the history is cut to a frame. Far
            // away one step of the probes' jitter lands on another tree or stretch of water: the same false alarm every
            // 32 frames, and a patch of light that drops and builds up again. So where a pixel covers more than a leaf,
            // the matte light keeps its history through the alarm; the tests on depth, normal and class stay.
            float pixelMetres = linearZ * (2.0f * spZW.x) * length(float3(cam8.z, cam24.y, cam40.x));
            float farAway = select(isMat1Or2, 0.0f, saturate((pixelMetres - 0.05f) * 12.5f));
            float histKeep = (16.0f * conf) * lerp(specHistFactor, specHistScale, farAway);
            effHistCount = min((int)max(1.0f, histKeep), histCount);
            int2 maxHist = asint(cbMain_d[8].yz);
            int clampedHist = min(select(isMat1Or2, maxHist.y, maxHist.x), effHistCount);

            // A one-frame history gives exactly zero weight. Both compressed
            // endpoints are finite after finite_or, so no history fetch is needed.
            [branch]
            if (clampedHist != 1)
            {
                blendFactor = 1.0f - (1.0f / (float)clampedHist);
                prevExp = asfloat(prevExpBuf.Load(srv_bias(biases, 2u)));

                // Finish both view rays and fold specBlend before the diffuse gathers.
                if ((material & 0xc0000u) != 0u)
                {
                    float3 pr0 = asfloat(cbMain_d[21].xyz);
                    float3 pr1 = asfloat(cbMain_d[22].xyz);
                    float3 pr2 = asfloat(cbMain_d[23].xyz);
                    float2 spZWV = screenParams.zw;
                    float2 prevNdc = float2(
                        mad(prevPixF.x, spZWV.x + spZWV.x, spZWV.x - 1.0f),
                        mad(prevPixF.y, -(spZWV.y + spZWV.y), 1.0f - spZWV.y));
                    float3 prevRay = float3(
                        mad(pr0.x, prevNdc.x, mad(pr0.y, prevNdc.y, pr0.z)),
                        mad(pr1.x, prevNdc.x, mad(pr1.y, prevNdc.y, pr1.z)),
                        mad(pr2.x, prevNdc.x, mad(pr2.y, prevNdc.y, pr2.z)));
                    // A zero vector (no valid previous depth) gives a zero direction, hence viewAlign 0, instead
                    // of NaN.
                    float3 prevV   = prevRay * negMaxPrevDepth;
                    float  prevL2  = dot(prevV, prevV);
                    float3 prevDir = select(prevL2 > 1e-12f, prevV * rsqrt(max(prevL2, 1e-12f)), 0.0f);
                    float3 curDir  = normalize(pos);
                    float  viewAlign = saturate((-dot(curDir, prevDir) - 0.995000005f) * 200.000198f);
                    specBlend = (blendFactor * specHistFactor) * viewAlign;
                }

                // Launch exposure and current diffuse with the three history gathers.
                expCur = asfloat(expBuf.Load2(srv_bias(biases, 1u)));
                float4 gDR = prevDiffTex.GatherRed(s1, gUV);
                float4 gDG = prevDiffTex.GatherGreen(s1, gUV);
                float4 gDB = prevDiffTex.GatherBlue(s1, gUV);
                float3 curDiffRaw = curDiffTex.Load(int3(pix, 0)).xyz;
                float3 prevDiff = weighted_gather_rgb(reprojW, gDR, gDG, gDB) * prevExp;
                float3 prevComp = select(prevDiff > 1.0f, sqrt(prevDiff), prevDiff);
                float3 curDiff = finite_or(curDiffRaw * expCur.x, 0.0f);
                float3 curComp = select(curDiff > 1.0f, sqrt(curDiff), curDiff);
                float3 blended = lerp(curComp, finite_or(prevComp, curComp), blendFactor);
                diffOut = select(blended > 1.0f, blended * blended, blended);
                outReprojW = reprojW;
                outGUV = gUV;
                didHistBlend = true;
            }
        }
    }

    // 5. Unblended diffuse path (overlaps removed on the blended path above).
    if (!didHistBlend)
    {
        expCur = asfloat(expBuf.Load2(srv_bias(biases, 1u)));
        diffOut = finite_or(curDiffTex.Load(int3(pix, 0)).xyz * expCur.x, 0.0f);
    }

    // 6. Store diffuse GI, signed linear depth and packed history metadata.
    float3 diffScaled = diffOut * expCur.y;
    bool hasSpec = (material & 0x40000u) != 0u;
    bool hasTrans = (material & 0x80000u) != 0u;
    if (packFlag != 0u)
    {
        RWTexture2D<float4> outDiffP = uavTab1_736;
        outDiffP[pix] = asfloat(pack_rgb9e5(finite_radiance_max(diffScaled, 65408.0f))).xxxx;
    }
    else
    {
        RWTexture2D<float4> outDiffU = uavTab1_704;
        outDiffU[pix] = float4(finite_radiance(diffScaled), 0.0f);
    }

    uavTab1_512[pix] = select(hasSpec, -linearZ, linearZ).xxxx;

    // For 3-bit r, floor(7*r/16) gives the same 0,0,0,1,1,2,2,3
    // as truncating r * 0.428571463. Keep the result in bits 4..5.
    uint surfaceClassBits = material >> 24u;
    uint rough2Packed = (((material >> 4u) & 7u) * 7u) & 0x30u;
    uint metaWord = surfaceClassBits | rough2Packed | (uint)min(15, effHistCount);
    uavTab1_544[pix] = asfloat(metaWord).xxxx;

    // Overlap the optional exposure lookup with half-resolution accumulation.
    // specBlend is assigned only for pixels with a specular or translucent lobe.
    float expLut = 0.0f;
    float tonemapGain = 0.0f;
    if (specBlend != 0.0f)
    {
        expLut = expLutTex.Load(int3(0, 0, 0)).x;
        tonemapGain = asfloat(cbTonemap_d[9].x);
    }

    // 7. Half-resolution 6-5-5 temporal accumulation (even pixels only).
    if (((pix.x | pix.y) & 1u) == 0u)
    {
        uint2 halfPix = pix >> 1u;
        uint cur16 = asuint(curHalfTex.Load(int3(halfPix, 0)).x);
        float3 c;

        // A nonzero blend requires the strict previous-UV bounds test above.
        // Issue prevHalfTex alongside curHalfTex before unpacking cur16.
        [branch]
        if (blendFactor != 0.0f)
        {
            uint2 prevHalfPix = uint2(round(prevPixF * 0.5f));
            uint prev16 = asuint(prevHalfTex.Load(int3(prevHalfPix, 0)).x);
            c = lerp(unpack_655(cur16), unpack_655(prev16), blendFactor);
        }
        else
        {
            c = unpack_655(cur16);
        }

        uint p0 = (uint)(63.0f * saturate(c.x));
        uint p1 = (uint)(31.0f * saturate(c.y));
        uint p2 = (uint)(31.0f * saturate(c.z));
        uint packed16 = p0 | (p1 << 6u) | (p2 << 11u);

        RWTexture2D<float4> outHalfTex = uavTab1_832;
        outHalfTex[halfPix] = asfloat(packed16).xxxx;
    }

    uint packSpecFlag = cbTonemap_d[42].x;
    float tonemapScale = tonemapGain * expLut;

    // 8. Specular GI temporal accumulation.
    if (hasSpec)
    {
        float3 curSpecRaw = curSpecTex.Load(int3(pix, 0)).xyz;
        float3 specVal;

        if (specBlend != 0.0f)
        {
            // Issue history gathers alongside curSpecTex before consuming either.
            float4 gSR = prevSpecTex.GatherRed(s1, outGUV);
            float4 gSG = prevSpecTex.GatherGreen(s1, outGUV);
            float4 gSB = prevSpecTex.GatherBlue(s1, outGUV);
            float3 prevSpec = weighted_gather_rgb(outReprojW, gSR, gSG, gSB) * prevExp;
            float3 curSpec = finite_or(curSpecRaw * expCur.x, 0.0f);
            float3 tmSpec  = tonemap_fwd(curSpec, tonemapScale);
            float3 tmPrevSpec = finite_or(tonemap_fwd(prevSpec, tonemapScale), tmSpec);
            tmSpec = lerp(tmSpec, tmPrevSpec, specBlend);
            specVal = tonemap_inv(tmSpec, tonemapScale);
        }
        else
        {
            specVal = finite_or(curSpecRaw * expCur.x, 0.0f);
        }

        float3 specFinal = finite_radiance(specVal * expCur.y);

        if (packSpecFlag != 0u)
        {
            RWTexture2D<float4> outSpec2P = uavTab1_608;
            outSpec2P[pix] = asfloat(pack_rgb9e5(min(specFinal, 65408.0f))).xxxx;
        }
        else
        {
            RWTexture2D<float4> outSpec2U = uavTab1_800;
            outSpec2U[pix] = float4(specFinal, 0.0f);
        }

        RWTexture2D<float4> outSpecAlways = uavTab1_768;
        outSpecAlways[pix] = float4(specFinal, 0.0f);
    }

    // 9. Secondary specular / translucent GI temporal accumulation.
    float3 transFinal = 0.0f;
    if (hasTrans)
    {
        float3 transRaw = curTransTex.Load(int3(pix, 0)).xyz;
        float3 transVal;

        if (specBlend != 0.0f)
        {
            // Issue history gathers alongside curTransTex before consuming either.
            float4 gTR = prevTransTex.GatherRed(s1, outGUV);
            float4 gTG = prevTransTex.GatherGreen(s1, outGUV);
            float4 gTB = prevTransTex.GatherBlue(s1, outGUV);
            transVal = finite_or(transRaw * expCur.x, 0.0f);
            bool4 tPos = (outReprojW > 0.0f) & ((gTR + gTG + gTB) > 0.0f);
            float4 tw = select(tPos, outReprojW, 0.0f);
            float twSum = tw.x + tw.y + tw.z + tw.w;
            if (twSum > 0.0f)
            {
                float3 prevTransWeighted = weighted_gather_rgb_mask(tw, tPos, gTR, gTG, gTB);
                if (any(prevTransWeighted > 0.0f))
                {
                    float prevTransScale = prevExp / twSum;
                    float3 tmTrans     = tonemap_fwd(transVal, tonemapScale);
                    float3 tmPrevTrans = finite_or(tonemap_fwd(prevTransWeighted * prevTransScale, tonemapScale), tmTrans);
                    tmTrans = lerp(tmTrans, tmPrevTrans, specBlend);
                    transVal = tonemap_inv(tmTrans, tonemapScale);
                }
            }
        }
        else
        {
            transVal = finite_or(transRaw * expCur.x, 0.0f);
        }

        transFinal = finite_radiance_max(transVal * expCur.y, (packSpecFlag != 0u) ? 65408.0f : 65504.0f);
    }

    if (packSpecFlag != 0u)
    {
        uint outWord = 0u;
        if (hasTrans)
            outWord = pack_rgb9e5(transFinal);
        RWTexture2D<float4> outSpecP = uavTab1_640;
        outSpecP[pix] = asfloat(outWord).xxxx;
    }
    else
    {
        RWTexture2D<float4> outSpecU = uavTab1_672;
        outSpecU[pix] = float4(transFinal, 0.0f);
    }
}
