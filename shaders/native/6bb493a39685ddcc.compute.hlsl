// 6bb493a39685ddcc, compute. Probe ray lighting, projection and packing.
// BINDS: f531441bff707250
// Numbered temporaries follow the packed form-zero SSA values for comparison.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 6bb493a39685ddcc.compute.dxil shaders/native/6bb493a39685ddcc.compute.hlsl
cbuffer Roots : register(b0) { uint4 roots[3]; }
ByteAddressBuffer probes : register(t1, space2);
Buffer<float4> rays : register(t3, space2);
cbuffer Constants1 : register(b129, space1) { uint4 constants1[4096]; }
ByteAddressBuffer volumes : register(t0, space2);
Buffer<float4> materials : register(t2, space2);
SamplerState pointSampler : register(s0);
SamplerState linearSampler : register(s1);
cbuffer Constants0 : register(b128, space1) { uint4 constants0[4096]; }
ByteAddressBuffer camera : register(t128, space1);
SamplerComparisonState shadowSampler : register(s2);
ByteAddressBuffer descriptors : register(t252, space1);
cbuffer Constants3 : register(b131, space1) { uint4 constants3[4096]; }
cbuffer Constants2 : register(b130, space1) { uint4 constants2[4096]; }
ByteAddressBuffer scales : register(t129, space1);
Texture2D<float4> exposure : register(t4, space2);
RWTexture2D<float4> validity : register(u5, space2);
RWTexture2D<float4> radiance : register(u4, space2);
RWTexture2D<float4> distanceOut : register(u3, space2);
RWBuffer<float4> opacity : register(u1, space2);
RWBuffer<float4> packedWeights : register(u2, space2);
RWBuffer<float4> packedColor : register(u0, space2);

// Descriptor interpretation is selected by the title's view table.
ByteAddressBuffer rawView(uint slot) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b; }
Texture2D<float4> imageView(uint slot) { Texture2D<float4> t = ResourceDescriptorHeap[slot]; return t; }
Buffer<float4> floatView(uint slot) { Buffer<float4> b = ResourceDescriptorHeap[slot]; return b; }
Buffer<uint4> uintView(uint slot) { Buffer<uint4> b = ResourceDescriptorHeap[slot]; return b; }

