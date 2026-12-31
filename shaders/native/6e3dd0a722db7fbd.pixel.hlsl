// 6e3dd0a722db7fbd, pixel. Deferred G-buffer update with quad-based texture gradients.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 6e3dd0a722db7fbd.pixel.dxil shaders/native/6e3dd0a722db7fbd.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 6e3dd0a722db7fbd.quad-mask-pixel.dxil shaders/native/6e3dd0a722db7fbd.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: c46ed00c8333c195
#else
// BINDS: b5b74876f8672744
#endif
// Numeric locals follow the form-0 pixel dump, including the branch joins.

#define GBUFFER_HELPERS_ONLY
#include "6578e6455aa7bedc.pixel.hlsl"

cbuffer Constants129 : register(b129, space1) { float4 cb129[4096]; }
cbuffer Constants128 : register(b128, space1) { float4 cb128[4096]; }
SamplerState samp0 : register(s0);
SamplerState samp1 : register(s1);
SamplerState samp2 : register(s2);
SamplerComparisonState samp3 : register(s3);
SamplerState samp4 : register(s4);
SamplerState samp5 : register(s5);
SamplerState samp6 : register(s6);
ByteAddressBuffer data129 : register(t129, space1);
ByteAddressBuffer data128 : register(t128, space1);
ByteAddressBuffer data130 : register(t130, space1);
Texture2D<uint4> surface13 : register(t13, space2);
Texture2D<float4> surface2 : register(t2, space2);
ByteAddressBuffer records : register(t0, space2);
Texture2D<float4> surface7 : register(t7, space2);
Texture2D<float4> surface16 : register(t16, space2);
Texture2DArray<float4> surface8 : register(t8, space2);
Texture2D<float4> surface5 : register(t5, space2);
Texture2D<float4> surface3 : register(t3, space2);
Texture2D<float4> surface10 : register(t10, space2);
Texture2D<float4> surface9 : register(t9, space2);
Texture2D<float4> surface11 : register(t11, space2);
Texture2D<float4> surface6 : register(t6, space2);
Texture2D<float4> surface4 : register(t4, space2);
Texture2D<float4> surface14 : register(t14, space2);
Texture2D<float4> surface15 : register(t15, space2);
Texture2D<float4> surface12 : register(t12, space2);
Texture2D<float4> surface1 : register(t1, space2);
RWTexture2D<float4> gbuffer3 : register(u3, space2);
RWTexture2D<float4> gbuffer0 : register(u0, space2);
RWTexture2D<float4> gbuffer1 : register(u1, space2);
RWTexture2D<float4> gbuffer2 : register(u2, space2);
RWTexture2D<float4> gbuffer4 : register(u4, space2);
RWTexture2D<float4> gbuffer5 : register(u5, space2);

