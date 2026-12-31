// BINDS: 75a5d4d05edec7b7
// FinalGather, translucent list. Each 16x16 tile has four checkerboard
// or eight full-resolution 8x4 groups. Pairs always share a tile word.
// Only the byte-centred blue noise transform uses half precision.
// Compile with -enable-16bit-types.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -enable-16bit-types -Fo 940c2635dc1312f4.compute.dxil shaders/native/940c2635dc1312f4.compute.hlsl

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];
};

cbuffer CbMain : register(b128, space1)
{
    uint4 cbMain_d[32];
};

cbuffer CbTile : register(b129, space1)
{
    uint4 cbTile_d[181];
};

cbuffer CbCam : register(b130, space1)
{
    uint4 cbCam_d[13];
};

ByteAddressBuffer camBuf : register(t128, space1);
ByteAddressBuffer giBuf  : register(t129, space1);
ByteAddressBuffer envBuf : register(t130, space1);
ByteAddressBuffer expBuf : register(t131, space1);

ByteAddressBuffer probeBuf         : register(t0,  space2);
ByteAddressBuffer shBuf            : register(t1,  space2);
ByteAddressBuffer sssBuf           : register(t2,  space2);
Buffer<float4>    tileListBuf      : register(t3,  space2);
Texture2D<float4> depthTex         : register(t4,  space2);
Texture2D<float4> tileMaskTex      : register(t5,  space2);
Texture2D<float4> altDepthTex      : register(t6,  space2);
Texture2D<float4> gbufMatTex       : register(t7,  space2);
Texture2D<float4> gbufCTex         : register(t8,  space2);
Texture2D<float4> gbufDTex         : register(t9,  space2);
Texture2D<float4> gbufExtraTex     : register(t10, space2);
Texture2D<float4> gbufETex         : register(t11, space2);
Texture2D<float4> gbufNormRoughTex : register(t12, space2);
Texture2D<float4> hfTexA           : register(t13, space2);
Texture2D<float4> hfTexB           : register(t14, space2);
Buffer<float4>    noiseBuf         : register(t15, space2);
Texture2D<float4> bentNormTex      : register(t16, space2);
Buffer<float4>    transProbeBuf    : register(t17, space2);
Texture2D<float4> skyMapTex        : register(t18, space2);
Buffer<float4>    probeAgeBuf      : register(t19, space2);
Texture2D<float4> giFlagsTex       : register(t20, space2);
Texture2D<float4> probeAtlasTex    : register(t21, space2);
Texture2D<float4> gbufSpecNormTex  : register(t22, space2);
Buffer<float4>    probeColorBuf    : register(t23, space2);

// Output textures: descriptor-table UAVs (`.tuavs`, space2), one per tab1 entry the
// program stores to (uavTab1_<byte offset of the entry>). The host binds the view the
// title's table names there, or a null UAV of the dimension when it holds none.
RWTexture2D<float4> uavTab1_352 : register(u0, space2);
RWTexture2D<float4> uavTab1_384 : register(u1, space2);
RWTexture2D<float4> uavTab1_416 : register(u2, space2);
RWTexture2D<float4> uavTab1_448 : register(u3, space2);
RWTexture2D<float4> uavTab1_480 : register(u4, space2);
RWTexture2D<float4> uavTab1_512 : register(u5, space2);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

static const uint RAW_MAX_OFFSET = 2147483584u;
static const uint BUF_MAX_INDEX  = 134217727u;

static const float INV_PI      = 0.318309873f;
static const float THREE_BY_PI = 0.954929531f;

uint srv_bias(uint idx, uint packed)
{
    return ((packed >> (idx << 1u)) & 3u) << 2u;
}

uint tsrv_bias(uint idx, uint packed)
{
    return ((packed >> (30u - (idx << 1u))) & 3u) << 2u;
}

uint raw_off(uint base_off, uint off)
{
    // Bias is 0..12. Clamp the wrapped record offset before adding it,
    // so even an overflowing biased address lands on RAW_MAX_OFFSET.
    return min(off, RAW_MAX_OFFSET - base_off) + base_off;
}

float3 decode_oct24(float3 rgb)
{
    uint3 n8 = uint3(255.0f * rgb);
    uint n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
    float2 e = mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f);
    float nz = 1.0f - abs(e.x) - abs(e.y);
    float t  = saturate(-nz);
    float2 xy = e + select(e >= 0.0f, -t, t);
    return normalize(float3(xy, nz));
}

float3 decode_norm8x3(uint w)
{
    float3 n = mad(0.00784313772f, float3(w & 255u, (w >> 8u) & 255u, (w >> 16u) & 255u), -1.0f);
    return normalize(n);
}

