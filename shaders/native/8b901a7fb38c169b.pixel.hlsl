// 8b901a7fb38c169b | Height search and detail normals
// Build: dxc -T ps_6_6 -E main -nologo -WX -Gis -HV 2021 -O3 -Qstrip_reflect -Fo 8b901a7fb38c169b.pixel.dxil shaders/native/8b901a7fb38c169b.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -nologo -WX -Gis -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 8b901a7fb38c169b.quad-mask-pixel.dxil shaders/native/8b901a7fb38c169b.pixel.hlsl
// Standalone only. Use build_gbuffer.py for both builds. It also restores
// explicit FMad contraction, places TEXCOORD9 in 6.w and signs the result.
// Set LARP_MATERIAL_MAPS=0 at compile time to restore the original schedule.
#ifndef LARP_MATERIAL_MAPS
#define LARP_MATERIAL_MAPS 1
#endif
#ifndef QUAD_MASK
// BINDS: 179b483fe5512d50
#else
// BINDS: 20fc81e5192924a2
#endif
// v numbers trace rounding and branch joins to the unmasked form-0 program.
#include "gbuffer_words.hlsli"

cbuffer CB0 : register(b0, space0) { uint4 root[5]; }
cbuffer CB128 : register(b128, space1) { float4 cb128[4096]; }
cbuffer CB129 : register(b129, space1) { float4 cb129[4096]; }
SamplerState samp3 : register(s3, space2);
SamplerState samp11 : register(s11, space2);
SamplerState samp18 : register(s18, space2);
SamplerState samp2 : register(s2, space2);
SamplerState samp0 : register(s0, space2);
ByteAddressBuffer stream130 : register(t130, space1);
ByteAddressBuffer stream129 : register(t129, space1);
ByteAddressBuffer stream131 : register(t131, space1);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer stream128 : register(t128, space1);
ByteAddressBuffer data0 : register(t0, space2);
Texture2DArray<float4> data7 : register(t7, space2);
ByteAddressBuffer data3 : register(t3, space2);
ByteAddressBuffer data1 : register(t1, space2);
ByteAddressBuffer data2 : register(t2, space2);
Texture2D<float4> data6 : register(t6, space2);
Texture2D<float4> data4 : register(t4, space2);
Texture2D<float4> data5 : register(t5, space2);

struct Input {
    float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 t0 : TEXCOORD0;
    float3 t1 : TEXCOORD1;
    float4 t4 : TEXCOORD4;
    float3 t3 : TEXCOORD3;
    float t9 : TEXCOORD9;
    float2 t7 : TEXCOORD7;
    float4 t10 : TEXCOORD10;
};

struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
};

