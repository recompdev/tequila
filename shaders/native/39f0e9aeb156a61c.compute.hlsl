// 39f0e9aeb156a61c, compute. Wave32 sample selection and voxel visibility.
// BINDS: 358419ff40c52b2e
// Scalar indices follow form 0 for the projection, packing and retry paths.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 39f0e9aeb156a61c.compute.dxil shaders/native/39f0e9aeb156a61c.compute.hlsl
cbuffer CB0 : register(b0, space0) { uint4 roots[2]; }
cbuffer CB128 : register(b128, space1) { uint4 frame[4096]; }
cbuffer CB131 : register(b131, space1) { float4 view[4096]; }
cbuffer CB129 : register(b129, space1) { uint4 features[4096]; }
cbuffer CB130 : register(b130, space1) { float4 camera[4096]; }
SamplerState smp0 : register(s0, space0);
SamplerState smp1 : register(s1, space0);
ByteAddressBuffer t1_128 : register(t128, space1);
ByteAddressBuffer t1_130 : register(t130, space1);
ByteAddressBuffer t1_129 : register(t129, space1);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer grid : register(t0, space2);
Texture2D<float4> t2_20 : register(t20, space2);
ByteAddressBuffer t2_4 : register(t4, space2);
Buffer<float4> t2_18 : register(t18, space2);
Buffer<float4> t2_17 : register(t17, space2);
Texture2D<float4> t2_19 : register(t19, space2);
Texture2D<float4> t2_21 : register(t21, space2);
Texture2D<float4> t2_22 : register(t22, space2);
Texture2D<float4> t2_23 : register(t23, space2);
Texture2D<float4> t2_12 : register(t12, space2);
Texture2D<uint4> t2_8 : register(t8, space2);
Texture2D<uint4> t2_7 : register(t7, space2);
Texture2D<float4> t2_9 : register(t9, space2);
Texture2D<float4> t2_14 : register(t14, space2);
Texture2D<float4> t2_11 : register(t11, space2);
Texture2D<float4> t2_13 : register(t13, space2);
Texture2D<float4> t2_15 : register(t15, space2);
ByteAddressBuffer t2_2 : register(t2, space2);
ByteAddressBuffer t2_1 : register(t1, space2);
Texture2D<float4> t2_16 : register(t16, space2);
Texture2D<float4> t2_10 : register(t10, space2);
Buffer<float4> t2_5 : register(t5, space2);
Texture2D<float4> t2_6 : register(t6, space2);
ByteAddressBuffer t2_3 : register(t3, space2);
RWByteAddressBuffer records : register(u0, space2);
RWBuffer<float4> tiles : register(u3, space2);
RWBuffer<float4> samples : register(u2, space2);
RWBuffer<float4> results : register(u4, space2);
RWByteAddressBuffer counters : register(u1, space2);

// One wave per group. Each lane appends at most one (weight, direction) pair.
groupshared uint nextEntry;
groupshared uint2 sampleTable[32];

// The same descriptor is reinterpreted for integer loads and float gathers.
Texture2D<uint4> maskView(uint slot)
{
    Texture2D<uint4> tex = ResourceDescriptorHeap[slot];
    return tex;
}

Texture2D<float4> depthView(uint slot)
{
    Texture2D<float4> tex = ResourceDescriptorHeap[slot];
    return tex;
}

// Records have a 12-byte stride. Preserve the individual clamps for the
// exceptional case where the last two offsets wrap or hit the ceiling.
uint3 readSample(uint address, uint shift)
{
    uint limit = 0x7fffffc0u - shift;
    if (address <= limit - 8u) return t2_4.Load3(address + shift);
    return uint3(t2_4.Load(min(address, limit) + shift),
                 t2_4.Load(min(address + 4u, limit) + shift),
                 t2_4.Load(min(address + 8u, limit) + shift));
}

uint mulHigh(uint a, uint b)
{
    // The high half of a 32-bit product, without requiring Int64ShaderOps.
    // Each cross product plus its carry is at most 0xffff0000.
    uint2 lo = uint2(a, b) & 0xffffu;
    uint2 hi = uint2(a, b) >> 16;
    uint ab = hi.x * lo.y + ((lo.x * lo.y) >> 16);
    uint ba = lo.x * hi.y + (ab & 0xffffu);
    return hi.x * hi.y + (ab >> 16) + (ba >> 16);
}

// Both axes share the divisor and its reciprocal estimate.
uint2 splitTile(uint2 xy, uint divisor, float inverse)
{
    // The divisor is uniform. Power-of-two tiles have an exact split.
    [branch] if (countbits(divisor) == 1u)
    {
        return xy >> firstbitlow(divisor);
    }
    precise float scaled = 4294966784.0f * inverse;
    uint estimate = uint(scaled);
    uint factor = estimate + mulHigh(estimate, (0u - divisor) * estimate);
    uint2 q = uint2(mulHigh(xy.x, factor), mulHigh(xy.y, factor));
    uint2 remainder = xy - q * divisor;
    [unroll] for (uint i = 0; i < 2; ++i)
    {
        bool2 carry = remainder >= divisor;
        remainder = select(carry, remainder - divisor, remainder);
        q += uint2(carry);
    }
    return q;
}

// Both material selectors are five bits wide. Codes 0, 30 and 31 map to zero.
static const uint materialFlags[32] = {
    0x00000u, 0x00001u, 0x00004u, 0x00002u, 0x00040u, 0x00010u, 0x00080u, 0x00008u,
    0x01000u, 0x00200u, 0x04000u, 0x08000u, 0x18000u, 0x00005u, 0x08001u, 0x18001u,
    0x00003u, 0x01001u, 0x0000cu, 0x0002cu, 0x0000au, 0x00422u, 0x00622u, 0x00240u,
    0x08040u, 0x08200u, 0x21000u, 0x21010u, 0x40000u, 0x02020u, 0x00000u, 0x00000u
};

// The two original decision trees visit the same 2x2x2 neighborhood, Z
// fastest. Test each successor independently, including -1 wrapping to 0.
// Unsigned bounds capped at 2^31 also enforce the signed nonnegative tests.
bool occupiedCell(Buffer<float4> cells, uint address)
{
    return (asuint(cells.Load(min(address, 0x07ffffffu)).x) & 0x20000000u) == 0u;
}

bool probe(uint slot, uint level, uint width, uint depth, uint3 base)
{
    Buffer<float4> cells = ResourceDescriptorHeap[slot];
    uint w = min(width, 0x80000000u);
    uint d = min(depth, 0x80000000u);
    uint plane = width * depth;
    uint origin = (level * width) * plane;
    bool2 validZ = uint2(base.z, base.z + 1u) < d;
    [unroll] for (uint i = 0; i < 2; ++i)
    {
        uint x = base.x + i;
        [unroll] for (uint j = 0; j < 2; ++j)
        {
            uint y = base.y + j;
            if (x < w && y < w)
            {
                uint row = origin + x * plane + y * depth;
                if (validZ.x && occupiedCell(cells, row + base.z)) return true;
                if (validZ.y && occupiedCell(cells, row + (base.z + 1u))) return true;
            }
        }
    }
    return false;
}

// A level starts at zero and is advanced at most 4096 times. Even with
// the maximum 12-byte shift, the whole row fits below the raw-view clamp.
float4 levelTransform(uint n, uint shift, out float zScale)
{
    uint offset = shift + 16u * n;
    zScale = grid.Load<float>(offset + 1292u);
    return grid.Load<float4>(offset + 1200u);
}

// Advance to the first enclosing level, or use the last available one.
// A false return denotes the original loop watchdog, distinct from a miss.
struct GridInfo
{
    uint shift, count;
    uint2 size;
    float4 first;
    float firstZ;
};

bool projectGrid(GridInfo info, float3 position, out float3 coord, out uint level)
{
    level = 0u;
    coord = mad(float3(info.first.ww, info.firstZ), position, info.first.xyz);
    [loop] while (!all(abs(coord) <= 1.0f) && info.count - 1u > level)
    {
        ++level;
        float zScale;
        float4 row = levelTransform(level, info.shift, zScale);
        if (level >= 4096u) return false;
        coord = mad(float3(row.ww, zScale), position, row.xyz);
    }
    return true;
}

