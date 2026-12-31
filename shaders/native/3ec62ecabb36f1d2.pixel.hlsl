// 3ec62ecabb36f1d2 | Two layers of a surface, the second by a painted mask
// v numbers trace rounding and branch joins to the unmasked form-0 program.
// Two pieces of work are left out where the title multiplies them by nought: the
// second layer where nothing of it is painted, and what the weather lays on the
// surface where its record holds that at zero.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 3ec62ecabb36f1d2.pixel.dxil shaders/native/3ec62ecabb36f1d2.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 3ec62ecabb36f1d2.quad-mask-pixel.dxil shaders/native/3ec62ecabb36f1d2.pixel.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#ifndef QUAD_MASK
// BINDS: 11b4648cab143067
#else
// BINDS: 4f5b8d5a800bbbac
#endif
#pragma dxc diagnostic ignored "-Winline-asm"

cbuffer Roots : register(b0, space0) { uint4 root[5]; }
ByteAddressBuffer instance : register(t130, space1);
ByteAddressBuffer ids : register(t0, space2);
ByteAddressBuffer props : register(t2, space2);
cbuffer Material : register(b128, space1) { float4 material[4096]; }
ByteAddressBuffer masks : register(t1, space2);
SamplerState colors : register(s11, space2);
SamplerState surface : register(s3, space2);
Texture2DArray<float4> noise : register(t4, space2);
SamplerState nearest : register(s2, space2);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer weather : register(t128, space1);
cbuffer View : register(b129, space1) { float4 view[4096]; }
SamplerState smooth : register(s0, space2);
Texture2D<float4> cover : register(t6, space2);
Texture2D<float4> blotches : register(t3, space2);
Texture2D<float4> ground : register(t5, space2);
ByteAddressBuffer camera : register(t131, space1);
#include "gbuffer_layers.hlsli"

struct Input {
    noperspective float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 color2 : COLOR2;
    float4 uv0 : TEXCOORD0;
    float3 uv1 : TEXCOORD1;
    float uv9 : TEXCOORD9;
    float3 uv3 : TEXCOORD3;
    float3 uv4 : TEXCOORD4;
    float3 uv5 : TEXCOORD5;
    float3 uv6 : TEXCOORD6;
    float3 uv7 : TEXCOORD7;
    float3 uv8 : TEXCOORD8;
    float4 uv19 : TEXCOORD19;
    nointerpolation uint front : SV_IsFrontFace;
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
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1u);
    if (((root[4u + zero].y >> lane) & 1u) == 0u) discard;
    uint shifts = root[4u + zero].w;
#else
    uint zero = root[4].y;
    uint shifts = root[4u + zero].z;
