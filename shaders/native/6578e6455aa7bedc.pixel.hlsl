// 6578e6455aa7bedc, pixel. Deferred G-buffer update.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 6578e6455aa7bedc.pixel.dxil shaders/native/6578e6455aa7bedc.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 6578e6455aa7bedc.quad-mask-pixel.dxil shaders/native/6578e6455aa7bedc.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: a8809bcb3b243728
#else
// BINDS: 0f6ebaef4838ba9c
#endif
// Numeric locals follow the form-0 pixel dump, including the branch joins.

// The low five bits of alpha encode a material class. Its bit mask used
// to take up to 26 serial comparisons, with classes 28 and 29 before 13.
static const uint materialFlags[32] = {
        0,      1,      4,      2,     64,     16,    128,      8,
     4096,    512,  16384,  32768,  98304,      5,  32769,  98305,
        3,   4097,     12,     44,     10,   1058,   1570,    576,
    32832,  33280, 135168, 135184, 262144,   8224,      0,      0
};

// Two 12-bit octahedral coordinates are stored across three UNORM bytes.
float3 unpackNormal(float3 channels)
{
    uint3 bytes = uint3(channels * 255.0f);
    uint lo = bytes.x | (bytes.y << 8);
    uint hi = (lo | (bytes.z << 16)) >> 12;
    float2 e = mad(float2(lo & 4095, hi & 4095) * 0.00024420026f, 2.0f, -1.0f);
    float z = (1.0f - abs(e.x)) - abs(e.y);
    float fold = saturate(-z);
    e += select(e >= 0.0f, -fold, fold);
    float len2 = mad(z, z, mad(e.x, e.x, e.y * e.y));
    return float3(e, z) * rsqrt(max(len2, 1.1754944e-38f));
}

float3 toLinear(float3 rgb)
{
    precise float3 exponent = 2.4f * log2((rgb + 0.055f) * 0.94786733f);
    return select(rgb <= 0.04045f, rgb * 0.07739938f, exp2(exponent));
}

float3 toSRGB(float3 rgb)
{
    precise float3 exponent = 0.41666666f * log2(rgb);
    return select(rgb > 0.0031308f, mad(exp2(exponent), 1.055f, -0.055f), 12.92f * rgb);
}

// Quantize the normal once. The detail frame must use the quantized
// direction that the next pass sees, even before the UAV write.
uint packNormal(float3 n)
{
    precise float inv = rcp((abs(n.y) + abs(n.x)) + abs(n.z));
    precise float3 scaled = n * float3(inv, inv, -inv);
    float3 guarded = select(n == 0.0f, 0.0f, scaled);
    float fold = saturate(guarded.z);
    float2 oct = mad(n.xy, inv, select(guarded.xy >= 0.0f, fold, -fold));
    uint2 q = uint2(mad(2047.5f, oct, 2047.5f));
    return (q.y << 12) | q.x;
}

float3 normalBytes(uint packed)
{
    return float3(uint3(packed, packed >> 8, packed >> 16) & 255u) * 0.003921569f;
}

// Read back the two 12-bit fields directly, without a float round trip
// through the three output bytes. Keep the original guarded normalization.
float3 quantizedNormal(uint packed, out float invLength)
{
    float2 e = mad(0.0004884005f, float2(packed & 4095u, (packed >> 12) & 4095u), -1.0f);
    float z = (1.0f - abs(e.x)) - abs(e.y);
    float fold = saturate(-z);
    e += select(e >= 0.0f, -fold, fold);
    invLength = rsqrt(mad(z, z, mad(e.x, e.x, e.y * e.y)));
    float3 direction = float3(e, z);
    precise float3 unitNormal = direction * invLength;
    return select(direction == 0.0f, 0.0f, unitNormal);
}

#ifdef QUAD_MASK
cbuffer Roots : register(b0) { uint4 root[4]; }
#else
cbuffer Roots : register(b0) { uint4 root[3]; }
#endif

#ifndef GBUFFER_HELPERS_ONLY
// The four detail-normal material types use the same tangent frame.
float3 detailNormal(float2 encoded, float3 normal)
{
    float2 uv = mad(encoded, 2.0f, -1.0f);
    float2 xy = 0.5f * float2(uv.x + uv.y, uv.x - uv.y);
    float z = (1.0f - abs(xy.x)) - abs(xy.y);
    float len2 = mad(z, z, mad(xy.x, xy.x, xy.y * xy.y));
    float3 t = float3(xy, z) * rsqrt(max(len2, 1.1754944e-38f));

    float side = 0.0f <= normal.z ? 1.0f : -1.0f;
    precise float inv = rcp(normal.z + side);
    float sx = normal.x * side;
    precise float yInv = normal.y * inv;
    precise float xxInv = (normal.x * sx) * inv;
    float xyInv = normal.x * yInv;
    float3 tangent = float3(xxInv - 1.0f, side * xyInv, sx);
    float3 bitangent = float3(xyInv, normal.y * yInv - side, normal.y);
    return mad(normal, t.z, mad(tangent, t.x, bitangent * t.y));
}

