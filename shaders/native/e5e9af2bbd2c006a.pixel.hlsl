// LARP_PC_E5E9AF2B. Mesh-paired material pass. Define QUAD_MASK for the masked PS.
// Numeric locals follow the pixel dump so each branch, texture and rounding point
// can be checked against the packed program. Both forms use the same material math.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo e5e9af2bbd2c006a.pixel.dxil shaders/native/e5e9af2bbd2c006a.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo e5e9af2bbd2c006a.quad-mask-pixel.dxil shaders/native/e5e9af2bbd2c006a.pixel.hlsl

cbuffer Constants0 : register(b0, space0) { uint4 ud[5]; }
cbuffer Constants128 : register(b128, space1) { uint4 cb128[4096]; }
cbuffer Constants129 : register(b129, space1) { uint4 cb129[4096]; }
ByteAddressBuffer root128 : register(t128, space1);
ByteAddressBuffer root129 : register(t129, space1);
ByteAddressBuffer root130 : register(t130, space1);
ByteAddressBuffer root131 : register(t131, space1);
ByteAddressBuffer root132 : register(t132, space1);
ByteAddressBuffer table0 : register(t0, space2);
Texture2D<float4> table1 : register(t1, space2);
Texture2D<float4> table2 : register(t2, space2);
Texture2D<float4> table3 : register(t3, space2);
Texture2DArray<float4> table4 : register(t4, space2);

struct Varyings
{
    float4 pos : SV_Position;
    float4 colour0 : COLOR0;
    float4 colour1 : COLOR1;
    float2 uv0 : TEXCOORD0;
    float uv9 : TEXCOORD9;
    float3 uv1 : TEXCOORD1;
    float4 uv4 : TEXCOORD4;
    float3 uv3 : TEXCOORD3;
};