#endif
    uint4 v10 = root[3u + zero];
    uint v19 = instance.Load(20u + ((shifts >> 2u) & 12u));
    uint v22 = (shifts >> 28u) & 12u;
    uint v23 = 0x7fffffc0u - v22;
    uint v29 = ids.Load(min(v10.z, v23) + v22);
    uint v34 = ids.Load(min(v10.z + 12u, v23) + v22);
    uint v39 = ids.Load(min(v10.z + 16u, v23) + v22);
    uint v44 = ids.Load(min(v10.z + 32u, v23) + v22);
    uint v49 = ids.Load(min(v10.z + 44u, v23) + v22);
    uint v52 = (shifts >> 24u) & 12u;
    uint v60 = props.Load(min((v19 * 48u) | 12u, 0x7fffffc0u - v52) + v52);
    uint4 v65 = asuint(material[4u + zero]);
    bool v67 = v65.z == 0x3f800000u;
    float4 v72 = material[5u + zero];
    float v74 = v72.x * (v67 ? input.uv0.x : input.uv0.z);
    float v81 = mad(-v72.y, 1.0f - (v67 ? input.uv0.y : input.uv0.w), 1.0f);
    uint4 v85 = asuint(material[9u + zero]);
    uint v89 = (v60 >> 16u) << 5u;
    uint4 v91 = asuint(material[8u + zero]);
    uint v107;
    [branch] if (v85.y != 0x3f800000u) {
        v107 = v91.z;
    } else {
        uint v97 = masks.Load(v89 + ((shifts >> 26u) & 12u));
        float v101 = 0.003921569f * float(v97 >> 24u);
        v107 = (1.0f > v101) ? asuint(v101) : v91.z;
    }
    uint v113 = masks.Load(v89 + ((shifts >> 26u) & 12u));
    uint4 v116 = asuint(material[7u + zero]);
    bool v122 = v116.y == 0x3f800000u;
    Texture2D<float4> tex128 = ResourceDescriptorHeap[textureSlot(v49)];
    float4 v131 = tex128.Sample(surface, float2(v122 ? input.uv0.x : input.uv0.z, v122 ? input.uv0.y : input.uv0.w));
    float v139 = float(v113 >> 24u);
    float4 v143 = material[16u + zero];
    bool v146 = abs(v143.x) > 0.0f;
    float v157 = mad(asfloat(v107), v131.z, mad(asfloat(v91.w), v131.w, mad(asfloat(v91.x), v131.x, asfloat(v91.y) * v131.y)));
    float v162 = saturate(mad((abs(asfloat(v116.z)) > 0.0f) ? (1.0f - v157) : v157, input.color1.x, input.color1.x));
    float v164 = asfloat(v85.x);
    float v167 = 1.0f / max(0.001f, v164 * v164);
    float v171 = 1.0f / max(0.01f, mad(1.0f - v167, v162, v167));
    Texture2D<float4> tex185 = ResourceDescriptorHeap[textureSlot(v39)];
    float v186 = saturate(mad(saturate(v162 * v171), (1.0f > mad(0.003921569f, v139, asfloat(v85.y))) ? (0.003921569f * v139) : min(asfloat(v85.z), 0.011764707f * v139), asfloat(v85.w)));
    float v193;
    [branch] if (v146) {
        v193 = v186;
    } else {
        float4 v188 = tex185.Sample(colors, float2(v74, v81));
        v193 = v188.w * v186;
    }
    Texture2D<float4> tex201 = ResourceDescriptorHeap[textureSlot(v29)];
    uint4 v203 = asuint(material[1u + zero]);
    bool v205 = v203.y == 0x3f800000u;
    float v206 = v205 ? input.uv0.y : input.uv0.w;
    float v207 = v205 ? input.uv0.x : input.uv0.z;
    float4 v208 = tex201.Sample(colors, float2(v207, v206));
    Texture2DArray<float4> tex216 = ResourceDescriptorHeap[textureSlot(v34)];
    float4 v219 = material[14u + zero];
    float v603, v604, v605, v606, v607, v612, v615, v616;
    uint v608, v609, v610, v611, v613, v614;
    [branch] if (0.0f != v208.w) {
        uint v257 = ids.Load(min(v10.z + 24u, v23) + v22);
        uint v259 = ids.Load(min(v10.z + 28u, v23) + v22);
        uint v261 = ids.Load(min(v10.z + 36u, v23) + v22);
        float4 v264 = material[3u + zero];
        float v268 = (0.1f > (v264.y + (-1.0f))) ? 0.0f : 1.0f;
        Texture2D<float4> tex284 = ResourceDescriptorHeap[textureSlot(v259)];
        float4 v285 = tex284.Sample(surface, float2(v207, v206));
        Texture2D<float4> tex293 = ResourceDescriptorHeap[textureSlot(v257)];
        float4 v294 = tex293.Sample(colors, float2(v207, v206));
        Texture2D<float4> tex300 = ResourceDescriptorHeap[textureSlot(v261)];
        float4 v301 = tex300.Sample(surface, float2(v207, v206));
        float v304 = 1.0f - v285.w;
        float v310 = asfloat(v203.x) * mad(-v219.w, v304, 1.0f);
        float4 v312 = material[3u + zero];
        uint4 v320 = asuint(material[21u + zero]);
        float2 r342 = turned(float2(v207, v206), v320.w);
        float v342 = r342.x, v341 = r342.y;
        float4 v344 = material[20u + zero];
        float v480, v481, v482;
        [branch] if ((24.0f == v344.w) && (24.0f == v344.z)) {
            v480 = 0.0f;
            v481 = 0.5f;
            v482 = 0.0f;
        } else {
            float v353 = asfloat(v320.x);
            float v359 = mad((v353 < 0.0f) ? 0.0f : 1.0f, v353 - v285.x, v285.x);
            float v390 = detailLayer(v320.y, 16.0f * v285.y, 24u + zero);
            float v388 = (v344.z * input.uv9) * v342;
            float v389 = (v344.w * input.uv9) * v341;
            float3 d467 = layerDetail(tex216, colors, noise, nearest, float2(v388, v389), v390, asfloat(v320.z), true);
            float v467 = d467.x, v468 = d467.y, v469 = d467.z;
            float v473 = v344.y * v359;
            v480 = v473 * mad(v468, 2.0f, -1.0f);
            v481 = mad(-0.5f + v469, v359, 0.5f);
            v482 = v473 * mad(v467, 2.0f, -1.0f);
        }
        float v489 = 2.0f + mad(mad(v294.x, 2.0f, -1.0f), -v482, -(mad(v294.y, 2.0f, -1.0f) * v480));
        float v491 = mad(-0.5f + v294.y, v489, v480);
        float v493 = mad(-0.5f + v294.x, v489, v482);
        uint4 v499 = asuint(material[0u + zero]);
        float v501 = asfloat(v499.w);
        bool v504 = (v501 < 1.0f) || (v501 > 1.0f);
        float v506 = v504 ? (v501 * v491) : v491;
        float v508 = v504 ? (v501 * v493) : v493;
        float v522 = sqrt(max(0.0001f, mad(-v493, v493, mad(-v491, v491, 1.0f))));
        float v523 = mad(v522, input.uv4.z, mad(v508, v205 ? input.uv5.z : input.uv7.z, v506 * (v205 ? input.uv6.z : input.uv8.z)));
        float v524 = mad(v522, input.uv4.y, mad(v508, v205 ? input.uv5.y : input.uv7.y, v506 * (v205 ? input.uv6.y : input.uv8.y)));
        float v526 = mad(v522, input.uv4.x, mad(v508, v205 ? input.uv5.x : input.uv7.x, v506 * (v205 ? input.uv6.x : input.uv8.x)));
        float v530 = rsqrt(max(mad(v523, v523, mad(v526, v526, v524 * v524)), 1.1754944e-38f));
        float v531 = v523 * v530;
        float v532 = v524 * v530;
        float v537 = rsqrt(max(mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y)), 1.1754944e-38f));
        float v543 = v526 * v530;
        float4 v546 = material[22u + zero];
        float v552 = v285.z + v285.z;
        float v571 = saturate(mad(0.5f * saturate(mad(v481, 2.0f, -1.0f)), v546.z, mad(v546.y, saturate(mad(v481, -2.0f, 1.0f)), v301.y)));
        float4 v574 = material[2u + zero];
        float4 v579 = material[23u + zero];
        float v582 = mad(v579.w, mad(mad(mad(1.0f - v285.z, -2.0f, -0.0f), 1.0f - v481, mad(-v552, v481, 1.0f)), (0.5f > v285.z) ? 0.0f : 1.0f, mad(v552, v481, -v285.z)), -0.49411765f + v285.z);
        float v584 = saturate(1.0f - mad(-v531, input.uv3.z * v537, mad(v543, -(input.uv3.x * v537), -(v532 * (input.uv3.y * v537)))));
        float v585 = v584 * v584;
        float v591 = v585 * v585;
        v603 = v301.x;
        v604 = mad(v591 * v591, v585 * mad(v571, v574.w + 1.0f, -v571), v571);
        v605 = mad(v310, mad(v208.z, mad(v268, input.color2.z - input.color0.z, input.color0.z), -v208.z), v208.z);
        v606 = mad(v310, mad(v208.y, mad(v268, input.color2.y - input.color0.y, input.color0.y), -v208.y), v208.y);
        v607 = mad(v310, mad(v208.x, mad(v268, input.color2.x - input.color0.x, input.color0.x), -v208.x), v208.x);
        v608 = asuint(saturate(saturate(v304 - v219.w) + v312.x));
        v609 = asuint(v532);
        v610 = asuint(v543);
        v611 = asuint(v531);
        v612 = mad(v574.y, v582, 0.49411765f + v574.z);
        v613 = uint(v264.z);
        v614 = v499.z;
        v615 = v285.w;
        v616 = v481;
    } else {
        v603 = 0.0f;
        v604 = 0.0f;
        v605 = 0.0f;
        v606 = 0.0f;
        v607 = 0.0f;
        v608 = 0u;
        v609 = 0u;
        v610 = 0u;
        v611 = 0u;
        v612 = 0.0f;
        v613 = 0u;
        v614 = 0u;
        v615 = 0.0f;
        v616 = 0.0f;
    }
    float4 v617 = tex185.Sample(colors, float2(v74, v81));
    float v1062, v1063, v1064, v1065, v1066, v1071, v1074;
    uint v1067, v1068, v1069, v1070, v1072, v1073;
    // Where the second layer has no weight, only its light on the first one and one
    // more normalization are left of it. Its samples take their slopes from the
    // quad, so a quad leaves them out only where none of its four lanes needs them.
    bool second = 0.0f != ((v143.y != 0.0f) || (!v146)) ? v617.w : v208.w;
    uint adds = second && ((v193 != 0.0f) || (input.color1.y < 0.0f));
    adds |= QuadReadAcrossX(adds);
    adds |= QuadReadAcrossY(adds);
    [branch] if (second && (adds == 0u)) {
        float n0 = asfloat(v609), n1 = asfloat(v610), n2 = asfloat(v611);
        float len = rsqrt(max(mad(n2, n2, mad(n1, n1, n0 * n0)), 1.1754944e-38f));
        float light = mad(mad(saturate(v616), 2.0f, -1.0f), material[22u + zero].x, 1.0f);
        v1062 = v603;
        v1063 = v604;
        v1064 = light * v605;
        v1065 = light * v606;
        v1066 = light * v607;
        v1067 = v608;
        v1068 = asuint(len * n0);
        v1069 = asuint(len * n1);
        v1070 = asuint(len * n2);
        v1071 = v612;
        v1072 = v613;
        v1073 = v614;
        v1074 = v615;
    } else if (second) {
        uint v639 = ids.Load(min(v10.z + 8u, v23) + v22);
        uint v641 = ids.Load(min(v10.z + 20u, v23) + v22);
        uint v643 = ids.Load(min(v10.z + 40u, v23) + v22);
        float4 v646 = material[6u + zero];
        float v650 = (0.1f > (v646.w + (-1.0f))) ? 0.0f : 1.0f;
        Texture2D<float4> tex662 = ResourceDescriptorHeap[textureSlot(v643)];
        float4 v663 = tex662.Sample(colors, float2(v74, v81));
        Texture2D<float4> tex669 = ResourceDescriptorHeap[textureSlot(v641)];
        float4 v670 = tex669.Sample(surface, float2(v74, v81));
        Texture2D<float4> tex678 = ResourceDescriptorHeap[textureSlot(v639)];
        float4 v679 = tex678.Sample(surface, float2(v74, v81));
        float v682 = 1.0f - v670.w;
        float4 v685 = material[4u + zero];
        float v689 = v685.y * mad(-v219.w, v682, 1.0f);
        float4 v695 = material[6u + zero];
        uint4 v703 = asuint(material[26u + zero]);
        float2 r725 = turned(float2(v74, v81), v703.w);
        float v725 = r725.x, v724 = r725.y;
        float4 v727 = material[25u + zero];
        float v863, v864, v865;
        [branch] if ((24.0f == v727.w) && (24.0f == v727.z)) {
            v863 = 0.5f;
            v864 = 0.0f;
            v865 = 0.0f;
        } else {
            float v736 = asfloat(v703.x);
            float v744 = mad((v736 < 0.0f) ? 0.0f : 1.0f, v736 - v670.x, v670.x);
            float v773 = detailLayer(v703.y, 16.0f * v670.y, 29u + zero);
            float v771 = (v727.z * input.uv9) * v725;
            float v772 = (v727.w * input.uv9) * v724;
            float3 d850 = layerDetail(tex216, colors, noise, nearest, float2(v771, v772), v773, asfloat(v703.z), true);
            float v850 = d850.x, v851 = d850.y, v852 = d850.z;
            float v856 = v727.y * v744;
            v863 = mad(-0.5f + v852, v744, 0.5f);
            v864 = v856 * mad(v851, 2.0f, -1.0f);
            v865 = v856 * mad(v850, 2.0f, -1.0f);
        }
        float v872 = 2.0f + mad(mad(v663.x, 2.0f, -1.0f), -v865, -(mad(v663.y, 2.0f, -1.0f) * v864));
        float v874 = mad(-0.5f + v663.y, v872, v864);
        float v876 = mad(-0.5f + v663.x, v872, v865);
        float4 v878 = material[4u + zero];
        bool v882 = (v878.x < 1.0f) || (v878.x > 1.0f);
        float v888 = v882 ? (v878.x * v874) : v874;
        float v891 = v882 ? (v878.x * v876) : v876;
        float v904 = sqrt(max(0.0001f, mad(-v876, v876, mad(-v874, v874, 1.0f))));
        float v905 = mad(v904, input.uv4.z, mad(v891, v67 ? input.uv5.z : input.uv7.z, v888 * (v67 ? input.uv6.z : input.uv8.z)));
        float v906 = mad(v904, input.uv4.y, mad(v891, v67 ? input.uv5.y : input.uv7.y, v888 * (v67 ? input.uv6.y : input.uv8.y)));
        float v909 = mad(v904, input.uv4.x, mad(v891, v67 ? input.uv5.x : input.uv7.x, v888 * (v67 ? input.uv6.x : input.uv8.x)));
        float v912 = rsqrt(mad(v905, v905, mad(v909, v909, v906 * v906)));
        float v918 = asfloat(v609);
        float v921 = asfloat(v610);
        float v928 = rsqrt(max(mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y)), 1.1754944e-38f));
        float v935 = v193 - input.color1.y;
        float v938 = (input.color1.y < v193) ? v935 : max(0.0f, v935);
        float v939 = mad(mad(v906, v912, -v918), v938, v918);
        float v940 = asfloat(v611);
        float v943 = mad(mad(v909, v912, -v921), v938, v921);
        float v948 = mad(mad(v905, v912, -v940), v938, v940);
        float v951 = mad(-(mul0(v905, v912)), input.uv3.z * v928, mad(mul0(v909, v912), -(input.uv3.x * v928), -((mul0(v906, v912)) * (input.uv3.y * v928))));
        float4 v953 = material[27u + zero];
        float v966 = v670.z + v670.z;
        float v975 = saturate(mad(0.5f * saturate(mad(v863, 2.0f, -1.0f)), v953.z, mad(v953.y, saturate(mad(v863, -2.0f, 1.0f)), v679.y)));
        float4 v978 = material[6u + zero];
        float4 v989 = material[28u + zero];
        float v992 = mad(v989.w, mad(mad(mad(1.0f - v670.z, -2.0f, -0.0f), 1.0f - v863, mad(-v966, v863, 1.0f)), (0.5f > v670.z) ? 0.0f : 1.0f, mad(v966, v863, -v670.z)), -0.49411765f + v670.z);
        float4 v994 = material[22u + zero];
        float v997 = mad(saturate(v616), 2.0f, -1.0f);
        float v1006 = saturate(1.0f - v951);
        float v1007 = v1006 * v1006;
        float4 v1011 = material[5u + zero];
        float v1017 = mad(mad(mad(saturate(v863), 2.0f, -1.0f), v953.x, -(v994.x * v997)), v193, mad(v997, v994.x, 1.0f));
        float v1020 = v1007 * v1007;
        float v1026 = asfloat(v608);
        float v1032 = asfloat(v614);
        float4 v1034 = material[3u + zero];
        float v1049 = rsqrt(max(mad(v948, v948, mad(v943, v943, v939 * v939)), 1.1754944e-38f));
        v1062 = mad(v679.x - v603, v193, v603);
        v1063 = mad(mad(v1020 * v1020, v1007 * mad(v975, v978.y + 1.0f, -v975), v975 - v604), v193, v604);
        v1064 = v1017 * mad(mad(v689, mad(v617.z, mad(v650, input.color2.z - input.color0.z, input.color0.z), -v617.z), v617.z - v605), v193, v605);
        v1065 = v1017 * mad(mad(v689, mad(v617.y, mad(v650, input.color2.y - input.color0.y, input.color0.y), -v617.y), v617.y - v606), v193, v606);
        v1066 = v1017 * mad(mad(v689, mad(v617.x, mad(v650, input.color2.x - input.color0.x, input.color0.x), -v617.x), v617.x - v607), v193, v607);
        v1067 = asuint(mad(saturate(saturate(v682 - v219.w) + v695.z) - v1026, v193, v1026));
        v1068 = asuint(v1049 * v939);
        v1069 = asuint(v1049 * v943);
        v1070 = asuint(v1049 * v948);
        v1071 = mad(mad(v1011.w, v992, (0.49411765f + v978.x) - v612), v193, v612);
        v1072 = (0.5f < v193) ? uint(asfloat(v116.x)) : v613;
        v1073 = asuint(mad(v1034.w - v1032, v193, v1032));
        v1074 = mad(v670.w - v615, v193, v615);
    } else {
        v1062 = v603;
        v1063 = v604;
        v1064 = v605;
        v1065 = v606;
        v1066 = v607;
        v1067 = v608;
        v1068 = v609;
        v1069 = v610;
        v1070 = v611;
        v1071 = v612;
        v1072 = v613;
        v1073 = v614;
        v1074 = v615;
    }
    float4 v1076 = material[12u + zero];
    float4 v1082 = material[13u + zero];
    Texture2D<float4> tex1091 = ResourceDescriptorHeap[textureSlot(v44)];
    float4 v1092 = tex1091.Sample(colors, float2(mad(v1076.y, input.uv0.z, v1082.x), v1082.y + mad(-v1076.z, 1.0f - input.uv0.w, 1.0f)));
    float v1098 = v1092.w * input.color0.w;
    float v1101 = 0.003921569f * float(((v113 >> 16u) & 0xffu));
    uint v1110;
    [branch] if (1.0f > v1101) {
        v1110 = asuint(v1101);
    } else {
        uint4 v1105 = asuint(material[10u + zero]);
        v1110 = v1105.x;
    }
    float4 v1112 = material[10u + zero];
    float v1126;
    [branch] if (v1112.y == 0.0f) {
        v1126 = asfloat(v1110) * v1098;
    } else {
        v1126 = saturate(v1112.z * ((-1.0f + v1098) + asfloat(v1110)));
    }
    float v1199, v1200, v1201, v1202, v1203, v1205;
    uint v1204;
    [branch] if ((0.0f < v1126) || (0.0f > v1126)) {
        float4 v1135 = material[11u + zero];
        float v1137 = v1135.x * v1126;
        float v1174, v1175, v1176;
        [branch] if (v1112.w == 0.0f) {
            v1174 = v1092.x;
            v1175 = v1092.y;
            v1176 = v1092.z;
        } else {
            float v1141 = mad(0.0721f, v1064, mad(0.2125f, v1066, 0.7154f * v1065));
            float v1143 = mad(v1141 - v1066, v1137, v1066);
            float v1153 = mad(v1141 - v1065, v1137, v1065);
            float v1161 = mad(v1141 - v1064, v1137, v1064);
            v1174 = (0.5f > v1092.x) ? (v1092.x * (v1143 + v1143)) : mad(mad(1.0f - v1092.x, -2.0f, -0.0f), 1.0f - v1143, 1.0f);
            v1175 = (0.5f > v1092.y) ? (v1092.y * (v1153 + v1153)) : mad(mad(1.0f - v1092.y, -2.0f, -0.0f), 1.0f - v1153, 1.0f);
            v1176 = (0.5f > v1092.z) ? (v1092.z * (v1161 + v1161)) : mad(mad(1.0f - v1092.z, -2.0f, -0.0f), 1.0f - v1161, 1.0f);
        }
        v1199 = saturate(mad(-v1076.x, v1126, v1062));
        v1200 = saturate(mad(v1135.y, v1126, v1063));
        v1201 = mad(v1176 - v1064, v1137, v1064);
        v1202 = mad(v1175 - v1065, v1137, v1065);
        v1203 = mad(v1174 - v1066, v1137, v1066);
        v1204 = asuint((mad(-v1135.z, v1126, 1.0f) * asfloat(v1067)));
        v1205 = (1.0f - v1126) * v1074;
    } else {
        v1199 = v1062;
        v1200 = v1063;
        v1201 = v1064;
        v1202 = v1065;
        v1203 = v1066;
        v1204 = v1067;
        v1205 = v1074;
    }
    uint v1206 = shifts & 12u;
    float4 v1210 = frame.Load<float4>(304u + v1206);
    float2 v1216 = frame.Load<float2>(320u + v1206);
    uint v1220 = (shifts >> 2u) & 12u;
    float v1221 = instance.Load<float>(v1220);
    uint v1263 = (shifts & 3u) << 2u;
    float4 v1284 = view[12u + zero];
    float v1286 = input.uv3.x - v1284.x;
    float v1289 = input.uv3.y - v1284.y;
    float v1310 = rsqrt(max(mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y)), 1.1754944e-38f));
    float v1324 = distanceScale(input.pos.w, v1210, v1216) * (-0.49411765f + v1071);
    uint4 v1330 = asuint(material[14u + zero]);
    float4 v1342 = weather.Load<float4>(536u + v1263);
    float4 v1348 = weather.Load<float4>(764u + v1263);
    float2 v1354 = weather.Load<float2>(780u + v1263);
    float v1378 = asfloat(v1070);
    // What the weather lays on a surface, wet by the look of it, comes through the
    // maps below alone. An instance can refuse it, and where the weather record
    // holds both of its ranges at zero nothing of it is left. Then no map is read.
    uint v1368 = weather.Load(504u + v1263);
    float v1581 = 0.50392157f - f16tof32(v1368 >> 16u);
    float2 lift = f16tof32(uint2(asuint(v1342.z), asuint(v1342.z) >> 16u));
    bool dry = (asuint(v1342.w) == 0u) && (max(lift.x, lift.y) <= v1342.y) && (v1342.y < 1.0f);
    float puddle = 0.0f, wet = 0.0f;
    float v1438 = saturate(v1354.y * (1.0f - v1071));
    [branch] if (!(dry || (abs(v1221) > 0.0f))) {
        float v1267 = weather.Load<float>(800u + v1263);
        float4 v1270 = weather.Load<float4>(384u + v1263);
        float4 v1276 = weather.Load<float4>(400u + v1263);
        float4 v1298 = cover.SampleLevel(smooth, float2(mad(v1270.y, v1286, v1270.w), mad(v1270.z, v1289, v1276.x)), 0.0f);
        float4 v1304 = blotches.SampleLevel(nearest, float2(v219.y * (v1267 * v1286), v219.y * (v1267 * v1289)), 0.0f);
        float4 v1361 = ground.SampleLevel(nearest, float2(mad(v1342.x, v1286, 0.5f), mad(v1342.x, v1289, 0.5f)), 0.0f);
        float v1340;
        [branch] if (v1330.z != 4785u) {
            v1340 = 0.0f;
        } else {
            v1340 = saturate(8.0f * ((-0.125f) + input.color1.w));
        }
        float v1365 = weather.Load<float>(232u + v1263);
        float v1373 = 1.0f / (1.0f - v1342.y);
        float v1379 = max(input.uv4.z, v1378);
        float v1380 = v1379 - v1348.y;
        float v1382 = 1.0f / (1.0f - v1348.y);
        uint v1391 = asuint(v1342.z);
        float v1392 = f16tof32(v1391);
        float v1399 = max(min(v1361.y, v1392), min(max(v1361.y, v1392), f16tof32(v1391 >> 16u))) - v1342.y;
        float v1405 = 1.0f / (1.0f - v1348.x);
        float v1410 = saturate(mul0(v1399, unsignedInf(v1373)));
        float v1415 = v1379 - v1348.x;
        uint v1420 = asuint(v1342.w);
        float v1421 = f16tof32(v1420);
        float v1433 = mad(v1270.x, max(0.0f, mad(v1340, 2.0f, -1.0f)) * v1410, mad(v1276.w, mad(v1304.x, 2.0f, -1.0f), mad(v1276.z - v1276.y, v1298.x, v1276.y))) * saturate((2e+01f) * v1298.x);
        float v1440 = max(saturate(mul0(v1415, unsignedInf(v1405))), v1438 * saturate(mul0(v1380, unsignedInf(v1382))));
        puddle = (mad(mad(-v1410, v1410, sqrt(v1410)), v1340, v1410 * v1410) * saturate(v1433)) * v1440;
        wet = (saturate(1.5384616f * (input.uv4.z - v1365)) * max(min(v1361.x, v1421), min(max(v1361.x, v1421), f16tof32(v1420 >> 16u)))) * v1581;
    }
    float v1491, v1492;
    [branch] if (4785u == v1330.z) {
        float v1489;
        [branch] if (0.125f >= input.color1.w) {
            uint v1461 = weather.Load(860u + v1263);
            float v1464 = f16tof32(v1461 >> 16u);
            float4 v1467 = blotches.SampleLevel(nearest, float2(v1464 * v1286, v1464 * v1289), 0.0f);
            float v1471 = saturate(8.0f * input.color1.w);
            float v1473 = (-1.0f + v1471) + f16tof32(v1461);
            float v1475 = 1.0f / f16tof32(v1461);
            v1489 = max(v1471, saturate(mad(v1467.x, saturate(mul0(v1473, unsignedInf(v1475))), v1471)));
        } else {
            v1489 = 1.0f;
        }
        v1491 = v1489;
        v1492 = v1082.z * saturate(1.3333334f * ((-0.25f) + input.color1.w));
    } else {
        v1491 = 1.0f;
        v1492 = v1082.z * input.color1.w;
    }
    uint v1494 = (0.5f < v1205) ? v1072 : 0u;
    float v1497 = input.uv4.z - v1354.x;
    float2 v1503 = weather.Load<float2>(836u + v1263);
    uint2 v1507 = weather.Load2(852u + v1263);
    float3 v1511 = weather.Load<float3>(824u + v1263);
    uint v1516 = instance.Load(12u + v1220);
    float v1518 = v1492 - v1511.y;
    uint v1520 = frame.Load(1520u + v1206);
    float v1522 = v1492 - v1511.z;
    float v1524 = 1.0f / v1503.y;
    float v1528 = 1.0f / v1503.x;
    float v1532 = f16tof32(v1507.y);
    float v1533 = saturate(mul0(v1522, v1524)) - v1532;
    float v1535 = f16tof32(v1507.x);
    float v1543 = 1.0f / (f16tof32(v1507.y >> 16u) - v1532);
    float v1553 = 1.0f / (1.0f - v1354.x);
    float v1559 = weather.Load<float>(352u + v1263);
    float2 v1566 = camera.Load<float2>(68u + ((shifts >> 4u) & 12u));
    float v1583 = saturate(v1511.x * saturate(mul0(v1533, unsignedInf(v1543))));
    float v1584 = saturate(max(f16tof32(v1507.x), mad(f16tof32(v1507.x >> 16u) - v1535, saturate(mul0(v1518, v1528)), v1535)));
    float v1587 = max(saturate((v1348.z + saturate(mad(input.uv4.z, 64.0f, -63.0f))) * v1348.w), v1438 * saturate(mul0(v1497, unsignedInf(v1553))));
    float v1588 = v1581 * v1584;
    float v1596 = min(v1491, max(puddle, v1587 * mad(mad(v1584, -v1581, v1583), v1583, v1588)));
    float v1598 = saturate(max(wet, v1588) * v1491);
    float v1602 = 0.003921569f * float(v1516 & 255u);
    bool v1604 = ((v1516 >> 11u) & 0x1u) == 1u;
    float v1610 = max(saturate(max(v1598, v1596)), v1604 ? 0.0f : (v1602 * v1581));
    float v1613 = float(((v1520 + 19u) & 63u));
    float v1620 = frac(mad(0.06711056f, mad(5.588238f, v1613, input.pos.x), 0.00583715f * mad(5.588238f, v1613, input.pos.y)));
    float v1626 = 1.0f / input.uv19.w;
    float v1638 = frac(52.982918f * (belowOne(v1620)));
    float v1640 = belowOne(v1638);
    uint v1641 = QuadReadAcrossX(v1204);
    uint v1642 = QuadReadAcrossX(v1494);
    float v1643 = asfloat(v1204);
    float v1645 = asfloat(v1641) + v1643;
    uint v1647 = QuadReadAcrossY(asuint(v1645));
    uint v1648 = v1642 + v1494;
    uint v1649 = QuadReadAcrossY(v1648);
    float4 v1653 = material[15u + zero];
    float v1701;
    [branch] if (v1653.z <= 0.0f) {
        v1701 = v1200;
    } else {
        uint v1657 = QuadReadLaneAt(v1068, 0u);
        uint v1658 = QuadReadLaneAt(v1068, 1u);
        uint v1659 = QuadReadLaneAt(v1068, 2u);
        uint v1660 = QuadReadLaneAt(v1069, 0u);
        uint v1661 = QuadReadLaneAt(v1069, 1u);
        uint v1662 = QuadReadLaneAt(v1069, 2u);
        uint v1663 = QuadReadLaneAt(v1070, 0u);
        uint v1664 = QuadReadLaneAt(v1070, 1u);
        uint v1665 = QuadReadLaneAt(v1070, 2u);
        float v1667 = asfloat(v1657);
        float v1668 = asfloat(v1659) - v1667;
        float v1670 = frame.Load<float>(1568u + v1206);
        float v1673 = asfloat(v1660);
        float v1674 = asfloat(v1662) - v1673;
        float v1676 = asfloat(v1663);
        float v1677 = asfloat(v1665) - v1676;
        float v1679 = asfloat(v1658) - v1667;
        float v1682 = asfloat(v1661) - v1673;
        float v1687 = asfloat(v1664) - v1676;
        float v1696 = sqrt(min(0.18f, ((v1653.z * 0.15915494f) * (mad(v1677, v1677, mad(v1674, v1674, v1668 * v1668)) + mad(v1687, v1687, mad(v1682, v1682, v1679 * v1679)))) * (v1670 + 1.0f)));
        v1701 = saturate(v1696 + v1200);
    }
    float v1704 = asfloat(v1069);
    float v1706 = asfloat(v1068);
    float v1712 = 1.0f / ((abs(v1706) + abs(v1704)) + abs(v1378));
    uint v1723 = asuint(saturate(mul0(v1378, -v1712)));
    uint v1724 = v1723 ^ 0x80000000u;
    bool v1735 = 0.0f < (v1645 + asfloat(v1647));
    uint v1756, v1757;
    [branch] if (v1648 != (0u - v1649)) {
        uint v1753 = asuint((v1735 ? (0.003921569f * float((((uint((15.0f * saturate(mad(0.13333334f, v1640, (-0.06666667f) + v1643)))) << 4u) | v1494) & 255u))) : (0.003921569f * float(v1494))));
        v1756 = v1735 ? 27u : 26u;
        v1757 = v1753;
    } else {
        v1756 = v1735 ? 5u : 0u;
        v1757 = v1735 ? v1204 : 0u;
    }
    uint v1760 = uint(mad(2047.5f, mad(v1704, v1712, asfloat(((0.0f <= (mul0(v1704, v1712))) ? v1723 : v1724))), 2047.5f));
    float2 v1771 = frame.Load<float2>(1728u + v1206);
    float v1776 = max(max(v1203, v1202), v1201) - v1771.x;
    float v1778 = 1.0f / (v1771.y - v1771.x);
    float v1788 = -saturate(mul0(v1776, unsignedInf(v1778)));
    float v1791 = saturate(mad(0.04f, asfloat(v1073), 0.04f));
    float v1792 = mad(v1788, v1791, 1.0f);
    float v1797 = 1.0f / (v1210.y * (2.879521f * max(0.17364f, mad(-input.uv4.z, input.uv3.z * v1310, mad(input.uv4.x, -(input.uv3.x * v1310), -(input.uv4.y * (input.uv3.y * v1310)))))));
    float v1799 = mul0(v1324, v1797);
    float v1801 = saturate(1.0f - v1199);
    output.rt0.x = v1801 * v1203;
    output.rt0.y = v1801 * v1202;
    output.rt0.z = v1801 * v1201;
    output.rt0.w = 0.003921569f * float(v1756);
    output.rt1.x = 1.0f - v1701;
    output.rt1.y = 0.003921569f * float(v1760 & 255u);
    uint v1813 = (uint(mad(2047.5f, mad(v1706, v1712, asfloat(((0.0f <= (mul0(v1706, v1712))) ? v1723 : v1724))), 2047.5f)) << 12u) | v1760;
    output.rt1.z = 0.003921569f * float(((v1813 >> 8u) & 0xffu));
    output.rt1.w = 0.003921569f * float(((v1813 >> 16u) & 0xffu));
    float v1830 = mad(v1640, 0.007843138f, -0.003921569f);
    output.rt2.x = sqrt(1.0f - sqrt(mad(v1199, -mad(v1788, v1791, v1203), v1792)));
    output.rt2.y = sqrt(1.0f - sqrt(mad(v1199, -mad(v1788, v1791, v1202), v1792)));
    output.rt2.z = sqrt(1.0f - sqrt(mad(-mad(v1788, v1791, v1201), v1199, v1792)));
    output.rt2.w = asfloat(((0u != v1756) ? v1757 : 0x3f000000u));
    output.rt3.x = saturate(saturate(mad(asfloat(((0x80000000u & asuint(v1799)) | (0x7fffffffu & asuint(sqrt(abs(v1799)))))), 0.5f, 0.5f)) + v1830);
    output.rt3.y = saturate(v1830 + min(max(mad(-saturate(mad(-1e+01f, v1610, 1.0f)), max(v1559, v1604 ? v1602 : 0.0f), v1610), -1.0f), 1.0f));
    output.rt3.z = 0.003921569f * float(v19 & 255u);
    output.rt3.w = 0.003921569f * float(((v19 >> 8u) & 0xffu));
    output.rt4.x = mad(v1566.x, 0.5f, (mul0(input.uv19.x, v1626)) - input.pos.x);
    output.rt4.y = mad(v1566.y, 0.5f, (mul0(input.uv19.y, v1626)) - input.pos.y);
    return output;
}
