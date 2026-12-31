// 7c649c422f6208e4, pixel: Final full-screen post-process pass (1 fullscreen triangle from VS 7affbd5bbaa830f3,
// no depth test, no blend, writes SV_Target0). It is the program of 6318f669e4f17d65 without that one's
// extra layer: the title draws this one when its picture is upscaled and 6318f669e4f17d65 when it is not.
//
// Interface:
// - b0, space0: UserData (12 dwords): ud[2].x = slot 0 table (A), ud[2].y = slot 1 table (B), ud[2].w = the
//   byte biases of the three raw root views. Dword 10 can be occupied by the host.
// - everything read from the tables is bound by the .cbvs, .srvs and .tsrvs files beside this one: 3 root
//   constant buffers, 3 raw root views, 20 views of one descriptor each. Through the table lists (t252), the
//   shifts (t253) and the view heap the program had 79 raw loads, most of them for constants; it has 6 now.
// - s0, s1, s2, space0: immediate static samplers
// - ISG1: SV_Position0 (reg 0, xyzw, noperspective, xy used), TEXCOORD0 (reg 1, xyzw, linear, xyz used),
//   TEXCOORD1 (reg 2, x, linear, x used)
// - OSG1: SV_Target0 (reg 0, xyzw)
//
// Against the translation:
// - Eliminates all 50 v_mul_legacy_f32 5-inst select emulations (preserving NaN-safe p == 0 guard in pow).
// - Eliminates all 11 med3 NaN-check emulations, 13 max_zero selects, 4 manual sign bit-hacks, and 18 (-0.0f) negs.
// - Eliminates duplicate blue-noise 2D-array textureLoad (shared between bloom jitter and final output dither).
// - Sinks the entire legacy auto-exposure block (180 lines, full-screen tex sample, 2x 1D LUT samples, 6 CBV loads)
//   into the uniform `!useTonemap3D` branch where its result is exclusively consumed.
// - Sinks full-res depth texture sample + linearization into the uniform `useTonemap3D && toneCount >= 1` branch
//   where linear depth is exclusively consumed.
// - Collapses 160 lines of nested 1D LUT RGB control flow into a clean helper and merges duplicate uniform branches.
//
// Finish both grading gradients before loading scene RGB and the tonemap mode.
//
// NaN/Inf guards (one non-finite texel from the HDR chain must not reach the 3D LUTs or the display):
// - color is sanitized right after pre-exposure (non-finite -> 0, capped at 65504), so scene luminance and
//   the local-exposure grid lookup never see NaN; capping cannot move the LUT coordinate, which reaches
//   the LUT edge near 59.
// - finite_bloom: a bloom texel with a non-finite channel contributes nothing. In a finite one a negative
//   channel counts as 0 and the others stay; they are capped at 65504.
// - The composite (local exposure * color + bloom) is sanitized the same way before grading.

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
cbuffer Composite : register(b128, space1) { float4 c[85]; };    // table B + 0x540
cbuffer Display : register(b129, space1) { float4 display[4]; }; // table B + 0x500
cbuffer Camera : register(b130, space1) { float4 camera[5]; };   // table B + 0x520

ByteAddressBuffer toneBuf  : register(t128, space1); // table B + 0x60
ByteAddressBuffer frmBuf   : register(t129, space1); // table A + 0xc0
ByteAddressBuffer expBuf   : register(t130, space1); // table A + 0x80

Texture2DArray<float4> noiseTex : register(t0, space2);  // table A + 0x2a0, all others table B
Texture2D<float4> lutParamTex   : register(t1, space2);  // + 0x80
Texture1D<float4> lut1d         : register(t2, space2);  // + 0x2c0
Texture1D<float4> lut1c0        : register(t3, space2);  // + 0x1c0
Buffer<float4> expWeightBuf     : register(t4, space2);  // + 0
Buffer<float4> filmBuf          : register(t5, space2);  // + 0x20
Texture1D<float4> vigTex        : register(t6, space2);  // + 0xa0
Texture3D<float4> lut3d3        : register(t7, space2);  // + 0xc0
Texture2D<float4> blurAvgTex    : register(t8, space2);  // + 0x100
Texture3D<float4> lut3d1        : register(t9, space2);  // + 0x240
Texture3D<float4> lut3d2        : register(t10, space2); // + 0x300
Texture2D<float4> avgTex        : register(t11, space2); // + 0x3a0
Texture3D<float4> lut3dF        : register(t12, space2); // + 0x3e0
Texture2D<float4> depthTex      : register(t13, space2); // + 0x400
Texture2D<float4> ovTex         : register(t14, space2); // + 0x420
Texture2D<float4> maskTex       : register(t15, space2); // + 0x460
Texture2D<float4> blurTex       : register(t16, space2); // + 0x480
Texture3D<float4> gridTex       : register(t17, space2); // + 0x4a0
Texture2D<float4> sceneTex      : register(t18, space2); // + 0x4c0
Texture2D<float4> bloomTex      : register(t19, space2); // + 0x4e0

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);
SamplerState s2 : register(s2, space0);

