// f95c2dcd205a0f5f | Two layers of a blended surface, the second by a painted mask
// v numbers trace rounding and branch joins to the unmasked form-0 program.
// Two pieces of work are left out where the title multiplies them by nought: the
// second layer where nothing of it is painted, and what the weather lays on the
// surface where its record holds that at zero.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo f95c2dcd205a0f5f.pixel.dxil shaders/native/f95c2dcd205a0f5f.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo f95c2dcd205a0f5f.quad-mask-pixel.dxil shaders/native/f95c2dcd205a0f5f.pixel.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#ifndef QUAD_MASK
// BINDS: fbe6f47bcb52d0af
#else
// BINDS: 218866be2844fb73
#endif
#pragma dxc diagnostic ignored "-Winline-asm"

cbuffer Roots : register(b0, space0) { uint4 root[5]; }
ByteAddressBuffer instance : register(t130, space1);
ByteAddressBuffer opacity : register(t131, space1);
ByteAddressBuffer ids : register(t0, space2);
ByteAddressBuffer props : register(t2, space2);
cbuffer Material : register(b128, space1) { float4 material[4096]; }
ByteAddressBuffer masks : register(t1, space2);
SamplerState surface : register(s3, space2);
SamplerState colors : register(s11, space2);
Texture2DArray<float4> noise : register(t3, space2);
SamplerState nearest : register(s2, space2);
ByteAddressBuffer frame : register(t129, space1);
cbuffer View : register(b129, space1) { float4 view[4096]; }
ByteAddressBuffer weather : register(t128, space1);
Texture2D<float4> cover : register(t6, space2);
SamplerState smooth : register(s0, space2);
Texture2D<float4> blotches : register(t4, space2);
Texture2D<float4> ground : register(t5, space2);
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
    nointerpolation uint front : SV_IsFrontFace;
};
struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float4 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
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
    uint v23 = instance.Load(20u + ((shifts >> 2u) & 12u));
    float v29 = opacity.Load<float>((shifts >> 4u) & 12u);
    uint v38 = (shifts >> 28u) & 12u;
    uint v39 = 0x7fffffc0u - v38;
    uint v42 = ids.Load(min(v10.z + 28u, v39) + v38);
    uint v46 = ids.Load(min(v10.z + 44u, v39) + v38);
    uint v50 = ids.Load(min(v10.z + 4u, v39) + v38);
    uint v54 = ids.Load(min(v10.z + 8u, v39) + v38);
    uint v58 = ids.Load(min(v10.z + 24u, v39) + v38);
    uint v63 = (shifts >> 24u) & 12u;
    uint v67 = props.Load(min((v23 * 48u) | 12u, 0x7fffffc0u - v63) + v63);
    uint4 v72 = asuint(material[4u + zero]);
    float4 v75 = material[5u + zero];
    uint4 v79 = asuint(material[8u + zero]);
    uint4 v82 = asuint(material[9u + zero]);
    uint v88 = v67 >> 16u;
    bool v97 = v72.z == 0x3f800000u;
    float v105 = v75.x * (v97 ? input.uv0.x : input.uv0.z);
    float v108 = v97 ? input.uv6.z : input.uv8.z;
    float v111 = v97 ? input.uv6.y : input.uv8.y;
    float v114 = v97 ? input.uv6.x : input.uv8.x;
    float v117 = v97 ? input.uv5.z : input.uv7.z;
    float v125 = v97 ? input.uv5.x : input.uv7.x;
    uint v146;
    [branch] if (v82.y != 0x3f800000u) {
        v146 = v79.z;
    } else {
        uint v136 = masks.Load((v88 << 5u) + ((shifts >> 26u) & 12u));
        float v140 = 0.003921569f * float(v136 >> 24u);
        v146 = (1.0f > v140) ? asuint(v140) : v79.z;
    }
    uint4 v148 = asuint(material[7u + zero]);
    bool v156 = v148.y == 0x3f800000u;
    float4 v159 = material[7u + zero];
    float4 v162 = material[18u + zero];
    Texture2D<float4> tex167 = ResourceDescriptorHeap[textureSlot(v46)];
    float4 v170 = tex167.Sample(surface, float2(v156 ? input.uv0.x : input.uv0.z, v156 ? input.uv0.y : input.uv0.w));
    bool v177 = abs(v159.z) > 0.0f;
    float v182 = asfloat(v82.x);
    float v183 = v182 * v182;
    float v187 = mad(asfloat(v146), v170.z, mad(asfloat(v79.w), v170.w, mad(asfloat(v79.x), v170.x, asfloat(v79.y) * v170.y)));
    uint v223;
    float v224;
    [branch] if (v162.y == 0.0f) {
        float v212 = 1.0f / max(0.001f, v183);
        float v216 = saturate(mad(v177 ? (1.0f - v187) : v187, input.color1.x, input.color1.x));
        float v220 = 1.0f / max(0.01f, mad(1.0f - v212, v216, v212));
        v223 = v88 << 5u;
        v224 = v216 * v220;
    } else {
        uint v190 = v88 << 5u;
        float v192 = v183 * (v177 ? (1.0f - v187) : v187);
        uint v196 = masks.Load(v190 + ((shifts >> 26u) & 12u));
        v223 = v190;
        v224 = (asfloat(v82.w) + exp2(mul0(v192, log2(0.003921569f * float(v196 >> 24u)))));
    }
    float v227 = ((-v75.y) * (1.0f - (v97 ? input.uv0.y : input.uv0.w))) + 1.0f;
    uint v233 = masks.Load(v223 + ((shifts >> 26u) & 12u));
    bool v237 = abs(v162.x) > 0.0f;
    float v239 = float(v233 >> 24u);
    float v250 = saturate(mad(saturate(v224), (1.0f > mad(0.003921569f, v239, asfloat(v82.y))) ? (0.003921569f * v239) : min(asfloat(v82.z), 0.011764707f * v239), asfloat(v82.w)));
    float v261;
    [branch] if (v237) {
        v261 = v250;
    } else {
        Texture2D<float4> tex255 = ResourceDescriptorHeap[textureSlot(v54)];
        float4 v256 = tex255.Sample(colors, float2(v105, v227));
        v261 = v256.w * v250;
    }
    uint4 v263 = asuint(material[1u + zero]);
    uint4 v265 = asuint(material[3u + zero]);
    bool v267 = v263.y == 0x3f800000u;
    float4 v269 = material[14u + zero];
    float v274 = v267 ? input.uv0.x : input.uv0.z;
    float v275 = v267 ? input.uv0.y : input.uv0.w;
    Texture2D<float4> tex284 = ResourceDescriptorHeap[textureSlot(v42)];
    float4 v285 = tex284.Sample(colors, float2(v274, v275));
    float v290 = (0.0f < v261) ? v261 : max(0.0f, v261);
    float v678, v679, v680, v681, v682, v686, v687, v688, v690;
    uint v683, v684, v685, v689;
    [branch] if (0.0f != v285.w) {
        uint v310 = ids.Load(min(v10.z + 36u, v39) + v38);
        uint v312 = ids.Load(min(v10.z + 20u, v39) + v38);
        uint v314 = ids.Load(min(v10.z + 16u, v39) + v38);
        uint4 v321 = asuint(material[23u + zero]);
        float v327 = (0.1f > (asfloat(v265.y) + (-1.0f))) ? 0.0f : 1.0f;
        Texture2D<float4> tex340 = ResourceDescriptorHeap[textureSlot(v312)];
        float4 v341 = tex340.Sample(surface, float2(v274, v275));
        Texture2D<float4> tex350 = ResourceDescriptorHeap[textureSlot(v314)];
        float4 v351 = tex350.Sample(colors, float2(v274, v275));
        Texture2D<float4> tex357 = ResourceDescriptorHeap[textureSlot(v310)];
        float4 v358 = tex357.Sample(surface, float2(v274, v275));
        float v365 = asfloat(v263.x) * mad(-v269.w, 1.0f - v341.w, 1.0f);
        float2 r388 = turned(float2(v274, v275), v321.w);
        float v388 = r388.x, v387 = r388.y;
        float4 v390 = material[22u + zero];
        float v534, v535, v536;
        [branch] if ((24.0f == v390.w) && (24.0f == v390.z)) {
            v534 = 0.0f;
            v535 = 0.0f;
            v536 = 0.5f;
        } else {
            float v399 = asfloat(v321.x);
            float v405 = mad((v399 < 0.0f) ? 0.0f : 1.0f, v399 - v341.x, v341.x);
            float v436 = detailLayer(v321.y, 16.0f * v341.y, 26u + zero);
            float v434 = (v390.z * input.uv9) * v388;
            float v435 = (v390.w * input.uv9) * v387;
            Texture2DArray<float4> tex515 = ResourceDescriptorHeap[textureSlot(v50)];
            float3 d521 = layerDetail(tex515, colors, noise, nearest, float2(v434, v435), v436, asfloat(v321.z), false);
            float v521 = d521.x, v522 = d521.y, v523 = d521.z;
            float v527 = v390.y * v405;
            v534 = v527 * mad(v522, 2.0f, -1.0f);
            v535 = v527 * mad(v521, 2.0f, -1.0f);
            v536 = mad(-0.5f + v523, v405, 0.5f);
        }
        uint4 v541 = asuint(material[0u + zero]);
        float2 v549 = frame.Load<float2>(1600u + (shifts & 12u));
        float4 v553 = material[24u + zero];
        float4 v557 = material[2u + zero];
        float4 v562 = material[25u + zero];
        float v568 = 2.0f + mad(mad(v351.x, 2.0f, -1.0f), -v535, -(mad(v351.y, 2.0f, -1.0f) * v534));
        float v570 = mad(-0.5f + v351.y, v568, v534);
        float v571 = mad(-0.5f + v351.x, v568, v535);
        float v572 = asfloat(v541.w);
        bool v575 = (v572 < 1.0f) || (v572 > 1.0f);
        float v576 = mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y));
        float v581 = rsqrt(max(v576, 1.1754944e-38f));
        float v587 = v575 ? (v572 * v570) : v570;
        float v594 = sqrt(max(0.0001f, mad(-v571, v571, mad(-v570, v570, 1.0f))));
        float v596 = v575 ? (v572 * v571) : v571;
        float v606 = mad(v594, input.uv4.y, mad(v596, v267 ? input.uv5.y : input.uv7.y, v587 * (v267 ? input.uv6.y : input.uv8.y)));
        float v607 = mad(v594, input.uv4.x, mad(v596, v267 ? input.uv5.x : input.uv7.x, v587 * (v267 ? input.uv6.x : input.uv8.x)));
        float v608 = mad(v594, input.uv4.z, mad(v596, v267 ? input.uv5.z : input.uv7.z, v587 * (v267 ? input.uv6.z : input.uv8.z)));
        float v613 = rsqrt(max(mad(v608, v608, mad(v607, v607, v606 * v606)), 1.1754944e-38f));
        float v614 = v606 * v613;
        float v617 = v607 * v613;
        float v619 = v608 * v613;
        float v633 = mad(-v619, input.uv3.z * v581, mad(v617, -(input.uv3.x * v581), -(v614 * (input.uv3.y * v581))));
        float v636 = saturate(1.0f - v633);
        float v638 = v636 * v636;
        float v641 = v341.z + v341.z;
        float v642 = 1.0f / mad(mad((-0.9999f) + v549.y, saturate(v633), 0.9999f), v549.x, -v549.x);
        float v650 = saturate(mad(0.5f * saturate(mad(v536, 2.0f, -1.0f)), v553.z, mad(v553.y, saturate(mad(v536, -2.0f, 1.0f)), v358.y)));
        float v661 = sqrt(v576) - v549.x;
        float v662 = v638 * v638;
        float v664 = mad(v562.w, mad(mad(mad(1.0f - v341.z, -2.0f, -0.0f), 1.0f - v536, mad(-v641, v536, 1.0f)), (0.5f > v341.z) ? 0.0f : 1.0f, mad(v641, v536, -v341.z)), -0.49411765f + v341.z);
        v678 = mad(mad(mad(input.color2.x - input.color0.x, v327, input.color0.x), v285.x, -v285.x), v365, v285.x);
        v679 = mad(mad(mad(input.color2.z - input.color0.z, v327, input.color0.z), v285.z, -v285.z), v365, v285.z);
        v680 = mad(mad(mad(input.color2.y - input.color0.y, v327, input.color0.y), v285.y, -v285.y), v365, v285.y);
        v681 = v358.x;
        v682 = asfloat(v265.z) * saturate(mul0(v661, unsignedInf(v642)));
        v683 = asuint(v614);
        v684 = asuint(v619);
        v685 = asuint(v617);
        v686 = mad(v662 * v662, v638 * mad(v650, v557.w + 1.0f, -v650), v650);
        v687 = v285.w;
        v688 = mad(v557.y, v664, 0.49411765f + v557.z);
        v689 = v541.z;
        v690 = v536;
    } else {
        v678 = 0.0f;
        v679 = 0.0f;
        v680 = 0.0f;
        v681 = 0.0f;
        v682 = 0.0f;
        v683 = 0u;
        v684 = 0u;
        v685 = 0u;
        v686 = 0.0f;
        v687 = 0.0f;
        v688 = 0.0f;
        v689 = 0u;
        v690 = 0.0f;
    }
    Texture2D<float4> tex696 = ResourceDescriptorHeap[textureSlot(v54)];
    float4 v697 = tex696.Sample(colors, float2(v105, v227));
    float v703 = (v237 ? (abs(v162.y) > 0.0f) : true) ? v697.w : v285.w;
    float v1502, v1503, v1504, v1505, v1506, v1510, v1511, v1512;
    uint v1507, v1508, v1509, v1513;
    // Where the first layer stands and the second has no weight, only its light on
    // the first one and one more normalization are left of it. Its samples take
    // their slopes from the quad, so a quad leaves them out only where none of its
    // four lanes needs them.
    bool second = 0.0f != v703;
    uint adds = second && ((v261 != 0.0f) || (0.025f > v687));
    adds |= QuadReadAcrossX(adds);
    adds |= QuadReadAcrossY(adds);
    [branch] if (second && (adds == 0u)) {
        float n0 = asfloat(v683), n1 = asfloat(v684), n2 = asfloat(v685);
        float len = rsqrt(max(mad(n1, n1, mad(n2, n2, n0 * n0)), 1.1754944e-38f));
        float light = mad(mad(saturate(v690), 2.0f, -1.0f), material[24u + zero].x, 1.0f);
        v1502 = light * v678;
        v1503 = light * v679;
        v1504 = light * v680;
        v1505 = v681;
        v1506 = v682;
        v1507 = asuint(len * n0);
        v1508 = asuint(len * n1);
        v1509 = asuint(len * n2);
        v1510 = v686;
        v1511 = v687;
        v1512 = v688;
        v1513 = v689;
    } else if (second) {
        uint v709 = ids.Load(min(v10.z + 40u, v39) + v38);
        uint v711 = ids.Load(min(v10.z + 12u, v39) + v38);
        uint v713 = ids.Load(min(v10.z, v39) + v38);
        float4 v716 = material[6u + zero];
        float4 v719 = material[27u + zero];
        float4 v726 = material[4u + zero];
        uint4 v730 = asuint(material[28u + zero]);
        float v738 = (0.1f > (v716.w + (-1.0f))) ? 0.0f : 1.0f;
        Texture2D<float4> tex747 = ResourceDescriptorHeap[textureSlot(v709)];
        float4 v748 = tex747.Sample(colors, float2(v105, v227));
        Texture2D<float4> tex756 = ResourceDescriptorHeap[textureSlot(v711)];
        float4 v757 = tex756.Sample(surface, float2(v105, v227));
        Texture2D<float4> tex767 = ResourceDescriptorHeap[textureSlot(v713)];
        float4 v768 = tex767.Sample(surface, float2(v105, v227));
        float v773 = 16.0f * v757.y;
        float v776 = v726.y * mad(-v269.w, 1.0f - v757.w, 1.0f);
        float v777 = v776 * mad(v697.y, mad(v738, input.color2.y - input.color0.y, input.color0.y), -v697.y);
        float v778 = v776 * mad(v697.x, mad(v738, input.color2.x - input.color0.x, input.color0.x), -v697.x);
        float v779 = v776 * mad(v697.z, mad(v738, input.color2.z - input.color0.z, input.color0.z), -v697.z);
        bool v780 = 0.025f > v687;
        // The title asks twice whether the first layer is there. In one branch for both
        // the card is five percent slower. What only the other half reads is zero here.
        float v1097, v1098, v1099, v1100, v1101, v1105, v1106, v1107, v1108, v1110, v1111, v1112, v1113, v1114, v1115, v1117, v1118;
        uint v1102, v1103, v1104, v1109, v1116, v1119;
        [branch] if (v780) {
            float2 r802 = turned(float2(v105, v227), v730.w);
            float v802 = r802.x, v801 = r802.y;
            float v952, v953, v954;
            [branch] if ((24.0f == v719.w) && (24.0f == v719.z)) {
                v952 = 0.5f;
                v953 = 0.0f;
                v954 = 0.0f;
            } else {
                float v807 = asfloat(v730.x);
                float v813 = mad((v807 < 0.0f) ? 0.0f : 1.0f, v807 - v757.x, v757.x);
                float v842 = detailLayer(v730.y, v773, 31u + zero);
                float v840 = (v719.z * input.uv9) * v802;
                float v841 = (v719.w * input.uv9) * v801;
                Texture2DArray<float4> tex921 = ResourceDescriptorHeap[textureSlot(v50)];
                float3 d927 = layerDetail(tex921, colors, noise, nearest, float2(v840, v841), v842, asfloat(v730.z), false);
                float v927 = d927.x, v928 = d927.y, v929 = d927.z;
                v952 = mad(-0.5f + v929, v813, 0.5f);
                v953 = (((((v813 * (v719.y * mad(v928, 2.0f, -1.0f))) * 0.5f) + 0.5f) * (-2.0f)) + 1.0f);
                v954 = (((((v813 * (v719.y * mad(v927, 2.0f, -1.0f))) * 0.5f) + 0.5f) * (-2.0f)) + 1.0f);
            }
            float4 v966 = material[5u + zero];
            float4 v971 = material[7u + zero];
            float2 v977 = frame.Load<float2>(1600u + (shifts & 12u));
            float4 v982 = material[29u + zero];
            float v987 = mad(mad(v748.x, 2.0f, -1.0f), v954, mad(mad(v748.y, 2.0f, -1.0f), v953, 2.0f));
            float v990 = mad(-0.5f + v748.y, v987, -v953);
            float v992 = mad(-0.5f + v748.x, v987, -v954);
            bool v998 = (v726.x < 1.0f) || (v726.x > 1.0f);
            float v1003 = v998 ? (v726.x * v990) : v990;
            float v1006 = sqrt(max(0.0001f, mad(-v992, v992, mad(-v990, v990, 1.0f))));
            float v1009 = v998 ? (v726.x * v992) : v992;
            float v1017 = mad(v1006, input.uv4.y, mad(v1009, v97 ? input.uv5.y : input.uv7.y, v1003 * v111));
            float v1018 = mad(v1006, input.uv4.x, mad(v1009, v125, v1003 * v114));
            float v1019 = mad(v1006, input.uv4.z, mad(v1009, v117, v1003 * v108));
            float v1020 = mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y));
            float v1023 = rsqrt(max(v1020, 1.1754944e-38f));
            float v1030 = rsqrt(max(mad(v1019, v1019, mad(v1018, v1018, v1017 * v1017)), 1.1754944e-38f));
            float v1032 = sqrt(v1020) - v977.x;
            float v1033 = v1017 * v1030;
            float v1035 = v1018 * v1030;
            float v1037 = v1019 * v1030;
            float v1040 = v757.z + v757.z;
            float4 v1048 = material[30u + zero];
            float v1053 = mad(-v1037, input.uv3.z * v1023, mad(v1035, -(input.uv3.x * v1023), -(v1033 * (input.uv3.y * v1023))));
            float v1056 = mad(-((1.0f - v757.z) * 2.0f), 1.0f - v952, mad(-v1040, v952, 1.0f));
            float v1059 = saturate(1.0f - v1053);
            float v1068 = v1059 * v1059;
            float v1071 = 1.0f / mad(mad((-0.9999f) + v977.y, saturate(v1053), 0.9999f), v977.x, -v977.x);
            uint v1072 = asuint(v1071);
            float v1075 = saturate(mad(0.5f * saturate(mad(v952, 2.0f, -1.0f)), v982.z, mad(v982.y, saturate(mad(v952, -2.0f, 1.0f)), v768.y)));
            float v1082 = v1068 * v1068;
            float v1083 = mad(v1048.w, mad(v1056, (0.5f > v757.z) ? 0.0f : 1.0f, mad(v1040, v952, -v757.z)), -0.49411765f + v757.z);
            uint v1084 = isinf(v1071) ? (0x7fffffffu & v1072) : v1072;
            float v1085 = v1068 * mad(v1075, v716.y + 1.0f, -v1075);
            float v1092 = saturate(mul0(v1032, asfloat(v1084)));
            v1097 = v778 + v697.x;
            v1098 = v779 + v697.z;
            v1099 = v777 + v697.y;
            v1100 = 0.0f;
            v1101 = v971.x * v1092;
            v1102 = asuint(v1033);
            v1103 = asuint(v1037);
            v1104 = asuint(v1035);
            v1105 = mad(v1082 * v1082, v1085, v1075);
            v1106 = v703 * v261;
            v1107 = 0.0f;
            v1108 = 0.0f;
            v1109 = 0u;
            v1110 = 0.0f;
            v1111 = 0.0f;
            v1112 = 0.0f;
            v1113 = mad(v966.w, v1083, 0.49411765f + v716.x);
            v1114 = 0.0f;
            v1115 = 0.0f;
            v1116 = v265.w;
            v1117 = 0.0f;
            v1118 = 0.0f;
            v1119 = 0u;
        } else {
            v1097 = v678;
            v1098 = v679;
            v1099 = v680;
            v1100 = v681;
            v1101 = v682;
            v1102 = v683;
            v1103 = v684;
            v1104 = v685;
            v1105 = v686;
            v1106 = v687;
            v1107 = v108;
            v1108 = v117;
            v1109 = v97 ? asuint(input.uv5.y) : asuint(input.uv7.y);
            v1110 = v114;
            v1111 = v125;
            v1112 = v111;
            v1113 = v688;
            v1114 = v290;
            v1115 = input.uv9;
            v1116 = v689;
            v1117 = v757.x;
            v1118 = v777;
            v1119 = v730.y;
        }
        float v1489, v1490, v1491, v1492, v1496, v1497, v1498, v1500;
        uint v1493, v1494, v1495, v1499;
        [branch] if (v780) {
            v1489 = v1097;
            v1490 = v1098;
            v1491 = v1099;
            v1492 = v1101;
            v1493 = v1102;
            v1494 = v1103;
            v1495 = v1104;
            v1496 = v1105;
            v1497 = v1106;
            v1498 = v1113;
            v1499 = v1116;
            v1500 = v768.x;
        } else {
            float2 r1140 = turned(float2(v105, v227), v730.w);
            float v1140 = r1140.x, v1139 = r1140.y;
            float v1286, v1287, v1288;
            [branch] if ((24.0f == v719.w) && (24.0f == v719.z)) {
                v1286 = 0.5f;
                v1287 = 0.0f;
                v1288 = 0.0f;
            } else {
                float v1145 = asfloat(v730.x);
                float v1153 = mad((v1145 < 0.0f) ? 0.0f : 1.0f, v1145 - v1117, v1117);
                float v1180 = detailLayer(v730.y, v773, 31u + zero);
                float v1178 = (v719.z * v1115) * v1140;
                float v1179 = (v719.w * v1115) * v1139;
                Texture2DArray<float4> tex1259 = ResourceDescriptorHeap[textureSlot(v50)];
                float3 d1265 = layerDetail(tex1259, colors, noise, nearest, float2(v1178, v1179), v1180, asfloat(v730.z), false);
                float v1265 = d1265.x, v1266 = d1265.y, v1267 = d1265.z;
                v1286 = mad(-0.5f + v1267, v1153, 0.5f);
                v1287 = (((((v1153 * (v719.y * mad(v1266, 2.0f, -1.0f))) * 0.5f) + 0.5f) * (-2.0f)) + 1.0f);
                v1288 = (((((v1153 * (v719.y * mad(v1265, 2.0f, -1.0f))) * 0.5f) + 0.5f) * (-2.0f)) + 1.0f);
            }
            float4 v1292 = material[5u + zero];
            float4 v1297 = material[7u + zero];
            float4 v1302 = material[24u + zero];
            float4 v1306 = material[29u + zero];
            float4 v1311 = material[30u + zero];
            float v1315 = mad(mad(v748.x, 2.0f, -1.0f), v1288, mad(mad(v748.y, 2.0f, -1.0f), v1287, 2.0f));
            float v1318 = mad(saturate(v690), 2.0f, -1.0f);
            float v1321 = mad(-0.5f + v748.y, v1315, -v1287);
            float v1323 = mad(-0.5f + v748.x, v1315, -v1288);
            bool v1330 = (v726.x < 1.0f) || (v726.x > 1.0f);
            float v1332 = asfloat(v1116);
            float2 v1339 = frame.Load<float2>(1600u + (shifts & 12u));
            float v1345 = v1330 ? (v726.x * v1321) : v1321;
            float v1349 = sqrt(max(0.0001f, mad(-v1323, v1323, mad(-v1321, v1321, 1.0f))));
            float v1351 = v1330 ? (v726.x * v1323) : v1323;
            float v1359 = mad(v1349, input.uv4.y, mad(v1351, asfloat(v1109), v1345 * v1112));
            float v1361 = mad(v1349, input.uv4.z, mad(v1351, v1108, v1345 * v1107));
            float v1362 = mad(v1349, input.uv4.x, mad(v1351, v1111, mul0(v1345, v1110)));
            float v1364 = mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y));
            float v1367 = rsqrt(max(v1364, 1.1754944e-38f));
            float v1370 = rsqrt(mad(v1361, v1361, mad(v1362, v1362, v1359 * v1359)));
            float v1374 = sqrt(v1364) - v1339.x;
            float v1381 = asfloat(v1104);
            float v1388 = asfloat(v1103);
            float v1391 = mad(mad(v1362, v1370, -v1381), v1114, v1381);
            float v1395 = v757.z + v757.z;
            float v1398 = mad(mad(v1361, v1370, -v1388), v1114, v1388);
            float v1400 = mad(-(mul0(v1361, v1370)), input.uv3.z * v1367, mad(mul0(v1362, v1370), -(input.uv3.x * v1367), -((mul0(v1359, v1370)) * (input.uv3.y * v1367))));
            float v1404 = saturate(1.0f - v1400);
            float v1406 = asfloat(v1102);
            float v1411 = v1404 * v1404;
            float v1414 = mad(mad(v1359, v1370, -v1406), v1114, v1406);
            float v1419 = 1.0f / mad(mad((-0.9999f) + v1339.y, saturate(v1400), 0.9999f), v1339.x, -v1339.x);
            float v1428 = saturate(mad(0.5f * saturate(mad(v1286, 2.0f, -1.0f)), v1306.z, mad(v1306.y, saturate(mad(v1286, -2.0f, 1.0f)), v768.y)));
            float v1445 = v1411 * v1411;
            float v1448 = rsqrt(max(mad(v1398, v1398, mad(v1391, v1391, v1414 * v1414)), 1.1754944e-38f));
            float v1452 = mad(v1311.w, mad(mad(mad(1.0f - v757.z, -2.0f, -0.0f), 1.0f - v1286, mad(-v1395, v1286, 1.0f)), (0.5f > v757.z) ? 0.0f : 1.0f, mad(v1395, v1286, -v757.z)), -0.49411765f + v757.z);
            float v1468 = mad(mad(mad(saturate(v1286), 2.0f, -1.0f), v1306.x, -(v1302.x * v1318)), v261, mad(v1318, v1302.x, 1.0f));
            v1489 = v1468 * mad((v697.x - v1097) + v778, v261, v1097);
            v1490 = v1468 * mad((v697.z - v1098) + v779, v261, v1098);
            v1491 = v1468 * mad((v697.y - v1099) + v1118, v261, v1099);
            v1492 = mad(mad(saturate(mul0(v1374, unsignedInf(v1419))), v1297.x, -v1101), v261, v1101);
            v1493 = asuint(v1448 * v1414);
            v1494 = asuint(v1448 * v1398);
            v1495 = asuint(v1448 * v1391);
            v1496 = mad(mad(v1445 * v1445, v1411 * mad(v1428, v716.y + 1.0f, -v1428), v1428 - v1105), v261, v1105);
            v1497 = mad(v703 - v1106, v261, v1106);
            v1498 = mad(mad(v1292.w, v1452, (0.49411765f + v716.x) - v1113), v261, v1113);
            v1499 = asuint(mad(asfloat(v265.w) - v1332, v261, v1332));
            v1500 = mad(v768.x - v1100, v261, v1100);
        }
        v1502 = v1489;
        v1503 = v1490;
        v1504 = v1491;
        v1505 = v1500;
        v1506 = v1492;
        v1507 = v1493;
        v1508 = v1494;
        v1509 = v1495;
        v1510 = v1496;
        v1511 = v1497;
        v1512 = v1498;
        v1513 = v1499;
    } else {
        v1502 = v678;
        v1503 = v679;
        v1504 = v680;
        v1505 = v681;
        v1506 = v682;
        v1507 = v683;
        v1508 = v684;
        v1509 = v685;
        v1510 = v686;
        v1511 = v687;
        v1512 = v688;
        v1513 = v689;
    }
    float4 v1515 = material[12u + zero];
    float4 v1519 = material[13u + zero];
    Texture2D<float4> tex1530 = ResourceDescriptorHeap[textureSlot(v58)];
    float4 v1531 = tex1530.Sample(colors, float2(mad(v1515.y, input.uv0.z, v1519.x), v1519.y + mad(-v1515.z, 1.0f - input.uv0.w, 1.0f)));
    float v1538 = 0.003921569f * float(((v233 >> 16u) & 0xffu));
    float v1541 = v1531.w * input.color1.y;
    uint v1549;
    [branch] if (1.0f > v1538) {
        v1549 = asuint(v1538);
    } else {
        uint4 v1544 = asuint(material[10u + zero]);
        v1549 = v1544.x;
    }
    float4 v1551 = material[10u + zero];
    float v1565;
    [branch] if (v1551.y == 0.0f) {
        v1565 = asfloat(v1549) * v1541;
    } else {
        v1565 = saturate(v1551.z * ((-1.0f + v1541) + asfloat(v1549)));
    }
    float v1632, v1633, v1634, v1635, v1636, v1637;
    [branch] if ((0.0f < v1565) || (0.0f > v1565)) {
        float4 v1573 = material[11u + zero];
        float v1576 = v1573.x * v1565;
        float v1613, v1614, v1615;
        [branch] if (v1551.w == 0.0f) {
            v1613 = v1531.x;
            v1614 = v1531.y;
            v1615 = v1531.z;
        } else {
            float v1584 = mad(0.0721f, v1503, mad(0.2125f, v1502, 0.7154f * v1504));
            float v1588 = mad(v1584 - v1502, v1576, v1502);
            float v1589 = mad(v1584 - v1504, v1576, v1504);
            float v1590 = mad(v1584 - v1503, v1576, v1503);
            v1613 = (0.5f > v1531.x) ? (v1531.x * (v1588 + v1588)) : mad(mad(1.0f - v1531.x, -2.0f, -0.0f), 1.0f - v1588, 1.0f);
            v1614 = (0.5f > v1531.y) ? (v1531.y * (v1589 + v1589)) : mad(mad(1.0f - v1531.y, -2.0f, -0.0f), 1.0f - v1589, 1.0f);
            v1615 = (0.5f > v1531.z) ? (v1531.z * (v1590 + v1590)) : mad(mad(1.0f - v1531.z, -2.0f, -0.0f), 1.0f - v1590, 1.0f);
        }
        v1632 = mad(v1613 - v1502, v1576, v1502);
        v1633 = mad(v1615 - v1503, v1576, v1503);
        v1634 = mad(v1614 - v1504, v1576, v1504);
        v1635 = saturate(mad(-v1515.x, v1565, v1505));
        v1636 = (1.0f - v1565) * v1506;
        v1637 = saturate(mad(v1573.y, v1565, v1510));
    } else {
        v1632 = v1502;
        v1633 = v1503;
        v1634 = v1504;
        v1635 = v1505;
        v1636 = v1506;
        v1637 = v1510;
    }
    uint v1639 = (shifts >> 2u) & 12u;
    float v1640 = instance.Load<float>(v1639);
    uint v1642 = shifts & 12u;
    float4 v1644 = frame.Load<float4>(304u + v1642);
    float2 v1650 = frame.Load<float2>(320u + v1642);
    uint4 v1704 = asuint(material[14u + zero]);
    float v1713 = distanceScale(input.pos.w, v1644, v1650) * (-0.49411765f + v1512);
    float4 v1715 = view[12u + zero];
    uint v1719 = (shifts & 3u) << 2u;
    float v1721 = weather.Load<float>(800u + v1719);
    float v1736 = rsqrt(max(mad(input.uv3.z, input.uv3.z, mad(input.uv3.x, input.uv3.x, input.uv3.y * input.uv3.y)), 1.1754944e-38f));
    float v1738 = input.uv3.x - v1715.x;
    float v1739 = input.uv3.y - v1715.y;
    float4 v1755 = blotches.SampleLevel(nearest, float2(v269.y * (v1721 * v1738), v269.y * (v1721 * v1739)), 0.0f);
    float v1772 = asfloat(v1508);
    float4 v1790 = weather.Load<float4>(536u + v1719);
    float4 v1798 = weather.Load<float4>(764u + v1719);
    float4 v1804 = weather.Load<float4>(780u + v1719);
    // What the weather lays on a surface, wet by the look of it, comes through the
    // maps below alone. An instance can refuse it, and where the weather record
    // holds both of its ranges at zero nothing of it is left. Then no map is read.
    uint v1787 = weather.Load(504u + v1719);
    float v1929 = 0.50392157f - f16tof32(v1787 >> 16u);
    float v1829 = saturate(v1804.y * (1.0f - v1512));
    float2 lift = f16tof32(uint2(asuint(v1790.z), asuint(v1790.z) >> 16u));
    bool dry = (asuint(v1790.w) == 0u) && (max(lift.x, lift.y) <= v1790.y) && (v1790.y < 1.0f);
    float puddle = 0.0f, wet = 0.0f;
    [branch] if (!(dry || (abs(v1640) > 0.0f))) {
        float4 v1724 = weather.Load<float4>(384u + v1719);
        float4 v1730 = weather.Load<float4>(400u + v1719);
        float4 v1749 = cover.SampleLevel(smooth, float2(mad(v1724.y, v1738, v1724.w), mad(v1724.z, v1739, v1730.x)), 0.0f);
        float4 v1816 = ground.SampleLevel(nearest, float2(mad(v1790.x, v1738, 0.5f), mad(v1790.x, v1739, 0.5f)), 0.0f);
        float v1770;
        [branch] if (v1704.z != 4785u) {
            v1770 = 0.0f;
        } else {
            v1770 = saturate(8.0f * ((-0.125f) + input.color1.w));
        }
        float v1784 = weather.Load<float>(232u + v1719);
        float v1775 = max(input.uv4.z, v1772);
        uint v1794 = asuint(v1790.z);
        uint v1796 = asuint(v1790.w);
        float v1819 = 1.0f / (1.0f - v1790.y);
        float v1823 = v1775 - v1798.y;
        float v1825 = 1.0f / (1.0f - v1798.y);
        float v1827 = v1775 - v1798.x;
        float v1830 = f16tof32(v1794);
        float v1831 = f16tof32(v1796);
        float v1832 = 1.0f / (1.0f - v1798.x);
        float v1856 = max(saturate(mul0(v1827, unsignedInf(v1832))), v1829 * saturate(mul0(v1823, unsignedInf(v1825))));
        float v1865 = max(min(v1816.y, v1830), min(max(v1816.y, v1830), f16tof32(v1794 >> 16u))) - v1790.y;
        float v1871 = saturate(mul0(v1865, unsignedInf(v1819)));
        float v1878 = mad(v1724.x, max(0.0f, mad(v1770, 2.0f, -1.0f)) * v1871, mad(v1730.w, mad(v1755.x, 2.0f, -1.0f), mad(v1730.z - v1730.y, v1749.x, v1730.y))) * saturate((2e+01f) * v1749.x);
        puddle = (mad(mad(-v1871, v1871, sqrt(v1871)), v1770, v1871 * v1871) * saturate(v1878)) * v1856;
        wet = (saturate(1.5384616f * (input.uv4.z - v1784)) * max(min(v1816.x, v1831), min(max(v1816.x, v1831), f16tof32(v1796 >> 16u)))) * v1929;
    }
    float v1923, v1924;
    [branch] if (4785u == v1704.z) {
        float v1921;
        [branch] if (0.125f >= input.color1.w) {
            uint v1893 = weather.Load(860u + v1719);
            float v1896 = f16tof32(v1893 >> 16u);
            float v1900 = saturate(8.0f * input.color1.w);
            float4 v1901 = blotches.SampleLevel(nearest, float2(v1896 * v1738, v1896 * v1739), 0.0f);
            float v1905 = 1.0f / f16tof32(v1893);
            float v1908 = (-1.0f + v1900) + f16tof32(v1893);
            v1921 = max(v1900, saturate(mad(v1901.x, saturate(mul0(v1908, unsignedInf(v1905))), v1900)));
        } else {
            v1921 = 1.0f;
        }
        v1923 = v1921;
        v1924 = v1519.z * saturate(1.3333334f * ((-0.25f) + input.color1.w));
    } else {
        v1923 = 1.0f;
        v1924 = v1519.z * input.color1.w;
    }
    float v1937 = mad(8.0f, mad(-v1755.x, v1512, 1.0f), -4.0f);
    float v1939 = min(max(v269.x, -1.0f), 0.0f);
    float v1941 = 1.0f / (1.0f - v1804.x);
    float v1946 = input.uv4.z - v1804.x;
    float4 v1948 = material[17u + zero];
    uint v1951 = frame.Load(1520u + v1642);
    float2 v1961 = weather.Load<float2>(836u + v1719);
    uint2 v1965 = weather.Load2(852u + v1719);
    uint v1970 = instance.Load(12u + v1639);
    float v1973 = weather.Load<float>(352u + v1719);
    float3 v1976 = weather.Load<float3>(824u + v1719);
    float v1991 = 1.0f / v1961.x;
    float v1994 = f16tof32(v1965.y);
    float v1998 = f16tof32(v1965.x);
    float v2000 = float(((v1951 + 19u) & 63u));
    float v2002 = v1924 - v1976.y;
    float v2003 = 1.0f / (f16tof32(v1965.y >> 16u) - v1994);
    float v2005 = v1924 - v1976.z;
    float v2008 = max(saturate((v1798.z + saturate(mad(input.uv4.z, 64.0f, -63.0f))) * v1798.w), v1829 * saturate(mul0(v1946, unsignedInf(v1941))));
    float v2013 = 1.0f / v1961.y;
    float v2021 = 0.003921569f * float(v1970 & 255u);
    float v2030 = frac(mad(0.06711056f, mad(5.588238f, v2000, input.pos.x), 0.00583715f * mad(5.588238f, v2000, input.pos.y)));
    float v2034 = saturate(max(f16tof32(v1965.x), mad(v1804.z, (v1937 - v269.x) * v1924, mad(f16tof32(v1965.x >> 16u) - v1998, saturate(mul0(v2002, v1991)), v1998))));
    float v2035 = saturate(mul0(v2005, v2013)) - v1994;
    bool v2039 = ((v1970 >> 11u) & 0x1u) == 1u;
    float v2045 = v1929 * v2034;
    float v2046 = mad(v1976.x, saturate(mul0(v2035, unsignedInf(v2003))), v1804.w * mad(abs(v1939), v1937 - v1939, -saturate(v269.x)));
    float v2047 = saturate(v2046);
    float v2055 = saturate(max(wet, v2045) * v1923);
    float v2058 = frac(52.982918f * (belowOne(v2030)));
    float v2063 = min(v1923, max(puddle, v2008 * mad(mad(v2034, -v1929, v2047), v2047, v2045)));
    float v2067 = max(saturate(max(v2055, v2063)), v2039 ? 0.0f : (v2021 * v1929));
    float v2117;
    [branch] if (v1948.w <= 0.0f) {
        v2117 = v1637;
    } else {
        uint v2073 = QuadReadLaneAt(v1507, 0u);
        uint v2074 = QuadReadLaneAt(v1507, 1u);
        uint v2075 = QuadReadLaneAt(v1507, 2u);
        uint v2076 = QuadReadLaneAt(v1509, 0u);
        uint v2077 = QuadReadLaneAt(v1509, 1u);
        uint v2078 = QuadReadLaneAt(v1509, 2u);
        uint v2079 = QuadReadLaneAt(v1508, 0u);
        uint v2080 = QuadReadLaneAt(v1508, 1u);
        uint v2081 = QuadReadLaneAt(v1508, 2u);
        float v2083 = frame.Load<float>(1568u + v1642);
        float v2086 = asfloat(v2073);
        float v2087 = asfloat(v2074) - v2086;
        float v2089 = asfloat(v2075) - v2086;
        float v2091 = asfloat(v2076);
        float v2092 = asfloat(v2077) - v2091;
        float v2094 = asfloat(v2078) - v2091;
        float v2098 = asfloat(v2079);
        float v2099 = asfloat(v2080) - v2098;
        float v2101 = asfloat(v2081) - v2098;
        float v2112 = sqrt(min(0.18f, ((v1948.w * 0.15915494f) * (mad(v2101, v2101, mad(v2094, v2094, v2089 * v2089)) + mad(v2099, v2099, mad(v2092, v2092, v2087 * v2087)))) * (v2083 + 1.0f)));
        v2117 = saturate(v2112 + v1637);
    }
    float v2121 = saturate(mad(0.04f, asfloat(v1513), 0.04f));
    float2 v2128 = frame.Load<float2>(1728u + v1642);
    float v2131 = asfloat(v1507);
    float v2133 = asfloat(v1509);
    float v2137 = mad(belowOne(v2058), 0.007843138f, -0.003921569f);
    float v2142 = 1.0f / (v1644.y * (2.879521f * max(0.17364f, mad(-input.uv4.z, input.uv3.z * v1736, mad(input.uv4.x, -(input.uv3.x * v1736), -(input.uv4.y * (input.uv3.y * v1736)))))));
    float4 v2146 = material[15u + zero];
    float4 v2152 = material[16u + zero];
    float v2158 = saturate(1.0f - v1635);
    float v2159 = 1.0f / ((abs(v2131) + abs(v2133)) + abs(v1772));
    float v2165 = mul0(v1713, v2142);
    float v2168 = max(max(v1632, v1634), v1633) - v2128.x;
    float v2172 = 1.0f / (v2128.y - v2128.x);
    float v2195 = -saturate(mul0(v2168, unsignedInf(v2172)));
    float v2199 = mad(v2195, v2121, 1.0f);
    float v2200 = (v29 * input.color0.w) * v1511;
    float v2203 = log2(v2200);
    uint v2213 = asuint(saturate(mul0(v1772, -v2159)));
    uint v2220 = v2213 ^ 0x80000000u;
    uint v2246 = uint(mad(2047.5f, mad(v2133, v2159, asfloat(((0.0f <= (mul0(v2133, v2159))) ? v2213 : v2220))), 2047.5f));
    output.rt0.x = v2158 * v1632;
    output.rt0.y = v2158 * v1634;
    output.rt0.z = v2158 * v1633;
    output.rt0.w = mul0(v2146.x, exp2(mul0(v2146.y, v2203)));
    float v2265 = float(((((uint(mad(2047.5f, mad(v2131, v2159, asfloat(((0.0f <= (mul0(v2131, v2159))) ? v2213 : v2220))), 2047.5f)) << 12u) | v2246) >> 8u) & 0xffu));
    float v2285 = mul0(v2152.x, exp2(mul0(v2152.y, v2203)));
    output.rt1.x = 1.0f - v2117;
    output.rt1.y = 0.003921569f * float(v2246 & 255u);
    output.rt1.z = 0.003921569f * v2265;
    output.rt1.w = v2285;
    output.rt2.x = sqrt(1.0f - sqrt(mad(v1635, -mad(v2195, v2121, v1632), v2199)));
    output.rt2.y = sqrt(1.0f - sqrt(mad(v1635, -mad(v2195, v2121, v1634), v2199)));
    output.rt2.z = sqrt(1.0f - sqrt(mad(-mad(v2195, v2121, v1633), v1635, v2199)));
    output.rt2.w = v2285;
    output.rt3.x = saturate(saturate(mad(asfloat(((0x80000000u & asuint(v2165)) | (0x7fffffffu & asuint(sqrt(abs(v2165)))))), 0.5f, 0.5f)) + v2137);
    output.rt3.y = saturate(v2137 + min(max(mad(-saturate(mad(-1e+01f, v2067, 1.0f)), max(v1973, v2039 ? v2021 : 0.0f), v2067), -1.0f), 1.0f));
    output.rt3.z = 0.003921569f * float(v23 & 255u);
    output.rt3.w = mul0(v2152.z, exp2(mul0(v2152.w, v2203)));
    output.rt4.x = mad(v2133, 0.5f, 0.5f);
    output.rt4.y = mad(v2131, 0.5f, 0.5f);
    output.rt4.z = mad(v1772, 0.5f, 0.5f);
    output.rt4.w = mul0(v2146.z, exp2(mul0(v2146.w, v2203)));
    output.rt5.x = v1636 * v2200;
    output.rt5.y = 0.0f;
    output.rt5.z = 0.0f;
    output.rt5.w = mul0(v1948.x, exp2(mul0(v1948.y, v2203)));
    return output;
}
