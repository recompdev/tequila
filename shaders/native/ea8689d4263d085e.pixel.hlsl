// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo ea8689d4263d085e.pixel.dxil shaders/native/ea8689d4263d085e.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo ea8689d4263d085e.quad-mask-pixel.dxil shaders/native/ea8689d4263d085e.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: d4e271f1de7b82fb
#else
// BINDS: 00e52b9c0e007e8a
#endif
// PS_RasterizeWaterIndirectHW_DepthOffset_81fb48ad_Wrapped: writes down which water a pixel shows.
//
// The title's program, value for value (vN is its translation's %N), but for three things. None of them changes a bit:
// - The scene's depth is not the depth test's: the pass may move a pixel towards the eye, so the card cannot reject water behind
//   the scene early. All of it was shaded and thrown away at the very end. Now it goes as soon as the scene's depth is known,
//   unless a fine wave could still lift it.
// - A fine wave lifts a pixel or it does not, and part of that is known without a texture: that part comes first. Where the
//   strength of the wave is above 10 the four textures have no say at all.
// - The size of a water body's mask is asked for once, by its own descriptor, not in two walks through the wave.

#ifdef QUAD_MASK
// Word 11 is the coverage of the quad, 12 nought, 13 where the raw views start.
#define NOUGHT cb0[3u].xxxx
#define STARTS yyyy
#else
// Word 11 is nought, 12 where the raw views start.
#define NOUGHT cb0[2u]
#define STARTS xyzw
#endif
cbuffer CB0 : register(b0, space0) { uint4 cb0[4]; }
Texture2D<float4> t2_5 : register(t5, space2);
Texture2D<float4> t2_4 : register(t4, space2);
ByteAddressBuffer t1_128 : register(t128, space1);
ByteAddressBuffer t1_129 : register(t129, space1);
SamplerState smp0 : register(s0, space0);
ByteAddressBuffer t2_0 : register(t0, space2);
ByteAddressBuffer t2_1 : register(t1, space2);
cbuffer CB129 : register(b129, space1) { float4 cb129[4096]; }
cbuffer CB128 : register(b128, space1) { float4 cb128[4096]; }
SamplerState smp1 : register(s1, space0);
Texture2D<float4> t2_2 : register(t2, space2);
Texture2DArray<float4> t2_3 : register(t3, space2);
Texture2DArray<float4> t2_6 : register(t6, space2);
ByteAddressBuffer t1_252 : register(t252, space1);
uint ubfe(uint w, uint o, uint v) { w &= 31u; o &= 31u; return w == 0u ? 0u : w + o < 32u ? (v << (32u - w - o)) >> (32u - w) : v >> o; }
uint4 getDims(Texture2D<float4> t, uint mip) { uint4 d = 0u; t.GetDimensions(mip, d.x, d.y, d.w); return d; }

struct Input {
    noperspective centroid float4 pos : SV_Position;
    nointerpolation uint uv0 : TEXCOORD0;
    nointerpolation uint front : SV_IsFrontFace;
    float3 uv1 : TEXCOORD1;
    float uv4 : TEXCOORD4;
    float2 uv2 : TEXCOORD2;
    float2 uv6 : TEXCOORD6;
    float4 uv5 : TEXCOORD5;
    float3 normal0 : NORMAL0;
    float uv3 : TEXCOORD3;
};
struct Output {
    uint rt0 : SV_Target0;
    float2 rt1 : SV_Target1;
    float depth : SV_DepthGreaterEqual;
};