Output main(Input input)
{
    Output output;
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint2 pixel = uint2(input.pos.xy);
    uint lane = (pixel.x & 1) | ((pixel.y & 1) << 1);
    if (((root[4 + zero].y >> lane) & 1u) == 0u) discard;
    uint rawShifts = root[4 + zero].w;
#else
    uint zero = root[4].y;
    uint rawShifts = root[4 + zero].z;
#endif
    uint4 v10 = root[2u + zero];
    float v25 = mad(input.t1.z, input.t1.z, (mad(input.t1.x, input.t1.x, (input.t1.y * input.t1.y))));
    float v28 = (mad(input.t1.x, input.t4.z, (-(input.t1.z * input.t4.x)))) * input.t4.w;
    float v31 = rsqrt(max(v25, 1.1754944e-38f));
    float v34 = (mad(input.t1.z, input.t4.y, (-(input.t1.y * input.t4.z)))) * input.t4.w;
    float v36 = mad(input.t4.x, input.t4.x, (input.t4.y * input.t4.y));
    float v39 = (mad(input.t1.y, input.t4.x, (-(input.t1.x * input.t4.y)))) * input.t4.w;
    uint v47 = (rawShifts >> 2u) & 12u;
    float3 v49 = stream130.Load<float3>(16u + v47);
    float3 v54 = stream130.Load<float3>(28u + v47);
    float3 v59 = stream130.Load<float3>(40u + v47);
    float4 v64 = stream130.Load<float4>(68u + v47);
    float v72 = v31 * input.t1.y;
    float v74 = v31 * input.t1.x;
    float v76 = mad(input.t3.z, input.t3.z, mad(input.t3.y, input.t3.y, (input.t3.x * input.t3.x)));
    float v78 = rsqrt(max(mad(input.t4.z, input.t4.z, v36), 1.1754944e-38f));
    float v81 = input.pos.x + input.pos.x;
    float v82 = v31 * input.t1.z;
    uint4 v84 = root[3u + zero];
    float v88 = rsqrt(max((mad(v39, v39, (mad(v34, v34, (v28 * v28))))), 1.1754944e-38f));
    float v89 = mad(v74, v74, (v72 * v72));
    uint v94 = (rawShifts >> 28u) & 12u;
    uint v95 = 0x7fffffc0u - v94;
    uint2 material01 = read2(data0, v94, v84.z);
    float v101 = rsqrt(max(v76, 1.1754944e-38f));
    uint v108 = data0.Load(min((v84.z + 12u), v95) + v94);
    float v110 = mad(v81, v64.z, -1.0f);
    float v112 = v88 * v28;
    float v114 = sqrt(v76);
    float v116 = (-input.t3.y) * v101;
    float v117 = v78 * input.t4.y;
    float v118 = v78 * input.t4.z;
    float v119 = v78 * input.t4.x;
    float v121 = rsqrt(max(mad(v82, v82, v89), 1.1754944e-38f));
    uint2 material56 = read2(data0, v94, v84.z + 20u);
    float v126 = v88 * v34;
    float v128 = (-input.t3.x) * v101;
    float v130 = v88 * v39;
    float v133 = (-input.t3.z) * v101;
    float v140 = mad(v130, v133, (mad(v126, v128, (v112 * v116))));
    float v144 = mad(v118, v133, (mad(v119, v128, (v117 * v116))));
    uint v158 = stream129.Load(1520u + (rawShifts & 12u));
    float v160 = saturate(0.06666667f * (-3.0f + v114));
    uint v166 = stream131.Load(20u + ((rawShifts >> 4u) & 12u));
    float v168 = mad(v82, v133, (mad(v74, v128, (v72 * v116))));
    float v176 = mad((-(input.pos.y + input.pos.y)), v64.w, 1.0f);
    float v177 = abs(mad(v133, (v121 * v82), (mad(v128, (v121 * v74), (v116 * (v121 * v72))))));
    float v181 = rsqrt(max((mad(v168, v168, mad(v144, v144, (v140 * v140)))), 1.1754944e-38f));
    float v182 = mad(v176, v49.y, v49.z);
    float v183 = mad(v176, v54.y, v54.z);
    float v184 = mad(v176, v59.y, v59.z);
    float v189 = saturate(input.t7.x);
    uint v191 = asuint(int(mad((saturate(mad(0.2f, v177, (0.8f * v160)))), -14.0f, 15.0f)));
    float v193 = min((max((1.0f - input.t7.y), 0.1f)), 1.0f);
    float v194 = v181 * v168;
    uint v195 = (v166 * 48u) | 12u;
    uint v202 = descriptors.Load(((v10.x >> 5u) << 2u) + 356u);
    ByteAddressBuffer v210 = ResourceDescriptorHeap[buf(v202).slot];
    uint v213 = buf(v202).base;
    uint v214 = 0x7fffffc0u - v213;
    uint v217 = v210.Load(min(v195, v214) + v213);
    float v219 = mad(v49.x, v110, v182);
    float v220 = mad(v54.x, v110, v183);
    float v221 = mad(v59.x, v110, v184);
    float4 v225 = cb128[2u + zero];
    float4 v229 = cb128[3u + zero];
    float4 v235 = cb128[12u + zero];
    float v238 = float(asint(v191));
    precise float v242 = 1.0f / max(v193, v194);
    float v243 = v181 * v144;
    float v244 = v181 * v140;
    float v251 = (((1.0f - v160) * (1.0f - v189)) * saturate(v238)) * (saturate((1.0f - v177) * 4.0f));
    precise float v253 = -v243 * v242;
    float v259 = mad(v225.y, input.t0.z, v229.x);
    float v260 = v229.y + (mad(-v225.z, (1.0f - input.t0.w), 1.0f));
    precise float v262 = -v244 * v242;
    precise float v263 = v243 * v242;
    float v264 = v235.y * v251;
    precise float v265 = v244 * v242;
    float v266 = (v235.x * v253) * v251;
    float v267 = (v235.x * v251) * v262;
    float v268 = v264 * v265;

    // All sixteen taps use the same quad footprint, including the masked variant.
    float2 gradientX = ddx_coarse(input.t0.xy);
    float2 gradientY = ddy_coarse(input.t0.xy);
    float v275 = v264 * v263;
    Texture2D<float4> heightMap = ResourceDescriptorHeap[textureSlot(material01.y)];
    float hitDepth;
    if (0u != v191) {
        float v290 = 5.588238f * (float((v158 + 3u) & 63u));
        float v291 = v275 + input.t0.x;
        float v292 = v268 + input.t0.y;
        float v296 = saturate(mad(-0.06666666f, v114, 1.0f));
        float2 uv = float2(v291, v292);
        float firstHeight = heightMap.SampleGrad(samp3, uv, gradientX, gradientY).z;
        float height = firstHeight + 1e-06f;
        float v304 = mad(0.06711056f, (v290 + input.pos.x), (0.00583715f * (v290 + input.pos.y)));
        float v305 = frac(v304);
        float v311 = stream128.Load<float>(964u + ((rawShifts & 3u) << 2u));
        float v314 = frac(52.982918f * ((v305 >= 1.0f) ? 0.99999994f : v305));
        precise float depthStep = 1.0f / (mad((v311 * ((v314 >= 1.0f) ? 0.99999994f : v314)), v296, v238));
        precise float v320 = depthStep * v266;
        float stepU = (v266 == 0.0f) ? 0.0f : v320;
        precise float v323 = depthStep * v267;
        float stepV = (v267 == 0.0f) ? 0.0f : v323;

        // Stop at the first crossing or the sixteenth tap. Incremental
        // addition is significant here, as are the two endpoint heights.
        precise float depth = 1.0f;
        float previousDepth = depth;
        float previousHeight = height;
        // The zero guards above pin both steps to zero in this case.
        // Reuse the unbiased tap, retaining each rounded depth subtraction.
        [branch]
        if (LARP_MATERIAL_MAPS && v266 == 0.0f && v267 == 0.0f) {
            [loop] for (uint i = 1; i < 16 && height < depth; ++i) {
                previousDepth = depth;
                previousHeight = height;
                depth -= depthStep;
                height = firstHeight;
            }
        } else {
            [loop] for (uint stepIndex = 1; stepIndex < 16 && height < depth; ++stepIndex) {
                previousDepth = depth;
                previousHeight = height;
                uv += float2(stepU, stepV);
                depth -= depthStep;
                height = heightMap.SampleGrad(samp3, uv, gradientX, gradientY).z;
            }
        }
        float currentDelta = depth - height;
        float previousDelta = previousDepth - previousHeight;
        float span = previousDelta - currentDelta;
        precise float inverseSpan = 1.0f / span;
        float numerator = mad(previousDelta, depth, -(previousDepth * currentDelta));
        precise float intersection = numerator * inverseSpan;
        hitDepth = saturate(span > 0.0f ? (numerator == 0.0f ? 0.0f : intersection) : height);
    } else {
        hitDepth = 0.0f;
    }
    float4 v593 = cb128[4u + zero];
    float v595 = 1.0f - hitDepth;
    float v596 = mad(v595, v266, v275);
    float v597 = mad(v595, v267, v268);
    float v598 = v259 + v596;
    float v599 = v260 + v597;
    float v600 = v597 + input.t0.y;
    float v601 = v596 + input.t0.x;
    float v623;
    if (v593.w < 0.0f) {
        float4 v614 = cb128[4u + zero];
        float v616 = -1.0f + hitDepth;
        precise float v617 = 1.0f / v614.w;
        precise float v618 = v616 * v617;
        v623 = (saturate((v616 == 0.0f) ? 0.0f : v618));
    } else {
        float4 v605 = cb128[4u + zero];
        precise float v607 = 1.0f / v605.w;
        precise float v608 = hitDepth * v607;
        v623 = (saturate((hitDepth == 0.0f) ? 0.0f : v608));
    }
    float4 v625 = cb128[7u + zero];
    float4 v627 = cb128[15u + zero];
    float4 v638 = heightMap.Sample(samp3, float2(v601, v600));
    uint4 v646 = asuint(cb128[18u + zero]);
    float v648 = (v623 * v623) * mad(-2.0f, v623, 3.0f);
    Texture2D<float4> v652 = ResourceDescriptorHeap[textureSlot(v108)];
    float4 v653 = v652.Sample(samp11, float2(v598, v599));
    Texture2D<float4> v661 = ResourceDescriptorHeap[textureSlot(material56.x)];
    float4 v662 = v661.Sample(samp3, float2(v601, v600));
    Texture2D<float4> v668 = ResourceDescriptorHeap[textureSlot(material01.x)];
    float4 v669 = v668.Sample(samp18, float2(v601, v600));
#if LARP_MATERIAL_MAPS
    // Issue the normal sample here with its original UV and full quad.
    Texture2D<float4> v902 = ResourceDescriptorHeap[textureSlot(material56.y)];
    float4 v903 = v902.Sample(samp11, float2(v601, v600));
#endif
    float v674 = 1.0f - v638.w;
    float v677 = v627.x * v674;
    float v679 = mad(-v674, v627.x, 1.0f);
    float v680 = v625.z + (saturate(v674 - v627.x));
    float v681 = v653.w * v648;
    float v700, v701;
    if (v646.w == 0u) {
        v700 = v600;
        v701 = v601;
    } else {
        float v683 = asfloat(v646.w);
        float v687 = mad(0.0027777776f, v683, (-(trunc(0.0027777776f * v683))));
        float v690 = (v687 - round(v687)) * 6.2831855f;
        float v691 = sin(v690);
        float v692 = cos(v690);
        v700 = (mad(v692, v600, (v691 * v601)));
        v701 = (mad(v692, v601, (-(v691 * v600))));
    }
    float4 v704 = cb128[17u + zero];
    float v857, v858, v859;
    if ((24.0f == v704.w) && (24.0f == v704.z)) {
        v857 = 0.0f;
        v858 = 0.0f;
        v859 = 0.5f;
    } else {
        float v714 = asfloat(v646.x);
        float v718 = v704.z * input.t9.x;
        float v719 = v704.w * input.t9.x;
        float v723 = mad(((v714 < 0.0f) ? 0.0f : 1.0f), (v714 - v638.x), v638.x);
        uint v744;
        if (asfloat(v646.y) >= 0.0f) {
            v744 = v646.y;
        } else {
            uint4 v727 = asuint(cb128[21u + zero]);
            uint v732 = (uint(16.0f * v638.y)) << 1u;
            uint v739 = ((((v727.y >> v732) & 3u) << 2u) | ((v727.x >> v732) & 3u)) | (((v727.z >> v732) & 3u) << 4u);
            v744 = (asuint(float(v739)));
        }
        uint v748 = data0.Load((min((v84.z + 16u), v95)) + v94);

        // Offset the two array taps without differentiating the jitter.
        float detailU = v718 * v701;
        float detailV = v719 * v700;
        float slice = round(trunc(asfloat(v744)));
        Texture2DArray<float4> detailMap = ResourceDescriptorHeap[textureSlot(v748)];
        float3 detail = arrayDetail(detailMap, samp11, data7, samp2,
                                    float2(detailU, detailV), slice, asfloat(v646.z));
        float v850 = v704.y * v723;
        v857 = (v850 * mad(detail.y, 2.0f, -1.0f));
        v858 = (v850 * mad(detail.x, 2.0f, -1.0f));
        v859 = (mad((-0.5f + detail.z), v723, 0.5f));
    }
#if LARP_MATERIAL_MAPS
    // Start the uniform instance read while shading the material.
    float4 v1294 = cb129[12u + zero];
    uint v1298 = (rawShifts & 3u) << 2u;
    float v1314 = input.t3.x - v1294.x;
    float v1315 = input.t3.y - v1294.y;
    float v1318 = stream131.Load<float>((rawShifts >> 4u) & 12u);
    float4 v1332 = cb128[3u + zero];
#endif
    float4 v861 = cb128[11u + zero];
    float4 v863 = cb128[19u + zero];
    float v869 = v638.z + v638.z;
    float4 v873 = cb128[16u + zero];
    float v879 = saturate(v679 + v679);
    float v883 = saturate(mad(v859, 2.0f, -1.0f));
    float v885 = mad(mad((1.0f - v638.z), -2.0f, -0.0f), (1.0f - v859), mad(-v869, v859, 1.0f));
    float v887 = mad(v869, v859, -v638.z);
    float v894 = saturate((0.5f - v677) * 2.0f);
    float v895 = mad(mad(saturate(v859), 2.0f, -1.0f), v863.x, 1.0f);
    bool v898 = (v861.w < 1.0f) || (v861.w > 1.0f);
#if !LARP_MATERIAL_MAPS
    Texture2D<float4> v902 = ResourceDescriptorHeap[textureSlot(material56.y)];
    float4 v903 = v902.Sample(samp11, float2(v601, v600));
#endif
    float4 v911 = cb128[20u + zero];
    float v915 = mad(v627.y, mad((v879 * v879), mad(v879, -2.0f, 3.0f), -v679), v679);
    bool v917 = 0.04045f < v873.x;
    float v918 = mad((0.5f * v883), v863.z, (mad(v863.y, (saturate(mad(v859, -2.0f, 1.0f))), v662.y)));
    float v920 = mad(v885, ((0.5f > v638.z) ? 0.0f : 1.0f), v887);
    float v921 = mad(v903.y, 2.0f, -1.0f);
    float v922 = mad(v903.x, 2.0f, -1.0f);
    float v928 = ((mad(v922, -v858, (-(v921 * v857)))) + 2.0f) * 0.5f;
    float v929 = mad(v928, v921, v857);
    float v930 = mad(v928, v922, v858);
    float v931 = v627.y * ((v894 * v894) * mad(v894, -2.0f, 3.0f));
    float v939 = sqrt(max(0.0001f, (mad(-v930, v930, mad(-v929, v929, 1.0f)))));
    float v943 = v895 * v669.z;
    float v944 = v898 ? (v861.w * v929) : v929;
    float v947 = v895 * v669.x;
    float v949 = v895 * v669.y;
    float v950 = v898 ? (v861.w * v930) : v930;
    float v951 = mad(v950, v117, (mad(v944, v112, (v939 * v72))));
    float v952 = mad(v950, v119, (mad(v944, v126, (v939 * v74))));
    float v953 = mad(v911.w, v920, v638.z);
    float v954 = mad(v950, v118, (mad(v944, v130, (v939 * v82))));
    float v958 = max((mad(v954, v954, (mad(v952, v952, (v951 * v951))))), 1.1754944e-38f);
    float v959 = rsqrt(v958);
    float v960 = v952 * v959;
    float v961 = v951 * v959;
    float v962 = v954 * v959;
    float v972;
    if (v917) {
        precise float v969 = 2.4f * (log2(0.94786733f * (0.055f + v873.x)));
        v972 = exp2(v969);
    } else {
        v972 = (0.07739938f * v873.x);
    }
    float v984;
    if (0.04045f < v873.y) {
        precise float v981 = 2.4f * (log2(0.94786733f * (0.055f + v873.y)));
        v984 = exp2(v981);
    } else {
        v984 = (0.07739938f * v873.y);
    }
    float v996;
    if (0.04045f < v873.z) {
        precise float v993 = 2.4f * (log2(0.94786733f * (0.055f + v873.z)));
        v996 = exp2(v993);
    } else {
        v996 = (0.07739938f * v873.z);
    }
    float v998 = v219 * input.pos.w;
    float v999 = v220 * input.pos.w;
    float v1000 = v221 * input.pos.w;
    float v1001 = saturate(v918);
    float4 v1004 = cb128[6u + zero];
    float4 v1007 = cb128[5u + zero];
    bool v1013 = v1007.x == 0.0f;
    float v1014 = -(rsqrt(mad(v1000, v1000, (mad(v998, v998, (v999 * v999))))));
    precise float v1015 = v999 * v1014;
    float v1017 = (v999 == 0.0f) ? 0.0f : v1015;
    precise float v1018 = v998 * v1014;
    float v1020 = (v998 == 0.0f) ? 0.0f : v1018;
    precise float v1021 = v1000 * v1014;
    float v1023 = (v1000 == 0.0f) ? 0.0f : v1021;
    float v1029 = 1.0f - (mad(v962, v1023, (mad(v960, v1020, mad(v961, v1017, -0.0f)))));
    float v1030 = saturate(v1029);
    float v1031 = v1030 * v1030;
    float v1032 = v1031 * v1031;
    float v1035 = mad(((v1032 * v1032) * v1031), (mad((v1004.w + 1.0f), v1001, -v1001)), v1001);
    float v1040 = mad(v915, (-1.0f + input.color1.y), 1.0f);
    float v1043 = mad(v915, (-1.0f + input.color1.z), 1.0f);
    precise float v1044 = v984 - v1040;
    float v1045 = mad(v915, (-1.0f + input.color1.x), 1.0f);
    precise float v1046 = v996 - v1043;
    precise float v1048 = v972 - v1045;
    float v1050 = v949 * mad(v1044, v931, v1040);
    float v1052 = v943 * mad(v1046, v931, v1043);
    float v1053 = v947 * mad(v1048, v931, v1045);
    float v1183, v1184, v1185;
    if (v1013) {
        v1183 = v653.x;
        v1184 = v653.y;
        v1185 = v653.z;
    } else {
        uint v1058 = v210.Load((min((v195 + 4u), v214)) + v213);
        uint v1067 = data3.Load(((v1058 & 65535u) << 3u) + ((rawShifts >> 22u) & 12u));
        if (asint(v1067) < 0) {
            v1183 = v653.x;
            v1184 = v653.y;
            v1185 = v653.z;
        } else {
            uint v1074 = v1067 * 36u;
            uint v1075 = v1074 + 12u;
            float v1077 = mad(0.0721f, v653.z, (mad(0.2125f, v653.x, (0.7154f * v653.y))));
            uint v1079 = (rawShifts >> 26u) & 12u;
            uint v1080 = 0x7fffffc0u - v1079;
            uint v1082 = min(v1075, v1080) + v1079;
            float v1138, v1139, v1140, v1141, v1142, v1143, v1144, v1145;
            if ((v1075 - 12u) <= (v1080 - 28u)) {
                float4 v1126 = data1.Load<float4>(v1082 + 0xfffffff4u);
                float4 v1132 = data1.Load<float4>(v1082 + 4u);
                v1138 = v1126.x;
                v1139 = v1126.y;
                v1140 = v1126.z;
                v1141 = v1126.w;
                v1142 = v1132.x;
                v1143 = v1132.y;
                v1144 = v1132.z;
                v1145 = v1132.w;
            } else {
                float v1090 = data1.Load<float>((min((v1075 + 0xfffffff4u), v1080)) + v1079);
                float v1095 = data1.Load<float>((min((v1075 + 0xfffffff8u), v1080)) + v1079);
                float v1100 = data1.Load<float>((min((v1075 + 0xfffffffcu), v1080)) + v1079);
                uint4 v9102 = read4(data1, v1079, v1074 + 12u);
                float v1122 = data1.Load<float>((min((v1075 + 16u), v1080)) + v1079);
                v1138 = v1090;
                v1139 = v1095;
                v1140 = v1100;
                v1141 = asfloat(v9102.x);
                v1142 = asfloat(v9102.y);
                v1143 = asfloat(v9102.z);
                v1144 = asfloat(v9102.w);
                v1145 = v1122;
            }
            float v1155 = data1.Load<float>((min((v1074 + 32u), v1080)) + v1079);
            precise float v1162 = 1.0f / (max(0.0001f, (v1007.z - v1007.y)));
            precise float v1163 = 1.0f / (max(0.0001f, (v1007.w - v1007.z)));
            float v1166 = saturate((max(0.0f, (v1077 - v1007.y))) * v1162);
            float v1169 = mad((v1142 - v1139), v1166, v1139);
            float v1170 = mad((v1143 - v1140), v1166, v1140);
            float v1171 = mad((v1141 - v1138), v1166, v1138);
            float v1173 = saturate((max(0.0f, (v1077 - v1007.z))) * v1163);
            v1183 = (mad((v1144 - v1171), v1173, v1171));
            v1184 = (mad((v1145 - v1169), v1173, v1169));
            v1185 = (mad((v1155 - v1170), v1173, v1170));
        }
    }
    uint v1193 = data2.Load(((v217 >> 16u) << 5u) + ((rawShifts >> 24u) & 12u));
    float v1197 = 0.003921569f * (float((v1193 >> 16u) & 255u));
    uint v1206;
    if (1.0f > v1197) {
        v1206 = asuint(v1197);
    } else {
        uint4 v1201 = asuint(cb128[1u + zero]);
        v1206 = v1201.z;
    }
    float4 v1208 = cb128[2u + zero];
    float v1211 = v681 * input.color0.w;
    float v1226;
    if (v1208.x == 0.0f) {
        v1226 = (v1211 * asfloat(v1206));
    } else {
        float4 v1215 = cb128[1u + zero];
        v1226 = (saturate(v1215.w * ((-1.0f + v1211) + asfloat(v1206))));
    }
    float4 v1228 = cb128[4u + zero];
    float v1232 = v1228.z * v1226;
    float v1269, v1270, v1271;
    if (v1228.y == 0.0f) {
        v1269 = v1183;
        v1270 = v1184;
        v1271 = v1185;
    } else {
        float v1236 = 1.0f - v1184;
        float v1238 = 1.0f - v1185;
        float v1240 = mad(0.0721f, v1052, (mad(0.2125f, v1053, (0.7154f * v1050))));
        float v1244 = mad((v1240 - v1053), v1232, v1053);
        float v1245 = mad((v1240 - v1050), v1232, v1050);
        float v1246 = mad((v1240 - v1052), v1232, v1052);
        float v1260 = (0.5f > v1183) ? (v1183 * (v1244 + v1244)) : (mad(mad((1.0f - v1183), -2.0f, -0.0f), (1.0f - v1244), 1.0f));
        float v1264 = (0.5f > v1184) ? (v1184 * (v1245 + v1245)) : (mad(mad(v1236, -2.0f, -0.0f), (1.0f - v1245), 1.0f));
        float v1266 = (0.5f > v1185) ? (v1185 * (v1246 + v1246)) : (mad(mad(v1238, -2.0f, -0.0f), (1.0f - v1246), 1.0f));
        v1269 = v1260;
        v1270 = v1264;
        v1271 = v1266;
    }
    float v1280 = saturate(v680);
    uint4 v1282 = asuint(cb128[12u + zero]);
    float4 v1285 = cb128[14u + zero];
    float v1290 = mad((v1271 - v1052), v1232, v1052);
    float v1291 = mad((v1270 - v1050), v1232, v1050);
    float v1292 = mad((v1269 - v1053), v1232, v1053);

#if LARP_MATERIAL_MAPS
    float v1338 = (1.0f - v1226) * v638.w;
    float v1341 = mad(v1332.z, v1226, v1035);
    float v1342 = mad(-v1332.w, v1226, 1.0f) * v1280;
    float v1346 = mad(v1226, -v1228.x, v662.x);
    float v1355;
    if (v1282.w != 4785u) {
        v1355 = 0.0f;
    } else {
        v1355 = (saturate(8.0f * (-0.125f + input.color0.y)));
    }
    bool v1360 = 4785u == v1282.w;
    float v1362 = 1.0f - v953;
    uint v1367 = (rawShifts & 3u) << 2u;
    float4 v1377 = stream128.Load<float4>(764u + v1367);
    float2 v1395 = stream128.Load<float2>(780u + v1367);
    float v1414 = saturate(v1395.y * v1362);
    uint v1405 = stream128.Load(504u + v1367);
    float v1515 = 0.50392157f - (f16tof32(v1405 >> 16u));

    // A nonzero instance flag selects zero for both terms.
    // Only explicit LOD reads move inside. Material 4785 still needs
    // its own data4 tap below, and the quad operations stay converged.
    float v1516 = 0.0f, v1466 = 0.0f;
    [branch]
    if (!(abs(v1318) > 0.0f)) {
        float v1300 = stream128.Load<float>(800u + v1298);
        float4 v1303 = stream128.Load<float4>(384u + v1298);
        float4 v1309 = stream128.Load<float4>(400u + v1298);
        float4 v1327 = data6.SampleLevel(samp0, float2(mad(v1303.y, v1314, v1303.w), mad(v1303.z, v1315, v1309.x)), 0.0f);
        float4 v1329 = data4.SampleLevel(samp2, float2((v1285.w * (v1300 * v1314)), (v1285.w * (v1300 * v1315))), 0.0f);
        float v1347 = mad(v1309.w, mad(v1329.x, 2.0f, -1.0f), mad((v1309.z - v1309.y), v1327.x, v1309.y));
        float v1359 = max(input.t1.z, v962);
        float v1364 = saturate(20.0f * v1327.x);
        float v1365 = max(0.0f, mad(v1355, 2.0f, -1.0f));
        float4 v1369 = stream128.Load<float4>(536u + v1367);
        uint v1373 = asuint(v1369.z);
        uint v1375 = asuint(v1369.w);
        precise float v1384 = 1.0f - v1369.y;
        float v1385 = f16tof32(v1373);
        precise float v1386 = 1.0f - v1377.y;
        precise float v1387 = 1.0f - v1377.x;
        float4 v1388 = data5.SampleLevel(samp2, float2(mad(v1369.x, v1314, 0.5f), mad(v1369.x, v1315, 0.5f)), 0.0f);
        precise float v1391 = 1.0f / v1384;
        uint v1392 = asuint(v1391);
        float v1398 = f16tof32(v1373 >> 16u);
        float v1400 = stream128.Load<float>(232u + v1367);
        precise float v1402 = 1.0f / v1386;
        uint v1403 = asuint(v1402);
        float v1407 = v1359 - v1377.y;
        uint v1408 = v1375 >> 16u;
        uint v1411 = isinf(v1391) ? (0x7fffffffu & v1392) : v1392;
        float v1419 = saturate(1.5384616f * (input.t1.z - v1400));
        float v1423 = (v1407 == 0.0f) ? 0.0f : ((asfloat(isinf(v1402) ? (0x7fffffffu & v1403) : v1403)) * v1407);
        float v1424 = saturate(v1423);
        precise float v1429 = 1.0f / v1387;
        uint v1430 = asuint(v1429);
        float v1431 = v1359 - v1377.x;
        float v1432 = f16tof32(v1375);
        float v1433 = (max(min(v1388.y, v1385), (min(max(v1388.y, v1385), v1398)))) - v1369.y;
        float v1438 = saturate((v1433 == 0.0f) ? 0.0f : (asfloat(v1411) * v1433));
        float v1442 = sqrt(v1438);
        float v1445 = v1438 * v1438;
        float v1449 = max(min(v1388.x, v1432), (min(max(v1388.x, v1432), f16tof32(v1408))));
        float v1454 = (v1431 == 0.0f) ? 0.0f : ((asfloat(isinf(v1429) ? (0x7fffffffu & v1430) : v1430)) * v1431);
        v1516 = (v1419 * v1449) * v1515;
        float v1465 = (mad(mad(-v1438, v1438, v1442), v1355, v1445)) * (saturate((mad(v1303.x, (v1365 * v1438), v1347)) * v1364));
        v1466 = v1465 * (max(saturate(v1454), (v1414 * v1424)));
    }
    float v1464 = v1285.x * input.color0.y;
#else
    // Keep the original interleaving for a byte-exact rollback.
    float4 v1294 = cb129[12u + zero];
    uint v1298 = (rawShifts & 3u) << 2u;
    float v1300 = stream128.Load<float>(800u + v1298);
    float4 v1303 = stream128.Load<float4>(384u + v1298);
    float4 v1309 = stream128.Load<float4>(400u + v1298);
    float v1314 = input.t3.x - v1294.x;
    float v1315 = input.t3.y - v1294.y;
    float v1318 = stream131.Load<float>((rawShifts >> 4u) & 12u);
    float4 v1327 = data6.SampleLevel(samp0, float2(mad(v1303.y, v1314, v1303.w), mad(v1303.z, v1315, v1309.x)), 0.0f);
    float4 v1329 = data4.SampleLevel(samp2, float2((v1285.w * (v1300 * v1314)), (v1285.w * (v1300 * v1315))), 0.0f);
    float4 v1332 = cb128[3u + zero];
    float v1338 = (1.0f - v1226) * v638.w;
    float v1341 = mad(v1332.z, v1226, v1035);
    float v1342 = mad(-v1332.w, v1226, 1.0f) * v1280;
    float v1346 = mad(v1226, -v1228.x, v662.x);
    float v1347 = mad(v1309.w, mad(v1329.x, 2.0f, -1.0f), mad((v1309.z - v1309.y), v1327.x, v1309.y));
    float v1355;
    if (v1282.w != 4785u) {
        v1355 = 0.0f;
    } else {
        v1355 = (saturate(8.0f * (-0.125f + input.color0.y)));
    }
    float v1359 = max(input.t1.z, v962);
    bool v1360 = 4785u == v1282.w;
    float v1362 = 1.0f - v953;
    float v1364 = saturate(20.0f * v1327.x);
    float v1365 = max(0.0f, mad(v1355, 2.0f, -1.0f));
    uint v1367 = (rawShifts & 3u) << 2u;
    float4 v1369 = stream128.Load<float4>(536u + v1367);
    uint v1373 = asuint(v1369.z);
    uint v1375 = asuint(v1369.w);
    float4 v1377 = stream128.Load<float4>(764u + v1367);
    precise float v1384 = 1.0f - v1369.y;
    float v1385 = f16tof32(v1373);
    precise float v1386 = 1.0f - v1377.y;
    precise float v1387 = 1.0f - v1377.x;
    float4 v1388 = data5.SampleLevel(samp2, float2(mad(v1369.x, v1314, 0.5f), mad(v1369.x, v1315, 0.5f)), 0.0f);
    precise float v1391 = 1.0f / v1384;
    uint v1392 = asuint(v1391);
    float2 v1395 = stream128.Load<float2>(780u + v1367);
    float v1398 = f16tof32(v1373 >> 16u);
    float v1400 = stream128.Load<float>(232u + v1367);
    precise float v1402 = 1.0f / v1386;
    uint v1403 = asuint(v1402);
    uint v1405 = stream128.Load(504u + v1367);
    float v1407 = v1359 - v1377.y;
    uint v1408 = v1375 >> 16u;
    uint v1411 = isinf(v1391) ? (0x7fffffffu & v1392) : v1392;
    float v1414 = saturate(v1395.y * v1362);
    float v1419 = saturate(1.5384616f * (input.t1.z - v1400));
    float v1423 = (v1407 == 0.0f) ? 0.0f : ((asfloat(isinf(v1402) ? (0x7fffffffu & v1403) : v1403)) * v1407);
    float v1424 = saturate(v1423);
    precise float v1429 = 1.0f / v1387;
    uint v1430 = asuint(v1429);
    float v1431 = v1359 - v1377.x;
    float v1432 = f16tof32(v1375);
    float v1433 = (max(min(v1388.y, v1385), (min(max(v1388.y, v1385), v1398)))) - v1369.y;
    float v1438 = saturate((v1433 == 0.0f) ? 0.0f : (asfloat(v1411) * v1433));
    float v1442 = sqrt(v1438);
    float v1445 = v1438 * v1438;
    float v1449 = max(min(v1388.x, v1432), (min(max(v1388.x, v1432), f16tof32(v1408))));
    float v1454 = (v1431 == 0.0f) ? 0.0f : ((asfloat(isinf(v1429) ? (0x7fffffffu & v1430) : v1430)) * v1431);
    float v1462 = v1419 * v1449;
    float v1464 = v1285.x * input.color0.y;
    float v1465 = (mad(mad(-v1438, v1438, v1442), v1355, v1445)) * (saturate((mad(v1303.x, (v1365 * v1438), v1347)) * v1364));
    float v1466 = v1465 * (max(saturate(v1454), (v1414 * v1424)));
#endif

    float v1509, v1510;
    if (v1360) {
        float v1472 = v1285.x * (saturate(1.3333334f * (-0.25f + input.color0.y)));
        float v1507;
        if (0.125f >= input.color0.y) {
            float v1477 = saturate(8.0f * input.color0.y);
            uint v1482 = stream128.Load(860u + ((rawShifts & 3u) << 2u));
            float v1485 = f16tof32(v1482 >> 16u);
            float v1489 = (-1.0f + v1477) + f16tof32(v1482);
            float4 v1490 = data4.SampleLevel(samp2, float2((v1485 * v1314), (v1485 * v1315)), 0.0f);
            precise float v1493 = 1.0f / f16tof32(v1482);
            uint v1494 = asuint(v1493);
            float v1501 = (v1489 == 0.0f) ? 0.0f : ((asfloat(isinf(v1493) ? (0x7fffffffu & v1494) : v1494)) * v1489);
            v1507 = (max(v1477, (saturate(mad(v1490.x, saturate(v1501), v1477)))));
        } else {
            v1507 = 1.0f;
        }
        v1509 = v1507;
        v1510 = v1472;
    } else {
        v1509 = 1.0f;
        v1510 = v1464;
    }
#if !LARP_MATERIAL_MAPS
    bool v1512 = abs(v1318) > 0.0f;
    float v1515 = 0.50392157f - (f16tof32(v1405 >> 16u));
    float v1516 = v1462 * v1515;
#endif
    precise float v1517 = 1.0f - v1395.x;
    float v1518 = input.t1.z - v1395.x;
    precise float v1521 = 1.0f / v1517;
    uint v1522 = asuint(v1521);
    float4 v1524 = cb128[0u + zero];
    float v1526 = -0.49411765f + v953;
    float v1529 = saturate((v1377.z + (saturate(mad(input.t1.z, 64.0f, -63.0f)))) * v1377.w);
    uint v1533 = (rawShifts & 3u) << 2u;
    float2 v1535 = stream128.Load<float2>(836u + v1533);
    uint2 v1539 = stream128.Load2(852u + v1533);
    uint v1542 = isinf(v1521) ? (0x7fffffffu & v1522) : v1522;
    uint v1543 = rawShifts & 12u;
    float4 v1545 = stream129.Load<float4>(312u + v1543);
    float v1551 = stream128.Load<float>(352u + v1533);
    float3 v1554 = stream128.Load<float3>(824u + v1533);
    uint v1561 = stream131.Load(12u + ((rawShifts >> 4u) & 12u));
    float v1563 = v1524.w * v1526;
    float v1569 = v1414 * (saturate((v1518 == 0.0f) ? 0.0f : (asfloat(v1542) * v1518)));
    float v1570 = max(v1529, v1569);
    precise float v1571 = 1.0f / v1535.y;
    float v1574 = f16tof32(v1539.y);
    precise float v1575 = (f16tof32(v1539.y >> 16u)) - v1574;
    float v1578 = f16tof32(v1539.x);
    float v1579 = (f16tof32(v1539.x >> 16u)) - v1578;
    float v1580 = f16tof32(v1539.x);
    precise float v1581 = v1545.y - v1545.x;
    precise float v1582 = 1.0f / v1535.x;
    float v1583 = v1510 - v1554.z;
    float v1584 = v1510 - v1554.y;
    precise float v1587 = 1.0f / v1575;
    uint v1588 = asuint(v1587);
    precise float v1589 = v1583 * v1571;
    float v1594 = 0.003921569f * (float(v1561 & 255u));
    float v1595 = input.pos.w - v1545.x;
    precise float v1596 = v1584 * v1582;
    float v1600 = (saturate((v1583 == 0.0f) ? 0.0f : v1589)) - v1574;
    float v1601 = v1594 * v1515;
    float v1606 = max(v1580, (mad(v1579, (saturate((v1584 == 0.0f) ? 0.0f : v1596)), v1578)));
    float v1607 = saturate(v1606);
    bool v1608 = ((v1561 >> 11u) & 1u) == 1u;
    bool v1609 = v1545.z > 0.0f;
    float v1613 = (v1600 == 0.0f) ? 0.0f : ((asfloat(isinf(v1587) ? (0x7fffffffu & v1588) : v1588)) * v1600);
    float v1615 = v1515 * v1607;
    float v1617 = saturate(v1554.x * saturate(v1613));
    precise float v1623 = 1.0f / v1581;
    uint v1624 = asuint(v1623);
#if LARP_MATERIAL_MAPS
    float v1629 = max(v1466, (v1570 * (mad(mad(v1607, -v1515, v1617), v1617, v1615))));
    float v1631 = max((saturate((max(v1516, v1615)) * v1509)), min(v1509, v1629));
#else
    float v1629 = max((v1512 ? 0.0f : v1466), (v1570 * (mad(mad(v1607, -v1515, v1617), v1617, v1615))));
    float v1631 = max((saturate((max((v1512 ? 0.0f : v1516), v1615)) * v1509)), min(v1509, v1629));
#endif
    float v1635 = max(saturate(v1631), (v1608 ? 0.0f : v1601));
    float v1645 = mad((-(saturate(mad(-10.0f, v1635, 1.0f)))), (max(v1551, (v1608 ? v1594 : 0.0f))), v1635);
    float v1646 = 1.0f - (sqrt(abs(v1545.z)));
    float v1650 = (v1595 == 0.0f) ? 0.0f : ((asfloat(isinf(v1623) ? (0x7fffffffu & v1624) : v1624)) * v1595);
    float v1655;
    if (v1609) {
        precise float v1653 = 1.0f / v1646;
        v1655 = v1653;
    } else {
        v1655 = v1646;
    }
    uint v1659 = (0.5f < v1338) ? uint(v625.x) : 0u;
    float4 v1661 = cb128[1u + zero];
    float v1662 = saturate(v1341);
    uint v1663 = asuint(v1342);
    float v1665 = saturate(v1650);
    precise float v1667 = (v1545.w - v1665) * v1655;
    bool v1668 = v1545.w > v1665;
    float v1670 = v1545.w * v1665;
    precise float v1671 = 1.0f / (v1667 + v1665);
    precise float v1672 = v1670 * v1671;
    precise float v1680 = 1.0f / ((1.000001f - v1665) - v1667);
    float v1682 = v1668 ? ((v1670 == 0.0f) ? 0.0f : v1672) : (mad(((1.0f - v1545.w) * (-1.0f + v1665)), v1680, 1.0f));
    float v1685 = v1661.x + v1563;
    float v1686 = float((v158 + 19u) & 63u);
    float2 v1693 = stream129.Load<float2>(v1543 + 304u);
    float v1696 = mad(0.06711056f, mad(5.588238f, v1686, input.pos.x), (0.00583715f * mad(5.588238f, v1686, input.pos.y)));
    float v1697 = mad(input.t1.z, v1023, (mad(input.t1.x, v1020, (input.t1.y * v1017))));
    precise float v1700 = 1.0f / input.t10.w;
    float v1701 = frac(v1696);
    precise float v1706 = input.t10.x * v1700;
    float v1708 = (input.t10.x == 0.0f) ? 0.0f : v1706;
    precise float v1710 = input.t10.y * v1700;
    float v1712 = (input.t10.y == 0.0f) ? 0.0f : v1710;
    float v1713 = frac(52.982918f * ((v1701 >= 1.0f) ? 0.99999994f : v1701));
    float v1715 = (v1713 >= 1.0f) ? 0.99999994f : v1713;
    float v1718 = (mad((v1693.y - v1693.x), saturate(v1682), v1693.x)) * v1685;
    uint v1719 = QuadReadAcrossX(v1663);
    uint v1720 = QuadReadAcrossX(v1659);
    float v1722 = asfloat(v1719) + v1342;
    uint v1724 = v1720 + v1659;
    uint v1725 = QuadReadAcrossY(asuint(v1722));
    uint v1726 = QuadReadAcrossY(v1724);
    float v1728 = v1722 + asfloat(v1725);
    float4 v1730 = cb128[13u + zero];
    float v1781;
    if (v1730.w <= 0.0f) {
        v1781 = v1662;
    } else {
        uint v1734 = asuint(v960);
        uint v1735 = asuint(v961);
        uint v1736 = asuint(v962);
        float v1748 = ddx_coarse(asfloat(v1735));
        float v1750 = ddy_coarse(asfloat(v1735));
        float v1752 = stream129.Load<float>(1568u + v1543);
        float v1756 = ddx_coarse(asfloat(v1734));
        float v1759 = ddy_coarse(asfloat(v1734));
        float v1763 = ddx_coarse(asfloat(v1736));
        float v1765 = ddy_coarse(asfloat(v1736));
        float v1770 = (mad(v1765, v1765, (mad(v1759, v1759, (v1750 * v1750))))) + (mad(v1763, v1763, (mad(v1756, v1756, (v1748 * v1748)))));
        float v1776 = sqrt(min(0.18f, (((v1730.w * 0.15915494f) * v1770) * (v1752 + 1.0f))));
        v1781 = (saturate(v1776 + v1662));
    }
    bool v1783 = v1724 != (0u - v1726);
    bool v1785 = 0.0f < v1728;
    precise float v1791 = 1.0f / ((abs(v961) + abs(v960)) + abs(v962));
    precise float v1792 = v960 * v1791;
    precise float v1796 = v962 * -v1791;
    uint v1800 = asuint(saturate((v962 == 0.0f) ? 0.0f : v1796));
    precise float v1801 = v961 * v1791;
    uint v1804 = v1800 ^ 0x80000000u;
    float v1807 = asfloat((0.0f <= ((v960 == 0.0f) ? 0.0f : v1792)) ? v1800 : v1804);
    float v1811 = mad(v961, v1791, (asfloat((0.0f <= ((v961 == 0.0f) ? 0.0f : v1801)) ? v1800 : v1804)));
    float v1812 = mad(2047.5f, mad(v960, v1791, v1807), 2047.5f);
    float v1813 = mad(2047.5f, v1811, 2047.5f);
    uint v1833;
    float v1834;
    if (v1783) {
        float v1821 = 15.0f * (saturate(mad(0.13333334f, v1715, (-0.06666667f + v1342))));
        float v1831 = v1785 ? (0.003921569f * (float(((uint(v1821) << 4u) | v1659) & 255u))) : (0.003921569f * float(v1659));
        v1833 = (v1785 ? 27u : 26u);
        v1834 = v1831;
    } else {
        v1833 = (v1785 ? 5u : 0u);
        v1834 = (v1785 ? v1342 : 0.0f);
    }
    uint v1835 = uint(v1812);
    uint v1839 = (uint(v1813) << 12u) | v1835;
    float v1848 = saturate(mad(v625.y, 0.04f, 0.04f));
    float v1849 = saturate(v1346);
    float v1850 = min(max(v1645, -1.0f), 1.0f);
    float v1852 = v64.y * 0.5f;
    float v1854 = 1.0f - v1781;
    float v1855 = 0.003921569f * (float(v1835 & 255u));
    float v1856 = 0.003921569f * (float((v1839 >> 8u) & 255u));
    float v1857 = 0.003921569f * (float((v1839 >> 16u) & 255u));
    float v1860 = max(max(v1292, v1291), v1290);
    float v1864 = (0u != v1833) ? v1834 : 0.5f;
    float v1866 = 0.003921569f * float(v1833);
    float v1867 = (v1708 - input.pos.x) + (v64.x * 0.5f);
    float v1868 = v1712 - input.pos.y;
    precise float v1869 = 1.0f / ((2.879521f * max(0.17364f, v1697)) * v1693.y);
    float2 v1871 = stream129.Load<float2>(1728u + v1543);
    precise float v1874 = v1718 * v1869;
    float v1876 = (v1718 == 0.0f) ? 0.0f : v1874;
    uint v1877 = asuint(v1876);
    precise float v1878 = v1871.y - v1871.x;
    float v1879 = v1860 - v1871.x;
    float v1880 = mad(v1715, 0.007843138f, -0.003921569f);
    precise float v1881 = 1.0f / v1878;
    uint v1882 = asuint(v1881);
    float v1884 = saturate(v1880 + v1850);
    float v1891 = (v1879 == 0.0f) ? 0.0f : ((asfloat(isinf(v1881) ? (0x7fffffffu & v1882) : v1882)) * v1879);
    float v1894 = saturate(1.0f - v1849);
    float v1898 = -saturate(v1891);
    float v1902 = mad(v1898, v1848, 1.0f);
    float v1906 = mad(v1849, (-mad(v1898, v1848, v1291)), v1902);
    float v1909 = sqrt(mad(v1849, (-mad(v1898, v1848, v1292)), v1902));
    float v1910 = sqrt(mad((-mad(v1898, v1848, v1290)), v1849, v1902));
    float v1911 = v1868 + v1852;

    // Keep the packed material bits and per-target rounding in form-0 order.
    output.rt0.x = (v1894 * v1292);
    output.rt0.y = (v1894 * v1291);
    output.rt0.z = (v1894 * v1290);
    output.rt0.w = v1866;
    output.rt1.x = v1854;
    output.rt1.y = v1855;
    output.rt1.z = v1856;
    output.rt1.w = v1857;
    uint v1924 = (0x80000000u & v1877) | (0x7fffffffu & (asuint(sqrt(abs(v1876)))));
    output.rt2.x = (sqrt(1.0f - v1909));
    output.rt2.y = (sqrt(1.0f - sqrt(v1906)));
    output.rt2.z = (sqrt(1.0f - v1910));
    output.rt2.w = v1864;
    output.rt3.x = (saturate((saturate(mad(asfloat(v1924), 0.5f, 0.5f))) + v1880));
    output.rt3.y = v1884;
    output.rt3.z = (0.003921569f * (float(v166 & 255u)));
    output.rt3.w = (0.003921569f * (float((v166 >> 8u) & 255u)));
    output.rt4.x = v1867;
    output.rt4.y = v1911;
    return output;
}
