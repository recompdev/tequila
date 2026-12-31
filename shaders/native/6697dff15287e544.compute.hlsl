// BINDS: 980e2c557a80231a
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Gis -WX -Qstrip_reflect -Fo 6697dff15287e544.compute.dxil shaders/native/6697dff15287e544.compute.hlsl
// Apply build_ada_lighting.restore_mad to the -dumpbin listing to keep
// explicit FMads fusible. Assemble and sign with native/tools/meshes/asm.cpp.
// GatherRaymarchedLocalLightsClassified16. One warp covers an 8 x 4 tile.
// Numbered values refer to the form-0 listing.

cbuffer CB0 : register(b0, space0) { float4 cb0[3]; };
cbuffer CB128 : register(b128, space1) { float4 cb128[4096]; };
cbuffer CB130 : register(b130, space1) { float4 cb130[4096]; };
cbuffer CB129 : register(b129, space1) { float4 cb129[4096]; };
SamplerState smp0 : register(s0, space0);
SamplerState smp1 : register(s1, space0);
SamplerState smp2 : register(s2, space0);
SamplerState smp3 : register(s3, space0);
SamplerState smp4 : register(s4, space0);
SamplerComparisonState smp5 : register(s5, space0);
ByteAddressBuffer t1_252 : register(t252, space1);
ByteAddressBuffer t1_130 : register(t130, space1);
ByteAddressBuffer t1_129 : register(t129, space1);
ByteAddressBuffer t1_131 : register(t131, space1);
ByteAddressBuffer t1_128 : register(t128, space1);
Buffer<float4> t2_15 : register(t15, space2);
Texture2D<float4> t2_16 : register(t16, space2);
Texture2D<float4> t2_12 : register(t12, space2);
Texture2DArray<float4> t2_14 : register(t14, space2);
Texture2D<float4> t2_19 : register(t19, space2);
Texture2D<float4> t2_17 : register(t17, space2);
Texture2D<float4> t2_13 : register(t13, space2);
Texture2D<float4> t2_18 : register(t18, space2);
Buffer<float4> t2_11 : register(t11, space2);
ByteAddressBuffer t2_0 : register(t0, space2);
ByteAddressBuffer t2_2 : register(t2, space2);
Texture3D<float4> t2_10 : register(t10, space2);
Texture2D<float4> t2_6 : register(t6, space2);
Texture3D<float4> t2_8 : register(t8, space2);
Texture2D<float4> t2_9 : register(t9, space2);
Texture3D<uint4> t2_7 : register(t7, space2);
Buffer<float4> t2_5 : register(t5, space2);
Texture3D<float4> t2_4 : register(t4, space2);
ByteAddressBuffer t2_1 : register(t1, space2);
ByteAddressBuffer t2_3 : register(t3, space2);
RWTexture3D<float4> u2_0 : register(u0, space2);
RWTexture2D<float4> u2_4 : register(u4, space2);
RWTexture2D<float4> u2_3 : register(u3, space2);
RWTexture2D<float4> u2_2 : register(u2, space2);
RWTexture2D<float4> u2_1 : register(u1, space2);
RWTexture2D<float4> u2_5 : register(u5, space2);

static const uint codeWords[72] = {
    0u, 2u, 1u, 3u, 0u, 0u, 0u, 0x3f000000u,
    0u, 0u, 0u, 0x3f000000u, 0u, 0u, 0u, 0x3f000000u,
    0x3f000000u, 0x3f000000u, 0u, 0x3f000000u, 0u, 0x3f000000u, 0u, 0x3f000000u,
    0x3f000000u, 0x3f000000u, 0x3f000000u, 0x3f000000u, 0u, 0u, 0u, 0xbf810000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
};

uint fbh_msb(uint x) { return x == 0u ? 0xffffffffu : 31u - firstbithigh(x); }

// Local-light rows start on a 16-byte boundary, including after uint wrap.
// Each scalar originally clamped independently. At the ceiling all four
// addresses collapse to the first word, never to the adjacent three.
uint4 lightRow(ByteAddressBuffer lights, uint address)
{
    const uint end = 0x7fffffc0u;
    uint4 row = lights.Load4(min(address, end));
    return address >= end ? row.xxxx : row;
}

// The two words at +96 and +100 share a 512-byte record and a 0..12
// byte view shift. No such pair can straddle the 64-byte-aligned ceiling.
uint2 lightParams(uint address)
{
    const uint end = 0x7fffffc0u;
    uint2 p = t2_0.Load2(min(address, end));
    return address >= end ? p.xx : p;
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 gid : SV_GroupID, uint gi : SV_GroupIndex)
{
    float v271, v272, v273, v274, v275, v276, v277, v278, v279, v280;
    float v294, v295, v296, v297, v298, v299, v300, v301, v302, v303;
    float v690, v691, v783, v784, v787, v788, v789, v790, v822, v823;
    float v824, v825, v970, v971, v1265, v1266, v1290, v1291, v1294, v1295;
    float v1297, v1298, v1299, v1300, v1314, v1315, v1316, v1317, v1360, v1361;
    float v1370, v1371, v1372, v1373, v1688, v1689, v2112, v2113, v2116, v2194;
    float v2220, v2230, v2231, v2232, v2234, v2235, v2236, v2237, v2238, v2239;
    float v2240, v2241, v2242, v2243, v2244, v2245, v2246, v2247, v2248, v2422;
    float v2423, v2476, v2477, v2478, v2479, v2480, v2481, v2482, v2483, v2484;
    float v2524, v2525, v2526, v2527, v2528, v2529, v2530, v2531, v2532, v2533;
    float v2534, v2535, v2536, v2537, v2538, v2539, v2540, v2541, v2551, v2552;
    float v2553, v2554, v2555, v2556, v2557, v2558, v2559, v2560, v2561, v2562;
    float v2563, v2564, v2565, v2566, v2567, v2568, v2855, v2926, v2927, v2928;
    float v2929, v2930, v2931, v2932, v2933, v2934, v2935, v2936, v2937, v2938;
    float v2939, v2940, v2941, v2942, v2965, v2966, v2967, v2968, v2969, v2970;
    float v2971, v2972, v2973, v2974, v2975, v2976, v2977, v2978, v2979, v2980;
    float v2981, v2982, v2993, v2994, v2995, v2996, v2997, v2998, v2999, v3000;
    float v3001, v3002, v3003, v3004, v3005, v3006, v3007, v3008, v3009, v3010;
    float v3196, v3197, v3198, v3199, v3200, v3201, v3257, v3285, v3293, v3300;
    float v3504, v3517, v3921, v3922, v3923, v3950, v3951, v3952, v3953, v3954;
    float v3955, v3956, v4059, v4060, v4061, v4062, v4063, v4064, v4065, v4066;
    float v4134, v4135, v4136, v4471, v4472, v4473, v4507, v4508, v4509, v4510;
    float v4511, v4512, v4513, v4514, v4515, v4516, v4517, v4553, v4554, v4555;
    float v4571, v4572, v4573, v4590, v4591, v4592, v4593, v4594, v4595, v4621;
    float v4622, v4623, v4668, v4669, v4670, v4803, v4804, v4805, v4807, v4808;
    float v4809, v4810, v4811, v4812, v4813, v4814, v4815, v4816, v4817, v4895;
    float v4896, v4897, v4898, v4914, v4915, v4916, v4917, v4918, v4919, v4920;
    float v4921, v4922, v4923, v4925, v4926, v4927, v4928, v4929, v4930, v4931;
    float v4932, v5246, v5247, v5426, v5427, v5677, v5678, v5679, v5683, v5761;
    float v5787, v5797, v5798, v5799, v5801, v5802, v5803, v5804, v5805, v5806;
    float v5807, v5808, v5809, v5810, v5811, v5813, v5814, v5815, v5816, v5989;
    float v5990, v6043, v6044, v6045, v6046, v6047, v6048, v6049, v6050, v6051;
    float v6091, v6092, v6093, v6094, v6095, v6096, v6097, v6098, v6099, v6100;
    float v6101, v6102, v6103, v6104, v6105, v6106, v6107, v6109, v6118, v6119;
    float v6120, v6121, v6122, v6123, v6124, v6125, v6126, v6127, v6128, v6129;
    float v6130, v6131, v6132, v6133, v6134, v6136, v6422, v6493, v6494, v6495;
    float v6496, v6497, v6498, v6499, v6500, v6501, v6502, v6503, v6504, v6505;
    float v6506, v6507, v6508, v6509, v6532, v6533, v6534, v6535, v6536, v6537;
    float v6538, v6539, v6540, v6541, v6542, v6543, v6544, v6545, v6546, v6547;
    float v6548, v6549, v6560, v6561, v6562, v6563, v6564, v6565, v6566, v6567;
    float v6568, v6569, v6570, v6571, v6572, v6573, v6574, v6575, v6576, v6577;
    float v6763, v6764, v6765, v6766, v6767, v6768, v6824, v6852, v6860, v6867;
    float v7071, v7084, v7488, v7489, v7490, v7517, v7518, v7519, v7520, v7521;
    float v7522, v7523, v7626, v7627, v7628, v7629, v7630, v7631, v7632, v7633;
    float v7701, v7702, v7703, v8038, v8039, v8040, v8074, v8075, v8076, v8077;
    float v8078, v8079, v8080, v8081, v8082, v8083, v8084, v8120, v8121, v8122;
    float v8138, v8139, v8140, v8157, v8158, v8159, v8160, v8161, v8162, v8188;
    float v8189, v8190, v8235, v8236, v8237, v8370, v8371, v8372, v8374, v8375;
    float v8376, v8377, v8378, v8379, v8380, v8381, v8382, v8383, v8384, v8462;
    float v8463, v8464, v8465, v8481, v8482, v8483, v8484, v8485, v8486, v8487;
    float v8488, v8489, v8490, v8501, v8502, v8503, v8504, v8505, v8506, v8507;
    float v8508, v8509, v8510, v1362, v1363, v1364, v1365, v1861, v1862, v2943;
    float v2944, v2947, v2948, v2949, v2950, v2952, v2953, v2954, v2955, v2956;
    float v2957, v3281, v4675, v4731, v4739, v4740, v4741, v4746, v4751, v4752;
    float v4753, v4754, v4755, v5419, v5420, v6510, v6511, v6514, v6515, v6516;
    float v6517, v6519, v6520, v6521, v6522, v6523, v6524, v6848, v8242, v8298;
    float v8306, v8307, v8308, v8313, v8318, v8319, v8320, v8321, v8322;
    uint v269, v270, v281, v292, v293, v304, v305, v1313, v1687;
    uint v2228, v2229, v2233, v2249, v2523, v2542, v2550, v2569, v2758, v2759;
    uint v2760, v3256, v4671, v4790, v4791, v4802, v4806, v4818, v4913, v4924;
    uint v5245, v5795, v5796, v5800, v5812, v6090, v6108, v6117, v6135;
    uint v6325, v6326, v6327, v6823, v8238, v8357, v8358, v8369, v8373, v8385;
    uint v8480, v8491, v8500, v8511;

    uint4 v4 = asuint(cb0[1u]);
    uint v6 = gid.x + v4.w;
    uint v8 = WaveReadLaneFirst(gi);
    uint v10 = WaveGetLaneIndex();
    uint v12 = v10 & 7u;
    uint v13 = (((v8 & 4294967264u) + v10) >> 3u) & 0x3u;
    float v17 = (cb128[75u]).x;
    uint4 v18 = asuint(cb128[151u]);
    float4 v21 = cb128[29u];
    float v22 = v21.x;
    float v23 = v21.y;
    uint v24 = uint(int(v17));
    uint v30 = min((((v18.x * v18.y) << 4u) + v6), 134217727u);
    float4 v31 = t2_15.Load(v30);
    uint v33 = asuint(v31.x);
    uint v38 = (((v33 >> 8u) & 0xffu) << 2u) + v13;
    uint v39 = ((v33 << 3u) & 2040u) + v12;
    uint v46 = t1_252.Load((((v4.x >> 5u) << 2u) + 400u));
    uint v47 = v46;
    bool v48 = int(v47) < 0;
    uint v49 = v47 & 268435455u;
    uint v51 = v47 << 4u;
    uint v52 = v48 ? v51 : 0u;
    ByteAddressBuffer v55 = ResourceDescriptorHeap[(min((v48 ? 606783u : v49), 999999u))];
    float4 v56 = asfloat(v55.Load4(v52));
    float v57 = v56.z;
    float v58 = v56.w;
    float2 v60 = asfloat(v55.Load2((v52 + 16u)));
    float v61 = v60.x;
    float v62 = v60.y;
    float4 v63 = cb128[27u];
    float v64 = v63.x;
    float v65 = v63.y;
    uint v66 = v38 << 1u;
    float4 v69 = t2_16.Load(int3(v39, v38, 0u));
    float v71 = v69.y;
    uint v72 = v39 << 1u;
    uint v73 = 1u | v66;
    uint v74 = 1u | v72;
    uint v75 = uint(v69.x);
    bool v76 = 2u == v75;
    bool v77 = 1u == v75;
    bool v78 = v77 || v76;
    uint v79 = v78 ? v74 : v72;
    bool v80 = 3u == v75;
    uint v81 = v80 ? v72 : v79;
    bool v82 = v80 || v76;
    uint v83 = v82 ? v73 : v66;
    uint v86 = 63u & v83;
    uint v87 = 63u & v81;
    float v90 = v64 * (0.5f + float(v81));
    float v91 = v65 * (0.5f + float(v83));
    float v94 = mad(v90, 2.0f, -1.0f);
    uint v97 = uint((v57 * v90));
    uint v98 = uint((v58 * v91));
    uint v99 = uint((v23 * v91));
    uint v100 = uint((v22 * v90));
    float4 v103 = t2_12.Load(int3(v97, v98, 0u));
    float v104 = v103.y;
    float4 v107 = t2_14.Load(int4(v87, v86, 0u, 0u));
    float v108 = v107.x;
    float4 v111 = t2_19.Load(int3(v39, v38, 0u));
    float v112 = v111.x;
    uint v113 = asuint(v112);
    float4 v116 = t2_17.Load(int3(v39, v38, 0u));
    float v117 = v116.x;
    float4 v120 = t2_13.Load(int3(0u, 0u, 0u));
    float v121 = v120.x;
    float4 v124 = t2_18.Load(int3(v39, v38, 0u));
    float v125 = v124.x;
    uint v129 = asuint(cb0[2u]).x;
    uint v131 = (v129 >> 2u) & 12u;
    float4 v133 = asfloat(t1_130.Load4((28u + v131)));
    float v137 = mad(v91, -2.0f, 1.0f);
    uint2 v142 = t1_129.Load2((1292u + (v129 & 12u)));
    uint v144 = v142.y;
    float2 v149 = asfloat(t1_131.Load2(((v129 >> 4u) & 12u)));
    float v150 = v149.x;
    float v151 = v149.y;
    float3 v153 = asfloat(t1_130.Load3((16u + v131)));
    float4 v158 = asfloat(t1_130.Load4((40u + v131)));
    float v162 = v158.w;
    float v171 = mad(v133.x, v94, mad(v137, v133.y, v133.z));
    uint v172 = (v24 << 2u) >> 2u;
    bool v173 = v172 > 71u;
    float v184 = mad(v153.x, v94, mad(v137, v153.y, v153.z));
    float v185 = mad(v133.w, v94, mad(v158.y, v137, v158.z));
    float v191 = float(int((codeWords[(v173 ? 71u : v172)])));
    float v192 = max((mad(v185, v185, mad(v184, v184, (v171 * v171)))), asfloat(0x00800000u));
    float v193 = rsqrt(v192);
    uint v194 = ((uint((float(v142.x) * v90))) * v144) + (uint((float(v144) * v91)));
    float v197 = v193 * v171;
    uint v199 = (v194 << 3u) + ((v194 << 2u) + v194);
    float v200 = v193 * v185;
    float v201 = v193 * v184;
    float v205 = max(min(v104, v162), (min(max(v104, v162), v62)));
    float v207 = v150 * v117;
    bool v208 = 0xffffffffu != v113;
    float v210 = frac(mad(0.25f, v191, v108));
    bool v211 = v210 >= 1.0f;
    float v212 = v211 ? asfloat(0x3f7fffffu) : v210;
    float v213 = 1.0f / (v205 - v61);
    v269 = 0u;
    v270 = 0u;
    v271 = 0.0f;
    v272 = 0.0f;
    v273 = 0.0f;
    v274 = 0.0f;
    v275 = 0.0f;
    v276 = 0.0f;
    v277 = 0.0f;
    v278 = 0.0f;
    v279 = asfloat(0x322bcc77u);
    v280 = 0.0f;
    v281 = 68u;
    // All three factors are independent of tile masks, lights and taps.
    // Keep division and rounding separate from the products at the use sites.
    uint viewOffset = (v129 & 3u) << 2u;
    float invScale = 1.0f / asfloat(t1_128.Load(576u + viewOffset));
    float invDepth = 1.0f / max(asfloat(0x358637bdu), v125);
    float invRange = 1.0f / (asfloat(0x33d6bf95u) + cb128[167].w);
    float4 viewParams = asfloat(t1_128.Load4(592u + viewOffset));
    float phaseScale = asfloat(t1_129.Load(1756u + (v129 & 12u)));
    // The output lattice depends only on the dispatch coordinates.
    bool onLattice = all((uint2(v39, v38) % 3u) == 0u);
    uint fixedStepCount = asuint(cb128[147u].z) & 255u;

    // Both intervals project the same view ray for every light.
    float3 viewAxis = cb130[10u].xyz;
    float rayProjection = mad(-viewAxis.z, v200, mad(-viewAxis.x, v201, -(viewAxis.y * v197)));
    [loop] while (true)
    {
        // Classified tile masks. Advance to the next word only after the set-bit walk.
        float4 v285 = t2_11.Load((min(((v199 + v269) + 1u), 134217727u)));
        uint v288 = WaveActiveBitOr(asuint(v285.x));
        if (v288 == 0u)
        {
            v8500 = v270;
            v8501 = v271;
            v8502 = v272;
            v8503 = v273;
            v8504 = v274;
            v8505 = v275;
            v8506 = v276;
            v8507 = v277;
            v8508 = v278;
            v8509 = v279;
            v8510 = v280;
            v8511 = v281;
        }
        else
        {
            v292 = 0u;
            v293 = v270;
            v294 = v271;
            v295 = v272;
            v296 = v273;
            v297 = v274;
            v298 = v275;
            v299 = v276;
            v300 = v277;
            v301 = v278;
            v302 = v279;
            v303 = v280;
            v304 = v281;
            v305 = v288;
            [loop] while (true)
            {
                // One record per active bit in the tile.
                uint v307 = firstbitlow(v305);
                uint v308 = v307 + (v269 << 5u);
                uint v309 = v307 & 31u;
                uint v310 = v308 << 9u;
                uint v311 = v310 | 16u;
                uint v312 = v310 | 124u;
                uint v313 = v310 | 32u;
                uint v317 = (v129 >> 28u) & 12u;
                uint v318 = 0x7fffffc0u - v317;
                uint v320 = min(v311, v318) + v317;
                uint4 v321 = t2_0.Load4(v320);
                uint v322 = v321.x;
                uint v323 = v321.y;
                uint v324 = v321.z;
                uint v325 = v321.w;
                float3 v328 = asfloat(t2_0.Load3((min((v310 + v317), 0x7fffffc0u))));
                float v329 = v328.x;
                float v330 = v328.y;
                float v331 = v328.z;
                // The +124 and +132 words either both fit or both hit the cap.
                uint rangeAddress = min(v312, v318) + v317;
                uint3 ranges = t2_0.Load3(rangeAddress);
                uint v335 = ranges.x;
                uint4 v338 = t2_0.Load4((min(v313, v318) + v317));
                uint v339 = v338.x;
                uint v340 = v338.y;
                uint v341 = v338.z;
                uint v342 = v338.w;
                uint v348 = rangeAddress == 0x7fffffc0u ? ranges.x : ranges.z;
                float2 v358 = asfloat(t2_0.Load2((min((v310 | 88u), v318) + v317)));
                float v359 = v358.x;
                uint v361 = asuint(v358.y);
                float v363 = f16tof32((v323 >> 16u));
                float v364 = v363 * v363;
                uint v366 = v324 >> 30u;
                bool v367 = v366 != 0u;
                uint v369 = v342 >> 16u;
                float v370 = f16tof32(v323);
                float v371 = mad(v370, v370, v364);
                float4 v375 = asfloat(t2_2.Load4((((v322 & 511u) << 4u) + ((v129 >> 24u) & 12u))));
                float v376 = v375.x;
                float v377 = v375.y;
                float v378 = v375.z;
                float v379 = v375.w;
                float v380 = f16tof32(v342);
                float v381 = v380 * v380;
                float v382 = f16tof32(v369);
                uint v383 = asuint(v382);
                float v384 = f16tof32(v324);
                float v386 = f16tof32(v335);
                uint v387 = v335 >> 16u;
                float v388 = max(mad(v384, v384, v371), asfloat(0x00800000u));
                float v389 = rsqrt(v388);
                uint v390 = v348 >> 16u;
                float v391 = f16tof32(v342);
                uint v392 = asuint(v391);
                bool v393 = v366 == 1u;
                float v395 = v389 * v370;
                float v396 = v389 * v363;
                float v397 = v389 * v384;
                if (v366 != 1u)
                {
                    if (v367)
                    {
                        if (v366 != 2u)
                        {
                            if (v366 != 3u)
                            {
                                v1294 = asfloat(0x7f7fffffu);
                                v1295 = asfloat(0xff7fffffu);
                            }
                            else
                            {
                                float v979 = mad(v331, v200, (mad(v329, v201, (v330 * v197))));
                                float v980 = mad(v331, v331, (mad(v329, v329, (v330 * v330))));
                                float v983 = mad(v386, v386, (mad(v979, v979, (-v980))));
                                if (0.0f <= v983)
                                {
                                    float v987 = sqrt(v983);
                                    float v988 = v979 - v987;
                                    float v989 = v987 + v979;
                                    float v990 = -v330;
                                    float v991 = mad(v988, v197, v990);
                                    float v992 = mad(v989, v197, v990);
                                    float v993 = -v329;
                                    float v996 = -v331;
                                    float v1003 = mad(v397, mad(v988, v200, v996), (mad(v395, mad(v988, v201, v993), (v396 * v991))));
                                    float v1004 = mad(v397, mad(v989, v200, v996), (mad(v395, mad(v989, v201, v993), (v396 * v992))));
                                    bool v1005 = 0.0f < v1003;
                                    bool v1006 = 0.0f < v1004;
                                    if (v1006 || v1005)
                                    {
                                        float v1015 = mad(v397, v200, (mad(v395, v201, (v396 * v197))));
                                        float v1016 = mad(v397, v331, (mad(v395, v329, (v396 * v330))));
                                        uint v1020 = t2_0.Load((min(((v310 + 68u) + v317), 0x7fffffc0u)));
                                        uint v1021 = v1020;
                                        float v1022 = v1016 * (1.0f / v1015);
                                        bool v1023 = v1016 == 0.0f;
                                        float v1024 = v1023 ? 0.0f : v1022;
                                        float v1025 = max(v988, v1024);
                                        float v1026 = min(v989, v1024);
                                        float v1028 = f16tof32(v1021);
                                        float v1029 = f16tof32((v1021 >> 16u));
                                        bool v1030 = 0.0f > v1003;
                                        bool v1031 = asfloat(0x40490fdbu) <= v1028;
                                        bool v1032 = asfloat(0x40490fdbu) <= v1029;
                                        float v1033 = v1030 ? v1025 : v988;
                                        bool v1034 = 0.0f > v1004;
                                        float v1035 = v1034 ? v1026 : v989;
                                        if (v1032 && v1031)
                                        {
                                            v1290 = v1033;
                                            v1291 = v1035;
                                        }
                                        else
                                        {
                                            float v1039 = f16tof32((v339 >> 16u));
                                            float v1040 = v1039 * v1039;
                                            float v1041 = asfloat(0x3e22f983u) * v1028;
                                            float v1043 = v1028 * asfloat(0xbe22f983u);
                                            bool v1044 = (-v1028) == 0.0f;
                                            float v1045 = v1044 ? 0.0f : v1043;
                                            float v1046 = asfloat(0x3e22f983u) * v1029;
                                            float v1047 = f16tof32(v339);
                                            float v1048 = mad(v1047, v1047, v1040);
                                            float v1049 = trunc(v1041);
                                            float v1050 = trunc(v1045);
                                            float v1051 = trunc(v1046);
                                            float v1052 = f16tof32(v340);
                                            float v1053 = mad(v1052, v1052, v1048);
                                            float v1055 = mad(v1028, asfloat(0x3e22f983u), (-v1049));
                                            float v1057 = mad(asfloat(0xbe22f983u), v1028, (-v1050));
                                            float v1059 = mad(v1029, asfloat(0x3e22f983u), (-v1051));
                                            float v1061 = v1029 * asfloat(0xbe22f983u);
                                            bool v1062 = (-v1029) == 0.0f;
                                            float v1065 = rsqrt((max(v1053, asfloat(0x00800000u))));
                                            float v1069 = (v1055 - round(v1055)) * asfloat(0x40c90fdbu);
                                            float v1070 = cos(v1069);
                                            float v1072 = mad(asfloat(0xbe22f983u), v1029, (-(trunc((v1062 ? 0.0f : v1061)))));
                                            float v1073 = v1065 * v1052;
                                            float v1074 = v1065 * v1047;
                                            float v1075 = v1065 * v1039;
                                            float v1078 = (v1057 - round(v1057)) * asfloat(0x40c90fdbu);
                                            float v1079 = sin(v1078);
                                            float v1080 = v395 * v1073;
                                            float v1081 = v396 * v1074;
                                            float v1082 = v397 * v1075;
                                            float v1083 = cos(v1078);
                                            float v1084 = v395 * v1070;
                                            float v1086 = mad(v1074, v397, (-v1080));
                                            float v1088 = mad(v1075, v395, (-v1081));
                                            float v1090 = mad(v1073, v396, (-v1082));
                                            float v1091 = sin(v1069);
                                            float v1092 = v396 * v1070;
                                            float v1093 = v396 * v1086;
                                            float v1094 = v397 * v1086;
                                            float v1095 = v395 * v1088;
                                            float v1096 = v396 * v1090;
                                            float v1097 = v397 * v1070;
                                            float v1098 = -v395;
                                            float v1100 = mad(v1090, v1098, (-v1093));
                                            float v1102 = mad(v1088, v396, (-v1094));
                                            float v1104 = mad(v1090, v397, (-v1095));
                                            float v1105 = v395 * v1083;
                                            float v1107 = mad(v1086, v395, (-v1096));
                                            float v1108 = -v1088;
                                            float v1109 = mad(v1108, v397, v1100);
                                            float v1110 = v396 * v1083;
                                            float v1113 = (v1059 - round(v1059)) * asfloat(0x40c90fdbu);
                                            float v1114 = sin(v1113);
                                            float v1115 = 1.0f - v1070;
                                            float v1116 = v396 * v1075;
                                            float v1118 = mad(v1091, v1102, (-v1084));
                                            float v1120 = mad(v1091, v1104, (-v1092));
                                            float v1122 = mad(v1091, v1107, (-v1097));
                                            float v1124 = mad(v1079, v1102, (-v1105));
                                            float v1125 = v1109 * v1090;
                                            float v1126 = v1109 * v1086;
                                            float v1127 = v1109 * v1088;
                                            float v1128 = cos(v1113);
                                            float v1129 = v397 * v1083;
                                            float v1131 = mad(v1079, v1104, (-v1110));
                                            float v1132 = 1.0f - v1083;
                                            float v1133 = mad(v1125, v1115, v1118);
                                            float v1134 = mad(v1126, v1115, v1120);
                                            float v1135 = mad(v1127, v1115, v1122);
                                            float v1137 = mad(v1074, v1098, (-v1116));
                                            float v1139 = mad(v1079, v1107, (-v1129));
                                            float v1140 = mad(v1125, v1132, v1124);
                                            float v1141 = v395 * v1128;
                                            float v1142 = v396 * v1128;
                                            float v1143 = mad(v1126, v1132, v1131);
                                            float v1144 = v397 * v1128;
                                            float v1145 = -v1073;
                                            float v1146 = mad(v1145, v397, v1137);
                                            float v1147 = mad(v1127, v1132, v1139);
                                            float v1148 = v197 * v1134;
                                            float v1150 = mad(v1114, v1090, (-v1141));
                                            float v1152 = mad(v1114, v1088, (-v1144));
                                            float v1154 = mad(v1114, v1086, (-v1142));
                                            float v1155 = v1146 * v1074;
                                            float v1156 = 1.0f - v1128;
                                            float v1157 = v1146 * v1075;
                                            float v1158 = v1146 * v1073;
                                            float v1159 = mad(v201, v1133, v1148);
                                            float v1162 = (v1072 - round(v1072)) * asfloat(0x40c90fdbu);
                                            float v1163 = cos(v1162);
                                            float v1164 = mad(v1155, v1156, v1150);
                                            float v1165 = mad(v1157, v1156, v1154);
                                            float v1166 = mad(v1158, v1156, v1152);
                                            float v1167 = mad(v1075, v391, v330);
                                            float v1168 = mad(v200, v1135, v1159);
                                            float v1169 = mad(v1074, v391, v329);
                                            float v1170 = sin(v1162);
                                            float v1171 = mad(v1073, v391, v331);
                                            float v1173 = v396 * v1163;
                                            float v1174 = v395 * v1163;
                                            float v1177 = mad((-v1169), v1133, (-(v1167 * v1134)));
                                            float v1179 = 1.0f / v1168;
                                            float v1180 = v397 * v1163;
                                            float v1182 = mad(v1171, v1135, (-v1177));
                                            float v1183 = mad(v201, v1140, (v197 * v1143));
                                            float v1185 = mad(v1170, v1086, (-v1173));
                                            float v1186 = 1.0f - v1163;
                                            bool v1187 = 0.0f <= v1168;
                                            float v1189 = mad(v1170, v1090, (-v1174));
                                            float v1190 = mad(v200, v1147, v1183);
                                            float v1191 = v1182 * v1179;
                                            bool v1192 = v1182 == 0.0f;
                                            float v1193 = v1192 ? 0.0f : v1191;
                                            float v1195 = mad(v1170, v1088, (-v1180));
                                            bool v1197 = abs(v1168) > 0.0f;
                                            float v1198 = v1187 ? 10000.0f : v1193;
                                            float v1199 = mad(v1157, v1186, v1185);
                                            float v1200 = v1187 ? v1193 : -10000.0f;
                                            float v1201 = mad(v1155, v1186, v1189);
                                            float v1202 = mad(v1158, v1186, v1195);
                                            float v1204 = v1197 ? v1198 : asfloat(0xff7fffffu);
                                            float v1208 = mad(v1086, v382, v330);
                                            float v1212 = mad(v382, (-v1090), v329);
                                            float v1213 = (mad(v382, (-v1086), v330)) * v1165;
                                            float v1216 = mad(v200, v1166, (mad(v201, v1164, (v197 * v1165))));
                                            float v1217 = mad(v200, v1202, (mad(v201, v1201, (v197 * v1199))));
                                            float v1224 = mad((-mad(v1090, v382, v329)), v1201, (-(v1208 * v1199)));
                                            float v1226 = 1.0f / v1216;
                                            float v1228 = mad(mad(v382, v1108, v331), v1166, (-(mad((-v1212), v1164, (-v1213)))));
                                            float v1229 = v1197 ? v1200 : asfloat(0x7f7fffffu);
                                            float v1231 = mad(mad(v1088, v382, v331), v1202, (-v1224));
                                            float v1232 = 1.0f / v1217;
                                            bool v1234 = abs(v1190) > 0.0f;
                                            bool v1235 = 0.0f <= v1216;
                                            float v1236 = v1228 * v1226;
                                            bool v1237 = v1228 == 0.0f;
                                            float v1238 = v1237 ? 0.0f : v1236;
                                            bool v1239 = 0.0f <= v1217;
                                            bool v1241 = abs(v1216) > 0.0f;
                                            bool v1242 = WaveActiveAnyTrue(v1234);
                                            if (v1242)
                                            {
                                                float v1252 = mad((-(mad(v391, (-v1074), v329))), v1140, (-((mad(v391, (-v1075), v330)) * v1143)));
                                                float v1255 = mad(mad(v391, v1145, v331), v1147, (-v1252));
                                                float v1256 = v1255 * (1.0f / v1190);
                                                bool v1257 = v1255 == 0.0f;
                                                float v1258 = v1257 ? 0.0f : v1256;
                                                bool v1259 = 0.0f <= v1190;
                                                float v1260 = v1259 ? 10000.0f : v1258;
                                                float v1261 = v1259 ? v1258 : -10000.0f;
                                                v1265 = (v1234 ? v1260 : asfloat(0xff7fffffu));
                                                v1266 = (v1234 ? v1261 : asfloat(0x7f7fffffu));
                                            }
                                            else
                                            {
                                                v1265 = asfloat(0xff7fffffu);
                                                v1266 = asfloat(0x7f7fffffu);
                                            }
                                            float v1267 = v1231 * v1232;
                                            bool v1268 = v1231 == 0.0f;
                                            float v1269 = v1268 ? 0.0f : v1267;
                                            float v1270 = v1235 ? v1238 : -10000.0f;
                                            float v1271 = v1235 ? 10000.0f : v1238;
                                            bool v1273 = abs(v1217) > 0.0f;
                                            float v1274 = v1239 ? 10000.0f : v1269;
                                            float v1275 = v1239 ? v1269 : -10000.0f;
                                            float v1278 = v1273 ? v1274 : asfloat(0xff7fffffu);
                                            float v1280 = max(max(v1033, v1229), v1266);
                                            float v1284 = min((min(min(v1035, v1204), v1265)), (v1241 ? v1271 : asfloat(0xff7fffffu)));
                                            float v1286 = max(v1280, (v1241 ? v1270 : asfloat(0x7f7fffffu)));
                                            float v1287 = max(v1286, (v1273 ? v1275 : asfloat(0x7f7fffffu)));
                                            v1290 = v1287;
                                            v1291 = min(v1284, v1278);
                                        }
                                    }
                                    else
                                    {
                                        v1290 = asfloat(0x7f7fffffu);
                                        v1291 = asfloat(0xff7fffffu);
                                    }
                                }
                                else
                                {
                                    v1290 = asfloat(0x7f7fffffu);
                                    v1291 = asfloat(0xff7fffffu);
                                }
                                v1294 = v1290;
                                v1295 = v1291;
                            }
                        }
                        else
                        {
                            float v846 = v382 * 0.5f;
                            float v847 = v396 * v382;
                            float v848 = v395 * v382;
                            float v849 = v397 * v382;
                            float v850 = v382 * v382;
                            float v851 = -v330;
                            float v852 = mad(v396, v846, v851);
                            float v853 = v847 * v197;
                            float v854 = -v329;
                            float v855 = mad(v395, v846, v854);
                            float v856 = f16tof32(v335);
                            float v857 = v856 * v856;
                            float v858 = -v852;
                            float v859 = v847 * v858;
                            float v860 = mad(v848, v201, v853);
                            float v861 = -v855;
                            float v862 = v861 * v861;
                            float v863 = -v331;
                            float v864 = mad(v397, v846, v863);
                            float v868 = v857 * v850;
                            float v870 = mad(v849, v200, v860);
                            float v873 = mad(v849, v864, (mad(v848, v855, (-v859))));
                            float v876 = mad(v864, v200, (mad(v855, v201, (-(v858 * v197)))));
                            float v882 = mad(v382, v382, (-(v870 * v870)));
                            float v883 = mad((mad(v864, v864, mad(v852, v852, v862))), v850, (mad((-v873), v873, (-v868))));
                            float v885 = mad(v876, v850, (-(v873 * v870)));
                            float v886 = v395 * v846;
                            float v887 = v396 * v846;
                            float v888 = v397 * v846;
                            float v891 = mad(v885, v885, (-(v883 * v882)));
                            if (0.0f <= v891)
                            {
                                float v895 = sqrt(v891);
                                float v896 = v854 - v886;
                                float v897 = v863 - v888;
                                float v898 = 1.0f / v882;
                                float v900 = (-v885) - v895;
                                float v901 = v895 - v885;
                                float v902 = v900 * v898;
                                bool v903 = v900 == 0.0f;
                                float v904 = v903 ? 0.0f : v902;
                                float v905 = v901 * v898;
                                bool v906 = v901 == 0.0f;
                                float v907 = v906 ? 0.0f : v905;
                                float v908 = mad(v904, v870, v873);
                                float v909 = mad(v907, v870, v873);
                                float v910 = v851 - v887;
                                bool v911 = 0.0f >= v908;
                                bool v912 = 0.0f >= v909;
                                bool v913 = 0.0f < v908;
                                bool v914 = v909 < v850;
                                bool v915 = 0.0f < v909;
                                float v916 = v911 ? v852 : v910;
                                float v917 = v916 * v916;
                                float v918 = v912 ? v852 : v910;
                                float v919 = v918 * v918;
                                float v920 = v197 * v916;
                                float v921 = v197 * v918;
                                float v922 = v911 ? v855 : v896;
                                float v923 = mad(v922, v922, v917);
                                float v924 = v912 ? v855 : v896;
                                float v925 = mad(v924, v924, v919);
                                bool v927 = v908 < v850;
                                float v929 = v911 ? v864 : v897;
                                float v931 = v912 ? v864 : v897;
                                float v933 = mad(v200, v929, mad(v201, v922, v920));
                                float v934 = mad(v200, v931, mad(v201, v924, v921));
                                float v938 = mad(v933, v933, (-(mad(v929, v929, v923) - v857)));
                                float v940 = mad(v934, v934, (-(mad(v931, v931, v925) - v857)));
                                bool v941 = 0.0f < v938;
                                bool v942 = 0.0f < v940;
                                bool v943 = v915 && v914;
                                bool v944 = v927 && v913;
                                bool v945 = v944 || v943;
                                bool v946 = v941 || v945;
                                if (v942 || v946)
                                {
                                    float v953 = (-v933) - sqrt(v938);
                                    float v954 = sqrt(v940) - v934;
                                    float v956 = v943 ? v907 : asfloat(0xff7fffffu);
                                    float v958 = max((v944 ? v904 : asfloat(0xff7fffffu)), v956);
                                    float v959 = max(v958, (v941 ? v953 : asfloat(0xff7fffffu)));
                                    float v961 = v943 ? v907 : asfloat(0x7f7fffffu);
                                    float v963 = min((v944 ? v904 : asfloat(0x7f7fffffu)), v961);
                                    float v964 = min(v963, (v941 ? v953 : asfloat(0x7f7fffffu)));
                                    float v966 = max(v959, (v942 ? v954 : asfloat(0xff7fffffu)));
                                    float v968 = min(v964, (v942 ? v954 : asfloat(0x7f7fffffu)));
                                    v970 = v968;
                                    v971 = v966;
                                }
                                else
                                {
                                    v970 = asfloat(0x7f7fffffu);
                                    v971 = asfloat(0xff7fffffu);
                                }
                            }
                            else
                            {
                                v970 = asfloat(0x7f7fffffu);
                                v971 = asfloat(0xff7fffffu);
                            }
                            v1294 = v970;
                            v1295 = v971;
                        }
                    }
                    else
                    {
                        float v832 = mad(v331, v200, (mad(v329, v201, (v330 * v197))));
                        float v833 = mad(v331, v331, (mad(v329, v329, (v330 * v330))));
                        float v836 = mad(v386, v386, (mad(v832, v832, (-v833))));
                        float v837 = sqrt(v836);
                        bool v838 = 0.0f > v836;
                        float v839 = v832 - v837;
                        float v840 = v837 + v832;
                        v1294 = (v838 ? asfloat(0x7f7fffffu) : v839);
                        v1295 = (v838 ? asfloat(0xff7fffffu) : v840);
                    }
                    v1297 = asfloat(0x7f7fffffu);
                    v1298 = asfloat(0xff7fffffu);
                    v1299 = v1294;
                    v1300 = v1295;
                }
                else
                {
                    uint v401 = v361 >> 16u;
                    float v405 = mad(v331, v331, (mad(v330, v330, (v329 * v329))));
                    float v408 = (f16tof32((v341 >> 16u))) * (1.0f / f16tof32(v341));
                    uint v411 = t2_0.Load((min(((v310 + 68u) + v317), 0x7fffffc0u)));
                    float v413 = 1.0f / v408;
                    float v415 = 1.0f / f16tof32(v411);
                    float v416 = f16tof32(v401);
                    float v417 = v415 * v413;
                    bool v418 = v415 == 0.0f;
                    bool v419 = v413 == 0.0f;
                    bool v420 = v418 || v419;
                    float v423 = min(v386, (max(v416, (v420 ? 0.0f : v417))));
                    float v424 = v396 * v423;
                    float v425 = v395 * v423;
                    float v426 = v397 * v423;
                    float v427 = v423 * v408;
                    float v428 = v423 * v423;
                    float v432 = -v329;
                    float v437 = -v331;
                    float v438 = mad(v437, v426, (mad(v432, v425, (-(v330 * v424)))));
                    float v439 = mad(v426, v200, mad(v425, v201, (v424 * v197)));
                    float v441 = v428 * (1.0f / mad(v427, v427, v428));
                    bool v442 = v428 == 0.0f;
                    float v443 = v442 ? 0.0f : v441;
                    float v444 = 1.0f / (v438 * v438);
                    float v447 = mad(v432, v201, (-(v330 * v197)));
                    float v448 = v439 * v444;
                    bool v449 = v439 == 0.0f;
                    float v450 = v449 ? 0.0f : v448;
                    float v451 = v428 * v444;
                    float v452 = v442 ? 0.0f : v451;
                    float v453 = v438 * v444;
                    bool v454 = v438 == 0.0f;
                    float v456 = mad(v437, v200, v447);
                    float v460 = v452 * v456;
                    float v462 = mad(v443, v452, (-(v450 * v439)));
                    float v465 = mad(v460, v443, (-((v454 ? 0.0f : v453) * v439)));
                    float v468 = mad(v465, v465, (-(mad((v452 * v405), v443, -1.0f) * v462)));
                    if (0.0f < (asfloat(0x3dcccccdu) + v468))
                    {
                        float v474 = (-v424) - v330;
                        float v476 = (-v425) - v329;
                        float v478 = (-v426) - v331;
                        float v479 = v427 * v439;
                        float v480 = f16tof32(v335);
                        float v481 = v408 * v480;
                        float v484 = v479 * v479;
                        float v487 = mad(v478, v426, (mad(v476, v425, (-((-v474) * v424)))));
                        float v492 = mad(v439, v474, (-(v487 * v197)));
                        float v494 = mad(v439, v476, (-(v487 * v201)));
                        float v496 = mad(v439, v478, (-(v487 * v200)));
                        float v497 = max(0.0f, v468);
                        float v501 = 1.0f / f16tof32(v361);
                        float v502 = mad(v496, v496, (mad(v494, v494, (v492 * v492))));
                        bool v503 = v502 < v484;
                        float v505 = -v487;
                        float v506 = v505 * (1.0f / v439);
                        bool v507 = v505 == 0.0f;
                        float v508 = v507 ? 0.0f : v506;
                        float v509 = min(asfloat(0x7f7fffffu), v508);
                        float v510 = v503 ? v509 : asfloat(0x7f7fffffu);
                        float v511 = max(asfloat(0xff7fffffu), v508);
                        float v512 = v503 ? v511 : asfloat(0xff7fffffu);
                        float v513 = sqrt(v497);
                        float v514 = 1.0f / v462;
                        float v516 = (-v465) - v513;
                        float v517 = v513 - v465;
                        float v518 = v516 * v514;
                        bool v519 = v516 == 0.0f;
                        float v520 = v519 ? 0.0f : v518;
                        float v521 = v517 * v514;
                        bool v522 = v517 == 0.0f;
                        float v523 = v522 ? 0.0f : v521;
                        float v524 = mad(v520, v439, v438);
                        float v525 = mad(v523, v439, v438);
                        float v526 = min(v510, v520);
                        bool v528 = v524 <= v428;
                        bool v530 = 0.0f <= (asfloat(0x3dcccccdu) + v524);
                        float v531 = max(v512, v520);
                        bool v532 = 0.0f <= (asfloat(0x3dcccccdu) + v525);
                        bool v533 = v530 && v528;
                        float v534 = v533 ? v526 : v510;
                        float v535 = v533 ? v531 : v512;
                        bool v536 = v525 <= v428;
                        float v539 = min(v534, v523);
                        float v540 = max(v535, v523);
                        float v541 = mad(v386, v386, (mad(v456, v456, (-v405))));
                        bool v542 = v536 && v532;
                        float v543 = v542 ? v539 : v534;
                        float v544 = v542 ? v540 : v535;
                        bool v545 = 0.0f < v541;
                        float v546 = sqrt(v541);
                        float v548 = (-v456) - v546;
                        float v549 = v545 ? v548 : asfloat(0x7f7fffffu);
                        float v550 = v546 - v456;
                        float v551 = v545 ? v550 : asfloat(0xff7fffffu);
                        if (v415 >= v481)
                        {
                            v787 = asfloat(0xff7fffffu);
                            v788 = asfloat(0x7f7fffffu);
                            v789 = asfloat(0x7f7fffffu);
                            v790 = asfloat(0xff7fffffu);
                        }
                        else
                        {
                            float v555 = max(v423, (v501 + v416));
                            float v556 = v555 - v423;
                            float v557 = -v555;
                            float v559 = mad(v557, v396, (-v330));
                            float v560 = mad(v557, v395, v432);
                            float v561 = mad(v557, v397, v437);
                            float v562 = v396 * v556;
                            float v563 = v395 * v556;
                            float v564 = v397 * v556;
                            float v569 = mad(v478, v564, (mad(v476, v563, (v474 * v562))));
                            float v570 = mad(v200, v564, (mad(v201, v563, (v197 * v562))));
                            float v572 = v569 * v201;
                            float v573 = v569 * v200;
                            float v575 = mad(v570, v474, (-(v569 * v197)));
                            float v576 = v562 * v562;
                            float v578 = (-v559) * v562;
                            float v580 = mad(v570, v476, (-v572));
                            float v582 = mad(v570, v478, (-v573));
                            float v587 = v427 * v570;
                            float v589 = mad(v564, v564, mad(v563, v563, v576));
                            float v590 = mad(v561, v564, (mad(v560, v563, (-v578))));
                            bool v593 = (mad(v582, v582, mad(v580, v580, (v575 * v575)))) < (v587 * v587);
                            float v594 = 1.0f / v570;
                            float v595 = -v569;
                            float v596 = v595 * v594;
                            bool v597 = v595 == 0.0f;
                            float v598 = v597 ? 0.0f : v596;
                            float v599 = min(asfloat(0x7f7fffffu), v598);
                            float v600 = v593 ? v599 : asfloat(0x7f7fffffu);
                            float v601 = max(asfloat(0xff7fffffu), v598);
                            float v602 = v593 ? v601 : asfloat(0xff7fffffu);
                            float v607 = mad(v570, v559, (-(v590 * v197)));
                            float v609 = mad(v570, v560, (-(v590 * v201)));
                            float v611 = mad(v570, v561, (-(v590 * v200)));
                            float v614 = v415 * v570;
                            float v615 = mad(v611, v611, (mad(v609, v609, (v607 * v607))));
                            bool v617 = v615 < (v614 * v614);
                            float v618 = -v590;
                            float v619 = v618 * v594;
                            bool v620 = v618 == 0.0f;
                            float v621 = v620 ? 0.0f : v619;
                            float v622 = min(v600, v621);
                            float v623 = v617 ? v622 : v600;
                            float v624 = max(v602, v621);
                            float v625 = v617 ? v624 : v602;
                            float v626 = v197 * v474;
                            float v627 = v474 * v474;
                            float v628 = v427 - v415;
                            float v629 = v589 * v427;
                            float v630 = v569 * v569;
                            float v631 = mad(v201, v476, v626);
                            float v632 = mad(v476, v476, v627);
                            float v634 = mad(v628, v628, v589);
                            float v635 = v589 * v589;
                            float v642 = v628 * v427;
                            float v647 = mad(mad(v478, v478, v632), v589, ((mad((v628 + v628), v569, (-v629))) * v427));
                            float v649 = mad(v589, v589, (-((v570 * v570) * v634)));
                            float v655 = mad((v642 * v589), v570, (mad(v635, mad(v200, v478, v631), (-((v634 * v569) * v570)))));
                            float v658 = mad(v655, v655, (-((mad(v647, v589, (-(v630 * v634)))) * v649)));
                            if (0.0f < v658)
                            {
                                float v662 = sqrt(v658);
                                float v663 = 1.0f / v649;
                                float v665 = (-v655) - v662;
                                float v666 = v662 - v655;
                                float v667 = v665 * v663;
                                bool v668 = v665 == 0.0f;
                                float v669 = v668 ? 0.0f : v667;
                                float v670 = v666 * v663;
                                bool v671 = v666 == 0.0f;
                                float v672 = v671 ? 0.0f : v670;
                                float v673 = mad(v669, v570, v569);
                                float v674 = min(v623, v669);
                                float v675 = mad(v672, v570, v569);
                                bool v676 = 0.0f < v673;
                                bool v677 = v673 < v589;
                                float v678 = max(v625, v669);
                                bool v679 = v675 < v589;
                                bool v680 = v677 && v676;
                                float v681 = v680 ? v674 : v623;
                                float v682 = v680 ? v678 : v625;
                                bool v683 = 0.0f < v675;
                                float v684 = min(v681, v672);
                                float v685 = max(v682, v672);
                                bool v686 = v683 && v679;
                                v690 = (v686 ? v685 : v682);
                                v691 = (v686 ? v684 : v681);
                            }
                            else
                            {
                                v690 = v625;
                                v691 = v623;
                            }
                            float v692 = v480 - v555;
                            float v693 = v559 * v559;
                            float v694 = v415 * v415;
                            float v695 = v396 * v692;
                            float v696 = v395 * v692;
                            float v697 = v397 * v692;
                            float v698 = mad(v560, v560, v693);
                            float v699 = v695 * v695;
                            float v700 = v695 * v559;
                            float v701 = v695 * v197;
                            float v702 = v559 * v197;
                            float v703 = mad(v561, v561, v698);
                            float v708 = mad(v697, v697, mad(v696, v696, v699));
                            float v709 = mad(v697, v561, mad(v696, v560, v700));
                            float v710 = mad(v697, v200, mad(v696, v201, v701));
                            float v718 = mad(v710, (-v710), v708);
                            float v720 = mad((mad(v561, v200, mad(v560, v201, v702))), v708, (-(v709 * v710)));
                            float v724 = mad(v720, v720, (-(mad(v703, v708, (mad((-v709), v709, (-(v694 * v708))))) * v718)));
                            if (0.0f < v724)
                            {
                                float v728 = sqrt(v724);
                                float v729 = 1.0f / v718;
                                float v731 = (-v720) - v728;
                                float v732 = v728 - v720;
                                float v733 = 1.0f / v710;
                                float v734 = v731 * v729;
                                bool v735 = v731 == 0.0f;
                                float v736 = v735 ? 0.0f : v734;
                                float v737 = v732 * v729;
                                bool v738 = v732 == 0.0f;
                                float v739 = v738 ? 0.0f : v737;
                                float v740 = mad(v736, v710, v709);
                                float v741 = mad(v739, v710, v709);
                                float v742 = min(asfloat(0x7f7fffffu), v736);
                                float v743 = max(asfloat(0xff7fffffu), v736);
                                bool v744 = 0.0f <= v740;
                                bool v745 = 0.0f < v740;
                                bool v746 = v740 < v708;
                                bool v747 = v741 < v708;
                                bool v748 = 0.0f < v741;
                                bool v749 = v746 && v745;
                                float v750 = v749 ? v742 : asfloat(0x7f7fffffu);
                                float v751 = v749 ? v743 : asfloat(0xff7fffffu);
                                bool v752 = 0.0f <= v741;
                                float v754 = (v744 ? v708 : 0.0f) - v709;
                                float v755 = v754 * v733;
                                bool v756 = v754 == 0.0f;
                                float v757 = v756 ? 0.0f : v755;
                                float v758 = min(v750, v739);
                                float v759 = max(v751, v739);
                                float v761 = (v752 ? v708 : 0.0f) - v709;
                                float v762 = mad(v757, v718, v720);
                                bool v763 = v748 && v747;
                                float v764 = v763 ? v758 : v750;
                                float v765 = v763 ? v759 : v751;
                                float v766 = v761 * v733;
                                bool v767 = v761 == 0.0f;
                                float v768 = v767 ? 0.0f : v766;
                                bool v770 = abs(v762) < v728;
                                float v771 = min(v764, v757);
                                float v772 = max(v765, v757);
                                float v774 = v770 ? v771 : v764;
                                float v775 = v770 ? v772 : v765;
                                bool v777 = (abs(mad(v768, v718, v720))) < v728;
                                float v778 = min(v774, v768);
                                float v779 = max(v775, v768);
                                v783 = (v777 ? v778 : v774);
                                v784 = (v777 ? v779 : v775);
                            }
                            else
                            {
                                v783 = asfloat(0x7f7fffffu);
                                v784 = asfloat(0xff7fffffu);
                            }
                            v787 = v690;
                            v788 = v691;
                            v789 = v783;
                            v790 = v784;
                        }
                        float v794 = abs((max(v543, v788) - min(v544, v787)));
                        bool v795 = asfloat(0x3a83126fu) > v794;
                        float v796 = min(v543, v788);
                        float v797 = v795 ? v796 : v543;
                        float v798 = max(v544, v787);
                        float v799 = v795 ? v798 : v544;
                        float v800 = min(asfloat(0x7f7fffffu), v788);
                        float v801 = v795 ? asfloat(0x7f7fffffu) : v800;
                        float v802 = max(asfloat(0xff7fffffu), v787);
                        float v803 = v795 ? asfloat(0xff7fffffu) : v802;
                        float v807 = abs((max(v797, v789) - min(v799, v790)));
                        bool v808 = asfloat(0x3a83126fu) > v807;
                        float v809 = min(v797, v789);
                        float v810 = v808 ? v809 : v797;
                        float v811 = max(v799, v790);
                        float v812 = v808 ? v811 : v799;
                        float v813 = min(v801, v789);
                        float v815 = max(v803, v790);
                        v822 = max((v808 ? v801 : v813), v549);
                        v823 = (min((v808 ? v803 : v815), v551));
                        v824 = max(v810, v549);
                        v825 = min(v812, v551);
                    }
                    else
                    {
                        v822 = asfloat(0x7f7fffffu);
                        v823 = asfloat(0xff7fffffu);
                        v824 = asfloat(0x7f7fffffu);
                        v825 = asfloat(0xff7fffffu);
                    }
                    v1297 = v822;
                    v1298 = v823;
                    v1299 = v824;
                    v1300 = v825;
                }
                uint v1302 = 1u << v309;
                if ((v324 & 150994944u) != 16777216u)
                {
                    v1370 = v1297;
                    v1371 = v1298;
                    v1372 = v1299;
                    v1373 = v1300;
                }
                else
                {
                    uint v1307 = min(((v310 + 60u) + v317), 0x7fffffc0u);
                    uint v1308 = t2_0.Load(v1307);
                    uint v1309 = v1308;
                    if (v1309 < 16777216u)
                    {
                        v1370 = v1297;
                        v1371 = v1298;
                        v1372 = v1299;
                        v1373 = v1300;
                    }
                    else
                    {
                        v1313 = 0u;
                        v1314 = v1297;
                        v1315 = v1298;
                        v1316 = v1299;
                        v1317 = v1300;
                        [loop] while (true)
                        {
                            uint v1319 = v1313 + 1u;
                            uint v1322 = min((v310 + ((v1313 << 5u) + 144u)), v318);
                            float4 v1324 = asfloat(t2_0.Load4((v1322 + v317)));
                            float v1325 = v1324.x;
                            float v1326 = v1324.y;
                            float v1327 = v1324.z;
                            float v1330 = mad(v1327, v200, (mad(v1325, v201, (v1326 * v197))));
                            bool v1332 = abs(v1330) > 0.0f;
                            bool v1334 = v1319 >= (v1309 >> 24u);
                            bool v1335 = WaveActiveAnyTrue(v1332);
                            if (v1335)
                            {
                                float v1337 = v1324.w;
                                float v1347 = mad((-(mad(v1337, (-v1325), v329))), v1325, (-(v1326 * (mad(v1337, (-v1326), v330)))));
                                float v1350 = mad((mad(v1337, (-v1327), v331)), v1327, (-v1347));
                                bool v1351 = 0.0f <= v1330;
                                float v1352 = v1350 * (1.0f / v1330);
                                bool v1353 = v1350 == 0.0f;
                                float v1354 = v1353 ? 0.0f : v1352;
                                float v1355 = v1351 ? v1354 : -10000.0f;
                                float v1356 = v1351 ? 10000.0f : v1354;
                                v1360 = (v1332 ? v1355 : asfloat(0x7f7fffffu));
                                v1361 = (v1332 ? v1356 : asfloat(0xff7fffffu));
                            }
                            else
                            {
                                v1360 = asfloat(0x7f7fffffu);
                                v1361 = asfloat(0xff7fffffu);
                            }
                            v1362 = max(v1316, v1360);
                            v1363 = min(v1317, v1361);
                            v1364 = max(v1314, v1360);
                            v1365 = min(v1315, v1361);
                            if (v1334)
                            {
                                break;
                            }
                            else
                            {
                                v1313 = v1319;
                                v1314 = v1364;
                                v1315 = v1365;
                                v1316 = v1362;
                                v1317 = v1363;
                                continue;
                            }
                        }
                        v1370 = v1364;
                        v1371 = v1365;
                        v1372 = v1362;
                        v1373 = v1363;
                    }
                }
                float v1374 = max(0.0f, v1372);
                uint v1375 = v1302 ^ v305;
                if (v1373 > v1374)
                {
                    float v1379 = v1373 - v1374;
                    float v1380 = v1373 * v197;
                    float v1381 = v1373 * v201;
                    float v1382 = v1372 * v200;
                    float v1383 = v1372 * v197;
                    float v1384 = v1372 * v201;
                    float v1389 = viewAxis.y;
                    float2 v1397 = viewParams.xy;
                    float v1398 = v1397.x;
                    float v1399 = v1397.y;
                    bool v1401 = fixedStepCount != 0u;
                    float v1403 = -viewAxis.x;
                    float v1406 = invScale;
                    float v1407 = -viewAxis.z;
                    float v1409 = rayProjection * v1374;
                    float v1411 = rayProjection * v1379;
                    float v1412 = v1409 * v1406;
                    bool v1413 = v1409 == 0.0f;
                    float v1416 = min((rayProjection * v1373), v71);
                    float v1417 = mad((saturate((v1413 ? 0.0f : v1412))), v1399, 1.0f);
                    float v1419 = v1398 * log2(v1417);
                    bool v1420 = v1398 == 0.0f;
                    float4 v1422 = t2_10.SampleLevel(smp0, float3(v90, v91, (v1420 ? 0.0f : v1419)), 0.0f);
                    float v1423 = v1422.x;
                    float v1424 = v1422.y;
                    float v1425 = v1422.z;
                    float v1426 = v1373 * v200;
                    if (v1401)
                    {
                        v2194 = float(fixedStepCount);
                    }
                    else
                    {
                        float v1429 = saturate((asfloat(0x3e4ccccdu) * v1409));
                        uint v1430 = v310 + 72u;
                        float v1433 = sqrt(v1429);
                        float v1434 = v379 * v125;
                        float v1435 = mad(asfloat(0x3e59999au), v376, (asfloat(0x3f372474u) * v377));
                        float v1436 = ceil((100.0f * v1411));
                        float v1437 = v1374 * v201;
                        float v1438 = v1374 * v197;
                        float v1440 = mad(v1433, -20.0f, 32.0f);
                        float v1442 = v1434 * (mad(asfloat(0x3d93a92au), v378, v1435));
                        uint v1446 = t2_0.Load((min((v1430 + v317), 0x7fffffc0u)));
                        float v1449 = v1374 * v200;
                        float v1451 = v1442 * f16tof32((32736u & (v322 >> 17u)));
                        float v1452 = max(4.0f, min(v1436, v1440));
                        float v1454 = float(((v1446 >> 10u) & 0x3fu));
                        if (v393)
                        {
                            float v1869 = v1438 - v330;
                            float v1870 = v1437 - v329;
                            float v1871 = v1449 - v331;
                            float v1872 = mad(asfloat(0x3de38e39u), v1379, v1374);
                            float v1874 = mad(asfloat(0x3e638e39u), v1379, v1374);
                            float v1875 = -v330;
                            float v1876 = mad(v1872, v197, v1875);
                            float v1877 = mad(v1870, v1870, (v1869 * v1869));
                            float v1878 = -v329;
                            float v1879 = mad(v1872, v201, v1878);
                            float v1880 = -v331;
                            float v1881 = mad(v1872, v200, v1880);
                            float v1882 = mad(asfloat(0x3eaaaaabu), v1379, v1374);
                            float v1883 = v1876 * v1876;
                            float v1884 = mad(v1871, v1871, v1877);
                            float v1885 = mad(v1874, v197, v1875);
                            float v1886 = mad(v1874, v201, v1878);
                            float v1887 = mad(v1882, v201, v1878);
                            float v1888 = mad(v1879, v1879, v1883);
                            float v1889 = f16tof32(v387);
                            float v1890 = v1884 * v1889;
                            float v1891 = mad(v1874, v200, v1880);
                            float v1892 = mad(v1882, v197, v1875);
                            float v1893 = mad(v1882, v200, v1880);
                            float v1894 = mad(v1881, v1881, v1888);
                            float v1895 = v1885 * v1885;
                            float v1898 = saturate((mad((-v1890), v1890, 1.0f)));
                            float v1899 = v381 + v1884;
                            float v1900 = v1892 * v1892;
                            float v1901 = v1894 * v1889;
                            float v1902 = mad(v1886, v1886, v1895);
                            float v1904 = saturate((10000.0f * v1884));
                            float v1905 = 1.0f / v1899;
                            float v1906 = v1898 * v1898;
                            float v1907 = v381 + v1894;
                            float v1910 = saturate((mad((-v1901), v1901, 1.0f)));
                            float v1911 = mad(v1887, v1887, v1900);
                            float v1912 = mad(v1891, v1891, v1902);
                            float v1914 = saturate((10000.0f * v1894));
                            float v1915 = 1.0f / v1907;
                            float v1916 = v1906 * v1904;
                            float v1917 = v1910 * v1910;
                            float v1918 = v381 * v1905;
                            bool v1919 = v381 == 0.0f;
                            float v1920 = v1919 ? 0.0f : v1918;
                            float v1921 = mad(asfloat(0x3ee38e39u), v1379, v1374);
                            float v1922 = mad(v1893, v1893, v1911);
                            float v1923 = v1912 * v1889;
                            float v1924 = mad(v1917, v1914, v1916);
                            float v1925 = v381 + v1912;
                            float v1926 = mad(v1921, v197, v1875);
                            float v1927 = v1922 * v1889;
                            float v1928 = mad(v381, v1915, v1920);
                            float v1931 = saturate((mad((-v1923), v1923, 1.0f)));
                            float v1932 = 1.0f / v1925;
                            float v1933 = mad(v1921, v201, v1878);
                            float v1934 = v1926 * v1926;
                            float v1936 = saturate((10000.0f * v1912));
                            float v1937 = v1931 * v1931;
                            float v1940 = saturate((mad((-v1927), v1927, 1.0f)));
                            float v1941 = v1384 - v329;
                            float v1942 = mad(v1933, v1933, v1934);
                            float v1943 = v381 + v1922;
                            float v1944 = mad(v1937, v1936, v1924);
                            float v1945 = mad(v381, v1932, v1928);
                            float v1946 = v1940 * v1940;
                            float v1947 = v1380 - v330;
                            float v1948 = v1383 - v330;
                            float v1949 = 1.0f / v1943;
                            float v1950 = v1381 - v329;
                            float v1951 = v1947 * v1947;
                            float v1952 = v1948 * v1948;
                            float v1953 = mad(v1921, v200, v1880);
                            float v1954 = mad(asfloat(0x3f0e38e4u), v1379, v1374);
                            float v1955 = v1382 - v331;
                            float v1956 = v1426 - v331;
                            float v1957 = mad(v1941, v1941, v1952);
                            float v1958 = mad(v1950, v1950, v1951);
                            float v1959 = mad(v1953, v1953, v1942);
                            float v1960 = mad(v1954, v197, v1875);
                            float v1962 = saturate((10000.0f * v1922));
                            float v1963 = mad(v1955, v1955, v1957);
                            float v1964 = mad(v1956, v1956, v1958);
                            float v1965 = v1959 * v1889;
                            float v1966 = mad(v1954, v201, v1878);
                            float v1967 = v1960 * v1960;
                            float v1968 = sqrt(v1963);
                            float v1969 = v381 + v1959;
                            float v1970 = mad(v1946, v1962, v1944);
                            float v1973 = saturate((mad((-v1965), v1965, 1.0f)));
                            float v1974 = sqrt(v1964);
                            float v1975 = mad(v1954, v200, v1880);
                            float v1976 = mad(v1966, v1966, v1967);
                            float v1978 = saturate((10000.0f * v1959));
                            float v1979 = mad(asfloat(0x3f2aaaabu), v1379, v1374);
                            float v1980 = 1.0f / v1969;
                            float v1981 = mad(v381, v1949, v1945);
                            float v1982 = mad(v1975, v1975, v1976);
                            float v1984 = v1373 - v1372;
                            float v1985 = v1974 + v1968;
                            float v1986 = v1982 * v1889;
                            float v1987 = mad((v1973 * v1973), v1978, v1970);
                            float v1988 = mad(v1979, v197, v1875);
                            float v1989 = v381 + v1982;
                            float v1990 = 1.0f / v1985;
                            float v1991 = mad(v381, v1980, v1981);
                            float v1992 = mad(asfloat(0x3f471c72u), v1379, v1374);
                            float v1993 = v1988 * v1988;
                            float v1996 = saturate((mad((-v1986), v1986, 1.0f)));
                            float v1997 = 1.0f / v1989;
                            float v1998 = mad(v1979, v201, v1878);
                            float v1999 = mad(v1979, v200, v1880);
                            float v2000 = mad(v1992, v201, v1878);
                            float v2001 = v1996 * v1996;
                            float v2003 = saturate((10000.0f * v1982));
                            float v2004 = mad(v1998, v1998, v1993);
                            float v2005 = v1968 * v1990;
                            bool v2006 = v1968 == 0.0f;
                            float v2007 = v2006 ? 0.0f : v2005;
                            float v2009 = mad(v2001, v2003, v1987);
                            float v2010 = mad(v1999, v1999, v2004);
                            float v2011 = v1984 * v201;
                            float v2012 = mad((v1984 * v197), v2007, v1948);
                            float v2013 = mad(v1992, v197, v1875);
                            float v2014 = v1984 * v200;
                            float v2015 = v2010 * v1889;
                            float v2016 = mad(v2011, v2007, v1941);
                            float v2017 = v2012 * v2012;
                            float v2018 = v2013 * v2013;
                            float v2019 = mad(v2014, v2007, v1955);
                            float v2020 = mad(v1992, v200, v1880);
                            float v2023 = saturate((mad((-v2015), v2015, 1.0f)));
                            float v2026 = v381 + v2010;
                            float v2028 = saturate((10000.0f * v2010));
                            float v2029 = mad(v2019, v2019, mad(v2016, v2016, v2017));
                            float v2030 = mad(v2020, v2020, mad(v2000, v2000, v2018));
                            float v2031 = v2023 * v2023;
                            float v2032 = 1.0f / v2026;
                            float v2033 = mad(v381, v1997, v1991);
                            float v2034 = mad(asfloat(0x3f638e39u), v1379, v1374);
                            float v2035 = v381 + v2030;
                            float v2036 = mad(v2031, v2028, v2009);
                            float v2038 = rsqrt((max(v2029, asfloat(0x00800000u))));
                            float v2039 = v2030 * v1889;
                            float v2040 = v1379 + v1374;
                            float v2041 = mad(v381, v2032, v2033);
                            float v2042 = 1.0f / v2035;
                            float v2043 = mad(v2034, v197, v1875);
                            float v2046 = saturate((mad((-v2039), v2039, 1.0f)));
                            float v2047 = mad(v2034, v201, v1878);
                            float v2048 = v2012 * v2038;
                            float v2049 = v2016 * v2038;
                            float v2050 = v2043 * v2043;
                            float v2051 = mad(v2040, v197, v1875);
                            float v2052 = v2019 * v2038;
                            float v2053 = v396 * v2048;
                            float v2054 = v2046 * v2046;
                            float v2055 = mad(v2047, v2047, v2050);
                            float v2056 = mad(v2040, v201, v1878);
                            float v2057 = mad(v2040, v200, v1880);
                            float v2059 = mad(v2034, v200, v1880);
                            float v2061 = mad(v381, v2042, v2041);
                            float v2062 = mad(v397, v2052, mad(v395, v2049, v2053));
                            float v2065 = saturate((10000.0f * v2030));
                            float v2066 = mad(v2056, v2056, (v2051 * v2051));
                            float v2067 = mad(v2059, v2059, v2055);
                            float v2071 = mad(f16tof32(v325), saturate(v2062), (f16tof32((v325 >> 16u))));
                            float v2072 = saturate(v2071);
                            float v2073 = mad(v2054, v2065, v2036);
                            float v2074 = mad(v2057, v2057, v2066);
                            float v2075 = v381 + v2067;
                            float v2076 = v2067 * v1889;
                            float v2077 = v2072 * v2072;
                            float v2079 = mad(v2072, (-v2072), v2072);
                            float v2080 = v2074 * v1889;
                            float v2081 = 1.0f / v2075;
                            float v2084 = saturate((mad((-v2076), v2076, 1.0f)));
                            float v2089 = saturate((10000.0f * v2067));
                            float v2090 = v2084 * v2084;
                            float v2091 = 1.0f / (v381 + v2074);
                            float v2092 = mad((v2077 * v2077), mad(-2.0f, v2077, 3.0f), v2079);
                            float v2096 = saturate((mad((-v2080), v2080, 1.0f)));
                            float v2099 = v2092 * v2072;
                            float v2105 = v2099 * v2099;
                            float v2107 = ((asfloat(0x3c23d70bu) * v359) * v1451) * mad(v381, v2091, mad(v381, v2081, v2061));
                            float v2109 = v2107 * (mad((v2096 * v2096), (saturate((10000.0f * v2074))), mad(v2090, v2089, v2073)));
                            float v2110 = max(asfloat(0x3a83126fu), (v2105 * v2105));
                            v2112 = v2109;
                            v2113 = v2110;
                            float v2114 = v2112 * v2113;
                            v2116 = v2114;
                        }
                        else
                        {
                            if (v367)
                            {
                                if (v366 == 2u)
                                {
                                    float v1679 = v382 * 0.5f;
                                    float v1681 = mad(v1679, (-v395), v329);
                                    float v1683 = mad(v1679, (-v396), v330);
                                    float v1685 = mad(v1679, (-v397), v331);
                                    v1687 = 0u;
                                    v1688 = 0.0f;
                                    v1689 = 0.0f;
                                    // The segment direction and its squared length are fixed for the walk.
                                    float v1691 = asfloat(0x3de38e39u) * v1379;
                                    float v1692 = v396 * v382;
                                    float v1693 = v395 * v382;
                                    float v1694 = v397 * v382;
                                    float v1708 = mad(v1694, v1694, (mad(v1693, v1693, (v1692 * v1692))));
                                    float v1709 = 1.0f / v1708;
                                    [loop] while (true)
                                    {
                                        float v1690 = float(int(v1687));
                                        uint v1695 = v1687 + 1u;
                                        float v1696 = mad(v1691, v1690, v1374);
                                        float v1697 = -v1683;
                                        float v1699 = -v1681;
                                        float v1701 = -v1685;
                                        float v1704 = mad(mad(v1696, v201, v1699), v1693, (mad(v1696, v197, v1697) * v1692));
                                        float v1705 = mad(mad(v1696, v200, v1701), v1694, v1704);
                                        float v1710 = v1705 * v1709;
                                        bool v1711 = v1705 == 0.0f;
                                        float v1713 = saturate((v1711 ? 0.0f : v1710));
                                        float v1717 = mad(v1713, v1692, v1683) - v330;
                                        float v1718 = mad(v1713, v1693, v1681) - v329;
                                        float v1719 = mad(v1713, v1694, v1685) - v331;
                                        float v1722 = mad(v1719, v1719, (mad(v1718, v1718, (v1717 * v1717))));
                                        float v1723 = 1.0f / v1722;
                                        float v1724 = f16tof32(v387);
                                        float v1725 = v1722 * v1724;
                                        float v1727 = saturate((10000.0f * v1722));
                                        float v1730 = saturate((mad((-v1725), v1725, 1.0f)));
                                        float v1731 = mad(v381, v1723, v1688);
                                        uint v1734 = v1687 + 2u;
                                        float v1735 = mad(v1691, float(int(v1695)), v1374);
                                        float v1736 = mad((v1730 * v1730), v1727, v1689);
                                        float v1741 = mad(mad(v1735, v201, v1699), v1693, (mad(v1735, v197, v1697) * v1692));
                                        float v1742 = mad(mad(v1735, v200, v1701), v1694, v1741);
                                        float v1743 = v1742 * v1709;
                                        bool v1744 = v1742 == 0.0f;
                                        float v1746 = saturate((v1744 ? 0.0f : v1743));
                                        float v1750 = mad(v1746, v1692, v1683) - v330;
                                        float v1751 = mad(v1746, v1693, v1681) - v329;
                                        float v1752 = mad(v1746, v1694, v1685) - v331;
                                        float v1755 = mad(v1752, v1752, (mad(v1751, v1751, (v1750 * v1750))));
                                        float v1757 = v1755 * v1724;
                                        float v1759 = saturate((10000.0f * v1755));
                                        float v1762 = saturate((mad((-v1757), v1757, 1.0f)));
                                        float v1763 = mad(v381, (1.0f / v1755), v1731);
                                        uint v1766 = v1687 + 3u;
                                        float v1767 = mad(v1691, float(int(v1734)), v1374);
                                        float v1768 = mad((v1762 * v1762), v1759, v1736);
                                        float v1773 = mad(mad(v1767, v201, v1699), v1693, (mad(v1767, v197, v1697) * v1692));
                                        float v1774 = mad(mad(v1767, v200, v1701), v1694, v1773);
                                        float v1775 = v1774 * v1709;
                                        bool v1776 = v1774 == 0.0f;
                                        float v1778 = saturate((v1776 ? 0.0f : v1775));
                                        float v1782 = mad(v1778, v1692, v1683) - v330;
                                        float v1783 = mad(v1778, v1693, v1681) - v329;
                                        float v1784 = mad(v1778, v1694, v1685) - v331;
                                        float v1787 = mad(v1784, v1784, (mad(v1783, v1783, (v1782 * v1782))));
                                        float v1789 = v1787 * v1724;
                                        float v1791 = saturate((10000.0f * v1787));
                                        float v1794 = saturate((mad((-v1789), v1789, 1.0f)));
                                        float v1795 = mad(v381, (1.0f / v1787), v1763);
                                        uint v1798 = v1687 + 4u;
                                        uint v1799 = v1687 + 5u;
                                        float v1800 = mad(v1691, float(int(v1766)), v1374);
                                        float v1801 = mad((v1794 * v1794), v1791, v1768);
                                        bool v1802 = v1799 == 10u;
                                        float v1807 = mad(mad(v1800, v201, v1699), v1693, (mad(v1800, v197, v1697) * v1692));
                                        float v1808 = mad(mad(v1800, v200, v1701), v1694, v1807);
                                        float v1809 = v1808 * v1709;
                                        bool v1810 = v1808 == 0.0f;
                                        float v1812 = saturate((v1810 ? 0.0f : v1809));
                                        float v1816 = mad(v1812, v1692, v1683) - v330;
                                        float v1817 = mad(v1812, v1693, v1681) - v329;
                                        float v1818 = mad(v1812, v1694, v1685) - v331;
                                        float v1821 = mad(v1818, v1818, (mad(v1817, v1817, (v1816 * v1816))));
                                        float v1823 = v1821 * v1724;
                                        float v1828 = saturate((mad((-v1823), v1823, 1.0f)));
                                        float v1829 = mad(v381, (1.0f / v1821), v1795);
                                        float v1832 = mad(v1691, float(int(v1798)), v1374);
                                        float v1833 = mad((v1828 * v1828), (saturate((10000.0f * v1821))), v1801);
                                        float v1838 = mad(mad(v1832, v201, v1699), v1693, (mad(v1832, v197, v1697) * v1692));
                                        float v1839 = mad(mad(v1832, v200, v1701), v1694, v1838);
                                        float v1840 = v1839 * v1709;
                                        bool v1841 = v1839 == 0.0f;
                                        float v1843 = saturate((v1841 ? 0.0f : v1840));
                                        float v1847 = mad(v1843, v1693, v1681) - v329;
                                        float v1848 = mad(v1843, v1692, v1683) - v330;
                                        float v1849 = mad(v1843, v1694, v1685) - v331;
                                        float v1852 = mad(v1849, v1849, (mad(v1847, v1847, (v1848 * v1848))));
                                        float v1853 = v1852 * v1724;
                                        float v1859 = saturate((mad((-v1853), v1853, 1.0f)));
                                        v1861 = mad(v381, (1.0f / v1852), v1829);
                                        v1862 = mad((v1859 * v1859), (saturate((10000.0f * v1852))), v1833);
                                        if (v1802)
                                        {
                                            break;
                                        }
                                        else
                                        {
                                            v1687 = v1799;
                                            v1688 = v1861;
                                            v1689 = v1862;
                                            continue;
                                        }
                                    }
                                    float v1866 = ((asfloat(0x3c23d70bu) * v359) * v1451) * v1861;
                                    v2116 = (v1866 * v1862);
                                }
                                else
                                {
                                    float v1639 = v1379 * v197;
                                    float v1640 = v1379 * v201;
                                    float v1642 = v1379 * v200;
                                    float v1649 = mad(v1642, v1642, (mad(v1640, v1640, (v1639 * v1639))));
                                    float v1650 = mad((v331 - v1449), v1642, (mad((v329 - v1437), v1640, ((v330 - v1438) * v1639))));
                                    float v1652 = v1650 * (1.0f / v1649);
                                    bool v1653 = v1650 == 0.0f;
                                    float v1655 = saturate((v1653 ? 0.0f : v1652));
                                    float v1659 = mad(v1655, v1639, v1438) - v330;
                                    float v1660 = mad(v1655, v1640, v1437) - v329;
                                    float v1661 = mad(v1655, v1642, v1449) - v331;
                                    float v1664 = mad(v1661, v1661, (mad(v1660, v1660, (v1659 * v1659))));
                                    float v1666 = v1664 * f16tof32(v387);
                                    float v1669 = saturate((10000.0f * v1664));
                                    float v1672 = saturate((mad((-v1666), v1666, 1.0f)));
                                    float v1673 = (1.0f / v1664) * v1451;
                                    bool v1674 = v1451 == 0.0f;
                                    float v1676 = v1672 * v1672;
                                    v2112 = (v1676 * (v1674 ? 0.0f : v1673));
                                    v2113 = v1669;
                                    float v2114 = v2112 * v2113;
                                    v2116 = v2114;
                                }
                            }
                            else
                            {
                                float v1457 = v1438 - v330;
                                float v1458 = v1437 - v329;
                                float v1459 = v1449 - v331;
                                float v1460 = mad(asfloat(0x3de38e39u), v1379, v1374);
                                float v1462 = mad(asfloat(0x3e638e39u), v1379, v1374);
                                float v1463 = -v330;
                                float v1464 = mad(v1460, v197, v1463);
                                float v1465 = mad(v1458, v1458, (v1457 * v1457));
                                float v1466 = -v329;
                                float v1467 = mad(v1460, v201, v1466);
                                float v1468 = -v331;
                                float v1469 = mad(v1460, v200, v1468);
                                float v1470 = mad(v1462, v197, v1463);
                                float v1471 = v1464 * v1464;
                                float v1472 = mad(v1459, v1459, v1465);
                                float v1473 = mad(v1462, v201, v1466);
                                float v1474 = mad(asfloat(0x3eaaaaabu), v1379, v1374);
                                float v1475 = mad(asfloat(0x3ee38e39u), v1379, v1374);
                                float v1476 = mad(v1467, v1467, v1471);
                                float v1477 = mad(v1462, v200, v1468);
                                float v1478 = v1470 * v1470;
                                float v1479 = f16tof32(v387);
                                float v1480 = v1472 * v1479;
                                float v1481 = mad(v1474, v197, v1463);
                                float v1482 = mad(v1469, v1469, v1476);
                                float v1483 = 1.0f / v1472;
                                float v1484 = mad(v1473, v1473, v1478);
                                float v1487 = saturate((mad((-v1480), v1480, 1.0f)));
                                float v1489 = saturate((10000.0f * v1472));
                                float v1490 = v1482 * v1479;
                                float v1491 = mad(v1474, v201, v1466);
                                float v1492 = mad(v1477, v1477, v1484);
                                float v1493 = v1487 * v1487;
                                float v1494 = v1481 * v1481;
                                float v1497 = saturate((mad((-v1490), v1490, 1.0f)));
                                float v1498 = 1.0f / v1482;
                                float v1500 = saturate((10000.0f * v1482));
                                float v1501 = v1493 * v1489;
                                float v1502 = v1492 * v1479;
                                float v1503 = v1497 * v1497;
                                float v1504 = v381 * v1483;
                                bool v1505 = v381 == 0.0f;
                                float v1506 = v1505 ? 0.0f : v1504;
                                float v1507 = mad(v1491, v1491, v1494);
                                float v1508 = mad(v1475, v197, v1463);
                                float v1509 = mad(v1474, v200, v1468);
                                float v1512 = saturate((mad((-v1502), v1502, 1.0f)));
                                float v1513 = mad(v1503, v1500, v1501);
                                float v1514 = mad(v381, v1498, v1506);
                                float v1515 = mad(v1509, v1509, v1507);
                                float v1516 = v1512 * v1512;
                                float v1518 = saturate((10000.0f * v1492));
                                float v1519 = mad(v1475, v201, v1466);
                                float v1520 = v1508 * v1508;
                                float v1521 = mad(asfloat(0x3f0e38e4u), v1379, v1374);
                                float v1522 = mad(v1475, v200, v1468);
                                float v1523 = mad(v1516, v1518, v1513);
                                float v1524 = 1.0f / v1492;
                                float v1526 = mad(v1521, v197, v1463);
                                float v1527 = v1515 * v1479;
                                float v1528 = mad(v1521, v201, v1466);
                                float v1529 = mad(v1522, v1522, mad(v1519, v1519, v1520));
                                float v1530 = v1526 * v1526;
                                float v1533 = saturate((mad((-v1527), v1527, 1.0f)));
                                float v1534 = 1.0f / v1515;
                                float v1535 = mad(v1521, v200, v1468);
                                float v1536 = v1529 * v1479;
                                float v1537 = mad(v1528, v1528, v1530);
                                float v1538 = mad(v381, v1524, v1514);
                                float v1539 = v1533 * v1533;
                                float v1541 = saturate((10000.0f * v1515));
                                float v1544 = saturate((mad((-v1536), v1536, 1.0f)));
                                float v1545 = mad(v1535, v1535, v1537);
                                float v1546 = mad(asfloat(0x3f2aaaabu), v1379, v1374);
                                float v1548 = saturate((10000.0f * v1529));
                                float v1549 = mad(v1539, v1541, v1523);
                                float v1550 = v1544 * v1544;
                                float v1551 = mad(v381, v1534, v1538);
                                float v1552 = mad(v1546, v197, v1463);
                                float v1553 = v1545 * v1479;
                                float v1554 = 1.0f / v1529;
                                float v1555 = mad(v1550, v1548, v1549);
                                float v1556 = mad(v1546, v201, v1466);
                                float v1560 = saturate((mad((-v1553), v1553, 1.0f)));
                                float v1561 = 1.0f / v1545;
                                float v1563 = saturate((10000.0f * v1545));
                                float v1564 = mad(v1556, v1556, (v1552 * v1552));
                                float v1566 = mad(asfloat(0x3f471c72u), v1379, v1374);
                                float v1567 = mad(v381, v1554, v1551);
                                float v1568 = mad(v1546, v200, v1468);
                                float v1569 = mad((v1560 * v1560), v1563, v1555);
                                float v1570 = mad(v1566, v197, v1463);
                                float v1571 = mad(v1568, v1568, v1564);
                                float v1572 = mad(v1566, v201, v1466);
                                float v1573 = mad(v381, v1561, v1567);
                                float v1574 = mad(asfloat(0x3f638e39u), v1379, v1374);
                                float v1575 = v1570 * v1570;
                                float v1576 = v1571 * v1479;
                                float v1577 = v1379 + v1374;
                                float v1578 = mad(v1566, v200, v1468);
                                float v1579 = mad(v1574, v197, v1463);
                                float v1580 = mad(v1572, v1572, v1575);
                                float v1583 = saturate((mad((-v1576), v1576, 1.0f)));
                                float v1584 = mad(v1574, v201, v1466);
                                float v1585 = 1.0f / v1571;
                                float v1587 = saturate((10000.0f * v1571));
                                float v1588 = mad(v1578, v1578, v1580);
                                float v1589 = v1579 * v1579;
                                float v1590 = mad(v1577, v197, v1463);
                                float v1591 = v1583 * v1583;
                                float v1592 = mad(v1574, v200, v1468);
                                float v1593 = v1588 * v1479;
                                float v1594 = mad(v1584, v1584, v1589);
                                float v1595 = mad(v1577, v201, v1466);
                                float v1596 = v1590 * v1590;
                                float v1597 = mad(v1591, v1587, v1569);
                                float v1600 = saturate((mad((-v1593), v1593, 1.0f)));
                                float v1601 = mad(v1592, v1592, v1594);
                                float v1602 = mad(v1577, v200, v1468);
                                float v1603 = mad(v1595, v1595, v1596);
                                float v1604 = 1.0f / v1588;
                                float v1605 = mad(v381, v1585, v1573);
                                float v1606 = v1600 * v1600;
                                float v1607 = v1601 * v1479;
                                float v1610 = mad(v1602, v1602, v1603);
                                float v1611 = 1.0f / v1601;
                                float v1614 = saturate((mad((-v1607), v1607, 1.0f)));
                                float v1615 = mad(v1606, (saturate((10000.0f * v1588))), v1597);
                                float v1617 = v1610 * v1479;
                                float v1618 = 1.0f / v1610;
                                float v1622 = mad(v381, v1611, mad(v381, v1604, v1605));
                                float v1625 = saturate((mad((-v1617), v1617, 1.0f)));
                                float v1627 = mad((v1614 * v1614), (saturate((10000.0f * v1601))), v1615);
                                float v1633 = mad((v1625 * v1625), (saturate((10000.0f * v1610))), v1627);
                                float v1634 = ((asfloat(0x3c23d70bu) * v359) * v1451) * mad(v381, v1618, v1622);
                                v2116 = (v1634 * v1633);
                            }
                        }
                        float v2117 = v330 - v1438;
                        float v2118 = v330 - v1380;
                        float v2119 = v329 - v1437;
                        float v2120 = v329 - v1381;
                        float v2121 = v331 - v1449;
                        float v2124 = v331 - v1426;
                        float v2126 = v2116 * f16tof32(v390);
                        float v2130 = mad(v2121, v2121, mad(v2119, v2119, (v2117 * v2117)));
                        float v2131 = mad(v2124, v2124, mad(v2120, v2120, (v2118 * v2118)));
                        float v2132 = (asfloat(0x3d020821u) * v1452) * v1454;
                        float v2134 = rsqrt((max(v2130, asfloat(0x00800000u))));
                        float v2136 = rsqrt((max(v2131, asfloat(0x00800000u))));
                        float v2145 = mad((v2134 * v2119), v201, ((v2134 * v2117) * v197));
                        float v2146 = mad((v2136 * v2120), v201, ((v2136 * v2118) * v197));
                        float v2153 = max((abs(mad((v2134 * v2121), v200, v2145))), (abs(mad((v2136 * v2124), v200, v2146))));
                        float v2157 = mad(v2153, asfloat(0xbfcccccdu), asfloat(0x3fd1eb86u));
                        float v2161 = exp2(((asfloat(0xbfb8aa3bu) * v125) * (max(0.0f, (v1416 - v1409)))));
                        float v2167 = asfloat(0x3ceaaef8u) * (1.0f / (exp2((1.5f * log2(v2157)))));
                        float v2171 = (max(max(v298, v301), v303)) + (max(asfloat(0x38d1b717u), v207));
                        float v2172 = ((1.0f - v2161) * (v2126 * v2167)) * invDepth;
                        float v2178 = max((max((v2172 * v1423), (v2172 * v1424))), (v2172 * v1425));
                        float v2179 = v2178 * (1.0f / v2171);
                        bool v2180 = v2178 == 0.0f;
                        float v2182 = saturate((v2180 ? 0.0f : v2179));
                        float v2185 = (v2182 * v2182) * mad(-2.0f, v2182, 3.0f);
                        float v2190 = max(2.0f, (round((v2132 * (sqrt(sqrt(v2185)))))));
                        v2194 = v2190;
                    }
                    if (v393)
                    {
                        float v2197 = v1380 - v330;
                        float v2198 = v1383 - v330;
                        float v2199 = v1384 - v329;
                        float v2200 = v1381 - v329;
                        float v2201 = v1382 - v331;
                        float v2204 = v1426 - v331;
                        float v2207 = mad(v2204, v2204, (mad(v2200, v2200, (v2197 * v2197))));
                        float v2208 = mad(v2201, v2201, (mad(v2199, v2199, (v2198 * v2198))));
                        float v2210 = sqrt(v2208);
                        float v2212 = 1.0f / (sqrt(v2207) + v2210);
                        float v2213 = v2210 * v2212;
                        bool v2214 = v2210 == 0.0f;
                        float v2216 = mad(v2210, v2212, (v2214 ? 0.0f : v2213));
                        float v2218 = mad(saturate(v2216), asfloat(0xbf4ccccdu), asfloat(0x3f4ccccdu));
                        v2220 = v2218;
                    }
                    else
                    {
                        v2220 = 0.0f;
                    }
                    bool v2221 = 0.0f < v2194;
                    bool v2222 = v1409 < v1416;
                    if (v2222 && v2221)
                    {
                        v2228 = 0u;
                        v2229 = v293;
                        v2230 = v294;
                        v2231 = v295;
                        v2232 = v299;
                        v2233 = v304;
                        v2234 = 0.0f;
                        v2235 = 0.0f;
                        v2236 = 0.0f;
                        v2237 = 0.0f;
                        v2238 = 0.0f;
                        v2239 = 0.0f;
                        v2240 = 0.0f;
                        v2241 = 0.0f;
                        v2242 = v1423;
                        v2243 = v1424;
                        v2244 = v1425;
                        v2245 = v1409;
                        v2246 = 0.0f;
                        v2247 = 0.0f;
                        v2248 = 0.0f;
                        v2249 = 0u;
                        // Set up the step distribution once per nonempty interval.
                        float v2251 = 1.0f / v2194;
                        bool v2253 = 0.0f < v2220;
                        float v2261 = 1.0f - (sqrt(abs(v2220)));
                        float v2262 = 1.0f / v2261;
                        float v2263 = v2253 ? v2262 : v2261;
                        [loop] while (true)
                        {
                            // March the first froxel interval.
                            float v2250 = float(int(v2228));
                            float v2252 = v1416 - v2245;
                            float v2254 = 1.0f + v2250;
                            float v2257 = v2254 * v2251;
                            bool v2258 = v2254 == 0.0f;
                            float v2260 = saturate((v2258 ? 0.0f : v2257));
                            bool v2265 = 1.0f > v2260;
                            float v2267 = 1.0f / (mad(v2263, (1.0f - v2260), v2260));
                            float v2268 = v2250 * v2251;
                            bool v2269 = v2250 == 0.0f;
                            float v2271 = saturate((v2269 ? 0.0f : v2268));
                            float v2272 = v2260 * v2267;
                            bool v2273 = v2260 == 0.0f;
                            float v2274 = v2273 ? 0.0f : v2272;
                            float v2276 = saturate((v2265 ? v2274 : 1.0f));
                            bool v2279 = 1.0f > v2271;
                            float v2284 = 1.0f / (mad(v2263, (1.0f - v2271), v2271));
                            float v2285 = v2271 * v2284;
                            bool v2286 = v2271 == 0.0f;
                            float v2287 = v2286 ? 0.0f : v2285;
                            float v2289 = (cb128[145u]).z;
                            float2 v2291 = viewParams.zw;
                            float v2292 = v2291.x;
                            float v2293 = v2291.y;
                            float4 v2294 = cb129[14u];
                            float v2296 = v2294.y;
                            float v2297 = v2294.z;
                            float4 v2298 = cb130[12u];
                            float4 v2302 = cb129[11u];
                            float v2303 = v2302.y;
                            float v2304 = v2302.z;
                            float v2305 = v2302.w;
                            float4 v2306 = cb129[12u];
                            float v2307 = v2306.x;
                            float v2310 = v2276 - (saturate((v2279 ? v2287 : 1.0f)));
                            float v2313 = saturate((v2294.x * v2245));
                            float v2314 = min((v2310 * v1411), v2252);
                            float v2315 = mad(v2314, v212, v2245);
                            float v2317 = mad(v2315, v171, (-v2298.y));
                            float v2319 = mad(v2315, v184, (-v2298.x));
                            float v2321 = mad(v2315, v185, (-v2298.z));
                            float v2322 = v2315 * v184;
                            float v2323 = v2317 - v2293;
                            float v2324 = v2319 - v2292;
                            float v2325 = v2289 + v2321;
                            float v2329 = mad(v2325, v2325, (mad(v2324, v2324, (v2323 * v2323))));
                            float v2330 = v2305 * (v2304 - v2313);
                            float v2331 = v2315 * v185;
                            float v2332 = v2315 * v171;
                            float v2333 = sqrt(v2329);
                            float v2334 = v2314 + v2245;
                            float v2338 = v2333 - v2289;
                            bool v2339 = v2304 > v2313;
                            float v2341 = v2304 * v2313;
                            float v2343 = v2341 * (1.0f / (v2330 + v2313));
                            bool v2344 = v2341 == 0.0f;
                            float v2345 = v2344 ? 0.0f : v2343;
                            float v2350 = 1.0f / ((asfloat(0x3f800008u) - v2313) - v2330);
                            float v2352 = mad(((-1.0f + v2313) * (1.0f - v2304)), v2350, 1.0f);
                            float v2355 = saturate((asfloat(0x3983126fu) * v2338));
                            float v2359 = saturate(mad(v2333, v2296, v2297));
                            float v2360 = saturate((v2339 ? v2345 : v2352));
                            float v2361 = exp2((log2(v2355) * 0.5f));
                            float4 v2362 = t2_6.SampleLevel(smp1, float2(v2361, 0.375f), 0.0f);
                            float4 v2366 = t2_6.SampleLevel(smp1, float2(v2361, 0.625f), 0.0f);
                            float4 v2372 = cb128[72u];
                            float v2374 = v2372.y;
                            float v2381 = (mad((v2306.y - v2307), v2359, v2307)) * (mad((v2303 + -1.0f), v2360, 1.0f));
                            float v2382 = v2362.z * v2381;
                            float v2383 = v2362.y * v2381;
                            float v2384 = v2362.x * v2381;
                            float v2385 = v2366.z * v2381;
                            float v2387 = max(max(v2384, v2383), v2382);
                            float v2388 = v2366.y * v2381;
                            float v2389 = v2366.x * v2381;
                            float v2390 = v2372.x * v2387;
                            if (phaseScale > v2321)
                            {
                                float4 v2396 = cb128[164u];
                                float v2401 = ((cb128[123u]).w) * (saturate(mad(v2315, v2396.x, v2396.y)));
                                if (0.0f < v2401)
                                {
                                    float4 v2405 = cb128[127u];
                                    float v2410 = (cb128[165u]).z;
                                    float v2412 = mad(v2410, v2317, v2405.y);
                                    float v2413 = mad(v2410, v2321, v2405.z);
                                    float4 v2414 = t2_8.SampleLevel(smp2, float3(mad(v2410, v2319, v2405.x), v2412, v2413), 0.0f);
                                    v2422 = ((-0.5f + v2414.x) * v2401);
                                    v2423 = ((-0.5f + v2414.y) * v2401);
                                }
                                else
                                {
                                    v2422 = 0.0f;
                                    v2423 = 0.0f;
                                }
                                float v2424 = v2423 + v2317;
                                float v2425 = v2422 + v2319;
                                float v2427 = (-v2321) - v2422;
                                float4 v2428 = cb128[33u];
                                float4 v2431 = cb128[34u];
                                float v2439 = mad((-v2428.y), v2424, (1.0f - v2431.y));
                                float4 v2440 = t2_9.SampleLevel(smp3, float2(mad(v2428.x, v2425, v2431.x), v2439), 0.0f);
                                float v2445 = v2427 + v2440.x;
                                float v2446 = v2445 * invRange;
                                bool v2447 = v2445 == 0.0f;
                                float v2450 = (saturate((v2447 ? 0.0f : v2446))) * v2440.z;
                                if (0.0f < v2450)
                                {
                                    float4 v2454 = cb128[45u];
                                    float4 v2457 = cb128[51u];
                                    float4 v2461 = cb128[57u];
                                    float v2465 = v2457.x * v2450;
                                    float v2466 = v2457.y * v2450;
                                    float v2467 = v2457.z * v2450;
                                    float v2468 = mad(v2461.x, v2450, v2389);
                                    float v2469 = mad(v2461.y, v2450, v2388);
                                    float v2472 = max(max(v2465, v2466), v2467);
                                    float v2473 = v2454.x * v2472;
                                    float v2474 = v2454.y * v2472;
                                    v2476 = mad(v2461.z, v2450, v2385);
                                    v2477 = v2469;
                                    v2478 = v2468;
                                    v2479 = v2465;
                                    v2480 = v2466;
                                    v2481 = v2467;
                                    v2482 = v2473;
                                    v2483 = v2474;
                                    v2484 = v2472;
                                }
                                else
                                {
                                    v2476 = v2385;
                                    v2477 = v2388;
                                    v2478 = v2389;
                                    v2479 = 0.0f;
                                    v2480 = 0.0f;
                                    v2481 = 0.0f;
                                    v2482 = 0.0f;
                                    v2483 = 0.0f;
                                    v2484 = 0.0f;
                                }
                            }
                            else
                            {
                                v2476 = v2385;
                                v2477 = v2388;
                                v2478 = v2389;
                                v2479 = 0.0f;
                                v2480 = 0.0f;
                                v2481 = 0.0f;
                                v2482 = 0.0f;
                                v2483 = 0.0f;
                                v2484 = 0.0f;
                            }
                            float v2485 = v2315 - v61;
                            float v2486 = v2484 + v2387;
                            float v2487 = mad(v2374, v2484, v2390);
                            float v2488 = v2485 * v213;
                            bool v2489 = v2485 == 0.0f;
                            float v2491 = saturate((v2489 ? 0.0f : v2488));
                            float4 v2497 = cb128[32u];
                            float v2498 = v2497.x;
                            float v2499 = v2497.y;
                            float v2500 = v2497.z;
                            float v2502 = v2497.w * v2484;
                            if (asfloat(0x3f800001u) > v2491)
                            {
                                uint v2507 = uint((32.0f * v2491));
                                uint v2510 = (v2507 << 2u) + (v2507 << 1u);
                                uint4 v2512 = t2_7.Load(int4(v97, v98, (5u + v2510), 0u));
                                uint v2514 = WaveActiveBitOr(v2512.x);
                                if (v2514 == 0u)
                                {
                                    v2993 = v2476;
                                    v2994 = v2477;
                                    v2995 = v2478;
                                    v2996 = v2382;
                                    v2997 = v2383;
                                    v2998 = v2384;
                                    v2999 = v2487;
                                    v3000 = v2479;
                                    v3001 = v2480;
                                    v3002 = v2481;
                                    v3003 = 0.0f;
                                    v3004 = 0.0f;
                                    v3005 = 0.0f;
                                    v3006 = v2482;
                                    v3007 = v2483;
                                    v3008 = v2502;
                                    v3009 = v2486;
                                    v3010 = 0.0f;
                                }
                                else
                                {
                                    uint v2518 = firstbitlow(v2514);
                                    uint v2519 = 31u - fbh_msb(v2514);
                                    if (v2518 > v2519)
                                    {
                                        v2993 = v2476;
                                        v2994 = v2477;
                                        v2995 = v2478;
                                        v2996 = v2382;
                                        v2997 = v2383;
                                        v2998 = v2384;
                                        v2999 = v2487;
                                        v3000 = v2479;
                                        v3001 = v2480;
                                        v3002 = v2481;
                                        v3003 = 0.0f;
                                        v3004 = 0.0f;
                                        v3005 = 0.0f;
                                        v3006 = v2482;
                                        v3007 = v2483;
                                        v3008 = v2502;
                                        v3009 = v2486;
                                        v3010 = 0.0f;
                                    }
                                    else
                                    {
                                        v2523 = 0u;
                                        v2524 = v2476;
                                        v2525 = v2477;
                                        v2526 = v2478;
                                        v2527 = v2382;
                                        v2528 = v2383;
                                        v2529 = v2384;
                                        v2530 = v2487;
                                        v2531 = v2479;
                                        v2532 = v2480;
                                        v2533 = v2481;
                                        v2534 = 0.0f;
                                        v2535 = 0.0f;
                                        v2536 = 0.0f;
                                        v2537 = v2482;
                                        v2538 = v2483;
                                        v2539 = v2502;
                                        v2540 = v2486;
                                        v2541 = 0.0f;
                                        v2542 = v2518;
                                        [loop] while (true)
                                        {
                                            uint4 v2544 = t2_7.Load(int4(v97, v98, (v2542 + v2510), 0u));
                                            uint v2546 = WaveActiveBitOr(v2544.x);
                                            if (v2546 == 0u)
                                            {
                                                v2965 = v2524;
                                                v2966 = v2525;
                                                v2967 = v2526;
                                                v2968 = v2527;
                                                v2969 = v2528;
                                                v2970 = v2529;
                                                v2971 = v2530;
                                                v2972 = v2531;
                                                v2973 = v2532;
                                                v2974 = v2533;
                                                v2975 = v2534;
                                                v2976 = v2535;
                                                v2977 = v2536;
                                                v2978 = v2537;
                                                v2979 = v2538;
                                                v2980 = v2539;
                                                v2981 = v2540;
                                                v2982 = v2541;
                                            }
                                            else
                                            {
                                                v2550 = 0u;
                                                v2551 = v2524;
                                                v2552 = v2525;
                                                v2553 = v2526;
                                                v2554 = v2527;
                                                v2555 = v2528;
                                                v2556 = v2529;
                                                v2557 = v2530;
                                                v2558 = v2531;
                                                v2559 = v2532;
                                                v2560 = v2533;
                                                v2561 = v2534;
                                                v2562 = v2535;
                                                v2563 = v2536;
                                                v2564 = v2537;
                                                v2565 = v2538;
                                                v2566 = v2539;
                                                v2567 = v2540;
                                                v2568 = v2541;
                                                v2569 = v2546;
                                                [loop] while (true)
                                                {
                                                    // Intersect the active wave mask with each local light.
                                                    uint v2571 = firstbitlow(v2569);
                                                    uint v2572 = v2571 + (v2542 << 5u);
                                                    uint v2574 = v2572 * 9u;
                                                    // Nine rows per local light. Keep these reads inside the set-bit walk.
                                                    uint lightBase = v52 + (v2574 << 4u);
                                                    uint4 positionAndFlags = lightRow(v55, lightBase + 32u);
                                                    float3 delta = float3(v2322, v2332, v2331) - asfloat(positionAndFlags.xyz);
                                                    uint v2607 = positionAndFlags.w;
                                                    float4 row0 = asfloat(lightRow(v55, lightBase + 112u));
                                                    float3 local = row0.xyz * delta.x;
                                                    float4 row1 = asfloat(lightRow(v55, lightBase + 128u));
                                                    local = mad(row1.xyz, delta.y, local);
                                                    float4 row2 = asfloat(lightRow(v55, lightBase + 144u));
                                                    local = mad(row2.xyz, delta.z, local);
                                                    float4 lens = asfloat(lightRow(v55, lightBase + 160u));
                                                    uint3 packedLight = lightRow(v55, lightBase + 48u).yzw;
                                                    bool nonzero = (lens.z < 0.0f) || (lens.z > 0.0f);
                                                    float v2714 = nonzero ? lens.z : asfloat(0x38d1b717u);
                                                    float v2715 = v2714 + v2714;
                                                    uint v2719 = 1u << (v2571 & 31u);
                                                    bool v2720 = ((packedLight.z >> 2u) & 1u) == 1u;
                                                    float v2724 = mad((-lens.z), local.y, mad(lens.y, local.z, 1.0f));
                                                    float v2726 = mad((4.0f * local.y), v2714, (v2724 * v2724));
                                                    float v2729 = sqrt(v2726) - v2724;
                                                    float v2730 = v2729 * (1.0f / v2715);
                                                    bool v2731 = v2729 == 0.0f;
                                                    float v2732 = v2731 ? 0.0f : v2730;
                                                    uint v2733 = asuint(v2732);
                                                    float v2736 = local.z * (1.0f / mad(v2732, lens.z, 1.0f));
                                                    bool v2737 = local.z == 0.0f;
                                                    float v2738 = v2737 ? 0.0f : v2736;
                                                    uint v2739 = asuint(v2738);
                                                    float v2741 = mad(lens.x, v2738, mad(v2732, lens.w, 1.0f));
                                                    float v2743 = local.x * (1.0f / v2741);
                                                    bool v2744 = local.x == 0.0f;
                                                    float v2745 = v2744 ? 0.0f : v2743;
                                                    uint v2746 = asuint(v2745);
                                                    if (v2720)
                                                    {
                                                        v2758 = (2147483647u & v2739);
                                                        v2759 = (2147483647u & v2733);
                                                        v2760 = (2147483647u & v2746);
                                                    }
                                                    else
                                                    {
                                                        float v2750 = mad(v2745, v2745, (mad(v2738, v2738, (v2732 * v2732))));
                                                        uint v2752 = asuint(sqrt(v2750));
                                                        v2758 = v2752;
                                                        v2759 = v2752;
                                                        v2760 = v2752;
                                                    }
                                                    uint v2762 = packedLight.x >> 16u;
                                                    float v2767 = saturate((mad(row0.w, (-asfloat(v2760)), row0.w)));
                                                    float v2771 = saturate((mad(row1.w, (-asfloat(v2759)), row1.w)));
                                                    float v2775 = saturate((mad(row2.w, (-asfloat(v2758)), row2.w)));
                                                    uint v2778 = min(((v52 + ((v2574 + 6u) << 4u)) | 12u), 0x7fffffc0u);
                                                    uint v2779 = v55.Load(v2778);
                                                    float v2788 = log2(v2771) * f16tof32(v2607);
                                                    float v2789 = exp2((log2(v2767) * (f16tof32((v2607 >> 16u)))));
                                                    float v2792 = float((v2779 & 255u));
                                                    float v2795 = log2(v2775) * (f16tof32((packedLight.z >> 16u)));
                                                    float v2800 = saturate(exp2(v2795));
                                                    float v2801 = (asfloat(0x3b808081u) * saturate(v2789)) * (saturate(exp2(v2788)));
                                                    float v2802 = f16tof32(packedLight.x);
                                                    float v2803 = f16tof32(v2762);
                                                    uint v2804 = v2719 ^ v2569;
                                                    bool v2806 = 10000.0f <= v2803;
                                                    bool v2807 = 0.0f == v2802;
                                                    float v2808 = (v2801 * v2800) * v2792;
                                                    uint4 cookie = lightRow(v55, lightBase + 64u);
                                                    if (v2807 || v2806)
                                                    {
                                                        v2855 = v2808;
                                                    }
                                                    else
                                                    {
                                                        uint v2816 = cookie.x;
                                                        uint v2820 = cookie.y;
                                                        uint v2824 = cookie.w;
                                                        float v2828 = mad((f16tof32((v2816 >> 16u))), v2745, f16tof32(v2816));
                                                        float v2833 = mad((f16tof32((v2824 >> 16u))), v2732, (f16tof32((v2820 >> 16u))));
                                                        float v2836 = mad(f16tof32(v2824), v2738, f16tof32(v2820));
                                                        float4 v2837 = t2_4.SampleLevel(smp4, float3(v2828, v2833, v2836), 0.0f);
                                                        float v2839 = -1.0f + v2808;
                                                        float v2841 = saturate(mad(v2837.x, v2803, v2802));
                                                        float v2842 = 1.0f / v2841;
                                                        uint v2843 = asuint(v2842);
                                                        uint v2844 = 2147483647u & v2843;
                                                        bool v2845 = isinf(v2842);
                                                        float v2847 = v2839 + v2841;
                                                        float v2849 = (asfloat((v2845 ? v2844 : v2843))) * v2847;
                                                        bool v2850 = v2847 == 0.0f;
                                                        v2855 = (saturate((v2850 ? 0.0f : v2849)));
                                                    }
                                                    uint v2857 = (v2574 + 5u) << 4u;
                                                    // Delay the two color reads until after the cookie sample.
                                                    uint v2573 = v2572 << 1u;
                                                    float4 v2582 = t2_5.Load(min(v2573, 134217727u));
                                                    float4 v2587 = t2_5.Load(min((v2573 | 1u), 134217727u));
                                                    float v2858 = v2855 * v2582.x;
                                                    float v2859 = v2855 * v2582.y;
                                                    float v2860 = v2855 * v2582.z;
                                                    float v2861 = v2855 * v2587.y;
                                                    float v2862 = v2855 * v2587.x;
                                                    float v2863 = v2855 * v2587.z;
                                                    float v2865 = max(max(v2858, v2859), v2860);
                                                    uint v2868 = min(((v52 + v2857) | 12u), 0x7fffffc0u);
                                                    uint v2869 = v55.Load(v2868);
                                                    uint v2870 = v2869;
                                                    bool v2881 = (packedLight.z & 3u) == 0u;
                                                    float v2882 = asfloat(0x3d042108u) * (float(((packedLight.z >> 3u) & 0x1fu)));
                                                    float v2883 = asfloat(0x3d042108u) * (float(((packedLight.z >> 8u) & 0x1fu)));
                                                    float v2886 = v2865 * (f16tof32((packedLight.y >> 16u)));
                                                    float v2889 = v2865 * (f16tof32((v2870 >> 16u)));
                                                    float v2891 = v2865 * f16tof32(v2870);
                                                    float v2893 = v2865 * f16tof32(cookie.z);
                                                    if (v2881)
                                                    {
                                                        v2926 = v2554;
                                                        v2927 = v2555;
                                                        v2928 = v2556;
                                                        v2929 = v2561;
                                                        v2930 = v2562;
                                                        v2931 = v2563;
                                                        v2932 = v2862;
                                                        v2933 = v2865;
                                                        v2934 = v2863;
                                                        v2935 = v2861;
                                                        v2936 = v2859;
                                                        v2937 = v2860;
                                                        v2938 = v2858;
                                                        v2939 = v2886;
                                                        v2940 = v2889;
                                                        v2941 = v2893;
                                                        v2942 = v2891;
                                                    }
                                                    else
                                                    {
                                                        float v2895 = 1.0f - v2808;
                                                        float v2896 = v2858 - v2558;
                                                        float v2897 = v2859 - v2559;
                                                        float v2898 = v2860 - v2560;
                                                        float v2899 = v2862 - v2553;
                                                        float v2900 = v2861 - v2552;
                                                        float v2901 = v2863 - v2551;
                                                        float v2902 = v2886 - v2557;
                                                        float v2903 = v2889 - v2564;
                                                        float v2904 = v2891 - v2565;
                                                        float v2905 = v2893 - v2566;
                                                        float v2906 = v2865 - v2567;
                                                        float v2907 = v2896 * v2808;
                                                        float v2908 = v2897 * v2808;
                                                        float v2909 = v2898 * v2808;
                                                        float v2910 = v2895 * v2563;
                                                        float v2911 = v2895 * v2562;
                                                        float v2912 = v2895 * v2561;
                                                        float v2913 = v2895 * v2556;
                                                        float v2914 = v2895 * v2555;
                                                        float v2915 = v2895 * v2554;
                                                        float v2916 = v2899 * v2808;
                                                        float v2917 = v2900 * v2808;
                                                        float v2918 = v2901 * v2808;
                                                        float v2919 = v2902 * v2808;
                                                        float v2920 = v2903 * v2808;
                                                        float v2921 = v2904 * v2808;
                                                        float v2922 = v2905 * v2808;
                                                        float v2923 = v2906 * v2808;
                                                        v2926 = v2915;
                                                        v2927 = v2914;
                                                        v2928 = v2913;
                                                        v2929 = v2912;
                                                        v2930 = v2911;
                                                        v2931 = v2910;
                                                        v2932 = v2916;
                                                        v2933 = v2923;
                                                        v2934 = v2918;
                                                        v2935 = v2917;
                                                        v2936 = v2908;
                                                        v2937 = v2909;
                                                        v2938 = v2907;
                                                        v2939 = v2919;
                                                        v2940 = v2920;
                                                        v2941 = v2922;
                                                        v2942 = v2921;
                                                    }
                                                    v2943 = v2560 + v2937;
                                                    v2944 = v2559 + v2936;
                                                    float v2945 = v2568 - v2882;
                                                    float v2946 = v2882 - v2568;
                                                    v2947 = v2558 + v2938;
                                                    v2948 = v2565 + v2942;
                                                    v2949 = v2564 + v2940;
                                                    v2950 = v2566 + v2941;
                                                    float v2951 = mad(v2883, v2945, v2946);
                                                    v2952 = v2557 + v2939;
                                                    v2953 = v2551 + v2934;
                                                    v2954 = v2552 + v2935;
                                                    v2955 = v2553 + v2932;
                                                    v2956 = v2933 + v2567;
                                                    v2957 = mad(v2951, v2808, v2568);
                                                    if (v2569 == v2719)
                                                    {
                                                        break;
                                                    }
                                                    else
                                                    {
                                                        uint v2960 = v2550 + 1u;
                                                        if (v2960 < 4096u)
                                                        {
                                                            v2550 = v2960;
                                                            v2551 = v2953;
                                                            v2552 = v2954;
                                                            v2553 = v2955;
                                                            v2554 = v2926;
                                                            v2555 = v2927;
                                                            v2556 = v2928;
                                                            v2557 = v2952;
                                                            v2558 = v2947;
                                                            v2559 = v2944;
                                                            v2560 = v2943;
                                                            v2561 = v2929;
                                                            v2562 = v2930;
                                                            v2563 = v2931;
                                                            v2564 = v2949;
                                                            v2565 = v2948;
                                                            v2566 = v2950;
                                                            v2567 = v2956;
                                                            v2568 = v2957;
                                                            v2569 = v2804;
                                                            continue;
                                                        }
                                                        else
                                                        {
                                                            return;
                                                        }
                                                    }
                                                }
                                                v2965 = v2953;
                                                v2966 = v2954;
                                                v2967 = v2955;
                                                v2968 = v2926;
                                                v2969 = v2927;
                                                v2970 = v2928;
                                                v2971 = v2952;
                                                v2972 = v2947;
                                                v2973 = v2944;
                                                v2974 = v2943;
                                                v2975 = v2929;
                                                v2976 = v2930;
                                                v2977 = v2931;
                                                v2978 = v2949;
                                                v2979 = v2948;
                                                v2980 = v2950;
                                                v2981 = v2956;
                                                v2982 = v2957;
                                            }
                                            uint v2983 = v2542 + 1u;
                                            if (v2983 > v2519)
                                            {
                                                break;
                                            }
                                            else
                                            {
                                                uint v2986 = v2523 + 1u;
                                                if (v2986 < 4096u)
                                                {
                                                    v2523 = v2986;
                                                    v2524 = v2965;
                                                    v2525 = v2966;
                                                    v2526 = v2967;
                                                    v2527 = v2968;
                                                    v2528 = v2969;
                                                    v2529 = v2970;
                                                    v2530 = v2971;
                                                    v2531 = v2972;
                                                    v2532 = v2973;
                                                    v2533 = v2974;
                                                    v2534 = v2975;
                                                    v2535 = v2976;
                                                    v2536 = v2977;
                                                    v2537 = v2978;
                                                    v2538 = v2979;
                                                    v2539 = v2980;
                                                    v2540 = v2981;
                                                    v2541 = v2982;
                                                    v2542 = v2983;
                                                    continue;
                                                }
                                                else
                                                {
                                                    return;
                                                }
                                            }
                                        }
                                        v2993 = v2965;
                                        v2994 = v2966;
                                        v2995 = v2967;
                                        v2996 = v2968;
                                        v2997 = v2969;
                                        v2998 = v2970;
                                        v2999 = v2971;
                                        v3000 = v2972;
                                        v3001 = v2973;
                                        v3002 = v2974;
                                        v3003 = v2975;
                                        v3004 = v2976;
                                        v3005 = v2977;
                                        v3006 = v2978;
                                        v3007 = v2979;
                                        v3008 = v2980;
                                        v3009 = v2981;
                                        v3010 = v2982;
                                    }
                                }
                            }
                            else
                            {
                                v2993 = v2476;
                                v2994 = v2477;
                                v2995 = v2478;
                                v2996 = v2382;
                                v2997 = v2383;
                                v2998 = v2384;
                                v2999 = v2487;
                                v3000 = v2479;
                                v3001 = v2480;
                                v3002 = v2481;
                                v3003 = 0.0f;
                                v3004 = 0.0f;
                                v3005 = 0.0f;
                                v3006 = v2482;
                                v3007 = v2483;
                                v3008 = v2502;
                                v3009 = v2486;
                                v3010 = 0.0f;
                            }
                            bool v3011 = 0.0f < v3009;
                            float v3012 = 1.0f / v3009;
                            float v3013 = v3012 * v2999;
                            bool v3014 = v2999 == 0.0f;
                            float v3015 = v3014 ? 0.0f : v3013;
                            float v3016 = v3011 ? v3015 : v2999;
                            float v3017 = v3012 * v3008;
                            bool v3018 = v3008 == 0.0f;
                            float v3019 = v3018 ? 0.0f : v3017;
                            float v3020 = v3011 ? v3019 : v3008;
                            float v3021 = v3012 * v3006;
                            bool v3022 = v3006 == 0.0f;
                            float v3023 = v3022 ? 0.0f : v3021;
                            float v3024 = v3011 ? v3023 : v3006;
                            float v3025 = v3012 * v3007;
                            bool v3026 = v3007 == 0.0f;
                            float v3027 = v3026 ? 0.0f : v3025;
                            float v3028 = v3011 ? v3027 : v3007;
                            // Fetch the falloff curve after the per-light walk.
                            uint4 v2492 = asuint(cb128[31u]);
                            uint v2495 = v2492.z;
                            uint v2496 = v2492.w;
                            float v3031 = mad(v2245, asfloat(v2492.x), asfloat(v2492.y));
                            float v3032 = saturate(v3031);
                            if (1.0f > v3032)
                            {
                                bool v3036 = 0.0f < v3024;
                                bool v3037 = 0.0f > v3024;
                                bool v3038 = v3036 || v3037;
                                bool v3039 = 0.0f < v3028;
                                bool v3040 = 0.0f > v3028;
                                bool v3041 = v3039 || v3040;
                                if (v3041 && v3038)
                                {
                                    float4 v3045 = cb128[30u];
                                    float v3046 = v3045.z;
                                    float v3048 = v3046 * v2319;
                                    uint v3049 = v2495 * 3u;
                                    float v3050 = v2498 * v3020;
                                    float v3052 = v2499 * v3020;
                                    float v3059 = v3046 * v2317;
                                    float v3060 = v3045.w * v2321;
                                    float v3061 = v2500 * v3020;
                                    uint v3063 = ((v3049 << 2u) + 16u) >> 2u;
                                    bool v3064 = v3063 > 71u;
                                    uint v3067 = codeWords[(v3064 ? 71u : v3063)];
                                    float v3069 = asfloat(v2496);
                                    float v3070 = v3069 + -1.0f;
                                    uint v3080 = (((v3049 + 1u) << 2u) + 16u) >> 2u;
                                    bool v3081 = v3080 > 71u;
                                    uint v3084 = codeWords[(v3081 ? 71u : v3080)];
                                    float v3089 = mad(v3048, 4.0f, (-(v3070 * v3050)));
                                    float v3096 = v3070 * v3061;
                                    float v3098 = mad(v3059, 4.0f, (-(v3070 * v3052)));
                                    uint v3100 = (((v3049 + 2u) << 2u) + 16u) >> 2u;
                                    bool v3101 = v3100 > 71u;
                                    uint v3104 = codeWords[(v3101 ? 71u : v3100)];
                                    float v3108 = v3069 * v3052;
                                    float v3115 = v3069 * v3061;
                                    float v3117 = mad(v3048, 4.0f, (-(v3069 * v3050)));
                                    uint v3119 = (((v3049 + 3u) << 2u) + 16u) >> 2u;
                                    bool v3120 = v3119 > 71u;
                                    uint v3123 = codeWords[(v3120 ? 71u : v3119)];
                                    uint v3124 = v3049 + 4u;
                                    float v3126 = mad(v3059, 4.0f, (-v3108));
                                    float v3129 = mad(v3060, 4.0f, (-v3096));
                                    float v3137 = mad(v3060, 4.0f, (-v3115));
                                    uint v3138 = v3049 + 5u;
                                    uint v3140 = ((v3124 << 2u) + 16u) >> 2u;
                                    bool v3141 = v3140 > 71u;
                                    uint v3144 = codeWords[(v3141 ? 71u : v3140)];
                                    float v3147 = mad(asfloat(v3067), v3020, v3117);
                                    float v3155 = mad(asfloat(v3084), v3020, v3126);
                                    float v3157 = mad(asfloat(v3104), v3020, v3137);
                                    uint v3159 = ((v3138 << 2u) + 16u) >> 2u;
                                    bool v3160 = v3159 > 71u;
                                    float v3165 = mad(asfloat(v3123), v3020, v3089);
                                    float v3169 = mad(asfloat((codeWords[(v3160 ? 71u : v3159)])), v3020, v3129);
                                    float4 v3170 = t2_4.SampleLevel(smp4, float3(v3165, (mad(asfloat(v3144), v3020, v3098)), v3169), 0.0f);
                                    float4 v3172 = t2_4.SampleLevel(smp4, float3(v3147, v3155, v3157), 0.0f);
                                    float v3173 = v3172.x;
                                    float v3176 = mad(v3069, (v3170.x - v3173), (v3173 - v3024));
                                    float v3178 = v3176 * (1.0f / v3028);
                                    bool v3179 = v3176 == 0.0f;
                                    float v3181 = saturate((v3179 ? 0.0f : v3178));
                                    float v3182 = v3181 * v3181;
                                    float v3184 = (-2.0f * v3181) + 3.0f;
                                    float v3188 = mad((mad((-v3182), v3184, 1.0f)), v3032, (v3182 * v3184));
                                    float v3189 = v3188 * v3000;
                                    float v3190 = v3188 * v3001;
                                    float v3191 = v3188 * v3002;
                                    v3196 = (v3188 * v2993);
                                    v3197 = (v3188 * v2994);
                                    v3198 = (v3188 * v2995);
                                    v3199 = v3189;
                                    v3200 = v3190;
                                    v3201 = v3191;
                                }
                                else
                                {
                                    v3196 = v2993;
                                    v3197 = v2994;
                                    v3198 = v2995;
                                    v3199 = v3000;
                                    v3200 = v3001;
                                    v3201 = v3002;
                                }
                            }
                            else
                            {
                                v3196 = v2993;
                                v3197 = v2994;
                                v3198 = v2995;
                                v3199 = v3000;
                                v3200 = v3001;
                                v3201 = v3002;
                            }
                            float v3203 = f16tof32((v339 >> 16u));
                            float v3204 = v3203 * v3203;
                            float v3205 = v330 - v2332;
                            float v3206 = v329 - v2322;
                            float v3207 = v331 - v2331;
                            float v3208 = f16tof32(v339);
                            bool v3211 = (v324 & 131072u) != 0u;
                            float v3212 = f16tof32(v340);
                            float v3213 = mad(v3212, v3212, mad(v3208, v3208, v3204));
                            float v3215 = rsqrt((max(v3213, asfloat(0x00800000u))));
                            float v3217 = v3215 * v3208;
                            float v3219 = v3215 * v3212;
                            float v3220 = v3215 * v3203;
                            float v3221 = mad(v3207, v3207, (mad(v3206, v3206, (v3205 * v3205))));
                            float v3223 = rsqrt((max(v3221, asfloat(0x00800000u))));
                            float v3228 = mad(v3220, v395, (-(v3217 * v396)));
                            float v3230 = mad(v3217, v397, (-(v3219 * v395)));
                            float v3232 = mad(v3219, v396, (-(v3220 * v397)));
                            float v3233 = v3223 * v3207;
                            float v3234 = v3223 * v3205;
                            float v3235 = v3223 * v3206;
                            if (v3211)
                            {
                                v3300 = 0.0f;
                            }
                            else
                            {
                                bool v3239 = ((v324 >> 20u) & 0x1u) == 1u;
                                float v3240 = v3239 ? v3010 : 1.0f;
                                bool v3242 = ((v324 >> 21u) & 0x1u) == 1u;
                                float v3243 = v3240 * (1.0f - v3010);
                                float v3244 = v3242 ? v3243 : v3240;
                                if ((v324 & 16777216u) == 0u)
                                {
                                    v3293 = v3244;
                                }
                                else
                                {
                                    uint v3250 = min(((v310 + 60u) + v317), 0x7fffffc0u);
                                    uint v3251 = t2_0.Load(v3250);
                                    uint v3252 = v3251;
                                    if (v3252 < 16777216u)
                                    {
                                        v3285 = 1.0f;
                                    }
                                    else
                                    {
                                        v3256 = 0u;
                                        v3257 = 1.0f;
                                        [loop] while (true)
                                        {
                                            uint v3259 = v3256 + 1u;
                                            uint v3263 = min((v310 + (((v3256 << 5u) | 16u) + 144u)), v318);
                                            float4 v3265 = asfloat(t2_0.Load4((v3263 + v317)));
                                            bool v3271 = v3259 >= (v3252 >> 24u);
                                            float v3275 = mad((-v3206), v3265.x, ((-v3205) * v3265.y));
                                            float v3278 = (mad((-v3207), v3265.z, v3275)) + v3265.w;
                                            float v3279 = saturate(v3278);
                                            v3281 = (v3279 * v3279) * v3257;
                                            if (v3271)
                                            {
                                                break;
                                            }
                                            else
                                            {
                                                v3256 = v3259;
                                                v3257 = v3281;
                                                continue;
                                            }
                                        }
                                        v3285 = v3281;
                                    }
                                    float v3286 = 1.0f - v3285;
                                    bool v3288 = ((v324 >> 27u) & 0x1u) == 1u;
                                    v3293 = ((v3288 ? v3286 : v3285) * v3244);
                                }
                                float v3297 = (f16tof32((32736u & (v322 >> 17u)))) * v3293;
                                v3300 = v3297;
                            }
                            bool v3301 = 0.0f < v3300;
                            bool v3302 = 0.0f > v3300;
                            if (v3301 || v3302)
                            {
                                uint2 lightData = lightParams(v310 + 96u + v317);
                                uint v3306 = (v322 >> 9u) & 0x1ffu;
                                if (v3306 != 511u)
                                {
                                    uint v3311 = v3306 * 136u;
                                    uint v3313 = (v129 >> 26u) & 12u;
                                    uint shadowBase = v3311 + v3313;
                                    // Both shadow projections use the same transform and depth range.
                                    uint2 shadowHeader = t2_1.Load2(shadowBase);
                                    float4 shadow0 = asfloat(t2_1.Load4(shadowBase + 16u));
                                    float4 shadow1 = asfloat(t2_1.Load4(shadowBase + 32u));
                                    float4 shadow2 = asfloat(t2_1.Load4(shadowBase + 48u));
                                    float3 shadowOffset = asfloat(t1_128.Load3(220u + viewOffset));
                                    float3 depthRange = asfloat(t2_1.Load3(shadowBase + 92u));
                                    uint v3316 = shadowHeader.x;
                                    if ((v3316 & 3u) != 3u)
                                    {
                                        uint v3396 = (v3316 >> 6u) & 0x1u;
                                        float v3425 = shadowOffset.y + (shadow2.z + v2332);
                                        float v3426 = shadowOffset.x + (shadow2.y + v2322);
                                        float v3427 = shadowOffset.z + (shadow2.w + v2331);
                                        float v3437 = mad(shadow0.z, v3427, (mad(shadow0.x, v3426, (shadow0.y * v3425))));
                                        float v3438 = mad(shadow1.y, v3427, (mad(shadow0.w, v3426, (shadow1.x * v3425))));
                                        float v3439 = mad(shadow2.x, v3427, (mad(shadow1.z, v3426, (shadow1.w * v3425))));
                                        uint v3442 = shadowHeader.y;
                                        float v3451 = mad(v3439, v3439, (mad(v3438, v3438, (v3437 * v3437))));
                                        float v3453 = rsqrt((max(v3451, asfloat(0x00800000u))));
                                        float v3456 = (-v3439) * v3453;
                                        float v3458 = (-v3438) * v3453;
                                        float v3460 = (-v3437) * v3453;
                                        float v3462 = mad(depthRange.x, sqrt(v3451), (-depthRange.z));
                                        float v3463 = abs(v3460);
                                        float v3464 = abs(v3458);
                                        float v3465 = abs(v3456);
                                        bool v3466 = v3465 >= v3463;
                                        bool v3467 = v3465 >= v3464;
                                        bool v3468 = v3466 && v3467;
                                        bool v3469 = v3464 >= v3463;
                                        bool v3470 = v3456 < 0.0f;
                                        bool v3471 = v3458 < 0.0f;
                                        bool v3472 = v3460 < 0.0f;
                                        uint v3473 = v3470 ? 5u : 4u;
                                        uint v3474 = v3471 ? 3u : 2u;
                                        uint v3475 = v3472 ? 1u : 0u;
                                        uint v3476 = v3469 ? v3474 : v3475;
                                        uint v3477 = v3468 ? v3473 : v3476;
                                        float v3478 = v3469 ? v3458 : v3460;
                                        float v3480 = (v3468 ? v3456 : v3478) * 2.0f;
                                        float v3481 = -v3460;
                                        float v3482 = -v3456;
                                        float v3483 = v3470 ? v3481 : v3460;
                                        float v3484 = v3472 ? v3456 : v3482;
                                        float v3485 = v3469 ? v3460 : v3484;
                                        float v3486 = v3468 ? v3483 : v3485;
                                        float v3487 = -v3458;
                                        float v3488 = v3471 ? v3482 : v3456;
                                        float v3489 = v3469 ? v3488 : v3487;
                                        float v3492 = 1.0f / abs(v3480);
                                        float v3494 = float((v3477 >> v3396));
                                        float v3495 = mad(v3492, (v3468 ? v3487 : v3489), 0.5f);
                                        uint v3498 = min((v3442 & 134217727u), 606782u);
                                        Texture2DArray<float4> v3500 = ResourceDescriptorHeap[v3498];
                                        float4 v3501 = v3500.SampleCmpLevelZero(smp5, float3(mad(v3492, v3486, 0.5f), v3495, v3494), v3462).xxxx;
                                        v3504 = v3501.x;
                                    }
                                    else
                                    {
                                        uint v3351 = shadowHeader.y;
                                        float v3354 = depthRange.x;
                                        float v3361 = shadowOffset.y + (shadow2.z + v2332);
                                        float v3362 = shadowOffset.x + (shadow2.y + v2322);
                                        float v3363 = shadowOffset.z + (shadow2.w + v2331);
                                        float v3372 = mad(shadow2.x, v3363, (mad(shadow1.z, v3362, (shadow1.w * v3361))));
                                        float v3373 = mad(v3363, v3363, (mad(v3362, v3362, (v3361 * v3361))));
                                        float v3374 = mad(shadow0.z, v3363, (mad(shadow0.x, v3362, (shadow0.y * v3361))));
                                        float v3375 = mad(shadow1.y, v3363, (mad(shadow0.w, v3362, (shadow1.x * v3361))));
                                        float v3376 = 1.0f / v3372;
                                        float v3377 = sqrt(v3373);
                                        float v3378 = v3374 * v3376;
                                        bool v3379 = v3374 == 0.0f;
                                        float v3381 = v3375 * v3376;
                                        bool v3382 = v3375 == 0.0f;
                                        float v3385 = mad(v3354, v3377, (-depthRange.z));
                                        float v3386 = mad((v3379 ? 0.0f : v3378), -0.5f, 0.5f);
                                        float v3387 = mad((v3382 ? 0.0f : v3381), 0.5f, 0.5f);
                                        uint v3389 = min((v3351 & 134217727u), 606782u);
                                        Texture2D<float4> v3391 = ResourceDescriptorHeap[v3389];
                                        float4 v3392 = v3391.SampleCmpLevelZero(smp5, float2(v3386, v3387), v3385).xxxx;
                                        v3504 = v3392.x;
                                    }
                                    float v3514 = mad((asfloat(0x3b808081u) * (-1.0f + v3504)), (float((lightData.x >> 24u))), 1.0f);
                                    v3517 = v3514;
                                }
                                else
                                {
                                    v3517 = 1.0f;
                                }
                                float v3529 = mad((asfloat(0x3b808081u) * (-1.0f + v3517)), (float((lightData.x >> 24u))), 1.0f);
                                float v3530 = v3529 * v3300;
                                if (abs(v3530) > 0.0f)
                                {
                                    uint v3536 = v310 + 80u;
                                    float v3539 = mad(v3207, v397, (mad(v3206, v395, (v3205 * v396))));
                                    float4 v3542 = asfloat(t2_0.Load4((min(((v310 + 48u) + v317), 0x7fffffc0u))));
                                    uint v3544 = asuint(v3542.x);
                                    uint v3546 = asuint(v3542.y);
                                    float v3547 = v3542.z;
                                    uint v3550 = v3544 & 16777215u;
                                    bool v3551 = v3550 != 0u;
                                    float v3552 = f16tof32(asuint(v3542.w));
                                    uint v3555 = min(((v310 + 76u) + v317), 0x7fffffc0u);
                                    uint v3556 = t2_0.Load(v3555);
                                    uint v3558 = v3556 & 16777215u;
                                    bool v3559 = v3558 != 0u;
                                    uint v3560 = v310 + 64u;
                                    uint v3563 = min(((v310 + 112u) + v317), 0x7fffffc0u);
                                    uint4 v3564 = t2_0.Load4(v3563);
                                    uint v3565 = v3564.x;
                                    uint v3566 = v3564.y;
                                    uint v3567 = v3564.z;
                                    float4 v3571 = asfloat(t2_0.Load4((min((v3536 + v317), 0x7fffffc0u))));
                                    uint v3573 = asuint(v3571.x);
                                    uint v3575 = asuint(v3571.y);
                                    float v3576 = v3571.z;
                                    uint v3578 = asuint(v3571.w);
                                    uint2 v3581 = t2_0.Load2((min((v3560 + v317), 0x7fffffc0u)));
                                    uint v3582 = v3581.x;
                                    uint v3583 = v3581.y;
                                    float v3585 = float(((v322 >> 18u) & 0xfu));
                                    float v3587 = f16tof32(v3567);
                                    float v3588 = f16tof32((v3567 >> 16u));
                                    uint v3589 = v3564.w >> 16u;
                                    uint v3590 = v3566 >> 16u;
                                    if (v393)
                                    {
                                        uint v4205 = v308 << 3u;
                                        float v4207 = float((v3582 >> 24u));
                                        float v4209 = saturate(mad(v3221, v3552, v3547));
                                        float v4211 = mad(v396, v3539, (-v3205));
                                        float v4212 = v396 * v3234;
                                        float v4213 = -v3539;
                                        float v4216 = v4213 - (f16tof32((v3578 >> 16u)));
                                        float v4217 = asfloat(0x3b808081u) * v4207;
                                        float v4219 = f16tof32(v3589) * v3221;
                                        float v4222 = mad(v395, (-v3235), (-v4212));
                                        float v4224 = mad(v395, v3539, (-v3206));
                                        float v4225 = v4211 * v4211;
                                        float v4226 = max(0.0f, v4216);
                                        float v4228 = mad(v397, v3539, (-v3207));
                                        float v4231 = saturate((mad((-v397), v3233, v4222)));
                                        float v4234 = saturate((mad((-v4219), v4219, 1.0f)));
                                        float v4235 = mad(v4224, v4224, v4225);
                                        float v4238 = saturate((v4226 * f16tof32(v3578)));
                                        float v4239 = v3576 * v3530;
                                        uint v4241 = (v129 >> 22u) & 12u;
                                        uint v4244 = (min(v4205, (0x7fffffc0u - v4241))) + v4241;
                                        float v4245 = asfloat(t2_3.Load(v4244));
                                        float v4246 = v4245;
                                        float v4247 = v4234 * v4234;
                                        float v4248 = mad(v4228, v4228, v4235);
                                        float v4249 = mad(v4238, -2.0f, 3.0f);
                                        float v4251 = mad(v4217, v396, v3205);
                                        float v4252 = mad(v4217, v395, v3206);
                                        float v4255 = f16tof32((v3583 >> 16u));
                                        float v4257 = (v4238 * v4238) * (f16tof32(v3583) - v4255);
                                        float v4258 = v4251 * v4251;
                                        float v4262 = mad(v4231, f16tof32(v325), (f16tof32((v325 >> 16u))));
                                        float v4263 = saturate(v4262);
                                        float v4264 = sqrt(v4248);
                                        float v4265 = mad(v4217, v397, v3207);
                                        float v4266 = mad(v4257, v4249, v4255);
                                        float v4268 = -v4263;
                                        float v4270 = v4263 * v4263;
                                        bool v4271 = v4246 >= v4213;
                                        float v4272 = mad(v4265, v4265, mad(v4252, v4252, v4258));
                                        float v4273 = mad(v4268, v4263, mad(v4268, v4263, 3.0f));
                                        float v4274 = v4270 * v4270;
                                        float v4276 = saturate((v4266 * v4264));
                                        float v4278 = rsqrt((max(v4272, asfloat(0x00800000u))));
                                        float v4279 = mad(asfloat(0xbb808081u), v4207, v4213);
                                        float v4283 = v4247 * (v4239 * (v4271 ? 1.0f : 0.0f));
                                        float v4285 = mad(v4274, v4273, mad(v4263, v4268, v4263));
                                        float v4291 = mad((-(v4276 * v4276)), mad(v4276, -2.0f, 3.0f), 1.0f);
                                        float v4293 = v4251 * v4278;
                                        float v4295 = v381 * (1.0f / (v4272 + v381));
                                        bool v4296 = v381 == 0.0f;
                                        float v4298 = (((v4283 * v4209) * v4263) * v4285) * v4291;
                                        float v4299 = v4252 * v4278;
                                        float v4300 = v4265 * v4278;
                                        float v4301 = v4298 * (v4296 ? 0.0f : v4295);
                                        if (v3551)
                                        {
                                            // Only this light shape needs both ray endpoints.
                                            float v2280 = v2245 * v185;
                                            float v2335 = v2334 * v185;
                                            float v4304 = v330 - (v2245 * v171);
                                            float v4305 = v330 - (v2334 * v171);
                                            float v4306 = v329 - (v2245 * v184);
                                            float v4307 = v329 - (v2334 * v184);
                                            float v4308 = v331 - v2280;
                                            float v4309 = v3220 * v4304;
                                            float v4310 = v3220 * v4305;
                                            float v4311 = v3230 * v4304;
                                            float v4312 = v3230 * v4305;
                                            float v4313 = v331 - v2335;
                                            float v4314 = mad(v3217, v4306, v4309);
                                            float v4315 = mad(v3217, v4307, v4310);
                                            float v4316 = v396 * v4304;
                                            float v4317 = mad(v3232, v4306, v4311);
                                            float v4318 = mad(v3232, v4307, v4312);
                                            float v4319 = v396 * v4305;
                                            float v4320 = mad(v3219, v4308, v4314);
                                            float v4321 = mad(v3219, v4313, v4315);
                                            float v4322 = mad(v395, v4306, v4316);
                                            float v4323 = mad(v3228, v4308, v4317);
                                            float v4324 = mad(v395, v4307, v4319);
                                            float v4325 = mad(v3228, v4313, v4318);
                                            float v4326 = v4320 - v4321;
                                            float v4327 = 0.25f * v212;
                                            float v4328 = mad(v397, v4308, v4322);
                                            float v4329 = mad(v397, v4313, v4324);
                                            float v4330 = v4325 - v4323;
                                            float v4331 = 1.0f + v212;
                                            float v4332 = -v4320;
                                            float v4333 = mad(v4327, v4326, v4332);
                                            float v4334 = 2.0f + v212;
                                            float v4335 = v4329 - v4328;
                                            float v4336 = mad(v4327, v4330, v4323);
                                            float v4337 = 0.25f * v4331;
                                            float v4338 = v4333 * v4333;
                                            float v4340 = f16tof32(v3565) * 0.5f;
                                            float v4341 = mad(v4327, v4335, v4328);
                                            float v4342 = 3.0f + v212;
                                            float v4343 = mad(v4337, v4326, v4332);
                                            float v4345 = mad(v4337, v4330, v4323);
                                            float v4346 = 0.25f * v4334;
                                            float v4347 = v4343 * v4343;
                                            float v4348 = mad(v4341, v4341, mad(v4336, v4336, v4338));
                                            float v4349 = 0.25f * v4342;
                                            float v4350 = mad(v4337, v4335, v4328);
                                            float v4351 = mad(v4346, v4326, v4332);
                                            float v4352 = mad(v4345, v4345, v4347);
                                            float v4354 = rsqrt((max(v4348, asfloat(0x00800000u))));
                                            float v4355 = mad(v4346, v4330, v4323);
                                            float v4356 = mad(v4349, v4330, v4323);
                                            float v4357 = mad(v4346, v4335, v4328);
                                            float v4358 = mad(v4350, v4350, v4352);
                                            float v4359 = mad(v4349, v4335, v4328);
                                            float v4362 = (f16tof32((v3565 >> 16u))) * 0.5f;
                                            float v4364 = v4333 * v4354;
                                            float v4365 = v4336 * v4354;
                                            float v4367 = f16tof32((v341 >> 16u));
                                            float v4368 = (v4341 * v4354) * v4367;
                                            float v4369 = mad(v4349, v4326, v4332);
                                            float v4370 = v4351 * v4351;
                                            float v4372 = rsqrt((max(v4358, asfloat(0x00800000u))));
                                            float v4373 = f16tof32(v341);
                                            float v4374 = v4365 * v4373;
                                            float v4375 = v4364 * v4373;
                                            float v4378 = 1.0f / v4368;
                                            float v4380 = mad(v4357, v4357, mad(v4355, v4355, v4370));
                                            float v4381 = v4350 * v4372;
                                            float v4382 = mad(v4359, v4359, (mad(v4356, v4356, (v4369 * v4369))));
                                            float v4383 = v4374 * v4378;
                                            bool v4384 = v4374 == 0.0f;
                                            float v4385 = v4384 ? 0.0f : v4383;
                                            float v4386 = v4375 * v4378;
                                            bool v4387 = v4375 == 0.0f;
                                            float v4388 = v4387 ? 0.0f : v4386;
                                            float v4390 = rsqrt((max(v4380, asfloat(0x00800000u))));
                                            float v4391 = v4381 * v4367;
                                            float v4392 = v4345 * v4372;
                                            float v4393 = v4343 * v4372;
                                            float v4394 = mad(v4340, v4385, 0.5f);
                                            float v4396 = rsqrt((max(v4382, asfloat(0x00800000u))));
                                            float v4397 = mad(v4362, v4388, 0.5f);
                                            float v4398 = v4392 * v4373;
                                            float v4399 = v4393 * v4373;
                                            float v4400 = 1.0f / v4391;
                                            float v4401 = v4357 * v4390;
                                            float v4402 = v4355 * v4390;
                                            float v4403 = v4351 * v4390;
                                            uint v4404 = min(v3550, 606782u);
                                            Texture2D<float4> v4406 = ResourceDescriptorHeap[v4404];
                                            float4 v4407 = v4406.SampleLevel(smp3, float2(v4394, v4397), 0.0f);
                                            float v4408 = v4407.x;
                                            float v4409 = v4407.y;
                                            float v4410 = v4407.z;
                                            float v4411 = v4359 * v4396;
                                            float v4412 = v4401 * v4367;
                                            float v4413 = v4356 * v4396;
                                            float v4414 = v4403 * v4373;
                                            float v4415 = v4369 * v4396;
                                            float v4416 = v4398 * v4400;
                                            bool v4417 = v4398 == 0.0f;
                                            float v4418 = v4417 ? 0.0f : v4416;
                                            float v4419 = v4399 * v4400;
                                            bool v4420 = v4399 == 0.0f;
                                            float v4421 = v4420 ? 0.0f : v4419;
                                            float v4422 = v4411 * v4367;
                                            float v4423 = 1.0f / v4412;
                                            float v4424 = v4402 * v4373;
                                            float v4425 = mad(v4340, v4418, 0.5f);
                                            float v4426 = mad(v4362, v4421, 0.5f);
                                            float v4427 = v4413 * v4373;
                                            float v4428 = 1.0f / v4422;
                                            float v4429 = v4424 * v4423;
                                            bool v4430 = v4424 == 0.0f;
                                            float v4431 = v4430 ? 0.0f : v4429;
                                            float v4432 = v4414 * v4423;
                                            bool v4433 = v4414 == 0.0f;
                                            float v4435 = v4415 * v4373;
                                            float4 v4436 = v4406.SampleLevel(smp3, float2(v4425, v4426), 0.0f);
                                            float v4440 = mad(v4340, v4431, 0.5f);
                                            float v4441 = mad(v4362, (v4433 ? 0.0f : v4432), 0.5f);
                                            float v4442 = v4427 * v4428;
                                            bool v4443 = v4427 == 0.0f;
                                            float v4444 = v4443 ? 0.0f : v4442;
                                            float v4445 = v4435 * v4428;
                                            bool v4446 = v4435 == 0.0f;
                                            float v4447 = v4446 ? 0.0f : v4445;
                                            float4 v4448 = v4406.SampleLevel(smp3, float2(v4440, v4441), 0.0f);
                                            float4 v4454 = v4406.SampleLevel(smp3, float2(mad(v4340, v4444, 0.5f), mad(v4362, v4447, 0.5f)), 0.0f);
                                            float v4467 = 0.25f * (v4454.x + (v4448.x + (v4436.x + v4408)));
                                            float v4468 = 0.25f * (v4454.y + (v4448.y + (v4436.y + v4409)));
                                            float v4469 = 0.25f * (v4454.z + (v4448.z + (v4436.z + v4410)));
                                            v4471 = v4467;
                                            v4472 = v4468;
                                            v4473 = v4469;
                                        }
                                        else
                                        {
                                            v4471 = 1.0f;
                                            v4472 = 1.0f;
                                            v4473 = 1.0f;
                                        }
                                        if (v3559)
                                        {
                                            float v4479 = -v4252;
                                            float v4481 = mad(v4479, v3232, (-(v4251 * v3230)));
                                            float v4487 = 1.0f / (1.0f + v4279);
                                            float v4488 = -v4265;
                                            float v4490 = mad(v4488, v3219, (mad(v4479, v3217, (-(v3220 * v4251)))));
                                            float v4491 = v3585 * (saturate((f16tof32(v3573) * v4279)));
                                            float v4493 = mad(v4488, v3228, v4481) * f16tof32(v3566);
                                            float v4498 = mad((-(v4490 * f16tof32(v3590))), v4487, v3588);
                                            uint v4499 = min(v3558, 606782u);
                                            Texture2D<float4> v4501 = ResourceDescriptorHeap[v4499];
                                            float4 v4502 = v4501.SampleLevel(smp0, float2(mad(v4493, v4487, v3587), v4498), v4491);
                                            v4507 = v3221;
                                            v4508 = v4502.x;
                                            v4509 = v4502.y;
                                            v4510 = v4502.z;
                                            v4511 = v4300;
                                            v4512 = v4299;
                                            v4513 = v4293;
                                            v4514 = v4301;
                                            v4515 = v4471;
                                            v4516 = v4472;
                                            v4517 = v4473;
                                        }
                                        else
                                        {
                                            v4507 = v3221;
                                            v4508 = 1.0f;
                                            v4509 = 1.0f;
                                            v4510 = 1.0f;
                                            v4511 = v4300;
                                            v4512 = v4299;
                                            v4513 = v4293;
                                            v4514 = v4301;
                                            v4515 = v4471;
                                            v4516 = v4472;
                                            v4517 = v4473;
                                        }
                                    }
                                    else
                                    {
                                        // Both even shape codes use the same pair of cube projections.
                                        if ((v366 & 1u) == 0u)
                                        {
                                            if (v366 == 0u)
                                            {
                                                float v4032 = f16tof32(v3589) * v3221;
                                                float v4040 = saturate((mad((-v4032), v4032, 1.0f)));
                                                float v4044 = mad(v397, v3233, mad(v395, v3235, (v396 * v3234)));
                                                float v4046 = ((v4040 * v4040) * (v3576 * (v3530 * v381))) * (saturate(mad(v3221, v3552, v3547)));
                                                float v4047 = v4046 * (1.0f / v3221);
                                                bool v4048 = v4046 == 0.0f;
                                                float v4049 = v4048 ? 0.0f : v4047;
                                                float v4054 = mad(v3228, v3233, (mad(v3232, v3235, (v3230 * v3234))));
                                                float v4057 = mad((-v3219), v3233, (-(mad(v3217, v3235, (v3220 * v3234)))));
                                                v4059 = v3221;
                                                v4060 = v4054;
                                                v4061 = v4057;
                                                v4062 = v4044;
                                                v4063 = v3233;
                                                v4064 = v3235;
                                                v4065 = v3234;
                                                v4066 = v4049;
                                            }
                                            else
                                            {
                                                float v3959 = v382 * v396;
                                                float v3960 = v382 * v397;
                                                float v3961 = v3576 * v3530;
                                                float v3962 = -(0.5f * v382);
                                                float v3963 = mad(v396, v3962, v330);
                                                float v3964 = mad(v395, v3962, v329);
                                                float v3965 = mad(v397, v3962, v331);
                                                float v3966 = v382 * v395;
                                                float v3971 = mad((v2322 - v3964), v3966, ((v2332 - v3963) * v3959));
                                                float v3973 = mad((v2331 - v3965), v3960, v3971);
                                                float v3975 = mad(v3960, v3960, (mad(v3966, v3966, (v3959 * v3959))));
                                                float v3977 = v3973 * (1.0f / v3975);
                                                bool v3978 = v3973 == 0.0f;
                                                float v3980 = saturate((v3978 ? 0.0f : v3977));
                                                float v3981 = mad(v3980, v3959, v3963);
                                                float v3982 = mad(v3980, v3960, v3965);
                                                float v3983 = mad(v3980, v3966, v3964);
                                                float v3984 = v3981 - v2332;
                                                float v3985 = v3982 - v2331;
                                                float v3986 = v3983 - v2322;
                                                float v3987 = v330 - v3981;
                                                float v3988 = v329 - v3983;
                                                float v3990 = v331 - v3982;
                                                float v3992 = mad(v3985, v3985, (mad(v3986, v3986, (v3984 * v3984))));
                                                float v3994 = v3992 * f16tof32(v3589);
                                                float v3997 = saturate(mad(v3552, v3992, v3547));
                                                float v4000 = saturate((mad((-v3994), v3994, 1.0f)));
                                                float v4002 = rsqrt((max(v3992, asfloat(0x00800000u))));
                                                float v4004 = v381 * (1.0f / v3992);
                                                bool v4005 = v381 == 0.0f;
                                                float v4008 = v3984 * v4002;
                                                float v4009 = v3986 * v4002;
                                                float v4010 = v3985 * v4002;
                                                float v4012 = (((v4000 * v4000) * v3961) * v3997) * (v4005 ? 0.0f : v4004);
                                                float v4015 = asfloat(0x3b808081u) * (float((v3544 >> 24u)));
                                                float v4016 = mad(v4015, v3987, v3984);
                                                float v4017 = mad(v4015, v3988, v3986);
                                                float v4018 = mad(v4015, v3990, v3985);
                                                float v4024 = mad(v395, v4017, (v396 * v4016));
                                                float v4025 = mad(v3228, v4018, (mad(v3232, v4017, (v3230 * v4016))));
                                                float v4028 = mad((-v3219), v4018, (-(mad(v3217, v4017, (v3220 * v4016)))));
                                                v4059 = v3992;
                                                v4060 = v4025;
                                                v4061 = v4028;
                                                v4062 = mad(v397, v4018, v4024);
                                                v4063 = v4010;
                                                v4064 = v4009;
                                                v4065 = v4008;
                                                v4066 = v4012;
                                            }
                                            if (v3551)
                                            {
                                                float v4069 = abs(v4060);
                                                float v4070 = abs(v4061);
                                                float v4071 = abs(v4062);
                                                bool v4072 = v4071 >= v4069;
                                                bool v4073 = v4071 >= v4070;
                                                bool v4074 = v4072 && v4073;
                                                bool v4075 = v4070 >= v4069;
                                                float v4076 = v4075 ? v4061 : v4060;
                                                float v4078 = (v4074 ? v4062 : v4076) * 2.0f;
                                                bool v4079 = v4062 < 0.0f;
                                                bool v4080 = v4060 < 0.0f;
                                                float v4081 = -v4060;
                                                float v4082 = -v4062;
                                                float v4083 = v4079 ? v4081 : v4060;
                                                float v4084 = v4080 ? v4062 : v4082;
                                                float v4085 = v4075 ? v4060 : v4084;
                                                float v4086 = v4074 ? v4083 : v4085;
                                                bool v4087 = v4061 < 0.0f;
                                                float v4088 = -v4061;
                                                float v4089 = v4087 ? v4082 : v4062;
                                                float v4090 = v4075 ? v4089 : v4088;
                                                float v4091 = v4074 ? v4088 : v4090;
                                                float v4093 = 1.0f / abs(v4078);
                                                uint v4094 = v4079 ? 5u : 4u;
                                                uint v4095 = v4087 ? 3u : 2u;
                                                uint v4096 = v4080 ? 1u : 0u;
                                                uint v4097 = v4075 ? v4095 : v4096;
                                                uint v4098 = v4074 ? v4094 : v4097;
                                                uint v4103 = min(v3550, 606782u);
                                                TextureCube<float4> v4105 = ResourceDescriptorHeap[v4103];
                                                float v4107 = (((v4086 * v4093) + 1.5f) * 2.0f) - 3.0f;
                                                float v4109 = (((v4091 * v4093) + 1.5f) * 2.0f) - 3.0f;
                                                float v4110 = -v4107;
                                                float v4111 = -v4109;
                                                bool v4112 = v4098 == 1u;
                                                float v4113 = v4112 ? -1.0f : 1.0f;
                                                bool v4114 = v4098 == 2u;
                                                bool v4115 = v4098 == 3u;
                                                bool v4116 = v4115 || v4114;
                                                bool v4117 = v4098 == 4u;
                                                bool v4118 = v4117 || v4116;
                                                float v4119 = v4118 ? v4107 : v4113;
                                                bool v4120 = v4098 == 5u;
                                                float v4121 = v4120 ? v4110 : v4119;
                                                float v4122 = v4114 ? 1.0f : v4111;
                                                float v4123 = v4115 ? -1.0f : v4122;
                                                float v4124 = v4112 ? v4107 : v4110;
                                                float v4125 = v4114 ? v4109 : v4124;
                                                float v4126 = v4115 ? v4111 : v4125;
                                                float v4127 = v4117 ? 1.0f : v4126;
                                                float4 v4129 = v4105.SampleLevel(smp1, float3(v4121, v4123, (v4120 ? -1.0f : v4127)), 0.0f);
                                                v4134 = v4129.x;
                                                v4135 = v4129.y;
                                                v4136 = v4129.z;
                                            }
                                            else
                                            {
                                                v4134 = 1.0f;
                                                v4135 = 1.0f;
                                                v4136 = 1.0f;
                                            }
                                            if (v3559)
                                            {
                                                float v4139 = abs(v4060);
                                                float v4140 = abs(v4061);
                                                float v4141 = abs(v4062);
                                                bool v4142 = v4141 >= v4139;
                                                bool v4143 = v4141 >= v4140;
                                                bool v4144 = v4142 && v4143;
                                                bool v4145 = v4140 >= v4139;
                                                float v4146 = v4145 ? v4061 : v4060;
                                                float v4148 = (v4144 ? v4062 : v4146) * 2.0f;
                                                bool v4149 = v4062 < 0.0f;
                                                bool v4150 = v4060 < 0.0f;
                                                float v4151 = -v4060;
                                                float v4152 = -v4062;
                                                float v4153 = v4149 ? v4151 : v4060;
                                                float v4154 = v4150 ? v4062 : v4152;
                                                float v4155 = v4145 ? v4060 : v4154;
                                                float v4156 = v4144 ? v4153 : v4155;
                                                bool v4157 = v4061 < 0.0f;
                                                float v4158 = -v4061;
                                                float v4159 = v4157 ? v4152 : v4062;
                                                float v4160 = v4145 ? v4159 : v4158;
                                                float v4161 = v4144 ? v4158 : v4160;
                                                float v4163 = 1.0f / abs(v4148);
                                                uint v4164 = v4149 ? 5u : 4u;
                                                uint v4165 = v4157 ? 3u : 2u;
                                                uint v4166 = v4150 ? 1u : 0u;
                                                uint v4167 = v4145 ? v4165 : v4166;
                                                uint v4168 = v4144 ? v4164 : v4167;
                                                float v4169 = 40.0f * v391;
                                                uint v4174 = min(v3558, 606782u);
                                                TextureCube<float4> v4176 = ResourceDescriptorHeap[v4174];
                                                float v4178 = (((v4156 * v4163) + 1.5f) * 2.0f) - 3.0f;
                                                float v4180 = (((v4161 * v4163) + 1.5f) * 2.0f) - 3.0f;
                                                float v4181 = -v4178;
                                                float v4182 = -v4180;
                                                bool v4183 = v4168 == 1u;
                                                float v4184 = v4183 ? -1.0f : 1.0f;
                                                bool v4185 = v4168 == 2u;
                                                bool v4186 = v4168 == 3u;
                                                bool v4187 = v4186 || v4185;
                                                bool v4188 = v4168 == 4u;
                                                bool v4189 = v4188 || v4187;
                                                float v4190 = v4189 ? v4178 : v4184;
                                                bool v4191 = v4168 == 5u;
                                                float v4192 = v4191 ? v4181 : v4190;
                                                float v4193 = v4185 ? 1.0f : v4182;
                                                float v4194 = v4186 ? -1.0f : v4193;
                                                float v4195 = v4183 ? v4178 : v4181;
                                                float v4196 = v4185 ? v4180 : v4195;
                                                float v4197 = v4186 ? v4182 : v4196;
                                                float v4198 = v4188 ? 1.0f : v4197;
                                                float4 v4200 = v4176.SampleLevel(smp4, float3(v4192, v4194, (v4191 ? -1.0f : v4198)), v4169);
                                                v4507 = v4059;
                                                v4508 = v4200.x;
                                                v4509 = v4200.y;
                                                v4510 = v4200.z;
                                                v4511 = v4063;
                                                v4512 = v4064;
                                                v4513 = v4065;
                                                v4514 = v4066;
                                                v4515 = v4134;
                                                v4516 = v4135;
                                                v4517 = v4136;
                                            }
                                            else
                                            {
                                                v4507 = v4059;
                                                v4508 = 1.0f;
                                                v4509 = 1.0f;
                                                v4510 = 1.0f;
                                                v4511 = v4063;
                                                v4512 = v4064;
                                                v4513 = v4065;
                                                v4514 = v4066;
                                                v4515 = v4134;
                                                v4516 = v4135;
                                                v4517 = v4136;
                                            }
                                        }
                                        else
                                        {
                                            if (-0.0f > v3539)
                                            {
                                                float v3600 = f16tof32(v3589) * v3221;
                                                float v3601 = v3205 * v3230;
                                                float v3603 = mad(v391, (-v3220), v3205);
                                                float v3605 = mad(v391, (-v3217), v3206);
                                                float v3607 = mad(v391, (-v3219), v3207);
                                                float v3610 = saturate((mad((-v3600), v3600, 1.0f)));
                                                float v3611 = v3220 * v3205;
                                                float v3612 = -v3206;
                                                float v3614 = mad(v3612, v3232, (-v3601));
                                                float v3615 = mad(v3217, v391, v3206);
                                                float v3616 = mad(v3220, v391, v3205);
                                                float v3617 = mad(v3219, v391, v3207);
                                                float v3619 = mad(v3612, v3217, (-v3611));
                                                float v3620 = -v3207;
                                                float v3621 = mad(v3620, v3228, v3614);
                                                float v3623 = mad((-v3230), v382, v3603);
                                                float v3625 = mad((-v3232), v382, v3605);
                                                float v3627 = mad((-v3228), v382, v3607);
                                                float v3628 = mad(v3620, v3219, v3619);
                                                float v3629 = -v3621;
                                                float v3630 = -v3205;
                                                float v3631 = mad(v3629, v3230, v3630);
                                                float v3632 = mad(v3629, v3232, v3612);
                                                float v3633 = mad(v3629, v3228, v3620);
                                                float v3634 = mad(v3232, v382, v3615);
                                                bool v3635 = 0.0f <= v3628;
                                                float v3636 = -v3628;
                                                float v3637 = mad(v3636, v3220, v3630);
                                                float v3638 = mad(v3636, v3219, v3620);
                                                float v3639 = mad(v3230, v382, v3616);
                                                float v3640 = mad(v3228, v382, v3617);
                                                uint v3641 = v392 ^ 2147483648u;
                                                float v3644 = saturate(mad(v3221, v3552, v3547));
                                                float v3645 = v3228 * v382;
                                                uint v3646 = v3573 >> 16u;
                                                float v3648 = -asfloat((v3635 ? v392 : v3641));
                                                float v3649 = mad(v3648, v3220, v3631);
                                                float v3650 = mad(v3648, v3217, v3632);
                                                float v3651 = mad(v3648, v3219, v3633);
                                                float v3653 = mad(v3219, v391, (-v3645));
                                                float v3655 = v3653 + v3207;
                                                float v3656 = v3207 - v3653;
                                                float v3658 = mad(v3651, v3651, (mad(v3650, v3650, (v3649 * v3649))));
                                                float v3660 = rsqrt((max(v3658, asfloat(0x00800000u))));
                                                float v3664 = mad(v3636, v3217, v3612);
                                                float v3666 = mad(v3217, (v3660 * v3650), (v3220 * (v3660 * v3649)));
                                                uint v3668 = asuint((mad(v3219, (v3660 * v3651), v3666)));
                                                uint v3669 = v3668 ^ 2147483648u;
                                                bool v3671 = 0.0f <= v3621;
                                                float v3673 = f16tof32(v325);
                                                float v3675 = f16tof32((v325 >> 16u));
                                                float v3676 = mad((asfloat((v3635 ? v3669 : v3668))), v3673, v3675);
                                                float v3677 = saturate(v3676);
                                                uint v3678 = v383 ^ 2147483648u;
                                                float v3680 = v3623 * v3623;
                                                float v3682 = (-2.0f * v3677) + 3.0f;
                                                float v3684 = -(asfloat((v3671 ? v383 : v3678)));
                                                float v3685 = mad(v3684, v3230, v3637);
                                                float v3686 = mad(v3684, v3232, v3664);
                                                float v3687 = mad(v3684, v3228, v3638);
                                                float v3689 = v3610 * v3677;
                                                float v3692 = mad(v3627, v3627, mad(v3625, v3625, v3680));
                                                float v3696 = rsqrt((max(v3692, asfloat(0x00800000u))));
                                                float v3697 = mad(v3687, v3687, (mad(v3686, v3686, (v3685 * v3685))));
                                                float v3698 = ((v3576 * v3530) * v3644) * v3682;
                                                float v3700 = rsqrt((max(v3697, asfloat(0x00800000u))));
                                                float v3701 = v3696 * v3625;
                                                float v3702 = v3696 * v3623;
                                                float v3703 = v3696 * v3627;
                                                float v3707 = v3230 * v382;
                                                float v3709 = mad((v3700 * v3686), v3232, ((v3700 * v3685) * v3230));
                                                uint v3711 = asuint((mad((v3700 * v3687), v3228, v3709)));
                                                uint v3712 = v3711 ^ 2147483648u;
                                                float v3714 = v3232 * v382;
                                                float v3716 = f16tof32(v341);
                                                float v3718 = f16tof32((v341 >> 16u));
                                                float v3719 = mad((asfloat((v3671 ? v3712 : v3711))), v3716, v3718);
                                                float v3720 = saturate(v3719);
                                                float v3722 = mad(v3217, v391, (-v3714));
                                                float v3723 = v3689 * v3720;
                                                float v3725 = mad(v3220, v391, (-v3707));
                                                float v3727 = v3723 * v3723;
                                                float v3728 = v3722 + v3206;
                                                float v3729 = v3206 - v3722;
                                                float v3731 = v3725 + v3205;
                                                float v3732 = v3205 - v3725;
                                                float v3733 = (v3698 * mad(v3720, -2.0f, 3.0f)) * v3727;
                                                float v3736 = mad(v3655, v3655, (mad(v3728, v3728, (v3731 * v3731))));
                                                float v3738 = rsqrt((max(v3736, asfloat(0x00800000u))));
                                                float v3739 = v3738 * v3728;
                                                float v3740 = v3738 * v3655;
                                                float v3741 = v3738 * v3731;
                                                float v3747 = mad(v3741, v3701, (-(v3739 * v3702)));
                                                float v3749 = mad(v3739, v3703, (-(v3740 * v3701)));
                                                float v3751 = v3749 * v3749;
                                                float v3752 = max(mad(v3640, v3640, (mad(v3634, v3634, (v3639 * v3639)))), asfloat(0x00800000u));
                                                float v3753 = rsqrt(v3752);
                                                float v3754 = v3753 * v3640;
                                                float v3755 = v3753 * v3634;
                                                float v3756 = v3753 * v3639;
                                                float v3758 = v3754 * v3739;
                                                float v3760 = mad(v3656, v3656, (mad(v3729, v3729, (v3732 * v3732))));
                                                float v3762 = rsqrt((max(v3760, asfloat(0x00800000u))));
                                                float v3763 = v3762 * v3729;
                                                float v3764 = v3762 * v3732;
                                                float v3765 = v3762 * v3656;
                                                float v3768 = mad(v3740, v3702, (-(v3741 * v3703)));
                                                float v3770 = mad(v3747, v3747, mad(v3768, v3768, v3751));
                                                float v3772 = rsqrt((max(v3770, asfloat(0x00800000u))));
                                                float v3773 = v3772 * v3768;
                                                float v3774 = v3772 * v3749;
                                                float v3775 = v3772 * v3747;
                                                float v3778 = mad(v3755, v3740, (-v3758));
                                                float v3779 = v3765 * v3755;
                                                float v3781 = mad(v3754, v3741, (-(v3756 * v3740)));
                                                float v3784 = mad(v3756, v3739, (-(v3755 * v3741)));
                                                float v3787 = mad(v3784, v3784, (mad(v3781, v3781, (v3778 * v3778))));
                                                float v3789 = rsqrt((max(v3787, asfloat(0x00800000u))));
                                                float v3790 = v3789 * v3781;
                                                float v3791 = v3789 * v3778;
                                                float v3792 = v3789 * v3784;
                                                float v3795 = mad(v3763, v3754, (-v3779));
                                                float v3797 = mad(v3765, v3756, (-(v3764 * v3754)));
                                                float v3800 = mad(v3764, v3755, (-(v3763 * v3756)));
                                                float v3803 = mad(v3800, v3800, (mad(v3797, v3797, (v3795 * v3795))));
                                                float v3805 = rsqrt((max(v3803, asfloat(0x00800000u))));
                                                float v3806 = v3805 * v3797;
                                                float v3807 = v3805 * v3795;
                                                float v3808 = v3805 * v3800;
                                                float v3811 = mad(v3764, v3703, (-(v3765 * v3702)));
                                                float v3815 = mad(v3765, v3701, (-(v3763 * v3703)));
                                                float v3817 = mad(v3763, v3702, (-(v3764 * v3701)));
                                                float v3820 = mad(v3817, v3817, (mad(v3811, v3811, (v3815 * v3815))));
                                                float v3822 = rsqrt((max(v3820, asfloat(0x00800000u))));
                                                float v3823 = v3822 * v3811;
                                                float v3824 = v3822 * v3815;
                                                float v3825 = v3822 * v3817;
                                                float v3830 = mad(v3775, v3792, (mad(v3773, v3790, (v3774 * v3791))));
                                                float v3831 = mad(v3792, v3808, (mad(v3790, v3806, (v3791 * v3807))));
                                                float v3832 = abs(v3830);
                                                float v3833 = mad(asfloat(0xbb8edf71u), v3832, asfloat(0x3c9f7a3du));
                                                bool v3835 = -0.0f > v3830;
                                                float v3836 = abs(v3831);
                                                float v3838 = mad(v3833, v3832, asfloat(0xbd38da84u));
                                                float v3839 = sqrt((1.0f - v3832));
                                                float v3840 = mad(v3838, v3832, asfloat(0x3db42b3cu));
                                                float v3841 = sqrt((1.0f - v3836));
                                                float v3842 = mad(v3840, v3832, asfloat(0xbe5bae85u));
                                                float v3843 = mad(v3842, v3832, asfloat(0x3fc90fdbu));
                                                float v3844 = v3843 * v3839;
                                                float v3846 = mad((-v3843), v3839, asfloat(0x40490fdbu));
                                                float v3847 = mad(asfloat(0xbb8edf71u), v3836, asfloat(0x3c9f7a3du));
                                                float v3848 = mad(v3847, v3836, asfloat(0xbd38da84u));
                                                bool v3849 = -0.0f > v3831;
                                                float v3850 = mad(v3848, v3836, asfloat(0x3db42b3cu));
                                                float v3851 = mad(v3850, v3836, asfloat(0xbe5bae85u));
                                                float v3852 = mad(v3851, v3836, asfloat(0x3fc90fdbu));
                                                float v3855 = v3852 * v3841;
                                                float v3858 = mad((-v3852), v3841, asfloat(0x40490fdbu));
                                                float v3860 = mad(v3808, v3825, (mad(v3806, v3823, (v3807 * v3824))));
                                                float v3861 = mad(v3825, v3775, mad(v3823, v3773, (v3824 * v3774)));
                                                float v3862 = abs(v3860);
                                                float v3863 = mad(asfloat(0xbb8edf71u), v3862, asfloat(0x3c9f7a3du));
                                                bool v3865 = -0.0f > v3860;
                                                float v3866 = abs(v3861);
                                                float v3868 = mad(v3863, v3862, asfloat(0xbd38da84u));
                                                float v3869 = sqrt((1.0f - v3862));
                                                float v3870 = mad(v3868, v3862, asfloat(0x3db42b3cu));
                                                float v3871 = sqrt((1.0f - v3866));
                                                float v3872 = mad(v3870, v3862, asfloat(0xbe5bae85u));
                                                float v3873 = mad(v3872, v3862, asfloat(0x3fc90fdbu));
                                                float v3874 = mad(asfloat(0xbb8edf71u), v3866, asfloat(0x3c9f7a3du));
                                                float v3875 = v3873 * v3869;
                                                float v3876 = mad(v3874, v3866, asfloat(0xbd38da84u));
                                                float v3878 = mad((-v3873), v3869, asfloat(0x40490fdbu));
                                                float v3879 = mad(v3876, v3866, asfloat(0x3db42b3cu));
                                                bool v3880 = -0.0f > v3861;
                                                float v3881 = mad(v3879, v3866, asfloat(0xbe5bae85u));
                                                float v3882 = mad(v3881, v3866, asfloat(0x3fc90fdbu));
                                                float v3883 = v3882 * v3871;
                                                float v3885 = mad((-v3882), v3871, asfloat(0x40490fdbu));
                                                float v3887 = asfloat(0xc0c90fdbu) + (v3835 ? v3844 : v3846);
                                                float v3890 = v3865 ? v3875 : v3878;
                                                float v3891 = (v3887 + (v3849 ? v3855 : v3858)) + v3890;
                                                float v3894 = max(0.0f, (v3891 + (v3880 ? v3883 : v3885)));
                                                float v3895 = v3733 * v3894;
                                                if (v3551)
                                                {
                                                    float v3904 = (1.0f / (1.0f - v3539)) * 0.5f;
                                                    float v3910 = mad(((v3621 * f16tof32(v3646)) * f16tof32(v3565)), v3904, 0.5f);
                                                    float v3912 = mad((-((v3628 * f16tof32(v3573)) * (f16tof32((v3565 >> 16u))))), v3904, 0.5f);
                                                    uint v3913 = min(v3550, 606782u);
                                                    Texture2D<float4> v3915 = ResourceDescriptorHeap[v3913];
                                                    float4 v3916 = v3915.SampleLevel(smp1, float2(v3910, v3912), 0.0f);
                                                    v3921 = v3916.x;
                                                    v3922 = v3916.y;
                                                    v3923 = v3916.z;
                                                }
                                                else
                                                {
                                                    v3921 = 1.0f;
                                                    v3922 = 1.0f;
                                                    v3923 = 1.0f;
                                                }
                                                if (v3559)
                                                {
                                                    float v3932 = v3621 * f16tof32(v3566);
                                                    float v3933 = 1.0f / (1.0f - v3539);
                                                    float v3939 = mad((-(v3628 * f16tof32(v3590))), v3933, v3588);
                                                    float v3941 = v3585 * (saturate(((-0.5f * v3539) * (f16tof32(v3646) + f16tof32(v3573)))));
                                                    uint v3942 = min(v3558, 606782u);
                                                    Texture2D<float4> v3944 = ResourceDescriptorHeap[v3942];
                                                    float4 v3945 = v3944.SampleLevel(smp0, float2(mad(v3932, v3933, v3587), v3939), v3941);
                                                    v3950 = v3945.x;
                                                    v3951 = v3945.y;
                                                    v3952 = v3945.z;
                                                    v3953 = v3895;
                                                    v3954 = v3921;
                                                    v3955 = v3922;
                                                    v3956 = v3923;
                                                }
                                                else
                                                {
                                                    v3950 = 1.0f;
                                                    v3951 = 1.0f;
                                                    v3952 = 1.0f;
                                                    v3953 = v3895;
                                                    v3954 = v3921;
                                                    v3955 = v3922;
                                                    v3956 = v3923;
                                                }
                                            }
                                            else
                                            {
                                                v3950 = 1.0f;
                                                v3951 = 1.0f;
                                                v3952 = 1.0f;
                                                v3953 = 0.0f;
                                                v3954 = 1.0f;
                                                v3955 = 1.0f;
                                                v3956 = 1.0f;
                                            }
                                            v4507 = v3221;
                                            v4508 = v3950;
                                            v4509 = v3951;
                                            v4510 = v3952;
                                            v4511 = v3233;
                                            v4512 = v3235;
                                            v4513 = v3234;
                                            v4514 = v3953;
                                            v4515 = v3954;
                                            v4516 = v3955;
                                            v4517 = v3956;
                                        }
                                        }
                                    float v4523 = asfloat(0x3b808081u) * (float(((v3575 >> 9u) & 0xffu)));
                                    float v4524 = mad(v4523, (-1.0f + v4508), 1.0f);
                                    float v4525 = mad(v4523, (-1.0f + v4509), 1.0f);
                                    float v4526 = mad(v4523, (-1.0f + v4510), 1.0f);
                                    float v4527 = v376 * v379;
                                    float v4528 = v377 * v379;
                                    float v4529 = v378 * v379;
                                    if (v3551)
                                    {
                                        uint v4532 = v3582 & 16777215u;
                                        if (v4532 == 0u)
                                        {
                                            v4553 = v4515;
                                            v4554 = v4516;
                                            v4555 = v4517;
                                        }
                                        else
                                        {
                                            float v4535 = 1.0f - v4516;
                                            float v4542 = mad(asfloat(0x3b808081u), (float((v4532 >> 16u))), v4535);
                                            float v4544 = mad(asfloat(0x3b808081u), (float((v3582 & 255u))), v4535);
                                            float v4546 = mad(asfloat(0x3b808081u), (float(((v4532 >> 8u) & 0xffu))), v4535);
                                            v4553 = (saturate(v4544) * v4515);
                                            v4554 = (saturate(v4546) * v4515);
                                            v4555 = (saturate(v4542) * v4515);
                                        }
                                        float v4559 = mad(f16tof32(v3546), v4507, asfloat(lightData.y));
                                        float v4560 = saturate(v4559);
                                        float v4567 = (mad(v4560, (1.0f - v4553), v4553)) * v4527;
                                        float v4568 = (mad(v4560, (1.0f - v4554), v4554)) * v4528;
                                        float v4569 = (mad(v4560, (1.0f - v4555), v4555)) * v4529;
                                        v4571 = v4569;
                                        v4572 = v4568;
                                        v4573 = v4567;
                                    }
                                    else
                                    {
                                        v4571 = v4529;
                                        v4572 = v4528;
                                        v4573 = v4527;
                                    }
                                    float v4577 = v4573 * v4524;
                                    float v4578 = v4572 * v4525;
                                    float v4582 = v4571 * v4526;
                                    float v4583 = v3559 ? v4577 : v4573;
                                    float v4585 = asfloat(0x3c010204u) * (float((v3546 >> 25u)));
                                    float v4587 = mad(v4511, v200, (-(mad((-v201), v4512, ((-v197) * v4513)))));
                                    v4590 = (v3559 ? v4578 : v4572);
                                    v4591 = v4514;
                                    v4592 = v4583;
                                    v4593 = (v3559 ? v4582 : v4571);
                                    v4594 = v4585;
                                    v4595 = v4587;
                                }
                                else
                                {
                                    v4590 = 0.0f;
                                    v4591 = 0.0f;
                                    v4592 = 0.0f;
                                    v4593 = 0.0f;
                                    v4594 = 0.0f;
                                    v4595 = 0.0f;
                                }
                            }
                            else
                            {
                                v4590 = 0.0f;
                                v4591 = 0.0f;
                                v4592 = 0.0f;
                                v4593 = 0.0f;
                                v4594 = 0.0f;
                                v4595 = 0.0f;
                            }
                            if (0.0f < v4591)
                            {
                                float v4600 = mad((-v4594), v3016, v3016);
                                float v4602 = v4593 * v4591;
                                float v4604 = mad((-2.0f * v4595), v4600, mad(v4600, v4600, 1.0f));
                                float v4606 = mad((-v4600), v4600, 1.0f);
                                float v4608 = v4590 * v4591;
                                float v4612 = v4606 * (1.0f / (exp2((1.5f * log2(v4604)))));
                                bool v4613 = v4606 == 0.0f;
                                float v4616 = asfloat(0x3da2f983u) * (v4613 ? 0.0f : v4612);
                                v4621 = (v4602 * v4616);
                                v4622 = (v4608 * v4616);
                                v4623 = ((v4592 * v4591) * v4616);
                            }
                            else
                            {
                                v4621 = 0.0f;
                                v4622 = 0.0f;
                                v4623 = 0.0f;
                            }
                            float v4624 = v3005 + v2998;
                            float v4625 = v3004 + v2997;
                            float v4626 = v3003 + v2996;
                            bool v4627 = v2245 < v112;
                            bool v4628 = v112 < v2334;
                            float v4629 = v4624 + v3199;
                            float v4630 = v4625 + v3200;
                            float v4631 = v4626 + v3201;
                            float v4632 = max(asfloat(0x358637bdu), v3197);
                            float v4633 = max(asfloat(0x358637bdu), v3196);
                            float v4634 = v4623 * v4629;
                            float v4635 = v4622 * v4630;
                            float v4636 = v4621 * v4631;
                            float v4637 = max(asfloat(0x358637bdu), v3198);
                            if (v4628 && v4627)
                            {
                                float v4641 = v112 - v2245;
                                float v4642 = 1.0f / v4637;
                                float v4643 = v2247 + v2230;
                                float v4644 = v2248 + v2231;
                                float v4645 = v2246 + v2232;
                                float v4646 = asfloat(0xbfb8aa3bu) * v4641;
                                float v4647 = 1.0f / v4632;
                                float v4651 = 1.0f / v4633;
                                float v4657 = (1.0f - (exp2((v4646 * v3198)))) * v4634;
                                float v4659 = (1.0f - (exp2((v4646 * v3197)))) * v4635;
                                float v4661 = (1.0f - (exp2((v4646 * v3196)))) * v4636;
                                v4668 = (mad((v4657 * v4642), v2242, v4643));
                                v4669 = (mad((v4659 * v4647), v2243, v4644));
                                v4670 = (mad((v4661 * v4651), v2244, v4645));
                                v4671 = 1u;
                            }
                            else
                            {
                                v4668 = v2230;
                                v4669 = v2231;
                                v4670 = v2232;
                                v4671 = v2249;
                            }
                            float v4672 = asfloat(0xbfb8aa3bu) * v2314;
                            v4675 = 1.0f + v2238;
                            float v4677 = v4672 * v3197;
                            float v4681 = exp2((v4672 * v3198));
                            float v4682 = exp2((v4672 * v3196));
                            float4 projectionZ = asfloat(t2_0.Load4(min(v310 | 432u, v318) + v317));
                            float4 v4686 = asfloat(t2_0.Load4((min(v310 | 400u, v318) + v317)));
                            float v4687 = v4686.x;
                            float v4688 = v4686.y;
                            float v4689 = v4686.z;
                            float v4690 = v4686.w;
                            float4 v4694 = asfloat(t2_0.Load4(((min(v310 | 416u, v318)) + v317)));
                            float v4695 = v4694.x;
                            float v4696 = v4694.y;
                            float v4698 = v4694.w;
                            float v4699 = exp2(v4677);
                            float v4702 = 1.0f / v4632;
                            float v4706 = 1.0f / v4637;
                            float v4709 = 1.0f - v4699;
                            float v4710 = (1.0f - v4682) * v4636;
                            float v4711 = 1.0f / v4633;
                            float v4716 = (1.0f - v4681) * v4634;
                            float v4717 = v4688 * v2322;
                            float v4718 = (v4709 * v4635) * v4702;
                            float v4719 = mad(v4694.z, v2332, (v4689 * v2322));
                            float v4720 = v4710 * v4711;
                            float v4722 = v4687 * v2322;
                            float v4723 = v4716 * v4706;
                            float v4724 = mad(v4696, v2332, v4717);
                            float v4725 = mad(projectionZ.z, v2331, v4719);
                            float v4726 = v4718 * v2243;
                            bool v4727 = v2243 == 0.0f;
                            float v4728 = mad(v4695, v2332, v4722);
                            float v4729 = v4723 * v2242;
                            bool v4730 = v2242 == 0.0f;
                            v4731 = mad(v4723, v2242, v2247);
                            float v4732 = v4681 * v2242;
                            float v4733 = v4730 ? 0.0f : v4732;
                            float v4735 = max(max(v4723, v4718), v4720);
                            float v4736 = mad(projectionZ.x, v2331, v4728);
                            float v4737 = mad(projectionZ.y, v2331, v4724);
                            float v4738 = projectionZ.w + v4725;
                            v4739 = mad(v4718, v2243, v2248);
                            v4740 = mad(v4735, v2322, v2235);
                            v4741 = mad(v4735, v2332, v2237);
                            float v4742 = v4690 + v4736;
                            float v4743 = v4698 + v4737;
                            float v4744 = v4720 * v2244;
                            bool v4745 = v2244 == 0.0f;
                            v4746 = mad(v4720, v2244, v2246);
                            float v4747 = v4699 * v2243;
                            float v4748 = v4727 ? 0.0f : v4747;
                            float v4749 = v4682 * v2244;
                            float v4750 = v4745 ? 0.0f : v4749;
                            v4751 = mad(v4735, v2331, v2236);
                            v4752 = v4735 + v2234;
                            v4753 = mad(v4742, v4735, v2240);
                            v4754 = mad(v4743, v4735, v2241);
                            v4755 = mad(v4738, v4735, v2239);
                            if (onLattice)
                            {
                                bool v4762 = asfloat(0x38d1b717u) < (v4729 * v121);
                                bool v4763 = asfloat(0x38d1b717u) < (v4726 * v121);
                                bool v4764 = asfloat(0x38d1b717u) < (v4744 * v121);
                                bool v4765 = v4763 || v4762;
                                if (v4764 || v4765)
                                {
                                    float v4769 = v2245 * v1406;
                                    bool v2281 = v2245 == 0.0f;
                                    float v4772 = 68.0f * v1398;
                                    float v4773 = mad((saturate((v2281 ? 0.0f : v4769))), v1399, 1.0f);
                                    float v4775 = v4772 * log2(v4773);
                                    bool v4776 = v4772 == 0.0f;
                                    uint v4778 = uint(int((v4776 ? 0.0f : v4775)));
                                    float4 v4779 = u2_0[uint3(v100, v99, v4778)];
                                    float v4783 = v4779.w;
                                    uint v4784 = max(v2229, v4778);
                                    uint v4785 = min(v2233, v4778);
                                    float v4786 = v4779.z + v4744;
                                    float v4787 = v4779.y + v4726;
                                    float v4788 = v4779.x + v4729;
                                    u2_0[uint3(v100, v99, v4778)] = float4(v4788, v4787, v4786, v4783);
                                    v4790 = v4784;
                                    v4791 = v4785;
                                }
                                else
                                {
                                    v4790 = v2229;
                                    v4791 = v2233;
                                }
                            }
                            else
                            {
                                v4790 = v2229;
                                v4791 = v2233;
                            }
                            uint v4792 = v2228 + 1u;
                            bool v4793 = v2334 >= v1416;
                            bool v4795 = float(int(v4792)) >= v2194;
                            if (v4795 || v4793)
                            {
                                break;
                            }
                            else
                            {
                                if (v4792 < 4096u)
                                {
                                    v2228 = v4792;
                                    v2229 = v4790;
                                    v2230 = v4668;
                                    v2231 = v4669;
                                    v2232 = v4670;
                                    v2233 = v4791;
                                    v2234 = v4752;
                                    v2235 = v4740;
                                    v2236 = v4751;
                                    v2237 = v4741;
                                    v2238 = v4675;
                                    v2239 = v4755;
                                    v2240 = v4753;
                                    v2241 = v4754;
                                    v2242 = v4733;
                                    v2243 = v4748;
                                    v2244 = v4750;
                                    v2245 = v2334;
                                    v2246 = v4746;
                                    v2247 = v4731;
                                    v2248 = v4739;
                                    v2249 = v4671;
                                    continue;
                                }
                                else
                                {
                                    return;
                                }
                            }
                        }
                        v4802 = v4790;
                        v4803 = v4668;
                        v4804 = v4669;
                        v4805 = v4670;
                        v4806 = v4791;
                        v4807 = v4752;
                        v4808 = v4740;
                        v4809 = v4751;
                        v4810 = v4741;
                        v4811 = v4675;
                        v4812 = v4755;
                        v4813 = v4753;
                        v4814 = v4754;
                        v4815 = v4746;
                        v4816 = v4731;
                        v4817 = v4739;
                        v4818 = v4671;
                    }
                    else
                    {
                        v4802 = v293;
                        v4803 = v294;
                        v4804 = v295;
                        v4805 = v299;
                        v4806 = v304;
                        v4807 = 0.0f;
                        v4808 = 0.0f;
                        v4809 = 0.0f;
                        v4810 = 0.0f;
                        v4811 = 0.0f;
                        v4812 = 0.0f;
                        v4813 = 0.0f;
                        v4814 = 0.0f;
                        v4815 = 0.0f;
                        v4816 = 0.0f;
                        v4817 = 0.0f;
                        v4818 = 0u;
                    }
                    bool v4819 = 0.0f < v4811;
                    bool v4820 = 0.0f < v4807;
                    if (v4820 && v4819)
                    {
                        float v4824 = 1.0f / v4807;
                        float v4825 = 0.5f - v91;
                        float v4826 = v4813 * v4824;
                        bool v4827 = v4813 == 0.0f;
                        float v4828 = v4827 ? 0.0f : v4826;
                        float v4829 = v4814 * v4824;
                        bool v4830 = v4814 == 0.0f;
                        float v4831 = v4830 ? 0.0f : v4829;
                        float v4832 = v4812 * v4824;
                        bool v4833 = v4812 == 0.0f;
                        float v4834 = v4833 ? 0.0f : v4832;
                        float v4835 = v4810 * v4824;
                        bool v4836 = v4810 == 0.0f;
                        float v4837 = v4836 ? 0.0f : v4835;
                        float v4838 = v4808 * v4824;
                        bool v4839 = v4808 == 0.0f;
                        float v4840 = v4839 ? 0.0f : v4838;
                        float v4841 = v4809 * v4824;
                        bool v4842 = v4809 == 0.0f;
                        float v4843 = v4842 ? 0.0f : v4841;
                        float v4845 = (-v1389) * v4837;
                        float4 v4846 = cb130[26u];
                        float4 v4850 = cb130[27u];
                        float4 v4854 = cb130[28u];
                        float4 v4858 = cb130[29u];
                        float v4863 = mad(v1407, v4843, mad(v1403, v4840, v4845));
                        float v4870 = 1.0f / v4811;
                        float v4871 = mad(v4854.w, v4834, (mad(v4850.w, v4831, (v4846.w * v4828))));
                        float v4872 = mad(v4854.x, v4834, (mad(v4850.x, v4831, (v4846.x * v4828))));
                        float v4873 = mad(v4854.y, v4834, (mad(v4850.y, v4831, (v4846.y * v4828))));
                        float v4874 = 0.5f - v90;
                        float v4876 = v4858.x + v4872;
                        float v4877 = v4858.y + v4873;
                        float v4878 = mad(v4807, v4870, v302);
                        float v4879 = 1.0f / (v4858.w + v4871);
                        float v4880 = v4876 * v4879;
                        bool v4881 = v4876 == 0.0f;
                        float v4882 = v4881 ? 0.0f : v4880;
                        float v4883 = v4877 * v4879;
                        bool v4884 = v4877 == 0.0f;
                        float v4885 = v4884 ? 0.0f : v4883;
                        float v4886 = v4807 * v4870;
                        bool v4887 = v4807 == 0.0f;
                        float v4888 = v4887 ? 0.0f : v4886;
                        float v4891 = mad(v4863, v4888, v300);
                        float v4892 = mad(mad(0.5f, v4882, v4874), v4888, v296);
                        float v4893 = mad(mad(-0.5f, v4885, v4825), v4888, v297);
                        v4895 = v4892;
                        v4896 = v4893;
                        v4897 = v4891;
                        v4898 = v4878;
                    }
                    else
                    {
                        v4895 = v296;
                        v4896 = v297;
                        v4897 = v300;
                        v4898 = v302;
                    }
                    bool v4899 = 0u == v4818;
                    bool v4900 = v1416 <= v112;
                    float v4901 = v4816 + v4803;
                    float v4902 = v4817 + v4804;
                    float v4903 = v4815 + v4805;
                    float v4904 = v4816 + v298;
                    float v4905 = v4817 + v301;
                    float v4906 = v4815 + v303;
                    bool v4907 = v4899 && v208;
                    bool v4908 = v4900 && v4907;
                    float v4911 = v4908 ? v4903 : v4805;
                    v4913 = v4802;
                    v4914 = (v4908 ? v4901 : v4803);
                    v4915 = (v4908 ? v4902 : v4804);
                    v4916 = v4895;
                    v4917 = v4896;
                    v4918 = v4904;
                    v4919 = v4911;
                    v4920 = v4897;
                    v4921 = v4905;
                    v4922 = v4898;
                    v4923 = v4906;
                    v4924 = v4806;
                    v4925 = v4807;
                    v4926 = v4808;
                    v4927 = v4809;
                    v4928 = v4810;
                    v4929 = v4811;
                    v4930 = v4812;
                    v4931 = v4813;
                    v4932 = v4814;
                }
                else
                {
                    v4913 = v293;
                    v4914 = v294;
                    v4915 = v295;
                    v4916 = v296;
                    v4917 = v297;
                    v4918 = v298;
                    v4919 = v299;
                    v4920 = v300;
                    v4921 = v301;
                    v4922 = v302;
                    v4923 = v303;
                    v4924 = v304;
                    v4925 = 0.0f;
                    v4926 = 0.0f;
                    v4927 = 0.0f;
                    v4928 = 0.0f;
                    v4929 = 0.0f;
                    v4930 = 0.0f;
                    v4931 = 0.0f;
                    v4932 = 0.0f;
                }
                float v4933 = max(0.0f, v1370);
                if (v1371 > v4933)
                {
                    float v4937 = v1371 - v4933;
                    float v4938 = v1371 * v200;
                    float v4939 = v1371 * v197;
                    float v4940 = v1371 * v201;
                    float v4941 = v1370 * v200;
                    float v4942 = v1370 * v197;
                    float v4943 = v1370 * v201;
                    float v4948 = viewAxis.y;
                    float2 v4956 = viewParams.xy;
                    float v4957 = v4956.x;
                    float v4958 = v4956.y;
                    bool v4960 = fixedStepCount != 0u;
                    float v4962 = invScale;
                    float v4963 = -viewAxis.x;
                    float v4966 = -viewAxis.z;
                    float v4968 = rayProjection * v4933;
                    float v4970 = rayProjection * v4937;
                    float v4971 = v4968 * v4962;
                    bool v4972 = v4968 == 0.0f;
                    float v4975 = min((rayProjection * v1371), v71);
                    float v4976 = mad((saturate((v4972 ? 0.0f : v4971))), v4958, 1.0f);
                    float v4978 = v4957 * log2(v4976);
                    bool v4979 = v4957 == 0.0f;
                    float4 v4981 = t2_10.SampleLevel(smp0, float3(v90, v91, (v4979 ? 0.0f : v4978)), 0.0f);
                    float v4982 = v4981.x;
                    float v4983 = v4981.y;
                    float v4984 = v4981.z;
                    if (v4960)
                    {
                        v5761 = float(fixedStepCount);
                    }
                    else
                    {
                        float v4987 = saturate((asfloat(0x3e4ccccdu) * v4968));
                        uint v4988 = v310 + 72u;
                        float v4991 = sqrt(v4987);
                        float v4992 = v379 * v125;
                        float v4993 = mad(asfloat(0x3e59999au), v376, (asfloat(0x3f372474u) * v377));
                        float v4994 = ceil((100.0f * v4970));
                        float v4995 = v4933 * v201;
                        float v4996 = v4933 * v197;
                        float v4997 = v4933 * v200;
                        float v5000 = v4992 * (mad(asfloat(0x3d93a92au), v378, v4993));
                        uint v5005 = t2_0.Load((min((v4988 + v317), 0x7fffffc0u)));
                        float v5008 = max(4.0f, min(v4994, mad(v4991, -20.0f, 32.0f)));
                        float v5012 = float(((v5005 >> 10u) & 0x3fu));
                        float v5014 = v5000 * (f16tof32((32736u & (v322 >> 17u))));
                        if (v393)
                        {
                            float v5430 = v4996 - v330;
                            float v5431 = v4995 - v329;
                            float v5432 = v4997 - v331;
                            float v5433 = mad(asfloat(0x3de38e39u), v4937, v4933);
                            float v5435 = mad(asfloat(0x3e638e39u), v4937, v4933);
                            float v5436 = -v330;
                            float v5437 = mad(v5433, v197, v5436);
                            float v5438 = mad(v5431, v5431, (v5430 * v5430));
                            float v5439 = -v329;
                            float v5440 = mad(v5433, v201, v5439);
                            float v5441 = -v331;
                            float v5442 = mad(v5433, v200, v5441);
                            float v5443 = mad(asfloat(0x3eaaaaabu), v4937, v4933);
                            float v5444 = v5437 * v5437;
                            float v5445 = mad(v5432, v5432, v5438);
                            float v5446 = mad(v5435, v201, v5439);
                            float v5447 = mad(v5435, v200, v5441);
                            float v5448 = mad(asfloat(0x3ee38e39u), v4937, v4933);
                            float v5449 = mad(v5440, v5440, v5444);
                            float v5450 = mad(v5435, v197, v5436);
                            float v5451 = f16tof32(v387);
                            float v5452 = v5445 * v5451;
                            float v5453 = v381 + v5445;
                            float v5454 = mad(v5443, v201, v5439);
                            float v5455 = mad(v5442, v5442, v5449);
                            float v5456 = mad(v5443, v197, v5436);
                            float v5457 = v5450 * v5450;
                            float v5460 = saturate((mad((-v5452), v5452, 1.0f)));
                            float v5462 = saturate((10000.0f * v5445));
                            float v5463 = v5455 * v5451;
                            float v5464 = v5456 * v5456;
                            float v5465 = mad(v5446, v5446, v5457);
                            float v5466 = 1.0f / v5453;
                            float v5467 = v5460 * v5460;
                            float v5470 = saturate((mad((-v5463), v5463, 1.0f)));
                            float v5471 = v381 + v5455;
                            float v5472 = mad(v5447, v5447, v5465);
                            float v5474 = saturate((10000.0f * v5455));
                            float v5475 = v5467 * v5462;
                            float v5476 = v5470 * v5470;
                            float v5477 = 1.0f / v5471;
                            float v5478 = mad(v5454, v5454, v5464);
                            float v5479 = mad(v5443, v200, v5441);
                            float v5480 = v381 * v5466;
                            bool v5481 = v381 == 0.0f;
                            float v5482 = v5481 ? 0.0f : v5480;
                            float v5483 = mad(v5476, v5474, v5475);
                            float v5484 = v5472 * v5451;
                            float v5485 = mad(v5448, v197, v5436);
                            float v5486 = mad(v5479, v5479, v5478);
                            float v5487 = v381 + v5472;
                            float v5488 = mad(v5448, v201, v5439);
                            float v5491 = saturate((mad((-v5484), v5484, 1.0f)));
                            float v5492 = v5485 * v5485;
                            float v5493 = mad(v381, v5477, v5482);
                            float v5494 = v5486 * v5451;
                            float v5495 = 1.0f / v5487;
                            float v5496 = v5491 * v5491;
                            float v5498 = saturate((10000.0f * v5472));
                            float v5499 = mad(v5488, v5488, v5492);
                            float v5500 = mad(v5448, v200, v5441);
                            float v5503 = saturate((mad((-v5494), v5494, 1.0f)));
                            float v5504 = v4943 - v329;
                            float v5505 = mad(v5496, v5498, v5483);
                            float v5506 = v4940 - v329;
                            float v5507 = mad(v5500, v5500, v5499);
                            float v5508 = v5503 * v5503;
                            float v5509 = v4939 - v330;
                            float v5510 = v4942 - v330;
                            float v5511 = mad(v381, v5495, v5493);
                            float v5512 = v4941 - v331;
                            float v5513 = v5509 * v5509;
                            float v5514 = v5510 * v5510;
                            float v5515 = v4938 - v331;
                            float v5516 = mad(asfloat(0x3f0e38e4u), v4937, v4933);
                            float v5517 = v381 + v5486;
                            float v5518 = mad(v5506, v5506, v5513);
                            float v5519 = mad(v5504, v5504, v5514);
                            float v5520 = v5507 * v5451;
                            float v5521 = mad(v5516, v197, v5436);
                            float v5523 = saturate((10000.0f * v5486));
                            float v5524 = mad(v5515, v5515, v5518);
                            float v5525 = mad(v5512, v5512, v5519);
                            float v5526 = mad(v5516, v201, v5439);
                            float v5527 = v5521 * v5521;
                            float v5528 = 1.0f / v5517;
                            float v5529 = mad(v5508, v5523, v5505);
                            float v5530 = v381 + v5507;
                            float v5533 = saturate((mad((-v5520), v5520, 1.0f)));
                            float v5534 = sqrt(v5525);
                            float v5535 = mad(v5516, v200, v5441);
                            float v5536 = mad(v5526, v5526, v5527);
                            float v5537 = mad(asfloat(0x3f2aaaabu), v4937, v4933);
                            float v5538 = v1371 - v1370;
                            float v5539 = sqrt(v5524);
                            float v5540 = mad(v381, v5528, v5511);
                            float v5541 = mad(v5535, v5535, v5536);
                            float v5542 = v5533 * v5533;
                            float v5543 = 1.0f / v5530;
                            float v5546 = v5541 * v5451;
                            float v5547 = mad(asfloat(0x3f471c72u), v4937, v4933);
                            float v5548 = v5539 + v5534;
                            float v5549 = mad(v5542, (saturate((10000.0f * v5507))), v5529);
                            float v5550 = mad(v5537, v197, v5436);
                            float v5551 = v381 + v5541;
                            float v5554 = saturate((mad((-v5546), v5546, 1.0f)));
                            float v5555 = 1.0f / v5548;
                            float v5556 = mad(v381, v5543, v5540);
                            float v5557 = v5550 * v5550;
                            float v5559 = saturate((10000.0f * v5541));
                            float v5560 = v5554 * v5554;
                            float v5561 = 1.0f / v5551;
                            float v5562 = mad(v5537, v201, v5439);
                            float v5563 = mad(v5537, v200, v5441);
                            float v5564 = mad(v5547, v201, v5439);
                            float v5565 = mad(v5560, v5559, v5549);
                            float v5567 = mad(v5562, v5562, v5557);
                            float v5568 = v5534 * v5555;
                            bool v5569 = v5534 == 0.0f;
                            float v5570 = v5569 ? 0.0f : v5568;
                            float v5571 = v5538 * v197;
                            // The 512-byte record and 0..12 bias put +16 at the cap only for a high-bit base.
                            uint v5575 = v310 >= 0x80000000u ? v322 : v325;
                            float v5576 = mad(v381, v5561, v5556);
                            float v5577 = mad(v5563, v5563, v5567);
                            float v5578 = v5538 * v201;
                            float v5579 = mad(v5571, v5570, v5510);
                            float v5580 = v5538 * v200;
                            float v5581 = mad(v5547, v197, v5436);
                            float v5582 = v5577 * v5451;
                            float v5583 = mad(v5578, v5570, v5504);
                            float v5584 = v5579 * v5579;
                            float v5585 = mad(v5580, v5570, v5512);
                            float v5586 = v5581 * v5581;
                            float v5588 = mad(v5547, v200, v5441);
                            float v5592 = saturate((mad((-v5582), v5582, 1.0f)));
                            float v5594 = 1.0f / (v381 + v5577);
                            float v5595 = mad(v5585, v5585, mad(v5583, v5583, v5584));
                            float v5596 = v5592 * v5592;
                            float v5597 = mad(v5588, v5588, mad(v5564, v5564, v5586));
                            float v5599 = saturate((10000.0f * v5577));
                            float v5601 = rsqrt((max(v5595, asfloat(0x00800000u))));
                            float v5602 = v4937 + v4933;
                            float v5603 = v5597 * v5451;
                            float v5604 = mad(v381, v5594, v5576);
                            float v5605 = mad(asfloat(0x3f638e39u), v4937, v4933);
                            float v5606 = mad(v5596, v5599, v5565);
                            float v5607 = v381 + v5597;
                            float v5610 = saturate((mad((-v5603), v5603, 1.0f)));
                            float v5611 = mad(v5605, v197, v5436);
                            float v5612 = v5579 * v5601;
                            float v5613 = v5583 * v5601;
                            float v5614 = mad(v5605, v201, v5439);
                            float v5615 = mad(v5602, v197, v5436);
                            float v5616 = v5611 * v5611;
                            float v5617 = v396 * v5612;
                            float v5618 = v5585 * v5601;
                            float v5619 = 1.0f / v5607;
                            float v5620 = v5610 * v5610;
                            float v5621 = mad(v5614, v5614, v5616);
                            float v5622 = mad(v395, v5613, v5617);
                            float v5623 = mad(v5605, v200, v5441);
                            float v5624 = mad(v5602, v201, v5439);
                            float v5625 = v5615 * v5615;
                            float v5626 = mad(v5602, v200, v5441);
                            float v5628 = saturate(mad(v397, v5618, v5622));
                            float v5629 = mad(v5623, v5623, v5621);
                            float v5631 = saturate((10000.0f * v5597));
                            float v5632 = mad(v5624, v5624, v5625);
                            float v5633 = mad(v381, v5619, v5604);
                            float v5637 = mad(f16tof32(v5575), v5628, (f16tof32((v5575 >> 16u))));
                            float v5638 = saturate(v5637);
                            float v5639 = v5629 * v5451;
                            float v5640 = mad(v5620, v5631, v5606);
                            float v5641 = v381 + v5629;
                            float v5642 = mad(v5626, v5626, v5632);
                            float v5643 = v5638 * v5638;
                            float v5645 = mad(v5638, (-v5638), v5638);
                            float v5647 = saturate((10000.0f * v5629));
                            float v5648 = 1.0f / v5641;
                            float v5651 = saturate((mad((-v5639), v5639, 1.0f)));
                            float v5655 = v5642 * v5451;
                            float v5656 = v5651 * v5651;
                            float v5657 = mad((v5643 * v5643), mad(-2.0f, v5643, 3.0f), v5645);
                            float v5658 = 1.0f / (v381 + v5642);
                            float v5659 = mad(v381, v5648, v5633);
                            float v5662 = saturate((mad((-v5655), v5655, 1.0f)));
                            float v5664 = v5657 * v5638;
                            float v5669 = v5664 * v5664;
                            float v5672 = mad((v5662 * v5662), (saturate((10000.0f * v5642))), mad(v5656, v5647, v5640));
                            float v5674 = ((asfloat(0x3c23d70bu) * v359) * v5014) * mad(v381, v5658, v5659);
                            float v5675 = max(asfloat(0x3a83126fu), (v5669 * v5669));
                            v5677 = v5675;
                            v5678 = v5672;
                            v5679 = v5674;
                            float v5680 = v5679 * v5678;
                            float v5681 = v5680 * v5677;
                            v5683 = v5681;
                        }
                        else
                        {
                            if (v367)
                            {
                                if (v366 == 2u)
                                {
                                    float v5237 = v382 * 0.5f;
                                    float v5239 = mad(v5237, (-v395), v329);
                                    float v5241 = mad(v5237, (-v396), v330);
                                    float v5243 = mad((-v397), v5237, v331);
                                    v5245 = 0u;
                                    v5246 = 0.0f;
                                    v5247 = 0.0f;
                                    // The segment direction and its squared length are fixed for the walk.
                                    float v5249 = asfloat(0x3de38e39u) * v4937;
                                    float v5250 = v396 * v382;
                                    float v5251 = v395 * v382;
                                    float v5252 = v397 * v382;
                                    float v5266 = mad(v5252, v5252, (mad(v5251, v5251, (v5250 * v5250))));
                                    float v5267 = 1.0f / v5266;
                                    [loop] while (true)
                                    {
                                        float v5248 = float(int(v5245));
                                        uint v5253 = v5245 + 1u;
                                        float v5254 = mad(v5249, v5248, v4933);
                                        float v5255 = -v5241;
                                        float v5257 = -v5239;
                                        float v5259 = -v5243;
                                        float v5262 = mad(mad(v5254, v201, v5257), v5251, (mad(v5254, v197, v5255) * v5250));
                                        float v5263 = mad(mad(v5254, v200, v5259), v5252, v5262);
                                        float v5268 = v5263 * v5267;
                                        bool v5269 = v5263 == 0.0f;
                                        float v5271 = saturate((v5269 ? 0.0f : v5268));
                                        float v5275 = mad(v5271, v5250, v5241) - v330;
                                        float v5276 = mad(v5271, v5251, v5239) - v329;
                                        float v5277 = mad(v5271, v5252, v5243) - v331;
                                        float v5280 = mad(v5277, v5277, (mad(v5276, v5276, (v5275 * v5275))));
                                        float v5281 = 1.0f / v5280;
                                        float v5282 = f16tof32(v387);
                                        float v5283 = v5280 * v5282;
                                        float v5285 = saturate((10000.0f * v5280));
                                        float v5288 = saturate((mad((-v5283), v5283, 1.0f)));
                                        float v5289 = mad(v381, v5281, v5246);
                                        uint v5292 = v5245 + 2u;
                                        float v5293 = mad(v5249, float(int(v5253)), v4933);
                                        float v5294 = mad((v5288 * v5288), v5285, v5247);
                                        float v5299 = mad(mad(v5293, v201, v5257), v5251, (mad(v5293, v197, v5255) * v5250));
                                        float v5300 = mad(mad(v5293, v200, v5259), v5252, v5299);
                                        float v5301 = v5300 * v5267;
                                        bool v5302 = v5300 == 0.0f;
                                        float v5304 = saturate((v5302 ? 0.0f : v5301));
                                        float v5308 = mad(v5304, v5250, v5241) - v330;
                                        float v5309 = mad(v5304, v5251, v5239) - v329;
                                        float v5310 = mad(v5304, v5252, v5243) - v331;
                                        float v5313 = mad(v5310, v5310, (mad(v5309, v5309, (v5308 * v5308))));
                                        float v5315 = v5313 * v5282;
                                        float v5317 = saturate((10000.0f * v5313));
                                        float v5320 = saturate((mad((-v5315), v5315, 1.0f)));
                                        float v5321 = mad(v381, (1.0f / v5313), v5289);
                                        uint v5324 = v5245 + 3u;
                                        float v5325 = mad(v5249, float(int(v5292)), v4933);
                                        float v5326 = mad((v5320 * v5320), v5317, v5294);
                                        float v5331 = mad(mad(v5325, v201, v5257), v5251, (mad(v5325, v197, v5255) * v5250));
                                        float v5332 = mad(mad(v5325, v200, v5259), v5252, v5331);
                                        float v5333 = v5332 * v5267;
                                        bool v5334 = v5332 == 0.0f;
                                        float v5336 = saturate((v5334 ? 0.0f : v5333));
                                        float v5340 = mad(v5336, v5250, v5241) - v330;
                                        float v5341 = mad(v5336, v5251, v5239) - v329;
                                        float v5342 = mad(v5336, v5252, v5243) - v331;
                                        float v5345 = mad(v5342, v5342, (mad(v5341, v5341, (v5340 * v5340))));
                                        float v5347 = v5345 * v5282;
                                        float v5349 = saturate((10000.0f * v5345));
                                        float v5352 = saturate((mad((-v5347), v5347, 1.0f)));
                                        float v5353 = mad(v381, (1.0f / v5345), v5321);
                                        uint v5356 = v5245 + 4u;
                                        uint v5357 = v5245 + 5u;
                                        float v5358 = mad(v5249, float(int(v5324)), v4933);
                                        float v5359 = mad((v5352 * v5352), v5349, v5326);
                                        bool v5360 = v5357 == 10u;
                                        float v5365 = mad(mad(v5358, v201, v5257), v5251, (mad(v5358, v197, v5255) * v5250));
                                        float v5366 = mad(mad(v5358, v200, v5259), v5252, v5365);
                                        float v5367 = v5366 * v5267;
                                        bool v5368 = v5366 == 0.0f;
                                        float v5370 = saturate((v5368 ? 0.0f : v5367));
                                        float v5374 = mad(v5370, v5250, v5241) - v330;
                                        float v5375 = mad(v5370, v5251, v5239) - v329;
                                        float v5376 = mad(v5370, v5252, v5243) - v331;
                                        float v5379 = mad(v5376, v5376, (mad(v5375, v5375, (v5374 * v5374))));
                                        float v5381 = v5379 * v5282;
                                        float v5386 = saturate((mad((-v5381), v5381, 1.0f)));
                                        float v5387 = mad(v381, (1.0f / v5379), v5353);
                                        float v5390 = mad(v5249, float(int(v5356)), v4933);
                                        float v5391 = mad((v5386 * v5386), (saturate((10000.0f * v5379))), v5359);
                                        float v5396 = mad(mad(v5390, v201, v5257), v5251, (mad(v5390, v197, v5255) * v5250));
                                        float v5397 = mad(mad(v5390, v200, v5259), v5252, v5396);
                                        float v5398 = v5397 * v5267;
                                        bool v5399 = v5397 == 0.0f;
                                        float v5401 = saturate((v5399 ? 0.0f : v5398));
                                        float v5405 = mad(v5401, v5251, v5239) - v329;
                                        float v5406 = mad(v5401, v5250, v5241) - v330;
                                        float v5407 = mad(v5401, v5252, v5243) - v331;
                                        float v5410 = mad(v5407, v5407, (mad(v5405, v5405, (v5406 * v5406))));
                                        float v5411 = v5410 * v5282;
                                        float v5417 = saturate((mad((-v5411), v5411, 1.0f)));
                                        v5419 = mad(v381, (1.0f / v5410), v5387);
                                        v5420 = mad((v5417 * v5417), (saturate((10000.0f * v5410))), v5391);
                                        if (v5360)
                                        {
                                            break;
                                        }
                                        else
                                        {
                                            v5245 = v5357;
                                            v5246 = v5419;
                                            v5247 = v5420;
                                            continue;
                                        }
                                    }
                                    float v5424 = ((asfloat(0x3c23d70bu) * v359) * v5014) * v5419;
                                    v5426 = v5424;
                                    v5427 = v5420;
                                    float v5428 = v5426 * v5427;
                                    v5683 = v5428;
                                }
                                else
                                {
                                    float v5198 = v4937 * v197;
                                    float v5199 = v4937 * v201;
                                    float v5201 = v4937 * v200;
                                    float v5208 = mad(v5201, v5201, (mad(v5199, v5199, (v5198 * v5198))));
                                    float v5209 = mad((v331 - v4997), v5201, (mad((v329 - v4995), v5199, ((v330 - v4996) * v5198))));
                                    float v5211 = v5209 * (1.0f / v5208);
                                    bool v5212 = v5209 == 0.0f;
                                    float v5214 = saturate((v5212 ? 0.0f : v5211));
                                    float v5218 = mad(v5214, v5198, v4996) - v330;
                                    float v5219 = mad(v5214, v5199, v4995) - v329;
                                    float v5220 = mad(v5214, v5201, v4997) - v331;
                                    float v5223 = mad(v5220, v5220, (mad(v5219, v5219, (v5218 * v5218))));
                                    float v5226 = v5223 * f16tof32(v387);
                                    float v5231 = saturate((mad((-v5226), v5226, 1.0f)));
                                    float v5232 = (1.0f / v5223) * v5014;
                                    bool v5233 = v5014 == 0.0f;
                                    v5677 = (saturate((10000.0f * v5223)));
                                    v5678 = (v5233 ? 0.0f : v5232);
                                    v5679 = (v5231 * v5231);
                                    float v5680 = v5679 * v5678;
                                    float v5681 = v5680 * v5677;
                                    v5683 = v5681;
                                }
                            }
                            else
                            {
                                float v5017 = v4996 - v330;
                                float v5018 = v4995 - v329;
                                float v5019 = v4997 - v331;
                                float v5020 = mad(asfloat(0x3de38e39u), v4937, v4933);
                                float v5022 = mad(asfloat(0x3e638e39u), v4937, v4933);
                                float v5023 = -v330;
                                float v5024 = mad(v5020, v197, v5023);
                                float v5025 = mad(v5018, v5018, (v5017 * v5017));
                                float v5026 = -v329;
                                float v5027 = mad(v5020, v201, v5026);
                                float v5028 = -v331;
                                float v5029 = mad(v5020, v200, v5028);
                                float v5030 = mad(v5022, v197, v5023);
                                float v5031 = v5024 * v5024;
                                float v5032 = mad(v5019, v5019, v5025);
                                float v5033 = mad(v5022, v201, v5026);
                                float v5034 = mad(asfloat(0x3eaaaaabu), v4937, v4933);
                                float v5035 = mad(asfloat(0x3ee38e39u), v4937, v4933);
                                float v5036 = mad(v5027, v5027, v5031);
                                float v5037 = mad(v5022, v200, v5028);
                                float v5038 = v5030 * v5030;
                                float v5039 = f16tof32(v387);
                                float v5040 = v5032 * v5039;
                                float v5041 = mad(v5034, v197, v5023);
                                float v5042 = mad(v5029, v5029, v5036);
                                float v5043 = 1.0f / v5032;
                                float v5044 = mad(v5033, v5033, v5038);
                                float v5047 = saturate((mad((-v5040), v5040, 1.0f)));
                                float v5049 = saturate((10000.0f * v5032));
                                float v5050 = v5042 * v5039;
                                float v5051 = mad(v5034, v201, v5026);
                                float v5052 = mad(v5037, v5037, v5044);
                                float v5053 = v5047 * v5047;
                                float v5054 = v5041 * v5041;
                                float v5057 = saturate((mad((-v5050), v5050, 1.0f)));
                                float v5058 = 1.0f / v5042;
                                float v5060 = saturate((10000.0f * v5042));
                                float v5061 = v5053 * v5049;
                                float v5062 = v5052 * v5039;
                                float v5063 = v5057 * v5057;
                                float v5064 = v381 * v5043;
                                bool v5065 = v381 == 0.0f;
                                float v5066 = v5065 ? 0.0f : v5064;
                                float v5067 = mad(v5051, v5051, v5054);
                                float v5068 = mad(v5035, v197, v5023);
                                float v5069 = mad(v5034, v200, v5028);
                                float v5072 = saturate((mad((-v5062), v5062, 1.0f)));
                                float v5073 = mad(v5063, v5060, v5061);
                                float v5074 = mad(v381, v5058, v5066);
                                float v5075 = mad(v5069, v5069, v5067);
                                float v5076 = v5072 * v5072;
                                float v5078 = saturate((10000.0f * v5052));
                                float v5079 = mad(v5035, v201, v5026);
                                float v5080 = v5068 * v5068;
                                float v5081 = mad(asfloat(0x3f0e38e4u), v4937, v4933);
                                float v5082 = mad(v5035, v200, v5028);
                                float v5083 = mad(v5076, v5078, v5073);
                                float v5084 = 1.0f / v5052;
                                float v5086 = mad(v5081, v197, v5023);
                                float v5087 = v5075 * v5039;
                                float v5088 = mad(v5081, v201, v5026);
                                float v5089 = mad(v5082, v5082, mad(v5079, v5079, v5080));
                                float v5090 = v5086 * v5086;
                                float v5093 = saturate((mad((-v5087), v5087, 1.0f)));
                                float v5094 = 1.0f / v5075;
                                float v5095 = mad(v5081, v200, v5028);
                                float v5096 = v5089 * v5039;
                                float v5097 = mad(v5088, v5088, v5090);
                                float v5098 = mad(v381, v5084, v5074);
                                float v5099 = v5093 * v5093;
                                float v5101 = saturate((10000.0f * v5075));
                                float v5104 = saturate((mad((-v5096), v5096, 1.0f)));
                                float v5105 = mad(v5095, v5095, v5097);
                                float v5106 = mad(asfloat(0x3f2aaaabu), v4937, v4933);
                                float v5108 = saturate((10000.0f * v5089));
                                float v5109 = mad(v5099, v5101, v5083);
                                float v5110 = v5104 * v5104;
                                float v5111 = mad(v381, v5094, v5098);
                                float v5112 = mad(v5106, v197, v5023);
                                float v5113 = v5105 * v5039;
                                float v5114 = 1.0f / v5089;
                                float v5115 = mad(v5110, v5108, v5109);
                                float v5116 = mad(v5106, v201, v5026);
                                float v5120 = saturate((mad((-v5113), v5113, 1.0f)));
                                float v5121 = 1.0f / v5105;
                                float v5123 = saturate((10000.0f * v5105));
                                float v5124 = mad(v5116, v5116, (v5112 * v5112));
                                float v5126 = mad(asfloat(0x3f471c72u), v4937, v4933);
                                float v5127 = mad(v381, v5114, v5111);
                                float v5128 = mad(v5106, v200, v5028);
                                float v5129 = mad((v5120 * v5120), v5123, v5115);
                                float v5130 = mad(v5126, v197, v5023);
                                float v5131 = mad(v5128, v5128, v5124);
                                float v5132 = mad(v5126, v201, v5026);
                                float v5133 = mad(v381, v5121, v5127);
                                float v5134 = mad(asfloat(0x3f638e39u), v4937, v4933);
                                float v5135 = v5130 * v5130;
                                float v5136 = v5131 * v5039;
                                float v5137 = v4937 + v4933;
                                float v5138 = mad(v5126, v200, v5028);
                                float v5139 = mad(v5134, v197, v5023);
                                float v5140 = mad(v5132, v5132, v5135);
                                float v5143 = saturate((mad((-v5136), v5136, 1.0f)));
                                float v5144 = mad(v5134, v201, v5026);
                                float v5145 = 1.0f / v5131;
                                float v5147 = saturate((10000.0f * v5131));
                                float v5148 = mad(v5138, v5138, v5140);
                                float v5149 = v5139 * v5139;
                                float v5150 = mad(v5137, v197, v5023);
                                float v5151 = v5143 * v5143;
                                float v5152 = mad(v5134, v200, v5028);
                                float v5153 = v5148 * v5039;
                                float v5154 = mad(v5144, v5144, v5149);
                                float v5155 = mad(v5137, v201, v5026);
                                float v5156 = v5150 * v5150;
                                float v5157 = mad(v5151, v5147, v5129);
                                float v5160 = saturate((mad((-v5153), v5153, 1.0f)));
                                float v5161 = mad(v5152, v5152, v5154);
                                float v5162 = mad(v5137, v200, v5028);
                                float v5164 = 1.0f / v5148;
                                float v5165 = mad(v381, v5145, v5133);
                                float v5166 = v5161 * v5039;
                                float v5170 = mad(v5162, v5162, mad(v5155, v5155, v5156));
                                float v5171 = 1.0f / v5161;
                                float v5174 = saturate((mad((-v5166), v5166, 1.0f)));
                                float v5175 = mad((v5160 * v5160), (saturate((10000.0f * v5148))), v5157);
                                float v5177 = v5170 * v5039;
                                float v5178 = 1.0f / v5170;
                                float v5182 = mad(v381, v5171, mad(v381, v5164, v5165));
                                float v5185 = saturate((mad((-v5177), v5177, 1.0f)));
                                float v5187 = mad((v5174 * v5174), (saturate((10000.0f * v5161))), v5175);
                                float v5193 = mad((v5185 * v5185), (saturate((10000.0f * v5170))), v5187);
                                float v5194 = ((asfloat(0x3c23d70bu) * v359) * v5014) * mad(v381, v5178, v5182);
                                v5426 = v5194;
                                v5427 = v5193;
                                float v5428 = v5426 * v5427;
                                v5683 = v5428;
                            }
                        }
                        float v5684 = v330 - v4996;
                        float v5685 = v330 - v4939;
                        float v5686 = v329 - v4995;
                        float v5687 = v329 - v4940;
                        float v5688 = v331 - v4997;
                        float v5691 = v331 - v4938;
                        float v5693 = v5683 * f16tof32(v390);
                        float v5696 = mad(v5688, v5688, mad(v5686, v5686, (v5684 * v5684)));
                        float v5697 = mad(v5691, v5691, mad(v5687, v5687, (v5685 * v5685)));
                        float v5699 = rsqrt((max(v5696, asfloat(0x00800000u))));
                        float v5701 = rsqrt((max(v5697, asfloat(0x00800000u))));
                        float v5704 = v5699 * v5688;
                        float v5708 = v5701 * v5691;
                        float v5710 = mad((v5699 * v5686), v201, ((v5699 * v5684) * v197));
                        float v5711 = asfloat(0xbfb8aa3bu) * v125;
                        float v5712 = mad((v5701 * v5687), v201, ((v5701 * v5685) * v197));
                        float v5715 = max(max(v4918, v4921), v4923);
                        float v5719 = max((abs(mad(v5704, v200, v5710))), (abs(mad(v5708, v200, v5712))));
                        float v5721 = mad(v5719, asfloat(0xbfcccccdu), asfloat(0x3fd1eb86u));
                        float v5726 = exp2((v5711 * (max(0.0f, (v4975 - v4968)))));
                        float v5732 = asfloat(0x3ceaaef8u) * (1.0f / (exp2((1.5f * log2(v5721)))));
                        float v5736 = v5715 + (max(asfloat(0x38d1b717u), v207));
                        float v5737 = ((1.0f - v5726) * (v5693 * v5732)) * invDepth;
                        float v5743 = max((max((v5737 * v4982), (v5737 * v4983))), (v5737 * v4984));
                        float v5744 = v5743 * (1.0f / v5736);
                        bool v5745 = v5743 == 0.0f;
                        float v5747 = saturate((v5745 ? 0.0f : v5744));
                        float v5750 = (v5747 * v5747) * mad(-2.0f, v5747, 3.0f);
                        float v5755 = ((asfloat(0x3d020821u) * v5008) * v5012) * (sqrt(sqrt(v5750)));
                        v5761 = (max(2.0f, round(v5755)));
                    }
                    if (v393)
                    {
                        float v5764 = v4942 - v330;
                        float v5765 = v4939 - v330;
                        float v5766 = v4943 - v329;
                        float v5767 = v4940 - v329;
                        float v5768 = v4941 - v331;
                        float v5771 = v4938 - v331;
                        float v5774 = mad(v5768, v5768, (mad(v5766, v5766, (v5764 * v5764))));
                        float v5775 = mad(v5771, v5771, (mad(v5767, v5767, (v5765 * v5765))));
                        float v5776 = sqrt(v5774);
                        float v5779 = 1.0f / (sqrt(v5775) + v5776);
                        float v5780 = v5776 * v5779;
                        bool v5781 = v5776 == 0.0f;
                        float v5783 = mad(v5776, v5779, (v5781 ? 0.0f : v5780));
                        float v5785 = mad(saturate(v5783), asfloat(0xbf4ccccdu), asfloat(0x3f4ccccdu));
                        v5787 = v5785;
                    }
                    else
                    {
                        v5787 = 0.0f;
                    }
                    bool v5788 = 0.0f < v5761;
                    bool v5789 = v4968 < v4975;
                    if (v5789 && v5788)
                    {
                        v5795 = 0u;
                        v5796 = v4913;
                        v5797 = v4914;
                        v5798 = v4915;
                        v5799 = v4919;
                        v5800 = v4924;
                        v5801 = v4925;
                        v5802 = v4926;
                        v5803 = v4927;
                        v5804 = v4928;
                        v5805 = v4929;
                        v5806 = v4930;
                        v5807 = v4931;
                        v5808 = v4932;
                        v5809 = 0.0f;
                        v5810 = 0.0f;
                        v5811 = 0.0f;
                        v5812 = 0u;
                        v5813 = v4982;
                        v5814 = v4983;
                        v5815 = v4984;
                        v5816 = v4968;
                        // Set up the step distribution once per nonempty interval.
                        float v5818 = 1.0f / v5761;
                        bool v5820 = 0.0f < v5787;
                        float v5828 = 1.0f - (sqrt(abs(v5787)));
                        float v5829 = 1.0f / v5828;
                        float v5830 = v5820 ? v5829 : v5828;
                        [loop] while (true)
                        {
                            // March the second interval with its own accumulation order.
                            float v5817 = float(int(v5795));
                            float v5819 = v4975 - v5816;
                            float v5821 = 1.0f + v5817;
                            float v5824 = v5821 * v5818;
                            bool v5825 = v5821 == 0.0f;
                            float v5827 = saturate((v5825 ? 0.0f : v5824));
                            bool v5832 = 1.0f > v5827;
                            float v5834 = 1.0f / (mad(v5830, (1.0f - v5827), v5827));
                            float v5835 = v5817 * v5818;
                            bool v5836 = v5817 == 0.0f;
                            float v5838 = saturate((v5836 ? 0.0f : v5835));
                            float v5839 = v5827 * v5834;
                            bool v5840 = v5827 == 0.0f;
                            float v5841 = v5840 ? 0.0f : v5839;
                            float v5843 = saturate((v5832 ? v5841 : 1.0f));
                            bool v5846 = 1.0f > v5838;
                            float v5851 = 1.0f / (mad(v5830, (1.0f - v5838), v5838));
                            float v5852 = v5838 * v5851;
                            bool v5853 = v5838 == 0.0f;
                            float v5854 = v5853 ? 0.0f : v5852;
                            float v5856 = (cb128[145u]).z;
                            float2 v5858 = viewParams.zw;
                            float v5859 = v5858.x;
                            float v5860 = v5858.y;
                            float4 v5861 = cb129[14u];
                            float v5863 = v5861.y;
                            float v5864 = v5861.z;
                            float4 v5865 = cb130[12u];
                            float4 v5869 = cb129[11u];
                            float v5870 = v5869.y;
                            float v5871 = v5869.z;
                            float v5872 = v5869.w;
                            float4 v5873 = cb129[12u];
                            float v5874 = v5873.x;
                            float v5877 = v5843 - (saturate((v5846 ? v5854 : 1.0f)));
                            float v5880 = saturate((v5861.x * v5816));
                            float v5881 = min((v5877 * v4970), v5819);
                            float v5882 = mad(v5881, v212, v5816);
                            float v5884 = mad(v5882, v171, (-v5865.y));
                            float v5886 = mad(v5882, v184, (-v5865.x));
                            float v5888 = mad(v5882, v185, (-v5865.z));
                            float v5889 = v5882 * v184;
                            float v5890 = v5884 - v5860;
                            float v5891 = v5886 - v5859;
                            float v5892 = v5856 + v5888;
                            float v5896 = mad(v5892, v5892, (mad(v5891, v5891, (v5890 * v5890))));
                            float v5897 = v5872 * (v5871 - v5880);
                            float v5898 = v5882 * v185;
                            float v5899 = v5882 * v171;
                            float v5900 = sqrt(v5896);
                            float v5901 = v5881 + v5816;
                            float v5905 = v5900 - v5856;
                            bool v5906 = v5871 > v5880;
                            float v5908 = v5871 * v5880;
                            float v5910 = v5908 * (1.0f / (v5897 + v5880));
                            bool v5911 = v5908 == 0.0f;
                            float v5912 = v5911 ? 0.0f : v5910;
                            float v5917 = 1.0f / ((asfloat(0x3f800008u) - v5880) - v5897);
                            float v5919 = mad(((-1.0f + v5880) * (1.0f - v5871)), v5917, 1.0f);
                            float v5922 = saturate((asfloat(0x3983126fu) * v5905));
                            float v5926 = saturate(mad(v5900, v5863, v5864));
                            float v5927 = saturate((v5906 ? v5912 : v5919));
                            float v5928 = exp2((log2(v5922) * 0.5f));
                            float4 v5929 = t2_6.SampleLevel(smp1, float2(v5928, 0.375f), 0.0f);
                            float4 v5933 = t2_6.SampleLevel(smp1, float2(v5928, 0.625f), 0.0f);
                            float4 v5939 = cb128[72u];
                            float v5941 = v5939.y;
                            float v5948 = (mad((v5873.y - v5874), v5926, v5874)) * (mad((v5870 + -1.0f), v5927, 1.0f));
                            float v5949 = v5929.z * v5948;
                            float v5950 = v5929.y * v5948;
                            float v5951 = v5929.x * v5948;
                            float v5952 = v5933.z * v5948;
                            float v5954 = max(max(v5951, v5950), v5949);
                            float v5955 = v5933.y * v5948;
                            float v5956 = v5933.x * v5948;
                            float v5957 = v5939.x * v5954;
                            if (phaseScale > v5888)
                            {
                                float4 v5963 = cb128[164u];
                                float v5968 = ((cb128[123u]).w) * (saturate(mad(v5882, v5963.x, v5963.y)));
                                if (0.0f < v5968)
                                {
                                    float4 v5972 = cb128[127u];
                                    float v5977 = (cb128[165u]).z;
                                    float v5979 = mad(v5977, v5884, v5972.y);
                                    float v5980 = mad(v5977, v5888, v5972.z);
                                    float4 v5981 = t2_8.SampleLevel(smp2, float3(mad(v5977, v5886, v5972.x), v5979, v5980), 0.0f);
                                    v5989 = ((-0.5f + v5981.x) * v5968);
                                    v5990 = ((-0.5f + v5981.y) * v5968);
                                }
                                else
                                {
                                    v5989 = 0.0f;
                                    v5990 = 0.0f;
                                }
                                float v5991 = v5990 + v5884;
                                float v5992 = v5989 + v5886;
                                float v5994 = (-v5888) - v5989;
                                float4 v5995 = cb128[33u];
                                float4 v5998 = cb128[34u];
                                float v6006 = mad((-v5995.y), v5991, (1.0f - v5998.y));
                                float4 v6007 = t2_9.SampleLevel(smp3, float2(mad(v5995.x, v5992, v5998.x), v6006), 0.0f);
                                float v6012 = v5994 + v6007.x;
                                float v6013 = v6012 * invRange;
                                bool v6014 = v6012 == 0.0f;
                                float v6017 = (saturate((v6014 ? 0.0f : v6013))) * v6007.z;
                                if (0.0f < v6017)
                                {
                                    float4 v6021 = cb128[45u];
                                    float4 v6024 = cb128[51u];
                                    float4 v6028 = cb128[57u];
                                    float v6032 = v6024.x * v6017;
                                    float v6033 = v6024.y * v6017;
                                    float v6034 = v6024.z * v6017;
                                    float v6035 = mad(v6028.x, v6017, v5956);
                                    float v6036 = mad(v6028.y, v6017, v5955);
                                    float v6039 = max(max(v6032, v6033), v6034);
                                    float v6040 = v6021.x * v6039;
                                    float v6041 = v6021.y * v6039;
                                    v6043 = mad(v6028.z, v6017, v5952);
                                    v6044 = v6036;
                                    v6045 = v6035;
                                    v6046 = v6032;
                                    v6047 = v6033;
                                    v6048 = v6034;
                                    v6049 = v6040;
                                    v6050 = v6041;
                                    v6051 = v6039;
                                }
                                else
                                {
                                    v6043 = v5952;
                                    v6044 = v5955;
                                    v6045 = v5956;
                                    v6046 = 0.0f;
                                    v6047 = 0.0f;
                                    v6048 = 0.0f;
                                    v6049 = 0.0f;
                                    v6050 = 0.0f;
                                    v6051 = 0.0f;
                                }
                            }
                            else
                            {
                                v6043 = v5952;
                                v6044 = v5955;
                                v6045 = v5956;
                                v6046 = 0.0f;
                                v6047 = 0.0f;
                                v6048 = 0.0f;
                                v6049 = 0.0f;
                                v6050 = 0.0f;
                                v6051 = 0.0f;
                            }
                            float v6052 = v5882 - v61;
                            float v6053 = v6051 + v5954;
                            float v6054 = mad(v5941, v6051, v5957);
                            float v6055 = v6052 * v213;
                            bool v6056 = v6052 == 0.0f;
                            float v6058 = saturate((v6056 ? 0.0f : v6055));
                            float4 v6064 = cb128[32u];
                            float v6065 = v6064.x;
                            float v6066 = v6064.y;
                            float v6067 = v6064.z;
                            float v6069 = v6064.w * v6051;
                            if (asfloat(0x3f800001u) > v6058)
                            {
                                uint v6074 = uint((32.0f * v6058));
                                uint v6077 = (v6074 << 2u) + (v6074 << 1u);
                                uint4 v6079 = t2_7.Load(int4(v97, v98, (5u + v6077), 0u));
                                uint v6081 = WaveActiveBitOr(v6079.x);
                                if (v6081 == 0u)
                                {
                                    v6560 = v6043;
                                    v6561 = v6044;
                                    v6562 = v6045;
                                    v6563 = v5949;
                                    v6564 = v5950;
                                    v6565 = v5951;
                                    v6566 = v6054;
                                    v6567 = v6046;
                                    v6568 = v6047;
                                    v6569 = v6048;
                                    v6570 = 0.0f;
                                    v6571 = 0.0f;
                                    v6572 = 0.0f;
                                    v6573 = v6049;
                                    v6574 = v6050;
                                    v6575 = v6069;
                                    v6576 = v6053;
                                    v6577 = 0.0f;
                                }
                                else
                                {
                                    uint v6085 = firstbitlow(v6081);
                                    uint v6086 = 31u - fbh_msb(v6081);
                                    if (v6085 > v6086)
                                    {
                                        v6560 = v6043;
                                        v6561 = v6044;
                                        v6562 = v6045;
                                        v6563 = v5949;
                                        v6564 = v5950;
                                        v6565 = v5951;
                                        v6566 = v6054;
                                        v6567 = v6046;
                                        v6568 = v6047;
                                        v6569 = v6048;
                                        v6570 = 0.0f;
                                        v6571 = 0.0f;
                                        v6572 = 0.0f;
                                        v6573 = v6049;
                                        v6574 = v6050;
                                        v6575 = v6069;
                                        v6576 = v6053;
                                        v6577 = 0.0f;
                                    }
                                    else
                                    {
                                        v6090 = 0u;
                                        v6091 = v6043;
                                        v6092 = v6044;
                                        v6093 = v6045;
                                        v6094 = v5949;
                                        v6095 = v5950;
                                        v6096 = v5951;
                                        v6097 = v6054;
                                        v6098 = v6046;
                                        v6099 = v6047;
                                        v6100 = v6048;
                                        v6101 = 0.0f;
                                        v6102 = 0.0f;
                                        v6103 = 0.0f;
                                        v6104 = v6049;
                                        v6105 = v6050;
                                        v6106 = v6069;
                                        v6107 = v6053;
                                        v6108 = v6085;
                                        v6109 = 0.0f;
                                        [loop] while (true)
                                        {
                                            uint4 v6111 = t2_7.Load(int4(v97, v98, (v6108 + v6077), 0u));
                                            uint v6113 = WaveActiveBitOr(v6111.x);
                                            if (v6113 == 0u)
                                            {
                                                v6532 = v6091;
                                                v6533 = v6092;
                                                v6534 = v6093;
                                                v6535 = v6094;
                                                v6536 = v6095;
                                                v6537 = v6096;
                                                v6538 = v6097;
                                                v6539 = v6098;
                                                v6540 = v6099;
                                                v6541 = v6100;
                                                v6542 = v6101;
                                                v6543 = v6102;
                                                v6544 = v6103;
                                                v6545 = v6104;
                                                v6546 = v6105;
                                                v6547 = v6106;
                                                v6548 = v6107;
                                                v6549 = v6109;
                                            }
                                            else
                                            {
                                                v6117 = 0u;
                                                v6118 = v6091;
                                                v6119 = v6092;
                                                v6120 = v6093;
                                                v6121 = v6094;
                                                v6122 = v6095;
                                                v6123 = v6096;
                                                v6124 = v6097;
                                                v6125 = v6098;
                                                v6126 = v6099;
                                                v6127 = v6100;
                                                v6128 = v6101;
                                                v6129 = v6102;
                                                v6130 = v6103;
                                                v6131 = v6104;
                                                v6132 = v6105;
                                                v6133 = v6106;
                                                v6134 = v6107;
                                                v6135 = v6113;
                                                v6136 = v6109;
                                                [loop] while (true)
                                                {
                                                    // Repeat the wave traversal for the second interval.
                                                    uint v6138 = firstbitlow(v6135);
                                                    uint v6139 = v6138 + (v6108 << 5u);
                                                    uint v6142 = v6139 * 9u;
                                                    // Nine rows per local light. Keep these reads inside the set-bit walk.
                                                    uint lightBase = v52 + (v6142 << 4u);
                                                    uint4 positionAndFlags = lightRow(v55, lightBase + 32u);
                                                    float3 delta = float3(v5889, v5899, v5898) - asfloat(positionAndFlags.xyz);
                                                    uint v6175 = positionAndFlags.w;
                                                    float4 row0 = asfloat(lightRow(v55, lightBase + 112u));
                                                    float3 local = row0.xyz * delta.x;
                                                    float4 row1 = asfloat(lightRow(v55, lightBase + 128u));
                                                    local = mad(row1.xyz, delta.y, local);
                                                    float4 row2 = asfloat(lightRow(v55, lightBase + 144u));
                                                    local = mad(row2.xyz, delta.z, local);
                                                    float4 lens = asfloat(lightRow(v55, lightBase + 160u));
                                                    uint3 packedLight = lightRow(v55, lightBase + 48u).yzw;
                                                    bool nonzero = (lens.z < 0.0f) || (lens.z > 0.0f);
                                                    float v6283 = nonzero ? lens.z : asfloat(0x38d1b717u);
                                                    float v6284 = v6283 + v6283;
                                                    uint v6268 = 1u << (v6138 & 31u);
                                                    bool v6282 = ((packedLight.z >> 2u) & 1u) == 1u;
                                                    float v6291 = mad((-lens.z), local.y, mad(lens.y, local.z, 1.0f));
                                                    float v6293 = mad((4.0f * local.y), v6283, (v6291 * v6291));
                                                    float v6296 = sqrt(v6293) - v6291;
                                                    float v6297 = v6296 * (1.0f / v6284);
                                                    bool v6298 = v6296 == 0.0f;
                                                    float v6299 = v6298 ? 0.0f : v6297;
                                                    uint v6300 = asuint(v6299);
                                                    float v6303 = local.z * (1.0f / mad(v6299, lens.z, 1.0f));
                                                    bool v6304 = local.z == 0.0f;
                                                    float v6305 = v6304 ? 0.0f : v6303;
                                                    uint v6306 = asuint(v6305);
                                                    float v6308 = mad(lens.x, v6305, mad(v6299, lens.w, 1.0f));
                                                    float v6310 = local.x * (1.0f / v6308);
                                                    bool v6311 = local.x == 0.0f;
                                                    float v6312 = v6311 ? 0.0f : v6310;
                                                    uint v6313 = asuint(v6312);
                                                    if (v6282)
                                                    {
                                                        v6325 = (2147483647u & v6306);
                                                        v6326 = (2147483647u & v6300);
                                                        v6327 = (2147483647u & v6313);
                                                    }
                                                    else
                                                    {
                                                        float v6317 = mad(v6312, v6312, (mad(v6305, v6305, (v6299 * v6299))));
                                                        uint v6319 = asuint(sqrt(v6317));
                                                        v6325 = v6319;
                                                        v6326 = v6319;
                                                        v6327 = v6319;
                                                    }
                                                    float v6331 = saturate((mad(row0.w, (-asfloat(v6327)), row0.w)));
                                                    float v6335 = saturate((mad(row1.w, (-asfloat(v6326)), row1.w)));
                                                    float v6339 = saturate((mad(row2.w, (-asfloat(v6325)), row2.w)));
                                                    float v6344 = log2(v6339);
                                                    float v6347 = log2(v6331) * (f16tof32((v6175 >> 16u)));
                                                    float v6349 = log2(v6335) * f16tof32(v6175);
                                                    uint v6352 = min(((v52 + ((v6142 + 6u) << 4u)) | 12u), 0x7fffffc0u);
                                                    uint v6353 = v55.Load(v6352);
                                                    float v6360 = v6344 * (f16tof32((packedLight.z >> 16u)));
                                                    float v6365 = saturate(exp2(v6360));
                                                    float v6366 = (asfloat(0x3b808081u) * (saturate(exp2(v6347)))) * (saturate(exp2(v6349)));
                                                    float v6367 = f16tof32((packedLight.x >> 16u));
                                                    float v6368 = f16tof32(packedLight.x);
                                                    uint v6369 = v6268 ^ v6135;
                                                    bool v6373 = 10000.0f <= v6367;
                                                    bool v6374 = 0.0f == v6368;
                                                    float v6375 = (v6366 * v6365) * (float((v6353 & 255u)));
                                                    uint4 cookie = lightRow(v55, lightBase + 64u);
                                                    if (v6374 || v6373)
                                                    {
                                                        v6422 = v6375;
                                                    }
                                                    else
                                                    {
                                                        uint v6383 = cookie.x;
                                                        uint v6387 = cookie.y;
                                                        uint v6391 = cookie.w;
                                                        float v6395 = mad((f16tof32((v6383 >> 16u))), v6312, f16tof32(v6383));
                                                        float v6400 = mad((f16tof32((v6391 >> 16u))), v6299, (f16tof32((v6387 >> 16u))));
                                                        float v6403 = mad(f16tof32(v6391), v6305, f16tof32(v6387));
                                                        float4 v6404 = t2_4.SampleLevel(smp4, float3(v6395, v6400, v6403), 0.0f);
                                                        float v6406 = -1.0f + v6375;
                                                        float v6408 = saturate(mad(v6404.x, v6367, v6368));
                                                        float v6409 = 1.0f / v6408;
                                                        uint v6410 = asuint(v6409);
                                                        uint v6411 = 2147483647u & v6410;
                                                        bool v6412 = isinf(v6409);
                                                        float v6414 = v6406 + v6408;
                                                        float v6416 = (asfloat((v6412 ? v6411 : v6410))) * v6414;
                                                        bool v6417 = v6414 == 0.0f;
                                                        v6422 = (saturate((v6417 ? 0.0f : v6416)));
                                                    }
                                                    uint v6423 = v6142 + 5u;
                                                    // Delay the two color reads until after the cookie sample.
                                                    uint v6141 = v6139 << 1u;
                                                    float4 v6150 = t2_5.Load(min(v6141, 134217727u));
                                                    float4 v6155 = t2_5.Load(min((v6141 | 1u), 134217727u));
                                                    float v6424 = v6422 * v6150.y;
                                                    uint v6425 = v6423 << 4u;
                                                    float v6426 = v6422 * v6150.z;
                                                    float v6427 = v6422 * v6150.x;
                                                    float v6428 = v6422 * v6155.z;
                                                    float v6429 = v6422 * v6155.y;
                                                    float v6430 = v6422 * v6155.x;
                                                    float v6432 = max(max(v6427, v6424), v6426);
                                                    uint v6435 = min(((v52 + v6425) | 12u), 0x7fffffc0u);
                                                    uint v6436 = v55.Load(v6435);
                                                    uint v6437 = v6436;
                                                    bool v6448 = (packedLight.z & 3u) == 0u;
                                                    float v6449 = asfloat(0x3d042108u) * (float(((packedLight.z >> 8u) & 0x1fu)));
                                                    float v6450 = asfloat(0x3d042108u) * (float(((packedLight.z >> 3u) & 0x1fu)));
                                                    float v6453 = v6432 * (f16tof32((packedLight.y >> 16u)));
                                                    float v6455 = v6432 * f16tof32(v6437);
                                                    float v6457 = v6432 * f16tof32(cookie.z);
                                                    float v6460 = v6432 * (f16tof32((v6437 >> 16u)));
                                                    if (v6448)
                                                    {
                                                        v6493 = v6121;
                                                        v6494 = v6122;
                                                        v6495 = v6123;
                                                        v6496 = v6128;
                                                        v6497 = v6129;
                                                        v6498 = v6130;
                                                        v6499 = v6429;
                                                        v6500 = v6428;
                                                        v6501 = v6432;
                                                        v6502 = v6430;
                                                        v6503 = v6426;
                                                        v6504 = v6424;
                                                        v6505 = v6427;
                                                        v6506 = v6453;
                                                        v6507 = v6457;
                                                        v6508 = v6455;
                                                        v6509 = v6460;
                                                    }
                                                    else
                                                    {
                                                        float v6462 = 1.0f - v6375;
                                                        float v6463 = v6427 - v6125;
                                                        float v6464 = v6424 - v6126;
                                                        float v6465 = v6426 - v6127;
                                                        float v6466 = v6430 - v6120;
                                                        float v6467 = v6429 - v6119;
                                                        float v6468 = v6428 - v6118;
                                                        float v6469 = v6453 - v6124;
                                                        float v6470 = v6460 - v6131;
                                                        float v6471 = v6455 - v6132;
                                                        float v6472 = v6457 - v6133;
                                                        float v6473 = v6432 - v6134;
                                                        float v6474 = v6463 * v6375;
                                                        float v6475 = v6464 * v6375;
                                                        float v6476 = v6465 * v6375;
                                                        float v6477 = v6462 * v6130;
                                                        float v6478 = v6462 * v6129;
                                                        float v6479 = v6462 * v6128;
                                                        float v6480 = v6462 * v6123;
                                                        float v6481 = v6462 * v6122;
                                                        float v6482 = v6462 * v6121;
                                                        float v6483 = v6466 * v6375;
                                                        float v6484 = v6467 * v6375;
                                                        float v6485 = v6468 * v6375;
                                                        float v6486 = v6469 * v6375;
                                                        float v6487 = v6470 * v6375;
                                                        float v6488 = v6471 * v6375;
                                                        float v6489 = v6472 * v6375;
                                                        float v6490 = v6473 * v6375;
                                                        v6493 = v6482;
                                                        v6494 = v6481;
                                                        v6495 = v6480;
                                                        v6496 = v6479;
                                                        v6497 = v6478;
                                                        v6498 = v6477;
                                                        v6499 = v6484;
                                                        v6500 = v6485;
                                                        v6501 = v6490;
                                                        v6502 = v6483;
                                                        v6503 = v6476;
                                                        v6504 = v6475;
                                                        v6505 = v6474;
                                                        v6506 = v6486;
                                                        v6507 = v6489;
                                                        v6508 = v6488;
                                                        v6509 = v6487;
                                                    }
                                                    v6510 = v6127 + v6503;
                                                    v6511 = v6126 + v6504;
                                                    float v6512 = v6136 - v6450;
                                                    float v6513 = v6450 - v6136;
                                                    v6514 = v6125 + v6505;
                                                    v6515 = v6132 + v6508;
                                                    v6516 = v6131 + v6509;
                                                    v6517 = v6133 + v6507;
                                                    float v6518 = mad(v6449, v6512, v6513);
                                                    v6519 = v6124 + v6506;
                                                    v6520 = v6118 + v6500;
                                                    v6521 = v6119 + v6499;
                                                    v6522 = v6120 + v6502;
                                                    v6523 = v6501 + v6134;
                                                    v6524 = mad(v6518, v6375, v6136);
                                                    if (v6135 == v6268)
                                                    {
                                                        break;
                                                    }
                                                    else
                                                    {
                                                        uint v6527 = v6117 + 1u;
                                                        if (v6527 < 4096u)
                                                        {
                                                            v6117 = v6527;
                                                            v6118 = v6520;
                                                            v6119 = v6521;
                                                            v6120 = v6522;
                                                            v6121 = v6493;
                                                            v6122 = v6494;
                                                            v6123 = v6495;
                                                            v6124 = v6519;
                                                            v6125 = v6514;
                                                            v6126 = v6511;
                                                            v6127 = v6510;
                                                            v6128 = v6496;
                                                            v6129 = v6497;
                                                            v6130 = v6498;
                                                            v6131 = v6516;
                                                            v6132 = v6515;
                                                            v6133 = v6517;
                                                            v6134 = v6523;
                                                            v6135 = v6369;
                                                            v6136 = v6524;
                                                            continue;
                                                        }
                                                        else
                                                        {
                                                            return;
                                                        }
                                                    }
                                                }
                                                v6532 = v6520;
                                                v6533 = v6521;
                                                v6534 = v6522;
                                                v6535 = v6493;
                                                v6536 = v6494;
                                                v6537 = v6495;
                                                v6538 = v6519;
                                                v6539 = v6514;
                                                v6540 = v6511;
                                                v6541 = v6510;
                                                v6542 = v6496;
                                                v6543 = v6497;
                                                v6544 = v6498;
                                                v6545 = v6516;
                                                v6546 = v6515;
                                                v6547 = v6517;
                                                v6548 = v6523;
                                                v6549 = v6524;
                                            }
                                            uint v6550 = v6108 + 1u;
                                            if (v6550 > v6086)
                                            {
                                                break;
                                            }
                                            else
                                            {
                                                uint v6553 = v6090 + 1u;
                                                if (v6553 < 4096u)
                                                {
                                                    v6090 = v6553;
                                                    v6091 = v6532;
                                                    v6092 = v6533;
                                                    v6093 = v6534;
                                                    v6094 = v6535;
                                                    v6095 = v6536;
                                                    v6096 = v6537;
                                                    v6097 = v6538;
                                                    v6098 = v6539;
                                                    v6099 = v6540;
                                                    v6100 = v6541;
                                                    v6101 = v6542;
                                                    v6102 = v6543;
                                                    v6103 = v6544;
                                                    v6104 = v6545;
                                                    v6105 = v6546;
                                                    v6106 = v6547;
                                                    v6107 = v6548;
                                                    v6108 = v6550;
                                                    v6109 = v6549;
                                                    continue;
                                                }
                                                else
                                                {
                                                    return;
                                                }
                                            }
                                        }
                                        v6560 = v6532;
                                        v6561 = v6533;
                                        v6562 = v6534;
                                        v6563 = v6535;
                                        v6564 = v6536;
                                        v6565 = v6537;
                                        v6566 = v6538;
                                        v6567 = v6539;
                                        v6568 = v6540;
                                        v6569 = v6541;
                                        v6570 = v6542;
                                        v6571 = v6543;
                                        v6572 = v6544;
                                        v6573 = v6545;
                                        v6574 = v6546;
                                        v6575 = v6547;
                                        v6576 = v6548;
                                        v6577 = v6549;
                                    }
                                }
                            }
                            else
                            {
                                v6560 = v6043;
                                v6561 = v6044;
                                v6562 = v6045;
                                v6563 = v5949;
                                v6564 = v5950;
                                v6565 = v5951;
                                v6566 = v6054;
                                v6567 = v6046;
                                v6568 = v6047;
                                v6569 = v6048;
                                v6570 = 0.0f;
                                v6571 = 0.0f;
                                v6572 = 0.0f;
                                v6573 = v6049;
                                v6574 = v6050;
                                v6575 = v6069;
                                v6576 = v6053;
                                v6577 = 0.0f;
                            }
                            bool v6578 = 0.0f < v6576;
                            float v6579 = 1.0f / v6576;
                            float v6580 = v6579 * v6566;
                            bool v6581 = v6566 == 0.0f;
                            float v6582 = v6581 ? 0.0f : v6580;
                            float v6583 = v6578 ? v6582 : v6566;
                            float v6584 = v6579 * v6575;
                            bool v6585 = v6575 == 0.0f;
                            float v6586 = v6585 ? 0.0f : v6584;
                            float v6587 = v6578 ? v6586 : v6575;
                            float v6588 = v6579 * v6573;
                            bool v6589 = v6573 == 0.0f;
                            float v6590 = v6589 ? 0.0f : v6588;
                            float v6591 = v6578 ? v6590 : v6573;
                            float v6592 = v6579 * v6574;
                            bool v6593 = v6574 == 0.0f;
                            float v6594 = v6593 ? 0.0f : v6592;
                            float v6595 = v6578 ? v6594 : v6574;
                            // Fetch the falloff curve after the per-light walk.
                            uint4 v6059 = asuint(cb128[31u]);
                            uint v6062 = v6059.z;
                            uint v6063 = v6059.w;
                            float v6598 = mad(v5816, asfloat(v6059.x), asfloat(v6059.y));
                            float v6599 = saturate(v6598);
                            if (1.0f > v6599)
                            {
                                bool v6603 = 0.0f < v6591;
                                bool v6604 = 0.0f > v6591;
                                bool v6605 = v6603 || v6604;
                                bool v6606 = 0.0f < v6595;
                                bool v6607 = 0.0f > v6595;
                                bool v6608 = v6606 || v6607;
                                if (v6608 && v6605)
                                {
                                    float4 v6612 = cb128[30u];
                                    float v6613 = v6612.z;
                                    float v6615 = v6613 * v5886;
                                    uint v6616 = v6062 * 3u;
                                    float v6617 = v6065 * v6587;
                                    float v6619 = v6066 * v6587;
                                    float v6626 = v6613 * v5884;
                                    float v6627 = v6612.w * v5888;
                                    float v6628 = v6067 * v6587;
                                    uint v6630 = ((v6616 << 2u) + 16u) >> 2u;
                                    bool v6631 = v6630 > 71u;
                                    uint v6634 = codeWords[(v6631 ? 71u : v6630)];
                                    float v6636 = asfloat(v6063);
                                    float v6637 = v6636 + -1.0f;
                                    uint v6647 = (((v6616 + 1u) << 2u) + 16u) >> 2u;
                                    bool v6648 = v6647 > 71u;
                                    uint v6651 = codeWords[(v6648 ? 71u : v6647)];
                                    float v6656 = mad(v6615, 4.0f, (-(v6637 * v6617)));
                                    float v6663 = v6637 * v6628;
                                    float v6665 = mad(v6626, 4.0f, (-(v6637 * v6619)));
                                    uint v6667 = (((v6616 + 2u) << 2u) + 16u) >> 2u;
                                    bool v6668 = v6667 > 71u;
                                    uint v6671 = codeWords[(v6668 ? 71u : v6667)];
                                    float v6675 = v6636 * v6619;
                                    float v6682 = v6636 * v6628;
                                    float v6684 = mad(v6615, 4.0f, (-(v6636 * v6617)));
                                    uint v6686 = (((v6616 + 3u) << 2u) + 16u) >> 2u;
                                    bool v6687 = v6686 > 71u;
                                    uint v6690 = codeWords[(v6687 ? 71u : v6686)];
                                    uint v6691 = v6616 + 4u;
                                    float v6693 = mad(v6626, 4.0f, (-v6675));
                                    float v6696 = mad(v6627, 4.0f, (-v6663));
                                    float v6704 = mad(v6627, 4.0f, (-v6682));
                                    uint v6705 = v6616 + 5u;
                                    uint v6707 = ((v6691 << 2u) + 16u) >> 2u;
                                    bool v6708 = v6707 > 71u;
                                    uint v6711 = codeWords[(v6708 ? 71u : v6707)];
                                    float v6714 = mad(asfloat(v6634), v6587, v6684);
                                    float v6722 = mad(asfloat(v6651), v6587, v6693);
                                    float v6724 = mad(asfloat(v6671), v6587, v6704);
                                    uint v6726 = ((v6705 << 2u) + 16u) >> 2u;
                                    bool v6727 = v6726 > 71u;
                                    float v6732 = mad(asfloat(v6690), v6587, v6656);
                                    float v6736 = mad(asfloat((codeWords[(v6727 ? 71u : v6726)])), v6587, v6696);
                                    float4 v6737 = t2_4.SampleLevel(smp4, float3(v6732, (mad(asfloat(v6711), v6587, v6665)), v6736), 0.0f);
                                    float4 v6739 = t2_4.SampleLevel(smp4, float3(v6714, v6722, v6724), 0.0f);
                                    float v6740 = v6739.x;
                                    float v6743 = mad(v6636, (v6737.x - v6740), (v6740 - v6591));
                                    float v6745 = v6743 * (1.0f / v6595);
                                    bool v6746 = v6743 == 0.0f;
                                    float v6748 = saturate((v6746 ? 0.0f : v6745));
                                    float v6749 = v6748 * v6748;
                                    float v6751 = (-2.0f * v6748) + 3.0f;
                                    float v6755 = mad((mad((-v6749), v6751, 1.0f)), v6599, (v6749 * v6751));
                                    float v6756 = v6755 * v6567;
                                    float v6757 = v6755 * v6568;
                                    float v6758 = v6755 * v6569;
                                    v6763 = (v6755 * v6560);
                                    v6764 = (v6755 * v6561);
                                    v6765 = (v6755 * v6562);
                                    v6766 = v6756;
                                    v6767 = v6757;
                                    v6768 = v6758;
                                }
                                else
                                {
                                    v6763 = v6560;
                                    v6764 = v6561;
                                    v6765 = v6562;
                                    v6766 = v6567;
                                    v6767 = v6568;
                                    v6768 = v6569;
                                }
                            }
                            else
                            {
                                v6763 = v6560;
                                v6764 = v6561;
                                v6765 = v6562;
                                v6766 = v6567;
                                v6767 = v6568;
                                v6768 = v6569;
                            }
                            float v6770 = f16tof32((v339 >> 16u));
                            float v6771 = v6770 * v6770;
                            float v6772 = v330 - v5899;
                            float v6773 = v329 - v5889;
                            float v6774 = v331 - v5898;
                            float v6775 = f16tof32(v339);
                            bool v6778 = (v324 & 131072u) != 0u;
                            float v6779 = f16tof32(v340);
                            float v6780 = mad(v6779, v6779, mad(v6775, v6775, v6771));
                            float v6784 = rsqrt((max(v6780, asfloat(0x00800000u))));
                            float v6785 = mad(v6774, v6774, (mad(v6773, v6773, (v6772 * v6772))));
                            float v6787 = rsqrt((max(v6785, asfloat(0x00800000u))));
                            float v6788 = v6784 * v6775;
                            float v6789 = v6784 * v6770;
                            float v6790 = v6784 * v6779;
                            float v6795 = mad(v6789, v395, (-(v6788 * v396)));
                            float v6797 = mad(v6790, v396, (-(v6789 * v397)));
                            float v6799 = mad(v6788, v397, (-(v6790 * v395)));
                            float v6800 = v6787 * v6774;
                            float v6801 = v6787 * v6772;
                            float v6802 = v6787 * v6773;
                            if (v6778)
                            {
                                v6867 = 0.0f;
                            }
                            else
                            {
                                bool v6806 = ((v324 >> 20u) & 0x1u) == 1u;
                                float v6807 = v6806 ? v6577 : 1.0f;
                                bool v6809 = ((v324 >> 21u) & 0x1u) == 1u;
                                float v6810 = v6807 * (1.0f - v6577);
                                float v6811 = v6809 ? v6810 : v6807;
                                if ((v324 & 16777216u) == 0u)
                                {
                                    v6860 = v6811;
                                }
                                else
                                {
                                    uint v6817 = min(((v310 + 60u) + v317), 0x7fffffc0u);
                                    uint v6818 = t2_0.Load(v6817);
                                    uint v6819 = v6818;
                                    if (v6819 < 16777216u)
                                    {
                                        v6852 = 1.0f;
                                    }
                                    else
                                    {
                                        v6823 = 0u;
                                        v6824 = 1.0f;
                                        [loop] while (true)
                                        {
                                            uint v6826 = v6823 + 1u;
                                            uint v6830 = min((v310 + (((v6823 << 5u) | 16u) + 144u)), v318);
                                            float4 v6832 = asfloat(t2_0.Load4((v6830 + v317)));
                                            bool v6838 = v6826 >= (v6819 >> 24u);
                                            float v6842 = mad((-v6773), v6832.x, ((-v6772) * v6832.y));
                                            float v6845 = (mad((-v6774), v6832.z, v6842)) + v6832.w;
                                            float v6846 = saturate(v6845);
                                            v6848 = (v6846 * v6846) * v6824;
                                            if (v6838)
                                            {
                                                break;
                                            }
                                            else
                                            {
                                                v6823 = v6826;
                                                v6824 = v6848;
                                                continue;
                                            }
                                        }
                                        v6852 = v6848;
                                    }
                                    float v6853 = 1.0f - v6852;
                                    bool v6855 = ((v324 >> 27u) & 0x1u) == 1u;
                                    v6860 = ((v6855 ? v6853 : v6852) * v6811);
                                }
                                float v6864 = (f16tof32((32736u & (v322 >> 17u)))) * v6860;
                                v6867 = v6864;
                            }
                            bool v6868 = 0.0f < v6867;
                            bool v6869 = 0.0f > v6867;
                            if (v6868 || v6869)
                            {
                                uint2 lightData = lightParams(v310 + 96u + v317);
                                uint v6873 = (v322 >> 9u) & 0x1ffu;
                                if (v6873 != 511u)
                                {
                                    uint v6878 = v6873 * 136u;
                                    uint v6880 = (v129 >> 26u) & 12u;
                                    uint shadowBase = v6878 + v6880;
                                    // Both shadow projections use the same transform and depth range.
                                    uint2 shadowHeader = t2_1.Load2(shadowBase);
                                    float4 shadow0 = asfloat(t2_1.Load4(shadowBase + 16u));
                                    float4 shadow1 = asfloat(t2_1.Load4(shadowBase + 32u));
                                    float4 shadow2 = asfloat(t2_1.Load4(shadowBase + 48u));
                                    float3 shadowOffset = asfloat(t1_128.Load3(220u + viewOffset));
                                    float3 depthRange = asfloat(t2_1.Load3(shadowBase + 92u));
                                    uint v6883 = shadowHeader.x;
                                    if ((v6883 & 3u) != 3u)
                                    {
                                        uint v6963 = (v6883 >> 6u) & 0x1u;
                                        float v6992 = shadowOffset.y + (shadow2.z + v5899);
                                        float v6993 = shadowOffset.x + (shadow2.y + v5889);
                                        float v6994 = shadowOffset.z + (shadow2.w + v5898);
                                        float v7004 = mad(shadow0.z, v6994, (mad(shadow0.x, v6993, (shadow0.y * v6992))));
                                        float v7005 = mad(shadow1.y, v6994, (mad(shadow0.w, v6993, (shadow1.x * v6992))));
                                        float v7006 = mad(shadow2.x, v6994, (mad(shadow1.z, v6993, (shadow1.w * v6992))));
                                        uint v7009 = shadowHeader.y;
                                        float v7018 = mad(v7006, v7006, (mad(v7005, v7005, (v7004 * v7004))));
                                        float v7020 = rsqrt((max(v7018, asfloat(0x00800000u))));
                                        float v7023 = (-v7006) * v7020;
                                        float v7025 = (-v7005) * v7020;
                                        float v7027 = (-v7004) * v7020;
                                        float v7029 = mad(depthRange.x, sqrt(v7018), (-depthRange.z));
                                        float v7030 = abs(v7027);
                                        float v7031 = abs(v7025);
                                        float v7032 = abs(v7023);
                                        bool v7033 = v7032 >= v7030;
                                        bool v7034 = v7032 >= v7031;
                                        bool v7035 = v7033 && v7034;
                                        bool v7036 = v7031 >= v7030;
                                        bool v7037 = v7023 < 0.0f;
                                        bool v7038 = v7025 < 0.0f;
                                        bool v7039 = v7027 < 0.0f;
                                        uint v7040 = v7037 ? 5u : 4u;
                                        uint v7041 = v7038 ? 3u : 2u;
                                        uint v7042 = v7039 ? 1u : 0u;
                                        uint v7043 = v7036 ? v7041 : v7042;
                                        uint v7044 = v7035 ? v7040 : v7043;
                                        float v7045 = v7036 ? v7025 : v7027;
                                        float v7047 = (v7035 ? v7023 : v7045) * 2.0f;
                                        float v7048 = -v7027;
                                        float v7049 = -v7023;
                                        float v7050 = v7037 ? v7048 : v7027;
                                        float v7051 = v7039 ? v7023 : v7049;
                                        float v7052 = v7036 ? v7027 : v7051;
                                        float v7053 = v7035 ? v7050 : v7052;
                                        float v7054 = -v7025;
                                        float v7055 = v7038 ? v7049 : v7023;
                                        float v7056 = v7036 ? v7055 : v7054;
                                        float v7059 = 1.0f / abs(v7047);
                                        float v7061 = float((v7044 >> v6963));
                                        float v7062 = mad(v7059, (v7035 ? v7054 : v7056), 0.5f);
                                        uint v7065 = min((v7009 & 134217727u), 606782u);
                                        Texture2DArray<float4> v7067 = ResourceDescriptorHeap[v7065];
                                        float4 v7068 = v7067.SampleCmpLevelZero(smp5, float3(mad(v7059, v7053, 0.5f), v7062, v7061), v7029).xxxx;
                                        v7071 = v7068.x;
                                    }
                                    else
                                    {
                                        uint v6918 = shadowHeader.y;
                                        float v6921 = depthRange.x;
                                        float v6928 = shadowOffset.y + (shadow2.z + v5899);
                                        float v6929 = shadowOffset.x + (shadow2.y + v5889);
                                        float v6930 = shadowOffset.z + (shadow2.w + v5898);
                                        float v6939 = mad(shadow2.x, v6930, (mad(shadow1.z, v6929, (shadow1.w * v6928))));
                                        float v6940 = mad(v6930, v6930, (mad(v6929, v6929, (v6928 * v6928))));
                                        float v6941 = mad(shadow0.z, v6930, (mad(shadow0.x, v6929, (shadow0.y * v6928))));
                                        float v6942 = mad(shadow1.y, v6930, (mad(shadow0.w, v6929, (shadow1.x * v6928))));
                                        float v6943 = 1.0f / v6939;
                                        float v6944 = sqrt(v6940);
                                        float v6945 = v6941 * v6943;
                                        bool v6946 = v6941 == 0.0f;
                                        float v6948 = v6942 * v6943;
                                        bool v6949 = v6942 == 0.0f;
                                        float v6952 = mad(v6921, v6944, (-depthRange.z));
                                        float v6953 = mad((v6946 ? 0.0f : v6945), -0.5f, 0.5f);
                                        float v6954 = mad((v6949 ? 0.0f : v6948), 0.5f, 0.5f);
                                        uint v6956 = min((v6918 & 134217727u), 606782u);
                                        Texture2D<float4> v6958 = ResourceDescriptorHeap[v6956];
                                        float4 v6959 = v6958.SampleCmpLevelZero(smp5, float2(v6953, v6954), v6952).xxxx;
                                        v7071 = v6959.x;
                                    }
                                    float v7081 = mad((asfloat(0x3b808081u) * (-1.0f + v7071)), (float((lightData.x >> 24u))), 1.0f);
                                    v7084 = v7081;
                                }
                                else
                                {
                                    v7084 = 1.0f;
                                }
                                float v7096 = mad((asfloat(0x3b808081u) * (-1.0f + v7084)), (float((lightData.x >> 24u))), 1.0f);
                                float v7097 = v7096 * v6867;
                                if (abs(v7097) > 0.0f)
                                {
                                    uint v7103 = v310 + 80u;
                                    float v7106 = mad(v6774, v397, (mad(v6773, v395, (v6772 * v396))));
                                    float4 v7109 = asfloat(t2_0.Load4((min(((v310 + 48u) + v317), 0x7fffffc0u))));
                                    uint v7111 = asuint(v7109.x);
                                    uint v7113 = asuint(v7109.y);
                                    float v7114 = v7109.z;
                                    uint v7117 = v7111 & 16777215u;
                                    bool v7118 = v7117 != 0u;
                                    float v7119 = f16tof32(asuint(v7109.w));
                                    uint v7122 = min(((v310 + 76u) + v317), 0x7fffffc0u);
                                    uint v7123 = t2_0.Load(v7122);
                                    uint v7125 = v7123 & 16777215u;
                                    bool v7126 = v7125 != 0u;
                                    uint v7127 = v310 + 64u;
                                    float4 v7130 = asfloat(t2_0.Load4((min((v7103 + v317), 0x7fffffc0u))));
                                    uint v7132 = asuint(v7130.x);
                                    uint v7134 = asuint(v7130.y);
                                    float v7135 = v7130.z;
                                    uint v7137 = asuint(v7130.w);
                                    uint2 v7141 = t2_0.Load2((min((v7127 + v317), 0x7fffffc0u)));
                                    uint v7142 = v7141.x;
                                    uint v7143 = v7141.y;
                                    uint4 v7146 = t2_0.Load4((min(((v310 + 112u) + v317), 0x7fffffc0u)));
                                    uint v7147 = v7146.x;
                                    uint v7148 = v7146.y;
                                    uint v7149 = v7146.z;
                                    float v7152 = float(((v322 >> 18u) & 0xfu));
                                    float v7154 = f16tof32(v7149);
                                    float v7155 = f16tof32((v7149 >> 16u));
                                    uint v7156 = v7148 >> 16u;
                                    uint v7157 = v7146.w >> 16u;
                                    if (v393)
                                    {
                                        uint v7772 = v308 << 3u;
                                        float v7774 = mad(v396, v7106, (-v6772));
                                        float v7776 = saturate(mad(v6785, v7119, v7114));
                                        float v7777 = v396 * v6801;
                                        float v7778 = -v7106;
                                        float v7781 = v7778 - (f16tof32((v7137 >> 16u)));
                                        float v7783 = float((v7142 >> 24u));
                                        float v7785 = f16tof32(v7157) * v6785;
                                        float v7787 = mad(v395, v7106, (-v6773));
                                        float v7790 = mad(v395, (-v6802), (-v7777));
                                        float v7791 = v7774 * v7774;
                                        float v7792 = max(0.0f, v7781);
                                        float v7793 = asfloat(0x3b808081u) * v7783;
                                        float v7795 = mad(v397, v7106, (-v6774));
                                        float v7798 = saturate((mad((-v397), v6800, v7790)));
                                        float v7799 = mad(v7787, v7787, v7791);
                                        float v7802 = saturate((mad((-v7785), v7785, 1.0f)));
                                        float v7805 = saturate((v7792 * f16tof32(v7137)));
                                        float v7806 = mad(v7793, v396, v6772);
                                        float v7809 = f16tof32((v7143 >> 16u));
                                        float v7810 = f16tof32(v7143) - v7809;
                                        uint v7812 = (v129 >> 22u) & 12u;
                                        uint v7815 = (min(v7772, (0x7fffffc0u - v7812))) + v7812;
                                        float v7816 = asfloat(t2_3.Load(v7815));
                                        float v7817 = v7816;
                                        float v7818 = mad(v7795, v7795, v7799);
                                        float v7819 = v7802 * v7802;
                                        float v7820 = mad(v7805, -2.0f, 3.0f);
                                        float v7821 = v7805 * v7805;
                                        float v7822 = v7135 * v7097;
                                        float v7823 = mad(v7793, v395, v6773);
                                        float v7824 = v7806 * v7806;
                                        float v7825 = mad(v7793, v397, v6774);
                                        float v7826 = v7821 * v7810;
                                        float v7830 = mad(v7798, f16tof32(v325), (f16tof32((v325 >> 16u))));
                                        float v7831 = saturate(v7830);
                                        float v7832 = sqrt(v7818);
                                        float v7833 = mad(v7823, v7823, v7824);
                                        float v7834 = mad(v7826, v7820, v7809);
                                        float v7835 = -v7831;
                                        float v7836 = mad(v7835, v7831, 3.0f);
                                        float v7837 = v7831 * v7831;
                                        float v7838 = mad(v7825, v7825, v7833);
                                        bool v7839 = v7817 >= v7778;
                                        float v7843 = saturate((v7834 * v7832));
                                        float v7847 = v7819 * (v7822 * (v7839 ? 1.0f : 0.0f));
                                        float v7849 = mad((v7837 * v7837), mad(v7835, v7831, v7836), mad(v7831, v7835, v7831));
                                        float v7855 = mad((-(v7843 * v7843)), mad(v7843, -2.0f, 3.0f), 1.0f);
                                        float v7858 = rsqrt((max(v7838, asfloat(0x00800000u))));
                                        float v7859 = mad(asfloat(0xbb808081u), v7783, v7778);
                                        float v7861 = v381 * (1.0f / (v7838 + v381));
                                        bool v7862 = v381 == 0.0f;
                                        float v7863 = v7862 ? 0.0f : v7861;
                                        float v7864 = (((v7847 * v7776) * v7831) * v7849) * v7855;
                                        float v7865 = v7823 * v7858;
                                        float v7866 = v7806 * v7858;
                                        float v7867 = v7825 * v7858;
                                        float v7868 = v7864 * v7863;
                                        if (v7118)
                                        {
                                            // Only this light shape needs both ray endpoints.
                                            float v5847 = v5816 * v185;
                                            float v5902 = v5901 * v185;
                                            float v7871 = v330 - (v5816 * v171);
                                            float v7872 = v330 - (v5901 * v171);
                                            float v7873 = v329 - (v5816 * v184);
                                            float v7874 = v329 - (v5901 * v184);
                                            float v7875 = v331 - v5847;
                                            float v7876 = v6789 * v7871;
                                            float v7877 = v6789 * v7872;
                                            float v7878 = v6799 * v7871;
                                            float v7879 = v6799 * v7872;
                                            float v7880 = v331 - v5902;
                                            float v7881 = mad(v6788, v7873, v7876);
                                            float v7882 = mad(v6788, v7874, v7877);
                                            float v7883 = v396 * v7871;
                                            float v7884 = mad(v6797, v7873, v7878);
                                            float v7885 = mad(v6797, v7874, v7879);
                                            float v7886 = v396 * v7872;
                                            float v7887 = mad(v6790, v7875, v7881);
                                            float v7888 = mad(v6790, v7880, v7882);
                                            float v7889 = mad(v395, v7873, v7883);
                                            float v7890 = mad(v6795, v7875, v7884);
                                            float v7891 = mad(v395, v7874, v7886);
                                            float v7892 = mad(v6795, v7880, v7885);
                                            float v7893 = v7887 - v7888;
                                            float v7894 = 0.25f * v212;
                                            float v7895 = mad(v397, v7875, v7889);
                                            float v7896 = mad(v397, v7880, v7891);
                                            float v7897 = v7892 - v7890;
                                            float v7898 = 1.0f + v212;
                                            float v7899 = -v7887;
                                            float v7900 = mad(v7894, v7893, v7899);
                                            float v7901 = 2.0f + v212;
                                            float v7902 = v7896 - v7895;
                                            float v7903 = mad(v7894, v7897, v7890);
                                            float v7904 = 0.25f * v7898;
                                            float v7905 = v7900 * v7900;
                                            float v7906 = 3.0f + v212;
                                            float v7907 = mad(v7894, v7902, v7895);
                                            float v7908 = 0.25f * v7901;
                                            float v7909 = mad(v7904, v7893, v7899);
                                            float v7910 = mad(v7903, v7903, v7905);
                                            float v7911 = mad(v7904, v7897, v7890);
                                            float v7912 = 0.25f * v7906;
                                            float v7913 = mad(v7908, v7893, v7899);
                                            float v7914 = v7909 * v7909;
                                            float v7915 = mad(v7907, v7907, v7910);
                                            float v7916 = mad(v7904, v7902, v7895);
                                            float v7917 = mad(v7908, v7897, v7890);
                                            float v7918 = mad(v7912, v7897, v7890);
                                            float v7919 = mad(v7911, v7911, v7914);
                                            float v7921 = rsqrt((max(v7915, asfloat(0x00800000u))));
                                            float v7922 = mad(v7912, v7893, v7899);
                                            float v7923 = mad(v7908, v7902, v7895);
                                            float v7924 = mad(v7912, v7902, v7895);
                                            float v7926 = v7922 * v7922;
                                            float v7928 = f16tof32(v7147) * 0.5f;
                                            float v7929 = max(mad(v7916, v7916, v7919), asfloat(0x00800000u));
                                            float v7930 = rsqrt(v7929);
                                            float v7931 = v7907 * v7921;
                                            float v7932 = v7903 * v7921;
                                            float v7933 = v7900 * v7921;
                                            float v7934 = mad(v7918, v7918, v7926);
                                            float v7937 = (f16tof32((v7147 >> 16u))) * 0.5f;
                                            float v7939 = f16tof32((v341 >> 16u));
                                            float v7940 = v7931 * v7939;
                                            float v7941 = v7913 * v7913;
                                            float v7942 = f16tof32(v341);
                                            float v7943 = v7932 * v7942;
                                            float v7944 = v7933 * v7942;
                                            float v7946 = 1.0f / v7940;
                                            float v7948 = v7916 * v7930;
                                            float v7949 = v7909 * v7930;
                                            float v7951 = rsqrt((max(mad(v7924, v7924, v7934), asfloat(0x00800000u))));
                                            float v7952 = mad(v7923, v7923, mad(v7917, v7917, v7941));
                                            float v7953 = v7943 * v7946;
                                            bool v7954 = v7943 == 0.0f;
                                            float v7955 = v7954 ? 0.0f : v7953;
                                            float v7956 = v7944 * v7946;
                                            bool v7957 = v7944 == 0.0f;
                                            float v7958 = v7957 ? 0.0f : v7956;
                                            float v7960 = rsqrt((max(v7952, asfloat(0x00800000u))));
                                            float v7961 = v7948 * v7939;
                                            float v7962 = v7911 * v7930;
                                            float v7963 = mad(v7928, v7955, 0.5f);
                                            float v7964 = mad(v7937, v7958, 0.5f);
                                            float v7965 = v7918 * v7951;
                                            float v7966 = 1.0f / v7961;
                                            float v7967 = v7962 * v7942;
                                            float v7968 = v7922 * v7951;
                                            uint v7969 = min(v7117, 606782u);
                                            Texture2D<float4> v7971 = ResourceDescriptorHeap[v7969];
                                            float4 v7972 = v7971.SampleLevel(smp3, float2(v7963, v7964), 0.0f);
                                            float v7973 = v7972.x;
                                            float v7974 = v7972.y;
                                            float v7975 = v7972.z;
                                            float v7977 = v7949 * v7942;
                                            float v7978 = v7965 * v7942;
                                            float v7979 = (v7923 * v7960) * v7939;
                                            float v7980 = v7924 * v7951;
                                            float v7981 = v7967 * v7966;
                                            bool v7982 = v7967 == 0.0f;
                                            float v7983 = v7982 ? 0.0f : v7981;
                                            float v7984 = v7977 * v7966;
                                            bool v7985 = v7977 == 0.0f;
                                            float v7986 = v7985 ? 0.0f : v7984;
                                            float v7987 = v7917 * v7960;
                                            float v7988 = v7913 * v7960;
                                            float v7989 = v7980 * v7939;
                                            float v7990 = 1.0f / v7979;
                                            float v7991 = mad(v7928, v7983, 0.5f);
                                            float v7992 = v7987 * v7942;
                                            float v7993 = v7988 * v7942;
                                            float v7994 = mad(v7937, v7986, 0.5f);
                                            float v7995 = 1.0f / v7989;
                                            float v7996 = v7968 * v7942;
                                            float v7997 = v7992 * v7990;
                                            bool v7998 = v7992 == 0.0f;
                                            float v7999 = v7998 ? 0.0f : v7997;
                                            float v8000 = v7993 * v7990;
                                            bool v8001 = v7993 == 0.0f;
                                            float v8002 = v8001 ? 0.0f : v8000;
                                            float4 v8003 = v7971.SampleLevel(smp3, float2(v7991, v7994), 0.0f);
                                            float v8007 = v7978 * v7995;
                                            bool v8008 = v7978 == 0.0f;
                                            float v8010 = mad(v7928, v7999, 0.5f);
                                            float v8011 = v7996 * v7995;
                                            bool v8012 = v7996 == 0.0f;
                                            float v8015 = mad(v7928, (v8008 ? 0.0f : v8007), 0.5f);
                                            float v8016 = mad(v7937, (v8012 ? 0.0f : v8011), 0.5f);
                                            float4 v8017 = v7971.SampleLevel(smp3, float2(v8010, mad(v7937, v8002, 0.5f)), 0.0f);
                                            float4 v8021 = v7971.SampleLevel(smp3, float2(v8015, v8016), 0.0f);
                                            float v8034 = 0.25f * (v8021.x + (v8017.x + (v8003.x + v7973)));
                                            float v8035 = 0.25f * (v8021.y + (v8017.y + (v8003.y + v7974)));
                                            float v8036 = 0.25f * (v8021.z + (v8017.z + (v8003.z + v7975)));
                                            v8038 = v8034;
                                            v8039 = v8035;
                                            v8040 = v8036;
                                        }
                                        else
                                        {
                                            v8038 = 1.0f;
                                            v8039 = 1.0f;
                                            v8040 = 1.0f;
                                        }
                                        if (v7126)
                                        {
                                            float v8046 = -v7823;
                                            float v8048 = mad(v8046, v6797, (-(v7806 * v6799)));
                                            float v8054 = 1.0f / (1.0f + v7859);
                                            float v8055 = -v7825;
                                            float v8057 = mad(v8055, v6790, (mad(v8046, v6788, (-(v7806 * v6789)))));
                                            float v8058 = (saturate((f16tof32(v7132) * v7859))) * v7152;
                                            float v8060 = mad(v8055, v6795, v8048) * f16tof32(v7148);
                                            float v8065 = mad((-(v8057 * f16tof32(v7156))), v8054, v7155);
                                            uint v8066 = min(v7125, 606782u);
                                            Texture2D<float4> v8068 = ResourceDescriptorHeap[v8066];
                                            float4 v8069 = v8068.SampleLevel(smp0, float2(mad(v8060, v8054, v7154), v8065), v8058);
                                            v8074 = v6785;
                                            v8075 = v8069.x;
                                            v8076 = v8069.y;
                                            v8077 = v8069.z;
                                            v8078 = v7867;
                                            v8079 = v7865;
                                            v8080 = v7866;
                                            v8081 = v7868;
                                            v8082 = v8038;
                                            v8083 = v8039;
                                            v8084 = v8040;
                                        }
                                        else
                                        {
                                            v8074 = v6785;
                                            v8075 = 1.0f;
                                            v8076 = 1.0f;
                                            v8077 = 1.0f;
                                            v8078 = v7867;
                                            v8079 = v7865;
                                            v8080 = v7866;
                                            v8081 = v7868;
                                            v8082 = v8038;
                                            v8083 = v8039;
                                            v8084 = v8040;
                                        }
                                    }
                                    else
                                    {
                                        // Both even shape codes use the same pair of cube projections.
                                        if ((v366 & 1u) == 0u)
                                        {
                                            if (v366 == 0u)
                                            {
                                                float v7599 = f16tof32(v7157) * v6785;
                                                float v7607 = saturate((mad((-v7599), v7599, 1.0f)));
                                                float v7611 = mad(v397, v6800, mad(v395, v6802, (v396 * v6801)));
                                                float v7613 = ((v7607 * v7607) * (v7135 * (v7097 * v381))) * (saturate(mad(v6785, v7119, v7114)));
                                                float v7614 = v7613 * (1.0f / v6785);
                                                bool v7615 = v7613 == 0.0f;
                                                float v7616 = v7615 ? 0.0f : v7614;
                                                float v7621 = mad(v6795, v6800, (mad(v6797, v6802, (v6799 * v6801))));
                                                float v7624 = mad((-v6790), v6800, (-(mad(v6788, v6802, (v6789 * v6801)))));
                                                v7626 = v6785;
                                                v7627 = v7621;
                                                v7628 = v7624;
                                                v7629 = v7611;
                                                v7630 = v6800;
                                                v7631 = v6802;
                                                v7632 = v6801;
                                                v7633 = v7616;
                                            }
                                            else
                                            {
                                                float v7526 = v382 * v396;
                                                float v7527 = v382 * v397;
                                                float v7528 = v7135 * v7097;
                                                float v7529 = -(0.5f * v382);
                                                float v7530 = mad(v396, v7529, v330);
                                                float v7531 = mad(v395, v7529, v329);
                                                float v7532 = mad(v397, v7529, v331);
                                                float v7533 = v382 * v395;
                                                float v7538 = mad((v5889 - v7531), v7533, ((v5899 - v7530) * v7526));
                                                float v7540 = mad((v5898 - v7532), v7527, v7538);
                                                float v7542 = mad(v7527, v7527, (mad(v7533, v7533, (v7526 * v7526))));
                                                float v7544 = v7540 * (1.0f / v7542);
                                                bool v7545 = v7540 == 0.0f;
                                                float v7547 = saturate((v7545 ? 0.0f : v7544));
                                                float v7548 = mad(v7547, v7526, v7530);
                                                float v7549 = mad(v7547, v7527, v7532);
                                                float v7550 = mad(v7547, v7533, v7531);
                                                float v7551 = v7548 - v5899;
                                                float v7552 = v7549 - v5898;
                                                float v7553 = v7550 - v5889;
                                                float v7554 = v330 - v7548;
                                                float v7555 = v329 - v7550;
                                                float v7557 = v331 - v7549;
                                                float v7559 = mad(v7552, v7552, (mad(v7553, v7553, (v7551 * v7551))));
                                                float v7561 = v7559 * f16tof32(v7157);
                                                float v7564 = saturate(mad(v7119, v7559, v7114));
                                                float v7567 = saturate((mad((-v7561), v7561, 1.0f)));
                                                float v7569 = rsqrt((max(v7559, asfloat(0x00800000u))));
                                                float v7571 = v381 * (1.0f / v7559);
                                                bool v7572 = v381 == 0.0f;
                                                float v7575 = v7551 * v7569;
                                                float v7576 = v7553 * v7569;
                                                float v7577 = v7552 * v7569;
                                                float v7579 = (((v7567 * v7567) * v7528) * v7564) * (v7572 ? 0.0f : v7571);
                                                float v7582 = asfloat(0x3b808081u) * (float((v7111 >> 24u)));
                                                float v7583 = mad(v7582, v7554, v7551);
                                                float v7584 = mad(v7582, v7555, v7553);
                                                float v7585 = mad(v7582, v7557, v7552);
                                                float v7591 = mad(v395, v7584, (v396 * v7583));
                                                float v7592 = mad(v6795, v7585, (mad(v6797, v7584, (v6799 * v7583))));
                                                float v7595 = mad((-v6790), v7585, (-(mad(v6788, v7584, (v6789 * v7583)))));
                                                v7626 = v7559;
                                                v7627 = v7592;
                                                v7628 = v7595;
                                                v7629 = mad(v397, v7585, v7591);
                                                v7630 = v7577;
                                                v7631 = v7576;
                                                v7632 = v7575;
                                                v7633 = v7579;
                                            }
                                            if (v7118)
                                            {
                                                float v7636 = abs(v7627);
                                                float v7637 = abs(v7628);
                                                float v7638 = abs(v7629);
                                                bool v7639 = v7638 >= v7636;
                                                bool v7640 = v7638 >= v7637;
                                                bool v7641 = v7639 && v7640;
                                                bool v7642 = v7637 >= v7636;
                                                float v7643 = v7642 ? v7628 : v7627;
                                                float v7645 = (v7641 ? v7629 : v7643) * 2.0f;
                                                bool v7646 = v7629 < 0.0f;
                                                bool v7647 = v7627 < 0.0f;
                                                float v7648 = -v7627;
                                                float v7649 = -v7629;
                                                float v7650 = v7646 ? v7648 : v7627;
                                                float v7651 = v7647 ? v7629 : v7649;
                                                float v7652 = v7642 ? v7627 : v7651;
                                                float v7653 = v7641 ? v7650 : v7652;
                                                bool v7654 = v7628 < 0.0f;
                                                float v7655 = -v7628;
                                                float v7656 = v7654 ? v7649 : v7629;
                                                float v7657 = v7642 ? v7656 : v7655;
                                                float v7658 = v7641 ? v7655 : v7657;
                                                float v7660 = 1.0f / abs(v7645);
                                                uint v7661 = v7646 ? 5u : 4u;
                                                uint v7662 = v7654 ? 3u : 2u;
                                                uint v7663 = v7647 ? 1u : 0u;
                                                uint v7664 = v7642 ? v7662 : v7663;
                                                uint v7665 = v7641 ? v7661 : v7664;
                                                uint v7670 = min(v7117, 606782u);
                                                TextureCube<float4> v7672 = ResourceDescriptorHeap[v7670];
                                                float v7674 = (((v7653 * v7660) + 1.5f) * 2.0f) - 3.0f;
                                                float v7676 = (((v7658 * v7660) + 1.5f) * 2.0f) - 3.0f;
                                                float v7677 = -v7674;
                                                float v7678 = -v7676;
                                                bool v7679 = v7665 == 1u;
                                                float v7680 = v7679 ? -1.0f : 1.0f;
                                                bool v7681 = v7665 == 2u;
                                                bool v7682 = v7665 == 3u;
                                                bool v7683 = v7682 || v7681;
                                                bool v7684 = v7665 == 4u;
                                                bool v7685 = v7684 || v7683;
                                                float v7686 = v7685 ? v7674 : v7680;
                                                bool v7687 = v7665 == 5u;
                                                float v7688 = v7687 ? v7677 : v7686;
                                                float v7689 = v7681 ? 1.0f : v7678;
                                                float v7690 = v7682 ? -1.0f : v7689;
                                                float v7691 = v7679 ? v7674 : v7677;
                                                float v7692 = v7681 ? v7676 : v7691;
                                                float v7693 = v7682 ? v7678 : v7692;
                                                float v7694 = v7684 ? 1.0f : v7693;
                                                float4 v7696 = v7672.SampleLevel(smp1, float3(v7688, v7690, (v7687 ? -1.0f : v7694)), 0.0f);
                                                v7701 = v7696.x;
                                                v7702 = v7696.y;
                                                v7703 = v7696.z;
                                            }
                                            else
                                            {
                                                v7701 = 1.0f;
                                                v7702 = 1.0f;
                                                v7703 = 1.0f;
                                            }
                                            if (v7126)
                                            {
                                                float v7706 = abs(v7627);
                                                float v7707 = abs(v7628);
                                                float v7708 = abs(v7629);
                                                bool v7709 = v7708 >= v7706;
                                                bool v7710 = v7708 >= v7707;
                                                bool v7711 = v7709 && v7710;
                                                bool v7712 = v7707 >= v7706;
                                                float v7713 = v7712 ? v7628 : v7627;
                                                float v7715 = (v7711 ? v7629 : v7713) * 2.0f;
                                                bool v7716 = v7629 < 0.0f;
                                                bool v7717 = v7627 < 0.0f;
                                                float v7718 = -v7627;
                                                float v7719 = -v7629;
                                                float v7720 = v7716 ? v7718 : v7627;
                                                float v7721 = v7717 ? v7629 : v7719;
                                                float v7722 = v7712 ? v7627 : v7721;
                                                float v7723 = v7711 ? v7720 : v7722;
                                                bool v7724 = v7628 < 0.0f;
                                                float v7725 = -v7628;
                                                float v7726 = v7724 ? v7719 : v7629;
                                                float v7727 = v7712 ? v7726 : v7725;
                                                float v7728 = v7711 ? v7725 : v7727;
                                                float v7730 = 1.0f / abs(v7715);
                                                uint v7731 = v7716 ? 5u : 4u;
                                                uint v7732 = v7724 ? 3u : 2u;
                                                uint v7733 = v7717 ? 1u : 0u;
                                                uint v7734 = v7712 ? v7732 : v7733;
                                                uint v7735 = v7711 ? v7731 : v7734;
                                                float v7736 = 40.0f * v391;
                                                uint v7741 = min(v7125, 606782u);
                                                TextureCube<float4> v7743 = ResourceDescriptorHeap[v7741];
                                                float v7745 = (((v7723 * v7730) + 1.5f) * 2.0f) - 3.0f;
                                                float v7747 = (((v7728 * v7730) + 1.5f) * 2.0f) - 3.0f;
                                                float v7748 = -v7745;
                                                float v7749 = -v7747;
                                                bool v7750 = v7735 == 1u;
                                                float v7751 = v7750 ? -1.0f : 1.0f;
                                                bool v7752 = v7735 == 2u;
                                                bool v7753 = v7735 == 3u;
                                                bool v7754 = v7753 || v7752;
                                                bool v7755 = v7735 == 4u;
                                                bool v7756 = v7755 || v7754;
                                                float v7757 = v7756 ? v7745 : v7751;
                                                bool v7758 = v7735 == 5u;
                                                float v7759 = v7758 ? v7748 : v7757;
                                                float v7760 = v7752 ? 1.0f : v7749;
                                                float v7761 = v7753 ? -1.0f : v7760;
                                                float v7762 = v7750 ? v7745 : v7748;
                                                float v7763 = v7752 ? v7747 : v7762;
                                                float v7764 = v7753 ? v7749 : v7763;
                                                float v7765 = v7755 ? 1.0f : v7764;
                                                float4 v7767 = v7743.SampleLevel(smp4, float3(v7759, v7761, (v7758 ? -1.0f : v7765)), v7736);
                                                v8074 = v7626;
                                                v8075 = v7767.x;
                                                v8076 = v7767.y;
                                                v8077 = v7767.z;
                                                v8078 = v7630;
                                                v8079 = v7631;
                                                v8080 = v7632;
                                                v8081 = v7633;
                                                v8082 = v7701;
                                                v8083 = v7702;
                                                v8084 = v7703;
                                            }
                                            else
                                            {
                                                v8074 = v7626;
                                                v8075 = 1.0f;
                                                v8076 = 1.0f;
                                                v8077 = 1.0f;
                                                v8078 = v7630;
                                                v8079 = v7631;
                                                v8080 = v7632;
                                                v8081 = v7633;
                                                v8082 = v7701;
                                                v8083 = v7702;
                                                v8084 = v7703;
                                            }
                                        }
                                        else
                                        {
                                            if (-0.0f > v7106)
                                            {
                                                float v7167 = f16tof32(v7157) * v6785;
                                                float v7168 = v6772 * v6799;
                                                float v7169 = v6795 * v382;
                                                float v7171 = mad(v391, (-v6789), v6772);
                                                float v7173 = mad(v391, (-v6788), v6773);
                                                float v7176 = saturate((mad((-v7167), v7167, 1.0f)));
                                                float v7177 = v6772 * v6789;
                                                float v7178 = -v6773;
                                                float v7180 = mad(v7178, v6797, (-v7168));
                                                float v7182 = saturate(mad(v6785, v7119, v7114));
                                                float v7184 = mad(v391, (-v6790), v6774);
                                                float v7186 = mad(v6790, v391, (-v7169));
                                                float v7188 = mad(v7178, v6788, (-v7177));
                                                float v7189 = -v6774;
                                                float v7190 = mad(v7189, v6795, v7180);
                                                float v7192 = mad((-v6797), v382, v7173);
                                                float v7194 = mad((-v6799), v382, v7171);
                                                float v7196 = mad((-v6795), v382, v7184);
                                                float v7197 = mad(v7189, v6790, v7188);
                                                float v7198 = -v7190;
                                                float v7199 = -v6772;
                                                float v7200 = mad(v7198, v6799, v7199);
                                                float v7201 = mad(v7198, v6797, v7178);
                                                float v7202 = mad(v7198, v6795, v7189);
                                                float v7203 = v7186 + v6774;
                                                bool v7204 = 0.0f <= v7197;
                                                float v7205 = -v7197;
                                                float v7206 = mad(v7205, v6789, v7199);
                                                float v7207 = mad(v7205, v6790, v7189);
                                                uint v7208 = v7132 >> 16u;
                                                uint v7209 = v392 ^ 2147483648u;
                                                float v7212 = -(asfloat((v7204 ? v392 : v7209)));
                                                float v7213 = mad(v7212, v6789, v7200);
                                                float v7214 = mad(v7212, v6788, v7201);
                                                float v7215 = mad(v7212, v6790, v7202);
                                                float v7218 = mad(v7215, v7215, (mad(v7214, v7214, (v7213 * v7213))));
                                                float v7220 = rsqrt((max(v7218, asfloat(0x00800000u))));
                                                float v7224 = mad(v7205, v6788, v7178);
                                                float v7226 = mad((v7220 * v7214), v6788, ((v7220 * v7213) * v6789));
                                                uint v7228 = asuint((mad((v7220 * v7215), v6790, v7226)));
                                                uint v7230 = v7228 ^ 2147483648u;
                                                bool v7232 = 0.0f <= v7190;
                                                float v7233 = mad(v6795, v382, mad(v6790, v391, v6774));
                                                float v7235 = f16tof32(v325);
                                                float v7237 = f16tof32((v325 >> 16u));
                                                float v7238 = mad((asfloat((v7204 ? v7230 : v7228))), v7235, v7237);
                                                float v7239 = saturate(v7238);
                                                uint v7240 = v383 ^ 2147483648u;
                                                float v7243 = (-2.0f * v7239) + 3.0f;
                                                float v7245 = -(asfloat((v7232 ? v383 : v7240)));
                                                float v7246 = mad(v7245, v6799, v7206);
                                                float v7247 = mad(v7245, v6797, v7224);
                                                float v7248 = mad(v7245, v6795, v7207);
                                                float v7249 = v7176 * v7239;
                                                float v7254 = ((v7135 * v7097) * v7182) * v7243;
                                                float v7255 = mad(v7248, v7248, (mad(v7247, v7247, (v7246 * v7246))));
                                                float v7257 = rsqrt((max(v7255, asfloat(0x00800000u))));
                                                float v7260 = v7257 * v7248;
                                                float v7264 = mad(v6789, v391, (-(v6799 * v382)));
                                                float v7266 = mad((v7257 * v7247), v6797, ((v7257 * v7246) * v6799));
                                                float v7267 = v7264 + v6772;
                                                float v7268 = mad(v6799, v382, mad(v6789, v391, v6772));
                                                uint v7270 = asuint(mad(v7260, v6795, v7266));
                                                float v7271 = v6774 - v7186;
                                                uint v7273 = v7270 ^ 2147483648u;
                                                float v7275 = v6797 * v382;
                                                float v7276 = mad(v7192, v7192, (v7194 * v7194));
                                                float v7278 = f16tof32(v341);
                                                float v7280 = f16tof32((v341 >> 16u));
                                                float v7281 = mad((asfloat((v7232 ? v7273 : v7270))), v7278, v7280);
                                                float v7282 = saturate(v7281);
                                                float v7284 = mad(v6788, v391, (-v7275));
                                                float v7285 = mad(v6788, v391, v6773);
                                                float v7286 = v7267 * v7267;
                                                float v7287 = mad(v7196, v7196, v7276);
                                                float v7288 = v7249 * v7282;
                                                float v7289 = v7284 + v6773;
                                                float v7290 = mad(v6797, v382, v7285);
                                                float v7291 = v7268 * v7268;
                                                float v7292 = v6772 - v7264;
                                                float v7293 = v6773 - v7284;
                                                float v7294 = mad(v7289, v7289, v7286);
                                                float v7296 = rsqrt((max(v7287, asfloat(0x00800000u))));
                                                float v7299 = v7288 * v7288;
                                                float v7301 = mad(v7233, v7233, mad(v7290, v7290, v7291));
                                                float v7302 = v7254 * mad(v7282, -2.0f, 3.0f);
                                                float v7303 = max(mad(v7203, v7203, v7294), asfloat(0x00800000u));
                                                float v7304 = rsqrt(v7303);
                                                float v7305 = v7296 * v7192;
                                                float v7306 = v7296 * v7194;
                                                float v7307 = v7296 * v7196;
                                                float v7308 = v7302 * v7299;
                                                float v7310 = rsqrt((max(v7301, asfloat(0x00800000u))));
                                                float v7311 = v7304 * v7289;
                                                float v7312 = v7304 * v7267;
                                                float v7313 = v7304 * v7203;
                                                float v7314 = v7310 * v7233;
                                                float v7315 = v7310 * v7290;
                                                float v7316 = v7310 * v7268;
                                                float v7320 = v7314 * v7311;
                                                float v7323 = mad(v7311, v7307, (-(v7313 * v7305)));
                                                float v7325 = mad(v7312, v7305, (-(v7311 * v7306)));
                                                float v7327 = v7323 * v7323;
                                                float v7328 = max(mad(v7271, v7271, (mad(v7293, v7293, (v7292 * v7292)))), asfloat(0x00800000u));
                                                float v7329 = rsqrt(v7328);
                                                float v7330 = v7329 * v7293;
                                                float v7331 = v7329 * v7292;
                                                float v7332 = v7329 * v7271;
                                                float v7335 = mad(v7313, v7306, (-(v7312 * v7307)));
                                                float v7337 = mad(v7325, v7325, mad(v7335, v7335, v7327));
                                                float v7339 = rsqrt((max(v7337, asfloat(0x00800000u))));
                                                float v7340 = v7339 * v7335;
                                                float v7341 = v7339 * v7323;
                                                float v7342 = v7339 * v7325;
                                                float v7345 = mad(v7315, v7313, (-v7320));
                                                float v7346 = v7332 * v7315;
                                                float v7348 = mad(v7314, v7312, (-(v7316 * v7313)));
                                                float v7351 = mad(v7316, v7311, (-(v7315 * v7312)));
                                                float v7354 = mad(v7351, v7351, (mad(v7348, v7348, (v7345 * v7345))));
                                                float v7356 = rsqrt((max(v7354, asfloat(0x00800000u))));
                                                float v7357 = v7356 * v7348;
                                                float v7358 = v7356 * v7345;
                                                float v7359 = v7356 * v7351;
                                                float v7362 = mad(v7330, v7314, (-v7346));
                                                float v7364 = mad(v7332, v7316, (-(v7331 * v7314)));
                                                float v7367 = mad(v7331, v7315, (-(v7330 * v7316)));
                                                float v7370 = mad(v7367, v7367, (mad(v7364, v7364, (v7362 * v7362))));
                                                float v7372 = rsqrt((max(v7370, asfloat(0x00800000u))));
                                                float v7373 = v7372 * v7364;
                                                float v7374 = v7372 * v7362;
                                                float v7375 = v7372 * v7367;
                                                float v7378 = mad(v7331, v7307, (-(v7332 * v7306)));
                                                float v7382 = mad(v7332, v7305, (-(v7330 * v7307)));
                                                float v7384 = mad(v7330, v7306, (-(v7331 * v7305)));
                                                float v7387 = mad(v7384, v7384, (mad(v7378, v7378, (v7382 * v7382))));
                                                float v7389 = rsqrt((max(v7387, asfloat(0x00800000u))));
                                                float v7390 = v7389 * v7378;
                                                float v7391 = v7389 * v7382;
                                                float v7392 = v7389 * v7384;
                                                float v7395 = mad(v7342, v7359, (mad(v7340, v7357, (v7341 * v7358))));
                                                float v7396 = abs(v7395);
                                                float v7397 = mad(asfloat(0xbb8edf71u), v7396, asfloat(0x3c9f7a3du));
                                                bool v7399 = -0.0f > v7395;
                                                float v7400 = mad(v7397, v7396, asfloat(0xbd38da84u));
                                                float v7401 = sqrt((1.0f - v7396));
                                                float v7402 = mad(v7400, v7396, asfloat(0x3db42b3cu));
                                                float v7403 = mad(v7402, v7396, asfloat(0xbe5bae85u));
                                                float v7404 = mad(v7403, v7396, asfloat(0x3fc90fdbu));
                                                float v7405 = v7404 * v7401;
                                                float v7407 = mad((-v7404), v7401, asfloat(0x40490fdbu));
                                                float v7412 = mad(v7359, v7375, (mad(v7357, v7373, (v7358 * v7374))));
                                                float v7413 = mad(v7375, v7392, (mad(v7373, v7390, (v7374 * v7391))));
                                                float v7414 = abs(v7412);
                                                float v7415 = mad(asfloat(0xbb8edf71u), v7414, asfloat(0x3c9f7a3du));
                                                bool v7417 = -0.0f > v7412;
                                                float v7418 = abs(v7413);
                                                float v7420 = mad(v7415, v7414, asfloat(0xbd38da84u));
                                                float v7421 = sqrt((1.0f - v7414));
                                                float v7422 = mad(v7420, v7414, asfloat(0x3db42b3cu));
                                                float v7423 = sqrt((1.0f - v7418));
                                                float v7424 = mad(v7422, v7414, asfloat(0xbe5bae85u));
                                                float v7425 = mad(v7424, v7414, asfloat(0x3fc90fdbu));
                                                float v7426 = v7425 * v7421;
                                                float v7428 = mad((-v7425), v7421, asfloat(0x40490fdbu));
                                                float v7429 = mad(asfloat(0xbb8edf71u), v7418, asfloat(0x3c9f7a3du));
                                                float v7430 = mad(v7429, v7418, asfloat(0xbd38da84u));
                                                bool v7431 = -0.0f > v7413;
                                                float v7432 = mad(v7430, v7418, asfloat(0x3db42b3cu));
                                                float v7433 = mad(v7432, v7418, asfloat(0xbe5bae85u));
                                                float v7434 = mad(v7433, v7418, asfloat(0x3fc90fdbu));
                                                float v7435 = v7434 * v7423;
                                                float v7437 = mad((-v7434), v7423, asfloat(0x40490fdbu));
                                                float v7440 = mad(v7392, v7342, (mad(v7390, v7340, (v7391 * v7341))));
                                                float v7441 = abs(v7440);
                                                float v7442 = mad(asfloat(0xbb8edf71u), v7441, asfloat(0x3c9f7a3du));
                                                bool v7444 = -0.0f > v7440;
                                                float v7445 = mad(v7442, v7441, asfloat(0xbd38da84u));
                                                float v7446 = sqrt((1.0f - v7441));
                                                float v7447 = mad(v7445, v7441, asfloat(0x3db42b3cu));
                                                float v7448 = mad(v7447, v7441, asfloat(0xbe5bae85u));
                                                float v7449 = mad(v7448, v7441, asfloat(0x3fc90fdbu));
                                                float v7450 = v7449 * v7446;
                                                float v7452 = mad((-v7449), v7446, asfloat(0x40490fdbu));
                                                float v7454 = asfloat(0xc0c90fdbu) + (v7399 ? v7405 : v7407);
                                                float v7457 = v7431 ? v7435 : v7437;
                                                float v7458 = (v7454 + (v7417 ? v7426 : v7428)) + v7457;
                                                float v7461 = max(0.0f, (v7458 + (v7444 ? v7450 : v7452)));
                                                float v7462 = v7308 * v7461;
                                                if (v7118)
                                                {
                                                    float v7471 = (1.0f / (1.0f - v7106)) * 0.5f;
                                                    float v7477 = mad(((v7190 * f16tof32(v7208)) * f16tof32(v7147)), v7471, 0.5f);
                                                    float v7479 = mad((-((v7197 * f16tof32(v7132)) * (f16tof32((v7147 >> 16u))))), v7471, 0.5f);
                                                    uint v7480 = min(v7117, 606782u);
                                                    Texture2D<float4> v7482 = ResourceDescriptorHeap[v7480];
                                                    float4 v7483 = v7482.SampleLevel(smp1, float2(v7477, v7479), 0.0f);
                                                    v7488 = v7483.x;
                                                    v7489 = v7483.y;
                                                    v7490 = v7483.z;
                                                }
                                                else
                                                {
                                                    v7488 = 1.0f;
                                                    v7489 = 1.0f;
                                                    v7490 = 1.0f;
                                                }
                                                if (v7126)
                                                {
                                                    float v7499 = v7190 * f16tof32(v7148);
                                                    float v7500 = 1.0f / (1.0f - v7106);
                                                    float v7506 = mad((-(v7197 * f16tof32(v7156))), v7500, v7155);
                                                    float v7508 = (saturate(((-0.5f * v7106) * (f16tof32(v7208) + f16tof32(v7132))))) * v7152;
                                                    uint v7509 = min(v7125, 606782u);
                                                    Texture2D<float4> v7511 = ResourceDescriptorHeap[v7509];
                                                    float4 v7512 = v7511.SampleLevel(smp0, float2(mad(v7499, v7500, v7154), v7506), v7508);
                                                    v7517 = v7512.x;
                                                    v7518 = v7512.y;
                                                    v7519 = v7512.z;
                                                    v7520 = v7462;
                                                    v7521 = v7488;
                                                    v7522 = v7489;
                                                    v7523 = v7490;
                                                }
                                                else
                                                {
                                                    v7517 = 1.0f;
                                                    v7518 = 1.0f;
                                                    v7519 = 1.0f;
                                                    v7520 = v7462;
                                                    v7521 = v7488;
                                                    v7522 = v7489;
                                                    v7523 = v7490;
                                                }
                                            }
                                            else
                                            {
                                                v7517 = 1.0f;
                                                v7518 = 1.0f;
                                                v7519 = 1.0f;
                                                v7520 = 0.0f;
                                                v7521 = 1.0f;
                                                v7522 = 1.0f;
                                                v7523 = 1.0f;
                                            }
                                            v8074 = v6785;
                                            v8075 = v7517;
                                            v8076 = v7518;
                                            v8077 = v7519;
                                            v8078 = v6800;
                                            v8079 = v6802;
                                            v8080 = v6801;
                                            v8081 = v7520;
                                            v8082 = v7521;
                                            v8083 = v7522;
                                            v8084 = v7523;
                                        }
                                        }
                                    float v8090 = asfloat(0x3b808081u) * (float(((v7134 >> 9u) & 0xffu)));
                                    float v8091 = mad(v8090, (-1.0f + v8075), 1.0f);
                                    float v8092 = mad(v8090, (-1.0f + v8076), 1.0f);
                                    float v8093 = mad(v8090, (-1.0f + v8077), 1.0f);
                                    float v8094 = v376 * v379;
                                    float v8095 = v377 * v379;
                                    float v8096 = v378 * v379;
                                    if (v7118)
                                    {
                                        uint v8099 = v7142 & 16777215u;
                                        if (v8099 == 0u)
                                        {
                                            v8120 = v8082;
                                            v8121 = v8083;
                                            v8122 = v8084;
                                        }
                                        else
                                        {
                                            float v8102 = 1.0f - v8083;
                                            float v8109 = mad(asfloat(0x3b808081u), (float((v8099 >> 16u))), v8102);
                                            float v8111 = mad(asfloat(0x3b808081u), (float((v7142 & 255u))), v8102);
                                            float v8113 = mad(asfloat(0x3b808081u), (float(((v8099 >> 8u) & 0xffu))), v8102);
                                            v8120 = (saturate(v8111) * v8082);
                                            v8121 = (saturate(v8113) * v8082);
                                            v8122 = (saturate(v8109) * v8082);
                                        }
                                        float v8126 = mad(f16tof32(v7113), v8074, asfloat(lightData.y));
                                        float v8127 = saturate(v8126);
                                        float v8134 = (mad(v8127, (1.0f - v8120), v8120)) * v8094;
                                        float v8135 = (mad(v8127, (1.0f - v8121), v8121)) * v8095;
                                        float v8136 = (mad(v8127, (1.0f - v8122), v8122)) * v8096;
                                        v8138 = v8136;
                                        v8139 = v8135;
                                        v8140 = v8134;
                                    }
                                    else
                                    {
                                        v8138 = v8096;
                                        v8139 = v8095;
                                        v8140 = v8094;
                                    }
                                    float v8144 = v8140 * v8091;
                                    float v8145 = v8139 * v8092;
                                    float v8149 = v8138 * v8093;
                                    float v8152 = asfloat(0x3c010204u) * (float((v7113 >> 25u)));
                                    float v8154 = mad(v8078, v200, (-(mad((-v201), v8079, ((-v197) * v8080)))));
                                    v8157 = (v7126 ? v8145 : v8139);
                                    v8158 = (v7126 ? v8144 : v8140);
                                    v8159 = v8081;
                                    v8160 = (v7126 ? v8149 : v8138);
                                    v8161 = v8152;
                                    v8162 = v8154;
                                }
                                else
                                {
                                    v8157 = 0.0f;
                                    v8158 = 0.0f;
                                    v8159 = 0.0f;
                                    v8160 = 0.0f;
                                    v8161 = 0.0f;
                                    v8162 = 0.0f;
                                }
                            }
                            else
                            {
                                v8157 = 0.0f;
                                v8158 = 0.0f;
                                v8159 = 0.0f;
                                v8160 = 0.0f;
                                v8161 = 0.0f;
                                v8162 = 0.0f;
                            }
                            if (0.0f < v8159)
                            {
                                float v8167 = mad((-v8161), v6583, v6583);
                                float v8169 = v8160 * v8159;
                                float v8171 = mad((-2.0f * v8162), v8167, mad(v8167, v8167, 1.0f));
                                float v8173 = mad((-v8167), v8167, 1.0f);
                                float v8175 = v8157 * v8159;
                                float v8179 = v8173 * (1.0f / (exp2((1.5f * log2(v8171)))));
                                bool v8180 = v8173 == 0.0f;
                                float v8183 = asfloat(0x3da2f983u) * (v8180 ? 0.0f : v8179);
                                v8188 = (v8169 * v8183);
                                v8189 = (v8175 * v8183);
                                v8190 = ((v8158 * v8159) * v8183);
                            }
                            else
                            {
                                v8188 = 0.0f;
                                v8189 = 0.0f;
                                v8190 = 0.0f;
                            }
                            float v8191 = v6572 + v6565;
                            float v8192 = v6571 + v6564;
                            float v8193 = v6570 + v6563;
                            bool v8194 = v5816 < v112;
                            bool v8195 = v112 < v5901;
                            float v8196 = v8191 + v6766;
                            float v8197 = v8192 + v6767;
                            float v8198 = v8193 + v6768;
                            float v8199 = max(asfloat(0x358637bdu), v6764);
                            float v8200 = max(asfloat(0x358637bdu), v6763);
                            float v8201 = v8190 * v8196;
                            float v8202 = v8189 * v8197;
                            float v8203 = v8188 * v8198;
                            float v8204 = max(asfloat(0x358637bdu), v6765);
                            if (v8195 && v8194)
                            {
                                float v8208 = v112 - v5816;
                                float v8209 = 1.0f / v8204;
                                float v8210 = v5809 + v5797;
                                float v8211 = v5811 + v5798;
                                float v8212 = v5810 + v5799;
                                float v8213 = asfloat(0xbfb8aa3bu) * v8208;
                                float v8214 = 1.0f / v8199;
                                float v8218 = 1.0f / v8200;
                                float v8224 = (1.0f - (exp2((v8213 * v6765)))) * v8201;
                                float v8226 = (1.0f - (exp2((v8213 * v6764)))) * v8202;
                                float v8228 = (1.0f - (exp2((v8213 * v6763)))) * v8203;
                                v8235 = (mad((v8224 * v8209), v5813, v8210));
                                v8236 = (mad((v8226 * v8214), v5814, v8211));
                                v8237 = (mad((v8228 * v8218), v5815, v8212));
                                v8238 = 1u;
                            }
                            else
                            {
                                v8235 = v5797;
                                v8236 = v5798;
                                v8237 = v5799;
                                v8238 = v5812;
                            }
                            float v8239 = asfloat(0xbfb8aa3bu) * v5881;
                            v8242 = 1.0f + v5805;
                            float v8244 = v8239 * v6764;
                            float v8248 = exp2((v8239 * v6765));
                            float v8249 = exp2((v8239 * v6763));
                            float4 projectionZ = asfloat(t2_0.Load4(min(v310 | 432u, v318) + v317));
                            float4 v8253 = asfloat(t2_0.Load4((min(v310 | 400u, v318) + v317)));
                            float v8254 = v8253.x;
                            float v8255 = v8253.y;
                            float v8256 = v8253.z;
                            float v8257 = v8253.w;
                            float4 v8261 = asfloat(t2_0.Load4(((min(v310 | 416u, v318)) + v317)));
                            float v8262 = v8261.x;
                            float v8263 = v8261.y;
                            float v8265 = v8261.w;
                            float v8266 = exp2(v8244);
                            float v8269 = 1.0f / v8199;
                            float v8273 = 1.0f / v8204;
                            float v8276 = 1.0f - v8266;
                            float v8277 = (1.0f - v8249) * v8203;
                            float v8278 = 1.0f / v8200;
                            float v8283 = (1.0f - v8248) * v8201;
                            float v8284 = v8255 * v5889;
                            float v8285 = (v8276 * v8202) * v8269;
                            float v8286 = mad(v8261.z, v5899, (v8256 * v5889));
                            float v8287 = v8277 * v8278;
                            float v8289 = v8254 * v5889;
                            float v8290 = v8283 * v8273;
                            float v8291 = mad(v8263, v5899, v8284);
                            float v8292 = mad(projectionZ.z, v5898, v8286);
                            float v8293 = v8285 * v5814;
                            bool v8294 = v5814 == 0.0f;
                            float v8295 = mad(v8262, v5899, v8289);
                            float v8296 = v8290 * v5813;
                            bool v8297 = v5813 == 0.0f;
                            v8298 = mad(v8290, v5813, v5809);
                            float v8299 = v8248 * v5813;
                            float v8300 = v8297 ? 0.0f : v8299;
                            float v8302 = max(max(v8290, v8285), v8287);
                            float v8303 = mad(projectionZ.x, v5898, v8295);
                            float v8304 = mad(projectionZ.y, v5898, v8291);
                            float v8305 = projectionZ.w + v8292;
                            v8306 = mad(v8285, v5814, v5811);
                            v8307 = mad(v8302, v5889, v5802);
                            v8308 = mad(v8302, v5899, v5804);
                            float v8309 = v8257 + v8303;
                            float v8310 = v8265 + v8304;
                            float v8311 = v8287 * v5815;
                            bool v8312 = v5815 == 0.0f;
                            v8313 = mad(v8287, v5815, v5810);
                            float v8314 = v8266 * v5814;
                            float v8315 = v8294 ? 0.0f : v8314;
                            float v8316 = v8249 * v5815;
                            float v8317 = v8312 ? 0.0f : v8316;
                            v8318 = mad(v8302, v5898, v5803);
                            v8319 = v8302 + v5801;
                            v8320 = mad(v8309, v8302, v5807);
                            v8321 = mad(v8310, v8302, v5808);
                            v8322 = mad(v8305, v8302, v5806);
                            if (onLattice)
                            {
                                bool v8329 = asfloat(0x38d1b717u) < (v8296 * v121);
                                bool v8330 = asfloat(0x38d1b717u) < (v8293 * v121);
                                bool v8331 = asfloat(0x38d1b717u) < (v8311 * v121);
                                bool v8332 = v8330 || v8329;
                                if (v8331 || v8332)
                                {
                                    float v8336 = v5816 * v4962;
                                    bool v5848 = v5816 == 0.0f;
                                    float v8339 = 68.0f * v4957;
                                    float v8340 = mad((saturate((v5848 ? 0.0f : v8336))), v4958, 1.0f);
                                    float v8342 = v8339 * log2(v8340);
                                    bool v8343 = v8339 == 0.0f;
                                    uint v8345 = uint(int((v8343 ? 0.0f : v8342)));
                                    float4 v8346 = u2_0[uint3(v100, v99, v8345)];
                                    float v8350 = v8346.w;
                                    uint v8351 = max(v5796, v8345);
                                    uint v8352 = min(v5800, v8345);
                                    float v8353 = v8346.z + v8311;
                                    float v8354 = v8346.y + v8293;
                                    float v8355 = v8346.x + v8296;
                                    u2_0[uint3(v100, v99, v8345)] = float4(v8355, v8354, v8353, v8350);
                                    v8357 = v8351;
                                    v8358 = v8352;
                                }
                                else
                                {
                                    v8357 = v5796;
                                    v8358 = v5800;
                                }
                            }
                            else
                            {
                                v8357 = v5796;
                                v8358 = v5800;
                            }
                            uint v8359 = v5795 + 1u;
                            bool v8360 = v5901 >= v4975;
                            bool v8362 = float(int(v8359)) >= v5761;
                            if (v8362 || v8360)
                            {
                                break;
                            }
                            else
                            {
                                if (v8359 < 4096u)
                                {
                                    v5795 = v8359;
                                    v5796 = v8357;
                                    v5797 = v8235;
                                    v5798 = v8236;
                                    v5799 = v8237;
                                    v5800 = v8358;
                                    v5801 = v8319;
                                    v5802 = v8307;
                                    v5803 = v8318;
                                    v5804 = v8308;
                                    v5805 = v8242;
                                    v5806 = v8322;
                                    v5807 = v8320;
                                    v5808 = v8321;
                                    v5809 = v8298;
                                    v5810 = v8313;
                                    v5811 = v8306;
                                    v5812 = v8238;
                                    v5813 = v8300;
                                    v5814 = v8315;
                                    v5815 = v8317;
                                    v5816 = v5901;
                                    continue;
                                }
                                else
                                {
                                    return;
                                }
                            }
                        }
                        v8369 = v8357;
                        v8370 = v8235;
                        v8371 = v8236;
                        v8372 = v8237;
                        v8373 = v8358;
                        v8374 = v8319;
                        v8375 = v8307;
                        v8376 = v8318;
                        v8377 = v8308;
                        v8378 = v8242;
                        v8379 = v8322;
                        v8380 = v8320;
                        v8381 = v8321;
                        v8382 = v8298;
                        v8383 = v8313;
                        v8384 = v8306;
                        v8385 = v8238;
                    }
                    else
                    {
                        v8369 = v4913;
                        v8370 = v4914;
                        v8371 = v4915;
                        v8372 = v4919;
                        v8373 = v4924;
                        v8374 = v4925;
                        v8375 = v4926;
                        v8376 = v4927;
                        v8377 = v4928;
                        v8378 = v4929;
                        v8379 = v4930;
                        v8380 = v4931;
                        v8381 = v4932;
                        v8382 = 0.0f;
                        v8383 = 0.0f;
                        v8384 = 0.0f;
                        v8385 = 0u;
                    }
                    bool v8386 = 0.0f < v8378;
                    bool v8387 = 0.0f < v8374;
                    if (v8387 && v8386)
                    {
                        float v8391 = 1.0f / v8374;
                        float v8392 = 1.0f / v8378;
                        float v8393 = v8380 * v8391;
                        bool v8394 = v8380 == 0.0f;
                        float v8395 = v8394 ? 0.0f : v8393;
                        float v8396 = v8381 * v8391;
                        bool v8397 = v8381 == 0.0f;
                        float v8398 = v8397 ? 0.0f : v8396;
                        float v8399 = v8379 * v8391;
                        bool v8400 = v8379 == 0.0f;
                        float v8401 = v8400 ? 0.0f : v8399;
                        float v8402 = v8377 * v8391;
                        bool v8403 = v8377 == 0.0f;
                        float v8404 = v8403 ? 0.0f : v8402;
                        float v8405 = v8375 * v8391;
                        bool v8406 = v8375 == 0.0f;
                        float v8407 = v8406 ? 0.0f : v8405;
                        float v8408 = v8376 * v8391;
                        bool v8409 = v8376 == 0.0f;
                        float v8410 = v8409 ? 0.0f : v8408;
                        float v8411 = mad(v8374, v8392, v4922);
                        float v8413 = (-v4948) * v8404;
                        float4 v8414 = cb130[26u];
                        float4 v8418 = cb130[27u];
                        float4 v8422 = cb130[28u];
                        float4 v8426 = cb130[29u];
                        float v8431 = mad(v4966, v8410, mad(v4963, v8407, v8413));
                        float v8438 = mad(v8422.w, v8401, (mad(v8418.w, v8398, (v8414.w * v8395))));
                        float v8439 = mad(v8422.x, v8401, (mad(v8418.x, v8398, (v8414.x * v8395))));
                        float v8440 = mad(v8422.y, v8401, (mad(v8418.y, v8398, (v8414.y * v8395))));
                        float v8441 = 0.5f - v90;
                        float v8443 = v8426.y + v8440;
                        float v8444 = 1.0f / (v8426.w + v8438);
                        float v8445 = v8426.x + v8439;
                        float v8446 = 0.5f - v91;
                        float v8447 = v8445 * v8444;
                        bool v8448 = v8445 == 0.0f;
                        float v8449 = v8448 ? 0.0f : v8447;
                        float v8450 = v8443 * v8444;
                        bool v8451 = v8443 == 0.0f;
                        float v8452 = v8451 ? 0.0f : v8450;
                        float v8453 = v8374 * v8392;
                        bool v8454 = v8374 == 0.0f;
                        float v8455 = v8454 ? 0.0f : v8453;
                        float v8458 = mad(v8431, v8455, v4920);
                        float v8459 = mad(mad(0.5f, v8449, v8441), v8455, v4916);
                        float v8460 = mad(mad(-0.5f, v8452, v8446), v8455, v4917);
                        v8462 = v8459;
                        v8463 = v8460;
                        v8464 = v8458;
                        v8465 = v8411;
                    }
                    else
                    {
                        v8462 = v4916;
                        v8463 = v4917;
                        v8464 = v4920;
                        v8465 = v4922;
                    }
                    bool v8466 = 0u == v8385;
                    bool v8467 = v4975 <= v112;
                    float v8468 = v8382 + v8370;
                    float v8469 = v8384 + v8371;
                    float v8470 = v8383 + v8372;
                    float v8471 = v8382 + v4918;
                    float v8472 = v8384 + v4921;
                    float v8473 = v8383 + v4923;
                    bool v8474 = v8466 && v208;
                    bool v8475 = v8467 && v8474;
                    float v8478 = v8475 ? v8470 : v8372;
                    v8480 = v8369;
                    v8481 = (v8475 ? v8468 : v8370);
                    v8482 = (v8475 ? v8469 : v8371);
                    v8483 = v8462;
                    v8484 = v8463;
                    v8485 = v8471;
                    v8486 = v8478;
                    v8487 = v8464;
                    v8488 = v8472;
                    v8489 = v8465;
                    v8490 = v8473;
                    v8491 = v8373;
                }
                else
                {
                    v8480 = v4913;
                    v8481 = v4914;
                    v8482 = v4915;
                    v8483 = v4916;
                    v8484 = v4917;
                    v8485 = v4918;
                    v8486 = v4919;
                    v8487 = v4920;
                    v8488 = v4921;
                    v8489 = v4922;
                    v8490 = v4923;
                    v8491 = v4924;
                }
                if (v305 == v1302)
                {
                    break;
                }
                else
                {
                    uint v8494 = v292 + 1u;
                    if (v8494 < 4096u)
                    {
                        v292 = v8494;
                        v293 = v8480;
                        v294 = v8481;
                        v295 = v8482;
                        v296 = v8483;
                        v297 = v8484;
                        v298 = v8485;
                        v299 = v8486;
                        v300 = v8487;
                        v301 = v8488;
                        v302 = v8489;
                        v303 = v8490;
                        v304 = v8491;
                        v305 = v1375;
                        continue;
                    }
                    else
                    {
                        return;
                    }
                }
            }
            v8500 = v8480;
            v8501 = v8481;
            v8502 = v8482;
            v8503 = v8483;
            v8504 = v8484;
            v8505 = v8485;
            v8506 = v8486;
            v8507 = v8487;
            v8508 = v8488;
            v8509 = v8489;
            v8510 = v8490;
            v8511 = v8491;
        }
        uint v8512 = v269 + 1u;
        if (v8512 == 12u)
        {
            break;
        }
        else
        {
            v269 = v8512;
            v270 = v8500;
            v271 = v8501;
            v272 = v8502;
            v273 = v8503;
            v274 = v8504;
            v275 = v8505;
            v276 = v8506;
            v277 = v8507;
            v278 = v8508;
            v279 = v8509;
            v280 = v8510;
            v281 = v8511;
            continue;
        }
    }

    // Resolve the accumulated lighting into the persistent targets.
    if (onLattice)
    {
        float v8531 = asfloat(v8511);
        u2_4[uint2(v100, v99)] = float4(v8531, v8531, v8531, v8531);
        float v8532 = asfloat(v8500);
        u2_3[uint2(v100, v99)] = float4(v8532, v8532, v8532, v8532);
    }
    float4 v8534 = u2_2[uint2(v39, v38)];
    float v8538 = v8534.w;
    float v8539 = mad(v151, v8505, v8534.x);
    float v8540 = mad(v151, v8510, v8534.z);
    float v8541 = mad(v151, v8508, v8534.y);
    u2_2[uint2(v39, v38)] = float4(v8539, v8541, v8540, v8538);
    float4 v8542 = u2_1[uint2(v39, v38)];
    float v8546 = v8542.w;
    float v8547 = mad(v151, v8506, v8542.z);
    float v8548 = mad(v151, v8502, v8542.y);
    float v8549 = mad(v151, v8501, v8542.x);
    u2_1[uint2(v39, v38)] = float4(v8549, v8548, v8547, v8546);
    u2_5[uint2(v39, v38)] = float4(v8503, v8504, v8507, v8509);
    return;
}