bool probeGrid(uint slot, uint2 size, uint level, float3 coord)
{
    // The vote uses >= on all axes, including a point exactly on a corner.
    if (!WaveActiveAllTrue(!all(abs(coord) >= 1.0f))) return false;
    float3 local = mad(coord, 0.5f, 0.5f);
    int3 base = int3(mad(float3(size.xxy), local, -0.5f));
    return probe(slot, level, size.x, size.y, uint3(base));
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 gid : SV_GroupID)
{
    uint4 dispatch = roots[1];
    uint recordIndex = gid.x + dispatch.z;
    uint lane = WaveGetLaneIndex();
    uint v11 = recordIndex * 12u;
    uint v13 = dispatch.w >> 18u;
    uint v14 = v13 & 12u;
    uint v15 = 2147483584u - v14;
    uint v19 = min(v11, v15) + v14;
    float3 record = records.Load<float3>(v19);
    uint packedPixel = asuint(record.x);
    uint packedNormal = asuint(record.z);
    uint layerCount = frame[31].y;

    // Decode the 13-bit pixel coordinates and three normal components.
    uint v39 = (packedNormal >> 8u) & 0xffu;
    uint v41 = packedNormal & 255u;
    uint v43 = (packedNormal >> 16u) & 0xffu;
    uint pixelY = (packedPixel >> 13u) & 0x1fffu;
    uint pixelX = packedPixel & 8191u;
    float v47 = asfloat(0x3b808081u) * float(v39);
    float v48 = asfloat(0x3b808081u) * float(v41);
    float v49 = asfloat(0x3b808081u) * float(v43);
    uint v50 = pixelY * 2438952949u;
    uint v51 = pixelX * 2438952949u;
    float v52 = mad(v47, 2.0f, -1.0f);
    float v53 = mad(v48, 2.0f, -1.0f);
    float v54 = mad(v49, 2.0f, -1.0f);
    uint v55 = v50 + 1013904223u;
    float v57 = v52 * v52;
    uint v58 = v55 * 2438952949u;
    uint v59 = v58 + v51;
    uint v61 = v59 + 1013904223u;
    uint v62 = v61 * 2438952949u;
    uint v64 = v62 + v55;
    uint v65 = v64 >> 16u;
    float v66 = rsqrt(mad(v54, v54, mad(v53, v53, v57)));
    uint v67 = v65 ^ v64;
    uint v68 = v61 >> 16u;
    uint v69 = v67 * 2438952949u;
    uint v70 = v68 ^ v61;
    uint v71 = v69 + v70;
    uint v72 = v71 * 2438952949u;
    precise float normalZ = v54 * v66;
    precise float normalX = v53 * v66;
    precise float normalY = v52 * v66;
    float v76 = 0.5f + float(pixelX);
    uint v77 = v72 + v67;
    uint v78 = v77 >> 16u;
    float v81 = (normalZ >= 0.0f) ? 1.0f : -1.0f;
    float v84 = v81 * normalX;
    precise float v86 = 1.0f / mad(v54, v66, v81);
    precise float v87 = normalY * v86;
    float v89 = (normalY == 0.0f) ? 0.0f : v87;
    precise float v91 = v86 * normalX;
    float v92 = (normalX == 0.0f) ? 0.0f : v91;
    float v93 = 0.5f + float(pixelY);
    float v95 = v89 * normalX;
    float v96 = mad(v92, v84, -1.0f);
    float v98 = -v81;
    float v99 = mad(v89, normalY, v98);
    float v100 = v81 * v95;

    // Each wave clears 128 entries per layer. The stride is dispatch uniform.
    if (layerCount != 0u)
    {
        uint2 extent = grid.Load2(1796u + ((dispatch.w >> 28u) & 12u));
        uint stride = extent.x * extent.y;
        float4 empty = asfloat(0x0000ffffu).xxxx;
        [loop] for (uint layer = 0u; layer < min(layerCount, 4096u); ++layer)
        {
            uint start = ((layer * stride + recordIndex) << 7u) + lane;
            tiles[min(start,       0x7ffffffu)] = empty;
            tiles[min(start + 32u, 0x7ffffffu)] = empty;
            tiles[min(start + 64u, 0x7ffffffu)] = empty;
            tiles[min(start + 96u, 0x7ffffffu)] = empty;
        }
    }

    uint v203 = v78 ^ v77;
    uint v204 = v71 >> 16u;
    uint v205 = packedNormal >> 24u;
    uint v206 = packedPixel >> 26u;
    bool tileValid = WaveActiveAllTrue(record.y >= 0.0f);
    if (tileValid)
    {
        bool leader = 0u == lane;
        // This vote is uniform across the whole 32-thread group. Publish
        // the allocator, the appended samples and the CDF at uniform points.
        if (leader) nextEntry = 0u;
        GroupMemoryBarrierWithGroupSync();

        // Read the viewport and both scales together, once per valid tile.
        float4 viewport = t1_128.Load<float4>(68u + ((dispatch.w & 3u) << 2u));
        float2 scale = viewport.zw;
        float v94 = scale.x * v76;
        float v97 = scale.y * v93;

        uint v219 = reversebits(lane);
        uint v220 = v71 & 65535u;
        uint v223 = v204 ^ v220;
        uint v224 = (packedNormal >> 24u) & 0x7u;
        uint v225 = (packedNormal >> 24u) & 0x3u;
        float4 v226 = t2_20.Load(int3(pixelX, pixelY, 0u));
        uint v232 = v203 ^ v219;
        float v233 = 0.5f + float(lane);
        float v234 = 0.03125f * v233;
        float v235 = float(v232);
        float v236 = float(v223);
        uint v245 = dispatch.w >> 28u;
        uint v246 = v245 & 12u;
        uint v247 = 1796u + v246;
        uint3 tileGrid = grid.Load3(v247);
        float v252 = asfloat(0x2f800000u) * v235;
        float v253 = asfloat(0x37800000u) * v236;
        float v256 = frac(mad(asfloat(0x37800000u), v236, v234));
        float v258 = (v256 >= 1.0f) ? asfloat(0x3f7fffffu) : v256;
        float v259 = -trunc(v252);
        float v260 = mad(asfloat(0x2f800000u), v235, v259);
        float v261 = sqrt(v258);
        float v262 = 1.0f - v258;
        float v263 = float(tileGrid.x);
        float v265 = v260 - round(v260);
        float v266 = v265 * asfloat(0x40c90fdbu);
        float v268 = float(tileGrid.y);
        float v270 = cos(v266) * v261;
        float v272 = sqrt(v262);
        float v273 = sin(v266) * v261;
        float v275 = v270 * v96;
        float v276 = v270 * v100;
        float v277 = v270 * v84;
        float v281 = mad(v272, normalX, mad(v273, v95, v275));
        uint v282 = asuint(v281);
        float v283 = mad(v272, normalY, mad(v273, v99, v276));
        uint v284 = asuint(v283);
        float v285 = mad(normalZ, v272, mad(v273, normalY, v277));

        // The four neighbors share a sample origin and the center depth.
        uint originX = uint(int(mad(mad(scale.x, v226.x, v94), v263, -0.5f)));
        uint originY = uint(int(mad(mad(scale.y, v226.y, v97), v268, -0.5f)));
        float depthBias = asfloat(frame[16]).w;
        precise float v366 = 1.0f / max(asfloat(0x3727c5acu), record.y);
        bool v479 = (v224 == 2u) || (v225 == 1u);

        // Accumulate the neighboring records before weighting this direction.
        uint v293 = 0u;
        float v294 = 0.0f;
        float v295 = 0.0f;
        float v296 = 0.0f;
        float v297 = 0.0f;
        float v298 = 0.0f;
        float v299 = 0.0f;
        float v300 = 0.0f;
        float v301 = 0.0f;
        float v516;
        float v517;
        float v518;
        float v519;
        float v520;
        float v521;
        float v522;
        float v523;
        [loop] while (true)
        {
            uint v302 = v293 + originX;
            uint v304 = 0u;
            float v305 = v294;
            float v306 = v295;
            float v307 = v296;
            float v308 = v297;
            float v309 = v298;
            float v310 = v299;
            float v311 = v300;
            float v312 = v301;
            [loop] while (true)
            {
                uint v313 = v304 + originY;
                uint v314 = v313 | v302;
                bool v315 = int(v314) < int(0u);
                if (v315)
                {
                    v516 = v305;
                    v517 = v306;
                    v518 = v307;
                    v519 = v308;
                    v520 = v309;
                    v521 = v310;
                    v522 = v311;
                    v523 = v312;
                }
                else
                {
                    bool v319 = (tileGrid.y <= v313) || (tileGrid.x <= v302);
                    if (v319)
                    {
                        v516 = v305;
                        v517 = v306;
                        v518 = v307;
                        v519 = v308;
                        v520 = v309;
                        v521 = v310;
                        v522 = v311;
                        v523 = v312;
                    }
                    else
                    {
                        uint v321 = tileGrid.x * v313;
                        uint v322 = v321 + v302;
                        uint neighborAddress = v322 * 12u;
                        uint v324 = dispatch.w >> 20u;
                        uint v325 = v324 & 12u;
                        uint3 neighbor = readSample(neighborAddress, v325);
                        uint v330 = neighbor.x;
                        float v335 = asfloat(neighbor.y);
                        uint v340 = neighbor.z;
                        if ((!(v335 >= 0.0f)))
                        {
                            v516 = v305;
                            v517 = v306;
                            v518 = v307;
                            v519 = v308;
                            v520 = v309;
                            v521 = v310;
                            v522 = v311;
                            v523 = v312;
                        }
                        else
                        {
                            // Fetch the two records while decoding the normal.
                            uint v466 = min(v322, 0x7ffffffu);
                            float4 v467 = t2_18.Load(v466);
                            float4 v470 = t2_17.Load(v466);
                            uint v343 = (v340 >> 8u) & 0xffu;
                            uint v345 = v340 & 255u;
                            uint v347 = (v340 >> 16u) & 0xffu;
                            uint v349 = (v340 >> 24u) & 0x3u;
                            uint v350 = v330 & 8191u;
                            float v351 = asfloat(0x3b808081u) * float(v343);
                            float v352 = asfloat(0x3b808081u) * float(v345);
                            float v353 = asfloat(0x3b808081u) * float(v347);
                            uint v354 = (v330 >> 13u) & 0x1fffu;
                            uint v355 = (v340 >> 24u) & 0x7u;
                            float v356 = mad(v351, 2.0f, -1.0f);
                            float v357 = mad(v352, 2.0f, -1.0f);
                            float v358 = mad(v353, 2.0f, -1.0f);
                            float v361 = v356 * v356;
                            float v363 = v335 + depthBias;
                            uint v365 = v322 >> 5u;
                            uint v367 = v365 & 134217720u;
                            float v368 = v363 - record.y;
                            float v370 = v335 - record.y;
                            float v371 = rsqrt(mad(v358, v358, mad(v357, v357, v361)));
                            float v373 = abs(v368) * v366;
                            float v375 = abs(v370) * v366;
                            precise float v376 = v358 * v371;
                            precise float v377 = v357 * v371;
                            precise float v378 = v356 * v371;
                            float v380 = v377 * v281;
                            float v383 = (0.0f <= v376) ? 1.0f : -1.0f;
                            float v385 = v383 * v377;
                            float v386 = mad(v376, v285, mad(v378, v283, v380));
                            precise float v387 = 1.0f / mad(v358, v371, v383);
                            float v389 = 1.0f - abs(v386);
                            float v390 = sqrt(v389);
                            precise float v391 = v378 * v387;
                            float v393 = (v378 == 0.0f) ? 0.0f : v391;
                            precise float v394 = v387 * v377;
                            float v395 = (v377 == 0.0f) ? 0.0f : v394;
                            float v396 = v393 * v377;
                            float v398 = -v383;
                            float v400 = normalY * v378;
                            float v401 = v383 * v396;
                            float v402 = mad(v395, v385, -1.0f) * v281;
                            float v403 = v396 * v281;
                            float v408 = mad(v385, v285, mad(v401, v283, v402));
                            float v410 = mad(v378, v285, mad(mad(v393, v378, v398), v283, v403));
                            float v413 = abs(v408);
                            float v414 = abs(v410);
                            float v416 = min(v413, v414);
                            uint v418 = 0x80000000u & asuint(v410);
                            uint v419 = 0x80000000u & asuint(v408);
                            float v420 = asfloat(0x1f800000u) + max(v413, v414);
                            precise float v421 = 1.0f / v420;
                            precise float v422 = v416 * v421;
                            float v424 = (v416 == 0.0f) ? 0.0f : v422;
                            float v426 = mad(mad(v424, asfloat(0xbccdf082u), asfloat(0x3d2ba368u)), v424, asfloat(0x3db4962eu));
                            float v428 = mad(mad(v426, v424, asfloat(0xbe7d450eu)), v424, asfloat(0x3bc9c25au));
                            float v429 = mad(v428, v424, asfloat(0x3f22dfbeu));
                            float v430 = -v429;
                            bool v433 = 0.0f > v386;
                            float v434 = (v413 < v414) ? mad(v430, v424, asfloat(0x3f7fffbcu)) : mad(v429, v424, asfloat(0x36887c4bu));
                            float v435 = -v434;
                            float v436 = mad(v390, v435, v390);
                            float v440 = v434 * v390;
                            float v443 = 1.0f - v436;
                            uint v445 = v433 ? asuint(mad(v435, v390, 1.0f)) : asuint(v436);
                            float v446 = 0.5f + float(v350);
                            uint v447 = v433 ? asuint(v443) : asuint(v440);
                            uint v448 = v445 ^ v419;
                            uint v449 = v322 << 3u;
                            uint v451 = v447 ^ v418;
                            uint v452 = v449 & 2040u;
                            float v453 = -v446;
                            float v456 = 0.5f + float(v354);
                            float v457 = asfloat(v448);
                            float v458 = asfloat(v451);
                            float v459 = v457 - v458;
                            float v460 = v458 + v457;
                            float v461 = v263 * mad(scale.x, v453, v94);
                            float v462 = -v456;
                            float v473 = v268 * mad(scale.y, v462, v97);
                            float v476 = v473 * v473;
                            bool v481 = (v355 == 2u) || (v349 == 1u);
                            bool v482 = v481 ? (!v479) : v479;
                            float v483 = v482 ? v305 : 1.0f;
                            uint v485 = v367 | min(7u, uint(mad(v459, 4.0f, 4.0f)));
                            uint v486 = v452 | min(7u, uint(mad(v460, 4.0f, 4.0f)));
                            float4 v489 = t2_19.Load(int3(v486, v485, 0u));
                            float v493 = min(v375, v373) * 4.0f;
                            precise float v495 = 1.0f / mad(0.25f, mad(v461, v461, v476), 1.0f);
                            float v496 = 1.0f - saturate(v493);
                            float v497 = v496 * max(0.0f, mad(normalZ, v376, mad(normalX, v377, v400)));
                            float v498 = v309 + v496;
                            precise float v499 = v495 * v496;
                            float v501 = (v496 == 0.0f) ? 0.0f : v499;
                            float v502 = (0.0f < v386) ? 1.0f : 0.0f;
                            float v503 = v501 * v502;
                            float v504 = mad(v501, v502, v311);
                            float v507 = mad(v496, float(asuint(v467.y)), v310);
                            float v508 = mad(float(asuint(v470.x)), v497, v312);
                            float v509 = mad(v503, v489.z, v306);
                            float v510 = mad(v503, v489.y, v307);
                            float v511 = mad(v503, v489.x, v308);
                            v516 = v483;
                            v517 = v509;
                            v518 = v510;
                            v519 = v511;
                            v520 = v498;
                            v521 = v507;
                            v522 = v504;
                            v523 = v508;
                        }
                    }
                }
                uint v524 = v304 + 1u;
                if (v524 == 2u)
                {
                    break;
                }
                else
                {
                    v304 = v524;
                    v305 = v516;
                    v306 = v517;
                    v307 = v518;
                    v308 = v519;
                    v309 = v520;
                    v310 = v521;
                    v311 = v522;
                    v312 = v523;
                    continue;
                }
            }
            uint v527 = v293 + 1u;
            if (v527 == 2u)
            {
                break;
            }
            else
            {
                v293 = v527;
                v294 = v516;
                v295 = v517;
                v296 = v518;
                v297 = v519;
                v298 = v520;
                v299 = v521;
                v300 = v522;
                v301 = v523;
                continue;
            }
        }
        bool v530 = 0.0f < v522;
        float v553;
        float v554;
        float v555;
        if (v530)
        {
            uint4 v533 = roots[1];
            uint v535 = v533.w >> 2u;
            uint v536 = v535 & 12u;
            float4 v537 = float4(t1_130.Load<float>(v536), 0.0f, 0.0f, 0.0f);
            precise float v539 = 1.0f / v522;
            precise float v540 = v519 * v539;
            bool v541 = v519 == 0.0f;
            float v542 = v541 ? 0.0f : v540;
            precise float v543 = v518 * v539;
            bool v544 = v518 == 0.0f;
            float v545 = v544 ? 0.0f : v543;
            precise float v546 = v517 * v539;
            bool v547 = v517 == 0.0f;
            float v548 = v547 ? 0.0f : v546;
            float v549 = v537.x * v542;
            float v550 = v537.x * v545;
            float v551 = v537.x * v548;
            v553 = v551;
            v554 = v550;
            v555 = v549;
        }
        else
        {
            v553 = v517;
            v554 = v518;
            v555 = v519;
        }
        precise float v556 = 1.0f / v520;
        float v557 = mad(0.25f, v523, 0.5f);
        bool v558 = 0.0f < v520;
        uint v559 = uint(v557);
        precise float v560 = v520 * v556;
        precise float v561 = 1.0f / v560;
        precise float v562 = v521 * v561;
        float v563 = asfloat(0x3b808081u) * v562;
        float v564 = v558 ? v563 : v521;
        float v565 = asfloat(0x3f372474u) * v554;
        float v566 = mad(asfloat(0x3e59999au), v555, v565);
        float v567 = float(v559);
        float v568 = mad(asfloat(0x3d93a92au), v553, v566);
        float v569 = 0.125f * v567;
        float coverage = v530 ? saturate(v569) : 0.0f;
        float v572 = v568 * v272;
        float sampleWeight = v530 ? v572 : v272;
        bool valid = 0.0f < sampleWeight;
        if (valid)
        {
            float v578 = abs(v270);
            float v579 = abs(v273);
            float v581 = min(v578, v579);
            float v582 = 1.0f - v272;
            float v584 = asfloat(0x1f800000u) + max(v578, v579);
            uint v585 = 0x80000000u & asuint(v270);
            uint v586 = 0x80000000u & asuint(v273);
            float v587 = sqrt(v582);
            precise float v588 = 1.0f / v584;
            precise float v589 = v581 * v588;
            float v591 = (v581 == 0.0f) ? 0.0f : v589;
            float v593 = mad(mad(v591, asfloat(0xbccdf082u), asfloat(0x3d2ba368u)), v591, asfloat(0x3db4962eu));
            float v595 = mad(mad(v593, v591, asfloat(0xbe7d450eu)), v591, asfloat(0x3bc9c25au));
            float v596 = mad(v595, v591, asfloat(0x3f22dfbeu));
            float v598 = -v596;
            float v600 = (v578 < v579) ? mad(v598, v591, asfloat(0x3f7fffbcu)) : mad(v596, v591, asfloat(0x36887c4bu));
            float v601 = v600 * v587;
            float v603 = -v600;
            uint v606 = asuint(v601) ^ v586;
            uint v607 = asuint(mad(v603, v587, v587)) ^ v585;
            uint entry;
            InterlockedAdd(nextEntry, 1u, entry);
            float v610 = asfloat(v607);
            float v611 = asfloat(v606);
            float v612 = v610 - v611;
            float v613 = v611 + v610;
            uint v618 = f32tof16(mad(v612, 0.5f, 0.5f)) << 16u;
            uint v619 = f32tof16(mad(v613, 0.5f, 0.5f)) & 65535u;
            uint v620 = v618 | v619;
            sampleTable[entry] = uint2(asuint(sampleWeight), v620);
        }

        // The quantized weights add modulo 2^32. Preserve the atomic slot
        // order for both floating-point moments and the cumulative weights.
        uint weightSum = WaveActiveSum(coverage > 0.0f ? uint(255.0f * coverage) : 0u);
        uint sampleCount = WaveActiveCountBits(valid);
        float totalWeight = asfloat(0x39008081u) * float(weightSum);
        GroupMemoryBarrierWithGroupSync();
        uint laneDeviation = 0u;
        if (leader)
        {
            float sum = asfloat(sampleTable[0].x);
            float sumSquares = sum * sum;
            // The translated CDF starts a separate running sum at slot one.
            float cumulative = 0.0f;
            [loop] for (uint i = 1u; i < sampleCount; ++i)
            {
                float weight = asfloat(sampleTable[i].x);
                cumulative = weight + cumulative;
                sumSquares = mad(weight, weight, sumSquares);
                sum = weight + sum;
                sampleTable[i].x = asuint(cumulative);
            }
            precise float inverse = 1.0f / float(sampleCount);
            precise float mean = sum == 0.0f ? 0.0f : sum * inverse;
            precise float secondMoment = sumSquares == 0.0f ? 0.0f : sumSquares * inverse;
            laneDeviation = asuint(sqrt(abs(mad(-mean, mean, secondMoment))));
        }
        GroupMemoryBarrierWithGroupSync();
        uint groupDeviation = WaveReadLaneFirst(laneDeviation);
        float v700 = 1.0f - totalWeight;
        float v701 = max(0.0f, v700);
        float v725;
        if (0.0f >= totalWeight)
        {
            v725 = v701;
        }
        else
        {
            float4 v703 = t2_21.Load(int3(0u, 0u, 0u));
            uint v706 = groupDeviation;
            uint4 v707 = roots[1];
            uint v709 = v707.w >> 2u;
            uint v710 = v709 & 12u;
            float4 v711 = float4(t1_130.Load<float>(v710), 0.0f, 0.0f, 0.0f);
            float v716 = asfloat(0xbfb8aa3bu) * asfloat(v706);
            float v717 = v711.x * v716;
            float v718 = v717 * v703.x;
            precise float v721 = 1.0f - exp2((asfloat(frame[28]).y * v718));
            float v722 = v721 * v701;
            v725 = v722;
        }
        float tileSize = float(tileGrid.z);
        uint tileBits = asuint(tileSize);
        uint4 v740 = frame[27];
        float v744 = asfloat(0xbf59999au) + abs(mad(v97, 2.0f, -1.0f));
        precise float v745 = 1.0f / viewport.y;
        float v746 = viewport.y * v744;
        precise float v750 = asfloat(0x40d55555u) * v745;
        uint v751 = asuint(v750);
        precise float v752 = asfloat(0x40d55558u) * v745;
        uint v753 = asuint(v752);
        float v755 = -mad(asfloat(0xbe19999au), viewport.y, viewport.x);
        float v757 = asfloat(0x3c2aaaabu) * float(v740.z);
        uint v758 = 0x7fffffffu & v751;
        uint v760 = 0x7fffffffu & v753;
        uint v761 = isinf(v750) ? v758 : v751;
        float v764 = asfloat(v761) * mad(viewport.x, abs(mad(v94, 2.0f, -1.0f)), v755);
        uint v766 = isinf(v752) ? v760 : v753;
        float v767 = 0.5f * saturate(v764);
        float v769 = asfloat(v766) * v746;
        float v771 = 0.5f * saturate(v769);
        precise float invTileSize = 1.0f / tileSize;
        uint invTileBits = asuint(invTileSize);
        float v775 = max(v725, v757);
        float v780 = -4.0f + v567;
        uint2 tile = splitTile(uint2(pixelX, pixelY), tileGrid.z, invTileSize);
        uint v810 = v206 & 2u;
        float v813 = v780 * -0.5f;
        float v815 = -0.5f + v564;
        float v816 = 0.5f * saturate(v813);
        float v817 = v815 + v815;
        float v819 = max(saturate(v817), v816);
        float v820 = 1.0f - v516;
        float v822 = (v559 > 1u) ? max(v819, v820) : v819;
        bool stable = asfloat(0x3c23d70au) > v822;
        uint v848;
        if (v810 != 0u)
        {
            v848 = 0u;
        }
        else
        {
            float4 v825 = t2_22.Load(int3(tile.x, tile.y, 0u));
            uint v827 = v205 & 23u;
            float4 v830 = t2_23.Load(int3(tile.x, tile.y, 0u));
            float v833 = v825.x - v830.x;
            precise float v834 = 1.0f / max(asfloat(0x38d1b717u), v825.x);
            float v835 = v833 * v834;
            float v837 = asfloat(0x40d55555u) * saturate(v835);
            float v838 = saturate(v837);
            float v839 = 0.5f * v838;
            bool v840 = (v827 == 3u) || (v224 == 3u);
            float v842 = v840 ? v839 : v838;
            float v844 = max(v842, v822) * float(layerCount);
            v848 = uint(int(v844));
        }
        float v849 = abs(v281);
        float v850 = abs(v283);
        float v852 = min(v849, v850);
        uint v853 = v206 << 3u;
        float v855 = asfloat(v740.w) + max(v775, max(v767, v771));
        uint v857 = v853 ^ 0xffffffffu;
        uint v858 = 8u & v857;
        float v859 = asfloat(0x1f800000u) + max(v849, v850);
        uint v860 = v858 + 88u;
        precise float v863 = 1.0f / v859;
        uint4 binGrid = frame[4];
        float v868 = saturate(v855) * float(v860);
        uint v869 = recordIndex << 7u;
        precise float v871 = v852 * v863;
        float v873 = (v852 == 0.0f) ? 0.0f : v871;
        uint contribution = WaveReadLaneFirst(uint(v868));
        float v876 = 1.0f - abs(v285);
        float v878 = sqrt(v876);
        float v879 = mad(mad(asfloat(0xbccdf082u), v873, asfloat(0x3d2ba368u)), v873, asfloat(0x3db4962eu));
        float v881 = mad(mad(v879, v873, asfloat(0xbe7d450eu)), v873, asfloat(0x3bc9c25au));
        float v882 = mad(v881, v873, asfloat(0x3f22dfbeu));
        float v884 = -v882;
        bool v886 = 0.0f > v285;
        float v887 = (v849 < v850) ? mad(v884, v873, asfloat(0x3f7fffbcu)) : mad(v882, v873, asfloat(0x36887c4bu));
        float v888 = -v887;
        float v889 = mad(v878, v888, v878);
        float v893 = v887 * v878;
        float v895 = 1.0f - v889;
        uint v897 = v886 ? asuint(mad(v888, v878, 1.0f)) : asuint(v889);
        uint v898 = 0x80000000u & v284;
        uint v899 = v886 ? asuint(v895) : asuint(v893);
        uint v900 = 0x80000000u & v282;
        uint v901 = v899 ^ v898;
        uint v902 = v897 ^ v900;
        float v903 = asfloat(v901);
        float v904 = mad(v903, 0.5f, 0.5f);
        float v905 = asfloat(v902);
        float v906 = mad(v905, 0.5f, 0.5f);
        bool v907 = 0.5f < v904;
        bool v908 = 0.5f < v906;
        bool v909 = v908 && v907;
        uint v910 = v909 ? 1u : 0u;
        bool v912 = (0.5f > v906) && v907;
        uint v913 = v912 ? 2u : v910;
        float v916 = abs(v905) + -0.5f;
        float v918 = abs(v903) + -0.5f;
        float v919 = v918 * 0.5f;
        bool v923 = (0.5f > v904) && v908;
        uint v924 = v923 ? 3u : v913;
        uint v928 = 4u | v924;
        bool v929 = 0.0f < mad(0.5f, v916, v919);
        uint v930 = v929 ? v928 : v924;
        uint v931 = uint(mad(4095.5f, v903, 4095.5f)) << 13u;
        uint v932 = v930 << 26u;
        uint v933 = v931 | uint(mad(4095.5f, v905, 4095.5f));
        uint v934 = v933 | v932;
        uint v935 = v869 + lane;
        float v936 = asfloat(v934);
        samples[min(v935, 0x7ffffffu)] = float4(v936, v936, v936, v936);
        bool v13001;
        uint v11581;
        uint v11582;
        float v11583;
        if (layerCount < 2u)
        {
            bool v11578 = int(1u) > int(v848);
            v13001 = v11578;
            v11581 = v282;
            v11582 = v284;
            v11583 = v285;
        }
        else
        {
            // Correct the tile reciprocal once for all depth gathers.
            uint v1921 = tileBits & 0x7fffffu;
            uint v1922 = v1921 | 0x800000u;
            uint v1923 = (tileBits >> 23u) & 0xffu;
            uint v1924 = v1923 - 1u;
            uint v1926 = invTileBits & 0x7fffffu;
            uint v1927 = v1926 | 0x800000u;
            uint v1928 = v1922 * v1927;
            uint v1929 = invTileBits & 0x7fffffffu;
            uint v1931 = tileBits & 2139095040u;
            float v1933 = asfloat(v1929) * asfloat(v1931);
            float v1934 = v1933 * asfloat(0x34000000u);
            float v1936 = float(int(v1928)) * v1934;
            uint v1939 = invTileBits - uint(int(round(v1936)));
            uint v1940 = v1939 & 0x7fffffu;
            uint v1941 = v1940 | 0x800000u;
            uint v1942 = v1922 * v1941;
            uint v1943 = v1942 << 1u;
            uint v1944 = 0u - v1922;
            bool v1945 = int(v1943) > int(v1922);
            uint v1946 = v1945 ? 1u : 0u;
            uint v1947 = v1939 - v1946;
            bool v1948 = int(v1943) < int(v1944);
            uint v1949 = v1948 ? 1u : 0u;
            uint v1950 = v1947 + v1949;
            uint correctedBits = (v1924 <= 250u) ? v1950 : invTileBits;
            uint v939 = dispatch.x >> 5u;
            uint v940 = v939 << 2u;
            uint v941 = v940 + 224u;
            uint4 v942 = uint4(descriptors.Load(v941), 0u, 0u, 0u);
            uint v944 = v942.x & 0xfffffffu;
            uint depthSlot = min(v944, 999999u);
            uint v949 = v940 + 200u;
            uint4 v950 = uint4(descriptors.Load(v949), 0u, 0u, 0u);
            uint v952 = v950.x & 0xfffffffu;
            uint voxelSlot = min(v952, 999999u);
            uint v956 = binGrid.y * binGrid.x;
            uint v957 = 32u + lane;
            uint4 v958 = frame[2];
            float v961 = asfloat(frame[6]).x;
            float v963 = (view[12]).z;
            uint4 v964 = features[116];
            uint4 v966 = features[157];
            uint4 v969 = features[147];
            uint v971 = tile.y + 1u;
            uint v972 = tile.x + 1u;
            uint v973 = tileGrid.z * v971;
            float4 v974 = (camera[3]);
            float v978 = asfloat(features[177]).y;
            bool v979 = v966.z == 0u;
            float v980 = asfloat(v969.x);
            bool v983 = (v980 < -1.0f) || (v980 > -1.0f);
            bool v984 = v966.w == 0u;
            uint v985 = tileGrid.z * v972;
            uint v986 = v958.z * 2438952949u;
            uint v987 = v986 + 1013904223u;
            bool v990 = (v978 < -1.0f) || (v978 > -1.0f);

            // The layer loop shares the wave-wide bounds test. The inner retry
            // loop reuses the projection and visits a new pixel in the tile.
            uint v992 = 0u;
            uint layerIndex = 1u;
            uint layerLimit = v848;
            uint v995 = v282;
            uint v996 = v284;
            float v997 = v285;
            uint v11473;
            uint v11474;
            uint v11475;
            float v11476;
            [loop] while (true)
            {
                bool v998 = layerIndex < layerLimit;
                uint v999 = v956 * layerIndex;
                uint v1000 = v999 + recordIndex;
                bool v1001 = WaveActiveAllTrue(v998);
                if (v1001)
                {
                    float v1004 = viewport.y + -1.0f;
                    uint v1005 = tileGrid.z * tile.x;
                    float v1006 = viewport.x + -1.0f;
                    uint v1010 = tileGrid.z * tile.y;
                    float v1014 = min(float(v985), v1006) - float(v1005);
                    float v1015 = min(float(v973), v1004) - float(v1010);
                    float v1016 = 0.5f * v1014;
                    float v1017 = 0.5f * v1015;
                    uint v1018 = uint(v1016);
                    uint v1019 = uint(v1017);
                    uint v1020 = v1018 + v1005;
                    float v1021 = float(v1020);
                    float v1022 = float(v1018);
                    uint v1023 = v1019 + v1010;
                    uint v1024 = tile.y * 2438952949u;
                    float v1025 = float(v1023);
                    uint v1026 = v1024 + 1013904223u;
                    uint v1027 = tile.x * 2438952949u;
                    uint v1028 = v1026 * v987;
                    uint v1029 = layerIndex * 2438952949u;
                    uint v1030 = v1028 + v1027;
                    uint v1031 = v1029 + 1013904223u;
                    uint v1032 = v1030 + 1013904223u;
                    uint v1033 = v1032 * v1031;
                    uint v1034 = v1033 + v1026;
                    float v1035 = float(v1019);
                    uint v1036 = v1032 * v1034;
                    uint v1037 = v1034 >> 16u;
                    uint v1038 = v1036 + v1031;
                    uint v1039 = v1034 * v1038;
                    uint v1040 = v1032 >> 16u;
                    uint v1041 = v1039 + v987;
                    uint v1042 = v1037 ^ v1034;
                    uint v1043 = v1041 >> 16u;
                    uint v1044 = v1040 ^ v1032;
                    uint v1045 = v1043 ^ v1041;
                    uint v1046 = v1042 * v1045;
                    uint v1047 = v1046 + v1044;
                    uint v1048 = v1047 & 63u;
                    float v1049 = float(v1048);
                    float v1052 = frac(mad(asfloat(0x3f413fa9u), v1049, 0.5f));
                    float v1054 = (v1052 >= 1.0f) ? asfloat(0x3f7fffffu) : v1052;
                    float v1055 = frac(mad(asfloat(0x3f11e10du), v1049, 0.5f));
                    float v1057 = (v1055 >= 1.0f) ? asfloat(0x3f7fffffu) : v1055;
                    float v1060 = v961 * mad(v1054, 2.0f, -1.0f);
                    float v1061 = v961 * mad(v1057, 2.0f, -1.0f);
                    uint v1062 = dispatch.w & 3u;
                    uint v1063 = v1062 << 2u;
                    uint v1064 = 8u + v1063;
                    float4 projection0 = t1_128.Load<float4>(v1064);
                    uint v1068 = 24u + v1063;
                    float4 projection1 = t1_128.Load<float4>(v1068);
                    uint v1074 = 40u + v1063;
                    float4 projection2 = float4(t1_128.Load<float3>(v1074), 0.0f);
                    uint sampleX = uint(min(mad(v1022, v1060, v1021), v1006));
                    uint sampleY = uint(min(mad(v1035, v1061, v1025), v1004));
                    float v1085 = float(sampleX);
                    float v1086 = float(sampleY);
                    uint v1087 = sampleY >> 4u;
                    float v1088 = v1085 + 0.5f;
                    float v1089 = v1088 * 2.0f;
                    float v1090 = v1086 + 0.5f;
                    float v1091 = mad(v1089, viewport.z, -1.0f);
                    float v1093 = mad(mad(v1090, -2.0f, -0.0f), viewport.w, 1.0f);
                    float v1099 = mad(projection2.x, v1091, mad(projection2.y, v1093, projection2.z));
                    float4 v1100 = t2_12.Load(int3(sampleX, sampleY, 0u));
                    uint v1102 = dispatch.w & 12u;
                    uint v1103 = 900u + v1102;
                    uint4 v1104 = uint4(t1_129.Load2(v1103), 0u, 0u);
                    uint v1107 = v1104.y + 0xffffffffu;
                    uint v1108 = v1104.x + 0xffffffffu;
                    uint v1110 = (v1107 < v1087) ? v1107 : v1087;
                    uint v1112 = (v1108 < sampleX) ? v1108 : sampleX;
                    uint4 v1113 = t2_8.Load(int3(v1112, v1110, 0u));
                    uint v1115 = sampleY & 15u;
                    uint v1116 = 1u << v1115;
                    uint v1117 = v1113.x & v1116;
                    uint4 v1119 = t2_7.Load(int3(sampleX, sampleY, 0u));
                    float4 v1121 = t2_9.Load(int3(sampleX, sampleY, 0u));
                    float4 v1123 = t2_14.Load(int3(sampleX, sampleY, 0u));
                    float v1127 = 255.0f * v1121.w;
                    float4 v1128 = t2_11.Load(int3(sampleX, sampleY, 0u));
                    uint v1132 = uint(v1127);
                    float4 v1133 = t2_13.Load(int3(sampleX, sampleY, 0u));
                    float4 v1138 = t2_15.Load(int3(sampleX, sampleY, 0u));
                    uint materialCode = v1132 & 31u;
                    float v1144 = 255.0f * v1123.y;
                    float v1145 = 255.0f * v1123.z;
                    float v1146 = 255.0f * v1123.w;
                    uint v1150 = uint(v1145) << 8u;
                    uint v1151 = v1150 | uint(v1144);
                    uint v1152 = uint(v1146) << 16u;
                    uint v1153 = v1151 | v1152;
                    uint v1154 = v1151 & 4095u;
                    uint v1155 = (v1153 >> 12u) & 0xfffu;
                    float v1158 = asfloat(0x39800801u) * float(v1154);
                    float v1159 = asfloat(0x39800801u) * float(v1155);
                    float v1160 = mad(v1158, 2.0f, -1.0f);
                    float v1161 = mad(v1159, 2.0f, -1.0f);
                    float v1163 = 1.0f - abs(v1160);
                    float v1166 = v1163 - abs(v1161);
                    float v1167 = -v1166;
                    uint v1169 = asuint(saturate(v1167));
                    uint v1170 = v1169 ^ 0x80000000u;
                    uint v1171 = (0.0f <= v1160) ? v1170 : v1169;
                    float v1174 = v1160 + asfloat(v1171);
                    uint v1175 = (0.0f <= v1161) ? v1170 : v1169;
                    float v1177 = v1161 + asfloat(v1175);
                    float v1178 = v1177 * v1177;
                    float v1181 = max(mad(v1166, v1166, mad(v1174, v1174, v1178)), asfloat(0x00800000u));
                    float v1182 = rsqrt(v1181);
                    float v1183 = 255.0f * v1133.z;
                    float v1185 = v1174 * v1182;
                    float v1186 = 255.0f * v1133.w;
                    float v1187 = v1177 * v1182;
                    float v1188 = v1166 * v1182;
                    uint v1190 = uint(v1186) << 8u;
                    uint material = materialFlags[materialCode];
                    uint v1283 = v1190 | uint(v1183);
                    uint v1284 = v1132 & 128u;
                    float v1285 = 1.0f - v1133.y;
                    uint v1286 = dispatch.w & 12u;
                    uint v1287 = 1804u + v1286;
                    uint4 v1288 = uint4(t1_129.Load(v1287), 0u, 0u, 0u);
                    uint v1290 = v1288.x & 0x200000u;
                    bool v1291 = v1290 == 0u;
                    float v1327;
                    if (v1291)
                    {
                        v1327 = 0.0f;
                    }
                    else
                    {
                        uint v1293 = v1119.y & 7u;
                        if (v1293 != 2u)
                        {
                            uint v1300 = v1119.y & 3u;
                            bool v1302 = (v1300 != 1u) && (v1293 != 0u);
                            if (v1302)
                            {
                                v1327 = 0.0f;
                            }
                            else
                            {
                                uint v1304 = v1283 * 48u;
                                uint v1305 = v1304 | 12u;
                                uint v1306 = dispatch.w >> 24u;
                                uint v1307 = v1306 & 12u;
                                uint v1308 = 2147483584u - v1307;
                                uint v1310 = min(v1305, v1308) + v1307;
                                uint4 v1311 = uint4(t2_2.Load(v1310), 0u, 0u, 0u);
                                uint v1313 = v1311.x >> 16u;
                                uint v1314 = v1313 << 5u;
                                uint v1315 = v1314 | 24u;
                                uint v1316 = dispatch.w >> 26u;
                                uint v1317 = v1316 & 12u;
                                uint v1318 = v1315 + v1317;
                                uint4 v1319 = uint4(t2_1.Load(v1318), 0u, 0u, 0u);
                                uint v1321 = v1319.x & 255u;
                                float v1323 = asfloat(0x3b808081u) * float(v1321);
                                v1327 = v1323;
                            }
                        }
                        else
                        {
                            uint v1297 = v1284 >> 7u;
                            v1327 = float(v1297);
                        }
                    }
                    float v1334 = projection0.y + 1.0f;
                    float v1335 = v1334 - v1100.x;
                    precise float v1336 = 1.0f / v1335;
                    precise float v1337 = projection0.x * v1336;
                    float positionX = v1337 * mad(projection0.z, v1091, mad(projection0.w, v1093, projection1.x));
                    float positionY = v1337 * mad(projection1.y, v1091, mad(projection1.z, v1093, projection1.w));
                    float positionZ = v1337 * v1099;
                    float v1385;
                    if (v1117 != 0u)
                    {
                        uint v1344 = v983 ? v969.x : v964.w;
                        float4 v1345 = t2_16.Load(int3(sampleX, sampleY, 0u));
                        float4 v1347 = t2_10.Load(int3(sampleX, sampleY, 0u));
                        bool v1351 = (!(0.0f < v1347.x)) && (!(0.0f < v1345.x));
                        uint v1374;
                        if (v1351)
                        {
                            v1374 = 3296329728u;
                        }
                        else
                        {
                            if ((!(v1347.x > v1345.x)))
                            {
                                float v1364 = v1334 - v1345.x;
                                precise float v1365 = 1.0f / v1364;
                                precise float v1366 = projection0.x * v1365;
                                float v1368 = (projection0.x == 0.0f) ? 0.0f : v1366;
                                float v1369 = -v963;
                                v1374 = asuint(mad(v1368, v1099, v1369));
                            }
                            else
                            {
                                uint v1355 = 880u + v1286;
                                uint4 v1356 = uint4(t1_129.Load(v1355), 0u, 0u, 0u);
                                v1374 = v1356.x;
                            }
                        }
                        float v1375 = asfloat(v1374);
                        bool v1376 = -1000.0f < v1375;
                        bool v1377 = -1000.0f > v1375;
                        bool v1378 = v1376 || v1377;
                        float v1379 = v963 - positionZ;
                        uint v1380 = v1378 ? v1374 : v1344;
                        float v1382 = v1379 + asfloat(v1380);
                        v1385 = max(v1382, asfloat(0x38d1b717u));
                    }
                    else
                    {
                        v1385 = 0.0f;
                    }
                    uint v1386 = material & 128u;
                    uint v1700;
                    float v1701;
                    float v1702;
                    float v1703;
                    float v1704;
                    float v1705;
                    float v1706;
                    float v1707;
                    float v1708;
                    float v1709;
                    float v1710;
                    float v1711;
                    if (v1386 == 0u)
                    {
                        uint v1416 = material & 9216u;
                        float v1690;
                        float v1691;
                        float v1692;
                        float v1693;
                        float v1694;
                        uint v1695;
                        float v1696;
                        float v1697;
                        float v1698;
                        if (v1416 == 0u)
                        {
                            uint v1600 = material & 5u;
                            if (v1600 != 5u)
                            {
                                uint v1604 = material & 32769u;
                                uint v1687;
                                float v1688;
                                if (v1604 != 32769u)
                                {
                                    uint v1608 = material & 3u;
                                    if (v1608 != 3u)
                                    {
                                        uint v1613 = material & 4097u;
                                        if (v1613 != 4097u)
                                        {
                                            uint v1617 = material & 12u;
                                            uint v1625;
                                            bool v1626;
                                            uint v1627;
                                            if (v1617 != 12u)
                                            {
                                                uint v1621 = material & 10u;
                                                if (v1621 != 10u)
                                                {
                                                    uint v1629 = material & 32832u;
                                                    float v1684;
                                                    uint v1685;
                                                    if (v1629 == 32832u)
                                                    {
                                                        v1684 = 0.0f;
                                                        v1685 = material;
                                                    }
                                                    else
                                                    {
                                                        uint v1632 = material & 4096u;
                                                        uint v1680;
                                                        float v1681;
                                                        if (v1632 == 0u)
                                                        {
                                                            uint v1648 = material & 16u;
                                                            if (v1648 == 0u)
                                                            {
                                                                uint v1662 = material & 16896u;
                                                                float v1677;
                                                                uint v1678;
                                                                if (v1662 != 0u)
                                                                {
                                                                    v1677 = 0.0f;
                                                                    v1678 = material;
                                                                }
                                                                else
                                                                {
                                                                    uint v1665 = material & 1u;
                                                                    if (v1665 == 0u)
                                                                    {
                                                                        uint v1671 = material | 16u;
                                                                        bool v1672 = (material != 0u) && (0.0f < v1128.w);
                                                                        uint v1673 = v1672 ? v1671 : material;
                                                                        float v1674 = v1672 ? v1128.w : 0.0f;
                                                                        v1677 = v1674;
                                                                        v1678 = v1673;
                                                                    }
                                                                    else
                                                                    {
                                                                        v1677 = 0.0f;
                                                                        v1678 = material;
                                                                    }
                                                                }
                                                                v1680 = v1678;
                                                                v1681 = v1677;
                                                            }
                                                            else
                                                            {
                                                                float v1660;
                                                                if (materialCode != 27u)
                                                                {
                                                                    v1660 = v1128.w;
                                                                }
                                                                else
                                                                {
                                                                    float v1653 = 255.0f * v1128.w;
                                                                    uint v1655 = (uint(v1653) >> 4u) & 0xfu;
                                                                    float v1657 = asfloat(0x3d888889u) * float(v1655);
                                                                    v1660 = v1657;
                                                                }
                                                                v1680 = material;
                                                                v1681 = v1660;
                                                            }
                                                        }
                                                        else
                                                        {
                                                            uint v1635 = material & 0x20000u;
                                                            uint v1637 = material & 16u;
                                                            bool v1639 = (v1637 == 0u) || (v1635 == 0u);
                                                            if (v1639)
                                                            {
                                                                v1680 = material;
                                                                v1681 = 0.0f;
                                                            }
                                                            else
                                                            {
                                                                float v1641 = 255.0f * v1128.w;
                                                                uint v1643 = (uint(v1641) >> 4u) & 0xfu;
                                                                float v1645 = asfloat(0x3d888889u) * float(v1643);
                                                                v1680 = material;
                                                                v1681 = v1645;
                                                            }
                                                        }
                                                        v1684 = v1681;
                                                        v1685 = v1680;
                                                    }
                                                    v1687 = v1685;
                                                    v1688 = v1684;
                                                }
                                                else
                                                {
                                                    v1625 = material | 16u;
                                                    v1626 = 0.0f < v1128.w;
                                                    v1627 = v1626 ? v1625 : material;
                                                    v1687 = v1627;
                                                    v1688 = v1128.w;
                                                }
                                            }
                                            else
                                            {
                                                v1625 = material | 16u;
                                                v1626 = 0.0f < v1128.w;
                                                v1627 = v1626 ? v1625 : material;
                                                v1687 = v1627;
                                                v1688 = v1128.w;
                                            }
                                        }
                                        else
                                        {
                                            v1687 = material;
                                            v1688 = 0.0f;
                                        }
                                    }
                                    else
                                    {
                                        v1687 = material;
                                        v1688 = 0.0f;
                                    }
                                }
                                else
                                {
                                    v1687 = material;
                                    v1688 = 0.0f;
                                }
                                v1690 = v1185;
                                v1691 = v1187;
                                v1692 = v1188;
                                v1693 = v1188;
                                v1694 = v1285;
                                v1695 = v1687;
                                v1696 = v1688;
                                v1697 = v1187;
                                v1698 = v1185;
                            }
                            else
                            {
                                v1690 = v1185;
                                v1691 = v1187;
                                v1692 = v1188;
                                v1693 = v1188;
                                v1694 = v1285;
                                v1695 = material;
                                v1696 = 0.0f;
                                v1697 = v1187;
                                v1698 = v1185;
                            }
                        }
                        else
                        {
                            uint v1420 = uint(mad(viewport.x, v1086, v1085));
                            uint v1421 = v1420 >> 5u;
                            uint v1422 = v1420 & 31u;
                            uint v1423 = 1u << v1422;
                            float4 v1424 = t2_5.Load(v1421);
                            uint v1427 = v1423 & asuint(v1424.x);
                            uint v1428 = material & 8192u;
                            uint v1557;
                            uint v1558;
                            float v1559;
                            float v1560;
                            float v1561;
                            float v1562;
                            float v1563;
                            if (v1428 == 0u)
                            {
                                uint v1446 = material & 1024u;
                                uint v1550;
                                uint v1551;
                                float v1552;
                                float v1553;
                                float v1554;
                                float v1555;
                                if (v1446 == 0u)
                                {
                                    v1550 = material;
                                    v1551 = 0u;
                                    v1552 = v1285;
                                    v1553 = v1187;
                                    v1554 = v1188;
                                    v1555 = v1185;
                                }
                                else
                                {
                                    float v1449 = 255.0f * v1133.x;
                                    float v1452 = 255.0f * v1138.x;
                                    float v1454 = 255.0f * v1138.y;
                                    float v1456 = 1.0f - v1128.w;
                                    uint v1457 = uint(v1454) << 8u;
                                    uint v1458 = v1457 & 1792u;
                                    uint v1459 = v1458 | uint(v1452);
                                    bool v1461 = (2047u == v1459) || (!(1.0f > v1138.z));
                                    float v1543;
                                    float v1544;
                                    float v1545;
                                    if (v1461)
                                    {
                                        v1543 = v1187;
                                        v1544 = v1188;
                                        v1545 = v1185;
                                    }
                                    else
                                    {
                                        float v1463 = v974.w * v1128.z;
                                        float v1464 = v974.w * v1128.y;
                                        float v1465 = 1.0f - v1138.z;
                                        float4 v1466 = t2_6.SampleLevel(smp0, float2(v1464, v1463), 0.0f);
                                        uint v1469 = v1459 << 5u;
                                        uint v1470 = v1469 | 12u;
                                        uint v1471 = dispatch.w >> 22u;
                                        uint v1472 = v1471 & 12u;
                                        uint v1473 = 2147483584u - v1472;
                                        uint v1475 = min(v1470, v1473) + v1472;
                                        float4 v1476 = float4(t2_3.Load<float3>(v1475), 0.0f);
                                        uint v1480 = v1469 + v1472;
                                        float4 v1482 = float4(t2_3.Load<float3>(min(v1480, 2147483584u)), 0.0f);
                                        float v1486 = v1482.y * v1476.y;
                                        float v1487 = v1482.x * v1476.z;
                                        float v1488 = v1482.z * v1476.y;
                                        float v1489 = v1482.y * v1476.x;
                                        float v1491 = v1482.z * v1476.x;
                                        float v1492 = v1491 - v1487;
                                        float v1493 = v1482.y * v1476.z;
                                        float v1494 = v1493 - v1488;
                                        float v1495 = v1482.x * v1476.y;
                                        float v1496 = v1495 - v1489;
                                        float v1497 = mad(v1482.z, v1476.z, mad(v1482.x, v1476.x, v1486));
                                        float v1498 = v1492 * v1492;
                                        float v1499 = -v1476.y;
                                        float v1500 = mad(v1499, v1497, v1482.y);
                                        float v1502 = -v1476.x;
                                        float v1503 = mad(v1502, v1497, v1482.x);
                                        float v1504 = -v1476.z;
                                        float v1505 = mad(v1504, v1497, v1482.z);
                                        float v1506 = v1500 * v1500;
                                        float v1509 = max(mad(v1496, v1496, mad(v1494, v1494, v1498)), asfloat(0x00800000u));
                                        float v1510 = rsqrt(v1509);
                                        float v1512 = max(mad(v1505, v1505, mad(v1503, v1503, v1506)), asfloat(0x00800000u));
                                        float v1513 = rsqrt(v1512);
                                        float v1514 = v1510 * v1492;
                                        float v1515 = v1510 * v1494;
                                        float v1516 = v1510 * v1496;
                                        float v1517 = v1500 * v1513;
                                        float v1518 = v1503 * v1513;
                                        float v1521 = v974.z * mad(v1466.y, 2.0f, -1.0f);
                                        float v1522 = v974.z * mad(v1466.x, 2.0f, -1.0f);
                                        float v1523 = v1514 * v1521;
                                        float v1524 = v1515 * v1521;
                                        float v1525 = v1516 * v1521;
                                        float v1528 = v1505 * v1513;
                                        float v1529 = mad(v1465, mad(v1517, v1522, v1523), v1187);
                                        float v1530 = mad(v1465, mad(v1518, v1522, v1524), v1185);
                                        float v1532 = v1529 * v1529;
                                        float v1533 = mad(v1465, mad(v1528, v1522, v1525), v1188);
                                        float v1536 = max(mad(v1533, v1533, mad(v1530, v1530, v1532)), asfloat(0x00800000u));
                                        float v1537 = rsqrt(v1536);
                                        float v1538 = v1537 * v1533;
                                        float v1539 = v1537 * v1529;
                                        float v1540 = v1537 * v1530;
                                        v1543 = v1539;
                                        v1544 = v1538;
                                        v1545 = v1540;
                                    }
                                    uint v1546 = (uint(v1449) >> 6u) & 0x1u;
                                    uint v1547 = material | 1u;
                                    v1550 = v1547;
                                    v1551 = v1546;
                                    v1552 = v1456;
                                    v1553 = v1543;
                                    v1554 = v1544;
                                    v1555 = v1545;
                                }
                                v1557 = v1550;
                                v1558 = v1551;
                                v1559 = v1552;
                                v1560 = v1553;
                                v1561 = v1554;
                                v1562 = 0.0f;
                                v1563 = v1555;
                            }
                            else
                            {
                                float v1431 = 255.0f * v1138.x;
                                uint v1433 = uint(v1431) & 128u;
                                uint v1434 = v1427 | v1433;
                                uint v1442;
                                if (v1434 == 0u)
                                {
                                    v1442 = 0u;
                                }
                                else
                                {
                                    float v1437 = 255.0f * v1133.x;
                                    uint v1439 = (uint(v1437) >> 6u) & 0x1u;
                                    v1442 = v1439;
                                }
                                float v1443 = 1.0f - v1128.w;
                                uint v1444 = material | 16u;
                                v1557 = v1444;
                                v1558 = v1442;
                                v1559 = v1443;
                                v1560 = v1187;
                                v1561 = v1188;
                                v1562 = v1138.w;
                                v1563 = v1185;
                            }
                            uint v1564 = v1557 & 1024u;
                            uint v1566 = v1564 | v1427;
                            float v1592;
                            float v1593;
                            float v1594;
                            float v1595;
                            float v1596;
                            float v1597;
                            float v1598;
                            if (v1566 == 0u)
                            {
                                v1592 = v1185;
                                v1593 = v1187;
                                v1594 = v1188;
                                v1595 = v1559;
                                v1596 = v1560;
                                v1597 = v1561;
                                v1598 = v1563;
                            }
                            else
                            {
                                float v1569 = 1.0f - v1128.w;
                                bool v1570 = v1558 == 0u;
                                float v1571 = (v1564 != 0u) ? v1569 : v1559;
                                if (v1570)
                                {
                                    v1592 = v1185;
                                    v1593 = v1187;
                                    v1594 = v1188;
                                    v1595 = v1571;
                                    v1596 = v1560;
                                    v1597 = v1561;
                                    v1598 = v1563;
                                }
                                else
                                {
                                    float v1573 = v1187 * v1187;
                                    float v1574 = v1560 * v1560;
                                    float v1576 = mad(v1563, v1563, v1574);
                                    float v1578 = mad(v1561, v1561, v1576);
                                    float v1579 = max(mad(v1188, v1188, mad(v1185, v1185, v1573)), asfloat(0x00800000u));
                                    float v1580 = rsqrt(v1579);
                                    float v1582 = rsqrt(max(v1578, asfloat(0x00800000u)));
                                    float v1583 = v1185 * v1580;
                                    float v1584 = v1187 * v1580;
                                    float v1585 = v1188 * v1580;
                                    float v1586 = v1563 * v1582;
                                    float v1587 = v1560 * v1582;
                                    float v1588 = v1561 * v1582;
                                    v1592 = v1583;
                                    v1593 = v1584;
                                    v1594 = v1585;
                                    v1595 = v1571;
                                    v1596 = v1587;
                                    v1597 = v1588;
                                    v1598 = v1586;
                                }
                            }
                            v1690 = v1598;
                            v1691 = v1596;
                            v1692 = v1597;
                            v1693 = v1594;
                            v1694 = v1595;
                            v1695 = v1557;
                            v1696 = v1562;
                            v1697 = v1593;
                            v1698 = v1592;
                        }
                        v1700 = v1695;
                        v1701 = v1698;
                        v1702 = v1697;
                        v1703 = v1693;
                        v1704 = v1690;
                        v1705 = v1692;
                        v1706 = v1696;
                        v1707 = v1694;
                        v1708 = v1691;
                        v1709 = 1.0f;
                        v1710 = 0.0f;
                        v1711 = 0.0f;
                    }
                    else
                    {
                        float v1389 = mad(v1138.z, 2.0f, -1.0f);
                        float v1390 = mad(v1138.w, 2.0f, -1.0f);
                        float v1392 = 1.0f - abs(v1389);
                        float v1395 = v1392 - abs(v1390);
                        float v1396 = -v1395;
                        uint v1398 = asuint(saturate(v1396));
                        uint v1399 = v1398 ^ 0x80000000u;
                        uint v1400 = (0.0f <= v1389) ? v1399 : v1398;
                        float v1403 = v1389 + asfloat(v1400);
                        uint v1404 = (0.0f <= v1390) ? v1399 : v1398;
                        float v1406 = v1390 + asfloat(v1404);
                        float v1407 = v1406 * v1406;
                        float v1410 = max(mad(v1395, v1395, mad(v1403, v1403, v1407)), asfloat(0x00800000u));
                        float v1411 = rsqrt(v1410);
                        float v1412 = v1403 * v1411;
                        float v1413 = v1406 * v1411;
                        float v1414 = v1395 * v1411;
                        v1700 = material;
                        v1701 = v1185;
                        v1702 = v1187;
                        v1703 = v1188;
                        v1704 = v1185;
                        v1705 = v1188;
                        v1706 = v1128.w;
                        v1707 = v1285;
                        v1708 = v1187;
                        v1709 = v1414;
                        v1710 = v1412;
                        v1711 = v1413;
                    }
                    float v1712 = v1707 * v1706;
                    uint v1714 = v1700 & 128u;
                    uint v1716 = v1119.y & 7u;
                    uint v1719 = (v1700 >> 10u) & 0x1u;
                    bool v1721 = (v1716 == 5u) || (v1714 == 0u);
                    float v1722 = v1721 ? v1701 : v1710;
                    uint v1723 = v1700 & 160u;
                    uint v1724 = (v1700 >> 7u) & 0x1u;
                    float v1726 = v1721 ? v1702 : v1711;
                    float v1727 = v1721 ? v1703 : v1709;
                    uint v1728 = (v1700 >> 4u) & 0x1u;
                    uint v1730 = v1700 & 4294965247u;
                    bool v1731 = 1.0f > v1707;
                    float v1732 = (v1728 == 1u) ? saturate(v1712) : 0.0f;
                    bool v1733 = v1731 && (v1719 == 1u);
                    uint v1734 = v1733 ? v1730 : v1700;
                    bool v1735 = v1724 == 1u;
                    float v1736 = v1735 ? v1710 : 0.0f;
                    float v1737 = v1735 ? v1709 : 0.0f;
                    float v1738 = v1735 ? v1711 : 0.0f;
                    float v1739 = (v1723 == 0u) ? v1732 : v1706;
                    uint v1740 = v1734 & 128u;
                    bool v1741 = v1740 == 0u;
                    float v1742 = v1741 ? v1726 : v1738;
                    float v1743 = v1741 ? v1722 : v1736;
                    float v1744 = v1741 ? v1727 : v1737;
                    bool v1745 = v1741 || (v1716 != 5u);
                    float v1760;
                    float v1761;
                    float v1762;
                    if (v1745)
                    {
                        v1760 = v1743;
                        v1761 = v1744;
                        v1762 = v1742;
                    }
                    else
                    {
                        float v1747 = mad(asfloat(0x3f7d70a4u), v1708, v1738);
                        float v1748 = mad(asfloat(0x3f7d70a4u), v1704, v1736);
                        float v1749 = mad(asfloat(0x3f7d70a4u), v1705, v1737);
                        float v1750 = v1747 * v1747;
                        float v1753 = max(mad(v1749, v1749, mad(v1748, v1748, v1750)), asfloat(0x00800000u));
                        float v1754 = rsqrt(v1753);
                        float v1755 = v1748 * v1754;
                        float v1756 = v1747 * v1754;
                        float v1757 = v1749 * v1754;
                        v1760 = v1755;
                        v1761 = v1757;
                        v1762 = v1756;
                    }
                    bool v1763 = 0.0f <= v1761;
                    bool v1764 = 0.0f != v1100.x;
                    uint v1765 = sampleY * 2438952949u;
                    uint v1766 = v1765 + 1013904223u;
                    uint v1767 = sampleX * 2438952949u;
                    uint v1768 = v1766 * 2438952949u;
                    float v1769 = v1763 ? 1.0f : -1.0f;
                    float v1770 = v1769 + v1761;
                    uint v1771 = v1768 + v1767;
                    uint v1772 = v1771 + 1013904223u;
                    precise float v1773 = 1.0f / v1770;
                    uint v1774 = v1772 * 2438952949u;
                    float v1775 = v1769 * v1760;
                    uint v1776 = v1774 + v1766;
                    uint v1777 = v1776 >> 16u;
                    uint v1778 = v1777 ^ v1776;
                    uint v1779 = v1772 >> 16u;
                    uint v1780 = v1778 * 2438952949u;
                    precise float v1781 = v1773 * v1762;
                    bool v1782 = v1762 == 0.0f;
                    float v1783 = v1782 ? 0.0f : v1781;
                    uint v1784 = v1779 ^ v1772;
                    uint v1785 = v1780 + v1784;
                    uint v1786 = v1785 * 2438952949u;
                    float v1787 = v1783 * v1760;
                    uint v1788 = v1786 + v1778;
                    uint v1789 = v1785 >> 16u;
                    uint v1790 = v1788 >> 16u;
                    bool v1791 = v1716 == 2u;
                    float v1792 = v1787 * v1769;
                    float v1793 = -v1769;
                    float v1794 = mad(v1783, v1762, v1793);
                    float v1795 = v1775 * v1760;
                    bool v1796 = 65535u == v1283;
                    float v1797 = mad(v1795, v1773, -1.0f);
                    uint v1798 = v1764 ? asuint(v1337) : 3212836864u;
                    bool v1799 = v1796 || v1791;
                    uint v1825;
                    if (v1799)
                    {
                        v1825 = v1119.y;
                    }
                    else
                    {
                        uint v1801 = v1283 * 48u;
                        uint v1802 = v1801 | 12u;
                        uint v1803 = dispatch.w >> 24u;
                        uint v1804 = v1803 & 12u;
                        uint v1805 = 2147483584u - v1804;
                        uint v1807 = min(v1802, v1805) + v1804;
                        uint4 v1808 = uint4(t2_2.Load(v1807), 0u, 0u, 0u);
                        uint v1810 = v1808.x >> 16u;
                        uint v1811 = v1810 << 5u;
                        uint v1812 = v1811 | 24u;
                        uint v1813 = dispatch.w >> 26u;
                        uint v1814 = v1813 & 12u;
                        uint v1815 = v1812 + v1814;
                        uint4 v1816 = uint4(t2_1.Load(v1815), 0u, 0u, 0u);
                        uint v1818 = v1119.y & 4294967288u;
                        uint v1819 = v1818 | 2u;
                        uint v1820 = v1816.x & 0x40000u;
                        uint v1822 = (v1820 == 0u) ? v1119.y : v1819;
                        v1825 = v1822;
                    }
                    bool v1826 = 0.0f < v1327;
                    uint v1827 = v1789 ^ v1785;
                    uint v1828 = v1734 & 0x40000u;
                    uint v1830 = v1825 & 4294967288u;
                    uint v1831 = v1826 ? 16u : 0u;
                    uint v1832 = v1830 | 2u;
                    uint v1833 = v1790 ^ v1788;
                    uint v1834 = v1826 ? v1832 : v1825;
                    uint v1893;
                    uint v1873;
                    uint v1874;
                    uint v1875;
                    uint v1876;
                    uint v1877;
                    uint v1878;
                    uint v1879;
                    uint4 v1880;
                    uint v1881;
                    uint v1882;
                    uint v1883;
                    uint v1884;
                    uint v1885;
                    uint v1886;
                    uint v1887;
                    uint4 v1888;
                    uint v1889;
                    uint v1890;
                    uint v1894;
                    uint v1895;
                    uint v1897;
                    if (v1828 != 0u)
                    {
                        if (v1796)
                        {
                            v1893 = 0u;
                        }
                        else
                        {
                            v1873 = v1283 * 48u;
                            v1874 = v1873 | 12u;
                            v1875 = dispatch.w >> 24u;
                            v1876 = v1875 & 12u;
                            v1877 = 2147483584u - v1876;
                            v1878 = min(v1874, v1877);
                            v1879 = v1878 + v1876;
                            v1880 = uint4(t2_2.Load(v1879), 0u, 0u, 0u);
                            v1881 = v1880.x;
                            v1882 = v1881 >> 16u;
                            v1883 = v1882 << 5u;
                            v1884 = v1883 | 24u;
                            v1885 = dispatch.w >> 26u;
                            v1886 = v1885 & 12u;
                            v1887 = v1884 + v1886;
                            v1888 = uint4(t2_1.Load(v1887), 0u, 0u, 0u);
                            v1889 = v1888.x;
                            v1890 = (v1889 >> 20u) & 0x1u;
                            v1893 = v1890;
                        }
                        v1894 = v1893 | v1831;
                        v1895 = v1894 ^ 1u;
                        v1897 = v1895;
                    }
                    else
                    {
                        uint v1836 = v1734 & 16u;
                        uint v1866;
                        if (v1836 == 0u)
                        {
                            v1866 = 0u;
                        }
                        else
                        {
                            uint v1839 = v1119.y & 3u;
                            bool v1842 = (v1716 == 4u) || (v1839 == 1u);
                            bool v1843 = v1791 || v1842;
                            uint v1860;
                            if (v1843)
                            {
                                v1860 = 0u;
                            }
                            else
                            {
                                uint v1845 = dispatch.w >> 28u;
                                uint v1846 = v1845 & 12u;
                                uint v1847 = 2012u + v1846;
                                float4 v1848 = float4(grid.Load<float>(v1847), 0.0f, 0.0f, 0.0f);
                                if (v1848.x < v1739)
                                {
                                    v1860 = 0xffffffffu;
                                }
                                else
                                {
                                    uint v1852 = v1119.y & 23u;
                                    bool v1855 = (v1852 == 3u) && (0.0f < v1739);
                                    uint v1856 = v1855 ? 0xffffffffu : 0u;
                                    v1860 = v1856;
                                }
                            }
                            bool v1861 = 0xffffffffu == v1860;
                            if (v1861)
                            {
                                v1866 = 1u;
                            }
                            else
                            {
                                v1866 = 0u;
                            }
                        }
                        bool v1867 = 0u != v1866;
                        if (v1867)
                        {
                            if (v1796)
                            {
                                v1893 = 0u;
                            }
                            else
                            {
                                v1873 = v1283 * 48u;
                                v1874 = v1873 | 12u;
                                v1875 = dispatch.w >> 24u;
                                v1876 = v1875 & 12u;
                                v1877 = 2147483584u - v1876;
                                v1878 = min(v1874, v1877);
                                v1879 = v1878 + v1876;
                                v1880 = uint4(t2_2.Load(v1879), 0u, 0u, 0u);
                                v1881 = v1880.x;
                                v1882 = v1881 >> 16u;
                                v1883 = v1882 << 5u;
                                v1884 = v1883 | 24u;
                                v1885 = dispatch.w >> 26u;
                                v1886 = v1885 & 12u;
                                v1887 = v1884 + v1886;
                                v1888 = uint4(t2_1.Load(v1887), 0u, 0u, 0u);
                                v1889 = v1888.x;
                                v1890 = (v1889 >> 20u) & 0x1u;
                                v1893 = v1890;
                            }
                            v1894 = v1893 | v1831;
                            v1895 = v1894 ^ 1u;
                            v1897 = v1895;
                        }
                        else
                        {
                            v1897 = v1831;
                        }
                    }
                    uint firstFlags = WaveReadLaneFirst(v1897);
                    bool v1899 = 0.0f < v1385;
                    uint v1900 = firstFlags | 2u;
                    float v1901 = v1764 ? v1337 : -1.0f;
                    bool v1903 = v1899 && v990;
                    uint v1904 = v1903 ? v1900 : firstFlags;
                    uint v1905 = v1119.y >> 1u;
                    uint v1906 = v1905 & 4u;
                    uint v1987;
                    if ((!(0.0f <= v1901)))
                    {
                        v1987 = v1798;
                    }
                    else
                    {
                        uint v1982;
                        if (tileGrid.z > 16u)
                        {
                            bool v1919 = v984 || v979;
                            if (v1919)
                            {
                                v1982 = 0u;
                            }
                            else
                            {
                                float v1952 = asfloat(correctedBits);
                                float v1953 = v1085 * v1952;
                                float v1954 = v1086 * v1952;
                                float v1957 = 0.5f + floor(v1953);
                                float v1958 = 0.5f + floor(v1954);
                                float v1959 = v1957 * tileSize;
                                float v1960 = v1958 * tileSize;
                                float v1961 = viewport.z * v1959;
                                float v1962 = viewport.w * v1960;
                                float4 v1963 = depthView(depthSlot).GatherRed(smp1, float2(v1961, v1962));
                                bool v1972 = asuint(v1963.x) == 1u;
                                bool v1973 = asuint(v1963.y) == 1u;
                                bool v1974 = asuint(v1963.z) == 1u;
                                bool v1975 = asuint(v1963.w) == 1u;
                                bool v1976 = v1973 && v1972;
                                bool v1977 = v1974 && v1976;
                                bool v1978 = v1975 && v1977;
                                uint v1979 = v1978 ? 1u : 0u;
                                v1982 = v1979;
                            }
                        }
                        else
                        {
                            bool v1910 = v984 || v979;
                            if (v1910)
                            {
                                v1982 = 0u;
                            }
                            else
                            {
                                uint v1912 = sampleX >> 4u;
                                uint4 v1913 = maskView(depthSlot).Load(int3(v1912, v1087, 0u));
                                uint v1916 = (v1913.x != 0u) ? 1u : 0u;
                                v1982 = v1916;
                            }
                        }
                        bool v1983 = 0u == v1982;
                        uint v1984 = v1983 ? v1798 : 3212836864u;
                        v1987 = v1984;
                    }
                    uint flags = v1904 | v1906;
                    GridInfo info;
                    info.shift = (dispatch.w >> 28u) & 12u;
                    info.count = grid.Load(1836u + info.shift);
                    info.size = grid.Load2(1032u + info.shift);
                    info.first = levelTransform(0u, info.shift, info.firstZ);

                    uint level;
                    float3 coord;
                    if (!projectGrid(info, float3(positionX, positionY, positionZ), coord, level)) return;
                    bool occupied = probeGrid(voxelSlot, info.size, level, coord);
                    // The hit and miss paths vote separately, then successful lanes reconverge.
                    bool hitStable = WaveActiveAllTrue(!occupied || stable);
                    bool missStable = WaveActiveAllTrue(occupied || stable);
                    bool allStable = occupied ? hitStable : missStable;
                    uint resolvedFlags = occupied ? (flags | 8u) : flags;
                    uint v11288;
                    float v11289;
                    float v11290;
                    float v11291;
                    uint v11292;
                    uint v11293;
                    uint v11294;
                    float v11295;
                    float v11296;
                    float v11297;
                    float v11298;
                    uint v11299;
                    uint v11300;
                    uint v11301;
                    uint v11302;
                    float v11303;
                    uint v6180;
                    if (allStable)
                    {
                        uint v6160 = resolvedFlags;
                        float v6161 = asfloat(v1987);
                        float v6163 = normalY * v1762;
                        float v6164 = record.y - v6161;
                        bool v6165 = int(1u) > int(layerLimit);
                        precise float v6166 = 1.0f / max(asfloat(0x38d1b717u), v6161);
                        float v6167 = mad(normalX, v1760, v6163);
                        float v6168 = mad(normalZ, v1761, v6167);
                        float v6170 = abs(v6164) * v6166;
                        bool v6172 = !(asfloat(0x3f333333u) < v6168);
                        bool v6173 = !(asfloat(0x3e19999au) > saturate(v6170));
                        bool v6174 = v6172 || v6165;
                        bool v6175 = v6173 || v6174;
                        bool retry = WaveActiveAllTrue((!v6175));
                        if (retry)
                        {
                            uint v6183 = 0u;
                            uint attempt = 1u;
                            uint remaining = layerLimit;
                            uint retryX;
                            uint retryY;
                            float v6895;
                            float v6896;
                            float v6897;
                            uint v6928;
                            bool v6929;
                            uint v7085;
                            uint probeFlags;
                            uint v11235;
                            [loop] while (true)
                            {
                                uint v6186 = attempt << 2u;
                                uint v6187 = v6186 + layerIndex;
                                uint v6188 = v6187 * 2438952949u;
                                uint v6189 = v6188 + 1013904223u;
                                uint v6190 = v1032 * v6189;
                                uint v6191 = v6190 + v1026;
                                uint v6192 = v1032 * v6191;
                                uint v6193 = v6192 + v6189;
                                uint v6194 = v6191 * v6193;
                                uint v6195 = v6191 >> 16u;
                                uint v6196 = v6194 + v987;
                                uint v6197 = v6195 ^ v6191;
                                uint v6198 = v6196 >> 16u;
                                uint v6199 = v6198 ^ v6196;
                                uint v6212 = v6197 * v6199;
                                uint v6213 = v6212 + v1044;
                                uint v6214 = v6213 & 63u;
                                float v6215 = float(v6214);
                                float v6218 = frac(mad(asfloat(0x3f413fa9u), v6215, 0.5f));
                                float v6220 = (v6218 >= 1.0f) ? asfloat(0x3f7fffffu) : v6218;
                                float v6221 = frac(mad(asfloat(0x3f11e10du), v6215, 0.5f));
                                float v6223 = (v6221 >= 1.0f) ? asfloat(0x3f7fffffu) : v6221;
                                float v6226 = v961 * mad(v6220, 2.0f, -1.0f);
                                float v6227 = v961 * mad(v6223, 2.0f, -1.0f);
                                retryX = uint(min(mad(v1022, v6226, v1021), v1006));
                                retryY = uint(min(mad(v1035, v6227, v1025), v1004));
                                float v6234 = float(retryX);
                                float v6235 = float(retryY);
                                float v6236 = v6235 + 0.5f;
                                float v6237 = v6234 + 0.5f;
                                float v6238 = v6237 * 2.0f;
                                float v6240 = mad(mad(v6236, -2.0f, -0.0f), viewport.w, 1.0f);
                                uint v6241 = retryY >> 4u;
                                float v6242 = mad(v6238, viewport.z, -1.0f);
                                uint v6244 = (v1108 < retryX) ? v1108 : retryX;
                                float v6250 = mad(projection2.x, v6242, mad(projection2.y, v6240, projection2.z));
                                float4 v6251 = t2_12.Load(int3(retryX, retryY, 0u));
                                uint v6254 = (v1107 < v6241) ? v1107 : v6241;
                                uint4 v6255 = t2_8.Load(int3(v6244, v6254, 0u));
                                uint v6257 = retryY & 15u;
                                uint v6258 = 1u << v6257;
                                uint v6259 = v6255.x & v6258;
                                uint4 v6261 = t2_7.Load(int3(retryX, retryY, 0u));
                                float4 v6263 = t2_9.Load(int3(retryX, retryY, 0u));
                                float4 v6265 = t2_14.Load(int3(retryX, retryY, 0u));
                                float4 v6269 = t2_11.Load(int3(retryX, retryY, 0u));
                                float4 v6273 = t2_13.Load(int3(retryX, retryY, 0u));
                                float4 v6278 = t2_15.Load(int3(retryX, retryY, 0u));
                                float v6283 = 255.0f * v6263.w;
                                uint v6284 = uint(v6283);
                                uint nextCode = v6284 & 31u;
                                float v6286 = 255.0f * v6265.y;
                                float v6287 = 255.0f * v6265.z;
                                float v6288 = 255.0f * v6265.w;
                                uint v6292 = uint(v6287) << 8u;
                                uint v6293 = v6292 | uint(v6286);
                                uint v6294 = uint(v6288) << 16u;
                                uint v6295 = v6293 | v6294;
                                uint v6296 = v6293 & 4095u;
                                uint v6297 = (v6295 >> 12u) & 0xfffu;
                                float v6300 = asfloat(0x39800801u) * float(v6296);
                                float v6301 = asfloat(0x39800801u) * float(v6297);
                                float v6302 = mad(v6300, 2.0f, -1.0f);
                                float v6303 = mad(v6301, 2.0f, -1.0f);
                                float v6305 = 1.0f - abs(v6302);
                                float v6308 = v6305 - abs(v6303);
                                float v6309 = -v6308;
                                uint v6311 = asuint(saturate(v6309));
                                uint v6312 = v6311 ^ 0x80000000u;
                                uint v6313 = (0.0f <= v6302) ? v6312 : v6311;
                                float v6316 = v6302 + asfloat(v6313);
                                uint v6317 = (0.0f <= v6303) ? v6312 : v6311;
                                float v6319 = v6303 + asfloat(v6317);
                                float v6320 = v6319 * v6319;
                                float v6323 = max(mad(v6308, v6308, mad(v6316, v6316, v6320)), asfloat(0x00800000u));
                                float v6324 = rsqrt(v6323);
                                float v6325 = v6319 * v6324;
                                float v6326 = v6308 * v6324;
                                float v6327 = 255.0f * v6273.z;
                                float v6328 = v6316 * v6324;
                                float v6330 = 255.0f * v6273.w;
                                uint v6332 = uint(v6330) << 8u;
                                uint nextMaterial = materialFlags[nextCode];
                                float v6425 = 1.0f - v6273.y;
                                uint v6426 = v6332 | uint(v6327);
                                uint v6427 = v6284 & 128u;
                                float v6463;
                                if (v1291)
                                {
                                    v6463 = 0.0f;
                                }
                                else
                                {
                                    uint v6429 = v6261.y & 7u;
                                    if (v6429 != 2u)
                                    {
                                        uint v6436 = v6261.y & 3u;
                                        bool v6438 = (v6436 != 1u) && (v6429 != 0u);
                                        if (v6438)
                                        {
                                            v6463 = 0.0f;
                                        }
                                        else
                                        {
                                            uint v6440 = v6426 * 48u;
                                            uint v6441 = v6440 | 12u;
                                            uint v6442 = dispatch.w >> 24u;
                                            uint v6443 = v6442 & 12u;
                                            uint v6444 = 2147483584u - v6443;
                                            uint v6446 = min(v6441, v6444) + v6443;
                                            uint4 v6447 = uint4(t2_2.Load(v6446), 0u, 0u, 0u);
                                            uint v6449 = v6447.x >> 16u;
                                            uint v6450 = v6449 << 5u;
                                            uint v6451 = v6450 | 24u;
                                            uint v6452 = dispatch.w >> 26u;
                                            uint v6453 = v6452 & 12u;
                                            uint v6454 = v6451 + v6453;
                                            uint4 v6455 = uint4(t2_1.Load(v6454), 0u, 0u, 0u);
                                            uint v6457 = v6455.x & 255u;
                                            float v6459 = asfloat(0x3b808081u) * float(v6457);
                                            v6463 = v6459;
                                        }
                                    }
                                    else
                                    {
                                        uint v6433 = v6427 >> 7u;
                                        v6463 = float(v6433);
                                    }
                                }
                                float v6469 = v1334 - v6251.x;
                                precise float v6470 = 1.0f / v6469;
                                precise float v6471 = projection0.x * v6470;
                                float retryPositionX = v6471 * mad(projection0.z, v6242, mad(projection0.w, v6240, projection1.x));
                                float retryPositionY = v6471 * mad(projection1.y, v6242, mad(projection1.z, v6240, projection1.w));
                                float retryPositionZ = v6471 * v6250;
                                float v6520;
                                if (v6259 != 0u)
                                {
                                    uint v6478 = v983 ? v969.x : v964.w;
                                    float4 v6479 = t2_16.Load(int3(retryX, retryY, 0u));
                                    float4 v6481 = t2_10.Load(int3(retryX, retryY, 0u));
                                    bool v6485 = (!(0.0f < v6481.x)) && (!(0.0f < v6479.x));
                                    uint v6509;
                                    if (v6485)
                                    {
                                        v6509 = 3296329728u;
                                    }
                                    else
                                    {
                                        if ((!(v6481.x > v6479.x)))
                                        {
                                            float v6499 = v1334 - v6479.x;
                                            precise float v6500 = 1.0f / v6499;
                                            precise float v6501 = projection0.x * v6500;
                                            float v6503 = (projection0.x == 0.0f) ? 0.0f : v6501;
                                            float v6504 = -v963;
                                            v6509 = asuint(mad(v6503, v6250, v6504));
                                        }
                                        else
                                        {
                                            uint v6489 = dispatch.w & 12u;
                                            uint v6490 = 880u + v6489;
                                            uint4 v6491 = uint4(t1_129.Load(v6490), 0u, 0u, 0u);
                                            v6509 = v6491.x;
                                        }
                                    }
                                    float v6510 = asfloat(v6509);
                                    bool v6511 = -1000.0f < v6510;
                                    bool v6512 = -1000.0f > v6510;
                                    bool v6513 = v6511 || v6512;
                                    float v6514 = v963 - retryPositionZ;
                                    uint v6515 = v6513 ? v6509 : v6478;
                                    float v6517 = v6514 + asfloat(v6515);
                                    v6520 = max(v6517, asfloat(0x38d1b717u));
                                }
                                else
                                {
                                    v6520 = 0.0f;
                                }
                                uint v6521 = nextMaterial & 128u;
                                uint v6835;
                                float v6836;
                                float v6837;
                                float v6838;
                                float v6839;
                                float v6840;
                                float v6841;
                                float v6842;
                                float v6843;
                                float v6844;
                                float v6845;
                                float v6846;
                                if (v6521 == 0u)
                                {
                                    uint v6551 = nextMaterial & 9216u;
                                    float v6825;
                                    float v6826;
                                    float v6827;
                                    float v6828;
                                    uint v6829;
                                    float v6830;
                                    float v6831;
                                    float v6832;
                                    float v6833;
                                    if (v6551 == 0u)
                                    {
                                        uint v6735 = nextMaterial & 5u;
                                        if (v6735 != 5u)
                                        {
                                            uint v6739 = nextMaterial & 32769u;
                                            uint v6822;
                                            float v6823;
                                            if (v6739 != 32769u)
                                            {
                                                uint v6743 = nextMaterial & 3u;
                                                if (v6743 != 3u)
                                                {
                                                    uint v6748 = nextMaterial & 4097u;
                                                    if (v6748 != 4097u)
                                                    {
                                                        uint v6752 = nextMaterial & 12u;
                                                        uint v6760;
                                                        bool v6761;
                                                        uint v6762;
                                                        if (v6752 != 12u)
                                                        {
                                                            uint v6756 = nextMaterial & 10u;
                                                            if (v6756 != 10u)
                                                            {
                                                                uint v6764 = nextMaterial & 32832u;
                                                                float v6819;
                                                                uint v6820;
                                                                if (v6764 == 32832u)
                                                                {
                                                                    v6819 = 0.0f;
                                                                    v6820 = nextMaterial;
                                                                }
                                                                else
                                                                {
                                                                    uint v6767 = nextMaterial & 4096u;
                                                                    uint v6815;
                                                                    float v6816;
                                                                    if (v6767 == 0u)
                                                                    {
                                                                        uint v6783 = nextMaterial & 16u;
                                                                        if (v6783 == 0u)
                                                                        {
                                                                            uint v6797 = nextMaterial & 16896u;
                                                                            float v6812;
                                                                            uint v6813;
                                                                            if (v6797 != 0u)
                                                                            {
                                                                                v6812 = 0.0f;
                                                                                v6813 = nextMaterial;
                                                                            }
                                                                            else
                                                                            {
                                                                                uint v6800 = nextMaterial & 1u;
                                                                                if (v6800 == 0u)
                                                                                {
                                                                                    uint v6806 = nextMaterial | 16u;
                                                                                    bool v6807 = (nextMaterial != 0u) && (0.0f < v6269.w);
                                                                                    uint v6808 = v6807 ? v6806 : nextMaterial;
                                                                                    float v6809 = v6807 ? v6269.w : 0.0f;
                                                                                    v6812 = v6809;
                                                                                    v6813 = v6808;
                                                                                }
                                                                                else
                                                                                {
                                                                                    v6812 = 0.0f;
                                                                                    v6813 = nextMaterial;
                                                                                }
                                                                            }
                                                                            v6815 = v6813;
                                                                            v6816 = v6812;
                                                                        }
                                                                        else
                                                                        {
                                                                            float v6795;
                                                                            if (nextCode != 27u)
                                                                            {
                                                                                v6795 = v6269.w;
                                                                            }
                                                                            else
                                                                            {
                                                                                float v6788 = 255.0f * v6269.w;
                                                                                uint v6790 = (uint(v6788) >> 4u) & 0xfu;
                                                                                float v6792 = asfloat(0x3d888889u) * float(v6790);
                                                                                v6795 = v6792;
                                                                            }
                                                                            v6815 = nextMaterial;
                                                                            v6816 = v6795;
                                                                        }
                                                                    }
                                                                    else
                                                                    {
                                                                        uint v6770 = nextMaterial & 0x20000u;
                                                                        uint v6772 = nextMaterial & 16u;
                                                                        bool v6774 = (v6772 == 0u) || (v6770 == 0u);
                                                                        if (v6774)
                                                                        {
                                                                            v6815 = nextMaterial;
                                                                            v6816 = 0.0f;
                                                                        }
                                                                        else
                                                                        {
                                                                            float v6776 = 255.0f * v6269.w;
                                                                            uint v6778 = (uint(v6776) >> 4u) & 0xfu;
                                                                            float v6780 = asfloat(0x3d888889u) * float(v6778);
                                                                            v6815 = nextMaterial;
                                                                            v6816 = v6780;
                                                                        }
                                                                    }
                                                                    v6819 = v6816;
                                                                    v6820 = v6815;
                                                                }
                                                                v6822 = v6820;
                                                                v6823 = v6819;
                                                            }
                                                            else
                                                            {
                                                                v6760 = nextMaterial | 16u;
                                                                v6761 = 0.0f < v6269.w;
                                                                v6762 = v6761 ? v6760 : nextMaterial;
                                                                v6822 = v6762;
                                                                v6823 = v6269.w;
                                                            }
                                                        }
                                                        else
                                                        {
                                                            v6760 = nextMaterial | 16u;
                                                            v6761 = 0.0f < v6269.w;
                                                            v6762 = v6761 ? v6760 : nextMaterial;
                                                            v6822 = v6762;
                                                            v6823 = v6269.w;
                                                        }
                                                    }
                                                    else
                                                    {
                                                        v6822 = nextMaterial;
                                                        v6823 = 0.0f;
                                                    }
                                                }
                                                else
                                                {
                                                    v6822 = nextMaterial;
                                                    v6823 = 0.0f;
                                                }
                                            }
                                            else
                                            {
                                                v6822 = nextMaterial;
                                                v6823 = 0.0f;
                                            }
                                            v6825 = v6328;
                                            v6826 = v6326;
                                            v6827 = v6325;
                                            v6828 = v6326;
                                            v6829 = v6822;
                                            v6830 = v6823;
                                            v6831 = v6425;
                                            v6832 = v6325;
                                            v6833 = v6328;
                                        }
                                        else
                                        {
                                            v6825 = v6328;
                                            v6826 = v6326;
                                            v6827 = v6325;
                                            v6828 = v6326;
                                            v6829 = nextMaterial;
                                            v6830 = 0.0f;
                                            v6831 = v6425;
                                            v6832 = v6325;
                                            v6833 = v6328;
                                        }
                                    }
                                    else
                                    {
                                        uint v6555 = uint(mad(viewport.x, v6235, v6234));
                                        uint v6556 = v6555 >> 5u;
                                        uint v6557 = v6555 & 31u;
                                        uint v6558 = 1u << v6557;
                                        float4 v6559 = t2_5.Load(v6556);
                                        uint v6562 = v6558 & asuint(v6559.x);
                                        uint v6563 = nextMaterial & 8192u;
                                        uint v6692;
                                        uint v6693;
                                        float v6694;
                                        float v6695;
                                        float v6696;
                                        float v6697;
                                        float v6698;
                                        if (v6563 == 0u)
                                        {
                                            uint v6581 = nextMaterial & 1024u;
                                            uint v6685;
                                            uint v6686;
                                            float v6687;
                                            float v6688;
                                            float v6689;
                                            float v6690;
                                            if (v6581 == 0u)
                                            {
                                                v6685 = nextMaterial;
                                                v6686 = 0u;
                                                v6687 = v6328;
                                                v6688 = v6325;
                                                v6689 = v6425;
                                                v6690 = v6326;
                                            }
                                            else
                                            {
                                                float v6584 = 255.0f * v6278.x;
                                                float v6585 = 255.0f * v6273.x;
                                                float v6587 = 1.0f - v6269.w;
                                                float v6590 = 255.0f * v6278.y;
                                                uint v6592 = uint(v6590) << 8u;
                                                uint v6593 = v6592 & 1792u;
                                                uint v6594 = v6593 | uint(v6584);
                                                bool v6596 = (2047u == v6594) || (!(1.0f > v6278.z));
                                                float v6678;
                                                float v6679;
                                                float v6680;
                                                if (v6596)
                                                {
                                                    v6678 = v6328;
                                                    v6679 = v6325;
                                                    v6680 = v6326;
                                                }
                                                else
                                                {
                                                    float v6598 = v974.w * v6269.z;
                                                    float v6599 = v974.w * v6269.y;
                                                    float4 v6600 = t2_6.SampleLevel(smp0, float2(v6599, v6598), 0.0f);
                                                    uint v6603 = v6594 << 5u;
                                                    uint v6604 = v6603 | 12u;
                                                    uint v6605 = dispatch.w >> 22u;
                                                    uint v6606 = v6605 & 12u;
                                                    uint v6607 = 2147483584u - v6606;
                                                    uint v6609 = min(v6604, v6607) + v6606;
                                                    float4 v6610 = float4(t2_3.Load<float3>(v6609), 0.0f);
                                                    uint v6614 = v6603 + v6606;
                                                    float4 v6616 = float4(t2_3.Load<float3>(min(v6614, 2147483584u)), 0.0f);
                                                    float v6620 = v6616.y * v6610.y;
                                                    float v6621 = v6616.x * v6610.z;
                                                    float v6622 = v6616.z * v6610.y;
                                                    float v6623 = v6616.y * v6610.x;
                                                    float v6625 = v6616.z * v6610.x;
                                                    float v6626 = v6625 - v6621;
                                                    float v6627 = v6616.y * v6610.z;
                                                    float v6628 = v6627 - v6622;
                                                    float v6629 = mad(v6616.z, v6610.z, mad(v6616.x, v6610.x, v6620));
                                                    float v6630 = -v6610.y;
                                                    float v6631 = mad(v6630, v6629, v6616.y);
                                                    float v6632 = -v6610.x;
                                                    float v6633 = mad(v6632, v6629, v6616.x);
                                                    float v6634 = v6616.x * v6610.y;
                                                    float v6635 = v6634 - v6623;
                                                    float v6636 = -v6610.z;
                                                    float v6637 = mad(v6636, v6629, v6616.z);
                                                    float v6638 = v6626 * v6626;
                                                    float v6639 = v6631 * v6631;
                                                    float v6644 = max(mad(v6635, v6635, mad(v6628, v6628, v6638)), asfloat(0x00800000u));
                                                    float v6645 = rsqrt(v6644);
                                                    float v6646 = v6626 * v6645;
                                                    float v6647 = v6628 * v6645;
                                                    float v6648 = max(mad(v6637, v6637, mad(v6633, v6633, v6639)), asfloat(0x00800000u));
                                                    float v6649 = rsqrt(v6648);
                                                    float v6650 = v6631 * v6649;
                                                    float v6651 = v6635 * v6645;
                                                    float v6652 = v6633 * v6649;
                                                    float v6653 = 1.0f - v6278.z;
                                                    float v6654 = v6637 * v6649;
                                                    float v6657 = v974.z * mad(v6600.y, 2.0f, -1.0f);
                                                    float v6658 = v974.z * mad(v6600.x, 2.0f, -1.0f);
                                                    float v6659 = v6646 * v6657;
                                                    float v6660 = v6647 * v6657;
                                                    float v6661 = v6651 * v6657;
                                                    float v6665 = mad(v6653, mad(v6650, v6658, v6659), v6325);
                                                    float v6666 = mad(v6653, mad(v6652, v6658, v6660), v6328);
                                                    float v6667 = mad(v6653, mad(v6654, v6658, v6661), v6326);
                                                    float v6668 = v6665 * v6665;
                                                    float v6671 = max(mad(v6667, v6667, mad(v6666, v6666, v6668)), asfloat(0x00800000u));
                                                    float v6672 = rsqrt(v6671);
                                                    float v6673 = v6672 * v6665;
                                                    float v6674 = v6672 * v6667;
                                                    float v6675 = v6672 * v6666;
                                                    v6678 = v6675;
                                                    v6679 = v6673;
                                                    v6680 = v6674;
                                                }
                                                uint v6681 = (uint(v6585) >> 6u) & 0x1u;
                                                uint v6682 = nextMaterial | 1u;
                                                v6685 = v6682;
                                                v6686 = v6681;
                                                v6687 = v6678;
                                                v6688 = v6679;
                                                v6689 = v6587;
                                                v6690 = v6680;
                                            }
                                            v6692 = v6685;
                                            v6693 = v6686;
                                            v6694 = v6687;
                                            v6695 = v6688;
                                            v6696 = 0.0f;
                                            v6697 = v6689;
                                            v6698 = v6690;
                                        }
                                        else
                                        {
                                            float v6566 = 255.0f * v6278.x;
                                            uint v6568 = uint(v6566) & 128u;
                                            uint v6569 = v6562 | v6568;
                                            uint v6577;
                                            if (v6569 == 0u)
                                            {
                                                v6577 = 0u;
                                            }
                                            else
                                            {
                                                float v6572 = 255.0f * v6273.x;
                                                uint v6574 = (uint(v6572) >> 6u) & 0x1u;
                                                v6577 = v6574;
                                            }
                                            float v6578 = 1.0f - v6269.w;
                                            uint v6579 = nextMaterial | 16u;
                                            v6692 = v6579;
                                            v6693 = v6577;
                                            v6694 = v6328;
                                            v6695 = v6325;
                                            v6696 = v6278.w;
                                            v6697 = v6578;
                                            v6698 = v6326;
                                        }
                                        uint v6699 = v6692 & 1024u;
                                        uint v6701 = v6699 | v6562;
                                        float v6727;
                                        float v6728;
                                        float v6729;
                                        float v6730;
                                        float v6731;
                                        float v6732;
                                        float v6733;
                                        if (v6701 == 0u)
                                        {
                                            v6727 = v6328;
                                            v6728 = v6326;
                                            v6729 = v6325;
                                            v6730 = v6694;
                                            v6731 = v6695;
                                            v6732 = v6697;
                                            v6733 = v6698;
                                        }
                                        else
                                        {
                                            float v6704 = 1.0f - v6269.w;
                                            bool v6705 = v6693 == 0u;
                                            float v6706 = (v6699 != 0u) ? v6704 : v6697;
                                            if (v6705)
                                            {
                                                v6727 = v6328;
                                                v6728 = v6326;
                                                v6729 = v6325;
                                                v6730 = v6694;
                                                v6731 = v6695;
                                                v6732 = v6706;
                                                v6733 = v6698;
                                            }
                                            else
                                            {
                                                float v6708 = v6325 * v6325;
                                                float v6709 = v6695 * v6695;
                                                float v6711 = mad(v6694, v6694, v6709);
                                                float v6713 = mad(v6698, v6698, v6711);
                                                float v6714 = max(mad(v6326, v6326, mad(v6328, v6328, v6708)), asfloat(0x00800000u));
                                                float v6715 = rsqrt(v6714);
                                                float v6717 = rsqrt(max(v6713, asfloat(0x00800000u)));
                                                float v6718 = v6328 * v6715;
                                                float v6719 = v6325 * v6715;
                                                float v6720 = v6326 * v6715;
                                                float v6721 = v6694 * v6717;
                                                float v6722 = v6695 * v6717;
                                                float v6723 = v6698 * v6717;
                                                v6727 = v6718;
                                                v6728 = v6720;
                                                v6729 = v6719;
                                                v6730 = v6721;
                                                v6731 = v6722;
                                                v6732 = v6706;
                                                v6733 = v6723;
                                            }
                                        }
                                        v6825 = v6730;
                                        v6826 = v6733;
                                        v6827 = v6731;
                                        v6828 = v6728;
                                        v6829 = v6692;
                                        v6830 = v6696;
                                        v6831 = v6732;
                                        v6832 = v6729;
                                        v6833 = v6727;
                                    }
                                    v6835 = v6829;
                                    v6836 = v6833;
                                    v6837 = v6828;
                                    v6838 = v6832;
                                    v6839 = v6825;
                                    v6840 = v6826;
                                    v6841 = v6830;
                                    v6842 = v6827;
                                    v6843 = 1.0f;
                                    v6844 = 0.0f;
                                    v6845 = v6831;
                                    v6846 = 0.0f;
                                }
                                else
                                {
                                    float v6524 = mad(v6278.z, 2.0f, -1.0f);
                                    float v6525 = mad(v6278.w, 2.0f, -1.0f);
                                    float v6527 = 1.0f - abs(v6524);
                                    float v6530 = v6527 - abs(v6525);
                                    float v6531 = -v6530;
                                    uint v6533 = asuint(saturate(v6531));
                                    uint v6534 = v6533 ^ 0x80000000u;
                                    uint v6535 = (0.0f <= v6524) ? v6534 : v6533;
                                    float v6538 = v6524 + asfloat(v6535);
                                    uint v6539 = (0.0f <= v6525) ? v6534 : v6533;
                                    float v6541 = v6525 + asfloat(v6539);
                                    float v6542 = v6541 * v6541;
                                    float v6545 = max(mad(v6530, v6530, mad(v6538, v6538, v6542)), asfloat(0x00800000u));
                                    float v6546 = rsqrt(v6545);
                                    float v6547 = v6538 * v6546;
                                    float v6548 = v6541 * v6546;
                                    float v6549 = v6530 * v6546;
                                    v6835 = nextMaterial;
                                    v6836 = v6328;
                                    v6837 = v6326;
                                    v6838 = v6325;
                                    v6839 = v6328;
                                    v6840 = v6326;
                                    v6841 = v6269.w;
                                    v6842 = v6325;
                                    v6843 = v6549;
                                    v6844 = v6548;
                                    v6845 = v6425;
                                    v6846 = v6547;
                                }
                                uint v6847 = v6835 & 128u;
                                float v6848 = v6845 * v6841;
                                bool v6851 = 1.0f > v6845;
                                uint v6852 = v6261.y & 7u;
                                bool v6855 = (v6852 == 5u) || (v6847 == 0u);
                                float v6856 = v6855 ? v6836 : v6846;
                                uint v6857 = (v6835 >> 10u) & 0x1u;
                                float v6858 = v6855 ? v6837 : v6843;
                                float v6860 = v6855 ? v6838 : v6844;
                                uint v6861 = v6835 & 160u;
                                uint v6862 = (v6835 >> 7u) & 0x1u;
                                bool v6864 = v6862 == 1u;
                                uint v6865 = (v6835 >> 4u) & 0x1u;
                                float v6866 = v6864 ? v6846 : 0.0f;
                                float v6868 = (v6865 == 1u) ? saturate(v6848) : 0.0f;
                                float v6869 = (v6861 == 0u) ? v6868 : v6841;
                                float v6870 = v6864 ? v6843 : 0.0f;
                                uint v6871 = v6835 & 4294965247u;
                                float v6872 = v6864 ? v6844 : 0.0f;
                                bool v6873 = (v6857 == 1u) && v6851;
                                uint v6874 = v6873 ? v6871 : v6835;
                                uint v6875 = v6874 & 128u;
                                bool v6876 = v6875 == 0u;
                                float v6877 = v6876 ? v6856 : v6866;
                                float v6878 = v6876 ? v6858 : v6870;
                                float v6879 = v6876 ? v6860 : v6872;
                                bool v6880 = v6876 || (v6852 != 5u);
                                if (v6880)
                                {
                                    v6895 = v6877;
                                    v6896 = v6878;
                                    v6897 = v6879;
                                }
                                else
                                {
                                    float v6882 = mad(asfloat(0x3f7d70a4u), v6842, v6872);
                                    float v6883 = mad(asfloat(0x3f7d70a4u), v6839, v6866);
                                    float v6884 = mad(asfloat(0x3f7d70a4u), v6840, v6870);
                                    float v6885 = v6882 * v6882;
                                    float v6888 = max(mad(v6884, v6884, mad(v6883, v6883, v6885)), asfloat(0x00800000u));
                                    float v6889 = rsqrt(v6888);
                                    float v6890 = v6883 * v6889;
                                    float v6891 = v6882 * v6889;
                                    float v6892 = v6884 * v6889;
                                    v6895 = v6890;
                                    v6896 = v6892;
                                    v6897 = v6891;
                                }
                                bool v6898 = 0.0f != v6251.x;
                                bool v6899 = v6852 == 2u;
                                bool v6900 = 65535u == v6426;
                                uint v6901 = v6898 ? asuint(v6471) : 3212836864u;
                                bool v6902 = v6900 || v6899;
                                if (v6902)
                                {
                                    v6928 = v6261.y;
                                }
                                else
                                {
                                    uint v6904 = v6426 * 48u;
                                    uint v6905 = v6261.y & 4294967288u;
                                    uint v6906 = v6904 | 12u;
                                    uint v6907 = v6905 | 2u;
                                    uint v6908 = dispatch.w >> 24u;
                                    uint v6909 = v6908 & 12u;
                                    uint v6910 = 2147483584u - v6909;
                                    uint v6912 = min(v6906, v6910) + v6909;
                                    uint4 v6913 = uint4(t2_2.Load(v6912), 0u, 0u, 0u);
                                    uint v6915 = v6913.x >> 16u;
                                    uint v6916 = v6915 << 5u;
                                    uint v6917 = v6916 | 24u;
                                    uint v6918 = dispatch.w >> 26u;
                                    uint v6919 = v6918 & 12u;
                                    uint v6920 = v6917 + v6919;
                                    uint4 v6921 = uint4(t2_1.Load(v6920), 0u, 0u, 0u);
                                    uint v6923 = v6921.x & 0x40000u;
                                    uint v6925 = (v6923 == 0u) ? v6261.y : v6907;
                                    v6928 = v6925;
                                }
                                v6929 = 0.0f < v6463;
                                uint v6930 = v6874 & 0x40000u;
                                uint v6932 = v6929 ? 16u : 0u;
                                uint v6991;
                                uint v6971;
                                uint v6972;
                                uint v6973;
                                uint v6974;
                                uint v6975;
                                uint v6976;
                                uint v6977;
                                uint4 v6978;
                                uint v6979;
                                uint v6980;
                                uint v6981;
                                uint v6982;
                                uint v6983;
                                uint v6984;
                                uint v6985;
                                uint4 v6986;
                                uint v6987;
                                uint v6988;
                                uint v6992;
                                uint v6993;
                                uint v6995;
                                if (v6930 != 0u)
                                {
                                    if (v6900)
                                    {
                                        v6991 = 0u;
                                    }
                                    else
                                    {
                                        v6971 = v6426 * 48u;
                                        v6972 = v6971 | 12u;
                                        v6973 = dispatch.w >> 24u;
                                        v6974 = v6973 & 12u;
                                        v6975 = 2147483584u - v6974;
                                        v6976 = min(v6972, v6975);
                                        v6977 = v6976 + v6974;
                                        v6978 = uint4(t2_2.Load(v6977), 0u, 0u, 0u);
                                        v6979 = v6978.x;
                                        v6980 = v6979 >> 16u;
                                        v6981 = v6980 << 5u;
                                        v6982 = v6981 | 24u;
                                        v6983 = dispatch.w >> 26u;
                                        v6984 = v6983 & 12u;
                                        v6985 = v6982 + v6984;
                                        v6986 = uint4(t2_1.Load(v6985), 0u, 0u, 0u);
                                        v6987 = v6986.x;
                                        v6988 = (v6987 >> 20u) & 0x1u;
                                        v6991 = v6988;
                                    }
                                    v6992 = v6991 | v6932;
                                    v6993 = v6992 ^ 1u;
                                    v6995 = v6993;
                                }
                                else
                                {
                                    uint v6934 = v6874 & 16u;
                                    uint v6964;
                                    if (v6934 == 0u)
                                    {
                                        v6964 = 0u;
                                    }
                                    else
                                    {
                                        uint v6937 = v6261.y & 3u;
                                        bool v6940 = (v6852 == 4u) || (v6937 == 1u);
                                        bool v6941 = v6899 || v6940;
                                        uint v6958;
                                        if (v6941)
                                        {
                                            v6958 = 0u;
                                        }
                                        else
                                        {
                                            uint v6943 = dispatch.w >> 28u;
                                            uint v6944 = v6943 & 12u;
                                            uint v6945 = 2012u + v6944;
                                            float4 v6946 = float4(grid.Load<float>(v6945), 0.0f, 0.0f, 0.0f);
                                            if (v6946.x < v6869)
                                            {
                                                v6958 = 0xffffffffu;
                                            }
                                            else
                                            {
                                                uint v6950 = v6261.y & 23u;
                                                bool v6953 = (v6950 == 3u) && (0.0f < v6869);
                                                uint v6954 = v6953 ? 0xffffffffu : 0u;
                                                v6958 = v6954;
                                            }
                                        }
                                        bool v6959 = 0xffffffffu == v6958;
                                        if (v6959)
                                        {
                                            v6964 = 1u;
                                        }
                                        else
                                        {
                                            v6964 = 0u;
                                        }
                                    }
                                    bool v6965 = 0u != v6964;
                                    if (v6965)
                                    {
                                        if (v6900)
                                        {
                                            v6991 = 0u;
                                        }
                                        else
                                        {
                                            v6971 = v6426 * 48u;
                                            v6972 = v6971 | 12u;
                                            v6973 = dispatch.w >> 24u;
                                            v6974 = v6973 & 12u;
                                            v6975 = 2147483584u - v6974;
                                            v6976 = min(v6972, v6975);
                                            v6977 = v6976 + v6974;
                                            v6978 = uint4(t2_2.Load(v6977), 0u, 0u, 0u);
                                            v6979 = v6978.x;
                                            v6980 = v6979 >> 16u;
                                            v6981 = v6980 << 5u;
                                            v6982 = v6981 | 24u;
                                            v6983 = dispatch.w >> 26u;
                                            v6984 = v6983 & 12u;
                                            v6985 = v6982 + v6984;
                                            v6986 = uint4(t2_1.Load(v6985), 0u, 0u, 0u);
                                            v6987 = v6986.x;
                                            v6988 = (v6987 >> 20u) & 0x1u;
                                            v6991 = v6988;
                                        }
                                        v6992 = v6991 | v6932;
                                        v6993 = v6992 ^ 1u;
                                        v6995 = v6993;
                                    }
                                    else
                                    {
                                        v6995 = v6932;
                                    }
                                }
                                uint nextFlags = WaveReadLaneFirst(v6995);
                                bool v6997 = 0.0f < v6520;
                                uint v6998 = nextFlags | 2u;
                                float v6999 = v6898 ? v6471 : -1.0f;
                                bool v7001 = v6997 && v990;
                                uint v7002 = v7001 ? v6998 : nextFlags;
                                uint v7003 = v6261.y >> 1u;
                                uint v7004 = v7003 & 4u;
                                if ((!(0.0f <= v6999)))
                                {
                                    v7085 = v6901;
                                }
                                else
                                {
                                    uint v7080;
                                    if (tileGrid.z > 16u)
                                    {
                                        bool v7017 = v984 || v979;
                                        if (v7017)
                                        {
                                            v7080 = 0u;
                                        }
                                        else
                                        {
                                            float v7050 = asfloat(correctedBits);
                                            float v7051 = v6234 * v7050;
                                            float v7052 = v6235 * v7050;
                                            float v7055 = 0.5f + floor(v7051);
                                            float v7056 = 0.5f + floor(v7052);
                                            float v7057 = v7055 * tileSize;
                                            float v7058 = v7056 * tileSize;
                                            float v7059 = viewport.z * v7057;
                                            float v7060 = viewport.w * v7058;
                                            float4 v7061 = depthView(depthSlot).GatherRed(smp1, float2(v7059, v7060));
                                            bool v7070 = asuint(v7061.x) == 1u;
                                            bool v7071 = asuint(v7061.y) == 1u;
                                            bool v7072 = asuint(v7061.z) == 1u;
                                            bool v7073 = asuint(v7061.w) == 1u;
                                            bool v7074 = v7071 && v7070;
                                            bool v7075 = v7072 && v7074;
                                            bool v7076 = v7073 && v7075;
                                            uint v7077 = v7076 ? 1u : 0u;
                                            v7080 = v7077;
                                        }
                                    }
                                    else
                                    {
                                        bool v7008 = v984 || v979;
                                        if (v7008)
                                        {
                                            v7080 = 0u;
                                        }
                                        else
                                        {
                                            uint v7010 = retryX >> 4u;
                                            uint4 v7011 = maskView(depthSlot).Load(int3(v7010, v6241, 0u));
                                            uint v7014 = (v7011.x != 0u) ? 1u : 0u;
                                            v7080 = v7014;
                                        }
                                    }
                                    bool v7081 = 0u == v7080;
                                    uint v7082 = v7081 ? v6901 : 3212836864u;
                                    v7085 = v7082;
                                }
                                uint candidateFlags = v7002 | v7004;
                                uint nextLevel;
                                float3 nextCoord;
                                float3 position = float3(retryPositionX, retryPositionY, retryPositionZ);
                                if (!projectGrid(info, position, nextCoord, nextLevel)) return;
                                bool nextOccupied = probeGrid(voxelSlot, info.size, nextLevel, nextCoord);
                                probeFlags = nextOccupied ? (candidateFlags | 8u) : candidateFlags;

                                float v11228 = asfloat(v7085);
                                float v11230 = normalY * v6897;
                                float v11231 = record.y - v11228;
                                bool v11232 = int(2u) > int(remaining);
                                precise float v11233 = 1.0f / max(asfloat(0x38d1b717u), v11228);
                                float v11234 = mad(normalX, v6895, v11230);
                                v11235 = 0xffffffffu + remaining;
                                float v11236 = mad(normalZ, v6896, v11234);
                                float v11238 = abs(v11231) * v11233;
                                bool v11240 = !(asfloat(0x3f333333u) < v11236);
                                bool v11241 = !(asfloat(0x3e19999au) > saturate(v11238));
                                bool v11242 = v11240 || v11232;
                                bool v11243 = v11241 || v11242;
                                bool stopWalk = WaveActiveAnyTrue(v11243);
                                if (stopWalk)
                                {
                                    break;
                                }
                                else
                                {
                                    uint v11246 = attempt + 1u;
                                    uint v11247 = v6183 + 1u;
                                    if (v11247 < 4096u)
                                    {
                                        v6183 = v11247;
                                        attempt = v11246;
                                        remaining = v11235;
                                        continue;
                                    }
                                    else
                                    {
                                        return;
                                    }
                                }
                            }
                            bool v11250 = 0.0f <= v6896;
                            uint v11251 = 4294967288u & v6928;
                            uint v11252 = 2u | v11251;
                            float v11253 = v11250 ? 1.0f : -1.0f;
                            float v11254 = v11253 + v6896;
                            uint v11255 = v6929 ? v11252 : v6928;
                            float v11256 = v11253 * v6895;
                            precise float v11257 = 1.0f / v11254;
                            uint v11258 = retryX * 2438952949u;
                            precise float v11259 = v11257 * v6897;
                            bool v11260 = v6897 == 0.0f;
                            float v11261 = v11260 ? 0.0f : v11259;
                            float v11262 = v11261 * v6895;
                            float v11263 = -v11253;
                            float v11264 = mad(v11261, v6897, v11263);
                            float v11265 = v11262 * v11253;
                            float v11266 = v11256 * v6895;
                            uint v11268 = retryY * 2438952949u;
                            uint v11269 = 1013904223u + v11268;
                            uint v11270 = v11269 * 2438952949u;
                            uint v11271 = v11270 + v11258;
                            uint v11272 = 1013904223u + v11271;
                            uint v11273 = v11272 * 2438952949u;
                            uint v11274 = v11272 >> 16u;
                            uint v11275 = v11274 ^ v11272;
                            uint v11276 = v11273 + v11269;
                            uint v11277 = v11276 >> 16u;
                            uint v11278 = v11277 ^ v11276;
                            uint v11279 = v11278 * 2438952949u;
                            uint v11280 = v11279 + v11275;
                            uint v11281 = v11280 * 2438952949u;
                            uint v11282 = v11280 >> 16u;
                            uint v11283 = v11282 ^ v11280;
                            uint v11284 = v11281 + v11278;
                            uint v11285 = v11284 >> 16u;
                            uint v11286 = v11285 ^ v11284;
                            v11288 = v11235;
                            v11289 = v6895;
                            v11290 = v6896;
                            v11291 = v6897;
                            v11292 = v7085;
                            v11293 = retryX;
                            v11294 = retryY;
                            v11295 = v11256;
                            v11296 = v11264;
                            v11297 = v11265;
                            v11298 = mad(v11266, v11257, -1.0f);
                            v11299 = v11286;
                            v11300 = probeFlags;
                            v11301 = v11255;
                            v11302 = v11283;
                            v11303 = v11262;
                        }
                        else
                        {
                            v6180 = v6160;
                            v11288 = layerLimit;
                            v11289 = v1760;
                            v11290 = v1761;
                            v11291 = v1762;
                            v11292 = v1987;
                            v11293 = sampleX;
                            v11294 = sampleY;
                            v11295 = v1775;
                            v11296 = v1794;
                            v11297 = v1792;
                            v11298 = v1797;
                            v11299 = v1833;
                            v11300 = v6180;
                            v11301 = v1834;
                            v11302 = v1827;
                            v11303 = v1787;
                        }
                    }
                    else
                    {
                        v6180 = resolvedFlags;
                        v11288 = layerLimit;
                        v11289 = v1760;
                        v11290 = v1761;
                        v11291 = v1762;
                        v11292 = v1987;
                        v11293 = sampleX;
                        v11294 = sampleY;
                        v11295 = v1775;
                        v11296 = v1794;
                        v11297 = v1792;
                        v11298 = v1797;
                        v11299 = v1833;
                        v11300 = v6180;
                        v11301 = v1834;
                        v11302 = v1827;
                        v11303 = v1787;
                    }

                    // Merge the first and retried candidates, then pack this layer.
                    uint v11304 = v219 ^ v11299;
                    uint v11305 = v11302 & 65535u;
                    float v11307 = float(v11304);
                    float v11309 = asfloat(0x2f800000u) * v11307;
                    float v11310 = frac(mad(asfloat(0x37800000u), float(v11305), v234));
                    float v11312 = (v11310 >= 1.0f) ? asfloat(0x3f7fffffu) : v11310;
                    float v11314 = -trunc(v11309);
                    float v11315 = mad(asfloat(0x2f800000u), v11307, v11314);
                    float v11316 = sqrt(v11312);
                    float v11317 = 1.0f - v11312;
                    float v11319 = v11315 - round(v11315);
                    float v11320 = v11319 * asfloat(0x40c90fdbu);
                    float v11323 = cos(v11320) * v11316;
                    float v11324 = sqrt(v11317);
                    float v11325 = sin(v11320) * v11316;
                    float v11326 = v11323 * v11297;
                    float v11327 = v11323 * v11298;
                    float v11328 = v11323 * v11295;
                    float v11329 = mad(v11325, v11296, v11326);
                    float v11330 = mad(v11325, v11303, v11327);
                    float v11331 = mad(v11325, v11291, v11328);
                    float v11332 = mad(v11324, v11291, v11329);
                    uint v11333 = asuint(v11332);
                    float v11334 = mad(v11324, v11289, v11330);
                    uint v11335 = asuint(v11334);
                    float v11336 = mad(v11324, v11290, v11331);
                    uint v11337 = 0x80000000u & v11333;
                    float v11338 = abs(v11334);
                    float v11339 = abs(v11332);
                    float v11341 = min(v11338, v11339);
                    float v11343 = 1.0f - abs(v11336);
                    uint v11345 = 0x80000000u & v11335;
                    float v11346 = asfloat(0x1f800000u) + max(v11338, v11339);
                    float v11347 = sqrt(v11343);
                    precise float v11348 = 1.0f / v11346;
                    precise float v11349 = v11341 * v11348;
                    float v11351 = (v11341 == 0.0f) ? 0.0f : v11349;
                    float v11352 = mad(asfloat(0xbccdf082u), v11351, asfloat(0x3d2ba368u));
                    float v11354 = mad(mad(v11352, v11351, asfloat(0x3db4962eu)), v11351, asfloat(0xbe7d450eu));
                    float v11356 = mad(mad(v11354, v11351, asfloat(0x3bc9c25au)), v11351, asfloat(0x3f22dfbeu));
                    float v11357 = -v11356;
                    bool v11360 = 0.0f > v11336;
                    float v11361 = (v11338 < v11339) ? mad(v11357, v11351, asfloat(0x3f7fffbcu)) : mad(v11356, v11351, asfloat(0x36887c4bu));
                    float v11362 = -v11361;
                    float v11363 = mad(v11347, v11362, v11347);
                    float v11365 = v11361 * v11347;
                    float v11369 = 1.0f - v11363;
                    uint v11371 = v11360 ? asuint(mad(v11362, v11347, 1.0f)) : asuint(v11363);
                    uint v11372 = v11360 ? asuint(v11369) : asuint(v11365);
                    uint v11373 = v11371 ^ v11345;
                    uint v11374 = v11372 ^ v11337;
                    float v11375 = asfloat(v11373);
                    float v11376 = mad(v11375, 0.5f, 0.5f);
                    float v11377 = asfloat(v11374);
                    float v11378 = mad(v11377, 0.5f, 0.5f);
                    float v11380 = abs(v11377) + -0.5f;
                    float v11381 = v11380 * 0.5f;
                    bool v11382 = 0.5f < v11376;
                    bool v11384 = 0.5f < v11378;
                    bool v11385 = v11384 && v11382;
                    uint v11386 = v11385 ? 1u : 0u;
                    float v11389 = abs(v11375) + -0.5f;
                    bool v11390 = v11384 && (0.5f > v11376);
                    uint v11391 = v11390 ? 2u : v11386;
                    bool v11393 = (0.5f > v11378) && v11382;
                    uint v11394 = v11393 ? 3u : v11391;
                    bool v11395 = 0.0f < mad(0.5f, v11389, v11381);
                    uint v11398 = 4u | v11394;
                    uint v11399 = 23u & v11301;
                    uint v11402 = v11395 ? v11398 : v11394;
                    bool v11403 = 0u == v11288;
                    uint v11404 = uint(mad(4095.5f, v11377, 4095.5f)) << 13u;
                    uint v11405 = v11402 << 26u;
                    uint v11406 = v11404 | uint(mad(4095.5f, v11375, 4095.5f));
                    uint v11407 = v11406 | v11405;
                    uint v11408 = 7u & v11301;
                    uint v11409 = 0x80000000u | v11407;
                    uint v11411 = v11403 ? v11409 : v11407;
                    uint v11413 = v1000 << 7u;
                    uint v11414 = v11413 + lane;
                    bool v11415 = (3u == v11399) || (3u == v11408);
                    uint v11416 = v11415 ? 0u : v11288;
                    float v11417 = asfloat(v11411);
                    samples[min(v11414, 0x7ffffffu)] = float4(v11417, v11417, v11417, v11417);
                    if (leader)
                    {
                        float v11421 = mad(v11289, 0.5f, 0.5f);
                        float v11423 = mad(v11291, 0.5f, 0.5f);
                        float v11425 = mad(v11290, 0.5f, 0.5f);
                        uint v11427 = 32u | v11300;
                        bool v11428 = int(0u) < int(v11288);
                        float v11429 = 255.0f * saturate(v11421);
                        float v11430 = 255.0f * saturate(v11423);
                        float v11431 = 255.0f * saturate(v11425);
                        uint v11432 = v11428 ? v11427 : v11300;
                        uint v11437 = v11432 << 26u;
                        uint v11442 = uint(min(max(round(v11430), 0.0f), 255.0f)) << 8u;
                        uint v11443 = uint(min(max(round(v11429), 0.0f), 255.0f)) & 4294902015u;
                        uint v11444 = v11443 | v11442;
                        uint v11445 = v11294 << 13u;
                        uint v11446 = v11301 << 24u;
                        uint v11451 = uint(min(max(round(v11431), 0.0f), 255.0f)) << 16u;
                        uint v11452 = v11444 & 4278255615u;
                        uint v11453 = v11452 | v11451;
                        uint v11454 = v11445 | v11293;
                        uint v11455 = v11403 ? 3212836864u : v11292;
                        uint v11460 = uint(min(max(round(0.0f), 0.0f), 255.0f)) << 24u;
                        uint v11461 = v11453 & 0xffffffu;
                        uint v11462 = v11461 | v11460;
                        uint v11463 = v11454 | v11437;
                        uint v11464 = v11462 | v11446;
                        uint v11465 = v1000 * 12u;
                        uint v11466 = dispatch.w >> 18u;
                        uint v11467 = v11466 & 12u;
                        uint v11468 = 2147483584u - v11467;
                        uint v11470 = min(v11465, v11468) + v11467;
                        records.Store3(v11470, uint3(v11463, v11455, v11464));
                    }
                    v11473 = v11416;
                    v11474 = v11335;
                    v11475 = v11333;
                    v11476 = v11336;
                }
                else
                {
                    v11473 = layerLimit;
                    v11474 = v995;
                    v11475 = v996;
                    v11476 = v997;
                }
                uint v11477 = v1000 << 7u;
                uint v11479 = 0u;
                uint v11480 = v957;
                [loop] while (true)
                {
                    uint v11481 = v11477 + v11480;
                    uint v11482 = 32u + v11480;
                    samples[min(v11481, 0x7ffffffu)] = asfloat(0x81ffefffu).xxxx;
                    if (127u < v11482)
                    {
                        break;
                    }
                    else
                    {
                        uint v11486 = v11479 + 1u;
                        if (v11486 < 4096u)
                        {
                            v11479 = v11486;
                            v11480 = v11482;
                            continue;
                        }
                        else
                        {
                            return;
                        }
                    }
                }
                uint v11489 = layerIndex + 1u;
                if (v11489 >= layerCount)
                {
                    break;
                }
                else
                {
                    uint v11492 = v992 + 1u;
                    if (v11492 < 4096u)
                    {
                        v992 = v11492;
                        layerIndex = v11489;
                        layerLimit = v11473;
                        v995 = v11474;
                        v996 = v11475;
                        v997 = v11476;
                        continue;
                    }
                    else
                    {
                        return;
                    }
                }
            }
            bool v11495 = int(1u) > int(v11473);
            v13001 = v11495;
            v11581 = v11474;
            v11582 = v11475;
            v11583 = v11476;
        }
        uint v11638;
        uint v11639;
        uint v11640;
        float v11641;
        if (v13001)
        {
            v11638 = v206;
            v11639 = v11581;
            v11640 = v11582;
            v11641 = v11583;
        }
        else
        {
            uint v11590 = pixelY << 13u;
            float v11591 = 255.0f * saturate(mad(normalX, 0.5f, 0.5f));
            float v11592 = 255.0f * saturate(mad(normalY, 0.5f, 0.5f));
            float v11593 = 255.0f * saturate(mad(normalZ, 0.5f, 0.5f));
            uint v11594 = v206 | 32u;
            uint v11595 = v11590 | pixelX;
            uint v11600 = v11594 << 26u;
            uint v11601 = packedNormal & 4278190080u;
            uint v11602 = v11595 | v11600;
            uint v11607 = uint(min(max(round(v11592), 0.0f), 255.0f)) << 8u;
            uint v11608 = uint(min(max(round(v11591), 0.0f), 255.0f)) & 4294902015u;
            uint v11609 = v11608 | v11607;
            uint v11614 = uint(min(max(round(v11593), 0.0f), 255.0f)) << 16u;
            uint v11615 = v11609 & 4278255615u;
            uint v11616 = v11615 | v11614;
            uint v11621 = uint(min(max(round(0.0f), 0.0f), 255.0f)) << 24u;
            uint v11622 = v11616 & 0xffffffu;
            uint v11623 = v11622 | v11621;
            uint v11624 = v11601 | v11623;
            uint4 v11625 = roots[1];
            uint v11627 = v11625.w >> 18u;
            uint v11628 = v11627 & 12u;
            uint v11629 = 2147483584u - v11628;
            uint v11631 = min(v11, v11629) + v11628;
            records.Store3(v11631, uint3(v11602, asuint(record.y), v11624));
            v11638 = v11594;
            v11639 = v11581;
            v11640 = v11582;
            v11641 = v11583;
        }

        // Resample the shared distribution and pack the remaining directions.
        uint v11642 = 1u & v11638;
        uint4 v11647 = frame[2];
        uint sampleIndex = 1u;
        uint v11651 = v11639;
        uint v11652 = v11640;
        float v11653 = v11641;
        [loop] while (true)
        {
            uint v11654 = sampleIndex << 5u;
            uint v11655 = v11654 + lane;
            uint v11656 = v11655 - 32u;
            bool v11659 = float(v11656) < float(contribution);
            bool v11660 = (119u < v11655) && (1u == v11642);
            bool v11661 = v11659 ? v11660 : true;
            uint v11840;
            uint v11841;
            float v11842;
            if (v11661)
            {
                v11840 = v11651;
                v11841 = v11652;
                v11842 = v11653;
            }
            else
            {
                uint v11663 = v11647.z & 0xffffffu;
                uint v11664 = v11655 & 0xffffffu;
                uint v11665 = v11664 * 12616645u + 1013904223u;
                uint v11666 = v11663 * 12616645u;
                uint v11667 = 1013904223u + v11666;
                uint v11727;
                if (0u == sampleCount)
                {
                    v11727 = 0u;
                }
                else
                {
                    uint v11669 = recordIndex & 0xffffffu;
                    uint v11672 = sampleTable[sampleCount - 1u].x;
                    uint v11673 = v11669 * 12616645u;
                    uint v11674 = 1013904223u + v11673;
                    uint v11675 = v11665 & 0xffffffu;
                    uint v11676 = v11667 & 0xffffffu;
                    uint v11677 = v11675 * v11676 + v11674;
                    uint v11678 = v11677 & 0xffffffu;
                    uint v11679 = v11678 * v11676 + v11665;
                    uint v11680 = v11677 >> 12u;
                    uint v11681 = v11679 & 0xffffffu;
                    uint v11682 = v11678 * v11681 + v11667;
                    uint v11683 = v11679 >> 12u;
                    uint v11684 = v11680 ^ v11677;
                    uint v11685 = v11682 >> 12u;
                    uint v11686 = v11683 ^ v11679;
                    float v11688 = asfloat(0x33800000u) * asfloat(v11672);
                    uint v11689 = v11685 ^ v11682;
                    uint v11690 = v11686 * v11689 + v11684;
                    uint v11691 = 0xffffffu & v11690;
                    float v11693 = v11688 * float(v11691);
                    // Use the first entry strictly above the random threshold.
                    uint index = 0u;
                    [loop] while (index + 1u < sampleCount && !(asfloat(sampleTable[index].x) > v11693))
                        ++index;
                    uint2 chosen = sampleTable[index];
                    v11727 = asfloat(chosen.x) > v11693 ? chosen.y : 0u;
                }
                uint v11728 = pixelY * 12616645u;
                uint v11729 = pixelX * 12616645u;
                uint v11730 = 1013904223u + v11728;
                uint v11731 = v11667 & 0xffffffu;
                uint v11732 = v11730 & 0xffffffu;
                uint v11733 = 1013904223u + v11729;
                uint v11734 = v11732 * v11731;
                uint v11735 = v11733 + v11734;
                uint v11736 = v11735 & 0xffffffu;
                uint v11737 = v11665 & 0xffffffu;
                uint v11738 = v11736 * v11737 + v11730;
                uint v11739 = v11735 >> 12u;
                uint v11740 = v11738 & 0xffffffu;
                uint v11741 = v11736 * v11740 + v11665;
                uint v11742 = v11738 >> 12u;
                uint v11743 = v11735 ^ v11739;
                uint v11744 = v11741 & 0xffffffu;
                uint v11745 = v11740 * v11744 + v11667;
                uint v11746 = v11741 >> 12u;
                uint v11747 = v11742 ^ v11738;
                uint v11748 = v11745 >> 12u;
                uint v11749 = v11746 ^ v11741;
                uint v11750 = v11748 ^ v11745;
                uint v11751 = v11747 * v11750 + v11743;
                uint v11752 = v11751 & 0xffffffu;
                uint v11753 = v11752 * v11749 + v11747;
                uint v11754 = 0xffffffu & v11753;
                float v11756 = f16tof32(v11727);
                float v11757 = v11756 + -0.125f;
                uint v11758 = v11727 >> 16u;
                float v11760 = f16tof32(v11758) + -0.125f;
                float v11764 = max(mad(asfloat(0x32800000u), float(v11752), v11757), 0.0625f);
                float v11766 = max(mad(asfloat(0x32800000u), float(v11754), v11760), 0.0625f);
                float v11768 = mad(min(v11764, 0.9375f), 2.0f, -1.0f);
                float v11769 = mad(min(v11766, 0.9375f), 2.0f, -1.0f);
                float v11770 = v11769 + v11768;
                float v11771 = v11770 * 0.5f;
                float v11773 = v11768 - v11769;
                float v11774 = v11773 * 0.5f;
                float v11777 = 1.0f - abs(v11771);
                uint v11778 = 0x7fffffffu & asuint(v11771);
                uint v11779 = 0x7fffffffu & asuint(v11774);
                float v11781 = v11777 - abs(v11774);
                float v11783 = 1.0f - abs(v11781);
                bool v11785 = abs(v11783) > 0.0f;
                precise float v11786 = 1.0f / v11783;
                float v11789 = asfloat(v11779) - asfloat(v11778);
                float v11791 = asfloat(0x3f490fdbu) * mad(v11789, v11786, 1.0f);
                float v11792 = v11785 ? v11791 : 0.0f;
                float v11793 = asfloat(0x3e22f983u) * v11792;
                float v11796 = -trunc(v11793);
                float v11797 = mad(v11792, asfloat(0x3e22f983u), v11796);
                float v11798 = -v11783;
                float v11801 = v11797 - round(v11797);
                float v11802 = v11801 * asfloat(0x40c90fdbu);
                uint v11808 = 0x7fffffffu & asuint(cos(v11802));
                float v11809 = sqrt(mad(v11798, v11783, 2.0f)) * v11783;
                uint v11810 = v11808 ^ 0x80000000u;
                uint v11811 = (0.0f > v11771) ? v11810 : v11808;
                uint v11815 = 0x7fffffffu & asuint(sin(v11802));
                float v11817 = asfloat(v11811) * v11809;
                uint v11818 = 0x7fffffffu & asuint(mad(v11798, v11783, 1.0f));
                uint v11819 = v11815 ^ 0x80000000u;
                uint v11820 = (0.0f > v11774) ? v11819 : v11815;
                float v11822 = v11817 * v96;
                float v11823 = v11817 * v100;
                float v11824 = v11817 * v84;
                float v11826 = asfloat(v11820) * v11809;
                uint v11827 = v11818 ^ 0x80000000u;
                uint v11828 = (0.0f > v11781) ? v11827 : v11818;
                float v11832 = asfloat(v11828);
                v11840 = asuint(mad(v11832, normalX, mad(v11826, v95, v11822)));
                v11841 = asuint(mad(v11832, normalY, mad(v11826, v99, v11823)));
                v11842 = mad(normalZ, v11832, mad(v11826, normalY, v11824));
            }
            bool v11844 = v11659 && (!v11660);
            uint v11909;
            uint v11910;
            float v11911;
            if (v11844)
            {
                v11909 = v11840;
                v11910 = v11841;
                v11911 = v11842;
            }
            else
            {
                if (v11660)
                {
                    uint v11848 = v11655 - 24u;
                    float v11851 = 0.5f + float(v11848);
                    uint v11852 = v203 ^ reversebits(v11848);
                    float v11854 = frac(mad(0.125f, v11851, v253));
                    float v11856 = (v11854 >= 1.0f) ? asfloat(0x3f7fffffu) : v11854;
                    float v11858 = mad(v11856, 2.0f, -1.0f);
                    float v11859 = mad(asfloat(0x30000000u), float(v11852), -1.0f);
                    bool v11862 = abs(v11858) > abs(v11859);
                    precise float v11863 = 1.0f / v11858;
                    precise float v11864 = v11859 * v11863;
                    float v11866 = (v11859 == 0.0f) ? 0.0f : v11864;
                    float v11867 = asfloat(0x3f490fdbu) * v11866;
                    precise float v11868 = 1.0f / v11859;
                    precise float v11869 = v11858 * v11868;
                    float v11871 = (v11858 == 0.0f) ? 0.0f : v11869;
                    float v11872 = mad(v11871, asfloat(0xbf490fdbu), asfloat(0x3fc90fdbu));
                    float v11873 = v11862 ? v11867 : v11872;
                    float v11874 = asfloat(0x3e22f983u) * v11873;
                    float v11875 = v11862 ? v11858 : v11859;
                    float v11876 = asfloat(0x3f36d211u) * v11875;
                    float v11878 = -trunc(v11874);
                    float v11879 = mad(v11873, asfloat(0x3e22f983u), v11878);
                    float v11881 = v11879 - round(v11879);
                    float v11882 = v11881 * asfloat(0x40c90fdbu);
                    float v11885 = v11876 * sin(v11882);
                    float v11886 = v11876 * cos(v11882);
                    float v11887 = -v11885;
                    float v11889 = v11886 * v96;
                    float v11890 = -v11886;
                    float v11892 = v11886 * v100;
                    float v11893 = v11886 * v84;
                    float v11898 = -sqrt(mad(v11890, v11886, mad(v11887, v11885, 1.0f)));
                    float v11899 = -mad(v11885, v95, v11889);
                    float v11902 = -mad(v11885, v99, v11892);
                    float v11905 = -mad(v11885, normalY, v11893);
                    v11909 = asuint(mad(v11898, normalX, v11899));
                    v11910 = asuint(mad(v11898, normalY, v11902));
                    v11911 = mad(v11898, normalZ, v11905);
                }
                else
                {
                    v11909 = v11840;
                    v11910 = v11841;
                    v11911 = v11842;
                }
            }
            float v11912 = asfloat(v11909);
            float v11913 = abs(v11912);
            float v11914 = asfloat(v11910);
            float v11915 = abs(v11914);
            float v11917 = min(v11913, v11915);
            float v11918 = abs(v11911);
            float v11919 = 1.0f - v11918;
            uint v11921 = 0x80000000u & v11909;
            float v11922 = asfloat(0x1f800000u) + max(v11913, v11915);
            uint v11923 = 0x80000000u & v11910;
            float v11924 = sqrt(v11919);
            uint v11925 = v869 + v11655;
            uint v11926 = sampleIndex + 1u;
            precise float v11927 = 1.0f / v11922;
            precise float v11928 = v11917 * v11927;
            float v11930 = (v11917 == 0.0f) ? 0.0f : v11928;
            float v11931 = mad(v11930, asfloat(0xbccdf082u), asfloat(0x3d2ba368u));
            float v11933 = mad(mad(v11931, v11930, asfloat(0x3db4962eu)), v11930, asfloat(0xbe7d450eu));
            float v11935 = mad(mad(v11933, v11930, asfloat(0x3bc9c25au)), v11930, asfloat(0x3f22dfbeu));
            float v11937 = -v11935;
            bool v11939 = 0.0f > v11911;
            float v11940 = (v11913 < v11915) ? mad(v11937, v11930, asfloat(0x3f7fffbcu)) : mad(v11935, v11930, asfloat(0x36887c4bu));
            float v11941 = -v11940;
            float v11942 = mad(v11924, v11941, v11924);
            float v11944 = v11940 * v11924;
            float v11948 = 1.0f - v11942;
            uint v11950 = v11939 ? asuint(mad(v11941, v11924, 1.0f)) : asuint(v11942);
            uint v11951 = v11939 ? asuint(v11948) : asuint(v11944);
            uint v11952 = v11950 ^ v11921;
            uint v11953 = v11951 ^ v11923;
            float v11954 = asfloat(v11952);
            float v11955 = mad(v11954, 0.5f, 0.5f);
            float v11956 = asfloat(v11953);
            float v11957 = mad(v11956, 0.5f, 0.5f);
            float v11959 = abs(v11956) + -0.5f;
            float v11960 = v11959 * 0.5f;
            bool v11961 = 0.5f < v11955;
            bool v11964 = 0.5f < v11957;
            bool v11966 = v11964 && v11961;
            uint v11967 = v11966 ? 1u : 0u;
            float v11970 = abs(v11954) + -0.5f;
            uint v11972 = uint(mad(4095.5f, v11956, 4095.5f)) << 13u;
            bool v11973 = v11964 && (0.5f > v11955);
            uint v11974 = v11973 ? 2u : v11967;
            bool v11978 = (0.5f > v11957) && v11961;
            uint v11979 = v11978 ? 3u : v11974;
            bool v11980 = 0.0f < mad(0.5f, v11970, v11960);
            uint v11981 = 4u | v11979;
            uint v11982 = v11980 ? v11981 : v11979;
            uint v11983 = v11982 << 26u;
            uint v11984 = v11972 | uint(mad(4095.5f, v11954, 4095.5f));
            uint v11985 = v11984 | v11983;
            uint v11986 = 0x80000000u | v11985;
            bool v11987 = v11659 || v11660;
            uint v11988 = v11987 ? v11985 : v11986;
            float v11989 = asfloat(v11988);
            samples[min(v11925, 0x7ffffffu)] = float4(v11989, v11989, v11989, v11989);
            if (v11926 == 4u)
            {
                break;
            }
            else
            {
                sampleIndex = v11926;
                v11651 = v11909;
                v11652 = v11910;
                v11653 = v11911;
                continue;
            }
        }
        if (leader)
        {
            // Select the output bin using its own tile size and the original dither.
            precise float invBinSize = 1.0f / float(binGrid.z);
            uint2 bin = splitTile(uint2(pixelX, pixelY), binGrid.z, invBinSize);
            uint v12028 = v11647.z & 0xffffffu;
            uint v12029 = pixelX * 12616645u;
            uint v12030 = pixelY * 12616645u;
            uint v12031 = v12028 * 12616645u;
            uint v12032 = 1013904223u + v12030;
            uint v12033 = 1013904223u + v12031;
            uint v12034 = v12032 & 0xffffffu;
            uint v12035 = v12033 & 0xffffffu;
            uint v12036 = 1013904223u + v12029;
            uint v12037 = v12034 * v12035;
            uint v12039 = v12036 + v12037;
            uint v12040 = v12039 & 0xffffffu;
            uint v12041 = v12039 >> 12u;
            uint v12042 = v12040 * v12035;
            uint v12044 = v12032 + v12042;
            uint v12045 = v12044 & 0xffffffu;
            uint v12046 = v12044 >> 12u;
            uint v12047 = v12040 * v12045;
            uint v12048 = v12039 ^ v12041;
            uint v12049 = v12033 + v12047;
            uint v12050 = v12049 >> 12u;
            uint v12051 = v12044 ^ v12046;
            float v12052 = max(0.0f, mad(0.0625f, float(bin.y), -0.5f));
            uint v12053 = v12049 ^ v12050;
            float v12055 = frac(v12052);
            float v12057 = (v12055 >= 1.0f) ? asfloat(0x3f7fffffu) : v12055;
            uint v12058 = v12053 & 0xffffffu;
            uint v12059 = v12051 * v12058 + v12048;
            uint v12060 = v12059 & 0xffffffu;
            uint v12061 = v12060 * v12058 + v12051;
            uint4 v12063 = frame[9];
            uint v12066 = 0xffffffu & v12061;
            float v12070 = max(0.0f, mad(0.0625f, float(bin.x), -0.5f));
            float v12071 = asfloat(0x33800000u) * float(v12060);
            float v12072 = asfloat(0x33800000u) * float(v12066);
            float v12073 = frac(v12070);
            float v12075 = (v12073 >= 1.0f) ? asfloat(0x3f7fffffu) : v12073;
            uint v12078 = v12063.y + 0xffffffffu;
            uint v12079 = (uint)(v12057 > v12072);
            uint v12080 = uint(int(v12052)) + v12079;
            uint v12084 = uint(min(int(uint(max(int(0u), int(v12078)))), int(v12080)));
            uint v12085 = uint(max(int(uint(min(int(0u), int(v12078)))), int(v12084)));
            uint v12086 = (uint)(v12075 > v12071);
            uint v12087 = uint(int(v12070)) + v12086;
            uint v12088 = v12063.x * v12085;
            uint v12089 = v12063.x + 0xffffffffu;
            uint v12092 = uint(min(int(uint(max(int(0u), int(v12089)))), int(v12087)));
            uint v12093 = uint(max(int(uint(min(int(0u), int(v12089)))), int(v12092)));
            uint v12094 = v12088 + v12093;
            uint v12095 = v12094 << 8u;
            uint v12096 = contribution | v12095;
            float v12097 = asfloat(v12096);
            results[min(recordIndex, 0x7ffffffu)] = float4(v12097, v12097, v12097, v12097);
            uint v12099 = v12094 << 2u;
            uint4 v12100 = roots[1];
            uint v12102 = v12100.w >> 16u;
            uint v12103 = v12102 & 12u;
            uint v12104 = 2147483584u - v12103;
            uint v12106 = min(v12099, v12104) + v12103;
            uint v12107;
            counters.InterlockedAdd(v12106, contribution, v12107);
            return;
        }
        else
        {
            return;
        }
    }
    else
    {
        return;
    }
}