#ifndef QUAD_MASK
[earlydepthstencil]
#endif
void main(float4 position : SV_Position)
{
    const uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    const uint zero = root[2].w;
    const uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    clip(select((root[2 + zero].z & (1u << lane)) == 0, -1.0f, 1.0f));
    const uint shifts = root[3 + zero].x;
#else
    const uint zero = root[2].z;
    const uint shifts = root[2 + zero].w;
#endif

    float2 pixelCoord = float2(pixel);
    float2 pixelCenter = pixelCoord + 0.5f;

    // Surface data, depth and the frame transforms.
    float4 baseColor = gbuffer3[pixel];
    uint4 packedData = surface13.Load(int3(pixel, 0));
    float4 depthSample = surface2.Load(int3(pixel, 0));
    uint v37 = shifts >> 28u;
    uint streamShift = v37 & 12u;
    float2 v40 = records.Load<float2>(1208u + streamShift);
    uint frameShift = shifts & 12u;
    float3 v47 = data129.Load<float3>(40u + frameShift);
    float4 v52 = data129.Load<float4>(68u + frameShift);
    float4 v58 = data129.Load<float4>(8u + frameShift);
    float4 v64 = data129.Load<float4>(24u + frameShift);
    float v71 = v52.w * pixelCenter.y;
    float v73 = v58.y + 1.0f;
    float v74 = mad(v71, -2.0f, 1.0f);
    float v75 = mad((v52.z * pixelCenter.x), 2.0f, -1.0f);
    float v82 = v64.w + mad(v64.y, v75, (v64.z * v74));
    float v83 = v64.x + mad(v58.z, v75, (v58.w * v74));
    float v84 = v47.z + mad(v47.x, v75, (v47.y * v74));
    float v88 = rsqrt(mad(v84, v84, mad(v83, v83, (v82 * v82))));
    float v90 = v73 - depthSample.x;
    precise float v92 = rcp(v90);
    float4 tint = records.Load<float4>((1080u + (112u & (packedData.y << 4u))) + streamShift);
    precise float v100 = v58.x * v92;
    const float3 linearRGB = toLinear(baseColor.rgb);

    // Decode the packed material class before shading.
    uint alphaByte = uint(255.0f * baseColor.w);
    uint materialClass = 31u & alphaByte;
    uint waveLane = WaveGetLaneIndex();
    uint lane1 = QuadReadLaneAt(waveLane, 1);
    uint lane2 = QuadReadLaneAt(waveLane, 2);
    uint lane3 = QuadReadLaneAt(waveLane, 3);
    uint quadLane = lane3 == waveLane ? 3u : lane2 == waveLane ? 2u : lane1 == waveLane ? 1u : 0u;

    const uint flags = materialFlags[materialClass];
    float4 normalData = gbuffer0[pixel];
    precise float3 tinted = tint.w * (tint.xyz - linearRGB) + linearRGB;
    float3 normal = unpackNormal(normalData.yzw);
    float v305, v306;
    if (0u == (8192u & flags)) {
        float v293 = records.Load<float>(308u + (v37 & 12u));
        float4 materialData = gbuffer1[pixel];
        float v300 = mad(materialData.x, 2.0f, -1.0f);
        v305 = ((abs(v300) * v300) * (5.759042f * (v293 * 0.5f)));
        v306 = materialData.y;
    } else {
        v305 = 0.0f;
        v306 = 0.0f;
    }
    float4 v311 = gbuffer2[pixel];
    float v319 = (v311.x * v311.x) * mad(-v311.x, v311.x, 2.0f);
    bool v320 = 44u != (44u & flags);
    float v328 = v320 ? ((v311.y * v311.y) * mad(-v311.y, v311.y, 2.0f)) : v319;
    float v330 = v320 ? ((v311.z * v311.z) * mad(-v311.z, v311.z, 2.0f)) : v319;
    float v351, v352, v353, v354, v355, v356;
    uint v350, v357;
    if (v40.x > 0.0f) {
        float v336 = saturate((tinted.x + v319));
        float v338 = saturate((1.0f - v40.x));
        float v340 = saturate((tinted.y + v328));
        float v342 = saturate((tinted.z + v330));
        v350 = 1u;
        v351 = (v40.x * v340);
        v352 = (v40.x * v342);
        v353 = (v40.x * v336);
        v354 = (v338 * v340);
        v355 = (v338 * v336);
        v356 = (v338 * v342);
        v357 = 1u;
    } else {
        uint v333 = (0.0f < tint.w) ? 1u : 0u;
        v350 = 0u;
        v351 = v328;
        v352 = v330;
        v353 = v319;
        v354 = tinted.y;
        v355 = tinted.x;
        v356 = tinted.z;
        v357 = v333;
    }
    float v358 = -v88;
    precise float v359 = v83 * v358;
    precise float v360 = v82 * v358;
    precise float v361 = v84 * v358;
    bool v364 = v40.y > 0.0f;
    float v367 = 3.0f * v305;
    float v368 = saturate(v306);
    float v369 = -0.02f + v368;
    uint v370 = shifts & 3u;
    uint v371 = v370 << 2u;
    uint v373 = data128.Load<uint>(504u + v371);
    uint v375 = v37 & 12u;
    float2 v377 = records.Load<float2>(304u + v375);
    uint v381 = data128.Load<uint>(376u + v371);
    float v386 = v377.y * 0.5f;
    float v387 = v377.y * -0.5f;
    float v388 = f16tof32(v381);
    precise float v389 = rcp((v377.x * 0.5f));
    precise float v390 = 0.50392157f - f16tof32((v373 >> 16u));
    precise float v395 = -0.02f + v390;
    precise float v396 = 1.0f - v390;
    precise float v400 = rcp(v395);
    uint v401 = asuint(v400);
    precise float v403 = (-max((-max(min(v367, v387), min(max(v367, v387), v386))), 0.0f)) * v389;
    precise float v405 = rcp(v396);
    uint v406 = asuint(v405);
    float v407 = 1.25f * (v403 + 1.0f);
    uint v411 = isinf(v400) ? (0x7fffffffu & v401) : v401;
    float v414 = v369 * asfloat(v411);
    uint v415 = isinf(v405) ? (0x7fffffffu & v406) : v406;
    float v417 = (v368 - v390) * asfloat(v415);
    float v548, v549, v550;
    uint v547;
    if (v364) {
        float v430 = saturate(mad(normal.z, v361, mad(normal.x, v359, (normal.y * v360))));
        float v433 = 1.0f - v430;
        float v436 = data128.Load<float>(324u + (v370 << 2u));
        float v439 = records.Load<float>(1216u + v375);
        float v442 = v433 * v433;
        float v444 = v442 * v442;
        float v445 = sqrt(max(0.0f, mad(-0.82644624f, mad(-v430, v430, 1.0f), 1.0f)));
        float v447 = mad(2.25f, saturate((1.0f - normalData.x)), (2.25f * v439));
        float v448 = 1.0f - v445;
        float v450 = v448 * v448;
        float v452 = 0.33333334f * (v447 * v445);
        float v454 = v448 * (v450 * v450);
        float v455 = mad((1.0f - v353), v454, v353);
        float v456 = mad((1.0f - v351), v454, v351);
        float v457 = mad((1.0f - v352), v454, v352);
        float v461 = mad(0.002267575f, mad(-v433, v444, 1.0f), (v433 * v444));
        precise float v462 = rcp(v436);
        float v464 = sqrt((v461 * v455));
        precise float v465 = (0.33333334f * v447) * v462;
        float v466 = saturate(v465);
        float v467 = -v461;
        float v469 = 1.0f - v461;
        precise float v470 = rcp(mad(v467, v455, 1.0f));
        float v471 = v469 * v469;
        precise float v473 = (v455 * v471) * v470;
        float4 v476 = surface7.SampleLevel(samp0, float2(v452, 0.0f), 0.0f);
        float v480 = v464 * (v473 - v469);
        float v482 = mad(v476.x, 2.0f, -1.0f);
        float v483 = mad(v476.y, 2.0f, -1.0f);
        float v484 = mad(v476.z, 2.0f, -1.0f);
        float4 v485 = surface7.SampleLevel(samp0, float2(v452, 1.0f), 0.0f);
        float v492 = mad(v485.x, 2.0f, -1.0f);
        float v493 = mad(v485.y, 2.0f, -1.0f);
        float v494 = mad(v485.z, 2.0f, -1.0f);
        float v497 = mad((v464 * v480), (v492 + v492), mad(v480, (v482 + v482), (v473 + v461)));
        precise float v499 = rcp(mad(v467, v456, 1.0f));
        precise float v500 = (v456 * v471) * v499;
        float v505 = sqrt((v461 * v456));
        float v506 = v505 * (v500 - v469);
        float v509 = mad((v505 * v506), (v493 + v493), mad(v506, (v483 + v483), (v500 + v461)));
        precise float v513 = rcp(mad(v467, v457, 1.0f));
        float v514 = sqrt((v461 * v457));
        precise float v515 = (v457 * v471) * v513;
        float v518 = v514 * (v515 - v469);
        float v525 = mad((v514 * v518), (v494 + v494), mad(v518, (v484 + v484), (v515 + v461)));
        float v539 = v40.y * (v466 * (v466 * mad(-2.0f, v466, 3.0f)));
        float v540 = saturate(mad(1.0093968f, v525, mad(-0.0146949f, v509, (0.0052982f * v497)))) - v352;
        float v541 = saturate(mad(-0.4706338f, v525, mad(-0.9000405f, v509, (2.3706744f * v497)))) - v353;
        float v542 = saturate(mad(0.0885814f, v525, mad(1.4253036f, v509, (-0.513885f * v497)))) - v351;
        v547 = 1u;
        v548 = mad(v542, v539, v351);
        v549 = mad(v540, v539, v352);
        v550 = mad(v541, v539, v353);
    } else {
        v547 = v350;
        v548 = v351;
        v549 = v352;
        v550 = v353;
    }
    float v554 = saturate(v414);
    uint v555 = 3u & packedData.y;
    uint v556 = 7u & packedData.y;
    uint v562 = asuint(v311.w);
    float v563 = saturate((v554 * mad(saturate(v407), (1.0f - v388), v388)));
    bool v566 = and((0u == (136u & packedData.y)), (and((1u != v555), (3u != v556))));
    float v629, v630;
    uint v627, v628;
    if (or((0.02f < v563), v566)) {
        uint v570 = 1u & flags;
        bool v574 = and((0u != (0x10002u & flags)), (1u == v570));
        uint v577 = uint((255.0f * v311.w));
        float v579 = float((15u & v577));
        float v580 = v574 ? v579 : asfloat(v570);
        uint v581 = v574 ? 0u : v570;
        float v583 = v574 ? (0.06666667f * v579) : 0.0f;
        if (v574) {
            v627 = flags;
            v628 = v581;
            v629 = 0.0f;
            v630 = v583;
        } else {
            if (0u != asuint(v580)) {
                v627 = flags;
                v628 = 0u;
                v629 = 0.0f;
                v630 = v311.w;
            } else {
                uint v588 = 0x21010u & flags;
                bool v589 = 0x21010u == v588;
                float v594 = v589 ? (0.06666667f * float(((v577 >> 4u) & 15u))) : asfloat(v588);
                float v623;
                uint v621, v622;
                if (v589) {
                    v621 = flags;
                    v622 = asuint(v594);
                    v623 = 0.0f;
                } else {
                    if (or((32832u == (32832u & flags)), (0u != (29184u & flags)))) {
                        v621 = flags;
                        v622 = 0u;
                        v623 = 0.0f;
                    } else {
                        if (0u != (144u & flags)) {
                            v621 = flags;
                            v622 = v562;
                            v623 = 0.0f;
                        } else {
                            bool v605 = 0u == flags;
                            float v611 = v605 ? 0.0f : max(0.0f, v311.w);
                            float v613 = v605 ? mad(v311.w, 2.0f, -1.0f) : 0.0f;
                            uint v615 = (and((!v605), (0.0f < v311.w))) ? (16u | flags) : flags;
                            v621 = v615;
                            v622 = asuint(v611);
                            v623 = v613;
                        }
                    }
                }
                v627 = v621;
                v628 = v622;
                v629 = v623;
                v630 = 0.0f;
            }
        }
    } else {
        v627 = flags;
        v628 = 0u;
        v629 = 0.0f;
        v630 = 0.0f;
    }
    float4 v632 = cb129[(12u + zero)];
    float v635 = v83 * v100;
    float v636 = v82 * v100;
    float v639 = v635 - v632.x;
    float v640 = v636 - v632.y;
    float v644 = mad(-normal.y, v630, normal.y);
    float v646 = mad(-normal.x, v630, normal.x);
    float v648 = mad(-normal.z, v630, normal.z);
    uint v649 = 72u & packedData.y;
    bool v651 = 0u == v649;
    float v655 = rsqrt(max(mad(v648, v648, mad(v646, v646, (v644 * v644))), 1.1754944e-38f));
    float v656 = v644 * v655;
    float v657 = v646 * v655;
    float v658 = v648 * v655;
    float v681;
    uint v682;
    if (v651) {
        float4 v664 = surface16.Load(int3(pixel, 0));
        float v676;
        if (0.0f < v664.x) {
            float4 v671 = surface8.SampleLevel(samp1, float3((3.0f * v639), (3.0f * v640), 0.0f), 0.0f);
            v676 = saturate(mad(v664.x, v671.x, v664.x));
        } else {
            v676 = 0.0f;
        }
        v681 = max(v563, v676);
        v682 = asuint(max(v554, v676));
    } else {
        v681 = v563;
        v682 = asuint(v554);
    }
    float v684 = v84 * v100;
    float v685 = v684 - v632.z;
    uint v686 = asuint(normal.y);
    uint v687 = asuint(normal.z);
    bool v688 = 0.02f < v681;
    float v2436, v2437, v2438, v2439, v2440, v2441, v2442, v2443;
    uint v2444, v2445, v2446;
    if (v688) {
        float v691 = float(pixel.x);
        uint v694 = asuint(v691);
        uint v695 = asuint((0.5f + v691));
        uint v696 = asuint(v47.z);
        uint v697 = asuint(v64.x);
        uint v698 = asuint(v100);
        uint v699 = asuint(v636);
        uint v700 = asuint(v684);
        uint v702 = asuint(v390);
        float3 v709 = data128.Load<float3>(432u + ((shifts & 3u) << 2u));
        uint v713 = asuint(v709.z);
        precise float v714 = v709.x - v709.y;
        precise float v715 = rcp(v714);
        uint v716 = asuint(v715);
        uint v719 = isinf(v715) ? (0x7fffffffu & v716) : v716;
        precise float v726 = 0.04f * f16tof32(v713);
        precise float v727 = v726 + -0.04f;
        precise float v728 = rcp(v727);
        uint v729 = asuint(v728);
        uint v732 = isinf(v728) ? (0x7fffffffu & v729) : v729;
        float v736 = 1.0f - saturate(((-0.04f + max(max(v550, v548), v549)) * asfloat(v732)));
        float v737 = v736 * saturate((((1.0f - normalData.x) - v709.y) * asfloat(v719)));
        bool v741 = 2u > (0xfffffffdu + v556);
        float v743 = asfloat(v628);
        float v747 = mad(saturate((v743 + v743)), -v737, v737);
        float v748 = (and(v741, (1u == ((v627 >> 4u) & 1u)))) ? v747 : v737;
        bool v755 = and((1u == (1u & v627)), (0.0f < v630));
        float v757 = (or((0u != (9216u & v627)), v755)) ? 0.0f : v748;
        bool v758 = 1u == ((v627 >> 3u) & 1u);
        float v759 = v758 ? 1.0f : v757;
        float v761 = saturate((v629 + v759));
        bool v762 = 2u == v556;
        float v1099, v1100, v1101, v1102, v1103, v1104, v1105, v1110;
        float v1111, v1115, v1116, v1121;
        uint v1106, v1107, v1108, v1109, v1112, v1113, v1114, v1117;
        uint v1118, v1119, v1120, v1122, v1123;
        if (v762) {
            float v1076, v1077, v1078, v1079, v1080, v1081, v1082, v1087;
            float v1088, v1092, v1093;
            uint v1083, v1084, v1085, v1086, v1089, v1090, v1091, v1094;
            uint v1095, v1096, v1097;
            if (!(0.0f >= v306)) {
                float v769 = float(pixel.x);
                uint v771 = asuint(v635);
                uint v773 = uint(v769);
                uint v774 = uint(pixelCoord.y);
                float v775 = v52.z * v769;
                uint v776 = asuint(v775);
                float v777 = v52.w * pixelCoord.y;
                uint v778 = asuint(v777);

                // Use quad neighbors to compute the surface gradients.
                uint v781 = QuadReadLaneAt(v776, 0u);
                uint v782 = QuadReadLaneAt(v776, 1u);
                uint v783 = QuadReadLaneAt(v778, 0u);
                uint v784 = QuadReadLaneAt(v778, 1u);
                uint v785 = QuadReadLaneAt(v776, 2u);
                uint v786 = QuadReadLaneAt(v778, 2u);
                float4 v787 = surface2.Load(int3(uint2((1u + v773), v774), 0));
                float4 v789 = surface2.Load(int3(uint2(v773, (1u + v774)), 0));
                float v791 = float(v774);
                float v792 = float(v773);
                float v794 = asfloat(v781);
                float v797 = asfloat(v783);
                uint v804 = QuadReadAcrossX(v700);
                bool v806 = quadLane == 3u;
                bool v807 = or(v806, (quadLane == 1u));
                uint v808 = v807 ? v804 : v700;
                float v809 = mad(v52.w, pixelCoord.y, (asfloat(v784) - v797));
                float v811 = mad(v52.w, pixelCoord.y, (asfloat(v786) - v797));
                float4 v814 = surface5.SampleLevel(samp2, float2(v775, v777), 0.0f);
                float4 v816 = surface5.SampleLevel(samp2, float2(mad(v52.z, v769, (asfloat(v782) - v794)), v809), 0.0f);
                float4 v818 = surface5.SampleLevel(samp2, float2(mad(v52.z, v769, (asfloat(v785) - v794)), v811), 0.0f);
                uint v820 = shifts & 12u;
                float4 v822 = data129.Load<float4>(8u + v820);
                float3 v827 = data129.Load<float3>(24u + v820);
                float v830 = -v52.w;
                uint v837 = QuadReadAcrossX(v771);
                uint v838 = v807 ? v837 : v771;
                float v839 = mad(mad(v830, (0.5f + v791), 1.0f), 2.0f, -1.0f);
                float v840 = mad(mad(v830, (1.5f + v791), 1.0f), 2.0f, -1.0f);
                float v841 = mad(((1.5f + v792) * 2.0f), v52.z, -1.0f);
                float v842 = mad(((v792 + 0.5f) * 2.0f), v52.z, -1.0f);
                precise float v857 = rcp((v73 - v787.x));
                precise float v858 = rcp((v73 - v789.x));
                precise float v859 = v822.x * v857;
                bool v860 = v822.x == 0.0f;
                float v861 = v860 ? 0.0f : v859;
                precise float v862 = v822.x * v858;
                float v863 = v860 ? 0.0f : v862;
                float v864 = -v636;
                float v865 = mad(v861, mad(v827.y, v841, mad(v827.z, v839, v64.w)), v864);
                float v866 = -v635;
                float v867 = mad(v861, mad(v822.z, v841, mad(v822.w, v839, v64.x)), v866);
                float v868 = -v684;
                float v869 = mad(v861, mad(v47.x, v841, mad(v47.y, v839, v47.z)), v868);
                uint v870 = QuadReadAcrossY(v699);
                bool v872 = or(v806, (quadLane == 2u));
                uint v873 = v872 ? v870 : v699;
                float v874 = mad(v863, mad(v827.y, v842, mad(v827.z, v840, v64.w)), v864);
                float v876 = mad(v863, mad(v822.z, v842, mad(v822.w, v840, v64.x)), v866);
                float v877 = mad(v863, mad(v47.x, v842, mad(v47.y, v840, v47.z)), v868);
                float v879 = (v816.y - v814.y) * 2.0f;
                float v883 = (v818.y - v814.y) * 2.0f;
                float v888 = rsqrt(max(mad(v869, v869, mad(v867, v867, (v865 * v865))), 1.1754944e-38f));
                uint v889 = QuadReadAcrossX(v699);
                uint v890 = v807 ? v889 : v699;
                float v892 = rsqrt(max(mad(v877, v877, mad(v876, v876, (v874 * v874))), 1.1754944e-38f));
                uint v893 = v807 ? v699 : v889;
                uint v894 = v872 ? v699 : v870;
                float v895 = v888 * v869;
                float v896 = v888 * v867;
                float v897 = v888 * v865;
                float v898 = v892 * v876;
                float v899 = v892 * v877;
                float v900 = v892 * v874;
                float v904 = mad(v899, v896, (-(v898 * v895)));
                float v907 = mad(v900, v895, (-(v899 * v897)));
                uint v908 = QuadReadAcrossY(v771);
                uint v909 = v872 ? v771 : v908;
                uint v910 = QuadReadAcrossY(v700);
                uint v911 = v872 ? v700 : v910;
                float v914 = mad(v898, v897, (-(v900 * v896)));
                float v917 = asfloat(v894) - asfloat(v873);
                float v921 = rsqrt(max(mad(v914, v914, mad(v907, v907, (v904 * v904))), 1.1754944e-38f));
                uint v922 = v872 ? v908 : v771;
                uint v923 = v807 ? v771 : v837;
                float v924 = v904 * v921;
                float v925 = v907 * v921;
                float v926 = v914 * v921;
                uint v927 = v872 ? v910 : v700;
                uint v928 = v807 ? v700 : v804;
                float v933 = asfloat(v909) - asfloat(v922);
                float v936 = asfloat(v893) - asfloat(v890);
                float v939 = rsqrt(max(mad(v926, v926, mad(v925, v925, (v924 * v924))), 1.1754944e-38f));
                float v942 = asfloat(v911) - asfloat(v927);
                float v945 = asfloat(v928) - asfloat(v808);
                float v946 = v926 * v939;
                float v947 = v924 * v939;
                float v948 = v925 * v939;
                float v951 = v936 * v946;
                float v953 = mad(v942, v948, (-(v933 * v946)));
                float v956 = asfloat(v923) - asfloat(v838);
                float v959 = mad(v917, v946, (-(v942 * v947)));
                float v963 = mad(v933, v947, (-(v917 * v948)));
                float v970 = mad(v945, v963, mad(v956, v959, (v936 * v953)));
                float v977 = mad(v936, v948, (-(v947 * v956)));
                float v982 = mad(v883, mad(v945, v947, -v951), (v879 * v959));
                float v984 = max(1e-08f, abs(v970));
                float v985 = mad(v883, v977, (v879 * v963));
                float v987 = 0.005f * asfloat((0x3f800000u | (0x80000000u & asuint(v970))));
                float v988 = (abs(v970) > 0.0f) ? v987 : 0.0f;
                float v992 = -(v988 * mad(v883, mad(v946, v956, (-(v945 * v948))), (v879 * v953)));
                float v993 = mad(v984, v947, v992);
                float v996 = mad(v984, v948, (-(v988 * v982)));
                float v999 = mad(v984, v946, (-(v988 * v985)));
                float v1004 = rsqrt(mad(v999, v999, mad(v996, v996, (v993 * v993))));
                precise float v1005 = v996 * v1004;
                float v1007 = (v996 == 0.0f) ? 0.0f : v1005;
                precise float v1008 = v993 * v1004;
                float v1010 = (v993 == 0.0f) ? 0.0f : v1008;
                precise float v1011 = v999 * v1004;
                float v1013 = (v999 == 0.0f) ? 0.0f : v1011;
                float v1063, v1064, v1065, v1070, v1071;
                uint v1066, v1067, v1068, v1069;
                if (or((0u != (9344u & v627)), (0.1f >= v761))) {
                    v1063 = v354;
                    v1064 = v355;
                    v1065 = v356;
                    v1066 = asuint(v1004);
                    v1067 = asuint(v984);
                    v1068 = asuint(v982);
                    v1069 = asuint(v977);
                    v1070 = v985;
                    v1071 = v988;
                } else {
                    float v1018 = f16tof32((v713 >> 16u));
                    float v1021 = mad(0.0721f, v356, mad(0.2125f, v355, (0.7154f * v354)));
                    uint v1022 = asuint(v1021);
                    uint v1024 = (shifts & 3u) << 2u;
                    uint v1026 = data128.Load<uint>(444u + v1024);
                    float2 v1029 = data128.Load<float2>(416u + v1024);
                    float v1034 = f16tof32(v1026);
                    precise float v1035 = f16tof32((v1026 >> 16u)) - v1034;
                    float v1036 = v1029.x - v1029.y;
                    float v1039 = 1.0f - v1034;
                    precise float v1040 = rcp(v1035);
                    uint v1041 = asuint(v1040);
                    float v1042 = mad(v1021, v1036, (v1029.y - v1018));
                    float v1044 = mad(v1042, v761, (v1018 + -1.0f));
                    uint v1045 = 0x7fffffffu & v1041;
                    uint v1047 = isinf(v1040) ? v1045 : v1041;
                    float v1051 = (v1039 == 0.0f) ? 0.0f : (asfloat(v1047) * v1039);
                    float v1053 = mad(saturate(v1051), v1044, 1.0f);
                    v1063 = (v1053 * v354);
                    v1064 = (v1053 * v355);
                    v1065 = (v1053 * v356);
                    v1066 = v1022;
                    v1067 = asuint(v1036);
                    v1068 = asuint(v1042);
                    v1069 = v1045;
                    v1070 = v1044;
                    v1071 = v1039;
                }
                v1076 = v1013;
                v1077 = v1007;
                v1078 = v1010;
                v1079 = v1063;
                v1080 = v1064;
                v1081 = v1065;
                v1082 = 1.0f;
                v1083 = v1066;
                v1084 = v1067;
                v1085 = v1068;
                v1086 = v1069;
                v1087 = v1070;
                v1088 = v1071;
                v1089 = asuint(v936);
                v1090 = asuint(v879);
                v1091 = asuint(v987);
                v1092 = v970;
                v1093 = v951;
                v1094 = v893;
                v1095 = v873;
                v1096 = v838;
                v1097 = v808;
            } else {
                v1076 = v658;
                v1077 = v657;
                v1078 = v656;
                v1079 = v354;
                v1080 = v355;
                v1081 = v356;
                v1082 = 0.0f;
                v1083 = packedData.y;
                v1084 = v700;
                v1085 = v699;
                v1086 = v697;
                v1087 = v635;
                v1088 = v64.w;
                v1089 = v696;
                v1090 = v695;
                v1091 = v694;
                v1092 = pixelCoord.y;
                v1093 = v71;
                v1094 = v698;
                v1095 = v555;
                v1096 = v702;
                v1097 = v682;
            }
            v1099 = v1076;
            v1100 = v1077;
            v1101 = v1078;
            v1102 = v1079;
            v1103 = v1080;
            v1104 = v1081;
            v1105 = v1082;
            v1106 = v1083;
            v1107 = v1084;
            v1108 = v1085;
            v1109 = v1086;
            v1110 = v1087;
            v1111 = v1088;
            v1112 = v1089;
            v1113 = v1090;
            v1114 = v1091;
            v1115 = v1092;
            v1116 = v1093;
            v1117 = v1094;
            v1118 = v1095;
            v1119 = v1096;
            v1120 = v1097;
            v1121 = normal.x;
            v1122 = v686;
            v1123 = v687;
        } else {
            v1099 = v658;
            v1100 = v657;
            v1101 = v656;
            v1102 = v354;
            v1103 = v355;
            v1104 = v356;
            v1105 = v759;
            v1106 = packedData.y;
            v1107 = v700;
            v1108 = v699;
            v1109 = v697;
            v1110 = v635;
            v1111 = v64.w;
            v1112 = v696;
            v1113 = v695;
            v1114 = v694;
            v1115 = pixelCoord.y;
            v1116 = v71;
            v1117 = v698;
            v1118 = v555;
            v1119 = v702;
            v1120 = v682;
            v1121 = v761;
            v1122 = v732;
            v1123 = (8u & v627);
        }
        if (v762) {
            v2436 = v1099;
            v2437 = v1100;
            v2438 = v1101;
            v2439 = v1102;
            v2440 = v1103;
            v2441 = v1104;
            v2442 = v1105;
            v2443 = v1121;
            v2444 = v1122;
            v2445 = v1123;
            v2446 = 0u;
        } else {
            float v1125 = 1.0f - v388;
            float v1129 = mad(v1099, v361, mad(v1100, v359, (v1101 * v360))) * v305;
            uint v1131 = (shifts & 3u) << 2u;
            uint v1133 = data128.Load<uint>(380u + v1131);
            float v1138 = max(min(v1129, v387), min(max(v1129, v387), v386));
            float v1139 = asfloat(v1108);
            float v1142 = asfloat(v1107);
            float v1145 = f16tof32((v1133 >> 16u));
            precise float v1146 = v1145 * v1145;
            float v1149 = f16tof32(v1133);
            precise float v1152 = rcp(mad(v1149, v1149, -v1146));
            uint v1153 = asuint(v1152);
            uint v1156 = isinf(v1152) ? (0x7fffffffu & v1153) : v1153;
            float v1158 = -asfloat(v1156);
            float v1159 = mad(v1158, mad(-v1145, v1145, mad(v1142, v1142, mad(v1110, v1110, (v1139 * v1139)))), 1.0f);
            float v1166 = 1.25f * mad((-max(0.0f, (v1138 * (-saturate(v1159))))), v389, 1.0f);
            float v1167 = saturate(v1166);
            float v1169 = asfloat(v1120);
            uint v1172 = asuint(saturate((mad(v1125, v1167, v388) * v1169)));
            bool v1173 = 1u == v1118;
            float v1291, v1295;
            uint v1292, v1293, v1294, v1296, v1297, v1298;
            if (v1173) {
                uint v1177 = 128u & v627;
                bool v1178 = 0u == v1177;
                uint v1282, v1283, v1284, v1285;
                if (v1178) {
                    uint v1181 = 1024u & v627;
                    uint v1277, v1278, v1279, v1280;
                    if (0u == v1181) {
                        uint v1185 = 8192u & v627;
                        bool v1186 = 0u == v1185;
                        uint v1259, v1260, v1261, v1262;
                        if (v1186) {
                            uint v1189 = 44u & v627;
                            bool v1190 = 44u == v1189;
                            float v1192 = saturate((1.428571f * v1169));
                            float v1196 = mad(mad(v1192, 0.36f, -0.9f), v1192, 1.5f);
                            float v1197 = v1190 ? v1196 : asfloat(v1181);
                            float v1199 = asfloat(v1119);
                            float v1201 = v1190 ? ((v1196 * v1192) * v1199) : asfloat(v1189);
                            uint v1254, v1255, v1256, v1257;
                            if (v1190) {
                                v1254 = asuint(v1201);
                                v1255 = asuint(v1197);
                                v1256 = v1107;
                                v1257 = v1108;
                            } else {
                                uint v1203 = v758 ? v1172 : v1120;
                                float v1205 = saturate(asfloat(v1203));
                                float v1207 = mad(mad(v1205, 0.07f, 0.06f), v1205, 0.27f);
                                float v1208 = v1207 * v1205;
                                bool v1209 = 0u == v1123;
                                float v1243;
                                uint v1244, v1245, v1246;
                                if (v1209) {
                                    float2 v1214 = data128.Load<float2>(424u + v1131);
                                    uint v1218 = data128.Load<uint>(448u + v1131);
                                    float v1223 = f16tof32(v1218);
                                    precise float v1224 = f16tof32((v1218 >> 16u)) - v1223;
                                    float v1225 = v1208 - v1223;
                                    float v1226 = mad((v1214.y - v1214.x), v1121, v1214.x);
                                    precise float v1228 = rcp(v1224);
                                    uint v1229 = asuint(v1228);
                                    uint v1230 = 0x7fffffffu & v1229;
                                    uint v1232 = isinf(v1228) ? v1230 : v1229;
                                    float v1236 = (v1225 == 0.0f) ? 0.0f : (asfloat(v1232) * v1225);
                                    v1243 = max(0.0f, (v1199 * saturate((saturate(v1236) * v1226))));
                                    v1244 = asuint(v1226);
                                    v1245 = v1232;
                                    v1246 = v1230;
                                } else {
                                    v1243 = v1208;
                                    v1244 = asuint(v1207);
                                    v1245 = v1107;
                                    v1246 = v1108;
                                }
                                float v1248 = v1209 ? v1243 : (v1199 * v1243);
                                v1254 = asuint(v1248);
                                v1255 = v1244;
                                v1256 = v1245;
                                v1257 = v1246;
                            }
                            v1259 = v1254;
                            v1260 = v1255;
                            v1261 = v1256;
                            v1262 = v1257;
                        } else {
                            v1259 = v1185;
                            v1260 = v1181;
                            v1261 = v1107;
                            v1262 = v1108;
                        }
                        float v1264 = saturate((1.428571f * v1169));
                        float v1268 = mad(mad(v1264, 0.36f, -0.9f), v1264, 1.5f);
                        float v1269 = v1186 ? asfloat(v1260) : v1268;
                        float v1274 = v1186 ? asfloat(v1259) : ((v1268 * v1264) * asfloat(v1119));
                        v1277 = asuint(v1274);
                        v1278 = asuint(v1269);
                        v1279 = v1261;
                        v1280 = v1262;
                    } else {
                        v1277 = 0u;
                        v1278 = v1181;
                        v1279 = v1107;
                        v1280 = v1108;
                    }
                    v1282 = v1277;
                    v1283 = v1278;
                    v1284 = v1279;
                    v1285 = v1280;
                } else {
                    v1282 = v1177;
                    v1283 = v1106;
                    v1284 = v1107;
                    v1285 = v1108;
                }
                float v1289 = v1178 ? asfloat(v1282) : (asfloat(v1119) * v1169);
                v1291 = v1289;
                v1292 = v1283;
                v1293 = v1284;
                v1294 = v1285;
                v1295 = normal.x;
                v1296 = v686;
                v1297 = v687;
                v1298 = 0u;
            } else {
                v1291 = v1167;
                v1292 = v1106;
                v1293 = v1107;
                v1294 = v1108;
                v1295 = v1121;
                v1296 = asuint(v1138);
                v1297 = v1123;
                v1298 = v1172;
            }
            if (v1173) {
                v2436 = v1099;
                v2437 = v1100;
                v2438 = v1101;
                v2439 = v1102;
                v2440 = v1103;
                v2441 = v1104;
                v2442 = v1291;
                v2443 = v1295;
                v2444 = v1296;
                v2445 = v1297;
                v2446 = v1298;
            } else {
                float v1304 = saturate(v417);
                bool v1305 = 0.02f < v1304;
                float v2021, v2022, v2023, v2024, v2025, v2026, v2027, v2031;
                float v2032, v2036, v2037, v2041;
                uint v2028, v2029, v2030, v2033, v2034, v2035, v2038, v2039;
                uint v2040, v2042, v2043, v2044;
                if (v1305) {
                    float v1349, v1350, v1351;
                    if (0u == (9344u & v627)) {
                        float v1314 = f16tof32((v713 >> 16u));
                        uint v1319 = data128.Load<uint>(444u + v1131);
                        float2 v1322 = data128.Load<float2>(416u + v1131);
                        float v1327 = f16tof32(v1319);
                        precise float v1328 = f16tof32((v1319 >> 16u)) - v1327;
                        float v1330 = v1322.y - v1314;
                        float v1331 = 1.0f - v1327;
                        precise float v1332 = rcp(v1328);
                        uint v1333 = asuint(v1332);
                        float v1334 = mad(mad(0.0721f, v1104, mad(0.2125f, v1103, (0.7154f * v1102))), (v1322.x - v1322.y), v1330);
                        uint v1338 = isinf(v1332) ? (0x7fffffffu & v1333) : v1333;
                        float v1342 = (v1331 == 0.0f) ? 0.0f : (asfloat(v1338) * v1331);
                        float v1344 = mad(saturate(v1342), mad(v1334, v1295, (v1314 + -1.0f)), 1.0f);
                        v1349 = (v1344 * v1102);
                        v1350 = (v1344 * v1103);
                        v1351 = (v1344 * v1104);
                    } else {
                        v1349 = v1102;
                        v1350 = v1103;
                        v1351 = v1104;
                    }
                    float v1353 = saturate((1e+01f * v1304));
                    float3 v1355 = data128.Load<float3>(360u + v1131);
                    float2 v1360 = data128.Load<float2>(424u + v1131);
                    uint v1364 = data128.Load<uint>(448u + v1131);
                    precise float v1366 = v1355.y - v1355.x;
                    precise float v1367 = rcp(v1355.z);
                    precise float v1368 = v1367 * 0.5f;
                    uint v1369 = asuint(v1368);
                    float v1372 = f16tof32(v1364);
                    precise float v1373 = f16tof32((v1364 >> 16u)) - v1372;
                    float v1374 = v1304 - v1355.x;
                    float v1375 = 1.0f - v1372;
                    uint v1376 = asuint(v1375);
                    precise float v1377 = rcp(v1366);
                    uint v1378 = asuint(v1377);
                    precise float v1379 = rcp(v1373);
                    uint v1380 = asuint(v1379);
                    uint v1381 = 0x7fffffffu & v1369;
                    uint v1385 = isinf(v1377) ? (0x7fffffffu & v1378) : v1378;
                    float v1391 = (v1374 == 0.0f) ? 0.0f : (asfloat(v1385) * v1374);
                    uint v1393 = isinf(v1379) ? (0x7fffffffu & v1380) : v1380;
                    float v1394 = asfloat(v1296);
                    float v1397 = -0.5f + saturate(v1391);
                    uint v1398 = asuint(v1397);
                    float v1403 = (v1375 == 0.0f) ? 0.0f : (asfloat(v1393) * v1375);
                    uint v1405 = isinf(v1368) ? v1381 : v1369;
                    float v1406 = mad(v377.x, v1397, (v1355.z - v1394));
                    float v1415 = asfloat(v1119) * saturate((saturate(v1403) * mad((v1360.y - v1360.x), v1295, v1360.x)));
                    float v1418 = saturate((4.9999995f * (-0.4f + abs(v1099))));
                    float v1419 = max(0.0f, v1415);
                    float v1420 = (v1353 * saturate((asfloat(v1405) * v1406))) * v1418;
                    float v1421 = v377.x * v1397;
                    float v1807, v1808, v1809, v1810, v1811, v1815, v1816;
                    uint v1812, v1813, v1814, v1817, v1818, v1819;
                    if (0.0f < v1420) {
                        float v1427 = mad(v1420, (1.0f - v1419), v1419);
                        float v1571, v1572, v1576, v1577;
                        uint v1573, v1574, v1575;
                        if (0u == (8u & v1292)) {
                            float v1434 = data128.Load<float>(716u + v1131);
                            float v1436 = v1434 * v639;
                            float v1437 = v1434 * v640;
                            uint v1439 = data128.Load<uint>(532u + v1131);

                            // Select the mip and compare against the shadow depth.
                            float v1441 = surface3.CalculateLevelOfDetail(samp1, float2(v1436, v1437));
                            float4 v1442 = surface3.SampleLevel(samp1, float2(v1436, v1437), v1441);
                            float v1474, v1475;
                            uint v1473;
                            if ((v1439 & 16384u) == 0u) {
                                v1473 = 0u;
                                v1474 = 0.0f;
                                v1475 = v1116;
                            } else {
                                uint v1449 = data128.Load<uint>(512u + v1131);
                                float v1451 = f16tof32(v1449);
                                float v1461, v1462;
                                if (0.0f >= v1451) {
                                    v1461 = 0.0f;
                                    v1462 = 0.0f;
                                } else {
                                    float4 v1456 = surface10.SampleLevel(samp1, float2(v639, v640), 0.0f);
                                    v1461 = v1456.x;
                                    v1462 = v1456.y;
                                }
                                float4 v1465 = surface3.SampleLevel(samp1, float2(mad(v1451, v1461, v1436), mad(v1451, v1462, v1437)), v1441);
                                v1473 = asuint(mad(v1465.y, 2.0f, -1.0f));
                                v1474 = mad(v1465.x, 2.0f, -1.0f);
                                v1475 = v1462;
                            }
                            float v1478 = mad(v1442.w, 2.0f, -1.0f) + asfloat(v1473);
                            uint v1562, v1563, v1564;
                            if ((v1439 & 1u) == 0u) {
                                float4 v1544 = data128.Load<float4>(148u + v1131);
                                float3 v1549 = data128.Load<float3>(160u + v1131);
                                float v1554 = mad(v1544.y, v640, v1549.y);
                                float v1556 = saturate(mad(v1544.z, v685, v1549.z));
                                float v1558 = surface9.SampleCmpLevelZero(samp3, float2(mad(v1544.x, v639, v1544.w), v1554), v1556);
                                v1562 = asuint(v1558);
                                v1563 = asuint(v1556);
                                v1564 = v1473;
                            } else {
                                float4 v1487 = data128.Load<float4>(172u + v1131);
                                float3 v1492 = data128.Load<float3>(184u + v1131);
                                float4 v1500 = surface11.Sample(samp4, float2(mad(v1487.x, v639, v1487.w), mad(v1487.y, v640, v1492.y)));
                                uint2 v1503 = data128.Load<uint2>(468u + v1131);
                                float v1508 = f16tof32((v1503.y >> 16u));
                                precise float v1509 = f16tof32(v1503.y) - v1508;
                                precise float v1510 = rcp(v1509);
                                uint v1511 = asuint(v1510);
                                uint v1512 = 0x7fffffffu & v1511;
                                uint v1514 = isinf(v1510) ? v1512 : v1511;
                                float v1516 = (saturate(mad(v1487.z, v685, v1492.z)) - v1500.x) - v1508;
                                float v1520 = (v1516 == 0.0f) ? 0.0f : (asfloat(v1514) * v1516);
                                float v1523 = f16tof32(v373);
                                precise float v1524 = f16tof32(v1503.x) - v1523;
                                precise float v1526 = rcp(v1524);
                                uint v1527 = asuint(v1526);
                                uint v1532 = 0x7fffffffu & v1527;
                                uint v1534 = isinf(v1526) ? v1532 : v1527;
                                precise float v1535 = exp2(((-1.442695f * saturate(v1520)) * f16tof32((v1503.x >> 16u)))) - v1523;
                                float v1539 = (v1535 == 0.0f) ? 0.0f : (asfloat(v1534) * v1535);
                                v1562 = asuint(saturate(v1539));
                                v1563 = v1532;
                                v1564 = v1512;
                            }
                            float v1567 = asfloat(v1562);
                            v1571 = (v1567 * v1478);
                            v1572 = (v1567 * (mad(v1442.z, 2.0f, -1.0f) + v1474));
                            v1573 = v1562;
                            v1574 = v1563;
                            v1575 = v1564;
                            v1576 = v1474;
                            v1577 = v1475;
                        } else {
                            v1571 = 0.0f;
                            v1572 = 0.0f;
                            v1573 = v1376;
                            v1574 = v1398;
                            v1575 = v1381;
                            v1576 = v1115;
                            v1577 = v1116;
                        }
                        uint v1579 = data128.Load<uint>(532u + v1131);
                        float v1629, v1630, v1634;
                        uint v1631, v1632, v1633;
                        if ((v1579 & 32768u) == 0u) {
                            v1629 = v1571;
                            v1630 = v1572;
                            v1631 = v1573;
                            v1632 = v1574;
                            v1633 = v1575;
                            v1634 = v1576;
                        } else {
                            float3 v1589 = data128.Load<float3>(740u + v1131);
                            float v1594 = mad(v1589.x, v639, v1589.y);
                            float v1596 = mad(-v1589.x, v640, (1.0f - v1589.z));
                            float v1598 = surface6.CalculateLevelOfDetail(samp5, float2(v1594, v1596));
                            bool v1605 = abs((v1596 - saturate(v1596))) > 0.0f;
                            float v1622;
                            uint v1620, v1621;
                            if (or(v1605, (abs((v1594 - saturate(v1594))) > 0.0f))) {
                                v1620 = asuint(v1594);
                                v1621 = 0u;
                                v1622 = 0.0f;
                            } else {
                                float4 v1608 = surface6.SampleLevel(samp5, float2(v1594, v1596), v1598);
                                float v1612 = -0.0019607844f + v1608.y;
                                v1620 = asuint(v1612);
                                v1621 = asuint(mad(v1612, 2.0f, -1.0f));
                                v1622 = mad((-0.0019607844f + v1608.x), 2.0f, -1.0f);
                            }
                            v1629 = (asfloat(v1621) + v1571);
                            v1630 = (v1622 + v1572);
                            v1631 = v1620;
                            v1632 = asuint(v1598);
                            v1633 = v1621;
                            v1634 = v1622;
                        }
                        float v1636 = data128.Load<float>(372u + v1131);
                        float v1656, v1657;
                        uint v1658, v1659;
                        if (v1636 <= 0.0f) {
                            v1656 = v1629;
                            v1657 = v1630;
                            v1658 = v1631;
                            v1659 = v1632;
                        } else {
                            precise float v1640 = rcp(v1636);
                            uint v1641 = asuint(v1640);
                            float v1642 = v1421 - v1394;
                            uint v1644 = 0x7fffffffu & v1641;
                            uint v1646 = isinf(v1640) ? v1644 : v1641;
                            float v1650 = (v1642 == 0.0f) ? 0.0f : (asfloat(v1646) * v1642);
                            float v1651 = saturate(v1650);
                            v1656 = (v1651 * v1629);
                            v1657 = (v1651 * v1630);
                            v1658 = v1644;
                            v1659 = asuint(v1642);
                        }
                        float v1666 = sqrt(mad(-v1657, v1657, mad(-v1656, v1656, 1.0f)));
                        float v1781, v1782, v1783, v1787, v1788;
                        uint v1784, v1785, v1786, v1789, v1790, v1791;
                        if ((v1579 & 0x10100u) != 0x10100u) {
                            v1781 = v1656;
                            v1782 = v1657;
                            v1783 = v1666;
                            v1784 = v1658;
                            v1785 = v1659;
                            v1786 = v1633;
                            v1787 = v1634;
                            v1788 = v1577;
                            v1789 = v1117;
                            v1790 = v1119;
                            v1791 = v1120;
                        } else {
                            float v1668 = -v1656;
                            float v1669 = -v1657;
                            bool v1674 = 0.99f > v1666;
                            float v1675 = rsqrt(1.0f);
                            float v1676 = v1674 ? 1.0f : 0.0f;
                            float v1677 = v1656 * v1676;
                            float3 v1679 = data128.Load<float3>(752u + v1131);
                            float v1683 = mad(v1679.x, v640, v1679.z);
                            float v1684 = mad(v1679.x, v639, v1679.y);
                            float v1685 = 1.0f - v1683;
                            float4 v1687 = surface4.SampleLevel(samp6, float2(v1684, (1.01f - v1683)), 0.0f);
                            float4 v1689 = surface4.SampleLevel(samp6, float2(v1684, v1685), 0.0f);
                            float4 v1692 = surface4.SampleLevel(samp6, float2((0.01f + v1684), v1685), 0.0f);
                            float v1694 = v1674 ? 0.0f : 1.0f;
                            float v1696 = v1694 * v1656;
                            float v1698 = mad(v1676, v1657, (-(v1694 * v1666)));
                            float v1703 = rsqrt(max(mad(v1696, v1696, mad(v1698, v1698, (v1677 * v1677))), 1.1754944e-38f));
                            float v1704 = v1696 * v1703;
                            float v1705 = v1698 * v1703;
                            float v1707 = v1703 * -v1677;
                            float v1713 = mad(v1707, v1666, (-(v1704 * v1657)));
                            float v1715 = mad(v1704, v1656, (-(v1705 * v1666)));
                            float v1717 = mad(v1705, v1657, (-(v1707 * v1656)));
                            uint v1718 = asuint(v1717);
                            float v1723 = rsqrt(mad(v1704, v1704, mad(v1707, v1707, (v1705 * v1705))));
                            float v1727 = mad((v1689.x - v1687.x), 2.0f, -1.0f);
                            float v1729 = saturate(v1689.x);
                            float v1732 = mad((v1689.x - v1692.x), 2.0f, -1.0f);
                            precise float v1733 = rsqrt(mad(v1717, v1717, mad(v1715, v1715, (v1713 * v1713)))) * v1727;
                            float v1735 = (v1727 == 0.0f) ? 0.0f : v1733;
                            float v1747 = sqrt(max(0.0001f, mad(-v1732, v1732, mad(-v1727, v1727, 1.0f))));
                            float v1748 = v1675 * v1657;
                            uint v1749 = asuint(v1748);
                            float v1753 = mad((v1675 * v1656), v1747, mad((v1705 * v1732), v1723, (v1735 * v1713)));
                            float v1754 = mad(v1748, v1747, mad((v1707 * v1732), v1723, (v1735 * v1715)));
                            float v1755 = mad((v1675 * v1666), v1747, mad((v1704 * v1732), v1723, (v1735 * v1717)));
                            float v1760 = rsqrt(max(mad(v1755, v1755, mad(v1754, v1754, (v1753 * v1753))), 1.1754944e-38f));
                            float v1761 = v1753 * v1760;
                            float v1762 = v1754 * v1760;
                            float v1763 = v1755 * v1760;
                            float v1766 = mad(v1763, v1763, mad(v1762, v1762, (v1761 * v1761)));
                            float v1768 = rsqrt(v1766);
                            float v1770 = mad(v1768, v1762, v1669);
                            float v1771 = mad(v1768, v1761, v1668);
                            float v1774 = mad(v1768, v1763, -v1666);
                            v1781 = mad(v1771, v1729, v1656);
                            v1782 = mad(v1770, v1729, v1657);
                            v1783 = mad(v1774, v1729, v1666);
                            v1784 = asuint(v1774);
                            v1785 = asuint(v1768);
                            v1786 = asuint(v1771);
                            v1787 = v1729;
                            v1788 = v1770;
                            v1789 = asuint(v1766);
                            v1790 = v1749;
                            v1791 = v1718;
                        }
                        float v1794 = mad((v1781 - v1101), v1420, v1101);
                        float v1796 = mad((v1782 - v1100), v1420, v1100);
                        float v1798 = mad((v1783 - v1099), v1420, v1099);
                        float v1802 = rsqrt(max(mad(v1798, v1798, mad(v1796, v1796, (v1794 * v1794))), 1.1754944e-38f));
                        v1807 = (v1798 * v1802);
                        v1808 = (v1802 * v1796);
                        v1809 = (v1794 * v1802);
                        v1810 = v1427;
                        v1811 = v1783;
                        v1812 = v1784;
                        v1813 = v1785;
                        v1814 = v1786;
                        v1815 = v1787;
                        v1816 = v1788;
                        v1817 = v1789;
                        v1818 = v1790;
                        v1819 = v1791;
                    } else {
                        v1807 = v1099;
                        v1808 = v1100;
                        v1809 = v1101;
                        v1810 = v1419;
                        v1811 = v1406;
                        v1812 = v1376;
                        v1813 = v1398;
                        v1814 = v1381;
                        v1815 = v1115;
                        v1816 = v1116;
                        v1817 = v1117;
                        v1818 = v1119;
                        v1819 = v1120;
                    }
                    float4 v1823 = cb128[(1u + zero)];
                    float v1828 = max(0.01f, (v1421 - v1394));
                    uint v1830 = data128.Load<uint>(532u + v1131);
                    float v2000, v2001, v2002, v2006, v2007, v2011, v2012, v2016;
                    uint v2003, v2004, v2005, v2008, v2009, v2010, v2013, v2014;
                    uint v2015, v2017, v2018, v2019;
                    if ((v1830 & 32u) == 0u) {
                        float v1976 = v1823.z * (1.442695f * (1.0f - v1351));
                        float v1980 = -v1828;
                        float v1982 = ((v1823.y * (1.442695f * (1.0f - v1349))) * v1420) * v1980;
                        float v1986 = exp2(v1982);
                        float v1988 = exp2(((v1976 * v1420) * v1980));
                        precise float v1990 = exp2((((v1823.x * (1.442695f * (1.0f - v1350))) * v1420) * v1980)) * v1350;
                        float v1992 = (v1350 == 0.0f) ? 0.0f : v1990;
                        precise float v1993 = v1986 * v1349;
                        float v1995 = (v1349 == 0.0f) ? 0.0f : v1993;
                        precise float v1996 = v1988 * v1351;
                        float v1998 = (v1351 == 0.0f) ? 0.0f : v1996;
                        v2000 = v1995;
                        v2001 = v1992;
                        v2002 = v1998;
                        v2003 = asuint(v1988);
                        v2004 = asuint(v1986);
                        v2005 = asuint(v1982);
                        v2006 = v1976;
                        v2007 = v1811;
                        v2008 = v1812;
                        v2009 = v1813;
                        v2010 = v1814;
                        v2011 = v1815;
                        v2012 = v1816;
                        v2013 = v1817;
                        v2014 = v1818;
                        v2015 = v1819;
                        v2016 = normal.x;
                        v2017 = v686;
                        v2018 = v687;
                        v2019 = 0u;
                    } else {
                        uint2 v1838 = data128.Load<uint2>(524u + v1131);
                        float v1845 = mad(f16tof32((v1838.x >> 16u)), v639, f16tof32((v1838.y >> 16u)));
                        float v1848 = mad(f16tof32(v1838.x), v640, f16tof32(v1838.y));
                        float4 v1849 = surface14.SampleLevel(samp0, float2(v1845, v1848), 0.0f);
                        float v1860;
                        if (v651) {
                            float4 v1857 = surface15.SampleLevel(samp0, float2(v1845, v1848), 0.0f);
                            v1860 = v1857.x;
                        } else {
                            v1860 = 0.0f;
                        }
                        uint v1861 = asuint(v1420);
                        float v1871 = -1.442695f * (v1420 * v1828);
                        float4 v1877 = cb128[(2u + zero)];
                        precise float v1881 = 1.0f - exp2(((((-1.442695f * v1420) * v1828) * v1860) * f16tof32((v381 >> 16u))));
                        float v1883 = (0u == (8u & v1292)) ? v1881 : 0.0f;
                        float v1884 = mad(v1883, (v1849.y - v1349), v1349);
                        float v1885 = mad(v1883, (v1849.x - v1350), v1350);
                        float v1886 = mad(v1883, (v1849.z - v1351), v1351);
                        float v1887 = -v1883;
                        float v1888 = mad(normal.y, v1887, normal.y);
                        float v1889 = mad(normal.x, v1887, normal.x);
                        float v1894 = mad(v1883, (1.0f - normal.z), normal.z);
                        uint v1895 = asuint(v1894);
                        float v1896 = v1823.y * (1.0f - v1884);
                        float v1897 = v1823.x * (1.0f - v1885);
                        float v1898 = v1823.z * (1.0f - v1886);
                        float v1900 = v1877.x * v1885;
                        bool v1901 = v1885 == 0.0f;
                        float v1907 = exp2((v1871 * v1896));
                        float v1909 = v1877.y * v1884;
                        bool v1910 = v1884 == 0.0f;
                        float v1912 = v1877.z * v1886;
                        bool v1913 = v1886 == 0.0f;
                        float v1914 = exp2((v1871 * v1897));
                        uint v1915 = asuint(v1914);
                        float v1917 = exp2((v1871 * v1898));
                        precise float v1918 = v1909 * v1907;
                        float v1920 = (v1909 == 0.0f) ? 0.0f : v1918;
                        uint v1921 = (0.0f < v1883) ? 1u : 0u;
                        float v1922 = rsqrt(mad(v1894, v1894, mad(v1889, v1889, (v1888 * v1888))));
                        precise float v1923 = v1900 * v1914;
                        float v1925 = (v1900 == 0.0f) ? 0.0f : v1923;
                        precise float v1926 = rcp(max(1e-06f, v1897));
                        precise float v1927 = v1912 * v1917;
                        float v1929 = (v1912 == 0.0f) ? 0.0f : v1927;
                        uint v1930 = asuint(v1929);
                        precise float v1931 = rcp(max(1e-06f, v1896));
                        uint v1932 = asuint(v1931);
                        precise float v1933 = v1922 * v1889;
                        float v1935 = (v1889 == 0.0f) ? 0.0f : v1933;
                        float v1939 = mad(v1884, v1877.y, -v1920);
                        float v1941 = mad(v1886, v1877.z, -v1929);
                        uint v1942 = asuint(v1941);
                        precise float v1943 = rcp(max(1e-06f, v1898));
                        uint v1944 = asuint(v1943);
                        precise float v1945 = v1886 * v1917;
                        float v1946 = v1913 ? 0.0f : v1945;
                        float v1947 = mad(v1885, v1877.x, -v1925) * v1926;
                        precise float v1949 = v1885 * v1914;
                        float v1950 = v1901 ? 0.0f : v1949;
                        precise float v1951 = v1884 * v1907;
                        float v1952 = v1910 ? 0.0f : v1951;
                        float v1953 = v1939 * v1931;
                        precise float v1955 = v1922 * v1888;
                        float v1957 = (v1888 == 0.0f) ? 0.0f : v1955;
                        precise float v1959 = v1922 * v1894;
                        float v1961 = (v1894 == 0.0f) ? 0.0f : v1959;
                        float v1964 = v1941 * v1943;
                        v2000 = mad(v1953, v1420, v1952);
                        v2001 = mad(v1947, v1420, v1950);
                        v2002 = mad(v1964, v1420, v1946);
                        v2003 = v1861;
                        v2004 = asuint(v1947);
                        v2005 = asuint(v1953);
                        v2006 = v1888;
                        v2007 = v1964;
                        v2008 = v1895;
                        v2009 = v1932;
                        v2010 = v1944;
                        v2011 = v1922;
                        v2012 = v1939;
                        v2013 = v1915;
                        v2014 = v1942;
                        v2015 = v1930;
                        v2016 = v1935;
                        v2017 = asuint(v1957);
                        v2018 = asuint(v1961);
                        v2019 = v1921;
                    }
                    v2021 = v1807;
                    v2022 = v1808;
                    v2023 = v1809;
                    v2024 = v2000;
                    v2025 = v2001;
                    v2026 = v2002;
                    v2027 = v1810;
                    v2028 = v2003;
                    v2029 = v2004;
                    v2030 = v2005;
                    v2031 = v2006;
                    v2032 = v2007;
                    v2033 = v2008;
                    v2034 = v2009;
                    v2035 = v2010;
                    v2036 = v2011;
                    v2037 = v2012;
                    v2038 = v2013;
                    v2039 = v2014;
                    v2040 = v2015;
                    v2041 = v2016;
                    v2042 = v2017;
                    v2043 = v2018;
                    v2044 = v2019;
                } else {
                    v2021 = v1099;
                    v2022 = v1100;
                    v2023 = v1101;
                    v2024 = v1102;
                    v2025 = v1103;
                    v2026 = v1104;
                    v2027 = v1291;
                    v2028 = v1293;
                    v2029 = v1294;
                    v2030 = v1109;
                    v2031 = v1110;
                    v2032 = v1111;
                    v2033 = v1112;
                    v2034 = v1113;
                    v2035 = v1114;
                    v2036 = v1115;
                    v2037 = v1116;
                    v2038 = v1117;
                    v2039 = v1119;
                    v2040 = v1120;
                    v2041 = v1295;
                    v2042 = v1296;
                    v2043 = v1297;
                    v2044 = v1298;
                }
                if (v1305) {
                    v2436 = v2021;
                    v2437 = v2022;
                    v2438 = v2023;
                    v2439 = v2024;
                    v2440 = v2025;
                    v2441 = v2026;
                    v2442 = v2027;
                    v2443 = v2041;
                    v2444 = v2042;
                    v2445 = v2043;
                    v2446 = v2044;
                } else {
                    uint v2047 = data128.Load<uint>(476u + v1131);
                    float v2050 = f16tof32((v2047 >> 16u));
                    bool v2054 = or((!(v2041 < v2050)), (or((0u != v649), v741)));
                    float v2154, v2155, v2156, v2157, v2161, v2162;
                    uint v2158, v2159, v2160;
                    if (v2054) {
                        uint v2057 = 9344u & v627;
                        float v2102, v2103, v2104, v2109, v2110;
                        uint v2105, v2106, v2107, v2108;
                        if (0u != v2057) {
                            v2102 = v2024;
                            v2103 = v2025;
                            v2104 = v2026;
                            v2105 = v2057;
                            v2106 = v2028;
                            v2107 = v2029;
                            v2108 = v2030;
                            v2109 = v2031;
                            v2110 = v2032;
                        } else {
                            float v2062 = f16tof32((v713 >> 16u));
                            uint v2067 = data128.Load<uint>(444u + v1131);
                            float2 v2070 = data128.Load<float2>(416u + v1131);
                            float v2075 = f16tof32(v2067);
                            precise float v2076 = f16tof32((v2067 >> 16u)) - v2075;
                            float v2077 = v2070.x - v2070.y;
                            float v2081 = asfloat(v2044) - v2075;
                            precise float v2082 = rcp(v2076);
                            uint v2083 = asuint(v2082);
                            float v2084 = mad(mad(0.0721f, v2026, mad(0.2125f, v2025, (0.7154f * v2024))), v2077, (v2070.y - v2062));
                            float v2086 = mad(v2084, v2041, (v2062 + -1.0f));
                            uint v2087 = 0x7fffffffu & v2083;
                            uint v2089 = isinf(v2082) ? v2087 : v2083;
                            float v2093 = (v2081 == 0.0f) ? 0.0f : (asfloat(v2089) * v2081);
                            float v2095 = mad(saturate(v2093), v2086, 1.0f);
                            v2102 = (v2095 * v2024);
                            v2103 = (v2095 * v2025);
                            v2104 = (v2095 * v2026);
                            v2105 = asuint(v2095);
                            v2106 = asuint(v2077);
                            v2107 = asuint(v2084);
                            v2108 = v2087;
                            v2109 = v2086;
                            v2110 = v2081;
                        }
                        bool v2111 = 0u == v2043;
                        uint v2147, v2148;
                        if (v2111) {
                            float2 v2115 = data128.Load<float2>(424u + v1131);
                            uint v2119 = data128.Load<uint>(448u + v1131);
                            float v2124 = f16tof32(v2119);
                            precise float v2125 = f16tof32((v2119 >> 16u)) - v2124;
                            precise float v2127 = rcp(v2125);
                            uint v2128 = asuint(v2127);
                            uint v2131 = isinf(v2127) ? (0x7fffffffu & v2128) : v2128;
                            float v2133 = asfloat(v2044) - v2124;
                            float v2138 = (v2133 == 0.0f) ? 0.0f : (asfloat(v2131) * v2133);
                            float v2143 = asfloat(v2039) * saturate((saturate(v2138) * mad((v2115.y - v2115.x), v2041, v2115.x)));
                            v2147 = asuint(max(0.0f, v2143));
                            v2148 = asuint(v2133);
                        } else {
                            v2147 = v2105;
                            v2148 = v2106;
                        }
                        float v2152 = v2111 ? asfloat(v2147) : (asfloat(v2039) * v681);
                        v2154 = v2102;
                        v2155 = v2103;
                        v2156 = v2104;
                        v2157 = v2152;
                        v2158 = v2148;
                        v2159 = v2107;
                        v2160 = v2108;
                        v2161 = v2109;
                        v2162 = v2110;
                    } else {
                        v2154 = v2024;
                        v2155 = v2025;
                        v2156 = v2026;
                        v2157 = v2050;
                        v2158 = v2028;
                        v2159 = v2029;
                        v2160 = v2030;
                        v2161 = v2031;
                        v2162 = v2032;
                    }
                    float v2428, v2429, v2430, v2431;
                    if (v2054) {
                        v2428 = v2021;
                        v2429 = v2022;
                        v2430 = v2023;
                        v2431 = v2157;
                    } else {
                        uint2 v2167 = data128.Load<uint2>(480u + v1131);
                        float v2171 = f16tof32(v2167.x);
                        float v2172 = f16tof32((v2167.y >> 16u));
                        float4 v2175 = surface12.SampleLevel(samp2, float2(mad(v639, v2171, v2172), mad(v640, v2171, v2172)), 0.0f);
                        float4 v2180 = data128.Load<float4>(148u + v1131);
                        float3 v2185 = data128.Load<float3>(160u + v1131);
                        float v2190 = mad(v640, v2180.y, v2185.y);
                        float v2192 = saturate(mad(v685, v2180.z, v2185.z));
                        float v2193 = surface9.SampleCmpLevelZero(samp3, float2(mad(v639, v2180.x, v2180.w), v2190), v2192);
                        float v2195 = v2175.x * v2193;
                        if (0.0f != v2195) {
                            float v2208 = v2195 * saturate((4.9999995f * (-0.4f + abs(v2021))));
                            float v2209 = v2208 * (1.0f - saturate((0.1f * (-1e+01f + asfloat(v2038)))));
                            uint v2211 = data128.Load<uint>(496u + v1131);
                            float v2213 = f16tof32(v2211);
                            uint v2216 = (!(0.0f <= v2213)) ? v2040 : asuint(v2213);
                            float v2220 = (v2209 < mad(-0.95f, asfloat(v2216), 1.0f)) ? 0.0f : 1.0f;
                            if (0.0f < (v2209 * v2220)) {
                                precise float v2226 = 1.5f + v2036;
                                float v2231 = asfloat(v2034);
                                float v2235 = mad((1.0f - v2037), 2.0f, -1.0f);
                                float v2236 = mad(((1.5f + asfloat(v2035)) * 2.0f), v52.z, -1.0f);
                                float v2237 = mad((v2231 + v2231), v52.z, -1.0f);
                                float v2238 = mad(mad(-v52.w, v2226, 1.0f), 2.0f, -1.0f);
                                float v2239 = asfloat(v2033);
                                float v2241 = mad(v47.x, v2236, mad(v47.y, v2235, v2239));
                                float4 v2242 = surface2.Load(int3(uint2(pixel.x, (1u + pixel.y)), 0));
                                uint v2244 = shifts & 12u;
                                float4 v2246 = data129.Load<float4>(8u + v2244);
                                float3 v2251 = data129.Load<float3>(24u + v2244);
                                float v2256 = asfloat(v2160);
                                float v2260 = mad(v2251.y, v2236, mad(v2251.z, v2235, v2162));
                                float v2261 = mad(v2251.y, v2237, mad(v2251.z, v2238, v2162));
                                float v2262 = mad(v2246.z, v2236, mad(v2246.w, v2235, v2256));
                                float v2263 = mad(v2246.z, v2237, mad(v2246.w, v2238, v2256));
                                float v2264 = mad(v47.x, v2237, mad(v47.y, v2238, v2239));
                                precise float v2266 = rcp((v73 - v2242.x));
                                bool v2267 = v2246.x == 0.0f;
                                float v2276;
                                if (v2267) {
                                    v2276 = 0.0f;
                                } else {
                                    float4 v2270 = surface2.Load(int3(uint2((1u + pixel.x), pixel.y), 0));
                                    precise float v2273 = rcp((v73 - v2270.x));
                                    precise float v2274 = v2246.x * v2273;
                                    v2276 = v2274;
                                }
                                precise float v2277 = v2246.x * v2266;
                                float v2278 = v2267 ? 0.0f : v2277;
                                float v2280 = -asfloat(v2159);
                                float v2281 = mad(v2276, v2260, v2280);
                                float v2282 = -v2161;
                                float v2283 = mad(v2276, v2262, v2282);
                                float v2285 = -asfloat(v2158);
                                float v2286 = mad(v2276, v2241, v2285);
                                float v2287 = mad(v2175.z, 2.0f, -1.0f);
                                float v2288 = mad(v2278, v2261, v2280);
                                float v2289 = mad(v2278, v2263, v2282);
                                float v2291 = mad(v2278, v2264, v2285);
                                float v2292 = mad(v2175.y, 2.0f, -1.0f);
                                float v2297 = f16tof32(v2167.y);
                                float v2298 = v2297 * v2292;
                                float v2304 = max(0.0001f, mad(-v2292, v2292, mad(-v2287, v2287, 1.0f)));
                                float v2306 = rsqrt(max(mad(v2286, v2286, mad(v2283, v2283, (v2281 * v2281))), 1.1754944e-38f));
                                float v2308 = rsqrt(max(mad(v2291, v2291, mad(v2289, v2289, (v2288 * v2288))), 1.1754944e-38f));
                                float v2309 = f16tof32(v2167.y);
                                float v2310 = v2306 * v2286;
                                float v2311 = v2306 * v2283;
                                float v2312 = v2306 * v2281;
                                float v2313 = v2308 * v2289;
                                float v2314 = v2308 * v2291;
                                float v2315 = v2308 * v2288;
                                float v2319 = mad(v2314, v2311, (-(v2313 * v2310)));
                                float v2322 = mad(v2315, v2310, (-(v2314 * v2312)));
                                float v2325 = mad(v2313, v2312, (-(v2315 * v2311)));
                                float v2329 = rsqrt(max(mad(v2325, v2325, mad(v2322, v2322, (v2319 * v2319))), 1.1754944e-38f));
                                float v2330 = v2319 * v2329;
                                float v2331 = v2322 * v2329;
                                float v2332 = v2325 * v2329;
                                float v2336 = rsqrt(mad(v2332, v2332, mad(v2331, v2331, (v2330 * v2330))));
                                precise float v2337 = v2332 * v2336;
                                float v2339 = (v2332 == 0.0f) ? 0.0f : v2337;
                                precise float v2340 = v2330 * v2336;
                                float v2342 = (v2330 == 0.0f) ? 0.0f : v2340;
                                precise float v2343 = v2331 * v2336;
                                float v2345 = (v2331 == 0.0f) ? 0.0f : v2343;
                                bool v2351 = or((1.0f < v2309), (1.0f > v2309));
                                float v2352 = v2297 * v2287;
                                float v2353 = (0.0f <= v2339) ? 1.0f : -1.0f;
                                float v2355 = v2353 * v2345;
                                precise float v2358 = rcp(mad(v2332, v2336, v2353));
                                float v2360 = rsqrt(max(mad(v2339, v2339, mad(v2345, v2345, (v2342 * v2342))), 1.1754944e-38f));
                                precise float v2361 = v2342 * v2358;
                                float v2363 = (v2342 == 0.0f) ? 0.0f : v2361;
                                precise float v2364 = v2358 * v2345;
                                float v2365 = (v2345 == 0.0f) ? 0.0f : v2364;
                                float v2366 = sqrt(v2304);
                                float v2367 = v2363 * v2345;
                                float v2369 = mad(v2363, v2342, -v2353);
                                float v2370 = mad(v2365, v2355, -1.0f);
                                float v2373 = v2353 * v2367;
                                float v2381 = rsqrt(max(mad(v2342, v2342, mad(v2367, v2367, (v2369 * v2369))), 1.1754944e-38f));
                                float v2383 = rsqrt(max(mad(v2355, v2355, mad(v2370, v2370, (v2373 * v2373))), 1.1754944e-38f));
                                float v2388 = v2351 ? v2352 : v2287;
                                float v2393 = v2351 ? v2298 : v2292;
                                float v2398 = mad((v2360 * v2342), v2366, mad((v2383 * v2373), v2393, ((v2381 * v2369) * v2388)));
                                float v2400 = mad((v2360 * v2345), v2366, mad((v2370 * v2383), v2393, ((v2381 * v2367) * v2388)));
                                float v2402 = mad((v2360 * v2339), v2366, mad((v2383 * v2355), v2393, ((v2381 * v2342) * v2388)));
                                float v2406 = rsqrt(max(mad(v2402, v2402, mad(v2400, v2400, (v2398 * v2398))), 1.1754944e-38f));
                                float v2407 = v2398 * v2406;
                                float v2408 = v2400 * v2406;
                                float v2409 = v2402 * v2406;
                                float v2414 = rsqrt(max(mad(v2409, v2409, mad(v2408, v2408, (v2407 * v2407))), 1.1754944e-38f));
                                float v2415 = v2414 * v2407;
                                float v2416 = v2414 * v2408;
                                float v2417 = v2414 * v2409;
                                float v2422 = rsqrt(max(mad(v2417, v2417, mad(v2416, v2416, (v2415 * v2415))), 1.1754944e-38f));
                                v2428 = (v2422 * v2417);
                                v2429 = (v2422 * v2416);
                                v2430 = (v2422 * v2415);
                                v2431 = 0.5f;
                            } else {
                                v2428 = v2021;
                                v2429 = v2022;
                                v2430 = v2023;
                                v2431 = 0.0f;
                            }
                        } else {
                            v2428 = v2021;
                            v2429 = v2022;
                            v2430 = v2023;
                            v2431 = 0.0f;
                        }
                    }
                    v2436 = v2428;
                    v2437 = v2429;
                    v2438 = v2430;
                    v2439 = v2154;
                    v2440 = v2155;
                    v2441 = v2156;
                    v2442 = v2431;
                    v2443 = normal.x;
                    v2444 = v686;
                    v2445 = v687;
                    v2446 = 0u;
                }
            }
        }
    } else {
        v2436 = v658;
        v2437 = v657;
        v2438 = v656;
        v2439 = v354;
        v2440 = v355;
        v2441 = v356;
        v2442 = 0.0f;
        v2443 = normal.x;
        v2444 = v686;
        v2445 = v687;
        v2446 = 0u;
    }
    uint v2447 = (alphaByte >> 7u) & 1u;
    uint v2450 = (or((0u != v357), v688)) ? 1u : 0u;
    float v2936, v2937, v2938, v2939, v2940, v2942, v2943, v2944;
    float v2945, v2947, v2949;
    uint v2941, v2946, v2948, v2950, v2951;
    if (v566) {
        bool v2462 = or((0u != (materialClass | v556)), (or((2u == v556), (0u == v2447))));
        bool v2463 = and((or((4u != v556), (!(0.0f < asfloat(v628))))), v2462);
        // v2862 is reach.z times two factors of 0 to 1, times reach.x. Where the
        // surface faces the view more than that allows, v2868 fails whatever the
        // noise and the nine depths say, so read neither for it.
        float3 reach = records.Load<float3>(1684u + streamShift);
        float facing = saturate(mad(asfloat(v2445), v361, mad(v2443, v359, (asfloat(v2444) * v360))));
        if (and(v2463, facing <= saturate(reach.y * saturate(reach.z * reach.x)))) {
            float v2469 = v52.x + -1.0f;
            float v2470 = v52.y + -1.0f;
            float v2471 = float(asint(pixel.y));
            float v2472 = float(asint((0xfffffffeu + pixel.x)));
            float v2473 = float(asint(pixel.x));
            float v2483 = float(asint((2u + pixel.y)));
            uint v2484 = uint(max(min(v2471, 0.0f), min(max(v2471, 0.0f), v2470)));
            uint v2485 = uint(max(min(v2472, 0.0f), min(max(v2472, 0.0f), v2469)));
            float4 v2486 = surface1.Load(int3(uint2(v2485, v2484), 0));
            float4 v2488 = surface1.Load(int3(pixel, 0));
            float v2491 = float(asint((0xffffffffu + pixel.x)));
            uint v2496 = uint(max(min(v2491, 0.0f), min(max(v2491, 0.0f), v2469)));
            float4 v2497 = surface1.Load(int3(uint2(v2496, v2484), 0));
            float v2500 = float(asint((1u + pixel.x)));
            uint v2505 = uint(max(min(v2500, 0.0f), min(max(v2500, 0.0f), v2469)));
            float4 v2506 = surface1.Load(int3(uint2(v2505, v2484), 0));
            float v2509 = float(asint((2u + pixel.x)));
            uint v2518 = uint(max(min(v2509, 0.0f), min(max(v2509, 0.0f), v2469)));
            float4 v2519 = surface1.Load(int3(uint2(v2518, v2484), 0));
            uint v2520 = uint(max(min(v2473, 0.0f), min(max(v2473, 0.0f), v2469)));
            float v2523 = float(asint((0xfffffffeu + pixel.y)));
            uint v2528 = uint(max(min(v2523, 0.0f), min(max(v2523, 0.0f), v2470)));
            float4 v2529 = surface1.Load(int3(uint2(v2520, v2528), 0));
            float v2532 = float(asint((0xffffffffu + pixel.y)));
            uint v2537 = uint(max(min(v2532, 0.0f), min(max(v2532, 0.0f), v2470)));
            float4 v2538 = surface1.Load(int3(uint2(v2520, v2537), 0));
            float v2541 = float(asint((1u + pixel.y)));
            uint v2550 = uint(max(min(v2541, 0.0f), min(max(v2541, 0.0f), v2470)));
            float4 v2551 = surface1.Load(int3(uint2(v2520, v2550), 0));
            uint v2552 = uint(max(min(v2483, 0.0f), min(max(v2483, 0.0f), v2470)));
            float4 v2554 = surface1.Load(int3(uint2(v2520, v2552), 0));
            uint v2556 = shifts & 12u;
            uint v2557 = 8u + v2556;
            float4 v2558 = data129.Load<float4>(v2557);
            uint v2562 = 24u + v2556;
            float4 v2563 = data129.Load<float4>(v2562);
            precise float v2571 = rcp(((v2486.x * 2.0f) - v2497.x));
            precise float v2572 = (v2486.x * v2497.x) * v2571;
            float v2573 = v2572 - v2488.x;
            precise float v2577 = rcp(((v2519.x * 2.0f) - v2506.x));
            precise float v2578 = (v2506.x * v2519.x) * v2577;
            float v2579 = v2578 - v2488.x;
            precise float v2583 = rcp(((v2529.x * 2.0f) - v2538.x));
            precise float v2584 = (v2529.x * v2538.x) * v2583;
            float v2585 = v2584 - v2488.x;
            precise float v2589 = rcp(((v2554.x * 2.0f) - v2551.x));
            precise float v2590 = (v2551.x * v2554.x) * v2589;
            float v2591 = v2590 - v2488.x;
            float v2597 = mad(mad((v2471 + 0.5f), -2.0f, -0.0f), v52.w, 1.0f);
            precise float v2598 = rcp((v73 - v2488.x));
            float v2599 = mad(((v2473 + 0.5f) * 2.0f), v52.z, -1.0f);
            float v2600 = v2558.w * v2597;
            float v2601 = v2563.z * v2597;
            float v2602 = v47.y * v2597;
            float v2603 = v2558.z * v2599;
            float v2605 = v2563.y * v2599;
            precise float v2606 = v2558.x * v2598;
            float v2608 = (v2558.x == 0.0f) ? 0.0f : v2606;
            float v2612 = v47.x * v2599;
            float v2614 = v2608 * (v2563.w + mad(v2563.y, v2599, v2601));
            float v2616 = v2608 * (v2563.x + mad(v2558.z, v2599, v2600));
            float v2617 = v2608 * (v47.z + mad(v47.x, v2599, v2602));
            float v2676, v2677, v2678;
            if (abs(v2573) < abs(v2579)) {
                float3 v2650 = data129.Load<float3>(v2557);
                float4 v2653 = data129.Load<float4>(v2562);
                precise float v2660 = rcp((v73 - v2497.x));
                float v2661 = mad(((v2491 + 0.5f) * 2.0f), v52.z, -1.0f);
                precise float v2666 = v2650.x * v2660;
                float v2668 = (v2650.x == 0.0f) ? 0.0f : v2666;
                float v2671 = -v2668;
                v2676 = mad((v2653.x + mad(v2650.z, v2661, v2600)), v2671, v2616);
                v2677 = mad((v2653.w + mad(v2653.y, v2661, v2601)), v2671, v2614);
                v2678 = mad((v47.z + mad(v47.x, v2661, v2602)), v2671, v2617);
            } else {
                float3 v2622 = data129.Load<float3>(v2557);
                float4 v2625 = data129.Load<float4>(v2562);
                precise float v2632 = rcp((v73 - v2506.x));
                float v2633 = mad(((v2500 + 0.5f) * 2.0f), v52.z, -1.0f);
                precise float v2638 = v2622.x * v2632;
                float v2640 = (v2622.x == 0.0f) ? 0.0f : v2638;
                v2676 = mad(v2640, (v2625.x + mad(v2622.z, v2633, v2600)), -v2616);
                v2677 = mad(v2640, (v2625.w + mad(v2625.y, v2633, v2601)), -v2614);
                v2678 = mad(v2640, (v47.z + mad(v47.x, v2633, v2602)), -v2617);
            }
            bool v2685 = asfloat((0x7fffffffu & asuint(v2585))) < asfloat((0x7fffffffu & asuint(v2591)));
            float v2741, v2742, v2743;
            if (v2685) {
                float4 v2715 = data129.Load<float4>(v2557);
                float4 v2718 = data129.Load<float4>(v2562);
                precise float v2725 = rcp((v73 - v2538.x));
                float v2726 = mad((-2.0f * (0.5f + v2532)), v52.w, 1.0f);
                precise float v2730 = v2715.x * v2725;
                float v2732 = (v2715.x == 0.0f) ? 0.0f : v2730;
                float v2736 = -v2732;
                v2741 = mad(v2736, (v2718.w + mad(v2718.z, v2726, v2605)), v2614);
                v2742 = mad(v2736, (v2718.x + mad(v2715.w, v2726, v2603)), v2616);
                v2743 = mad(v2736, (v47.z + mad(v47.y, v2726, v2612)), v2617);
            } else {
                float4 v2687 = data129.Load<float4>(v2557);
                float4 v2690 = data129.Load<float4>(v2562);
                precise float v2697 = rcp((v73 - v2551.x));
                float v2698 = mad((-2.0f * (0.5f + v2541)), v52.w, 1.0f);
                precise float v2702 = v2687.x * v2697;
                float v2704 = (v2687.x == 0.0f) ? 0.0f : v2702;
                v2741 = mad(v2704, (v2690.w + mad(v2690.z, v2698, v2605)), -v2614);
                v2742 = mad(v2704, (v2690.x + mad(v2687.w, v2698, v2603)), -v2616);
                v2743 = mad(v2704, (v47.z + mad(v47.y, v2698, v2612)), -v2617);
            }
            float v2750 = -0.08f + max(max(v550, v548), v549);
            float v2751 = mad(0.0721f, v2441, mad(0.2125f, v2440, (0.7154f * v2439)));
            uint v2753 = (shifts >> 2u) & 12u;
            float2 v2755 = data130.Load<float2>(160u + v2753);
            float3 v2759 = data130.Load<float3>(172u + v2753);
            uint v2764 = (shifts >> 28u) & 12u;
            float v2766 = records.Load<float>(1544u + v2764);
            float4 v2769 = records.Load<float4>(1684u + v2764);
            float4 v2775 = records.Load<float4>(1700u + v2764);
            float2 v2781 = records.Load<float2>(1716u + v2764);
            float v2787 = mad((v2759.z - v2759.y), saturate((v2759.x * v685)), v2759.y);
            float v2797 = v2781.x * mad((-(v2766 * (v2755.y * v2787))), v2775.w, v640);
            float v2798 = v2781.x * mad((-(v2766 * (v2755.x * v2787))), v2775.w, v639);
            float v2800 = mad(v2743, v2677, (-(v2741 * v2678)));
            float4 v2801 = surface8.SampleLevel(samp1, float3(v2798, v2797, 0.0f), 0.0f);
            float v2805 = mad(v2742, v2678, (-(v2743 * v2676)));
            float v2809 = mad(v2741, v2676, (-(v2742 * v2677)));
            float v2813 = rsqrt(max(mad(v2809, v2809, mad(v2800, v2800, (v2805 * v2805))), 1.1754944e-38f));
            precise float v2814 = v2775.z - v2775.y;
            precise float v2815 = rcp(v2814);
            uint v2816 = asuint(v2815);
            float v2817 = v2813 * v2800;
            float v2818 = v2813 * v2805;
            float v2819 = v2809 * v2813;
            float v2820 = v2751 - v2775.y;
            uint v2828 = isinf(v2815) ? (0x7fffffffu & v2816) : v2816;
            float v2834 = (v2820 == 0.0f) ? 0.0f : (asfloat(v2828) * v2820);
            float v2838 = rsqrt(max(mad(v2819, v2819, mad(v2818, v2818, (v2817 * v2817))), 1.1754944e-38f));
            float v2839 = asfloat(v2444);
            float v2841 = mad((v2775.x + -1.0f), saturate(v2834), 1.0f);
            float v2845 = v2838 * -v2819;
            float v2847 = v2838 * -v2818;
            float v2848 = asfloat(v2445);
            float v2851 = mad(v2801.x, 2.0f, -1.0f);
            float v2852 = mad(v2781.y, v2851, (v2841 * mad((1.0f - v2769.w), saturate((2.7027028f * v2750)), v2769.w)));
            float v2857 = v2838 * -v2817;
            float v2862 = saturate((((v2769.z * saturate(v2852)) * saturate(v2845)) * v2769.x));
            float v2864 = saturate(mad(v2845, v361, mad(v2857, v359, (v2847 * v360))));
            bool v2868 = facing <= saturate((v2769.y * v2862));
            float v2894, v2895, v2896, v2897;
            if (and(v2868, (v2864 <= v2862))) {
                float v2877 = (v2862 < v2864) ? 0.0f : 1.0f;
                float v2879 = records.Load<float>(1724u + v2764);
                float v2881 = v2879 * (v2801.x * v2801.x);
                float v2882 = mad(v2881, (v360 - v2847), v2847);
                float v2883 = mad(v2881, (v359 - v2857), v2857);
                float v2884 = mad(v2881, (v361 - v2845), v2845);
                float v2889 = rsqrt(max(mad(v2884, v2884, mad(v2883, v2883, (v2882 * v2882))), 1.1754944e-38f));
                v2894 = v2877;
                v2895 = (v2883 * v2889);
                v2896 = (v2882 * v2889);
                v2897 = (v2884 * v2889);
            } else {
                v2894 = 0.0f;
                v2895 = 0.0f;
                v2896 = 0.0f;
                v2897 = 0.0f;
            }
            if (0.0f < v2894) {
                float v2905 = -v2894;
                float v2906 = mad(v2905, v2442, v2442);
                float v2907 = mad(v2894, (v2896 - v2839), v2839);
                float v2908 = mad(v2894, (v2895 - v2443), v2443);
                float v2909 = mad(v2894, (v2897 - v2848), v2848);
                float v2919 = rsqrt(max(mad(v2909, v2909, mad(v2908, v2908, (v2907 * v2907))), 1.1754944e-38f));
                uint v2934 = (or((1u == ((v627 >> 12u) & 1u)), (1.0f <= v2894))) ? 0u : materialClass;
                v2936 = mad(v2894, (1.0f - normalData.x), normalData.x);
                v2937 = mad(v2894, (1.0f - v548), v548);
                v2938 = mad(v2894, (1.0f - v549), v549);
                v2939 = mad(v2894, (1.0f - v550), v550);
                v2940 = v2906;
                v2941 = v2934;
                v2942 = mad(v2905, v2439, v2439);
                v2943 = mad(v2905, v2440, v2440);
                v2944 = mad(v2905, v2441, v2441);
                v2945 = v2906;
                v2946 = 1u;
                v2947 = v2894;
                v2948 = 1u;
                v2949 = (v2919 * v2908);
                v2950 = asuint((v2919 * v2907));
                v2951 = asuint((v2919 * v2909));
            } else {
                v2936 = normalData.x;
                v2937 = v548;
                v2938 = v549;
                v2939 = v550;
                v2940 = v681;
                v2941 = materialClass;
                v2942 = v2439;
                v2943 = v2440;
                v2944 = v2441;
                v2945 = v2442;
                v2946 = 0u;
                v2947 = 0.0f;
                v2948 = v2450;
                v2949 = v2443;
                v2950 = v2444;
                v2951 = v2445;
            }
        } else {
            v2936 = normalData.x;
            v2937 = v548;
            v2938 = v549;
            v2939 = v550;
            v2940 = v681;
            v2941 = materialClass;
            v2942 = v2439;
            v2943 = v2440;
            v2944 = v2441;
            v2945 = v2442;
            v2946 = 0u;
            v2947 = 0.0f;
            v2948 = v2450;
            v2949 = v2443;
            v2950 = v2444;
            v2951 = v2445;
        }
    } else {
        v2936 = normalData.x;
        v2937 = v548;
        v2938 = v549;
        v2939 = v550;
        v2940 = v681;
        v2941 = materialClass;
        v2942 = v2439;
        v2943 = v2440;
        v2944 = v2441;
        v2945 = v2442;
        v2946 = 0u;
        v2947 = 0.0f;
        v2948 = v2450;
        v2949 = v2443;
        v2950 = v2444;
        v2951 = v2445;
    }
    if (0u != v2948) {
        float3 color = toSRGB(float3(v2943, v2942, v2944));
        uint tag = (96u & alphaByte) | (v2447 << 7u) | v2941;
        gbuffer3[pixel] = float4(color, 0.003921569f * float(tag));
    }
    bool v2984 = 0u == (v2946 | v2446);
    float v3015;
    uint v3014;
    if (v2984) {
        bool v2987 = 0u == v2946;
        uint v3002;
        if (v2987) {
            // The title also writes gbuffer0 here for flag 0x2000. That puts back
            // the texel it has just read.
            uint v2991 = (v627 >> 13u) & 1u;
            v3002 = v2991;
        } else {
            v3002 = v686;
        }
        float v3012;
        uint v3011;
        if (v2987) {
            v3011 = v3002;
            v3012 = normal.x;
        } else {
            float4 v3004 = gbuffer0[pixel];
            uint v3006 = asuint(v3004.y);
            gbuffer0[pixel] = float4(v2936, v3004.y, v3004.z, v3004.w);
            v3011 = v3006;
            v3012 = v3004.z;
        }
        v3014 = v3011;
        v3015 = v3012;
    } else {
        v3014 = v686;
        v3015 = normal.x;
    }
    float v4058;
    if (v2984) {
        v4058 = v311.w;
    } else {
        float v3019 = asfloat(v2950);
        uint v3023 = 5u & v627;
        float v3024 = asfloat(v2951);
        float4 v3028 = gbuffer4[pixel];
        uint v3031 = asuint(v3028.y);
        uint packed = packNormal(float3(v2949, v3019, v3024));
        float invLength;
        float3 quantized = quantizedNormal(packed, invLength);
        float v4045, v4048;
        uint v4046, v4047, v4049;
        if (5u == v3023) {
            float v3909 = mad(v3028.z, 2.0f, -1.0f);
            float v3910 = mad(v3028.w, 2.0f, -1.0f);
            uint v3911 = uint(mad(3.9843748f, v3028.x, 0.003921569f));
            float v3913 = (v3909 + v3910) * 0.5f;
            float v3917 = (v3909 - v3910) * 0.5f;
            float v3923 = (0.0f <= normal.z) ? 1.0f : -1.0f;
            bool v3925 = 1u == (1u & v3911);
            float v3926 = v3923 * v3015;
            float v3927 = 0.70710677f * saturate((4.047619f * mad(-0.2509804f, float(v3911), v3028.x)));
            precise float v3928 = rcp((v3923 + normal.z));
            float v3929 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
            float v3931 = quantized.x * v3929;
            precise float v3937 = rcp((v3929 + quantized.z));
            float v3940 = asfloat(v3014);
            precise float v3941 = v3928 * v3940;
            float v3943 = (v3940 == 0.0f) ? 0.0f : v3941;
            float v3944 = sqrt(mad(-v3927, v3927, 1.0f));
            float v3945 = mad((v3926 * v3015), v3928, -1.0f);
            float v3947 = (1.0f - abs(v3913)) - abs(v3917);
            float v3948 = v3943 * v3015;
            precise float v3949 = v3937 * quantized.y;
            float v3951 = (quantized.y == 0.0f) ? 0.0f : v3949;
            float v3953 = mad(v3943, v3940, -v3923);
            float v3954 = mad((v3931 * quantized.x), v3937, -1.0f);
            float v3956 = v3951 * quantized.x;
            float v3958 = mad(v3951, quantized.y, -v3929);
            float v3960 = rsqrt(max(mad(v3947, v3947, mad(v3913, v3913, (v3917 * v3917))), 1.1754944e-38f));
            float v3961 = v3925 ? v3944 : v3927;
            float v3963 = v3956 * v3929;
            float v3967 = v3960 * v3947;
            float v3968 = v3925 ? v3927 : v3944;
            float v3969 = mad(v3953, v3968, ((v3961 * v3923) * v3948));
            float v3970 = mad(v3948, v3968, (v3945 * v3961));
            float v3971 = mad(v3968, v3940, (v3961 * v3926));
            float v3972 = v3960 * v3913;
            float v3973 = v3960 * v3917;
            float v3987 = mad((v3972 * v3923), v3948, mad(v3953, v3973, (v3967 * v3940)));
            float v3988 = mad(v3945, v3972, mad(v3948, v3973, (v3967 * v3015)));
            float v3991 = mad(v3967, normal.z, mad(v3972, v3926, (v3973 * v3940)));
            float v4000 = 63.0f * min(max((1.4142135f * mad(v3971, quantized.y, mad(v3970, v3956, (v3969 * v3958)))), -1.0f), 1.0f);
            float v4001 = 63.0f * min(max((1.4142135f * mad(v3971, v3931, mad(v3970, v3954, (v3969 * v3963)))), -1.0f), 1.0f);
            float v4002 = mad(v3991, v3931, mad(v3988, v3954, (v3987 * v3963)));
            float v4009 = 0.015873017f * float(asint(asuint(int(v4000))));
            float v4010 = 0.015873017f * float(asint(asuint(int(v4001))));
            float v4013 = abs(v4009);
            float v4014 = abs(v4010);
            bool v4015 = v4013 < v4014;
            float v4016 = mad(v3991, quantized.y, mad(v3988, v3956, (v3987 * v3958)));
            bool v4019 = 0.0f > (v4010 * v4009);
            float v4022 = (abs(v4002) + mad(v3991, quantized.z, mad(v3988, quantized.x, (v3987 * quantized.y)))) + abs(v4016);
            uint v4023 = v4019 ? 0u : 2u;
            uint v4024 = v4019 ? 2u : 0u;
            bool v4027 = v4019 ? (!v4015) : v4015;
            uint v4028 = v4027 ? 1u : 0u;
            precise float v4029 = rcp(v4022);
            uint v4030 = (1u == ((v3911 >> 1u) & 1u)) ? v4023 : v4024;
            v4045 = v311.w;
            v4046 = v3031;
            v4047 = asuint(mad(0.2509804f, float((v4028 | v4030)), (0.24705882f * min(v4013, v4014))));
            v4048 = mad(((v4016 + v4002) * 0.5f), v4029, 0.5f);
            v4049 = asuint(mad(((v4002 - v4016) * 0.5f), v4029, 0.5f));
        } else {
            uint v3111 = asuint(v3028.w);
            float v3902, v3903;
            uint v3901, v3904, v3905;
            if (12u == (12u & v627)) {
                float v3814 = 0.70710677f * v3028.x;
                uint v3819 = uint(mad(v3028.y, 1.9921874f, 0.003921569f));
                float v3820 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                float v3822 = sqrt(mad(-v3814, v3814, 1.0f));
                float v3824 = v3820 * v3015;
                float v3825 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                precise float v3827 = rcp((v3820 + normal.z));
                bool v3828 = 1u == (1u & v3819);
                precise float v3830 = rcp((v3825 + quantized.z));
                float v3831 = quantized.x * v3825;
                float v3832 = asfloat(v3014);
                precise float v3833 = v3827 * v3832;
                float v3835 = (v3832 == 0.0f) ? 0.0f : v3833;
                float v3837 = v3828 ? v3822 : v3814;
                precise float v3839 = v3830 * quantized.y;
                float v3841 = (quantized.y == 0.0f) ? 0.0f : v3839;
                float v3842 = v3835 * v3015;
                float v3847 = v3841 * quantized.x;
                float v3851 = v3828 ? v3814 : v3822;
                float v3852 = mad(v3842, v3851, (mad((v3824 * v3015), v3827, -1.0f) * v3837));
                float v3853 = mad(mad(v3835, v3832, -v3820), v3851, ((v3837 * v3820) * v3842));
                float v3859 = mad(v3851, v3832, (v3837 * v3824));
                float v3864 = mad(v3859, v3831, mad(v3852, mad((v3831 * quantized.x), v3830, -1.0f), (v3853 * (v3847 * v3825))));
                float v3866 = 1.4142135f * mad(v3859, quantized.y, mad(v3852, v3847, (v3853 * mad(v3841, quantized.y, -v3825))));
                uint v3875 = asuint(mad(saturate((2.007874f * mad(-0.5019608f, float(v3819), v3028.y))), 2.0f, -1.0f));
                uint v3879 = asuint(int((127.0f * min(max((1.4142135f * v3864), -1.0f), 1.0f))));
                float v3882 = 0.007874016f * float(asint(asuint(int((127.0f * min(max(v3866, -1.0f), 1.0f))))));
                float v3883 = 0.007874016f * float(asint(v3879));
                float v3885 = abs(v3882);
                float v3886 = abs(v3883);
                bool v3887 = v3885 < v3886;
                bool v3890 = 0.0f > (v3883 * v3882);
                uint v3892 = v3890 ? (v3875 ^ 0x80000000u) : v3875;
                bool v3894 = v3890 ? (!v3887) : v3887;
                float v3897 = v3894 ? 1.0f : 0.0f;
                v3901 = asuint(mad(0.5019608f, v3897, mad(0.24901961f, asfloat(v3892), 0.24901961f)));
                v3902 = v311.w;
                v3903 = v3028.z;
                v3904 = v3111;
                v3905 = asuint(min(v3885, v3886));
            } else {
                uint v3115 = 4u & v627;
                bool v3116 = 0u == v3115;
                float v3708, v3710, v3711, v3712, v3713, v3714, v3716;
                uint v3707, v3709, v3715, v3717;
                if (v3116) {
                    uint v3119 = asuint(v3028.x);
                    uint v3120 = 32832u & v627;
                    float v3696, v3698, v3699, v3700, v3701, v3703, v3705;
                    uint v3695, v3697, v3702, v3704;
                    if (32832u == v3120) {
                        uint v3601 = uint(mad(v311.w, 7.9687495f, 0.003921569f));
                        bool v3608 = 1u == (1u & v3601);
                        float v3611 = 0.70710677f * saturate((8.225806f * mad(-0.1254902f, float(v3601), v311.w)));
                        uint v3612 = asuint(v3611);
                        uint v3616 = asuint(sqrt(mad(-v3611, v3611, 1.0f)));
                        uint v3617 = v3608 ? v3612 : v3616;
                        uint v3618 = v3608 ? v3616 : v3612;
                        uint v3621 = (1u == ((v3601 >> 1u) & 1u)) ? (v3617 ^ 0x80000000u) : v3617;
                        uint v3624 = (1u == ((v3601 >> 2u) & 1u)) ? (v3618 ^ 0x80000000u) : v3618;
                        float v3625 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                        float v3627 = v3625 * v3015;
                        precise float v3628 = rcp((v3625 + normal.z));
                        float v3631 = asfloat(v3014);
                        precise float v3632 = v3628 * v3631;
                        float v3634 = (v3631 == 0.0f) ? 0.0f : v3632;
                        float v3635 = asfloat(v3624);
                        float v3637 = v3634 * v3015;
                        float v3642 = asfloat(v3621);
                        float v3643 = mad(v3637, v3642, (mad((v3627 * v3015), v3628, -1.0f) * v3635));
                        float v3645 = mad(v3642, v3631, (v3635 * v3627));
                        float v3646 = mad(mad(v3634, v3631, -v3625), v3642, ((v3635 * v3625) * v3637));
                        float v3647 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                        float v3649 = quantized.x * v3647;
                        precise float v3650 = rcp((v3647 + quantized.z));
                        precise float v3653 = v3650 * quantized.y;
                        float v3655 = (quantized.y == 0.0f) ? 0.0f : v3653;
                        float v3656 = v3655 * quantized.x;
                        float v3665 = mad(v3645, v3649, mad(v3643, mad((v3649 * quantized.x), v3650, -1.0f), (v3646 * (v3656 * v3647))));
                        float v3666 = 1.4142135f * mad(v3645, quantized.y, mad(v3643, v3656, (v3646 * mad(v3655, quantized.y, -v3647))));
                        uint v3675 = asuint(int((31.0f * min(max((1.4142135f * v3665), -1.0f), 1.0f))));
                        float v3678 = 0.032258064f * float(asint(asuint(int((31.0f * min(max(v3666, -1.0f), 1.0f))))));
                        float v3679 = 0.032258064f * float(asint(v3675));
                        float v3682 = abs(v3678);
                        float v3683 = abs(v3679);
                        uint v3685 = (0.0f > v3678) ? 2u : 0u;
                        uint v3687 = (0.0f > v3679) ? 4u : 0u;
                        uint v3688 = (v3682 < v3683) ? 1u : 0u;
                        v3695 = v3014;
                        v3696 = v3015;
                        v3697 = v3031;
                        v3698 = normal.z;
                        v3699 = quantized.y;
                        v3700 = quantized.x;
                        v3701 = quantized.z;
                        v3702 = v3119;
                        v3703 = v3028.z;
                        v3704 = v3111;
                        v3705 = mad(0.1254902f, float(((v3685 | v3688) | v3687)), (0.12156863f * min(v3682, v3683)));
                    } else {
                        uint v3123 = 0x10001u & v627;
                        bool v3124 = 0x10001u == v3123;
                        float v3207;
                        uint v3205, v3206, v3208;
                        if (v3124) {
                            float v3127 = mad(v3028.z, 2.0f, -1.0f);
                            float v3128 = mad(v3028.w, 2.0f, -1.0f);
                            float v3131 = (v3127 + v3128) * 0.5f;
                            float v3133 = (v3127 - v3128) * 0.5f;
                            float v3138 = (1.0f - abs(v3131)) - abs(v3133);
                            float v3142 = rsqrt(max(mad(v3138, v3138, mad(v3131, v3131, (v3133 * v3133))), 1.1754944e-38f));
                            float v3143 = v3142 * v3138;
                            float v3144 = v3142 * v3131;
                            float v3145 = v3142 * v3133;
                            float v3147 = asfloat(v3014);
                            float v3150 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                            float v3152 = v3150 * v3015;
                            precise float v3153 = rcp((v3150 + normal.z));
                            precise float v3155 = v3153 * v3147;
                            float v3156 = (v3147 == 0.0f) ? 0.0f : v3155;
                            float v3159 = v3156 * v3015;
                            float v3166 = mad(v3143, normal.z, mad(v3144, v3152, (v3145 * v3147)));
                            float v3168 = mad((v3144 * v3150), v3159, mad(mad(v3156, v3147, -v3150), v3145, (v3143 * v3147)));
                            float v3169 = mad(mad((v3152 * v3015), v3153, -1.0f), v3144, mad(v3159, v3145, (v3143 * v3015)));
                            float v3170 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                            float v3172 = quantized.x * v3170;
                            precise float v3173 = rcp((v3170 + quantized.z));
                            precise float v3175 = v3173 * quantized.y;
                            float v3177 = (quantized.y == 0.0f) ? 0.0f : v3175;
                            float v3179 = v3177 * quantized.x;
                            float v3188 = mad(v3166, v3172, mad(v3169, mad((v3172 * quantized.x), v3173, -1.0f), (v3168 * (v3179 * v3170))));
                            float v3190 = mad(v3166, quantized.y, mad(v3169, v3179, (v3168 * mad(v3177, quantized.y, -v3170))));
                            float v3197 = (abs(v3188) + mad(v3166, quantized.z, mad(v3169, quantized.x, (v3168 * quantized.y)))) + abs(v3190);
                            precise float v3200 = rcp(v3197);
                            v3205 = v3031;
                            v3206 = v3119;
                            v3207 = mad(((v3190 + v3188) * 0.5f), v3200, 0.5f);
                            v3208 = asuint(mad(((v3188 - v3190) * 0.5f), v3200, 0.5f));
                        } else {
                            v3205 = v3123;
                            v3206 = v3120;
                            v3207 = invLength;
                            v3208 = v3023;
                        }
                        float v3589, v3591, v3592, v3593, v3594, v3596;
                        uint v3588, v3590, v3595, v3597;
                        if (v3124) {
                            v3588 = v3014;
                            v3589 = v3015;
                            v3590 = v3205;
                            v3591 = normal.z;
                            v3592 = quantized.y;
                            v3593 = quantized.x;
                            v3594 = quantized.z;
                            v3595 = v3206;
                            v3596 = v3207;
                            v3597 = v3208;
                        } else {
                            uint v3210 = 32768u & v627;
                            bool v3211 = 0u == v3210;
                            float v3501;
                            uint v3499, v3500, v3502;
                            if (v3211) {
                                uint v3214 = 128u & v627;
                                bool v3215 = 0u == v3214;
                                float v3391;
                                uint v3389, v3390, v3392;
                                if (v3215) {
                                    bool v3219 = 3u == (3u & v627);
                                    float v3300;
                                    uint v3301;
                                    if (v3219) {
                                        float v3222 = mad(v3028.z, 2.0f, -1.0f);
                                        float v3223 = mad(v3028.w, 2.0f, -1.0f);
                                        float v3226 = (v3222 + v3223) * 0.5f;
                                        float v3228 = (v3222 - v3223) * 0.5f;
                                        float v3233 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                                        float v3235 = v3233 * v3015;
                                        float v3237 = (1.0f - abs(v3226)) - abs(v3228);
                                        precise float v3239 = rcp((v3233 + normal.z));
                                        float v3240 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                                        float v3242 = quantized.x * v3240;
                                        precise float v3245 = rcp((v3240 + quantized.z));
                                        float v3247 = asfloat(v3014);
                                        precise float v3248 = v3239 * v3247;
                                        float v3250 = (v3247 == 0.0f) ? 0.0f : v3248;
                                        float v3252 = rsqrt(max(mad(v3237, v3237, mad(v3226, v3226, (v3228 * v3228))), 1.1754944e-38f));
                                        precise float v3256 = v3245 * quantized.y;
                                        float v3258 = (quantized.y == 0.0f) ? 0.0f : v3256;
                                        float v3259 = v3250 * v3015;
                                        float v3260 = v3252 * v3237;
                                        float v3261 = v3252 * v3226;
                                        float v3262 = v3252 * v3228;
                                        float v3263 = v3258 * quantized.x;
                                        float v3272 = mad((v3261 * v3233), v3259, mad(mad(v3250, v3247, -v3233), v3262, (v3260 * v3247)));
                                        float v3276 = mad(mad((v3235 * v3015), v3239, -1.0f), v3261, mad(v3259, v3262, (v3260 * v3015)));
                                        float v3279 = mad(v3260, normal.z, mad(v3261, v3235, (v3262 * v3247)));
                                        float v3284 = mad(v3279, v3242, mad(v3276, mad((v3242 * quantized.x), v3245, -1.0f), (v3272 * (v3263 * v3240))));
                                        float v3286 = mad(v3279, quantized.y, mad(v3276, v3263, (v3272 * mad(v3258, quantized.y, -v3240))));
                                        float v3292 = (abs(v3284) + mad(v3279, quantized.z, mad(v3276, quantized.x, (v3272 * quantized.y)))) + abs(v3286);
                                        precise float v3295 = rcp(v3292);
                                        v3300 = mad(((v3286 + v3284) * 0.5f), v3295, 0.5f);
                                        v3301 = asuint(mad(((v3284 - v3286) * 0.5f), v3295, 0.5f));
                                    } else {
                                        v3300 = v3207;
                                        v3301 = v3208;
                                    }
                                    float v3386;
                                    uint v3387;
                                    if (v3219) {
                                        v3386 = v3300;
                                        v3387 = v3301;
                                    } else {
                                        if (4097u == (4097u & v627)) {
                                            float v3307 = mad(v3028.z, 2.0f, -1.0f);
                                            float v3308 = mad(v3028.w, 2.0f, -1.0f);
                                            float v3311 = (v3307 + v3308) * 0.5f;
                                            float v3313 = (v3307 - v3308) * 0.5f;
                                            float v3318 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                                            float v3320 = v3318 * v3015;
                                            float v3322 = (1.0f - abs(v3311)) - abs(v3313);
                                            precise float v3324 = rcp((v3318 + normal.z));
                                            float v3325 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                                            float v3327 = quantized.x * v3325;
                                            precise float v3330 = rcp((v3325 + quantized.z));
                                            float v3332 = asfloat(v3014);
                                            precise float v3333 = v3324 * v3332;
                                            float v3335 = (v3332 == 0.0f) ? 0.0f : v3333;
                                            float v3337 = rsqrt(max(mad(v3322, v3322, mad(v3311, v3311, (v3313 * v3313))), 1.1754944e-38f));
                                            precise float v3341 = v3330 * quantized.y;
                                            float v3343 = (quantized.y == 0.0f) ? 0.0f : v3341;
                                            float v3344 = v3335 * v3015;
                                            float v3345 = v3337 * v3322;
                                            float v3346 = v3337 * v3311;
                                            float v3347 = v3337 * v3313;
                                            float v3348 = v3343 * quantized.x;
                                            float v3357 = mad((v3346 * v3318), v3344, mad(mad(v3335, v3332, -v3318), v3347, (v3345 * v3332)));
                                            float v3361 = mad(mad((v3320 * v3015), v3324, -1.0f), v3346, mad(v3344, v3347, (v3345 * v3015)));
                                            float v3364 = mad(v3345, normal.z, mad(v3346, v3320, (v3347 * v3332)));
                                            float v3369 = mad(v3364, v3327, mad(v3361, mad((v3327 * quantized.x), v3330, -1.0f), (v3357 * (v3348 * v3325))));
                                            float v3371 = mad(v3364, quantized.y, mad(v3361, v3348, (v3357 * mad(v3343, quantized.y, -v3325))));
                                            float v3377 = (abs(v3369) + mad(v3364, quantized.z, mad(v3361, quantized.x, (v3357 * quantized.y)))) + abs(v3371);
                                            precise float v3380 = rcp(v3377);
                                            v3386 = mad(((v3371 + v3369) * 0.5f), v3380, 0.5f);
                                            v3387 = asuint(mad(((v3369 - v3371) * 0.5f), v3380, 0.5f));
                                        } else {
                                            v3386 = v3028.z;
                                            v3387 = v3111;
                                        }
                                    }
                                    v3389 = v3031;
                                    v3390 = v3119;
                                    v3391 = v3386;
                                    v3392 = v3387;
                                } else {
                                    v3389 = v3214;
                                    v3390 = v3206;
                                    v3391 = v3207;
                                    v3392 = v3208;
                                }
                                float v3496;
                                uint v3494, v3495, v3497;
                                if (v3215) {
                                    v3494 = v3389;
                                    v3495 = v3390;
                                    v3496 = v3391;
                                    v3497 = v3392;
                                } else {
                                    float v3395 = 0.70710677f * v3028.x;
                                    uint v3396 = asuint(v3395);
                                    uint v3397 = uint((255.0f * v3028.y));
                                    uint v3403 = asuint(sqrt(saturate(mad(-v3395, v3395, 1.0f))));
                                    uint v3404 = 128u & v3397;
                                    float v3407 = saturate((0.06666667f * float((15u & v3397))));
                                    bool v3409 = 1u == ((v3397 >> 4u) & 1u);
                                    uint v3410 = v3409 ? v3396 : v3403;
                                    uint v3411 = v3409 ? v3403 : v3396;
                                    uint v3416 = (1u == ((v3397 >> 5u) & 1u)) ? (v3411 ^ 0x80000000u) : v3411;
                                    uint v3419 = (1u == ((v3397 >> 6u) & 1u)) ? (v3410 ^ 0x80000000u) : v3410;
                                    float v3422 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                                    float v3424 = v3422 * v3015;
                                    precise float v3425 = rcp((v3422 + normal.z));
                                    float v3427 = asfloat(v3014);
                                    precise float v3428 = v3425 * v3427;
                                    float v3430 = (v3427 == 0.0f) ? 0.0f : v3428;
                                    float v3432 = v3430 * v3015;
                                    float v3435 = asfloat(v3416);
                                    float v3440 = asfloat(v3419);
                                    float v3441 = mad(v3432, v3440, (mad((v3424 * v3015), v3425, -1.0f) * v3435));
                                    float v3442 = mad(v3440, v3427, (v3435 * v3424));
                                    float v3443 = mad(mad(v3430, v3427, -v3422), v3440, ((v3435 * v3422) * v3432));
                                    float v3448 = rsqrt(max(mad(v3442, v3442, mad(v3441, v3441, (v3443 * v3443))), 1.1754944e-38f));
                                    float v3449 = v3441 * v3448;
                                    float v3450 = v3443 * v3448;
                                    float v3451 = v3442 * v3448;
                                    float v3452 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                                    float v3454 = quantized.x * v3452;
                                    precise float v3455 = rcp((v3452 + quantized.z));
                                    precise float v3457 = v3455 * quantized.y;
                                    float v3459 = (quantized.y == 0.0f) ? 0.0f : v3457;
                                    float v3461 = v3459 * quantized.x;
                                    float v3469 = mad(v3451, quantized.y, mad(v3449, v3461, (v3450 * mad(v3459, quantized.y, -v3452))));
                                    float v3470 = mad(v3451, v3454, mad(v3449, mad((v3454 * quantized.x), v3455, -1.0f), (v3450 * (v3461 * v3452))));
                                    float v3472 = abs(v3469);
                                    float v3473 = abs(v3470);
                                    uint v3476 = (0.0f > v3470) ? 2u : 0u;
                                    uint v3478 = (v3472 < v3473) ? 1u : 0u;
                                    uint v3479 = (0.0f > v3469) ? 4u : 0u;
                                    uint v3488 = ((((v3476 | v3479) | v3478) << 4u) | v3404) | uint(mad(15.0f, v3407, 0.5f));
                                    v3494 = asuint((0.003921569f * float(v3488)));
                                    v3495 = asuint((1.4142135f * min(v3472, v3473)));
                                    v3496 = v3028.z;
                                    v3497 = v3111;
                                }
                                v3499 = v3494;
                                v3500 = v3495;
                                v3501 = v3496;
                                v3502 = v3497;
                            } else {
                                v3499 = v3210;
                                v3500 = v3206;
                                v3501 = v3207;
                                v3502 = v3208;
                            }
                            if (v3211) {
                                v3588 = v3014;
                                v3589 = v3015;
                                v3590 = v3499;
                                v3591 = normal.z;
                                v3592 = quantized.y;
                                v3593 = quantized.x;
                                v3594 = quantized.z;
                                v3595 = v3500;
                                v3596 = v3501;
                                v3597 = v3502;
                            } else {
                                uint v3505 = uint((255.0f * v3028.y));
                                bool v3507 = 1u == (1u & v3505);
                                float v3512 = 0.70710677f * v3028.z;
                                uint v3513 = asuint(v3512);
                                uint v3517 = asuint(sqrt(mad(-v3512, v3512, 1.0f)));
                                uint v3518 = v3507 ? v3513 : v3517;
                                uint v3519 = v3507 ? v3517 : v3513;
                                uint v3522 = (1u == ((v3505 >> 1u) & 1u)) ? (v3518 ^ 0x80000000u) : v3518;
                                uint v3524 = (1u == ((v3505 >> 2u) & 1u)) ? (v3519 ^ 0x80000000u) : v3519;
                                float v3526 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                                float v3528 = v3526 * v3015;
                                precise float v3529 = rcp((v3526 + normal.z));
                                float v3530 = asfloat(v3014);
                                precise float v3531 = v3529 * v3530;
                                float v3533 = (v3530 == 0.0f) ? 0.0f : v3531;
                                float v3534 = v3533 * v3015;
                                float v3539 = asfloat(v3524);
                                float v3544 = asfloat(v3522);
                                float v3545 = mad(v3534, v3544, (mad((v3528 * v3015), v3529, -1.0f) * v3539));
                                float v3546 = mad(v3544, v3530, (v3539 * v3528));
                                float v3547 = mad(mad(v3533, v3530, -v3526), v3544, ((v3539 * v3526) * v3534));
                                float v3548 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                                float v3550 = quantized.x * v3548;
                                precise float v3551 = rcp((v3548 + quantized.z));
                                precise float v3552 = v3551 * quantized.y;
                                float v3554 = (quantized.y == 0.0f) ? 0.0f : v3552;
                                float v3555 = v3554 * quantized.x;
                                float v3557 = mad((v3550 * quantized.x), v3551, -1.0f);
                                float v3558 = v3555 * v3548;
                                float v3565 = 1.4142135f * mad(v3546, quantized.y, mad(v3545, v3555, (v3547 * mad(v3554, quantized.y, -v3548))));
                                float v3569 = mad(v3546, v3550, mad(v3545, v3557, (v3547 * v3558)));
                                float v3575 = float(asint(asuint(int((255.0f * min(max(v3565, -1.0f), 1.0f))))));
                                float v3578 = 0.003921569f * abs(v3575);
                                uint v3580 = asuint(int((255.0f * min(max((1.4142135f * v3569), -1.0f), 1.0f))));
                                float v3583 = 0.003921569f * abs(float(asint(v3580)));
                                v3588 = asuint(v3578);
                                v3589 = v3583;
                                v3590 = v3031;
                                v3591 = v3557;
                                v3592 = v3569;
                                v3593 = v3558;
                                v3594 = v3554;
                                v3595 = v3119;
                                v3596 = min(v3578, v3583);
                                v3597 = v3111;
                            }
                        }
                        v3695 = v3588;
                        v3696 = v3589;
                        v3697 = v3590;
                        v3698 = v3591;
                        v3699 = v3592;
                        v3700 = v3593;
                        v3701 = v3594;
                        v3702 = v3595;
                        v3703 = v3596;
                        v3704 = v3597;
                        v3705 = v311.w;
                    }
                    v3707 = v3695;
                    v3708 = v3696;
                    v3709 = v3697;
                    v3710 = v3705;
                    v3711 = v3698;
                    v3712 = v3699;
                    v3713 = v3700;
                    v3714 = v3701;
                    v3715 = v3702;
                    v3716 = v3703;
                    v3717 = v3704;
                } else {
                    v3707 = v3014;
                    v3708 = v3015;
                    v3709 = v562;
                    v3710 = v311.w;
                    v3711 = normal.z;
                    v3712 = quantized.y;
                    v3713 = quantized.x;
                    v3714 = quantized.z;
                    v3715 = v3115;
                    v3716 = invLength;
                    v3717 = v3023;
                }
                float v3810;
                uint v3808, v3809, v3811;
                if (v3116) {
                    v3808 = v3709;
                    v3809 = v3715;
                    v3810 = v3716;
                    v3811 = v3717;
                } else {
                    float v3721 = 0.70710677f * v3028.x;
                    float v3723 = (0.0f <= v3714) ? 1.0f : -1.0f;
                    float v3725 = (0.0f <= v3711) ? 1.0f : -1.0f;
                    uint v3727 = uint(mad(v3028.y, 1.9921874f, 0.003921569f));
                    precise float v3728 = rcp((v3723 + v3714));
                    precise float v3731 = rcp((v3725 + v3711));
                    bool v3733 = 1u == (1u & v3727);
                    precise float v3736 = v3728 * v3712;
                    float v3738 = (v3712 == 0.0f) ? 0.0f : v3736;
                    float v3741 = sqrt(mad(-v3721, v3721, 1.0f));
                    float v3742 = asfloat(v3707);
                    precise float v3743 = v3731 * v3742;
                    float v3745 = (v3742 == 0.0f) ? 0.0f : v3743;
                    float v3746 = v3738 * v3713;
                    uint v3748 = asuint(mad(saturate((2.007874f * mad(-0.5019608f, float(v3727), v3028.y))), 2.0f, -1.0f));
                    float v3751 = v3745 * v3708;
                    float v3753 = v3733 ? v3741 : v3721;
                    float v3755 = v3725 * v3708;
                    float v3757 = v3733 ? v3721 : v3741;
                    float v3758 = mad(mad(v3745, v3742, -v3725), v3757, ((v3753 * v3725) * v3751));
                    float v3761 = mad(v3757, v3742, (v3753 * v3755));
                    float v3765 = v3713 * v3723;
                    float v3769 = mad(v3751, v3757, (mad((v3755 * v3708), v3731, -1.0f) * v3753));
                    float v3772 = 1.4142135f * mad(v3761, v3712, mad(v3769, v3746, (v3758 * mad(v3738, v3712, -v3723))));
                    float v3780 = mad(v3761, v3765, mad(v3769, mad((v3765 * v3713), v3728, -1.0f), (v3758 * (v3746 * v3723))));
                    float v3783 = 0.007874016f * float(asint(asuint(int((127.0f * min(max(v3772, -1.0f), 1.0f))))));
                    uint v3787 = asuint(int((127.0f * min(max((1.4142135f * v3780), -1.0f), 1.0f))));
                    float v3789 = 0.007874016f * float(asint(v3787));
                    float v3791 = abs(v3783);
                    float v3792 = abs(v3789);
                    bool v3795 = 0.0f > (v3789 * v3783);
                    uint v3797 = v3795 ? (v3748 ^ 0x80000000u) : v3748;
                    bool v3802 = (v3791 < v3792) ? (!v3795) : v3795;
                    float v3803 = v3802 ? 1.0f : 0.0f;
                    v3808 = asuint(mad(0.5019608f, v3803, mad(0.24901961f, asfloat(v3797), 0.24901961f)));
                    v3809 = asuint(min(v3791, v3792));
                    v3810 = v3028.z;
                    v3811 = v3111;
                }
                v3901 = v3808;
                v3902 = v3710;
                v3903 = v3810;
                v3904 = v3811;
                v3905 = v3809;
            }
            v4045 = v3902;
            v4046 = v3901;
            v4047 = v3905;
            v4048 = v3903;
            v4049 = v3904;
        }
        gbuffer4[pixel] = float4(asfloat(v4047), asfloat(v4046), v4048, asfloat(v4049));
        gbuffer0[pixel] = float4(v2936, normalBytes(packed));
        v4058 = v4045;
    }
    if (and((0u == (9344u & v627)), (0u != (v547 | v2946)))) {
        float v4070 = sqrt((1.0f - sqrt((1.0f - v2939))));
        bool v4071 = 44u == (44u & v627);
        float v4075, v4076;
        if (v4071) {
            gbuffer2[pixel] = float4(v4070, v311.y, v311.z, v4058);
            v4075 = v311.y;
            v4076 = v311.z;
        } else {
            v4075 = v2937;
            v4076 = v2938;
        }
        if (!v4071) {
            float v4085 = sqrt((1.0f - sqrt((1.0f - v4076))));
            gbuffer2[pixel] = float4(v4070, sqrt((1.0f - sqrt((1.0f - v4075)))), v4085, v4058);
        }
    }
    float4 v4088 = gbuffer1[pixel];
    gbuffer1[pixel] = float4(v4088.x, v2947, v4088.z, v4088.w);
    if (0.02f < v2940) {
        uint packed = packNormal(float3(v2437, v2438, v2436));
        gbuffer5[pixel] = float4(normalBytes(packed), 1.0f - v2945);
    }
}