// Counts and opacity.
groupshared uint scratch[5];
// Each ray's direction and first packed pair, aligned to be read as one, and its
// second pair. Every thread goes through all of them in the final gather. Each ray
// has a single writer.
groupshared uint4 records[128];
groupshared uint tails[128];

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 tid : SV_GroupThreadID)
{
    uint4 dispatch = roots[2u];
    uint probe = (group.x + dispatch.x);
    uint v9 = ((dispatch.y >> 26u) & 12u);
    uint v10 = (0x7fffffc0u - v9);
    uint v11 = (probe * 12u);
    uint v16 = (min((v11 + 4u), v10) + v9);
    precise float probeDepth = asfloat(probes.Load(v16));
    if (probeDepth < 0.0f) {
        return;
    }
    uint v40 = (min(v11, v10) + v9);
    uint v43 = (min((v11 + 8u), v10) + v9);
    uint packedPixel = probes.Load(v40);
    uint packedNormal = probes.Load(v43);

    // Reconstruct the probe position and tangent basis.
    uint4 tables = roots[1u];
    uint v51 = ((tables.y >> 5u) << 2u);
    uint v55 = descriptors.Load((v51 + 32u));
    bool v60 = (int(v55) < int(0u));
    uint v61 = select(v60, (v55 << 4u), ((v55 >> 26u) & 12u));
    uint v64 = select(v60, 0x0009423fu, (v55 & 0x0fffffffu));
    float2 v68 = asfloat(rawView(min(v64, 0x000f423fu)).Load2((76u + v61)));
    float3 v72 = asfloat(rawView(min(v64, 0x000f423fu)).Load3((16u + v61)));
    float3 v77 = asfloat(rawView(min(v64, 0x000f423fu)).Load3((28u + v61)));
    float3 v82 = asfloat(rawView(min(v64, 0x000f423fu)).Load3((40u + v61)));
    precise float v95 = mad((0.5f + float((packedPixel & 8191u))), (v68.x + v68.x), -1.0f);
    precise float v99 = mad(0.00784313772f, float((packedNormal & 255u)), -1.0f);
    precise float v103 = mad(0.00784313772f, float(((packedNormal >> 8u) & 255u)), -1.0f);
    precise float v107 = mad(0.00784313772f, float(((packedNormal >> 16u) & 255u)), -1.0f);
    precise float v110 = rsqrt(max(mad(v107, v107, mad(v103, v103, (v99 * v99))), 1.17549435e-38f));
    precise float normalX = (v99 * v110);
    precise float v113 = (1.0f - ((0.5f + float(((packedPixel >> 13u) & 8191u))) * (v68.y + v68.y)));
    precise float normalZ = (v110 * v107);
    precise float v122 = select((0.0f <= normalZ), 1.0f, -1.0f);
    precise float v124 = (1.0f / (normalZ + v122));
    precise float v126 = select((normalX == 0.0f), 0.0f, (normalX * v124));
    precise float normalY = (v103 * v110);
    precise float v129 = (v124 * normalY);
    precise float v130 = select((normalY == 0.0f), 0.0f, v129);
    precise float probeZ = (probeDepth * (v82.z + mad(v82.y, v113, (v82.x * v95))));
    precise float probeY = (probeDepth * (v77.z + mad(v77.y, v113, (v77.x * v95))));
    precise float probeX = (probeDepth * (v72.z + mad(v72.y, v113, (v72.x * v95))));

    // Initialize the per-probe reduction once.
    uint pixel = ((tid.y << 3u) + tid.x);
    bool leader = (0u == pixel);
    if (leader) {
        uint opacitySlot = descriptors.Load((v51 + 24u));
        float4 v151 = floatView(min((opacitySlot & 0x0fffffffu), 0x000f423fu))[min(probe, 0x07ffffffu)];
        scratch[1u] = 0u;
        scratch[2u] = 0u;
        scratch[3u] = 0u;
        scratch[4u] = asuint(v151.x);
        scratch[0u] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    uint probeFlags = (packedPixel >> 26u);

    // Resolve the two descriptor tables before visiting either ray.
    uint4 v169 = descriptors.Load4((v51 + 16u));
    uint3 v171 = descriptors.Load3((v51 + 4u));
    uint v174 = ((tables.x >> 5u) << 2u);
    uint3 v176 = descriptors.Load3((v174 + 76u));
    uint4 v178 = descriptors.Load4((v174 + 228u));
    uint v180 = descriptors.Load((v174 + 124u));
    uint v182 = descriptors.Load((v174 + 372u));
    uint v184 = descriptors.Load((v174 + 356u));
    bool v202 = (int(v180) < int(0u));
    uint v203 = select(v202, 0x0009423fu, (v180 & 0x0fffffffu));
    bool v219 = (int(v176.z) < int(0u));
    uint v220 = select(v219, 0x0009423fu, (v176.z & 0x0fffffffu));
    bool v226 = (int(v176.x) < int(0u));
    uint v227 = select(v226, 0x0009423fu, (v176.x & 0x0fffffffu));
    bool v233 = (int(v169.w) < int(0u));
    uint v234 = select(v233, 0x0009423fu, (v169.w & 0x0fffffffu));
    bool v240 = (int(v171.x) < int(0u));
    uint v241 = select(v240, 0x0009423fu, (v171.x & 0x0fffffffu));
    bool exhausted = false;
    uint hitCount = 0, opacityContribution = 0;
    precise float peak = 0, energy = 0, weightedEnergy = 0;

    // Each thread owns two rays, 64 entries apart. Only the first 32
    // rays feed the opacity and light estimates. All feed the final gather.
    [loop] for (uint ray = pixel; ray < 128; ray += 64) {
        uint rayOffset = ((probe << 7u) + ray);
        uint rayIndex = min(rayOffset, 0x07ffffffu);
        float4 direction = rays[rayIndex];
        uint directionBits = asuint(direction.x);
        if (exhausted || int(directionBits) < 0) {
            // Keep every gather slot defined even for a sparse ray mask.
            records[ray] = 0;
            tails[ray] = 0;
            continue;
        }
        ++hitCount;
        precise float v278 = mad(0.000244170427f, float(((directionBits >> 13u) & 8191u)), -1.0f);
        precise float v282 = mad(0.000244170427f, float((8191u & directionBits)), -1.0f);
        precise float v285 = ((1.0f - abs(v282)) - abs(v278));
        precise float v287 = (1.0f - abs(v285));
        precise float v296 = (asfloat((0x7fffffffu & asuint(v278))) - asfloat((0x7fffffffu & asuint(v282))));
        precise float v300 = select((abs(v287) > 0.0f), (0.785398185f * mad(v296, (1.0f / v287), 1.0f)), 0.0f);
        float4 sharedExponent = floatView(min((v169.x & 0x0fffffffu), 0x000f423fu))[rayIndex];
        float4 rayDistance = floatView(min((v169.y & 0x0fffffffu), 0x000f423fu))[rayIndex];
        precise float v308 = mad(v300, 0.159154937f, (-trunc((0.159154937f * v300))));
        precise float v311 = (-v287);
        precise float v314 = (sqrt(mad(v311, v287, 2.0f)) * v287);
        precise float v315 = ((v308 - round(v308)) * 6.28318548f);
        uint v318 = (0x7fffffffu & asuint(cos(v315)));
        uint v321 = select((0.0f > v282), (v318 ^ 0x80000000u), v318);
        uint v324 = (0x7fffffffu & asuint(sin(v315)));
        uint v327 = select((0.0f > v278), (v324 ^ 0x80000000u), v324);
        precise float directionX = (asfloat(v321) * v314);
        uint v331 = asuint(sharedExponent.x);
        precise float v333 = float(((v331 >> 18u) & 511u));
        precise float v338 = exp2(float(int(((v331 >> 27u) - 24u))));
        precise float v340 = select((v333 == 0.0f), 0.0f, (v333 * v338));
        precise float v342 = float(((v331 >> 9u) & 511u));
        precise float v345 = select((v342 == 0.0f), 0.0f, (v342 * v338));
        precise float v347 = float((511u & v331));
        precise float v350 = select((v347 == 0.0f), 0.0f, (v347 * v338));
        precise float directionY = (asfloat(v327) * v314);
        precise float v367, v368, v369;
        if ((probeFlags & 1u) == 0 || ray < 120) {
            v367 = v345;
            v368 = v350;
            v369 = v340;
        } else {
            precise float v361 = saturate((10.0f * (-0.100000001f + rayDistance.x)));
            v367 = (v361 * v345);
            v368 = (v361 * v350);
            v369 = (v361 * v340);
        }
        uint v410 = (0x7fffffffu & asuint(mad(v311, v287, 1.0f)));
        uint directionZBits = select((0.0f > v285), (v410 ^ 0x80000000u), v410);
        // Publish the direction and packed radiance for the final gather.
        uint v948 = ((f32tof16(min(65504.0f, v367)) << 16u) | (f32tof16(min(65504.0f, v368)) & 65535u));
        uint v954 = ((f32tof16(rayDistance.x) << 16u) | (f32tof16(min(65504.0f, v369)) & 65535u));
        records[ray] = uint4(asuint(directionX), asuint(directionY), directionZBits, v948);
        tails[ray] = v954;

        [branch] if (ray >= 32) continue;

        uint v371 = ((rayOffset << 1u) + rayOffset);
        float4 v374 = floatView(min((v171.z & 0x0fffffffu), 0x000f423fu))[min((2u + v371), 0x07ffffffu)];
        float4 v378 = floatView(min((v171.z & 0x0fffffffu), 0x000f423fu))[min((1u + v371), 0x07ffffffu)];
        uint hitFlags = asuint(v374.x);
        uint materialBits = asuint(v378.x);
        uint surfaceIndex = (1023u & materialBits);
        bool hasSurface = ((1023u != surfaceIndex) & (int(0u) > int(hitFlags)));
        uint opacityBits, heightBits;
        if (hasSurface) {
            bool v424 = ((((packedNormal >> 24u) & 7u) == 2u) | (((packedNormal >> 24u) & 3u) == 1u));
            uint v528;
            if (v424) {
                v528 = 0u;
            } else {
                // The material base is unused for misses and for
                // surfaces excluded from opacity estimation.
                uint v384 = (materialBits >> 17u);
                uint materialBase;
                if (0u == (0x20000000u & hitFlags)) {
                    uint v402 = select(v233, (v169.w << 4u), ((v169.w >> 26u) & 12u));
                    uint v405 = rawView(min(v234, 0x000f423fu)).Load(min((((v384 << 6u) + 52u) + v402), 0x7fffffc0u));
                    materialBase = v405;
                } else {
                    uint v391 = select(v240, (v171.x << 4u), ((v171.x >> 26u) & 12u));
                    uint v394 = rawView(min(v241, 0x000f423fu)).Load(min((((v384 << 6u) + 52u) + v391), 0x7fffffc0u));
                    materialBase = v394;
                }
                uint v430 = select(v226, (v176.x << 4u), ((v176.x >> 26u) & 12u));
                uint v432 = ((16383u & (materialBase + surfaceIndex)) * 116u);
                uint v435 = rawView(min(v227, 0x000f423fu)).Load(min((v432 + v430), 0x7fffffc0u));
                bool v438 = (2u == (7u & v435));
                uint v525;
                if (v438 | (1u == (3u & v435))) {
                    uint v447 = rawView(min(v227, 0x000f423fu)).Load(min(((v432 + 88u) + v430), 0x7fffffc0u));
                    precise float v449 = mad(rayDistance.x, directionY, probeY);
                    precise float v451 = mad(rayDistance.x, directionX, probeX);
                    uint v456 = select(v60, (v55 << 4u), ((v55 >> 26u) & 12u));
                    float2 v458 = asfloat(rawView(min(v64, 0x000f423fu)).Load2((72u + v456)));
                    precise float v462 = mad(rayDistance.x, asfloat(directionZBits), probeZ);
                    precise float v466 = select((1u == (1u & v447)), -1.0f, 1.0f);
                    precise float v469 = (v466 * float((510u & v447)));
                    precise float v472 = select((1u == ((v447 >> 9u) & 1u)), -1.0f, 1.0f);
                    precise float v476 = (v472 * float((510u & (v447 >> 9u))));
                    precise float v481 = exp2(float(int(((v447 >> 27u) - 24u))));
                    precise float v483 = select((v469 == 0.0f), 0.0f, (v469 * v481));
                    precise float v486 = select((v476 == 0.0f), 0.0f, (v476 * v481));
                    precise float v489 = select((1u == ((v447 >> 18u) & 1u)), -1.0f, 1.0f);
                    precise float v493 = (v489 * float((510u & (v447 >> 18u))));
                    precise float v496 = select((v493 == 0.0f), 0.0f, (v493 * v481));
                    float4 v500 = asfloat(constants1[5u]);
                    precise float v504 = select(v438, 2.0f, 1.0f);
                    precise float v506 = v438 ? -1.0f : -2.0f;
                    precise float v511 = (v458.x * (v500.y * sqrt(mad(v496, v496, mad(v486, v486, (v483 * v483))))));
                    precise float v518 = (32.0f * (v511 * (rsqrt(mad(v462, v462, mad(v451, v451, (v449 * v449)))) * 0.5f)));
                    uint v523 = asuint((saturate((v506 * (rayDistance.x - v504))) * saturate((v518 * v458.y))));
                    v525 = v523;
                } else {
                    v525 = 0u;
                }
                v528 = v525;
            }
            float4 v530 = floatView(min((v171.z & 0x0fffffffu), 0x000f423fu))[min(v371, 0x07ffffffu)];
            uint v533 = (asuint(v530.x) >> 27u);
            uint v548;
            if (31u != v533) {
                uint v541 = select(v219, (v176.z << 4u), ((v176.z >> 26u) & 12u));
                uint v543 = rawView(min(v220, 0x000f423fu)).Load(((v533 << 2u) + v541));
                v548 = asuint(f16tof32(v543));
            } else {
                v548 = 0xc47a0000u;
            }
            opacityBits = v528;
            heightBits = v548;
        } else {
            uint v937;
            if ((probeFlags & 2u) != 0 || !(0.0f > asfloat(directionZBits))) {
                v937 = 0xc47a0000u;
            } else {
                uint v557 = ((dispatch.y >> 28u) & 12u);

                // Walk the volume cascades from fine to coarse.
                float4 v559 = asfloat(volumes.Load4((1200u + v557)));
                precise float v565 = asfloat(volumes.Load((1292u + v557)));
                // Every path through the walk needs the cascade count, once per step.
                uint cascadeCount = volumes.Load((1836u + v557));
                uint cascade = 0u;
                uint v576 = asuint(mad(v565, probeZ, v559.z));
                uint v577 = asuint(mad(v559.w, probeY, v559.y));
                uint v578 = asuint(mad(v559.w, probeX, v559.x));
                [loop] while (true) {
                    precise float v579 = asfloat(v578);
                    precise float v582 = asfloat(v577);
                    precise float v585 = asfloat(v576);
                    uint v601;
                    if ((abs(v585) <= 1.0f) & ((abs(v582) <= 1.0f) & (abs(v579) <= 1.0f))) {
                        v601 = 0u;
                    } else {
                        uint v598 = select(((cascadeCount + 0xffffffffu) > cascade), 0xffffffffu, 0u);
                        v601 = v598;
                    }
                    if (0xffffffffu == v601) {
                        // The watchdog bounds the offset to 4095 * 16.
                        // Fetch xyz and scale in the same transaction.
                        if (++cascade < 4096u) {
                            uint at = v557 + (cascade << 4);
                            float4 next = asfloat(volumes.Load4(1200 + at));
                            float scaleZ = asfloat(volumes.Load(1292 + at));
                            v576 = asuint(mad(scaleZ, probeZ, next.z));
                            v577 = asuint(mad(next.w, probeY, next.y));
                            v578 = asuint(mad(next.w, probeX, next.x));
                            continue;
                        }
                        // Keep all threads participating in the final barrier
                        // even if the source traversal watchdog expires.
                        exhausted = true;
                        v937 = 0xc47a0000u;
                        break;
                    } else {
                        precise float v616 = max(max(asfloat((0x7fffffffu & v578)), asfloat((0x7fffffffu & v577))), asfloat((0x7fffffffu & v576)));
                        uint v619 = cascade;
                        precise float v621 = select(((cascadeCount + 0xffffffffu) == v619), v616, 0.0f);
                        if (v621 >= 1.0f) {
                            v937 = 0xc47a0000u;
                            break;
                        }
                        uint2 v627 = volumes.Load2((1032u + ((dispatch.y >> 28u) & 12u)));
                        precise float v632 = mad(mad(0.5f, v585, 0.5f), float(v627.y), -0.5f);
                        precise float v633 = float(v627.x);
                        precise float v636 = floor(mad(mad(0.5f, v582, 0.5f), v633, -0.5f));
                        precise float v639 = mad(mad(0.5f, v579, 0.5f), v633, -0.5f);
                        // The atlas tile size (x) and the grid's extent (yz) are the same for
                        // all eight corners, of which the last is never negative.
                        uint3 grid = volumes.Load3((1416u + v557));
                        uint v642 = 0u;
                        uint best = 0u;
                        uint v644 = 0xc47a0000u;
                        uint v891;
                        [loop] while (true) {

                            // Test the eight trilinear corners in order.
                            uint v647 = ((v642 & 1u) + uint(int(floor(v632))));
                            uint v649 = uint(int(floor(v639)));
                            uint v650 = ((v642 >> 2u) + v649);
                            uint v653 = (((v642 >> 1u) & 1u) + uint(int(v636)));
                            uint v654 = (v647 | v650);
                            uint v890;
                            if (int((v654 | v653)) < int(0u)) {
                                v890 = best;
                                v891 = v644;
                            } else {
                                uint2 v661 = grid.yz;
                                bool v668 = ((int(v661.y) <= int(v647)) | ((int(v661.x) <= int(v653)) | (int(v661.x) <= int(v650))));
                                if (v668) {
                                    v890 = best;
                                    v891 = v644;
                                } else {
                                    uint v678 = ((((v627.y * v653) + v647) + ((v627.y * v650) * v627.x)) + (((v627.x * v619) * v627.x) * v627.y));
                                    float4 v680 = materials[min(v678, 0x07ffffffu)];
                                    uint v683 = WaveReadLaneFirst(asuint(v680.x));
                                    uint v876, v877;
                                    if ((((v683 >> 29u) & 1u) == 1u) | (v683 == 0xffffffffu)) {
                                        v876 = 0u;
                                        v877 = 0u;
                                    } else {
                                        uint v693 = select((((v683 >> 29u) & 4u) == 0u), ((v683 >> 17u) & 4095u), 8189u);
                                        uint v695 = ((dispatch.y >> 28u) & 12u);
                                        uint v696 = (0x7fffffc0u - v695);
                                        uint v697 = (v619 << 4u);
                                        float4 v701 = asfloat(volumes.Load4((min((v697 + 1040u), v696) + v695)));
                                        precise float v709 = (1.0f / float(v627.x));
                                        precise float v710 = ((0.5f + float(v653)) * v709);
                                        precise float v714 = asfloat(volumes.Load((min((v697 + 1132u), v696) + v695)));
                                        precise float v720 = ((0.5f + float(v647)) * (1.0f / float(v627.y)));
                                        precise float v723 = ((0.5f + float(v650)) * v709);
                                        precise float v733 = (mad(v701.w, (-1.0f + (v723 + v723)), v701.x) - probeX);
                                        precise float v736 = (mad(v701.w, (-1.0f + (v710 + v710)), v701.y) - probeY);
                                        precise float v738 = (mad(v714, (-1.0f + (v720 + v720)), v701.z) - probeZ);
                                        precise float v739 = mad(v738, v738, mad(v736, v736, (v733 * v733)));
                                        precise float v740 = sqrt(v739);
                                        precise float v741 = (1.0f / v740);
                                        precise float v743 = select((v733 == 0.0f), 0.0f, (v733 * v741));
                                        precise float v746 = select((v736 == 0.0f), 0.0f, (v736 * v741));
                                        precise float v749 = select((v738 == 0.0f), 0.0f, (v738 * v741));
                                        precise float v750 = abs(v746);
                                        precise float v751 = abs(v743);
                                        precise float v753 = min(v751, v750);
                                        precise float v759 = select((v753 == 0.0f), 0.0f, (v753 * (1.0f / (5.42101086e-20f + max(v751, v750)))));
                                        precise float v762 = mad(v759, mad(v759, mad(-0.0251390971f, v759, 0.0419038832f), 0.08817707f), -0.247333735f);
                                        precise float v765 = (v759 * mad(v759, mad(v759, v762, 0.00615720171f), 0.636226535f));
                                        precise float v768 = select((v751 < v750), (0.999995947f - v765), (4.06758545e-06f + v765));
                                        precise float v771 = sqrt((1.0f - abs(v749)));
                                        precise float v772 = (v771 * v768);
                                        precise float v775 = (v771 - v772);
                                        bool v777 = (-0.0f < v749);
                                        uint v778 = select(v777, asuint((1.0f - v772)), asuint(v775));
                                        uint v782 = select(v777, asuint((1.0f - v775)), asuint(v772));
                                        float2 v784 = asfloat(volumes.Load2((1360u + v695)));
                                        uint v788 = grid.x;
                                        uint v798 = (v788 + 2u);
                                        precise float v801 = float(v788);
                                        precise float v804 = (v801 * mad(asfloat((v782 ^ (asuint((0.0f - v746)) & 0x80000000u))), 0.5f, 0.5f));
                                        precise float v807 = (v801 * mad(asfloat((v778 ^ (asuint((0.0f - v743)) & 0x80000000u))), 0.5f, 0.5f));
                                        float4 v818 = imageView(min((v178.x & 0x0fffffffu), 0x000f423fu)).GatherRed(pointSampler, float2((v784.x * (float(((v798 * (v683 & 127u)) + 1u)) + v807)), (v784.y * (float(((v798 * ((v683 >> 7u) & 1023u)) + 1u)) + v804))));
                                        precise float v826 = frac((-0.5f + v807));
                                        precise float v828 = select((v826 >= 1.0f), 0.99999994f, v826);
                                        precise float v831 = select((v740 <= max(0.0f, v818.z)), 1.0f, 0.0f);
                                        precise float v834 = select((v740 <= max(0.0f, v818.w)), 1.0f, 0.0f);
                                        precise float v836 = mad(v828, (v831 - v834), v834);
                                        precise float v837 = select((v740 <= max(0.0f, v818.y)), 1.0f, 0.0f);
                                        precise float v840 = select((v740 <= max(0.0f, v818.x)), 1.0f, 0.0f);
                                        precise float v844 = rsqrt(max(v739, 1.17549435e-38f));
                                        precise float v847 = frac((-0.5f + v804));
                                        precise float v849 = select((v847 >= 1.0f), 0.99999994f, v847);
                                        precise float v858 = max(0.0f, mad(normalZ, (v738 * v844), mad(normalY, (v736 * v844), (normalX * (v733 * v844)))));
                                        precise float v859 = (v858 * max(0.0f, mad(v849, (mad((v837 - v840), v828, v840) - v836), v836)));
                                        bool v862 = ((8189u != v693) & (v693 != 0u));
                                        precise float v863 = select(v862, 0.0f, v859);
                                        uint v870 = select(v862, 0u, asuint(v859));
                                        uint v871 = select((0.200000003f > v863), asuint((v863 * (24.9999981f * (v863 * v863)))), v870);
                                        uint v872 = WaveReadLaneFirst(v871);
                                        v876 = v872;
                                        v877 = (v683 & 0x0001ffffu);
                                    }
                                    if (asfloat(v876) <= asfloat(best)) {
                                        v890 = best;
                                        v891 = v644;
                                    } else {
                                        uint4 v882 = uintView(min((v171.y & 0x0fffffffu), 0x000f423fu))[v877];
                                        v890 = v876;
                                        v891 = asuint(f16tof32(v882.x));
                                    }
                                }
                            }
                            uint v892 = (v642 + 1u);
                            if (v892 == 8u) {
                                break;
                            }
                            v642 = v892;
                            best = v890;
                            v644 = v891;
                            continue;
                        }
                        v937 = v891;
                        break;
                    }
                }
            }
            opacityBits = 0u;
            heightBits = v937;
        }

        precise float opacityValue = asfloat(opacityBits);
        if (opacityValue > 0) opacityContribution = uint(255.0f * opacityValue);

        uint hasHeight, referenceHeight;
        if ((probeFlags & 2u) == 0u) {
            precise float height = asfloat(heightBits);
            hasHeight = uint((height > -1000.0f || height < -1000.0f) && asfloat(directionZBits) < 0);
            referenceHeight = heightBits;
        } else {
            float4 v995 = asfloat(constants1[12u]);
            hasHeight = 1u;
            referenceHeight = asuint(probeZ - v995.z);
        }
        if (0u != hasHeight) {
            float4 v1015 = asfloat(constants1[12u]);
            precise float v1020 = max(0.0f, ((probeZ - asfloat(referenceHeight)) - v1015.z));
            precise float v1022 = asfloat(directionZBits);
            precise float v1026 = select((v1020 == 0.0f), 0.0f, ((1.0f / abs(v1022)) * v1020));
            precise float v1027 = max(9.99999975e-05f, v1026);
            if (v1027 < rayDistance.x) {
                uint v1032 = ((dispatch.y >> 28u) & 12u);
                float3 v1034 = asfloat(volumes.Load3((236u + v1032)));
                uint v1041 = select(v202, (v180 << 4u), ((v180 >> 26u) & 12u));
                float3 v1043 = asfloat(rawView(min(v203, 0x000f423fu)).Load3((836u + v1041)));
                precise float v1051 = mad(mad(v1034.z, (-v1022), mad(v1034.x, directionX, (v1034.y * directionY))), -2.0f, -0.0f);
                float4 v1052 = asfloat(constants3[29u]);
                precise float v1054 = (v1052.w * v1052.w);
                precise float v1056 = mad(v1052.w, v1051, (1.0f + v1054));
                precise float v1058 = mad(v1027, directionY, probeY);
                precise float v1060 = ((v1058 - v1043.y) - v1015.y);
                precise float v1063 = mad(v1027, directionX, probeX);
                precise float v1066 = (1.0f / (v1043.z - v1043.x));
                precise float v1068 = select((v1060 == 0.0f), 0.0f, (v1060 * v1066));
                precise float v1071 = ((v1063 - v1043.x) - v1015.x);
                precise float v1074 = select((v1071 == 0.0f), 0.0f, (v1071 * v1066));
                precise float v1081 = mad(v1027, v1022, probeZ);
                precise float v1091;
                if (((v1074 == saturate(v1074)) & (v1068 == saturate(v1068))) ^ true) {
                    v1091 = 0.0f;
                } else {
                    float4 v1083 = asfloat(constants2[118u]);
                    float4 v1085 = imageView(min((v182 & 0x0fffffffu), 0x000f423fu)).SampleLevel(linearSampler, float2(v1074, v1068), 0.0f);
                    v1091 = saturate((v1083.x * v1085.z));
                }
                float2 v1093 = asfloat(volumes.Load2((580u + v1032)));
                float4 v1096 = asfloat(constants0[33u]);
                float4 v1101 = asfloat(constants0[34u]);
                float4 v1106 = asfloat(constants0[35u]);
                precise float v1118 = (v1096.w + mad(v1096.z, v1081, mad(v1096.y, v1058, (v1096.x * v1063))));
                precise float v1120 = (v1101.w + mad(v1101.z, v1081, mad(v1101.y, v1058, (v1101.x * v1063))));
                precise float v1123 = mad(v1120, 2.0f, -1.0f);
                precise float v1126 = mad(v1118, 2.0f, -1.0f);
                precise float v1147, v1148, v1149, v1150;
                if ((abs(v1123) > 1.0f) | (abs(v1126) > 1.0f)) {
                    v1147 = 0.0f;
                    v1148 = 0.0f;
                    v1149 = 0.0f;
                    v1150 = 1.0f;
                } else {
                    precise float v1137 = max(asfloat((0x7fffffffu & asuint(v1126))), asfloat((0x7fffffffu & asuint(v1123))));
                    float4 v1138 = imageView(min((v184 & 0x0fffffffu), 0x000f423fu)).SampleLevel(linearSampler, float2(v1118, v1120), 1.0f);
                    v1147 = v1138.x;
                    v1148 = v1138.y;
                    v1149 = v1138.z;
                    v1150 = saturate((10.0f * (-0.899999976f + v1137)));
                }
                precise float v1152 = mad(v1148, (v1106.w + mad(v1106.z, v1081, mad(v1106.y, v1058, (v1106.x * v1063)))), (-v1147));
                precise float v1158 = saturate((exp2((-1.44269502f * min(v1149, max(0.0f, v1152)))) + v1093.y));
                precise float v1160 = mad((v1093.x - v1158), v1150, v1158);
                precise float v1330;
                if (0.0f < v1160) {
                    uint4 v1164 = constants0[3u];
                    precise float v1327;
                    if (v1164.w == 0u) {
                        v1327 = 0.0f;
                    } else {
                        float4 v1168 = asfloat(constants0[0u]);
                        float4 v1171 = asfloat(constants0[1u]);
                        float4 v1182 = asfloat(constants0[2u]);
                        precise float v1184 = mad(v1182.y, v1081, mad(v1171.y, v1058, (v1168.y * v1063)));
                        precise float v1186 = mad(v1182.x, v1081, mad(v1171.x, v1058, (v1168.x * v1063)));
                        precise float v1188 = mad(v1182.z, v1081, mad(v1171.z, v1058, (v1168.z * v1063)));
                        float4 v1189 = asfloat(constants0[13u]);
                        float4 v1191 = asfloat(constants0[9u]);
                        precise float v1193 = mad(v1191.y, v1184, v1189.y);
                        precise float v1196 = mad(v1191.x, v1186, v1189.x);
                        float4 v1203 = asfloat(constants0[4u]);
                        precise float v1205 = (0.5f - v1203.z);
                        uint v1215;
                        if (v1205 > max(abs(v1196), abs(v1193))) {
                            uint v1210 = rawView(min(v203, 0x000f423fu)).Load((1324u + v1041));
                            uint v1213 = select((v1210 == 0x3f800000u), 9u, 8u);
                            v1215 = v1213;
                        } else {
                            v1215 = 8u;
                        }
                        float4 v1216 = asfloat(constants0[14u]);
                        float4 v1218 = asfloat(constants0[10u]);
                        precise float v1220 = mad(v1218.y, v1184, v1216.y);
                        precise float v1223 = mad(v1218.x, v1186, v1216.x);
                        float4 v1224 = asfloat(constants0[15u]);
                        float4 v1226 = asfloat(constants0[11u]);
                        precise float v1228 = mad(v1226.y, v1184, v1224.y);
                        float3 v1235 = asfloat(camera.Load3((272u + ((dispatch.y & 3u) << 2u))));
                        precise float v1245 = mad(v1226.x, v1186, v1224.x);
                        float4 v1246 = asfloat(constants0[16u]);
                        float4 v1248 = asfloat(constants0[12u]);
                        uint v1259 = select((v1205 > max(abs(v1223), abs(v1220))), (2u | v1215), v1215);
                        uint v1265 = select((v1205 > max(abs(v1245), abs(v1228))), (4u | v1259), v1259);
                        precise float v1267 = saturate((v1235.z + 1.0f));
                        float4 v1269 = asfloat(constants0[21u]);
                        precise float v1273 = select((v1267 == 0.0f), 0.0f, (v1267 * (1.0f / v1269.x)));
                        uint v1274 = firstbitlow(v1265);
                        bool v1275 = (1u == v1274);
                        uint4 v1276 = constants0[17u];
                        uint v1279 = select(v1275, v1276.y, v1276.x);
                        uint4 v1280 = constants0[18u];
                        uint v1283 = select(v1275, v1280.y, v1280.x);
                        precise float v1284 = select(v1275, v1220, v1193);
                        uint4 v1285 = constants0[19u];
                        uint v1288 = select(v1275, v1285.y, v1285.x);
                        precise float v1289 = select(v1275, mad(v1218.z, v1188, v1216.z), mad(v1191.z, v1188, v1189.z));
                        precise float v1290 = select(v1275, v1223, v1196);
                        bool v1291 = (2u == v1274);
                        uint v1293 = select(v1291, v1280.z, v1283);
                        uint v1295 = select(v1291, v1276.z, v1279);
                        uint v1297 = select(v1291, v1285.z, v1288);
                        precise float v1298 = select(v1291, mad(v1226.z, v1188, v1224.z), v1289);
                        precise float v1299 = select(v1291, v1228, v1284);
                        bool v1300 = (3u == v1274);
                        uint v1302 = select(v1300, v1280.w, v1293);
                        uint v1304 = select(v1300, v1276.w, v1295);
                        precise float v1305 = select(v1291, v1245, v1290);
                        precise float v1306 = select(v1300, mad(v1248.z, v1188, v1246.z), v1298);
                        uint v1308 = select(v1300, v1285.w, v1297);
                        precise float v1309 = asfloat(v1304);
                        precise float v1312 = select(v1300, mad(v1248.y, v1184, v1246.y), v1299);
                        precise float v1313 = select(v1300, mad(v1248.x, v1186, v1246.x), v1305);
                        precise float v1320 = mad(-0.5f, min(mad(v1273, asfloat(v1302), v1309), asfloat(v1308)), (v1306 - v1309));
                        precise float v1323 = imageView(min((v178.w & 0x0fffffffu), 0x000f423fu)).SampleCmpLevelZero(shadowSampler, float2((0.5f + v1313), (0.25f * ((0.5f + float(int(v1274))) + v1312))), v1320);
                        v1327 = v1323;
                    }
                    v1330 = (v1327 * v1160);
                } else {
                    v1330 = v1160;
                }
                precise float v1334 = asfloat((0x5f3759dfu - uint(int(asuint(((v1056 * v1056) * v1056))) >> 1u)));
                float4 v1339 = asfloat(constants2[172u]);
                peak = max(peak, v1339.w - v1020);
                energy = v1091 + energy;
                weightedEnergy = mad((((1.0f - v1054) * v1334) * v1091), v1330, weightedEnergy);
            }
        }
    }
    if (exhausted) hitCount = 0;
    // Quantize before summing. Unsigned sums wrap exactly as the
    // per-lane atomic adds do, with one set of atomics per wave.
    uint opacitySum = WaveActiveSum(opacityContribution);
    uint hits = WaveActiveSum(hitCount);
    uint light = WaveActiveSum(uint(255.0f * energy));
    uint weighted = WaveActiveSum(uint(255.0f * weightedEnergy));
    uint maximum = WaveActiveMax(uint(255.0f * peak));
    if (WaveIsFirstLane()) {
        InterlockedAdd(scratch[4], opacitySum);
        InterlockedAdd(scratch[3], hits);
        InterlockedAdd(scratch[2], weighted);
        InterlockedAdd(scratch[1], light);
        InterlockedMax(scratch[0], maximum);
    }
    GroupMemoryBarrierWithGroupSync();

    if (exhausted) return;

    // All ray records and counters are now visible to the whole group.
    uint totalHits = scratch[3u];
    precise float v1870, v1871, v1872, v1873, v1874, v1875;
    precise float v1876;
    if (0u == totalHits) {
        v1870 = 0.0f;
        v1871 = 0.0f;
        v1872 = 0.0f;
        v1873 = 0.0f;
        v1874 = 0.0f;
        v1875 = 0.0f;
        v1876 = 0.0f;
    } else {
        precise float v1388 = mad(0.25f, (0.5f + float(tid.y)), -1.0f);
        precise float v1391 = mad(0.25f, (0.5f + float(tid.x)), -1.0f);
        precise float v1393 = ((v1391 - v1388) * 0.5f);
        precise float v1396 = ((v1388 + v1391) * 0.5f);
        precise float v1399 = ((1.0f - abs(v1396)) - abs(v1393));
        precise float v1401 = (1.0f - abs(v1399));
        precise float v1410 = (asfloat((0x7fffffffu & asuint(v1393))) - asfloat((0x7fffffffu & asuint(v1396))));
        precise float v1414 = select((abs(v1401) > 0.0f), (0.785398185f * mad(v1410, (1.0f / v1401), 1.0f)), 0.0f);
        bool hasTail = (((packedPixel >> 26u) & 1u) == 1u);
        uint rayCount = hasTail ? max(totalHits, 8u) - 8u : totalHits;
        precise float v1543, v1544, v1545, v1546, v1547, v1548;
        precise float v1549, v1550, v1551;
        if (rayCount == 0u) {
            v1543 = 0.0f;
            v1544 = 0.0f;
            v1545 = 0.0f;
            v1546 = 0.0f;
            v1547 = 0.0f;
            v1548 = 0.0f;
            v1549 = 0.0f;
            v1550 = 0.0f;
            v1551 = 0.0f;
        } else {
            precise float v1425 = mad(v1414, 0.159154937f, (-trunc((0.159154937f * v1414))));
            precise float v1428 = ((v1425 - round(v1425)) * 6.28318548f);
            uint v1431 = (0x7fffffffu & asuint(cos(v1428)));
            uint v1434 = select((0.0f > v1396), (v1431 ^ 0x80000000u), v1431);
            uint v1437 = (0x7fffffffu & asuint(sin(v1428)));
            uint v1440 = select((0.0f > v1393), (v1437 ^ 0x80000000u), v1437);
            precise float v1442 = (-v1401);
            precise float v1445 = (sqrt(mad(v1442, v1401, 2.0f)) * v1401);
            precise float v1446 = (asfloat(v1440) * v1445);
            precise float v1449 = (asfloat(v1434) * v1445);
            precise float v1450 = (normalX * v130);
            precise float v1453 = (normalX * v122);
            uint v1461 = (0x7fffffffu & asuint(mad(v1442, v1401, 1.0f)));
            uint v1464 = select((0.0f > v1399), (v1461 ^ 0x80000000u), v1461);
            precise float v1465 = asfloat(v1464);
            precise float axisZ = mad(normalZ, v1465, mad(normalY, v1446, (v1453 * v1449)));
            precise float axisX = mad(normalX, v1465, mad(v1450, v1446, (mad(v1453, v126, -1.0f) * v1449)));
            precise float axisY = mad(normalY, v1465, mad(((normalY * v130) - v122), v1446, ((v1450 * v122) * v1449)));
            uint sampleIndex = 0u;
            precise float bestCosine = 0.0f;
            uint bestRay = 128u;
            precise float v1479 = 0.0f;
            precise float v1480 = 0.0f;
            precise float v1481 = 0.0f;
            precise float v1482 = 0.0f;
            precise float weightSum = 0.0f;
            precise float v1524, v1527, v1529, v1530, v1536;
            [loop] while (true) {

                // Track the weighted cone, and of the best match its number alone.
                uint4 rec = records[sampleIndex];
                uint v1489 = rec.x;
                uint v1493 = rec.y;
                uint v1497 = rec.z;
                uint v1503 = rec.w;
                uint v1507 = tails[sampleIndex];
                precise float v1511 = mad(asfloat(v1489), axisX, (asfloat(v1493) * axisY));
                precise float cosine = saturate(mad(axisZ, asfloat(v1497), v1511));
                bool v1516 = (cosine > bestCosine);
                precise float v1518 = f16tof32((v1507 >> 16u));
                bestRay = select(v1516, sampleIndex, bestRay);
                precise float weight = saturate((64.0f * (-0.984375f + cosine)));
                precise float v1523 = f16tof32(v1503);
                v1524 = mad(v1523, weight, v1482);
                precise float v1526 = f16tof32((v1503 >> 16u));
                v1527 = mad(v1526, weight, v1481);
                precise float v1528 = f16tof32(v1507);
                v1529 = mad(v1528, weight, v1480);
                v1530 = mad(v1518, weight, v1479);
                uint v1533 = (sampleIndex + 1u);
                v1536 = (weight + weightSum);
                if (v1533 == rayCount) {
                    break;
                }
                float next1474 = max(cosine, bestCosine);
                sampleIndex = v1533;
                bestCosine = next1474;
                v1479 = v1530;
                v1480 = v1529;
                v1481 = v1527;
                v1482 = v1524;
                weightSum = v1536;
                continue;
            }
            // The best match counts only where no ray lies in the cone. Read it
            // then, not in four registers through the whole loop.
            v1543 = v1544 = v1545 = v1546 = 0.0f;
            [branch] if (!(0.0f < v1536) && bestRay < 128u) {
                uint color = records[bestRay].w, tail = tails[bestRay];
                v1543 = f16tof32(tail >> 16u);
                v1544 = f16tof32(color);
                v1545 = f16tof32(color >> 16u);
                v1546 = f16tof32(tail);
            }
            v1547 = v1530;
            v1548 = v1529;
            v1549 = v1527;
            v1550 = v1524;
            v1551 = v1536;
        }
        precise float v1847, v1848, v1849;
        if (hasTail & leader) {

            // The last eight ray records are at fixed, group-uniform addresses.
            uint v1556 = records[120u].w;
            uint v1558 = tails[120u];
            uint v1560 = records[121u].w;
            uint v1562 = tails[121u];
            uint v1564 = records[122u].w;
            uint v1566 = tails[122u];
            uint v1568 = records[123u].w;
            uint v1570 = tails[123u];
            uint v1572 = records[124u].w;
            uint v1574 = tails[124u];
            uint v1576 = records[125u].w;
            uint v1578 = tails[125u];
            uint v1580 = records[126u].w;
            uint v1582 = tails[126u];
            uint v1584 = records[127u].w;
            uint v1586 = tails[127u];
            precise float v1590 = asfloat(scales.Load((dispatch.y & 12u)));
            float4 v1594 = exposure.Load(int3(0u, 0u, 0u));
            precise float v1636 = f16tof32(v1560);
            precise float v1639 = asfloat(asuint(f16tof32((v1560 >> 16u))));
            precise float v1645 = f16tof32(v1556);
            precise float v1648 = asfloat(asuint(f16tof32((v1556 >> 16u))));
            precise float v1651 = f16tof32(v1564);
            precise float v1654 = asfloat(asuint(f16tof32((v1564 >> 16u))));
            precise float v1657 = f16tof32(v1568);
            precise float v1660 = asfloat(asuint(f16tof32((v1568 >> 16u))));
            precise float v1663 = f16tof32(v1572);
            precise float v1667 = f16tof32((v1572 >> 16u));
            precise float v1670 = f16tof32(v1576);
            precise float v1674 = f16tof32((v1576 >> 16u));
            precise float v1677 = f16tof32(v1580);
            precise float v1681 = f16tof32((v1580 >> 16u));
            precise float v1684 = f16tof32(v1566);
            precise float v1686 = mad(0.0720999986f, (v1590 * v1684), mad(0.715399981f, (v1590 * v1654), (0.212500006f * (v1590 * v1651))));
            precise float v1687 = f16tof32(v1558);
            precise float v1689 = mad(0.0720999986f, (v1590 * v1687), mad(0.715399981f, (v1590 * v1648), (0.212500006f * (v1590 * v1645))));
            precise float v1690 = f16tof32(v1562);
            precise float v1692 = mad(0.0720999986f, (v1590 * v1690), mad(0.715399981f, (v1590 * v1639), (0.212500006f * (v1590 * v1636))));
            precise float v1693 = f16tof32(v1570);
            precise float v1695 = mad(0.0720999986f, (v1590 * v1693), mad(0.715399981f, (v1590 * v1660), (0.212500006f * (v1590 * v1657))));
            precise float v1696 = f16tof32(v1574);
            precise float v1698 = mad(0.0720999986f, (v1590 * v1696), mad(0.715399981f, (v1590 * v1667), (0.212500006f * (v1590 * v1663))));
            precise float v1699 = f16tof32(v1584);
            precise float v1703 = f16tof32((v1584 >> 16u));
            precise float v1706 = f16tof32(v1582);
            precise float v1708 = mad(0.0720999986f, (v1590 * v1706), mad(0.715399981f, (v1590 * v1681), (0.212500006f * (v1590 * v1677))));
            precise float v1709 = f16tof32(v1586);
            precise float v1711 = mad(0.0720999986f, (v1590 * v1709), mad(0.715399981f, (v1590 * v1703), (0.212500006f * (v1590 * v1699))));
            precise float v1712 = f16tof32(v1578);
            precise float v1714 = mad(0.0720999986f, (v1590 * v1712), mad(0.715399981f, (v1590 * v1674), (0.212500006f * (v1590 * v1670))));
            precise float v1715 = (0.00999999978f * v1594.x);
            precise float v1717 = (1.0f / mad(v1689, v1715, 1.0f));
            precise float v1720 = select((v1645 == 0.0f), 0.0f, (v1645 * v1717));
            precise float v1723 = select((v1648 == 0.0f), 0.0f, (v1648 * v1717));
            precise float v1726 = select((v1687 == 0.0f), 0.0f, (v1687 * v1717));
            precise float v1728 = (1.0f / mad(v1692, v1715, 1.0f));
            precise float v1731 = select((v1636 == 0.0f), 0.0f, (v1636 * v1728));
            precise float v1734 = select((v1639 == 0.0f), 0.0f, (v1639 * v1728));
            precise float v1737 = select((v1690 == 0.0f), 0.0f, (v1690 * v1728));
            precise float v1740 = (1.0f / mad(v1686, v1715, 1.0f));
            precise float v1743 = select((v1651 == 0.0f), 0.0f, (v1651 * v1740));
            precise float v1747 = select((v1654 == 0.0f), 0.0f, (v1654 * v1740));
            precise float v1750 = select((v1684 == 0.0f), 0.0f, (v1684 * v1740));
            precise float v1754 = (1.0f / mad(v1695, v1715, 1.0f));
            precise float v1757 = select((v1657 == 0.0f), 0.0f, (v1657 * v1754));
            precise float v1761 = select((v1660 == 0.0f), 0.0f, (v1660 * v1754));
            precise float v1764 = select((v1693 == 0.0f), 0.0f, (v1693 * v1754));
            precise float v1768 = (1.0f / mad(v1698, v1715, 1.0f));
            precise float v1771 = select((v1663 == 0.0f), 0.0f, (v1663 * v1768));
            precise float v1776 = select((v1667 == 0.0f), 0.0f, (v1667 * v1768));
            precise float v1779 = select((v1696 == 0.0f), 0.0f, (v1696 * v1768));
            precise float v1782 = (1.0f / mad(v1714, v1715, 1.0f));
            precise float v1785 = select((v1670 == 0.0f), 0.0f, (v1670 * v1782));
            precise float v1789 = select((v1674 == 0.0f), 0.0f, (v1674 * v1782));
            precise float v1792 = select((v1712 == 0.0f), 0.0f, (v1712 * v1782));
            precise float v1796 = (1.0f / mad(v1708, v1715, 1.0f));
            precise float v1799 = select((v1677 == 0.0f), 0.0f, (v1677 * v1796));
            precise float v1803 = select((v1681 == 0.0f), 0.0f, (v1681 * v1796));
            precise float v1807 = select((v1706 == 0.0f), 0.0f, (v1706 * v1796));
            precise float v1809 = (1.0f / mad(v1711, v1715, 1.0f));
            precise float v1812 = select((v1699 == 0.0f), 0.0f, (v1699 * v1809));
            precise float v1816 = select((v1703 == 0.0f), 0.0f, (v1703 * v1809));
            precise float v1820 = select((v1709 == 0.0f), 0.0f, (v1709 * v1809));
            precise float v1822 = (((((((v1720 + v1731) + v1743) + v1757) + v1771) + v1785) + v1799) + v1812);
            precise float v1823 = (((((((v1723 + v1734) + v1747) + v1761) + v1776) + v1789) + v1803) + v1816);
            precise float v1824 = (((((((v1726 + v1737) + v1750) + v1764) + v1779) + v1792) + v1807) + v1820);
            precise float v1832 = (((((((v1717 + v1728) + v1740) + v1754) + v1768) + v1782) + v1796) + v1809);
            precise float v1833 = (1.0f / v1832);
            precise float v1835 = select((v1824 == 0.0f), 0.0f, (v1824 * v1833));
            precise float v1838 = select((v1823 == 0.0f), 0.0f, (v1823 * v1833));
            precise float v1841 = select((v1822 == 0.0f), 0.0f, (v1822 * v1833));
            bool v1842 = (0.0f < v1832);
            precise float v1843 = select(v1842, v1835, v1824);
            precise float v1844 = select(v1842, v1838, v1823);
            precise float v1845 = select(v1842, v1841, v1822);
            v1847 = v1843;
            v1848 = v1844;
            v1849 = v1845;
        } else {
            v1847 = 0.0f;
            v1848 = 0.0f;
            v1849 = 0.0f;
        }
        precise float v1851 = (1.0f / v1551);
        precise float v1853 = select((v1550 == 0.0f), 0.0f, (v1550 * v1851));
        bool v1854 = (0.0f < v1551);
        precise float v1855 = select(v1854, v1853, v1544);
        precise float v1858 = select((v1549 == 0.0f), 0.0f, (v1549 * v1851));
        precise float v1859 = select(v1854, v1858, v1545);
        precise float v1862 = select((v1548 == 0.0f), 0.0f, (v1548 * v1851));
        precise float v1863 = select(v1854, v1862, v1546);
        precise float v1866 = select((v1547 == 0.0f), 0.0f, (v1547 * v1851));
        precise float v1867 = select(v1854, v1866, v1543);
        v1870 = v1867;
        v1871 = v1855;
        v1872 = v1859;
        v1873 = v1863;
        v1874 = v1847;
        v1875 = v1848;
        v1876 = v1849;
    }
    uint4 v1877 = constants3[2u];
    uint v1883 = scratch[4u];
    uint outX = (((probe << 3u) & 2040u) + tid.x);
    uint outY = (((probe >> 5u) & 0x07fffff8u) + tid.y);
    if (v1877.w == 0u) {
        radiance[uint2(outX, outY)] = float4(v1871, v1872, v1873, 0.0f);
    } else {
        precise float v1890 = min(max(v1871, 0.0f), 65408.0f);
        precise float v1893 = min(max(v1872, 0.0f), 65408.0f);
        precise float v1896 = min(max(v1873, 0.0f), 65408.0f);
        uint v1899 = (0x07804000u + asuint(max(max(max(1.52587891e-05f, v1890), v1893), v1896)));
        uint v1900 = (0x7f800000u & v1899);
        precise float v1901 = asfloat(v1900);
        uint v1911 = (((asuint((v1901 + v1896)) << 18u) | ((v1900 << 4u) + 0x10000000u)) | (asuint((v1901 + v1893)) << 9u));
        precise float v1916 = asfloat((v1911 | (511u & asuint((v1901 + v1890)))));
        validity[uint2(outX, outY)] = v1916.xxxx;
    }
    distanceOut[uint2(outX, outY)] = float4(v1870, 0.0f, 0.0f, 0.0f);
    if (leader) {

        // Only the group leader writes the packed probe values.
        uint dst = min(probe, 0x07ffffffu);
        opacity[dst] = float4(asfloat(uint((0.03125f * float(v1883)))), 0.0f, 0.0f, 0.0f);
        uint v1935 = scratch[0u];
        uint v1937 = scratch[1u];
        uint v1939 = scratch[2u];
        precise float v1941 = min(max(v1876, 0.0f), 65408.0f);
        precise float v1944 = min(max(v1875, 0.0f), 65408.0f);
        precise float v1947 = min(max(v1874, 0.0f), 65408.0f);
        uint v1950 = (0x07804000u + asuint(max(max(max(1.52587891e-05f, v1941), v1944), v1947)));
        uint v1951 = (0x7f800000u & v1950);
        precise float v1952 = asfloat(v1951);
        uint v1962 = (((asuint((v1952 + v1947)) << 18u) | ((v1951 << 4u) + 0x10000000u)) | (asuint((v1952 + v1944)) << 9u));
        precise float v1974 = (0.00392156886f * float(v1935));
        float4 v1976 = asfloat(constants2[172u]);
        precise float v1980 = select((v1974 == 0.0f), 0.0f, (v1974 * (1.0f / v1976.w)));
        uint v1987 = ((uint((31.0f * saturate((0.000122549027f * float(v1939))))) << 6u) | uint((63.0f * saturate((1.0f - v1980)))));
        uint v1995 = (v1987 | (uint((31.0f * saturate((0.000122549027f * float(v1937))))) << 11u));
        precise float v1996 = asfloat((v1962 | (511u & asuint((v1952 + v1941)))));
        packedWeights[dst] = v1996.xxxx;
        precise float v1999 = asfloat(v1995);
        packedColor[dst] = v1999.xxxx;
    }
}