// The bytes raw root view `index` begins before the title's own.
uint raw_shift(uint index)
{
    return ((ud[2].w >> (index * 2u)) & 3u) << 2u;
}

// HDR color: a texel with any non-finite channel is 0; finite values are capped at 65504 (in-range values,
// including negative ones, are unchanged).
float3 finite_hdr(float3 c)
{
    bool ok = all(isfinite(c));
    return ok ? min(c, 65504.0f) : float3(0.0f, 0.0f, 0.0f);
}

// Bloom: a texel with any non-finite channel contributes nothing. Ringing can leave a single channel
// below zero: that one is 0 and the others keep their light. Dropping the whole texel makes a dark block
// of it, seen around the sun. Capped at 65504.
float3 finite_bloom(float3 b)
{
    bool ok = all(isfinite(b));
    return ok ? clamp(b, 0.0f, 65504.0f) : float3(0.0f, 0.0f, 0.0f);
}

float med3(float x, float a, float b)
{
    return clamp(x, min(a, b), max(a, b));
}

float eval_lut1d(float x, float4 p, float2 slopes, float2 lutUV)
{
    if (x < p.x)
    {
        return mad(slopes.x, x - p.x, p.z);
    }
    if (x > p.y)
    {
        return mad(slopes.y, x - p.y, p.w);
    }
    return lut1d.SampleLevel(s1, mad(lutUV.x, x, lutUV.y), 0.0f).x;
}

// Complete one channel at a time so the two intermediate stops need
// only scalar temporaries. Preserve the nested MADs and their order.
float grade(float a, float b, float c, float midWeight, float lowWeight, float highWeight, float uv)
{
    float mid = mad(midWeight, mad(c + a, 0.5f, -b), b);
    float low = mad(mid - a, lowWeight, a);
    float high = mad(c - mid, highWeight, mid);
    return mad(high - low, uv, low);
}

struct PSInput
{
    noperspective float4 svPos : SV_Position; // reg 0: xyzw (xy used)
    linear        float4 tc0   : TEXCOORD0;   // reg 1: xyzw (xyz used)
    linear        float  tc1   : TEXCOORD1;   // reg 2: x
};