struct Result
{
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float4 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

Result main(Varyings input)
{
    Result result;
    // USER_ZERO keeps root rows dynamic on NVIDIA mesh pipelines. In the
    // quad form the coverage mask precedes USER_ZERO and the packed shifts.
    #ifdef QUAD_MASK
    uint zero = ud[4].z;
    uint2 pixel = uint2(input.pos.xy);
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if (((ud[4 + zero].y >> lane) & 1u) == 0u) discard;
    uint shifts = ud[4 + zero].w;
    #else
    uint zero = ud[4].y;
    uint shifts = ud[4 + zero].z;
    #endif

    float v10 = input.pos.x + input.pos.x;
    float v12 = input.pos.y + input.pos.y;
    uint v13 = 3u + zero;
    uint4 v14 = ud[v13];
    uint v21 = shifts >> 28u;
    uint v22 = v21 & 12u;
    uint v23 = 0x7fffffc0u - v22;
    uint v26 = shifts >> 2u;
    uint v27 = v26 & 12u;
    uint v28 = 16u + v27;
    float3 v29 = root130.Load<float3>(v28);
    uint v33 = 40u + v27;
    float3 v34 = root130.Load<float3>(v33);
    uint v38 = 76u + v27;
    float2 v39 = root130.Load<float2>(v38);
    uint v42 = 28u + v27;
    float3 v43 = root130.Load<float3>(v42);
    float v47 = mad(v10, v39.x, -1.0f);
    float v49 = -v12;
    float v50 = mad(v49, v39.y, 1.0f);
    // The five texture slots of the material are adjacent words. Read them together
    // where all are inside the address clamp; at the limit each word clamps separately.
    uint v53, v78, v89, v93, v216;
    [branch] if (v14.z <= v23 && v23 - v14.z >= 16u)
    {
        uint4 slots = table0.Load4(v14.z + v22);
        v216 = slots.x;
        v53 = slots.y;
        v78 = slots.z;
        v89 = slots.w;
        v93 = table0.Load(v14.z + 16u + v22);
    }
    else
    {
        v216 = table0.Load(min(v14.z, v23) + v22);
        v53 = table0.Load(min(v14.z + 4u, v23) + v22);
        v78 = table0.Load(min(v14.z + 8u, v23) + v22);
        v89 = table0.Load(min(v14.z + 12u, v23) + v22);
        v93 = table0.Load(min(v14.z + 16u, v23) + v22);
    }
    float v55 = mad(v50, v34.y, v34.z);
    float v56 = mad(v34.x, v47, v55);
    float v57 = mad(v50, v29.y, v29.z);
    float v58 = mad(v50, v43.y, v43.z);
    float v59 = mad(v29.x, v47, v57);
    float v60 = mad(v43.x, v47, v58);
    float v63 = input.uv1.z * input.uv4.x;
    float v65 = input.uv4.y * input.uv4.y;
    uint v68 = 9u + zero;
    float4 v69 = asfloat(cb128[v68]);
    uint v71 = 15u + zero;
    uint4 v72 = cb128[v71];
    float v75 = mad(input.uv4.x, input.uv4.x, v65);
    float v81 = mad(input.uv4.z, input.uv4.z, v75);
    float v82 = max(v81, 1.17549435e-38f);
    float v83 = rsqrt(v82);
    float v84 = v83 * input.uv4.x;
    float v95 = v83 * input.uv4.y;
    float v96 = v83 * input.uv4.z;
    float v98 = input.uv1.y * input.uv4.z;
    float v99 = -v63;
    float v101 = mad(input.uv1.x, input.uv4.z, v99);
    float v102 = input.uv1.x * input.uv4.y;
    uint v103 = v53 & 0x7ffffffu;
    uint v104 = min(v103, 0x9423eu);
    Texture2D<float4> v106 = ResourceDescriptorHeap[v104];
    SamplerState v108 = SamplerDescriptorHeap[67u];
    float4 v111 = v106.Sample(v108, float2(input.uv0.x, input.uv0.y));
    float v114 = -v98;
    float v115 = mad(input.uv1.z, input.uv4.y, v114);
    float v116 = -v102;
    float v117 = mad(input.uv1.y, input.uv4.x, v116);
    float v119 = v101 * input.uv4.w;
    float v120 = v115 * input.uv4.w;
    uint v121 = v78 & 0x7ffffffu;
    uint v122 = min(v121, 0x9423eu);
    Texture2D<float4> v124 = ResourceDescriptorHeap[v122];
    SamplerState v126 = SamplerDescriptorHeap[82u];
    float4 v127 = v124.Sample(v126, float2(input.uv0.x, input.uv0.y));
    float v132 = v117 * input.uv4.w;
    float v133 = mad(v119, v119, -0.0f);
    bool v134 = v72.w == 0u;
    float v135 = mad(v120, v120, v133);
    float v136 = mad(v132, v132, v135);
    float v137 = max(v136, 1.17549435e-38f);
    float v138 = rsqrt(v137);
    float v139 = mad(v138, v119, -0.0f);
    float v140 = mad(v138, v120, -0.0f);
    float v141 = mad(v138, v132, -0.0f);
    uint v142 = v93 & 0x7ffffffu;
    uint v143 = min(v142, 0x9423eu);
    Texture2D<float4> v145 = ResourceDescriptorHeap[v143];
    float4 v146 = v145.Sample(v108, float2(input.uv0.x, input.uv0.y));
    float v151 = 1.0f - v146.w;
    float v152 = v69.x * v151;
    float v153 = -v151;
    float v154 = mad(v153, v69.x, 1.0f);
    float v173;
    float v174;
    if (v134)
    {
        v173 = input.uv0.x;
        v174 = input.uv0.y;
    }
    else
    {
        float v156 = asfloat(v72.w);
        float v157 = 0.00277777761f * v156;
        float v158 = trunc(v157);
        float v159 = -v158;
        float v160 = mad(0.00277777761f, v156, v159);
        float v161 = round(v160);
        float v162 = v160 - v161;
        float v163 = v162 * 6.28318548f;
        float v164 = sin(v163);
        float v165 = cos(v163);
        float v166 = v164 * input.uv0.y;
        float v167 = v164 * input.uv0.x;
        float v168 = -v166;
        float v169 = mad(v165, input.uv0.x, v168);
        float v170 = mad(v165, input.uv0.y, v167);
        v173 = v169;
        v174 = v170;
    }
    SamplerState v177 = SamplerDescriptorHeap[66u];
    SamplerState v178 = SamplerDescriptorHeap[75u];
    uint v179 = 14u + zero;
    float4 v180 = asfloat(cb128[v179]);
    bool v183 = 24.0f == v180.z;
    bool v184 = 24.0f == v180.w;
    bool v185 = and(v184, v183);
    float v336;
    float v337;
    float v338;
    if (v185)
    {
        v336 = 0.0f;
        v337 = 0.0f;
        v338 = 0.5f;
    }
    else
    {
        float v188 = asfloat(v72.y);
        bool v189 = v188 >= 0.0f;
        float v191 = v180.z * input.uv9;
        float v192 = v180.w * input.uv9;
        uint v213;
        if (v189)
        {
            v213 = v72.y;
        }
        else
        {
            float v194 = 16.0f * v146.y;
            uint v195 = 18u + zero;
            uint4 v196 = cb128[v195];
            uint v200 = uint(v194);
            uint v201 = v200 << 1u;
            uint v202 = (v196.y >> v201) & 3u;
            uint v203 = (v196.z >> v201) & 3u;
            uint v204 = (v196.x >> v201) & 3u;
            uint v205 = v202 << 2u;
            uint v206 = v203 << 4u;
            uint v207 = v205 | v204;
            uint v208 = v207 | v206;
            float v209 = float(v208);
            uint v210 = asuint(v209);
            v213 = v210;
        }
        float v219 = asfloat(v213);
        float v220 = trunc(v219);
        float v221 = asfloat(v72.z);
        bool v222 = v221 == 0.0f;
        float v223 = mad(v191, v173, -0.0f);
        float v224 = mad(v192, v174, -0.0f);
        float v225 = round(v220);
        float v312;
        float v313;
        float v314;
        if (v222)
        {
            uint v303 = v216 & 0x7ffffffu;
            uint v304 = min(v303, 0x9423eu);
            Texture2DArray<float4> v306 = ResourceDescriptorHeap[v304];
            float4 v307 = v306.Sample(v178, float3(v223, v224, v225));
            v312 = v307.x;
            v313 = v307.y;
            v314 = v307.z;
        }
        else
        {
            float v231 = mad(0.0199999996f, v223, -0.0f);
            float v232 = mad(0.0199999996f, v224, -0.0f);
            float4 v235 = table4.SampleLevel(v177, float3(v231, v232, 0.0f), 0.0f);
            // Lane 1 minus 0 and lane 2 minus 0 are the two coarse derivatives.
            float v241 = ddy_coarse(v223);
            float v243 = ddx_coarse(v223);
            float v248 = ddx_coarse(v224);
            float v250 = ddy_coarse(v224);
            float v251 = 8.0f * v235.x;
            float v252 = frac(v251);
            bool v253 = v252 >= 1.0f;
            float v254 = select(v253, 0.99999994f, v252);
            float v255 = floor(v251);
            float v256 = 0.477464795f * v255;
            float v257 = 1.0f + v255;
            float v258 = trunc(v256);
            float v259 = -v258;
            float v260 = mad(0.477464795f, v255, v259);
            float v261 = 0.477464795f * v257;
            float v262 = round(v260);
            float v263 = v260 - v262;
            float v264 = v263 * 6.28318548f;
            float v265 = sin(v264);
            float v266 = trunc(v261);
            float v267 = -v266;
            float v268 = mad(0.477464795f, v257, v267);
            float v269 = round(v268);
            float v270 = v268 - v269;
            float v271 = v270 * 6.28318548f;
            float v272 = sin(v271);
            float v273 = v265 + v223;
            float v274 = v265 + v224;
            uint v275 = v216 & 0x7ffffffu;
            uint v276 = min(v275, 0x9423eu);
            Texture2DArray<float4> v278 = ResourceDescriptorHeap[v276];
            float4 v279 = v278.SampleGrad(v178, float3(v273, v274, v225), float2(v243, v248), float2(v241, v250));
            float v283 = v272 + v223;
            float v284 = v272 + v224;
            float4 v285 = v278.SampleGrad(v178, float3(v283, v284, v225), float2(v243, v248), float2(v241, v250));
            float v289 = v279.x + v279.z;
            float v290 = mad(-v279.y, -1.0f, v289);
            float v291 = v285.y - v279.y;
            float v292 = mad(v285.z, -1.0f, v290);
            float v293 = mad(v285.x, -1.0f, v292);
            float v294 = mad(v285.y, -1.0f, v293);
            float v295 = mad(-0.100000001f, v294, v254);
            float v296 = saturate(v295);
            float v297 = v285.x - v279.x;
            float v298 = v285.z - v279.z;
            float v299 = mad(v291, v296, v279.y);
            float v300 = mad(v297, v296, v279.x);
            float v301 = mad(v298, v296, v279.z);
            v312 = v300;
            v313 = v299;
            v314 = v301;
        }
        float v317 = asfloat(v72.x);
        bool v318 = v317 < 0.0f;
        float v319 = v317 - v146.x;
        float v320 = mad(v312, 2.0f, -1.0f);
        float v321 = mad(v313, 2.0f, -1.0f);
        float v322 = select(v318, 0.0f, 1.0f);
        float v323 = mad(v322, v319, v146.x);
        float v324 = v180.y * v320;
        float v325 = v180.y * v321;
        float v326 = -0.5f + v314;
        float v327 = mad(v323, v324, -0.0f);
        float v328 = mad(v323, v325, -0.0f);
        float v329 = mad(v326, v323, 0.5f);
        float v330 = mad(v327, 0.5f, 0.5f);
        float v331 = mad(v328, 0.5f, 0.5f);
        float v332 = mad(v330, -2.0f, 1.0f);
        float v333 = mad(v331, -2.0f, 1.0f);
        v336 = v332;
        v337 = v333;
        v338 = v329;
    }
    uint v339 = 16u + zero;
    float4 v340 = asfloat(cb128[v339]);
    uint v345 = v89 & 0x7ffffffu;
    uint v346 = min(v345, 0x9423eu);
    Texture2D<float4> v348 = ResourceDescriptorHeap[v346];
    float4 v349 = v348.Sample(v178, float2(input.uv0.x, input.uv0.y));
    float v352 = input.uv1.y * input.uv1.y;
    float v353 = v146.z + v146.z;
    bool v354 = 0.5f > v146.z;
    float v355 = 1.0f - v338;
    float v356 = 0.5f - v152;
    float v357 = v356 * 2.0f;
    float v358 = saturate(v357);
    float v359 = mad(input.uv1.x, input.uv1.x, v352);
    float v360 = -v353;
    float v361 = mad(v360, v338, 1.0f);
    float v362 = saturate(v338);
    uint v363 = 17u + zero;
    float4 v364 = asfloat(cb128[v363]);
    float v366 = mad(input.uv1.z, input.uv1.z, v359);
    uint v367 = 6u + zero;
    float4 v368 = asfloat(cb128[v367]);
    uint v370 = 10u + zero;
    uint4 v371 = cb128[v370];
    float v373 = mad(v362, 2.0f, -1.0f);
    float v374 = max(v366, 1.17549435e-38f);
    float v375 = rsqrt(v374);
    float v376 = mad(v373, v340.x, 1.0f);
    float v377 = v375 * input.uv1.y;
    float v378 = v375 * input.uv1.x;
    float v379 = v375 * input.uv1.z;
    float v380 = 1.0f - v146.z;
    bool v381 = v368.w < 1.0f;
    bool v382 = v368.w > 1.0f;
    bool v383 = or(v381, v382);
    float v384 = asfloat(v371.x);
    bool v385 = 0.0404499993f < v384;
    float v386 = mad(v380, -2.0f, -0.0f);
    float v387 = mad(v386, v355, v361);
    float v388 = -v146.z;
    float v389 = mad(v353, v338, v388);
    float v390 = v154 + v154;
    float v391 = saturate(v390);
    float v392 = select(v354, 0.0f, 1.0f);
    float v393 = mad(v387, v392, v389);
    float v394 = mad(v338, -2.0f, 1.0f);
    float v395 = saturate(v394);
    float v396 = mad(v364.w, v393, v146.z);
    float v397 = mad(v340.y, v395, v111.y);
    float v398 = mad(v338, 2.0f, -1.0f);
    float v399 = saturate(v398);
    float v400 = v376 * v127.z;
    float v401 = 0.5f * v399;
    float v402 = mad(v401, v340.z, v397);
    float v403 = mad(v391, -2.0f, 3.0f);
    float v404 = v391 * v391;
    float v405 = -v154;
    float v406 = mad(v404, v403, v405);
    float v407 = v376 * v127.y;
    float v408 = mad(v69.y, v406, v154);
    float v409 = mad(v358, -2.0f, 3.0f);
    float v410 = v358 * v358;
    float v411 = mad(v410, v409, -0.0f);
    float v412 = v376 * v127.x;
    float v413 = mad(v69.y, v411, -0.0f);
    float v414 = mad(v349.y, 2.0f, -1.0f);
    float v415 = mad(v349.x, 2.0f, -1.0f);
    float v416 = mad(v414, v337, 2.0f);
    float v417 = mad(v415, v336, v416);
    float v418 = v417 * 0.5f;
    float v419 = -v337;
    float v420 = mad(v418, v414, v419);
    float v421 = -v336;
    float v422 = mad(v418, v415, v421);
    float v423 = -v420;
    float v424 = mad(v423, v420, 1.0f);
    float v425 = v368.w * v420;
    float v426 = -v422;
    float v427 = mad(v426, v422, v424);
    float v428 = max(9.99999975e-05f, v427);
    float v429 = sqrt(v428);
    float v430 = mad(v377, v429, -0.0f);
    float v431 = mad(v378, v429, -0.0f);
    float v432 = mad(v379, v429, -0.0f);
    float v433 = select(v383, v425, v420);
    float v434 = mad(v139, v433, v430);
    float v435 = mad(v140, v433, v431);
    float v436 = mad(v141, v433, v432);
    float v437 = v368.w * v422;
    float v438 = select(v383, v437, v422);
    float v439 = mad(v95, v438, v434);
    float v440 = mad(v84, v438, v435);
    float v441 = mad(v96, v438, v436);
    float v442 = v439 * v439;
    float v443 = mad(v440, v440, v442);
    float v444 = mad(v441, v441, v443);
    float v445 = max(v444, 1.17549435e-38f);
    float v446 = rsqrt(v445);
    float v447 = v440 * v446;
    float v448 = v439 * v446;
    float v449 = v441 * v446;
    float v459;
    if (v385)
    {
        float v453 = 0.0549999997f + v384;
        float v454 = 0.947867334f * v453;
        float v455 = log2(v454);
        float v456 = 2.4000001f * v455;
        float v457 = exp2(v456);
        v459 = v457;
    }
    else
    {
        float v451 = 0.0773993805f * v384;
        v459 = v451;
    }
    float v461 = asfloat(v371.y);
    bool v462 = 0.0404499993f < v461;
    float v472;
    if (v462)
    {
        float v466 = 0.0549999997f + v461;
        float v467 = 0.947867334f * v466;
        float v468 = log2(v467);
        float v469 = 2.4000001f * v468;
        float v470 = exp2(v469);
        v472 = v470;
    }
    else
    {
        float v464 = 0.0773993805f * v461;
        v472 = v464;
    }
    float v474 = asfloat(v371.z);
    bool v475 = 0.0404499993f < v474;
    float v485;
    if (v475)
    {
        float v479 = 0.0549999997f + v474;
        float v480 = 0.947867334f * v479;
        float v481 = log2(v480);
        float v482 = 2.4000001f * v481;
        float v483 = exp2(v482);
        v485 = v483;
    }
    else
    {
        float v477 = 0.0773993805f * v474;
        v485 = v477;
    }
    uint v492 = 7u + zero;
    uint4 v493 = cb128[v492];
    float v495 = v56 * input.pos.w;
    float v496 = v59 * input.pos.w;
    float v497 = v60 * input.pos.w;
    float v505 = saturate(v402);
    uint v506 = 1u + zero;
    float4 v507 = asfloat(cb128[v506]);
    float v510 = -1.0f + input.colour1.x;
    uint v511 = 12u + zero;
    float4 v512 = asfloat(cb129[v511]);
    uint v515 = shifts & 3u;
    uint v516 = v515 << 2u;
    uint v517 = 800u + v516;
    float v518 = root128.Load<float>(v517);
    uint v520 = 8u + zero;
    float4 v521 = asfloat(cb128[v520]);
    float v535 = mad(v408, v510, 1.0f);
    uint v536 = shifts >> 4u;
    uint v537 = v536 & 12u;
    float v538 = root131.Load<float>(v537);
    float v540 = v507.z + 1.0f;
    float v541 = v459 - v535;
    float v542 = mad(v541, v413, v535);
    float v544 = input.uv3.x - v512.x;
    float v546 = input.uv3.y - v512.y;
    float v548 = v518 * v544;
    float v549 = v518 * v546;
    float v552 = mad(v521.w, v548, -0.0f);
    float v553 = mad(v521.w, v549, -0.0f);
    float4 v556 = table1.SampleLevel(v177, float2(v552, v553), 0.0f);
    uint v614 = v515 << 2u;
    uint v672 = 504u + v614;
    uint v673 = root128.Load<uint>(v672);
    float v763 = abs(v538);
    bool v764 = v763 > 0.0f;
    uint v765 = v673 >> 16u;
    float v766 = f16tof32(v765);
    float v768 = 0.503921568f - v766;
    // The program gives both of these weights 0 where v538 is not 0, whatever the two
    // fetches return, so they are made only where they count. The block stands behind
    // the fetch of table1: at most other places it cost some of what the rest gains.
    float v670 = 0.0f;
    float v771 = 0.0f;
    [branch] if (!v764)
    {
        SamplerState v502 = SamplerDescriptorHeap[64u];
        uint v523 = 384u + v516;
        float4 v524 = root128.Load<float4>(v523);
        uint v529 = 400u + v516;
        float4 v530 = root128.Load<float4>(v529);
        float v547 = v530.z - v530.y;
        float v550 = mad(v524.y, v544, v524.w);
        float v551 = mad(v524.z, v546, v530.x);
        float4 v554 = table3.SampleLevel(v502, float2(v550, v551), 0.0f);
        bool v597 = v493.x != 4785u;
        float v598 = mad(v547, v554.x, v530.y);
        float v599 = mad(v556.x, 2.0f, -1.0f);
        float v600 = mad(v530.w, v599, v598);
        float v608;
        if (v597)
        {
            v608 = 0.0f;
        }
        else
        {
            float v603 = -0.125f + input.colour0.y;
            float v604 = 8.0f * v603;
            float v605 = saturate(v604);
            v608 = v605;
        }
        uint v615 = 536u + v614;
        float4 v616 = root128.Load<float4>(v615);
        uint v620 = asuint(v616.z);
        uint v622 = asuint(v616.w);
        float v623 = mad(v616.x, v544, 0.5f);
        float v624 = mad(v616.x, v546, 0.5f);
        float v625 = f16tof32(v622);
        float4 v626 = table2.SampleLevel(v177, float2(v623, v624), 0.0f);
        uint v629 = v622 >> 16u;
        float v630 = f16tof32(v629);
        uint v631 = v620 >> 16u;
        float v632 = min(v626.x, v625);
        float v633 = max(v626.x, v625);
        float v634 = min(v633, v630);
        float v635 = max(v632, v634);
        float v636 = f16tof32(v631);
        float v637 = f16tof32(v620);
        uint v638 = 232u + v614;
        float v639 = root128.Load<float>(v638);
        float v641 = min(v626.y, v637);
        float v642 = max(v626.y, v637);
        float v643 = min(v642, v636);
        float v644 = max(v641, v643);
        float v645 = 1.0f - v616.y;
        float v646 = v644 - v616.y;
        float v647 = 1.0f / v645;
        uint v648 = asuint(v647);
        uint v649 = 0x7fffffffu & v648;
        bool v650 = isinf(v647);
        uint v651 = select(v650, v649, v648);
        float v652 = asfloat(v651);
        float v653 = v652 * v646;
        bool v654 = v646 == 0.0f;
        float v655 = select(v654, 0.0f, v653);
        float v656 = saturate(v655);
        float v657 = mad(v608, 2.0f, -1.0f);
        float v658 = max(0.0f, v657);
        float v659 = v658 * v656;
        float v660 = mad(v524.x, v659, v600);
        float v661 = 20.0f * v554.x;
        float v662 = saturate(v661);
        float v663 = sqrt(v656);
        float v664 = v660 * v662;
        float v665 = saturate(v664);
        float v666 = v656 * v656;
        float v667 = -v656;
        float v668 = mad(v667, v656, v663);
        float v669 = mad(v668, v608, v666);
        v670 = v669 * v665;
        float v671 = input.uv1.z - v639;
        float v675 = 1.53846157f * v671;
        float v676 = saturate(v675);
        float v677 = v676 * v635;
        v771 = mad(v677, v768, -0.0f);
    }
    float v558 = mad(v497, v497, -0.0f);
    float v559 = mad(v496, v496, v558);
    float v560 = mad(v495, v495, v559);
    float v561 = rsqrt(v560);
    float v562 = -v561;
    float v563 = mad(v497, v562, -0.0f);
    bool v564 = v497 == 0.0f;
    float v565 = select(v564, 0.0f, v563);
    float v566 = mad(v496, v562, -0.0f);
    bool v567 = v496 == 0.0f;
    float v568 = select(v567, 0.0f, v566);
    float v569 = mad(v495, v562, -0.0f);
    bool v570 = v495 == 0.0f;
    float v571 = select(v570, 0.0f, v569);
    float v572 = mad(v448, v565, -0.0f);
    float v573 = mad(v447, v568, v572);
    float v575 = -1.0f + input.colour1.z;
    float v576 = mad(v449, v571, v573);
    float v577 = 1.0f - v576;
    float v578 = saturate(v577);
    float v580 = -1.0f + input.colour1.y;
    float v581 = v578 * v578;
    float v582 = mad(v408, v580, 1.0f);
    float v583 = mad(v408, v575, 1.0f);
    float v584 = mad(v581, v581, -0.0f);
    float v585 = v472 - v582;
    float v586 = v485 - v583;
    float v587 = mad(v584, v584, -0.0f);
    float v588 = mad(v585, v413, v582);
    float v589 = mad(v586, v413, v583);
    float v590 = -v505;
    float v591 = mad(v540, v505, v590);
    float v592 = mad(v587, v581, -0.0f);
    float v593 = mad(v400, v589, -0.0f);
    float v594 = mad(v407, v588, -0.0f);
    float v595 = mad(v412, v542, -0.0f);
    float v596 = mad(v592, v591, -0.0f);
    bool v612 = 4785u == v493.x;
    float v613 = max(input.uv1.z, v449);
    uint v678 = 764u + v614;
    float4 v679 = root128.Load<float4>(v678);
    uint v684 = 780u + v614;
    float4 v685 = root128.Load<float4>(v684);
    float v690 = 1.0f - v679.x;
    float v691 = 1.0f / v690;
    uint v692 = asuint(v691);
    uint v693 = 0x7fffffffu & v692;
    bool v694 = isinf(v691);
    uint v695 = select(v694, v693, v692);
    float v696 = v613 - v679.x;
    float v697 = v613 - v679.y;
    float v698 = asfloat(v695);
    float v699 = v698 * v696;
    bool v700 = v696 == 0.0f;
    float v701 = select(v700, 0.0f, v699);
    float v702 = saturate(v701);
    float v703 = 1.0f - v679.y;
    float v704 = 1.0f / v703;
    uint v705 = asuint(v704);
    uint v706 = 0x7fffffffu & v705;
    bool v707 = isinf(v704);
    uint v708 = select(v707, v706, v705);
    float v709 = asfloat(v708);
    float v710 = v709 * v697;
    bool v711 = v697 == 0.0f;
    float v712 = select(v711, 0.0f, v710);
    float v713 = saturate(v712);
    float v714 = 1.0f - v396;
    float v715 = v685.y * v714;
    float v716 = saturate(v715);
    float v717 = v716 * v713;
    float v718 = max(v702, v717);
    float v719 = v521.x * input.colour0.y;
    float v720 = mad(v670, v718, -0.0f);
    float v761;
    float v762;
    if (v612)
    {
        float v723 = -0.25f + input.colour0.y;
        float v724 = 1.33333337f * v723;
        float v725 = saturate(v724);
        float v726 = v521.x * v725;
        bool v727 = 0.125f >= input.colour0.y;
        float v759;
        if (v727)
        {
            uint v730 = 860u + v614;
            uint v731 = root128.Load<uint>(v730);
            float v733 = 8.0f * input.colour0.y;
            float v734 = saturate(v733);
            float v735 = -1.0f + v734;
            uint v736 = v731 >> 16u;
            float v737 = f16tof32(v736);
            float v738 = v737 * v544;
            float v739 = v737 * v546;
            float4 v740 = table1.SampleLevel(v177, float2(v738, v739), 0.0f);
            float v742 = f16tof32(v731);
            float v743 = 1.0f / v742;
            uint v744 = asuint(v743);
            uint v745 = 0x7fffffffu & v744;
            bool v746 = isinf(v743);
            uint v747 = select(v746, v745, v744);
            float v748 = f16tof32(v731);
            float v749 = mad(-v748, -1.0f, v735);
            float v750 = asfloat(v747);
            float v751 = v750 * v749;
            bool v752 = v749 == 0.0f;
            float v753 = select(v752, 0.0f, v751);
            float v754 = saturate(v753);
            float v755 = mad(v740.x, v754, v734);
            float v756 = saturate(v755);
            float v757 = max(v734, v756);
            v759 = v757;
        }
        else
        {
            v759 = 1.0f;
        }
        v761 = v759;
        v762 = v726;
    }
    else
    {
        v761 = 1.0f;
        v762 = v719;
    }
    float v772 = -v556.x;
    float v773 = mad(v772, v396, 1.0f);
    uint v774 = shifts & 3u;
    uint v775 = v774 << 2u;
    uint v776 = 836u + v775;
    float2 v777 = root128.Load<float2>(v776);
    float v780 = mad(input.uv1.z, 64.0f, -63.0f);
    float v781 = saturate(v780);
    uint v782 = 852u + v775;
    uint2 v783 = root128.Load<uint2>(v782);
    float v786 = max(v521.z, -1.0f);
    float v787 = min(v786, 0.0f);
    float v788 = mad(8.0f, v773, -4.0f);
    uint v789 = shifts >> 4u;
    uint v790 = v789 & 12u;
    uint v791 = 12u + v790;
    uint v792 = root131.Load<uint>(v791);
    float v794 = 1.0f - v685.x;
    float v795 = input.uv1.z - v685.x;
    float v796 = saturate(v521.z);
    float v797 = v788 - v521.z;
    float v798 = v788 - v787;
    float v799 = v679.z + v781;
    float v800 = 1.0f / v794;
    uint v801 = asuint(v800);
    uint v802 = 0u + zero;
    float4 v803 = asfloat(cb128[v802]);
    float v805 = v797 * v762;
    float v806 = abs(v787);
    float v807 = -v796;
    float v808 = mad(v806, v798, v807);
    float v809 = v799 * v679.w;
    float v810 = saturate(v809);
    uint v811 = shifts & 12u;
    uint v812 = 312u + v811;
    float4 v813 = root129.Load<float4>(v812);
    uint v818 = 352u + v775;
    float v819 = root128.Load<float>(v818);
    uint v821 = 824u + v775;
    float3 v822 = root128.Load<float3>(v821);
    float v826 = -0.494117647f + v396;
    float v827 = 1.0f / v777.x;
    uint v828 = v783.y >> 16u;
    float v829 = f16tof32(v828);
    float v830 = f16tof32(v783.y);
    float v831 = v829 - v830;
    uint v832 = 0x7fffffffu & v801;
    bool v833 = isinf(v800);
    float v834 = v685.w * v808;
    float v835 = 1.0f / v777.y;
    uint v836 = v783.x >> 16u;
    float v837 = f16tof32(v836);
    float v838 = f16tof32(v783.x);
    float v839 = v837 - v838;
    uint v840 = select(v833, v832, v801);
    uint v841 = v792 & 255u;
    float v842 = float(v841);
    float v843 = 1.0f / v831;
    uint v844 = asuint(v843);
    uint v845 = (v792 >> 11u) & 1u;
    float v846 = v803.w * v826;
    float v847 = asfloat(v840);
    float v848 = v847 * v795;
    bool v849 = v795 == 0.0f;
    float v850 = select(v849, 0.0f, v848);
    float v851 = saturate(v850);
    float v852 = 0.00392156886f * v842;
    float v853 = f16tof32(v783.x);
    float v854 = input.pos.w - v813.x;
    bool v855 = v845 == 1u;
    float v856 = v762 - v822.y;
    float v857 = v762 - v822.z;
    float v858 = v716 * v851;
    uint v859 = 0x7fffffffu & v844;
    bool v860 = isinf(v843);
    float v861 = mad(v856, v827, -0.0f);
    bool v862 = v856 == 0.0f;
    float v863 = select(v862, 0.0f, v861);
    float v864 = saturate(v863);
    float v865 = mad(v857, v835, -0.0f);
    bool v866 = v857 == 0.0f;
    float v867 = select(v866, 0.0f, v865);
    float v868 = saturate(v867);
    float v869 = v813.y - v813.x;
    float v870 = mad(v852, v768, -0.0f);
    uint v871 = select(v860, v859, v844);
    float v872 = max(v810, v858);
    float v873 = mad(v839, v864, v838);
    float v874 = v868 - v830;
    float v875 = 1.0f / v869;
    uint v876 = asuint(v875);
    float v877 = mad(v685.z, v805, v873);
    float v878 = asfloat(v871);
    float v879 = v878 * v874;
    bool v880 = v874 == 0.0f;
    float v881 = select(v880, 0.0f, v879);
    float v882 = saturate(v881);
    float v883 = abs(v813.z);
    float v884 = sqrt(v883);
    bool v885 = v813.z > 0.0f;
    float v886 = select(v855, v852, 0.0f);
    float v887 = max(v819, v886);
    float v888 = max(v853, v877);
    float v889 = saturate(v888);
    float v890 = mad(v822.x, v882, v834);
    float v891 = saturate(v890);
    uint v892 = 0x7fffffffu & v876;
    bool v893 = isinf(v875);
    float v894 = v768 * v889;
    float v895 = -v768;
    float v896 = mad(v889, v895, v891);
    float v897 = 1.0f - v884;
    uint v898 = select(v893, v892, v876);
    float v900 = max(v771, v894);
    float v901 = mad(v896, v891, v894);
    float v902 = asfloat(v898);
    float v903 = v902 * v854;
    bool v904 = v854 == 0.0f;
    float v905 = select(v904, 0.0f, v903);
    float v906 = v900 * v761;
    float v907 = saturate(v906);
    float v908 = v872 * v901;
    float v910 = max(v720, v908);
    float v911 = min(v761, v910);
    float v912 = max(v907, v911);
    float v913 = saturate(v912);
    float v914 = select(v855, 0.0f, v870);
    float v915 = max(v913, v914);
    float v916 = mad(-10.0f, v915, 1.0f);
    float v917 = saturate(v916);
    float v918 = -v917;
    float v919 = mad(v918, v887, v915);
    float v924;
    if (v885)
    {
        float v922 = 1.0f / v897;
        v924 = v922;
    }
    else
    {
        v924 = v897;
    }
    float v926 = saturate(v905);
    float v927 = v813.w - v926;
    float v928 = v927 * v924;
    bool v929 = v813.w > v926;
    float v930 = v928 + v926;
    float v931 = v813.w * v926;
    float v932 = 1.0f / v930;
    float v933 = mad(v931, v932, -0.0f);
    bool v934 = v931 == 0.0f;
    float v935 = select(v934, 0.0f, v933);
    float v936 = 1.00000095f - v926;
    float v937 = -1.0f + v926;
    float v938 = mad(v928, -1.0f, v936);
    float v939 = 1.0f - v813.w;
    float v940 = 1.0f / v938;
    float v941 = v939 * v937;
    float v942 = mad(v941, v940, 1.0f);
    float v943 = select(v929, v935, v942);
    uint v944 = shifts & 12u;
    uint v945 = v944 + 304u;
    float2 v946 = root129.Load<float2>(v945);
    uint v949 = 1520u + v944;
    uint v950 = root129.Load<uint>(v949);
    uint v952 = 7u + zero;
    float4 v953 = asfloat(cb128[v952]);
    float v955 = input.uv1.y * v565;
    float v956 = v507.x + v846;
    float v957 = v596 + v505;
    float v958 = saturate(v943);
    float v959 = mad(input.uv1.x, v568, v955);
    float v960 = mad(input.uv1.z, v571, v959);
    uint v961 = v950 + 19u;
    bool v962 = v953.w <= 0.0f;
    uint v963 = v961 & 63u;
    float v964 = float(v963);
    float v965 = mad(5.58823776f, v964, input.pos.y);
    float v966 = mad(5.58823776f, v964, input.pos.x);
    float v967 = 0.00583714992f * v965;
    float v968 = mad(0.0671105608f, v966, v967);
    // Pixel positions are above 0, so both fractions are below 1 without a clamp.
    float v969 = frac(v968);
    float v972 = 52.9829178f * v969;
    float v973 = frac(v972);
    float v976 = v946.y - v946.x;
    float v977 = mad(v976, v958, v946.x);
    float v978 = v977 * v956;
    float v1027;
    if (v962)
    {
        v1027 = v957;
    }
    else
    {
        uint v992 = 1568u + v944;
        float v993 = root129.Load<float>(v992);
        float v997 = ddx_coarse(v448);
        float v999 = ddy_coarse(v448);
        float v1002 = ddx_coarse(v447);
        float v1004 = ddy_coarse(v447);
        float v1005 = v997 * v997;
        float v1006 = v999 * v999;
        float v1009 = ddx_coarse(v449);
        float v1011 = ddy_coarse(v449);
        float v1012 = mad(v1002, v1002, v1005);
        float v1013 = mad(v1004, v1004, v1006);
        float v1014 = v993 + 1.0f;
        float v1015 = mad(v1009, v1009, v1012);
        float v1016 = mad(v1011, v1011, v1013);
        float v1017 = v1016 + v1015;
        float v1018 = v953.w * 0.159154937f;
        float v1019 = mad(v1018, v1017, -0.0f);
        float v1020 = mad(v1019, v1014, -0.0f);
        float v1021 = min(0.180000007f, v1020);
        float v1022 = sqrt(v1021);
        float v1023 = mad(-v957, -1.0f, v1022);
        float v1024 = saturate(v1023);
        v1027 = v1024;
    }
    uint v1030 = 11u + zero;
    float4 v1031 = asfloat(cb128[v1030]);
    float v1032 = mad(v507.w, 0.0399999991f, 0.0399999991f);
    float v1033 = max(v919, -1.0f);
    float v1039 = saturate(v127.w);
    bool v1040 = v448 == 0.0f;
    float v1041 = saturate(v1032);
    float v1042 = min(v1033, 1.0f);
    float v1043 = max(0.173639998f, v960);
    float v1044 = 1.0f - v1027;
    float v1045 = mad(v447, 0.5f, 0.5f);
    float v1046 = mad(v448, 0.5f, 0.5f);
    float v1047 = mad(v449, 0.5f, 0.5f);
    float v1048 = abs(v448);
    float v1049 = abs(v447);
    float v1050 = v1048 + v1049;
    float v1051 = abs(v449);
    float v1052 = mad(-v1051, -1.0f, v1050);
    float v1053 = 1.0f / v1052;
    uint v1054 = shifts >> 6u;
    uint v1055 = v1054 & 12u;
    float v1056 = root132.Load<float>(v1055);
    float v1058 = mad(v447, v1053, -0.0f);
    bool v1059 = v447 == 0.0f;
    float v1060 = select(v1059, 0.0f, v1058);
    float v1061 = mad(v448, v1053, -0.0f);
    float v1062 = select(v1040, 0.0f, v1061);
    float v1063 = -v1053;
    float v1064 = mad(v449, v1063, -0.0f);
    bool v1065 = v449 == 0.0f;
    float v1066 = select(v1065, 0.0f, v1064);
    float v1067 = saturate(v1066);
    uint v1068 = asuint(v1067);
    bool v1069 = 0.0f <= v1060;
    bool v1070 = 0.0f <= v1062;
    uint v1071 = v1068 ^ 0x80000000u;
    uint v1072 = select(v1069, v1068, v1071);
    uint v1073 = select(v1070, v1068, v1071);
    float v1075 = v1056 * input.colour0.w;
    float v1076 = asfloat(v1072);
    float v1077 = mad(v447, v1053, v1076);
    float v1078 = asfloat(v1073);
    float v1079 = mad(v448, v1053, v1078);
    float v1080 = mad(v1075, v1039, -0.0f);
    float v1081 = mad(2047.5f, v1077, 2047.5f);
    float v1082 = mad(2047.5f, v1079, 2047.5f);
    uint v1083 = 1728u + v944;
    float2 v1084 = root129.Load<float2>(v1083);
    uint v1087 = uint(v1081);
    uint v1088 = uint(v1082);
    uint v1089 = v1087 & 255u;
    float v1090 = float(v1089);
    uint v1091 = v1088 << 12u;
    uint v1092 = v1091 | v1087;
    float v1093 = 0.00392156886f * v1090;
    float v1094 = max(v595, v594);
    float v1095 = max(v1094, v593);
    uint v1096 = (v1092 >> 8u) & 255u;
    float v1097 = float(v1096);
    float v1098 = v1084.y - v1084.x;
    float v1099 = v1095 - v1084.x;
    uint v1100 = shifts >> 4u;
    uint v1101 = v1100 & 12u;
    uint v1102 = 20u + v1101;
    uint v1103 = root131.Load<uint>(v1102);
    float v1105 = 0.00392156886f * v1097;
    float v1106 = 1.0f / v1098;
    uint v1107 = asuint(v1106);
    uint v1108 = 0x7fffffffu & v1107;
    bool v1109 = isinf(v1106);
    uint v1110 = select(v1109, v1108, v1107);
    bool v1111 = v1031.x < 2.0f;
    bool v1112 = v1031.x > 2.0f;
    bool v1113 = or(v1111, v1112);
    float v1114 = asfloat(v1110);
    float v1115 = v1114 * v1099;
    bool v1116 = v1099 == 0.0f;
    float v1117 = select(v1116, 0.0f, v1115);
    float v1118 = saturate(v1117);
    float v1119 = 1.0f - v111.x;
    float v1120 = saturate(v1119);
    float v1121 = -v1118;
    float v1122 = mad(v1121, v1041, 1.0f);
    float v1123 = mad(v1120, v595, -0.0f);
    float v1124 = mad(v1120, v594, -0.0f);
    float v1125 = mad(v1120, v593, -0.0f);
    float v1126 = mad(v1121, v1041, v594);
    float v1127 = mad(v1121, v1041, v595);
    float v1128 = mad(v1121, v1041, v593);
    float v1129 = -v1126;
    float v1130 = mad(v111.x, v1129, v1122);
    float v1131 = -v1127;
    float v1132 = mad(v111.x, v1131, v1122);
    float v1133 = -v1128;
    float v1134 = mad(v1133, v111.x, v1122);
    float v1135 = sqrt(v1130);
    float v1136 = sqrt(v1134);
    float v1137 = sqrt(v1132);
    float v1138 = 1.0f - v1135;
    float v1139 = 1.0f - v1136;
    float v1140 = sqrt(v1138);
    float v1141 = 1.0f - v1137;
    float v1142 = sqrt(v1139);
    float v1143 = 2.87952089f * v1043;
    float v1144 = mad(v1143, v946.y, -0.0f);
    float v1145 = sqrt(v1141);
    float v1146 = 1.0f / v1144;
    float v1147 = mad(v978, v1146, -0.0f);
    bool v1148 = v978 == 0.0f;
    float v1149 = select(v1148, 0.0f, v1147);
    uint v1150 = asuint(v1149);
    float v1151 = abs(v1149);
    float v1152 = sqrt(v1151);
    uint v1153 = asuint(v1152);
    uint v1154 = 0x80000000u & v1150;
    uint v1155 = 0x7fffffffu & v1153;
    uint v1156 = v1154 | v1155;
    uint v1157 = v1103 & 255u;
    float v1158 = float(v1157);
    float v1159 = mad(v973, 0.00784313772f, -0.00392156886f);
    float v1160 = asfloat(v1156);
    float v1161 = mad(v1160, 0.5f, 0.5f);
    float v1162 = saturate(v1161);
    uint v1163 = 12u + zero;
    float4 v1164 = asfloat(cb128[v1163]);
    uint v1169 = 13u + zero;
    float4 v1170 = asfloat(cb128[v1169]);
    float v1173 = 0.00392156886f * v1158;
    float v1174 = v1159 + v1042;
    float v1175 = saturate(v1174);
    float v1176 = v1162 + v1159;
    float v1177 = saturate(v1176);
    uint v1178 = select(v1113, v371.w, 0u);
    float v1179 = asfloat(v1178);
    float v1180 = mad(v1179, v1080, -0.0f);
    float v1181 = log2(v1080);
    float v1182 = v1164.z * v1181;
    bool v1183 = v1164.z == 0.0f;
    float v1184 = select(v1183, 0.0f, v1182);
    float v1185 = exp2(v1184);
    float v1186 = v1031.z * v1185;
    bool v1187 = v1031.z == 0.0f;
    float v1188 = select(v1187, 0.0f, v1186);
    float v1189 = v1170.x * v1181;
    bool v1190 = v1170.x == 0.0f;
    float v1191 = select(v1190, 0.0f, v1189);
    float v1192 = exp2(v1191);
    float v1193 = v1164.x * v1192;
    bool v1194 = v1164.x == 0.0f;
    float v1195 = select(v1194, 0.0f, v1193);
    float v1196 = v1170.y * v1181;
    bool v1197 = v1170.y == 0.0f;
    float v1198 = select(v1197, 0.0f, v1196);
    float v1199 = v1164.w * v1181;
    bool v1200 = v1164.w == 0.0f;
    float v1201 = select(v1200, 0.0f, v1199);
    float v1202 = exp2(v1198);
    float v1203 = exp2(v1201);
    float v1204 = v1164.y * v1202;
    bool v1205 = v1164.y == 0.0f;
    float v1206 = select(v1205, 0.0f, v1204);
    float v1207 = v1031.w * v1203;
    bool v1208 = v1031.w == 0.0f;
    float v1209 = select(v1208, 0.0f, v1207);
    result.rt0.x = v1123;
    result.rt0.y = v1124;
    result.rt0.z = v1125;
    result.rt0.w = v1188;
    result.rt1.x = v1044;
    result.rt1.y = v1093;
    result.rt1.z = v1105;
    result.rt1.w = v1195;
    result.rt2.x = v1145;
    result.rt2.y = v1140;
    result.rt2.z = v1142;
    result.rt2.w = v1195;
    result.rt3.x = v1177;
    result.rt3.y = v1175;
    result.rt3.z = v1173;
    result.rt3.w = v1206;
    result.rt4.x = v1045;
    result.rt4.y = v1046;
    result.rt4.z = v1047;
    result.rt4.w = v1209;
    result.rt5.x = 0.0f;
    result.rt5.y = 0.0f;
    result.rt5.z = 0.0f;
    result.rt5.w = v1180;
    return result;
}
