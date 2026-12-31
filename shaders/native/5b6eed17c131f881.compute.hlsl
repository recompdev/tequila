// BINDS: 99f67003c4a64cfc
// Build with build_ada_lighting.py to retain form-0 FMad contraction.
// Async instance update, one 32-thread wave per group. Numbered
// values follow the form-0 listing. Preserve the packed lookup table,
// both descriptor kinds, loop limits and all six output paths.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 5b6eed17c131f881.compute.dxil shaders/native/5b6eed17c131f881.compute.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
cbuffer CB0 : register(b0, space0) { float4 root[3]; };
SamplerState smp0 : register(s0, space0);
ByteAddressBuffer viewKinds : register(t255, space1);
ByteAddressBuffer viewOffsets : register(t253, space1);
ByteAddressBuffer instances : register(t2, space2);
ByteAddressBuffer records : register(t3, space2);
ByteAddressBuffer transforms : register(t0, space2);
ByteAddressBuffer stream : register(t1, space2);
RWByteAddressBuffer result : register(u0, space2);
ByteAddressBuffer rawView(uint slot) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b; }
Texture2D<float4> texView(uint slot) { Texture2D<float4> t = ResourceDescriptorHeap[slot]; return t; }
Buffer<float4> bufferView(uint slot) { Buffer<float4> t = ResourceDescriptorHeap[slot]; return t; }
struct Constants { uint4 rows[4096]; };
uint4 constantView(uint slot, uint row) { ConstantBuffer<Constants> b = ResourceDescriptorHeap[slot]; return b.rows[row]; }
uint ubfe(uint w, uint s, uint v) { return (v >> (s & 31u)) & ((1u << (w & 31u)) - 1u); }
float exactRcp(float x) { precise float r = 1.0f / x; return r; }
static const uint codeWords[165] = {
    3206306601u, 1055253936u, 3199192424u, 3211848673u, 1063630800u, 3211553753u, 3180597497u, 1053156717u,
    1049279771u, 3188545871u, 1049152801u, 3210736575u, 3208770436u, 3204183512u, 3212758013u, 1036398962u,
    3187192420u, 3202780601u, 3202074012u, 3165438142u, 3211730910u, 1064169449u, 3212804095u, 3212178412u,
    3205119781u, 3196869920u, 3207427923u, 3210486712u, 1051950435u, 1043855697u, 3208391539u, 1045010774u,
    3207123786u, 1060837226u, 1056996082u, 3208747921u, 3150512057u, 3212379121u, 1060393837u, 3194493327u,
    3197478195u, 1057887019u, 3171360902u, 1040660778u, 1036743097u, 3206702913u, 3202086360u, 3207365478u,
    1042413930u, 1058562873u, 3209779106u, 3194194424u, 3212437492u, 1057158922u, 3211813856u, 3207894900u,
    3191777700u, 3190299023u, 1058182936u, 3204693774u, 3200007528u, 1049062673u, 3164618877u, 3208504182u,
    1046460863u, 3152479152u, 3197275459u, 3206912829u, 1062267819u, 3207389034u, 3204721423u, 1060350821u,
    1045842388u, 1049064687u, 1060331359u, 3212144619u, 3204800276u, 1063176137u, 1060176740u, 3208214372u,
    1055759803u, 994446527u, 3181031826u, 3198614885u, 1055221187u, 3202596320u, 3172229559u, 1058920261u,
    3211766753u, 1052388723u, 3210990535u, 1046342080u, 3205350166u, 1024925763u, 3209241507u, 1062590378u,
    3205839658u, 3205224202u, 1060741998u, 3204707095u, 1053060483u, 3196790061u, 3180384628u, 3162914849u,
    1042995495u, 3195021742u, 1054571976u, 1050975545u, 1047144971u, 3199896933u, 3212322800u, 3200540037u,
    1064919022u, 3208823687u, 3198235988u, 3193739695u, 1031868577u, 3200566679u, 3209190303u, 1057512216u,
    1057006350u, 3211724766u, 3206262578u, 1046608368u, 1058136866u, 3184218423u, 1040410865u, 1040668965u,
    3212902400u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u,
    3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u,
    3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u,
    3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u,
    3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u
};

// Each vector stays in the same aligned 16-byte record, including
// uint wrap. At the byte ceiling repeat the final address per component.
uint3 instanceTriple(uint offset, uint bias)
{
    uint p = min(offset, 0x7fffffc0u - bias) + bias;
    uint3 words = instances.Load3(p);
    words.y = p == 0x7fffffc0u ? words.x : words.y;
    words.z = p >= 0x7fffffbcu ? words.y : words.z;
    return words;
}

[WaveSize(32)]
[numthreads(32, 1, 1)]