Output main(Input input)
{
    Output output;
    uint v230, v248;
    uint4 v244;
    uint v470, v471;
    bool v472;
    uint4 v3 = NOUGHT;
    uint4 v7 = NOUGHT;
    uint4 v10 = cb0[2u + v7.w];
#ifdef QUAD_MASK
    if (((v10.w >> ((uint(input.pos.x) & 1u) | ((uint(input.pos.y) & 1u) << 1u))) & 1u) == 0u) discard;
#endif
    uint v14 = uint(int(input.pos.x));
    uint v16 = uint(int(input.pos.y));
    float4 v17 = t2_5.Load(int3(v14, v16, 0u));
    float4 v21 = t2_4.Load(int3(v14, v16, 0u));
    uint4 v24 = cb0[3u + v7.w].STARTS;
    uint v27 = (v24.x & 3u) << 2u;
    uint v28 = 8u + v27;
    float4 v31 = t1_128.Load<float4>(v28);
    float4 v37 = t1_128.Load<float4>(24u + v27);
    float3 v43 = t1_128.Load<float3>(40u + v27);
    float4 v48 = t1_128.Load<float4>(68u + v27);
    uint v53 = v24.x & 12u;
    float v57 = t1_129.Load<float>(308u + v53);
    float v63 = mad(-((float(int(v16)) + 0.5f) * 2.0f), v48.w, 1.0f);
    float v67 = mad((float(int(v14)) + 0.5f) * 2.0f, v48.z, -1.0f);
    float v71 = mad(v37.y, v67, mad(v37.z, v63, v37.w));
    float v72 = mad(v31.z, v67, mad(v31.w, v63, v37.x));
    float v73 = mad(v43.x, v67, mad(v63, v43.y, v43.z));
    float v74 = v31.y + 1.0f;
    float v77 = 1.0f / (v74 - input.pos.z);
    float v82 = ((v31.x == 0.0f) || (v77 == 0.0f)) ? 0.0f : (v31.x * v77);
    bool v84 = v82 == 0.0f;
    float v87 = (v84 || (v71 == 0.0f)) ? 0.0f : (v82 * v71);
    float v91 = (v84 || (v73 == 0.0f)) ? 0.0f : (v82 * v73);
    float v92 = v74 - v21.x;
    float v93 = 1.0f / v92;
    float v97 = 1.0f / (v74 - abs(v17.x));
    float v103 = (v84 || (v72 == 0.0f)) ? 0.0f : (v82 * v72);
    float v105 = 1.0f / (v57 * (-2.0f));
    float v111 = 1.0f / (((((v31.x * v93) - (v31.x * v97)) * v105) * v92) + v31.x);
    float v117 = ((-(v31.x * v92)) * v111) + v74;
    // Water behind the scene that has no fine wave to lift it is thrown away at the end whatever it looks like.
    [branch] if ((v117 > input.pos.z) && !((0.0f <= input.uv4) && (1e+01f > input.uv4))) {
        discard;
        return output;
    }
    uint v121 = asuint(input.uv3);
    [branch] if (0.0f > input.uv4) {
        uint v126 = t1_129.Load(1520u + v53);
        uint v129 = (v24.x >> 28u) & 12u;
        uint v131 = 16383u & input.uv0;
        uint v132 = v131 * 84u;
        uint4 v137 = t2_0.Load4((v132 + v129) + 68u);
        uint v142 = t2_0.Load((v132 + 52u) + v129);
        float v146 = float(((v126 + 9u) & 63u));
        float v151 = frac(mad(0.06711056f, mad(5.588238f, v146, input.pos.x), 0.00583715f * mad(5.588238f, v146, input.pos.y)));
        float v155 = frac(52.982918f * ((v151 >= 1.0f) ? 0.99999994f : v151));
        float v157 = (v155 >= 1.0f) ? 0.99999994f : v155;
        float v158 = f16tof32(v137.w);
        float v159 = abs(v158);
        [branch] if (1u == ((0.0f > v158) ? ((!(v157 > (1.0f - v159))) ? 1u : 0u) : ((v157 > v159) ? 1u : 0u))) {
            discard;
            return output;
        } else {
            uint v466;
            bool v171 = (0u != v142) && (0.0f > input.uv3);
            [branch] if (v171) {
                float v461;
                float2 v176 = t2_0.Load<float2>((v132 + 16u) + v129);
                float2 v181 = t2_0.Load<float2>((v132 + 28u) + v129);
                float v185 = v103 - v176.x;
                float v187 = 1.0f / (v181.x - v176.x);
                float v189 = (v185 == 0.0f) ? 0.0f : (v185 * v187);
                float v190 = v87 - v181.y;
                float v193 = 1.0f / (v176.y - v181.y);
                float v195 = (v190 == 0.0f) ? 0.0f : (v190 * v193);
                Texture2D<float4> tex199 = ResourceDescriptorHeap[NonUniformResourceIndex(min(v142 & 0x7ffffffu, 0x9423eu))];
                float4 v200 = tex199.SampleLevel(smp0, float2(v189, v195), 0.0f);
                uint v202 = 0xfffffu & v137.x;
                uint v204 = v142 << 5u;
                [branch] if (0xfffffu != v202) {
                    v244 = getDims(tex199, 0u);
                    uint v223 = v244.x - 1u;
                    v248 = (v223 >> 2u) & 0x3fffu;
                    v230 = (v223 & 3u) | ((v248 | ((v244.y - 1u) << 14u)) << 2u);
                    uint v262 = asuint(float(int(uint(int(float(int(((((v248 | ((v244.y - 1u) << 14u)) >> 14u) & 0xffffu) + 1u))))))));
                    uint v263 = WaveReadLaneFirst(v262);
                    bool v264 = IsHelperLane();
                    float v267 = abs((-0.5f) + v189);
                    float v268 = v267 + v267;
                    float v273 = float(int(uint(int(float(int(((v230 & 65535u) + 1u)))))));
                    float v274 = 1.0f / v273;
                    float v275 = 1.0f - v274;
                    float v277 = asfloat((v264 ? v262 : v263));
                    float v278 = 1.0f / v277;
                    float v279 = 1.0f - v278;
                    float v281 = abs((-0.5f) + v195);
                    float v282 = v281 + v281;
                    [branch] if ((v268 > v275) || (v282 > v279)) {
                        float v369;
                        uint v292 = (v202 << 5u) + ((v24.x >> 26u) & 12u);
                        uint4 v295 = t2_1.Load4(v292);
                        uint4 v301 = t2_1.Load4(v292 + 16u);
                        bool v310 = 0.5f < v189;
                        uint v311 = v310 ? v295.y : v295.x;
                        bool v312 = 0.5f < v195;
                        uint v313 = v312 ? v295.z : v295.w;
                        float v316 = (0xffffffffu != v311) ? saturate((0.5f * v273) * (v268 - v275)) : 0.0f;
                        float v319 = (0xffffffffu != v313) ? saturate((v277 * 0.5f) * (v282 - v279)) : 0.0f;
                        float v320 = 1.0f - v319;
                        float v321 = 1.0f - v316;
                        float v323 = (v321 * v200.w) * v320;
                        float v324 = v321 * v319;
                        float v325 = v320 * v316;
                        float v327 = v319 * v316;
                        [branch] if (!(0.0f < v325)) {
                            v369 = v323;
                        } else {
                            uint v329 = 0x7fffffc0u - v129;
                            uint v330 = v311 * 84u;
                            float2 v334 = t2_0.Load<float2>(min(v330 + 16u, v329) + v129);
                            float2 v340 = t2_0.Load<float2>(min(v330 + 28u, v329) + v129);
                            uint v346 = t2_0.Load(min(v330 + 52u, v329) + v129);
                            float v349 = v103 - v334.x;
                            float v351 = 1.0f / (v340.x - v334.x);
                            float v354 = v87 - v340.y;
                            float v357 = 1.0f / (v334.y - v340.y);
                            Texture2D<float4> tex363 = ResourceDescriptorHeap[NonUniformResourceIndex(min(v346 & 0x7ffffffu, 0x9423eu))];
                            float4 v364 = tex363.SampleLevel(smp0, float2((v349 == 0.0f) ? 0.0f : (v349 * v351), (v354 == 0.0f) ? 0.0f : (v354 * v357)), 0.0f);
                            v369 = mad(v364.w, v325, v323);
                        }
                        float v412;
                        [branch] if (!(0.0f < v324)) {
                            v412 = v369;
                        } else {
                            uint v372 = 0x7fffffc0u - v129;
                            uint v373 = v313 * 84u;
                            float2 v377 = t2_0.Load<float2>(min(v373 + 16u, v372) + v129);
                            float2 v383 = t2_0.Load<float2>(min(v373 + 28u, v372) + v129);
                            uint v389 = t2_0.Load(min(v373 + 52u, v372) + v129);
                            float v392 = v103 - v377.x;
                            float v394 = 1.0f / (v383.x - v377.x);
                            float v397 = v87 - v383.y;
                            float v400 = 1.0f / (v377.y - v383.y);
                            Texture2D<float4> tex406 = ResourceDescriptorHeap[NonUniformResourceIndex(min(v389 & 0x7ffffffu, 0x9423eu))];
                            float4 v407 = tex406.SampleLevel(smp0, float2((v392 == 0.0f) ? 0.0f : (v392 * v394), (v397 == 0.0f) ? 0.0f : (v397 * v400)), 0.0f);
                            v412 = mad(v407.w, v324, v369);
                        }
                        [branch] if (!(0.0f < v327)) {
                            v461 = v412;
                        } else {
                            uint v417 = v310 ? (v312 ? v301.y : v301.w) : (v312 ? v301.x : v301.z);
                            uint v421 = 0x7fffffc0u - v129;
                            uint v422 = ((0xffffffffu == v417) ? uint(max(int(v311), int(v313))) : v417) * 84u;
                            float2 v426 = t2_0.Load<float2>(min(v422 + 16u, v421) + v129);
                            float2 v432 = t2_0.Load<float2>(min(v422 + 28u, v421) + v129);
                            uint v438 = t2_0.Load(min(v422 + 52u, v421) + v129);
                            float v441 = v103 - v426.x;
                            float v443 = 1.0f / (v432.x - v426.x);
                            float v446 = v87 - v432.y;
                            float v449 = 1.0f / (v426.y - v432.y);
                            Texture2D<float4> tex455 = ResourceDescriptorHeap[NonUniformResourceIndex(min(v438 & 0x7ffffffu, 0x9423eu))];
                            float4 v456 = tex455.SampleLevel(smp0, float2((v441 == 0.0f) ? 0.0f : (v441 * v443), (v446 == 0.0f) ? 0.0f : (v446 * v449)), 0.0f);
                            v461 = mad(v456.w, v327, v412);
                        }
                    } else {
                        v461 = v200.w;
                    }
                } else {
                    v461 = v200.w;
                }
                v466 = asuint(saturate(1.1111112f * v461));
            } else {
                v466 = v142;
            }
            v470 = (v171 ? v466 : (0x7fffffffu & v121));
            v471 = v131;
            v472 = true;
        }
    } else {
        v470 = v121;
        v471 = asuint(v74);
        v472 = false;
    }
    uint v489;
    [branch] if (v472) {
        v489 = v471;
    } else {
        v489 = ((uint((127.0f * saturate(mad(0.43478262f, input.uv2.y, 0.5f)))) | (uint((127.0f * saturate(mad(0.43478262f, input.uv2.x, 0.5f)))) << 7u)) | 16384u);
    }
    uint v1285;
    float v1286;
    float v491 = v103 + input.uv1.x;
    float v493 = v87 + input.uv1.y;
    bool v494 = v491 == 0.0f;
    float4 v498 = cb129[26u + v3.w];
    float4 v512 = cb129[27u + v3.w];
    float4 v520 = cb129[28u + v3.w];
    float v523 = v91 + input.uv1.z;
    float4 v530 = cb129[29u + v3.w];
    float v534 = v530.x + mad(v520.x, v523, mad(v512.x, v493, ((v498.x == 0.0f) || v494) ? 0.0f : (v498.x * v491)));
    float v536 = v530.y + mad(v520.y, v523, mad(v512.y, v493, v498.y * v491));
    float v537 = 1.0f / (v530.w + mad(v520.w, v523, mad(v512.w, v493, ((v498.w == 0.0f) || v494) ? 0.0f : (v498.w * v491))));
    float v547 = mad(((v534 == 0.0f) || (v537 == 0.0f)) ? 0.0f : (v534 * v537), 0.5f, 0.5f);
    bool v556 = (input.pos.z < v117) && ((0.0f <= input.uv4) && ((1e+01f) > input.uv4));
    [branch] if (v556) {
        float v630;
        float v561 = (input.uv5.y * 2.0f) + (-1.0f);
        float v565 = (input.uv5.w * 2.0f) + (-1.0f);
        float4 v571 = cb128[30u + v3.w];
        uint v584 = uint((255.0f * input.uv5.z));
        uint v585 = v584 >> 6u;
        bool v586 = 3u == v585;
        uint v591 = v586 ? ((v584 >> 5u) & 0x1u) : ((0u == v585) ? 1u : 0u);
        float v592 = frac(v586 ? (7.96875f * input.uv5.z) : (3.984375f * input.uv5.z));
        uint4 v597 = asuint(cb128[33u + v3.w]);
        uint v599 = ubfe(8u, v585 << 3u, v597.y);
        bool v600 = 1u == v585;
        uint4 v602 = asuint(cb128[35u + v3.w]);
        bool v606 = 2u == v585;
        uint v610 = v586 ? v602.w : (v606 ? v602.z : (v600 ? v602.y : v602.x));
        uint4 v612 = asuint(cb128[34u + v3.w]);
        float v622 = (((v592 >= 1.0f) ? 0.99999994f : v592) * (6e+01f)) + (-5.0f);
        [branch] if (0u == v591) {
            float4 v626 = cb128[33u + v3.w];
            v630 = (v626.z + v622);
        } else {
            v630 = v622;
        }
        float v1283;
        float v631 = asfloat(v610);
        float v632 = v631 * v630;
        float v635 = (!(51.649773f < v632)) ? (saturate(1.1860465f * ((-0.15686275f) + sqrt((v561 * v561) + (v565 * v565)))) * ((v571.y == 0.0f) ? 1.0f : 0.0f)) : 0.0f;
        [branch] if ((0.0f < v635) && (0u != v591)) {
            // The wave shows the pixel only where it reaches in front of the scene, which no texture has a say in.
            float2 v640 = t1_128.Load<float2>(v28);
            float v646 = abs(v91);
            float v648 = mad(v91, v91, mad(v103, v103, v87 * v87));
            float v650 = abs(rsqrt(v648));
            float v658 = mad(saturate(0.02f * sqrt(v648)), 0.49f, 0.01f);
            float v660 = 1.0f / (((v650 == 0.0f) || (v646 == 0.0f)) ? 0.0f : (v650 * v646));
            float v661 = min(2.0f, v660);
            float v666 = v640.y + 1.0f;
            float v667 = v666 - v117;
            float v675 = 1.0f / mad(((v661 == 0.0f) || (v658 == 0.0f)) ? 0.0f : (v661 * v658), v667, v640.x);
            [branch] if (!(input.pos.z > mad(-(((v640.x == 0.0f) || (v667 == 0.0f)) ? 0.0f : (v640.x * v667)), v675, v666))) {
                discard;
                return output;
            }
            // Above 10 the wave is whole: v1274 is 1 whatever the textures hold.
            [branch] if (!((1e+01f) < v632)) {
                float v645 = (v632 == 0.0f) ? 0.0f : (0.1f * v632);
                bool v679 = input.uv5.x == 0.0f;
                float v680 = v679 ? 0.0f : (512.0f * input.uv5.x);
                float v682 = v679 ? 0.0f : (5.12f * input.uv5.x);
                float v683 = frac(v682);
                float v685 = (v683 >= 1.0f) ? 0.99999994f : v683;
                float v687 = v679 ? 0.0f : (458.752f * input.uv5.x);
                float v688 = frac(v687);
                float v690 = (v688 >= 1.0f) ? 0.99999994f : v688;
                float v691 = floor(v682);
                float v695 = floor(v687);
                float v699 = 1.0f + v691;
                float v703 = 1.0f + v695;
                float v707 = frac((v691 == 0.0f) ? 0.0f : (3.1415927f * v691));
                float v709 = (v707 >= 1.0f) ? 0.99999994f : v707;
                float v710 = frac((v695 == 0.0f) ? 0.0f : (3.1415927f * v695));
                float v712 = (v710 >= 1.0f) ? 0.99999994f : v710;
                float v713 = frac((v699 == 0.0f) ? 0.0f : (3.1415927f * v699));
                float v715 = (v713 >= 1.0f) ? 0.99999994f : v713;
                float v716 = frac((v703 == 0.0f) ? 0.0f : (3.1415927f * v703));
                float v718 = (v716 >= 1.0f) ? 0.99999994f : v716;
                float v719 = mad(v685, -2.0f, 3.0f);
                float v721 = v685 * v685;
                float v727 = 37.44f + v709;
                float v731 = ((v727 == 0.0f) || (v709 == 0.0f)) ? 0.0f : (v727 * v709);
                float v733 = 37.44f + v715;
                float v737 = ((v733 == 0.0f) || (v715 == 0.0f)) ? 0.0f : (v733 * v715);
                float v739 = 37.44f + v712;
                float v743 = ((v739 == 0.0f) || (v712 == 0.0f)) ? 0.0f : (v739 * v712);
                float v745 = 37.44f + v718;
                float v749 = ((v745 == 0.0f) || (v718 == 0.0f)) ? 0.0f : (v745 * v718);
                float v756 = mad(v690, -2.0f, 3.0f);
                float v758 = v690 * v690;
                float v763 = frac(mad(v731, v731, v731 * v731));
                float v765 = (v763 >= 1.0f) ? 0.99999994f : v763;
                float v768 = frac(mad(v737, v737, v737 * v737));
                float v771 = frac(mad(v743, v743, v743 * v743));
                float v773 = (v771 >= 1.0f) ? 0.99999994f : v771;
                float v774 = frac(mad(v749, v749, v749 * v749));
                float v782 = mad(-2.0f, mad(((v721 == 0.0f) || (v719 == 0.0f)) ? 0.0f : (v721 * v719), ((v768 >= 1.0f) ? 0.99999994f : v768) - v765, v765), asfloat((v586 ? v612.w : (v606 ? v612.z : (v600 ? v612.y : v612.x)))));
                float v783 = mad(-0.05f, mad(((v758 == 0.0f) || (v756 == 0.0f)) ? 0.0f : (v758 * v756), ((v774 >= 1.0f) ? 0.99999994f : v774) - v773, v773), v782);
                float v784 = frac(v783);
                float v786 = (v784 >= 1.0f) ? 0.99999994f : v784;
                float v790 = exp2(0.6666667f * log2(mad(0.15f, v632, -0.5f)));
                uint v797 = uint(floor(v783));
                uint v798 = 1u & v797;
                uint v801 = (0xfffffffeu & (v798 + uint(floor(((1.0f <= v645) ? v790 : v645) + v786)))) - v798;
                uint v802 = v801 + v797;
                float v806 = frac(3.1415927f * float((2047u & v802)));
                float v808 = (v806 >= 1.0f) ? 0.99999994f : v806;
                float v810 = 37.44f + v808;
                float v814 = ((v810 == 0.0f) || (v808 == 0.0f)) ? 0.0f : (v810 * v808);
                float v817 = frac(mad(v814, v814, v814 * v814));
                float v819 = (v817 >= 1.0f) ? 0.99999994f : v817;
                uint v821 = uint((4.0f * v819));
                uint v826 = firstbitlow(v599);
                uint v827 = (0u == ((1u << (v821 & 31u)) & v599)) ? v826 : v821;
                float v831 = v586 ? 0.5f : 2.5f;
                float v834 = frac(v680);
                float v836 = (v834 >= 1.0f) ? 0.99999994f : v834;
                float v837 = floor(v680);
                float4 v847 = t2_2.SampleLevel(smp1, float2(mad(2.0f, input.uv5.x, v819), mad(-0.125f, ((2u != v827) ? v831 : 6.5f) + ((0.5f < v819) ? 1.0f : 0.0f), 1.0f)), 0.0f);
                float v850 = 1.0f + v837;
                float v854 = frac((v837 == 0.0f) ? 0.0f : (3.1415927f * v837));
                float v856 = (v854 >= 1.0f) ? 0.99999994f : v854;
                float v857 = frac((v850 == 0.0f) ? 0.0f : (3.1415927f * v850));
                float v859 = (v857 >= 1.0f) ? 0.99999994f : v857;
                float v861 = 37.44f + v856;
                float v865 = ((v861 == 0.0f) || (v856 == 0.0f)) ? 0.0f : (v861 * v856);
                float v867 = 37.44f + v859;
                float v871 = ((v867 == 0.0f) || (v859 == 0.0f)) ? 0.0f : (v867 * v859);
                float v876 = frac(mad(v865, v865, v865 * v865));
                float v878 = (v876 >= 1.0f) ? 0.99999994f : v876;
                float v879 = mad(-2.0f, v836, 3.0f);
                float v881 = v836 * v836;
                float v886 = frac(mad(v871, v871, v871 * v871));
                float v890 = mad(((v881 == 0.0f) || (v879 == 0.0f)) ? 0.0f : (v881 * v879), ((v886 >= 1.0f) ? 0.99999994f : v886) - v878, v878);
                float v894 = mad(0.05f, v890, v847.x);
                float v896 = float(v801) - v786;
                float v898 = mad(saturate(v896), 0.5f, 0.5f);
                float v903 = ((v894 == 0.0f) || (v898 == 0.0f)) ? 0.0f : (v894 * v898);
                float v904 = mad(v894, v898, v896);
                float v905 = max(0.0f, v904);
                float v906 = 1.0f + v905;
                float v920 = (1.0f <= v905) ? mad(0.6666667f, (-1.0f) + exp2(1.5f * log2(v905)), 1.0f) : v905;
                float v921 = 1.0f - v847.w;
                float v922 = v921 * v921;
                float v928 = mad((v922 == 0.0f) ? 0.0f : (0.3f * v922), saturate(1.0f - v920), v920);
                float v930 = 1.0f / (1.0f - v903);
                float v933 = saturate(-v904);
                float v937 = ((v933 == 0.0f) || (v930 == 0.0f)) ? 0.0f : (v933 * v930);
                float v942 = 3.164977f + v783;
                float v944 = mad(-mad(-v937, v937, 1.0f), v903, v942 - float(v802));
                float v951 = 1.0f / (((1.0f <= v906) ? mad(0.6666667f, (-1.0f) + exp2(1.5f * log2(v906)), 1.0f) : v906) - v928);
                float v952 = mad(-(v645 - v928), v951, 1.0f);
                float v958 = float(int(v827));
                float4 v961 = t2_3.SampleLevel(smp0, float3(max((v944 == 0.0f) ? 0.0f : (0.048019473f * v944), mad(v944, 0.28811684f, -0.2f)), mad(mad(-v952, v952, 1.0f), 0.984375f, 0.01171875f), v958), 0.0f);
                uint v963 = uint(int(v958));
                bool v964 = 1u == v963;
                uint4 v966 = asuint(cb128[39u + v3.w]);
                bool v970 = 2u == v963;
                bool v973 = 3u == v963;
                uint4 v977 = asuint(cb128[38u + v3.w]);
                float v985 = asfloat((v973 ? v977.w : (v970 ? v977.z : (v964 ? v977.y : v977.x))));
                float v987 = mad(0.24009736f, v944, -v985);
                uint4 v989 = asuint(cb128[37u + v3.w]);
                float v997 = asfloat((v973 ? v989.w : (v970 ? v989.z : (v964 ? v989.y : v989.x))));
                float v999 = 1.0f / (v985 - v997);
                uint v1001 = asuint(v999);
                float v1004 = asfloat((v973 ? v966.w : (v970 ? v966.z : (v964 ? v966.y : v966.x))));
                float v1006 = 1.0f / (0.985f - v1004);
                uint v1008 = asuint(v1006);
                float v1012 = mad(0.24009736f, v944, -v997);
                float v1014 = asfloat((isinf(v999) ? (0x7fffffffu & v1001) : v1001));
                float v1019 = 0.015f + v1004;
                float v1021 = mad(0.24009736f, v944, -v1019);
                float v1023 = asfloat((isinf(v1006) ? (0x7fffffffu & v1008) : v1008));
                float v1029 = 1.0f / (v1019 - v985);
                uint v1030 = asuint(v1029);
                float v1036 = -asfloat((isinf(v1029) ? (0x7fffffffu & v1030) : v1030));
                float v1042 = mad(saturate(((v1023 == 0.0f) || (v1021 == 0.0f)) ? 0.0f : (v1023 * v1021)), 0.10000001f, 0.2f);
                bool v1047 = v631 == 0.0f;
                float v1054 = mad(mad(-v1042, v631, mad(-0.5f, saturate(((v1014 == 0.0f) || (v1012 == 0.0f)) ? 0.0f : (v1014 * v1012)), 0.8f)), saturate((((v1036 == 0.0f) || (v987 == 0.0f)) ? 0.0f : (v1036 * v987)) + 1.0f), ((v1042 == 0.0f) || v1047) ? 0.0f : (v1042 * v631));
                float v1055 = 1.0f / v1054;
                uint v1057 = asuint(v1055);
                float v1060 = 1.0f - v961.w;
                float v1063 = -asfloat((isinf(v1055) ? (0x7fffffffu & v1057) : v1057));
                uint v1073 = 1u + v798;
                uint v1076 = (0xfffffffeu & (v1073 + uint(floor(((1.0f > v645) ? v645 : v790) + v786)))) - v1073;
                uint v1077 = v1076 + v797;
                float v1081 = frac(3.1415927f * float((2047u & v1077)));
                float v1083 = (v1081 >= 1.0f) ? 0.99999994f : v1081;
                float v1085 = 37.44f + v1083;
                float v1089 = ((v1085 == 0.0f) || (v1083 == 0.0f)) ? 0.0f : (v1085 * v1083);
                float v1092 = frac(mad(v1089, v1089, v1089 * v1089));
                float v1094 = (v1092 >= 1.0f) ? 0.99999994f : v1092;
                uint v1096 = uint((4.0f * v1094));
                uint v1101 = (0u == ((1u << (v1096 & 31u)) & v599)) ? v826 : v1096;
                float4 v1110 = t2_2.SampleLevel(smp1, float2(v1094 + (input.uv5.x + input.uv5.x), mad(-0.125f, ((2u != v1101) ? v831 : 6.5f) + ((0.5f < v1094) ? 1.0f : 0.0f), 1.0f)), 0.0f);
                float v1114 = float(v1076) - v786;
                float v1115 = ((v890 == 0.0f) ? 0.0f : (0.05f * v890)) + v1110.x;
                float v1117 = mad(saturate(v1114), 0.5f, 0.5f);
                float v1122 = ((v1115 == 0.0f) || (v1117 == 0.0f)) ? 0.0f : (v1115 * v1117);
                float v1123 = mad(v1115, v1117, v1114);
                float v1124 = max(0.0f, v1123);
                float v1125 = 1.0f + v1124;
                float v1139 = (1.0f <= v1124) ? mad(0.6666667f, (-1.0f) + exp2(1.5f * log2(v1124)), 1.0f) : v1124;
                float v1142 = 1.0f - v1110.w;
                float v1143 = v1142 * v1142;
                float v1149 = mad((v1143 == 0.0f) ? 0.0f : (0.3f * v1143), saturate(1.0f - v1139), v1139);
                float v1151 = 1.0f / (1.0f - v1122);
                float v1154 = saturate(-v1123);
                float v1158 = ((v1154 == 0.0f) || (v1151 == 0.0f)) ? 0.0f : (v1154 * v1151);
                float v1163 = mad(-mad(-v1158, v1158, 1.0f), v1122, v942 - float(v1077));
                float v1169 = 1.0f / (((1.0f <= v1125) ? mad(0.6666667f, (-1.0f) + exp2(1.5f * log2(v1125)), 1.0f) : v1125) - v1149);
                float v1170 = mad(-(v645 - v1149), v1169, 1.0f);
                float v1176 = float(int(v1101));
                float4 v1177 = t2_3.SampleLevel(smp0, float3(max((v1163 == 0.0f) ? 0.0f : (0.048019473f * v1163), mad(v1163, 0.28811684f, -0.2f)), mad(mad(-v1170, v1170, 1.0f), 0.984375f, 0.01171875f), v1176), 0.0f);
                uint v1179 = uint(int(v1176));
                bool v1180 = 1u == v1179;
                bool v1184 = 2u == v1179;
                bool v1188 = 3u == v1179;
                float v1192 = asfloat((v1188 ? v977.w : (v1184 ? v977.z : (v1180 ? v977.y : v977.x))));
                float v1194 = mad(0.24009736f, v1163, -v1192);
                float v1195 = asfloat((v1188 ? v966.w : (v1184 ? v966.z : (v1180 ? v966.y : v966.x))));
                float v1197 = 1.0f / (0.985f - v1195);
                uint v1199 = asuint(v1197);
                float v1202 = asfloat((v1188 ? v989.w : (v1184 ? v989.z : (v1180 ? v989.y : v989.x))));
                float v1204 = 1.0f / (v1192 - v1202);
                uint v1206 = asuint(v1204);
                float v1209 = 0.015f + v1195;
                float v1211 = mad(0.24009736f, v1163, -v1209);
                float v1213 = asfloat((isinf(v1197) ? (0x7fffffffu & v1199) : v1199));
                float v1219 = mad(0.24009736f, v1163, -v1202);
                float v1221 = asfloat((isinf(v1204) ? (0x7fffffffu & v1206) : v1206));
                float v1227 = 1.0f / (v1209 - v1192);
                uint v1228 = asuint(v1227);
                float v1234 = -asfloat((isinf(v1227) ? (0x7fffffffu & v1228) : v1228));
                float v1240 = mad(saturate(((v1213 == 0.0f) || (v1211 == 0.0f)) ? 0.0f : (v1213 * v1211)), 0.10000001f, 0.2f);
                float v1251 = mad(mad(-v1240, v631, mad(-0.5f, saturate(((v1221 == 0.0f) || (v1219 == 0.0f)) ? 0.0f : (v1221 * v1219)), 0.8f)), saturate((((v1234 == 0.0f) || (v1194 == 0.0f)) ? 0.0f : (v1234 * v1194)) + 1.0f), ((v1240 == 0.0f) || v1047) ? 0.0f : (v1240 * v631));
                float v1252 = 1.0f / v1251;
                uint v1254 = asuint(v1252);
                float v1257 = 1.0f - v1177.w;
                float v1260 = -asfloat((isinf(v1252) ? (0x7fffffffu & v1254) : v1254));
                float v1272 = max(max(saturate((((v1063 == 0.0f) || (v1060 == 0.0f)) ? 0.0f : (v1063 * v1060)) + 1.0f), saturate((((v1260 == 0.0f) || (v1257 == 0.0f)) ? 0.0f : (v1260 * v1257)) + 1.0f)), ((1e+01f) < v632) ? 1.0f : 0.0f);
                float v1274 = mad((-1.0f) + v1272, v635, 1.0f);
                [branch] if (!(1.0f == v1274)) {
                    discard;
                    return output;
                }
            }
            v1283 = max(input.pos.z, v117);
        } else {
            // Nothing lifts the pixel in front of the scene.
            discard;
            return output;
        }
        v1285 = v610;
        v1286 = v1283;
    } else {
        v1285 = v470;
        v1286 = v547;
    }
    float v1313;
    [branch] if (v556) {
        v1313 = v1286;
    } else {
        float v1288 = asfloat(v1285);
        [branch] if (!(1.0f > v1288)) {
        } else {
            float4 v1295 = t2_6.Load(int4(63u & v14, 63u & v16, 0u, 0u));
            uint v1298 = t1_129.Load(1520u + v53);
            float v1303 = frac(mad(0.618034f, float((v1298 & 63u)), v1295.x));
            [branch] if (v1288 < ((v1303 >= 1.0f) ? 0.99999994f : v1303)) {
                discard;
                return output;
            } else {
            }
        }
        v1313 = input.pos.z;
    }
    [branch] if (v117 > v1313) {
        discard;
        return output;
    } else {
        bool v1318 = 0u != input.front;
        uint v1326 = t1_252.Load(((v10.y >> 5u) << 2u) + 24u);
        RWTexture2D<uint> tex1332 = ResourceDescriptorHeap[min(v1326 & 0xfffffffu, 0xf423fu)];
        InterlockedAdd(tex1332[uint2(min(v14, 0x7fffffc0u), v16)], v1318 ? 1u : 0x10000u);
        output.depth = max(v1313, input.pos.z);
        output.rt0 = v1318 ? (32768u | v489) : v489;
        output.rt1.x = mad(v48.x, v547, -input.pos.x);
        output.rt1.y = mad(v48.y, mad((v536 == 0.0f) ? 0.0f : (v536 * v537), -0.5f, 0.5f), -input.pos.y);
        return output;
    }
}