cbuffer Constants128 : register(b128, space1) { float4 cb128[4096]; }
SamplerState samp0 : register(s0);
SamplerState samp1 : register(s1);
SamplerComparisonState samp2 : register(s2);
SamplerState samp3 : register(s3);
ByteAddressBuffer data129 : register(t129, space1);
ByteAddressBuffer data128 : register(t128, space1);
ByteAddressBuffer data130 : register(t130, space1);
Texture2D<float4> surface8 : register(t8, space2);
Texture2D<float4> surface2 : register(t2, space2);
ByteAddressBuffer records : register(t0, space2);
Texture2D<float4> surface7 : register(t7, space2);
Texture2D<float4> surface3 : register(t3, space2);
Texture2D<float4> surface6 : register(t6, space2);
Texture2D<float4> surface5 : register(t5, space2);
Texture2D<float4> surface1 : register(t1, space2);
Texture2DArray<float4> surface4 : register(t4, space2);
RWTexture2D<float4> gbuffer3 : register(u3, space2);
RWTexture2D<float4> gbuffer2 : register(u2, space2);
RWTexture2D<float4> gbuffer0 : register(u0, space2);
RWTexture2D<float4> gbuffer5 : register(u5, space2);
RWTexture2D<float4> gbuffer1 : register(u1, space2);
RWTexture2D<float4> gbuffer4 : register(u4, space2);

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
    float4 packedData = surface8.Load(int3(pixel, 0));
    uint surfaceBits = asuint(packedData.y);
    float4 depthSample = surface2.Load(int3(pixel, 0));
    uint streamShift = shifts >> 28u;
    uint v39 = streamShift & 12u;
    float2 v41 = records.Load<float2>(1208u + v39);
    uint frameShift = shifts & 12u;
    float3 v48 = data129.Load<float3>(40u + frameShift);
    float4 v53 = data129.Load<float4>(68u + frameShift);
    float4 v59 = data129.Load<float4>(8u + frameShift);
    float4 v65 = data129.Load<float4>(24u + frameShift);
    float v72 = v53.w * pixelCenter.y;
    float v74 = v59.y + 1.0f;
    float v75 = mad(v72, -2.0f, 1.0f);
    float v76 = mad((v53.z * pixelCenter.x), 2.0f, -1.0f);
    float v83 = v65.w + mad(v65.y, v76, (v65.z * v75));
    float v84 = v65.x + mad(v59.z, v76, (v59.w * v75));
    float v85 = v48.z + mad(v48.x, v76, (v48.y * v75));
    float v88 = mad(v85, v85, mad(v84, v84, (v83 * v83)));
    float v90 = v74 - depthSample.x;
    precise float v92 = rcp(v90);
    float4 tint = records.Load<float4>((1080u + (112u & (surfaceBits << 4u))) + v39);
    precise float v100 = v59.x * v92;
    const float3 linearRGB = toLinear(baseColor.rgb);

    // Decode the packed material class before shading.
    uint alphaByte = uint(255.0f * baseColor.w);
    uint materialClass = 31u & alphaByte;

    const uint flags = materialFlags[materialClass];
    uint v219 = 7u & surfaceBits;
    bool v224 = v41.x > 0.0f;
    precise float3 tinted = tint.w * (tint.xyz - linearRGB) + linearRGB;
    float4 normalData = gbuffer2[pixel];
    float4 v3807 = gbuffer4[pixel];
    float4 v242 = surface7.Load(int3(pixel, 0));
    bool v259 = 0.007843138f < v242.x;
    float3 normal = unpackNormal(normalData.yzw);
    bool v292 = and((1u != (3u & surfaceBits)), (3u != v219));
    bool v293 = and((0u == (136u & surfaceBits)), v292);
    float v321, v322, v323, v325, v326;
    uint v324;
    if (or(v259, (or(v293, v224)))) {
        float4 materialData = gbuffer0[pixel];
        float v308 = (materialData.x * materialData.x) * mad(-materialData.x, materialData.x, 2.0f);
        bool v309 = 44u != (44u & flags);
        float v317 = v309 ? ((materialData.y * materialData.y) * mad(-materialData.y, materialData.y, 2.0f)) : v308;
        float v319 = v309 ? ((materialData.z * materialData.z) * mad(-materialData.z, materialData.z, 2.0f)) : v308;
        v321 = v308;
        v322 = materialData.y;
        v323 = materialData.z;
        v324 = asuint(materialData.w);
        v325 = v317;
        v326 = v319;
    } else {
        v321 = 0.0f;
        v322 = 0.0f;
        v323 = 0.0f;
        v324 = 0u;
        v325 = 0.0f;
        v326 = 0.0f;
    }
    float v352, v353, v354;
    uint v355, v356, v357, v358, v359;
    if (v224) {
        float v335 = saturate((tinted.x + v321));
        float v337 = saturate((1.0f - v41.x));
        float v339 = saturate((tinted.y + v325));
        float v341 = saturate((tinted.z + v326));
        v352 = (v41.x * v335);
        v353 = (v41.x * v339);
        v354 = (v41.x * v341);
        v355 = 1u;
        v356 = asuint((v337 * v335));
        v357 = asuint((v337 * v341));
        v358 = asuint((v337 * v339));
        v359 = 1u;
    } else {
        uint v332 = (0.0f < tint.w) ? 1u : 0u;
        v352 = v321;
        v353 = v325;
        v354 = v326;
        v355 = 0u;
        v356 = asuint(tinted.x);
        v357 = asuint(tinted.z);
        v358 = asuint(tinted.y);
        v359 = v332;
    }
    float4 v366 = gbuffer5[pixel];
    float v367 = 1.0f - v242.w;
    uint v375 = (shifts & 3u) << 2u;
    uint v377 = data128.Load<uint>(504u + v375);
    float2 v381 = records.Load<float2>(304u + (streamShift & 12u));
    uint v385 = data128.Load<uint>(376u + v375);
    float v391 = v381.y * -0.5f;
    precise float v392 = 0.50392157f - f16tof32((v377 >> 16u));
    float v396 = max(min(0.0f, v391), min(max(0.0f, v391), (v381.y * 0.5f)));
    precise float v397 = rcp((v381.x * 0.5f));
    precise float v398 = -0.02f + v392;
    precise float v399 = rcp(v398);
    precise float v403 = (-max(-v396, 0.0f)) * v397;
    float v404 = 1.0f - v366.w;
    float v405 = mad(v366.x, 2.0f, -1.0f);
    float v406 = mad(v366.y, 2.0f, -1.0f);
    float v407 = mad(v366.z, 2.0f, -1.0f);
    bool v408 = 0.0f < v404;
    bool v409 = and(v408, (0u == (1024u & flags)));
    float v410 = 1.0f - v404;
    float v411 = mad(normal.y, v410, v406);
    float v412 = mad(normal.x, v410, v405);
    float v413 = mad(normal.z, v410, v407);
    float v418 = rsqrt(max(mad(v413, v413, mad(v412, v412, (v411 * v411))), 1.1754944e-38f));
    float v419 = v412 * v418;
    float v420 = v411 * v418;
    float v421 = v413 * v418;
    bool v423 = 1u == (1u & flags);
    bool v428 = and((32768u != (flags & 0x18000u)), (1.0f > v367));
    bool v429 = and((and(v423, v409)), v428);
    float v687, v691, v692, v693;
    uint v688, v689, v690;
    if (v429) {
        float4 layer = gbuffer1[pixel];
        // Bit zero was already tested above. The other four tests all
        // decode the same pair, so choose between the two encodings once.
        float3 detail = (flags & 0x11006u) != 0
            ? detailNormal(layer.zw, normal)
            : unpackNormal(layer.yzw);
        v687 = layer.y;
        v688 = asuint(layer.z);
        v689 = asuint(layer.w);
        v690 = asuint(layer.x);
        v691 = detail.x;
        v692 = detail.y;
        v693 = detail.z;
    } else {
        v687 = 0.0f;
        v688 = 0u;
        v689 = 0u;
        v690 = 0u;
        v691 = 0.0f;
        v692 = 0.0f;
        v693 = 0.0f;
    }
    float v695 = 1.0f - v404;
    float v696 = -rsqrt(v88);
    precise float v697 = v84 * v696;
    precise float v698 = v83 * v696;
    precise float v699 = v85 * v696;
    float v701 = v409 ? v419 : normal.x;
    float v702 = v409 ? v420 : normal.y;
    float v703 = v409 ? v421 : normal.z;
    float v704 = mad(v695, v692, v406);
    float v705 = mad(v695, v691, v405);
    float v706 = v429 ? v705 : v405;
    float v707 = mad(v695, v693, v407);
    float v712 = rsqrt(max(mad(v707, v707, mad(v705, v705, (v704 * v704))), 1.1754944e-38f));
    float v714 = v429 ? (v705 * v712) : v691;
    float v716 = v429 ? (v704 * v712) : v692;
    float v718 = v429 ? (v707 * v712) : v693;
    float v853, v854, v855, v857;
    uint v856;
    if (v41.y > 0.0f) {
        float v730 = saturate(mad(v703, v699, mad(v701, v697, (v702 * v698))));
        float v731 = 1.0f - v352;
        float v734 = 1.0f - v730;
        float v738 = records.Load<float>(1216u + ((shifts >> 28u) & 12u));
        float v744 = data128.Load<float>(324u + ((shifts & 3u) << 2u));
        float v747 = sqrt(max(0.0f, mad(-0.82644624f, mad(-v730, v730, 1.0f), 1.0f)));
        precise float v749 = rcp(v744);
        float v750 = mad(2.25f, saturate((1.0f - normalData.x)), (2.25f * v738));
        float v751 = v734 * v734;
        float v753 = 1.0f - v747;
        float v754 = v751 * v751;
        float v755 = 0.33333334f * v750;
        float v756 = 0.33333334f * (v750 * v747);
        float v757 = v753 * v753;
        float4 v762 = surface3.SampleLevel(samp0, float2(v756, 0.0f), 0.0f);
        float4 v766 = surface3.SampleLevel(samp0, float2(v756, 1.0f), 0.0f);
        float v771 = mad(0.002267575f, mad(-v734, v754, 1.0f), (v734 * v754));
        float v772 = v753 * (v757 * v757);
        float v773 = 1.0f - v771;
        float v774 = mad(v731, v772, v352);
        float v775 = mad((1.0f - v353), v772, v353);
        float v777 = v773 * v773;
        float v778 = -v771;
        float v781 = mad((1.0f - v354), v772, v354);
        precise float v784 = rcp(mad(v778, v774, 1.0f));
        float v788 = sqrt((v771 * v774));
        precise float v791 = rcp(mad(v778, v775, 1.0f));
        precise float v792 = (v774 * v777) * v784;
        float v795 = sqrt((v771 * v775));
        float v796 = v788 * (v792 - v773);
        precise float v797 = rcp(mad(v778, v781, 1.0f));
        precise float v798 = (v775 * v777) * v791;
        float v802 = sqrt((v771 * v781));
        float v803 = v795 * (v798 - v773);
        precise float v804 = (v781 * v777) * v797;
        float v807 = v802 * (v804 - v773);
        float v808 = mad(v762.x, 2.0f, -1.0f);
        float v809 = mad(v762.y, 2.0f, -1.0f);
        float v810 = mad(v766.x, 2.0f, -1.0f);
        float v811 = mad(v762.z, 2.0f, -1.0f);
        float v812 = mad(v766.y, 2.0f, -1.0f);
        float v815 = mad(v766.z, 2.0f, -1.0f);
        precise float v819 = v755 * v749;
        float v820 = saturate(v819);
        float v824 = mad((v788 * v796), (v810 + v810), mad(v796, (v808 + v808), (v792 + v771)));
        float v829 = mad((v795 * v803), (v812 + v812), mad(v803, (v809 + v809), (v798 + v771)));
        float v834 = mad((v802 * v807), (v815 + v815), mad(v807, (v811 + v811), (v804 + v771)));
        float v845 = v41.y * (v820 * (v820 * mad(-2.0f, v820, 3.0f)));
        float v846 = saturate(mad(1.0093968f, v834, mad(-0.0146949f, v829, (0.0052982f * v824)))) - v354;
        float v847 = saturate(mad(0.0885814f, v834, mad(1.4253036f, v829, (-0.513885f * v824)))) - v353;
        float v848 = saturate(mad(-0.4706338f, v834, mad(-0.9000405f, v829, (2.3706744f * v824)))) - v352;
        v853 = mad(v848, v845, v352);
        v854 = mad(v847, v845, v353);
        v855 = mad(v846, v845, v354);
        v856 = 1u;
        v857 = v845;
    } else {
        v853 = v352;
        v854 = v353;
        v855 = v354;
        v856 = v355;
        v857 = v706;
    }
    float v931, v932, v933;
    uint v930;
    if (v293) {
        uint v860 = 0x10002u & flags;
        bool v862 = and((0u != v860), v423);
        float v863 = asfloat(v324);
        uint v865 = uint((255.0f * v863));
        float v867 = float((15u & v865));
        float v868 = v862 ? v867 : v404;
        float v870 = v862 ? (0.06666667f * v867) : v857;
        float v923;
        uint v920, v921, v922;
        if (v862) {
            uint v917 = v862 ? 0u : v860;
            v920 = flags;
            v921 = v917;
            v922 = asuint(v870);
            v923 = 0.0f;
        } else {
            if (0u != (1u & flags)) {
                v920 = flags;
                v921 = 0u;
                v922 = v324;
                v923 = 0.0f;
            } else {
                uint v875 = 0x21010u & flags;
                bool v876 = 0x21010u == v875;
                float v881 = v876 ? (0.06666667f * float(((v865 >> 4u) & 15u))) : asfloat(v875);
                float v914;
                uint v912, v913;
                if (v876) {
                    v912 = flags;
                    v913 = asuint(v881);
                    v914 = 0.0f;
                } else {
                    if (or((32832u == (32832u & flags)), (0u != (29184u & flags)))) {
                        v912 = flags;
                        v913 = 0u;
                        v914 = 0.0f;
                    } else {
                        if (0u != (144u & flags)) {
                            v912 = flags;
                            v913 = v324;
                            v914 = 0.0f;
                        } else {
                            bool v892 = 0u == flags;
                            float v895 = mad(v863, 2.0f, -1.0f);
                            float v902 = v892 ? 0.0f : max(0.0f, v863);
                            float v904 = v892 ? mad(saturate((1e+01f * v868)), -v895, v895) : 0.0f;
                            uint v906 = (and((!v892), (0.0f < v863))) ? (16u | flags) : flags;
                            v912 = v906;
                            v913 = asuint(v902);
                            v914 = v904;
                        }
                    }
                }
                v920 = v912;
                v921 = v913;
                v922 = 0u;
                v923 = v914;
            }
        }
        float v924 = 1.0f - v367;
        v930 = v920;
        v931 = (v924 * asfloat(v921));
        v932 = v923;
        v933 = (v924 * asfloat(v922));
    } else {
        v930 = flags;
        v931 = 0.0f;
        v932 = 0.0f;
        v933 = 0.0f;
    }
    float v934 = f16tof32(v385);
    uint v935 = asuint(v399);
    uint v940 = isinf(v399) ? (0x7fffffffu & v935) : v935;
    float4 v943 = cb128[(12u + zero)];
    float v951 = saturate((-0.02f * asfloat(v940)));
    float v952 = v84 * v100;
    float v953 = v83 * v100;
    float v954 = v85 * v100;
    float v956 = v952 - v943.x;
    float v957 = v953 - v943.y;
    float v958 = v954 - v943.z;
    float v959 = saturate((v951 * mad(saturate((1.25f * (v403 + 1.0f))), (1.0f - v934), v934)));
    float v963 = mad((v716 - v702), v933, v702);
    float v965 = mad((v714 - v701), v933, v701);
    float v967 = mad((v718 - v703), v933, v703);
    float v971 = rsqrt(max(mad(v967, v967, mad(v965, v965, (v963 * v963))), 1.1754944e-38f));
    float v972 = v965 * v971;
    float v973 = v963 * v971;
    float v974 = v967 * v971;
    float v1726, v1727, v1728;
    uint v1724, v1725, v1729, v1730;
    if (!(0.02f < v959)) {
        v1724 = v356;
        v1725 = v357;
        v1726 = v972;
        v1727 = v973;
        v1728 = v974;
        v1729 = v358;
        v1730 = 0u;
    } else {
        float3 v982 = data128.Load<float3>(432u + ((shifts & 3u) << 2u));
        uint v986 = asuint(v982.z);
        precise float v987 = v982.x - v982.y;
        precise float v988 = rcp(v987);
        uint v989 = asuint(v988);
        uint v992 = isinf(v988) ? (0x7fffffffu & v989) : v989;
        precise float v999 = 0.04f * f16tof32(v986);
        precise float v1000 = v999 + -0.04f;
        precise float v1001 = rcp(v1000);
        uint v1002 = asuint(v1001);
        uint v1005 = isinf(v1001) ? (0x7fffffffu & v1002) : v1002;
        float v1009 = 1.0f - saturate(((-0.04f + max(max(v853, v854), v855)) * asfloat(v1005)));
        float v1010 = v1009 * saturate((((1.0f - normalData.x) - v982.y) * asfloat(v992)));
        bool v1014 = 2u > (0xfffffffdu + v219);
        float v1019 = mad(saturate((v931 + v931)), -v1010, v1010);
        float v1020 = (and(v1014, (1u == ((v930 >> 4u) & 1u)))) ? v1019 : v1010;
        float v1717, v1718, v1719;
        uint v1715, v1716, v1720, v1721;
        if (2u != v219) {
            uint v1026 = 3u & surfaceBits;
            float v1027 = 1.0f - v934;
            uint v1028 = asuint(float(pixel.y));
            uint v1029 = asuint((0.5f + pixelCoord.x));
            uint v1030 = asuint(v65.x);
            bool v1037 = and((1u == (1u & v930)), (0.0f < v933));
            float v1039 = (or((0u != (9216u & v930)), v1037)) ? 0.0f : v1020;
            bool v1040 = 1u == ((v930 >> 3u) & 1u);
            float v1041 = v1040 ? 1.0f : v1039;
            float v1043 = saturate((v932 + v1041));
            uint v1049 = data128.Load<uint>(380u + ((shifts & 3u) << 2u));
            float v1053 = f16tof32((v1049 >> 16u));
            precise float v1054 = v1053 * v1053;
            float v1057 = f16tof32(v1049);
            precise float v1060 = rcp(mad(v1057, v1057, -v1054));
            uint v1061 = asuint(v1060);
            uint v1064 = isinf(v1060) ? (0x7fffffffu & v1061) : v1061;
            float v1067 = mad((-asfloat(v1064)), mad(-v1053, v1053, mad(v954, v954, mad(v952, v952, (v953 * v953)))), 1.0f);
            float v1074 = 1.25f * mad((-max(0.0f, (v396 * (-saturate(v1067))))), v397, 1.0f);
            float v1075 = saturate(v1074);
            float v1078 = saturate((mad(v1027, v1075, v934) * v951));
            bool v1079 = 1u == v1026;
            uint v1196, v1197, v1198, v1199;
            if (v1079) {
                uint v1083 = 128u & v930;
                bool v1084 = 0u == v1083;
                uint v1187, v1188, v1189, v1190;
                if (v1084) {
                    uint v1087 = 1024u & v930;
                    uint v1182, v1183, v1184, v1185;
                    if (0u == v1087) {
                        uint v1091 = 8192u & v930;
                        bool v1092 = 0u == v1091;
                        uint v1165, v1166, v1167, v1168;
                        if (v1092) {
                            uint v1095 = 44u & v930;
                            bool v1096 = 44u == v1095;
                            float v1098 = saturate((1.428571f * v951));
                            float v1102 = mad(mad(v1098, 0.36f, -0.9f), v1098, 1.5f);
                            float v1103 = v1096 ? v1102 : asfloat(v1087);
                            float v1106 = v1096 ? ((v1102 * v1098) * v392) : asfloat(v1095);
                            uint v1160, v1161, v1162, v1163;
                            if (v1096) {
                                v1160 = asuint(v1106);
                                v1161 = asuint(v1103);
                                v1162 = v1029;
                                v1163 = v1030;
                            } else {
                                float v1109 = v1040 ? v1078 : v951;
                                float v1111 = mad(mad(v1109, 0.07f, 0.06f), v1109, 0.27f);
                                float v1112 = v1111 * v1109;
                                bool v1113 = 0u == (8u & v930);
                                float v1149;
                                uint v1150, v1151, v1152;
                                if (v1113) {
                                    uint v1118 = (shifts & 3u) << 2u;
                                    float2 v1120 = data128.Load<float2>(424u + v1118);
                                    uint v1124 = data128.Load<uint>(448u + v1118);
                                    float v1129 = f16tof32(v1124);
                                    precise float v1130 = f16tof32((v1124 >> 16u)) - v1129;
                                    float v1131 = v1112 - v1129;
                                    float v1132 = mad((v1120.y - v1120.x), v1043, v1120.x);
                                    precise float v1134 = rcp(v1130);
                                    uint v1135 = asuint(v1134);
                                    uint v1136 = 0x7fffffffu & v1135;
                                    uint v1138 = isinf(v1134) ? v1136 : v1135;
                                    float v1142 = (v1131 == 0.0f) ? 0.0f : (asfloat(v1138) * v1131);
                                    v1149 = max(0.0f, (v392 * saturate((saturate(v1142) * v1132))));
                                    v1150 = asuint(v1132);
                                    v1151 = v1138;
                                    v1152 = v1136;
                                } else {
                                    v1149 = v1112;
                                    v1150 = asuint(v1111);
                                    v1151 = v1029;
                                    v1152 = v1030;
                                }
                                float v1154 = v1113 ? v1149 : (v392 * v1149);
                                v1160 = asuint(v1154);
                                v1161 = v1150;
                                v1162 = v1151;
                                v1163 = v1152;
                            }
                            v1165 = v1160;
                            v1166 = v1161;
                            v1167 = v1162;
                            v1168 = v1163;
                        } else {
                            v1165 = v1091;
                            v1166 = v1087;
                            v1167 = v1029;
                            v1168 = v1030;
                        }
                        float v1170 = saturate((1.428571f * v951));
                        float v1174 = mad(mad(v1170, 0.36f, -0.9f), v1170, 1.5f);
                        float v1175 = v1092 ? asfloat(v1166) : v1174;
                        float v1179 = v1092 ? asfloat(v1165) : ((v1174 * v1170) * v392);
                        v1182 = asuint(v1179);
                        v1183 = asuint(v1175);
                        v1184 = v1167;
                        v1185 = v1168;
                    } else {
                        v1182 = 0u;
                        v1183 = v1087;
                        v1184 = v1029;
                        v1185 = v1030;
                    }
                    v1187 = v1182;
                    v1188 = v1183;
                    v1189 = v1184;
                    v1190 = v1185;
                } else {
                    v1187 = v1083;
                    v1188 = v1028;
                    v1189 = v1029;
                    v1190 = v1030;
                }
                float v1193 = v1084 ? asfloat(v1187) : (v392 * v951);
                v1196 = asuint(v1193);
                v1197 = v1188;
                v1198 = v1189;
                v1199 = v1190;
            } else {
                v1196 = asuint(v1075);
                v1197 = v1028;
                v1198 = v1029;
                v1199 = v1030;
            }
            if (v1079) {
                v1715 = v356;
                v1716 = v357;
                v1717 = v972;
                v1718 = v973;
                v1719 = v974;
                v1720 = v358;
                v1721 = v1196;
            } else {
                uint v1201 = shifts & 3u;
                uint v1202 = v1201 << 2u;
                uint v1204 = data128.Load<uint>(476u + v1202);
                float v1207 = f16tof32((v1204 >> 16u));
                bool v1208 = v1043 < v1207;
                float v1610, v1611, v1612, v1615, v1616, v1617;
                uint v1608, v1609, v1613, v1614;
                if (v1208) {
                    uint v1212 = asuint(v48.z);
                    uint v1213 = 72u & surfaceBits;
                    bool v1215 = or((0u != v1213), v1014);
                    float v1321, v1322;
                    uint v1316, v1317, v1318, v1319, v1320;
                    if (v1215) {
                        uint v1218 = 9344u & v930;
                        float v1271, v1272;
                        uint v1266, v1267, v1268, v1269, v1270;
                        if (0u != v1218) {
                            v1266 = v1218;
                            v1267 = v357;
                            v1268 = v358;
                            v1269 = v356;
                            v1270 = v1212;
                            v1271 = v65.w;
                            v1272 = pixelCoord.x;
                        } else {
                            float v1221 = asfloat(v358);
                            float v1224 = f16tof32((v986 >> 16u));
                            float v1226 = asfloat(v356);
                            float v1228 = asfloat(v357);
                            uint v1231 = data128.Load<uint>(444u + v1202);
                            float2 v1234 = data128.Load<float2>(416u + v1202);
                            float v1239 = f16tof32(v1231);
                            precise float v1240 = f16tof32((v1231 >> 16u)) - v1239;
                            float v1242 = v1234.y - v1224;
                            float v1243 = v1078 - v1239;
                            precise float v1244 = rcp(v1240);
                            uint v1245 = asuint(v1244);
                            float v1246 = mad(mad(0.0721f, v1228, mad(0.2125f, v1226, (0.7154f * v1221))), (v1234.x - v1234.y), v1242);
                            float v1247 = mad(v1246, v1043, (v1224 + -1.0f));
                            uint v1248 = 0x7fffffffu & v1245;
                            uint v1250 = isinf(v1244) ? v1248 : v1245;
                            float v1254 = (v1243 == 0.0f) ? 0.0f : (asfloat(v1250) * v1243);
                            float v1256 = mad(saturate(v1254), v1247, 1.0f);
                            v1266 = asuint(v1256);
                            v1267 = asuint((v1256 * v1228));
                            v1268 = asuint((v1256 * v1221));
                            v1269 = asuint((v1256 * v1226));
                            v1270 = v1248;
                            v1271 = v1247;
                            v1272 = v1243;
                        }
                        bool v1274 = 0u == (8u & v930);
                        float v1310;
                        uint v1308, v1309;
                        if (v1274) {
                            float2 v1278 = data128.Load<float2>(424u + v1202);
                            uint v1282 = data128.Load<uint>(448u + v1202);
                            float v1287 = f16tof32(v1282);
                            precise float v1288 = f16tof32((v1282 >> 16u)) - v1287;
                            precise float v1290 = rcp(v1288);
                            uint v1291 = asuint(v1290);
                            uint v1294 = isinf(v1290) ? (0x7fffffffu & v1291) : v1291;
                            float v1295 = v1078 - v1287;
                            float v1299 = (v1295 == 0.0f) ? 0.0f : (asfloat(v1294) * v1295);
                            float v1300 = saturate(v1299);
                            v1308 = asuint(max(0.0f, (v392 * saturate((v1300 * mad((v1278.y - v1278.x), v1043, v1278.x))))));
                            v1309 = asuint(v1300);
                            v1310 = v1295;
                        } else {
                            v1308 = v1266;
                            v1309 = v1270;
                            v1310 = v1271;
                        }
                        float v1313 = v1274 ? asfloat(v1308) : (v392 * v959);
                        v1316 = asuint(v1313);
                        v1317 = v1267;
                        v1318 = v1268;
                        v1319 = v1269;
                        v1320 = v1309;
                        v1321 = v1310;
                        v1322 = v1272;
                    } else {
                        v1316 = v1213;
                        v1317 = v1197;
                        v1318 = v1198;
                        v1319 = v1199;
                        v1320 = v1212;
                        v1321 = v65.w;
                        v1322 = pixelCoord.x;
                    }
                    float v1597, v1598, v1599, v1604, v1605, v1606;
                    uint v1600, v1601, v1602, v1603;
                    if (v1215) {
                        v1597 = v972;
                        v1598 = v973;
                        v1599 = v974;
                        v1600 = v1316;
                        v1601 = v1317;
                        v1602 = v1318;
                        v1603 = v1319;
                        v1604 = v392;
                        v1605 = v1078;
                        v1606 = v1043;
                    } else {
                        uint v1332 = v1201 << 2u;
                        uint2 v1334 = data128.Load<uint2>(480u + v1332);
                        float v1338 = f16tof32(v1334.x);
                        float v1339 = f16tof32((v1334.y >> 16u));
                        float4 v1342 = surface6.SampleLevel(samp1, float2(mad(v956, v1338, v1339), mad(v957, v1338, v1339)), 0.0f);
                        float3 v1347 = data128.Load<float3>(148u + v1332);
                        float3 v1352 = data128.Load<float3>(160u + v1332);
                        float v1357 = mad(v957, v1347.y, v1352.y);
                        float v1359 = saturate(mad(v958, v1347.z, v1352.z));

                        // Compare against the shadow depth.
                        float v1360 = surface5.SampleCmpLevelZero(samp2, float2(mad(v956, v1347.x, v1352.x), v1357), v1359);
                        float v1362 = v1342.x * v1360;
                        float v1590, v1591, v1592, v1594;
                        uint v1593;
                        if (0.0f != v1362) {
                            float v1374 = v1362 * saturate((4.9999995f * (-0.4f + abs(v974))));
                            float v1375 = v1374 * (1.0f - saturate((0.1f * (-1e+01f + v100))));
                            uint v1378 = data128.Load<uint>(496u + (v1201 << 2u));
                            float v1380 = f16tof32(v1378);
                            float v1382 = (!(0.0f <= v1380)) ? v951 : v1380;
                            float v1385 = (v1375 < mad(-0.95f, v1382, 1.0f)) ? 0.0f : 1.0f;
                            if (0.0f < (v1375 * v1385)) {
                                float v1396 = asfloat(v1318);
                                float v1400 = mad((1.0f - v72), 2.0f, -1.0f);
                                float v1401 = mad(((1.5f + v1322) * 2.0f), v53.z, -1.0f);
                                float v1402 = mad((v1396 + v1396), v53.z, -1.0f);
                                float v1403 = mad(mad(-v53.w, (1.5f + asfloat(v1317)), 1.0f), 2.0f, -1.0f);
                                float v1404 = asfloat(v1320);
                                float v1406 = mad(v48.x, v1401, mad(v48.y, v1400, v1404));
                                float4 v1407 = surface2.Load(int3(uint2(pixel.x, (1u + pixel.y)), 0));
                                uint v1409 = shifts & 12u;
                                float4 v1411 = data129.Load<float4>(8u + v1409);
                                float3 v1416 = data129.Load<float3>(24u + v1409);
                                float v1421 = asfloat(v1319);
                                float v1425 = mad(v1416.y, v1401, mad(v1416.z, v1400, v1321));
                                float v1426 = mad(v1416.y, v1402, mad(v1416.z, v1403, v1321));
                                float v1427 = mad(v1411.z, v1401, mad(v1411.w, v1400, v1421));
                                float v1428 = mad(v1411.z, v1402, mad(v1411.w, v1403, v1421));
                                float v1429 = mad(v48.x, v1402, mad(v48.y, v1403, v1404));
                                precise float v1431 = rcp((v74 - v1407.x));
                                bool v1432 = v1411.x == 0.0f;
                                float v1441;
                                if (v1432) {
                                    v1441 = 0.0f;
                                } else {
                                    float4 v1435 = surface2.Load(int3(uint2((1u + pixel.x), pixel.y), 0));
                                    precise float v1438 = rcp((v74 - v1435.x));
                                    precise float v1439 = v1411.x * v1438;
                                    v1441 = v1439;
                                }
                                precise float v1442 = v1411.x * v1431;
                                float v1443 = v1432 ? 0.0f : v1442;
                                float v1444 = -v953;
                                float v1445 = mad(v1441, v1425, v1444);
                                float v1446 = -v952;
                                float v1447 = mad(v1441, v1427, v1446);
                                float v1448 = -v954;
                                float v1449 = mad(v1441, v1406, v1448);
                                float v1450 = mad(v1342.z, 2.0f, -1.0f);
                                float v1451 = mad(v1443, v1426, v1444);
                                float v1452 = mad(v1443, v1428, v1446);
                                float v1454 = mad(v1443, v1429, v1448);
                                float v1455 = mad(v1342.y, 2.0f, -1.0f);
                                float v1460 = f16tof32(v1334.y);
                                float v1461 = f16tof32(v1334.y);
                                float v1462 = v1461 * v1455;
                                float v1468 = max(0.0001f, mad(-v1455, v1455, mad(-v1450, v1450, 1.0f)));
                                float v1470 = rsqrt(max(mad(v1449, v1449, mad(v1447, v1447, (v1445 * v1445))), 1.1754944e-38f));
                                float v1472 = rsqrt(max(mad(v1454, v1454, mad(v1452, v1452, (v1451 * v1451))), 1.1754944e-38f));
                                float v1473 = v1470 * v1449;
                                float v1474 = v1470 * v1447;
                                float v1475 = v1470 * v1445;
                                float v1476 = v1472 * v1452;
                                float v1477 = v1472 * v1454;
                                float v1478 = v1472 * v1451;
                                float v1482 = mad(v1477, v1474, (-(v1476 * v1473)));
                                float v1485 = mad(v1478, v1473, (-(v1477 * v1475)));
                                float v1488 = mad(v1476, v1475, (-(v1478 * v1474)));
                                float v1492 = rsqrt(max(mad(v1488, v1488, mad(v1485, v1485, (v1482 * v1482))), 1.1754944e-38f));
                                float v1493 = v1482 * v1492;
                                float v1494 = v1485 * v1492;
                                float v1495 = v1488 * v1492;
                                float v1499 = rsqrt(mad(v1495, v1495, mad(v1494, v1494, (v1493 * v1493))));
                                precise float v1500 = v1495 * v1499;
                                float v1502 = (v1495 == 0.0f) ? 0.0f : v1500;
                                precise float v1503 = v1493 * v1499;
                                float v1505 = (v1493 == 0.0f) ? 0.0f : v1503;
                                precise float v1506 = v1494 * v1499;
                                float v1508 = (v1494 == 0.0f) ? 0.0f : v1506;
                                bool v1514 = or((1.0f < v1460), (1.0f > v1460));
                                float v1515 = v1461 * v1450;
                                float v1516 = (0.0f <= v1502) ? 1.0f : -1.0f;
                                float v1518 = v1516 * v1508;
                                precise float v1521 = rcp(mad(v1495, v1499, v1516));
                                float v1523 = rsqrt(max(mad(v1502, v1502, mad(v1508, v1508, (v1505 * v1505))), 1.1754944e-38f));
                                precise float v1524 = v1505 * v1521;
                                float v1526 = (v1505 == 0.0f) ? 0.0f : v1524;
                                precise float v1527 = v1521 * v1508;
                                float v1528 = (v1508 == 0.0f) ? 0.0f : v1527;
                                float v1529 = sqrt(v1468);
                                float v1530 = v1526 * v1508;
                                float v1532 = mad(v1526, v1505, -v1516);
                                float v1533 = mad(v1528, v1518, -1.0f);
                                float v1536 = v1516 * v1530;
                                float v1544 = rsqrt(max(mad(v1505, v1505, mad(v1530, v1530, (v1532 * v1532))), 1.1754944e-38f));
                                float v1546 = rsqrt(max(mad(v1518, v1518, mad(v1533, v1533, (v1536 * v1536))), 1.1754944e-38f));
                                float v1551 = v1514 ? v1515 : v1450;
                                float v1556 = v1514 ? v1462 : v1455;
                                float v1561 = mad((v1523 * v1505), v1529, mad((v1546 * v1536), v1556, ((v1544 * v1532) * v1551)));
                                float v1563 = mad((v1523 * v1508), v1529, mad((v1533 * v1546), v1556, ((v1544 * v1530) * v1551)));
                                float v1565 = mad((v1523 * v1502), v1529, mad((v1546 * v1518), v1556, ((v1544 * v1505) * v1551)));
                                float v1569 = rsqrt(max(mad(v1565, v1565, mad(v1563, v1563, (v1561 * v1561))), 1.1754944e-38f));
                                float v1570 = v1561 * v1569;
                                float v1571 = v1563 * v1569;
                                float v1572 = v1565 * v1569;
                                float v1577 = rsqrt(max(mad(v1572, v1572, mad(v1571, v1571, (v1570 * v1570))), 1.1754944e-38f));
                                float v1578 = v1577 * v1570;
                                float v1579 = v1577 * v1571;
                                float v1580 = v1577 * v1572;
                                float v1585 = rsqrt(max(mad(v1580, v1580, mad(v1579, v1579, (v1578 * v1578))), 1.1754944e-38f));
                                v1590 = (v1585 * v1579);
                                v1591 = (v1585 * v1578);
                                v1592 = (v1585 * v1580);
                                v1593 = 0x3f000000u;
                                v1594 = v1380;
                            } else {
                                v1590 = v972;
                                v1591 = v973;
                                v1592 = v974;
                                v1593 = 0u;
                                v1594 = v1380;
                            }
                        } else {
                            v1590 = v972;
                            v1591 = v973;
                            v1592 = v974;
                            v1593 = 0u;
                            v1594 = v1357;
                        }
                        v1597 = v1590;
                        v1598 = v1591;
                        v1599 = v1592;
                        v1600 = v1593;
                        v1601 = v357;
                        v1602 = v358;
                        v1603 = v356;
                        v1604 = v1342.z;
                        v1605 = v1594;
                        v1606 = v1359;
                    }
                    v1608 = v1603;
                    v1609 = v1601;
                    v1610 = v1597;
                    v1611 = v1598;
                    v1612 = v1599;
                    v1613 = v1602;
                    v1614 = v1600;
                    v1615 = v1604;
                    v1616 = v1605;
                    v1617 = v1606;
                } else {
                    v1608 = v356;
                    v1609 = v357;
                    v1610 = v972;
                    v1611 = v973;
                    v1612 = v974;
                    v1613 = v358;
                    v1614 = asuint(v1207);
                    v1615 = v392;
                    v1616 = v1078;
                    v1617 = v1043;
                }
                if (v1208) {
                    v1715 = v1608;
                    v1716 = v1609;
                    v1717 = v1610;
                    v1718 = v1611;
                    v1719 = v1612;
                    v1720 = v1613;
                    v1721 = v1614;
                } else {
                    uint v1619 = 9344u & v930;
                    uint v1668, v1669, v1670, v1671;
                    if (0u == v1619) {
                        float v1623 = asfloat(v1613);
                        float v1626 = f16tof32((v986 >> 16u));
                        float v1628 = asfloat(v1608);
                        float v1630 = asfloat(v1609);
                        uint v1632 = v1201 << 2u;
                        uint v1634 = data128.Load<uint>(444u + v1632);
                        float2 v1637 = data128.Load<float2>(416u + v1632);
                        float v1642 = f16tof32(v1634);
                        precise float v1643 = f16tof32((v1634 >> 16u)) - v1642;
                        float v1645 = v1637.y - v1626;
                        float v1646 = v1616 - v1642;
                        precise float v1647 = rcp(v1643);
                        uint v1648 = asuint(v1647);
                        float v1649 = mad(mad(0.0721f, v1630, mad(0.2125f, v1628, (0.7154f * v1623))), (v1637.x - v1637.y), v1645);
                        uint v1653 = isinf(v1647) ? (0x7fffffffu & v1648) : v1648;
                        float v1657 = (v1646 == 0.0f) ? 0.0f : (asfloat(v1653) * v1646);
                        float v1659 = mad(saturate(v1657), mad(v1649, v1617, (v1626 + -1.0f)), 1.0f);
                        v1668 = asuint((v1659 * v1628));
                        v1669 = asuint((v1659 * v1630));
                        v1670 = asuint((v1659 * v1623));
                        v1671 = asuint(v1659);
                    } else {
                        v1668 = v1608;
                        v1669 = v1609;
                        v1670 = v1613;
                        v1671 = v1619;
                    }
                    bool v1673 = 0u == (8u & v930);
                    uint v1707;
                    if (v1673) {
                        uint v1676 = v1201 << 2u;
                        float2 v1678 = data128.Load<float2>(424u + v1676);
                        uint v1682 = data128.Load<uint>(448u + v1676);
                        float v1687 = f16tof32(v1682);
                        precise float v1688 = f16tof32((v1682 >> 16u)) - v1687;
                        precise float v1690 = rcp(v1688);
                        uint v1691 = asuint(v1690);
                        uint v1694 = isinf(v1690) ? (0x7fffffffu & v1691) : v1691;
                        float v1695 = v1616 - v1687;
                        float v1699 = (v1695 == 0.0f) ? 0.0f : (asfloat(v1694) * v1695);
                        float v1704 = max(0.0f, (v1615 * saturate((saturate(v1699) * mad((v1678.y - v1678.x), v1617, v1678.x)))));
                        v1707 = asuint(v1704);
                    } else {
                        v1707 = v1671;
                    }
                    float v1710 = v1673 ? asfloat(v1707) : (v1615 * v959);
                    v1715 = v1668;
                    v1716 = v1669;
                    v1717 = v1610;
                    v1718 = v1611;
                    v1719 = v1612;
                    v1720 = v1670;
                    v1721 = asuint(v1710);
                }
            }
        } else {
            v1715 = v356;
            v1716 = v357;
            v1717 = v972;
            v1718 = v973;
            v1719 = v974;
            v1720 = v358;
            v1721 = 0u;
        }
        v1724 = v1715;
        v1725 = v1716;
        v1726 = v1717;
        v1727 = v1718;
        v1728 = v1719;
        v1729 = v1720;
        v1730 = v1721;
    }
    bool v1733 = 0.0f < (3.0f * v242.y);
    uint v1735 = v1733 ? 3u : (31u & alphaByte);
    uint v1736 = v259 ? 1u : ((alphaByte >> 7u) & 1u);
    uint v1737 = v259 ? 9u : v1735;
    uint v1741 = (or((0u != v359), (0.02f < v959))) ? 1u : 0u;
    float v2236, v2237, v2238, v2239, v2240, v2241, v2245, v2247;
    float v2248, v2249;
    uint v2242, v2243, v2244, v2246, v2250, v2251, v2252;
    if (v293) {
        bool v1752 = or((0u != (v1737 | v219)), (or((2u == v219), (0u == v1736))));
        bool v1753 = and((or((4u != v219), (!(0.0f < v931)))), v1752);
        // v2157 is reach.z times two factors of 0 to 1, times reach.x. Where the
        // surface faces the view more than that allows, v2163 fails whatever the
        // noise and the nine depths say, so read neither for it.
        float3 reach = records.Load<float3>(1684u + v39);
        float facing = saturate(mad(v703, v699, mad(v701, v697, (v702 * v698))));
        if (and(v1753, facing <= saturate(reach.y * saturate(reach.z * reach.x)))) {
            float v1759 = v53.x + -1.0f;
            float v1760 = v53.y + -1.0f;
            float v1761 = float(asint(pixel.y));
            float v1762 = float(asint((0xfffffffeu + pixel.x)));
            float v1763 = float(asint(pixel.x));
            float v1773 = float(asint((2u + pixel.y)));
            uint v1774 = uint(max(min(v1761, 0.0f), min(max(v1761, 0.0f), v1760)));
            uint v1775 = uint(max(min(v1762, 0.0f), min(max(v1762, 0.0f), v1759)));
            float4 v1776 = surface1.Load(int3(uint2(v1775, v1774), 0));
            float4 v1779 = surface1.Load(int3(pixel, 0));
            float v1781 = float(asint((0xffffffffu + pixel.x)));
            uint v1786 = uint(max(min(v1781, 0.0f), min(max(v1781, 0.0f), v1759)));
            float4 v1787 = surface1.Load(int3(uint2(v1786, v1774), 0));
            float v1790 = float(asint((1u + pixel.x)));
            uint v1795 = uint(max(min(v1790, 0.0f), min(max(v1790, 0.0f), v1759)));
            float4 v1796 = surface1.Load(int3(uint2(v1795, v1774), 0));
            float v1799 = float(asint((2u + pixel.x)));
            uint v1808 = uint(max(min(v1799, 0.0f), min(max(v1799, 0.0f), v1759)));
            uint v1809 = uint(max(min(v1763, 0.0f), min(max(v1763, 0.0f), v1759)));
            float4 v1810 = surface1.Load(int3(uint2(v1808, v1774), 0));
            float v1813 = float(asint((0xfffffffeu + pixel.y)));
            uint v1818 = uint(max(min(v1813, 0.0f), min(max(v1813, 0.0f), v1760)));
            float4 v1819 = surface1.Load(int3(uint2(v1809, v1818), 0));
            float v1822 = float(asint((0xffffffffu + pixel.y)));
            uint v1827 = uint(max(min(v1822, 0.0f), min(max(v1822, 0.0f), v1760)));
            float4 v1828 = surface1.Load(int3(uint2(v1809, v1827), 0));
            float v1831 = float(asint((1u + pixel.y)));
            uint v1840 = uint(max(min(v1831, 0.0f), min(max(v1831, 0.0f), v1760)));
            uint v1841 = uint(max(min(v1773, 0.0f), min(max(v1773, 0.0f), v1760)));
            float4 v1842 = surface1.Load(int3(uint2(v1809, v1840), 0));
            float4 v1844 = surface1.Load(int3(uint2(v1809, v1841), 0));
            uint v1846 = shifts & 12u;
            uint v1847 = 8u + v1846;
            float4 v1848 = data129.Load<float4>(v1847);
            uint v1852 = 24u + v1846;
            float4 v1853 = data129.Load<float4>(v1852);
            precise float v1861 = rcp(((v1776.x * 2.0f) - v1787.x));
            precise float v1862 = (v1776.x * v1787.x) * v1861;
            float v1863 = v1862 - v1779.x;
            precise float v1867 = rcp(((v1810.x * 2.0f) - v1796.x));
            precise float v1868 = (v1796.x * v1810.x) * v1867;
            float v1869 = v1868 - v1779.x;
            precise float v1873 = rcp(((v1819.x * 2.0f) - v1828.x));
            precise float v1874 = (v1819.x * v1828.x) * v1873;
            float v1875 = v1874 - v1779.x;
            precise float v1879 = rcp(((v1844.x * 2.0f) - v1842.x));
            precise float v1880 = (v1842.x * v1844.x) * v1879;
            float v1881 = v1880 - v1779.x;
            float v1887 = mad(mad((v1761 + 0.5f), -2.0f, -0.0f), v53.w, 1.0f);
            precise float v1888 = rcp((v74 - v1779.x));
            float v1889 = mad(((v1763 + 0.5f) * 2.0f), v53.z, -1.0f);
            float v1890 = v1848.w * v1887;
            float v1891 = v1853.z * v1887;
            float v1892 = v48.y * v1887;
            float v1893 = v1848.z * v1889;
            precise float v1896 = v1848.x * v1888;
            float v1898 = (v1848.x == 0.0f) ? 0.0f : v1896;
            float v1901 = v1853.y * v1889;
            float v1902 = v48.x * v1889;
            float v1904 = v1898 * (v1853.x + mad(v1848.z, v1889, v1890));
            float v1905 = v1898 * (v1853.w + mad(v1853.y, v1889, v1891));
            float v1907 = v1898 * (v48.z + mad(v48.x, v1889, v1892));
            float v1966, v1967, v1968;
            if (abs(v1863) < abs(v1869)) {
                float3 v1940 = data129.Load<float3>(v1847);
                float4 v1943 = data129.Load<float4>(v1852);
                precise float v1950 = rcp((v74 - v1787.x));
                float v1951 = mad(((v1781 + 0.5f) * 2.0f), v53.z, -1.0f);
                precise float v1956 = v1940.x * v1950;
                float v1958 = (v1940.x == 0.0f) ? 0.0f : v1956;
                float v1961 = -v1958;
                v1966 = mad((v1943.x + mad(v1940.z, v1951, v1890)), v1961, v1904);
                v1967 = mad((v1943.w + mad(v1943.y, v1951, v1891)), v1961, v1905);
                v1968 = mad((v48.z + mad(v48.x, v1951, v1892)), v1961, v1907);
            } else {
                float3 v1912 = data129.Load<float3>(v1847);
                float4 v1915 = data129.Load<float4>(v1852);
                precise float v1922 = rcp((v74 - v1796.x));
                float v1923 = mad(((v1790 + 0.5f) * 2.0f), v53.z, -1.0f);
                precise float v1928 = v1912.x * v1922;
                float v1930 = (v1912.x == 0.0f) ? 0.0f : v1928;
                v1966 = mad(v1930, (v1915.x + mad(v1912.z, v1923, v1890)), -v1904);
                v1967 = mad(v1930, (v1915.w + mad(v1915.y, v1923, v1891)), -v1905);
                v1968 = mad(v1930, (v48.z + mad(v48.x, v1923, v1892)), -v1907);
            }
            bool v1975 = asfloat((0x7fffffffu & asuint(v1875))) < asfloat((0x7fffffffu & asuint(v1881)));
            float v2031, v2032, v2033;
            if (v1975) {
                float4 v2005 = data129.Load<float4>(v1847);
                float4 v2008 = data129.Load<float4>(v1852);
                precise float v2015 = rcp((v74 - v1828.x));
                float v2016 = mad((-2.0f * (0.5f + v1822)), v53.w, 1.0f);
                precise float v2020 = v2005.x * v2015;
                float v2022 = (v2005.x == 0.0f) ? 0.0f : v2020;
                float v2026 = -v2022;
                v2031 = mad(v2026, (v2008.x + mad(v2005.w, v2016, v1893)), v1904);
                v2032 = mad(v2026, (v48.z + mad(v48.y, v2016, v1902)), v1907);
                v2033 = mad(v2026, (v2008.w + mad(v2008.z, v2016, v1901)), v1905);
            } else {
                float4 v1977 = data129.Load<float4>(v1847);
                float4 v1980 = data129.Load<float4>(v1852);
                precise float v1987 = rcp((v74 - v1842.x));
                float v1988 = mad((-2.0f * (0.5f + v1831)), v53.w, 1.0f);
                precise float v1992 = v1977.x * v1987;
                float v1994 = (v1977.x == 0.0f) ? 0.0f : v1992;
                v2031 = mad(v1994, (v1980.x + mad(v1977.w, v1988, v1893)), -v1904);
                v2032 = mad(v1994, (v48.z + mad(v48.y, v1988, v1902)), -v1907);
                v2033 = mad(v1994, (v1980.w + mad(v1980.z, v1988, v1901)), -v1905);
            }
            float v2040 = asfloat(v1729);
            float v2044 = asfloat(v1724);
            float v2046 = -0.08f + max(max(v853, v854), v855);
            float v2047 = asfloat(v1725);
            float v2048 = mad(0.0721f, v2047, mad(0.2125f, v2044, (0.7154f * v2040)));
            uint v2050 = (shifts >> 2u) & 12u;
            float2 v2052 = data130.Load<float2>(160u + v2050);
            float3 v2056 = data130.Load<float3>(172u + v2050);
            uint v2061 = (shifts >> 28u) & 12u;
            float v2063 = records.Load<float>(1544u + v2061);
            float4 v2066 = records.Load<float4>(1684u + v2061);
            float4 v2072 = records.Load<float4>(1700u + v2061);
            float2 v2078 = records.Load<float2>(1716u + v2061);
            float v2084 = mad((v2056.z - v2056.y), saturate((v2056.x * v958)), v2056.y);
            float v2094 = v2078.x * mad((-(v2063 * (v2052.y * v2084))), v2072.w, v957);
            float v2095 = v2078.x * mad((-(v2063 * (v2052.x * v2084))), v2072.w, v956);
            float v2097 = mad(v2032, v1967, (-(v2033 * v1968)));
            float4 v2098 = surface4.SampleLevel(samp3, float3(v2095, v2094, 0.0f), 0.0f);
            float v2102 = mad(v2031, v1968, (-(v2032 * v1966)));
            float v2106 = mad(v2033, v1966, (-(v2031 * v1967)));
            precise float v2107 = v2072.z - v2072.y;
            precise float v2109 = rcp(v2107);
            uint v2110 = asuint(v2109);
            float v2113 = rsqrt(max(mad(v2106, v2106, mad(v2097, v2097, (v2102 * v2102))), 1.1754944e-38f));
            uint v2116 = isinf(v2109) ? (0x7fffffffu & v2110) : v2110;
            float v2118 = v2113 * v2097;
            float v2119 = v2113 * v2102;
            float v2120 = v2106 * v2113;
            float v2121 = v2048 - v2072.y;
            float v2129 = (v2121 == 0.0f) ? 0.0f : (asfloat(v2116) * v2121);
            float v2133 = mad((v2072.x + -1.0f), saturate(v2129), 1.0f);
            float v2137 = rsqrt(max(mad(v2120, v2120, mad(v2119, v2119, (v2118 * v2118))), 1.1754944e-38f));
            float v2141 = v2137 * -v2120;
            float v2143 = v2137 * -v2119;
            float v2146 = mad(v2098.x, 2.0f, -1.0f);
            float v2147 = mad(v2078.y, v2146, (v2133 * mad((1.0f - v2066.w), saturate((2.7027028f * v2046)), v2066.w)));
            float v2152 = v2137 * -v2118;
            float v2157 = saturate((((v2066.z * saturate(v2147)) * saturate(v2141)) * v2066.x));
            float v2159 = saturate(mad(v2141, v699, mad(v2152, v697, (v2143 * v698))));
            bool v2163 = facing <= saturate((v2066.y * v2157));
            float v2189, v2190, v2191, v2192, v2193;
            if (and(v2163, (v2159 <= v2157))) {
                float v2168 = v698 - v2143;
                float v2172 = (v2157 < v2159) ? 0.0f : 1.0f;
                float v2174 = records.Load<float>(1724u + v2061);
                float v2176 = v2174 * (v2098.x * v2098.x);
                float v2177 = mad(v2176, v2168, v2143);
                float v2178 = mad(v2176, (v697 - v2152), v2152);
                float v2179 = mad(v2176, (v699 - v2141), v2141);
                float v2184 = rsqrt(max(mad(v2179, v2179, mad(v2178, v2178, (v2177 * v2177))), 1.1754944e-38f));
                v2189 = v2168;
                v2190 = v2172;
                v2191 = (v2178 * v2184);
                v2192 = (v2179 * v2184);
                v2193 = (v2177 * v2184);
            } else {
                v2189 = v698;
                v2190 = 0.0f;
                v2191 = 0.0f;
                v2192 = 0.0f;
                v2193 = 0.0f;
            }
            if (0.0f < v2190) {
                float v2202 = mad(v2190, (v2193 - v702), v702);
                float v2204 = mad(v2190, (v2191 - v701), v701);
                float v2205 = 1.0f - v854;
                float v2208 = mad(v2190, (v2192 - v703), v703);
                float v2209 = -v2190;
                float v2210 = asfloat(v1730);
                float v2211 = mad(v2209, v2210, v2210);
                uint v2212 = asuint(v2211);
                float v2222 = rsqrt(max(mad(v2208, v2208, mad(v2204, v2204, (v2202 * v2202))), 1.1754944e-38f));
                uint v2231 = (or((1u == ((v930 >> 12u) & 1u)), (1.0f <= v2190))) ? 0u : v1737;
                v2236 = mad(v2190, v242.w, v367);
                v2237 = mad(v2190, (1.0f - v853), v853);
                v2238 = mad(v2190, v2205, v854);
                v2239 = mad(v2190, (1.0f - v855), v855);
                v2240 = v2211;
                v2241 = mad(v2190, (1.0f - normalData.x), normalData.x);
                v2242 = asuint(mad(v2209, v2044, v2044));
                v2243 = asuint(mad(v2209, v2047, v2047));
                v2244 = asuint(mad(v2209, v2040, v2040));
                v2245 = v2205;
                v2246 = v2212;
                v2247 = (v2222 * v2202);
                v2248 = (v2222 * v2204);
                v2249 = (v2222 * v2208);
                v2250 = v2231;
                v2251 = 1u;
                v2252 = 1u;
            } else {
                v2236 = v367;
                v2237 = v853;
                v2238 = v854;
                v2239 = v855;
                v2240 = v959;
                v2241 = normalData.x;
                v2242 = v1724;
                v2243 = v1725;
                v2244 = v1729;
                v2245 = v2189;
                v2246 = v1730;
                v2247 = v702;
                v2248 = v701;
                v2249 = v703;
                v2250 = v1737;
                v2251 = 0u;
                v2252 = v1741;
            }
        } else {
            v2236 = v367;
            v2237 = v853;
            v2238 = v854;
            v2239 = v855;
            v2240 = v959;
            v2241 = normalData.x;
            v2242 = v1724;
            v2243 = v1725;
            v2244 = v1729;
            v2245 = v698;
            v2246 = v1730;
            v2247 = v702;
            v2248 = v701;
            v2249 = v703;
            v2250 = v1737;
            v2251 = 0u;
            v2252 = v1741;
        }
    } else {
        v2236 = v367;
        v2237 = v853;
        v2238 = v854;
        v2239 = v855;
        v2240 = v959;
        v2241 = normalData.x;
        v2242 = v1724;
        v2243 = v1725;
        v2244 = v1729;
        v2245 = v698;
        v2246 = v1730;
        v2247 = v702;
        v2248 = v701;
        v2249 = v703;
        v2250 = v1737;
        v2251 = 0u;
        v2252 = v1741;
    }
    if (or((0u != v2252), (or(v1733, v259)))) {
        float3 color = toSRGB(asfloat(uint3(v2242, v2244, v2243)));
        uint tag = (96u & alphaByte) | (v1736 != 0 ? 128u : 0u) | v2250;
        gbuffer3[pixel] = float4(color, 0.003921569f * float(tag));
    }
    bool v2292 = or((0u != v2251), (or(v409, v259)));
    bool v2293 = or(v429, v2292);
    uint v3712;
    if (v2293) {
        uint packed = packNormal(float3(v2248, v2247, v2249));
        float invLength;
        float3 quantized = quantizedNormal(packed, invLength);
        float v2336;
        uint v2337, v2338, v2339;
        if (v429) {
            v2336 = v687;
            v2337 = v688;
            v2338 = v689;
            v2339 = v690;
        } else {
            float4 v2326 = gbuffer1[pixel];
            v2336 = v2326.y;
            v2337 = asuint(v2326.z);
            v2338 = asuint(v2326.w);
            v2339 = asuint(v2326.x);
        }
        uint v2350 = asuint(v714);
        uint v2393 = 5u & v930;
        bool v2394 = 5u == v2393;
        float v2615, v2617, v2618, v2622, v2625, v2626;
        uint v2614, v2616, v2619, v2620, v2621, v2623, v2624;
        if (v2394) {
            uint v2490;
            if (v2292) {
                float v2403 = asfloat(v2339);
                float v2405 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
                float v2407 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                uint v2409 = uint(mad(v2403, 3.9843748f, 0.003921569f));
                precise float v2410 = rcp((v2405 + quantized.z));
                precise float v2413 = rcp((v2407 + normal.z));
                bool v2415 = 1u == (1u & v2409);
                precise float v2416 = v2410 * quantized.y;
                float v2418 = (quantized.y == 0.0f) ? 0.0f : v2416;
                precise float v2421 = v2413 * normal.y;
                float v2423 = (normal.y == 0.0f) ? 0.0f : v2421;
                float v2424 = v2418 * quantized.x;
                float v2427 = 0.70710677f * saturate((4.047619f * mad(-0.2509804f, float(v2409), v2403)));
                float v2430 = v2423 * normal.x;
                float v2434 = v2405 * quantized.x;
                float v2435 = sqrt(mad(-v2427, v2427, 1.0f));
                float v2436 = v2415 ? v2435 : v2427;
                float v2438 = v2407 * normal.x;
                float v2440 = v2415 ? v2427 : v2435;
                float v2441 = mad(mad(v2423, normal.y, -v2407), v2440, ((v2436 * v2407) * v2430));
                float v2447 = mad(v2440, normal.y, (v2436 * v2438));
                float v2449 = mad(v2430, v2440, (mad((v2438 * normal.x), v2413, -1.0f) * v2436));
                float v2454 = 1.4142135f * mad(v2447, quantized.y, mad(v2449, v2424, (v2441 * mad(v2418, quantized.y, -v2405))));
                float v2458 = mad(v2447, v2434, mad(v2449, mad((v2434 * quantized.x), v2410, -1.0f), (v2441 * (v2424 * v2405))));
                float v2468 = 0.015873017f * float(asint(asuint(int((63.0f * min(max(v2454, -1.0f), 1.0f))))));
                uint v2469 = asuint(int((63.0f * min(max((1.4142135f * v2458), -1.0f), 1.0f))));
                float v2471 = 0.015873017f * float(asint(v2469));
                bool v2473 = 0.0f > (v2471 * v2468);
                uint v2474 = v2473 ? 0u : 2u;
                uint v2475 = v2473 ? 2u : 0u;
                uint v2476 = (1u == ((v2409 >> 1u) & 1u)) ? v2474 : v2475;
                float v2477 = abs(v2468);
                float v2478 = abs(v2471);
                bool v2483 = (v2477 < v2478) ? (!v2473) : v2473;
                uint v2484 = v2483 ? 1u : 0u;
                v2490 = asuint(mad(0.2509804f, float((v2484 | v2476)), (0.24705882f * min(v2477, v2478))));
            } else {
                v2490 = v2339;
            }
            float v2492 = (0.0f <= quantized.z) ? 1.0f : -1.0f;
            float v2494 = v2492 * quantized.x;
            precise float v2495 = rcp((v2492 + quantized.z));
            precise float v2497 = v2495 * quantized.y;
            float v2499 = (quantized.y == 0.0f) ? 0.0f : v2497;
            float v2500 = mad((v2494 * quantized.x), v2495, -1.0f);
            float v2501 = v2499 * quantized.x;
            float v2503 = mad(v2499, quantized.y, -v2492);
            float v2504 = v2501 * v2492;
            float v2602, v2604, v2605, v2610, v2611, v2612;
            uint v2601, v2603, v2606, v2607, v2608, v2609;
            if (v429) {
                float v2583 = mad(v718, v2494, mad(v714, v2500, (v716 * v2504)));
                float v2586 = mad(v718, quantized.y, mad(v714, v2501, (v716 * v2503)));
                float v2592 = (v2583 - v2586) * 0.5f;
                float v2594 = (abs(v2583) + mad(v718, quantized.z, mad(v714, quantized.x, (v716 * quantized.y)))) + abs(v2586);
                precise float v2595 = rcp(v2594);
                v2601 = v2337;
                v2602 = quantized.y;
                v2603 = v2338;
                v2604 = normal.y;
                v2605 = normal.x;
                v2606 = asuint(mad(v2592, v2595, 0.5f));
                v2607 = asuint(mad(((v2586 + v2583) * 0.5f), v2595, 0.5f));
                v2608 = asuint(v2583);
                v2609 = v2350;
                v2610 = v716;
                v2611 = v718;
                v2612 = v2592;
            } else {
                float v2507 = mad(asfloat(v2337), 2.0f, -1.0f);
                float v2509 = mad(asfloat(v2338), 2.0f, -1.0f);
                float v2512 = (v2509 + v2507) * 0.5f;
                float v2514 = (v2507 - v2509) * 0.5f;
                float v2519 = (and((0.0f <= normal.z), v2292)) ? 1.0f : -1.0f;
                float v2521 = v2519 * normal.x;
                float v2523 = (1.0f - abs(v2512)) - abs(v2514);
                precise float v2525 = rcp((v2519 + normal.z));
                float v2529 = rsqrt(max(mad(v2523, v2523, mad(v2512, v2512, (v2514 * v2514))), 1.1754944e-38f));
                precise float v2530 = v2525 * normal.y;
                float v2532 = (normal.y == 0.0f) ? 0.0f : v2530;
                float v2533 = mad((v2521 * normal.x), v2525, -1.0f);
                uint v2534 = asuint(v2533);
                float v2537 = v2532 * normal.x;
                float v2538 = v2529 * v2523;
                float v2539 = v2529 * v2512;
                float v2540 = v2529 * v2514;
                float v2548 = mad((v2539 * v2519), v2537, mad(mad(v2532, normal.y, -v2519), v2540, (v2538 * normal.y)));
                float v2549 = mad(v2533, v2539, mad(v2537, v2540, (v2538 * normal.x)));
                float v2550 = mad(v2538, normal.z, mad(v2539, v2521, (v2540 * normal.y)));
                float v2557 = mad(v2550, v2494, mad(v2549, v2500, (v2548 * v2504)));
                float v2558 = mad(v2550, quantized.z, mad(v2549, quantized.x, (v2548 * quantized.y)));
                float v2560 = mad(v2550, quantized.y, mad(v2549, v2501, (v2548 * v2503)));
                float v2565 = (v2560 + v2557) * 0.5f;
                float v2567 = (v2557 - v2560) * 0.5f;
                precise float v2571 = rcp(((abs(v2557) + v2558) + abs(v2560)));
                v2601 = asuint(v2567);
                v2602 = v2571;
                v2603 = asuint(v2560);
                v2604 = v2565;
                v2605 = v2549;
                v2606 = asuint(mad(v2567, v2571, 0.5f));
                v2607 = asuint(mad(v2565, v2571, 0.5f));
                v2608 = asuint(v2558);
                v2609 = v2534;
                v2610 = v2537;
                v2611 = v2521;
                v2612 = v2500;
            }
            v2614 = v2601;
            v2615 = v2602;
            v2616 = v2603;
            v2617 = v2604;
            v2618 = v2605;
            v2619 = v2490;
            v2620 = v2606;
            v2621 = v2607;
            v2622 = v2612;
            v2623 = v2608;
            v2624 = v2609;
            v2625 = v2610;
            v2626 = v2611;
        } else {
            uint v2396 = v429 ? 0xffffffffu : 0u;
            v2614 = v2337;
            v2615 = quantized.y;
            v2616 = v2338;
            v2617 = normal.y;
            v2618 = normal.x;
            v2619 = v2339;
            v2620 = v2393;
            v2621 = asuint(invLength);
            v2622 = v2245;
            v2623 = v2396;
            v2624 = v2350;
            v2625 = v716;
            v2626 = v718;
        }
        float v3701;
        uint v3700, v3702, v3703, v3704;
        if (v2394) {
            v3700 = v324;
            v3701 = v2336;
            v3702 = v2619;
            v3703 = v2620;
            v3704 = v2621;
        } else {
            bool v2629 = 12u == (12u & v930);
            float v2738, v2739, v2740, v2741, v2742, v2744, v2745, v2747;
            uint v2743, v2746, v2748, v2749;
            if (v2629) {
                float v2725, v2726, v2727, v2728, v2729, v2731, v2732, v2734;
                uint v2730, v2733, v2735, v2736;
                if (v2292) {
                    float v2636 = 0.70710677f * asfloat(v2619);
                    bool v2638 = 0.0f <= quantized.z;
                    uint v2641 = uint(mad(v2336, 1.9921874f, 0.003921569f));
                    float v2642 = (0.0f <= normal.z) ? 1.0f : -1.0f;
                    uint v2644 = v2638 ? 0x3f800000u : 0xbf800000u;
                    float v2645 = sqrt(mad(-v2636, v2636, 1.0f));
                    float v2647 = v2642 * v2618;
                    float v2648 = v2638 ? 1.0f : -1.0f;
                    precise float v2650 = rcp((v2642 + normal.z));
                    bool v2651 = 1u == (1u & v2641);
                    precise float v2653 = rcp((v2648 + quantized.z));
                    float v2654 = v2648 * quantized.x;
                    precise float v2655 = v2650 * v2617;
                    float v2657 = (v2617 == 0.0f) ? 0.0f : v2655;
                    float v2659 = v2651 ? v2645 : v2636;
                    precise float v2661 = v2653 * v2615;
                    float v2665 = (or((v2653 == 0.0f), (v2615 == 0.0f))) ? 0.0f : v2661;
                    float v2666 = v2657 * v2618;
                    float v2671 = v2665 * quantized.x;
                    uint v2672 = asuint(v2671);
                    float v2676 = v2651 ? v2636 : v2645;
                    float v2677 = mad(v2666, v2676, (mad((v2647 * v2618), v2650, -1.0f) * v2659));
                    float v2678 = mad(mad(v2657, v2617, -v2642), v2676, ((v2659 * v2642) * v2666));
                    float v2684 = mad(v2676, v2617, (v2659 * v2647));
                    float v2689 = mad(v2684, v2654, mad(v2677, mad((v2654 * quantized.x), v2653, -1.0f), (v2678 * (v2671 * v2648))));
                    float v2691 = 1.4142135f * mad(v2684, v2615, mad(v2677, v2671, (v2678 * mad(v2665, v2615, -v2648))));
                    uint v2700 = asuint(mad(saturate((2.007874f * mad(-0.5019608f, float(v2641), v2336))), 2.0f, -1.0f));
                    uint v2704 = asuint(int((127.0f * min(max((1.4142135f * v2689), -1.0f), 1.0f))));
                    float v2707 = 0.007874016f * float(asint(asuint(int((127.0f * min(max(v2691, -1.0f), 1.0f))))));
                    float v2708 = 0.007874016f * float(asint(v2704));
                    float v2709 = v2708 * v2707;
                    float v2710 = abs(v2707);
                    float v2711 = abs(v2708);
                    bool v2712 = v2710 < v2711;
                    bool v2715 = 0.0f > v2709;
                    uint v2717 = v2715 ? (v2700 ^ 0x80000000u) : v2700;
                    bool v2719 = v2715 ? (!v2712) : v2712;
                    float v2720 = v2719 ? 1.0f : 0.0f;
                    v2725 = mad(0.5019608f, v2720, mad(0.24901961f, asfloat(v2717), 0.24901961f));
                    v2726 = v2707;
                    v2727 = v2708;
                    v2728 = v2709;
                    v2729 = v2677;
                    v2730 = asuint(min(v2710, v2711));
                    v2731 = v2720;
                    v2732 = v2684;
                    v2733 = v2641;
                    v2734 = v2654;
                    v2735 = v2644;
                    v2736 = v2672;
                } else {
                    v2725 = v2336;
                    v2726 = v2615;
                    v2727 = v2617;
                    v2728 = v2618;
                    v2729 = normal.z;
                    v2730 = v2619;
                    v2731 = quantized.x;
                    v2732 = quantized.z;
                    v2733 = v2621;
                    v2734 = v2622;
                    v2735 = v2623;
                    v2736 = v2624;
                }
                v2738 = v2725;
                v2739 = v2726;
                v2740 = v2727;
                v2741 = v2728;
                v2742 = v2729;
                v2743 = v2730;
                v2744 = v2731;
                v2745 = v2732;
                v2746 = v2733;
                v2747 = v2734;
                v2748 = v2735;
                v2749 = v2736;
            } else {
                v2738 = v2336;
                v2739 = v2615;
                v2740 = v2617;
                v2741 = v2618;
                v2742 = normal.z;
                v2743 = v2619;
                v2744 = quantized.x;
                v2745 = quantized.z;
                v2746 = v2621;
                v2747 = v2622;
                v2748 = v2623;
                v2749 = v2624;
            }
            float v3695;
            uint v3693, v3694, v3696, v3697;
            if (v2629) {
                v3693 = v324;
                v3694 = v2614;
                v3695 = v2738;
                v3696 = v2616;
                v3697 = v2743;
            } else {
                uint v2751 = 4u & v930;
                bool v2752 = 0u == v2751;
                float v3583, v3584, v3586, v3587, v3589, v3590;
                uint v3582, v3585, v3588, v3591;
                if (v2752) {
                    uint v2755 = 32832u & v930;
                    bool v2756 = 32832u == v2755;
                    float v2871, v2874, v2875;
                    uint v2869, v2870, v2872, v2873;
                    if (v2756) {
                        float v2863, v2866, v2867;
                        uint v2861, v2862, v2864, v2865;
                        if (v2292) {
                            bool v2762 = 0.0f <= v2742;
                            float v2763 = asfloat(v324);
                            float v2765 = (0.0f <= v2745) ? 1.0f : -1.0f;
                            uint v2767 = uint(mad(v2763, 7.9687495f, 0.003921569f));
                            precise float v2768 = rcp((v2765 + v2745));
                            bool v2770 = 1u == (1u & v2767);
                            precise float v2773 = v2768 * v2739;
                            float v2777 = (or((v2768 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v2773;
                            float v2781 = v2777 * v2744;
                            float v2783 = mad(v2777, v2739, -v2765);
                            float v2786 = v2781 * v2765;
                            float v2787 = v2765 * v2744;
                            float v2788 = 0.70710677f * saturate((8.225806f * mad(-0.1254902f, float(v2767), v2763)));
                            uint v2789 = asuint(v2788);
                            uint v2793 = asuint(sqrt(mad(-v2788, v2788, 1.0f)));
                            uint v2794 = v2770 ? v2789 : v2793;
                            uint v2795 = v2770 ? v2793 : v2789;
                            uint v2798 = (1u == ((v2767 >> 1u) & 1u)) ? (v2794 ^ 0x80000000u) : v2794;
                            uint v2800 = (1u == ((v2767 >> 2u) & 1u)) ? (v2795 ^ 0x80000000u) : v2795;
                            float v2801 = v2762 ? 1.0f : -1.0f;
                            float v2803 = v2801 * v2741;
                            precise float v2804 = rcp((v2801 + v2742));
                            float v2805 = asfloat(v2800);
                            float v2808 = asfloat(v2798);
                            float v2809 = mad(v2808, v2740, (v2805 * v2803));
                            precise float v2810 = v2804 * v2740;
                            float v2812 = (v2740 == 0.0f) ? 0.0f : v2810;
                            float v2817 = v2812 * v2741;
                            float v2820 = mad(v2817, v2808, (mad((v2803 * v2741), v2804, -1.0f) * v2805));
                            float v2821 = mad(mad(v2812, v2740, -v2801), v2808, ((v2805 * v2801) * v2817));
                            float v2833 = 1.4142135f * mad(v2809, v2787, mad(v2820, mad((v2787 * v2744), v2768, -1.0f), (v2821 * v2786)));
                            float v2834 = 31.0f * min(max((1.4142135f * mad(v2809, v2739, mad(v2820, v2781, (v2821 * v2783)))), -1.0f), 1.0f);
                            float v2841 = 0.032258064f * float(asint(asuint(int(v2834))));
                            float v2844 = 0.032258064f * float(asint(asuint(int((31.0f * min(max(v2833, -1.0f), 1.0f))))));
                            uint v2845 = (0.0f > v2841) ? 2u : 0u;
                            float v2846 = abs(v2841);
                            float v2847 = abs(v2844);
                            uint v2851 = (v2846 < v2847) ? 1u : 0u;
                            uint v2852 = (0.0f > v2844) ? 4u : 0u;
                            float v2856 = float(((v2845 | v2851) | v2852));
                            v2861 = asuint(mad(0.1254902f, v2856, (0.12156863f * min(v2846, v2847))));
                            v2862 = asuint(v2856);
                            v2863 = v2841;
                            v2864 = v2845;
                            v2865 = v2798;
                            v2866 = v2809;
                            v2867 = v2804;
                        } else {
                            v2861 = v324;
                            v2862 = v2746;
                            v2863 = v2747;
                            v2864 = v2748;
                            v2865 = v2749;
                            v2866 = v2625;
                            v2867 = v2626;
                        }
                        v2869 = v2861;
                        v2870 = v2862;
                        v2871 = v2863;
                        v2872 = v2864;
                        v2873 = v2865;
                        v2874 = v2866;
                        v2875 = v2867;
                    } else {
                        v2869 = v2755;
                        v2870 = v2746;
                        v2871 = v2747;
                        v2872 = v2748;
                        v2873 = v2749;
                        v2874 = v2625;
                        v2875 = v2626;
                    }
                    float v3572, v3573, v3575, v3576, v3578, v3579;
                    uint v3571, v3574, v3577, v3580;
                    if (v2756) {
                        v3571 = v2614;
                        v3572 = v2738;
                        v3573 = v2739;
                        v3574 = v2616;
                        v3575 = v2741;
                        v3576 = v2742;
                        v3577 = v2743;
                        v3578 = v2744;
                        v3579 = v2745;
                        v3580 = v2869;
                    } else {
                        uint v2877 = 0x10001u & v930;
                        bool v2878 = 0x10001u == v2877;
                        float v3002, v3005, v3006;
                        uint v3000, v3001, v3003, v3004;
                        if (v2878) {
                            float v2882 = (0.0f <= v2745) ? 1.0f : -1.0f;
                            float v2884 = v2882 * v2744;
                            precise float v2885 = rcp((v2882 + v2745));
                            precise float v2887 = v2885 * v2739;
                            float v2891 = (or((v2885 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v2887;
                            float v2892 = mad((v2884 * v2744), v2885, -1.0f);
                            float v2893 = v2891 * v2744;
                            float v2895 = mad(v2891, v2739, -v2882);
                            float v2896 = v2893 * v2882;
                            float v2994, v2997, v2998;
                            uint v2992, v2993, v2995, v2996;
                            if (0xffffffffu != v2872) {
                                float v2925 = mad(asfloat(v2614), 2.0f, -1.0f);
                                float v2927 = mad(asfloat(v2616), 2.0f, -1.0f);
                                float v2930 = (v2927 + v2925) * 0.5f;
                                float v2932 = (v2925 - v2927) * 0.5f;
                                float v2936 = (0.0f <= v2742) ? 1.0f : -1.0f;
                                float v2938 = v2936 * v2741;
                                float v2940 = (1.0f - abs(v2930)) - abs(v2932);
                                precise float v2942 = rcp((v2936 + v2742));
                                float v2946 = rsqrt(max(mad(v2940, v2940, mad(v2930, v2930, (v2932 * v2932))), 1.1754944e-38f));
                                precise float v2947 = v2942 * v2740;
                                float v2949 = (v2740 == 0.0f) ? 0.0f : v2947;
                                float v2950 = mad((v2938 * v2741), v2942, -1.0f);
                                float v2953 = v2949 * v2741;
                                float v2954 = v2946 * v2940;
                                float v2955 = v2946 * v2930;
                                float v2956 = v2946 * v2932;
                                float v2959 = v2955 * v2936;
                                float v2963 = mad(v2959, v2953, mad(mad(v2949, v2740, -v2936), v2956, (v2954 * v2740)));
                                float v2966 = mad(v2950, v2955, mad(v2953, v2956, (v2954 * v2741)));
                                float v2970 = mad(v2954, v2742, mad(v2955, v2938, (v2956 * v2740)));
                                float v2974 = mad(v2970, v2884, mad(v2966, v2892, (v2963 * v2896)));
                                float v2977 = mad(v2970, v2739, mad(v2966, v2893, (v2963 * v2895)));
                                float v2981 = (v2974 - v2977) * 0.5f;
                                float v2983 = (abs(v2974) + mad(v2970, v2745, mad(v2966, v2744, (v2963 * v2739)))) + abs(v2977);
                                precise float v2984 = rcp(v2983);
                                v2992 = asuint(mad(((v2977 + v2974) * 0.5f), v2984, 0.5f));
                                v2993 = asuint(mad(v2981, v2984, 0.5f));
                                v2994 = v2981;
                                v2995 = asuint(v2974);
                                v2996 = asuint(v2963);
                                v2997 = v2959;
                                v2998 = v2950;
                            } else {
                                float v2902 = asfloat(v2873);
                                float v2906 = mad(v2875, v2884, mad(v2902, v2892, (v2874 * v2896)));
                                float v2909 = mad(v2875, v2739, mad(v2902, v2893, (v2874 * v2895)));
                                float v2913 = (v2906 - v2909) * 0.5f;
                                float v2915 = (abs(v2906) + mad(v2875, v2745, mad(v2902, v2744, (v2874 * v2739)))) + abs(v2909);
                                precise float v2916 = rcp(v2915);
                                v2992 = asuint(mad(((v2909 + v2906) * 0.5f), v2916, 0.5f));
                                v2993 = asuint(mad(v2913, v2916, 0.5f));
                                v2994 = v2913;
                                v2995 = asuint(v2906);
                                v2996 = v2873;
                                v2997 = v2874;
                                v2998 = v2875;
                            }
                            v3000 = v2992;
                            v3001 = v2993;
                            v3002 = v2994;
                            v3003 = v2995;
                            v3004 = v2996;
                            v3005 = v2997;
                            v3006 = v2998;
                        } else {
                            v3000 = v2877;
                            v3001 = v2870;
                            v3002 = v2871;
                            v3003 = v2872;
                            v3004 = v2873;
                            v3005 = v2874;
                            v3006 = v2875;
                        }
                        float v3560, v3561, v3562, v3563, v3565, v3566;
                        uint v3564, v3567, v3568;
                        if (v2878) {
                            v3560 = v2738;
                            v3561 = v2739;
                            v3562 = v2741;
                            v3563 = v2742;
                            v3564 = v2743;
                            v3565 = v2744;
                            v3566 = v2745;
                            v3567 = v3000;
                            v3568 = v3001;
                        } else {
                            uint v3008 = 32768u & v930;
                            bool v3009 = 0u == v3008;
                            float v3452;
                            uint v3450, v3451, v3453;
                            if (v3009) {
                                uint v3012 = 128u & v930;
                                bool v3013 = 0u == v3012;
                                float v3336;
                                uint v3334, v3335, v3337;
                                if (v3013) {
                                    uint v3016 = 3u & v930;
                                    bool v3017 = 3u == v3016;
                                    float v3140, v3143, v3144;
                                    uint v3138, v3139, v3141, v3142;
                                    if (v3017) {
                                        float v3021 = (0.0f <= v2745) ? 1.0f : -1.0f;
                                        float v3023 = v3021 * v2744;
                                        precise float v3024 = rcp((v3021 + v2745));
                                        precise float v3026 = v3024 * v2739;
                                        float v3030 = (or((v3024 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v3026;
                                        float v3031 = mad((v3023 * v2744), v3024, -1.0f);
                                        float v3032 = v3030 * v2744;
                                        float v3034 = mad(v3030, v2739, -v3021);
                                        float v3035 = v3032 * v3021;
                                        float v3135, v3136;
                                        uint v3131, v3132, v3133, v3134;
                                        if (0xffffffffu != v3003) {
                                            float v3064 = mad(asfloat(v2614), 2.0f, -1.0f);
                                            float v3066 = mad(asfloat(v2616), 2.0f, -1.0f);
                                            float v3069 = (v3066 + v3064) * 0.5f;
                                            float v3071 = (v3064 - v3066) * 0.5f;
                                            float v3075 = (0.0f <= v2742) ? 1.0f : -1.0f;
                                            float v3077 = v3075 * v2741;
                                            float v3079 = (1.0f - abs(v3069)) - abs(v3071);
                                            precise float v3081 = rcp((v3075 + v2742));
                                            float v3085 = rsqrt(max(mad(v3079, v3079, mad(v3069, v3069, (v3071 * v3071))), 1.1754944e-38f));
                                            precise float v3086 = v3081 * v2740;
                                            float v3088 = (v2740 == 0.0f) ? 0.0f : v3086;
                                            float v3089 = mad((v3077 * v2741), v3081, -1.0f);
                                            float v3092 = v3088 * v2741;
                                            float v3093 = v3085 * v3079;
                                            float v3094 = v3085 * v3069;
                                            float v3095 = v3085 * v3071;
                                            float v3098 = v3094 * v3075;
                                            float v3102 = mad(v3098, v3092, mad(mad(v3088, v2740, -v3075), v3095, (v3093 * v2740)));
                                            float v3105 = mad(v3089, v3094, mad(v3092, v3095, (v3093 * v2741)));
                                            float v3109 = mad(v3093, v2742, mad(v3094, v3077, (v3095 * v2740)));
                                            float v3113 = mad(v3109, v3023, mad(v3105, v3031, (v3102 * v3035)));
                                            float v3116 = mad(v3109, v2739, mad(v3105, v3032, (v3102 * v3034)));
                                            float v3122 = (abs(v3113) + mad(v3109, v2745, mad(v3105, v2744, (v3102 * v2739)))) + abs(v3116);
                                            precise float v3123 = rcp(v3122);
                                            v3131 = asuint(mad(((v3116 + v3113) * 0.5f), v3123, 0.5f));
                                            v3132 = asuint(mad(((v3113 - v3116) * 0.5f), v3123, 0.5f));
                                            v3133 = asuint(v3113);
                                            v3134 = asuint(v3102);
                                            v3135 = v3098;
                                            v3136 = v3089;
                                        } else {
                                            float v3041 = asfloat(v3004);
                                            float v3045 = mad(v3006, v3023, mad(v3041, v3031, (v3005 * v3035)));
                                            float v3048 = mad(v3006, v2739, mad(v3041, v3032, (v3005 * v3034)));
                                            float v3054 = (abs(v3045) + mad(v3006, v2745, mad(v3041, v2744, (v3005 * v2739)))) + abs(v3048);
                                            precise float v3055 = rcp(v3054);
                                            v3131 = asuint(mad(((v3048 + v3045) * 0.5f), v3055, 0.5f));
                                            v3132 = asuint(mad(((v3045 - v3048) * 0.5f), v3055, 0.5f));
                                            v3133 = asuint(v3045);
                                            v3134 = v3004;
                                            v3135 = v3005;
                                            v3136 = v3006;
                                        }
                                        v3138 = v3131;
                                        v3139 = v3132;
                                        v3140 = v2738;
                                        v3141 = v3133;
                                        v3142 = v3134;
                                        v3143 = v3135;
                                        v3144 = v3136;
                                    } else {
                                        v3138 = v3016;
                                        v3139 = v3001;
                                        v3140 = v3002;
                                        v3141 = v3003;
                                        v3142 = v3004;
                                        v3143 = v3005;
                                        v3144 = v3006;
                                    }
                                    float v3332;
                                    uint v3330, v3331;
                                    if (v3017) {
                                        v3330 = v3138;
                                        v3331 = v3139;
                                        v3332 = v3140;
                                    } else {
                                        uint v3146 = 4097u & v930;
                                        bool v3147 = 4097u == v3146;
                                        float v3270, v3273, v3274;
                                        uint v3268, v3269, v3271, v3272;
                                        if (v3147) {
                                            float v3151 = (0.0f <= v2745) ? 1.0f : -1.0f;
                                            float v3153 = v3151 * v2744;
                                            precise float v3154 = rcp((v3151 + v2745));
                                            precise float v3156 = v3154 * v2739;
                                            float v3160 = (or((v3154 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v3156;
                                            float v3161 = mad((v3153 * v2744), v3154, -1.0f);
                                            float v3162 = v3160 * v2744;
                                            float v3164 = mad(v3160, v2739, -v3151);
                                            float v3165 = v3162 * v3151;
                                            float v3265, v3266;
                                            uint v3261, v3262, v3263, v3264;
                                            if (0xffffffffu != v3141) {
                                                float v3194 = mad(asfloat(v2614), 2.0f, -1.0f);
                                                float v3196 = mad(asfloat(v2616), 2.0f, -1.0f);
                                                float v3199 = (v3196 + v3194) * 0.5f;
                                                float v3201 = (v3194 - v3196) * 0.5f;
                                                float v3205 = (0.0f <= v2742) ? 1.0f : -1.0f;
                                                float v3207 = v3205 * v2741;
                                                float v3209 = (1.0f - abs(v3199)) - abs(v3201);
                                                precise float v3211 = rcp((v3205 + v2742));
                                                float v3215 = rsqrt(max(mad(v3209, v3209, mad(v3199, v3199, (v3201 * v3201))), 1.1754944e-38f));
                                                precise float v3216 = v3211 * v2740;
                                                float v3218 = (v2740 == 0.0f) ? 0.0f : v3216;
                                                float v3219 = mad((v3207 * v2741), v3211, -1.0f);
                                                float v3222 = v3218 * v2741;
                                                float v3223 = v3215 * v3209;
                                                float v3224 = v3215 * v3199;
                                                float v3225 = v3215 * v3201;
                                                float v3228 = v3224 * v3205;
                                                float v3232 = mad(v3228, v3222, mad(mad(v3218, v2740, -v3205), v3225, (v3223 * v2740)));
                                                float v3235 = mad(v3219, v3224, mad(v3222, v3225, (v3223 * v2741)));
                                                float v3239 = mad(v3223, v2742, mad(v3224, v3207, (v3225 * v2740)));
                                                float v3243 = mad(v3239, v3153, mad(v3235, v3161, (v3232 * v3165)));
                                                float v3246 = mad(v3239, v2739, mad(v3235, v3162, (v3232 * v3164)));
                                                float v3252 = (abs(v3243) + mad(v3239, v2745, mad(v3235, v2744, (v3232 * v2739)))) + abs(v3246);
                                                precise float v3253 = rcp(v3252);
                                                v3261 = asuint(mad(((v3246 + v3243) * 0.5f), v3253, 0.5f));
                                                v3262 = asuint(mad(((v3243 - v3246) * 0.5f), v3253, 0.5f));
                                                v3263 = asuint(v3243);
                                                v3264 = asuint(v3232);
                                                v3265 = v3228;
                                                v3266 = v3219;
                                            } else {
                                                float v3171 = asfloat(v3142);
                                                float v3175 = mad(v3144, v3153, mad(v3171, v3161, (v3143 * v3165)));
                                                float v3178 = mad(v3144, v2739, mad(v3171, v3162, (v3143 * v3164)));
                                                float v3184 = (abs(v3175) + mad(v3144, v2745, mad(v3171, v2744, (v3143 * v2739)))) + abs(v3178);
                                                precise float v3185 = rcp(v3184);
                                                v3261 = asuint(mad(((v3178 + v3175) * 0.5f), v3185, 0.5f));
                                                v3262 = asuint(mad(((v3175 - v3178) * 0.5f), v3185, 0.5f));
                                                v3263 = asuint(v3175);
                                                v3264 = v3142;
                                                v3265 = v3143;
                                                v3266 = v3144;
                                            }
                                            v3268 = v3261;
                                            v3269 = v3262;
                                            v3270 = v2738;
                                            v3271 = v3263;
                                            v3272 = v3264;
                                            v3273 = v3265;
                                            v3274 = v3266;
                                        } else {
                                            v3268 = v3146;
                                            v3269 = v3139;
                                            v3270 = v3140;
                                            v3271 = v3141;
                                            v3272 = v3142;
                                            v3273 = v3143;
                                            v3274 = v3144;
                                        }
                                        if (v3147) {
                                            v3330 = v3268;
                                            v3331 = v3269;
                                            v3332 = v3270;
                                        } else {
                                            if (or((0u == (1u & v930)), (0xffffffffu != v3271))) {
                                                v3330 = v2614;
                                                v3331 = v2616;
                                                v3332 = v2738;
                                            } else {
                                                float3 bytes = normalBytes(packNormal(float3(asfloat(v3272), v3273, v3274)));
                                                v3330 = asuint(bytes.y);
                                                v3331 = asuint(bytes.z);
                                                v3332 = bytes.x;
                                            }
                                        }
                                    }
                                    v3334 = v3330;
                                    v3335 = v3331;
                                    v3336 = v3332;
                                    v3337 = v2743;
                                } else {
                                    v3334 = v3012;
                                    v3335 = v3001;
                                    v3336 = v3002;
                                    v3337 = v3003;
                                }
                                float v3447;
                                uint v3445, v3446, v3448;
                                if (v3013) {
                                    v3445 = v3334;
                                    v3446 = v3335;
                                    v3447 = v3336;
                                    v3448 = v3337;
                                } else {
                                    float v3441;
                                    uint v3442;
                                    if (v2292) {
                                        float v3343 = 0.70710677f * asfloat(v2743);
                                        uint v3344 = asuint(v3343);
                                        uint v3346 = uint((255.0f * v2738));
                                        uint v3351 = asuint(sqrt(saturate(mad(-v3343, v3343, 1.0f))));
                                        float v3352 = (0.0f <= v2742) ? 1.0f : -1.0f;
                                        float v3355 = v3352 * v2741;
                                        precise float v3356 = rcp((v3352 + v2742));
                                        bool v3358 = 1u == ((v3346 >> 4u) & 1u);
                                        uint v3360 = v3358 ? v3351 : v3344;
                                        precise float v3362 = v3356 * v2740;
                                        float v3364 = (v2740 == 0.0f) ? 0.0f : v3362;
                                        uint v3365 = v3358 ? v3344 : v3351;
                                        uint v3368 = (1u == ((v3346 >> 5u) & 1u)) ? (v3360 ^ 0x80000000u) : v3360;
                                        float v3370 = v3364 * v2741;
                                        uint v3372 = (1u == ((v3346 >> 6u) & 1u)) ? (v3365 ^ 0x80000000u) : v3365;
                                        float v3374 = asfloat(v3368);
                                        float v3382 = asfloat(v3372);
                                        float v3383 = mad(mad(v3364, v2740, -v3352), v3382, ((v3374 * v3352) * v3370));
                                        float v3384 = mad(v3370, v3382, (mad((v3355 * v2741), v3356, -1.0f) * v3374));
                                        float v3385 = mad(v3382, v2740, (v3374 * v3355));
                                        float v3387 = (0.0f <= v2745) ? 1.0f : -1.0f;
                                        float v3389 = v3387 * v2744;
                                        precise float v3391 = rcp((v3387 + v2745));
                                        float v3395 = rsqrt(max(mad(v3385, v3385, mad(v3384, v3384, (v3383 * v3383))), 1.1754944e-38f));
                                        precise float v3396 = v3391 * v2739;
                                        float v3400 = (or((v3391 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v3396;
                                        float v3402 = v3400 * v2744;
                                        float v3405 = v3383 * v3395;
                                        float v3407 = v3384 * v3395;
                                        float v3408 = v3385 * v3395;
                                        float v3416 = mad(v3408, v2739, mad(v3407, v3402, (v3405 * mad(v3400, v2739, -v3387))));
                                        float v3417 = mad(v3408, v3389, mad(v3407, mad((v3389 * v2744), v3391, -1.0f), (v3405 * (v3402 * v3387))));
                                        float v3421 = abs(v3416);
                                        float v3422 = abs(v3417);
                                        uint v3425 = (0.0f > v3417) ? 2u : 0u;
                                        uint v3427 = (v3421 < v3422) ? 1u : 0u;
                                        uint v3429 = (0.0f > v3416) ? 4u : 0u;
                                        uint v3433 = (((v3425 | v3429) | v3427) << 4u) | (128u & v3346);
                                        uint v3434 = v3433 | uint(mad(15.0f, saturate((0.06666667f * float((15u & v3346)))), 0.5f));
                                        v3441 = (0.003921569f * float(v3434));
                                        v3442 = asuint((1.4142135f * min(v3421, v3422)));
                                    } else {
                                        v3441 = v2738;
                                        v3442 = v2743;
                                    }
                                    v3445 = v2614;
                                    v3446 = v2616;
                                    v3447 = v3441;
                                    v3448 = v3442;
                                }
                                v3450 = v3445;
                                v3451 = v3446;
                                v3452 = v3447;
                                v3453 = v3448;
                            } else {
                                v3450 = v3008;
                                v3451 = v3001;
                                v3452 = v3002;
                                v3453 = v3003;
                            }
                            float v3549, v3550, v3551, v3552, v3553, v3556;
                            uint v3554, v3555, v3557;
                            if (v3009) {
                                v3549 = v2739;
                                v3550 = v2741;
                                v3551 = v2742;
                                v3552 = v2744;
                                v3553 = v2745;
                                v3554 = v3450;
                                v3555 = v3451;
                                v3556 = v3452;
                                v3557 = v3453;
                            } else {
                                float v3542, v3543, v3544, v3545, v3546;
                                uint v3541;
                                if (v2292) {
                                    float v3459 = 0.70710677f * asfloat(v2614);
                                    uint v3460 = asuint(v3459);
                                    uint v3462 = uint((255.0f * v2738));
                                    float v3467 = (0.0f <= v2742) ? 1.0f : -1.0f;
                                    uint v3470 = asuint(sqrt(mad(-v3459, v3459, 1.0f)));
                                    bool v3472 = 1u == (1u & v3462);
                                    float v3473 = (0.0f <= v2745) ? 1.0f : -1.0f;
                                    precise float v3475 = rcp((v3467 + v2742));
                                    float v3477 = v3467 * v2741;
                                    float v3479 = v3473 * v2744;
                                    uint v3480 = v3472 ? v3470 : v3460;
                                    precise float v3481 = rcp((v3473 + v2745));
                                    uint v3482 = v3472 ? v3460 : v3470;
                                    precise float v3485 = v3475 * v2740;
                                    float v3487 = (v2740 == 0.0f) ? 0.0f : v3485;
                                    uint v3489 = (1u == ((v3462 >> 2u) & 1u)) ? (v3480 ^ 0x80000000u) : v3480;
                                    uint v3491 = (1u == ((v3462 >> 1u) & 1u)) ? (v3482 ^ 0x80000000u) : v3482;
                                    float v3493 = v3487 * v2741;
                                    float v3494 = asfloat(v3489);
                                    precise float v3496 = v3481 * v2739;
                                    float v3500 = (or((v3481 == 0.0f), (v2739 == 0.0f))) ? 0.0f : v3496;
                                    float v3505 = v3500 * v2744;
                                    float v3509 = asfloat(v3491);
                                    float v3510 = mad(v3493, v3509, (mad((v3477 * v2741), v3475, -1.0f) * v3494));
                                    float v3511 = mad(mad(v3487, v2740, -v3467), v3509, ((v3494 * v3467) * v3493));
                                    float v3513 = mad((v3479 * v2744), v3481, -1.0f);
                                    float v3517 = mad(v3509, v2740, (v3494 * v3477));
                                    float v3520 = mad(v3517, v2739, mad(v3510, v3505, (v3511 * mad(v3500, v2739, -v3473))));
                                    float v3526 = max((1.4142135f * mad(v3517, v3479, mad(v3510, v3513, (v3511 * (v3505 * v3473))))), -1.0f);
                                    uint v3530 = asuint(int((255.0f * min(max((1.4142135f * v3520), -1.0f), 1.0f))));
                                    float v3537 = 0.003921569f * abs(float(asint(asuint(int((255.0f * min(v3526, 1.0f)))))));
                                    v3541 = asuint(min((0.003921569f * abs(float(asint(v3530)))), v3537));
                                    v3542 = v3537;
                                    v3543 = v3520;
                                    v3544 = v3510;
                                    v3545 = v3513;
                                    v3546 = v3517;
                                } else {
                                    v3541 = v2614;
                                    v3542 = v2739;
                                    v3543 = v2741;
                                    v3544 = v2742;
                                    v3545 = v2744;
                                    v3546 = v2745;
                                }
                                v3549 = v3542;
                                v3550 = v3543;
                                v3551 = v3544;
                                v3552 = v3545;
                                v3553 = v3546;
                                v3554 = v3541;
                                v3555 = v2616;
                                v3556 = v2738;
                                v3557 = v2743;
                            }
                            v3560 = v3556;
                            v3561 = v3549;
                            v3562 = v3550;
                            v3563 = v3551;
                            v3564 = v3557;
                            v3565 = v3552;
                            v3566 = v3553;
                            v3567 = v3554;
                            v3568 = v3555;
                        }
                        v3571 = v3567;
                        v3572 = v3560;
                        v3573 = v3561;
                        v3574 = v3568;
                        v3575 = v3562;
                        v3576 = v3563;
                        v3577 = v3564;
                        v3578 = v3565;
                        v3579 = v3566;
                        v3580 = v324;
                    }
                    v3582 = v3571;
                    v3583 = v3572;
                    v3584 = v3573;
                    v3585 = v3574;
                    v3586 = v3575;
                    v3587 = v3576;
                    v3588 = v3577;
                    v3589 = v3578;
                    v3590 = v3579;
                    v3591 = v3580;
                } else {
                    v3582 = v2614;
                    v3583 = v2738;
                    v3584 = v2739;
                    v3585 = v2616;
                    v3586 = v2741;
                    v3587 = v2742;
                    v3588 = v2743;
                    v3589 = v2744;
                    v3590 = v2745;
                    v3591 = v2751;
                }
                float v3688;
                uint v3689, v3690;
                if (v2752) {
                    v3688 = v3583;
                    v3689 = v3588;
                    v3690 = v3591;
                } else {
                    float v3684;
                    uint v3685;
                    if (v2292) {
                        float v3597 = 0.70710677f * asfloat(v3588);
                        uint v3602 = uint(mad(v3583, 1.9921874f, 0.003921569f));
                        float v3603 = (0.0f <= v3587) ? 1.0f : -1.0f;
                        float v3605 = sqrt(mad(-v3597, v3597, 1.0f));
                        float v3607 = v3603 * v3586;
                        float v3608 = (0.0f <= v3590) ? 1.0f : -1.0f;
                        precise float v3610 = rcp((v3603 + v3587));
                        bool v3611 = 1u == (1u & v3602);
                        precise float v3613 = rcp((v3608 + v3590));
                        float v3614 = v3608 * v3589;
                        precise float v3615 = v3610 * v2740;
                        float v3617 = (v2740 == 0.0f) ? 0.0f : v3615;
                        float v3619 = v3611 ? v3605 : v3597;
                        precise float v3621 = v3613 * v3584;
                        float v3625 = (or((v3613 == 0.0f), (v3584 == 0.0f))) ? 0.0f : v3621;
                        float v3626 = v3617 * v3586;
                        float v3631 = v3625 * v3589;
                        float v3635 = v3611 ? v3597 : v3605;
                        float v3636 = mad(v3626, v3635, (mad((v3607 * v3586), v3610, -1.0f) * v3619));
                        float v3637 = mad(mad(v3617, v2740, -v3603), v3635, ((v3619 * v3603) * v3626));
                        float v3643 = mad(v3635, v2740, (v3619 * v3607));
                        float v3648 = mad(v3643, v3614, mad(v3636, mad((v3614 * v3589), v3613, -1.0f), (v3637 * (v3631 * v3608))));
                        float v3650 = 1.4142135f * mad(v3643, v3584, mad(v3636, v3631, (v3637 * mad(v3625, v3584, -v3608))));
                        uint v3659 = asuint(mad(saturate((2.007874f * mad(-0.5019608f, float(v3602), v3583))), 2.0f, -1.0f));
                        uint v3663 = asuint(int((127.0f * min(max((1.4142135f * v3648), -1.0f), 1.0f))));
                        float v3666 = 0.007874016f * float(asint(asuint(int((127.0f * min(max(v3650, -1.0f), 1.0f))))));
                        float v3667 = 0.007874016f * float(asint(v3663));
                        float v3669 = abs(v3666);
                        float v3670 = abs(v3667);
                        bool v3671 = v3669 < v3670;
                        bool v3674 = 0.0f > (v3667 * v3666);
                        uint v3676 = v3674 ? (v3659 ^ 0x80000000u) : v3659;
                        bool v3678 = v3674 ? (!v3671) : v3671;
                        float v3681 = v3678 ? 1.0f : 0.0f;
                        v3684 = mad(0.5019608f, v3681, mad(0.24901961f, asfloat(v3676), 0.24901961f));
                        v3685 = asuint(min(v3669, v3670));
                    } else {
                        v3684 = v3583;
                        v3685 = v3588;
                    }
                    v3688 = v3684;
                    v3689 = v3685;
                    v3690 = v324;
                }
                v3693 = v3690;
                v3694 = v3582;
                v3695 = v3688;
                v3696 = v3585;
                v3697 = v3689;
            }
            v3700 = v3693;
            v3701 = v3695;
            v3702 = v3697;
            v3703 = v3696;
            v3704 = v3694;
        }
        gbuffer1[pixel] = float4(asfloat(v3702), v3701, asfloat(v3704), asfloat(v3703));
        gbuffer2[pixel] = float4(v2241, normalBytes(packed));
        v3712 = v3700;
    } else {
        v3712 = v324;
    }
    // The title also writes gbuffer2 for flag 0x2000 without v2293. That puts back
    // the texel it has just read.
    if (v1733) {
        gbuffer1[pixel] = float4(1.0f, v242.y, 0.22500002f, 0.0f);
    }
    uint v3729 = asuint(v242.x);
    uint v3731 = 9344u & v930;
    bool v3732 = 0u == (v856 | v2251);
    float v3772, v3773, v3774;
    uint v3770, v3771, v3775;
    if (v3732) {
        float v3765, v3766, v3767;
        uint v3763, v3764, v3768;
        if (and((0u == v3731), v259)) {
            uint v3740 = 44u & v930;
            float v3742 = 1.0f - sqrt((1.0f - v2237));
            float v3743 = sqrt(v3742);
            bool v3744 = 44u == v3740;
            if (v3744) {
                gbuffer0[pixel] = float4(v3743, v322, v323, asfloat(v3712));
            }
            if (v3744) {
                v3763 = v3740;
                v3764 = asuint(v3742);
                v3765 = v3743;
                v3766 = v322;
                v3767 = v323;
                v3768 = v3712;
            } else {
                float v3754 = 1.0f - sqrt((1.0f - v2238));
                uint v3755 = asuint(v3754);
                float v3756 = 1.0f - sqrt((1.0f - v2239));
                uint v3757 = asuint(v3756);
                float v3758 = sqrt(v3754);
                float v3759 = sqrt(v3756);
                gbuffer0[pixel] = float4(v3743, v3758, v3759, v242.x);
                v3763 = v3755;
                v3764 = v3757;
                v3765 = v3743;
                v3766 = v3758;
                v3767 = v3759;
                v3768 = v3729;
            }
        } else {
            v3763 = v930;
            v3764 = v3731;
            v3765 = v2237;
            v3766 = v322;
            v3767 = v323;
            v3768 = v3712;
        }
        v3770 = v3763;
        v3771 = v3764;
        v3772 = v3765;
        v3773 = v3766;
        v3774 = v3767;
        v3775 = v3768;
    } else {
        v3770 = v930;
        v3771 = v3731;
        v3772 = v2237;
        v3773 = v322;
        v3774 = v323;
        v3775 = v3712;
    }
    if (!v3732) {
        if (0u == v3771) {
            float v3784 = sqrt((1.0f - sqrt((1.0f - v3772))));
            bool v3785 = 44u == (44u & v3770);
            if (v3785) {
                gbuffer0[pixel] = float4(v3784, v3773, v3774, asfloat(v3775));
            }
            if (!v3785) {
                uint v3793 = v259 ? v3729 : v3775;
                float v3799 = sqrt((1.0f - sqrt((1.0f - v2239))));
                gbuffer0[pixel] = float4(v3784, sqrt((1.0f - sqrt((1.0f - v2238)))), v3799, asfloat(v3793));
            }
        }
    }
    bool v3806 = 0.02f < v2240;
    gbuffer4[pixel] = float4(v3807.x, v2236, v3807.z, v3807.w);
    if (or(v3806, v408)) {
        uint packed = packNormal(float3(v1726, v1727, v1728));
        float coverage = v2240 > 0.0f ? 1.0f - asfloat(v2246) : 1.0f;
        gbuffer5[pixel] = float4(normalBytes(packed), coverage);
    }
}
#endif