float3 reconstruct_ray(float2 ndc, float2 cam16, float4 cam24, float3 cam40)
{
    return float3(
        mad(cam16.x, ndc.x, mad(cam16.y, ndc.y, cam24.x)),
        mad(cam24.y, ndc.x, mad(cam24.z, ndc.y, cam24.w)),
        mad(cam40.x, ndc.x, mad(cam40.y, ndc.y, cam40.z)));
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

float3 unpack_rgb9e5(uint w)
{
    // Exact normal powers of two, exponents -24 through 7.
    float scale = asfloat(((w >> 27u) + 103u) << 23u);
    return float3(w & 511u, (w >> 9u) & 511u, (w >> 18u) & 511u) * scale;
}

float hash24_to_unit(uint seed)
{
    uint h = seed & 16777215u;
    h = h * 12616645u + 1013904223u;
    h ^= (h >> 12u);
    h = (h & 16777215u) * 12616645u + 1289706101u;
    h ^= (h >> 12u);
    h = (h & 16777215u) * 12616645u + 1640531513u;
    h = (h & 16777215u) ^ (h >> 12u);
    return (float)h * 5.96046448e-08f;
}

struct SHBasis
{
    float b0, b1, b2, b3, b4, b5, b6, b7, b8;
};

// One probe's packed L2 SH record (27 halves in 56 bytes), each coefficient decoded right where it is
// accumulated (same FMA order as before: r0 * b0, then r1..r8 by mad).
float3 eval_probe_sh(uint shBase, int probeIdx, SHBasis b)
{
    uint elemOff = asuint(probeIdx) * 56u;
    uint4 u0 = shBuf.Load4(raw_off(shBase, elemOff));
    uint4 u1 = shBuf.Load4(raw_off(shBase, elemOff + 16u));

    float3 acc = float3(f16tof32(u0.x), f16tof32(u0.x >> 16u), f16tof32(u0.y)) * b.b0;
    acc.x = mad(f16tof32(u0.y >> 16u), b.b1, acc.x);
    acc.y = mad(f16tof32(u0.w >> 16u), b.b1, acc.y);
    acc.z = mad(f16tof32(u1.y >> 16u), b.b1, acc.z);
    acc = mad(float3(f16tof32(u0.z),        f16tof32(u0.z >> 16u), f16tof32(u0.w)),        b.b2, acc);
    acc = mad(float3(f16tof32(u1.x),        f16tof32(u1.x >> 16u), f16tof32(u1.y)),        b.b3, acc);
    acc = mad(float3(f16tof32(u1.z),        f16tof32(u1.z >> 16u), f16tof32(u1.w)),        b.b4, acc);
    uint4 u2 = shBuf.Load4(raw_off(shBase, elemOff + 32u));
    acc = mad(float3(f16tof32(u2.x),        f16tof32(u2.x >> 16u), f16tof32(u2.y)),        b.b5, acc);
    acc = mad(float3(f16tof32(u2.z),        f16tof32(u2.z >> 16u), f16tof32(u2.w)),        b.b6, acc);
    acc = mad(float3(f16tof32(u1.w >> 16u), f16tof32(u2.y >> 16u), f16tof32(u2.w >> 16u)), b.b7, acc);
    uint2 u3 = shBuf.Load2(raw_off(shBase, elemOff + 48u));
    acc = mad(float3(f16tof32(u3.x),        f16tof32(u3.x >> 16u), f16tof32(u3.y)),        b.b8, acc);
    return max(0.0f, acc);
}

// x^e for x in [0, 1]: exp2(e * log2(x)) as before when x > 0; at x == 0 the limit (1 when e == 0,
// else 0) instead of exp2(-Inf * 0) = NaN.
float pow01(float x, float e)
{
    return (x > 0.0f) ? exp2(e * log2(x)) : ((e == 0.0f) ? 1.0f : 0.0f);
}

// normalize(v) (same v * rsqrt(dot(v, v)) lowering) when v is not (near) zero, else the fallback.
float3 safe_normalize(float3 v, float3 fallback)
{
    float len2 = dot(v, v);
    return (len2 > 1e-12f) ? v * rsqrt(len2) : fallback;
}

// Radiance for an HDR target: a texel with any non-finite channel is written as 0, finite values are
// clamped to [0, 65504] (bit-identical for in-range values).
float3 finite_radiance(float3 c)
{
    bool ok = all(isfinite(c));
    return ok ? min(max(c, 0.0f), 65504.0f) : float3(0.0f, 0.0f, 0.0f);
}

struct CamBasis
{
    float4 cam8, cam24;
    float3 cam40;
    float4 cam68;
};

CamBasis load_cam(uint camBias, float4 cam68)
{
    CamBasis c;
    c.cam8  = asfloat(camBuf.Load4(camBias + 8u));
    c.cam24 = asfloat(camBuf.Load4(camBias + 24u));
    c.cam40 = asfloat(camBuf.Load3(camBias + 40u));
    c.cam68 = cam68;
    return c;
}

static const uint PAIRED_SHIFT = 31u;

[WaveSize(32)]
[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint index : SV_GroupIndex)
{
    // FirstGroupX counts host groups. Direct and unsplit calls with
    // the high bit clear must touch only the original 8x4 footprint.
    const uint base = ud[1].z;
    const uint paired = base >> PAIRED_SHIFT;
    const uint wave = WaveActiveAnyTrue(index == 0u) ? 0u : 1u;
    if (wave > paired) return;
    const uint groupId = ((gid.x + (base & 0x7fffffffu)) << paired) + wave;
    const uint lane = WaveGetLaneIndex();
    const uint2 gtid = uint2(lane & 7u, lane >> 3u);

    // 1. Load main CBV, full-res viewport dimensions, and resolve tile list 1 pixel coordinate.
    const uint viewBias = ud[1].w;
    const uint camBias = srv_bias(0u, viewBias);
    const float4 cam68 = asfloat(camBuf.Load4(camBias + 68u));

    uint4 cbMain496 = cbMain_d[31];
    const int   maxLayers        = asint(cbMain496.y);
    const uint  checkerboardMode = cbMain496.z;

    uint tilesW = ((uint)cam68.x + 15u) >> 4u;
    uint tilesH = ((uint)cam68.y + 15u) >> 4u;
    uint shiftAmt = select(checkerboardMode != 0u, 2u, 3u);
    uint maskAmt  = select(checkerboardMode != 0u, 2u, 6u);
    uint tileIdx  = tilesW * tilesH + (groupId >> shiftAmt);

    uint tileWord = WaveReadLaneFirst(asuint(tileListBuf[min(tileIdx, BUF_MAX_INDEX)].x));

    uint localX = ((groupId << 3u) & 8u) + gtid.x;
    uint localY = ((groupId & maskAmt) << 1u) + gtid.y;
    uint pixX   = (tileWord & 65535u) + localX;
    uint pixY   = (tileWord >> 16u) + select(checkerboardMode != 0u, ((tileWord + localX) & 1u) + (localY << 1u), localY);
    const uint2 pix = uint2(pixX, pixY);

    float4 screenParams = asfloat(cbMain_d[1]);
    if (((float)pixX > screenParams.x - 1.0f) | ((float)pixY > screenParams.y - 1.0f))
    {
        return;
    }

    uint2 cbMain32zw = cbMain_d[2].zw; // +32 .zw
    const uint frameIndex = cbMain32zw.x;
    const bool packDiffuse = cbMain32zw.y != 0u;

    // 2. Depth == 0 or optional 16x16 tile skip mask -> unified early clear. The mask texel (one per
    //    16x16 tile, so one line per wave) is fetched with depth rather than after it.
    float depth = depthTex.Load(int3(pix, 0)).x;

    uint tileSkip = 0u;
    uint2 tileEnable = cbTile_d[157].zw; // +2512 .zw
    [branch]
    if ((tileEnable.x != 0u) & (tileEnable.y != 0u))
    {
        tileSkip = asuint(tileMaskTex.Load(int3(pix >> 4u, 0)).x);
    }

    if ((depth == 0.0f) | (tileSkip != 0u))
    {
        if (packDiffuse)
        {
            RWTexture2D<float4> outDiffP = uavTab1_480;
            outDiffP[pix] = 0.0f;
        }
        else
        {
            RWTexture2D<float4> outDiffU = uavTab1_448;
            outDiffU[pix] = 0.0f;
        }
        return;
    }

    // 3. Camera basis and surface plane.
    const float2 uv = saturate((float2(pix) + 0.5f) * screenParams.zw);

    const CamBasis cam = load_cam(camBias, cam68);

    float2 fullPixF = cam.cam68.xy * uv;
    uint2  fullPix  = uint2(fullPixF);
    float4 normRough = gbufNormRoughTex.Load(int3(pix, 0));
    uint gbufMatY = asuint(gbufMatTex.Load(int3(fullPix, 0)).y);
    // Most pixels of this list need the material and its noise. Asked for out here,
    // they share the wait for the surface texels.
    float gbufCw = gbufCTex.Load(int3(fullPix, 0)).w;
    float2 fullNdc  = float2(
        mad(cam.cam68.z + cam.cam68.z, (float)fullPix.x + 0.5f, -1.0f),
        mad(-(cam.cam68.w + cam.cam68.w), (float)fullPix.y + 0.5f, 1.0f));
    float3 rayDir   = reconstruct_ray(fullNdc, cam.cam8.zw, cam.cam24, cam.cam40);

    bool useAltDepth = (cbMain_d[20].y & 1u) != 0u;
    // At native resolution the full-resolution depth is usually the texel
    // already tested above. Keep the alternate view and scaled pixels distinct.
    float fullDepth = depth;
    [branch]
    if (useAltDepth)
    {
        fullDepth = abs(altDepthTex.Load(int3(fullPix, 0)).x);
    }
    else if (any(fullPix != pix))
    {
        fullDepth = depthTex.Load(int3(fullPix, 0)).x;
    }

    float linearZ    = cam.cam8.x / ((cam.cam8.y + 1.0f) - fullDepth);
    float invLinearZ = 1.0f / linearZ;
    float3 posRel    = rayDir * linearZ;

    float3 N = decode_oct24(normRough.xyz);
    float negPlaneD = -dot(posRel, N);

    // 128x128x8 blue noise volume.
    uint noiseIdx  = (pixX & 127u) | ((pixY << 7u) & 16256u) | ((frameIndex << 14u) & 114688u);
    uint noiseWord = asuint(noiseBuf[noiseIdx].x);

    // 4. Resolve material while fullPix is live. The 13-bit word crossing the walk holds
    // hasTrans, isSub3, material 19, profile +1504 (else +1508), foliage, packed output,
    // then the original seven roughness bits. Keep thickness in full precision.
    uint  roughBits = (uint)(255.0f * normRough.w) & 127u;
    uint  transBits = ((gbufMatY & 8u) << 1u) | select(packDiffuse, 32u, 0u) | (roughBits << 6u);
    float sssThick  = 0.0f;

    if (((gbufMatY & 3u) != 1u) & ((gbufMatY & 7u) != 4u))
    {
        uint matId = ((uint)(255.0f * gbufCw)) & 31u;
        uint matBit = 1u << matId;
        // 5, 7, 18, 19, 20, 27 and 28 always transmit. Only 2, 3,
        // 4, 11 and 12 additionally qualify with positive thickness.
        bool alwaysTrans = (matBit & 0x181C00A0u) != 0u;
        bool condTrans = (matBit & 0x0000181Cu) != 0u;
        [branch]
        if (alwaysTrans | condTrans)
        {
            float gbufDw = gbufDTex.Load(int3(fullPix, 0)).w;
            float gbufEy = gbufETex.Load(int3(fullPix, 0)).y;
            bool hasTrans = alwaysTrans | (gbufDw > 0.0f);
            transBits |= hasTrans ? select((gbufMatY & 7u) == 3u, 3u, 1u) : 0u;
            [branch]
            if (matId == 19u)
            {
                sssThick  = gbufDw;
                float2 extraZW = gbufExtraTex.Load(int3(fullPix, 0)).zw;
                uint val16 = ((uint)(255.0f * extraZW.y) << 8u) + (uint)(255.0f * extraZW.x);
                transBits |= select(val16 > 32767u, 12u, 4u);
            }
            else if ((matId == 5u) | (matId == 27u) | (gbufDw > 0.0f))
            {
                float oneMinusEy = 1.0f - gbufEy;
                float thickIn = select(
                    matId == 27u,
                    (float)(((uint)(255.0f * gbufDw) >> 4u) & 15u) * 0.0666666701f,
                    gbufDw);
                sssThick = saturate(oneMinusEy * thickIn);
            }
        }
    }

    // 5. Unified 6-pass probe-grid reservoir sampling (2x2 footprint + 2 fallback neighbors).
    int4   topIdx    = int4(-1, -1, -1, -1);
    float4 topWeight = 0.0f;
    int    bestFallbackIdx   = -1;
    float  bestFallbackScore = 0.0f;
    int    risIdx            = -1;
    float  risWeightSum      = 0.0f;

    if (maxLayers > 0)
    {
        // Load GI grid dimensions.
        const uint giBias = srv_bias(1u, viewBias);
        const uint probeBase = tsrv_bias(0u, viewBias);
        uint3 gridRaw = giBuf.Load3(giBias + 1796u); // gridW, gridH, cellSize

        // (2*n-255)/256 and (2*n+1)/512 are exact for each byte.
        // Convert back to float before the jitter multiply and bitcast.
        vector<float16_t, 3> noise = vector<float16_t, 3>(uint3(noiseWord, noiseWord >> 8u, noiseWord >> 16u) & 255u);
        float2 bnXY = float2(mad(noise.xy, 0.0078125h, -0.99609375h));
        uint bnZBits = asuint(float(mad(noise.z, 0.00390625h, 0.001953125h)));

        uint3 gridMeta = WaveReadLaneFirst(gridRaw);
        const uint  gridW = gridMeta.x;
        const uint  gridH = gridMeta.y;
        const float cellSizeF = (float)gridMeta.z;

        // Jittered probe-grid coordinate with surface-plane attenuation.
        float  jitterScale = asfloat(cbMain_d[6].z); // +96 .z
        float2 jitterDir   = bnXY * jitterScale;
        uint2  jitPix      = uint2(mad(cellSizeF, jitterDir, fullPixF));
        float2 jitNdc      = float2(
            mad(cam.cam68.z + cam.cam68.z, (float)jitPix.x + 0.5f, -1.0f),
            mad(-(cam.cam68.w + cam.cam68.w), (float)jitPix.y + 0.5f, 1.0f));
        float3 jitRay   = reconstruct_ray(jitNdc, cam.cam8.zw, cam.cam24, cam.cam40);
        float jitDepth;
        [branch]
        if (useAltDepth)
            jitDepth = abs(altDepthTex.Load(int3(jitPix, 0)).x);
        else
            jitDepth = depthTex.Load(int3(jitPix, 0)).x;
        float  jitZ     = cam.cam8.x / ((cam.cam8.y + 1.0f) - jitDepth);
        float3 jitPos   = jitRay * jitZ;

        float relPlaneD = abs(dot(jitPos, N) + negPlaneD) * invLinearZ;
        float jitAtten  = mad(exp2(-10000.0f * (relPlaneD * relPlaneD)), 0.75f, 0.25f);
        float2 gridPos  = mad(jitAtten, jitterDir, fullPixF / cellSizeF);
        const int    maxGridX   = (int)gridW - 1;
        const int    maxGridY   = (int)gridH - 1;
        const uint   gridStride = gridW * gridH;
        const float2 gridSizeF  = float2((float)gridW, (float)gridH);
        const float  invSafeZ   = 1.0f / max(9.99999975e-06f, linearZ);

        // Keep the uniform byte bias out of the per-lane loop state.
        // [27:15] material, [14:3] layer cap minus one, [2:0] pass.
        uint state = (transBits << 15u) | ((uint)(min(maxLayers, 4096) - 1) << 3u);

        [loop]
        for (;; ++state)
        {
            uint pass = state & 7u;
            // Recheck after each fallback so a hit on pass 4 skips pass 5.
            if (pass >= select(risWeightSum != 0.0f, 4u, 6u))
            {
                break;
            }
            int2 cell = int2(gridPos - select(pass < 4u, 0.5f, 0.0f));
            [branch]
            if (pass < 4u)
            {
                cell += int2(pass >> 1u, pass & 1u);
            }
            else
            {
                // Each fallback steps along a single axis. Preserve the half-cell tie.
                float coord = select(pass == 4u, gridPos.x, gridPos.y);
                float diff = (0.5f - coord) + floor(coord);
                int stepDir = select(diff < 0.0f, -1, select(diff > 0.0f, 1, 0));
                cell += (pass == 4u ? int2(stepDir, 0) : int2(0, stepDir));
            }

            uint2 bounded = uint2(clamp(cell, 0, int2(maxGridX, maxGridY)));
            // y * (width - 1) + y + x mod 2^32. Only the clamp bound crosses the loop.
            uint probeIdx = bounded.y * asuint(maxGridX) + (bounded.y + bounded.x);
            // Count additional layers. Clearing the counter consumes the record stop bit.
            [loop]
            for (uint remaining = (state >> 3u) & 4095u; ; --remaining, probeIdx += gridStride)
            {
                uint3 pRaw = probeBuf.Load3(raw_off(probeBase, probeIdx * 12u));
                float pZ = asfloat(pRaw.y);
                if (pZ < 0.0f)
                {
                    break;
                }

                uint pWord0 = pRaw.x;
                remaining = select((pWord0 & 0x80000000u) == 0u, 0u, remaining);
                float ndot = max(0.0f, dot(decode_norm8x3(pRaw.z), N));
                float absDz = abs(pZ - linearZ);
                float fbScore = max(0.5f, ndot) / (absDz + 1.0f);
                if (fbScore > bestFallbackScore)
                {
                    bestFallbackScore = fbScore;
                    bestFallbackIdx   = (int)probeIdx;
                }

                // At relative depth >= 3/4 the depth mad is nonpositive
                // even when fused. Record fallback first and keep the
                // depth factor last to preserve weight rounding.
                [branch]
                if ((ndot > 0.0f) & (absDz * invSafeZ < 0.75f))
                {
                    float2 pUV = (float2(pWord0 & 8191u, (pWord0 >> 13u) & 8191u) + 0.5f) * cam.cam68.zw;
                    float2 dGrid = mad(gridSizeF, pUV, -gridPos);
                    float wSpatial = exp2(-2.88539004f * dot(dGrid, dGrid));
                    float wNormalSpatial = (ndot * ndot) * wSpatial;
                    float2 pNdc = float2(mad(pUV.x, 2.0f, -1.0f), mad(pUV.y, -2.0f, 1.0f));
                    float3 pPos = reconstruct_ray(pNdc, cam.cam8.zw, cam.cam24, cam.cam40) * pZ;
                    float pPlaneD = abs(dot(pPos, N) + negPlaneD) * invLinearZ;
                    float wPlane = exp2(-500000.0f * (pPlaneD * pPlaneD));
                    float wDepth = saturate(mad(-1.33333337f, absDz * invSafeZ, 1.0f));
                    float w = wNormalSpatial * wPlane * wDepth;
                    if (w > 0.0f)
                    {
                        risWeightSum += w;
                        float u = hash24_to_unit(probeIdx + bnZBits);
                        if (u < (w / risWeightSum))
                        {
                            risIdx = (int)probeIdx;
                        }

                        // Only choose a slot when the key beats the minimum.
                        float key = exp2(log2(u) / w);
                        float minW = min(min(topWeight.x, topWeight.y), min(topWeight.z, topWeight.w));
                        if (key > minW)
                        {
                            // Resolve ties in slot order. Only the first minimum is replaced.
                            uint minSlot = select(topWeight.x == minW, 0u,
                                           select(topWeight.y == minW, 1u,
                                           select(topWeight.z == minW, 2u, 3u)));
                            topIdx    = select(uint4(0u, 1u, 2u, 3u) == minSlot, (int)probeIdx, topIdx);
                            topWeight = select(uint4(0u, 1u, 2u, 3u) == minSlot, w,             topWeight);
                        }
                    }
                }

                if (remaining == 0u)
                {
                    break;
                }
            }
        }
        transBits = state >> 15u;
    }

    const bool noProbeFound  = (risWeightSum == 0.0f);
    const int  selectedProbe = select(risIdx != -1, risIdx, bestFallbackIdx);
    const uint probeMetaIdx  = min(asuint(selectedProbe), BUF_MAX_INDEX);
    const uint ageByte       = asuint(probeAgeBuf[probeMetaIdx].y);

    // 6. 5-tap bent-normal cross filter and cone-clamped L2 SH basis.
    float3 bnR = bentNormTex.Load(int3(pix, 0), int2( 1,  0)).xyz;
    float3 bnL = bentNormTex.Load(int3(pix, 0), int2(-1,  0)).xyz;
    float3 bnD = bentNormTex.Load(int3(pix, 0), int2( 0,  1)).xyz;
    float3 bnU = bentNormTex.Load(int3(pix, 0), int2( 0, -1)).xyz;
    float3 bnC = bentNormTex.Load(int3(pix, 0)).xyz;
    bnR = mad(bnR, 2.0f, -1.0f);
    bnL = mad(bnL, 2.0f, -1.0f);
    bnD = mad(bnD, 2.0f, -1.0f);
    bnU = mad(bnU, 2.0f, -1.0f);
    bnC = mad(bnC, 2.0f, -1.0f);

    float wR = select(dot(bnR, N) > 0.0f, 0.800000012f, 0.0f);
    float wL = select(dot(bnL, N) > 0.0f, 0.800000012f, 0.0f);
    float wD = select(dot(bnD, N) > 0.0f, 0.800000012f, 0.0f);
    float wU = select(dot(bnU, N) > 0.0f, 0.800000012f, 0.0f);

    float invBnW   = 1.0f / (1.0f + wR + wL + wD + wU);
    float3 bnAvg   = (bnC + wR * bnR + wL * bnL + wD * bnD + wU * bnU) * invBnW;
    float bnLenAvg = (length(bnC) + wR * length(bnR) + wL * length(bnL) + wD * length(bnD) + wU * length(bnU)) * invBnW;
    float3 bentVec = safe_normalize(bnAvg, 0.0f) * bnLenAvg;
    float  bentLen = length(bentVec);

    const bool hasTrans = (transBits & 1u) != 0u;
    const bool isFoliage = (transBits & 16u) != 0u;

    float3 shDir   = N;
    float  aoFinal = bentLen;
    float  coneCos = -1.0f;
    if (bentLen < 1.0f)
    {
        float2 cbMain224 = asfloat(cbMain_d[14].xy);
        float camScale = asfloat(cbCam_d[5].y); // +80 .y
        float distT    = saturate(0.0500000007f * camScale * cam68.y * invLinearZ);
        float pExp     = lerp(cbMain224.x, isFoliage ? cbMain224.y : asfloat(cbMain_d[31].w), distT);
        aoFinal        = pow01(bentLen, pExp);

        float aoWeight = asfloat(cbMain_d[13].w); // +208 .w
        if (hasTrans)
        {
            float aoWeightTrans = asfloat(cbMain_d[15].z); // +240 .z
            aoWeight = lerp(aoWeight, aoWeightTrans, saturate(sssThick + sssThick));
        }
        float aoBlend = mad(aoWeight, aoFinal - 1.0f, 1.0f);
        coneCos       = saturate(1.0f - aoBlend);
        if (aoBlend > 0.0f)
        {
            float3 bentUnit = bentVec / max(aoFinal, 1e-6f);
            shDir = safe_normalize(lerp(bentUnit, N, aoBlend), N);
        }
    }

    // 7. GI roughness/probe-age metadata, stored here so the cone direction and bent length end with
    //    the SH basis rather than riding the SH loop.
    float agePow  = asfloat(cbMain_d[8].x);
    float ageVal  = exp2(agePow * log2(mad(-0.00392156886f, (float)ageByte, 1.0f)));

    float bentDotN = saturate(1.17647052f * dot(shDir * bentLen, N));
    uint  metaWord = select(noProbeFound, 128u, 0u) | ((uint)(7.0f * bentDotN) << 4u) | (uint)(15.0f * ageVal);
    RWTexture2D<float4> outMetaTex = uavTab1_352;
    outMetaTex[pix] = float4(asfloat(metaWord), 0.0f, 0.0f, 0.0f);

    // Resolve the back-lighting tint first, so the SH walk knows whether to add it up.
    float3 transTint = 0.0f;
    [branch]
    if (hasTrans)
    {
        if ((transBits & 4u) != 0u)
        {
            // Both slots fit in the 1792-byte view even at the maximum
            // 12-byte bias. The pair is uniform, the choice is per pixel.
            uint2 profiles = envBuf.Load2(srv_bias(2u, viewBias) + 1504u);
            uint profIdx = select((transBits & 8u) != 0u, profiles.x, profiles.y);
            uint sssBase = tsrv_bias(2u, viewBias);
            uint profOff = profIdx * 48u;
            float3 sssRGB = asfloat(sssBuf.Load3(raw_off(sssBase, profOff + 16u))) * 0.00100000005f;
            float3 p36 = asfloat(sssBuf.Load3(raw_off(sssBase, profOff + 36u)));
            if (any(sssRGB > 0.0f))
            {
                float d = lerp(p36.y, p36.z, exp2(p36.x * log2(1.0f - sssThick)));
                float3 e = exp2((-0.48089835f * d) / max(9.99999975e-05f, sssRGB));
                transTint = (0.25f * e * mad(e, e, 3.0f)) * THREE_BY_PI;
            }
        }
        else
        {
            float s = 0.200000003f * sssThick;
            if (s > 0.0f)
            {
                float a = saturate(sssThick + sssThick);
                float e = exp2(mad(a * a, 0.0913706869f, -0.0961796716f) / max(9.99999975e-05f, s));
                float v = (0.25f * e * mad(e, e, 3.0f)) * THREE_BY_PI;
                transTint = v.xxx;
            }
        }
    }

    const bool addTrans = hasTrans & any(transTint > 0.0f);

    float c2 = coneCos * coneCos;
    float oneMinusC2 = 1.0f - c2;
    float z1 = 0.488602519f * mad(-c2, coneCos, 1.0f);
    float z2 = mad(3.0f, mad(-c2, c2, 1.0f), -2.0f * oneMinusC2);

    SHBasis shB;
    shB.b0 = 0.886227012f * oneMinusC2;
    shB.b1 = (2.09439516f * shDir.x) * z1;
    shB.b2 = (2.09439516f * shDir.y) * z1;
    shB.b3 = (2.09439516f * shDir.z) * z1;
    shB.b4 = (0.858085513f * shDir.x * shDir.z) * z2;
    shB.b5 = (0.858085513f * shDir.y * shDir.z) * z2;
    shB.b6 = (0.858085513f * shDir.x * shDir.y) * z2;
    shB.b7 = (0.429042757f * (shDir.x * shDir.x - shDir.y * shDir.y)) * z2;
    shB.b8 = mad(shDir.z * shDir.z, 0.743123889f, -0.247707963f) * z2;

    // 8. Unified L2 SH evaluation across top-4 probes (plus single-probe fallback if sum == 0). The
    //    fallback runs only while shWSum == 0, when shAcc is still exactly 0, so it lands in shAcc.
    const uint shBase = tsrv_bias(1u, viewBias);
    float3 shAcc  = 0.0f;
    float  shWSum = 0.0f;

    // Each accepted key replaces the first minimum. Positive weights
    // therefore fill a dense prefix. Stop at the first empty slot.
    // Back-lighting adds up the same slots in the same order, so one walk serves both.
    int4 ids = topIdx;
    float4 weights = topWeight;
    float3 transAcc = 0.0f;
    [loop]
    do
    {
        bool fallback = weights.x == 0.0f;
        int slotProbe = fallback ? selectedProbe : ids.x;
        [branch]
        if (addTrans)
        {
            float3 back = unpack_rgb9e5(asuint(transProbeBuf[min(asuint(slotProbe), BUF_MAX_INDEX)].x));
            transAcc = fallback ? back : mad(back, weights.x, transAcc);
        }
        if (fallback | (ids.x != -1))
        {
            float3 rgb = eval_probe_sh(shBase, slotProbe, shB);
            if (fallback)
            {
                shAcc = rgb;
                break;
            }
            float3 comp = select(rgb > 1.0f, sqrt(rgb), rgb);
            shAcc = mad(comp, weights.x, shAcc);
            shWSum += weights.x;
        }
        ids = int4(ids.yzw, -1);
        weights = float4(weights.yzw, 0.0f);
        // A nonempty prefix with only sentinel IDs still needs fallback.
    } while ((weights.x != 0.0f) | (shWSum == 0.0f));
    float3 transLight = (shWSum > 0.0f ? transAcc / shWSum : transAcc) * transTint;

    float2 expCur = asfloat(expBuf.Load2(srv_bias(3u, viewBias)));

    float3 expanded = shAcc;
    if (shWSum > 0.0f)
    {
        float3 avg = shAcc / shWSum;
        expanded = select(avg > 1.0f, avg * avg, avg);
    }
    float3 diffIrr = (expanded * INV_PI) * expCur.x;

    // 9. Apply back-lighting in the original exposure and accumulation order.
    if (addTrans)
    {
        diffIrr = mad(transLight, expCur.x, diffIrr);
    }

    const uint envBias = srv_bias(2u, viewBias);
    const uint tailGiBias = srv_bias(1u, viewBias);
    const uint tailProbeBase = tsrv_bias(0u, viewBias);

    // The surface ray already uses the same full-resolution pixel center and camera rows.
    // Rematerialize the product here so posRel dies at the surface plane.
    float3 tailPos = mad(rayDir, linearZ, -0.0f);
    float3 worldPos = tailPos - asfloat(cbCam_d[12].xyz);

    // Heightfield tint (sampled here rather than carried; its waits overlap the sky step).
    float  hfMinZ = asfloat(envBuf.Load(envBias + 1744u));
    float3 hfP0   = asfloat(envBuf.Load3(envBias + 1756u)); // maxZ, scaleX, scaleY
    float2 hfBias = asfloat(envBuf.Load2(envBias + 1772u));
    float2 hfUV   = mad(hfP0.yz, worldPos.xy, hfBias);
    float  hfTex0 = hfTexA.SampleLevel(s0, hfUV, 0.0f).x;
    float  hfTex1 = hfTexB.SampleLevel(s0, hfUV, 0.0f).x;

    // 10. Distant ambient tint and sky fallback.
    float4 cbMain416  = asfloat(cbMain_d[26]);
    float  cbMain464z = asfloat(cbMain_d[29].z); // +464 .z
    float  distFade   = lerp(
        saturate(mad(linearZ, cbMain416.x, cbMain416.y)),
        saturate(mad(linearZ, cbMain416.z, cbMain416.w)),
        cbMain464z);

    float3 ambientTint = asfloat(giBuf.Load3(tailGiBias + 2016u));
    diffIrr = mad(ambientTint, distFade * select(isFoliage, 1.0f, 0.0f), diffIrr);

    float2 skyParams = asfloat(giBuf.Load3(tailGiBias + 1860u).xz);
    float skyWeight = skyParams.x;
    if (skyWeight > 0.0f)
    {
        float2 cbMain432  = asfloat(cbMain_d[27].xy);
        float  skyExp     = skyParams.y;
        float  skyLodMax  = asfloat(cbTile_d[138].w); // +2208 .w
        float4 skyUVXform = asfloat(cbTile_d[139]);
        float3 envSkyTint = asfloat(envBuf.Load3(envBias + 1276u));

        float hTerm  = pow01(saturate(mad(worldPos.z, cbMain432.x, cbMain432.y)), skyExp);
        float skyLod = skyLodMax * saturate(1.0f - hTerm);
        float2 skyUV = mad(skyUVXform.zw, worldPos.xy, skyUVXform.xy);

        float3 skySample = skyMapTex.SampleLevel(s1, skyUV, skyLod).xyz;

        float4 skyCircle = asfloat(cbTile_d[141]);
        float3 skyAdd    = asfloat(cbTile_d[180].yzw); // +2880 .yzw

        float skyGain  = skyWeight * (distFade * aoFinal);
        float nzBias   = 0.100000001f - N.z;
        float nzWeight = mad(saturate(1.0f - nzBias), hTerm, saturate(nzBias));
        float3 skyContrib = (mad(skySample, skyGain, skyAdd) * envSkyTint) * nzWeight;

        float radialFade = 1.0f;
        if (skyCircle.z != -1.0f)
        {
            float dist2D = length(worldPos.xy - skyCircle.xy);
            float t = saturate(mad(skyCircle.z, dist2D, -skyCircle.w) / (1.0f - skyCircle.w));
            radialFade = mad(t * t, mad(-2.0f, t, 3.0f), 9.99999975e-05f);
        }
        diffIrr = mad(skyContrib, radialFade, diffIrr);
    }

    float4 gi1944 = asfloat(giBuf.Load4(tailGiBias + 1944u)); // fogSlope, fogBias, hfFadeRange, hfStrength
    float4 gi1960 = asfloat(giBuf.Load4(tailGiBias + 1960u)); // tintA.rgb, tintB.r
    float4 gi1976 = asfloat(giBuf.Load4(tailGiBias + 1976u)); // tintB.g, tintB.b, unused, hfHeightBias

    float invHfRange = 1.0f / gi1944.z;
    invHfRange = select(isinf(invHfRange), abs(invHfRange), invHfRange);
    float hfDelta = mad(-(hfP0.x - hfMinZ), hfTex0, worldPos.z - hfMinZ) - gi1976.w;
    float tHeight = saturate(mad(-gi1944.z, hfTex1, hfDelta) * invHfRange);
    float tDist   = max(0.0f, (1.0f - select(isFoliage, 1.0f, 0.0f)) - saturate(mad(linearZ, gi1944.x, gi1944.y)));
    float3 tintC  = lerp(gi1960.xyz, float3(gi1960.w, gi1976.xy), tDist);
    float  tMask  = saturate(hfTex1 * gi1944.w);
    float3 hfTint = lerp(1.0f, tintC, tMask * (1.0f - tHeight));

    float3 diffFinal = finite_radiance((diffIrr * hfTint) * expCur.y);
    if ((transBits & 32u) != 0u)
    {
        RWTexture2D<float4> outDiffP = uavTab1_480;
        outDiffP[pix] = asfloat(pack_rgb9e5(diffFinal)).xxxx;
    }
    else
    {
        RWTexture2D<float4> outDiffU = uavTab1_448;
        outDiffU[pix] = float4(diffFinal, 0.0f);
    }

    // 11. Specular octahedral probe atlas lookups (unified [loop] sharing tangent basis & probe header).
    uint giFlags = asuint(giFlagsTex.Load(int3(pix, 0)).y);
    const bool doSpec1   = (giFlags & 4u) != 0u;
    const bool doSpec2   = (giFlags & 8u) != 0u;
    const bool isEvenPix = ((pixX | pixY) & 1u) == 0u;

    RWTexture2D<float4> outSpec1Tex = uavTab1_384;
    if (!doSpec1)
    {
        outSpec1Tex[pix] = 0.0f;
    }

    if (((giFlags & 12u) == 0u) & !isEvenPix)
    {
        return;
    }
    // The even pixels of the wave want both of the probe, so wait for it once.
    uint3 selProbeRaw = probeBuf.Load3(raw_off(tailProbeBase, asuint(selectedProbe) * 12u));
    uint p16 = asuint(probeColorBuf[probeMetaIdx].x);

    if ((giFlags & 12u) != 0u)
    {
        float3 viewDir      = normalize(rayDir);
        float2 invAtlasSize = asfloat(giBuf.Load2(tailGiBias + 1812u));
        float  mipScale     = asfloat(cbMain_d[16].y); // +256 .y
        float3 pN           = decode_norm8x3(selProbeRaw.z);

        // Shared Frisvad/Duff tangent basis and atlas tile origin for both specular lobes.
        float s        = select(pN.z >= 0.0f, 1.0f, -1.0f);
        float invDenom = 1.0f / (pN.z + s);
        float a        = pN.y * invDenom;
        float b        = pN.x * invDenom;
        float ab       = a * pN.x;
        float3 basisX  = float3(mad(b, s * pN.x, -1.0f), s * ab, s * pN.x);
        float3 basisY  = float3(ab, mad(a, pN.y, -s), pN.y);
        float2 tileXY  = float2((float)((asuint(selectedProbe) << 3u) & 2040u), (float)((asuint(selectedProbe) >> 5u) & 134217720u));

        // Run the first requested lobe together, even when the wave
        // mixes primary-only and secondary-only pixels. Only dual-lobe
        // pixels need another atlas lookup.
        bool primary = doSpec1;
        [loop]
        for (;;)
        {
            float3 surfN = N;
            float  rSq   = 0.0f;
            if (!primary)
            {
                float roughLin = (float)(transBits >> 6u) * 0.00787401572f;
                rSq = max(0.00100000005f, roughLin * roughLin);
            }
            else
            {
                float4 specNR = gbufSpecNormTex.Load(int3(pix, 0));
                surfN = decode_oct24(specNR.xyz);
                rSq   = max(0.00100000005f, specNR.w * specNR.w);
            }

            float3 R  = mad(surfN, -2.0f * dot(viewDir, surfN), viewDir);
            float  lx = dot(R, basisX);
            float  ly = dot(R, basisY);
            float  lz = dot(R, pN);

            float ax = abs(lx);
            float ay = abs(ly);
            float t  = min(ax, ay) / (max(ax, ay) + 5.42101086e-20f);
            float poly = mad(t, -0.0251390971f, 0.0419038832f);
            poly = mad(poly, t, 0.08817707f);
            poly = mad(poly, t, -0.247333735f);
            poly = mad(poly, t, 0.00615720171f);
            poly = mad(poly, t, 0.636226535f);
            float phi = select(ax < ay, mad(-poly, t, 0.999995947f), mad(poly, t, 4.06758545e-06f));

            float r  = sqrt(saturate(1.0f - abs(lz)));
            float v  = r * phi;
            float u  = mad(r, -phi, r);
            float eu = asfloat(asuint(select(lz < 0.0f, 1.0f - v, u)) ^ (asuint(lx) & 0x80000000u));
            float ev = asfloat(asuint(select(lz < 0.0f, 1.0f - u, v)) ^ (asuint(ly) & 0x80000000u));
            float2 octUV = mad(float2(eu + ev, eu - ev), 0.5f, 0.5f);

            float mipF    = min(2.0f, log2(mad(8.0f, max(0.0f, mad(mipScale, rSq, -0.125f)), 1.0f)));
            // mipF is in [0, 2], so the next level is at most 3.
            float mip0    = floor(mipF);
            float mip1    = mip0 + 1.0f;
            float mipFrac = frac(mipF);

            // Scale both clamps into the 8-texel tile. Powers of two
            // are exact throughout the unclamped interval. Outside it,
            // even a flushed tiny product lands on the same endpoint.
            float2 tileUV = octUV * 8.0f;
            float inset0 = asfloat(0x3f000000u + ((uint)mip0 << 23u));
            float2 uv0 = (clamp(tileUV, inset0, 8.0f - inset0) + tileXY) * invAtlasSize;

            float inset1 = inset0 * 2.0f;
            float2 uv1 = (clamp(tileUV, inset1, 8.0f - inset1) + tileXY) * invAtlasSize;
            float3 s0rgb = probeAtlasTex.SampleLevel(s0, uv0, mip0).xyz;
            float3 s1rgb = probeAtlasTex.SampleLevel(s0, uv1, mip1).xyz;

            float3 specRGB = lerp(s0rgb, s1rgb, mipFrac);
            if (primary)
            {
                float4 cbMain224 = asfloat(cbMain_d[14]);
                float x     = min(10.0f, 0.0199999996f * linearZ);
                float exP   = exp2(1.44269502f * x);
                float exN   = exp2(-1.44269502f * x);
                float th    = saturate((exP - exN) / (exP + exN));
                float2 specAo = ((transBits & 2u) != 0u)
                    ? asfloat(cbMain_d[15].xy)
                    : cbMain224.zw;
                float aoExp   = max(specAo.x, specAo.y * (th * th));
                float aoScale = pow01(bentDotN, aoExp);
                outSpec1Tex[pix] = float4(finite_radiance(specRGB * aoScale), 0.0f);
            }
            else
            {
                RWTexture2D<float4> outSpec2Tex = uavTab1_416;
                outSpec2Tex[pix] = float4(finite_radiance(specRGB), 0.0f);
            }
            if (!primary || !doSpec2)
            {
                break;
            }
            primary = false;
        }
    }

    // 12. Half-resolution 6-5-5 probe depth-offset output (even pixels only).
    if (isEvenPix)
    {
        float3 camZ = cam.cam40;
        float2 invSize = cam68.zw;
        // Twice the 13-bit pixel center is an exact odd integer. Move the
        // factor of two here so doubled reciprocals need not span both loops.
        uint2 center2 = uint2((selProbeRaw.x << 1u) & 16382u, (selProbeRaw.x >> 12u) & 16382u) | 1u;
        float2 pNdc = mad(float2(invSize.x, -invSize.y), float2(center2), float2(-1.0f, 1.0f));
        float pRayZ = mad(camZ.x, pNdc.x, mad(camZ.y, pNdc.y, camZ.z));
        float dz    = mad(-pRayZ, asfloat(selProbeRaw.y), tailPos.z);

        float invRange = asfloat(cbTile_d[172].w); // +2752 .w

        float c0 = saturate((float)(p16 & 63u) * 0.0158730168f);
        c0 = saturate(mad(invRange, c0, dz) / invRange);

        // Truncating 31 * (v * float(1/31)) loses one only for 17, 21, 25, 29
        // (bit pattern 1xx01). Apply both corrections at bits 6 and 11 together.
        uint roundDown = p16 & (p16 >> 4u) & ~(p16 >> 1u) & 0x0840u;
        uint packed16 = (uint)(63.0f * c0) | ((p16 & 0xffc0u) - roundDown);
        RWTexture2D<float4> outHalfTex = uavTab1_512;
        outHalfTex[pix >> 1u] = asfloat(packed16).xxxx;
    }
}