float4 main(PSInput inp) : SV_Target0
{
    const float2 uv = inp.tc0.xy;

    // Spatial vertical & horizontal 3-stop grading gradients (rows 0x290..0x320 + texels (2,0) & (3,0) of B + 0x80),
    // each built from its own rows as they are loaded.
    float3 t20 = lutParamTex.Load(int3(2, 0, 0)).rgb;
    const float cb320 = c[50].x;

    const float4 r2c0 = c[44];
    const float4 r290 = c[41];
    float3 yA = max(cb320, mad(r2c0.z, t20.x, r290.xyz));
    float tY0 = saturate(r290.w + saturate(r2c0.y * uv.y));
    const float4 r2a0 = c[42];
    float3 yB = max(cb320, mad(r2c0.w, t20.y, r2a0.xyz));
    const float4 r2b0 = c[43];
    float tY1 = saturate(saturate(r2c0.x * saturate(uv.y - r2a0.w)) - r2b0.w);
    const float4 r2d0 = c[45];
    float3 yC = max(cb320, mad(r2d0.x, t20.z, r2b0.xyz));
    const float4 r310 = c[49];
    float3 gradY;
    [unroll] for (uint iY = 0u; iY < 3u; ++iY)
        gradY[iY] = grade(yA[iY], yB[iY], yC[iY], r310.z, tY0, tY1, uv.y);

    float3 t30 = lutParamTex.Load(int3(3, 0, 0)).rgb;
    const float4 r300 = c[48];
    float3 xA = max(cb320, mad(r300.w, t30.x, r2d0.yzw));
    const float4 r2e0 = c[46];
    float3 xB = max(cb320, mad(r310.x, t30.y, r2e0.yzw));
    float tX0 = saturate(r2e0.x + saturate(r300.z * uv.x));
    const float4 r2f0 = c[47];
    float tX1 = saturate(saturate(r300.y * saturate(uv.x - r2f0.x)) - r300.x);
    float3 xC = max(cb320, mad(r310.y, t30.z, r2f0.yzw));
    float3 gradX;
    [unroll] for (uint iX = 0u; iX < 3u; ++iX)
        gradX[iX] = grade(xA[iX], xB[iX], xC[iX], r310.w, tX0, tX1, uv.x);

    float3 sceneRGB = sceneTex.Sample(s1, uv).rgb;

    float3 color = (gradY * sceneRGB) * gradX;

    // Vignette falloff (row 0x260) and optional blur/bloom pre-blend (row 0x50).
    const float4 r260 = c[38];
    float vigWeight = 0.0f;
    [branch]
    if (asuint(r260.w) != 0u)
    {
        float4 r250 = c[37];
        float4 r270 = c[39];
        float4 r280 = c[40];
        float2 d = uv - r250.xy;
        float vx = r250.z * mad(r270.y, d.y, r270.x * d.x);
        float vy = r250.w * mad(r270.w, d.y, r270.z * d.x);
        float dist = max(r280.w * mad(vx, vx, mad(vy, vy, -r280.x)), 0.0f);
        float falloff;
        if (dist < 1.0f)
        {
            falloff = 1.0f - exp2(-10.0f * dist);
        }
        else
        {
            falloff = 0.9980499744415283203125f + ((dist > 1.0f) ? exp2(10.0f * (dist - 2.0f)) : 0.0f);
        }
        vigWeight = r260.w * falloff;
    }

    const float2 r050 = c[5].xy;
    [branch]
    if (asuint(r050.x) != 0u)
    {
        float blendT = saturate(mad(saturate(vigWeight), r050.y, r050.x));
        float3 blurRGB = blurTex.Sample(s1, uv).rgb;
        color = mad(blurRGB - color, blendT, color);
    }

    // Pre-exposure scale (table A + 0x80) and scene luminance.
    const float expScale = asfloat(expBuf.Load(raw_shift(2u)));
    color = finite_hdr(color * expScale);

    const float luma = mad(0.07209999859333038330078125f, color.b,
                           mad(0.2125000059604644775390625f, color.r,
                               0.7153999805450439453125f * color.g));

    // Apply vignette color tint.
    [branch]
    if (asuint(r260.w) != 0u)
    {
        color = mad(mad(r260.xyz, color, -color), vigWeight, color);
    }

    // Blue-noise 2D array (table A + 0x2a0) & temporal slice (table A + 0xc0, +0x5f0).
    // Sample (ix, iy) ONCE here and reuse for both bloom jitter and final output dither.
    const uint noiseLayer = frmBuf.Load(1520u + raw_shift(1u)) & 31u;
    const uint ix = uint(inp.svPos.x) & 63u;
    const uint iy = uint(inp.svPos.y) & 63u;
    const float noiseA = mad(noiseTex.Load(int4(ix, iy, noiseLayer, 0)).x, 2.0f, -1.0f);

    // Tonemapping path: 3D-LUT filmic pipeline vs legacy analytic curve.
    const float4 r510 = c[81]; // 0x510: .y = useTonemap3D, .w = power curve exponent
    const bool useTonemap3D = (asuint(r510.y) != 0u);

    [branch]
    if (useTonemap3D)
    {
        // Local exposure bilateral grid (row 0x3c0).
        float localExp = 1.0f;
        float4 r3c0 = c[60];
        [branch]
        if (asuint(r3c0.x) != 0u)
        {
            float4 t40 = lutParamTex.Load(int3(4, 0, 0));
            const float EPS8 = 9.9999999392252902907785028219223e-09f;
            float logExp  = log2(inp.tc0.z);
            float logLuma = log2(EPS8 + luma);
            float logMin  = log2(EPS8 + t40.y);
            float logMax  = log2(EPS8 + t40.z);
            float logSum  = logExp + logLuma;
            float gridZ   = mad(0.96875f * (logLuma - logMin), rcp(max(EPS8, logMax - logMin)), 0.015625f);

            float2 grid = gridTex.Sample(s1, float3(uv, gridZ)).xy;
            float avgLog = avgTex.Sample(s1, uv).x;

            float bilat = (grid.y < 0.001000000047497451305389404296875f) ? avgLog : (grid.x * rcp(grid.y));
            float baseLog = mad(c[61].x, avgLog - bilat, bilat + logExp);
            float t1 = 2.4739310741424560546875f + baseLog;
            localExp = exp2(mad((t1 > 0.0f) ? r3c0.z : r3c0.y, t1,
                                mad(r3c0.w, logSum - baseLog, -2.4739310741424560546875f - logSum)));
        }

        // Bloom composite with blue-noise UV jitter.
        float2 r040 = c[4].xy;
        float3 r520 = c[82].xyz;

        float2 jitterScale = camera[4].xy;
        float noiseB = mad(noiseTex.Load(int4(iy, ix, noiseLayer, 0)).x, 2.0f, -1.0f);
        float2 bloomUV = mad(jitterScale * r040.y, float2(noiseA, noiseB), uv);

        float3 bloomRGB = finite_bloom(bloomTex.Sample(s2, bloomUV).rgb);

        color = mad(r040.x, expScale * bloomRGB, localExp * color);
        color = finite_hdr(max(color * inp.tc0.z, 0.0f));

        // Optional pivot power curve (r520.y != 0).
        [branch]
        if (asuint(r520.y) != 0u)
        {
            float p = r510.w;
            [branch]
            if (p == 0.0f)
            {
                color = r520.xxx;
            }
            else
            {
                color = r520.x * exp2(p * log2(color * rcp(r520.x)));
            }
        }

        // Optional per-channel 1D pre-tonemap LUT (row 0x500).
        float3 r500 = c[80].xyz;
        [branch]
        if (asuint(r500.x) != 0u)
        {
            float4 r530 = c[83];
            float2 r540 = c[84].xy;
            color.r = eval_lut1d(color.r, r530, r540, r500.yz);
            color.g = eval_lut1d(color.g, r530, r540, r500.yz);
            color.b = eval_lut1d(color.b, r530, r540, r500.yz);
        }

        // Primary 3D color-grading LUT (table B + 0x240).
        float3 lutInput = select(isfinite(color), color, 0.0f);
        precise float3 lutLogInput = lutInput + 0.00310505204834043979644775390625f;
        // The sanitized input is finite. Adding this bias cannot overflow
        // even at FLT_MAX, and cancellation near -bias leaves either zero
        // or at least one bias ULP (2^-32). Positive inputs have finite logs.
        float3 lutLog = select(lutLogInput > 0.0f, log2(lutLogInput), -126.0f);
        float3 lutCoord1 = mad(0.069264076650142669677734375f,
                               lutLog,
                               0.5922052860260009765625f);
        color = lut3d1.SampleLevel(s1, lutCoord1, 0.0f).rgb;

        // Optional depth-graded secondary & tertiary 3D LUTs (table B + 0x60).
        const uint toneShift = raw_shift(0u);
        [branch]
        if (int(toneBuf.Load(toneShift)) >= 1)
        {
            // Linear depth is exclusively used inside this branch.
            float2 depthProj = c[0].zw;
            float rawDepth = depthTex.SampleLevel(s0, uv, 0.0f).x;
            float linDepth = depthProj.x * rcp((depthProj.y + 1.0f) - rawDepth);

            float3 lut2 = lut3d2.SampleLevel(s1, mad(0.96969699859619140625f, color, 0.01515151560306549072265625f), 0.0f).rgb;

            float4 toneFirst  = asfloat(toneBuf.Load4(16u + toneShift));
            float4 toneSecond = asfloat(toneBuf.Load4(32u + toneShift));

            float w1 = saturate(((linDepth < toneFirst.z)
                                 ? saturate((linDepth - toneFirst.x) * toneFirst.y)
                                 : saturate(mad(-toneFirst.w, linDepth - toneFirst.z, 1.0f)))
                                + toneSecond.x);
            color = mad(lut2 - color, w1, color);

            float3 maskRGB = maskTex.Sample(s1, uv).rgb;
            float maskLuma = mad(0.072200000286102294921875f, maskRGB.b,
                                 mad(0.2125999927520751953125f, maskRGB.r,
                                     0.715200006961822509765625f * maskRGB.g));
            float3 lut3 = lut3d3.SampleLevel(s1, mad(0.96969699859619140625f, color, 0.01515151560306549072265625f), 0.0f).rgb;

            float2 toneTail   = asfloat(toneBuf.Load2(48u + toneShift));
            float w2 = saturate(((linDepth < toneSecond.w)
                                 ? saturate((linDepth - toneSecond.y) * toneSecond.z)
                                 : saturate(mad(-toneTail.x, linDepth - toneSecond.w, 1.0f)))
                                + toneTail.y);
            color = mad((lut3 - color) * w2, maskLuma, color);
        }

        // Final display 3D LUT (table B + 0x3e0).
        float invDim   = rcp(r520.z);
        float lutScale = (r520.z - 1.0f) * invDim;
        float lutBias  = 0.5f * invDim;
        float3 lutCoordF = mad(lutScale,
                               mad(0.071428574621677398681640625f,
                                   log2(mad(0.180000007152557373046875f,
                                            exp2(14.0f * (color - 0.4183773100376129150390625f)),
                                            1.0000000116860974230803549289703e-07f)),
                                   0.59508669376373291015625f),
                               lutBias);
        color = lut3dF.SampleLevel(s1, lutCoordF, 0.0f).rgb;
    }
    else
    {
        // Legacy auto-exposure computation (sunk here since autoExp is only used in !useTonemap3D).
        bool useAutoExpLut = (asuint(c[65].x) != 0u);
        float2 expWeights;
        [branch]
        if (useAutoExpLut)
        {
            expWeights = expWeightBuf.Load(0u).xy;
        }
        else
        {
            expWeights = c[62].zw; // row 0x3e0 .zw
        }
        expWeights = saturate(expWeights);

        float autoExp = inp.tc0.z;
        [branch]
        if ((asuint(expWeights.x) | asuint(expWeights.y)) != 0u)
        {
            float3 avgRGB = blurAvgTex.Sample(s1, uv).rgb * expScale;
            float avgLuma = mad(0.07209999859333038330078125f, avgRGB.b,
                                mad(0.2125000059604644775390625f, avgRGB.r,
                                    0.7153999805450439453125f * avgRGB.g));
            float2 r430yz = c[67].yz;
            avgLuma = med3(avgLuma, r430yz.x, r430yz.y);

            float logAvg;
            float logPix;
            [branch]
            if (useAutoExpLut)
            {
                float4 r400 = c[64];
                float logA = log2(r400.x * rcp(max(9.9999999747524270787835121154785e-07f, avgLuma)));
                float logP = log2(r400.x * rcp(max(9.9999999747524270787835121154785e-07f, luma)));
                [branch]
                if (asuint(r400.w) == 0u)
                {
                    float4 r3f0 = c[63];
                    float invRange = rcp(r3f0.y - r3f0.x);
                    float lutA = med3(lut1c0.SampleLevel(s1, (med3(logA, r3f0.x, r3f0.y) - r3f0.x) * invRange, 0.0f).x, r3f0.z, r3f0.w);
                    float lutP = med3(lut1c0.SampleLevel(s1, (med3(logP, r3f0.x, r3f0.y) - r3f0.x) * invRange, 0.0f).x, r3f0.z, r3f0.w);
                    logAvg = mad(r400.y, lutA, logA);
                    logPix = mad(r400.y, lutP, logP);
                }
                else
                {
                    logAvg = mad(r400.y, r400.z, logA);
                    logPix = mad(r400.y, r400.z, logP);
                }
            }
            else
            {
                float4 r380 = c[56];
                float  r390 = c[57].x;
                logAvg = mad(r380.y, 0.693147182464599609375f * log2(r380.w + avgLuma), r380.z + mad(r390, avgLuma, -10.0f));
                logPix = mad(r380.y, 0.693147182464599609375f * log2(r380.w + luma),    r380.z + mad(r390, luma,    -10.0f));
            }

            float4 r420 = c[66];
            float lo = min(r420.x, r420.y);
            float hi = max(r420.x, r420.y);
            float cA = clamp(logAvg, lo, hi);
            cA = clamp(r420.z + mad(r420.w, cA, cA), lo, hi);
            float e1 = mad(expWeights.x, cA - inp.tc1, inp.tc1);
            float cP = clamp(logPix, lo, hi);
            cP = clamp(r420.z + mad(r420.w, cP, cP), lo, hi);
            autoExp = exp2(mad(expWeights.y, cP - e1, e1));
        }

        // Legacy rational filmic curve (table B + 0x20).
        float3 b0 = filmBuf.Load(0u).xyz;
        float4 b1 = filmBuf.Load(1u);
        float3 c = max(color * autoExp, 0.0f);
        float3 num = mad(mad(c, b0.x, b1.x), c, b1.y);
        float3 den = mad(mad(c, b0.x, b0.y), c, b1.z);
        color = saturate(mad(num, rcp(den), -b1.w) * b0.z);
    }

    // Secondary vignette / color overlay (row 0x220).
    const float4 r220 = c[34];
    [branch]
    if (asuint(r220.w) != 0u)
    {
        float4 r210 = c[33];
        float4 r230 = c[35];
        float4 r240 = c[36];
        float2 d = uv - r210.xy;
        float vx = r210.z * mad(r230.y, d.y, r230.x * d.x);
        float vy = r210.w * mad(r230.w, d.y, r230.z * d.x);
        float rad = saturate(mad(vx, vx, mad(vy, vy, -r240.x)) * r240.w);

        float vigW = r220.w * vigTex.Sample(s1, rad).w;

        [branch]
        if (r240.z > 1.0f)
        {
            float3 c = color * rcp(r240.z + color);
            c = mad(clamp(r220.xyz, 0.0f, 0.5f) - c, vigW, c);
            color = (r240.z * c) * rcp(max(9.9999999747524270787835121154785e-07f, 1.0f - c));
        }
        else
        {
            color = mad(r220.xyz - color, vigW, color);
        }
    }

    // Output transfer CBV (table B + 0x500): optional sRGB encode when !useTonemap3D, plus SDR clamp flag at +0x0c.
    [branch]
    if (!useTonemap3D)
    {
        // Bytes +44..+59: .x = linSlope (0x2c), .y = gammaExp (0x30), .z = gammaScale (0x34), .w = gammaBias (0x38).
        const float4 srgb = float4(display[2].w, display[3].xyz);
        float3 linPart = srgb.x * color;
        float3 powPart = mad(exp2(srgb.y * log2(color)), srgb.z, -srgb.w);
        color = select(color < 0.003130800090730190277099609375f, linPart, powPart);
    }

    // Scotopic / low-light desaturation tint (rows 0x450, 0x460).
    const float lumaTerm = 0.039999999105930328369140625f * rcp(0.039999999105930328369140625f + luma);
    const float2 r460 = c[70].xy;
    const float scotW = saturate(mad(lumaTerm, r460.x, r460.y));
    [branch]
    if (scotW > 0.0f)
    {
        const float4 r450 = c[69];
        float lmsX = mad(0.1606999933719635009765625f, color.b,
                         mad(0.324400007724761962890625f, color.g, 0.514900028705596923828125f * color.r));
        float lmsY = max(mad(0.06419999897480010986328125f, color.b,
                             mad(0.67040002346038818359375f, color.g, 0.265399992465972900390625f * color.r)), 0.0f);
        float lmsZ = max(mad(0.85039997100830078125f, color.b,
                             mad(0.1247999966144561767578125f, color.g, 0.02480000071227550506591796875f * color.r)), 0.0f);
        float scotS = r450.w * (mad(mad(lmsZ + lmsY, rcp(max(0.00999999977648258209228515625f, lmsX)), 1.0f),
                                    1.33000004291534423828125f, -1.67999994754791259765625f) * lmsY);
        color = mad(mad(scotS, r450.xyz, -color), scotW, color);
    }

    // Optional lens / overlay texture blend (row 0x480 / 0x490, table B + 0x420).
    const float4 r480 = c[72];
    [branch]
    if (asuint(r480.w) != 0u)
    {
        float4 r490 = c[73];
        float2 dUV = uv - 0.5f;
        float invY = rcp(mad(r490.y - r490.x, uv.x, r490.x));
        float invX = rcp(mad(r490.z - r490.w, uv.y, r490.w));
        float2 ovUV = float2(mad(r480.z * dUV.x, invX, 0.5f - r480.x),
                             mad(r480.z * dUV.y, invY, 0.5f - r480.y));
        float3 ovRGB = ovTex.Sample(s1, ovUV).rgb;
        color = mad(r480.w, ovRGB - color, color);
    }

    // Output luminance, blue-noise dither (reusing noiseA), and SDR saturate.
    const float3 r180 = c[24].xyz;
    const float outLuma = mad(0.07209999859333038330078125f, color.b,
                              mad(0.2125000059604644775390625f, color.r,
                                  0.7153999805450439453125f * color.g));
    const bool isSDR = (asuint(display[0].w) == 0u);

    [branch]
    if (isSDR)
    {
        return float4(saturate(mad(r180, noiseA, color)), saturate(outLuma));
    }
    else
    {
        float triNoise = (1.0f - sqrt(1.0f - abs(noiseA))) * sign(noiseA);
        return float4(mad(r180, triNoise, color), outLuma);
    }
}