void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    bool v242;
    float v536, v537, v538, v539, v540, v541, v542, v543, v544, v545;
    float v546, v711, v712, v713, v714, v715, v716, v717, v718, v719;
    float v798, v799, v800, v801, v802, v803, v804, v805, v806, v807;
    float v808, v966, v967, v968, v969, v970, v971, v972, v973, v974;
    float v1058, v1059, v1060, v1061, v1062, v1063, v1064, v1065, v1066, v1067;
    float v1068, v1226, v1227, v1228, v1229, v1230, v1231, v1232, v1233, v1234;
    float v2004, v2005, v2006, v2067, v2068, v2069, v2161, v2162, v2163, v2176;
    float v2177, v2178, v2194, v2195, v2196, v2368, v2369, v2393, v2394, v2405;
    float v2416, v2417, v2418, v2543, v2544, v2545, v2546, v2547, v2548, v2550;
    float v2551, v2552, v2554, v2556, v2557, v2558, v2561, v2562, v2563, v2566;
    float v2568, v2569, v2725, v2726, v2727, v2728, v2827, v2828, v2829, v2830;
    float v2831, v2832, v2833, v2834, v2835, v2836, v2837, v2838, v2839, v2841;
    float v2844, v2845, v2846, v2847, v2848, v2849, v2850, v2851, v2852, v2853;
    float v2854, v2855, v2856, v2857, v2858, v2859, v2860, v2861, v2862, v2863;
    float v2864, v2865, v2866, v2867, v2869, v2870, v2871, v2872, v2873, v2874;
    float v2875, v2876, v2877, v2878, v3086, v3087, v3088, v3328, v3351, v3355;
    float v3361, v3367, v3420, v3421, v3422, v3423, v3424, v3425, v3540, v3541;
    float v3565, v3566, v3576, v3586, v3587, v3588, v3643, v3646, v3650, v3654;
    float v3708, v3710, v3719, v3721, v3792, v3793, v3794, v3795, v3796, v3797;
    float v3822, v3849, v3850, v3851, v3852, v3853, v3854, v3855, v3856, v3857;
    float v3858, v3859, v3863, v3864, v3865, v3866, v3867, v3868, v3869, v3870;
    float v3872, v3873, v3874, v3875;
    uint v78, v79, v96, v113, v114, v155, v157, v212;
    uint v240, v241, v245, v246, v273, v274, v302, v303, v304, v305;
    uint v315, v316, v317, v318, v325, v326, v333, v334, v340, v346;
    uint v535, v556, v584, v585, v797, v1057, v1253, v1259, v1265, v1271;
    uint v1287, v1293, v1299, v1305, v1608, v2076, v2082, v2101, v2107, v2160;
    uint v2179, v2425, v2431, v2468, v2474, v2480, v2486, v2521, v2522, v2523;
    uint v2524, v2525, v2526, v2527, v2528, v2529, v2530, v2531, v2532, v2533;
    uint v2534, v2535, v2536, v2538, v2539, v2540, v2542, v2549, v2553, v2555;
    uint v2559, v2560, v2564, v2567, v2575, v2581, v2722, v2723, v2724, v2729;
    uint v2730, v2825, v2826, v2840, v2842, v2843, v2868, v2997, v2998, v2999;
    uint v3000, v3860, v3861, v3862, v3871, v4050;

    uint4 v4 = asuint(root[2u]);
    uint instanceBase = v4.x * 336u;
    uint item = ((gid.x + v4.z) << 5u) + gtid.x;
    uint v15 = v4.w;
    uint instanceBias = (v15 >> 24u) & 12u;
    uint v18 = 0x7fffffc0u - instanceBias;
    uint4 v21 = uint4(instances.Load2(((min((instanceBase + 264u), v18)) + instanceBias)), 0u, 0u);
    uint v22 = v21.x;
    bool v24 = v21.y > item;
    if (v24)
    {
        float v48 = exactRcp((root[1u].y));
        uint v50 = 4013882129u + (item * 1664525u);
        // The three words at 84..92 share one instance row and the same bias.
        uint3 v102 = instanceTriple(instanceBase + 84u, instanceBias);
        uint viewSlot = min(((instances.Load(((min((instanceBase + 288u), v18)) + instanceBias))) & 134217727u), 606782u);
        uint v53 = viewSlot << 2u;
        uint viewKind = viewKinds.Load(v53) & 0x3fffffffu;
        // Both descriptor kinds use this raw offset for the index data.
        // It stays fixed for all four attempts and the following skinning.
        uint offset = viewOffsets.Load(v53);
        uint limit = 0x7fffffc0u - offset;
        bool raw = viewKind != 0u;
        if (raw)
        {
            uint2 pair = rawView(viewSlot).Load2(72u + offset);
            v78 = pair.x;
            v79 = pair.y;
            v96 = rawView(viewSlot).Load(88u + offset);
        }
        else
        {
            uint4 row = constantView(viewSlot, 4u);
            v78 = row.z;
            v79 = row.w;
            v96 = constantView(viewSlot, 5u).z;
        }
        uint v97 = v96 >> 16u;
        float v99 = float(v97);
        float v104 = exactRcp(v99);
        uint v105 = v102.y * 176u;
        uint v107 = v105 + 16u;
        uint v111 = v102.z;
        v113 = 0u;
        v114 = 0u;
        [loop] while (true)
        {
            uint v116 = (v113 * 1664525u) + 2257869805u;
            uint v118 = (v116 * 356399566u) + v50;
            uint v121 = 356399566u + (835524561u * v118);
            uint v123 = 835524561u + (v121 * v118);
            uint v126 = (v121 >> 16u) ^ v121;
            uint v128 = (v123 >> 16u) ^ v123;
            uint v129 = v116 + (v123 * v121);
            uint v131 = (v129 >> 16u) ^ v129;
            uint v134 = ((v118 >> 16u) ^ v118) + (v131 * v126);
            uint v135 = v134 >> 16u;
            float v136 = float(v135);
            float v138 = v136 * v104;
            bool v139 = v136 == 0.0f;
            uint v141 = (v134 * v128) + v126;
            float v142 = trunc((v139 ? 0.0f : v138));
            uint v150 = (v141 * v134) + v128;
            uint v153 = v150 * v141;
            v155 = v135 - ((uint(v142) + ((uint)((abs((mad((-v142), v99, v136)))) >= v99))) * v97);
            v157 = v155 & 65535u;
            uint v160 = 24u & (v157 << 3u);
            uint v168 = rawView(viewSlot).Load(((min((v79 + (65532u & v155)), limit)) + offset));
            uint v169 = ubfe(8u, v160, v168);
            bool v170 = 0u != v169;
            if (v170)
            {
                uint v175 = (v15 >> 22u) & 12u;
                uint v176 = 0x7fffffc0u - v175;
                uint4 v179 = records.Load4((min(v107, v176) + v175));
                uint v180 = v179.x;
                uint v181 = v179.y;
                uint v182 = v179.z;
                uint v183 = v179.w;
                uint4 v187 = records.Load4(((min((v105 + 32u), v176)) + v175));
                uint v188 = v187.x;
                uint v189 = v187.y;
                uint v190 = v187.z;
                uint v191 = v187.w;
                uint v192 = 0xffffffffu + v169;
                bool v194 = 128u > v192;
                uint v195 = (v192 >> 5u) & 0x3u;
                uint v197 = 1u << ((0xffffffffu + (v168 >> v160)) & 31u);
                bool v198 = 1u == v195;
                uint v199 = v194 ? v180 : v188;
                uint v200 = v194 ? v181 : v189;
                uint v201 = v194 ? v182 : v190;
                uint v202 = v198 ? v200 : v199;
                uint v203 = v194 ? v183 : v191;
                bool v204 = 2u == v195;
                uint v205 = v204 ? v201 : v202;
                bool v206 = 3u == v195;
                bool v209 = 0u != ((v206 ? v203 : v205) & v197);
                v212 = (v209 ? 0xffffffffu : 0u);
            }
            else
            {
                v212 = 0u;
            }
            bool v213 = 0xffffffffu == v212;
            if (v213)
            {
                v240 = v114;
                v241 = v113 + 1u;
                v242 = v241 > 3u;
                if (v242)
                {
                    v245 = v240;
                    v246 = v212;
                    break;
                }
                else
                {
                    v113 = v241;
                    v114 = v240;
                    continue;
                }
            }
            else
            {
                float v227 = f16tof32(v111);
                float v228 = (float(((rawView(viewSlot).Load(((min(((v157 << 2u) + v78), limit)) + offset))) & 255u))) * v227;
                uint v229 = v150 >> 8u;
                float v230 = v228 * v48;
                bool v231 = v228 == 0.0f;
                float v233 = saturate((v231 ? 0.0f : v230));
                bool v234 = (asfloat(0x33800000u) * (float((16777215u & (v153 + v131))))) < v233;
                if (v234)
                {
                    v245 = v229;
                    v246 = (v234 ? 0u : v150);
                    break;
                }
                else
                {
                    v240 = v229;
                    v241 = v113 + 1u;
                    v242 = v241 > 3u;
                    if (v242)
                    {
                        v245 = v240;
                        v246 = v212;
                        break;
                    }
                    else
                    {
                        v113 = v241;
                        v114 = v240;
                        continue;
                    }
                }
            }
        }
        uint v251 = v102.x;
        uint v257 = (v251 >> 16u) & 0xffu;
        uint v260 = ((item * v257) << 4u) + (instances.Load(((min((instanceBase + 272u), v18)) + instanceBias)));
        bool v261 = 0xffffffffu == v246;
        if (v261)
        {
            uint v266 = ((v257 << 4u) + v260) + 4294967292u;
            uint v268 = (v15 >> 20u) & 12u;
            uint v271 = (min(v266, (0x7fffffc0u - v268))) + v268;
            result.Store(v271, 0u);
            v273 = v266;
            v274 = 0u;
        }
        else
        {
            v273 = v260;
            v274 = v245;
        }
        if (v261)
        {
            return;
        }
        else
        {
            uint v280 = instances.Load(((min((instanceBase + 284u), v18)) + instanceBias));
            float v282 = f16tof32((v280 >> 16u));
            bool v283 = 0.0009765625f < v282;
            if (v283)
            {
                if (raw)
                {
                    uint4 v296 = rawView(viewSlot).Load4((8u + offset));
                    v302 = v296.x;
                    v303 = v296.y;
                    v304 = v296.z;
                    v305 = v296.w;
                }
                else
                {
                    v302 = 0u;
                    v303 = 0u;
                    v304 = 0u;
                    v305 = 0u;
                }
                if (!raw)
                {
                    uint4 v308 = constantView(viewSlot, 0u);
                    uint4 v311 = constantView(viewSlot, 1u);
                    v315 = v308.z;
                    v316 = v308.w;
                    v317 = v311.x;
                    v318 = v311.y;
                }
                else
                {
                    v315 = v302;
                    v316 = v303;
                    v317 = v304;
                    v318 = v305;
                }
                if (raw)
                {
                    uint4 v321 = uint4(rawView(viewSlot).Load2((64u + offset)), 0u, 0u);
                    v325 = v321.x;
                    v326 = v321.y;
                }
                else
                {
                    v325 = 0u;
                    v326 = 0u;
                }
                if (!raw)
                {
                    uint4 v329 = constantView(viewSlot, 4u);
                    v333 = v329.x;
                    v334 = v329.y;
                }
                else
                {
                    v333 = v325;
                    v334 = v326;
                }
                if (raw)
                {
                    v340 = (rawView(viewSlot).Load((124u + offset)));
                }
                else
                {
                    v340 = 0u;
                }
                if (!raw)
                {
                    v346 = (constantView(viewSlot, 7u).w);
                }
                else
                {
                    v346 = v340;
                }
                bool v350 = 1u == (v155 & 1u);
                float v351 = f16tof32(v280);
                uint4 v356 = uint4(rawView(viewSlot).Load2(((min((v333 + (524284u & (6u * v157))), limit)) + offset)), 0u, 0u);
                uint v357 = v356.x;
                uint v358 = v356.y;
                uint v360 = 65535u & v357;
                uint v361 = v357 >> 16u;
                uint v362 = v350 ? v361 : v360;
                uint v363 = v362 << 2u;
                uint v364 = v362 << 3u;
                uint v369 = rawView(viewSlot).Load(((min((v315 + v363), limit)) + offset));
                uint v370 = 65535u & v358;
                uint v371 = v350 ? v370 : v361;
                uint v372 = v371 << 2u;
                uint v377 = rawView(viewSlot).Load(((min((v315 + v372), limit)) + offset));
                uint v378 = v358 >> 16u;
                uint v379 = v350 ? v378 : v370;
                uint v381 = v379 << 2u;
                uint v386 = rawView(viewSlot).Load(((min((v315 + v381), limit)) + offset));
                uint v388 = (v274 * 31u) + (961u * v157 + (v346 * 566029u));
                uint v390 = 12616645u * (v388 & 16777215u) + 1013904223u;
                uint v392 = 12616645u * (v390 & 16777215u) + 1013904223u;
                uint v399 = 12616645u * (v392 & 16777215u) + v390;
                uint v401 = 12616645u * (v399 & 16777215u) + v392;
                uint v405 = (v401 >> 12u) ^ v401;
                uint v409 = 12616645u * (v405 & 16777215u) + ((v399 >> 12u) ^ v399);
                uint4 v412 = uint4(rawView(viewSlot).Load2(((min((v318 + v364), limit)) + offset)), 0u, 0u);
                uint v413 = v412.x;
                uint v414 = v412.y;
                uint v416 = 16777215u & v409;
                uint v418 = 12616645u * v416 + v405;
                uint3 skin = instanceTriple(instanceBase + 224u, instanceBias);
                uint4 v431 = uint4(rawView(viewSlot).Load2(((min((v317 + v364), limit)) + offset)), 0u, 0u);
                uint v432 = v431.x;
                uint v433 = v431.y;
                float v434 = sqrt((asfloat(0x33800000u) * (float((v416 ^ (v409 >> 12u))))));
                float v435 = float(((16777215u & v418) ^ (v418 >> 12u)));
                float v438 = 1.0f - v434;
                float v439 = (mad(asfloat(0xb3800000u), v435, 1.0f)) * v434;
                float v445 = (asfloat(0x33800000u) * v435) * v434;
                float v448 = mad((f16tof32((v377 >> 16u))), v439, ((f16tof32((v369 >> 16u))) * v438));
                float v452 = mad(f16tof32(v386), v445, (mad(f16tof32(v377), v439, (f16tof32(v369) * v438))));
                float v455 = mad((f16tof32((v386 >> 16u))), v445, v448);
                uint v457 = min(((instances.Load(((min((instanceBase + 296u), v18)) + instanceBias))) & 134217727u), 606782u);
                uint v467 = skin.z;
                uint v471 = skin.y;
                uint v472 = v251 & 255u;
                uint v473 = v472 * v362;
                float v475 = float(((v413 >> 8u) & 0xffu));
                float v477 = float((v413 & 255u));
                float v479 = float(((v413 >> 16u) & 0xffu));
                float v481 = float((v413 >> 24u));
                float v483 = float((v414 & 255u));
                float v485 = float(((v414 >> 8u) & 0xffu));
                float v488 = float(((v414 >> 16u) & 0xffu));
                float v490 = float((v414 >> 24u));
                float v491 = asfloat(0x3b808081u) * v477;
                float v492 = asfloat(0x3b808081u) * v475;
                float v494 = asfloat(0x3b808081u) * v479;
                float v495 = asfloat(0x3b808081u) * v481;
                float v496 = asfloat(0x3b808081u) * v483;
                float v497 = asfloat(0x3b808081u) * v485;
                float v499 = asfloat(0x3b808081u) * v488;
                float v500 = asfloat(0x3b808081u) * v490;
                uint v502 = v472 * v371;
                float v505 = ((((((v475 + v477) + v479) + v481) + v483) + v485) + v488) + v490;
                uint v506 = v472 * v379;
                float v508 = exactRcp((mad(v505, asfloat(0x3b808081u), asfloat(0x358637bdu))));
                float v509 = v500 * v508;
                bool v510 = v500 == 0.0f;
                float v511 = v510 ? 0.0f : v509;
                float v512 = v499 * v508;
                bool v513 = v499 == 0.0f;
                float v514 = v513 ? 0.0f : v512;
                float v515 = v497 * v508;
                bool v516 = v497 == 0.0f;
                float v517 = v516 ? 0.0f : v515;
                float v518 = v496 * v508;
                bool v519 = v496 == 0.0f;
                float v521 = v495 * v508;
                bool v522 = v495 == 0.0f;
                float v523 = v522 ? 0.0f : v521;
                float v524 = v494 * v508;
                bool v525 = v494 == 0.0f;
                float v526 = v525 ? 0.0f : v524;
                float v527 = v492 * v508;
                bool v528 = v492 == 0.0f;
                float v529 = v528 ? 0.0f : v527;
                float v530 = v491 * v508;
                bool v531 = v491 == 0.0f;
                float v533 = ((texView(v457).SampleLevel(smp0, float2(v452, v455), 0.0f)).y) * (v282 - v351);
                v535 = 0u;
                v536 = 0.0f;
                v537 = 0.0f;
                v538 = 0.0f;
                v539 = 0.0f;
                v540 = 0.0f;
                v541 = 0.0f;
                v542 = 0.0f;
                v543 = 0.0f;
                v544 = 0.0f;
                v545 = (v519 ? 0.0f : v518);
                v546 = (v531 ? 0.0f : v530);
                [loop] while (true)
                {
                    uint v547 = v535 << 3u;
                    uint v548 = v535 + 1u;
                    bool v551 = v548 == 2u;
                    bool v554 = v548 == 3u;
                    v556 = min((skin.x & 134217727u), 606782u);
                    uint v567 = v548 << 3u;
                    uint v568 = v535 + 2u;
                    bool v570 = v568 == 3u;
                    uint v578 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v547, v432)), 134217727u)))).x)));
                    uint v579 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v547, v433)), 134217727u)))).x)));
                    uint v582 = (v467 + v578) * 48u;
                    v584 = (v15 >> 28u) & 12u;
                    v585 = 0x7fffffc0u - v584;
                    float4 v588 = float4(transforms.Load<float3>((min(v582, v585) + v584)), 0.0f);
                    float4 v599 = float4(transforms.Load<float3>(((min((v582 + 16u), v585)) + v584)), 0.0f);
                    float4 v606 = float4(transforms.Load<float3>(((min((v582 + 32u), v585)) + v584)), 0.0f);
                    uint v610 = (v467 + v579) * 48u;
                    float4 v613 = float4(transforms.Load<float3>((min(v610, v585) + v584)), 0.0f);
                    uint v617 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v567, v432)), 134217727u)))).x)));
                    float4 v621 = float4(transforms.Load<float3>(((min((v610 + 16u), v585)) + v584)), 0.0f);
                    float4 v628 = float4(transforms.Load<float3>(((min((v610 + 32u), v585)) + v584)), 0.0f);
                    uint v633 = (v467 + v617) * 48u;
                    float4 v636 = float4(transforms.Load<float3>((min(v633, v585) + v584)), 0.0f);
                    uint v641 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v567, v433)), 134217727u)))).x)));
                    float4 v651 = float4(transforms.Load<float3>(((min((v633 + 16u), v585)) + v584)), 0.0f);
                    float4 v658 = float4(transforms.Load<float3>(((min((v633 + 32u), v585)) + v584)), 0.0f);
                    uint v665 = (v467 + v641) * 48u;
                    float4 v668 = float4(transforms.Load<float3>((min(v665, v585) + v584)), 0.0f);
                    float4 v676 = float4(transforms.Load<float3>(((min((v665 + 16u), v585)) + v584)), 0.0f);
                    float4 v685 = float4(transforms.Load<float3>(((min((v665 + 32u), v585)) + v584)), 0.0f);
                    float v689 = v551 ? v526 : v529;
                    float v690 = v551 ? v514 : v517;
                    float v694 = v554 ? v523 : v689;
                    float v698 = v554 ? v511 : v690;
                    bool v702 = v568 == 4u;
                    float v703 = v570 ? v523 : v526;
                    float v704 = v570 ? v511 : v514;
                    v711 = mad(v668.x, v698, (mad(v636.x, v694, (mad(v613.x, v545, mad(v588.x, v546, v538))))));
                    v712 = mad(v668.y, v698, (mad(v636.y, v694, (mad(v613.y, v545, mad(v588.y, v546, v536))))));
                    v713 = mad(v668.z, v698, (mad(v636.z, v694, (mad(v613.z, v545, mad(v588.z, v546, v540))))));
                    v714 = mad(v676.x, v698, (mad(v651.x, v694, (mad(v621.x, v545, mad(v599.x, v546, v537))))));
                    v715 = mad(v676.y, v698, (mad(v651.y, v694, (mad(v621.y, v545, mad(v599.y, v546, v544))))));
                    v716 = mad(v676.z, v698, (mad(v651.z, v694, (mad(v621.z, v545, mad(v599.z, v546, v543))))));
                    v717 = mad(v685.x, v698, (mad(v658.x, v694, (mad(v628.x, v545, mad(v606.x, v546, v541))))));
                    v718 = mad(v685.y, v698, (mad(v658.y, v694, (mad(v628.y, v545, mad(v606.y, v546, v539))))));
                    v719 = mad(v685.z, v698, (mad(v658.z, v694, (mad(v628.z, v545, mad(v606.z, v546, v542))))));
                    if (v702)
                    {
                        break;
                    }
                    else
                    {
                        v535 = v568;
                        v536 = v712;
                        v537 = v714;
                        v538 = v711;
                        v539 = v718;
                        v540 = v713;
                        v541 = v717;
                        v542 = v719;
                        v543 = v716;
                        v544 = v715;
                        v545 = v704;
                        v546 = v703;
                        continue;
                    }
                }
                uint v721 = v371 << 3u;
                float v722 = v533 + v351;
                float v723 = v714 * v438;
                uint4 v728 = uint4(rawView(viewSlot).Load2(((min((v318 + v721), limit)) + offset)), 0u, 0u);
                uint v729 = v728.x;
                uint v730 = v728.y;
                uint4 v733 = uint4(rawView(viewSlot).Load2(((min((v317 + v721), limit)) + offset)), 0u, 0u);
                uint v734 = v733.x;
                uint v735 = v733.y;
                float v737 = float((v729 & 255u));
                float v739 = float(((v729 >> 8u) & 0xffu));
                float v741 = float(((v729 >> 16u) & 0xffu));
                float v743 = float((v729 >> 24u));
                float v745 = float((v730 & 255u));
                float v747 = float(((v730 >> 8u) & 0xffu));
                float v750 = float(((v730 >> 16u) & 0xffu));
                float v752 = float((v730 >> 24u));
                float v753 = v716 * v438;
                float v754 = asfloat(0x3b808081u) * v747;
                float v756 = asfloat(0x3b808081u) * v752;
                float v760 = asfloat(0x3b808081u) * v750;
                float v762 = v712 * v438;
                float v763 = v718 * v438;
                float v764 = ((((((v739 + v737) + v741) + v743) + v745) + v747) + v750) + v752;
                float v766 = exactRcp((mad(v764, asfloat(0x3b808081u), asfloat(0x358637bdu))));
                float v767 = asfloat(0x3b808081u) * v737;
                float v768 = asfloat(0x3b808081u) * v739;
                float v769 = asfloat(0x3b808081u) * v741;
                float v770 = asfloat(0x3b808081u) * v743;
                float v771 = asfloat(0x3b808081u) * v745;
                float v772 = v767 * v766;
                bool v773 = v767 == 0.0f;
                float v775 = v768 * v766;
                bool v776 = v768 == 0.0f;
                float v777 = v776 ? 0.0f : v775;
                float v778 = v771 * v766;
                bool v779 = v771 == 0.0f;
                float v781 = v760 * v766;
                bool v782 = v760 == 0.0f;
                float v783 = v782 ? 0.0f : v781;
                float v784 = v769 * v766;
                bool v785 = v769 == 0.0f;
                float v786 = v785 ? 0.0f : v784;
                float v787 = v770 * v766;
                bool v788 = v770 == 0.0f;
                float v789 = v788 ? 0.0f : v787;
                float v790 = v754 * v766;
                bool v791 = v754 == 0.0f;
                float v792 = v791 ? 0.0f : v790;
                float v793 = v756 * v766;
                bool v794 = v756 == 0.0f;
                float v795 = v794 ? 0.0f : v793;
                v797 = 0u;
                v798 = 0.0f;
                v799 = 0.0f;
                v800 = 0.0f;
                v801 = 0.0f;
                v802 = 0.0f;
                v803 = 0.0f;
                v804 = 0.0f;
                v805 = 0.0f;
                v806 = 0.0f;
                v807 = (v773 ? 0.0f : v772);
                v808 = (v779 ? 0.0f : v778);
                [loop] while (true)
                {
                    uint v809 = v797 << 3u;
                    uint v810 = v797 + 1u;
                    bool v813 = v810 == 2u;
                    bool v816 = v810 == 3u;
                    uint v825 = v810 << 3u;
                    uint v826 = v797 + 2u;
                    bool v828 = v826 == 3u;
                    uint v836 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v809, v734)), 134217727u)))).x)));
                    uint v837 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v809, v735)), 134217727u)))).x)));
                    uint v840 = (v467 + v836) * 48u;
                    float4 v843 = float4(transforms.Load<float3>((min(v840, v585) + v584)), 0.0f);
                    float4 v854 = float4(transforms.Load<float3>(((min((v840 + 16u), v585)) + v584)), 0.0f);
                    float4 v861 = float4(transforms.Load<float3>(((min((v840 + 32u), v585)) + v584)), 0.0f);
                    uint v865 = (v467 + v837) * 48u;
                    float4 v868 = float4(transforms.Load<float3>((min(v865, v585) + v584)), 0.0f);
                    uint v872 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v825, v734)), 134217727u)))).x)));
                    float4 v876 = float4(transforms.Load<float3>(((min((v865 + 16u), v585)) + v584)), 0.0f);
                    float4 v884 = float4(transforms.Load<float3>(((min((v865 + 32u), v585)) + v584)), 0.0f);
                    uint v888 = (v467 + v872) * 48u;
                    float4 v891 = float4(transforms.Load<float3>((min(v888, v585) + v584)), 0.0f);
                    uint v896 = 4095u & (asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v825, v735)), 134217727u)))).x)));
                    float4 v905 = float4(transforms.Load<float3>(((min((v888 + 16u), v585)) + v584)), 0.0f);
                    float4 v913 = float4(transforms.Load<float3>(((min((v888 + 32u), v585)) + v584)), 0.0f);
                    uint v920 = (v467 + v896) * 48u;
                    float4 v923 = float4(transforms.Load<float3>((min(v920, v585) + v584)), 0.0f);
                    float4 v931 = float4(transforms.Load<float3>(((min((v920 + 16u), v585)) + v584)), 0.0f);
                    float4 v940 = float4(transforms.Load<float3>(((min((v920 + 32u), v585)) + v584)), 0.0f);
                    float v944 = v813 ? v786 : v777;
                    float v945 = v813 ? v783 : v792;
                    float v949 = v816 ? v789 : v944;
                    float v953 = v816 ? v795 : v945;
                    bool v957 = v826 == 4u;
                    float v958 = v828 ? v789 : v786;
                    float v959 = v828 ? v795 : v783;
                    v966 = mad(v923.x, v953, (mad(v891.x, v949, (mad(v868.x, v808, mad(v843.x, v807, v801))))));
                    v967 = mad(v923.y, v953, (mad(v891.y, v949, (mad(v868.y, v808, mad(v843.y, v807, v806))))));
                    v968 = mad(v923.z, v953, (mad(v891.z, v949, (mad(v868.z, v808, mad(v843.z, v807, v800))))));
                    v969 = mad(v931.x, v953, (mad(v905.x, v949, (mad(v876.x, v808, mad(v854.x, v807, v805))))));
                    v970 = mad(v931.y, v953, (mad(v905.y, v949, (mad(v876.y, v808, mad(v854.y, v807, v799))))));
                    v971 = mad(v931.z, v953, (mad(v905.z, v949, (mad(v876.z, v808, mad(v854.z, v807, v804))))));
                    v972 = mad(v940.x, v953, (mad(v913.x, v949, (mad(v884.x, v808, mad(v861.x, v807, v798))))));
                    v973 = mad(v940.y, v953, (mad(v913.y, v949, (mad(v884.y, v808, mad(v861.y, v807, v802))))));
                    v974 = mad(v940.z, v953, (mad(v913.z, v949, (mad(v884.z, v808, mad(v861.z, v807, v803))))));
                    if (v957)
                    {
                        break;
                    }
                    else
                    {
                        v797 = v826;
                        v798 = v972;
                        v799 = v970;
                        v800 = v968;
                        v801 = v966;
                        v802 = v973;
                        v803 = v974;
                        v804 = v971;
                        v805 = v969;
                        v806 = v967;
                        v807 = v958;
                        v808 = v959;
                        continue;
                    }
                }
                uint v976 = v379 << 3u;
                float v977 = mad(v969, v439, v723);
                float v978 = v717 * v438;
                float v979 = v719 * v438;
                float v980 = mad(v967, v439, v762);
                float v983 = mad(v971, v439, v753);
                float v984 = mad(v973, v439, v763);
                uint4 v987 = uint4(rawView(viewSlot).Load2(((min((v318 + v976), limit)) + offset)), 0u, 0u);
                uint v988 = v987.x;
                uint v989 = v987.y;
                uint4 v992 = uint4(rawView(viewSlot).Load2(((min((v317 + v976), limit)) + offset)), 0u, 0u);
                uint v993 = v992.x;
                uint v994 = v992.y;
                float v996 = float((v988 & 255u));
                float v998 = float(((v988 >> 8u) & 0xffu));
                float v1000 = float(((v988 >> 16u) & 0xffu));
                float v1002 = float((v988 >> 24u));
                float v1004 = float((v989 & 255u));
                float v1006 = float(((v989 >> 8u) & 0xffu));
                float v1009 = float(((v989 >> 16u) & 0xffu));
                float v1011 = float((v989 >> 24u));
                float v1012 = asfloat(0x3b808081u) * v996;
                float v1013 = asfloat(0x3b808081u) * v998;
                float v1015 = asfloat(0x3b808081u) * v1000;
                float v1016 = asfloat(0x3b808081u) * v1011;
                float v1018 = asfloat(0x3b808081u) * v1002;
                float v1020 = v711 * v438;
                float v1021 = v713 * v438;
                float v1022 = v715 * v438;
                float v1023 = v974 * v439;
                float v1025 = asfloat(0x3b808081u) * v1004;
                float v1026 = asfloat(0x3b808081u) * v1006;
                float v1028 = asfloat(0x3b808081u) * v1009;
                float v1029 = ((((((v998 + v996) + v1000) + v1002) + v1004) + v1006) + v1009) + v1011;
                float v1031 = exactRcp((mad(v1029, asfloat(0x3b808081u), asfloat(0x358637bdu))));
                float v1032 = v1012 * v1031;
                bool v1033 = v1012 == 0.0f;
                float v1035 = v1013 * v1031;
                bool v1036 = v1013 == 0.0f;
                float v1037 = v1036 ? 0.0f : v1035;
                float v1038 = v1025 * v1031;
                bool v1039 = v1025 == 0.0f;
                float v1041 = v1026 * v1031;
                bool v1042 = v1026 == 0.0f;
                float v1043 = v1042 ? 0.0f : v1041;
                float v1044 = v1028 * v1031;
                bool v1045 = v1028 == 0.0f;
                float v1046 = v1045 ? 0.0f : v1044;
                float v1047 = v1015 * v1031;
                bool v1048 = v1015 == 0.0f;
                float v1049 = v1048 ? 0.0f : v1047;
                float v1050 = v1018 * v1031;
                bool v1051 = v1018 == 0.0f;
                float v1052 = v1051 ? 0.0f : v1050;
                float v1053 = v1016 * v1031;
                bool v1054 = v1016 == 0.0f;
                float v1055 = v1054 ? 0.0f : v1053;
                v1057 = 0u;
                v1058 = 0.0f;
                v1059 = 0.0f;
                v1060 = 0.0f;
                v1061 = 0.0f;
                v1062 = 0.0f;
                v1063 = 0.0f;
                v1064 = 0.0f;
                v1065 = 0.0f;
                v1066 = 0.0f;
                v1067 = (v1033 ? 0.0f : v1032);
                v1068 = (v1039 ? 0.0f : v1038);
                [loop] while (true)
                {
                    uint v1069 = v1057 << 3u;
                    uint v1070 = v1057 + 1u;
                    bool v1073 = v1070 == 2u;
                    bool v1076 = v1070 == 3u;
                    uint v1080 = asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v1069, v993)), 134217727u)))).x));
                    uint v1084 = asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v1069, v994)), 134217727u)))).x));
                    uint v1085 = v1070 << 3u;
                    uint v1086 = v1057 + 2u;
                    bool v1088 = v1086 == 3u;
                    uint v1093 = asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v1085, v993)), 134217727u)))).x));
                    uint v1100 = (v467 + (4095u & v1080)) * 48u;
                    float4 v1103 = float4(transforms.Load<float3>((min(v1100, v585) + v584)), 0.0f);
                    uint v1110 = asuint(((bufferView(v556).Load((min((v471 + ubfe(8u, v1085, v994)), 134217727u)))).x));
                    float4 v1114 = float4(transforms.Load<float3>(((min((v1100 + 16u), v585)) + v584)), 0.0f);
                    float4 v1121 = float4(transforms.Load<float3>(((min((v1100 + 32u), v585)) + v584)), 0.0f);
                    uint v1125 = (v467 + (4095u & v1084)) * 48u;
                    float4 v1128 = float4(transforms.Load<float3>((min(v1125, v585) + v584)), 0.0f);
                    float4 v1136 = float4(transforms.Load<float3>(((min((v1125 + 16u), v585)) + v584)), 0.0f);
                    float4 v1144 = float4(transforms.Load<float3>(((min((v1125 + 32u), v585)) + v584)), 0.0f);
                    uint v1148 = (v467 + (4095u & v1093)) * 48u;
                    float4 v1151 = float4(transforms.Load<float3>((min(v1148, v585) + v584)), 0.0f);
                    float4 v1165 = float4(transforms.Load<float3>(((min((v1148 + 16u), v585)) + v584)), 0.0f);
                    float4 v1173 = float4(transforms.Load<float3>(((min((v1148 + 32u), v585)) + v584)), 0.0f);
                    uint v1180 = (v467 + (4095u & v1110)) * 48u;
                    float4 v1183 = float4(transforms.Load<float3>((min(v1180, v585) + v584)), 0.0f);
                    float4 v1191 = float4(transforms.Load<float3>(((min((v1180 + 16u), v585)) + v584)), 0.0f);
                    float4 v1200 = float4(transforms.Load<float3>(((min((v1180 + 32u), v585)) + v584)), 0.0f);
                    float v1204 = v1073 ? v1049 : v1037;
                    float v1205 = v1073 ? v1046 : v1043;
                    float v1209 = v1076 ? v1052 : v1204;
                    float v1213 = v1076 ? v1055 : v1205;
                    bool v1217 = v1086 == 4u;
                    float v1218 = v1088 ? v1052 : v1049;
                    float v1219 = v1088 ? v1055 : v1046;
                    v1226 = mad(v1183.x, v1213, (mad(v1151.x, v1209, (mad(v1128.x, v1068, mad(v1103.x, v1067, v1066))))));
                    v1227 = mad(v1183.y, v1213, (mad(v1151.y, v1209, (mad(v1128.y, v1068, mad(v1103.y, v1067, v1065))))));
                    v1228 = mad(v1183.z, v1213, (mad(v1151.z, v1209, (mad(v1128.z, v1068, mad(v1103.z, v1067, v1064))))));
                    v1229 = mad(v1191.x, v1213, (mad(v1165.x, v1209, (mad(v1136.x, v1068, mad(v1114.x, v1067, v1062))))));
                    v1230 = mad(v1191.y, v1213, (mad(v1165.y, v1209, (mad(v1136.y, v1068, mad(v1114.y, v1067, v1063))))));
                    v1231 = mad(v1191.z, v1213, (mad(v1165.z, v1209, (mad(v1136.z, v1068, mad(v1114.z, v1067, v1061))))));
                    v1232 = mad(v1200.x, v1213, (mad(v1173.x, v1209, (mad(v1144.x, v1068, mad(v1121.x, v1067, v1060))))));
                    v1233 = mad(v1200.y, v1213, (mad(v1173.y, v1209, (mad(v1144.y, v1068, mad(v1121.y, v1067, v1058))))));
                    v1234 = mad(v1200.z, v1213, (mad(v1173.z, v1209, (mad(v1144.z, v1068, mad(v1121.z, v1067, v1059))))));
                    if (v1217)
                    {
                        break;
                    }
                    else
                    {
                        v1057 = v1086;
                        v1058 = v1233;
                        v1059 = v1234;
                        v1060 = v1232;
                        v1061 = v1231;
                        v1062 = v1229;
                        v1063 = v1230;
                        v1064 = v1228;
                        v1065 = v1227;
                        v1066 = v1226;
                        v1067 = v1218;
                        v1068 = v1219;
                        continue;
                    }
                }
                float v1238 = mad(v1227, v445, v980);
                float v1239 = mad(v968, v439, v1021);
                float v1240 = mad(v972, v439, v978);
                float v1241 = mad(v1230, v445, mad(v970, v439, v1022));
                float v1242 = mad(v1233, v445, v984);
                float v1243 = v1238 * v1238;
                float v1244 = mad(v1226, v445, mad(v966, v439, v1020));
                float v1245 = mad(v1229, v445, v977);
                float v1246 = v1241 * v1241;
                float v1247 = v1023 + v979;
                if (raw)
                {
                    v1253 = (rawView(viewSlot).Load((40u + offset)));
                }
                else
                {
                    v1253 = 0u;
                }
                if (!raw)
                {
                    v1259 = (constantView(viewSlot, 2u).z);
                }
                else
                {
                    v1259 = v1253;
                }
                if (raw)
                {
                    v1265 = (rawView(viewSlot).Load((48u + offset)));
                }
                else
                {
                    v1265 = 0u;
                }
                if (!raw)
                {
                    v1271 = (constantView(viewSlot, 3u).x);
                }
                else
                {
                    v1271 = v1265;
                }
                float v1272 = mad(v1228, v445, v1239);
                float v1275 = mad(v1231, v445, v983);
                float v1276 = mad(v1232, v445, v1240);
                float v1278 = mad(v1272, v1272, mad(v1244, v1244, v1243));
                float v1279 = mad(v1234, v445, v1247);
                float v1280 = mad(v1275, v1275, mad(v1245, v1245, v1246));
                float v1281 = mad(v1276, v1276, (v1242 * v1242));
                if (raw)
                {
                    v1287 = (rawView(viewSlot).Load((84u + offset)));
                }
                else
                {
                    v1287 = 0u;
                }
                if (!raw)
                {
                    v1293 = (constantView(viewSlot, 5u).y);
                }
                else
                {
                    v1293 = v1287;
                }
                if (raw)
                {
                    v1299 = (rawView(viewSlot).Load((96u + offset)));
                }
                else
                {
                    v1299 = 0u;
                }
                if (!raw)
                {
                    v1305 = (constantView(viewSlot, 6u).x);
                }
                else
                {
                    v1305 = v1299;
                }
                uint v1322 = 16u & (v371 << 4u);
                uint v1325 = 16u & (v362 << 4u);
                uint v1336 = rawView(viewSlot).Load(((min((v316 + v363), limit)) + offset));
                uint v1340 = rawView(viewSlot).Load(((min((v316 + v372), limit)) + offset));
                uint v1341 = 16u & (v379 << 4u);
                float v1348 = sqrt((asfloat(0x3eaaaaabu) * ((v1280 + v1278) + mad(v1279, v1279, v1281))));
                uint v1349 = (rawView(viewSlot).Load(((min((v1271 + (131068u & (v371 << 1u))), limit)) + offset))) >> v1322;
                uint v1356 = rawView(viewSlot).Load(((min((v1259 + v381), limit)) + offset));
                uint v1357 = (rawView(viewSlot).Load(((min((v1271 + (131068u & (v379 << 1u))), limit)) + offset))) >> v1341;
                uint v1364 = (rawView(viewSlot).Load(((min((v1271 + (131068u & (v362 << 1u))), limit)) + offset))) >> v1325;
                uint4 v1369 = uint4(rawView(viewSlot).Load2(((min(((v473 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1370 = v1369.x;
                uint v1371 = v1369.y;
                uint v1380 = v1293 & 255u;
                float v1382 = mad(v445, f16tof32(v1357), (mad(v438, f16tof32(v1364), (v439 * f16tof32(v1349)))));
                uint v1386 = rawView(viewSlot).Load(((min((v316 + v381), limit)) + offset));
                float v1387 = min(v1382, v722);
                uint v1388 = 2891336453u + (v388 * 747796405u);
                uint v1393 = ((v1388 >> (4u + (v1388 >> 28u))) ^ v1388) * 277803737u;
                uint v1394 = v1393 >> 22u;
                uint v1397 = 63u & (v1394 ^ v1393);
                float v1400 = f16tof32((v1305 >> 16u));
                float v1403 = float((v1394 ^ (16777215u & v1393)));
                uint v1409 = codeWords[(v1397 << 1u)];
                uint v1413 = codeWords[(((v1397 << 3u) + 4u) >> 2u)];
                float v1415 = mad(v1387, (mad((asfloat(0x33800000u) * v1403), (1.0f - v1400), v1400)), (-v1387));
                uint v1419 = rawView(viewSlot).Load(((min((v1259 + v372), limit)) + offset));
                float v1422 = asfloat(0x3b808081u) * v438;
                float v1423 = (mad(v1415, f16tof32(v1305), v1387)) * v1348;
                float v1428 = v1422 * (float(((v1336 >> 16u) & 0xffu)));
                uint v1433 = rawView(viewSlot).Load(((min((v1259 + v363), limit)) + offset));
                float v1434 = mad(v439, (asfloat(0x3b808081u) * (float((v1340 & 255u)))), (v1422 * (float((v1336 & 255u)))));
                float v1435 = max(0.0f, v1423);
                float v1436 = mad(v439, (asfloat(0x3b808081u) * (float(((v1340 >> 16u) & 0xffu)))), v1428);
                uint v1443 = 1192405134u + (4201498105u * v1388);
                uint v1448 = ((v1443 >> (4u + (v1443 >> 28u))) ^ v1443) * 277803737u;
                float v1453 = asfloat(0x33800000u) * (float(((v1448 >> 22u) ^ (16777215u & v1448))));
                bool v1454 = !(v1453 < (mad(v445, (asfloat(0x3b808081u) * (float((v1386 & 255u)))), v1434)));
                float v1455 = v1422 * (float(((v1336 >> 8u) & 0xffu)));
                float v1461 = mad(v439, (asfloat(0x3b808081u) * (float(((v1340 >> 8u) & 0xffu)))), v1455);
                bool v1468 = !(v1453 < (mad(v445, (asfloat(0x3b808081u) * (float(((v1386 >> 8u) & 0xffu)))), v1461)));
                bool v1470 = !(v1453 < (mad(v445, (asfloat(0x3b808081u) * (float(((v1386 >> 16u) & 0xffu)))), v1436)));
                uint v1473 = 2891336453u + (v1388 * 747796405u);
                float v1477 = mad(v439, (asfloat(0x3b808081u) * (float((v1419 & 255u)))), (v1422 * (float((v1433 & 255u)))));
                uint v1486 = ((v1473 >> (4u + (v1473 >> 28u))) ^ v1473) * 277803737u;
                float v1496 = v1422 * (float(((v1433 >> 16u) & 0xffu)));
                float v1498 = v1422 * (float(((v1433 >> 8u) & 0xffu)));
                float v1503 = asfloat(0x33800000u) * (float(((v1486 >> 22u) ^ (16777215u & v1486))));
                float v1504 = mad(v439, (asfloat(0x3b808081u) * (float(((v1419 >> 8u) & 0xffu)))), v1498);
                bool v1509 = !(v1503 < (mad(v445, (asfloat(0x3b808081u) * (float((v1356 & 255u)))), v1477)));
                float v1510 = mad(v439, (asfloat(0x3b808081u) * (float(((v1419 >> 16u) & 0xffu)))), v1496);
                uint4 v1515 = uint4(rawView(viewSlot).Load2(((min(((v502 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1516 = v1515.x;
                uint v1517 = v1515.y;
                uint v1518 = v1509 ? 1u : 0u;
                float v1524 = f16tof32((v1370 >> 16u));
                float v1525 = v1524 * v438;
                uint4 v1528 = uint4(rawView(viewSlot).Load2(((min(((v506 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1529 = v1528.x;
                uint v1530 = v1528.y;
                bool v1531 = !(v1503 < (mad(v445, (asfloat(0x3b808081u) * (float(((v1356 >> 8u) & 0xffu)))), v1504)));
                bool v1533 = !(v1503 < (mad(v445, (asfloat(0x3b808081u) * (float(((v1356 >> 16u) & 0xffu)))), v1510)));
                float v1534 = float(v1380);
                uint v1536 = (uint)v1533;
                uint v1537 = ((v1531 ? 1u : 0u) + v1518) + v1536;
                float v1538 = exactRcp(v1534);
                float v1539 = float(v1537);
                float v1540 = v1539 * v1538;
                bool v1541 = v1539 == 0.0f;
                float v1543 = trunc((v1541 ? 0.0f : v1540));
                uint v1551 = (uint(v1543) + ((uint)((abs((mad(v1534, (-v1543), v1539)))) >= v1534))) * v1380;
                float v1554 = f16tof32(v1370);
                float v1555 = v1554 * v438;
                uint v1559 = instances.Load(((min((instanceBase + 240u), v18)) + instanceBias));
                float v1561 = -1.0f + float(v472);
                uint v1565 = instances.Load(((min((instanceBase + 200u), v18)) + instanceBias));
                uint v1570 = instances.Load(((min((instanceBase + 80u), v18)) + instanceBias));
                float v1572 = -1.0f + float(v257);
                uint v1573 = asuint(v1572);
                float v1574 = exactRcp(v1572);
                uint v1575 = asuint(v1574);
                bool v1578 = (((v1573 >> 23u) & 0xffu) - 1u) <= 250u;
                if (v1578)
                {
                    uint v1581 = (v1573 & 8388607u) | 8388608u;
                    float v1590 = ((asfloat((v1575 & 2147483647u))) * (asfloat((v1573 & 2139095040u)))) * asfloat(0x34000000u);
                    uint v1594 = uint(int((round(((float(int((v1581 * ((v1575 & 8388607u) | 8388608u))))) * v1590)))));
                    uint v1595 = v1575 - v1594;
                    uint v1599 = (v1581 * ((v1595 & 8388607u) | 8388608u)) << 1u;
                    bool v1601 = int(v1599) > int(v1581);
                    bool v1604 = int(v1599) < int((0u - v1581));
                    uint v1605 = v1604 ? 1u : 0u;
                    v1608 = ((v1595 - (v1601 ? 1u : 0u)) + v1605);
                }
                else
                {
                    v1608 = v1575;
                }
                float v1609 = asfloat(v1608);
                uint v1613 = (v1559 + v473) * 36u;
                uint v1615 = (v15 >> 26u) & 12u;
                uint v1616 = 0x7fffffc0u - v1615;
                float4 v1619 = float4(stream.Load<float3>((min(v1613, v1616) + v1615)), 0.0f);
                float v1620 = v1619.x;
                float v1621 = v1619.y;
                float v1622 = v1619.z;
                uint v1623 = (v1559 + v502) * 36u;
                float4 v1626 = float4(stream.Load<float3>((min(v1623, v1616) + v1615)), 0.0f);
                float v1627 = v1626.x;
                float v1628 = v1626.y;
                float v1629 = v1626.z;
                uint v1630 = (v1559 + v506) * 36u;
                float4 v1634 = float4(stream.Load<float3>(((min((v1630 + 12u), v1616)) + v1615)), 0.0f);
                uint v1645 = uint(mad(v1561, v1609, 0.5f));
                bool v1647 = ((v1570 >> 5u) & 0x1u) == 1u;
                uint v1648 = v1645 + v473;
                uint v1649 = v1645 + v506;
                bool v1650 = (v1570 & 32u) == 0u;
                uint4 v1656 = uint4(rawView(viewSlot).Load2(((min(((v1648 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1657 = v1656.x;
                uint v1659 = (v1559 + v1648) * 36u;
                float4 v1663 = float4(stream.Load<float3>(((min((v1659 + 12u), v1616)) + v1615)), 0.0f);
                float4 v1674 = float4(stream.Load<float3>((min(v1659, v1616) + v1615)), 0.0f);
                float v1675 = v1674.x;
                float v1676 = v1674.y;
                float v1677 = v1674.z;
                float v1678 = f16tof32(v1516);
                uint v1680 = v1645 + v502;
                float4 v1684 = float4(stream.Load<float3>(((min((v1623 + 12u), v1616)) + v1615)), 0.0f);
                float v1696 = f16tof32(v1529);
                float4 v1701 = float4(stream.Load<float3>(((min((v1613 + 12u), v1616)) + v1615)), 0.0f);
                uint4 v1712 = uint4(rawView(viewSlot).Load2(((min(((v1680 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1713 = v1712.x;
                uint v1718 = (v1559 + v1680) * 36u;
                float4 v1721 = float4(stream.Load<float3>((min(v1718, v1616) + v1615)), 0.0f);
                float v1722 = v1721.x;
                float v1723 = v1721.y;
                float v1724 = v1721.z;
                uint4 v1727 = uint4(rawView(viewSlot).Load2(((min(((v1649 << 3u) + v334), limit)) + offset)), 0u, 0u);
                uint v1728 = v1727.x;
                uint v1730 = (v1559 + v1649) * 36u;
                float4 v1734 = float4(stream.Load<float3>(((min((v1730 + 12u), v1616)) + v1615)), 0.0f);
                float4 v1746 = float4(stream.Load<float3>(((min((v1718 + 12u), v1616)) + v1615)), 0.0f);
                float v1756 = float((((stream.Load(((min((v1659 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1765 = float((((stream.Load(((min((v1730 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1769 = v1629 - v1622;
                float4 v1773 = float4(stream.Load<float3>((min(v1730, v1616) + v1615)), 0.0f);
                float v1774 = v1773.x;
                float v1775 = v1773.y;
                float v1776 = v1773.z;
                float v1778 = float((((stream.Load(((min((v1718 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1785 = v1628 - v1621;
                float v1789 = mad(v438, (asfloat(0x3b808081u) * v1756), (v439 * (asfloat(0x3b808081u) * v1778)));
                float v1791 = float((((stream.Load(((min((v1623 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1794 = mad(v445, (asfloat(0x3b808081u) * v1765), v1789);
                float4 v1797 = float4(stream.Load<float3>((min(v1630, v1616) + v1615)), 0.0f);
                float v1798 = v1797.x;
                float v1799 = v1797.y;
                float v1800 = v1797.z;
                float v1806 = float((((stream.Load(((min((v1613 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1809 = mad(v438, (asfloat(0x3b808081u) * v1806), (v439 * (asfloat(0x3b808081u) * v1791)));
                float v1811 = float((((stream.Load(((min((v1630 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                float v1814 = mad(v445, (asfloat(0x3b808081u) * v1811), v1809);
                float v1818 = mad(v445, v1774, (mad(v439, v1722, (v1675 * v438))));
                float v1819 = mad(v445, v1775, (mad(v439, v1723, (v1676 * v438))));
                float v1820 = mad(v445, v1776, (mad(v439, v1724, (v1677 * v438))));
                float v1823 = v1799 - v1621;
                float v1825 = v1798 - v1620;
                float v1826 = mad(v445, (v1799 - v1634.y), (mad(v439, (v1628 - v1684.y), ((v1621 - v1701.y) * v438))));
                float v1827 = mad(v445, (v1800 - v1634.z), (mad(v439, (v1629 - v1684.z), ((v1622 - v1701.z) * v438))));
                float v1829 = v1627 - v1620;
                float v1830 = mad(v445, (v1798 - v1634.x), (mad(v439, (v1627 - v1684.x), ((v1620 - v1701.x) * v438))));
                float v1831 = v1800 - v1622;
                float v1832 = mad(v445, v1800, (mad(v439, v1629, (v1622 * v438))));
                float v1833 = mad(v445, v1798, (mad(v439, v1627, (v1620 * v438))));
                float v1835 = mad(v445, v1799, (mad(v439, v1628, (v1621 * v438))));
                float v1836 = v1820 - v1832;
                float v1837 = v1818 - v1833;
                float v1839 = v1819 - v1835;
                float v1842 = rsqrt((max((mad(v1769, v1769, (mad(v1829, v1829, (v1785 * v1785))))), asfloat(0x00800000u))));
                float v1845 = v1842 * v1785;
                float v1846 = v1842 * v1829;
                float v1847 = v1842 * v1769;
                float v1852 = max(0.0009765625f, (sqrt((mad(v1836, v1836, (mad(v1839, v1839, (v1837 * v1837))))))));
                float v1854 = -(mad(v1831, v1847, (mad(v1825, v1846, (v1823 * v1845)))));
                float v1855 = mad(v1854, v1845, v1823);
                float v1856 = mad(v1854, v1846, v1825);
                float v1857 = mad(v1854, v1847, v1831);
                float v1862 = rsqrt((max((mad(v1857, v1857, (mad(v1856, v1856, (v1855 * v1855))))), asfloat(0x00800000u))));
                float v1863 = v1857 * v1862;
                float v1864 = v1856 * v1862;
                float v1865 = v1855 * v1862;
                float v1876 = mad(v1865, v1847, (-(v1863 * v1845)));
                float v1878 = mad(v1863, v1846, (-(v1864 * v1847)));
                float v1883 = mad(v1864, v1845, (-(v1865 * v1846)));
                float v1886 = mad(v445, f16tof32(v1728), (mad(v439, f16tof32(v1713), (f16tof32(v1657) * v438))));
                float v1887 = mad(v445, (v1774 - v1734.x), (mad(v439, (v1722 - v1746.x), ((v1675 - v1663.x) * v438))));
                float v1890 = f16tof32((v1516 >> 16u));
                float v1892 = v1678 - v1554;
                float v1893 = f16tof32(v1517);
                float v1894 = f16tof32(v1371);
                float v1895 = v1893 - v1894;
                float v1896 = f16tof32(v1530);
                float v1897 = v1896 - v1894;
                float v1901 = mad(v445, (v1775 - v1734.y), (mad(v439, (v1723 - v1746.y), ((v1676 - v1663.y) * v438))));
                float v1906 = f16tof32((v1529 >> 16u));
                float v1911 = mad(v445, (v1776 - v1734.z), (mad(v439, (v1724 - v1746.z), ((v1677 - v1663.z) * v438))));
                float v1912 = v1886 - (mad(v445, v1696, mad(v439, v1678, v1555)));
                float v1915 = mad(v439, (f16tof32((v1713 >> 16u))), ((f16tof32((v1657 >> 16u))) * v438));
                float v1919 = mad(v445, (f16tof32((v1728 >> 16u))), v1915);
                float v1921 = v1919 - (mad(v445, v1906, mad(v439, v1890, v1525)));
                float v1930 = mad(v445, f16tof32(v1727.y), (mad(v439, f16tof32(v1712.y), (f16tof32(v1656.y) * v438))));
                float v1931 = v1930 - (mad(v445, v1896, (mad(v439, v1893, (v1894 * v438)))));
                float v1934 = max(asfloat(0x34000000u), (sqrt((mad(v1931, v1931, (mad(v1921, v1921, (v1912 * v1912))))))));
                float v1935 = exactRcp(v1934);
                float v1936 = v1935 * v1912;
                float v1937 = v1935 * v1921;
                float v1938 = v1935 * v1931;
                float v1939 = v1890 - v1524;
                float v1940 = min(v1934, v1435);
                bool v1942 = 0.0009765625f < v1940;
                float v1944 = v1942 ? v1940 : 0.0f;
                float v1947 = rsqrt((max((mad(v1895, v1895, (mad(v1892, v1892, (v1939 * v1939))))), asfloat(0x00800000u))));
                float v1948 = v1906 - v1524;
                float v1949 = v1947 * v1939;
                float v1950 = v1947 * v1892;
                float v1951 = v1696 - v1554;
                float v1952 = v1947 * v1895;
                float v1956 = -(mad(v1897, v1952, (mad(v1951, v1950, (v1948 * v1949)))));
                float v1957 = mad(v1956, v1949, v1948);
                float v1958 = mad(v1956, v1950, v1951);
                float v1959 = mad(v1956, v1952, v1897);
                float v1964 = rsqrt((max((mad(v1959, v1959, (mad(v1958, v1958, (v1957 * v1957))))), asfloat(0x00800000u))));
                float v1965 = f16tof32(v1565);
                float v1966 = v1958 * v1964;
                float v1967 = v1959 * v1964;
                float v1968 = v1957 * v1964;
                float v1973 = mad(v1967, v1950, (-(v1966 * v1952)));
                float v1975 = mad(v1966, v1949, (-(v1968 * v1950)));
                float v1977 = mad(v1968, v1952, (-(v1967 * v1949)));
                if (v1650)
                {
                    v2004 = 0.0f;
                    v2005 = 0.0f;
                    v2006 = 0.0f;
                }
                else
                {
                    float v1980 = mad(v1814, (-v1965), v1965);
                    float v1985 = (v1944 * asfloat(v1409)) * v1980;
                    float v1986 = (v1944 * asfloat(v1413)) * v1980;
                    float v1990 = mad(v1986, v1966, (v1985 * v1950));
                    float v1991 = mad(v1986, v1968, (v1985 * v1949));
                    float v1992 = mad(v1986, v1967, (v1985 * v1952));
                    v2004 = (mad(v1279, v1992, (mad(v1242, v1991, (v1990 * v1276)))));
                    v2005 = (mad(v1275, v1992, (mad(v1241, v1991, (v1990 * v1245)))));
                    v2006 = (mad(v1272, v1992, (mad(v1238, v1991, (v1990 * v1244)))));
                }
                float v2007 = v2005 + v1839;
                float v2008 = v2004 + v1836;
                float v2009 = v2006 + v1837;
                float v2017 = rsqrt((max(asfloat(0x34000000u), (mad(v2008, v2008, (mad(v2009, v2009, (v2007 * v2007))))))));
                float v2018 = v2017 * v2007;
                float v2019 = v2017 * v2009;
                float v2020 = v2017 * v2008;
                float v2021 = v2018 * v1852;
                float v2022 = v2019 * v1852;
                float v2023 = v2020 * v1852;
                float v2024 = mad(v2019, v1852, v1833);
                float v2025 = mad(v2018, v1852, v1835);
                float v2027 = mad(v2020, v1852, v1832);
                float v2031 = max(asfloat(0x34000000u), (sqrt((mad(v2023, v2023, (mad(v2022, v2022, (v2021 * v2021))))))));
                float v2032 = exactRcp(v2031);
                float v2033 = min(v2031, v1435);
                bool v2034 = 0.0009765625f < v2033;
                float v2035 = v2032 * v2022;
                float v2036 = v2034 ? v2033 : 0.0f;
                float v2037 = v2032 * v2021;
                float v2038 = v2032 * v2023;
                float v2039 = v2035 * v2036;
                float v2040 = v2037 * v2036;
                float v2041 = v2038 * v2036;
                float v2042 = mad(v2035, v2036, v1833);
                float v2043 = mad(v2037, v2036, v1835);
                float v2044 = mad(v2038, v2036, v1832);
                bool v2046 = asfloat(0x3f7fbe77u) > (abs((mad(v1938, v1975, (mad(v1936, v1977, (v1937 * v1973)))))));
                if (v2046)
                {
                    float v2052 = mad(v1977, v1938, (-(v1975 * v1936)));
                    float v2055 = mad(v1975, v1937, (-(v1973 * v1938)));
                    float v2058 = mad(v1973, v1936, (-(v1977 * v1937)));
                    float v2062 = rsqrt((max(asfloat(0x34000000u), (mad(v2058, v2058, (mad(v2055, v2055, (v2052 * v2052))))))));
                    v2067 = (v2062 * v2058);
                    v2068 = (v2062 * v2055);
                    v2069 = (v2062 * v2052);
                }
                else
                {
                    v2067 = v1952;
                    v2068 = v1950;
                    v2069 = v1949;
                }
                float v2070 = v2069 * v1949;
                if (raw)
                {
                    v2076 = (rawView(viewSlot).Load((168u + offset)));
                }
                else
                {
                    v2076 = 0u;
                }
                if (!raw)
                {
                    v2082 = (constantView(viewSlot, 10u).z);
                }
                else
                {
                    v2082 = v2076;
                }
                float v2086 = mad(v2067, v1952, mad(v2068, v1950, v2070));
                float v2087 = mad(v2067, v1967, (mad(v2068, v1966, (v2069 * v1968))));
                float v2091 = mad(v2087, v1864, (v2086 * v1846));
                float v2092 = mad(v2087, v1865, (v2086 * v1845));
                float v2093 = mad(v2087, v1863, (v2086 * v1847));
                bool v2094 = v2082 != 3u;
                if (v2094)
                {
                    v2194 = v1878;
                    v2195 = v1876;
                    v2196 = v1883;
                }
                else
                {
                    if (raw)
                    {
                        v2101 = (rawView(viewSlot).Load((188u + offset)));
                    }
                    else
                    {
                        v2101 = 0u;
                    }
                    if (!raw)
                    {
                        v2107 = (constantView(viewSlot, 11u).w);
                    }
                    else
                    {
                        v2107 = v2101;
                    }
                    bool v2108 = v2107 == 0u;
                    if (v2108)
                    {
                        v2160 = 0u;
                        v2161 = -1.0f;
                        v2162 = -1.0f;
                        v2163 = -1.0f;
                    }
                    else
                    {
                        uint v2116 = rawView(viewSlot).Load(((min((v2107 + v363), limit)) + offset));
                        uint v2120 = rawView(viewSlot).Load(((min((v2107 + v372), limit)) + offset));
                        uint v2124 = rawView(viewSlot).Load(((min((v2107 + v381), limit)) + offset));
                        float v2144 = mad((float(((v2120 >> 8u) & 0xffu))), v439, ((float(((v2116 >> 8u) & 0xffu))) * v438));
                        float v2147 = mad((float((v2120 & 255u))), v439, ((float((v2116 & 255u))) * v438));
                        float v2148 = mad((float(((v2120 >> 16u) & 0xffu))), v439, ((float(((v2116 >> 16u) & 0xffu))) * v438));
                        float v2152 = asfloat(0x3b808081u) * (mad((float(((v2124 >> 8u) & 0xffu))), v445, v2144));
                        float v2154 = asfloat(0x3b808081u) * (mad((float(((v2124 >> 16u) & 0xffu))), v445, v2148));
                        float v2156 = mad((asfloat(0x3b808081u) * (mad((float((v2124 & 255u))), v445, v2147))), 2.0f, -1.0f);
                        v2160 = 0xffffffffu;
                        v2161 = mad(v2154, 2.0f, -1.0f);
                        v2162 = mad(v2152, 2.0f, -1.0f);
                        v2163 = v2156;
                    }
                    bool v2164 = 0xffffffffu == v2160;
                    if (v2164)
                    {
                        float v2171 = rsqrt((max((mad(v2161, v2161, (mad(v2163, v2163, (v2162 * v2162))))), asfloat(0x00800000u))));
                        v2176 = (v2171 * v2162);
                        v2177 = (v2171 * v2163);
                        v2178 = (v2171 * v2161);
                        v2179 = 0xffffffffu;
                    }
                    else
                    {
                        v2176 = v1878;
                        v2177 = v1876;
                        v2178 = v1883;
                        v2179 = 0u;
                    }
                    bool v2180 = 0xffffffffu == v2179;
                    if (v2180)
                    {
                        v2194 = (mad(v1275, v2178, (mad(v1241, v2176, (v2177 * v1245)))));
                        v2195 = (mad(v1272, v2178, (mad(v1238, v2176, (v2177 * v1244)))));
                        v2196 = (mad(v1279, v2178, (mad(v1242, v2176, (v2177 * v1276)))));
                    }
                    else
                    {
                        v2194 = v2176;
                        v2195 = v2177;
                        v2196 = v2178;
                    }
                }
                float v2207 = mad(v2091, v2020, (-(v2093 * v2019)));
                float v2210 = mad(v2093, v2018, (-(v2092 * v2020)));
                float v2212 = exactRcp(((abs(v2194) + abs(v2195)) + abs(v2196)));
                float v2215 = mad(v2092, v2019, (-(v2091 * v2018)));
                uint v2224 = v1570 & 136u;
                bool v2225 = v2224 != 0u;
                float v2226 = v2195 * v2212;
                bool v2227 = v2195 == 0.0f;
                float v2230 = v2196 * (-v2212);
                bool v2231 = v2196 == 0.0f;
                uint v2234 = asuint((saturate((v2231 ? 0.0f : v2230))));
                float v2235 = v2194 * v2212;
                bool v2236 = v2194 == 0.0f;
                bool v2239 = 0.0f <= (v2227 ? 0.0f : v2226);
                uint v2242 = v2234 ^ 2147483648u;
                bool v2244 = 0.0f <= (v2236 ? 0.0f : v2235);
                uint v2249 = (f32tof16(v455) << 16u) | (f32tof16(v452) & 65535u);
                float v2251 = saturate((mad((mad(v2195, v2212, (asfloat((v2239 ? v2234 : v2242))))), 0.5f, 0.5f)));
                float v2254 = rsqrt((max(asfloat(0x34000000u), (mad(v2215, v2215, (mad(v2210, v2210, (v2207 * v2207))))))));
                uint v2255 = uint((mad(4095.0f, saturate(v438), 0.5f)));
                float v2259 = saturate((mad((mad(v2194, v2212, (asfloat((v2244 ? v2234 : v2242))))), 0.5f, 0.5f)));
                float v2264 = v2254 * v2215;
                float v2265 = v2254 * v2207;
                float v2266 = v2254 * v2210;
                uint v2271 = 16777215u & (((uint((mad(4095.0f, saturate(v439), 0.5f)))) << 12u) | v2255);
                uint v2276 = (((uint(mad(255.0f, v2251, 0.5f))) << 16u) | v157) | ((uint(mad(255.0f, v2259, 0.5f))) << 24u);
                float v2278 = mad(v2265, v2020, (-(v2264 * v2018)));
                float v2280 = mad(v2264, v2019, (-(v2266 * v2020)));
                float v2282 = mad(v2266, v2018, (-(v2265 * v2019)));
                uint v2284 = (v15 >> 20u) & 12u;
                uint v2285 = 0x7fffffc0u - v2284;
                uint v2287 = (min((v22 + ((item << 3u) + (item << 2u))), v2285)) + v2284;
                result.Store3(v2287, uint3(v2276, v2271, v2249));
                // Keep the packed words for every segment with v2225. They straddle
                // a 16-byte row, so clamp and wrap each address independently.
                uint v2294 = 0u, v2298 = 0u;
                if (!v2225)
                {
                    v2416 = 0.0f;
                    v2417 = 0.0f;
                    v2418 = 0.0f;
                }
                else
                {
                    v2294 = instances.Load(((min((instanceBase + 208u), v18)) + instanceBias));
                    v2298 = instances.Load(((min((instanceBase + 204u), v18)) + instanceBias));
                    float v2300 = f16tof32(v2298);
                    float v2302 = mad((-v2300), v1814, v2300);
                    bool v2304 = (abs(f16tof32(v2294))) > 0.0f;
                    bool v2306 = abs(v2302) > 0.0f;
                    float v2308 = f16tof32((v2298 >> 16u));
                    float v2310 = mad((-v2308), v1814, v2308);
                    bool v2311 = v2306 && v2304;
                    if (v2311)
                    {
                        float v2316 = (4.0f * v1944) * f16tof32(v2294);
                        float v2318 = frac(v2316);
                        bool v2319 = v2318 >= 1.0f;
                        float v2320 = v2319 ? asfloat(0x3f7fffffu) : v2318;
                        uint v2322 = 747796405u * (v388 + uint(v2316));
                        uint v2323 = 2891336453u + v2322;
                        uint v2324 = 3639132858u + v2322;
                        uint v2333 = ((v2323 >> (4u + (v2323 >> 28u))) ^ v2323) * 277803737u;
                        uint v2334 = ((v2324 >> (4u + (v2324 >> 28u))) ^ v2324) * 277803737u;
                        uint v2339 = 63u & ((v2333 >> 22u) ^ v2333);
                        uint v2340 = 63u & ((v2334 >> 22u) ^ v2334);
                        float v2358 = asfloat((codeWords[(v2339 << 1u)]));
                        float v2361 = asfloat((codeWords[(((v2339 << 3u) + 4u) >> 2u)]));
                        float v2366 = (mad(v2320, ((asfloat((codeWords[(((v2340 << 3u) + 4u) >> 2u)]))) - v2361), v2361)) * v2302;
                        v2368 = v2366;
                        v2369 = ((mad(v2320, ((asfloat((codeWords[(v2340 << 1u)]))) - v2358), v2358)) * v2302);
                    }
                    else
                    {
                        v2368 = 0.0f;
                        v2369 = 0.0f;
                    }
                    float v2371 = f16tof32((v2294 >> 16u));
                    bool v2372 = 0.0f < v2371;
                    bool v2373 = 0.0f > v2371;
                    bool v2374 = v2372 || v2373;
                    bool v2375 = 0.0f < v2310;
                    bool v2376 = 0.0f > v2310;
                    bool v2377 = v2375 || v2376;
                    bool v2378 = v2377 && v2374;
                    if (v2378)
                    {
                        float v2382 = mad(asfloat(0x33800000u), v1403, (v2371 * v1944));
                        float v2384 = v2382 - trunc(v2382);
                        float v2387 = (v2384 - round(v2384)) * asfloat(0x40c90fdbu);
                        v2393 = (mad(cos(v2387), v2310, v2368));
                        v2394 = (mad(sin(v2387), v2310, v2369));
                    }
                    else
                    {
                        v2393 = v2368;
                        v2394 = v2369;
                    }
                    float v2396 = f16tof32((v1565 >> 16u));
                    bool v2397 = 0.0f == v2396;
                    if (v2397)
                    {
                        v2405 = 1.0f;
                    }
                    else
                    {
                        float v2399 = exactRcp(v2396);
                        v2405 = (saturate((mad((v1944 + v1944), v2399, -1.0f))));
                    }
                    float v2406 = v2405 * v2394;
                    float v2407 = v2405 * v2393;
                    v2416 = (mad(v2407, v2266, (v2406 * v2278)));
                    v2417 = (mad(v2407, v2264, (v2406 * v2282)));
                    v2418 = (mad(v2407, v2265, (v2406 * v2280)));
                }
                float v2419 = v2018 * v2018;
                if (raw)
                {
                    v2425 = (rawView(viewSlot).Load((32u + offset)));
                }
                else
                {
                    v2425 = 0u;
                }
                if (!raw)
                {
                    v2431 = (constantView(viewSlot, 2u).x);
                }
                else
                {
                    v2431 = v2425;
                }
                float v2432 = mad(v2020, v1944, v1832);
                float v2443 = v2417 + v2432;
                float v2444 = mad(v2020, v2020, mad(v2019, v2019, v2419));
                bool v2447 = v2431 == 0u;
                float v2449 = (sqrt((max(0.0f, (v2444 * v2444))))) + v2444;
                float v2450 = mad(v2018, v1944, v1835);
                float v2452 = v2418 + v2450;
                float v2455 = exactRcp((max(asfloat(0x358637bdu), (sqrt((v2449 * v2449))))));
                float v2456 = mad(v2019, v1944, v1833);
                float v2457 = v2416 + v2456;
                float v2458 = v2455 * v2449;
                float v2459 = ((mad((-v2019), v1944, v2039)) * 0.5f) * v2458;
                float v2460 = ((mad((-v2020), v1944, v2041)) * 0.5f) * v2458;
                float v2461 = ((mad((-v2018), v1944, v2040)) * 0.5f) * v2458;
                if (v2447)
                {
                    v2722 = v363;
                    v2723 = v372;
                    v2724 = v381;
                    v2725 = 0.0f;
                    v2726 = 0.0f;
                    v2727 = 0.0f;
                    v2728 = 0.0f;
                    v2729 = 0u;
                    v2730 = 0u;
                }
                else
                {
                    if (raw)
                    {
                        v2468 = (rawView(viewSlot).Load((80u + offset)));
                    }
                    else
                    {
                        v2468 = 0u;
                    }
                    if (!raw)
                    {
                        v2474 = (constantView(viewSlot, 5u).x);
                    }
                    else
                    {
                        v2474 = v2468;
                    }
                    if (raw)
                    {
                        v2480 = (rawView(viewSlot).Load((120u + offset)));
                    }
                    else
                    {
                        v2480 = 0u;
                    }
                    if (!raw)
                    {
                        v2486 = (constantView(viewSlot, 7u).z);
                    }
                    else
                    {
                        v2486 = v2480;
                    }
                    uint v2487 = v2474 & 7u;
                    bool v2489 = v2487 == 3u;
                    uint v2492 = 2891336453u + (((v2486 + 1u) + v274) * 747796405u);
                    uint v2497 = ((v2492 >> (4u + (v2492 >> 28u))) ^ v2492) * 277803737u;
                    uint v2499 = (v2497 >> 22u) ^ v2497;
                    if (v2489)
                    {
                        v2521 = (v2499 * 747796405u);
                        v2522 = 2891336453u + v2521;
                        v2523 = v2522 >> 28u;
                        v2524 = 4u + v2523;
                        v2525 = v2522 >> v2524;
                        v2526 = v2525 ^ v2522;
                        v2527 = v2522 * 747796405u;
                        v2528 = v2526 * 277803737u;
                        v2529 = 2891336453u + v2527;
                        v2530 = v2528 >> 22u;
                        v2531 = v2529 >> 28u;
                        v2532 = v2530 ^ v2528;
                        v2533 = 4u + v2531;
                        v2534 = 63u & v2532;
                        v2535 = v2534 << 3u;
                        v2536 = v2534 << 1u;
                        v2538 = codeWords[v2536];
                        v2539 = v2535 + 4u;
                        v2540 = v2539 >> 2u;
                        v2542 = codeWords[v2540];
                        v2543 = asfloat(v2538);
                        v2544 = v2543 * v1845;
                        v2545 = v2543 * v1846;
                        v2546 = v2543 * v1847;
                        v2547 = asfloat(v2542);
                        v2548 = mad(v2547, v1865, v2544);
                        v2549 = v2529 >> v2533;
                        v2550 = mad(v2547, v1864, v2545);
                        v2551 = mad(v2547, v1863, v2546);
                        v2552 = v2548 * v2548;
                        v2553 = v2549 ^ v2529;
                        v2554 = mad(v2550, v2550, v2552);
                        v2555 = v2553 * 277803737u;
                        v2556 = mad(v2551, v2551, v2554);
                        v2557 = max(v2556, asfloat(0x00800000u));
                        v2558 = rsqrt(v2557);
                        v2559 = v2555 >> 22u;
                        v2560 = v2559 ^ v2555;
                        v2561 = v2558 * v2550;
                        v2562 = v2558 * v2548;
                        v2563 = v2558 * v2551;
                        v2564 = 1u & v2560;
                        v2566 = v2561;
                        v2567 = v2564;
                        v2568 = v2563;
                        v2569 = v2562;
                    }
                    else
                    {
                        bool v2501 = v2487 != 1u;
                        if (v2501)
                        {
                            bool v2504 = v2487 != 2u;
                            if (v2504)
                            {
                                uint v2509 = 2891336453u + (747796405u * v2499);
                                uint v2514 = 277803737u * ((v2509 >> (4u + (v2509 >> 28u))) ^ v2509);
                                v2566 = v1846;
                                v2567 = (1u & ((v2514 >> 22u) ^ v2514));
                                v2568 = v1847;
                                v2569 = v1845;
                            }
                            else
                            {
                                v2521 = (v2499 * 747796405u);
                                v2522 = 2891336453u + v2521;
                                v2523 = v2522 >> 28u;
                                v2524 = 4u + v2523;
                                v2525 = v2522 >> v2524;
                                v2526 = v2525 ^ v2522;
                                v2527 = v2522 * 747796405u;
                                v2528 = v2526 * 277803737u;
                                v2529 = 2891336453u + v2527;
                                v2530 = v2528 >> 22u;
                                v2531 = v2529 >> 28u;
                                v2532 = v2530 ^ v2528;
                                v2533 = 4u + v2531;
                                v2534 = 63u & v2532;
                                v2535 = v2534 << 3u;
                                v2536 = v2534 << 1u;
                                v2538 = codeWords[v2536];
                                v2539 = v2535 + 4u;
                                v2540 = v2539 >> 2u;
                                v2542 = codeWords[v2540];
                                v2543 = asfloat(v2538);
                                v2544 = v2543 * v1845;
                                v2545 = v2543 * v1846;
                                v2546 = v2543 * v1847;
                                v2547 = asfloat(v2542);
                                v2548 = mad(v2547, v1865, v2544);
                                v2549 = v2529 >> v2533;
                                v2550 = mad(v2547, v1864, v2545);
                                v2551 = mad(v2547, v1863, v2546);
                                v2552 = v2548 * v2548;
                                v2553 = v2549 ^ v2529;
                                v2554 = mad(v2550, v2550, v2552);
                                v2555 = v2553 * 277803737u;
                                v2556 = mad(v2551, v2551, v2554);
                                v2557 = max(v2556, asfloat(0x00800000u));
                                v2558 = rsqrt(v2557);
                                v2559 = v2555 >> 22u;
                                v2560 = v2559 ^ v2555;
                                v2561 = v2558 * v2550;
                                v2562 = v2558 * v2548;
                                v2563 = v2558 * v2551;
                                v2564 = 1u & v2560;
                                v2566 = v2561;
                                v2567 = v2564;
                                v2568 = v2563;
                                v2569 = v2562;
                            }
                        }
                        else
                        {
                            v2566 = v2278;
                            v2567 = 0u;
                            v2568 = v2282;
                            v2569 = v2280;
                        }
                    }
                    if (raw)
                    {
                        v2575 = (rawView(viewSlot).Load((36u + offset)));
                    }
                    else
                    {
                        v2575 = 0u;
                    }
                    if (!raw)
                    {
                        v2581 = (constantView(viewSlot, 2u).y);
                    }
                    else
                    {
                        v2581 = v2575;
                    }
                    uint v2586 = rawView(viewSlot).Load(((min((v2581 + v363), limit)) + offset));
                    uint v2591 = rawView(viewSlot).Load(((min((v2581 + v372), limit)) + offset));
                    uint v2596 = rawView(viewSlot).Load(((min((v2581 + v381), limit)) + offset));
                    float v2600 = -(mad(v2568, v1883, (mad(v2566, v1876, (v2569 * v1878)))));
                    float v2601 = mad(v2600, v1878, v2569);
                    float v2602 = mad(v2600, v1876, v2566);
                    float v2603 = mad(v2600, v1883, v2568);
                    float v2611 = (mad(asfloat(0x3cc9d9b5u), (float((v2586 & 255u))), asfloat(0xc0490fdbu))) * v438;
                    float v2618 = mad((mad(asfloat(0x3cc9d9b5u), (float((v2591 & 255u))), asfloat(0xc0490fdbu))), v439, v2611);
                    float v2621 = mad((mad(asfloat(0x3cc9d9b5u), (float((v2596 & 255u))), asfloat(0xc0490fdbu))), v445, v2618);
                    float v2625 = rsqrt((max((mad(v2603, v2603, (mad(v2602, v2602, (v2601 * v2601))))), asfloat(0x00800000u))));
                    float v2628 = mad(v2621, asfloat(0x3e22f983u), (-(trunc((asfloat(0x3e22f983u) * v2621)))));
                    float v2629 = v2601 * v2625;
                    float v2631 = v2603 * v2625;
                    float v2633 = v2602 * v2625;
                    float v2637 = (v2628 - round(v2628)) * asfloat(0x40c90fdbu);
                    float v2638 = cos(v2637);
                    float v2641 = sin(v2637);
                    float v2651 = mad((mad(v2631, v1878, (-(v2629 * v1883)))), v2641, (v2638 * v2633));
                    float v2652 = mad((mad(v2633, v1883, (-(v2631 * v1876)))), v2641, (v2638 * v2629));
                    float v2657 = mad((mad(v2629, v1876, (-(v2633 * v1878)))), v2641, (v2638 * v2631));
                    float v2660 = exactRcp(((abs(v2652) + abs(v2651)) + abs(v2657)));
                    float v2661 = v2651 * v2660;
                    bool v2662 = v2651 == 0.0f;
                    float v2664 = v2652 * v2660;
                    bool v2665 = v2652 == 0.0f;
                    float v2668 = v2657 * (-v2660);
                    bool v2669 = v2657 == 0.0f;
                    uint v2672 = asuint((saturate((v2669 ? 0.0f : v2668))));
                    bool v2673 = 0.0f <= (v2662 ? 0.0f : v2661);
                    bool v2674 = 0.0f <= (v2665 ? 0.0f : v2664);
                    uint v2681 = v2672 ^ 2147483648u;
                    float v2695 = mad(asfloat(0x3cc9d9b5u), (float(((v2591 >> 8u) & 0xffu))), asfloat(0xc0490fdbu));
                    float v2696 = (mad(asfloat(0x3cc9d9b5u), (float(((v2586 >> 8u) & 0xffu))), asfloat(0xc0490fdbu))) * v438;
                    float v2699 = (mad(asfloat(0x3cc9d9b5u), (float((v2586 >> 24u))), asfloat(0xc0490fdbu))) * v438;
                    float v2700 = mad(asfloat(0x3cc9d9b5u), (float(((v2591 >> 16u) & 0xffu))), asfloat(0xc0490fdbu));
                    float v2701 = (mad(asfloat(0x3cc9d9b5u), (float(((v2586 >> 16u) & 0xffu))), asfloat(0xc0490fdbu))) * v438;
                    float v2707 = mad((mad(asfloat(0x3cc9d9b5u), (float((v2591 >> 24u))), asfloat(0xc0490fdbu))), v439, v2699);
                    float v2708 = mad(asfloat(0x3cc9d9b5u), (float(((v2596 >> 16u) & 0xffu))), asfloat(0xc0490fdbu));
                    float v2711 = mad(asfloat(0x3cc9d9b5u), (float(((v2596 >> 8u) & 0xffu))), asfloat(0xc0490fdbu));
                    float v2715 = mad((mad(asfloat(0x3cc9d9b5u), (float((v2596 >> 24u))), asfloat(0xc0490fdbu))), v445, v2707);
                    uint v2718 = (uint((mad(63.5f, (mad(v2652, v2660, (asfloat((v2674 ? v2672 : v2681))))), 64.0f)))) << 7u;
                    uint v2719 = v2718 | (uint((mad(63.5f, (mad(v2651, v2660, (asfloat((v2673 ? v2672 : v2681))))), 64.0f))));
                    v2722 = asuint(v2631);
                    v2723 = asuint(v2629);
                    v2724 = asuint(v2633);
                    v2725 = v2621;
                    v2726 = v2715;
                    v2727 = (mad(v2708, v445, mad(v2700, v439, v2701)));
                    v2728 = (mad(v2711, v445, mad(v2695, v439, v2696)));
                    v2729 = v2719;
                    v2730 = v2567;
                }
                uint v2731 = v1454 ? 1u : 0u;
                uint v2734 = (uint)v1470;
                bool v2737 = v2431 != 0u;
                uint3 v2742 = instanceTriple(instanceBase + 96u, instanceBias);
                uint v2743 = v2742.x;
                bool v2745 = 0u != v2730;
                uint v2749 = v2742.y;
                uint v2755 = v2742.z;
                uint v2764 = f32tof16(v1827) << 16u;
                uint v2766 = (uint((mad(3.0f, saturate(v1814), 0.5f)))) << 30u;
                float v2768 = f16tof32(v2743);
                float v2769 = v1833 - v2768;
                bool v2774 = v257 < 3u;
                float v2776 = exactRcp((f16tof32((v2743 >> 16u))));
                float v2777 = exactRcp((f16tof32((v2749 >> 16u))));
                float v2778 = v2769 * v2776;
                bool v2779 = v2769 == 0.0f;
                float v2781 = saturate((v2779 ? 0.0f : v2778));
                float v2782 = f16tof32(v2749);
                float v2783 = v1835 - v2782;
                float v2784 = exactRcp((f16tof32((v2755 >> 16u))));
                bool v2785 = 0.5f <= v2781;
                float v2786 = v2783 * v2777;
                bool v2787 = v2783 == 0.0f;
                float v2789 = saturate((v2787 ? 0.0f : v2786));
                float v2790 = f16tof32(v2755);
                float v2791 = v1832 - v2790;
                bool v2792 = 0.5f <= v2789;
                float v2793 = v2791 * v2784;
                bool v2794 = v2791 == 0.0f;
                float v2796 = saturate((v2794 ? 0.0f : v2793));
                bool v2797 = 0.5f <= v2796;
                uint v2806 = (f32tof16(v1830) << 16u) | (uint((mad(65535.0f, v2781, (v2785 ? 0.5f : 0.0f)))));
                uint v2807 = (f32tof16(v1826) << 16u) | (uint((mad(65535.0f, v2789, (v2792 ? 0.5f : 0.0f)))));
                uint v2809 = v2729 << 16u;
                uint v2810 = (uint((mad(65535.0f, v2796, (v2797 ? 0.5f : 0.0f))))) | v2764;
                uint v2813 = ((12u & (((v1537 - v1551) & 255u) << 2u)) | (((v1468 ? 1u : 0u) + v2731) + v2734)) | v2809;
                uint v2815 = (v2813 | (v2745 ? 16u : 0u)) | v2766;
                uint v2817 = min(v273, v2285) + v2284;
                result.Store4(v2817, uint4(v2806, v2807, v2810, v2815));
                if (v2774)
                {
                    v3849 = v1833;
                    v3850 = v1835;
                    v3851 = v1832;
                    v3852 = v1794;
                    v3853 = v1887;
                    v3854 = v1901;
                    v3855 = v1911;
                    v3856 = v1944;
                    v3857 = v1938;
                    v3858 = v1937;
                    v3859 = v1936;
                    v3860 = v2722;
                    v3861 = v2723;
                    v3862 = v2724;
                    v3863 = v2457;
                    v3864 = v2443;
                    v3865 = v2452;
                    v3866 = v2460;
                    v3867 = v2459;
                    v3868 = v2461;
                    v3869 = 0.0f;
                    v3870 = v2458;
                    v3871 = v2729;
                    v3872 = -0.0f;
                    v3873 = 0.0f;
                    v3874 = 0.0f;
                    v3875 = 0.0f;
                }
                else
                {
                    uint v2819 = 4294967280u + v273;
                    float v2820 = exactRcp(v1423);
                    uint v2821 = v1565 >> 16u;
                    v2825 = 0u;
                    v2826 = 2u;
                    v2827 = v1833;
                    v2828 = v1835;
                    v2829 = v1832;
                    v2830 = v1794;
                    v2831 = v1887;
                    v2832 = v1901;
                    v2833 = v1911;
                    v2834 = v1944;
                    v2835 = v1938;
                    v2836 = v1937;
                    v2837 = v1936;
                    v2838 = v1966;
                    v2839 = v1968;
                    v2840 = v2722;
                    v2841 = v1967;
                    v2842 = v2723;
                    v2843 = v2724;
                    v2844 = v2024;
                    v2845 = v2025;
                    v2846 = v2027;
                    v2847 = v2036;
                    v2848 = v2042;
                    v2849 = v2043;
                    v2850 = v2044;
                    v2851 = v1818;
                    v2852 = v1819;
                    v2853 = v1820;
                    v2854 = v2456;
                    v2855 = v2450;
                    v2856 = v2432;
                    v2857 = v2457;
                    v2858 = v2443;
                    v2859 = v2452;
                    v2860 = v2460;
                    v2861 = v2459;
                    v2862 = v2461;
                    v2863 = 0.0f;
                    v2864 = v2458;
                    v2865 = v1886;
                    v2866 = v1919;
                    v2867 = v1930;
                    v2868 = v2729;
                    v2869 = v445;
                    v2870 = v439;
                    v2871 = v438;
                    v2872 = -0.0f;
                    v2873 = 0.0f;
                    v2874 = 0.0f;
                    v2875 = 0.0f;
                    v2876 = v2020;
                    v2877 = v2018;
                    v2878 = v2019;
                    [loop] while (true)
                    {
                        float v2881 = mad((v1561 * float(v2826)), v1609, 0.5f);
                        // These three lookups are independent of the optional normal update.
                        uint v3001 = uint(v2881);
                        uint v3002 = v3001 + v473;
                        uint v3003 = v3001 + v502;
                        uint v3004 = v3001 + v506;
                        uint4 v3013 = uint4(rawView(viewSlot).Load2(((min(((v3002 << 3u) + v334), limit)) + offset)), 0u, 0u);
                        uint4 v3018 = uint4(rawView(viewSlot).Load2(((min(((v3003 << 3u) + v334), limit)) + offset)), 0u, 0u);
                        uint4 v3036 = uint4(rawView(viewSlot).Load2(((min(((v3004 << 3u) + v334), limit)) + offset)), 0u, 0u);
                        if (v2737)
                        {
                            float v2884 = v2834 * v2820;
                            bool v2885 = v2834 == 0.0f;
                            float v2887 = saturate((v2885 ? 0.0f : v2884));
                            float v2895 = trunc((3.0f * v2887));
                            float v2896 = mad(v1275, v2835, (mad(v1241, v2836, (v2837 * v1245))));
                            float v2897 = mad(v1272, v2835, (mad(v1238, v2836, (v2837 * v1244))));
                            float v2898 = mad(v1279, v2835, (mad(v1242, v2836, (v2837 * v1276))));
                            uint v2899 = uint(v2895);
                            float v2900 = asfloat(v2842);
                            float v2903 = mad(3.0f, v2887, (-v2895));
                            bool v2905 = 1u == v2899;
                            float v2906 = asfloat(v2843);
                            uint v2908 = min(3u, (1u + v2899));
                            float v2909 = v2905 ? v2728 : v2725;
                            float v2910 = asfloat(v2840);
                            bool v2912 = 1u == v2908;
                            float v2913 = -(mad(v2910, v2898, (mad(v2906, v2897, (v2900 * v2896)))));
                            float v2914 = mad(v2913, v2896, v2900);
                            float v2915 = mad(v2913, v2897, v2906);
                            float v2916 = mad(v2913, v2898, v2910);
                            float v2917 = v2912 ? v2728 : v2725;
                            bool v2918 = 2u == v2899;
                            float v2919 = v2918 ? v2727 : v2909;
                            bool v2920 = 2u == v2908;
                            float v2921 = v2920 ? v2727 : v2917;
                            bool v2922 = 3u == v2899;
                            float v2923 = v2922 ? v2726 : v2919;
                            bool v2924 = 3u == v2908;
                            float v2930 = mad(((v2924 ? v2726 : v2921) - v2923), v2903, v2923);
                            float v2932 = rsqrt((max((mad(v2916, v2916, (mad(v2915, v2915, (v2914 * v2914))))), asfloat(0x00800000u))));
                            float v2935 = v2916 * v2932;
                            float v2937 = v2914 * v2932;
                            float v2939 = v2915 * v2932;
                            float v2942 = mad(v2930, asfloat(0x3e22f983u), (-(trunc((asfloat(0x3e22f983u) * v2930)))));
                            float v2948 = (v2942 - round(v2942)) * asfloat(0x40c90fdbu);
                            float v2949 = cos(v2948);
                            float v2956 = sin(v2948);
                            float v2960 = mad((mad(v2935, v2896, (-(v2937 * v2898)))), v2956, (v2949 * v2939));
                            float v2961 = mad((mad(v2939, v2898, (-(v2935 * v2897)))), v2956, (v2949 * v2937));
                            float v2962 = mad((mad(v2937, v2897, (-(v2939 * v2896)))), v2956, (v2949 * v2935));
                            float v2968 = exactRcp(((abs(v2961) + abs(v2960)) + abs(v2962)));
                            float v2969 = v2960 * v2968;
                            bool v2970 = v2960 == 0.0f;
                            float v2973 = v2962 * (-v2968);
                            bool v2974 = v2962 == 0.0f;
                            uint v2977 = asuint((saturate((v2974 ? 0.0f : v2973))));
                            float v2978 = v2961 * v2968;
                            bool v2979 = v2961 == 0.0f;
                            bool v2981 = 0.0f <= (v2970 ? 0.0f : v2969);
                            uint v2982 = v2977 ^ 2147483648u;
                            bool v2984 = 0.0f <= (v2979 ? 0.0f : v2978);
                            uint v2994 = (uint((mad(63.5f, (mad(v2961, v2968, (asfloat((v2984 ? v2977 : v2982))))), 64.0f)))) << 7u;
                            uint v2995 = v2994 | (uint((mad(63.5f, (mad(v2960, v2968, (asfloat((v2981 ? v2977 : v2982))))), 64.0f))));
                            v2997 = asuint(v2935);
                            v2998 = asuint(v2937);
                            v2999 = asuint(v2939);
                            v3000 = v2995;
                        }
                        else
                        {
                            v2997 = v2840;
                            v2998 = v2842;
                            v2999 = v2843;
                            v3000 = v2868;
                        }
                        uint v3014 = v3013.x;
                        uint v3019 = v3018.x;
                        uint v3023 = (v1559 + v3002) * 36u;
                        uint v3033 = stream.Load(((min((v3023 + 32u), v1616)) + v1615));
                        uint v3037 = v3036.x;
                        float v3051 = mad(v2870, (f16tof32((v3019 >> 16u))), ((f16tof32((v3014 >> 16u))) * v2871));
                        float v3057 = mad(v2869, f16tof32(v3037), (mad(v2870, f16tof32(v3019), (f16tof32(v3014) * v2871))));
                        float v3060 = mad(asfloat(0x3b002008u), (float((1023u & v3033))), -1.0f);
                        float v3061 = v3057 - v2865;
                        float v3064 = mad(v2869, (f16tof32((v3037 >> 16u))), v3051);
                        float v3065 = float(((v3033 >> 20u) & 0x3ffu));
                        float v3066 = mad(asfloat(0x3b002008u), (float(((v3033 >> 10u) & 0x3ffu))), -1.0f);
                        float v3070 = v3064 - v2866;
                        float v3072 = mad(v2869, f16tof32(v3036.y), (mad(v2870, f16tof32(v3018.y), (f16tof32(v3013.y) * v2871))));
                        float v3075 = (1.0f - abs(v3060)) - abs(v3066);
                        float v3076 = asfloat(0x3a802008u) * v3065;
                        float v3078 = v3072 - v2867;
                        uint v3081 = asuint((saturate((-v3075))));
                        float v3084 = max(asfloat(0x34000000u), (sqrt((mad(v3078, v3078, (mad(v3070, v3070, (v3061 * v3061))))))));
                        float v3085 = exactRcp(v3084);
                        v3086 = v3085 * v3070;
                        v3087 = v3085 * v3061;
                        v3088 = v3085 * v3078;
                        uint v3090 = (v1559 + v3004) * 36u;
                        float4 v3094 = float4(stream.Load<float3>(((min((v3090 + 12u), v1616)) + v1615)), 0.0f);
                        uint v3102 = stream.Load(((min((v3090 + 32u), v1616)) + v1615));
                        float v3108 = float(((v3102 >> 20u) & 0x3ffu));
                        float v3109 = mad(asfloat(0x3b002008u), (float((1023u & v3102))), -1.0f);
                        float v3110 = mad(asfloat(0x3b002008u), (float(((v3102 >> 10u) & 0x3ffu))), -1.0f);
                        bool v3114 = 0.0f <= v3109;
                        float v3116 = (1.0f - abs(v3109)) - abs(v3110);
                        uint v3119 = asuint((saturate((-v3116))));
                        uint v3120 = v3119 ^ 2147483648u;
                        bool v3122 = 0.0f <= v3110;
                        float v3124 = (asfloat((v3114 ? v3120 : v3119))) + v3109;
                        bool v3126 = 0.0f <= v3060;
                        uint v3127 = (v1559 + v3003) * 36u;
                        float4 v3131 = float4(stream.Load<float3>(((min((v3127 + 12u), v1616)) + v1615)), 0.0f);
                        float4 v3142 = float4(stream.Load<float3>((min(v3127, v1616) + v1615)), 0.0f);
                        float v3143 = v3142.x;
                        float v3144 = v3142.y;
                        float v3145 = v3142.z;
                        float v3147 = (asfloat((v3122 ? v3120 : v3119))) + v3110;
                        uint v3148 = v3081 ^ 2147483648u;
                        bool v3150 = 0.0f <= v3066;
                        float v3153 = (asfloat((v3126 ? v3148 : v3081))) + v3060;
                        float v3157 = (asfloat((v3150 ? v3148 : v3081))) + v3066;
                        float v3161 = rsqrt((max((mad(v3116, v3116, (mad(v3124, v3124, (v3147 * v3147))))), asfloat(0x00800000u))));
                        float v3164 = v3147 * v3161;
                        float v3165 = v3124 * v3161;
                        float v3167 = rsqrt((max((mad(v3075, v3075, (mad(v3153, v3153, (v3157 * v3157))))), asfloat(0x00800000u))));
                        float v3168 = v3161 * v3116;
                        float v3169 = v3153 * v3167;
                        uint v3174 = stream.Load(((min((v3127 + 32u), v1616)) + v1615));
                        float4 v3177 = float4(stream.Load<float3>((min(v3090, v1616) + v1615)), 0.0f);
                        float v3178 = v3177.x;
                        float v3179 = v3177.y;
                        float v3180 = v3177.z;
                        float v3181 = v3157 * v3167;
                        float v3182 = v3167 * v3075;
                        float v3196 = float(((v3174 >> 20u) & 0x3ffu));
                        float v3198 = float((((stream.Load(((min((v3090 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                        float v3199 = mad(asfloat(0x3b002008u), (float((1023u & v3174))), -1.0f);
                        float v3200 = mad(asfloat(0x3b002008u), (float(((v3174 >> 10u) & 0x3ffu))), -1.0f);
                        float v3202 = asfloat(0x3a802008u) * v3196;
                        bool v3206 = 0.0f <= v3199;
                        float v3208 = asfloat(0x3a802008u) * v3108;
                        float v3211 = (1.0f - abs(v3199)) - abs(v3200);
                        uint v3215 = asuint((saturate((-v3211))));
                        uint v3217 = v3215 ^ 2147483648u;
                        bool v3219 = 0.0f <= v3200;
                        float v3220 = exactRcp((max(asfloat(0x358637bdu), (asfloat(0x3a802008u) * ((v3196 + v3065) + v3108)))));
                        float v3222 = (asfloat((v3206 ? v3217 : v3215))) + v3199;
                        float v3226 = (asfloat((v3219 ? v3217 : v3215))) + v3200;
                        float v3231 = rsqrt((max((mad(v3211, v3211, (mad(v3222, v3222, (v3226 * v3226))))), asfloat(0x00800000u))));
                        float v3232 = v3226 * v3231;
                        float v3233 = v3222 * v3231;
                        float v3238 = (mad(v3164, v3208, (mad(v3232, v3202, (v3181 * v3076))))) * v3220;
                        float v3239 = (mad(v3165, v3208, (mad(v3233, v3202, (v3169 * v3076))))) * v3220;
                        float v3243 = v3231 * v3211;
                        float v3248 = (mad(v3168, v3208, (mad(v3243, v3202, (v3182 * v3076))))) * v3220;
                        float v3251 = 1.0f - (mad(v3182, v3248, (mad(v3169, v3239, (v3181 * v3238)))));
                        float v3255 = min((max((mad((asfloat(0x3b102409u) * v3065), v3251, 1.0f)), 0.0f)), 10.0f);
                        float v3256 = log2(v2871) * v3255;
                        bool v3257 = v3255 == 0.0f;
                        float v3260 = exp2((v3257 ? 0.0f : v3256));
                        float v3263 = 1.0f - (mad(v3168, v3248, (mad(v3165, v3239, (v3164 * v3238)))));
                        float v3264 = 1.0f - (mad(v3243, v3248, (mad(v3233, v3239, (v3232 * v3238)))));
                        float v3269 = min((max((mad((asfloat(0x3b102409u) * v3108), v3263, 1.0f)), 0.0f)), 10.0f);
                        float v3271 = min((max((mad((asfloat(0x3b102409u) * v3196), v3264, 1.0f)), 0.0f)), 10.0f);
                        float v3272 = log2(v2869) * v3269;
                        bool v3273 = v3269 == 0.0f;
                        float v3275 = log2(v2870) * v3271;
                        bool v3276 = v3271 == 0.0f;
                        float v3278 = exp2((v3273 ? 0.0f : v3272));
                        float v3279 = exp2((v3276 ? 0.0f : v3275));
                        float v3281 = (v3279 + v3260) + v3278;
                        float v3282 = exactRcp(v3281);
                        bool v3283 = asfloat(0x358637bdu) > v3281;
                        float v3284 = v3260 * v3282;
                        bool v3285 = v3260 == 0.0f;
                        bool v3286 = v3282 == 0.0f;
                        bool v3287 = v3285 || v3286;
                        float v3288 = v3287 ? 0.0f : v3284;
                        float v3289 = v3278 * v3282;
                        bool v3290 = v3278 == 0.0f;
                        bool v3291 = v3290 || v3286;
                        float v3292 = v3291 ? 0.0f : v3289;
                        float v3293 = v3283 ? v2871 : v3288;
                        float v3294 = v3283 ? v2869 : v3292;
                        float v3297 = mad(asfloat(0x3f2aaaabu), (v3293 - v438), v438);
                        float v3298 = v3279 * v3282;
                        bool v3299 = v3279 == 0.0f;
                        bool v3300 = v3299 || v3286;
                        float v3301 = v3300 ? 0.0f : v3298;
                        float v3302 = mad(asfloat(0x3f2aaaabu), (v3294 - v445), v445);
                        float v3304 = float((((stream.Load(((min((v3127 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                        float v3306 = v3283 ? v2870 : v3301;
                        float v3310 = mad(asfloat(0x3f2aaaabu), (v3306 - v439), v439);
                        float v3312 = float((((stream.Load(((min((v3023 + 28u), v1616)) + v1615))) >> 16u) & 0xffu));
                        float4 v3315 = float4(stream.Load<float3>((min(v3023, v1616) + v1615)), 0.0f);
                        float v3316 = v3315.x;
                        float v3317 = v3315.y;
                        float v3318 = v3315.z;
                        float4 v3322 = float4(stream.Load<float3>(((min((v3023 + 12u), v1616)) + v1615)), 0.0f);
                        float v3327 = mad(v3293, (asfloat(0x3b808081u) * v3312), (v3306 * (asfloat(0x3b808081u) * v3304)));
                        v3328 = mad(v3294, (asfloat(0x3b808081u) * v3198), v3327);
                        float v3333 = mad(v3294, v3178, (mad(v3306, v3143, (v3293 * v3316))));
                        float v3334 = mad(v3294, v3180, (mad(v3306, v3145, (v3293 * v3318))));
                        float v3335 = v3333 - v2851;
                        float v3337 = v3334 - v2853;
                        float v3342 = mad(v3294, v3179, (mad(v3306, v3144, (v3293 * v3317))));
                        float v3343 = v3342 - v2852;
                        float v3347 = max(0.0009765625f, (sqrt((mad(v3337, v3337, (mad(v3343, v3343, (v3335 * v3335))))))));
                        v3351 = mad(v3294, (v3178 - v3094.x), (mad(v3306, (v3143 - v3131.x), ((v3316 - v3322.x) * v3293))));
                        v3355 = mad(v3294, (v3179 - v3094.y), (mad(v3306, (v3144 - v3131.y), ((v3317 - v3322.y) * v3293))));
                        v3361 = mad(v3294, (v3180 - v3094.z), (mad(v3306, (v3145 - v3131.z), ((v3318 - v3322.z) * v3293))));
                        float v3364 = min(v3084, (max(0.0f, (v1423 - v2834))));
                        bool v3365 = 0.0009765625f < v3364;
                        float v3366 = v3365 ? v3364 : 0.0f;
                        v3367 = v3366 + v2834;
                        if (v1647)
                        {
                            float v3377 = mad(v3087, v2841, (-(v3088 * v2838)));
                            float v3380 = mad(v3088, v2839, (-(v3086 * v2841)));
                            float v3383 = mad(v3086, v2838, (-(v3087 * v2839)));
                            float v3388 = mad(v2830, (-v1965), v1965);
                            float v3389 = rsqrt((max(asfloat(0x34000000u), (mad(v3383, v3383, (mad(v3380, v3380, (v3377 * v3377))))))));
                            float v3390 = (v3366 * asfloat(v1409)) * v3388;
                            float v3391 = (v3366 * asfloat(v1413)) * v3388;
                            float v3392 = v3389 * v3377;
                            float v3393 = v3389 * v3380;
                            float v3394 = v3389 * v3383;
                            float v3401 = mad(v3394, v3086, (-(v3392 * v3088)));
                            float v3404 = mad(v3393, v3088, (-(v3394 * v3087)));
                            float v3406 = mad(v3392, v3087, (-(v3393 * v3086)));
                            float v3407 = mad(v3391, v3401, (v3390 * v3393));
                            float v3408 = mad(v3391, v3404, (v3390 * v3392));
                            float v3409 = mad(v3391, v3406, (v3390 * v3394));
                            v3420 = v3401;
                            v3421 = v3404;
                            v3422 = v3406;
                            v3423 = (mad(v1279, v3409, (mad(v1242, v3408, (v3407 * v1276)))));
                            v3424 = (mad(v1275, v3409, (mad(v1241, v3408, (v3407 * v1245)))));
                            v3425 = (mad(v1272, v3409, (mad(v1238, v3408, (v3407 * v1244)))));
                        }
                        else
                        {
                            v3420 = v2838;
                            v3421 = v2839;
                            v3422 = v2841;
                            v3423 = 0.0f;
                            v3424 = 0.0f;
                            v3425 = 0.0f;
                        }
                        float v3426 = v3424 + v3343;
                        float v3427 = v3423 + v3337;
                        float v3428 = v3425 + v3335;
                        float v3433 = rsqrt((max(asfloat(0x34000000u), (mad(v3427, v3427, (mad(v3428, v3428, (v3426 * v3426))))))));
                        float v3434 = v3433 * v3426;
                        float v3435 = v3433 * v3428;
                        float v3436 = v3433 * v3427;
                        float v3437 = mad(v3434, v3347, v2845);
                        float v3438 = mad(v3435, v3347, v2844);
                        float v3439 = mad(v3436, v3347, v2846);
                        float v3440 = v3437 - v2849;
                        float v3441 = v3438 - v2848;
                        float v3442 = v3439 - v2850;
                        float v3447 = max(asfloat(0x34000000u), (sqrt((mad(v3442, v3442, (mad(v3441, v3441, (v3440 * v3440))))))));
                        float v3448 = exactRcp(v3447);
                        float v3454 = min(v3447, (max(0.0f, (v1423 - v2847))));
                        bool v3455 = 0.0009765625f < v3454;
                        float v3456 = v3455 ? v3454 : 0.0f;
                        float v3457 = mad((v3441 * v3448), v3456, v2848);
                        float v3458 = mad((v3440 * v3448), v3456, v2849);
                        float v3459 = mad((v3442 * v3448), v3456, v2850);
                        float v3460 = v3456 + v2847;
                        if (v2225)
                        {
                            uint v3466 = v2294;
                            uint v3470 = v2298;
                            float v3472 = f16tof32(v3470);
                            float v3474 = mad((-v3472), v2830, v3472);
                            bool v3476 = (abs(f16tof32(v3466))) > 0.0f;
                            bool v3478 = abs(v3474) > 0.0f;
                            float v3480 = f16tof32((v3470 >> 16u));
                            float v3482 = mad((-v3480), v2830, v3480);
                            bool v3483 = v3478 && v3476;
                            if (v3483)
                            {
                                float v3488 = (4.0f * v3367) * f16tof32(v3466);
                                float v3490 = frac(v3488);
                                bool v3491 = v3490 >= 1.0f;
                                float v3492 = v3491 ? asfloat(0x3f7fffffu) : v3490;
                                uint v3494 = (v388 + uint(v3488)) * 747796405u;
                                uint v3495 = 2891336453u + v3494;
                                uint v3496 = 3639132858u + v3494;
                                uint v3505 = ((v3495 >> (4u + (v3495 >> 28u))) ^ v3495) * 277803737u;
                                uint v3506 = ((v3496 >> (4u + (v3496 >> 28u))) ^ v3496) * 277803737u;
                                uint v3511 = 63u & ((v3505 >> 22u) ^ v3505);
                                uint v3512 = 63u & ((v3506 >> 22u) ^ v3506);
                                float v3530 = asfloat((codeWords[(v3511 << 1u)]));
                                float v3533 = asfloat((codeWords[(((v3511 << 3u) + 4u) >> 2u)]));
                                float v3538 = (mad(v3492, ((asfloat((codeWords[(((v3512 << 3u) + 4u) >> 2u)]))) - v3533), v3533)) * v3474;
                                v3540 = v3538;
                                v3541 = ((mad(v3492, ((asfloat((codeWords[(v3512 << 1u)]))) - v3530), v3530)) * v3474);
                            }
                            else
                            {
                                v3540 = 0.0f;
                                v3541 = 0.0f;
                            }
                            float v3543 = f16tof32((v3466 >> 16u));
                            bool v3544 = 0.0f < v3543;
                            bool v3545 = 0.0f > v3543;
                            bool v3546 = v3544 || v3545;
                            bool v3547 = 0.0f < v3482;
                            bool v3548 = 0.0f > v3482;
                            bool v3549 = v3547 || v3548;
                            bool v3550 = v3549 && v3546;
                            if (v3550)
                            {
                                float v3554 = mad(asfloat(0x33800000u), v1403, (v3543 * v3367));
                                float v3556 = v3554 - trunc(v3554);
                                float v3559 = (v3556 - round(v3556)) * asfloat(0x40c90fdbu);
                                v3565 = (mad(cos(v3559), v3482, v3540));
                                v3566 = (mad(sin(v3559), v3482, v3541));
                            }
                            else
                            {
                                v3565 = v3540;
                                v3566 = v3541;
                            }
                            float v3567 = f16tof32(v2821);
                            bool v3568 = 0.0f == v3567;
                            if (v3568)
                            {
                                v3576 = 1.0f;
                            }
                            else
                            {
                                float v3570 = exactRcp(v3567);
                                v3576 = (saturate((mad((v3367 + v3367), v3570, -1.0f))));
                            }
                            float v3577 = v3576 * v3566;
                            float v3578 = v3576 * v3565;
                            v3586 = (mad(v3578, v2264, (v3577 * v2282)));
                            v3587 = (mad(v3578, v2265, (v3577 * v2280)));
                            v3588 = (mad(v3578, v2266, (v3577 * v2278)));
                        }
                        else
                        {
                            v3586 = 0.0f;
                            v3587 = 0.0f;
                            v3588 = 0.0f;
                        }
                        float v3593 = mad(v3366, v2019, v2854);
                        float v3596 = mad(v3435, v2876, (-(v3436 * v2878)));
                        float v3598 = mad(v3434, v2878, (-(v3435 * v2877)));
                        float v3600 = mad(v3436, v2877, (-(v3434 * v2876)));
                        float v3601 = mad(v3366, v2018, v2855);
                        float v3602 = mad(v2876, v3436, (mad(v2878, v3435, (v2877 * v3434))));
                        float v3604 = v3598 * v3598;
                        float v3605 = mad(v3366, v2020, v2856);
                        float v3608 = mad(v3600, v3600, (v3596 * v3596));
                        float v3621 = (sqrt((max(0.0f, (v3608 + mad(v3602, v3602, v3604)))))) + v3602;
                        float v3626 = exactRcp((max(asfloat(0x358637bdu), (sqrt((v3608 + mad(v3621, v3621, v3604)))))));
                        float v3627 = v3626 * v3600;
                        float v3628 = v3626 * v3598;
                        float v3629 = v3626 * v3596;
                        float v3630 = v3626 * v3621;
                        v3643 = mad(v3629, v2864, (mad(v3630, v2875, (mad(v3628, v2874, (-(v3627 * v2873)))))));
                        v3646 = mad(v3627, v2864, (mad(v3630, v2874, (mad(v3629, v2873, (-(v3628 * v2875)))))));
                        v3650 = mad(v3630, v2864, (-(mad(v3628, v2873, (mad(v3627, v2874, (v3629 * v2875)))))));
                        v3654 = mad(v3628, v2864, (mad(v3630, v2873, (mad(v3627, v2875, (-(v3629 * v2874)))))));
                        float v3664 = mad(v3650, v3605, (mad(v3646, v3601, (-(v3643 * v3593)))));
                        float v3669 = mad(v3650, v3601, (mad(v3654, v3593, (-(v3646 * v3605)))));
                        bool v3671 = 0.0f > (mad(v2873, v3654, (mad(v2864, v3650, (mad(v2874, v3646, (v2875 * v3643)))))));
                        float v3672 = mad(v3650, v3593, (mad(v3643, v3605, (-(v3654 * v3601)))));
                        float v3679 = v3671 ? -0.5f : 0.5f;
                        float v3680 = mad(v3679, v3643, (0.5f * v2875));
                        float v3681 = mad(v3679, v3646, (0.5f * v2874));
                        float v3682 = mad(v3679, v3650, (0.5f * v2864));
                        float v3683 = mad(v3679, v3654, (0.5f * v2873));
                        float v3688 = mad(-2.0f, (mad(v3672, v3654, (-(v3664 * v3646)))), (v3458 - v3601));
                        float v3689 = mad(-2.0f, (mad(v3664, v3643, (-(v3669 * v3654)))), (v3457 - v3593));
                        float v3692 = mad(-2.0f, (mad(v3669, v3646, (-(v3672 * v3643)))), (v3459 - v3605));
                        float v3706 = sqrt((mad(v3683, v3683, (mad(v3682, v3682, (mad(v3681, v3681, (v3680 * v3680))))))));
                        v3708 = (mad(v3689, v3650, (mad(v3688, v3654, (-(v3692 * v3643)))))) * 0.5f;
                        v3710 = (mad(v3688, v3650, (mad(v3692, v3646, (-(v3689 * v3654)))))) * 0.5f;
                        float v3711 = mad(v3708, v3679, (0.5f * v2861));
                        float v3712 = mad(v3710, v3679, (0.5f * v2862));
                        float v3715 = exactRcp((max(asfloat(0x358637bdu), v3706)));
                        v3719 = -0.5f * (mad(v3692, v3654, (mad(v3689, v3646, (v3688 * v3643)))));
                        v3721 = (mad(v3692, v3650, (mad(v3689, v3643, (-(v3688 * v3646)))))) * 0.5f;
                        float v3723 = v3680 * v3715;
                        float v3724 = v3681 * v3715;
                        float v3725 = v3683 * v3715;
                        float v3726 = (mad(v3679, v3719, (0.5f * v2872))) * v3715;
                        float v3727 = v3682 * v3715;
                        float v3730 = mad(v3721, v3679, (0.5f * v2860));
                        float v3740 = v3730 * v3715;
                        float v3741 = mad(v3727, v2858, (mad(v3724, v2859, (-(v3723 * v2857)))));
                        float v3742 = mad(v3727, v2859, (mad(v3725, v2857, (-(v3724 * v2858)))));
                        float v3743 = v3712 * v3715;
                        float v3744 = mad(v3727, v2857, (mad(v3723, v2858, (-(v3725 * v2859)))));
                        float v3752 = v3711 * v3715;
                        float v3765 = mad(v3743, v3727, (mad((-v3740), v3724, (mad((-v3741), v3724, (-(v3726 * v3723)))))));
                        float v3766 = mad(v3752, v3727, (mad((-v3743), v3725, (mad((-v3742), v3725, (-(v3726 * v3724)))))));
                        float v3769 = mad(v3740, v3727, (mad((-v3752), v3723, (mad((-v3744), v3723, (-(v3726 * v3725)))))));
                        float v3775 = mad(2.0f, (mad(mad(v3711, v3715, v3744), v3725, v3765)), (v2859 - v2828));
                        float v3776 = mad(2.0f, (mad(mad(v3730, v3715, v3741), v3723, v3766)), (v2857 - v2827));
                        float v3778 = mad(2.0f, (mad(mad(v3712, v3715, v3742), v3724, v3769)), (v2858 - v2829));
                        uint v3781 = f32tof16(v2833) << 16u;
                        float v3786 = max(asfloat(0x34000000u), (sqrt((mad(v3778, v3778, (mad(v3776, v3776, (v3775 * v3775))))))));
                        float v3787 = min(v3786, (max(0.0f, (v1423 - v2863))));
                        float v3788 = exactRcp(v3786);
                        bool v3789 = 0.0009765625f < v3787;
                        float v3790 = v3789 ? v3787 : 0.0f;
                        float v3791 = v3790 * v3788;
                        v3792 = v3790 + v2863;
                        v3793 = mad(v3791, v3776, v2827);
                        v3794 = mad(v3791, v3775, v2828);
                        v3795 = mad(v3791, v3778, v2829);
                        v3796 = v3587 + v3601;
                        v3797 = v3588 + v3593;
                        float v3798 = v3793 - v2768;
                        float v3799 = v3794 - v2782;
                        float v3800 = v3795 - v2790;
                        float v3802 = v3798 * v2776;
                        bool v3803 = v3798 == 0.0f;
                        float v3805 = saturate((v3803 ? 0.0f : v3802));
                        float v3806 = v3799 * v2777;
                        bool v3807 = v3799 == 0.0f;
                        float v3809 = saturate((v3807 ? 0.0f : v3806));
                        float v3810 = v3800 * v2784;
                        bool v3811 = v3800 == 0.0f;
                        float v3813 = saturate((v3811 ? 0.0f : v3810));
                        bool v3817 = 0.5f <= v3805;
                        bool v3818 = 0.5f <= v3809;
                        bool v3821 = 0.5f <= v3813;
                        v3822 = v3586 + v3605;
                        uint v3825 = 65535u & ((asuint(v3800) & 4294901760u) | f32tof16(v3792));
                        uint v3831 = (((uint((mad(3.0f, saturate(v2830), 0.5f)))) << 30u) | (v3000 << 16u)) | v3825;
                        uint v3835 = (f32tof16(v2831) << 16u) | (uint((mad(65535.0f, v3805, (v3817 ? 0.5f : 0.0f)))));
                        uint v3836 = (f32tof16(v2832) << 16u) | (uint((mad(65535.0f, v3809, (v3818 ? 0.5f : 0.0f)))));
                        uint v3837 = v2826 + 1u;
                        uint v3838 = (uint((mad(65535.0f, v3813, (v3821 ? 0.5f : 0.0f))))) | v3781;
                        bool v3839 = v3837 == v257;
                        uint v3841 = (min(((v2826 << 4u) + v2819), v2285)) + v2284;
                        result.Store4(v3841, uint4(v3835, v3836, v3838, v3831));
                        if (v3839)
                        {
                            break;
                        }
                        else
                        {
                            uint v3843 = v2825 + 1u;
                            bool v3844 = v3843 < 4096u;
                            if (v3844)
                            {
                                v2825 = v3843;
                                v2826 = v3837;
                                v2827 = v3793;
                                v2828 = v3794;
                                v2829 = v3795;
                                v2830 = v3328;
                                v2831 = v3351;
                                v2832 = v3355;
                                v2833 = v3361;
                                v2834 = v3367;
                                v2835 = v3088;
                                v2836 = v3086;
                                v2837 = v3087;
                                v2838 = v3420;
                                v2839 = v3421;
                                v2840 = v2997;
                                v2841 = v3422;
                                v2842 = v2998;
                                v2843 = v2999;
                                v2844 = v3438;
                                v2845 = v3437;
                                v2846 = v3439;
                                v2847 = v3460;
                                v2848 = v3457;
                                v2849 = v3458;
                                v2850 = v3459;
                                v2851 = v3333;
                                v2852 = v3342;
                                v2853 = v3334;
                                v2854 = v3593;
                                v2855 = v3601;
                                v2856 = v3605;
                                v2857 = v3797;
                                v2858 = v3822;
                                v2859 = v3796;
                                v2860 = v3721;
                                v2861 = v3708;
                                v2862 = v3710;
                                v2863 = v3792;
                                v2864 = v3650;
                                v2865 = v3057;
                                v2866 = v3064;
                                v2867 = v3072;
                                v2868 = v3000;
                                v2869 = v3302;
                                v2870 = v3310;
                                v2871 = v3297;
                                v2872 = v3719;
                                v2873 = v3654;
                                v2874 = v3646;
                                v2875 = v3643;
                                v2876 = v3436;
                                v2877 = v3434;
                                v2878 = v3435;
                                continue;
                            }
                            else
                            {
                                return;
                            }
                        }
                    }
                    v3849 = v3793;
                    v3850 = v3794;
                    v3851 = v3795;
                    v3852 = v3328;
                    v3853 = v3351;
                    v3854 = v3355;
                    v3855 = v3361;
                    v3856 = v3367;
                    v3857 = v3088;
                    v3858 = v3086;
                    v3859 = v3087;
                    v3860 = v2997;
                    v3861 = v2998;
                    v3862 = v2999;
                    v3863 = v3797;
                    v3864 = v3822;
                    v3865 = v3796;
                    v3866 = v3721;
                    v3867 = v3708;
                    v3868 = v3710;
                    v3869 = v3792;
                    v3870 = v3650;
                    v3871 = v3000;
                    v3872 = v3719;
                    v3873 = v3643;
                    v3874 = v3646;
                    v3875 = v3654;
                }
                float v3886 = mad(v3870, v3864, (mad(v3874, v3865, (-(v3873 * v3863)))));
                float v3887 = mad(v3870, v3863, (mad(v3873, v3864, (-(v3875 * v3865)))));
                float v3894 = mad(v3870, v3865, (mad(v3875, v3863, (-(v3874 * v3864)))));
                float v3907 = -v3872;
                float v3908 = mad(v3907, v3875, (mad(v3866, v3870, (mad((-v3887), v3873, (-(v3867 * v3873)))))));
                float v3909 = mad(v3907, v3874, (mad((-v3894), v3875, (mad(v3867, v3870, (-(v3868 * v3875)))))));
                float v3910 = mad(v3907, v3873, (mad((-v3866), v3874, (mad(v3868, v3870, (-(v3886 * v3874)))))));
                float v3914 = mad(2.0f, (mad((v3894 + v3868), v3874, v3908)), (v3864 - v3851));
                float v3917 = mad(2.0f, (mad((v3887 + v3867), v3875, v3910)), (v3865 - v3850));
                float v3919 = mad(2.0f, (mad((v3866 + v3886), v3873, v3909)), (v3863 - v3849));
                float v3925 = max(asfloat(0x34000000u), (sqrt((mad(v3919, v3919, (mad(v3917, v3917, (v3914 * v3914))))))));
                float v3926 = exactRcp(v3925);
                float v3927 = min(v3925, (max(0.0f, (v1423 - v3869))));
                bool v3928 = 0.0009765625f < v3927;
                float v3932 = v3928 ? v3927 : 0.0f;
                float v3933 = v3932 + v3869;
                float v3934 = mad((v3926 * v3919), v3932, v3849);
                float v3935 = mad((v3926 * v3917), v3932, v3850);
                float v3936 = mad((v3926 * v3914), v3932, v3851);
                if (v2737)
                {
                    float v3939 = exactRcp(v1423);
                    float v3946 = v3856 * v3939;
                    bool v3947 = v3856 == 0.0f;
                    float v3949 = saturate((v3947 ? 0.0f : v3946));
                    float v3950 = mad(v1275, v3857, (mad(v1241, v3858, (v3859 * v1245))));
                    float v3951 = mad(v1272, v3857, (mad(v1238, v3858, (v3859 * v1244))));
                    float v3952 = mad(v1279, v3857, (mad(v1242, v3858, (v3859 * v1276))));
                    float v3954 = asfloat(v3861);
                    float v3956 = trunc((3.0f * v3949));
                    float v3957 = asfloat(v3862);
                    uint v3959 = uint(v3956);
                    float v3960 = asfloat(v3860);
                    float v3963 = mad(3.0f, v3949, (-v3956));
                    bool v3965 = 1u == v3959;
                    float v3966 = -(mad(v3960, v3952, (mad(v3957, v3951, (v3954 * v3950)))));
                    float v3967 = mad(v3966, v3950, v3954);
                    float v3968 = mad(v3966, v3951, v3957);
                    float v3969 = mad(v3966, v3952, v3960);
                    uint v3970 = min(3u, (1u + v3959));
                    float v3971 = v3965 ? v2728 : v2725;
                    bool v3972 = 1u == v3970;
                    float v3973 = v3972 ? v2728 : v2725;
                    bool v3974 = 2u == v3959;
                    float v3975 = v3974 ? v2727 : v3971;
                    bool v3976 = 2u == v3970;
                    float v3977 = v3976 ? v2727 : v3973;
                    bool v3978 = 3u == v3959;
                    float v3979 = v3978 ? v2726 : v3975;
                    bool v3980 = 3u == v3970;
                    float v3985 = mad(((v3980 ? v2726 : v3977) - v3979), v3963, v3979);
                    float v3989 = rsqrt((max((mad(v3969, v3969, (mad(v3968, v3968, (v3967 * v3967))))), asfloat(0x00800000u))));
                    float v3992 = mad(v3985, asfloat(0x3e22f983u), (-(trunc((asfloat(0x3e22f983u) * v3985)))));
                    float v3993 = v3967 * v3989;
                    float v3994 = v3969 * v3989;
                    float v3995 = v3968 * v3989;
                    float v3998 = (v3992 - round(v3992)) * asfloat(0x40c90fdbu);
                    float v3999 = cos(v3998);
                    float v4003 = sin(v3998);
                    float v4013 = mad((mad(v3994, v3950, (-(v3993 * v3952)))), v4003, (v3999 * v3995));
                    float v4014 = mad((mad(v3995, v3952, (-(v3994 * v3951)))), v4003, (v3999 * v3993));
                    float v4015 = mad((mad(v3993, v3951, (-(v3995 * v3950)))), v4003, (v3999 * v3994));
                    float v4021 = exactRcp(((abs(v4014) + abs(v4013)) + abs(v4015)));
                    float v4022 = v4013 * v4021;
                    bool v4023 = v4013 == 0.0f;
                    float v4026 = v4015 * (-v4021);
                    bool v4027 = v4015 == 0.0f;
                    uint v4030 = asuint((saturate((v4027 ? 0.0f : v4026))));
                    float v4031 = v4014 * v4021;
                    bool v4032 = v4014 == 0.0f;
                    bool v4034 = 0.0f <= (v4023 ? 0.0f : v4022);
                    uint v4035 = v4030 ^ 2147483648u;
                    bool v4037 = 0.0f <= (v4032 ? 0.0f : v4031);
                    uint v4047 = (uint((mad(63.5f, (mad(v4014, v4021, (asfloat((v4037 ? v4030 : v4035))))), 64.0f)))) << 7u;
                    uint v4048 = v4047 | (uint((mad(63.5f, (mad(v4013, v4021, (asfloat((v4034 ? v4030 : v4035))))), 64.0f))));
                    v4050 = v4048;
                }
                else
                {
                    v4050 = v3871;
                }
                uint v4051 = asuint(v3933);
                float v4052 = v3934 - v2768;
                float v4053 = v3935 - v2782;
                float v4054 = v3936 - v2790;
                float v4059 = v4052 * v2776;
                bool v4060 = v4052 == 0.0f;
                float v4062 = saturate((v4060 ? 0.0f : v4059));
                float v4064 = v4053 * v2777;
                bool v4065 = v4053 == 0.0f;
                float v4067 = saturate((v4065 ? 0.0f : v4064));
                bool v4068 = 0.5f <= v4062;
                float v4070 = v4054 * v2784;
                bool v4071 = v4054 == 0.0f;
                float v4073 = saturate((v4071 ? 0.0f : v4070));
                bool v4074 = 0.5f <= v4067;
                bool v4077 = 0.5f <= v4073;
                bool v4080 = 0.0009765625f <= v1423;
                uint v4093 = f32tof16((v4080 ? v3933 : 0.0f));
                uint v4098 = f32tof16(v3855) << 16u;
                uint v4099 = (f32tof16(v3854) << 16u) | (uint((mad(65535.0f, v4067, (v4074 ? 0.5f : 0.0f)))));
                uint v4100 = 65535u & (((v4080 ? v4051 : 0u) & 4294901760u) | v4093);
                uint v4101 = (f32tof16(v3853) << 16u) | (uint((mad(65535.0f, v4062, (v4068 ? 0.5f : 0.0f)))));
                uint v4102 = (uint((mad(65535.0f, v4073, (v4077 ? 0.5f : 0.0f))))) | v4098;
                uint v4104 = (((uint((mad(3.0f, saturate(v3852), 0.5f)))) << 30u) | (v4050 << 16u)) | v4100;
                uint v4106 = (min((((v257 << 4u) + v273) + 4294967280u), v2285)) + v2284;
                result.Store4(v4106, uint4(v4101, v4099, v4102, v4104));
                return;
            }
            else
            {
                uint v289 = (v15 >> 20u) & 12u;
                uint v292 = (min((((v257 << 4u) + v273) + 4294967292u), (0x7fffffc0u - v289))) + v289;
                result.Store(v292, 0u);
                return;
            }
        }
    }
    else
    {
        return;
    }
}
