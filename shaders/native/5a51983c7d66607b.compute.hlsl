// 5a51983c7d66607b, compute. Probe lighting, luminance test and update queue compaction.
// BINDS: 6b90a23f876ee2f5
// SWAP_ENV: LARP_PC_W12_5A51983C7D66607B
// Scalar v numbers track form-0 rounding points and branch merges.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Fo 5a51983c7d66607b.compute.dxil shaders/native/5a51983c7d66607b.compute.hlsl
cbuffer Roots : register(b0) { uint4 roots[3]; }
cbuffer Constants0 : register(b128, space1) { float4 constants0[4096]; }
cbuffer Constants1 : register(b129, space1) { float4 constants1[4096]; }
cbuffer Constants2 : register(b130, space1) { float4 constants2[4096]; }
cbuffer Constants3 : register(b131, space1) { float4 constants3[4096]; }
cbuffer Constants4 : register(b132, space1) { float4 constants4[4096]; }
cbuffer Constants5 : register(b133, space1) { float4 constants5[4096]; }
SamplerState filter0 : register(s0);
SamplerState filter1 : register(s1);
SamplerState filter2 : register(s2);
SamplerState filter3 : register(s3);
SamplerComparisonState filter4 : register(s4);
SamplerState filter5 : register(s5);
SamplerState filter6 : register(s6);
ByteAddressBuffer params0 : register(t128, space1);
ByteAddressBuffer params1 : register(t129, space1);
ByteAddressBuffer params2 : register(t130, space1);
ByteAddressBuffer params3 : register(t131, space1);
ByteAddressBuffer params4 : register(t132, space1);
ByteAddressBuffer params5 : register(t133, space1);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer records0 : register(t0, space2);
ByteAddressBuffer records1 : register(t1, space2);
ByteAddressBuffer records2 : register(t2, space2);
ByteAddressBuffer records3 : register(t3, space2);
ByteAddressBuffer records4 : register(t4, space2);
ByteAddressBuffer records5 : register(t5, space2);
ByteAddressBuffer records6 : register(t6, space2);
Buffer<float4> values7 : register(t7, space2);
Texture2D<float4> image8 : register(t8, space2);
Texture3D<uint4> volume9 : register(t9, space2);
Buffer<float4> values10 : register(t10, space2);
Buffer<float4> values11 : register(t11, space2);
Texture2D<float4> image12 : register(t12, space2);
Texture2DArray<float4> layers13 : register(t13, space2);
Buffer<float4> values14 : register(t14, space2);
Buffer<float4> values15 : register(t15, space2);
Texture2D<float4> image16 : register(t16, space2);
Texture2D<float4> image17 : register(t17, space2);
Texture2D<float4> image18 : register(t18, space2);
Texture2D<float4> image19 : register(t19, space2);
Texture2D<float4> image20 : register(t20, space2);
Texture1D<float4> curve21 : register(t21, space2);
Texture2D<float4> image22 : register(t22, space2);
Texture2DArray<float4> layers23 : register(t23, space2);
Texture2D<float4> image24 : register(t24, space2);
Buffer<float4> values25 : register(t25, space2);
TextureCube<float4> cubeMap26 : register(t26, space2);
TextureCube<float4> cubeMap27 : register(t27, space2);
Texture2D<float4> image28 : register(t28, space2);
Texture2D<float4> image29 : register(t29, space2);
Texture2D<float4> image30 : register(t30, space2);
Texture2D<float4> image31 : register(t31, space2);
Texture2D<float4> image32 : register(t32, space2);
TextureCube<float4> cubeMap33 : register(t33, space2);
Texture2D<float4> image34 : register(t34, space2);
Texture2D<float4> image35 : register(t35, space2);
Texture2D<float4> image36 : register(t36, space2);
Texture2D<float4> image37 : register(t37, space2);
Texture2D<float4> image38 : register(t38, space2);
Texture2D<float4> image39 : register(t39, space2);
Texture2D<float4> image40 : register(t40, space2);
Texture2D<float4> image41 : register(t41, space2);
Texture2D<float4> image42 : register(t42, space2);
Texture2D<float4> image43 : register(t43, space2);
Buffer<float4> values44 : register(t44, space2);
Texture2D<float4> image45 : register(t45, space2);
Texture2D<float4> image46 : register(t46, space2);
Texture2DArray<float4> layers47 : register(t47, space2);
RWBuffer<float4> output0 : register(u0, space2);
RWBuffer<float4> output1 : register(u1, space2);

// Heap views use the form-0 descriptor indices and nonuniform qualifiers.
Buffer<uint4> uintView(uint slot) { Buffer<uint4> v = ResourceDescriptorHeap[slot]; return v; }
ByteAddressBuffer rawView(uint slot) { ByteAddressBuffer v = ResourceDescriptorHeap[slot]; return v; }
RWBuffer<float4> outputView(uint slot) { RWBuffer<float4> v = ResourceDescriptorHeap[slot]; return v; }
RWByteAddressBuffer storageView(uint slot) { RWByteAddressBuffer v = ResourceDescriptorHeap[slot]; return v; }
Texture2D<float4> imageView(uint slot) { Texture2D<float4> v = ResourceDescriptorHeap[slot]; return v; }
Texture2DArray<float4> arrayView(uint slot) { Texture2DArray<float4> v = ResourceDescriptorHeap[slot]; return v; }
TextureCube<float4> cubeView(uint slot) { TextureCube<float4> v = ResourceDescriptorHeap[slot]; return v; }

// Both the descriptor bias and the row offset are multiples of 16, even
// after uint wrap. Below the aligned ceiling every word fits. At or above
// it the scalar clamps all read the ceiling word, so end the vector there
// and broadcast its last component. Keep the selection in integer bits.
float3 volumeRow3(ByteAddressBuffer records, uint address)
{
    const uint limit = 0x7fffffc0u;
    uint3 row = records.Load3(min(address, limit - 8u));
    return asfloat(select(address >= limit, row.zzz, row));
}

float4 volumeRow4(ByteAddressBuffer records, uint address)
{
    const uint limit = 0x7fffffc0u;
    uint4 row = records.Load4(min(address, limit - 12u));
    return asfloat(select(address >= limit, row.wwww, row));
}

// The plane rows start at byte 160 of a 512-byte light. Adding a row
// offset through 384 cannot wrap, even with the 0..12 byte view bias.
// The old wave shortcut only skipped selects when every lane chose row 6.
// Fetch the chosen row directly and keep the y product, x/z MADs, add
// and squared weights in the original order.
float planeWeight(uint base, uint bias, uint index, float3 delta)
{
    uint address = min(base + 160u + 32u * index + bias, 0x7fffffc0u);
    float4 plane = records0.Load<float4>(address);
    precise float d = mad(delta.z, plane.z, mad(delta.x, plane.x, delta.y * plane.y));
    precise float weight = saturate(d + plane.w);
    return weight * weight;
}

float lightPlaneMask(uint base, uint bias, uint count, float3 delta, bool repeatSecond)
{
    if (count == 0u) return 1.0f;
    precise float mask = planeWeight(base, bias, 0u, delta);
    precise float repeatWeight = mask;
    [loop] for (uint i = 1u; i < min(count, 8u); ++i)
    {
        precise float weight = planeWeight(base, bias, i, delta);
        if (repeatSecond) repeatWeight = select(i == 1u, weight, repeatWeight);
        mask = (weight * mask);
    }
    // The count is a byte. Beyond the eight rows, preserve the select
    // chain's default row instead of reading the next field.
    [loop] for (uint j = 8u; j < count; ++j)
        mask = repeatWeight * mask;
    return mask;
}

// High word of a 32-bit unsigned product for reciprocal correction.
uint highProduct(uint x, uint y) { return uint((uint64_t(x) * y) >> 32); }

// The reference uses a reciprocal estimate and two unsigned corrections.
// Keep both corrections, including wraparound in the low product.
uint2 splitIndex(uint value, uint divisor, uint multiplier)
{
    uint q = highProduct(value, multiplier);
    uint r = value - q * divisor;
    [unroll] for (uint i = 0; i < 2; ++i) {
        bool carry = r >= divisor;
        q += uint(carry);
        r = select(carry, r - divisor, r);
    }
    return uint2(q, r);
}

uint multiplierFor(uint divisor, float reciprocal)
{
    precise float estimate = 4294966784.0f * reciprocal;
    uint m = uint(estimate);
    return m + highProduct(m, (0u - divisor) * m);
}

// Preserve the zero override even when the other operand is NaN or infinite.
float guardedProduct(float a, float b)
{
    precise float product = a * b;
    return select(or(a == 0.0f, b == 0.0f), 0.0f, product);
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID)
{
    uint4 dispatchWords = roots[1u];
    uint lane = WaveGetLaneIndex();
    uint workIndex = (((group.x + dispatchWords.w) << 5u) + lane);
    uint tableBase = ((dispatchWords.y >> 5u) << 2u);
    uint counterView = descriptors.Load((tableBase + 60u));
    float4 workCount = outputView(min((counterView & 0x0fffffffu), 0x000f423fu))[19u];
    uint4 biasWords = roots[2u];
    if (asuint(workCount.x) > workIndex) {
        uint sourceIndex = min(workIndex, 0x07ffffffu);
        float4 probePair = values44[sourceIndex];
        uint primaryIndex = asuint(probePair.x);
        uint secondaryIndex = asuint(probePair.y);
        uint4 layoutWords = asuint(constants3[1u]);
        uint4 updateFlags = asuint(constants3[5u]);
        float4 v184 = values14[min(primaryIndex, 0x07ffffffu)];
        uint primaryFlags = asuint(v184.x);
        float4 v188 = values11[min(secondaryIndex, 0x07ffffffu)];
        uint secondaryFlags = asuint(v188.x);
        // Decode both packed probe indices with the same reciprocal.
        uint multiplier = multiplierFor(layoutWords.y, 1.0f / float(layoutWords.y));
        uint2 primary = splitIndex(primaryIndex, layoutWords.y, multiplier);
        uint2 secondary = splitIndex(secondaryIndex, layoutWords.y, multiplier);
        uint v229 = (0x0001ffffu & secondaryFlags);
        uint probeId = (0x0001ffffu & primaryFlags);
        bool v235 = and((0xffffffffu != secondaryFlags), and((0xffffffffu != primaryFlags), (int(updateFlags.y) > int(0xffffffffu))));
        uint requeueMask;
        if (and((0u == (0x20000000u & (secondaryFlags | primaryFlags))), v235)) {
            float4 v240 = constants3[0u];
            uint v247 = (secondary.x << 4u);
            uint v251 = ((biasWords.x >> 24u) & 12u);
            uint2 v253 = records2.Load2((1420u + v251));
            float4 v256 = constants5[12u];
            uint v261 = (0x7fffffc0u - v251);
            precise float v264 = records2.Load<float>((min((1440u + v247), v261) + v251));
            float4 v269 = records2.Load<float4>((min((1508u + v247), v261) + v251));
            precise float v274 = float(v253.y);
            uint v276 = (v253.y * v253.x);
            precise float v277 = float(v253.x);
            uint v278 = asuint(v277);
            precise float v280 = (1.0f / v274);
            precise float v283 = (1.0f / v277);
            uint v288 = uint((4.29496678e+09f * v280));
            uint v289 = uint((4.29496678e+09f * v283));
            uint v290 = uint((4.29496678e+09f * (1.0f / float(v276))));
            uint v292 = highProduct(v288, ((0u - v253.y) * v288));
            uint v295 = highProduct(secondary.y, (v288 + v292));
            uint v300 = ((updateFlags.z * 0x915f77f5u) + 0x3c6ef35fu);
            uint v301 = highProduct(v290, ((0u - v276) * v290));
            uint v308 = (0x3c6ef35fu + ((v300 * 0x915f77f5u) + (probeId * 0x915f77f5u)));
            uint v309 = (secondary.y - (v295 * v253.y));
            uint v311 = highProduct(v289, ((0u - v253.x) * v289));
            bool v313 = (v253.y <= v309);
            uint v316 = select(v313, (1u + v295), v295);
            uint v317 = select(v313, (v309 - v253.y), v309);
            bool v320 = (v253.y <= v317);
            uint v321 = (v300 + (v308 * 0x915f77f5u));
            uint v322 = select(v320, (1u + v316), v316);
            uint v323 = highProduct(secondary.y, (v290 + v301));
            uint v325 = highProduct(v322, (v289 + v311));
            uint v329 = (secondary.y - (v323 * v276));
            uint v331 = (v322 - (v325 * v253.x));
            bool v335 = (v276 <= v329);
            uint v340 = select(v335, (1u + v323), v323);
            uint v341 = select(v335, (v329 - v276), v329);
            uint v342 = select((v253.x <= v331), (v331 - v253.x), v331);
            uint v346 = (((v308 >> 16u) ^ v308) + (((v321 >> 16u) ^ v321) * 0x915f77f5u));
            bool v349 = (0u != (0x1ffe0000u & primaryFlags));
            uint v350 = select((v276 <= v341), (1u + v340), v340);
            uint v354 = select(v320, (v317 - v253.y), v317);
            uint v356 = select((v253.x <= v342), (v342 - v253.x), v342);
            uint v357 = (63u & ((v346 >> 16u) ^ v346));
            precise float v375 = mad(v264, mad(((0.5f + float(v350)) * v283), 2.0f, -1.0f), v269.x);
            precise float v377 = mad(v264, mad(((0.5f + float(v356)) * v283), 2.0f, -1.0f), v269.y);
            precise float v378 = mad(v269.w, mad(((0.5f + float(v354)) * v280), 2.0f, -1.0f), v269.z);
            uint v384 = min(7u, uint((0.125f * (0.5f + float(v357)))));
            uint v385 = min(7u, uint((1.86264515e-09f * float(reversebits(v357)))));
            uint v390 = ((v385 << 3u) | v384);
            uint v397 = mad(0x00c083c5u, v390, 0x3c6ef35fu);
            uint v399 = mad(0x00c083c5u, (asuint(floor(((-0.25f + v375) - v256.x))) & 0x00ffffffu), 0x3c6ef35fu);
            uint v401 = mad(0x00c083c5u, (asuint(floor(((-0.25f + v377) - v256.y))) & 0x00ffffffu), 0x3c6ef35fu);
            uint v403 = mad(0x00c083c5u, (asuint(floor(((-0.25f + v378) - v256.z))) & 0x00ffffffu), 0x3c6ef35fu);
            uint v406 = mad((v401 & 0x00ffffffu), (v397 & 0x00ffffffu), v399);
            uint v407 = (v406 & 0x00ffffffu);
            uint v409 = mad(v407, (v403 & 0x00ffffffu), v401);
            uint v411 = (v409 & 0x00ffffffu);
            uint v412 = mad(v407, v411, v403);
            uint v416 = mad(v411, (v412 & 0x00ffffffu), v397);
            uint v418 = ((v409 >> 12u) ^ v409);
            uint v424 = (mad(v418, ((v416 >> 12u) ^ v416), ((v406 >> 12u) ^ v406)) & 0x00ffffffu);
            precise float v435 = mad(5.96046448e-08f, float((0x00ffffffu & mad(v424, ((v412 >> 12u) ^ v412), v418))), -0.5f);
            precise float v436 = mad(v240.z, mad(5.96046448e-08f, float(v424), -0.5f), (0.5f + float((7u & v390))));
            precise float v438 = mad(0.25f, v436, -1.0f);
            precise float v440 = mad(0.25f, mad(v240.z, v435, (0.5f + float((v390 >> 3u)))), -1.0f);
            precise float v447 = ((1.0f - abs(v438)) - abs(v440));
            precise float v449 = (1.0f - abs(v447));
            precise float v455 = (asfloat((0x7fffffffu & asuint(v440))) - asfloat((0x7fffffffu & asuint(v438))));
            precise float v458 = select((abs(v449) > 0.0f), (0.785398185f * mad(v455, (1.0f / v449), 1.0f)), 0.0f);
            uint v460 = ((v229 << 6u) | v390);
            precise float v462 = (-v449);
            uint v465 = (6u * v460);
            float4 v468 = values25[v465];
            uint v470 = asuint(v468.x);
            float4 v471 = values25[(1u | v465)];
            uint v474 = (v384 + (1u | (10u * (127u & secondaryFlags))));
            uint v475 = (v385 + (1u | (10u * ((secondaryFlags >> 7u) & 1023u))));
            float4 v477 = values25[mad(v460, 6u, 2u)];
            float4 v482 = image45.Load(int3(v474, v475, 0u));
            float4 v485 = values25[mad(v460, 6u, 3u)];
            float4 v488 = values25[mad(v460, 6u, 4u)];
            uint v490 = asuint(v488.x);
            float4 v491 = values25[mad(v460, 6u, 5u)];
            precise float v499 = mad(v458, 0.159154937f, (-trunc((0.159154937f * v458))));
            precise float v502 = ((v499 - round(v499)) * 6.28318548f);
            precise float v505 = (sqrt(mad(v462, v449, 2.0f)) * v449);
            uint v508 = (0x7fffffffu & asuint(cos(v502)));
            uint v510 = select((0.0f > v438), (v508 ^ 0x80000000u), v508);
            uint v512 = (0x7fffffffu & asuint(sin(v502)));
            precise float v514 = (asfloat(v510) * v505);
            uint v515 = asuint(v514);
            uint v517 = select((0.0f > v440), (v512 ^ 0x80000000u), v512);
            precise float v520 = (asfloat(v517) * v505);
            uint v521 = asuint(v520);
            uint v524 = ((asuint(v471.x) << 8u) | v470);
            uint v525 = (0x7fffffffu & asuint(mad(v462, v449, 1.0f)));
            uint v527 = ((asuint(v477.x) << 16u) | v524);
            uint v529 = select((0.0f > v447), (v525 ^ 0x80000000u), v525);
            uint v532 = ((asuint(v485.x) << 24u) | v527);
            uint v624, v625, v626, v630, v631, v632;
            uint v633, v634, v635, v636;
            precise float v627, v628, v629;
            if (0u == (1u & v470)) {
                precise float v586 = mad(0.0645161271f, float(((v524 >> 11u) & 31u)), -1.0f);
                precise float v587 = mad(0.0645161271f, float(((v524 >> 6u) & 31u)), -1.0f);
                precise float v593 = ((1.0f - abs(v586)) - abs(v587));
                uint v596 = asuint(saturate((-v593)));
                uint v597 = (v596 ^ 0x80000000u);
                uint v598 = select((0.0f <= v586), v597, v596);
                uint v599 = select((0.0f <= v587), v597, v596);
                precise float v602 = (asfloat(v598) + v586);
                precise float v604 = (asfloat(v599) + v587);
                uint v605 = select((int(0u) > int(v532)), 0xffffffffu, 0u);
                precise float v610 = rsqrt(max(mad(v593, v593, mad(v602, v602, (v604 * v604))), 1.17549435e-38f));
                v624 = 0u;
                v625 = 0u;
                v626 = 0u;
                v627 = (0.0322580636f * float(((v532 >> 21u) & 31u)));
                v628 = (0.0322580636f * float(((v532 >> 26u) & 31u)));
                v629 = (0.0322580636f * float(((v527 >> 16u) & 31u)));
                v630 = ((v470 >> 1u) & 1u);
                v631 = ((v470 >> 2u) & 1u);
                v632 = asuint((0.142857149f * float(((v470 >> 3u) & 7u))));
                v633 = v605;
                v634 = asuint((v610 * v593));
                v635 = asuint((v602 * v610));
                v636 = asuint((v604 * v610));
            } else {
                precise float v546 = params0.Load<float>((8u + ((biasWords.x & 3u) << 2u)));
                precise float v549 = records2.Load<float>((1828u + v251));
                precise float v557 = (v549 * (v546 * f16tof32((32736u & (v527 >> 7u)))));
                precise float v559 = (v549 * (v546 * f16tof32((32736u & (v532 >> 17u)))));
                precise float v561 = (v549 * (v546 * f16tof32((32736u & (v524 << 3u)))));
                uint v571 = select(or((abs(v561) > 0.0f), or((abs(v559) > 0.0f), (abs(v557) > 0.0f))), 0xffffffffu, 0u);
                v624 = asuint(v561);
                v625 = asuint(v557);
                v626 = asuint(v559);
                v627 = 0.0f;
                v628 = 0.0f;
                v629 = 0.0f;
                v630 = 0u;
                v631 = 0u;
                v632 = 0u;
                v633 = v571;
                v634 = 0u;
                v635 = 0u;
                v636 = 0u;
            }
            uint v640 = (((asuint(v491.x) << 6u) & 8128u) | (63u & v490));
            precise float v643 = max(0.0f, asfloat((0x7fffffffu & asuint(v482.x))));
            bool v644 = (0u != v640);
            bool v645 = (8189u != v640);
            bool v647 = and(v645, v644);
            precise float v648 = select(v647, 1.0f, 0.0f);
            if (0xffffffffu == v633) {
                bool v652 = (10000.0f > v643);
                // Share the exposure across lighting and the final history test.
                precise float historyScale = params0.Load<float>((8u + ((biasWords.x & 3u) << 2u)));
                uint v654 = descriptors.Load((tableBase + 12u));
                uint4 v660 = uintView(min((v654 & 0x0fffffffu), 0x000f423fu))[v229];
                precise float v662 = f16tof32(v660.x);
                uint v670;
                if (-1000.0f == v662) {
                    uint4 v667 = asuint(constants3[19u]);
                    v670 = v667.w;
                } else {
                    v670 = asuint(v662);
                }
                uint v672 = records2.Load((2028u + v251));
                precise float v674 = (v378 - v256.z);
                precise float v675 = asfloat(v670);
                bool v678 = or((-1000.0f < v675), (-1000.0f > v675));
                bool v679 = (v674 < v675);
                bool v680 = (v672 != 0u);
                bool v681 = and(v679, v678);
                bool v682 = select(v680, v681, true);
                precise float v717;
                uint v718, v719;
                if (v682) {
                    v717 = 1.0f;
                    v718 = v633;
                    v719 = 0u;
                } else {
                    float4 v690 = constants0[33u];
                    float4 v693 = constants0[34u];
                    float4 v700 = imageView(min((v672 & 0x07ffffffu), 0x0009423eu)).SampleLevel(filter0, float2(mad(v690.x, (v375 - v256.x), v693.x), mad((-(v377 - v256.y)), v690.y, (1.0f - v693.y))), 0.0f);
                    float4 v702 = constants0[179u];
                    precise float v705 = ((1.0f / v702.x) * 2.0f);
                    uint v706 = asuint(v705);
                    uint v707 = (0x7fffffffu & v706);
                    uint v709 = select(isinf(v705), v707, v706);
                    v717 = saturate((asfloat(v709) * (v702.x + (v674 - v700.x))));
                    v718 = v706;
                    v719 = v707;
                }
                bool v720 = (int(updateFlags.y) < int(0u));
                uint v733, v734;
                if (v720) {
                    v733 = (updateFlags.y & 0xfffffffbu);
                    v734 = v718;
                } else {
                    uint4 v722 = asuint(constants3[34u]);
                    uint v729;
                    if (v722.x == 0u) {
                        v729 = (updateFlags.y & 0xfffffffbu);
                    } else {
                        v729 = updateFlags.y;
                    }
                    v733 = v729;
                    v734 = v729;
                }
                uint v738 = ((dispatchWords.x >> 5u) << 2u);
                uint v740 = descriptors.Load((v738 + 372u));
                bool v742 = (int(v740) < int(0u));
                uint v744 = select(v742, 0x0009423fu, (v740 & 0x0fffffffu));
                uint v16285, v16292, v16293, v16299, v16301, v16302;
                uint v16303, v16304, v16305, v16306;
                precise float v16286, v16287, v16288, v16289, v16290, v16291;
                precise float v16294, v16295, v16296, v16297, v16298, v16300;
                precise float v16307;
                if (v652) {
                    precise float v750 = asfloat(v529);
                    precise float v751 = mad(v643, v750, v378);
                    precise float v754 = mad(v643, v514, v375);
                    precise float v755 = mad(v643, v520, v377);
                    precise float v757 = (v751 - v256.z);
                    precise float v759 = (-v514);
                    precise float v763 = (v754 - v256.x);
                    precise float v765 = (-v750);
                    precise float v767 = mad(v765, asfloat(v634), mad(v759, asfloat(v635), (-(v520 * asfloat(v636)))));
                    precise float v768 = (v755 - v256.y);
                    uint v769 = asuint(v768);
                    precise float v770 = max(0.0f, (v675 - v757));
                    uint v773 = asuint((0.0f - v514));
                    uint v775 = asuint((0.0f - v520));
                    precise float v776 = (0.0f - v750);
                    precise float v779 = min(max(v767, 9.99999975e-05f), 1.0f);
                    bool v781 = and(or(v679, (1u == ((v490 >> 6u) & 1u))), v678);
                    uint v782 = select(v781, asuint(v770), 0u);
                    uint v795;
                    if ((updateFlags.y & 0x00100000u) == 0u) {
                        v795 = 0u;
                    } else {
                        float4 v786 = constants3[6u];
                        float4 v788 = constants3[33u];
                        v795 = asuint(max(v788.y, (v786.y * v643)));
                    }
                    precise float v796 = asfloat(v632);
                    uint v820, v821, v822, v823;
                    if (0.0f < v796) {
                        precise float v800 = saturate(v796);
                        precise float v802 = (0.200000003f * v800);
                        precise float v804 = saturate((v800 + v800));
                        precise float v810 = ((1.0f / max(9.99999975e-05f, v802)) * mad((v804 * v804), 0.0913706869f, -0.0961796716f));
                        precise float v811 = exp2(v810);
                        precise float v815 = select((0.0f < v802), ((0.25f * v811) * mad(v811, v811, 3.0f)), 0.0f);
                        v820 = asuint(v815);
                        v821 = asuint(mad(-0.600000024f, v804, 1.0f));
                        v822 = 16u;
                        v823 = asuint(v800);
                    } else {
                        v820 = 0u;
                        v821 = 0u;
                        v822 = 0u;
                        v823 = 0u;
                    }
                    float4 v824 = constants3[3u];
                    precise float v827 = ((1.0f / v824.y) * 2.0f);
                    uint v828 = asuint(v827);
                    uint v831 = select(isinf(v827), (0x7fffffffu & v828), v828);
                    precise float v832 = mad(-0.5f, v824.y, v643);
                    bool v834 = (0u != v631);
                    uint v839 = asuint(saturate(mad((-asfloat(v831)), v832, 1.0f)));
                    bool v840 = select(v834, v647, true);
                    uint v1686, v1687, v1688, v1689, v1690, v1691;
                    uint v1692, v1693, v1694, v1695, v1696, v1697;
                    uint v1698, v1699;
                    precise float v1700;
                    if (v840) {
                        v1686 = v631;
                        v1687 = v831;
                        v1688 = asuint(v832);
                        v1689 = v773;
                        v1690 = v634;
                        v1691 = v635;
                        v1692 = v636;
                        v1693 = v820;
                        v1694 = v821;
                        v1695 = v822;
                        v1696 = v823;
                        v1697 = v795;
                        v1698 = v839;
                        v1699 = v775;
                        v1700 = v779;
                    } else {
                        if (v720) {
                            v1686 = 0u;
                            v1687 = 0u;
                            v1688 = 0u;
                            v1689 = v773;
                            v1690 = v634;
                            v1691 = v635;
                            v1692 = v636;
                            v1693 = v820;
                            v1694 = v821;
                            v1695 = v822;
                            v1696 = v823;
                            v1697 = v795;
                            v1698 = v839;
                            v1699 = v775;
                            v1700 = v779;
                        } else {
                            uint4 v843 = asuint(constants3[34u]);
                            if (v843.x != 0u) {
                                v1686 = 0u;
                                v1687 = 0u;
                                v1688 = 0u;
                                v1689 = v773;
                                v1690 = v634;
                                v1691 = v635;
                                v1692 = v636;
                                v1693 = v820;
                                v1694 = v821;
                                v1695 = v822;
                                v1696 = v823;
                                v1697 = v795;
                                v1698 = v839;
                                v1699 = v775;
                                v1700 = v779;
                            } else {
                                precise float v847 = abs(v514);
                                precise float v848 = abs(v520);
                                precise float v850 = min(v847, v848);
                                uint v852 = mad(0x00c083c5u, (v529 & 0x00ffffffu), 0x3c6ef35fu);
                                uint v855 = mad(0x00c083c5u, (v521 & 0x00ffffffu), 0x3c6ef35fu);
                                precise float v864 = sqrt((1.0f - abs(v750)));
                                precise float v867 = select((v850 == 0.0f), 0.0f, (v850 * (1.0f / (5.42101086e-20f + max(v847, v848)))));
                                uint v869 = (v852 & 0x00ffffffu);
                                uint v870 = mad((v855 & 0x00ffffffu), v869, mad(0x00c083c5u, (v515 & 0x00ffffffu), 0x3c6ef35fu));
                                precise float v872 = records2.Load<float>((1000u + v251));
                                uint v875 = (v870 & 0x00ffffffu);
                                uint v876 = mad(v875, v869, v855);
                                float4 v878 = constants3[2u];
                                uint v882 = mad(v875, (v876 & 0x00ffffffu), v852);
                                precise float v886 = records2.Load<float>((1600u + v251));
                                precise float v888 = mad(mad(mad(v867, -0.0251390971f, 0.0419038832f), v867, 0.08817707f), v867, -0.247333735f);
                                uint v890 = ((v876 >> 12u) ^ v876);
                                float4 v892 = records2.Load<float4>((1668u + v251));
                                uint v899 = ((v882 >> 12u) ^ v882);
                                precise float v900 = mad(mad(v888, v867, 0.00615720171f), v867, 0.636226535f);
                                uint v901 = (v899 & 0x00ffffffu);
                                uint v906 = (mad(v890, v901, ((v870 >> 12u) ^ v870)) & 0x00ffffffu);
                                uint v908 = (mad(v906, v901, v890) & 0x00ffffffu);
                                bool v910 = (0.0f > v750);
                                precise float v911 = select((v847 < v848), mad((-v900), v867, 0.999995947f), mad(v900, v867, 4.06758545e-06f));
                                precise float v912 = (-v911);
                                precise float v915 = mad(v864, v912, v864);
                                precise float v917 = mad(v872, v750, v751);
                                precise float v918 = mad(v872, v514, v754);
                                precise float v919 = mad(v872, v520, v755);
                                uint v923 = select(v910, asuint(mad(v912, v864, 1.0f)), asuint(v915));
                                uint v936 = (v923 ^ (0x80000000u & v515));
                                uint v960 = records2.Load(1840u + v251);
                                uint v939 = 0u;
                                uint v940 = 0u;
                                uint v941 = asuint(mad(v886, v918, v892.x));
                                uint v942 = asuint(mad(v892.w, v917, v892.z));
                                uint v943 = asuint(mad(v886, v919, v892.y));
                                precise float v944, v947, v950;
                                [loop] while (true) {
                                    v944 = asfloat(v941);
                                    v947 = asfloat(v943);
                                    v950 = asfloat(v942);
                                    uint v966;
                                    if (or((abs(v950) >= 1.0f), or((abs(v947) >= 1.0f), (abs(v944) >= 1.0f)))) {
                                        uint v964 = select(((v960 + 0xffffffffu) > v940), 0xffffffffu, 0u);
                                        v966 = v964;
                                    } else {
                                        v966 = 0u;
                                    }
                                    if (!((0xffffffffu == v966))) {
                                        break;
                                    }
                                    uint v1651 = (v940 + 1u);
                                    uint v1652 = (v1651 << 4u);
                                    precise float v1657 = records2.Load<float>((min((v1652 + 1600u), v261) + v251));
                                    float2 v1661 = records2.Load<float2>((min((v1652 + 1668u), v261) + v251));
                                    precise float v1667 = records2.Load<float>((min((v1652 + 1676u), v261) + v251));
                                    precise float v1672 = records2.Load<float>((min((v1652 + 1680u), v261) + v251));
                                    uint v1680 = (v939 + 1u);
                                    if (v1680 < 4096u) {
                                        v939 = v1680;
                                        v940 = v1651;
                                        v941 = asuint(mad(v1657, v918, v1661.x));
                                        v942 = asuint(mad(v1672, v917, v1667));
                                        v943 = asuint(mad(v1657, v919, v1661.y));
                                        continue;
                                    }
                                    return;
                                }
                                precise float v977 = max(0.0f, mad(v277, mad(v947, 0.5f, 0.5f), -0.5f));
                                precise float v978 = max(0.0f, mad(v277, mad(v944, 0.5f, 0.5f), -0.5f));
                                precise float v979 = max(0.0f, mad(v274, mad(v950, 0.5f, 0.5f), -0.5f));
                                precise float v982 = frac(v977);
                                precise float v984 = select((v982 >= 1.0f), 0.99999994f, v982);
                                precise float v985 = frac(v978);
                                precise float v987 = select((v985 >= 1.0f), 0.99999994f, v985);
                                precise float v994 = max(max(asfloat((0x7fffffffu & v941)), asfloat((0x7fffffffu & v943))), asfloat((0x7fffffffu & v942)));
                                bool v995 = ((5.96046448e-08f * float(v908)) < v984);
                                bool v996 = ((5.96046448e-08f * float(v906)) < v987);
                                precise float v997 = frac(v979);
                                precise float v999 = select((v997 >= 1.0f), 0.99999994f, v997);
                                uint v1000 = select(v910, asuint((1.0f - v915)), asuint((v911 * v864)));
                                uint v1001 = select(v996, 1u, 0u);
                                bool v1002 = ((5.96046448e-08f * float((0x00ffffffu & mad(v906, v908, v899)))) < v999);
                                precise float v1003 = ((v878.y * (1.0f - v628)) + v628);
                                precise float v1005 = select(v995, 1.0f, 0.0f);
                                uint v1007 = (1u ^ v1001);
                                precise float v1008 = ((v1005 - v984) * v520);
                                precise float v1009 = select(v996, 1.0f, 0.0f);
                                precise float v1011 = select(v1002, 1.0f, 0.0f);
                                precise float v1012 = (v1011 - v999);
                                uint v1016 = select((0.0f > mad(v1012, v750, mad((v1009 - v987), v514, v1008))), v1007, v1001);
                                uint v1020 = select(v995, 1u, 0u);
                                uint v1022 = (1u ^ v1020);
                                bool v1023 = (0.0f > mad(v1012, v750, mad((float(v1016) - v987), v514, v1008)));
                                uint v1024 = select(v1023, v1022, v1020);
                                uint v1025 = select(v1023, v1001, v1016);
                                precise float v1032 = mad(v1012, v750, mad((float(v1025) - v987), v514, ((float(v1024) - v984) * v520)));
                                bool v1033 = (0.0f > v1032);
                                uint v1034 = select(v1033, v1020, v1024);
                                uint v1035 = select(v1033, v1001, v1025);
                                bool v1037 = select(v1033, (v1002 != true), v1002);
                                precise float v1040 = select(v1037, 1.0f, 0.0f);
                                uint v1046 = select(v1037, 1u, 0u);
                                precise float v1047 = mad((v1040 - v999), v750, mad((float(v1035) - v987), v514, ((float(v1034) - v984) * v520)));
                                bool v1048 = (0.0f > v1047);
                                uint v1049 = select(v1002, 1u, 0u);
                                uint v1050 = select(v1048, v1022, v1034);
                                uint v1051 = select(v1048, v1007, v1035);
                                uint v1052 = select(v1048, v1049, v1046);
                                uint v1053 = (1u ^ v1049);
                                precise float v1062 = mad((float(v1052) - v999), v750, mad((float(v1051) - v987), v514, ((float(v1050) - v984) * v520)));
                                bool v1063 = (0.0f > v1062);
                                uint v1064 = select(v1063, v1020, v1050);
                                uint v1065 = select(v1063, v1007, v1051);
                                uint v1066 = select(v1063, v1053, v1052);
                                uint v1077 = uint(float(v940));
                                precise float v1080 = mad((float(v1066) - v999), v750, mad((float(int(v1065)) - v987), v514, ((float(v1064) - v984) * v520)));
                                uint v1083 = (v1000 ^ (0x80000000u & v521));
                                bool v1084 = (0.0f > v1080);
                                precise float v1085 = mad(v878.y, (1.0f - v629), v629);
                                precise float v1087 = floor(v979);
                                uint v1091 = select(v1084, v1053, v1066);
                                uint v1092 = select(v1084, v1022, v1064);
                                uint v1093 = select(v1084, v1001, v1065);
                                precise float v1094 = select(((v960 + 0xffffffffu) == v1077), v994, 0.0f);
                                uint v1634, v1635, v1636, v1637, v1638, v1639;
                                precise float v1640;
                                if (!(1.0f > v1094)) {
                                    v1634 = asuint(v919);
                                    v1635 = 0u;
                                    v1636 = 0u;
                                    v1637 = asuint(v1087);
                                    v1638 = 0u;
                                    v1639 = v1083;
                                    v1640 = v779;
                                } else {
                                    uint v1097 = uint(int(floor(v978)));
                                    uint v1098 = uint(int(floor(v977)));
                                    uint v1100 = (v253.x + 0xffffffffu);
                                    uint v1101 = uint(int(v1087));
                                    uint v1104 = (v253.y + 0xffffffffu);
                                    uint v1105 = uint(min(int(0u), int(v1100)));
                                    uint v1106 = uint(max(int(0u), int(v1100)));
                                    uint v1108 = uint(max(int(v1105), int(uint(min(int(v1106), int((v1093 + v1097)))))));
                                    uint v1110 = uint(max(int(v1105), int(uint(min(int(v1106), int((v1092 + v1098)))))));
                                    uint v1115 = uint(min(int(0u), int(v1104)));
                                    uint v1116 = uint(max(int(0u), int(v1104)));
                                    uint v1118 = uint(max(int(v1115), int(uint(min(int(v1116), int((v1091 + v1101)))))));
                                    uint v1119 = (((v253.x * v1077) * v253.x) * v253.y);
                                    uint v1124 = min(((((v253.y * v1110) + v1118) + ((v253.y * v1108) * v253.x)) + v1119), 0x07ffffffu);
                                    float4 v1125 = values11[v1124];
                                    uint v1127 = asuint(v1125.x);
                                    precise float v1347, v1348, v1349, v1350, v1351;
                                    // The center and its neighbors share one cascade transform and atlas scale.
                                    uint v1134 = (v1077 << 4u);
                                    float4 v1150 = records2.Load<float4>((min((1508u + v1134), v261) + v251));
                                    precise float v1158 = records2.Load<float>((min((1440u + v1134), v261) + v251));
                                    float2 v1162 = records2.Load<float2>((1748u + v251));
                                    if (or((1u == ((v1127 >> 29u) & 1u)), (0xffffffffu == v1127))) {
                                        v1347 = 0.0f;
                                        v1348 = 0.0f;
                                        v1349 = 0.0f;
                                        v1350 = 0.0f;
                                        v1351 = v779;
                                    } else {
                                        precise float v1165 = mad(v1158, mad(((0.5f + float(v1110)) * v283), 2.0f, -1.0f), v1150.y);
                                        precise float v1166 = mad(v1158, mad(((0.5f + float(v1108)) * v283), 2.0f, -1.0f), v1150.x);
                                        precise float v1168 = (v1165 - v919);
                                        precise float v1169 = (v1166 - v918);
                                        precise float v1170 = mad(v1150.w, mad(((0.5f + float(v1118)) * v280), 2.0f, -1.0f), v1150.z);
                                        precise float v1171 = (v1165 - v755);
                                        precise float v1172 = (v1166 - v754);
                                        precise float v1174 = (v1170 - v917);
                                        precise float v1175 = (v1170 - v751);
                                        precise float v1177 = mad(v1174, v1174, mad(v1169, v1169, (v1168 * v1168)));
                                        precise float v1178 = rsqrt(v1177);
                                        precise float v1179 = sqrt(v1177);
                                        precise float v1180 = (-v1178);
                                        precise float v1183 = select((v1168 == 0.0f), 0.0f, (v1168 * v1180));
                                        precise float v1187 = select((v1169 == 0.0f), 0.0f, (v1169 * v1180));
                                        precise float v1191 = select((v1174 == 0.0f), 0.0f, (v1174 * v1178));
                                        precise float v1192 = abs(v1187);
                                        precise float v1193 = abs(v1183);
                                        precise float v1195 = min(v1192, v1193);
                                        precise float v1203 = select((v1195 == 0.0f), 0.0f, (v1195 * (1.0f / (5.42101086e-20f + max(v1192, v1193)))));
                                        precise float v1213 = mad(mad(mad(v1203, -0.0251390971f, 0.0419038832f), v1203, 0.08817707f), v1203, -0.247333735f);
                                        precise float v1217 = mad(mad(v1213, v1203, 0.00615720171f), v1203, 0.636226535f);
                                        precise float v1218 = sqrt((1.0f - abs(v1191)));
                                        bool v1226 = (-0.0f < v1191);
                                        precise float v1227 = select((v1192 < v1193), mad((-v1217), v1203, 0.999995947f), mad(v1217, v1203, 4.06758545e-06f));
                                        precise float v1228 = (-v1227);
                                        precise float v1229 = mad(v1218, v1228, v1218);
                                        precise float v1239 = float((1u | (10u * (127u & v1127))));
                                        precise float v1240 = float((1u | (10u * ((v1127 >> 7u) & 1023u))));
                                        uint v1241 = select(v1226, asuint(mad(v1228, v1218, 1.0f)), asuint(v1229));
                                        uint v1242 = select(v1226, asuint((1.0f - v1229)), asuint((v1227 * v1218)));
                                        uint v1248 = select((0u == (4u & (v1127 >> 29u))), ((v1127 >> 17u) & 4095u), 8189u);
                                        precise float v1249 = asfloat((v1241 ^ (0x80000000u & asuint(v1187))));
                                        precise float v1251 = asfloat((v1242 ^ (0x80000000u & asuint(v1183))));
                                        float4 v1259 = image12.GatherRed(filter1, float2((v1162.x * mad(4.0f, v1249, (4.0f + v1239))), (v1162.y * mad(4.0f, v1251, (4.0f + v1240)))));
                                        precise float v1271 = rsqrt(mad(v1175, v1175, mad(v1172, v1172, (v1171 * v1171))));
                                        float4 v1272 = image18.SampleLevel(filter1, float2((v1162.x * (mad(asfloat(v936), 4.0f, 4.0f) + v1239)), (v1162.y * (mad(asfloat(v1083), 4.0f, 4.0f) + v1240))), 0.0f);
                                        precise float v1278 = select((v1171 == 0.0f), 0.0f, (v1271 * v1171));
                                        precise float v1281 = select((v1172 == 0.0f), 0.0f, (v1271 * v1172));
                                        precise float v1293 = frac(mad(v1249, 4.0f, 3.5f));
                                        precise float v1295 = select((v1293 >= 1.0f), 0.99999994f, v1293);
                                        precise float v1297 = select((abs(v1259.y) >= v1179), 1.0f, 0.0f);
                                        precise float v1298 = select((abs(v1259.x) >= v1179), 1.0f, 0.0f);
                                        precise float v1300 = select((abs(v1259.z) >= v1179), 1.0f, 0.0f);
                                        precise float v1301 = select((abs(v1259.w) >= v1179), 1.0f, 0.0f);
                                        precise float v1304 = mad((v1300 - v1301), v1295, v1301);
                                        precise float v1307 = select((v1175 == 0.0f), 0.0f, (v1271 * v1175));
                                        precise float v1308 = frac(mad(v1251, 4.0f, 3.5f));
                                        precise float v1310 = select((v1308 >= 1.0f), 0.99999994f, v1308);
                                        precise float v1319 = (max(0.0f, mad((mad(v1295, (v1297 - v1298), v1298) - v1304), v1310, v1304)) * max(0.0f, mad(v1307, v750, mad(v1281, v514, (v1278 * v520)))));
                                        bool v1320 = (8191u == v640);
                                        bool v1321 = (v1320 != true);
                                        uint v1330;
                                        if (v1321) {
                                            v1330 = v1248;
                                        } else {
                                            precise float v1326 = select(and((8189u != v1248), (0u != v1248)), 0.0f, v1319);
                                            v1330 = asuint(v1326);
                                        }
                                        uint v1332 = select((v1330 == v640), 0x3f800000u, 0u);
                                        uint v1333 = select(v1320, v1330, v1332);
                                        precise float v1335 = asfloat(v1333);
                                        precise float v1337 = select(v1320, v1335, (v1319 * v1335));
                                        precise float v1339 = select(and(v1321, (8190u == v640)), v1319, v1337);
                                        precise float v1344 = select((0.200000003f > v1339), ((24.9999981f * (v1339 * v1339)) * v1339), v1339);
                                        v1347 = (historyScale * v1272.x);
                                        v1348 = (historyScale * v1272.y);
                                        v1349 = (historyScale * v1272.z);
                                        v1350 = v1344;
                                        v1351 = v1271;
                                    }
                                    uint v1617;
                                    precise float v1618, v1619, v1620, v1621, v1622;
                                    if (!(0.00999999978f > v1350)) {
                                        v1617 = v1083;
                                        v1618 = v1347;
                                        v1619 = v1348;
                                        v1620 = v1349;
                                        v1621 = v1350;
                                        v1622 = v1351;
                                    } else {
                                        bool v1359 = (8191u == v640);
                                        bool v1374 = (v1359 != true);
                                        uint v1377 = 0u;
                                        precise float v1378 = v1347;
                                        precise float v1379 = v1348;
                                        precise float v1380 = v1349;
                                        precise float v1381 = v1350;
                                        precise float v1382 = v1351;
                                        precise float v1605, v1606, v1607, v1608, v1609;
                                        [loop] while (true) {
                                            uint v1383 = (v1377 >> 2u);
                                            uint v1384 = ((v1377 >> 1u) & 1u);
                                            uint v1385 = (v1377 & 1u);
                                            if (or((v1385 != v1091), or((v1384 != v1092), (v1383 != v1093)))) {
                                                uint v1396 = uint(max(int(v1105), int(uint(min(int(v1106), int((v1383 + v1097)))))));
                                                uint v1398 = uint(max(int(v1105), int(uint(min(int(v1106), int((v1384 + v1098)))))));
                                                uint v1403 = uint(max(int(v1115), int(uint(min(int(v1116), int((v1385 + v1101)))))));
                                                uint v1408 = min(((((v253.y * v1398) + v1403) + ((v253.y * v1396) * v253.x)) + v1119), 0x07ffffffu);
                                                float4 v1409 = values11[v1408];
                                                uint v1411 = asuint(v1409.x);
                                                if (or((1u == ((v1411 >> 29u) & 1u)), (0xffffffffu == v1411))) {
                                                    v1605 = 0.0f;
                                                    v1606 = 0.0f;
                                                    v1607 = 0.0f;
                                                    v1608 = 0.0f;
                                                    v1609 = v1382;
                                                } else {
                                                    precise float v1449 = float((1u | (10u * (127u & v1411))));
                                                    precise float v1450 = float((1u | (10u * ((v1411 >> 7u) & 1023u))));
                                                    float4 v1458 = image18.SampleLevel(filter1, float2((v1162.x * (mad(asfloat(v936), 4.0f, 4.0f) + v1449)), (v1162.y * (mad(asfloat(v1083), 4.0f, 4.0f) + v1450))), 0.0f);
                                                    precise float v1462 = mad(v1158, mad(((0.5f + float(v1398)) * v283), 2.0f, -1.0f), v1150.y);
                                                    precise float v1463 = mad(v1158, mad(((0.5f + float(v1396)) * v283), 2.0f, -1.0f), v1150.x);
                                                    precise float v1464 = mad(v1150.w, mad(((0.5f + float(v1403)) * v280), 2.0f, -1.0f), v1150.z);
                                                    precise float v1465 = (v1462 - v919);
                                                    precise float v1466 = (v1463 - v918);
                                                    precise float v1467 = (v1464 - v917);
                                                    precise float v1468 = (v1462 - v755);
                                                    precise float v1469 = (v1463 - v754);
                                                    precise float v1471 = (v1464 - v751);
                                                    precise float v1473 = mad(v1467, v1467, mad(v1466, v1466, (v1465 * v1465)));
                                                    precise float v1474 = rsqrt(v1473);
                                                    precise float v1475 = sqrt(v1473);
                                                    precise float v1476 = (-v1474);
                                                    precise float v1479 = select((v1466 == 0.0f), 0.0f, (v1466 * v1476));
                                                    precise float v1483 = select((v1465 == 0.0f), 0.0f, (v1465 * v1476));
                                                    precise float v1487 = select((v1467 == 0.0f), 0.0f, (v1467 * v1474));
                                                    precise float v1488 = abs(v1479);
                                                    precise float v1489 = abs(v1483);
                                                    precise float v1491 = min(v1488, v1489);
                                                    precise float v1496 = select((v1491 == 0.0f), 0.0f, (v1491 * (1.0f / (5.42101086e-20f + max(v1488, v1489)))));
                                                    precise float v1502 = mad(mad(mad(v1496, -0.0251390971f, 0.0419038832f), v1496, 0.08817707f), v1496, -0.247333735f);
                                                    precise float v1506 = mad(mad(v1502, v1496, 0.00615720171f), v1496, 0.636226535f);
                                                    precise float v1507 = sqrt((1.0f - abs(v1487)));
                                                    bool v1511 = (-0.0f < v1487);
                                                    precise float v1512 = select((v1488 < v1489), mad((-v1506), v1496, 0.999995947f), mad(v1506, v1496, 4.06758545e-06f));
                                                    precise float v1513 = (-v1512);
                                                    precise float v1514 = mad(v1507, v1513, v1507);
                                                    uint v1522 = select(v1511, asuint(mad(v1513, v1507, 1.0f)), asuint(v1514));
                                                    uint v1523 = select(v1511, asuint((1.0f - v1514)), asuint((v1512 * v1507)));
                                                    precise float v1526 = asfloat((v1522 ^ (0x80000000u & asuint(v1479))));
                                                    precise float v1528 = asfloat((v1523 ^ (0x80000000u & asuint(v1483))));
                                                    float4 v1535 = image12.GatherRed(filter1, float2((v1162.x * mad(4.0f, v1526, (4.0f + v1449))), (v1162.y * mad(4.0f, v1528, (4.0f + v1450)))));
                                                    precise float v1541 = max(mad(v1471, v1471, mad(v1469, v1469, (v1468 * v1468))), 1.17549435e-38f);
                                                    precise float v1542 = rsqrt(v1541);
                                                    precise float v1553 = select((abs(v1535.y) >= v1475), 1.0f, 0.0f);
                                                    precise float v1554 = select((abs(v1535.x) >= v1475), 1.0f, 0.0f);
                                                    precise float v1558 = frac(mad(v1526, 4.0f, 3.5f));
                                                    precise float v1560 = select((v1558 >= 1.0f), 0.99999994f, v1558);
                                                    precise float v1565 = select((abs(v1535.z) >= v1475), 1.0f, 0.0f);
                                                    precise float v1566 = select((abs(v1535.w) >= v1475), 1.0f, 0.0f);
                                                    precise float v1568 = mad((v1542 * v1471), v750, mad((v1542 * v1469), v514, ((v1542 * v1468) * v520)));
                                                    uint v1569 = select((0u == (4u & (v1411 >> 29u))), ((v1411 >> 17u) & 4095u), 8189u);
                                                    precise float v1571 = mad((v1565 - v1566), v1560, v1566);
                                                    precise float v1572 = frac(mad(v1528, 4.0f, 3.5f));
                                                    precise float v1574 = select((v1572 >= 1.0f), 0.99999994f, v1572);
                                                    precise float v1581 = (max(0.0f, mad((mad(v1560, (v1553 - v1554), v1554) - v1571), v1574, v1571)) * max(0.0f, v1568));
                                                    uint v1590;
                                                    if (v1374) {
                                                        v1590 = v1569;
                                                    } else {
                                                        precise float v1586 = select(and((8189u != v1569), (0u != v1569)), 0.0f, v1581);
                                                        v1590 = asuint(v1586);
                                                    }
                                                    uint v1592 = select((v1590 == v640), 0x3f800000u, 0u);
                                                    uint v1593 = select(v1359, v1590, v1592);
                                                    precise float v1594 = asfloat(v1593);
                                                    precise float v1596 = select(v1359, v1594, (v1581 * v1594));
                                                    precise float v1597 = select(and(v1374, (8190u == v640)), v1581, v1596);
                                                    precise float v1602 = select((0.200000003f > v1597), ((24.9999981f * (v1597 * v1597)) * v1597), v1597);
                                                    v1605 = (historyScale * v1458.x);
                                                    v1606 = (historyScale * v1458.y);
                                                    v1607 = (historyScale * v1458.z);
                                                    v1608 = v1602;
                                                    v1609 = v1471;
                                                }
                                            } else {
                                                v1605 = v1378;
                                                v1606 = v1379;
                                                v1607 = v1380;
                                                v1608 = v1381;
                                                v1609 = v1382;
                                            }
                                            uint v1610 = (v1377 + 1u);
                                            if (or((v1610 > 7u), (0.00999999978f <= v1608))) {
                                                break;
                                            }
                                            v1377 = v1610;
                                            v1378 = v1605;
                                            v1379 = v1606;
                                            v1380 = v1607;
                                            v1381 = v1608;
                                            v1382 = v1609;
                                        }
                                        v1617 = (1428u + v1134);
                                        v1618 = v1605;
                                        v1619 = v1606;
                                        v1620 = v1607;
                                        v1621 = v1608;
                                        v1622 = v1609;
                                    }
                                    bool v1623 = (0.00999999978f < v1621);
                                    uint v1624 = select(v1623, 0x3f800000u, 0u);
                                    precise float v1625 = select(v1623, 1.0f, 0.0f);
                                    v1634 = v1624;
                                    v1635 = asuint((v1625 * v1620));
                                    v1636 = asuint((v1625 * v1618));
                                    v1637 = v1101;
                                    v1638 = asuint((v1625 * v1619));
                                    v1639 = v1617;
                                    v1640 = v1622;
                                }
                                v1686 = asuint((asfloat(v1635) * v1003));
                                v1687 = asuint((asfloat(v1636) * v1085));
                                v1688 = asuint((asfloat(v1638) * mad(v878.y, (1.0f - v627), v627)));
                                v1689 = v1634;
                                v1690 = asuint(v1085);
                                v1691 = asuint(v1003);
                                v1692 = v1091;
                                v1693 = v1092;
                                v1694 = v1093;
                                v1695 = v1635;
                                v1696 = v1636;
                                v1697 = v1637;
                                v1698 = v1638;
                                v1699 = v1639;
                                v1700 = v1640;
                            }
                        }
                    }
                    bool v1701 = (v644 != true);
                    bool v1702 = (v647 != true);
                    precise float v12824, v12825, v12826, v12833;
                    uint v12827, v12828, v12829, v12830, v12831, v12832;
                    uint v12834;
                    if (and(v834, v1702)) {
                        v12824 = v627;
                        v12825 = v628;
                        v12826 = v629;
                        v12827 = v1686;
                        v12828 = v1687;
                        v12829 = v1688;
                        v12830 = v1689;
                        v12831 = v1694;
                        v12832 = v1695;
                        v12833 = v274;
                        v12834 = v278;
                    } else {
                        precise float v1705 = asfloat(v1692);
                        precise float v1706 = (v1705 - v520);
                        precise float v1707 = asfloat(v1691);
                        precise float v1708 = (v1707 - v514);
                        precise float v1711 = asfloat(v1690);
                        precise float v1712 = (v1711 - v750);
                        precise float v1718 = min(mad(saturate((v643 * 4.0f)), 0.200000003f, 0.0500000007f), v643);
                        uint v1720 = mad(0x00c083c5u, (v1699 & 0x00ffffffu), 0x3c6ef35fu);
                        precise float v1725 = rsqrt(mad(v1712, v1712, mad(v1708, v1708, (v1706 * v1706))));
                        precise float v1726 = mad((v1718 * v1708), v1725, v754);
                        precise float v1727 = mad((v1718 * v1706), v1725, v755);
                        precise float v1728 = mad((v1718 * v1712), v1725, v751);
                        uint v1730 = mad(0x00c083c5u, (asuint(v776) & 0x00ffffffu), 0x3c6ef35fu);
                        uint v1732 = (v1730 & 0x00ffffffu);
                        uint v1733 = mad((v1720 & 0x00ffffffu), v1732, mad(0x00c083c5u, (v1689 & 0x00ffffffu), 0x3c6ef35fu));
                        uint v1734 = (v1733 & 0x00ffffffu);
                        uint v1735 = mad(v1734, v1732, v1720);
                        uint v1738 = mad(v1734, (v1735 & 0x00ffffffu), v1730);
                        uint v1742 = ((v1735 >> 12u) ^ v1735);
                        uint v1743 = ((v1738 >> 12u) ^ v1738);
                        uint v1744 = (v1743 & 0x00ffffffu);
                        uint v1746 = (mad(v1742, v1744, ((v1733 >> 12u) ^ v1733)) & 0x00ffffffu);
                        uint v1748 = (mad(v1746, v1744, v1742) & 0x00ffffffu);
                        precise float v1754 = (5.96046448e-08f * float(v1746));
                        precise float v1755 = (5.96046448e-08f * float(v1748));
                        precise float v1756 = (5.96046448e-08f * float((0x00ffffffu & mad(v1746, v1748, v1743))));
                        uint v1787;
                        if (v682) {
                            v1787 = 0x3f800000u;
                        } else {
                            float4 v1758 = constants0[33u];
                            float4 v1761 = constants0[34u];
                            float4 v1766 = constants0[179u];
                            float4 v1770 = imageView(min((v672 & 0x07ffffffu), 0x0009423eu)).SampleLevel(filter0, float2(mad(v1758.x, v763, v1761.x), mad((-v768), v1758.y, (1.0f - v1761.y))), 0.0f);
                            precise float v1773 = ((1.0f / v1766.x) * 2.0f);
                            uint v1774 = asuint(v1773);
                            uint v1778 = select(and(isinf(v1773), v840), (0x7fffffffu & v1774), v1774);
                            v1787 = asuint(saturate((asfloat(v1778) * (v1766.x + (v757 - v1770.x)))));
                        }
                        float4 v1789 = records2.Load<float4>((1588u + v251));
                        float4 v1795 = records2.Load<float4>((1668u + v251));
                        uint v1832 = records2.Load(1840u + v251);
                        uint v1811 = 0u;
                        uint v1812 = 0u;
                        uint v1813 = asuint(mad(v1789.w, v1726, v1795.x));
                        uint v1814 = asuint(mad(v1795.w, v1728, v1795.z));
                        uint v1815 = asuint(mad(v1789.w, v1727, v1795.y));
                        precise float v1816, v1819, v1822;
                        [loop] while (true) {
                            v1816 = asfloat(v1813);
                            v1819 = asfloat(v1815);
                            v1822 = asfloat(v1814);
                            uint v1838;
                            if (or((abs(v1822) >= 1.0f), or((abs(v1819) >= 1.0f), (abs(v1816) >= 1.0f)))) {
                                uint v1836 = select(((v1832 + 0xffffffffu) > v1812), 0xffffffffu, 0u);
                                v1838 = v1836;
                            } else {
                                v1838 = 0u;
                            }
                            if (!((0xffffffffu == v1838))) {
                                break;
                            }
                            uint v12791 = (v1812 + 1u);
                            uint v12792 = (v12791 << 4u);
                            precise float v12797 = records2.Load<float>((min((v12792 + 1600u), v261) + v251));
                            float2 v12801 = records2.Load<float2>((min((v12792 + 1668u), v261) + v251));
                            precise float v12807 = records2.Load<float>((min((v12792 + 1676u), v261) + v251));
                            precise float v12812 = records2.Load<float>((min((v12792 + 1680u), v261) + v251));
                            uint v12820 = (v1811 + 1u);
                            if (v12820 < 4096u) {
                                v1811 = v12820;
                                v1812 = v12791;
                                v1813 = asuint(mad(v12797, v1726, v12801.x));
                                v1814 = asuint(mad(v12812, v1728, v12807));
                                v1815 = asuint(mad(v12797, v1727, v12801.y));
                                continue;
                            }
                            return;
                        }
                        precise float v1848 = max(0.0f, mad(v277, mad(v1819, 0.5f, 0.5f), -0.5f));
                        precise float v1849 = max(0.0f, mad(v277, mad(v1816, 0.5f, 0.5f), -0.5f));
                        precise float v1850 = max(0.0f, mad(v274, mad(v1822, 0.5f, 0.5f), -0.5f));
                        precise float v1851 = frac(v1848);
                        precise float v1853 = select((v1851 >= 1.0f), 0.99999994f, v1851);
                        precise float v1854 = frac(v1849);
                        precise float v1856 = select((v1854 >= 1.0f), 0.99999994f, v1854);
                        precise float v1857 = frac(v1850);
                        precise float v1859 = select((v1857 >= 1.0f), 0.99999994f, v1857);
                        bool v1864 = (v1756 < v1859);
                        bool v1868 = and((v1755 < v1853), v840);
                        bool v1869 = and((v1754 < v1856), v840);
                        bool v1870 = and(v1864, v840);
                        uint v1871 = select(v1869, 1u, 0u);
                        precise float v1872 = select(v1868, 1.0f, 0.0f);
                        precise float v1874 = select(v1869, 1.0f, 0.0f);
                        precise float v1876 = select(v1870, 1.0f, 0.0f);
                        precise float v1877 = (v1876 - v1859);
                        uint v1878 = (1u ^ v1871);
                        precise float v1879 = ((v1872 - v1853) * v1705);
                        uint v1881 = (v1832 + 0xffffffffu);
                        uint v1885 = select(and((0.0f > mad(v1877, v1711, mad((v1874 - v1856), v1707, v1879))), v840), v1878, v1871);
                        uint v1889 = select(v1868, 1u, 0u);
                        uint v1891 = (1u ^ v1889);
                        bool v1893 = and((0.0f > mad(v1877, v1711, mad((float(v1885) - v1856), v1707, v1879))), v840);
                        uint v1894 = select(v1893, v1891, v1889);
                        uint v1895 = select(v1893, v1871, v1885);
                        precise float v1902 = mad(v1877, v1711, mad((float(v1895) - v1856), v1707, ((float(v1894) - v1853) * v1705)));
                        bool v1903 = (0.0f > v1902);
                        bool v1904 = and(v1903, v840);
                        uint v1905 = select(v1904, v1889, v1894);
                        uint v1906 = select(v1904, v1871, v1895);
                        bool v1907 = select(v1864, false, v840);
                        bool v1908 = select(v1903, v1907, v1870);
                        precise float v1911 = select(v1908, 1.0f, 0.0f);
                        uint v1917 = select(v1908, 1u, 0u);
                        precise float v1918 = mad((v1911 - v1859), v1711, mad((float(v1906) - v1856), v1707, ((float(v1905) - v1853) * v1705)));
                        uint v1920 = select(v1870, 1u, 0u);
                        bool v1921 = and((0.0f > v1918), v840);
                        uint v1922 = select(v1921, v1891, v1905);
                        uint v1923 = select(v1921, v1878, v1906);
                        uint v1924 = select(v1921, v1920, v1917);
                        uint v1925 = (1u ^ v1920);
                        precise float v1934 = mad((float(v1924) - v1859), v1711, mad((float(v1923) - v1856), v1707, ((float(v1922) - v1853) * v1705)));
                        bool v1936 = and((0.0f > v1934), v840);
                        uint v1937 = select(v1936, v1889, v1922);
                        uint v1938 = select(v1936, v1878, v1923);
                        uint v1939 = select(v1936, v1925, v1924);
                        uint v1948 = uint(float(v1812));
                        precise float v1953 = max(max(asfloat((0x7fffffffu & v1813)), asfloat((0x7fffffffu & v1815))), asfloat((0x7fffffffu & v1814)));
                        precise float v1954 = mad((float(v1939) - v1859), v1711, mad((float(int(v1938)) - v1856), v1707, ((float(v1937) - v1853) * v1705)));
                        bool v1958 = and((0.0f > v1954), v840);
                        uint v1959 = select(v1958, v1925, v1939);
                        uint v1960 = select(v1958, v1891, v1937);
                        uint v1961 = select(v1958, v1871, v1938);
                        precise float v1962 = select(and((v1881 == v1948), v840), v1953, 0.0f);
                        precise float v2717, v2718, v2719;
                        if (!(1.0f > v1962)) {
                            v2717 = 0.0f;
                            v2718 = 0.0f;
                            v2719 = 0.0f;
                        } else {
                            uint v1965 = uint(int(floor(v1849)));
                            uint v1966 = uint(int(floor(v1848)));
                            uint v1968 = (v253.x + 0xffffffffu);
                            uint v1971 = (v253.y + 0xffffffffu);
                            uint v1972 = uint(min(int(0u), int(v1968)));
                            uint v1973 = uint(max(int(0u), int(v1968)));
                            uint v1975 = uint(max(int(v1972), int(uint(min(int(v1973), int((v1961 + v1965)))))));
                            uint v1976 = uint(int(floor(v1850)));
                            uint v1978 = uint(max(int(v1972), int(uint(min(int(v1973), int((v1960 + v1966)))))));
                            uint v1983 = uint(min(int(0u), int(v1971)));
                            uint v1984 = uint(max(int(0u), int(v1971)));
                            uint v1986 = uint(max(int(v1983), int(uint(min(int(v1984), int((v1959 + v1976)))))));
                            uint v1987 = (((v253.x * v1948) * v253.x) * v253.y);
                            uint v1992 = min(((((v253.y * v1978) + v1986) + ((v253.y * v1975) * v253.x)) + v1987), 0x07ffffffu);
                            float4 v1993 = values11[v1992];
                            uint v1995 = asuint(v1993.x);
                            uint v2000 = (0x0001ffffu & v1995);
                            precise float v2326, v2327, v2328, v2329;
                            uint v2003 = (v1948 << 4u);
                            float4 v2021 = records2.Load<float4>((min((1508u + v2003), v261) + v251));
                            precise float v2029 = records2.Load<float>((min((1440u + v2003), v261) + v251));
                            float2 v2051 = records2.Load<float2>((1748u + v251));
                            if (or((1u == ((v1995 >> 29u) & 1u)), (0xffffffffu == v1995))) {
                                v2326 = 0.0f;
                                v2327 = 0.0f;
                                v2328 = 0.0f;
                                v2329 = 0.0f;
                            } else {
                                precise float v2014 = (1.02332771f * v1711);
                                precise float v2015 = (0.858085215f * v1707);
                                uint v2031 = (v2000 * 56u);
                                uint v2036 = ((biasWords.x >> 20u) & 12u);
                                uint2 v2038 = records4.Load2(((v2031 + 48u) + v2036));
                                uint4 v2043 = records4.Load4(((v2031 + 32u) + v2036));
                                precise float v2058 = (mad(v2029, mad(((0.5f + float(v1978)) * v283), 2.0f, -1.0f), v2021.y) - v1727);
                                precise float v2059 = (mad(v2029, mad(((0.5f + float(v1975)) * v283), 2.0f, -1.0f), v2021.x) - v1726);
                                precise float v2062 = (mad(v2021.w, mad(((0.5f + float(v1986)) * v280), 2.0f, -1.0f), v2021.z) - v1728);
                                precise float v2064 = mad(v2062, v2062, mad(v2059, v2059, (v2058 * v2058)));
                                precise float v2065 = rsqrt(v2064);
                                precise float v2066 = (-v2065);
                                bool v2068 = (v2058 == 0.0f);
                                precise float v2069 = select(v2068, 0.0f, (v2058 * v2066));
                                bool v2072 = (v2059 == 0.0f);
                                precise float v2073 = select(v2072, 0.0f, (v2059 * v2066));
                                precise float v2077 = select((v2062 == 0.0f), 0.0f, (v2062 * v2065));
                                precise float v2078 = abs(v2073);
                                precise float v2079 = abs(v2069);
                                precise float v2081 = min(v2078, v2079);
                                precise float v2089 = select((v2081 == 0.0f), 0.0f, (v2081 * (1.0f / (5.42101086e-20f + max(v2078, v2079)))));
                                precise float v2097 = mad(mad(mad(v2089, -0.0251390971f, 0.0419038832f), v2089, 0.08817707f), v2089, -0.247333735f);
                                precise float v2101 = mad(mad(v2097, v2089, 0.00615720171f), v2089, 0.636226535f);
                                precise float v2102 = sqrt((1.0f - abs(v2077)));
                                uint4 v2107 = records4.Load4((v2031 + v2036));
                                precise float v2116 = select(and((v2078 < v2079), v840), mad((-v2101), v2089, 0.999995947f), mad(v2101, v2089, 4.06758545e-06f));
                                precise float v2117 = (-v2116);
                                precise float v2118 = mad(v2102, v2117, v2102);
                                uint4 v2124 = records4.Load4(((v2031 + 16u) + v2036));
                                bool v2137 = and((-0.0f < v2077), v840);
                                uint v2138 = select(v2137, asuint(mad(v2117, v2102, 1.0f)), asuint(v2118));
                                uint v2139 = select(v2137, asuint((1.0f - v2118)), asuint((v2116 * v2102)));
                                precise float v2144 = asfloat((v2138 ^ (0x80000000u & asuint(v2073))));
                                precise float v2146 = asfloat((v2139 ^ (0x80000000u & asuint(v2069))));
                                precise float v2149 = (v2051.x * mad(4.0f, v2144, (4.0f + float((1u | (10u * (127u & v1995)))))));
                                precise float v2151 = frac(mad(v2146, 4.0f, 3.5f));
                                precise float v2153 = select((v2151 >= 1.0f), 0.99999994f, v2151);
                                float4 v2154 = image12.GatherRed(filter1, float2(v2149, (v2051.y * mad(4.0f, v2146, (4.0f + float((1u | (10u * (v2000 >> 7u)))))))));
                                precise float v2159 = (1.02332771f * v1705);
                                precise float v2160 = (1.02332771f * v1707);
                                precise float v2175 = mad(f16tof32((v2107.z >> 16u)), v2159, (f16tof32((v2107.x >> 16u)) * 0.886227548f));
                                precise float v2178 = mad(f16tof32(v2107.z), v2159, mad(f16tof32((v2107.y >> 16u)), v2160, (f16tof32(v2107.x) * 0.886227548f)));
                                precise float v2183 = mad(f16tof32(v2124.y), v2014, mad(f16tof32(v2107.w), v2159, (f16tof32(v2107.y) * 0.886227548f)));
                                precise float v2186 = (v2015 * v1711);
                                precise float v2191 = mad(f16tof32((v2124.x >> 16u)), v2014, mad(f16tof32((v2107.w >> 16u)), v2160, v2175));
                                precise float v2196 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                                precise float v2203 = mad(f16tof32(v2124.w), v2186, mad(f16tof32((v2124.y >> 16u)), v2160, v2183));
                                precise float v2204 = ((0.858085215f * v1705) * v1711);
                                precise float v2205 = (3.46410155f * v2029);
                                precise float v2208 = mad(f16tof32((v2124.w >> 16u)), v2196, mad(f16tof32(v2124.z), v2186, mad(f16tof32(v2124.x), v2014, v2178)));
                                precise float v2209 = (v2015 * v1705);
                                precise float v2213 = mad(f16tof32((v2043.x >> 16u)), v2204, mad(f16tof32((v2124.z >> 16u)), v2186, v2191));
                                precise float v2220 = select((v2205 == 0.0f), 0.0f, (v2205 * v283));
                                precise float v2221 = mad((v1711 * v1711), 0.743124902f, -0.247708291f);
                                precise float v2231 = mad(f16tof32((v2043.z >> 16u)), v2209, mad(f16tof32((v2043.y >> 16u)), v2196, v2213));
                                precise float v2234 = mad(f16tof32((v2043.w >> 16u)), v2196, mad(f16tof32(v2043.w), v2209, mad(f16tof32(v2043.y), v2204, v2203)));
                                precise float v2237 = min(abs(v2154.w), v2220);
                                precise float v2243 = min(abs(v2154.x), v2220);
                                precise float v2250 = mad(f16tof32(v2038.x), v2221, mad(f16tof32(v2043.z), v2209, mad(f16tof32(v2043.x), v2204, v2208)));
                                precise float v2251 = frac(mad(v2144, 4.0f, 3.5f));
                                precise float v2253 = select((v2251 >= 1.0f), 0.99999994f, v2251);
                                precise float v2257 = select(v2068, 0.0f, (v2065 * v2058));
                                precise float v2261 = mad((min(abs(v2154.z), v2220) - v2237), v2253, v2237);
                                precise float v2270 = select(v2072, 0.0f, (v2065 * v2059));
                                precise float v2272 = (log2((historyScale * max(0.0f, mad(f16tof32((v2038.x >> 16u)), v2221, v2231)))) * 0.5f);
                                precise float v2273 = mad((mad((min(abs(v2154.y), v2220) - v2243), v2253, v2243) - v2261), v2153, v2261);
                                precise float v2284 = select((v2273 >= sqrt(v2064)), 1.0f, 0.0f);
                                uint v2286 = select(and((0u == (4u & (v1995 >> 29u))), v840), ((v1995 >> 17u) & 4095u), 8189u);
                                precise float v2287 = exp2((log2((historyScale * max(0.0f, mad(f16tof32(v2038.y), v2221, v2234)))) * 0.5f));
                                precise float v2288 = (v2284 * max(0.0f, mad(v2077, v1711, mad(v2270, v1707, (v2257 * v1705)))));
                                bool v2290 = (8191u == v640);
                                uint v2307;
                                if (v2290) {
                                    bool v2293 = (0u != v2286);
                                    bool v2294 = (8189u != v2286);
                                    precise float v2299 = select(and(v2294, and(v2293, v840)), (v2288 * v648), asfloat(v2286));
                                    bool v2301 = select(and(v2294, v2293), false, v840);
                                    precise float v2304 = select(v2301, (v2288 * (1.0f - v648)), v2299);
                                    v2307 = asuint(v2304);
                                } else {
                                    v2307 = v2286;
                                }
                                bool v2309 = select(v2290, false, v840);
                                uint v2310 = select((v2307 == v640), 0x3f800000u, 0u);
                                uint v2311 = select(v2309, v2310, v2307);
                                precise float v2313 = asfloat(v2311);
                                precise float v2315 = select(v2309, (v2288 * v2313), v2313);
                                precise float v2317 = select(and(v2309, (8190u == v640)), v2288, v2315);
                                precise float v2323 = select(and((0.200000003f > v2317), v840), ((24.9999981f * (v2317 * v2317)) * v2317), v2317);
                                v2326 = exp2((log2((historyScale * max(0.0f, v2250))) * 0.5f));
                                v2327 = exp2(v2272);
                                v2328 = v2287;
                                v2329 = v2323;
                            }
                            precise float v2705, v2706, v2707, v2708;
                            if (!(0.00999999978f > v2329)) {
                                v2705 = v2326;
                                v2706 = v2327;
                                v2707 = v2328;
                                v2708 = v2329;
                            } else {
                                precise float v2334 = (0.858085215f * v1707);
                                precise float v2339 = (v2334 * v1711);
                                precise float v2340 = mad((v1711 * v1711), 0.743124902f, -0.247708291f);
                                precise float v2341 = (1.02332771f * v1705);
                                precise float v2342 = (1.02332771f * v1711);
                                precise float v2343 = (1.02332771f * v1707);
                                precise float v2344 = ((0.858085215f * v1705) * v1711);
                                precise float v2345 = (v2334 * v1705);
                                precise float v2346 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                                bool v2348 = (8191u == v640);
                                uint v2359 = ((biasWords.x >> 20u) & 12u);
                                bool v2364 = (v2348 != true);
                                uint v2368 = 0u;
                                precise float v2369 = v2326;
                                precise float v2370 = v2327;
                                precise float v2371 = v2328;
                                precise float v2372 = v2329;
                                precise float v2694, v2695, v2696, v2697;
                                [loop] while (true) {
                                    uint v2373 = (v2368 >> 2u);
                                    uint v2374 = ((v2368 >> 1u) & 1u);
                                    uint v2375 = (v2368 & 1u);
                                    if (or((v2375 != v1959), or((v2374 != v1960), (v2373 != v1961)))) {
                                        uint v2386 = uint(max(int(v1972), int(uint(min(int(v1973), int((v2373 + v1965)))))));
                                        uint v2388 = uint(max(int(v1972), int(uint(min(int(v1973), int((v2374 + v1966)))))));
                                        uint v2393 = uint(max(int(v1983), int(uint(min(int(v1984), int((v2375 + v1976)))))));
                                        uint v2398 = min(((((v253.y * v2388) + v2393) + ((v253.y * v2386) * v253.x)) + v1987), 0x07ffffffu);
                                        float4 v2399 = values11[v2398];
                                        uint v2401 = asuint(v2399.x);
                                        uint v2404 = (0x0001ffffu & v2401);
                                        if (or((1u == ((v2401 >> 29u) & 1u)), (0xffffffffu == v2401))) {
                                            v2694 = 0.0f;
                                            v2695 = 0.0f;
                                            v2696 = 0.0f;
                                            v2697 = 0.0f;
                                        } else {
                                            uint v2431 = (v2404 * 56u);
                                            uint4 v2433 = records4.Load4((v2431 + v2359));
                                            uint4 v2440 = records4.Load4(((v2431 + 16u) + v2359));
                                            uint4 v2456 = records4.Load4(((v2431 + 32u) + v2359));
                                            precise float v2461 = (mad(v2029, mad(((0.5f + float(v2386)) * v283), 2.0f, -1.0f), v2021.x) - v1726);
                                            precise float v2462 = (mad(v2021.w, mad(((0.5f + float(v2393)) * v280), 2.0f, -1.0f), v2021.z) - v1728);
                                            precise float v2475 = (mad(v2029, mad(((0.5f + float(v2388)) * v283), 2.0f, -1.0f), v2021.y) - v1727);
                                            precise float v2478 = mad(f16tof32((v2433.z >> 16u)), v2341, (f16tof32((v2433.x >> 16u)) * 0.886227548f));
                                            precise float v2482 = mad(f16tof32(v2433.z), v2341, mad(f16tof32((v2433.y >> 16u)), v2343, (f16tof32(v2433.x) * 0.886227548f)));
                                            precise float v2488 = mad(f16tof32(v2440.y), v2342, mad(f16tof32(v2433.w), v2341, (f16tof32(v2433.y) * 0.886227548f)));
                                            precise float v2494 = mad(f16tof32((v2440.x >> 16u)), v2342, mad(f16tof32((v2433.w >> 16u)), v2343, v2478));
                                            precise float v2500 = mad(v2462, v2462, mad(v2461, v2461, (v2475 * v2475)));
                                            precise float v2505 = mad(f16tof32(v2440.w), v2339, mad(f16tof32((v2440.y >> 16u)), v2343, v2488));
                                            precise float v2508 = mad(f16tof32((v2440.w >> 16u)), v2346, mad(f16tof32(v2440.z), v2339, mad(f16tof32(v2440.x), v2342, v2482)));
                                            precise float v2509 = rsqrt(v2500);
                                            precise float v2511 = (-v2509);
                                            bool v2513 = (v2461 == 0.0f);
                                            precise float v2514 = select(v2513, 0.0f, (v2461 * v2511));
                                            bool v2517 = (v2475 == 0.0f);
                                            precise float v2518 = select(v2517, 0.0f, (v2475 * v2511));
                                            precise float v2522 = select((v2462 == 0.0f), 0.0f, (v2462 * v2509));
                                            precise float v2524 = select(v2513, 0.0f, (v2509 * v2461));
                                            precise float v2526 = select(v2517, 0.0f, (v2509 * v2475));
                                            precise float v2527 = abs(v2514);
                                            precise float v2528 = abs(v2518);
                                            precise float v2530 = min(v2527, v2528);
                                            precise float v2538 = select((v2530 == 0.0f), 0.0f, (v2530 * (1.0f / (5.42101086e-20f + max(v2527, v2528)))));
                                            precise float v2544 = mad(mad(mad(v2538, -0.0251390971f, 0.0419038832f), v2538, 0.08817707f), v2538, -0.247333735f);
                                            precise float v2548 = mad(mad(v2544, v2538, 0.00615720171f), v2538, 0.636226535f);
                                            precise float v2549 = sqrt((1.0f - abs(v2522)));
                                            bool v2554 = (-0.0f < v2522);
                                            precise float v2556 = select((v2527 < v2528), mad((-v2548), v2538, 0.999995947f), mad(v2548, v2538, 4.06758545e-06f));
                                            precise float v2557 = (-v2556);
                                            precise float v2558 = mad(v2549, v2557, v2549);
                                            uint v2566 = select(v2554, asuint(mad(v2557, v2549, 1.0f)), asuint(v2558));
                                            uint v2567 = select(v2554, asuint((1.0f - v2558)), asuint((v2556 * v2549)));
                                            uint2 v2570 = records4.Load2(((v2431 + 48u) + v2359));
                                            precise float v2577 = asfloat((v2566 ^ (0x80000000u & asuint(v2514))));
                                            precise float v2580 = asfloat((v2567 ^ (0x80000000u & asuint(v2518))));
                                            precise float v2583 = (v2051.x * mad(4.0f, v2577, (4.0f + float((1u | (10u * (127u & v2401)))))));
                                            precise float v2584 = frac(mad(v2577, 4.0f, 3.5f));
                                            precise float v2586 = select((v2584 >= 1.0f), 0.99999994f, v2584);
                                            precise float v2591 = mad(f16tof32((v2456.x >> 16u)), v2344, mad(f16tof32((v2440.z >> 16u)), v2339, v2494));
                                            precise float v2604 = mad(f16tof32((v2456.w >> 16u)), v2346, mad(f16tof32(v2456.w), v2345, mad(f16tof32(v2456.y), v2344, v2505)));
                                            precise float v2607 = mad(f16tof32((v2456.z >> 16u)), v2345, mad(f16tof32((v2456.y >> 16u)), v2346, v2591));
                                            float4 v2608 = image12.GatherRed(filter1, float2(v2583, (v2051.y * mad(4.0f, v2580, (4.0f + float((1u | (10u * (v2404 >> 7u)))))))));
                                            precise float v2613 = (3.46410155f * v2029);
                                            precise float v2616 = select((v2613 == 0.0f), 0.0f, (v2613 * v283));
                                            precise float v2618 = mad(f16tof32(v2570.x), v2340, mad(f16tof32(v2456.z), v2345, mad(f16tof32(v2456.x), v2344, v2508)));
                                            precise float v2628 = min(abs(v2608.x), v2616);
                                            precise float v2634 = min(abs(v2608.w), v2616);
                                            precise float v2639 = mad((min(abs(v2608.z), v2616) - v2634), v2586, v2634);
                                            precise float v2642 = frac(mad(v2580, 4.0f, 3.5f));
                                            precise float v2644 = select((v2642 >= 1.0f), 0.99999994f, v2642);
                                            precise float v2650 = (log2((historyScale * max(0.0f, mad(f16tof32((v2570.x >> 16u)), v2340, v2607)))) * 0.5f);
                                            precise float v2651 = mad((mad((min(abs(v2608.y), v2616) - v2628), v2586, v2628) - v2639), v2644, v2639);
                                            precise float v2660 = select((v2651 >= sqrt(v2500)), 1.0f, 0.0f);
                                            uint v2661 = select((0u == (4u & (v2401 >> 29u))), ((v2401 >> 17u) & 4095u), 8189u);
                                            precise float v2662 = exp2((log2((historyScale * max(0.0f, mad(f16tof32(v2570.y), v2340, v2604)))) * 0.5f));
                                            precise float v2663 = (v2660 * max(0.0f, mad(v2522, v1711, mad(v2524, v1707, (v2526 * v1705)))));
                                            uint v2679;
                                            if (v2364) {
                                                v2679 = v2661;
                                            } else {
                                                bool v2665 = (0u != v2661);
                                                bool v2666 = (8189u != v2661);
                                                precise float v2671 = select(and(v2666, and(v2665, v840)), (v2663 * v648), asfloat(v2661));
                                                bool v2673 = select(and(v2666, v2665), false, v840);
                                                precise float v2675 = select(v2673, (v2663 * (1.0f - v648)), v2671);
                                                v2679 = asuint(v2675);
                                            }
                                            uint v2681 = select((v2679 == v640), 0x3f800000u, 0u);
                                            uint v2682 = select(v2348, v2679, v2681);
                                            precise float v2683 = asfloat(v2682);
                                            precise float v2685 = select(v2348, v2683, (v2663 * v2683));
                                            precise float v2686 = select(and(v2364, and((8190u == v640), v840)), v2663, v2685);
                                            precise float v2691 = select((0.200000003f > v2686), ((24.9999981f * (v2686 * v2686)) * v2686), v2686);
                                            v2694 = exp2((log2((historyScale * max(0.0f, v2618))) * 0.5f));
                                            v2695 = exp2(v2650);
                                            v2696 = v2662;
                                            v2697 = v2691;
                                        }
                                    } else {
                                        v2694 = v2369;
                                        v2695 = v2370;
                                        v2696 = v2371;
                                        v2697 = v2372;
                                    }
                                    uint v2698 = (v2368 + 1u);
                                    if (or((v2698 > 7u), (0.00999999978f <= v2697))) {
                                        break;
                                    }
                                    v2368 = v2698;
                                    v2369 = v2694;
                                    v2370 = v2695;
                                    v2371 = v2696;
                                    v2372 = v2697;
                                }
                                v2705 = v2694;
                                v2706 = v2695;
                                v2707 = v2696;
                                v2708 = v2697;
                            }
                            precise float v2711 = select(and((0.00999999978f < v2708), v840), 1.0f, 0.0f);
                            v2717 = (v2711 * v2705);
                            v2718 = (v2711 * v2706);
                            v2719 = (v2711 * v2707);
                        }
                        precise float v2721 = (v2717 * v2717);
                        precise float v2722 = (v2718 * v2718);
                        precise float v2723 = (v2719 * v2719);
                        precise float v2725 = saturate((19.9999962f * (-0.949999988f + v1962)));
                        precise float v2840, v2841, v2842;
                        if (or((!(0.0f < v2725)), or(v834, or(v681, v644)))) {
                            v2840 = v2721;
                            v2841 = v2723;
                            v2842 = v2722;
                        } else {
                            precise float v2731 = (1.02332771f * v1707);
                            precise float v2732 = (1.02332771f * v1705);
                            precise float v2733 = (1.02332771f * v1711);
                            float3 v2735 = records2.Load<float3>((1996u + v251));
                            precise float v2746 = mad(v2735.z, v1726, v2735.x);
                            precise float v2747 = mad(v2735.z, v1727, v2735.y);
                            float4 v2748 = layers13.SampleLevel(filter2, float3(v2746, v2747, 0.0f), 0.0f);
                            float4 v2753 = layers13.SampleLevel(filter2, float3(v2746, v2747, 1.0f), 0.0f);
                            float4 v2758 = layers13.SampleLevel(filter2, float3(v2746, v2747, 2.0f), 0.0f);
                            float4 v2763 = layers13.SampleLevel(filter2, float3(v2746, v2747, 3.0f), 0.0f);
                            float4 v2768 = layers13.SampleLevel(filter2, float3(v2746, v2747, 4.0f), 0.0f);
                            float4 v2773 = layers13.SampleLevel(filter2, float3(v2746, v2747, 5.0f), 0.0f);
                            float4 v2778 = layers13.SampleLevel(filter2, float3(v2746, v2747, 6.0f), 0.0f);
                            precise float v2789 = (0.858085215f * v1707);
                            precise float v2796 = (v2789 * v1711);
                            precise float v2797 = mad(v2758.x, v2733, mad(v2753.x, v2732, mad(0.886227548f, v2748.x, (v2748.w * v2731))));
                            precise float v2798 = mad(v2758.y, v2733, mad(v2753.w, v2731, mad(v2753.y, v2732, (0.886227548f * v2748.y))));
                            precise float v2799 = mad(v2758.w, v2731, mad(v2758.z, v2733, mad(v2753.z, v2732, (0.886227548f * v2748.z))));
                            precise float v2800 = ((0.858085215f * v1705) * v1711);
                            precise float v2801 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                            precise float v2805 = (v2789 * v1705);
                            precise float v2810 = mad((v1711 * v1711), 0.743124902f, -0.247708291f);
                            precise float v2814 = mad(v2773.x, v2805, mad(v2768.x, v2800, mad(v2763.w, v2801, mad(v2763.x, v2796, v2797))));
                            precise float v2815 = mad(v2773.y, v2805, mad(v2768.w, v2801, mad(v2768.y, v2800, mad(v2763.y, v2796, v2798))));
                            precise float v2816 = mad(v2773.w, v2801, mad(v2773.z, v2805, mad(v2768.z, v2800, mad(v2763.z, v2796, v2799))));
                            precise float v2825 = (asfloat(v1787) * (1.0f - v648));
                            precise float v2835 = mad(mad(v2825, max(0.0f, (historyScale * mad(v2778.x, v2810, v2814))), (-v2721)), v2725, v2721);
                            precise float v2836 = mad(mad(v2825, max(0.0f, (historyScale * mad(v2778.y, v2810, v2815))), (-v2722)), v2725, v2722);
                            precise float v2837 = mad(mad(v2825, max(0.0f, (historyScale * mad(v2778.z, v2810, v2816))), (-v2723)), v2725, v2723);
                            v2840 = v2835;
                            v2841 = v2837;
                            v2842 = v2836;
                        }
                        precise float v2843 = (0.318309873f * v2842);
                        uint v2851 = 0u;
                        uint v2852 = 0u;
                        uint v2853 = asuint((v1789.x + (v1789.w * v1726)));
                        uint v2854 = asuint((v1789.y + (v1789.w * v1727)));
                        uint v2855 = asuint((v1789.z + (v1795.w * v1728)));
                        precise float v2856, v2859, v2862;
                        [loop] while (true) {
                            v2856 = asfloat(v2853);
                            v2859 = asfloat(v2854);
                            v2862 = asfloat(v2855);
                            bool v2871 = or((v1881 <= v2852), and((abs(v2862) < 1.0f), and((abs(v2859) < 1.0f), (abs(v2856) < 1.0f))));
                            if (v2871) {
                                break;
                            }
                            uint v2873 = (v2852 + 1u);
                            uint v2874 = (v2873 << 4u);
                            float2 v2879 = records2.Load<float2>((min((v2874 + 1588u), v261) + v251));
                            precise float v2885 = records2.Load<float>((min((v2874 + 1596u), v261) + v251));
                            precise float v2890 = records2.Load<float>((min((v2874 + 1600u), v261) + v251));
                            precise float v2894 = records2.Load<float>((min((v2874 + 1680u), v261) + v251));
                            uint v2902 = (v2851 + 1u);
                            if (v2902 < 4096u) {
                                v2851 = v2902;
                                v2852 = v2873;
                                v2853 = asuint(mad(v2890, v1726, v2879.x));
                                v2854 = asuint(mad(v2890, v1727, v2879.y));
                                v2855 = asuint(mad(v2894, v1728, v2885));
                                continue;
                            }
                            return;
                        }
                        precise float v2906 = (0.318309873f * v2840);
                        precise float v2911 = (0.318309873f * v2841);
                        uint v2912 = uint(float(v2852));
                        precise float v2917 = max(max(asfloat((0x7fffffffu & v2853)), asfloat((0x7fffffffu & v2854))), asfloat((0x7fffffffu & v2855)));
                        precise float v2919 = max(0.0f, mad(v277, mad(v2859, 0.5f, 0.5f), -0.5f));
                        precise float v2922 = max(0.0f, mad(v277, mad(v2856, 0.5f, 0.5f), -0.5f));
                        precise float v2924 = frac(v2919);
                        precise float v2926 = select((v2924 >= 1.0f), 0.99999994f, v2924);
                        precise float v2927 = max(0.0f, mad(v274, mad(v2862, 0.5f, 0.5f), -0.5f));
                        precise float v2930 = frac(v2922);
                        precise float v2932 = select((v2930 >= 1.0f), 0.99999994f, v2930);
                        precise float v2935 = frac(v2927);
                        precise float v2937 = select((v2935 >= 1.0f), 0.99999994f, v2935);
                        bool v2939 = and((v1755 < v2926), v840);
                        uint v2940 = select(v2939, 1u, 0u);
                        bool v2941 = (v1756 < v2937);
                        bool v2942 = and((v1754 < v2932), v840);
                        precise float v2943 = select(v2939, 1.0f, 0.0f);
                        uint v2945 = select(v2942, 1u, 0u);
                        bool v2946 = and(v2941, v840);
                        uint v2947 = select(v2946, 1u, 0u);
                        precise float v2948 = select(v2942, 1.0f, 0.0f);
                        precise float v2950 = ((v2943 - v2926) * v1705);
                        precise float v2951 = select(v2946, 1.0f, 0.0f);
                        precise float v2952 = (v2951 - v2937);
                        uint v2956 = (1u ^ v2945);
                        uint v2958 = select(and((0.0f > mad(v2952, v1711, mad((v2948 - v2932), v1707, v2950))), v840), v2956, v2945);
                        uint v2964 = (1u ^ v2940);
                        bool v2965 = and((0.0f > mad(v2952, v1711, mad((float(v2958) - v2932), v1707, v2950))), v840);
                        uint v2966 = select(v2965, v2945, v2958);
                        uint v2967 = select(v2965, v2964, v2940);
                        precise float v2974 = mad(v2952, v1711, mad((float(v2966) - v2932), v1707, ((float(v2967) - v2926) * v1705)));
                        bool v2975 = (0.0f > v2974);
                        bool v2976 = and(v2975, v840);
                        uint v2977 = select(v2976, v2945, v2966);
                        uint v2978 = select(v2976, v2940, v2967);
                        bool v2979 = select(v2941, false, v840);
                        bool v2980 = select(v2975, v2979, v2946);
                        uint v2983 = select(v2980, 1u, 0u);
                        precise float v2984 = select(v2980, 1.0f, 0.0f);
                        precise float v2990 = mad((v2984 - v2937), v1711, mad((float(v2977) - v2932), v1707, ((float(v2978) - v2926) * v1705)));
                        bool v2992 = and((0.0f > v2990), v840);
                        uint v2993 = select(v2992, v2964, v2978);
                        uint v2994 = select(v2992, v2956, v2977);
                        uint v2995 = select(v2992, v2947, v2983);
                        uint v2996 = (1u ^ v2947);
                        precise float v3005 = mad((float(v2995) - v2937), v1711, mad((float(v2994) - v2932), v1707, ((float(v2993) - v2926) * v1705)));
                        bool v3007 = and((0.0f > v3005), v840);
                        uint v3008 = select(v3007, v2940, v2993);
                        uint v3009 = select(v3007, v2956, v2994);
                        uint v3010 = select(v3007, v2996, v2995);
                        precise float v3019 = mad((float(v3010) - v2937), v1711, mad((float(int(v3009)) - v2932), v1707, ((float(v3008) - v2926) * v1705)));
                        bool v3021 = and((0.0f > v3019), v840);
                        uint v3022 = select(v3021, v2996, v3010);
                        uint v3023 = select(v3021, v2945, v3009);
                        uint v3024 = select(v3021, v2964, v3008);
                        precise float v3025 = select(and((v1881 == v2912), v840), v2917, 0.0f);
                        precise float v3534, v3535, v3536, v3537;
                        if (!(1.0f > v3025)) {
                            v3534 = 0.0f;
                            v3535 = 0.0f;
                            v3536 = 0.0f;
                            v3537 = 0.0f;
                        } else {
                            uint v3028 = uint(int(floor(v2922)));
                            uint v3029 = uint(int(floor(v2919)));
                            uint v3030 = (v253.x + 0xffffffffu);
                            uint v3031 = uint(int(floor(v2927)));
                            uint v3035 = (v253.y + 0xffffffffu);
                            uint v3037 = uint(min(int(0u), int(v3030)));
                            uint v3038 = uint(max(int(0u), int(v3030)));
                            uint v3040 = uint(max(int(v3037), int(uint(min(int(v3038), int((v3023 + v3028)))))));
                            uint v3042 = uint(max(int(v3037), int(uint(min(int(v3038), int((v3024 + v3029)))))));
                            uint v3046 = uint(min(int(0u), int(v3035)));
                            uint v3047 = uint(max(int(0u), int(v3035)));
                            uint v3049 = uint(max(int(v3046), int(uint(min(int(v3047), int((v3022 + v3031)))))));
                            uint v3050 = (((v253.x * v253.x) * v253.y) * v2912);
                            uint v3055 = min(((((v253.y * v3042) + v3049) + ((v253.y * v3040) * v253.x)) + v3050), 0x07ffffffu);
                            float4 v3056 = values14[v3055];
                            uint v3058 = asuint(v3056.x);
                            float4 v3059 = values15[v3055];
                            uint v3062 = ((v3058 >> 29u) & 1u);
                            precise float v3068 = select(and((0.0f < v3059.x), v840), 1.0f, 0.0f);
                            precise float v3071 = select(and((0u == v3062), (1.0f > v3059.x)), 1.0f, 0.0f);
                            precise float v3267, v3268, v3269;
                            uint v3074 = (v2912 << 4u);
                            float4 v3090 = records2.Load<float4>((min((1428u + v3074), v261) + v251));
                            precise float v3098 = records2.Load<float>((min((1520u + v3074), v261) + v251));
                            float2 v3102 = records2.Load<float2>((1748u + v251));
                            if (or((1u == v3062), (0xffffffffu == v3058))) {
                                v3267 = v3071;
                                v3268 = 0.0f;
                                v3269 = 0.0f;
                            } else {
                                precise float v3108 = (3.46410155f * v3090.w);
                                precise float v3109 = (mad(v3090.w, mad(((0.5f + float(v3042)) * v283), 2.0f, -1.0f), v3090.y) - v1727);
                                precise float v3111 = (mad(v3090.w, mad(((0.5f + float(v3040)) * v283), 2.0f, -1.0f), v3090.x) - v1726);
                                precise float v3114 = select((v3108 == 0.0f), 0.0f, (v3108 * v283));
                                precise float v3116 = (mad(v3098, mad(((0.5f + float(v3049)) * v280), 2.0f, -1.0f), v3090.z) - v1728);
                                precise float v3118 = mad(v3116, v3116, mad(v3111, v3111, (v3109 * v3109)));
                                precise float v3119 = rsqrt(v3118);
                                precise float v3120 = (-v3119);
                                bool v3122 = (v3109 == 0.0f);
                                precise float v3123 = select(v3122, 0.0f, (v3109 * v3120));
                                bool v3126 = (v3111 == 0.0f);
                                precise float v3127 = select(v3126, 0.0f, (v3111 * v3120));
                                precise float v3131 = select((v3116 == 0.0f), 0.0f, (v3116 * v3119));
                                precise float v3133 = select(v3122, 0.0f, (v3119 * v3109));
                                precise float v3134 = abs(v3127);
                                precise float v3135 = abs(v3123);
                                precise float v3137 = min(v3134, v3135);
                                precise float v3146 = select((v3137 == 0.0f), 0.0f, (v3137 * (1.0f / (5.42101086e-20f + max(v3134, v3135)))));
                                precise float v3149 = mad(mad(mad(v3146, -0.0251390971f, 0.0419038832f), v3146, 0.08817707f), v3146, -0.247333735f);
                                precise float v3153 = mad(mad(v3149, v3146, 0.00615720171f), v3146, 0.636226535f);
                                precise float v3154 = sqrt((1.0f - abs(v3131)));
                                precise float v3164 = select(and((v3134 < v3135), v840), mad((-v3153), v3146, 0.999995947f), mad(v3153, v3146, 4.06758545e-06f));
                                precise float v3165 = (-v3164);
                                precise float v3166 = mad(v3154, v3165, v3154);
                                bool v3178 = and((-0.0f < v3131), v840);
                                uint v3179 = select(v3178, asuint(mad(v3165, v3154, 1.0f)), asuint(v3166));
                                uint v3180 = select(v3178, asuint((1.0f - v3166)), asuint((v3164 * v3154)));
                                precise float v3185 = asfloat((v3179 ^ (0x80000000u & asuint(v3127))));
                                precise float v3187 = asfloat((v3180 ^ (0x80000000u & asuint(v3123))));
                                precise float v3190 = (v3102.x * mad(4.0f, v3185, (4.0f + float((1u | (10u * (127u & v3058)))))));
                                precise float v3191 = (v3102.y * mad(4.0f, v3187, (4.0f + float((1u | (10u * ((v3058 >> 7u) & 1023u)))))));
                                float4 v3192 = image17.GatherRed(filter1, float2(v3190, v3191));
                                precise float v3198 = min(abs(v3192.w), v3114);
                                precise float v3204 = min(abs(v3192.x), v3114);
                                precise float v3205 = frac(mad(v3185, 4.0f, 3.5f));
                                precise float v3207 = select((v3205 >= 1.0f), 0.99999994f, v3205);
                                precise float v3211 = mad((min(abs(v3192.z), v3114) - v3198), v3207, v3198);
                                precise float v3213 = select(v3126, 0.0f, (v3119 * v3111));
                                precise float v3216 = frac(mad(v3187, 4.0f, 3.5f));
                                precise float v3218 = select((v3216 >= 1.0f), 0.99999994f, v3216);
                                precise float v3222 = mad((mad((min(abs(v3192.y), v3114) - v3204), v3207, v3204) - v3211), v3218, v3211);
                                precise float v3226 = select((v3222 >= sqrt(v3118)), 1.0f, 0.0f);
                                uint v3228 = select(and((0u == (4u & (v3058 >> 29u))), v840), ((v3058 >> 17u) & 4095u), 8189u);
                                precise float v3229 = (v3226 * max(0.0f, mad(v3131, v1711, mad(v3213, v1707, (v3133 * v1705)))));
                                bool v3230 = (8191u == v640);
                                uint v3247;
                                if (v3230) {
                                    bool v3233 = (0u != v3228);
                                    bool v3234 = (8189u != v3228);
                                    precise float v3239 = select(and(v3234, and(v3233, v840)), (v3229 * v648), asfloat(v3228));
                                    bool v3241 = select(and(v3234, v3233), false, v840);
                                    precise float v3244 = select(v3241, (v3229 * (1.0f - v648)), v3239);
                                    v3247 = asuint(v3244);
                                } else {
                                    v3247 = v3228;
                                }
                                bool v3249 = select(v3230, false, v840);
                                uint v3250 = select((v3247 == v640), 0x3f800000u, 0u);
                                uint v3251 = select(v3249, v3250, v3247);
                                precise float v3253 = asfloat(v3251);
                                precise float v3255 = select(v3249, (v3229 * v3253), v3253);
                                precise float v3257 = select(and(v3249, (8190u == v640)), v3229, v3255);
                                precise float v3263 = select(and((0.200000003f > v3257), v840), ((24.9999981f * (v3257 * v3257)) * v3257), v3257);
                                v3267 = (v3263 * v3071);
                                v3268 = v3263;
                                v3269 = v3068;
                            }
                            precise float v3522, v3523, v3524, v3525;
                            if (!(0.00999999978f > v3268)) {
                                v3522 = v3068;
                                v3523 = v3267;
                                v3524 = v3268;
                                v3525 = v3269;
                            } else {
                                bool v3273 = (8191u == v640);
                                bool v3283 = (v3273 != true);
                                uint v3287 = 0u;
                                precise float v3288 = v3068;
                                precise float v3289 = v3267;
                                precise float v3290 = v3268;
                                precise float v3291 = v3269;
                                precise float v3511, v3512, v3513, v3514;
                                [loop] while (true) {
                                    uint v3292 = (v3287 >> 2u);
                                    uint v3293 = ((v3287 >> 1u) & 1u);
                                    uint v3294 = (v3287 & 1u);
                                    if (or((v3294 != v3022), or((v3293 != v3024), (v3292 != v3023)))) {
                                        uint v3305 = uint(max(int(v3037), int(uint(min(int(v3038), int((v3292 + v3028)))))));
                                        uint v3307 = uint(max(int(v3037), int(uint(min(int(v3038), int((v3293 + v3029)))))));
                                        uint v3312 = uint(max(int(v3046), int(uint(min(int(v3047), int((v3294 + v3031)))))));
                                        uint v3317 = min(((((v253.y * v3307) + v3312) + ((v253.y * v3305) * v253.x)) + v3050), 0x07ffffffu);
                                        float4 v3318 = values14[v3317];
                                        uint v3320 = asuint(v3318.x);
                                        float4 v3321 = values15[v3317];
                                        uint v3324 = ((v3320 >> 29u) & 1u);
                                        precise float v3329 = select((0.0f < v3321.x), 1.0f, 0.0f);
                                        precise float v3332 = select(and((0u == v3324), (1.0f > v3321.x)), 1.0f, 0.0f);
                                        if (or((1u == v3324), (0xffffffffu == v3320))) {
                                            v3511 = v3329;
                                            v3512 = v3332;
                                            v3513 = 0.0f;
                                            v3514 = 0.0f;
                                        } else {
                                            precise float v3362 = (3.46410155f * v3090.w);
                                            precise float v3363 = (mad(v3090.w, mad(((0.5f + float(v3307)) * v283), 2.0f, -1.0f), v3090.y) - v1727);
                                            precise float v3364 = (mad(v3090.w, mad(((0.5f + float(v3305)) * v283), 2.0f, -1.0f), v3090.x) - v1726);
                                            precise float v3365 = (mad(v3098, mad(((0.5f + float(v3312)) * v280), 2.0f, -1.0f), v3090.z) - v1728);
                                            precise float v3368 = select((v3362 == 0.0f), 0.0f, (v3362 * v283));
                                            precise float v3371 = mad(v3365, v3365, mad(v3364, v3364, (v3363 * v3363)));
                                            precise float v3372 = rsqrt(v3371);
                                            precise float v3373 = (-v3372);
                                            bool v3375 = (v3363 == 0.0f);
                                            precise float v3376 = select(v3375, 0.0f, (v3363 * v3373));
                                            bool v3379 = (v3364 == 0.0f);
                                            precise float v3380 = select(v3379, 0.0f, (v3364 * v3373));
                                            precise float v3384 = select((v3365 == 0.0f), 0.0f, (v3365 * v3372));
                                            precise float v3386 = select(v3375, 0.0f, (v3372 * v3363));
                                            precise float v3387 = abs(v3380);
                                            precise float v3388 = abs(v3376);
                                            precise float v3390 = min(v3387, v3388);
                                            precise float v3396 = select((v3390 == 0.0f), 0.0f, (v3390 * (1.0f / (5.42101086e-20f + max(v3387, v3388)))));
                                            precise float v3402 = mad(mad(mad(v3396, -0.0251390971f, 0.0419038832f), v3396, 0.08817707f), v3396, -0.247333735f);
                                            precise float v3406 = mad(mad(v3402, v3396, 0.00615720171f), v3396, 0.636226535f);
                                            precise float v3407 = sqrt((1.0f - abs(v3384)));
                                            bool v3415 = (-0.0f < v3384);
                                            precise float v3416 = select((v3387 < v3388), mad((-v3406), v3396, 0.999995947f), mad(v3406, v3396, 4.06758545e-06f));
                                            precise float v3417 = (-v3416);
                                            precise float v3418 = mad(v3407, v3417, v3407);
                                            uint v3430 = select(v3415, asuint(mad(v3417, v3407, 1.0f)), asuint(v3418));
                                            uint v3431 = select(v3415, asuint((1.0f - v3418)), asuint((v3416 * v3407)));
                                            precise float v3436 = asfloat((v3430 ^ (0x80000000u & asuint(v3380))));
                                            precise float v3438 = asfloat((v3431 ^ (0x80000000u & asuint(v3376))));
                                            precise float v3441 = (v3102.x * mad(4.0f, v3436, (4.0f + float((1u | (10u * (127u & v3320)))))));
                                            precise float v3442 = (v3102.y * mad(4.0f, v3438, (4.0f + float((1u | (10u * ((v3320 >> 7u) & 1023u)))))));
                                            float4 v3443 = image17.GatherRed(filter1, float2(v3441, v3442));
                                            precise float v3449 = min(abs(v3443.w), v3368);
                                            precise float v3455 = min(abs(v3443.x), v3368);
                                            precise float v3456 = frac(mad(v3436, 4.0f, 3.5f));
                                            precise float v3458 = select((v3456 >= 1.0f), 0.99999994f, v3456);
                                            precise float v3462 = mad((min(abs(v3443.z), v3368) - v3449), v3458, v3449);
                                            precise float v3464 = select(v3379, 0.0f, (v3372 * v3364));
                                            precise float v3467 = frac(mad(v3438, 4.0f, 3.5f));
                                            precise float v3469 = select((v3467 >= 1.0f), 0.99999994f, v3467);
                                            precise float v3473 = mad((mad((min(abs(v3443.y), v3368) - v3455), v3458, v3455) - v3462), v3469, v3462);
                                            precise float v3477 = select((v3473 >= sqrt(v3371)), 1.0f, 0.0f);
                                            uint v3478 = select((0u == (4u & (v3320 >> 29u))), ((v3320 >> 17u) & 4095u), 8189u);
                                            precise float v3479 = (v3477 * max(0.0f, mad(v3384, v1711, mad(v3464, v1707, (v3386 * v1705)))));
                                            uint v3495;
                                            if (v3283) {
                                                v3495 = v3478;
                                            } else {
                                                bool v3481 = (0u != v3478);
                                                bool v3482 = (8189u != v3478);
                                                precise float v3487 = select(and(v3482, and(v3481, v840)), (v3479 * v648), asfloat(v3478));
                                                bool v3489 = select(and(v3482, v3481), false, v840);
                                                precise float v3491 = select(v3489, (v3479 * (1.0f - v648)), v3487);
                                                v3495 = asuint(v3491);
                                            }
                                            uint v3497 = select((v3495 == v640), 0x3f800000u, 0u);
                                            uint v3498 = select(v3273, v3495, v3497);
                                            precise float v3499 = asfloat(v3498);
                                            precise float v3501 = select(v3273, v3499, (v3479 * v3499));
                                            precise float v3502 = select(and(v3283, and((8190u == v640), v840)), v3479, v3501);
                                            precise float v3507 = select((0.200000003f > v3502), ((24.9999981f * (v3502 * v3502)) * v3502), v3502);
                                            v3511 = v3329;
                                            v3512 = (v3507 * v3332);
                                            v3513 = v3507;
                                            v3514 = v3329;
                                        }
                                    } else {
                                        v3511 = v3288;
                                        v3512 = v3289;
                                        v3513 = v3290;
                                        v3514 = v3291;
                                    }
                                    uint v3515 = (v3287 + 1u);
                                    if (or((v3515 > 7u), (0.00999999978f <= v3513))) {
                                        break;
                                    }
                                    v3287 = v3515;
                                    v3288 = v3511;
                                    v3289 = v3512;
                                    v3290 = v3513;
                                    v3291 = v3514;
                                }
                                v3522 = v3511;
                                v3523 = v3512;
                                v3524 = v3513;
                                v3525 = v3514;
                            }
                            precise float v3528 = select(and((0.00999999978f < v3523), v840), 1.0f, 0.0f);
                            precise float v3531 = select((0.00999999978f < v3524), 1.0f, 0.0f);
                            v3534 = v3528;
                            v3535 = v3522;
                            v3536 = v3531;
                            v3537 = (v3528 * v3525);
                        }
                        precise float v3540 = select(and((0.0f == v3536), v840), v3535, v3537);
                        bool v3542 = and((0.0f == v3534), v840);
                        precise float v3543 = select(v3542, 0.0f, v3540);
                        precise float v3549 = asfloat(v1787);
                        precise float v3550 = select(v645, 1.0f, 0.0f);
                        precise float v3553 = select(and((1.0f < v3025), v3542), ((v3549 * v3550) * saturate((19.9999962f * (-0.949999988f + v3025)))), v3543);
                        precise float v5503, v5504, v5505, v5506, v5508, v5509;
                        precise float v5510, v5511, v5512, v5513, v5514;
                        uint v5507;
                        if ((v733 & 4u) == 0u) {
                            v5503 = 0.0f;
                            v5504 = 0.0f;
                            v5505 = 0.0f;
                            v5506 = v274;
                            v5507 = v278;
                            v5508 = 0.0f;
                            v5509 = 0.0f;
                            v5510 = 1.0f;
                            v5511 = 0.0f;
                            v5512 = 1.0f;
                            v5513 = 1.0f;
                            v5514 = 0.0f;
                        } else {
                            float4 v3557 = image41.SampleLevel(filter1, float2(v1700, 0.5f), 0.0f);
                            precise float v3562 = (v3557.z * v2906);
                            precise float v3563 = (v3557.z * v2843);
                            precise float v3564 = (v3557.z * v2911);
                            precise float v3565 = (0.0399999991f * (v3557.y - v3557.x));
                            precise float v5398, v5399, v5400, v5401;
                            if (0u == v1695) {
                                v5398 = v3564;
                                v5399 = v3563;
                                v5400 = v3562;
                                v5401 = 0.0f;
                            } else {
                                precise float v3569 = records2.Load<float>((2012u + v251));
                                if (!(v3569 < asfloat(v1696))) {
                                    v5398 = v3564;
                                    v5399 = v3563;
                                    v5400 = v3562;
                                    v5401 = 0.0f;
                                } else {
                                    precise float v3577 = mad(0.25f, (v514 - v1707), v754);
                                    precise float v3578 = (0.0f - v1711);
                                    precise float v3579 = mad(0.25f, (v520 - v1705), v755);
                                    precise float v3580 = mad(0.25f, (v750 - v1711), v751);
                                    uint v3591 = 0u;
                                    uint v3592 = 0u;
                                    uint v3593 = asuint(mad(v1789.w, v3577, v1795.x));
                                    uint v3594 = asuint(mad(v1789.w, v3579, v1795.y));
                                    uint v3595 = asuint(mad(v1795.w, v3580, v1795.z));
                                    precise float v3596, v3599, v3602;
                                    [loop] while (true) {
                                        v3596 = asfloat(v3593);
                                        v3599 = asfloat(v3594);
                                        v3602 = asfloat(v3595);
                                        bool v3611 = or((v1881 <= v3592), and((abs(v3602) < 1.0f), and((abs(v3599) < 1.0f), (abs(v3596) < 1.0f))));
                                        if (v3611) {
                                            break;
                                        }
                                        uint v3613 = (v3592 + 1u);
                                        uint v3614 = (v3613 << 4u);
                                        precise float v3619 = records2.Load<float>((min((v3614 + 1600u), v261) + v251));
                                        float2 v3623 = records2.Load<float2>((min((v3614 + 1668u), v261) + v251));
                                        precise float v3629 = records2.Load<float>((min((v3614 + 1676u), v261) + v251));
                                        precise float v3634 = records2.Load<float>((min((v3614 + 1680u), v261) + v251));
                                        uint v3642 = (v3591 + 1u);
                                        if (v3642 < 4096u) {
                                            v3591 = v3642;
                                            v3592 = v3613;
                                            v3593 = asuint(mad(v3619, v3577, v3623.x));
                                            v3594 = asuint(mad(v3619, v3579, v3623.y));
                                            v3595 = asuint(mad(v3634, v3580, v3629));
                                            continue;
                                        }
                                        return;
                                    }
                                    uint v3649 = select((0u != v630), 8190u, v640);
                                    uint v3650 = uint(float(v3592));
                                    precise float v3655 = max(max(asfloat((0x7fffffffu & v3593)), asfloat((0x7fffffffu & v3594))), asfloat((0x7fffffffu & v3595)));
                                    precise float v3660 = max(0.0f, mad(v277, mad(v3596, 0.5f, 0.5f), -0.5f));
                                    precise float v3661 = max(0.0f, mad(v277, mad(v3599, 0.5f, 0.5f), -0.5f));
                                    precise float v3662 = max(0.0f, mad(v274, mad(v3602, 0.5f, 0.5f), -0.5f));
                                    precise float v3665 = frac(v3660);
                                    precise float v3667 = select((v3665 >= 1.0f), 0.99999994f, v3665);
                                    precise float v3669 = frac(v3661);
                                    precise float v3671 = select((v3669 >= 1.0f), 0.99999994f, v3669);
                                    precise float v3673 = frac(v3662);
                                    precise float v3675 = select((v3673 >= 1.0f), 0.99999994f, v3673);
                                    bool v3678 = (v1756 < v3675);
                                    bool v3679 = and((v1754 < v3667), v840);
                                    uint v3680 = select(v3679, 1u, 0u);
                                    bool v3681 = and((v1755 < v3671), v840);
                                    uint v3682 = select(v3681, 1u, 0u);
                                    bool v3683 = and(v3678, v840);
                                    precise float v3684 = select(v3679, 1.0f, 0.0f);
                                    uint v3686 = select(v3683, 1u, 0u);
                                    precise float v3687 = select(v3681, 1.0f, 0.0f);
                                    precise float v3688 = (v3687 - v3671);
                                    precise float v3689 = select(v3683, 1.0f, 0.0f);
                                    precise float v3690 = (v3689 - v3675);
                                    precise float v3692 = (-v1705);
                                    bool v3696 = (0.0f > mad(v3690, v3578, mad(v3688, v3692, (-((v3684 - v3667) * v1707)))));
                                    uint v3697 = (1u ^ v3680);
                                    uint v3699 = select(and(v3696, v840), v3697, v3680);
                                    bool v3706 = (0.0f > mad(v3690, v3578, mad(v3688, v3692, (-((float(v3699) - v3667) * v1707)))));
                                    uint v3707 = (1u ^ v3682);
                                    bool v3708 = and(v3706, v840);
                                    uint v3709 = select(v3708, v3680, v3699);
                                    uint v3710 = select(v3708, v3707, v3682);
                                    precise float v3718 = mad(v3690, v3578, mad((float(v3710) - v3671), v3692, (-((float(v3709) - v3667) * v1707))));
                                    bool v3719 = (0.0f > v3718);
                                    bool v3720 = and(v3719, v840);
                                    uint v3721 = select(v3720, v3680, v3709);
                                    uint v3722 = select(v3720, v3682, v3710);
                                    bool v3723 = select(v3678, false, v840);
                                    bool v3724 = select(v3719, v3723, v3683);
                                    uint v3727 = select(v3724, 1u, 0u);
                                    precise float v3728 = select(v3724, 1.0f, 0.0f);
                                    precise float v3735 = mad((v3728 - v3675), v3578, mad((float(v3722) - v3671), v3692, (-((float(v3721) - v3667) * v1707))));
                                    bool v3737 = and((0.0f > v3735), v840);
                                    uint v3738 = select(v3737, v3697, v3721);
                                    uint v3739 = select(v3737, v3707, v3722);
                                    uint v3740 = select(v3737, v3686, v3727);
                                    uint v3741 = (1u ^ v3686);
                                    precise float v3751 = mad((float(v3740) - v3675), v3578, mad((float(v3739) - v3671), v3692, (-((float(v3738) - v3667) * v1707))));
                                    bool v3753 = and((0.0f > v3751), v840);
                                    uint v3754 = select(v3753, v3697, v3738);
                                    uint v3755 = select(v3753, v3682, v3739);
                                    uint v3756 = select(v3753, v3741, v3740);
                                    precise float v3765 = mad((float(v3755) - v3671), v3692, (-((float(int(v3754)) - v3667) * v1707)));
                                    bool v3768 = and((0.0f > mad((float(v3756) - v3675), v3578, v3765)), v840);
                                    uint v3769 = select(v3768, v3680, v3754);
                                    uint v3770 = select(v3768, v3707, v3755);
                                    uint v3771 = select(v3768, v3741, v3756);
                                    precise float v3772 = select(and((v1881 == v3650), v840), v3655, 0.0f);
                                    precise float v4545, v4546, v4547;
                                    if (!(1.0f > v3772)) {
                                        v4545 = 0.0f;
                                        v4546 = 0.0f;
                                        v4547 = 0.0f;
                                    } else {
                                        uint v3775 = uint(int(floor(v3660)));
                                        uint v3776 = uint(int(floor(v3661)));
                                        uint v3778 = (v253.x + 0xffffffffu);
                                        uint v3779 = uint(int(floor(v3662)));
                                        uint v3782 = (v253.y + 0xffffffffu);
                                        uint v3783 = uint(min(int(0u), int(v3778)));
                                        uint v3784 = uint(max(int(0u), int(v3778)));
                                        uint v3786 = uint(max(int(v3783), int(uint(min(int(v3784), int((v3769 + v3775)))))));
                                        uint v3788 = uint(max(int(v3783), int(uint(min(int(v3784), int((v3770 + v3776)))))));
                                        uint v3793 = uint(min(int(0u), int(v3782)));
                                        uint v3794 = uint(max(int(0u), int(v3782)));
                                        uint v3796 = uint(max(int(v3793), int(uint(min(int(v3794), int((v3771 + v3779)))))));
                                        uint v3797 = (((v253.x * v3650) * v253.x) * v253.y);
                                        uint v3802 = min(((((v253.y * v3788) + v3796) + ((v253.y * v3786) * v253.x)) + v3797), 0x07ffffffu);
                                        float4 v3803 = values11[v3802];
                                        uint v3805 = asuint(v3803.x);
                                        uint v3810 = (0x0001ffffu & v3805);
                                        precise float v4145, v4146, v4147, v4148;
                                        uint v3813 = (v3650 << 4u);
                                        float4 v3831 = records2.Load<float4>((min((1508u + v3813), v261) + v251));
                                        precise float v3839 = records2.Load<float>((min((1440u + v3813), v261) + v251));
                                        float2 v3861 = records2.Load<float2>((1748u + v251));
                                        if (or((1u == ((v3805 >> 29u) & 1u)), (0xffffffffu == v3805))) {
                                            v4145 = 0.0f;
                                            v4146 = 0.0f;
                                            v4147 = 0.0f;
                                            v4148 = 0.0f;
                                        } else {
                                            precise float v3823 = (-1.02332771f * v1711);
                                            uint v3841 = (v3810 * 56u);
                                            uint v3846 = ((biasWords.x >> 20u) & 12u);
                                            uint2 v3848 = records4.Load2(((v3841 + 48u) + v3846));
                                            uint4 v3853 = records4.Load4(((v3841 + 32u) + v3846));
                                            precise float v3872 = mad(v3839, mad(((0.5f + float(v3788)) * v283), 2.0f, -1.0f), v3831.y);
                                            precise float v3874 = mad(v3839, mad(((0.5f + float(v3786)) * v283), 2.0f, -1.0f), v3831.x);
                                            precise float v3875 = (v3872 - v3579);
                                            precise float v3876 = mad(v3831.w, mad(((0.5f + float(v3796)) * v280), 2.0f, -1.0f), v3831.z);
                                            precise float v3877 = (v3874 - v3577);
                                            precise float v3878 = (v3872 - v755);
                                            precise float v3879 = (v3874 - v754);
                                            precise float v3881 = (v3876 - v3580);
                                            precise float v3882 = (v3876 - v751);
                                            precise float v3884 = mad(v3881, v3881, mad(v3877, v3877, (v3875 * v3875)));
                                            precise float v3885 = rsqrt(v3884);
                                            precise float v3886 = sqrt(v3884);
                                            precise float v3887 = (-v3885);
                                            precise float v3890 = select((v3875 == 0.0f), 0.0f, (v3875 * v3887));
                                            precise float v3894 = select((v3877 == 0.0f), 0.0f, (v3877 * v3887));
                                            precise float v3898 = select((v3881 == 0.0f), 0.0f, (v3881 * v3885));
                                            precise float v3899 = abs(v3894);
                                            precise float v3900 = abs(v3890);
                                            precise float v3902 = min(v3899, v3900);
                                            precise float v3909 = sqrt((1.0f - abs(v3898)));
                                            precise float v3913 = select((v3902 == 0.0f), 0.0f, (v3902 * (1.0f / (5.42101086e-20f + max(v3899, v3900)))));
                                            precise float v3916 = mad(mad(mad(v3913, -0.0251390971f, 0.0419038832f), v3913, 0.08817707f), v3913, -0.247333735f);
                                            precise float v3918 = mad(mad(v3916, v3913, 0.00615720171f), v3913, 0.636226535f);
                                            uint4 v3920 = records4.Load4((v3841 + v3846));
                                            uint4 v3933 = records4.Load4(((v3841 + 16u) + v3846));
                                            precise float v3939 = select(and((v3899 < v3900), v840), mad((-v3918), v3913, 0.999995947f), mad(v3918, v3913, 4.06758545e-06f));
                                            precise float v3940 = (-v3939);
                                            precise float v3941 = mad(v3909, v3940, v3909);
                                            bool v3951 = and((-0.0f < v3898), v840);
                                            uint v3952 = select(v3951, asuint(mad(v3940, v3909, 1.0f)), asuint(v3941));
                                            uint v3953 = select(v3951, asuint((1.0f - v3941)), asuint((v3939 * v3909)));
                                            precise float v3957 = (-1.02332771f * v1707);
                                            precise float v3960 = asfloat((v3952 ^ (0x80000000u & asuint(v3894))));
                                            precise float v3963 = asfloat((v3953 ^ (0x80000000u & asuint(v3890))));
                                            uint v3966 = select(and((0u == (4u & (v3805 >> 29u))), v840), ((v3805 >> 17u) & 4095u), 8189u);
                                            precise float v3967 = (v3861.x * mad(4.0f, v3960, (4.0f + float((1u | (10u * (127u & v3805)))))));
                                            precise float v3968 = (-1.02332771f * v1705);
                                            precise float v3970 = frac(mad(v3960, 4.0f, 3.5f));
                                            precise float v3972 = select((v3970 >= 1.0f), 0.99999994f, v3970);
                                            float4 v3973 = image12.GatherRed(filter1, float2(v3967, (v3861.y * mad(4.0f, v3963, (4.0f + float((1u | (10u * (v3810 >> 7u)))))))));
                                            precise float v3992 = mad(f16tof32((v3920.z >> 16u)), v3968, (f16tof32((v3920.x >> 16u)) * 0.886227548f));
                                            precise float v3995 = mad(f16tof32(v3920.z), v3968, mad(f16tof32((v3920.y >> 16u)), v3957, (f16tof32(v3920.x) * 0.886227548f)));
                                            precise float v4000 = mad(f16tof32(v3933.y), v3823, mad(f16tof32(v3920.w), v3968, (f16tof32(v3920.y) * 0.886227548f)));
                                            precise float v4003 = ((-0.858085215f * v1707) * v3578);
                                            precise float v4008 = mad(f16tof32((v3933.x >> 16u)), v3823, mad(f16tof32((v3920.w >> 16u)), v3957, v3992));
                                            precise float v4014 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                                            precise float v4020 = ((-0.858085215f * v1705) * v3578);
                                            precise float v4022 = mad(f16tof32(v3933.w), v4003, mad(f16tof32((v3933.y >> 16u)), v3957, v4000));
                                            precise float v4028 = mad(f16tof32((v3933.w >> 16u)), v4014, mad(f16tof32(v3933.z), v4003, mad(f16tof32(v3933.x), v3823, v3995)));
                                            precise float v4031 = mad(f16tof32((v3853.x >> 16u)), v4020, mad(f16tof32((v3933.z >> 16u)), v4003, v4008));
                                            precise float v4032 = ((0.858085215f * v1707) * v1705);
                                            precise float v4044 = (0.785398185f * mad((-0.946175992f * v1711), v3578, -0.315391988f));
                                            precise float v4049 = mad(f16tof32((v3853.z >> 16u)), v4032, mad(f16tof32((v3853.y >> 16u)), v4014, v4031));
                                            precise float v4050 = max(mad(v3882, v3882, mad(v3879, v3879, (v3878 * v3878))), 1.17549435e-38f);
                                            precise float v4051 = rsqrt(v4050);
                                            precise float v4054 = mad(f16tof32((v3853.w >> 16u)), v4014, mad(f16tof32(v3853.w), v4032, mad(f16tof32(v3853.y), v4020, v4022)));
                                            precise float v4070 = mad(f16tof32(v3848.x), v4044, mad(f16tof32(v3853.z), v4032, mad(f16tof32(v3853.x), v4020, v4028)));
                                            precise float v4075 = select((abs(v3973.y) >= v3886), 1.0f, 0.0f);
                                            precise float v4076 = select((abs(v3973.x) >= v3886), 1.0f, 0.0f);
                                            precise float v4078 = select((abs(v3973.z) >= v3886), 1.0f, 0.0f);
                                            precise float v4079 = select((abs(v3973.w) >= v3886), 1.0f, 0.0f);
                                            precise float v4086 = mad((v4078 - v4079), v3972, v4079);
                                            precise float v4093 = frac(mad(v3963, 4.0f, 3.5f));
                                            precise float v4095 = select((v4093 >= 1.0f), 0.99999994f, v4093);
                                            precise float v4098 = (log2((historyScale * max(0.0f, mad(f16tof32((v3848.x >> 16u)), v4044, v4049)))) * 0.5f);
                                            precise float v4099 = mad((v4051 * v3882), v3578, mad((-v1707), (v4051 * v3879), (v3692 * (v4051 * v3878))));
                                            precise float v4105 = max(0.00100000005f, mad((mad(v3972, (v4075 - v4076), v4076) - v4086), v4095, v4086));
                                            precise float v4106 = exp2((log2((historyScale * max(0.0f, mad(f16tof32(v3848.y), v4044, v4054)))) * 0.5f));
                                            precise float v4107 = (v4105 * max(0.0f, v4099));
                                            bool v4109 = (8191u == v3649);
                                            uint v4126;
                                            if (v4109) {
                                                bool v4112 = (0u != v3966);
                                                bool v4113 = (8189u != v3966);
                                                precise float v4118 = select(and(v4113, and(v4112, v840)), (v4107 * v648), asfloat(v3966));
                                                bool v4120 = select(and(v4113, v4112), false, v840);
                                                precise float v4123 = select(v4120, (v4107 * (1.0f - v648)), v4118);
                                                v4126 = asuint(v4123);
                                            } else {
                                                v4126 = v3966;
                                            }
                                            bool v4128 = select(v4109, false, v840);
                                            uint v4129 = select((v4126 == v3649), 0x3f800000u, 0u);
                                            uint v4130 = select(v4128, v4129, v4126);
                                            precise float v4132 = asfloat(v4130);
                                            precise float v4134 = select(v4128, (v4107 * v4132), v4132);
                                            precise float v4136 = select(and(v4128, (8190u == v3649)), v4107, v4134);
                                            precise float v4142 = select(and((0.200000003f > v4136), v840), ((24.9999981f * (v4136 * v4136)) * v4136), v4136);
                                            v4145 = exp2((log2((historyScale * max(0.0f, v4070))) * 0.5f));
                                            v4146 = exp2(v4098);
                                            v4147 = v4106;
                                            v4148 = v4142;
                                        }
                                        precise float v4533, v4534, v4535, v4536;
                                        if (!(0.00999999978f > v4148)) {
                                            v4533 = v4145;
                                            v4534 = v4146;
                                            v4535 = v4147;
                                            v4536 = v4148;
                                        } else {
                                            precise float v4160 = ((-0.858085215f * v1705) * v3578);
                                            precise float v4161 = (-1.02332771f * v1705);
                                            precise float v4162 = (-1.02332771f * v1711);
                                            precise float v4163 = (-1.02332771f * v1707);
                                            precise float v4164 = ((0.858085215f * v1707) * v1705);
                                            precise float v4165 = ((-0.858085215f * v1707) * v3578);
                                            precise float v4166 = (0.785398185f * mad((-0.946175992f * v1711), v3578, -0.315391988f));
                                            precise float v4167 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                                            bool v4169 = (8191u == v3649);
                                            uint v4180 = ((biasWords.x >> 20u) & 12u);
                                            bool v4186 = (v4169 != true);
                                            uint v4190 = 0u;
                                            precise float v4191 = v4145;
                                            precise float v4192 = v4146;
                                            precise float v4193 = v4147;
                                            precise float v4194 = v4148;
                                            precise float v4522, v4523, v4524, v4525;
                                            [loop] while (true) {
                                                uint v4195 = (v4190 >> 2u);
                                                uint v4196 = ((v4190 >> 1u) & 1u);
                                                uint v4197 = (v4190 & 1u);
                                                if (or((v4197 != v3771), or((v4196 != v3770), (v4195 != v3769)))) {
                                                    uint v4208 = uint(max(int(v3783), int(uint(min(int(v3784), int((v4195 + v3775)))))));
                                                    uint v4210 = uint(max(int(v3783), int(uint(min(int(v3784), int((v4196 + v3776)))))));
                                                    uint v4215 = uint(max(int(v3793), int(uint(min(int(v3794), int((v4197 + v3779)))))));
                                                    uint v4220 = min(((((v253.y * v4210) + v4215) + ((v253.y * v4208) * v253.x)) + v3797), 0x07ffffffu);
                                                    float4 v4221 = values11[v4220];
                                                    uint v4223 = asuint(v4221.x);
                                                    uint v4226 = (0x0001ffffu & v4223);
                                                    if (or((1u == ((v4223 >> 29u) & 1u)), (0xffffffffu == v4223))) {
                                                        v4522 = 0.0f;
                                                        v4523 = 0.0f;
                                                        v4524 = 0.0f;
                                                        v4525 = 0.0f;
                                                    } else {
                                                        uint v4254 = (v4226 * 56u);
                                                        uint4 v4256 = records4.Load4((v4254 + v4180));
                                                        uint4 v4263 = records4.Load4(((v4254 + 16u) + v4180));
                                                        uint4 v4279 = records4.Load4(((v4254 + 32u) + v4180));
                                                        uint2 v4286 = records4.Load2(((v4254 + 48u) + v4180));
                                                        precise float v4293 = mad(v3839, mad(((0.5f + float(v4210)) * v283), 2.0f, -1.0f), v3831.y);
                                                        precise float v4294 = mad(v3839, mad(((0.5f + float(v4208)) * v283), 2.0f, -1.0f), v3831.x);
                                                        precise float v4295 = mad(v3831.w, mad(((0.5f + float(v4215)) * v280), 2.0f, -1.0f), v3831.z);
                                                        precise float v4301 = (v4293 - v3579);
                                                        precise float v4302 = (v4294 - v3577);
                                                        precise float v4303 = (v4295 - v3580);
                                                        precise float v4308 = mad(f16tof32((v4256.z >> 16u)), v4161, (f16tof32((v4256.x >> 16u)) * 0.886227548f));
                                                        precise float v4313 = (v4293 - v755);
                                                        precise float v4321 = mad(f16tof32(v4256.z), v4161, mad(f16tof32((v4256.y >> 16u)), v4163, (f16tof32(v4256.x) * 0.886227548f)));
                                                        precise float v4322 = (v4294 - v754);
                                                        precise float v4324 = mad(f16tof32(v4263.y), v4162, mad(f16tof32(v4256.w), v4161, (f16tof32(v4256.y) * 0.886227548f)));
                                                        precise float v4327 = mad(f16tof32((v4263.x >> 16u)), v4162, mad(f16tof32((v4256.w >> 16u)), v4163, v4308));
                                                        precise float v4328 = mad(v4303, v4303, mad(v4302, v4302, (v4301 * v4301)));
                                                        precise float v4338 = rsqrt(v4328);
                                                        precise float v4341 = (v4295 - v751);
                                                        precise float v4343 = mad(f16tof32(v4263.w), v4165, mad(f16tof32((v4263.y >> 16u)), v4163, v4324));
                                                        precise float v4346 = mad(f16tof32((v4279.x >> 16u)), v4160, mad(f16tof32((v4263.z >> 16u)), v4165, v4327));
                                                        precise float v4350 = mad(f16tof32((v4263.w >> 16u)), v4167, mad(f16tof32(v4263.z), v4165, mad(f16tof32(v4263.x), v4162, v4321)));
                                                        precise float v4351 = sqrt(v4328);
                                                        precise float v4357 = (-v4338);
                                                        precise float v4360 = select((v4302 == 0.0f), 0.0f, (v4302 * v4357));
                                                        precise float v4364 = select((v4301 == 0.0f), 0.0f, (v4301 * v4357));
                                                        precise float v4372 = mad(f16tof32((v4279.z >> 16u)), v4164, mad(f16tof32((v4279.y >> 16u)), v4167, v4346));
                                                        precise float v4374 = abs(v4360);
                                                        precise float v4375 = abs(v4364);
                                                        precise float v4379 = min(v4374, v4375);
                                                        precise float v4382 = mad(f16tof32((v4279.w >> 16u)), v4167, mad(f16tof32(v4279.w), v4164, mad(f16tof32(v4279.y), v4160, v4343)));
                                                        precise float v4383 = max(mad(v4341, v4341, mad(v4322, v4322, (v4313 * v4313))), 1.17549435e-38f);
                                                        precise float v4384 = rsqrt(v4383);
                                                        precise float v4387 = mad(f16tof32(v4286.x), v4166, mad(f16tof32(v4279.z), v4164, mad(f16tof32(v4279.x), v4160, v4350)));
                                                        precise float v4395 = select((v4303 == 0.0f), 0.0f, (v4303 * v4338));
                                                        bool v4406 = (-0.0f < v4395);
                                                        precise float v4409 = select((v4379 == 0.0f), 0.0f, (v4379 * (1.0f / (5.42101086e-20f + max(v4374, v4375)))));
                                                        precise float v4412 = (log2((historyScale * max(0.0f, mad(f16tof32((v4286.x >> 16u)), v4166, v4372)))) * 0.5f);
                                                        precise float v4417 = sqrt((1.0f - abs(v4395)));
                                                        precise float v4424 = mad(mad(mad(v4409, -0.0251390971f, 0.0419038832f), v4409, 0.08817707f), v4409, -0.247333735f);
                                                        precise float v4427 = mad((v4384 * v4341), v3578, mad((-v1707), (v4384 * v4322), (v3692 * (v4384 * v4313))));
                                                        precise float v4430 = mad(mad(v4424, v4409, 0.00615720171f), v4409, 0.636226535f);
                                                        precise float v4434 = select((v4374 < v4375), mad((-v4430), v4409, 0.999995947f), mad(v4430, v4409, 4.06758545e-06f));
                                                        precise float v4435 = (-v4434);
                                                        precise float v4436 = mad(v4417, v4435, v4417);
                                                        uint v4444 = select(v4406, asuint(mad(v4435, v4417, 1.0f)), asuint(v4436));
                                                        uint v4445 = select(v4406, asuint((1.0f - v4436)), asuint((v4434 * v4417)));
                                                        precise float v4448 = asfloat((v4444 ^ (0x80000000u & asuint(v4360))));
                                                        precise float v4451 = asfloat((v4445 ^ (0x80000000u & asuint(v4364))));
                                                        precise float v4454 = (v3861.x * mad(4.0f, v4448, (4.0f + float((1u | (10u * (127u & v4223)))))));
                                                        precise float v4455 = frac(mad(v4448, 4.0f, 3.5f));
                                                        precise float v4457 = select((v4455 >= 1.0f), 0.99999994f, v4455);
                                                        float4 v4459 = image12.GatherRed(filter1, float2(v4454, (v3861.y * mad(4.0f, v4451, (4.0f + float((1u | (10u * (v4226 >> 7u)))))))));
                                                        precise float v4470 = select((abs(v4459.y) >= v4351), 1.0f, 0.0f);
                                                        precise float v4471 = select((abs(v4459.x) >= v4351), 1.0f, 0.0f);
                                                        precise float v4477 = select((abs(v4459.z) >= v4351), 1.0f, 0.0f);
                                                        precise float v4478 = select((abs(v4459.w) >= v4351), 1.0f, 0.0f);
                                                        uint v4480 = select((0u == (4u & (v4223 >> 29u))), ((v4223 >> 17u) & 4095u), 8189u);
                                                        precise float v4481 = mad((v4477 - v4478), v4457, v4478);
                                                        precise float v4482 = frac(mad(v4451, 4.0f, 3.5f));
                                                        precise float v4484 = select((v4482 >= 1.0f), 0.99999994f, v4482);
                                                        precise float v4489 = max(0.00100000005f, mad((mad(v4457, (v4470 - v4471), v4471) - v4481), v4484, v4481));
                                                        precise float v4490 = exp2((log2((historyScale * max(0.0f, mad(f16tof32(v4286.y), v4166, v4382)))) * 0.5f));
                                                        precise float v4491 = (v4489 * max(0.0f, v4427));
                                                        uint v4507;
                                                        if (v4186) {
                                                            v4507 = v4480;
                                                        } else {
                                                            bool v4493 = (0u != v4480);
                                                            bool v4494 = (8189u != v4480);
                                                            precise float v4499 = select(and(v4494, and(v4493, v840)), (v4491 * v648), asfloat(v4480));
                                                            bool v4501 = select(and(v4494, v4493), false, v840);
                                                            precise float v4503 = select(v4501, (v4491 * (1.0f - v648)), v4499);
                                                            v4507 = asuint(v4503);
                                                        }
                                                        uint v4509 = select((v4507 == v3649), 0x3f800000u, 0u);
                                                        uint v4510 = select(v4169, v4507, v4509);
                                                        precise float v4511 = asfloat(v4510);
                                                        precise float v4513 = select(v4169, v4511, (v4491 * v4511));
                                                        precise float v4514 = select(and(v4186, and((8190u == v3649), v840)), v4491, v4513);
                                                        precise float v4519 = select((0.200000003f > v4514), ((24.9999981f * (v4514 * v4514)) * v4514), v4514);
                                                        v4522 = exp2((log2((historyScale * max(0.0f, v4387))) * 0.5f));
                                                        v4523 = exp2(v4412);
                                                        v4524 = v4490;
                                                        v4525 = v4519;
                                                    }
                                                } else {
                                                    v4522 = v4191;
                                                    v4523 = v4192;
                                                    v4524 = v4193;
                                                    v4525 = v4194;
                                                }
                                                uint v4526 = (v4190 + 1u);
                                                if (or((v4526 > 7u), (0.00999999978f <= v4525))) {
                                                    break;
                                                }
                                                v4190 = v4526;
                                                v4191 = v4522;
                                                v4192 = v4523;
                                                v4193 = v4524;
                                                v4194 = v4525;
                                            }
                                            v4533 = v4522;
                                            v4534 = v4523;
                                            v4535 = v4524;
                                            v4536 = v4525;
                                        }
                                        precise float v4539 = select(and((0.00999999978f < v4536), v840), 1.0f, 0.0f);
                                        v4545 = (v4539 * v4535);
                                        v4546 = (v4539 * v4534);
                                        v4547 = (v4539 * v4533);
                                    }
                                    precise float v4549 = (v4547 * v4547);
                                    precise float v4550 = (v4546 * v4546);
                                    precise float v4551 = (v4545 * v4545);
                                    precise float v4553 = saturate((19.9999962f * (-0.949999988f + v3772)));
                                    precise float v4669, v4670, v4671;
                                    if (or((0u != v3649), or((!(0.0f < v4553)), or(v834, or(v681, v647))))) {
                                        v4669 = v4549;
                                        v4670 = v4550;
                                        v4671 = v4551;
                                    } else {
                                        precise float v4561 = (-1.02332771f * v1707);
                                        precise float v4562 = (-1.02332771f * v1705);
                                        precise float v4563 = (-1.02332771f * v1711);
                                        float3 v4565 = records2.Load<float3>((1996u + v251));
                                        precise float v4576 = mad(v4565.z, v754, v4565.x);
                                        precise float v4577 = mad(v4565.z, v755, v4565.y);
                                        float4 v4578 = layers13.SampleLevel(filter2, float3(v4576, v4577, 0.0f), 0.0f);
                                        float4 v4583 = layers13.SampleLevel(filter2, float3(v4576, v4577, 1.0f), 0.0f);
                                        float4 v4588 = layers13.SampleLevel(filter2, float3(v4576, v4577, 2.0f), 0.0f);
                                        float4 v4593 = layers13.SampleLevel(filter2, float3(v4576, v4577, 3.0f), 0.0f);
                                        float4 v4598 = layers13.SampleLevel(filter2, float3(v4576, v4577, 4.0f), 0.0f);
                                        float4 v4603 = layers13.SampleLevel(filter2, float3(v4576, v4577, 5.0f), 0.0f);
                                        float4 v4608 = layers13.SampleLevel(filter2, float3(v4576, v4577, 6.0f), 0.0f);
                                        precise float v4625 = ((-0.858085215f * v1707) * v3578);
                                        precise float v4627 = mad(v4588.x, v4563, mad(v4583.x, v4562, mad(0.886227548f, v4578.x, (v4578.w * v4561))));
                                        precise float v4628 = mad(v4588.y, v4563, mad(v4583.w, v4561, mad(v4583.y, v4562, (0.886227548f * v4578.y))));
                                        precise float v4629 = mad(v4588.w, v4561, mad(v4588.z, v4563, mad(v4583.z, v4562, (0.886227548f * v4578.z))));
                                        precise float v4631 = ((-0.858085215f * v1705) * v3578);
                                        precise float v4632 = (0.429042608f * mad(v1707, v1707, (-(v1705 * v1705))));
                                        precise float v4636 = ((0.858085215f * v1707) * v1705);
                                        precise float v4645 = (0.785398185f * mad((-0.946175992f * v1711), v3578, -0.315391988f));
                                        precise float v4646 = mad(v4603.y, v4636, mad(v4598.w, v4632, mad(v4598.y, v4631, mad(v4593.y, v4625, v4628))));
                                        precise float v4647 = mad(v4603.w, v4632, mad(v4603.z, v4636, mad(v4598.z, v4631, mad(v4593.z, v4625, v4629))));
                                        precise float v4648 = mad(v4603.x, v4636, mad(v4598.x, v4631, mad(v4593.w, v4632, mad(v4593.x, v4625, v4627))));
                                        precise float v4664 = mad(mad(v3549, max(0.0f, (historyScale * mad(v4608.y, v4645, v4646))), (-v4550)), v4553, v4550);
                                        precise float v4665 = mad(mad(v3549, max(0.0f, (historyScale * mad(v4608.x, v4645, v4648))), (-v4549)), v4553, v4549);
                                        precise float v4666 = mad(mad(v3549, max(0.0f, (historyScale * mad(v4608.z, v4645, v4647))), (-v4551)), v4553, v4551);
                                        v4669 = v4665;
                                        v4670 = v4664;
                                        v4671 = v4666;
                                    }
                                    precise float v4673 = (0.075990878f * asfloat(v1693));
                                    uint v4683 = 0u;
                                    uint v4684 = 0u;
                                    uint v4685 = asuint((v1789.z + (v1795.w * v3580)));
                                    uint v4686 = asuint((v1789.y + (v1789.w * v3579)));
                                    uint v4687 = asuint((v1789.x + (v1789.w * v3577)));
                                    precise float v4688, v4691, v4694;
                                    [loop] while (true) {
                                        v4688 = asfloat(v4687);
                                        v4691 = asfloat(v4686);
                                        v4694 = asfloat(v4685);
                                        bool v4703 = or((v1881 <= v4684), and((abs(v4694) < 1.0f), and((abs(v4691) < 1.0f), (abs(v4688) < 1.0f))));
                                        if (v4703) {
                                            break;
                                        }
                                        uint v4705 = (v4684 + 1u);
                                        uint v4706 = (v4705 << 4u);
                                        float2 v4711 = records2.Load<float2>((min((v4706 + 1588u), v261) + v251));
                                        precise float v4717 = records2.Load<float>((min((v4706 + 1596u), v261) + v251));
                                        precise float v4722 = records2.Load<float>((min((v4706 + 1600u), v261) + v251));
                                        precise float v4726 = records2.Load<float>((min((v4706 + 1680u), v261) + v251));
                                        uint v4734 = (v4683 + 1u);
                                        if (v4734 < 4096u) {
                                            v4683 = v4734;
                                            v4684 = v4705;
                                            v4685 = asuint(mad(v4726, v3580, v4717));
                                            v4686 = asuint(mad(v4722, v3579, v4711.y));
                                            v4687 = asuint(mad(v4722, v3577, v4711.x));
                                            continue;
                                        }
                                        return;
                                    }
                                    uint v4746 = uint(float(v4684));
                                    precise float v4751 = max(max(asfloat((0x7fffffffu & v4687)), asfloat((0x7fffffffu & v4686))), asfloat((0x7fffffffu & v4685)));
                                    precise float v4752 = max(0.0f, mad(v277, mad(v4691, 0.5f, 0.5f), -0.5f));
                                    precise float v4753 = max(0.0f, mad(v274, mad(v4694, 0.5f, 0.5f), -0.5f));
                                    precise float v4754 = max(0.0f, mad(v277, mad(v4688, 0.5f, 0.5f), -0.5f));
                                    precise float v4757 = frac(v4752);
                                    precise float v4759 = select((v4757 >= 1.0f), 0.99999994f, v4757);
                                    precise float v4761 = frac(v4754);
                                    precise float v4763 = select((v4761 >= 1.0f), 0.99999994f, v4761);
                                    precise float v4765 = frac(v4753);
                                    precise float v4767 = select((v4765 >= 1.0f), 0.99999994f, v4765);
                                    bool v4771 = (v1756 < v4767);
                                    bool v4772 = and((v1755 < v4759), v840);
                                    uint v4773 = select(v4772, 1u, 0u);
                                    bool v4774 = and((v1754 < v4763), v840);
                                    uint v4775 = select(v4774, 1u, 0u);
                                    bool v4776 = and(v4771, v840);
                                    precise float v4777 = select(v4772, 1.0f, 0.0f);
                                    uint v4779 = select(v4776, 1u, 0u);
                                    precise float v4780 = select(v4774, 1.0f, 0.0f);
                                    precise float v4782 = select(v4776, 1.0f, 0.0f);
                                    precise float v4783 = (v4782 - v4767);
                                    precise float v4784 = (v3692 * (v4777 - v4759));
                                    precise float v4785 = (-v1707);
                                    uint v4789 = (1u ^ v4775);
                                    uint v4791 = select(and((0.0f > mad(v4783, v3578, mad((v4780 - v4763), v4785, v4784))), v840), v4789, v4775);
                                    uint v4797 = (1u ^ v4773);
                                    bool v4798 = and((0.0f > mad(v4783, v3578, mad(v4785, (float(v4791) - v4763), v4784))), v840);
                                    uint v4799 = select(v4798, v4775, v4791);
                                    uint v4800 = select(v4798, v4797, v4773);
                                    precise float v4807 = mad(v4783, v3578, mad(v4785, (float(v4799) - v4763), (v3692 * (float(v4800) - v4759))));
                                    bool v4808 = (0.0f > v4807);
                                    bool v4809 = and(v4808, v840);
                                    uint v4810 = select(v4809, v4775, v4799);
                                    uint v4811 = select(v4809, v4773, v4800);
                                    bool v4812 = select(v4771, false, v840);
                                    bool v4813 = select(v4808, v4812, v4776);
                                    uint v4816 = select(v4813, 1u, 0u);
                                    precise float v4817 = select(v4813, 1.0f, 0.0f);
                                    precise float v4823 = mad((v4817 - v4767), v3578, mad(v4785, (float(v4810) - v4763), (v3692 * (float(v4811) - v4759))));
                                    bool v4825 = and((0.0f > v4823), v840);
                                    uint v4826 = select(v4825, v4797, v4811);
                                    uint v4827 = select(v4825, v4789, v4810);
                                    uint v4828 = select(v4825, v4779, v4816);
                                    uint v4829 = (1u ^ v4779);
                                    precise float v4838 = mad((float(v4828) - v4767), v3578, mad(v4785, (float(v4827) - v4763), (v3692 * (float(v4826) - v4759))));
                                    bool v4840 = and((0.0f > v4838), v840);
                                    uint v4841 = select(v4840, v4773, v4826);
                                    uint v4842 = select(v4840, v4789, v4827);
                                    uint v4843 = select(v4840, v4829, v4828);
                                    precise float v4852 = mad((float(v4843) - v4767), v3578, mad(v4785, (float(int(v4842)) - v4763), (v3692 * (float(v4841) - v4759))));
                                    bool v4854 = and((0.0f > v4852), v840);
                                    uint v4855 = select(v4854, v4775, v4842);
                                    uint v4856 = select(v4854, v4797, v4841);
                                    uint v4857 = select(v4854, v4829, v4843);
                                    precise float v4858 = select(and((v1881 == v4746), v840), v4751, 0.0f);
                                    precise float v5377, v5378, v5379, v5380;
                                    if (!(1.0f > v4858)) {
                                        v5377 = 0.0f;
                                        v5378 = 0.0f;
                                        v5379 = 0.0f;
                                        v5380 = 0.0f;
                                    } else {
                                        uint v4861 = uint(int(floor(v4754)));
                                        uint v4862 = uint(int(floor(v4752)));
                                        uint v4863 = (v253.x + 0xffffffffu);
                                        uint v4864 = uint(int(floor(v4753)));
                                        uint v4868 = (v253.y + 0xffffffffu);
                                        uint v4870 = uint(min(int(0u), int(v4863)));
                                        uint v4871 = uint(max(int(0u), int(v4863)));
                                        uint v4873 = uint(max(int(v4870), int(uint(min(int(v4871), int((v4855 + v4861)))))));
                                        uint v4875 = uint(max(int(v4870), int(uint(min(int(v4871), int((v4856 + v4862)))))));
                                        uint v4879 = uint(min(int(0u), int(v4868)));
                                        uint v4880 = uint(max(int(0u), int(v4868)));
                                        uint v4882 = uint(max(int(v4879), int(uint(min(int(v4880), int((v4857 + v4864)))))));
                                        uint v4883 = (((v253.x * v253.x) * v253.y) * v4746);
                                        uint v4888 = min(((((v253.y * v4875) + v4882) + ((v253.y * v4873) * v253.x)) + v4883), 0x07ffffffu);
                                        float4 v4889 = values14[v4888];
                                        uint v4891 = asuint(v4889.x);
                                        float4 v4892 = values15[v4888];
                                        uint v4895 = ((v4891 >> 29u) & 1u);
                                        precise float v4900 = select((0.0f < v4892.x), 1.0f, 0.0f);
                                        precise float v4903 = select(and((0u == v4895), (1.0f > v4892.x)), 1.0f, 0.0f);
                                        precise float v5105, v5106, v5107;
                                        uint v4906 = (v4746 << 4u);
                                        float4 v4922 = records2.Load<float4>((min((1428u + v4906), v261) + v251));
                                        precise float v4930 = records2.Load<float>((min((1520u + v4906), v261) + v251));
                                        float2 v4934 = records2.Load<float2>((1748u + v251));
                                        if (or((1u == v4895), (0xffffffffu == v4891))) {
                                            v5105 = v4903;
                                            v5106 = 0.0f;
                                            v5107 = 0.0f;
                                        } else {
                                            precise float v4937 = mad(v4922.w, mad(((0.5f + float(v4875)) * v283), 2.0f, -1.0f), v4922.y);
                                            precise float v4939 = mad(v4922.w, mad(((0.5f + float(v4873)) * v283), 2.0f, -1.0f), v4922.x);
                                            precise float v4940 = (v4937 - v3579);
                                            precise float v4941 = mad(v4930, mad(((0.5f + float(v4882)) * v280), 2.0f, -1.0f), v4922.z);
                                            precise float v4942 = (v4939 - v3577);
                                            precise float v4943 = (v4937 - v755);
                                            precise float v4944 = (v4939 - v754);
                                            precise float v4946 = (v4941 - v3580);
                                            precise float v4947 = (v4941 - v751);
                                            precise float v4949 = mad(v4946, v4946, mad(v4942, v4942, (v4940 * v4940)));
                                            precise float v4950 = rsqrt(v4949);
                                            precise float v4951 = sqrt(v4949);
                                            precise float v4952 = (-v4950);
                                            precise float v4955 = select((v4940 == 0.0f), 0.0f, (v4940 * v4952));
                                            precise float v4959 = select((v4942 == 0.0f), 0.0f, (v4942 * v4952));
                                            precise float v4963 = select((v4946 == 0.0f), 0.0f, (v4946 * v4950));
                                            precise float v4964 = abs(v4959);
                                            precise float v4965 = abs(v4955);
                                            precise float v4967 = min(v4964, v4965);
                                            precise float v4975 = select((v4967 == 0.0f), 0.0f, (v4967 * (1.0f / (5.42101086e-20f + max(v4964, v4965)))));
                                            precise float v4978 = mad(mad(mad(v4975, -0.0251390971f, 0.0419038832f), v4975, 0.08817707f), v4975, -0.247333735f);
                                            precise float v4982 = mad(mad(v4978, v4975, 0.00615720171f), v4975, 0.636226535f);
                                            precise float v4983 = sqrt((1.0f - abs(v4963)));
                                            precise float v4993 = select(and((v4964 < v4965), v840), mad((-v4982), v4975, 0.999995947f), mad(v4982, v4975, 4.06758545e-06f));
                                            precise float v4994 = (-v4993);
                                            precise float v4995 = mad(v4983, v4994, v4983);
                                            bool v5007 = and((-0.0f < v4963), v840);
                                            uint v5008 = select(v5007, asuint(mad(v4994, v4983, 1.0f)), asuint(v4995));
                                            uint v5009 = select(v5007, asuint((1.0f - v4995)), asuint((v4993 * v4983)));
                                            uint v5016 = select(and((0u == (4u & (v4891 >> 29u))), v840), ((v4891 >> 17u) & 4095u), 8189u);
                                            precise float v5017 = asfloat((v5008 ^ (0x80000000u & asuint(v4959))));
                                            precise float v5019 = asfloat((v5009 ^ (0x80000000u & asuint(v4955))));
                                            precise float v5021 = (v4934.x * mad(4.0f, v5017, (4.0f + float((1u | (10u * (127u & v4891)))))));
                                            precise float v5022 = (v4934.y * mad(4.0f, v5019, (4.0f + float((1u | (10u * ((v4891 >> 7u) & 1023u)))))));
                                            float4 v5025 = image17.GatherRed(filter1, float2(v5021, v5022));
                                            precise float v5032 = max(mad(v4947, v4947, mad(v4944, v4944, (v4943 * v4943))), 1.17549435e-38f);
                                            precise float v5033 = rsqrt(v5032);
                                            precise float v5047 = frac(mad(v5017, 4.0f, 3.5f));
                                            precise float v5049 = select((v5047 >= 1.0f), 0.99999994f, v5047);
                                            precise float v5050 = select((abs(v5025.y) >= v4951), 1.0f, 0.0f);
                                            precise float v5051 = select((abs(v5025.x) >= v4951), 1.0f, 0.0f);
                                            precise float v5053 = select((abs(v5025.z) >= v4951), 1.0f, 0.0f);
                                            precise float v5054 = select((abs(v5025.w) >= v4951), 1.0f, 0.0f);
                                            precise float v5057 = mad((v5053 - v5054), v5049, v5054);
                                            precise float v5059 = frac(mad(v5019, 4.0f, 3.5f));
                                            precise float v5061 = select((v5059 >= 1.0f), 0.99999994f, v5059);
                                            precise float v5063 = mad((v5033 * v4947), v3578, mad(v4785, (v5033 * v4944), (v3692 * (v5033 * v4943))));
                                            precise float v5066 = max(0.00100000005f, mad((mad(v5049, (v5050 - v5051), v5051) - v5057), v5061, v5057));
                                            precise float v5067 = (v5066 * max(0.0f, v5063));
                                            bool v5068 = (8191u == v3649);
                                            uint v5085;
                                            if (v5068) {
                                                bool v5071 = (0u != v5016);
                                                bool v5072 = (8189u != v5016);
                                                precise float v5077 = select(and(v5072, and(v5071, v840)), (v5067 * v648), asfloat(v5016));
                                                bool v5079 = select(and(v5072, v5071), false, v840);
                                                precise float v5082 = select(v5079, (v5067 * (1.0f - v648)), v5077);
                                                v5085 = asuint(v5082);
                                            } else {
                                                v5085 = v5016;
                                            }
                                            bool v5087 = select(v5068, false, v840);
                                            uint v5088 = select((v5085 == v3649), 0x3f800000u, 0u);
                                            uint v5089 = select(v5087, v5088, v5085);
                                            precise float v5091 = asfloat(v5089);
                                            precise float v5093 = select(v5087, (v5067 * v5091), v5091);
                                            precise float v5095 = select(and(v5087, (8190u == v3649)), v5067, v5093);
                                            precise float v5101 = select(and((0.200000003f > v5095), v840), ((24.9999981f * (v5095 * v5095)) * v5095), v5095);
                                            v5105 = (v5101 * v4903);
                                            v5106 = v5101;
                                            v5107 = v4900;
                                        }
                                        precise float v5366, v5367, v5368, v5369;
                                        if (!(0.00999999978f > v5106)) {
                                            v5366 = v4900;
                                            v5367 = v5105;
                                            v5368 = v5106;
                                            v5369 = v5107;
                                        } else {
                                            bool v5111 = (8191u == v3649);
                                            bool v5121 = (v5111 != true);
                                            uint v5125 = 0u;
                                            precise float v5126 = v4900;
                                            precise float v5127 = v5105;
                                            precise float v5128 = v5106;
                                            precise float v5129 = v5107;
                                            precise float v5355, v5356, v5357, v5358;
                                            [loop] while (true) {
                                                uint v5130 = (v5125 >> 2u);
                                                uint v5131 = ((v5125 >> 1u) & 1u);
                                                uint v5132 = (v5125 & 1u);
                                                if (or((v5132 != v4857), or((v5131 != v4856), (v5130 != v4855)))) {
                                                    uint v5143 = uint(max(int(v4870), int(uint(min(int(v4871), int((v5130 + v4861)))))));
                                                    uint v5145 = uint(max(int(v4870), int(uint(min(int(v4871), int((v5131 + v4862)))))));
                                                    uint v5150 = uint(max(int(v4879), int(uint(min(int(v4880), int((v5132 + v4864)))))));
                                                    uint v5155 = min(((((v253.y * v5145) + v5150) + ((v253.y * v5143) * v253.x)) + v4883), 0x07ffffffu);
                                                    float4 v5156 = values14[v5155];
                                                    uint v5158 = asuint(v5156.x);
                                                    float4 v5159 = values15[v5155];
                                                    uint v5162 = ((v5158 >> 29u) & 1u);
                                                    precise float v5167 = select((0.0f < v5159.x), 1.0f, 0.0f);
                                                    precise float v5170 = select(and((0u == v5162), (1.0f > v5159.x)), 1.0f, 0.0f);
                                                    if (or((1u == v5162), (0xffffffffu == v5158))) {
                                                        v5355 = v5167;
                                                        v5356 = v5170;
                                                        v5357 = 0.0f;
                                                        v5358 = 0.0f;
                                                    } else {
                                                        precise float v5197 = mad(v4922.w, mad(((0.5f + float(v5145)) * v283), 2.0f, -1.0f), v4922.y);
                                                        precise float v5198 = mad(v4922.w, mad(((0.5f + float(v5143)) * v283), 2.0f, -1.0f), v4922.x);
                                                        precise float v5199 = mad(v4930, mad(((0.5f + float(v5150)) * v280), 2.0f, -1.0f), v4922.z);
                                                        precise float v5200 = (v5197 - v3579);
                                                        precise float v5201 = (v5198 - v3577);
                                                        precise float v5202 = (v5199 - v3580);
                                                        precise float v5203 = (v5197 - v755);
                                                        precise float v5204 = (v5198 - v754);
                                                        precise float v5206 = (v5199 - v751);
                                                        precise float v5208 = mad(v5202, v5202, mad(v5201, v5201, (v5200 * v5200)));
                                                        precise float v5209 = rsqrt(v5208);
                                                        precise float v5210 = sqrt(v5208);
                                                        precise float v5211 = (-v5209);
                                                        precise float v5214 = select((v5200 == 0.0f), 0.0f, (v5200 * v5211));
                                                        precise float v5218 = select((v5201 == 0.0f), 0.0f, (v5201 * v5211));
                                                        precise float v5222 = select((v5202 == 0.0f), 0.0f, (v5202 * v5209));
                                                        precise float v5223 = abs(v5218);
                                                        precise float v5224 = abs(v5214);
                                                        precise float v5226 = min(v5223, v5224);
                                                        precise float v5231 = select((v5226 == 0.0f), 0.0f, (v5226 * (1.0f / (5.42101086e-20f + max(v5223, v5224)))));
                                                        precise float v5237 = mad(mad(mad(v5231, -0.0251390971f, 0.0419038832f), v5231, 0.08817707f), v5231, -0.247333735f);
                                                        precise float v5241 = mad(mad(v5237, v5231, 0.00615720171f), v5231, 0.636226535f);
                                                        precise float v5242 = sqrt((1.0f - abs(v5222)));
                                                        bool v5250 = (-0.0f < v5222);
                                                        precise float v5251 = select((v5223 < v5224), mad((-v5241), v5231, 0.999995947f), mad(v5241, v5231, 4.06758545e-06f));
                                                        precise float v5252 = (-v5251);
                                                        precise float v5253 = mad(v5242, v5252, v5242);
                                                        uint v5265 = select(v5250, asuint(mad(v5252, v5242, 1.0f)), asuint(v5253));
                                                        uint v5266 = select(v5250, asuint((1.0f - v5253)), asuint((v5251 * v5242)));
                                                        precise float v5271 = asfloat((v5265 ^ (0x80000000u & asuint(v5218))));
                                                        precise float v5273 = asfloat((v5266 ^ (0x80000000u & asuint(v5214))));
                                                        precise float v5275 = (v4934.x * mad(4.0f, v5271, (4.0f + float((1u | (10u * (127u & v5158)))))));
                                                        precise float v5276 = (v4934.y * mad(4.0f, v5273, (4.0f + float((1u | (10u * ((v5158 >> 7u) & 1023u)))))));
                                                        float4 v5279 = image17.GatherRed(filter1, float2(v5275, v5276));
                                                        precise float v5286 = max(mad(v5206, v5206, mad(v5204, v5204, (v5203 * v5203))), 1.17549435e-38f);
                                                        precise float v5287 = rsqrt(v5286);
                                                        precise float v5301 = frac(mad(v5271, 4.0f, 3.5f));
                                                        precise float v5303 = select((v5301 >= 1.0f), 0.99999994f, v5301);
                                                        precise float v5305 = select((abs(v5279.y) >= v5210), 1.0f, 0.0f);
                                                        precise float v5306 = select((abs(v5279.x) >= v5210), 1.0f, 0.0f);
                                                        precise float v5308 = select((abs(v5279.z) >= v5210), 1.0f, 0.0f);
                                                        precise float v5309 = select((abs(v5279.w) >= v5210), 1.0f, 0.0f);
                                                        uint v5311 = select((0u == (4u & (v5158 >> 29u))), ((v5158 >> 17u) & 4095u), 8189u);
                                                        precise float v5313 = mad((v5308 - v5309), v5303, v5309);
                                                        precise float v5315 = frac(mad(v5273, 4.0f, 3.5f));
                                                        precise float v5317 = select((v5315 >= 1.0f), 0.99999994f, v5315);
                                                        precise float v5319 = mad((v5287 * v5206), v3578, mad(v4785, (v5287 * v5204), (v3692 * (v5287 * v5203))));
                                                        precise float v5322 = max(0.00100000005f, mad((mad(v5303, (v5305 - v5306), v5306) - v5313), v5317, v5313));
                                                        precise float v5323 = (v5322 * max(0.0f, v5319));
                                                        uint v5339;
                                                        if (v5121) {
                                                            v5339 = v5311;
                                                        } else {
                                                            bool v5325 = (0u != v5311);
                                                            bool v5326 = (8189u != v5311);
                                                            precise float v5331 = select(and(v5326, and(v5325, v840)), (v5323 * v648), asfloat(v5311));
                                                            bool v5333 = select(and(v5326, v5325), false, v840);
                                                            precise float v5335 = select(v5333, (v5323 * (1.0f - v648)), v5331);
                                                            v5339 = asuint(v5335);
                                                        }
                                                        uint v5341 = select((v5339 == v3649), 0x3f800000u, 0u);
                                                        uint v5342 = select(v5111, v5339, v5341);
                                                        precise float v5343 = asfloat(v5342);
                                                        precise float v5345 = select(v5111, v5343, (v5323 * v5343));
                                                        precise float v5346 = select(and(v5121, and((8190u == v3649), v840)), v5323, v5345);
                                                        precise float v5351 = select((0.200000003f > v5346), ((24.9999981f * (v5346 * v5346)) * v5346), v5346);
                                                        v5355 = v5167;
                                                        v5356 = (v5351 * v5170);
                                                        v5357 = v5351;
                                                        v5358 = v5167;
                                                    }
                                                } else {
                                                    v5355 = v5126;
                                                    v5356 = v5127;
                                                    v5357 = v5128;
                                                    v5358 = v5129;
                                                }
                                                uint v5359 = (v5125 + 1u);
                                                if (or((v5359 > 7u), (0.00999999978f <= v5357))) {
                                                    break;
                                                }
                                                v5125 = v5359;
                                                v5126 = v5355;
                                                v5127 = v5356;
                                                v5128 = v5357;
                                                v5129 = v5358;
                                            }
                                            v5366 = v5355;
                                            v5367 = v5356;
                                            v5368 = v5357;
                                            v5369 = v5358;
                                        }
                                        precise float v5371 = select((0.00999999978f < v5367), 1.0f, 0.0f);
                                        precise float v5374 = select((0.00999999978f < v5368), 1.0f, 0.0f);
                                        v5377 = v5371;
                                        v5378 = v5366;
                                        v5379 = v5374;
                                        v5380 = (v5371 * v5369);
                                    }
                                    precise float v5382 = select((0.0f == v5379), v5378, v5380);
                                    bool v5383 = (0.0f == v5377);
                                    precise float v5384 = select(v5383, 0.0f, v5382);
                                    precise float v5391 = select((8189u != v3649), 1.0f, 0.0f);
                                    precise float v5394 = select(and((1.0f < v4858), v5383), ((v3549 * v5391) * saturate((19.9999962f * (-0.949999988f + v4858)))), v5384);
                                    v5398 = ((v4673 * v4671) + v3564);
                                    v5399 = mad(v4673, v4670, v3563);
                                    v5400 = mad(v4673, v4669, v3562);
                                    v5401 = v5394;
                                }
                            }
                            uint v5405 = (biasWords.x & 12u);
                            float2 v5407 = params1.Load<float2>((1772u + v5405));
                            precise float v5411 = params1.Load<float>((1744u + v5405));
                            float3 v5414 = params1.Load<float3>((1756u + v5405));
                            float3 v5419 = records2.Load<float3>((1944u + v251));
                            precise float v5423 = mad(v5414.y, v763, v5407.x);
                            precise float v5425 = mad(v5414.z, v768, v5407.y);
                            precise float v5426 = (1.0f / v5419.z);
                            uint v5427 = asuint(v5426);
                            float4 v5429 = image34.SampleLevel(filter2, float2(v5423, v5425), 0.0f);
                            float4 v5431 = image43.SampleLevel(filter2, float2(v5423, v5425), 0.0f);
                            float4 v5435 = records2.Load<float4>((1960u + v251));
                            float4 v5441 = records2.Load<float4>((1976u + v251));
                            uint v5451 = select(and(isinf(v5426), v840), (0x7fffffffu & v5427), v5427);
                            precise float v5453 = mad(v5419.x, sqrt(mad(v751, v751, mad(v754, v754, (v755 * v755)))), v5419.y);
                            precise float v5457 = max(0.0f, ((1.0f - v648) - saturate(v5453)));
                            precise float v5463 = mad((v5441.x - v5435.y), v5457, v5435.y);
                            precise float v5464 = mad((v5441.y - v5435.z), v5457, v5435.z);
                            precise float v5465 = mad((v5435.w - v5435.x), v5457, v5435.x);
                            precise float v5467 = mad((-v5419.z), v5431.x, (mad((-(v5414.x - v5411)), v5429.x, (v757 - v5411)) - v5441.w));
                            precise float v5474 = select((v5467 == 0.0f), 0.0f, (asfloat(v5451) * v5467));
                            precise float v5475 = saturate(v5474);
                            precise float v5479 = (1.0f - v3565);
                            precise float v5480 = mad((1.0f - v5465), v5475, (-1.0f + v5465));
                            precise float v5483 = saturate((v5431.x * v5441.z));
                            precise float v5489 = mad(mad((1.0f - v5464), v5475, (-1.0f + v5464)), v5483, 1.0f);
                            precise float v5490 = mad(mad((1.0f - v5463), v5475, (-1.0f + v5463)), v5483, 1.0f);
                            precise float v5491 = mad(v5480, v5483, 1.0f);
                            v5503 = ((v2911 * v3565) * v5489);
                            v5504 = ((v2906 * v3565) * v5491);
                            v5505 = ((v2843 * v3565) * v5490);
                            v5506 = v5483;
                            v5507 = asuint(v5480);
                            v5508 = ((v5398 * v5479) * v5489);
                            v5509 = ((v5399 * v5479) * v5490);
                            v5510 = v5489;
                            v5511 = ((v5400 * v5479) * v5491);
                            v5512 = v5490;
                            v5513 = v5491;
                            v5514 = v5401;
                        }
                        uint v9142, v9143, v9145, v9146, v9147, v9148;
                        precise float v9144, v9149, v9150, v9151;
                        if ((v733 & 1u) == 0u) {
                            v9142 = v1694;
                            v9143 = v1695;
                            v9144 = v5506;
                            v9145 = v5507;
                            v9146 = v1696;
                            v9147 = v1697;
                            v9148 = v1698;
                            v9149 = v5508;
                            v9150 = v5509;
                            v9151 = v5511;
                        } else {
                            float3 v5519 = records2.Load<float3>((1756u + v251));
                            float3 v5524 = records2.Load<float3>((1784u + v251));
                            precise float v5528 = (v754 - v5519.x);
                            precise float v5530 = (v755 - v5519.y);
                            precise float v5532 = (v751 - v5519.z);
                            precise float v5540 = max(asfloat((0x7fffffffu & asuint(v5528))), asfloat((0x7fffffffu & asuint(v5530))));
                            uint v5545 = uint(log2((v5524.z * max(v5540, asfloat((0x7fffffffu & asuint(v5532)))))));
                            precise float v5550 = ((0.03125f * v5524.x) * float((1u << (v5545 & 31u))));
                            uint v5584;
                            if (6u <= v5545) {
                                v5584 = 0xffffffffu;
                            } else {
                                precise float v5553 = (1.0f / v5550);
                                precise float v5556 = select((v5528 == 0.0f), 0.0f, (v5528 * v5553));
                                precise float v5559 = select((v5530 == 0.0f), 0.0f, (v5530 * v5553));
                                precise float v5562 = select((v5532 == 0.0f), 0.0f, (v5532 * v5553));
                                uint v5567 = records2.Load((1772u + v251));
                                precise float v5569 = float(int(v5567));
                                uint v5579 = ((((v5567 * v5545) + uint((v5569 * mad(v5556, 0.5f, 0.5f)))) * v5567) + uint((v5569 * mad(v5559, 0.5f, 0.5f))));
                                v5584 = ((v5579 * v5567) + uint((v5569 * mad(v5562, 0.5f, 0.5f))));
                            }
                            uint v5601, v5602;
                            if (0xffffffffu == v5584) {
                                v5601 = 1u;
                                v5602 = 0u;
                            } else {
                                float4 v5589 = values10[min((v5584 << 3u), 0x07ffffffu)];
                                uint v5591 = asuint(v5589.x);
                                uint v5597 = select(or((1u == ((v5591 >> 7u) & 1u)), v1702), 1u, 0u);
                                uint v5598 = select((0u != (0xffffff7fu & v5591)), 1u, 0u);
                                v5601 = v5597;
                                v5602 = v5598;
                            }
                            bool v5603 = (0u != v5601);
                            precise float v6139, v6140, v6141, v6142;
                            if (v5603) {
                                bool v5607 = (!(0.0f < asfloat(v1696)));
                                uint v5625;
                                if (v5607) {
                                    v5625 = 0u;
                                } else {
                                    float3 v5614 = params3.Load<float3>((272u + ((biasWords.x >> 4u) & 12u)));
                                    uint v5622 = select((0.0f < mad(v5614.z, v1711, mad(v5614.x, v1707, (v5614.y * v1705)))), 0xffffffffu, 0u);
                                    v5625 = v5622;
                                }
                                bool v5627 = and((0xffffffffu == v5625), v840);
                                precise float v5628 = select(v5627, v5514, v3553);
                                float4 v5629 = constants1[33u];
                                float4 v5634 = constants1[34u];
                                float4 v5639 = constants1[35u];
                                float2 v5648 = records2.Load<float2>((580u + v251));
                                precise float v5657 = (v5629.w + mad(v5629.z, v751, mad(v5629.y, v755, (v5629.x * v754))));
                                precise float v5658 = (v5634.w + mad(v5634.z, v751, mad(v5634.y, v755, (v5634.x * v754))));
                                precise float v5660 = mad(v5657, 2.0f, -1.0f);
                                precise float v5662 = mad(v5658, 2.0f, -1.0f);
                                precise float v5684, v5685, v5686, v5687;
                                if (or((abs(v5662) > 1.0f), (abs(v5660) > 1.0f))) {
                                    v5684 = 1.0f;
                                    v5685 = 0.0f;
                                    v5686 = 0.0f;
                                    v5687 = 0.0f;
                                } else {
                                    float4 v5672 = image20.SampleLevel(filter2, float2(v5657, v5658), 1.0f);
                                    precise float v5678 = max(asfloat((0x7fffffffu & asuint(v5660))), asfloat((0x7fffffffu & asuint(v5662))));
                                    v5684 = saturate((10.0f * (-0.899999976f + v5678)));
                                    v5685 = v5672.x;
                                    v5686 = v5672.y;
                                    v5687 = v5672.z;
                                }
                                precise float v5689 = mad(v5686, (v5639.w + mad(v5639.z, v751, mad(v5639.y, v755, (v5639.x * v754)))), (-v5685));
                                uint4 v5694 = asuint(constants1[3u]);
                                precise float v5697 = saturate((exp2((-1.44269502f * min(v5687, max(0.0f, v5689)))) + v5648.y));
                                precise float v6111, v6112, v6113, v6114;
                                if (v5694.w == 0u) {
                                    v6111 = v5628;
                                    v6112 = 1.0f;
                                    v6113 = 1.0f;
                                    v6114 = 1.0f;
                                } else {
                                    uint v5704 = (biasWords.x & 12u);
                                    uint v5706 = params1.Load((1804u + v5704));
                                    if (and(or((((v733 >> 28u) & 1u) == 1u), ((v5706 & 32u) == 0u)), v840)) {
                                        v6111 = v5628;
                                        v6112 = 1.0f;
                                        v6113 = 1.0f;
                                        v6114 = 1.0f;
                                    } else {
                                        uint v5718 = select(v5627, (v1690 ^ 0x80000000u), v1690);
                                        uint v5720 = select(v5627, (v1692 ^ 0x80000000u), v1692);
                                        precise float v5722 = sqrt(mad(v751, v751, mad(v754, v754, (v755 * v755))));
                                        uint v5724 = select(v5627, (v1691 ^ 0x80000000u), v1691);
                                        float4 v5726 = constants1[23u];
                                        float3 v5733 = params3.Load<float3>((272u + ((biasWords.x >> 4u) & 12u)));
                                        precise float v5739 = (v240.w * saturate((0.25f * v5722)));
                                        precise float v5748 = mad((-v5733.z), v5739, mad(v5739, asfloat(v5718), v751));
                                        precise float v5750 = mad((-v5733.y), v5739, mad(v5739, asfloat(v5720), v755));
                                        precise float v5752 = mad((-v5733.x), v5739, mad(v5739, asfloat(v5724), v754));
                                        uint v5788, v5789;
                                        if (v5607) {
                                            v5788 = 0u;
                                            v5789 = 0u;
                                        } else {
                                            uint v5760 = params5.Load((12u + ((biasWords.x >> 8u) & 12u)));
                                            uint v5766 = descriptors.Load((v738 + 24u));
                                            bool v5768 = (int(v5766) < int(0u));
                                            uint v5770 = select(v5768, 0x0009423fu, (v5766 & 0x0fffffffu));
                                            uint v5777 = select(v5768, (v5766 << 4u), ((v5766 >> 26u) & 12u));
                                            uint v5780 = rawView(min(v5770, 0x000f423fu)).Load(min(((((v5760 >> 16u) << 5u) | 24u) + v5777), 0x7fffffc0u));
                                            uint v5785 = select(((v5780 & 0x00300000u) == 0x00200000u), 1u, 0u);
                                            v5788 = v5785;
                                            v5789 = ((v5780 >> 20u) & 1u);
                                        }
                                        precise float v5792 = (0.5f - (v5726.z * 0.5f));
                                        float4 v5793 = constants1[0u];
                                        float4 v5797 = constants1[1u];
                                        float4 v5801 = constants1[2u];
                                        float4 v5805 = constants1[9u];
                                        float4 v5809 = constants1[10u];
                                        float4 v5813 = constants1[11u];
                                        float4 v5817 = constants1[12u];
                                        float4 v5821 = constants1[13u];
                                        float4 v5825 = constants1[14u];
                                        float4 v5829 = constants1[15u];
                                        float4 v5833 = constants1[16u];
                                        precise float v5843 = mad(v5801.x, v5748, mad(v5797.x, v5750, (v5793.x * v5752)));
                                        precise float v5844 = mad(v5801.y, v5748, mad(v5797.y, v5750, (v5793.y * v5752)));
                                        precise float v5845 = mad(v5801.z, v5748, mad(v5797.z, v5750, (v5793.z * v5752)));
                                        precise float v5846 = mad(v5805.x, v5843, v5821.x);
                                        precise float v5847 = mad(v5805.y, v5844, v5821.y);
                                        precise float v5851 = max(abs(v5846), abs(v5847));
                                        uint v5861;
                                        if (!(v5851 < v5792)) {
                                            v5861 = 8u;
                                        } else {
                                            uint v5855 = params1.Load((1324u + v5704));
                                            uint v5858 = select((v5855 == 0x3f800000u), 9u, 8u);
                                            v5861 = v5858;
                                        }
                                        precise float v5863 = mad(v5809.x, v5843, v5825.x);
                                        precise float v5864 = mad(v5809.y, v5844, v5825.y);
                                        uint4 v5865 = asuint(constants1[40u]);
                                        precise float v5870 = mad(v5813.x, v5843, v5829.x);
                                        precise float v5871 = mad(v5813.y, v5844, v5829.y);
                                        precise float v5872 = mad(v5817.y, v5844, v5833.y);
                                        precise float v5875 = max(abs(v5863), abs(v5864));
                                        uint v5880 = select(and((v5875 < v5792), v840), (2u | v5861), v5861);
                                        precise float v5881 = mad(v5817.x, v5843, v5833.x);
                                        precise float v5884 = max(abs(v5870), abs(v5871));
                                        uint v5893 = select(and((v5884 < v5792), v840), (4u | v5880), v5880);
                                        uint v5946;
                                        if (v5865.w == 0u) {
                                            v5946 = v5893;
                                        } else {
                                            float4 v5895 = constants1[37u];
                                            float4 v5900 = constants1[38u];
                                            float4 v5905 = constants1[39u];
                                            precise float v5920 = (asfloat(v5865.x) + mad(v5905.x, v5748, mad(v5900.x, v5750, (v5895.x * v5752))));
                                            precise float v5922 = (asfloat(v5865.z) + mad(v5905.z, v5748, mad(v5900.z, v5750, (v5895.z * v5752))));
                                            precise float v5924 = (asfloat(v5865.w) + mad(v5905.w, v5748, mad(v5900.w, v5750, (v5895.w * v5752))));
                                            uint v5940;
                                            if (!(abs(v5920) < v5924)) {
                                                v5940 = 0u;
                                            } else {
                                                precise float v5933 = (asfloat(v5865.y) + mad(v5905.y, v5748, mad(v5900.y, v5750, (v5895.y * v5752))));
                                                uint v5937 = select(and((abs(v5933) < v5924), (0.0f <= v5922)), 0xffffffffu, 0u);
                                                v5940 = v5937;
                                            }
                                            uint v5943 = select(and((0xffffffffu == v5940), v840), v5893, 8u);
                                            v5946 = v5943;
                                        }
                                        uint v5947 = uint(firstbitlow(v5946));
                                        bool v5950 = (3u == v5947);
                                        bool v5952 = and((1u == v5947), v840);
                                        precise float v5953 = select(v5952, v5864, v5847);
                                        precise float v5954 = select(v5952, v5863, v5846);
                                        precise float v5955 = float(int(v5947));
                                        precise float v5956 = select(v5952, mad(v5809.z, v5845, v5825.z), mad(v5805.z, v5845, v5821.z));
                                        bool v5959 = and((2u == v5947), v840);
                                        precise float v5960 = select(v5959, v5871, v5953);
                                        precise float v5961 = select(v5959, v5870, v5954);
                                        precise float v5963 = select(v5959, mad(v5813.z, v5845, v5829.z), v5956);
                                        bool v5964 = and(v5950, v840);
                                        precise float v5965 = select(v5964, v5872, v5960);
                                        precise float v5966 = select(v5964, v5881, v5961);
                                        precise float v5967 = select(v5964, mad(v5817.z, v5845, v5833.z), v5963);
                                        precise float v5969 = (0.5f + v5966);
                                        precise float v5970 = (0.25f * ((0.5f + v5955) + v5965));
                                        precise float v5973 = select(v5952, v5875, v5851);
                                        precise float v5974 = select(v5959, v5884, v5973);
                                        precise float v5975 = select(v5964, max(abs(v5881), abs(v5872)), v5974);
                                        precise float v5980 = mad(v5733.z, v1711, mad(v5733.x, v1707, (v5733.y * v1705)));
                                        uint4 v5981 = asuint(constants1[17u]);
                                        uint4 v5986 = asuint(constants1[18u]);
                                        uint4 v5991 = asuint(constants1[19u]);
                                        uint v5996 = select(v5952, v5986.y, v5986.x);
                                        uint v5997 = select(v5952, v5981.y, v5981.x);
                                        uint v5998 = select(v5952, v5991.y, v5991.x);
                                        uint v5999 = select(v5959, v5986.z, v5996);
                                        uint v6000 = select(v5959, v5981.z, v5997);
                                        uint v6001 = select(v5959, v5991.z, v5998);
                                        uint v6002 = select(v5964, v5986.w, v5999);
                                        uint v6003 = select(v5964, v5981.w, v6000);
                                        uint v6004 = select(v5964, v5991.w, v6001);
                                        bool v6005 = select(v834, v1702, v1701);
                                        uint v6024, v6025;
                                        if (v6005) {
                                            v6024 = v6003;
                                            v6025 = v6002;
                                        } else {
                                            uint4 v6007 = asuint(constants1[20u]);
                                            uint v6012 = select(v5952, v6007.y, v6007.x);
                                            uint v6013 = select(v5959, v6007.z, v6012);
                                            uint v6014 = select(v5964, v6007.w, v6013);
                                            precise float v6015 = asfloat(v6014);
                                            v6024 = asuint((v6015 * asfloat(v6003)));
                                            v6025 = asuint((v6015 * asfloat(v6002)));
                                        }
                                        precise float v6027 = saturate((v5980 + 1.0f));
                                        precise float v6029 = select(and((8189u == v640), v840), 0.25f, 1.0f);
                                        precise float v6032 = (asfloat(v6024) * v6029);
                                        float4 v6033 = constants1[21u];
                                        precise float v6039 = select((v6027 == 0.0f), 0.0f, (v6027 * (1.0f / v6033.x)));
                                        bool v6045 = and((0.0f < v5980), and((0u == v5947), and((0u != v5788), v840)));
                                        precise float v6047 = (1.0f - abs(v5980));
                                        precise float v6050 = select(v6045, mad(v6047, 7.0f, 2.25f), 0.25f);
                                        precise float v6052 = select(v6045, (mad(7.0f, v6047, 2.0f) * v6032), v6032);
                                        precise float v6055 = mad((-min(mad((asfloat(v6025) * v6029), v6039, v6032), asfloat(v6004))), v6050, (v5967 - v6052));
                                        float4 v6056 = image38.SampleLevel(filter3, float2(v5969, v5970), 0.0f);
                                        precise float v6058 = image35.SampleCmpLevelZero(filter4, float2(v5969, v5970), v6055);
                                        precise float v6068, v6069, v6070;
                                        if (!(v6056.x < v6055)) {
                                            v6068 = 1.0f;
                                            v6069 = 1.0f;
                                            v6070 = 1.0f;
                                        } else {
                                            float4 v6062 = image36.SampleLevel(filter2, float2(v5969, v5970), 0.0f);
                                            v6068 = v6062.x;
                                            v6069 = v6062.y;
                                            v6070 = v6062.z;
                                        }
                                        precise float v6082;
                                        if (0u == v5789) {
                                            v6082 = v6058;
                                        } else {
                                            precise float v6073 = saturate((5.0f * v5980));
                                            v6082 = (saturate(mad((-(v6073 * v6073)), mad(-2.0f, v6073, 3.0f), 1.0f)) * v6058);
                                        }
                                        precise float v6106;
                                        if (and(and((v5955 == (asfloat(v5694.w) + -1.0f)), v840), (0.5f < v5975))) {
                                            v6106 = v5628;
                                        } else {
                                            uint v6092;
                                            if (v5950) {
                                                uint4 v6086 = asuint(constants1[28u]);
                                                uint v6090 = select(((1u & v6086.z) == 1u), 0xffffffffu, 0u);
                                                v6092 = v6090;
                                            } else {
                                                v6092 = 0u;
                                            }
                                            precise float v6098 = select(and((16.0f < v5722), v840), 1.0f, 0.0f);
                                            precise float v6099 = select(and((0xffffffffu == v6092), v840), 1.0f, 0.0f);
                                            precise float v6103 = min(v6082, mad(min(1.0f, mad(v6098, v648, v6099)), (v5628 - v6082), v6082));
                                            v6106 = v6103;
                                        }
                                        v6111 = v6106;
                                        v6112 = v6068;
                                        v6113 = v6069;
                                        v6114 = v6070;
                                    }
                                }
                                precise float v6118 = ((mad((v5648.x - v5697), v5684, v5697) * v3549) * v6111);
                                if ((v733 & 2048u) == 0u) {
                                    v6139 = v6112;
                                    v6140 = v6113;
                                    v6141 = v6114;
                                    v6142 = 0.0f;
                                } else {
                                    precise float v6125 = select(and((((v733 >> 7u) & 1u) == 1u), v840), v6118, (v6118 * (1.0f - v648)));
                                    uint v6130 = params1.Load((1804u + (biasWords.x & 12u)));
                                    if ((v6130 & 64u) == 0u) {
                                        v6139 = v6112;
                                        v6140 = v6113;
                                        v6141 = v6114;
                                        v6142 = 0.0f;
                                    } else {
                                        v6139 = v6112;
                                        v6140 = v6113;
                                        v6141 = v6114;
                                        v6142 = v6125;
                                    }
                                }
                            } else {
                                v6139 = 1.0f;
                                v6140 = 1.0f;
                                v6141 = 1.0f;
                                v6142 = 1.0f;
                            }
                            precise float v6147 = (v5524.y * asfloat(v1698));
                            bool v6151 = and((((v733 >> 1u) & 1u) == 1u), and((0u != v5602), v840));
                            uint v6152 = select(v6151, asuint(v6147), 0u);
                            precise float v6154 = records2.Load<float>((1808u + v251));
                            uint4 v6156 = asuint(constants0[115u]);
                            uint4 v6161 = asuint(constants0[116u]);
                            precise float v6165 = select(and(v5603, v840), 1.0f, 0.0f);
                            precise float v6166 = (v6154 * v6165);
                            uint v6273, v6274, v6275, v6276, v6277, v6278;
                            if ((v6156.w & 8u) == 0u) {
                                v6273 = v6156.z;
                                v6274 = v6156.x;
                                v6275 = v6156.y;
                                v6276 = v6161.z;
                                v6277 = v6161.y;
                                v6278 = v6161.x;
                            } else {
                                float4 v6170 = constants4[0u];
                                float4 v6175 = constants4[1u];
                                precise float v6181 = (v763 - v6175.x);
                                precise float v6183 = (v763 - v6170.x);
                                precise float v6191 = select((v6181 == 0.0f), 0.0f, (v6181 * (1.0f / v6175.z)));
                                precise float v6196 = mad((-(v768 - v6175.y)), (1.0f / v6175.w), 1.0f);
                                precise float v6199 = select((v6183 == 0.0f), 0.0f, (v6183 * (1.0f / v6170.z)));
                                precise float v6201 = mad((-(v768 - v6170.y)), (1.0f / v6170.w), 1.0f);
                                float4 v6202 = image30.SampleLevel(filter2, float2(v6191, v6196), 0.0f);
                                float4 v6207 = image29.SampleLevel(filter2, float2(v6199, v6201), 0.0f);
                                float4 v6212 = image31.SampleLevel(filter2, float2(v6191, v6196), 0.0f);
                                float4 v6217 = image28.SampleLevel(filter2, float2(v6199, v6201), 0.0f);
                                precise float v6226 = abs((mad(-0.5f, v6175.z, v763) - v6175.x));
                                precise float v6229 = select((v6226 == 0.0f), 0.0f, (v6226 * (1.0f / (v6175.z * 0.5f))));
                                precise float v6231 = abs((mad(-0.5f, v6175.w, v768) - v6175.y));
                                precise float v6234 = select((v6231 == 0.0f), 0.0f, (v6231 * (1.0f / (v6175.w * 0.5f))));
                                precise float v6239 = saturate((5.00000048f * (-0.800000012f + max(saturate(v6229), saturate(v6234)))));
                                precise float v6242 = ((v6239 * v6239) * mad(-2.0f, v6239, 3.0f));
                                precise float v6254 = mad(v6242, (v6207.w - v6202.w), v6202.w);
                                precise float v6256 = mad(v6242, (v6217.w - v6212.w), v6212.w);
                                v6273 = asuint((mad(v6242, (v6207.z - v6202.z), v6202.z) * v6254));
                                v6274 = asuint((mad(v6242, (v6207.x - v6202.x), v6202.x) * v6254));
                                v6275 = asuint((mad(v6242, (v6207.y - v6202.y), v6202.y) * v6254));
                                v6276 = asuint((mad(v6242, (v6217.z - v6212.z), v6212.z) * v6256));
                                v6277 = asuint((mad(v6242, (v6217.y - v6212.y), v6212.y) * v6256));
                                v6278 = asuint((mad(v6242, (v6217.x - v6212.x), v6212.x) * v6256));
                            }
                            uint v6309, v6310, v6311, v6312, v6313, v6314;
                            if ((v6156.w & 40u) != 40u) {
                                v6309 = v6273;
                                v6310 = v6274;
                                v6311 = v6275;
                                v6312 = v6276;
                                v6313 = v6277;
                                v6314 = v6278;
                            } else {
                                v6309 = asuint((asfloat(v6156.z) * asfloat(v6273)));
                                v6310 = asuint((asfloat(v6156.x) * asfloat(v6274)));
                                v6311 = asuint((asfloat(v6156.y) * asfloat(v6275)));
                                v6312 = asuint((asfloat(v6161.z) * asfloat(v6276)));
                                v6313 = asuint((asfloat(v6161.y) * asfloat(v6277)));
                                v6314 = asuint((asfloat(v6161.x) * asfloat(v6278)));
                            }
                            uint v6353, v6354, v6355, v6356, v6357, v6358;
                            if ((v6156.w & 16u) == 0u) {
                                v6353 = v6309;
                                v6354 = v6310;
                                v6355 = v6311;
                                v6356 = v6312;
                                v6357 = v6313;
                                v6358 = v6314;
                            } else {
                                float4 v6318 = constants0[112u];
                                float4 v6323 = constants0[113u];
                                precise float v6327 = asfloat(v6310);
                                precise float v6329 = asfloat(v6311);
                                precise float v6331 = asfloat(v6309);
                                precise float v6333 = asfloat(v6314);
                                precise float v6335 = asfloat(v6313);
                                precise float v6337 = asfloat(v6312);
                                v6353 = asuint(mad(v6318.w, (v6318.z - v6331), v6331));
                                v6354 = asuint(mad(v6318.w, (v6318.x - v6327), v6327));
                                v6355 = asuint(mad(v6318.w, (v6318.y - v6329), v6329));
                                v6356 = asuint(mad(v6318.w, (v6323.z - v6337), v6337));
                                v6357 = asuint(mad(v6318.w, (v6323.y - v6335), v6335));
                                v6358 = asuint(mad(v6318.w, (v6323.x - v6333), v6333));
                            }
                            precise float v6364 = max(asfloat(v6358), asfloat(v6354));
                            precise float v6367 = max(asfloat(v6357), asfloat(v6355));
                            precise float v6370 = max(asfloat(v6356), asfloat(v6353));
                            uint v6375 = select(and((0.0f < asfloat(v1696)), v840), asuint(max(asfloat(v1697), (0.5f * v643))), v1697);
                            uint v6408;
                            if (5u < v5545) {
                                v6408 = 0xffffffffu;
                            } else {
                                precise float v6377 = (1.0f / v5550);
                                precise float v6380 = select((v5528 == 0.0f), 0.0f, (v5528 * v6377));
                                precise float v6383 = select((v5530 == 0.0f), 0.0f, (v5530 * v6377));
                                precise float v6386 = select((v5532 == 0.0f), 0.0f, (v5532 * v6377));
                                uint v6391 = records2.Load((1772u + v251));
                                precise float v6393 = float(int(v6391));
                                uint v6403 = ((((v6391 * v5545) + uint((v6393 * mad(v6380, 0.5f, 0.5f)))) * v6391) + uint((v6393 * mad(v6383, 0.5f, 0.5f))));
                                v6408 = ((v6403 * v6391) + uint((v6393 * mad(v6386, 0.5f, 0.5f))));
                            }
                            bool v6409 = (0xffffffffu != v6408);
                            uint v6412 = select(and(v6409, v840), (v6408 << 3u), 0xffffffffu);
                            uint v6430, v6431, v6432, v6433;
                            if (v6409) {
                                float4 v6416 = values10[min(v6412, 0x07ffffffu)];
                                uint v6418 = asuint(v6416.x);
                                uint v6426 = select(or((1u == ((v6418 >> 7u) & 1u)), v1702), 1u, 0u);
                                uint v6428 = select(and((0u != (0xffffff7fu & v6418)), v840), 1u, 0u);
                                v6430 = (0xffffff00u & v6418);
                                v6431 = (255u & v6418);
                                v6432 = v6426;
                                v6433 = v6428;
                            } else {
                                v6430 = 0u;
                                v6431 = 0u;
                                v6432 = 1u;
                                v6433 = 0u;
                            }
                            precise float v6575, v6576, v6577;
                            if (and((0.0f < v6166), (0u != v6432))) {
                                uint v6445 = ((biasWords.x >> 4u) & 12u);
                                float3 v6447 = params3.Load<float3>((288u + v6445));
                                float4 v6453 = params3.Load<float4>((316u + v6445));
                                float4 v6457 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v757)))), 0.0f);
                                float3 v6462 = params3.Load<float3>((328u + v6445));
                                precise float v6469 = params2.Load<float>((180u + ((biasWords.x >> 2u) & 12u)));
                                precise float v6475 = (-v6447.z);
                                precise float v6476 = mad(v6475, v1711, mad((-v6447.x), v1707, (-(v6447.y * v1705))));
                                uint v6479 = asuint(sqrt(abs(v6476)));
                                uint v6483 = select(and((0.0f > v6476), v840), (v6479 ^ 0x80000000u), v6479);
                                float4 v6494 = image8.SampleLevel(filter2, float2(mad(asfloat(v6483), 0.5f, 0.5f), 1.0f), 0.0f);
                                precise float v6510 = (((v6453.x * (v6469 * ((v6139 * v6142) * v6166))) * v6457.x) * mad((v6453.w + -1.0f), v648, 1.0f));
                                precise float v6511 = (((v6453.y * (v6469 * ((v6140 * v6142) * v6166))) * v6457.y) * mad((v6462.y + -1.0f), v648, 1.0f));
                                precise float v6512 = (((v6453.z * (v6469 * ((v6141 * v6142) * v6166))) * v6457.z) * mad((v6462.z + -1.0f), v648, 1.0f));
                                precise float v6513 = select(v781, v770, 0.0f);
                                precise float v6556, v6557, v6558;
                                if (!(0.0f < v6513)) {
                                    v6556 = v6510;
                                    v6557 = v6512;
                                    v6558 = v6511;
                                } else {
                                    if (or((0.0f < v6512), or((0.0f < v6511), (0.0f < v6510)))) {
                                        precise float v6523 = max(9.99999975e-05f, v6475);
                                        precise float v6529 = (1.0f - min(v6523, 1.0f));
                                        precise float v6530 = (v6529 * v6529);
                                        precise float v6532 = max(0.0f, ((1.0f / v6523) * v6513));
                                        precise float v6540 = mad(((v6530 * v6530) * v6529), -0.980000019f, 0.980000019f);
                                        precise float v6544 = select((v6510 == 0.0f), 0.0f, (exp2(((-1.44269502f * v6364) * v6532)) * v6510));
                                        precise float v6547 = select((v6511 == 0.0f), 0.0f, (exp2(((-1.44269502f * v6367) * v6532)) * v6511));
                                        precise float v6551 = select((v6512 == 0.0f), 0.0f, (exp2(((-1.44269502f * v6370) * v6532)) * v6512));
                                        v6556 = (v6544 * v6540);
                                        v6557 = (v6551 * v6540);
                                        v6558 = (v6547 * v6540);
                                    } else {
                                        v6556 = v6510;
                                        v6557 = v6512;
                                        v6558 = v6511;
                                    }
                                }
                                precise float v6560 = asfloat(v1693);
                                bool v6566 = and((0.0f < v6560), and((16u == v1695), v840));
                                precise float v6567 = select(v6566, (0.954929531f * v6560), 0.0f);
                                precise float v6569 = select(v6566, (0.318309873f * asfloat(v1694)), 0.318309873f);
                                precise float v6570 = mad(v6569, v6494.x, (v6567 * v6494.y));
                                v6575 = (v6570 * v6557);
                                v6576 = (v6570 * v6558);
                                v6577 = (v6570 * v6556);
                            } else {
                                v6575 = 0.0f;
                                v6576 = 0.0f;
                                v6577 = 0.0f;
                            }
                            precise float v6579 = select(v6151, v6147, 0.0f);
                            precise float v8683, v8684, v8685;
                            if (and((0.0f < v6579), (0u != v6433))) {
                                precise float v6585 = asfloat(v1693);
                                bool v6589 = (8190u == v640);
                                precise float v6590 = (1.0f - v648);
                                precise float v6591 = asfloat(v6375);
                                precise float v6592 = (4.99999987e-05f * v6591);
                                precise float v6594 = (0.25f * v6591);
                                precise float v6595 = select(v781, v770, 0.0f);
                                bool v6596 = (0.0f < v6595);
                                uint v6602 = 0u;
                                precise float v6603 = v6575;
                                precise float v6604 = v6576;
                                precise float v6605 = v6577;
                                precise float v8676, v8677, v8678;
                                precise float invLightScale = 1.0f / max(9.99999975e-05f, v6592);
                                [loop] while (true) {
                                    uint v6624;
                                    if (v6602 == 0u) {
                                        v6624 = v6430;
                                    } else {
                                        uint v6621;
                                        if (0u != ((1u << ((v6602 + 0xffffffffu) & 31u)) & v6431)) {
                                            float4 v6617 = values10[min((v6602 + v6412), 0x07ffffffu)];
                                            v6621 = asuint(v6617.x);
                                        } else {
                                            v6621 = 0u;
                                        }
                                        v6624 = v6621;
                                    }
                                    if (v6624 == 0u) {
                                        v8676 = v6603;
                                        v8677 = v6604;
                                        v8678 = v6605;
                                    } else {
                                        uint v6630 = 0u;
                                        precise float v6631 = v6603;
                                        precise float v6632 = v6604;
                                        precise float v6633 = v6605;
                                        uint v6634 = v6624;
                                        precise float v8665, v8666, v8667;
                                        [loop] while (true) {
                                            uint v6635 = uint(firstbitlow(v6634));
                                            uint v6637 = (1u << (v6635 & 31u));
                                            if (0u != (v6637 & v6624)) {
                                                uint v6643 = ((((v6602 << 5u) + 0xfffffff8u) + v6635) << 9u);
                                                uint v6646 = ((biasWords.x >> 28u) & 12u);
                                                uint v6648 = min((v6643 + v6646), 0x7fffffc0u);
                                                float3 v6649 = records0.Load<float3>(v6648);
                                                uint v6655 = min(((v6643 + 16u) + v6646), 0x7fffffc0u);
                                                uint3 v6656 = records0.Load3(v6655);
                                                uint v6659 = (0x7fffffc0u - v6646);
                                                uint4 v6662 = records0.Load4((min((v6643 | 32u), v6659) + v6646));
                                                precise float v6668 = f16tof32((v6656.y >> 16u));
                                                precise float v6671 = f16tof32((v6662.x >> 16u));
                                                precise float v6673 = (v6649.y - v755);
                                                precise float v6674 = (v6649.x - v754);
                                                precise float v6675 = (v6649.z - v751);
                                                precise float v6676 = f16tof32(v6656.y);
                                                precise float v6678 = f16tof32(v6662.x);
                                                precise float v6684 = f16tof32(v6656.z);
                                                precise float v6686 = f16tof32(v6662.y);
                                                precise float v6689 = f16tof32(v6662.w);
                                                uint v6690 = asuint(v6689);
                                                precise float v6691 = max(mad(v6684, v6684, mad(v6676, v6676, (v6668 * v6668))), 1.17549435e-38f);
                                                precise float v6692 = rsqrt(v6691);
                                                precise float v6693 = f16tof32((v6662.w >> 16u));
                                                uint v6694 = asuint(v6693);
                                                precise float v6695 = mad(v6675, v6675, mad(v6674, v6674, (v6673 * v6673)));
                                                precise float v6696 = max(mad(v6686, v6686, mad(v6678, v6678, (v6671 * v6671))), 1.17549435e-38f);
                                                precise float v6697 = rsqrt(v6696);
                                                precise float v6698 = (v6692 * v6668);
                                                precise float v6699 = (v6692 * v6676);
                                                precise float v6701 = rsqrt(max(v6695, 1.17549435e-38f));
                                                precise float v6702 = (v6692 * v6684);
                                                precise float v6703 = (v6697 * v6678);
                                                precise float v6705 = (v6697 * v6671);
                                                precise float v6706 = (v6697 * v6686);
                                                precise float v6710 = mad(v6705, v6699, (-(v6703 * v6698)));
                                                precise float v6711 = sqrt(v6695);
                                                precise float v6712 = (v6701 * v6674);
                                                precise float v6714 = mad(v6706, v6698, (-(v6705 * v6702)));
                                                precise float v6716 = mad(v6703, v6702, (-(v6706 * v6699)));
                                                precise float v6717 = (v6701 * v6673);
                                                precise float v6718 = (v6701 * v6675);
                                                // Only the separately clamped +24 load aliases +16 at the ceiling.
                                                uint lightFlags = v6655 == 0x7fffffc0u ? v6656.x : v6656.z;
                                                precise float v7251;
                                                if ((v6656.z & 0x00020000u) != 0u) {
                                                    v7251 = 0.0f;
                                                } else {
                                                    uint2 v6723 = records0.Load2(min(((v6643 + 104u) + v6646), 0x7fffffc0u));
                                                    if (((v6723.y >> 24u) & 1u) != 0u) {
                                                        v7251 = 0.0f;
                                                    } else {
                                                        // Resolve the winning path before evaluating its mask. The
                                                        // initial result survives only for the matching 8190 path.
                                                        bool enabled = true;
                                                        bool applyFlags = v840;
                                                        if (!and(v6589, v840)) {
                                                            uint v6921 = (v6723.x >> 16u);
                                                            bool v6925 = (v6921 != v640);
                                                            bool v6928 = (v645 != true);
                                                            bool v6930 = and((v6921 != 8189u), and((v6921 != 8191u), (v6921 != 0u)));
                                                            bool v6932 = and(or(v6930, v645), v6925);
                                                            if (v6932) {
                                                                uint v6939 = ((v6656.x >> 9u) & 511u);
                                                                uint v6965;
                                                                if (or((511u == v6939), (((v6723.y >> 25u) & 1u) != 0u))) {
                                                                    v6965 = 0u;
                                                                } else {
                                                                    uint v6946 = records0.Load(min(((v6643 + 96u) + v6646), 0x7fffffc0u));
                                                                    if (0.99000001f >= (0.00392156886f * float((v6946 >> 24u)))) {
                                                                        v6965 = 0u;
                                                                    } else {
                                                                        uint v6957 = records1.Load(((v6939 * 136u) + ((biasWords.x >> 26u) & 12u)));
                                                                        uint v6961 = select((((v6957 >> 7u) & 1u) != 0u), 0xffffffffu, 0u);
                                                                        v6965 = v6961;
                                                                    }
                                                                }
                                                                enabled = (v6965 == 0xffffffffu);
                                                                bool v6977 = select(v6589, and(v834, and(v645, v1701)), v645);
                                                                applyFlags = select(v6930, !v6589, v6977);
                                                            } else {
                                                                bool v7115 = select(v6589, and(v834, v6928), v6928);
                                                                bool v7116 = select(v6925, v7115, !v6589);
                                                                applyFlags = select(v6930, !or(v6925, v6589), v7116);
                                                            }
                                                        }
                                                        v7251 = 0.0f;
                                                        if (enabled) {
                                                            precise float gain = select(and((lightFlags & 0x00100000u) != 0u, applyFlags), v648, 1.0f);
                                                            gain = select(and((lightFlags & 0x00200000u) != 0u, applyFlags), gain * v6590, gain);
                                                            if ((lightFlags & 0x01000000u) != 0u) {
                                                                uint count = records0.Load(min(v6643 + 60u + v6646, 0x7fffffc0u)) >> 24u;
                                                                precise float mask = lightPlaneMask(v6643, v6646, count, -float3(v6674, v6673, v6675), false);
                                                                mask = select(and((lightFlags & 0x08000000u) != 0u, applyFlags), 1.0f - mask, mask);
                                                                gain = mask * gain;
                                                            }
                                                            precise float strength = f16tof32(32736u & (v6656.x >> 17u)) * gain;
                                                            v7251 = strength * saturate(invLightScale * f16tof32(v6662.w));
                                                        }
                                                    }
                                                }
                                                uint v7257 = (lightFlags >> 30u);
                                                precise float v8642, v8643, v8644, v8645, v8646, v8647;
                                                if (or((0.0f < v7251), (0.0f > v7251))) {
                                                    uint v7266 = ((v6656.x >> 9u) & 511u);
                                                    uint v7486;
                                                    precise float v7487;
                                                    if (v7266 != 511u) {
                                                        uint v7272 = (v7266 * 136u);
                                                        uint v7277 = ((biasWords.x >> 26u) & 12u);
                                                        uint v7279 = records1.Load((v7272 + v7277));
                                                        bool v7282 = and((0.0f >= mad(v1711, v6718, mad(v1707, v6712, (v1705 * v6717)))), and((0u != v1695), v840));
                                                        precise float v7474;
                                                        if ((v7279 & 3u) == 3u) {
                                                            float4 v7403 = records1.Load<float4>(((v7272 + 48u) + v7277));
                                                            float3 v7409 = records2.Load<float3>((220u + v251));
                                                            float4 v7414 = records1.Load<float4>(((v7272 + 16u) + v7277));
                                                            float4 v7421 = records1.Load<float4>(((v7272 + 32u) + v7277));
                                                            uint v7427 = records1.Load(((v7272 + 4u) + v7277));
                                                            precise float v7432 = (v7409.y + (v7403.z + v755));
                                                            precise float v7433 = (v7409.x + (v7403.y + v754));
                                                            precise float v7434 = (v7409.z + (v7403.w + v751));
                                                            precise float v7440 = records1.Load<float>(((v7272 + 92u) + v7277));
                                                            precise float v7445 = records1.Load<float>(((v7272 + 100u) + v7277));
                                                            precise float v7451 = mad(v7414.z, v7434, mad(v7414.x, v7433, (v7414.y * v7432)));
                                                            precise float v7452 = (1.0f / mad(v7403.x, v7434, mad(v7421.z, v7433, (v7421.w * v7432))));
                                                            precise float v7453 = mad(v7421.y, v7434, mad(v7414.w, v7433, (v7421.x * v7432)));
                                                            precise float v7457 = select((v7451 == 0.0f), 0.0f, (v7451 * v7452));
                                                            precise float v7460 = select((v7453 == 0.0f), 0.0f, (v7453 * v7452));
                                                            precise float v7461 = select(v7282, 0.075000003f, 0.0f);
                                                            precise float v7466 = mad(v7440, (sqrt(mad(v7434, v7434, mad(v7433, v7433, (v7432 * v7432)))) - v7461), (-v7445));
                                                            precise float v7471 = imageView(NonUniformResourceIndex(min((v7427 & 0x07ffffffu), 0x0009423eu))).SampleCmpLevelZero(filter4, float2(mad(v7457, -0.5f, 0.5f), mad(v7460, 0.5f, 0.5f)), v7466);
                                                            v7474 = v7471;
                                                        } else {
                                                            float4 v7288 = records1.Load<float4>(((v7272 + 48u) + v7277));
                                                            float3 v7294 = records2.Load<float3>((220u + v251));
                                                            float4 v7300 = records1.Load<float4>(((v7272 + 16u) + v7277));
                                                            float4 v7307 = records1.Load<float4>(((v7272 + 32u) + v7277));
                                                            precise float v7315 = (v7294.y + (v7288.z + v755));
                                                            precise float v7316 = (v7294.x + (v7288.y + v754));
                                                            precise float v7317 = (v7294.z + (v7288.w + v751));
                                                            precise float v7326 = mad(v7300.z, v7317, mad(v7300.x, v7316, (v7300.y * v7315)));
                                                            precise float v7327 = mad(v7307.y, v7317, mad(v7300.w, v7316, (v7307.x * v7315)));
                                                            precise float v7328 = mad(v7288.x, v7317, mad(v7307.z, v7316, (v7307.w * v7315)));
                                                            uint v7330 = records1.Load(((v7272 + 4u) + v7277));
                                                            precise float v7335 = records1.Load<float>(((v7272 + 92u) + v7277));
                                                            precise float v7338 = records1.Load<float>(((v7272 + 100u) + v7277));
                                                            precise float v7342 = mad(v7328, v7328, mad(v7327, v7327, (v7326 * v7326)));
                                                            precise float v7344 = rsqrt(max(v7342, 1.17549435e-38f));
                                                            precise float v7347 = ((-v7328) * v7344);
                                                            precise float v7349 = ((-v7327) * v7344);
                                                            precise float v7351 = ((-v7326) * v7344);
                                                            precise float v7352 = select(v7282, 0.075000003f, 0.0f);
                                                            precise float v7354 = abs(v7351);
                                                            precise float v7355 = abs(v7349);
                                                            precise float v7356 = abs(v7347);
                                                            bool v7359 = and((v7356 >= v7354), (v7356 >= v7355));
                                                            bool v7360 = (v7355 >= v7354);
                                                            bool v7361 = (v7347 < 0.0f);
                                                            bool v7362 = (v7349 < 0.0f);
                                                            bool v7363 = (v7351 < 0.0f);
                                                            uint v7364 = select(v7361, 5u, 4u);
                                                            uint v7365 = select(v7362, 3u, 2u);
                                                            uint v7366 = select(v7363, 1u, 0u);
                                                            uint v7367 = select(v7360, v7365, v7366);
                                                            uint v7368 = select(v7359, v7364, v7367);
                                                            precise float v7369 = select(v7360, v7349, v7351);
                                                            precise float v7370 = select(v7359, v7347, v7369);
                                                            precise float v7373 = (-v7347);
                                                            precise float v7374 = select(v7361, (-v7351), v7351);
                                                            precise float v7375 = select(v7363, v7347, v7373);
                                                            precise float v7376 = select(v7360, v7351, v7375);
                                                            precise float v7377 = select(v7359, v7374, v7376);
                                                            precise float v7378 = (-v7349);
                                                            precise float v7379 = select(v7362, v7373, v7347);
                                                            precise float v7380 = select(v7360, v7379, v7378);
                                                            precise float v7381 = select(v7359, v7378, v7380);
                                                            precise float v7385 = (1.0f / abs((v7370 * 2.0f)));
                                                            precise float v7394 = arrayView(NonUniformResourceIndex(min((v7330 & 0x07ffffffu), 0x0009423eu))).SampleCmpLevelZero(filter4, float3(mad(v7385, v7377, 0.5f), mad(v7385, v7381, 0.5f), float((v7368 >> ((v7279 >> 6u) & 1u)))), mad(v7335, (sqrt(v7342) - v7352), (-v7338)));
                                                            v7474 = v7394;
                                                        }
                                                        uint v7476 = (v6643 + 96u);
                                                        uint v7480 = records0.Load(min((v7476 + v6646), 0x7fffffc0u));
                                                        v7486 = v7476;
                                                        v7487 = mad((0.00392156886f * (-1.0f + v7474)), float((v7480 >> 24u)), 1.0f);
                                                    } else {
                                                        v7486 = (v6643 + 96u);
                                                        v7487 = 1.0f;
                                                    }
                                                    uint v7492 = records0.Load(min((v7486 + v6646), 0x7fffffc0u));
                                                    precise float v7497 = records0.Load<float>(min(((v7486 + 4u) + v6646), 0x7fffffc0u));
                                                    precise float v7502 = (mad((0.00392156886f * (-1.0f + v7487)), float((v7492 >> 24u)), 1.0f) * v7251);
                                                    if (abs(v7502) > 0.0f) {
                                                        precise float v7511 = f16tof32(v6662.w);
                                                        precise float v7512 = (v7511 * v7511);
                                                        precise float v7515 = mad(v6675, v6702, mad(v6674, v6699, (v6673 * v6698)));
                                                        precise float v7516 = mad(v1711, v6718, mad(v1707, v6712, (v1705 * v6717)));
                                                        precise float v7517 = (0.0f - v7515);
                                                        float4 v7520 = records0.Load<float4>(min(((v6643 + 48u) + v6646), 0x7fffffc0u));
                                                        uint v7522 = asuint(v7520.x);
                                                        uint v7527 = asuint(v7520.w);
                                                        float4 v7530 = records0.Load<float4>(min(((v6643 + 80u) + v6646), 0x7fffffc0u));
                                                        uint v7532 = asuint(v7530.x);
                                                        uint v7537 = asuint(v7530.w);
                                                        uint v7538 = (v7522 & 0x00ffffffu);
                                                        bool v7539 = (v7538 != 0u);
                                                        uint v7540 = (v7532 >> 16u);
                                                        precise float v7541 = f16tof32(v7527);
                                                        uint v7545 = records0.Load(min(((v6643 + 76u) + v6646), 0x7fffffc0u));
                                                        uint v7547 = (v7545 & 0x00ffffffu);
                                                        bool v7548 = (v7547 != 0u);
                                                        uint2 v7552 = records0.Load2(min(((v6643 + 64u) + v6646), 0x7fffffc0u));
                                                        uint3 v7558 = records0.Load3(min(((v6643 + 112u) + v6646), 0x7fffffc0u));
                                                        precise float v7563 = f16tof32(v7558.z);
                                                        precise float v7564 = float(((v6656.x >> 18u) & 15u));
                                                        uint v7566 = (v7558.y >> 16u);
                                                        precise float v7567 = f16tof32((v7558.z >> 16u));
                                                        precise float v8505, v8506, v8507, v8508, v8509, v8510;
                                                        precise float v8511, v8512, v8513, v8514;
                                                        if (v7257 != 1u) {
                                                            precise float v8027, v8028, v8029, v8030, v8031, v8032;
                                                            precise float v8033, v8034, v8035, v8036, v8039, v8040;
                                                            precise float v8041, v8046, v8047, v8052, v8053, v8054;
                                                            precise float v8055, v8056, v8058, v8059, v8060, v8061;
                                                            precise float v8063, v8077, v8078, v8079, v8080, v8082;
                                                            precise float v8088, v8090, v8091, v8092, v8093, v8094;
                                                            precise float v8095, v8096, v8097;
                                                            bool v8044, v8045, v8049, v8050, v8057, v8081;
                                                            bool v8083, v8084, v8086, v8089;
                                                            uint v8064, v8065, v8066, v8067, v8068;
                                                            float4 v8098;
                                                            if (v7257 != 0u) {
                                                                if (v7257 != 2u) {
                                                                    precise float v8495, v8496, v8497, v8498, v8499, v8500;
                                                                    precise float v8501, v8502, v8503;
                                                                    if (-0.0f > v7515) {
                                                                        precise float v8111 = (-v6674);
                                                                        precise float v8122 = (-v6675);
                                                                        precise float v8123 = mad(v8122, v6706, mad(v8111, v6703, (-(v6673 * v6705))));
                                                                        precise float v8124 = mad(v8122, v6710, mad(v8111, v6714, (-(v6673 * v6716))));
                                                                        precise float v8126 = mad(v6706, v6689, (-(v6710 * v6693)));
                                                                        bool v8129 = (0.0f <= v8123);
                                                                        precise float v8130 = (-v8124);
                                                                        precise float v8131 = (-v6673);
                                                                        precise float v8136 = mad(v6703, v6689, (-(v6714 * v6693)));
                                                                        uint v8138 = select(v8129, v6690, (v6690 ^ 0x80000000u));
                                                                        precise float v8140 = mad(v6705, v6689, (-(v6716 * v6693)));
                                                                        precise float v8143 = mad((-v6716), v6693, mad(v6689, (-v6705), v6673));
                                                                        precise float v8145 = (-asfloat(v8138));
                                                                        precise float v8146 = mad(v8145, v6705, mad(v8130, v6716, v8131));
                                                                        precise float v8147 = mad(v8145, v6703, mad(v8130, v6714, v8111));
                                                                        precise float v8148 = mad(v8145, v6706, mad(v8130, v6710, v8122));
                                                                        precise float v8149 = (v8140 + v6673);
                                                                        precise float v8152 = mad((-v6714), v6693, mad(v6689, (-v6703), v6674));
                                                                        precise float v8154 = (-v8123);
                                                                        precise float v8156 = (v8136 + v6674);
                                                                        precise float v8158 = (v6674 - v8136);
                                                                        precise float v8161 = mad((-v6710), v6693, mad(v6689, (-v6706), v6675));
                                                                        precise float v8164 = (v8126 + v6675);
                                                                        precise float v8166 = mad(v6716, v6693, mad(v6705, v6689, v6673));
                                                                        precise float v8167 = max(mad(v8148, v8148, mad(v8147, v8147, (v8146 * v8146))), 1.17549435e-38f);
                                                                        precise float v8168 = rsqrt(v8167);
                                                                        uint4 v8170 = records0.Load4(v6648);
                                                                        uint4 v8172 = records0.Load4(v6655);
                                                                        precise float v8175 = mad(v6714, v6693, mad(v6703, v6689, v6674));
                                                                        precise float v8177 = max(mad(v8161, v8161, mad(v8152, v8152, (v8143 * v8143))), 1.17549435e-38f);
                                                                        precise float v8178 = rsqrt(v8177);
                                                                        bool v8179 = (0.0f <= v8124);
                                                                        precise float v8180 = mad(v6710, v6693, mad(v6706, v6689, v6675));
                                                                        uint v8186 = select(v8179, v6694, (v6694 ^ 0x80000000u));
                                                                        precise float v8189 = (v6673 - v8140);
                                                                        precise float v8192 = (-asfloat(v8186));
                                                                        precise float v8193 = mad(v8192, v6716, mad(v8154, v6705, v8131));
                                                                        precise float v8194 = (v8178 * v8152);
                                                                        precise float v8196 = max(mad(v8164, v8164, mad(v8156, v8156, (v8149 * v8149))), 1.17549435e-38f);
                                                                        precise float v8197 = rsqrt(v8196);
                                                                        precise float v8198 = (v8178 * v8161);
                                                                        precise float v8199 = mad(v8192, v6714, mad(v8154, v6703, v8111));
                                                                        precise float v8201 = mad(v8192, v6710, mad(v8154, v6706, v8122));
                                                                        precise float v8202 = max(mad(v8180, v8180, mad(v8175, v8175, (v8166 * v8166))), 1.17549435e-38f);
                                                                        precise float v8203 = rsqrt(v8202);
                                                                        precise float v8208 = (f16tof32(v8170.w) * v6695);
                                                                        precise float v8209 = (v8197 * v8164);
                                                                        precise float v8210 = (v8197 * v8149);
                                                                        precise float v8211 = (v8197 * v8156);
                                                                        precise float v8212 = (v8178 * v8143);
                                                                        precise float v8213 = (v6675 - v8126);
                                                                        precise float v8217 = mad((v8168 * v8148), v6706, mad((v8168 * v8147), v6703, ((v8168 * v8146) * v6705)));
                                                                        uint v8218 = asuint(v8217);
                                                                        precise float v8221 = mad(v8211, v8198, (-(v8209 * v8194)));
                                                                        precise float v8226 = (v8203 * v8180);
                                                                        precise float v8229 = mad(v8209, v8212, (-(v8210 * v8198)));
                                                                        precise float v8231 = max(mad(v8201, v8201, mad(v8199, v8199, (v8193 * v8193))), 1.17549435e-38f);
                                                                        precise float v8232 = rsqrt(v8231);
                                                                        precise float v8233 = (v8203 * v8175);
                                                                        precise float v8234 = (v8203 * v8166);
                                                                        precise float v8236 = mad(v8210, v8194, (-(v8211 * v8212)));
                                                                        precise float v8238 = max(mad(v8213, v8213, mad(v8158, v8158, (v8189 * v8189))), 1.17549435e-38f);
                                                                        precise float v8239 = rsqrt(v8238);
                                                                        precise float v8246 = mad(v8233, v8209, (-(v8226 * v8211)));
                                                                        precise float v8249 = max(mad(v8236, v8236, mad(v8229, v8229, (v8221 * v8221))), 1.17549435e-38f);
                                                                        precise float v8250 = rsqrt(v8249);
                                                                        precise float v8251 = (v8239 * v8213);
                                                                        precise float v8253 = mad(v8226, v8210, (-(v8234 * v8209)));
                                                                        precise float v8256 = (v8239 * v8189);
                                                                        precise float v8257 = (v8239 * v8158);
                                                                        precise float v8259 = mad(v8234, v8211, (-(v8233 * v8210)));
                                                                        precise float v8264 = (v8250 * v8229);
                                                                        precise float v8267 = mad(v8257, v8226, (-(v8251 * v8233)));
                                                                        precise float v8270 = mad(v8251, v8234, (-(v8256 * v8226)));
                                                                        precise float v8272 = max(mad(v8259, v8259, mad(v8253, v8253, (v8246 * v8246))), 1.17549435e-38f);
                                                                        precise float v8273 = rsqrt(v8272);
                                                                        precise float v8277 = mad(v8256, v8233, (-(v8257 * v8234)));
                                                                        precise float v8280 = mad(v8256, v8198, (-(v8251 * v8212)));
                                                                        precise float v8282 = mad(v8251, v8194, (-(v8257 * v8198)));
                                                                        precise float v8284 = (v8250 * v8221);
                                                                        precise float v8286 = mad(v8257, v8212, (-(v8256 * v8194)));
                                                                        precise float v8287 = (v8273 * v8246);
                                                                        precise float v8290 = (v8250 * v8236);
                                                                        precise float v8291 = (v8273 * v8253);
                                                                        precise float v8294 = max(mad(v8277, v8277, mad(v8270, v8270, (v8267 * v8267))), 1.17549435e-38f);
                                                                        precise float v8295 = rsqrt(v8294);
                                                                        precise float v8296 = mad(v6710, (v8232 * v8201), mad((v8232 * v8199), v6714, ((v8232 * v8193) * v6716)));
                                                                        uint v8297 = asuint(v8296);
                                                                        precise float v8298 = (v8273 * v8259);
                                                                        uint v8302 = select(v8129, (v8218 ^ 0x80000000u), v8218);
                                                                        uint v8304 = select(v8179, (v8297 ^ 0x80000000u), v8297);
                                                                        precise float v8305 = mad(v8290, v8298, mad(v8264, v8291, (v8284 * v8287)));
                                                                        precise float v8306 = max(mad(v8286, v8286, mad(v8280, v8280, (v8282 * v8282))), 1.17549435e-38f);
                                                                        precise float v8307 = rsqrt(v8306);
                                                                        precise float v8308 = (v8295 * v8267);
                                                                        precise float v8309 = (v8295 * v8270);
                                                                        precise float v8310 = (v8295 * v8277);
                                                                        precise float v8311 = abs(v8305);
                                                                        precise float v8318 = (v8307 * v8282);
                                                                        precise float v8320 = (v8307 * v8280);
                                                                        precise float v8322 = mad(mad(mad(-0.00436013239f, v8311, 0.0194674674f), v8311, -0.0451302677f), v8311, 0.087973088f);
                                                                        precise float v8324 = mad(v8298, v8310, mad(v8291, v8309, (v8287 * v8308)));
                                                                        precise float v8326 = (v8307 * v8286);
                                                                        precise float v8327 = sqrt((1.0f - v8311));
                                                                        precise float v8329 = abs(v8324);
                                                                        precise float v8334 = mad(v8310, v8326, mad(v8309, v8320, (v8308 * v8318)));
                                                                        precise float v8336 = mad(v8326, v8290, mad(v8320, v8264, (v8318 * v8284)));
                                                                        precise float v8338 = mad(mad(v8322, v8311, -0.214532927f), v8311, 1.57079637f);
                                                                        precise float v8339 = abs(v8334);
                                                                        precise float v8341 = mad(mad(mad(-0.00436013239f, v8329, 0.0194674674f), v8329, -0.0451302677f), v8329, 0.087973088f);
                                                                        precise float v8342 = abs(v8336);
                                                                        precise float v8344 = sqrt((1.0f - v8329));
                                                                        precise float v8352 = mad(mad(v8341, v8329, -0.214532927f), v8329, 1.57079637f);
                                                                        precise float v8353 = mad(mad(mad(-0.00436013239f, v8339, 0.0194674674f), v8339, -0.0451302677f), v8339, 0.087973088f);
                                                                        precise float v8356 = sqrt((1.0f - v8339));
                                                                        precise float v8361 = select((-0.0f > v8305), (v8338 * v8327), mad((-v8338), v8327, 3.14159274f));
                                                                        precise float v8363 = mad(mad(mad(-0.00436013239f, v8342, 0.0194674674f), v8342, -0.0451302677f), v8342, 0.087973088f);
                                                                        precise float v8365 = mad(mad(v8353, v8339, -0.214532927f), v8339, 1.57079637f);
                                                                        precise float v8366 = sqrt((1.0f - v8342));
                                                                        precise float v8369 = select((-0.0f > v8324), (v8352 * v8344), mad((-v8352), v8344, 3.14159274f));
                                                                        precise float v8378 = mad(v1711, v8198, mad(v1707, v8194, (v1705 * v8212)));
                                                                        precise float v8379 = mad(mad(v8363, v8342, -0.214532927f), v8342, 1.57079637f);
                                                                        precise float v8383 = mad(v1711, v8209, mad(v1707, v8211, (v1705 * v8210)));
                                                                        precise float v8389 = saturate(mad(asfloat(v8302), f16tof32(v8172.w), f16tof32((v8172.w >> 16u))));
                                                                        precise float v8395 = saturate(mad(asfloat(v8304), f16tof32(v6662.z), f16tof32((v6662.z >> 16u))));
                                                                        precise float v8396 = select((-0.0f > v8334), (v8365 * v8356), mad((-v8365), v8356, 3.14159274f));
                                                                        precise float v8407 = mad(v1711, v8226, mad(v1707, v8233, (v1705 * v8234)));
                                                                        precise float v8408 = mad(v1711, v8251, mad(v1707, v8257, (v1705 * v8256)));
                                                                        precise float v8412 = (((v7530.z * v7502) * saturate(mad(v6695, v7541, v7520.z))) * mad(-2.0f, v8389, 3.0f));
                                                                        precise float v8413 = ((saturate(mad((-v8208), v8208, 1.0f)) * v8389) * v8395);
                                                                        precise float v8414 = select((-0.0f > v8336), (v8379 * v8366), mad((-v8379), v8366, 3.14159274f));
                                                                        precise float v8429 = (((saturate(v8383) + saturate(v8378)) + saturate(v8407)) + saturate(v8408));
                                                                        precise float v8434 = (((v8412 * mad(v8395, -2.0f, 3.0f)) * (v8413 * v8413)) * max(0.0f, ((((-6.28318548f + v8361) + v8369) + v8396) + v8414)));
                                                                        precise float v8436 = (((saturate((-v8383)) + saturate((-v8378))) + saturate((-v8407))) + saturate((-v8408)));
                                                                        precise float v8439 = ((0.0397887342f * v8434) * mad(4.0f, saturate(v7516), v8429));
                                                                        precise float v8440 = ((0.0795774683f * v8434) * v8436);
                                                                        precise float v8466, v8467, v8468;
                                                                        if (v7539) {
                                                                            precise float v8449 = ((1.0f / (1.0f - v7515)) * 0.5f);
                                                                            precise float v8457 = mad((-((v8123 * f16tof32(v7532)) * f16tof32((v7558.x >> 16u)))), v8449, 0.5f);
                                                                            float4 v8461 = imageView(NonUniformResourceIndex(min(v7538, 0x0009423eu))).SampleLevel(filter2, float2(mad(((v8124 * f16tof32(v7540)) * f16tof32(v7558.x)), v8449, 0.5f), v8457), 0.0f);
                                                                            v8466 = v8461.x;
                                                                            v8467 = v8461.y;
                                                                            v8468 = v8461.z;
                                                                        } else {
                                                                            v8466 = 1.0f;
                                                                            v8467 = 1.0f;
                                                                            v8468 = 1.0f;
                                                                        }
                                                                        if (v7548) {
                                                                            precise float v8478 = (1.0f / (1.0f - v7515));
                                                                            precise float v8486 = (v7564 * saturate(((-0.5f * v7515) * (f16tof32(v7540) + f16tof32(v7532)))));
                                                                            float4 v8490 = imageView(NonUniformResourceIndex(min(v7547, 0x0009423eu))).SampleLevel(filter1, float2(mad((v8124 * f16tof32(v7558.y)), v8478, v7563), mad((-(v8123 * f16tof32(v7566))), v8478, v7567)), v8486);
                                                                            v8495 = v8434;
                                                                            v8496 = v8439;
                                                                            v8497 = v8440;
                                                                            v8498 = v8466;
                                                                            v8499 = v8467;
                                                                            v8500 = v8468;
                                                                            v8501 = v8490.x;
                                                                            v8502 = v8490.y;
                                                                            v8503 = v8490.z;
                                                                        } else {
                                                                            v8495 = v8434;
                                                                            v8496 = v8439;
                                                                            v8497 = v8440;
                                                                            v8498 = v8466;
                                                                            v8499 = v8467;
                                                                            v8500 = v8468;
                                                                            v8501 = 1.0f;
                                                                            v8502 = 1.0f;
                                                                            v8503 = 1.0f;
                                                                        }
                                                                    } else {
                                                                        v8495 = 0.0f;
                                                                        v8496 = 0.0f;
                                                                        v8497 = 0.0f;
                                                                        v8498 = 1.0f;
                                                                        v8499 = 1.0f;
                                                                        v8500 = 1.0f;
                                                                        v8501 = 1.0f;
                                                                        v8502 = 1.0f;
                                                                        v8503 = 1.0f;
                                                                    }
                                                                    v8505 = v6695;
                                                                    v8506 = v8495;
                                                                    v8507 = v8496;
                                                                    v8508 = v8497;
                                                                    v8509 = v8498;
                                                                    v8510 = v8499;
                                                                    v8511 = v8500;
                                                                    v8512 = v8501;
                                                                    v8513 = v8502;
                                                                    v8514 = v8503;
                                                                } else {
                                                                    float4 v7864 = records0.Load<float4>(v6648);
                                                                    precise float v7870 = (v6693 * v6698);
                                                                    precise float v7871 = (v6693 * v6699);
                                                                    precise float v7872 = (v6693 * v6702);
                                                                    precise float v7876 = mad(-0.5f, v6693, -0.0f);
                                                                    precise float v7877 = mad(v6698, v7876, v7864.y);
                                                                    precise float v7878 = mad(v6699, v7876, v7864.x);
                                                                    precise float v7879 = mad(v6702, v7876, v7864.z);
                                                                    precise float v7886 = mad((v751 - v7879), v7872, mad((v754 - v7878), v7871, ((v755 - v7877) * v7870)));
                                                                    precise float v7889 = select((v7886 == 0.0f), 0.0f, (v7886 * (1.0f / mad(v7872, v7872, mad(v7871, v7871, (v7870 * v7870))))));
                                                                    precise float v7890 = saturate(v7889);
                                                                    precise float v7891 = mad(v7890, v7870, v7877);
                                                                    precise float v7892 = mad(v7890, v7871, v7878);
                                                                    precise float v7893 = mad(v7890, v7872, v7879);
                                                                    precise float v7894 = (v7891 - v755);
                                                                    precise float v7895 = (v7892 - v754);
                                                                    precise float v7896 = (v7893 - v751);
                                                                    precise float v7901 = mad(v7896, v7896, mad(v7895, v7895, (v7894 * v7894)));
                                                                    precise float v7903 = rsqrt(max(v7901, 1.17549435e-38f));
                                                                    precise float v7914 = select((v7512 == 0.0f), 0.0f, (v7512 * (1.0f / (v7901 + v6594))));
                                                                    precise float v7918 = mad(v1711, (v7896 * v7903), mad(v1707, (v7895 * v7903), (v1705 * (v7894 * v7903))));
                                                                    precise float v7920 = (0.00392156886f * float((v7522 >> 24u)));
                                                                    uint v7925 = asuint(sqrt(abs(v7918)));
                                                                    precise float v7926 = mad(v7920, (v7864.y - v7891), v7894);
                                                                    precise float v7928 = mad(v7920, (v7864.x - v7892), v7895);
                                                                    precise float v7931 = mad(v7920, (v7864.z - v7893), v7896);
                                                                    uint v7933 = select((0.0f > v7918), (v7925 ^ 0x80000000u), v7925);
                                                                    float4 v7937 = image8.SampleLevel(filter2, float2(mad(asfloat(v7933), 0.5f, 0.5f), sqrt(saturate(mad(0.0101010101f, rsqrt(v7914), -0.0101010101f)))), 0.0f);
                                                                    precise float v7941 = (v7901 * f16tof32(asuint(v7864.w)));
                                                                    precise float v7944 = saturate(mad((-v7941), v7941, 1.0f));
                                                                    precise float v7952 = ((v7530.z * v7914) * (((v7944 * v7944) * v7502) * saturate(mad(v7541, v7901, v7520.z))));
                                                                    precise float v7957 = mad((-v6706), v7931, (-mad(v6703, v7928, (v6705 * v7926))));
                                                                    precise float v7958 = mad(v6702, v7931, mad(v6699, v7928, (v6698 * v7926)));
                                                                    precise float v7959 = mad(v6710, v7931, mad(v6714, v7928, (v6716 * v7926)));
                                                                    precise float v7960 = (v7952 * v7937.y);
                                                                    precise float v7961 = (v7952 * v7937.x);
                                                                    if (v7539) {
                                                                        precise float v7964 = abs(v7959);
                                                                        precise float v7965 = abs(v7957);
                                                                        precise float v7966 = abs(v7958);
                                                                        bool v7969 = and((v7966 >= v7964), (v7966 >= v7965));
                                                                        bool v7970 = (v7965 >= v7964);
                                                                        precise float v7971 = select(v7970, v7957, v7959);
                                                                        precise float v7972 = select(v7969, v7958, v7971);
                                                                        bool v7974 = (v7958 < 0.0f);
                                                                        bool v7975 = (v7959 < 0.0f);
                                                                        precise float v7977 = (-v7958);
                                                                        precise float v7978 = select(v7974, (-v7959), v7959);
                                                                        precise float v7979 = select(v7975, v7958, v7977);
                                                                        precise float v7980 = select(v7970, v7959, v7979);
                                                                        precise float v7981 = select(v7969, v7978, v7980);
                                                                        bool v7982 = (v7957 < 0.0f);
                                                                        precise float v7983 = (-v7957);
                                                                        precise float v7984 = select(v7982, v7977, v7958);
                                                                        precise float v7985 = select(v7970, v7984, v7983);
                                                                        precise float v7986 = select(v7969, v7983, v7985);
                                                                        precise float v7988 = (1.0f / abs((v7972 * 2.0f)));
                                                                        uint v7989 = select(v7974, 5u, 4u);
                                                                        uint v7990 = select(v7982, 3u, 2u);
                                                                        uint v7991 = select(v7975, 1u, 0u);
                                                                        uint v7992 = select(v7970, v7990, v7991);
                                                                        uint v7993 = select(v7969, v7989, v7992);
                                                                        precise float v8001 = mad(((v7981 * v7988) + 1.5f), 2.0f, -3.0f);
                                                                        precise float v8002 = mad(((v7986 * v7988) + 1.5f), 2.0f, -3.0f);
                                                                        precise float v8003 = (-v8001);
                                                                        precise float v8004 = (-v8002);
                                                                        bool v8005 = (v7993 == 1u);
                                                                        precise float v8006 = select(v8005, -1.0f, 1.0f);
                                                                        bool v8007 = (v7993 == 2u);
                                                                        bool v8008 = (v7993 == 3u);
                                                                        bool v8010 = (v7993 == 4u);
                                                                        precise float v8012 = select(or(v8010, or(v8008, v8007)), v8001, v8006);
                                                                        bool v8013 = (v7993 == 5u);
                                                                        precise float v8014 = select(v8013, v8003, v8012);
                                                                        precise float v8015 = select(v8007, 1.0f, v8004);
                                                                        precise float v8016 = select(v8008, -1.0f, v8015);
                                                                        precise float v8017 = select(v8005, v8001, v8003);
                                                                        precise float v8018 = select(v8007, v8002, v8017);
                                                                        precise float v8019 = select(v8008, v8004, v8018);
                                                                        precise float v8020 = select(v8010, 1.0f, v8019);
                                                                        precise float v8021 = select(v8013, -1.0f, v8020);
                                                                        float4 v8022 = cubeView(NonUniformResourceIndex(min(v7538, 0x0009423eu))).SampleLevel(filter2, float3(v8014, v8016, v8021), 0.0f);
                                                                        v8027 = v7901;
                                                                        v8028 = v7958;
                                                                        v8029 = v7959;
                                                                        v8030 = v7957;
                                                                        v8031 = v7952;
                                                                        v8032 = v7961;
                                                                        v8033 = v7960;
                                                                        v8034 = v8022.x;
                                                                        v8035 = v8022.y;
                                                                        v8036 = v8022.z;
                                                                    } else {
                                                                        v8027 = v7901;
                                                                        v8028 = v7958;
                                                                        v8029 = v7959;
                                                                        v8030 = v7957;
                                                                        v8031 = v7952;
                                                                        v8032 = v7961;
                                                                        v8033 = v7960;
                                                                        v8034 = 1.0f;
                                                                        v8035 = 1.0f;
                                                                        v8036 = 1.0f;
                                                                    }
                                                                    if (v7548) {
                                                                        v8039 = abs(v8029);
                                                                        v8040 = abs(v8030);
                                                                        v8041 = abs(v8028);
                                                                        v8044 = and((v8041 >= v8039), (v8041 >= v8040));
                                                                        v8045 = (v8040 >= v8039);
                                                                        v8046 = select(v8045, v8030, v8029);
                                                                        v8047 = select(v8044, v8028, v8046);
                                                                        v8049 = (v8028 < 0.0f);
                                                                        v8050 = (v8029 < 0.0f);
                                                                        v8052 = (-v8028);
                                                                        v8053 = select(v8049, (-v8029), v8029);
                                                                        v8054 = select(v8050, v8028, v8052);
                                                                        v8055 = select(v8045, v8029, v8054);
                                                                        v8056 = select(v8044, v8053, v8055);
                                                                        v8057 = (v8030 < 0.0f);
                                                                        v8058 = (-v8030);
                                                                        v8059 = select(v8057, v8052, v8028);
                                                                        v8060 = select(v8045, v8059, v8058);
                                                                        v8061 = select(v8044, v8058, v8060);
                                                                        v8063 = (1.0f / abs((v8047 * 2.0f)));
                                                                        v8064 = select(v8049, 5u, 4u);
                                                                        v8065 = select(v8057, 3u, 2u);
                                                                        v8066 = select(v8050, 1u, 0u);
                                                                        v8067 = select(v8045, v8065, v8066);
                                                                        v8068 = select(v8044, v8064, v8067);
                                                                        v8077 = mad(((v8056 * v8063) + 1.5f), 2.0f, -3.0f);
                                                                        v8078 = mad(((v8061 * v8063) + 1.5f), 2.0f, -3.0f);
                                                                        v8079 = (-v8077);
                                                                        v8080 = (-v8078);
                                                                        v8081 = (v8068 == 1u);
                                                                        v8082 = select(v8081, -1.0f, 1.0f);
                                                                        v8083 = (v8068 == 2u);
                                                                        v8084 = (v8068 == 3u);
                                                                        v8086 = (v8068 == 4u);
                                                                        v8088 = select(or(v8086, or(v8084, v8083)), v8077, v8082);
                                                                        v8089 = (v8068 == 5u);
                                                                        v8090 = select(v8089, v8079, v8088);
                                                                        v8091 = select(v8083, 1.0f, v8080);
                                                                        v8092 = select(v8084, -1.0f, v8091);
                                                                        v8093 = select(v8081, v8077, v8079);
                                                                        v8094 = select(v8083, v8078, v8093);
                                                                        v8095 = select(v8084, v8080, v8094);
                                                                        v8096 = select(v8086, 1.0f, v8095);
                                                                        v8097 = select(v8089, -1.0f, v8096);
                                                                        v8098 = cubeView(NonUniformResourceIndex(min(v7547, 0x0009423eu))).SampleLevel(filter5, float3(v8090, v8092, v8097), (40.0f * v7511));
                                                                        v8505 = v8027;
                                                                        v8506 = v8031;
                                                                        v8507 = v8032;
                                                                        v8508 = v8033;
                                                                        v8509 = v8034;
                                                                        v8510 = v8035;
                                                                        v8511 = v8036;
                                                                        v8512 = v8098.x;
                                                                        v8513 = v8098.y;
                                                                        v8514 = v8098.z;
                                                                    } else {
                                                                        v8505 = v8027;
                                                                        v8506 = v8031;
                                                                        v8507 = v8032;
                                                                        v8508 = v8033;
                                                                        v8509 = v8034;
                                                                        v8510 = v8035;
                                                                        v8511 = v8036;
                                                                        v8512 = 1.0f;
                                                                        v8513 = 1.0f;
                                                                        v8514 = 1.0f;
                                                                    }
                                                                }
                                                            } else {
                                                                uint v7750 = asuint(sqrt(abs(v7516)));
                                                                uint v7755 = select((0.0f > v7516), (v7750 ^ 0x80000000u), v7750);
                                                                precise float v7759 = select((v7512 == 0.0f), 0.0f, ((1.0f / (v6695 + v6594)) * v7512));
                                                                uint v7771 = records0.Load(min(((v6643 + 12u) + v6646), 0x7fffffc0u));
                                                                float4 v7774 = image8.SampleLevel(filter2, float2(mad(asfloat(v7755), 0.5f, 0.5f), sqrt(saturate(mad(0.0101010101f, rsqrt(v7759), -0.0101010101f)))), 0.0f);
                                                                precise float v7780 = (f16tof32(v7771) * v6695);
                                                                precise float v7781 = mad(v6710, v6718, mad(v6714, v6712, (v6716 * v6717)));
                                                                precise float v7784 = saturate(mad((-v7780), v7780, 1.0f));
                                                                precise float v7790 = ((v7530.z * v7759) * (((v7784 * v7784) * v7502) * saturate(mad(v6695, v7541, v7520.z))));
                                                                precise float v7793 = mad((-v6706), v6718, (-mad(v6703, v6712, (v6705 * v6717))));
                                                                precise float v7794 = mad(v6702, v6718, mad(v6699, v6712, (v6698 * v6717)));
                                                                precise float v7795 = (v7790 * v7774.y);
                                                                precise float v7796 = (v7790 * v7774.x);
                                                                if (v7539) {
                                                                    precise float v7799 = abs(v7781);
                                                                    precise float v7800 = abs(v7793);
                                                                    precise float v7801 = abs(v7794);
                                                                    bool v7804 = and((v7801 >= v7799), (v7801 >= v7800));
                                                                    bool v7805 = (v7800 >= v7799);
                                                                    precise float v7806 = select(v7805, v7793, v7781);
                                                                    precise float v7807 = select(v7804, v7794, v7806);
                                                                    bool v7809 = (v7794 < 0.0f);
                                                                    bool v7810 = (v7781 < 0.0f);
                                                                    precise float v7812 = (-v7794);
                                                                    precise float v7813 = select(v7809, (-v7781), v7781);
                                                                    precise float v7814 = select(v7810, v7794, v7812);
                                                                    precise float v7815 = select(v7805, v7781, v7814);
                                                                    precise float v7816 = select(v7804, v7813, v7815);
                                                                    bool v7817 = (v7793 < 0.0f);
                                                                    precise float v7818 = (-v7793);
                                                                    precise float v7819 = select(v7817, v7812, v7794);
                                                                    precise float v7820 = select(v7805, v7819, v7818);
                                                                    precise float v7821 = select(v7804, v7818, v7820);
                                                                    precise float v7823 = (1.0f / abs((v7807 * 2.0f)));
                                                                    uint v7824 = select(v7809, 5u, 4u);
                                                                    uint v7825 = select(v7817, 3u, 2u);
                                                                    uint v7826 = select(v7810, 1u, 0u);
                                                                    uint v7827 = select(v7805, v7825, v7826);
                                                                    uint v7828 = select(v7804, v7824, v7827);
                                                                    precise float v7836 = mad(((v7816 * v7823) + 1.5f), 2.0f, -3.0f);
                                                                    precise float v7837 = mad(((v7821 * v7823) + 1.5f), 2.0f, -3.0f);
                                                                    precise float v7838 = (-v7836);
                                                                    precise float v7839 = (-v7837);
                                                                    bool v7840 = (v7828 == 1u);
                                                                    precise float v7841 = select(v7840, -1.0f, 1.0f);
                                                                    bool v7842 = (v7828 == 2u);
                                                                    bool v7843 = (v7828 == 3u);
                                                                    bool v7845 = (v7828 == 4u);
                                                                    precise float v7847 = select(or(v7845, or(v7843, v7842)), v7836, v7841);
                                                                    bool v7848 = (v7828 == 5u);
                                                                    precise float v7849 = select(v7848, v7838, v7847);
                                                                    precise float v7850 = select(v7842, 1.0f, v7839);
                                                                    precise float v7851 = select(v7843, -1.0f, v7850);
                                                                    precise float v7852 = select(v7840, v7836, v7838);
                                                                    precise float v7853 = select(v7842, v7837, v7852);
                                                                    precise float v7854 = select(v7843, v7839, v7853);
                                                                    precise float v7855 = select(v7845, 1.0f, v7854);
                                                                    precise float v7856 = select(v7848, -1.0f, v7855);
                                                                    float4 v7857 = cubeView(NonUniformResourceIndex(min(v7538, 0x0009423eu))).SampleLevel(filter2, float3(v7849, v7851, v7856), 0.0f);
                                                                    v8027 = v6695;
                                                                    v8028 = v7794;
                                                                    v8029 = v7781;
                                                                    v8030 = v7793;
                                                                    v8031 = v7790;
                                                                    v8032 = v7796;
                                                                    v8033 = v7795;
                                                                    v8034 = v7857.x;
                                                                    v8035 = v7857.y;
                                                                    v8036 = v7857.z;
                                                                } else {
                                                                    v8027 = v6695;
                                                                    v8028 = v7794;
                                                                    v8029 = v7781;
                                                                    v8030 = v7793;
                                                                    v8031 = v7790;
                                                                    v8032 = v7796;
                                                                    v8033 = v7795;
                                                                    v8034 = 1.0f;
                                                                    v8035 = 1.0f;
                                                                    v8036 = 1.0f;
                                                                }
                                                                if (v7548) {
                                                                    v8039 = abs(v8029);
                                                                    v8040 = abs(v8030);
                                                                    v8041 = abs(v8028);
                                                                    v8044 = and((v8041 >= v8039), (v8041 >= v8040));
                                                                    v8045 = (v8040 >= v8039);
                                                                    v8046 = select(v8045, v8030, v8029);
                                                                    v8047 = select(v8044, v8028, v8046);
                                                                    v8049 = (v8028 < 0.0f);
                                                                    v8050 = (v8029 < 0.0f);
                                                                    v8052 = (-v8028);
                                                                    v8053 = select(v8049, (-v8029), v8029);
                                                                    v8054 = select(v8050, v8028, v8052);
                                                                    v8055 = select(v8045, v8029, v8054);
                                                                    v8056 = select(v8044, v8053, v8055);
                                                                    v8057 = (v8030 < 0.0f);
                                                                    v8058 = (-v8030);
                                                                    v8059 = select(v8057, v8052, v8028);
                                                                    v8060 = select(v8045, v8059, v8058);
                                                                    v8061 = select(v8044, v8058, v8060);
                                                                    v8063 = (1.0f / abs((v8047 * 2.0f)));
                                                                    v8064 = select(v8049, 5u, 4u);
                                                                    v8065 = select(v8057, 3u, 2u);
                                                                    v8066 = select(v8050, 1u, 0u);
                                                                    v8067 = select(v8045, v8065, v8066);
                                                                    v8068 = select(v8044, v8064, v8067);
                                                                    v8077 = mad(((v8056 * v8063) + 1.5f), 2.0f, -3.0f);
                                                                    v8078 = mad(((v8061 * v8063) + 1.5f), 2.0f, -3.0f);
                                                                    v8079 = (-v8077);
                                                                    v8080 = (-v8078);
                                                                    v8081 = (v8068 == 1u);
                                                                    v8082 = select(v8081, -1.0f, 1.0f);
                                                                    v8083 = (v8068 == 2u);
                                                                    v8084 = (v8068 == 3u);
                                                                    v8086 = (v8068 == 4u);
                                                                    v8088 = select(or(v8086, or(v8084, v8083)), v8077, v8082);
                                                                    v8089 = (v8068 == 5u);
                                                                    v8090 = select(v8089, v8079, v8088);
                                                                    v8091 = select(v8083, 1.0f, v8080);
                                                                    v8092 = select(v8084, -1.0f, v8091);
                                                                    v8093 = select(v8081, v8077, v8079);
                                                                    v8094 = select(v8083, v8078, v8093);
                                                                    v8095 = select(v8084, v8080, v8094);
                                                                    v8096 = select(v8086, 1.0f, v8095);
                                                                    v8097 = select(v8089, -1.0f, v8096);
                                                                    v8098 = cubeView(NonUniformResourceIndex(min(v7547, 0x0009423eu))).SampleLevel(filter5, float3(v8090, v8092, v8097), (40.0f * v7511));
                                                                    v8505 = v8027;
                                                                    v8506 = v8031;
                                                                    v8507 = v8032;
                                                                    v8508 = v8033;
                                                                    v8509 = v8034;
                                                                    v8510 = v8035;
                                                                    v8511 = v8036;
                                                                    v8512 = v8098.x;
                                                                    v8513 = v8098.y;
                                                                    v8514 = v8098.z;
                                                                } else {
                                                                    v8505 = v8027;
                                                                    v8506 = v8031;
                                                                    v8507 = v8032;
                                                                    v8508 = v8033;
                                                                    v8509 = v8034;
                                                                    v8510 = v8035;
                                                                    v8511 = v8036;
                                                                    v8512 = 1.0f;
                                                                    v8513 = 1.0f;
                                                                    v8514 = 1.0f;
                                                                }
                                                            }
                                                        } else {
                                                            precise float v7571 = float((v7552.x >> 24u));
                                                            precise float v7573 = mad(v6698, v7515, (-v6673));
                                                            precise float v7575 = mad(v6699, v7515, (-v6674));
                                                            precise float v7578 = mad(v6702, v7515, (-v6675));
                                                            precise float v7579 = (0.00392156886f * v7571);
                                                            precise float v7581 = mad(v7579, v6698, v6673);
                                                            precise float v7582 = mad(v7579, v6699, v6674);
                                                            precise float v7583 = mad(v7579, v6702, v6675);
                                                            precise float v7587 = (v6698 * v6717);
                                                            precise float v7590 = f16tof32((v7552.y >> 16u));
                                                            uint v7606 = asuint(sqrt(abs(v7516)));
                                                            precise float v7610 = mad(-0.00392156886f, v7571, v7517);
                                                            precise float v7611 = (1.0f / ((v7512 + v6594) + mad(v7583, v7583, mad(v7582, v7582, (v7581 * v7581)))));
                                                            uint v7614 = select((0.0f > v7516), (v7606 ^ 0x80000000u), v7606);
                                                            precise float v7617 = saturate((max(0.0f, (v7517 - f16tof32((v7537 >> 16u)))) * f16tof32(v7537)));
                                                            precise float v7621 = select((v7512 == 0.0f), 0.0f, (v7512 * v7611));
                                                            precise float v7629 = mad(((v7617 * v7617) * (f16tof32(v7552.y) - v7590)), mad(v7617, -2.0f, 3.0f), v7590);
                                                            precise float v7633 = saturate((v7629 * sqrt(mad(v7578, v7578, mad(v7575, v7575, (v7573 * v7573))))));
                                                            float4 v7635 = image8.SampleLevel(filter2, float2(mad(asfloat(v7614), 0.5f, 0.5f), sqrt(saturate(mad(0.0101010101f, rsqrt(v7621), -0.0101010101f)))), 0.0f);
                                                            uint4 v7638 = records0.Load4(v6648);
                                                            uint4 v7640 = records0.Load4(v6655);
                                                            precise float v7643 = (f16tof32(v7638.w) * v6695);
                                                            precise float v7647 = mad(saturate(mad((-v6702), v6718, mad(v6699, (-v6712), (-v7587)))), f16tof32(v7640.w), f16tof32((v7640.w >> 16u)));
                                                            precise float v7648 = saturate(v7647);
                                                            precise float v7651 = saturate(mad((-v7643), v7643, 1.0f));
                                                            precise float v7652 = (v7648 * v7648);
                                                            precise float v7653 = (-v7648);
                                                            precise float v7660 = mad((v7652 * v7652), mad(v7653, v7648, mad(v7653, v7648, 3.0f)), mad(v7648, v7653, v7648));
                                                            precise float v7664 = ((((v7651 * v7651) * v7502) * saturate(mad(v6695, v7541, v7520.z))) * v7648);
                                                            precise float v7669 = ((v7530.z * v7621) * ((v7664 * v7660) * mad((-(v7633 * v7633)), mad(v7633, -2.0f, 3.0f), 1.0f)));
                                                            precise float v7670 = (v7669 * v7635.y);
                                                            precise float v7671 = (v7669 * v7635.x);
                                                            precise float v7710, v7711, v7712;
                                                            if (v7539) {
                                                                precise float v7689 = (1.0f / (f16tof32((v6662.z >> 16u)) * mad(v6702, v6718, mad(v6699, v6712, v7587))));
                                                                precise float v7690 = f16tof32(v6662.z);
                                                                precise float v7691 = (mad(v6706, v6718, mad(v6703, v6712, (v6705 * v6717))) * v7690);
                                                                precise float v7692 = (v7690 * mad(v6710, v6718, mad(v6714, v6712, (v6716 * v6717))));
                                                                precise float v7695 = select((v7691 == 0.0f), 0.0f, (v7691 * v7689));
                                                                precise float v7698 = select((v7692 == 0.0f), 0.0f, (v7692 * v7689));
                                                                float4 v7705 = imageView(NonUniformResourceIndex(min(v7538, 0x0009423eu))).SampleLevel(filter0, float2(mad((f16tof32(v7558.x) * 0.5f), v7698, 0.5f), mad(mad(f16tof32((v7558.x >> 16u)), -0.5f, -0.0f), v7695, 0.5f)), 0.0f);
                                                                v7710 = v7705.x;
                                                                v7711 = v7705.y;
                                                                v7712 = v7705.z;
                                                            } else {
                                                                v7710 = 1.0f;
                                                                v7711 = 1.0f;
                                                                v7712 = 1.0f;
                                                            }
                                                            if (v7548) {
                                                                precise float v7717 = (-v7582);
                                                                precise float v7723 = (-v7583);
                                                                precise float v7726 = (1.0f / (1.0f + v7610));
                                                                precise float v7731 = (mad(v7723, v6706, mad(v7717, v6703, (-(v7581 * v6705)))) * f16tof32(v7566));
                                                                precise float v7733 = (mad(v7723, v6710, mad(v7717, v6714, (-(v7581 * v6716)))) * f16tof32(v7558.y));
                                                                float4 v7741 = imageView(NonUniformResourceIndex(min(v7547, 0x0009423eu))).SampleLevel(filter1, float2(mad(v7733, v7726, v7563), mad((-v7731), v7726, v7567)), (v7564 * saturate((f16tof32(v7532) * v7610))));
                                                                v8505 = v6695;
                                                                v8506 = v7669;
                                                                v8507 = v7671;
                                                                v8508 = v7670;
                                                                v8509 = v7710;
                                                                v8510 = v7711;
                                                                v8511 = v7712;
                                                                v8512 = v7741.x;
                                                                v8513 = v7741.y;
                                                                v8514 = v7741.z;
                                                            } else {
                                                                v8505 = v6695;
                                                                v8506 = v7669;
                                                                v8507 = v7671;
                                                                v8508 = v7670;
                                                                v8509 = v7710;
                                                                v8510 = v7711;
                                                                v8511 = v7712;
                                                                v8512 = 1.0f;
                                                                v8513 = 1.0f;
                                                                v8514 = 1.0f;
                                                            }
                                                        }
                                                        precise float v8520 = (0.00392156886f * float(((asuint(v7530.y) >> 9u) & 255u)));
                                                        float4 v8529 = records3.Load<float4>((((v6656.x & 511u) << 4u) + ((biasWords.x >> 22u) & 12u)));
                                                        precise float v8534 = (v8529.x * v8529.w);
                                                        precise float v8535 = (v8529.y * v8529.w);
                                                        precise float v8536 = (v8529.z * v8529.w);
                                                        precise float v8576, v8577, v8578;
                                                        if (v7539) {
                                                            uint v8539 = (v7552.x & 0x00ffffffu);
                                                            precise float v8560, v8561, v8562;
                                                            if (v8539 == 0u) {
                                                                v8560 = v8509;
                                                                v8561 = v8510;
                                                                v8562 = v8511;
                                                            } else {
                                                                precise float v8542 = (1.0f - v8510);
                                                                precise float v8557 = (saturate(mad(0.00392156886f, float(((v8539 >> 8u) & 255u)), v8542)) * v8509);
                                                                v8560 = (saturate(mad(0.00392156886f, float((v7552.x & 255u)), v8542)) * v8509);
                                                                v8561 = v8557;
                                                                v8562 = (saturate(mad(0.00392156886f, float((v8539 >> 16u)), v8542)) * v8509);
                                                            }
                                                            precise float v8565 = saturate(mad(f16tof32(asuint(v7520.y)), v8505, v7497));
                                                            v8576 = (mad(v8565, (1.0f - v8562), v8562) * v8536);
                                                            v8577 = (mad(v8565, (1.0f - v8561), v8561) * v8535);
                                                            v8578 = (mad(v8565, (1.0f - v8560), v8560) * v8534);
                                                        } else {
                                                            v8576 = v8536;
                                                            v8577 = v8535;
                                                            v8578 = v8534;
                                                        }
                                                        bool v8580 = (((lightFlags >> 18u) & 1u) == 1u);
                                                        bool v8581 = and(v6596, v840);
                                                        precise float v8586 = min(max(0.100000001f, ((1.0f / max(9.99999975e-05f, v6718)) * v6595)), v6711);
                                                        precise float v8587 = select(v8581, v8586, v6711);
                                                        bool v8588 = or(v8580, v8581);
                                                        precise float v8593 = select(v8588, exp2(((-1.44269502f * v6367) * v8587)), 1.0f);
                                                        precise float v8595 = select(v8588, exp2(((-1.44269502f * v6364) * v8587)), 1.0f);
                                                        precise float v8597 = select(v8588, exp2(((-1.44269502f * v6370) * v8587)), 1.0f);
                                                        bool v8599 = select(v8580, v8581, (v6596 != true));
                                                        precise float v8625, v8626, v8627;
                                                        if (v8599) {
                                                            v8625 = v8597;
                                                            v8626 = v8593;
                                                            v8627 = v8595;
                                                        } else {
                                                            precise float v8601 = select(v8580, -1.0f, 1.0f);
                                                            precise float v8603 = max(0.0f, (v8601 * v6718));
                                                            bool v8604 = select(v8580, false, v8581);
                                                            precise float v8615;
                                                            if (v8604) {
                                                                precise float v8609 = (1.0f - v8603);
                                                                precise float v8610 = (v8609 * v8609);
                                                                v8615 = mad(((v8610 * v8610) * v8609), -0.980000019f, 0.980000019f);
                                                            } else {
                                                                v8615 = ((v8603 * v8603) * v8603);
                                                            }
                                                            bool v8617 = (v8615 == 0.0f);
                                                            precise float v8618 = select(v8617, 0.0f, (v8615 * v8595));
                                                            precise float v8620 = select(v8617, 0.0f, (v8615 * v8593));
                                                            precise float v8622 = select(v8617, 0.0f, (v8615 * v8597));
                                                            v8625 = v8622;
                                                            v8626 = v8620;
                                                            v8627 = v8618;
                                                        }
                                                        precise float v8628 = (v8626 * v8577);
                                                        precise float v8629 = (v8627 * v8578);
                                                        precise float v8630 = (v8625 * v8576);
                                                        precise float v8638 = select(v7548, (v8629 * mad(v8520, (-1.0f + v8512), 1.0f)), v8629);
                                                        precise float v8639 = select(v7548, (v8628 * mad(v8520, (-1.0f + v8513), 1.0f)), v8628);
                                                        precise float v8640 = select(v7548, (v8630 * mad(v8520, (-1.0f + v8514), 1.0f)), v8630);
                                                        v8642 = v8640;
                                                        v8643 = v8506;
                                                        v8644 = v8507;
                                                        v8645 = v8639;
                                                        v8646 = v8638;
                                                        v8647 = ((0.00392156886f * v8508) * float(((v7527 >> 16u) & 255u)));
                                                    } else {
                                                        v8642 = 0.0f;
                                                        v8643 = 0.0f;
                                                        v8644 = 0.0f;
                                                        v8645 = 0.0f;
                                                        v8646 = 0.0f;
                                                        v8647 = 0.0f;
                                                    }
                                                } else {
                                                    v8642 = 0.0f;
                                                    v8643 = 0.0f;
                                                    v8644 = 0.0f;
                                                    v8645 = 0.0f;
                                                    v8646 = 0.0f;
                                                    v8647 = 0.0f;
                                                }
                                                bool v8648 = (0.0f < v8643);
                                                bool v8650 = and((0.0f < v6585), and((16u == v1695), v840));
                                                precise float v8653 = select(v8650, (0.954929531f * v6585), 0.0f);
                                                precise float v8655 = select(v8650, (0.318309873f * asfloat(v1694)), 0.318309873f);
                                                precise float v8656 = mad(v8655, v8644, (v8653 * v8647));
                                                precise float v8659 = select(v8648, mad(v8656, (v8646 * v6579), v6633), v6633);
                                                precise float v8661 = select(v8648, mad(v8656, (v8645 * v6579), v6632), v6632);
                                                precise float v8663 = select(v8648, mad(v8656, (v8642 * v6579), v6631), v6631);
                                                v8665 = v8663;
                                                v8666 = v8661;
                                                v8667 = v8659;
                                            } else {
                                                v8665 = v6631;
                                                v8666 = v6632;
                                                v8667 = v6633;
                                            }
                                            if (v6634 == v6637) {
                                                break;
                                            }
                                            uint v8671 = (v6630 + 1u);
                                            if (v8671 < 4096u) {
                                                uint next6634 = (v6637 ^ v6634);
                                                v6630 = v8671;
                                                v6631 = v8665;
                                                v6632 = v8666;
                                                v6633 = v8667;
                                                v6634 = next6634;
                                                continue;
                                            }
                                            return;
                                        }
                                        v8676 = v8665;
                                        v8677 = v8666;
                                        v8678 = v8667;
                                    }
                                    uint v8679 = (v6602 + 1u);
                                    if (v8679 == 8u) {
                                        break;
                                    }
                                    v6602 = v8679;
                                    v6603 = v8676;
                                    v6604 = v8677;
                                    v6605 = v8678;
                                }
                                v8683 = v8676;
                                v8684 = v8677;
                                v8685 = v8678;
                            } else {
                                v8683 = v6575;
                                v8684 = v6576;
                                v8685 = v6577;
                            }
                            precise float v8686 = (v8685 + v5511);
                            precise float v8687 = (v8684 + v5509);
                            precise float v8688 = (v8683 + v5508);
                            if ((v733 & 2u) == 0u) {
                                v9142 = v1694;
                                v9143 = v1695;
                                v9144 = v6147;
                                v9145 = v6375;
                                v9146 = v6412;
                                v9147 = v6430;
                                v9148 = v6152;
                                v9149 = v8688;
                                v9150 = v8687;
                                v9151 = v8686;
                            } else {
                                uint v8695 = params1.Load((1804u + (biasWords.x & 12u)));
                                bool v8700 = select((((v8695 >> 4u) & 1u) == 1u), or(v834, v647), true);
                                uint v9129, v9130, v9132, v9133, v9134, v9135;
                                precise float v9131, v9136, v9137, v9138;
                                if (v8700) {
                                    v9129 = v1694;
                                    v9130 = v1695;
                                    v9131 = v6147;
                                    v9132 = v6375;
                                    v9133 = v6412;
                                    v9134 = v6430;
                                    v9135 = v6152;
                                    v9136 = v8688;
                                    v9137 = v8687;
                                    v9138 = v8686;
                                } else {
                                    precise float v8712 = mad(-16.0f, float(int(uint(int((-0.0625f * v256.x))))), ((-8.0f + v754) - v256.x));
                                    precise float v8713 = mad(-16.0f, float(int(uint(int((-0.0625f * v256.y))))), ((-8.0f + v755) - v256.y));
                                    uint v8723 = (15u + uint(int(ceil((0.0625f * v8712)))));
                                    uint v8724 = (15u + uint(int(ceil((0.0625f * v8713)))));
                                    uint v8725 = (1u + uint(int(ceil((0.0625f * v757)))));
                                    if (int(0xffffffffu) >= int(((v8724 | v8723) | v8725))) {
                                        v9129 = v1694;
                                        v9130 = v1695;
                                        v9131 = v6147;
                                        v9132 = v6375;
                                        v9133 = v8723;
                                        v9134 = v8724;
                                        v9135 = v8725;
                                        v9136 = v8688;
                                        v9137 = v8687;
                                        v9138 = v8686;
                                    } else {
                                        bool v8734 = and((int(15u) > int(v8725)), and((int(30u) > int(v8724)), (int(30u) > int(v8723))));
                                        if (v8734) {
                                            uint v8740 = (((v8724 * 30u) + v8723) + (900u * v8725));
                                            uint v8741 = (v8740 * 20u);
                                            uint v8746 = ((biasWords.x >> 16u) & 12u);
                                            uint v8747 = (0x7fffffc0u - v8746);
                                            uint v8750 = records6.Load((min((v8741 + 16u), v8747) + v8746));
                                            uint v8882, v8883;
                                            if (0u == v8750) {
                                                v8882 = 0xffffffffu;
                                                v8883 = 0u;
                                            } else {
                                                uint v8757 = ((biasWords.x >> 18u) & 12u);
                                                uint v8759 = 0u;
                                                uint v8760 = 0u;
                                                uint v8761 = 0xffffffffu;
                                                uint v8762 = 0u;
                                                precise float v8763 = 0.0f;
                                                uint v8873, v8874;
                                                [loop] while (true) {
                                                    uint v8769 = records6.Load((min((v8741 + ((v8760 << 1u) & 0xfffffffcu)), v8747) + v8746));
                                                    uint v8773 = ((v8769 >> (((v8760 << 4u) & 16u) & 31u)) & 2047u);
                                                    uint v8774 = (v8773 * 92u);
                                                    float3 v8776 = records5.Load<float3>((v8774 + v8757));
                                                    float3 v8782 = records5.Load<float3>(((v8774 + 16u) + v8757));
                                                    precise float v8788 = records5.Load<float>(((v8774 + 12u) + v8757));
                                                    precise float v8792 = records5.Load<float>(((v8774 + 44u) + v8757));
                                                    precise float v8796 = records5.Load<float>(((v8774 + 52u) + v8757));
                                                    float4 v8800 = records5.Load<float4>(((v8774 + 64u) + v8757));
                                                    precise float v8807 = records5.Load<float>(((v8774 + 56u) + v8757));
                                                    precise float v8809 = (v8776.y - v755);
                                                    precise float v8810 = (v8776.x - v754);
                                                    precise float v8811 = (v8776.z - v751);
                                                    precise float v8820 = mad(v8811, v8811, mad(v8810, v8810, (v8809 * v8809)));
                                                    precise float v8822 = rsqrt(max(v8820, 1.17549435e-38f));
                                                    precise float v8830 = abs(v8788);
                                                    precise float v8833 = mad((-v8782.z), (v8811 * v8822), mad(v8782.x, (-(v8810 * v8822)), (-(v8782.y * (v8809 * v8822)))));
                                                    precise float v8838 = saturate(((saturate(v8833) - v8792) * v8796));
                                                    precise float v8841 = select((v8820 == 0.0f), 0.0f, ((1.0f / (v8830 * v8830)) * v8820));
                                                    precise float v8842 = (-v8838);
                                                    precise float v8844 = (v8838 * v8838);
                                                    precise float v8850 = saturate(mad((-v8841), v8841, 1.0f));
                                                    precise float v8851 = mad((v8844 * v8844), mad(v8842, v8838, mad(v8842, v8838, 3.0f)), mad(v8838, v8842, v8838));
                                                    bool v8853 = or((abs(v8800.z) > 0.0f), or((abs(v8800.y) > 0.0f), (abs(v8800.x) > 0.0f)));
                                                    precise float v8860 = (mad((-v8800.z), v8811, mad(v8800.x, (-v8810), (-(v8800.y * v8809)))) + v8800.w);
                                                    precise float v8861 = saturate(v8860);
                                                    precise float v8863 = select(v8853, (v8861 * v8861), 1.0f);
                                                    uint v8865 = (v8760 + 1u);
                                                    precise float v8868 = ((((v8850 * v8850) * v8838) * v8851) * v8863);
                                                    precise float v8870 = (v8868 * v8807);
                                                    bool v8871 = (v8870 > v8763);
                                                    v8873 = select(v8871, asuint(v8868), v8762);
                                                    v8874 = select(v8871, v8773, v8761);
                                                    if (v8865 == v8750) {
                                                        break;
                                                    }
                                                    uint v8877 = (v8759 + 1u);
                                                    if (v8877 < 4096u) {
                                                        float next8763 = max(v8870, v8763);
                                                        v8759 = v8877;
                                                        v8760 = v8865;
                                                        v8761 = v8874;
                                                        v8762 = v8873;
                                                        v8763 = next8763;
                                                        continue;
                                                    }
                                                    return;
                                                }
                                                v8882 = v8874;
                                                v8883 = v8873;
                                            }
                                            if (0xffffffffu == v8882) {
                                                v9129 = v1694;
                                                v9130 = v1695;
                                                v9131 = v6147;
                                                v9132 = v6375;
                                                v9133 = v8882;
                                                v9134 = v8883;
                                                v9135 = v8740;
                                                v9136 = v8688;
                                                v9137 = v8687;
                                                v9138 = v8686;
                                            } else {
                                                uint v8886 = (v8882 * 92u);
                                                uint v8891 = ((biasWords.x >> 18u) & 12u);
                                                uint v8892 = (0x7fffffc0u - v8891);
                                                float2 v8895 = records5.Load<float2>((min((v8886 + 84u), v8892) + v8891));
                                                uint v8897 = asuint(v8895.x);
                                                uint v8899 = asuint(v8895.y);
                                                precise float v8900 = asfloat(v8883);
                                                uint v9112, v9113, v9115, v9116, v9117, v9118;
                                                precise float v9114, v9119, v9120;
                                                if (or((0.0f < v8900), (0.0f > v8900))) {
                                                    float3 v8908 = records5.Load<float3>((min(v8886, v8892) + v8891));
                                                    uint v8915 = records5.Load((min((v8886 + 28u), v8892) + v8891));
                                                    precise float v8920 = records5.Load<float>((min((v8886 + 56u), v8892) + v8891));
                                                    uint v8925 = records5.Load((min((v8886 + 80u), v8892) + v8891));
                                                    precise float v8927 = (v8908.y - v755);
                                                    precise float v8928 = (v8908.x - v754);
                                                    precise float v8929 = (v8908.z - v751);
                                                    precise float v8930 = asfloat(v6375);
                                                    precise float v8933 = max(9.99999975e-06f, min(5.0f, v8930));
                                                    precise float v8935 = (v8933 * v8933);
                                                    precise float v8936 = mad(v8929, v8929, mad(v8928, v8928, (v8927 * v8927)));
                                                    precise float v8939 = rsqrt(max(v8936, 1.17549435e-38f));
                                                    precise float v8942 = (v8939 * v8927);
                                                    precise float v8943 = (v8939 * v8928);
                                                    precise float v8944 = (v8939 * v8929);
                                                    precise float v8947 = (v8935 * (1.0f / mad(v8933, v8933, (v8936 + v8930))));
                                                    precise float v8948 = mad(v1711, v8944, mad(v1707, v8943, (v1705 * v8942)));
                                                    uint v8953 = asuint(sqrt(abs(v8948)));
                                                    uint v8958 = select(and((0.0f > v8948), v1702), (v8953 ^ 0x80000000u), v8953);
                                                    float4 v8964 = image8.SampleLevel(filter2, float2(mad(asfloat(v8958), 0.5f, 0.5f), sqrt(saturate(mad(rsqrt(v8947), 0.0101010101f, -0.0101010101f)))), 0.0f);
                                                    precise float v8973 = (((1.0f / v8935) * v8900) * v8947);
                                                    precise float v8974 = (v8920 * v6147);
                                                    precise float v8975 = (0.00392156886f * float(((v8925 >> 16u) & 255u)));
                                                    precise float v8976 = (0.00392156886f * float(((v8925 >> 8u) & 255u)));
                                                    precise float v8977 = (0.00392156886f * float((v8925 & 255u)));
                                                    precise float v8978 = (v8973 * v8964.y);
                                                    precise float v8980 = (v8973 * v8964.x);
                                                    uint v8982 = (v8915 & 255u);
                                                    precise float v9049, v9050, v9051;
                                                    if (v8982 == 255u) {
                                                        v9049 = v8975;
                                                        v9050 = v8976;
                                                        v9051 = v8977;
                                                    } else {
                                                        float3 v8989 = records5.Load<float3>((min((v8886 + 16u), v8892) + v8891));
                                                        float3 v8996 = records5.Load<float3>((min((v8886 + 32u), v8892) + v8891));
                                                        precise float v9003 = records5.Load<float>((min((v8886 + 44u), v8892) + v8891));
                                                        precise float v9008 = records5.Load<float>((min((v8886 + 48u), v8892) + v8891));
                                                        precise float v9023 = mad(mad(v8996.z, v8989.y, (-(v8996.y * v8989.z))), v8943, (mad(v8996.x, v8989.z, (-(v8996.z * v8989.x))) * v8942));
                                                        precise float v9028 = (v9003 * mad(v8996.z, v8944, mad(v8996.x, v8943, (v8996.y * v8942))));
                                                        precise float v9029 = (mad(mad(v8996.y, v8989.x, (-(v8996.x * v8989.y))), v8944, v9023) * v9003);
                                                        precise float v9031 = (1.0f / (mad(v8989.z, v8944, mad(v8989.x, v8943, (v8989.y * v8942))) * v9008));
                                                        precise float v9034 = select((v9029 == 0.0f), 0.0f, (v9029 * v9031));
                                                        precise float v9037 = select((v9028 == 0.0f), 0.0f, (v9028 * v9031));
                                                        float4 v9040 = layers47.SampleLevel(filter2, float3(mad(v9034, 0.5f, 0.5f), mad(v9037, -0.5f, 0.5f), float(v8982)), 0.0f);
                                                        v9049 = (v9040.z * v8975);
                                                        v9050 = (v9040.y * v8976);
                                                        v9051 = (v9040.x * v8977);
                                                    }
                                                    uint v9052 = (v8897 | v8899);
                                                    precise float v9086, v9087, v9089;
                                                    uint v9088;
                                                    if (0u == v9052) {
                                                        v9086 = v9049;
                                                        v9087 = v9050;
                                                        v9088 = v9052;
                                                        v9089 = v9051;
                                                    } else {
                                                        uint v9055 = QuadReadLaneAt(v8897, 0u);
                                                        uint v9056 = QuadReadLaneAt(v8897, 1u);
                                                        uint v9057 = QuadReadLaneAt(v8897, 2u);
                                                        uint v9058 = QuadReadLaneAt(v8899, 0u);
                                                        uint v9059 = QuadReadLaneAt(v8899, 1u);
                                                        uint v9060 = QuadReadLaneAt(v8899, 2u);
                                                        precise float v9061 = asfloat(v9055);
                                                        precise float v9062 = asfloat(v9058);
                                                        precise float v9067 = (asfloat(v9056) - v9061);
                                                        precise float v9068 = (asfloat(v9057) - v9061);
                                                        precise float v9069 = (asfloat(v9059) - v9062);
                                                        precise float v9070 = (asfloat(v9060) - v9062);
                                                        float4 v9071 = image42.SampleGrad(filter6, float2(v8895.x, v8895.y), float2(v9067, v9069), float2(v9068, v9070));
                                                        float4 v9075 = image37.SampleGrad(filter6, float2(v8895.x, v8895.y), float2(v9067, v9069), float2(v9068, v9070));
                                                        v9086 = ((v9071.z * v9049) * v9075.x);
                                                        v9087 = ((v9071.y * v9050) * v9075.x);
                                                        v9088 = asuint(v9075.x);
                                                        v9089 = ((v9071.x * v9051) * v9075.x);
                                                    }
                                                    precise float v9091 = asfloat(v1693);
                                                    precise float v9096 = (v9089 * v8974);
                                                    bool v9099 = and((0.0f < v9091), and((16u == v1695), v1702));
                                                    precise float v9100 = select(v9099, (0.954929531f * v9091), 0.0f);
                                                    precise float v9102 = select(v9099, (0.318309873f * asfloat(v1694)), 0.318309873f);
                                                    precise float v9103 = mad(v9102, v8980, (v9100 * v8978));
                                                    precise float v9104 = (v9087 * v8974);
                                                    v9112 = asuint(v9104);
                                                    v9113 = asuint(v9096);
                                                    v9114 = v9087;
                                                    v9115 = asuint(v8980);
                                                    v9116 = v9088;
                                                    v9117 = asuint(v8978);
                                                    v9118 = asuint(((v9086 * v8974) * v9103));
                                                    v9119 = (v9104 * v9103);
                                                    v9120 = (v9096 * v9103);
                                                } else {
                                                    v9112 = v1694;
                                                    v9113 = v1695;
                                                    v9114 = v6147;
                                                    v9115 = v6375;
                                                    v9116 = v8882;
                                                    v9117 = v8883;
                                                    v9118 = 0u;
                                                    v9119 = 0.0f;
                                                    v9120 = 0.0f;
                                                }
                                                v9129 = v9112;
                                                v9130 = v9113;
                                                v9131 = v9114;
                                                v9132 = v9115;
                                                v9133 = v9116;
                                                v9134 = v9117;
                                                v9135 = v9118;
                                                v9136 = (asfloat(v9118) + v8688);
                                                v9137 = (v9119 + v8687);
                                                v9138 = (v9120 + v8686);
                                            }
                                        } else {
                                            v9129 = v1694;
                                            v9130 = v1695;
                                            v9131 = v6147;
                                            v9132 = v6375;
                                            v9133 = v8723;
                                            v9134 = v8724;
                                            v9135 = v8725;
                                            v9136 = v8688;
                                            v9137 = v8687;
                                            v9138 = v8686;
                                        }
                                    }
                                }
                                v9142 = v9129;
                                v9143 = v9130;
                                v9144 = v9131;
                                v9145 = v9132;
                                v9146 = v9133;
                                v9147 = v9134;
                                v9148 = v9135;
                                v9149 = v9136;
                                v9150 = v9137;
                                v9151 = v9138;
                            }
                        }
                        precise float v9156 = sqrt(mad(v751, v751, mad(v754, v754, (v755 * v755))));
                        float4 v9158 = records2.Load<float4>((1896u + v251));
                        precise float v9164 = records2.Load<float>((1864u + v251));
                        float3 v9167 = records2.Load<float3>((2016u + v251));
                        precise float v9176 = (saturate(mad(v9156, v9158.z, v9158.w)) * saturate(mad(v9156, v9158.x, v9158.y)));
                        precise float v9177 = (v9176 * v648);
                        precise float v9178 = mad(v9167.x, v9177, v9151);
                        precise float v9179 = mad(v9167.y, v9177, v9150);
                        precise float v9180 = mad(v9167.z, v9177, v9149);
                        uint v9272, v9273, v9275;
                        precise float v9274, v9276, v9277, v9278;
                        if (and((v9164 > 0.0f), (0u == v640))) {
                            precise float v9184 = (v9164 * v9176);
                            float4 v9186 = constants0[139u];
                            float4 v9191 = constants0[141u];
                            float4 v9198 = image40.SampleLevel(filter0, float2(mad(v9186.z, v763, v9186.x), mad(v9186.w, v768, v9186.y)), 0.0f);
                            precise float v9202 = saturate(v1711);
                            precise float v9204 = records2.Load<float>((1868u + v251));
                            float2 v9207 = records2.Load<float2>((1888u + v251));
                            float4 v9210 = constants0[180u];
                            float3 v9218 = params1.Load<float3>((1276u + (biasWords.x & 12u)));
                            precise float v9228 = select((v9204 == 0.0f), 0.0f, (v9204 * log2(saturate(mad(v757, v9207.x, v9207.y)))));
                            precise float v9232 = select((v9202 == 0.0f), 0.0f, (v9202 * exp2(v9228)));
                            precise float v9233 = mad(v9198.z, v9184, v9210.w);
                            precise float v9234 = mad(v9198.y, v9184, v9210.z);
                            precise float v9236 = mad(v9198.x, v9184, v9210.y);
                            precise float v9258;
                            if (and((v9191.z == -1.0f), v840)) {
                                v9258 = 1.0f;
                            } else {
                                precise float v9240 = (v768 - v9191.y);
                                precise float v9241 = (v763 - v9191.x);
                                precise float v9248 = mad(v9191.z, sqrt(mad(v9241, v9241, (v9240 * v9240))), (-v9191.w));
                                precise float v9251 = select((v9248 == 0.0f), 0.0f, (v9248 * (1.0f / (1.0f - v9191.w))));
                                precise float v9252 = saturate(v9251);
                                v9258 = mad((v9252 * v9252), mad(-2.0f, v9252, 3.0f), 9.99999975e-05f);
                            }
                            v9272 = asuint(v9184);
                            v9273 = asuint(v9236);
                            v9274 = v9233;
                            v9275 = asuint(v9234);
                            v9276 = mad(((v9218.z * (v9233 * v5510)) * v9232), v9258, v9180);
                            v9277 = mad(((v9218.y * (v9234 * v5512)) * v9232), v9258, v9179);
                            v9278 = mad(((v9218.x * (v9236 * v5513)) * v9232), v9258, v9178);
                        } else {
                            v9272 = v9142;
                            v9273 = v9143;
                            v9274 = v9144;
                            v9275 = v9147;
                            v9276 = v9180;
                            v9277 = v9179;
                            v9278 = v9178;
                        }
                        precise float v9279 = mad(v9278, v629, v5504);
                        precise float v9281 = mad(v9277, v627, v5505);
                        precise float v9283 = mad(v9276, v628, v5503);
                        precise float v12749, v12750, v12751, v12758;
                        uint v12752, v12753, v12754, v12755, v12756, v12757;
                        uint v12759;
                        if ((v733 & 0x00400020u) == 0u) {
                            v12749 = v627;
                            v12750 = v628;
                            v12751 = v629;
                            v12752 = asuint(v9283);
                            v12753 = asuint(v9279);
                            v12754 = asuint(v9281);
                            v12755 = v1787;
                            v12756 = v9272;
                            v12757 = v9273;
                            v12758 = v9274;
                            v12759 = v9145;
                        } else {
                            bool v9289 = (0.0f < v750);
                            precise float v9292 = (v675 - v674);
                            precise float v9293 = select(v781, v770, 0.0f);
                            bool v9294 = (0.0f < v9293);
                            precise float v9295 = (v375 - v256.x);
                            precise float v9296 = (v377 - v256.y);
                            precise float v9300 = select(and(or(v9289, (0.0f > v750)), v840), (1.0f / v750), 0.0f);
                            precise float v9303 = select((v9292 == 0.0f), 0.0f, (v9292 * v9300));
                            precise float v9304 = max(9.99999975e-05f, v9303);
                            precise float v11446, v11447, v11448, v11449, v11450, v11451;
                            if ((v733 & 32u) == 0u) {
                                v11446 = 0.0f;
                                v11447 = 1.0f;
                                v11448 = 1.0f;
                                v11449 = 1.0f;
                                v11450 = 0.0f;
                                v11451 = 0.0f;
                            } else {
                                precise float v9309 = sqrt(mad(v378, v378, mad(v375, v375, (v377 * v377))));
                                float4 v9310 = constants0[183u];
                                precise float v9319 = (saturate(mad(v9309, v9310.z, v9310.w)) * saturate(mad(v643, v9310.x, v9310.y)));
                                precise float v11286, v11287, v11288, v11289, v11290, v11291;
                                if (or((0.0f == v9319), and(v9294, v681))) {
                                    v11286 = 1.0f;
                                    v11287 = 0.0f;
                                    v11288 = 1.0f;
                                    v11289 = 0.0f;
                                    v11290 = 1.0f;
                                    v11291 = 0.0f;
                                } else {
                                    bool v9325 = select(v834, and(v678, v647), v678);
                                    bool v9327 = select(v9294, false, and(v679, v9325));
                                    precise float v9328 = select(v9327, v643, 0.0f);
                                    precise float v9331 = select(v9327, mad(v9304, v750, v378), asfloat(v9146));
                                    precise float v9334 = select(v9327, mad(v9304, v520, v377), asfloat(v9148));
                                    precise float v9337 = select(v9327, mad(v9304, v514, v375), asfloat(v9275));
                                    bool v9339 = select(v681, false, v647);
                                    bool v9340 = select(v834, v9339, (v681 != true));
                                    precise float v9342 = select(and(v9294, v840), v9304, v643);
                                    precise float v9343 = select(v9340, v9342, v9328);
                                    precise float v9346 = mad(v750, v750, mad(v514, v514, (v520 * v520)));
                                    precise float v9347 = (4.0f * v9346);
                                    float2 v9350 = records2.Load<float2>((600u + v251));
                                    float4 v9353 = constants0[62u];
                                    float4 v9357 = constants0[145u];
                                    precise float v9360 = (v9296 - v9350.y);
                                    precise float v9361 = (v9295 - v9350.x);
                                    precise float v9362 = (v9357.z + v674);
                                    precise float v9363 = (v9353.x + v9357.z);
                                    precise float v9368 = mad(v9362, v9362, mad(v9361, v9361, (v9360 * v9360)));
                                    precise float v9370 = (mad(v9362, v750, mad(v9361, v514, (v9360 * v520))) * 2.0f);
                                    precise float v9377 = mad(v9370, v9370, (-(v9347 * mad((-v9363), v9363, v9368))));
                                    bool v9382 = select(v9294, v9340, v840);
                                    bool v9383 = select((0.0f == v9346), false, v9382);
                                    bool v9384 = select((0.0f > v9377), false, v9383);
                                    precise float v9385 = sqrt(v9377);
                                    precise float v9387 = (1.0f / (v9346 + v9346));
                                    precise float v9389 = ((-v9370) - v9385);
                                    precise float v9390 = (v9385 - v9370);
                                    precise float v9393 = select((v9389 == 0.0f), 0.0f, (v9389 * v9387));
                                    precise float v9394 = select(v9384, v9393, -1.0f);
                                    precise float v9397 = select((v9390 == 0.0f), 0.0f, (v9390 * v9387));
                                    precise float v9398 = select(v9384, v9397, -1.0f);
                                    bool v9399 = (0.0f < saturate((((sqrt(v9368) - v9357.z) - v9353.x) * v9353.z)));
                                    bool v9400 = and(v9399, v9382);
                                    precise float v9401 = min(v9394, v9398);
                                    precise float v9404 = select((0.0f > v9401), (v9357.w + v9357.w), v9401);
                                    bool v9405 = select(v9399, false, v9382);
                                    precise float v9407 = select(v9405, max(v9394, v9398), v9398);
                                    precise float v9408 = select(v9400, v9343, v9407);
                                    precise float v9410 = min(v9408, v9343);
                                    precise float v9411 = select(v9400, min(v9404, v9343), 0.0f);
                                    if (!(v9411 < v9410)) {
                                        v11286 = 1.0f;
                                        v11287 = 0.0f;
                                        v11288 = 1.0f;
                                        v11289 = 0.0f;
                                        v11290 = 1.0f;
                                        v11291 = 0.0f;
                                    } else {
                                        precise float v9414 = select(v9340, v377, v9334);
                                        precise float v9415 = (v9414 - v256.y);
                                        precise float v9416 = select(v9340, v375, v9337);
                                        precise float v9417 = (v9416 - v256.x);
                                        precise float v9418 = select(v9340, v378, v9331);
                                        precise float v9419 = (v9418 - v256.z);
                                        precise float v9420 = (v9353.y + v9357.z);
                                        precise float v9421 = (v9415 - v9350.y);
                                        precise float v9422 = (v9417 - v9350.x);
                                        precise float v9423 = (v9357.z + v9419);
                                        precise float v9430 = (mad(v9423, v750, mad(v9422, v514, (v9421 * v520))) * 2.0f);
                                        precise float v9432 = mad((-v9420), v9420, mad(v9423, v9423, mad(v9422, v9422, (v9421 * v9421))));
                                        precise float v9435 = mad(v9430, v9430, (-(v9347 * v9432)));
                                        bool v9437 = select((0.0f > v9435), false, v9383);
                                        precise float v9438 = sqrt(v9435);
                                        precise float v9440 = ((-v9430) - v9438);
                                        precise float v9441 = (v9438 - v9430);
                                        precise float v9444 = select((v9440 == 0.0f), 0.0f, (v9440 * v9387));
                                        precise float v9445 = select(v9437, v9444, -1.0f);
                                        precise float v9448 = select((v9441 == 0.0f), 0.0f, (v9441 * v9387));
                                        precise float v9449 = select(v9437, v9448, -1.0f);
                                        float4 v9450 = constants2[2u];
                                        precise float v9456 = mad(0.00100000005f, v9415, (-v9450.z));
                                        precise float v9460 = mad(0.00100000005f, v9417, (-v9450.y));
                                        precise float v9463 = (v9450.x + mad(0.00100000005f, v9419, (-v9450.w)));
                                        precise float v9467 = (mad(v9463, v750, mad(v9460, v514, (v9456 * v520))) * 2.0f);
                                        precise float v9470 = mad((-v9450.x), v9450.x, mad(v9463, v9463, mad(v9460, v9460, (v9456 * v9456))));
                                        precise float v9473 = mad(v9467, v9467, (-(v9347 * v9470)));
                                        bool v9475 = select((0.0f > v9473), false, v9383);
                                        precise float v9476 = sqrt(v9473);
                                        precise float v9477 = select(v9475, v9387, v9473);
                                        precise float v9480 = ((-v9467) - v9476);
                                        precise float v9481 = (v9476 - v9467);
                                        precise float v9484 = select((v9480 == 0.0f), 0.0f, (v9480 * v9387));
                                        precise float v9485 = select(v9475, v9484, -1.0f);
                                        precise float v9488 = select((v9481 == 0.0f), 0.0f, (v9481 * v9387));
                                        precise float v9489 = select(v9475, v9488, -1.0f);
                                        precise float v9490 = (1000.0f * v9485);
                                        precise float v9491 = (1000.0f * v9489);
                                        bool v9494 = and((0.0f < v9491), (0.0f < v9490));
                                        precise float v9511;
                                        uint v9512;
                                        if (v9494) {
                                            precise float v9502 = params4.Load<float>((56u + ((biasWords.x >> 6u) & 12u)));
                                            bool v9504 = (v9502 < v9410);
                                            precise float v9508 = select(and(v9504, v9382), min(min(v9410, v9490), v9491), v9491);
                                            uint v9509 = select(v9504, 0u, 1u);
                                            v9511 = v9508;
                                            v9512 = v9509;
                                        } else {
                                            v9511 = v9491;
                                            v9512 = asuint(v9477);
                                        }
                                        uint v9513 = select(v9494, v9512, 1u);
                                        precise float v9521 = select(or((0.0f < v9445), (0.0f < v9449)), min(v9410, max(v9445, v9449)), 0.0f);
                                        precise float v9522 = select(and((0u != v9513), v9382), v9521, v9511);
                                        precise float v9524 = rsqrt(max(v9346, 1.17549435e-38f));
                                        float4 v9526 = constants0[73u];
                                        float4 v9530 = constants0[128u];
                                        float4 v9532 = constants2[11u];
                                        float4 v9536 = constants2[12u];
                                        float4 v9538 = constants2[14u];
                                        precise float v9543 = min(v9530.z, v9522);
                                        precise float v9545 = (v9543 - v9411);
                                        precise float v9552 = max(9.99999997e-07f, (v9545 * (1.0f / max(1.0f, round((0.00499999989f * v9545))))));
                                        precise float v9553 = min(v9552, max(0.00999999978f, v9545));
                                        precise float v9555 = min(mad(0.5f, v9553, v9411), v9543);
                                        precise float v9556 = mad(v9555, v520, v9415);
                                        precise float v9557 = mad(v9555, v514, v9417);
                                        precise float v9558 = mad(v9555, v750, v9419);
                                        precise float v9559 = (v9556 - v9350.y);
                                        precise float v9560 = (v9557 - v9350.x);
                                        precise float v9561 = (v9357.z + v9558);
                                        precise float v9568 = saturate((v9538.x * v9411));
                                        precise float v9569 = sqrt(mad(v9561, v9561, mad(v9560, v9560, (v9559 * v9559))));
                                        precise float v9570 = mad(v9526.z, (v9524 * v750), mad(v9526.x, (v9524 * v514), (v9526.y * (v9524 * v520))));
                                        precise float v9572 = (v9532.w * (v9532.z - v9568));
                                        precise float v9574 = min(max(v9570, -1.0f), 1.0f);
                                        precise float v9575 = (v9569 - v9357.z);
                                        bool v9576 = (v9532.z > v9568);
                                        precise float v9579 = (v9532.z * v9568);
                                        precise float v9583 = select((v9579 == 0.0f), 0.0f, (v9579 * (1.0f / (v9572 + v9568))));
                                        precise float v9584 = select(and(v9576, v9382), v9583, v9572);
                                        bool v9585 = select(v9576, false, v9382);
                                        precise float v9589 = (1.0f - v9532.z);
                                        precise float v9592 = mad(((-1.0f + v9568) * v9589), (1.0f / ((1.00000095f - v9568) - v9584)), 1.0f);
                                        precise float v9593 = select(v9585, v9592, v9584);
                                        precise float v9601 = exp2((log2(saturate((0.000250000012f * v9575))) * 0.5f));
                                        uint v9604 = (biasWords.x & 12u);
                                        precise float v9606 = params1.Load<float>((1756u + v9604));
                                        float4 v9608 = image16.SampleLevel(filter2, float2(v9601, 0.375f), 0.0f);
                                        float4 v9612 = image16.SampleLevel(filter2, float2(v9601, 0.125f), 0.0f);
                                        float4 v9616 = image16.SampleLevel(filter2, float2(v9601, 0.625f), 0.0f);
                                        precise float v9620 = (v9532.y + -1.0f);
                                        float4 v9622 = constants0[72u];
                                        precise float v9626 = (v9536.y - v9536.x);
                                        precise float v9628 = (mad(v9626, saturate(mad(v9569, v9538.y, v9538.z)), v9536.x) * mad(v9620, saturate(v9593), 1.0f));
                                        precise float v9629 = (v9608.z * v9628);
                                        precise float v9630 = (v9608.y * v9628);
                                        precise float v9631 = (v9608.x * v9628);
                                        precise float v9633 = (v9616.y * v9628);
                                        precise float v9635 = max(max(v9631, v9630), v9629);
                                        precise float v9636 = (v9616.z * v9628);
                                        precise float v9637 = (v9616.x * v9628);
                                        precise float v9694, v9695, v9696, v9697, v9698, v9699;
                                        precise float v9700, v9701;
                                        if (!(v9606 > v9558)) {
                                            v9694 = v9637;
                                            v9695 = v9636;
                                            v9696 = v9633;
                                            v9697 = 0.0f;
                                            v9698 = 0.0f;
                                            v9699 = 1.0f;
                                            v9700 = 0.0f;
                                            v9701 = 0.0f;
                                        } else {
                                            float4 v9643 = constants0[33u];
                                            float4 v9646 = constants0[34u];
                                            float4 v9653 = constants0[167u];
                                            float4 v9655 = constants0[179u];
                                            float4 v9657 = image22.SampleLevel(filter0, float2(mad(v9643.x, v9557, v9646.x), mad((-v9643.y), v9556, (1.0f - v9646.y))), 0.0f);
                                            precise float v9663 = (v9657.x - v9558);
                                            precise float v9666 = select((v9663 == 0.0f), 0.0f, (v9663 * (1.0f / (1.00000001e-07f + v9653.w))));
                                            precise float v9669 = (saturate(v9666) * v9657.z);
                                            precise float v9672 = select(and((v9558 < (v9657.y - v9655.x)), v9382), 0.0f, 1.0f);
                                            if (!(0.0f < v9669)) {
                                                v9694 = v9637;
                                                v9695 = v9636;
                                                v9696 = v9633;
                                                v9697 = 0.0f;
                                                v9698 = 0.0f;
                                                v9699 = v9672;
                                                v9700 = 0.0f;
                                                v9701 = 0.0f;
                                            } else {
                                                float4 v9675 = constants0[51u];
                                                float4 v9679 = constants0[57u];
                                                precise float v9683 = (v9675.x * v9669);
                                                precise float v9684 = (v9675.y * v9669);
                                                precise float v9685 = (v9675.z * v9669);
                                                v9694 = mad(v9679.x, v9669, v9637);
                                                v9695 = mad(v9679.z, v9669, v9636);
                                                v9696 = mad(v9679.y, v9669, v9633);
                                                v9697 = v9683;
                                                v9698 = v9684;
                                                v9699 = v9672;
                                                v9700 = v9685;
                                                v9701 = max(max(v9683, v9684), v9685);
                                            }
                                        }
                                        precise float v9702 = (1.0f / v9353.x);
                                        precise float v9703 = (-v9575);
                                        precise float v9706 = select((v9703 == 0.0f), 0.0f, (v9703 * v9702));
                                        precise float v9708 = saturate((v9706 + 1.0f));
                                        float4 v9709 = constants0[50u];
                                        float4 v9713 = constants0[132u];
                                        float4 v9716 = constants0[63u];
                                        float4 v9718 = constants0[66u];
                                        float4 v9722 = constants0[67u];
                                        float4 v9726 = constants0[56u];
                                        precise float v9737 = saturate(mad((-(v9575 - v9722.x)), v9722.y, 1.0f));
                                        float4 v9738 = image24.SampleLevel(filter6, float2(mad(mad(v9713.z, v9708, v9557), v9716.x, 0.5f), mad(mad(v9713.w, v9708, v9556), v9716.x, 0.5f)), 0.0f);
                                        precise float v9743 = saturate(mad((-(v9575 - v9718.x)), v9718.y, 1.0f));
                                        precise float v9749 = mad(v9722.z, ((v9737 * v9737) * v9737), (v9718.z * ((v9743 * v9743) * v9743)));
                                        precise float v9761 = (max(max((v9709.x * v9749), (v9709.y * v9749)), (v9709.z * v9749)) + v9701);
                                        precise float v9780;
                                        if (abs(v9738.x) > 0.0f) {
                                            float4 v9769 = constants0[131u];
                                            float4 v9771 = constants0[169u];
                                            precise float v9775 = mad(-20.0f, (saturate(((v9575 - v9353.x) * v9353.z)) - (-0.0500000007f + v9769.w)), 1.0f);
                                            v9780 = (v9771.w * (saturate(v9775) * v9738.x));
                                        } else {
                                            v9780 = 0.0f;
                                        }
                                        precise float v9781 = (v256.x + v9557);
                                        precise float v9782 = (v256.y + v9556);
                                        precise float v9783 = (v256.z + v9558);
                                        uint v9785 = select(v742, (v740 << 4u), 0u);
                                        float2 v9787 = asfloat(rawView(min(v744, 0x000f423fu)).Load2((v9785 + 23072u)));
                                        float4 v9790 = constants0[52u];
                                        float4 v9794 = constants0[58u];
                                        precise float v9802 = mad(v9794.z, v9780, mad(v9726.z, v9749, v9695));
                                        precise float v9803 = (1.0f / (v9787.y * 0.5f));
                                        precise float v9804 = mad(v9794.y, v9780, mad(v9726.y, v9749, v9696));
                                        precise float v9805 = mad(v9794.x, v9780, mad(v9726.x, v9749, v9694));
                                        precise float v9808 = mad(v9790.z, v9780, mad(v9709.z, v9749, v9700));
                                        precise float v9809 = mad(v9790.y, v9780, mad(v9709.y, v9749, v9698));
                                        precise float v9810 = mad(v9790.x, v9780, mad(v9709.x, v9749, v9697));
                                        precise float v9811 = (v9761 + max(max((v9790.x * v9780), (v9790.y * v9780)), (v9790.z * v9780)));
                                        precise float v9814 = select((v9782 == 0.0f), 0.0f, (v9782 * v9803));
                                        precise float v9817 = select((v9781 == 0.0f), 0.0f, (v9781 * v9803));
                                        precise float v9820 = select((v9783 == 0.0f), 0.0f, (v9783 * v9803));
                                        precise float v9821 = (v9811 + v9635);
                                        precise float v9822 = mad(v9622.y, v9811, (v9622.x * v9635));
                                        precise float v9824 = saturate(mad(v9814, 0.5f, 0.5f));
                                        precise float v9826 = saturate(mad(v9817, 0.5f, 0.5f));
                                        precise float v9828 = saturate(mad(v9820, 0.5f, 0.5f));
                                        precise float v10147, v10148, v10149, v10150, v10151, v10152;
                                        precise float v10153, v10154, v10155, v10156, v10157, v10158;
                                        precise float v10159;
                                        if (and((0.0f < v9828), and((0.0f < v9826), (0.0f < v9824)))) {
                                            if (and((1.0f > v9828), and((1.0f > v9824), (1.0f > v9826)))) {
                                                precise float v9846 = (v9787.x + -1.0f);
                                                uint v9861 = 0u;
                                                precise float v9862 = v9805;
                                                precise float v9863 = v9802;
                                                precise float v9864 = v9804;
                                                precise float v9865 = v9629;
                                                precise float v9866 = v9630;
                                                precise float v9867 = v9631;
                                                precise float v9868 = v9810;
                                                precise float v9869 = v9809;
                                                precise float v9870 = v9808;
                                                precise float v9871 = v9822;
                                                precise float v9872 = v9821;
                                                precise float v9873 = 0.0f;
                                                precise float v9874 = v9821;
                                                precise float v10130, v10131, v10132, v10133, v10134, v10135;
                                                precise float v10136, v10137, v10138, v10139, v10140, v10141;
                                                precise float v10142;
                                                [loop] while (true) {
                                                    uint4 v9876 = volume9.Load(int4(uint(min(v9846, float(uint((v9787.x * v9826))))), uint(min(v9846, float(uint((v9787.x * v9824))))), (v9861 + uint((min(v9846, float(uint((v9787.x * v9828)))) * 2.0f))), 0u));
                                                    uint v9878 = WaveActiveBitOr(v9876.x);
                                                    if (v9878 == 0u) {
                                                        v10130 = v9862;
                                                        v10131 = v9863;
                                                        v10132 = v9864;
                                                        v10133 = v9865;
                                                        v10134 = v9866;
                                                        v10135 = v9867;
                                                        v10136 = v9868;
                                                        v10137 = v9869;
                                                        v10138 = v9870;
                                                        v10139 = v9871;
                                                        v10140 = v9872;
                                                        v10141 = v9873;
                                                        v10142 = v9874;
                                                    } else {
                                                        uint v9883 = 0u;
                                                        precise float v9884 = v9862;
                                                        precise float v9885 = v9863;
                                                        precise float v9886 = v9864;
                                                        precise float v9887 = v9865;
                                                        precise float v9888 = v9866;
                                                        precise float v9889 = v9867;
                                                        precise float v9890 = v9868;
                                                        precise float v9891 = v9869;
                                                        precise float v9892 = v9870;
                                                        precise float v9893 = v9871;
                                                        precise float v9894 = v9872;
                                                        precise float v9895 = v9873;
                                                        precise float v9896 = v9874;
                                                        uint v9897 = v9878;
                                                        precise float v10100, v10101, v10102, v10103, v10104, v10105;
                                                        precise float v10114, v10115, v10116, v10118, v10119, v10120;
                                                        precise float v10123;
                                                        [loop] while (true) {
                                                            uint v9898 = uint(firstbitlow(v9897));
                                                            uint v9899 = (v9898 + (v9861 << 5u));
                                                            uint v9901 = (v9899 * 9u);
                                                            uint v9904 = ((v9901 + 1443u) << 4u);
                                                            float4 v9907 = values7[min(((v9899 << 1u) | 1u), 0x07ffffffu)];
                                                            uint v9911 = ((v9901 + 1448u) << 4u);
                                                            uint v9912 = (v9785 + v9904);
                                                            ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                            precise float3 origin = volumeRow3(volume, v9912);
                                                            uint v9927 = volume.Load(min((v9785 + (v9904 + 28u)), 0x7fffffc0u));
                                                            uint v9929 = (v9785 + v9911);
                                                            precise float3 axisX = volumeRow3(volume, v9929);
                                                            precise float3 axisY = volumeRow3(volume, v9929 + 16u);
                                                            precise float3 axisZ = volumeRow3(volume, v9929 + 32u);
                                                            precise float4 shape = volumeRow4(volume, v9929 + 48u);
                                                            precise float v9991 = (v9781 - origin.x);
                                                            precise float v9992 = (v9782 - origin.y);
                                                            precise float v9993 = (v9783 - origin.z);
                                                            precise float v10005 = mad(axisZ.z, v9993, mad(axisY.z, v9992, (axisX.z * v9991)));
                                                            precise float v10006 = mad(axisZ.y, v9993, mad(axisY.y, v9992, (axisX.y * v9991)));
                                                            precise float v10007 = mad(axisZ.x, v9993, mad(axisY.x, v9992, (axisX.x * v9991)));
                                                            uint v10008 = (1u << (v9898 & 31u));
                                                            precise float v10012 = mad((-shape.z), v10006, mad(shape.y, v10005, 1.0f));
                                                            precise float v10015 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                            precise float v10020 = (sqrt(mad((4.0f * v10006), v10015, (v10012 * v10012))) - v10012);
                                                            precise float v10023 = select((v10020 == 0.0f), 0.0f, (v10020 * (1.0f / (v10015 + v10015))));
                                                            precise float v10029 = select((v10005 == 0.0f), 0.0f, (v10005 * (1.0f / mad(v10023, shape.z, 1.0f))));
                                                            precise float v10034 = select((v10007 == 0.0f), 0.0f, (v10007 * (1.0f / mad(shape.x, v10029, mad(v10023, shape.w, 1.0f)))));
                                                            precise float v10053, v10054, v10055;
                                                            if (((v9927 >> 2u) & 1u) != 1u) {
                                                                precise float v10051 = select((1.0f > sqrt(mad(v10034, v10034, mad(v10029, v10029, (v10023 * v10023))))), 1.0f, 0.0f);
                                                                v10053 = v10051;
                                                                v10054 = v10051;
                                                                v10055 = v10051;
                                                            } else {
                                                                precise float v10038 = select((abs(v10034) < 1.0f), 1.0f, 0.0f);
                                                                precise float v10041 = select((abs(v10023) < 1.0f), 1.0f, 0.0f);
                                                                precise float v10044 = select((abs(v10029) < 1.0f), 1.0f, 0.0f);
                                                                v10053 = v10044;
                                                                v10054 = v10041;
                                                                v10055 = v10038;
                                                            }
                                                            uint v10064 = rawView(min(v744, 0x000f423fu)).Load(min(((v9785 + ((v9901 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                            precise float v10070 = ((((0.00392156886f * v10055) * v10054) * v10053) * float((v10064 & 255u)));
                                                            precise float v10071 = (v10070 * v9907.y);
                                                            precise float v10073 = (v10070 * v9907.x);
                                                            precise float v10074 = (v10070 * v9907.z);
                                                            precise float v10106, v10107, v10108, v10109, v10110, v10111;
                                                            if ((v9927 & 3u) == 0u) {
                                                                v10100 = v9887;
                                                                v10101 = v9888;
                                                                v10102 = v9889;
                                                                v10103 = v9890;
                                                                v10104 = v9891;
                                                                v10105 = v9892;
                                                                v10106 = v10073;
                                                                v10107 = v10074;
                                                                v10108 = v10071;
                                                                v10109 = 0.0f;
                                                                v10110 = 0.0f;
                                                                v10111 = 0.0f;
                                                            } else {
                                                                precise float v10078 = (1.0f - v10070);
                                                                precise float v10088 = (-v10070);
                                                                v10100 = (v10078 * v9887);
                                                                v10101 = (v10078 * v9888);
                                                                v10102 = (v10078 * v9889);
                                                                v10103 = mad(v10088, v9890, v9890);
                                                                v10104 = mad(v10088, v9891, v9891);
                                                                v10105 = mad(v10088, v9892, v9892);
                                                                v10106 = ((v10073 - v9884) * v10070);
                                                                v10107 = ((v10074 - v9885) * v10070);
                                                                v10108 = ((v10071 - v9886) * v10070);
                                                                v10109 = ((0.0f - v9896) * v10070);
                                                                v10110 = ((0.0f - v9893) * v10070);
                                                                v10111 = ((0.0f - v9894) * v10070);
                                                            }
                                                            v10114 = (v9896 + v10109);
                                                            v10115 = (v9893 + v10110);
                                                            v10116 = (v9885 + v10107);
                                                            v10118 = (v9886 + v10108);
                                                            v10119 = (v9884 + v10106);
                                                            v10120 = (v10111 + v9894);
                                                            precise float v10122 = mad((0.0322580636f * (-1.0f + v9895)), float(((v9927 >> 8u) & 31u)), (1.0f - v9895));
                                                            v10123 = mad(v10122, v10070, v9895);
                                                            if (v9897 == v10008) {
                                                                break;
                                                            }
                                                            uint v10125 = (v9883 + 1u);
                                                            if (v10125 < 4096u) {
                                                                uint next9897 = (v10008 ^ v9897);
                                                                v9883 = v10125;
                                                                v9884 = v10119;
                                                                v9885 = v10116;
                                                                v9886 = v10118;
                                                                v9887 = v10100;
                                                                v9888 = v10101;
                                                                v9889 = v10102;
                                                                v9890 = v10103;
                                                                v9891 = v10104;
                                                                v9892 = v10105;
                                                                v9893 = v10115;
                                                                v9894 = v10120;
                                                                v9895 = v10123;
                                                                v9896 = v10114;
                                                                v9897 = next9897;
                                                                continue;
                                                            }
                                                            return;
                                                        }
                                                        v10130 = v10119;
                                                        v10131 = v10116;
                                                        v10132 = v10118;
                                                        v10133 = v10100;
                                                        v10134 = v10101;
                                                        v10135 = v10102;
                                                        v10136 = v10103;
                                                        v10137 = v10104;
                                                        v10138 = v10105;
                                                        v10139 = v10115;
                                                        v10140 = v10120;
                                                        v10141 = v10123;
                                                        v10142 = v10114;
                                                    }
                                                    uint v10143 = (v9861 + 1u);
                                                    if (v10143 == 2u) {
                                                        break;
                                                    }
                                                    v9861 = v10143;
                                                    v9862 = v10130;
                                                    v9863 = v10131;
                                                    v9864 = v10132;
                                                    v9865 = v10133;
                                                    v9866 = v10134;
                                                    v9867 = v10135;
                                                    v9868 = v10136;
                                                    v9869 = v10137;
                                                    v9870 = v10138;
                                                    v9871 = v10139;
                                                    v9872 = v10140;
                                                    v9873 = v10141;
                                                    v9874 = v10142;
                                                }
                                                v10147 = v10130;
                                                v10148 = v10131;
                                                v10149 = v10132;
                                                v10150 = v10133;
                                                v10151 = v10134;
                                                v10152 = v10135;
                                                v10153 = v10136;
                                                v10154 = v10137;
                                                v10155 = v10138;
                                                v10156 = v10139;
                                                v10157 = v10140;
                                                v10158 = v10141;
                                                v10159 = v10142;
                                            } else {
                                                v10147 = v9805;
                                                v10148 = v9802;
                                                v10149 = v9804;
                                                v10150 = v9629;
                                                v10151 = v9630;
                                                v10152 = v9631;
                                                v10153 = v9810;
                                                v10154 = v9809;
                                                v10155 = v9808;
                                                v10156 = v9822;
                                                v10157 = v9821;
                                                v10158 = 0.0f;
                                                v10159 = v9821;
                                            }
                                        } else {
                                            v10147 = v9805;
                                            v10148 = v9802;
                                            v10149 = v9804;
                                            v10150 = v9629;
                                            v10151 = v9630;
                                            v10152 = v9631;
                                            v10153 = v9810;
                                            v10154 = v9809;
                                            v10155 = v9808;
                                            v10156 = v9822;
                                            v10157 = v9821;
                                            v10158 = 0.0f;
                                            v10159 = v9821;
                                        }
                                        precise float v10161 = (1.0f / v10157);
                                        precise float v10164 = select((v10156 == 0.0f), 0.0f, (v10161 * v10156));
                                        precise float v10167 = select((v10159 == 0.0f), 0.0f, (v10161 * v10159));
                                        bool v10168 = and((0.0f < v10157), v9382);
                                        precise float v10169 = select(v10168, v10164, v10156);
                                        precise float v10399, v10400, v10401;
                                        if (!(0.0f == v10158)) {
                                            v10399 = 0.0f;
                                            v10400 = 0.0f;
                                            v10401 = 0.0f;
                                        } else {
                                            float4 v10172 = constants1[33u];
                                            float4 v10177 = constants1[34u];
                                            float4 v10182 = constants1[35u];
                                            precise float v10195 = mad(v10182.z, v9783, mad(v10182.y, v9782, (v10182.x * v9781)));
                                            precise float v10196 = (v10172.w + mad(v10172.z, v9783, mad(v10172.y, v9782, (v10172.x * v9781))));
                                            precise float v10197 = (v10177.w + mad(v10177.z, v9783, mad(v10177.y, v9782, (v10177.x * v9781))));
                                            precise float v10199 = mad(v10196, 2.0f, -1.0f);
                                            precise float v10201 = mad(v10197, 2.0f, -1.0f);
                                            bool v10209 = or((abs(v10201) > 1.0f), (abs(v10199) > 1.0f));
                                            bool v10210 = and(v10209, v9382);
                                            precise float v10211 = select(v10210, 0.0f, v10197);
                                            precise float v10212 = select(v10210, 1.0f, v10196);
                                            precise float v10213 = select(v10210, 0.0f, v10195);
                                            precise float v10214 = select(v10210, 0.0f, v10199);
                                            precise float v10228, v10229, v10230, v10231;
                                            if (v10209) {
                                                v10228 = v10212;
                                                v10229 = v10211;
                                                v10230 = v10213;
                                                v10231 = v10214;
                                            } else {
                                                float4 v10216 = image20.SampleLevel(filter2, float2(v10212, v10211), 1.0f);
                                                precise float v10222 = max(asfloat((0x7fffffffu & asuint(v10199))), asfloat((0x7fffffffu & asuint(v10201))));
                                                v10228 = saturate((10.0f * (-0.899999976f + v10222)));
                                                v10229 = v10216.x;
                                                v10230 = v10216.y;
                                                v10231 = v10216.z;
                                            }
                                            float3 v10238 = records2.Load<float3>((1996u + v251));
                                            precise float v10249 = mad(v10238.z, v9781, v10238.x);
                                            precise float v10250 = mad(v10238.z, v9782, v10238.y);
                                            float4 v10251 = layers23.SampleLevel(filter2, float3(v10249, v10250, 0.0f), 0.0f);
                                            float4 v10255 = layers13.SampleLevel(filter2, float3(v10249, v10250, 0.0f), 0.0f);
                                            float4 v10262 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v9558)))), 0.0f);
                                            float4 v10268 = constants0[134u];
                                            float4 v10270 = constants0[148u];
                                            uint4 v10272 = asuint(constants1[3u]);
                                            float4 v10274 = constants0[162u];
                                            float4 v10276 = constants0[161u];
                                            precise float v10279 = saturate((v10268.w * v9558));
                                            float4 v10281 = constants0[68u];
                                            float4 v10284 = constants0[69u];
                                            precise float v10290 = select(and(isinf(-2.0f), v9382), 2.0f, -2.0f);
                                            precise float v10292 = saturate((mad(v10270.z, max(max(v10153, v10154), v10155), -1.0f) * v10290));
                                            precise float v10297 = (v10292 * v10169);
                                            precise float v10300 = (-1.44269502f * min(v10231, max(0.0f, mad(v10230, (v10182.w + v10195), (-v10229)))));
                                            precise float v10305 = mad((-v10297), v10297, 1.0f);
                                            precise float v10308 = saturate((exp2(v10300) + v10281.y));
                                            precise float v10312 = params1.Load<float>((1224u + v9604));
                                            precise float v10317 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                            precise float v10319 = exp2((1.5f * log2(mad((-(v9574 + v9574)), v10297, mad(v10297, v10297, 1.0f)))));
                                            precise float v10320 = mad((v10281.z - v10308), v10228, v10308);
                                            precise float v10324 = select((v10305 == 0.0f), 0.0f, (v10305 * (1.0f / v10319)));
                                            precise float v10325 = (0.0795774683f * v10324);
                                            precise float v10330 = (v10320 * v9699);
                                            precise float v10343 = mad((historyScale * (0.886227548f * (v10251.z - v10255.z))), v10279, (historyScale * (0.886227548f * v10255.z)));
                                            precise float v10345 = mad((historyScale * (0.886227548f * (v10251.y - v10255.y))), v10279, (historyScale * (0.886227548f * v10255.y)));
                                            precise float v10346 = mad((historyScale * (0.886227548f * (v10251.x - v10255.x))), v10279, (historyScale * (0.886227548f * v10255.x)));
                                            precise float v10350 = saturate((1.33333337f * (-0.25f + v10320)));
                                            precise float v10351 = (v10276.z * v9699);
                                            precise float v10355 = select(v10168, v10167, 1.0f);
                                            precise float v10359 = ((v9612.x * v9628) * v10350);
                                            precise float v10360 = ((v9612.y * v9628) * v10350);
                                            precise float v10361 = ((v9612.z * v9628) * v10350);
                                            precise float v10363 = ((v10346 * v10355) * v10351);
                                            precise float v10364 = ((v10345 * v10355) * v10351);
                                            precise float v10366 = ((v10343 * v10355) * v10351);
                                            precise float v10389 = mad(mad((v10317 * ((v10284.x * v10330) * v10262.x)), v10325, v10363), v10153, ((v10274.w * v10152) * v10363));
                                            precise float v10390 = mad(mad((v10317 * ((v10284.y * v10330) * v10262.y)), v10325, v10364), v10154, ((v10274.w * v10151) * v10364));
                                            precise float v10392 = mad(mad((v10317 * ((v10284.z * v10330) * v10262.z)), v10325, v10366), v10155, ((v10274.w * v10150) * v10366));
                                            precise float v10393 = select(and((v10272.w == 0u), v10168), v10167, 1.0f);
                                            precise float v10394 = mad((max(min(v10359, 0.0f), min(max(v10359, 0.0f), v10312)) * v9699), v10393, v10389);
                                            precise float v10395 = mad((max(min(v10360, 0.0f), min(max(v10360, 0.0f), v10312)) * v9699), v10393, v10390);
                                            precise float v10396 = mad((max(min(v10361, 0.0f), min(max(v10361, 0.0f), v10312)) * v9699), v10393, v10392);
                                            v10399 = v10396;
                                            v10400 = v10395;
                                            v10401 = v10394;
                                        }
                                        precise float v10402 = (-1.44269502f * v9553);
                                        precise float v10410 = exp2((v10402 * v10147));
                                        precise float v10411 = exp2((v10402 * v10149));
                                        precise float v10412 = exp2((v10402 * v10148));
                                        precise float v10421 = (-200.0f + (v9410 - v9411));
                                        precise float v10423 = (((1.0f - v10412) * v10399) * (1.0f / max(9.99999997e-07f, v10148)));
                                        precise float v10424 = (((1.0f - v10410) * v10401) * (1.0f / max(9.99999997e-07f, v10147)));
                                        precise float v10425 = (((1.0f - v10411) * v10400) * (1.0f / max(9.99999997e-07f, v10149)));
                                        precise float v10426 = (200.0f + v9411);
                                        precise float v11268, v11269, v11270, v11271, v11272, v11273;
                                        if (!(0.0f < v10421)) {
                                            v11268 = v10423;
                                            v11269 = v10412;
                                            v11270 = v10411;
                                            v11271 = v10410;
                                            v11272 = v10425;
                                            v11273 = v10424;
                                        } else {
                                            precise float v10431 = min(v10421, max(0.00999999978f, (v9543 - v10426)));
                                            precise float v10434 = saturate((v9538.x * v10426));
                                            precise float v10435 = min(mad(0.5f, v10431, v10426), v9543);
                                            precise float v10436 = mad(v10435, v520, v9415);
                                            precise float v10437 = mad(v10435, v514, v9417);
                                            precise float v10438 = mad(v10435, v750, v9419);
                                            precise float v10439 = (v10436 - v9350.y);
                                            precise float v10440 = (v10437 - v9350.x);
                                            precise float v10441 = (v9357.z + v10438);
                                            precise float v10445 = sqrt(mad(v10441, v10441, mad(v10440, v10440, (v10439 * v10439))));
                                            precise float v10447 = (v9532.w * (v9532.z - v10434));
                                            precise float v10448 = (v10445 - v9357.z);
                                            bool v10449 = (v9532.z > v10434);
                                            precise float v10452 = (v9532.z * v10434);
                                            precise float v10456 = select((v10452 == 0.0f), 0.0f, (v10452 * (1.0f / (v10447 + v10434))));
                                            precise float v10457 = select(and(v10449, v9382), v10456, v10434);
                                            bool v10458 = select(v10449, false, v9382);
                                            precise float v10464 = mad(((-1.0f + v10457) * v9589), (1.0f / ((1.00000095f - v10457) - v10447)), 1.0f);
                                            precise float v10465 = select(v10458, v10464, v10457);
                                            precise float v10474 = exp2((log2(saturate((0.000250000012f * v10448))) * 0.5f));
                                            float4 v10476 = image16.SampleLevel(filter2, float2(v10474, 0.375f), 0.0f);
                                            float4 v10480 = image16.SampleLevel(filter2, float2(v10474, 0.125f), 0.0f);
                                            float4 v10484 = image16.SampleLevel(filter2, float2(v10474, 0.625f), 0.0f);
                                            precise float v10488 = (mad(v9626, saturate(mad(v10445, v9538.y, v9538.z)), v9536.x) * mad(v9620, saturate(v10465), 1.0f));
                                            precise float v10489 = (v10476.z * v10488);
                                            precise float v10490 = (v10476.y * v10488);
                                            precise float v10491 = (v10476.x * v10488);
                                            precise float v10492 = (v10484.z * v10488);
                                            precise float v10493 = (v10484.y * v10488);
                                            precise float v10495 = max(max(v10491, v10490), v10489);
                                            precise float v10496 = (v10484.x * v10488);
                                            precise float v10554, v10555, v10556, v10557, v10558, v10559;
                                            precise float v10560, v10561;
                                            if (!(v9606 > v10438)) {
                                                v10554 = v10492;
                                                v10555 = v10493;
                                                v10556 = v10496;
                                                v10557 = 0.0f;
                                                v10558 = 0.0f;
                                                v10559 = 0.0f;
                                                v10560 = 1.0f;
                                                v10561 = 0.0f;
                                            } else {
                                                float4 v10503 = constants0[33u];
                                                float4 v10506 = constants0[34u];
                                                float4 v10513 = constants0[167u];
                                                float4 v10515 = constants0[179u];
                                                float4 v10517 = image22.SampleLevel(filter0, float2(mad(v10503.x, v10437, v10506.x), mad((-v10503.y), v10436, (1.0f - v10506.y))), 0.0f);
                                                precise float v10523 = (v10517.x - v10438);
                                                precise float v10527 = select((v10523 == 0.0f), 0.0f, (v10523 * (1.0f / (1.00000001e-07f + v10513.w))));
                                                precise float v10530 = (saturate(v10527) * v10517.z);
                                                precise float v10532 = select(and((v10438 < (v10517.y - v10515.x)), v9382), 0.0f, 1.0f);
                                                if (!(0.0f < v10530)) {
                                                    v10554 = v10492;
                                                    v10555 = v10493;
                                                    v10556 = v10496;
                                                    v10557 = 0.0f;
                                                    v10558 = 0.0f;
                                                    v10559 = 0.0f;
                                                    v10560 = v10532;
                                                    v10561 = 0.0f;
                                                } else {
                                                    float4 v10535 = constants0[51u];
                                                    float4 v10539 = constants0[57u];
                                                    precise float v10543 = (v10535.x * v10530);
                                                    precise float v10544 = (v10535.y * v10530);
                                                    precise float v10545 = (v10535.z * v10530);
                                                    v10554 = mad(v10539.z, v10530, v10492);
                                                    v10555 = mad(v10539.y, v10530, v10493);
                                                    v10556 = mad(v10539.x, v10530, v10496);
                                                    v10557 = v10543;
                                                    v10558 = v10544;
                                                    v10559 = v10545;
                                                    v10560 = v10532;
                                                    v10561 = max(max(v10543, v10544), v10545);
                                                }
                                            }
                                            precise float v10562 = (-v10448);
                                            precise float v10565 = select((v10562 == 0.0f), 0.0f, (v10562 * v9702));
                                            precise float v10567 = saturate((v10565 + 1.0f));
                                            float4 v10572 = image24.SampleLevel(filter6, float2(mad(mad(v9713.z, v10567, v10437), v9716.x, 0.5f), mad(mad(v9713.w, v10567, v10436), v9716.x, 0.5f)), 0.0f);
                                            precise float v10578 = saturate(mad((-(v10448 - v9718.x)), v9718.y, 1.0f));
                                            precise float v10581 = saturate(mad((-(v10448 - v9722.x)), v9722.y, 1.0f));
                                            precise float v10587 = mad(v9722.z, ((v10581 * v10581) * v10581), (v9718.z * ((v10578 * v10578) * v10578)));
                                            precise float v10599 = (max(max((v9709.x * v10587), (v9709.y * v10587)), (v9709.z * v10587)) + v10561);
                                            precise float v10618;
                                            if (abs(v10572.x) > 0.0f) {
                                                float4 v10607 = constants0[131u];
                                                float4 v10609 = constants0[169u];
                                                precise float v10613 = mad(-20.0f, (saturate(((v10448 - v9353.x) * v9353.z)) - (-0.0500000007f + v10607.w)), 1.0f);
                                                v10618 = (v10609.w * (saturate(v10613) * v10572.x));
                                            } else {
                                                v10618 = 0.0f;
                                            }
                                            precise float v10622 = (v256.x + v10437);
                                            precise float v10623 = (v256.y + v10436);
                                            precise float v10624 = (v256.z + v10438);
                                            precise float v10625 = mad(v9794.z, v10618, mad(v9726.z, v10587, v10554));
                                            precise float v10628 = mad(v9794.y, v10618, mad(v9726.y, v10587, v10555));
                                            precise float v10631 = select((v10623 == 0.0f), 0.0f, (v10623 * v9803));
                                            precise float v10634 = select((v10622 == 0.0f), 0.0f, (v10622 * v9803));
                                            precise float v10637 = select((v10624 == 0.0f), 0.0f, (v10624 * v9803));
                                            precise float v10638 = (v10599 + max(max((v9790.x * v10618), (v9790.y * v10618)), (v9790.z * v10618)));
                                            precise float v10639 = mad(v9794.x, v10618, mad(v9726.x, v10587, v10556));
                                            precise float v10641 = saturate(mad(v10631, 0.5f, 0.5f));
                                            precise float v10643 = saturate(mad(v10634, 0.5f, 0.5f));
                                            precise float v10645 = saturate(mad(v10637, 0.5f, 0.5f));
                                            precise float v10646 = (v10638 + v10495);
                                            precise float v10650 = mad(v9790.z, v10618, mad(v9709.z, v10587, v10559));
                                            precise float v10651 = mad(v9790.y, v10618, mad(v9709.y, v10587, v10558));
                                            precise float v10652 = mad(v9790.x, v10618, mad(v9709.x, v10587, v10557));
                                            precise float v10653 = mad(v9622.y, v10638, (v9622.x * v10495));
                                            precise float v10969, v10970, v10971, v10972, v10973, v10974;
                                            precise float v10975, v10976, v10977, v10978, v10979, v10980;
                                            precise float v10981;
                                            if (and((0.0f < v10645), and((0.0f < v10643), (0.0f < v10641)))) {
                                                if (and((1.0f > v10645), and((1.0f > v10641), (1.0f > v10643)))) {
                                                    precise float v10668 = (v9787.x + -1.0f);
                                                    uint v10683 = 0u;
                                                    precise float v10684 = v10625;
                                                    precise float v10685 = v10628;
                                                    precise float v10686 = v10639;
                                                    precise float v10687 = v10652;
                                                    precise float v10688 = v10651;
                                                    precise float v10689 = v10650;
                                                    precise float v10690 = v10489;
                                                    precise float v10691 = v10490;
                                                    precise float v10692 = v10491;
                                                    precise float v10693 = v10653;
                                                    precise float v10694 = v10646;
                                                    precise float v10695 = 0.0f;
                                                    precise float v10696 = v10646;
                                                    precise float v10952, v10953, v10954, v10955, v10956, v10957;
                                                    precise float v10958, v10959, v10960, v10961, v10962, v10963;
                                                    precise float v10964;
                                                    [loop] while (true) {
                                                        uint4 v10698 = volume9.Load(int4(uint(min(v10668, float(uint((v9787.x * v10643))))), uint(min(v10668, float(uint((v9787.x * v10641))))), (v10683 + uint((min(v10668, float(uint((v9787.x * v10645)))) * 2.0f))), 0u));
                                                        uint v10700 = WaveActiveBitOr(v10698.x);
                                                        if (v10700 == 0u) {
                                                            v10952 = v10684;
                                                            v10953 = v10685;
                                                            v10954 = v10686;
                                                            v10955 = v10687;
                                                            v10956 = v10688;
                                                            v10957 = v10689;
                                                            v10958 = v10690;
                                                            v10959 = v10691;
                                                            v10960 = v10692;
                                                            v10961 = v10693;
                                                            v10962 = v10694;
                                                            v10963 = v10695;
                                                            v10964 = v10696;
                                                        } else {
                                                            uint v10705 = 0u;
                                                            precise float v10706 = v10684;
                                                            precise float v10707 = v10685;
                                                            precise float v10708 = v10686;
                                                            precise float v10709 = v10687;
                                                            precise float v10710 = v10688;
                                                            precise float v10711 = v10689;
                                                            precise float v10712 = v10690;
                                                            precise float v10713 = v10691;
                                                            precise float v10714 = v10692;
                                                            precise float v10715 = v10693;
                                                            precise float v10716 = v10694;
                                                            precise float v10717 = v10695;
                                                            precise float v10718 = v10696;
                                                            uint v10719 = v10700;
                                                            precise float v10922, v10923, v10924, v10925, v10926, v10927;
                                                            precise float v10936, v10937, v10938, v10940, v10941, v10942;
                                                            precise float v10945;
                                                            [loop] while (true) {
                                                                uint v10720 = uint(firstbitlow(v10719));
                                                                uint v10721 = (v10720 + (v10683 << 5u));
                                                                uint v10723 = (v10721 * 9u);
                                                                uint v10726 = ((v10723 + 1443u) << 4u);
                                                                float4 v10729 = values7[min(((v10721 << 1u) | 1u), 0x07ffffffu)];
                                                                uint v10733 = ((v10723 + 1448u) << 4u);
                                                                uint v10734 = (v9785 + v10726);
                                                                ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                                precise float3 origin = volumeRow3(volume, v10734);
                                                                uint v10749 = volume.Load(min((v9785 + (v10726 + 28u)), 0x7fffffc0u));
                                                                uint v10751 = (v9785 + v10733);
                                                                precise float3 axisX = volumeRow3(volume, v10751);
                                                                precise float3 axisY = volumeRow3(volume, v10751 + 16u);
                                                                precise float3 axisZ = volumeRow3(volume, v10751 + 32u);
                                                                precise float4 shape = volumeRow4(volume, v10751 + 48u);
                                                                precise float v10813 = (v10622 - origin.x);
                                                                precise float v10814 = (v10623 - origin.y);
                                                                precise float v10815 = (v10624 - origin.z);
                                                                precise float v10827 = mad(axisZ.z, v10815, mad(axisY.z, v10814, (axisX.z * v10813)));
                                                                precise float v10828 = mad(axisZ.y, v10815, mad(axisY.y, v10814, (axisX.y * v10813)));
                                                                precise float v10829 = mad(axisZ.x, v10815, mad(axisY.x, v10814, (axisX.x * v10813)));
                                                                uint v10830 = (1u << (v10720 & 31u));
                                                                precise float v10834 = mad((-shape.z), v10828, mad(shape.y, v10827, 1.0f));
                                                                precise float v10837 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                                precise float v10842 = (sqrt(mad((4.0f * v10828), v10837, (v10834 * v10834))) - v10834);
                                                                precise float v10845 = select((v10842 == 0.0f), 0.0f, (v10842 * (1.0f / (v10837 + v10837))));
                                                                precise float v10851 = select((v10827 == 0.0f), 0.0f, (v10827 * (1.0f / mad(v10845, shape.z, 1.0f))));
                                                                precise float v10856 = select((v10829 == 0.0f), 0.0f, (v10829 * (1.0f / mad(shape.x, v10851, mad(v10845, shape.w, 1.0f)))));
                                                                precise float v10875, v10876, v10877;
                                                                if (((v10749 >> 2u) & 1u) != 1u) {
                                                                    precise float v10873 = select((1.0f > sqrt(mad(v10856, v10856, mad(v10851, v10851, (v10845 * v10845))))), 1.0f, 0.0f);
                                                                    v10875 = v10873;
                                                                    v10876 = v10873;
                                                                    v10877 = v10873;
                                                                } else {
                                                                    precise float v10860 = select((abs(v10856) < 1.0f), 1.0f, 0.0f);
                                                                    precise float v10863 = select((abs(v10845) < 1.0f), 1.0f, 0.0f);
                                                                    precise float v10866 = select((abs(v10851) < 1.0f), 1.0f, 0.0f);
                                                                    v10875 = v10866;
                                                                    v10876 = v10863;
                                                                    v10877 = v10860;
                                                                }
                                                                uint v10886 = rawView(min(v744, 0x000f423fu)).Load(min(((v9785 + ((v10723 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                                precise float v10892 = ((((0.00392156886f * v10877) * v10876) * v10875) * float((v10886 & 255u)));
                                                                precise float v10893 = (v10892 * v10729.y);
                                                                precise float v10895 = (v10892 * v10729.x);
                                                                precise float v10896 = (v10892 * v10729.z);
                                                                precise float v10928, v10929, v10930, v10931, v10932, v10933;
                                                                if ((v10749 & 3u) == 0u) {
                                                                    v10922 = v10709;
                                                                    v10923 = v10710;
                                                                    v10924 = v10711;
                                                                    v10925 = v10712;
                                                                    v10926 = v10713;
                                                                    v10927 = v10714;
                                                                    v10928 = v10895;
                                                                    v10929 = v10896;
                                                                    v10930 = v10893;
                                                                    v10931 = 0.0f;
                                                                    v10932 = 0.0f;
                                                                    v10933 = 0.0f;
                                                                } else {
                                                                    precise float v10900 = (1.0f - v10892);
                                                                    precise float v10910 = (-v10892);
                                                                    v10922 = mad(v10910, v10709, v10709);
                                                                    v10923 = mad(v10910, v10710, v10710);
                                                                    v10924 = mad(v10910, v10711, v10711);
                                                                    v10925 = (v10900 * v10712);
                                                                    v10926 = (v10900 * v10713);
                                                                    v10927 = (v10900 * v10714);
                                                                    v10928 = ((v10895 - v10708) * v10892);
                                                                    v10929 = ((v10896 - v10706) * v10892);
                                                                    v10930 = ((v10893 - v10707) * v10892);
                                                                    v10931 = ((0.0f - v10718) * v10892);
                                                                    v10932 = ((0.0f - v10715) * v10892);
                                                                    v10933 = ((0.0f - v10716) * v10892);
                                                                }
                                                                v10936 = (v10718 + v10931);
                                                                v10937 = (v10715 + v10932);
                                                                v10938 = (v10706 + v10929);
                                                                v10940 = (v10707 + v10930);
                                                                v10941 = (v10708 + v10928);
                                                                v10942 = (v10933 + v10716);
                                                                precise float v10944 = mad((0.0322580636f * (-1.0f + v10717)), float(((v10749 >> 8u) & 31u)), (1.0f - v10717));
                                                                v10945 = mad(v10944, v10892, v10717);
                                                                if (v10719 == v10830) {
                                                                    break;
                                                                }
                                                                uint v10947 = (v10705 + 1u);
                                                                if (v10947 < 4096u) {
                                                                    uint next10719 = (v10830 ^ v10719);
                                                                    v10705 = v10947;
                                                                    v10706 = v10938;
                                                                    v10707 = v10940;
                                                                    v10708 = v10941;
                                                                    v10709 = v10922;
                                                                    v10710 = v10923;
                                                                    v10711 = v10924;
                                                                    v10712 = v10925;
                                                                    v10713 = v10926;
                                                                    v10714 = v10927;
                                                                    v10715 = v10937;
                                                                    v10716 = v10942;
                                                                    v10717 = v10945;
                                                                    v10718 = v10936;
                                                                    v10719 = next10719;
                                                                    continue;
                                                                }
                                                                return;
                                                            }
                                                            v10952 = v10938;
                                                            v10953 = v10940;
                                                            v10954 = v10941;
                                                            v10955 = v10922;
                                                            v10956 = v10923;
                                                            v10957 = v10924;
                                                            v10958 = v10925;
                                                            v10959 = v10926;
                                                            v10960 = v10927;
                                                            v10961 = v10937;
                                                            v10962 = v10942;
                                                            v10963 = v10945;
                                                            v10964 = v10936;
                                                        }
                                                        uint v10965 = (v10683 + 1u);
                                                        if (v10965 == 2u) {
                                                            break;
                                                        }
                                                        v10683 = v10965;
                                                        v10684 = v10952;
                                                        v10685 = v10953;
                                                        v10686 = v10954;
                                                        v10687 = v10955;
                                                        v10688 = v10956;
                                                        v10689 = v10957;
                                                        v10690 = v10958;
                                                        v10691 = v10959;
                                                        v10692 = v10960;
                                                        v10693 = v10961;
                                                        v10694 = v10962;
                                                        v10695 = v10963;
                                                        v10696 = v10964;
                                                    }
                                                    v10969 = v10952;
                                                    v10970 = v10953;
                                                    v10971 = v10954;
                                                    v10972 = v10955;
                                                    v10973 = v10956;
                                                    v10974 = v10957;
                                                    v10975 = v10958;
                                                    v10976 = v10959;
                                                    v10977 = v10960;
                                                    v10978 = v10961;
                                                    v10979 = v10962;
                                                    v10980 = v10963;
                                                    v10981 = v10964;
                                                } else {
                                                    v10969 = v10625;
                                                    v10970 = v10628;
                                                    v10971 = v10639;
                                                    v10972 = v10652;
                                                    v10973 = v10651;
                                                    v10974 = v10650;
                                                    v10975 = v10489;
                                                    v10976 = v10490;
                                                    v10977 = v10491;
                                                    v10978 = v10653;
                                                    v10979 = v10646;
                                                    v10980 = 0.0f;
                                                    v10981 = v10646;
                                                }
                                            } else {
                                                v10969 = v10625;
                                                v10970 = v10628;
                                                v10971 = v10639;
                                                v10972 = v10652;
                                                v10973 = v10651;
                                                v10974 = v10650;
                                                v10975 = v10489;
                                                v10976 = v10490;
                                                v10977 = v10491;
                                                v10978 = v10653;
                                                v10979 = v10646;
                                                v10980 = 0.0f;
                                                v10981 = v10646;
                                            }
                                            precise float v10983 = (1.0f / v10979);
                                            precise float v10986 = select((v10978 == 0.0f), 0.0f, (v10983 * v10978));
                                            precise float v10989 = select((v10981 == 0.0f), 0.0f, (v10983 * v10981));
                                            bool v10990 = and((0.0f < v10979), v9382);
                                            precise float v10991 = select(v10990, v10986, v10978);
                                            precise float v11223, v11224, v11225;
                                            if (!(0.0f == v10980)) {
                                                v11223 = 0.0f;
                                                v11224 = 0.0f;
                                                v11225 = 0.0f;
                                            } else {
                                                float4 v10994 = constants1[33u];
                                                float4 v10999 = constants1[34u];
                                                float4 v11004 = constants1[35u];
                                                precise float v11017 = mad(v11004.z, v10624, mad(v11004.y, v10623, (v11004.x * v10622)));
                                                precise float v11018 = (v10994.w + mad(v10994.z, v10624, mad(v10994.y, v10623, (v10994.x * v10622))));
                                                precise float v11019 = (v10999.w + mad(v10999.z, v10624, mad(v10999.y, v10623, (v10999.x * v10622))));
                                                precise float v11021 = mad(v11018, 2.0f, -1.0f);
                                                precise float v11023 = mad(v11019, 2.0f, -1.0f);
                                                bool v11031 = or((abs(v11023) > 1.0f), (abs(v11021) > 1.0f));
                                                bool v11032 = and(v11031, v9382);
                                                precise float v11033 = select(v11032, 0.0f, v11019);
                                                uint v11034 = select(v11032, 0x3f800000u, (0x7fffffffu & asuint(v11021)));
                                                precise float v11035 = select(v11032, 0.0f, v11018);
                                                precise float v11036 = select(v11032, 0.0f, v11017);
                                                uint v11051;
                                                precise float v11052, v11053, v11054;
                                                if (v11031) {
                                                    v11051 = v11034;
                                                    v11052 = v11033;
                                                    v11053 = v11035;
                                                    v11054 = v11036;
                                                } else {
                                                    precise float v11041 = (-0.899999976f + max(asfloat(v11034), asfloat((0x7fffffffu & asuint(v11023)))));
                                                    float4 v11045 = image20.SampleLevel(filter2, float2(v11035, v11033), 1.0f);
                                                    v11051 = asuint(saturate((10.0f * v11041)));
                                                    v11052 = v11045.x;
                                                    v11053 = v11045.y;
                                                    v11054 = v11045.z;
                                                }
                                                float4 v11066 = constants0[134u];
                                                float4 v11068 = constants0[148u];
                                                float4 v11070 = constants0[161u];
                                                float4 v11072 = constants0[162u];
                                                uint4 v11074 = asuint(constants1[3u]);
                                                float3 v11077 = records2.Load<float3>((1996u + v251));
                                                float4 v11090 = constants0[68u];
                                                float4 v11093 = constants0[69u];
                                                float4 v11097 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v10438)))), 0.0f);
                                                precise float v11101 = (-1.44269502f * min(v11054, max(0.0f, mad(v11053, (v11004.w + v11017), (-v11052)))));
                                                precise float v11104 = saturate((v11066.w * v10438));
                                                precise float v11106 = (v11070.z * v10560);
                                                precise float v11107 = mad(v11077.z, v10622, v11077.x);
                                                precise float v11108 = mad(v11077.z, v10623, v11077.y);
                                                precise float v11109 = select(and(isinf(-2.0f), v9382), 2.0f, -2.0f);
                                                precise float v11111 = saturate((mad(v11068.z, max(max(v10972, v10973), v10974), -1.0f) * v11109));
                                                float4 v11115 = layers13.SampleLevel(filter2, float3(v11107, v11108, 0.0f), 0.0f);
                                                float4 v11119 = layers23.SampleLevel(filter2, float3(v11107, v11108, 0.0f), 0.0f);
                                                precise float v11123 = (v11111 * v10991);
                                                precise float v11125 = saturate((exp2(v11101) + v11090.y));
                                                precise float v11127 = params1.Load<float>((1224u + v9604));
                                                precise float v11132 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                                precise float v11138 = mad((-v11123), v11123, 1.0f);
                                                precise float v11142 = mad((v11090.z - v11125), asfloat(v11051), v11125);
                                                precise float v11145 = (v11142 * v10560);
                                                precise float v11149 = saturate((1.33333337f * (-0.25f + v11142)));
                                                precise float v11153 = ((v10480.x * v10488) * v11149);
                                                precise float v11154 = ((v10480.y * v10488) * v11149);
                                                precise float v11155 = ((v10480.z * v10488) * v11149);
                                                precise float v11156 = exp2((1.5f * log2(mad((-(v9574 + v9574)), v11123, mad(v11123, v11123, 1.0f)))));
                                                precise float v11175 = select((v11138 == 0.0f), 0.0f, (v11138 * (1.0f / v11156)));
                                                precise float v11176 = (0.0795774683f * v11175);
                                                precise float v11198 = mad((historyScale * (0.886227548f * (v11119.y - v11115.y))), v11104, (historyScale * (0.886227548f * v11115.y)));
                                                precise float v11199 = mad((historyScale * (0.886227548f * (v11119.x - v11115.x))), v11104, (historyScale * (0.886227548f * v11115.x)));
                                                precise float v11200 = mad((historyScale * (0.886227548f * (v11119.z - v11115.z))), v11104, (historyScale * (0.886227548f * v11115.z)));
                                                precise float v11201 = select(v10990, v10989, 1.0f);
                                                precise float v11205 = ((v11198 * v11201) * v11106);
                                                precise float v11206 = ((v11199 * v11201) * v11106);
                                                precise float v11207 = ((v11200 * v11201) * v11106);
                                                precise float v11214 = mad(mad((v11132 * ((v11093.y * v11145) * v11097.y)), v11176, v11205), v10973, ((v11072.w * v10976) * v11205));
                                                precise float v11215 = mad(mad((v11132 * ((v11093.x * v11145) * v11097.x)), v11176, v11206), v10972, ((v11072.w * v10977) * v11206));
                                                precise float v11216 = mad(mad((v11132 * ((v11093.z * v11145) * v11097.z)), v11176, v11207), v10974, ((v11072.w * v10975) * v11207));
                                                precise float v11217 = select(and((v11074.w == 0u), v10990), v10989, 1.0f);
                                                precise float v11218 = mad((max(min(v11154, 0.0f), min(max(v11154, 0.0f), v11127)) * v10560), v11217, v11214);
                                                precise float v11219 = mad((max(min(v11153, 0.0f), min(max(v11153, 0.0f), v11127)) * v10560), v11217, v11215);
                                                precise float v11220 = mad((max(min(v11155, 0.0f), min(max(v11155, 0.0f), v11127)) * v10560), v11217, v11216);
                                                v11223 = v11220;
                                                v11224 = v11218;
                                                v11225 = v11219;
                                            }
                                            precise float v11226 = (-1.44269502f * v10431);
                                            precise float v11234 = exp2((v11226 * v10971));
                                            precise float v11235 = exp2((v11226 * v10970));
                                            precise float v11236 = exp2((v11226 * v10969));
                                            precise float v11247 = mad((((1.0f - v11234) * v11225) * (1.0f / max(9.99999997e-07f, v10971))), v10410, v10424);
                                            precise float v11252 = guardedProduct(v11234, v10410);
                                            precise float v11254 = mad((((1.0f - v11235) * v11224) * (1.0f / max(9.99999997e-07f, v10970))), v10411, v10425);
                                            precise float v11259 = guardedProduct(v11235, v10411);
                                            precise float v11260 = mad((((1.0f - v11236) * v11223) * (1.0f / max(9.99999997e-07f, v10969))), v10412, v10423);
                                            precise float v11265 = guardedProduct(v11236, v10412);
                                            v11268 = v11260;
                                            v11269 = v11265;
                                            v11270 = v11259;
                                            v11271 = v11252;
                                            v11272 = v11254;
                                            v11273 = v11247;
                                        }
                                        v11286 = mad((-1.0f + v11269), v9319, 1.0f);
                                        v11287 = (v11273 * v9319);
                                        v11288 = mad((-1.0f + v11270), v9319, 1.0f);
                                        v11289 = (v11268 * v9319);
                                        v11290 = mad((-1.0f + v11271), v9319, 1.0f);
                                        v11291 = (v11272 * v9319);
                                    }
                                }
                                float4 v11292 = constants0[161u];
                                precise float v11297 = max(0.0500000007f, saturate(mad(v643, v11292.x, v11292.y)));
                                precise float v11298 = (v11297 * v11290);
                                precise float v11299 = (v11297 * v11288);
                                precise float v11300 = (v11297 * v11286);
                                float4 v11301 = constants0[135u];
                                precise float v11429, v11430, v11431, v11432, v11433, v11434;
                                if (!(v9309 < abs(v11301.x))) {
                                    v11429 = v11300;
                                    v11430 = v11287;
                                    v11431 = v11299;
                                    v11432 = v11289;
                                    v11433 = v11298;
                                    v11434 = v11291;
                                } else {
                                    precise float v11306 = abs(v514);
                                    precise float v11307 = abs(v520);
                                    precise float v11308 = abs(v750);
                                    bool v11311 = and((v11308 >= v11306), (v11308 >= v11307));
                                    bool v11312 = (v11307 >= v11306);
                                    precise float v11313 = select(v11312, v520, v514);
                                    precise float v11314 = select(v11311, v750, v11313);
                                    bool v11316 = (v520 < 0.0f);
                                    precise float v11317 = (-v520);
                                    precise float v11318 = select(v11316, v765, v750);
                                    precise float v11319 = select(v11312, v11318, v11317);
                                    precise float v11320 = select(v11311, v11317, v11319);
                                    bool v11321 = (v750 < 0.0f);
                                    bool v11322 = (v514 < 0.0f);
                                    precise float v11323 = select(v11321, v759, v514);
                                    precise float v11324 = select(v11322, v750, v765);
                                    precise float v11325 = select(v11312, v514, v11324);
                                    precise float v11326 = select(v11311, v11323, v11325);
                                    uint v11327 = select(v11321, 5u, 4u);
                                    uint v11328 = select(v11316, 3u, 2u);
                                    uint v11329 = select(v11322, 1u, 0u);
                                    uint v11330 = select(v11312, v11328, v11329);
                                    uint v11331 = select(v11311, v11327, v11330);
                                    precise float v11333 = (1.0f / abs((v11314 * 2.0f)));
                                    precise float v11338 = mad(((v11326 * v11333) + 1.5f), 2.0f, -3.0f);
                                    precise float v11339 = mad(((v11320 * v11333) + 1.5f), 2.0f, -3.0f);
                                    precise float v11340 = (-v11338);
                                    precise float v11341 = (-v11339);
                                    bool v11342 = (v11331 == 1u);
                                    precise float v11343 = select(v11342, -1.0f, 1.0f);
                                    bool v11344 = (v11331 == 2u);
                                    bool v11345 = (v11331 == 3u);
                                    bool v11347 = (v11331 == 4u);
                                    precise float v11349 = select(or(v11347, or(v11345, v11344)), v11338, v11343);
                                    bool v11350 = (v11331 == 5u);
                                    precise float v11351 = select(v11350, v11340, v11349);
                                    precise float v11352 = select(v11344, 1.0f, v11341);
                                    precise float v11353 = select(v11345, -1.0f, v11352);
                                    precise float v11354 = select(v11342, v11338, v11340);
                                    precise float v11355 = select(v11344, v11339, v11354);
                                    precise float v11356 = select(v11345, v11341, v11355);
                                    precise float v11357 = select(v11347, 1.0f, v11356);
                                    precise float v11358 = select(v11350, -1.0f, v11357);
                                    float4 v11359 = cubeMap26.SampleLevel(filter2, float3(v11351, v11353, v11358), 0.0f);
                                    float2 v11364 = records2.Load<float2>((600u + v251));
                                    float4 v11367 = constants0[62u];
                                    float4 v11370 = constants0[145u];
                                    precise float v11379 = (v768 - v11364.y);
                                    precise float v11380 = (v9296 - v11364.y);
                                    precise float v11381 = (v9295 - v11364.x);
                                    precise float v11382 = (v763 - v11364.x);
                                    precise float v11383 = (v11370.z + v757);
                                    precise float v11386 = (v11370.z + v674);
                                    precise float v11393 = (sqrt(mad(v11383, v11383, mad(v11382, v11382, (v11379 * v11379)))) - v11370.z);
                                    precise float v11394 = (sqrt(mad(v11386, v11386, mad(v11381, v11381, (v11380 * v11380)))) - v11370.z);
                                    bool v11401 = (0.0f < saturate(((v11393 - v11367.x) * v11367.z)));
                                    bool v11402 = (0.0f < saturate(((v11394 - v11367.x) * v11367.z)));
                                    precise float v11403 = (historyScale * v11359.z);
                                    precise float v11404 = (historyScale * v11359.y);
                                    precise float v11405 = (historyScale * v11359.x);
                                    bool v11407 = select(v11402, v11401, (v11401 != true));
                                    if (v11407) {
                                        v11429 = v11300;
                                        v11430 = v11287;
                                        v11431 = v11299;
                                        v11432 = v11289;
                                        v11433 = v11298;
                                        v11434 = v11291;
                                    } else {
                                        float4 v11409 = cubeMap27.SampleLevel(filter2, float3(v11351, v11353, v11358), 0.0f);
                                        bool v11421 = and(v11402, v840);
                                        precise float v11422 = select(v11421, mad(v11409.x, v11287, v11405), mad(v11405, v11298, v11287));
                                        precise float v11423 = select(v11421, mad(v11409.y, v11291, v11404), mad(v11404, v11299, v11291));
                                        precise float v11424 = select(v11421, mad(v11409.z, v11289, v11403), mad(v11403, v11300, v11289));
                                        v11429 = (v11409.z * v11300);
                                        v11430 = v11422;
                                        v11431 = (v11409.y * v11299);
                                        v11432 = v11424;
                                        v11433 = (v11409.x * v11298);
                                        v11434 = v11423;
                                    }
                                }
                                v11446 = (v11432 * v3549);
                                v11447 = mad((-1.0f + v11433), v3549, 1.0f);
                                v11448 = mad((-1.0f + v11429), v3549, 1.0f);
                                v11449 = mad((-1.0f + v11431), v3549, 1.0f);
                                v11450 = (v11430 * v3549);
                                v11451 = (v11434 * v3549);
                            }
                            bool v11456 = select(v834, and(v678, v647), v678);
                            bool v11457 = and(v679, v11456);
                            bool v11458 = (true != v11457);
                            precise float v12719, v12721, v12723, v12724;
                            uint v12720, v12722, v12725;
                            if (and((((v733 >> 22u) & 1u) == 1u), or(v9294, v11457))) {
                                precise float v11464 = select(v9289, min(v643, v9304), v643);
                                precise float v11465 = select(v11457, v11464, 1.0f);
                                precise float v11466 = select(v11457, 0.0f, v9304);
                                bool v11467 = select(v681, false, v647);
                                bool v11468 = select(v834, v11467, (v681 != true));
                                bool v11469 = and(v9294, v11468);
                                precise float v11471 = select(v840, v11466, 0.0f);
                                precise float v11472 = select(v11469, v11471, v11466);
                                precise float v11474 = select(v840, max(9.99999975e-05f, (v643 - v11466)), 0.0f);
                                precise float v11475 = select(v11469, v11474, v11465);
                                precise float v11477 = mad(v11472, v514, v9295);
                                precise float v11478 = mad(v11472, v520, v9296);
                                uint4 v11479 = asuint(constants0[115u]);
                                uint4 v11484 = asuint(constants0[116u]);
                                uint v11594, v11595, v11596, v11597, v11598, v11599;
                                if ((v11479.w & 8u) == 0u) {
                                    v11594 = v11479.z;
                                    v11595 = v11479.y;
                                    v11596 = v11479.x;
                                    v11597 = v11484.y;
                                    v11598 = v11484.z;
                                    v11599 = v11484.x;
                                } else {
                                    float4 v11491 = constants4[0u];
                                    float4 v11496 = constants4[1u];
                                    precise float v11502 = (v11477 - v11496.x);
                                    precise float v11504 = (v11477 - v11491.x);
                                    precise float v11511 = select((v11502 == 0.0f), 0.0f, (v11502 * (1.0f / v11496.z)));
                                    precise float v11515 = mad((-(v11478 - v11496.y)), (1.0f / v11496.w), 1.0f);
                                    precise float v11518 = select((v11504 == 0.0f), 0.0f, (v11504 * (1.0f / v11491.z)));
                                    precise float v11520 = mad((-(v11478 - v11491.y)), (1.0f / v11491.w), 1.0f);
                                    float4 v11521 = image30.SampleLevel(filter2, float2(v11511, v11515), 0.0f);
                                    float4 v11526 = image29.SampleLevel(filter2, float2(v11518, v11520), 0.0f);
                                    float4 v11531 = image31.SampleLevel(filter2, float2(v11511, v11515), 0.0f);
                                    float4 v11536 = image28.SampleLevel(filter2, float2(v11518, v11520), 0.0f);
                                    precise float v11547 = abs((mad(-0.5f, v11496.z, v11477) - v11496.x));
                                    precise float v11550 = select((v11547 == 0.0f), 0.0f, (v11547 * (1.0f / (v11496.z * 0.5f))));
                                    precise float v11552 = abs((mad(-0.5f, v11496.w, v11478) - v11496.y));
                                    precise float v11555 = select((v11552 == 0.0f), 0.0f, (v11552 * (1.0f / (v11496.w * 0.5f))));
                                    precise float v11560 = saturate((5.00000048f * (-0.800000012f + max(saturate(v11550), saturate(v11555)))));
                                    precise float v11563 = ((v11560 * v11560) * mad(-2.0f, v11560, 3.0f));
                                    precise float v11574 = mad(v11563, (v11526.w - v11521.w), v11521.w);
                                    precise float v11578 = mad(v11563, (v11536.w - v11531.w), v11531.w);
                                    v11594 = asuint((mad(v11563, (v11526.z - v11521.z), v11521.z) * v11574));
                                    v11595 = asuint((mad(v11563, (v11526.y - v11521.y), v11521.y) * v11574));
                                    v11596 = asuint((mad(v11563, (v11526.x - v11521.x), v11521.x) * v11574));
                                    v11597 = asuint((mad(v11563, (v11536.y - v11531.y), v11531.y) * v11578));
                                    v11598 = asuint((mad(v11563, (v11536.z - v11531.z), v11531.z) * v11578));
                                    v11599 = asuint((mad(v11563, (v11536.x - v11531.x), v11531.x) * v11578));
                                }
                                uint v11629, v11630, v11631, v11632, v11633, v11634;
                                if ((v11479.w & 40u) != 40u) {
                                    v11629 = v11594;
                                    v11630 = v11595;
                                    v11631 = v11596;
                                    v11632 = v11597;
                                    v11633 = v11598;
                                    v11634 = v11599;
                                } else {
                                    v11629 = asuint((asfloat(v11479.z) * asfloat(v11594)));
                                    v11630 = asuint((asfloat(v11479.y) * asfloat(v11595)));
                                    v11631 = asuint((asfloat(v11479.x) * asfloat(v11596)));
                                    v11632 = asuint((asfloat(v11484.y) * asfloat(v11597)));
                                    v11633 = asuint((asfloat(v11484.z) * asfloat(v11598)));
                                    v11634 = asuint((asfloat(v11484.x) * asfloat(v11599)));
                                }
                                uint v11673, v11674, v11675, v11676, v11677, v11678;
                                if ((v11479.w & 16u) == 0u) {
                                    v11673 = v11629;
                                    v11674 = v11630;
                                    v11675 = v11631;
                                    v11676 = v11632;
                                    v11677 = v11633;
                                    v11678 = v11634;
                                } else {
                                    float4 v11638 = constants0[112u];
                                    float4 v11643 = constants0[113u];
                                    precise float v11647 = asfloat(v11631);
                                    precise float v11649 = asfloat(v11630);
                                    precise float v11651 = asfloat(v11629);
                                    precise float v11653 = asfloat(v11634);
                                    precise float v11655 = asfloat(v11632);
                                    precise float v11657 = asfloat(v11633);
                                    v11673 = asuint(mad(v11638.w, (v11638.z - v11651), v11651));
                                    v11674 = asuint(mad(v11638.w, (v11638.y - v11649), v11649));
                                    v11675 = asuint(mad(v11638.w, (v11638.x - v11647), v11647));
                                    v11676 = asuint(mad(v11638.w, (v11643.y - v11655), v11655));
                                    v11677 = asuint(mad(v11638.w, (v11643.z - v11657), v11657));
                                    v11678 = asuint(mad(v11638.w, (v11643.x - v11653), v11653));
                                }
                                precise float v11679 = (v256.x + v11477);
                                precise float v11681 = asfloat(v11675);
                                precise float v11682 = max(asfloat(v11678), v11681);
                                precise float v11684 = asfloat(v11674);
                                precise float v11685 = max(asfloat(v11676), v11684);
                                precise float v11687 = asfloat(v11673);
                                precise float v11688 = max(asfloat(v11677), v11687);
                                precise float v11689 = (v256.y + v11478);
                                precise float v11690 = ((v11472 * v750) + v378);
                                precise float v12631, v12632, v12633;
                                if (v11458) {
                                    v12631 = 0.0f;
                                    v12632 = 0.0f;
                                    v12633 = 0.0f;
                                } else {
                                    float3 v11693 = records2.Load<float3>((1756u + v251));
                                    precise float v11698 = records2.Load<float>((1784u + v251));
                                    precise float v11701 = records2.Load<float>((1792u + v251));
                                    precise float v11703 = (v11679 - v11693.x);
                                    precise float v11705 = (v11689 - v11693.y);
                                    precise float v11707 = (v11690 - v11693.z);
                                    precise float v11716 = max(asfloat((0x7fffffffu & asuint(v11703))), asfloat((0x7fffffffu & asuint(v11705))));
                                    precise float v11723 = sqrt(mad(v11690, v11690, mad(v11679, v11679, (v11689 * v11689))));
                                    uint v11724 = uint(log2((v11701 * max(v11716, asfloat((0x7fffffffu & asuint(v11707)))))));
                                    uint v11762;
                                    if (6u <= v11724) {
                                        v11762 = 0xffffffffu;
                                    } else {
                                        precise float v11731 = (1.0f / ((0.03125f * v11698) * float((1u << (v11724 & 31u)))));
                                        precise float v11734 = select((v11703 == 0.0f), 0.0f, (v11703 * v11731));
                                        precise float v11737 = select((v11705 == 0.0f), 0.0f, (v11705 * v11731));
                                        precise float v11740 = select((v11707 == 0.0f), 0.0f, (v11707 * v11731));
                                        uint v11745 = records2.Load((1772u + v251));
                                        precise float v11747 = float(int(v11745));
                                        uint v11757 = ((((v11745 * v11724) + uint((v11747 * mad(v11734, 0.5f, 0.5f)))) * v11745) + uint((v11747 * mad(v11737, 0.5f, 0.5f))));
                                        v11762 = ((v11757 * v11745) + uint((v11747 * mad(v11740, 0.5f, 0.5f))));
                                    }
                                    bool v11763 = (0xffffffffu != v11762);
                                    uint v11765 = select(v11763, (v11762 << 3u), 0xffffffffu);
                                    uint v11778, v11779, v11780;
                                    if (v11763) {
                                        float4 v11769 = values10[min(v11765, 0x07ffffffu)];
                                        uint v11771 = asuint(v11769.x);
                                        uint v11776 = select((0u != (0xffffff7fu & v11771)), 1u, 0u);
                                        v11778 = (0xffffff00u & v11771);
                                        v11779 = (255u & v11771);
                                        v11780 = v11776;
                                    } else {
                                        v11778 = 0u;
                                        v11779 = 0u;
                                        v11780 = 0u;
                                    }
                                    if (0u == v11780) {
                                        v12631 = 0.0f;
                                        v12632 = 0.0f;
                                        v12633 = 0.0f;
                                    } else {
                                        precise float v11784 = (0.0250000004f * v11723);
                                        uint v11788 = ((biasWords.x >> 28u) & 12u);
                                        uint v11793 = 0u;
                                        precise float v11794 = 0.0f;
                                        precise float v11795 = 0.0f;
                                        precise float v11796 = 0.0f;
                                        precise float v12622, v12623, v12624;
                                        [loop] while (true) {
                                            uint v11815;
                                            if (v11793 == 0u) {
                                                v11815 = v11778;
                                            } else {
                                                uint v11812;
                                                if (0u != ((1u << ((v11793 + 0xffffffffu) & 31u)) & v11779)) {
                                                    float4 v11808 = values10[min((v11793 + v11765), 0x07ffffffu)];
                                                    v11812 = asuint(v11808.x);
                                                } else {
                                                    v11812 = 0u;
                                                }
                                                v11815 = v11812;
                                            }
                                            if (v11815 == 0u) {
                                                v12622 = v11794;
                                                v12623 = v11795;
                                                v12624 = v11796;
                                            } else {
                                                uint v11821 = 0u;
                                                precise float v11822 = v11794;
                                                precise float v11823 = v11795;
                                                precise float v11824 = v11796;
                                                uint v11825 = v11815;
                                                precise float v12611, v12612, v12613;
                                                [loop] while (true) {
                                                    uint v11826 = uint(firstbitlow(v11825));
                                                    uint v11828 = (1u << (v11826 & 31u));
                                                    if (0u != (v11828 & v11815)) {
                                                        uint v11834 = ((((v11793 << 5u) + 0xfffffff8u) + v11826) << 9u);
                                                        uint v11836 = min((v11834 + v11788), 0x7fffffc0u);
                                                        float3 v11837 = records0.Load<float3>(v11836);
                                                        uint v11843 = min(((v11834 + 16u) + v11788), 0x7fffffc0u);
                                                        uint3 v11844 = records0.Load3(v11843);
                                                        uint v11848 = (0x7fffffc0u - v11788);
                                                        uint4 v11851 = records0.Load4((min((v11834 | 32u), v11848) + v11788));
                                                        float2 v11859 = records0.Load<float2>((min((v11834 | 56u), v11848) + v11788));
                                                        uint v11862 = asuint(v11859.y);
                                                        precise float v11864 = f16tof32((v11844.y >> 16u));
                                                        precise float v11866 = (v11837.y - v11689);
                                                        precise float v11867 = (v11837.x - v11679);
                                                        precise float v11869 = f16tof32((v11851.x >> 16u));
                                                        precise float v11871 = (v11837.z - v11690);
                                                        precise float v11872 = f16tof32(v11844.y);
                                                        precise float v11876 = f16tof32(v11851.x);
                                                        precise float v11878 = f16tof32(v11851.w);
                                                        uint v11879 = asuint(v11878);
                                                        precise float v11880 = f16tof32(v11844.z);
                                                        precise float v11883 = f16tof32((v11851.w >> 16u));
                                                        uint v11884 = asuint(v11883);
                                                        precise float v11885 = f16tof32(v11851.y);
                                                        precise float v11889 = max(mad(v11880, v11880, mad(v11872, v11872, (v11864 * v11864))), 1.17549435e-38f);
                                                        precise float v11890 = rsqrt(v11889);
                                                        precise float v11891 = mad(v11871, v11871, mad(v11867, v11867, (v11866 * v11866)));
                                                        precise float v11892 = max(mad(v11885, v11885, mad(v11876, v11876, (v11869 * v11869))), 1.17549435e-38f);
                                                        precise float v11893 = rsqrt(v11892);
                                                        precise float v11895 = rsqrt(max(v11891, 1.17549435e-38f));
                                                        precise float v11896 = (v11890 * v11872);
                                                        precise float v11897 = (v11890 * v11864);
                                                        precise float v11898 = (v11890 * v11880);
                                                        precise float v11899 = (v11893 * v11869);
                                                        precise float v11900 = (v11893 * v11876);
                                                        precise float v11901 = (v11893 * v11885);
                                                        precise float v11909 = mad(v11901, v11897, (-(v11899 * v11898)));
                                                        precise float v11911 = mad(v11900, v11898, (-(v11901 * v11896)));
                                                        precise float v11913 = mad(v11899, v11896, (-(v11900 * v11897)));
                                                        uint v11918 = v11843 == 0x7fffffc0u ? v11844.x : v11844.z;
                                                        precise float v12078;
                                                        if ((v11844.z & 0x00020000u) != 0u) {
                                                            v12078 = 0.0f;
                                                        } else {
                                                            precise float v11922 = select((((v11918 >> 20u) & 1u) == 1u), 0.0f, 1.0f);
                                                            precise float v12064;
                                                            if ((v11918 & 0x01000000u) == 0u) {
                                                                v12064 = v11922;
                                                            } else {
                                                                // This path defaults to plane 1 for indices past 7.
                                                                precise float v12054 = lightPlaneMask(v11834, v11788, v11862 >> 24u, -float3(v11867, v11866, v11871), true);
                                                                precise float v12060 = select((((v11918 >> 27u) & 1u) == 1u), (1.0f - v12054), v12054);
                                                                v12064 = (v11922 * v12060);
                                                            }
                                                            precise float v12069 = ((1.0f / max(9.99999975e-05f, (4.99999987e-06f * v11723))) * f16tof32(v11851.w));
                                                            v12078 = ((f16tof32((32736u & (v11844.x >> 17u))) * v12064) * saturate(v12069));
                                                        }
                                                        uint v12084 = (v11918 >> 30u);
                                                        precise float v12598, v12599, v12600, v12601;
                                                        if (or((0.0f < v12078), (0.0f > v12078))) {
                                                            precise float v12093 = f16tof32(v11851.w);
                                                            precise float v12094 = (v12093 * v12093);
                                                            precise float v12095 = f16tof32(v11862);
                                                            precise float v12098 = mad(v11871, v11898, mad(v11867, v11896, (v11866 * v11897)));
                                                            float2 v12101 = records0.Load<float2>(min(((v11834 + 88u) + v11788), 0x7fffffc0u));
                                                            uint v12104 = asuint(v12101.y);
                                                            precise float v12583;
                                                            if (v12084 != 1u) {
                                                                if (v12084 != 0u) {
                                                                    if (v12084 != 2u) {
                                                                        precise float v12581;
                                                                        if (-0.0f > v12098) {
                                                                            precise float v12286 = (-v11867);
                                                                            precise float v12296 = (-v11871);
                                                                            precise float v12297 = mad(v12296, v11901, mad(v12286, v11900, (-(v11866 * v11899))));
                                                                            precise float v12298 = mad(v12296, v11913, mad(v12286, v11909, (-(v11866 * v11911))));
                                                                            bool v12304 = (0.0f <= v12297);
                                                                            precise float v12305 = (-v12298);
                                                                            precise float v12306 = (-v11866);
                                                                            precise float v12311 = mad(v11899, v11878, (-(v11911 * v11883)));
                                                                            uint v12313 = select(v12304, v11879, (v11879 ^ 0x80000000u));
                                                                            precise float v12315 = mad(v11900, v11878, (-(v11909 * v11883)));
                                                                            precise float v12317 = mad(v11901, v11878, (-(v11913 * v11883)));
                                                                            precise float v12319 = (v12311 + v11866);
                                                                            precise float v12321 = (-asfloat(v12313));
                                                                            precise float v12322 = mad(v12321, v11899, mad(v12305, v11911, v12306));
                                                                            precise float v12323 = mad(v12321, v11900, mad(v12305, v11909, v12286));
                                                                            precise float v12325 = mad((-v11911), v11883, mad(v11878, (-v11899), v11866));
                                                                            precise float v12326 = mad(v12321, v11901, mad(v12305, v11913, v12296));
                                                                            precise float v12327 = (v12315 + v11867);
                                                                            precise float v12331 = mad((-v11909), v11883, mad(v11878, (-v11900), v11867));
                                                                            precise float v12334 = mad((-v11913), v11883, mad(v11878, (-v11901), v11871));
                                                                            precise float v12336 = mad(v11911, v11883, mad(v11899, v11878, v11866));
                                                                            bool v12337 = (0.0f <= v12298);
                                                                            precise float v12339 = (v12317 + v11871);
                                                                            precise float v12342 = (v11867 - v12315);
                                                                            precise float v12343 = (v11866 - v12311);
                                                                            precise float v12344 = mad(v11909, v11883, mad(v11900, v11878, v11867));
                                                                            precise float v12345 = max(mad(v12326, v12326, mad(v12323, v12323, (v12322 * v12322))), 1.17549435e-38f);
                                                                            precise float v12346 = rsqrt(v12345);
                                                                            precise float v12348 = mad(v11913, v11883, mad(v11901, v11878, v11871));
                                                                            precise float v12349 = (-v12297);
                                                                            uint v12353 = select(v12337, v11884, (v11884 ^ 0x80000000u));
                                                                            precise float v12361 = (-asfloat(v12353));
                                                                            precise float v12362 = mad(v12361, v11911, mad(v12349, v11899, v12306));
                                                                            precise float v12363 = mad(v12361, v11909, mad(v12349, v11900, v12286));
                                                                            precise float v12364 = mad(v12361, v11913, mad(v12349, v11901, v12296));
                                                                            precise float v12367 = max(mad(v12339, v12339, mad(v12327, v12327, (v12319 * v12319))), 1.17549435e-38f);
                                                                            precise float v12368 = rsqrt(v12367);
                                                                            precise float v12370 = (v11871 - v12317);
                                                                            precise float v12373 = max(mad(v12334, v12334, mad(v12331, v12331, (v12325 * v12325))), 1.17549435e-38f);
                                                                            precise float v12374 = rsqrt(v12373);
                                                                            uint4 v12375 = records0.Load4(v11836);
                                                                            uint4 v12377 = records0.Load4(v11843);
                                                                            precise float v12380 = mad((v12346 * v12326), v11901, mad((v12346 * v12323), v11900, ((v12346 * v12322) * v11899)));
                                                                            uint v12381 = asuint(v12380);
                                                                            precise float v12383 = max(mad(v12348, v12348, mad(v12344, v12344, (v12336 * v12336))), 1.17549435e-38f);
                                                                            precise float v12384 = rsqrt(v12383);
                                                                            precise float v12385 = (v12368 * v12339);
                                                                            precise float v12386 = (v12368 * v12319);
                                                                            precise float v12387 = (v12368 * v12327);
                                                                            precise float v12389 = (v12374 * v12331);
                                                                            precise float v12390 = (v12374 * v12334);
                                                                            precise float v12392 = (v12374 * v12325);
                                                                            precise float v12393 = max(mad(v12364, v12364, mad(v12363, v12363, (v12362 * v12362))), 1.17549435e-38f);
                                                                            precise float v12394 = rsqrt(v12393);
                                                                            precise float v12399 = (v12384 * v12348);
                                                                            precise float v12401 = mad(v12387, v12390, (-(v12385 * v12389)));
                                                                            precise float v12403 = mad(v12385, v12392, (-(v12386 * v12390)));
                                                                            precise float v12405 = (v12384 * v12344);
                                                                            precise float v12406 = (v12384 * v12336);
                                                                            precise float v12409 = max(mad(v12370, v12370, mad(v12342, v12342, (v12343 * v12343))), 1.17549435e-38f);
                                                                            precise float v12410 = rsqrt(v12409);
                                                                            precise float v12412 = mad(v12386, v12389, (-(v12387 * v12392)));
                                                                            precise float v12416 = mad(v12405, v12385, (-(v12399 * v12387)));
                                                                            precise float v12420 = mad(v12399, v12386, (-(v12406 * v12385)));
                                                                            precise float v12424 = (v12410 * v12370);
                                                                            precise float v12425 = (v12410 * v12343);
                                                                            precise float v12426 = max(mad(v12412, v12412, mad(v12403, v12403, (v12401 * v12401))), 1.17549435e-38f);
                                                                            precise float v12427 = rsqrt(v12426);
                                                                            precise float v12428 = (v12410 * v12342);
                                                                            precise float v12430 = mad(v12406, v12387, (-(v12405 * v12386)));
                                                                            precise float v12438 = (v12427 * v12403);
                                                                            precise float v12440 = mad(v12428, v12399, (-(v12424 * v12405)));
                                                                            precise float v12442 = mad(v12424, v12406, (-(v12425 * v12399)));
                                                                            precise float v12444 = max(mad(v12430, v12430, mad(v12420, v12420, (v12416 * v12416))), 1.17549435e-38f);
                                                                            precise float v12445 = rsqrt(v12444);
                                                                            precise float v12449 = mad(v12425, v12390, (-(v12424 * v12392)));
                                                                            precise float v12451 = mad(v12424, v12389, (-(v12428 * v12390)));
                                                                            precise float v12454 = mad(v12425, v12405, (-(v12428 * v12406)));
                                                                            precise float v12456 = (v12427 * v12401);
                                                                            precise float v12458 = (v12445 * v12416);
                                                                            precise float v12460 = mad(v12428, v12392, (-(v12425 * v12389)));
                                                                            precise float v12462 = (v12445 * v12420);
                                                                            precise float v12466 = max(mad(v12454, v12454, mad(v12442, v12442, (v12440 * v12440))), 1.17549435e-38f);
                                                                            precise float v12467 = rsqrt(v12466);
                                                                            precise float v12468 = (v12427 * v12412);
                                                                            precise float v12470 = (v12445 * v12430);
                                                                            uint v12473 = select(v12304, (v12381 ^ 0x80000000u), v12381);
                                                                            precise float v12474 = max(mad(v12460, v12460, mad(v12449, v12449, (v12451 * v12451))), 1.17549435e-38f);
                                                                            precise float v12475 = rsqrt(v12474);
                                                                            precise float v12476 = mad((v12394 * v12364), v11913, mad((v12394 * v12363), v11909, ((v12394 * v12362) * v11911)));
                                                                            uint v12477 = asuint(v12476);
                                                                            precise float v12478 = mad(v12468, v12470, mad(v12438, v12462, (v12456 * v12458)));
                                                                            precise float v12479 = (v12467 * v12440);
                                                                            precise float v12480 = (v12467 * v12442);
                                                                            precise float v12481 = (v12467 * v12454);
                                                                            uint v12483 = select(v12337, (v12477 ^ 0x80000000u), v12477);
                                                                            precise float v12484 = abs(v12478);
                                                                            precise float v12488 = (v12475 * v12451);
                                                                            precise float v12489 = (v12475 * v12449);
                                                                            precise float v12492 = (v12475 * v12460);
                                                                            precise float v12495 = mad(mad(mad(-0.00436013239f, v12484, 0.0194674674f), v12484, -0.0451302677f), v12484, 0.087973088f);
                                                                            precise float v12496 = mad(v12470, v12481, mad(v12462, v12480, (v12458 * v12479)));
                                                                            precise float v12497 = sqrt((1.0f - v12484));
                                                                            precise float v12501 = abs(v12496);
                                                                            precise float v12504 = mad(v12481, v12492, mad(v12480, v12489, (v12479 * v12488)));
                                                                            precise float v12505 = mad(v12492, v12468, mad(v12489, v12438, (v12488 * v12456)));
                                                                            precise float v12506 = mad(mad(v12495, v12484, -0.214532927f), v12484, 1.57079637f);
                                                                            precise float v12509 = (f16tof32(v12375.w) * v11891);
                                                                            precise float v12510 = abs(v12504);
                                                                            precise float v12512 = abs(v12505);
                                                                            precise float v12515 = mad(mad(mad(-0.00436013239f, v12501, 0.0194674674f), v12501, -0.0451302677f), v12501, 0.087973088f);
                                                                            precise float v12523 = mad(mad(mad(-0.00436013239f, v12510, 0.0194674674f), v12510, -0.0451302677f), v12510, 0.087973088f);
                                                                            precise float v12524 = sqrt((1.0f - v12501));
                                                                            precise float v12525 = mad(mad(v12515, v12501, -0.214532927f), v12501, 1.57079637f);
                                                                            precise float v12526 = mad(mad(mad(-0.00436013239f, v12512, 0.0194674674f), v12512, -0.0451302677f), v12512, 0.087973088f);
                                                                            precise float v12528 = sqrt((1.0f - v12510));
                                                                            precise float v12534 = mad(mad(v12523, v12510, -0.214532927f), v12510, 1.57079637f);
                                                                            precise float v12538 = sqrt((1.0f - v12512));
                                                                            precise float v12545 = saturate(mad(asfloat(v12473), f16tof32(v12377.w), f16tof32((v12377.w >> 16u))));
                                                                            precise float v12549 = select((-0.0f > v12478), (v12506 * v12497), mad((-v12506), v12497, 3.14159274f));
                                                                            precise float v12552 = mad(mad(v12526, v12512, -0.214532927f), v12512, 1.57079637f);
                                                                            precise float v12558 = saturate(mad(asfloat(v12483), f16tof32(v11851.z), f16tof32((v11851.z >> 16u))));
                                                                            precise float v12561 = select((-0.0f > v12496), (v12525 * v12524), mad((-v12525), v12524, 3.14159274f));
                                                                            precise float v12568 = select((-0.0f > v12504), (v12534 * v12528), mad((-v12534), v12528, 3.14159274f));
                                                                            precise float v12571 = (((v12101.x * v12078) * saturate(mad(v12095, v11891, v11859.x))) * mad(-2.0f, v12545, 3.0f));
                                                                            precise float v12572 = ((saturate(mad((-v12509), v12509, 1.0f)) * v12545) * v12558);
                                                                            precise float v12574 = select((-0.0f > v12505), (v12552 * v12538), mad((-v12552), v12538, 3.14159274f));
                                                                            precise float v12579 = (((v12571 * mad(v12558, -2.0f, 3.0f)) * (v12572 * v12572)) * max(0.0f, ((((-6.28318548f + v12549) + v12561) + v12568) + v12574)));
                                                                            v12581 = v12579;
                                                                        } else {
                                                                            v12581 = 0.0f;
                                                                        }
                                                                        v12583 = v12581;
                                                                    } else {
                                                                        float4 v12224 = records0.Load<float4>(v11836);
                                                                        precise float v12230 = (v11883 * v11897);
                                                                        precise float v12231 = (v11883 * v11896);
                                                                        precise float v12232 = (v11883 * v11898);
                                                                        precise float v12236 = mad(-0.5f, v11883, -0.0f);
                                                                        precise float v12237 = mad(v11897, v12236, v12224.y);
                                                                        precise float v12238 = mad(v11896, v12236, v12224.x);
                                                                        precise float v12239 = mad(v11898, v12236, v12224.z);
                                                                        precise float v12248 = mad((v11690 - v12239), v12232, mad((v11679 - v12238), v12231, ((v11689 - v12237) * v12230)));
                                                                        precise float v12249 = (v12248 * (1.0f / mad(v12232, v12232, mad(v12231, v12231, (v12230 * v12230)))));
                                                                        precise float v12251 = select((v12248 == 0.0f), 0.0f, v12249);
                                                                        precise float v12252 = saturate(v12251);
                                                                        precise float v12253 = mad(v12252, v12230, (v12237 - v11689));
                                                                        precise float v12255 = mad(v12252, v12231, (v12238 - v11679));
                                                                        precise float v12257 = mad(v12252, v12232, (v12239 - v11690));
                                                                        precise float v12259 = mad(v12257, v12257, mad(v12255, v12255, (v12253 * v12253)));
                                                                        precise float v12261 = (v12259 * f16tof32(asuint(v12224.w)));
                                                                        precise float v12267 = saturate(mad((-v12261), v12261, 1.0f));
                                                                        precise float v12273 = select((v12094 == 0.0f), 0.0f, (v12094 * (1.0f / (v12259 + v11784))));
                                                                        precise float v12276 = ((v12101.x * v12273) * (((v12267 * v12267) * v12078) * saturate(mad(v12259, v12095, v11859.x))));
                                                                        v12583 = v12276;
                                                                    }
                                                                } else {
                                                                    uint v12203 = records0.Load(min(((v11834 + 12u) + v11788), 0x7fffffc0u));
                                                                    precise float v12210 = select((v12094 == 0.0f), 0.0f, ((1.0f / (v11891 + v11784)) * v12094));
                                                                    precise float v12213 = (f16tof32(v12203) * v11891);
                                                                    precise float v12216 = saturate(mad((-v12213), v12213, 1.0f));
                                                                    precise float v12220 = ((v12101.x * v12210) * (((v12216 * v12216) * v12078) * saturate(mad(v12095, v11891, v11859.x))));
                                                                    v12583 = v12220;
                                                                }
                                                            } else {
                                                                precise float v12109 = mad(v11897, v12098, (-v11866));
                                                                precise float v12111 = mad(v11896, v12098, (-v11867));
                                                                precise float v12118 = mad(v11898, v12098, (-v11871));
                                                                precise float v12127 = saturate((max(0.0f, ((-v12098) - f16tof32((v12104 >> 16u)))) * f16tof32(v12104)));
                                                                precise float v12128 = mad((-v11898), (v11895 * v11871), mad(v11896, (-(v11895 * v11867)), (-(v11897 * (v11895 * v11866)))));
                                                                uint2 v12134 = records0.Load2(min(((v11834 + 64u) + v11788), 0x7fffffc0u));
                                                                uint4 v12137 = records0.Load4(v11836);
                                                                uint4 v12139 = records0.Load4(v11843);
                                                                precise float v12147 = f16tof32((v12134.y >> 16u));
                                                                precise float v12153 = saturate(mad(saturate(v12128), f16tof32(v12139.w), f16tof32((v12139.w >> 16u))));
                                                                precise float v12154 = (0.00392156886f * float((v12134.x >> 24u)));
                                                                precise float v12158 = (f16tof32(v12137.w) * v11891);
                                                                precise float v12160 = mad(v11897, v12154, v11866);
                                                                precise float v12161 = mad(v11896, v12154, v11867);
                                                                precise float v12164 = saturate(mad((-v12158), v12158, 1.0f));
                                                                precise float v12165 = mad(v11898, v12154, v11871);
                                                                precise float v12166 = (v12153 * v12153);
                                                                precise float v12168 = mad(((v12127 * v12127) * (f16tof32(v12134.y) - v12147)), mad(v12127, -2.0f, 3.0f), v12147);
                                                                precise float v12172 = (-v12153);
                                                                precise float v12176 = (v12168 * sqrt(mad(v12118, v12118, mad(v12111, v12111, (v12109 * v12109)))));
                                                                precise float v12177 = saturate(v12176);
                                                                precise float v12182 = ((v12094 + v11784) + mad(v12165, v12165, mad(v12161, v12161, (v12160 * v12160))));
                                                                precise float v12183 = ((((v12164 * v12164) * v12078) * saturate(mad(v12095, v11891, v11859.x))) * v12153);
                                                                precise float v12184 = mad((v12166 * v12166), mad(v12172, v12153, mad(v12172, v12153, 3.0f)), mad(v12153, v12172, v12153));
                                                                precise float v12193 = select((v12094 == 0.0f), 0.0f, (v12094 * (1.0f / v12182)));
                                                                precise float v12194 = ((v12183 * v12184) * mad((-(v12177 * v12177)), mad(v12177, -2.0f, 3.0f), 1.0f));
                                                                v12583 = ((v12101.x * v12193) * v12194);
                                                            }
                                                            float4 v12589 = records3.Load<float4>((((v11844.x & 511u) << 4u) + ((biasWords.x >> 22u) & 12u)));
                                                            v12598 = v12583;
                                                            v12599 = (v12589.z * v12589.w);
                                                            v12600 = (v12589.y * v12589.w);
                                                            v12601 = (v12589.x * v12589.w);
                                                        } else {
                                                            v12598 = 0.0f;
                                                            v12599 = 0.0f;
                                                            v12600 = 0.0f;
                                                            v12601 = 0.0f;
                                                        }
                                                        bool v12602 = (0.0f < v12598);
                                                        precise float v12603 = (0.0795774683f * v12598);
                                                        precise float v12605 = select(v12602, mad(v12603, v12601, v11824), v11824);
                                                        precise float v12607 = select(v12602, mad(v12603, v12600, v11823), v11823);
                                                        precise float v12609 = select(v12602, mad(v12603, v12599, v11822), v11822);
                                                        v12611 = v12609;
                                                        v12612 = v12607;
                                                        v12613 = v12605;
                                                    } else {
                                                        v12611 = v11822;
                                                        v12612 = v11823;
                                                        v12613 = v11824;
                                                    }
                                                    if (v11825 == v11828) {
                                                        break;
                                                    }
                                                    uint v12617 = (v11821 + 1u);
                                                    if (v12617 < 4096u) {
                                                        uint next11825 = (v11828 ^ v11825);
                                                        v11821 = v12617;
                                                        v11822 = v12611;
                                                        v11823 = v12612;
                                                        v11824 = v12613;
                                                        v11825 = next11825;
                                                        continue;
                                                    }
                                                    return;
                                                }
                                                v12622 = v12611;
                                                v12623 = v12612;
                                                v12624 = v12613;
                                            }
                                            uint v12625 = (v11793 + 1u);
                                            if (v12625 == 8u) {
                                                break;
                                            }
                                            v11793 = v12625;
                                            v11794 = v12622;
                                            v11795 = v12623;
                                            v11796 = v12624;
                                        }
                                        v12631 = v12622;
                                        v12632 = v12623;
                                        v12633 = v12624;
                                    }
                                }
                                precise float v12634 = min(150.0f, v11475);
                                precise float v12646 = select((v11681 == 0.0f), 0.0f, (v11681 * (1.0f / v11682)));
                                precise float v12647 = exp2(((-1.44269502f * v11682) * v12634));
                                precise float v12649 = exp2(((-1.44269502f * v11688) * v12634));
                                precise float v12653 = select((v11684 == 0.0f), 0.0f, (v11684 * (1.0f / v11685)));
                                precise float v12656 = select((v11687 == 0.0f), 0.0f, (v11687 * (1.0f / v11688)));
                                precise float v12658 = exp2(((-1.44269502f * v11685) * v12634));
                                precise float v12665 = ((v12646 * v12633) * saturate((1.0f - v12647)));
                                precise float v12668 = ((v12656 * v12631) * saturate((1.0f - v12649)));
                                precise float v12669 = ((v12653 * v12632) * saturate((1.0f - v12658)));
                                precise float v12698, v12700;
                                uint v12699, v12701;
                                if (or(v9294, v11458)) {
                                    v12698 = v12656;
                                    v12699 = asuint(v12647);
                                    v12700 = v12658;
                                    v12701 = asuint(v12649);
                                } else {
                                    precise float v12672 = select(v681, -1.0f, 1.0f);
                                    precise float v12674 = (v776 * (-v12672));
                                    precise float v12677 = mad(-1.32249999f, mad((-v12674), v12674, 1.0f), 1.0f);
                                    precise float v12683 = select((0.0f <= v12677), mad(-1.14999998f, v750, (mad(1.14999998f, v12674, sqrt(v12677)) * v12672)), 0.0f);
                                    precise float v12686 = select((abs(v12683) > 0.0f), 1.0f, 0.0f);
                                    bool v12688 = (v12686 == 0.0f);
                                    precise float v12689 = select(v12688, 0.0f, (v12686 * v12647));
                                    precise float v12692 = select(v12688, 0.0f, (v12686 * v12658));
                                    precise float v12694 = select(v12688, 0.0f, (v12686 * v12649));
                                    v12698 = v12677;
                                    v12699 = asuint(v12689);
                                    v12700 = v12692;
                                    v12701 = asuint(v12694);
                                }
                                precise float v12702 = select(v681, -1.0f, 1.0f);
                                precise float v12705 = (1.0f - max(9.99999975e-05f, (v12702 * v776)));
                                precise float v12706 = (v12705 * v12705);
                                precise float v12709 = mad(((v12706 * v12706) * v12705), -0.980000019f, 0.980000019f);
                                precise float v12710 = select(v11469, v12709, v12698);
                                precise float v12712 = select(v11469, (v12709 * v12665), v12665);
                                precise float v12714 = select(v11469, (v12709 * v12669), v12669);
                                precise float v12716 = select(v11469, (v12709 * v12668), v12668);
                                v12719 = v12710;
                                v12720 = v12699;
                                v12721 = v12700;
                                v12722 = v12701;
                                v12723 = v12714;
                                v12724 = v12712;
                                v12725 = asuint(v12716);
                            } else {
                                v12719 = v9304;
                                v12720 = 0x3f800000u;
                                v12721 = 1.0f;
                                v12722 = 0x3f800000u;
                                v12723 = 0.0f;
                                v12724 = 0.0f;
                                v12725 = 0u;
                            }
                            precise float v12726 = asfloat(v12720);
                            precise float v12730 = asfloat(v12722);
                            precise float v12731 = asfloat(v12725);
                            precise float v12738 = select(v681, mad(v12721, v11451, v12723), mad(v12723, v11449, v11451));
                            uint v12740 = asuint(mad((v11449 * v9281), v12721, v12738));
                            precise float v12741 = select(v681, mad(v12730, v11446, v12731), mad(v12731, v11448, v11446));
                            precise float v12742 = mad((v11448 * v9283), v12730, v12741);
                            precise float v12744 = select(v681, mad(v12726, v11450, v12724), mad(v12724, v11447, v11450));
                            precise float v12745 = mad((v11447 * v9279), v12726, v12744);
                            v12749 = v12745;
                            v12750 = v12742;
                            v12751 = v12719;
                            v12752 = asuint(v12742);
                            v12753 = asuint(v12745);
                            v12754 = v12740;
                            v12755 = v12720;
                            v12756 = v12722;
                            v12757 = v12740;
                            v12758 = v12724;
                            v12759 = v12725;
                        }
                        bool v12762 = select(v834, and(v645, and(v644, v349)), v349);
                        if (v12762) {
                            precise float v12765 = (1.0f - v648);
                            float3 v12771 = params3.Load<float3>((328u + ((biasWords.x >> 4u) & 12u)));
                            precise float v12778 = mad((v12771.x + -1.0f), v12765, 1.0f);
                            precise float v12779 = mad((v12771.y + -1.0f), v12765, 1.0f);
                            precise float v12780 = mad((v12771.z + -1.0f), v12765, 1.0f);
                            v12824 = v12780;
                            v12825 = v12778;
                            v12826 = v12779;
                            v12827 = asuint((v12780 * asfloat(v12752)));
                            v12828 = asuint((v12778 * asfloat(v12753)));
                            v12829 = asuint((v12779 * asfloat(v12754)));
                            v12830 = v12755;
                            v12831 = v12756;
                            v12832 = v12757;
                            v12833 = v12758;
                            v12834 = v12759;
                        } else {
                            v12824 = v12749;
                            v12825 = v12750;
                            v12826 = v12751;
                            v12827 = v12752;
                            v12828 = v12753;
                            v12829 = v12754;
                            v12830 = v12755;
                            v12831 = v12756;
                            v12832 = v12757;
                            v12833 = v12758;
                            v12834 = v12759;
                        }
                    }
                    uint v16243, v16250, v16251, v16257, v16259, v16260;
                    uint v16261, v16262, v16263, v16264;
                    precise float v16244, v16245, v16246, v16247, v16248, v16249;
                    precise float v16252, v16253, v16254, v16255, v16256, v16258;
                    precise float v16265;
                    if (or(((updateFlags.y & 0x00400020u) == 0u), v840)) {
                        v16243 = v529;
                        v16244 = v520;
                        v16245 = v514;
                        v16246 = v378;
                        v16247 = v776;
                        v16248 = v674;
                        v16249 = v763;
                        v16250 = asuint(v757);
                        v16251 = v769;
                        v16252 = v377;
                        v16253 = v375;
                        v16254 = v12824;
                        v16255 = v12825;
                        v16256 = v12826;
                        v16257 = v670;
                        v16258 = v648;
                        v16259 = v782;
                        v16260 = v12827;
                        v16261 = v12828;
                        v16262 = v12829;
                        v16263 = v12830;
                        v16264 = v12831;
                        v16265 = v12833;
                    } else {
                        precise float v12839 = select(v781, v770, 0.0f);
                        precise float v12871;
                        if (and((!(0.0f < v12839)), v680)) {
                            float4 v12844 = constants0[33u];
                            float4 v12847 = constants0[34u];
                            float4 v12852 = constants0[179u];
                            float4 v12856 = imageView(min((v672 & 0x07ffffffu), 0x0009423eu)).SampleLevel(filter0, float2(mad(v12844.x, v763, v12847.x), mad((-v768), v12844.y, (1.0f - v12847.y))), 0.0f);
                            precise float v12859 = ((1.0f / v12852.x) * 2.0f);
                            uint v12860 = asuint(v12859);
                            uint v12864 = select(and(isinf(v12859), v1702), (0x7fffffffu & v12860), v12860);
                            v12871 = saturate((asfloat(v12864) * (v12852.x + (v757 - v12856.x))));
                        } else {
                            v12871 = 1.0f;
                        }
                        bool v12873 = (0.0f < v750);
                        precise float v12876 = (v675 - v674);
                        bool v12877 = (0.0f < v12839);
                        precise float v12878 = (v375 - v256.x);
                        precise float v12879 = (v377 - v256.y);
                        precise float v12883 = select(and(or(v12873, (0.0f > v750)), v1702), (1.0f / v750), 0.0f);
                        precise float v12886 = select((v12876 == 0.0f), 0.0f, (v12876 * v12883));
                        precise float v12887 = max(9.99999975e-05f, v12886);
                        uint v15015, v15017, v15018, v15022;
                        precise float v15016, v15019, v15020, v15021, v15023;
                        if ((updateFlags.y & 32u) == 0u) {
                            v15015 = v769;
                            v15016 = 0.0f;
                            v15017 = 0x3f800000u;
                            v15018 = 0x3f800000u;
                            v15019 = 1.0f;
                            v15020 = 0.0f;
                            v15021 = 0.0f;
                            v15022 = v12831;
                            v15023 = v12833;
                        } else {
                            precise float v12892 = sqrt(mad(v378, v378, mad(v375, v375, (v377 * v377))));
                            float4 v12893 = constants0[183u];
                            precise float v12902 = (saturate(mad(v12892, v12893.z, v12893.w)) * saturate(mad(v643, v12893.x, v12893.y)));
                            precise float v14845, v14846, v14847, v14848, v14849, v14851;
                            precise float v14852;
                            uint v14850;
                            if (or((0.0f == v12902), and(v12877, v681))) {
                                v14845 = 1.0f;
                                v14846 = 0.0f;
                                v14847 = 1.0f;
                                v14848 = 0.0f;
                                v14849 = 0.0f;
                                v14850 = v12831;
                                v14851 = v12833;
                                v14852 = 1.0f;
                            } else {
                                bool v12907 = select(v12877, false, v1702);
                                uint v12908 = select(v12907, asuint(v375), v12834);
                                precise float v12911 = select(v12907, mad(v12887, v750, v378), asfloat(v12832));
                                precise float v12912 = select(v12907, v643, 0.0f);
                                precise float v12913 = asfloat(v12908);
                                precise float v12915 = select(v12907, mad(v12887, v514, v12913), v12913);
                                precise float v12917 = select(v12907, mad(v12887, v520, v377), v12833);
                                precise float v12919 = select(and(v12877, v1702), v12887, v643);
                                precise float v12920 = select(v681, v12912, v12919);
                                precise float v12923 = mad(v750, v750, mad(v514, v514, (v520 * v520)));
                                precise float v12924 = (4.0f * v12923);
                                bool v12925 = (0.0f == v12923);
                                float2 v12927 = records2.Load<float2>((600u + v251));
                                float4 v12930 = constants0[62u];
                                float4 v12934 = constants0[145u];
                                precise float v12937 = (v12879 - v12927.y);
                                precise float v12938 = (v12878 - v12927.x);
                                precise float v12939 = (v12934.z + v674);
                                precise float v12940 = (v12930.x + v12934.z);
                                precise float v12945 = mad(v12939, v12939, mad(v12938, v12938, (v12937 * v12937)));
                                precise float v12947 = (mad(v12939, v750, mad(v12938, v514, (v12937 * v520))) * 2.0f);
                                precise float v12954 = mad(v12947, v12947, (-(v12924 * mad((-v12940), v12940, v12945))));
                                bool v12959 = or((0.0f > v12954), v12925);
                                precise float v12960 = sqrt(v12954);
                                precise float v12962 = (1.0f / (v12923 + v12923));
                                precise float v12963 = (v12960 - v12947);
                                precise float v12965 = ((-v12947) - v12960);
                                precise float v12968 = select((v12965 == 0.0f), 0.0f, (v12965 * v12962));
                                precise float v12969 = select(v12959, -1.0f, v12968);
                                precise float v12972 = select((v12963 == 0.0f), 0.0f, (v12963 * v12962));
                                precise float v12973 = select(v12959, -1.0f, v12972);
                                bool v12974 = (0.0f < saturate((((sqrt(v12945) - v12934.z) - v12930.x) * v12930.z)));
                                precise float v12975 = min(v12969, v12973);
                                precise float v12978 = select((0.0f > v12975), (v12934.w + v12934.w), v12975);
                                precise float v12981 = select(v12974, v12920, max(v12969, v12973));
                                precise float v12982 = min(v12981, v12920);
                                precise float v12983 = select(v12974, min(v12978, v12920), 0.0f);
                                if (!(v12983 < v12982)) {
                                    v14845 = 1.0f;
                                    v14846 = 0.0f;
                                    v14847 = 1.0f;
                                    v14848 = 0.0f;
                                    v14849 = 0.0f;
                                    v14850 = v12831;
                                    v14851 = v377;
                                    v14852 = 1.0f;
                                } else {
                                    precise float v12986 = select(v681, v12917, v377);
                                    precise float v12987 = (v12986 - v256.y);
                                    precise float v12988 = select(v681, v12915, v375);
                                    precise float v12989 = (v12988 - v256.x);
                                    precise float v12990 = select(v681, v12911, v378);
                                    precise float v12991 = (v12990 - v256.z);
                                    precise float v12992 = (v12930.y + v12934.z);
                                    precise float v12993 = (v12987 - v12927.y);
                                    precise float v12994 = (v12989 - v12927.x);
                                    precise float v12995 = (v12934.z + v12991);
                                    precise float v13002 = (mad(v12995, v750, mad(v12994, v514, (v12993 * v520))) * 2.0f);
                                    precise float v13004 = mad((-v12992), v12992, mad(v12995, v12995, mad(v12994, v12994, (v12993 * v12993))));
                                    precise float v13007 = mad(v13002, v13002, (-(v12924 * v13004)));
                                    bool v13009 = or((0.0f > v13007), v12925);
                                    precise float v13010 = sqrt(v13007);
                                    precise float v13012 = ((-v13002) - v13010);
                                    precise float v13013 = (v13010 - v13002);
                                    precise float v13016 = select((v13012 == 0.0f), 0.0f, (v13012 * v12962));
                                    precise float v13017 = select(v13009, -1.0f, v13016);
                                    precise float v13020 = select((v13013 == 0.0f), 0.0f, (v13013 * v12962));
                                    precise float v13021 = select(v13009, -1.0f, v13020);
                                    float4 v13022 = constants2[2u];
                                    precise float v13028 = mad(0.00100000005f, v12987, (-v13022.z));
                                    precise float v13032 = mad(0.00100000005f, v12989, (-v13022.y));
                                    precise float v13035 = (v13022.x + mad(0.00100000005f, v12991, (-v13022.w)));
                                    precise float v13039 = (mad(v13035, v750, mad(v13032, v514, (v13028 * v520))) * 2.0f);
                                    precise float v13042 = mad((-v13022.x), v13022.x, mad(v13035, v13035, mad(v13032, v13032, (v13028 * v13028))));
                                    precise float v13045 = mad(v13039, v13039, (-(v12924 * v13042)));
                                    bool v13047 = or((0.0f > v13045), v12925);
                                    precise float v13048 = sqrt(v13045);
                                    precise float v13050 = ((-v13039) - v13048);
                                    precise float v13051 = (v13048 - v13039);
                                    precise float v13054 = select((v13050 == 0.0f), 0.0f, (v13050 * v12962));
                                    precise float v13055 = select(v13047, -1.0f, v13054);
                                    precise float v13059 = select((v13051 == 0.0f), 0.0f, (v13051 * v12962));
                                    precise float v13060 = select(v13047, -1.0f, v13059);
                                    precise float v13061 = (1000.0f * v13055);
                                    precise float v13062 = (1000.0f * v13060);
                                    bool v13065 = and((0.0f < v13062), (0.0f < v13061));
                                    precise float v13081;
                                    uint v13082;
                                    if (v13065) {
                                        precise float v13073 = params4.Load<float>((56u + ((biasWords.x >> 6u) & 12u)));
                                        bool v13075 = (v13073 < v12982);
                                        precise float v13078 = select(v13075, min(min(v12982, v13061), v13062), v13062);
                                        uint v13079 = select(v13075, 0u, 1u);
                                        v13081 = v13078;
                                        v13082 = v13079;
                                    } else {
                                        v13081 = v13062;
                                        v13082 = asuint(v13055);
                                    }
                                    uint v13083 = select(v13065, v13082, 1u);
                                    precise float v13090 = select(or((0.0f < v13017), (0.0f < v13021)), min(v12982, max(v13017, v13021)), 0.0f);
                                    precise float v13091 = select((0u != v13083), v13090, v13081);
                                    precise float v13093 = rsqrt(max(v12923, 1.17549435e-38f));
                                    float4 v13095 = constants0[73u];
                                    float4 v13099 = constants0[128u];
                                    float4 v13101 = constants2[11u];
                                    float4 v13105 = constants2[12u];
                                    float4 v13107 = constants2[14u];
                                    precise float v13111 = min(v13099.z, v13091);
                                    precise float v13112 = (v13111 - v12983);
                                    precise float v13119 = max(9.99999997e-07f, (v13112 * (1.0f / max(1.0f, round((0.00499999989f * v13112))))));
                                    precise float v13120 = min(v13119, max(0.00999999978f, v13112));
                                    precise float v13122 = min(mad(0.5f, v13120, v12983), v13111);
                                    precise float v13123 = mad(v13122, v520, v12987);
                                    precise float v13124 = mad(v13122, v514, v12989);
                                    precise float v13125 = mad(v13122, v750, v12991);
                                    precise float v13127 = (v13123 - v12927.y);
                                    precise float v13128 = (v13124 - v12927.x);
                                    precise float v13129 = (v12934.z + v13125);
                                    precise float v13137 = saturate((v13107.x * v12983));
                                    precise float v13138 = sqrt(mad(v13129, v13129, mad(v13128, v13128, (v13127 * v13127))));
                                    precise float v13139 = mad(v13095.z, (v13093 * v750), mad(v13095.x, (v13093 * v514), (v13095.y * (v13093 * v520))));
                                    precise float v13141 = (v13101.w * (v13101.z - v13137));
                                    precise float v13143 = min(max(v13139, -1.0f), 1.0f);
                                    precise float v13144 = (v13138 - v12934.z);
                                    precise float v13147 = (v13101.z * v13137);
                                    precise float v13151 = select((v13147 == 0.0f), 0.0f, (v13147 * (1.0f / (v13141 + v13137))));
                                    precise float v13155 = (1.0f - v13101.z);
                                    precise float v13158 = mad(((-1.0f + v13137) * v13155), (1.0f / ((1.00000095f - v13137) - v13141)), 1.0f);
                                    precise float v13159 = select((v13101.z > v13137), v13151, v13158);
                                    precise float v13165 = exp2((log2(saturate((0.000250000012f * v13144))) * 0.5f));
                                    precise float v13166 = (v13101.y + -1.0f);
                                    uint v13170 = (biasWords.x & 12u);
                                    precise float v13172 = params1.Load<float>((1756u + v13170));
                                    float4 v13174 = image16.SampleLevel(filter2, float2(v13165, 0.375f), 0.0f);
                                    float4 v13178 = image16.SampleLevel(filter2, float2(v13165, 0.125f), 0.0f);
                                    float4 v13182 = image16.SampleLevel(filter2, float2(v13165, 0.625f), 0.0f);
                                    float4 v13188 = constants0[72u];
                                    precise float v13192 = (v13105.y - v13105.x);
                                    precise float v13194 = (mad(v13192, saturate(mad(v13138, v13107.y, v13107.z)), v13105.x) * mad(v13166, saturate(v13159), 1.0f));
                                    precise float v13195 = (v13174.z * v13194);
                                    precise float v13196 = (v13174.y * v13194);
                                    precise float v13197 = (v13174.x * v13194);
                                    precise float v13200 = max(max(v13197, v13196), v13195);
                                    precise float v13201 = (v13182.z * v13194);
                                    precise float v13202 = (v13182.y * v13194);
                                    precise float v13203 = (v13182.x * v13194);
                                    precise float v13259, v13260, v13261, v13262, v13263, v13264;
                                    precise float v13265, v13266;
                                    if (!(v13172 > v13125)) {
                                        v13259 = v13203;
                                        v13260 = v13201;
                                        v13261 = v13202;
                                        v13262 = 0.0f;
                                        v13263 = 0.0f;
                                        v13264 = 1.0f;
                                        v13265 = 0.0f;
                                        v13266 = 0.0f;
                                    } else {
                                        float4 v13209 = constants0[33u];
                                        float4 v13212 = constants0[34u];
                                        float4 v13219 = constants0[167u];
                                        float4 v13221 = constants0[179u];
                                        float4 v13223 = image22.SampleLevel(filter0, float2(mad(v13209.x, v13124, v13212.x), mad((-v13209.y), v13123, (1.0f - v13212.y))), 0.0f);
                                        precise float v13229 = (v13223.x - v13125);
                                        precise float v13232 = select((v13229 == 0.0f), 0.0f, (v13229 * (1.0f / (1.00000001e-07f + v13219.w))));
                                        precise float v13235 = (saturate(v13232) * v13223.z);
                                        precise float v13237 = select((v13125 < (v13223.y - v13221.x)), 0.0f, 1.0f);
                                        if (!(0.0f < v13235)) {
                                            v13259 = v13203;
                                            v13260 = v13201;
                                            v13261 = v13202;
                                            v13262 = 0.0f;
                                            v13263 = 0.0f;
                                            v13264 = v13237;
                                            v13265 = 0.0f;
                                            v13266 = 0.0f;
                                        } else {
                                            float4 v13240 = constants0[51u];
                                            float4 v13244 = constants0[57u];
                                            precise float v13248 = (v13240.x * v13235);
                                            precise float v13249 = (v13240.y * v13235);
                                            precise float v13250 = (v13240.z * v13235);
                                            v13259 = mad(v13244.x, v13235, v13203);
                                            v13260 = mad(v13244.z, v13235, v13201);
                                            v13261 = mad(v13244.y, v13235, v13202);
                                            v13262 = v13248;
                                            v13263 = v13249;
                                            v13264 = v13237;
                                            v13265 = v13250;
                                            v13266 = max(max(v13248, v13249), v13250);
                                        }
                                    }
                                    precise float v13267 = (1.0f / v12930.x);
                                    precise float v13268 = (-v13144);
                                    precise float v13271 = select((v13268 == 0.0f), 0.0f, (v13268 * v13267));
                                    precise float v13273 = saturate((v13271 + 1.0f));
                                    float4 v13274 = constants0[50u];
                                    float4 v13278 = constants0[132u];
                                    float4 v13281 = constants0[63u];
                                    float4 v13283 = constants0[66u];
                                    float4 v13287 = constants0[67u];
                                    float4 v13291 = constants0[56u];
                                    precise float v13302 = saturate(mad((-(v13144 - v13287.x)), v13287.y, 1.0f));
                                    float4 v13303 = image24.SampleLevel(filter6, float2(mad(mad(v13278.z, v13273, v13124), v13281.x, 0.5f), mad(mad(v13278.w, v13273, v13123), v13281.x, 0.5f)), 0.0f);
                                    precise float v13308 = saturate(mad((-(v13144 - v13283.x)), v13283.y, 1.0f));
                                    precise float v13314 = mad(v13287.z, ((v13302 * v13302) * v13302), (v13283.z * ((v13308 * v13308) * v13308)));
                                    precise float v13326 = (max(max((v13274.x * v13314), (v13274.y * v13314)), (v13274.z * v13314)) + v13266);
                                    precise float v13345;
                                    if (abs(v13303.x) > 0.0f) {
                                        float4 v13334 = constants0[131u];
                                        float4 v13336 = constants0[169u];
                                        precise float v13340 = mad(-20.0f, (saturate(((v13144 - v12930.x) * v12930.z)) - (-0.0500000007f + v13334.w)), 1.0f);
                                        v13345 = (v13336.w * (saturate(v13340) * v13303.x));
                                    } else {
                                        v13345 = 0.0f;
                                    }
                                    precise float v13346 = (v256.x + v13124);
                                    precise float v13347 = (v256.y + v13123);
                                    precise float v13348 = (v256.z + v13125);
                                    uint v13350 = select(v742, (v740 << 4u), 0u);
                                    float2 v13352 = asfloat(rawView(min(v744, 0x000f423fu)).Load2((v13350 + 23072u)));
                                    float4 v13355 = constants0[52u];
                                    float4 v13359 = constants0[58u];
                                    precise float v13367 = mad(v13359.z, v13345, mad(v13291.z, v13314, v13260));
                                    precise float v13368 = (1.0f / (v13352.y * 0.5f));
                                    precise float v13369 = mad(v13359.y, v13345, mad(v13291.y, v13314, v13261));
                                    precise float v13370 = mad(v13359.x, v13345, mad(v13291.x, v13314, v13259));
                                    precise float v13373 = mad(v13355.z, v13345, mad(v13274.z, v13314, v13265));
                                    precise float v13374 = mad(v13355.y, v13345, mad(v13274.y, v13314, v13263));
                                    precise float v13375 = mad(v13355.x, v13345, mad(v13274.x, v13314, v13262));
                                    precise float v13376 = (v13326 + max(max((v13355.x * v13345), (v13355.y * v13345)), (v13355.z * v13345)));
                                    precise float v13379 = select((v13347 == 0.0f), 0.0f, (v13347 * v13368));
                                    precise float v13382 = select((v13346 == 0.0f), 0.0f, (v13346 * v13368));
                                    precise float v13385 = select((v13348 == 0.0f), 0.0f, (v13348 * v13368));
                                    precise float v13386 = (v13376 + v13200);
                                    precise float v13387 = mad(v13188.y, v13376, (v13188.x * v13200));
                                    precise float v13389 = saturate(mad(v13379, 0.5f, 0.5f));
                                    precise float v13391 = saturate(mad(v13382, 0.5f, 0.5f));
                                    precise float v13393 = saturate(mad(v13385, 0.5f, 0.5f));
                                    precise float v13712, v13713, v13714, v13715, v13716, v13717;
                                    precise float v13718, v13719, v13720, v13721, v13722, v13723;
                                    precise float v13724;
                                    if (and((0.0f < v13393), and((0.0f < v13391), (0.0f < v13389)))) {
                                        if (and((1.0f > v13393), and((1.0f > v13389), (1.0f > v13391)))) {
                                            precise float v13411 = (v13352.x + -1.0f);
                                            uint v13426 = 0u;
                                            precise float v13427 = v13370;
                                            precise float v13428 = v13367;
                                            precise float v13429 = v13369;
                                            precise float v13430 = v13195;
                                            precise float v13431 = v13196;
                                            precise float v13432 = v13197;
                                            precise float v13433 = v13375;
                                            precise float v13434 = v13374;
                                            precise float v13435 = v13373;
                                            precise float v13436 = v13387;
                                            precise float v13437 = v13386;
                                            precise float v13438 = 0.0f;
                                            precise float v13439 = v13386;
                                            precise float v13695, v13696, v13697, v13698, v13699, v13700;
                                            precise float v13701, v13702, v13703, v13704, v13705, v13706;
                                            precise float v13707;
                                            [loop] while (true) {
                                                uint4 v13441 = volume9.Load(int4(uint(min(v13411, float(uint((v13352.x * v13391))))), uint(min(v13411, float(uint((v13352.x * v13389))))), (v13426 + uint((min(v13411, float(uint((v13352.x * v13393)))) * 2.0f))), 0u));
                                                uint v13443 = WaveActiveBitOr(v13441.x);
                                                if (v13443 == 0u) {
                                                    v13695 = v13427;
                                                    v13696 = v13428;
                                                    v13697 = v13429;
                                                    v13698 = v13430;
                                                    v13699 = v13431;
                                                    v13700 = v13432;
                                                    v13701 = v13433;
                                                    v13702 = v13434;
                                                    v13703 = v13435;
                                                    v13704 = v13436;
                                                    v13705 = v13437;
                                                    v13706 = v13438;
                                                    v13707 = v13439;
                                                } else {
                                                    uint v13448 = 0u;
                                                    precise float v13449 = v13427;
                                                    precise float v13450 = v13428;
                                                    precise float v13451 = v13429;
                                                    precise float v13452 = v13430;
                                                    precise float v13453 = v13431;
                                                    precise float v13454 = v13432;
                                                    precise float v13455 = v13433;
                                                    precise float v13456 = v13434;
                                                    precise float v13457 = v13435;
                                                    precise float v13458 = v13436;
                                                    precise float v13459 = v13437;
                                                    precise float v13460 = v13438;
                                                    precise float v13461 = v13439;
                                                    uint v13462 = v13443;
                                                    precise float v13665, v13666, v13667, v13668, v13669, v13670;
                                                    precise float v13679, v13680, v13681, v13683, v13684, v13685;
                                                    precise float v13688;
                                                    [loop] while (true) {
                                                        uint v13463 = uint(firstbitlow(v13462));
                                                        uint v13464 = (v13463 + (v13426 << 5u));
                                                        uint v13466 = (v13464 * 9u);
                                                        uint v13469 = ((v13466 + 1443u) << 4u);
                                                        float4 v13472 = values7[min(((v13464 << 1u) | 1u), 0x07ffffffu)];
                                                        uint v13476 = ((v13466 + 1448u) << 4u);
                                                        uint v13477 = (v13350 + v13469);
                                                        ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                        precise float3 origin = volumeRow3(volume, v13477);
                                                        uint v13492 = volume.Load(min((v13350 + (v13469 + 28u)), 0x7fffffc0u));
                                                        uint v13494 = (v13350 + v13476);
                                                        precise float3 axisX = volumeRow3(volume, v13494);
                                                        precise float3 axisY = volumeRow3(volume, v13494 + 16u);
                                                        precise float3 axisZ = volumeRow3(volume, v13494 + 32u);
                                                        precise float4 shape = volumeRow4(volume, v13494 + 48u);
                                                        precise float v13556 = (v13346 - origin.x);
                                                        precise float v13557 = (v13347 - origin.y);
                                                        precise float v13558 = (v13348 - origin.z);
                                                        precise float v13570 = mad(axisZ.z, v13558, mad(axisY.z, v13557, (axisX.z * v13556)));
                                                        precise float v13571 = mad(axisZ.y, v13558, mad(axisY.y, v13557, (axisX.y * v13556)));
                                                        precise float v13572 = mad(axisZ.x, v13558, mad(axisY.x, v13557, (axisX.x * v13556)));
                                                        uint v13573 = (1u << (v13463 & 31u));
                                                        precise float v13577 = mad((-shape.z), v13571, mad(shape.y, v13570, 1.0f));
                                                        precise float v13580 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                        precise float v13585 = (sqrt(mad((4.0f * v13571), v13580, (v13577 * v13577))) - v13577);
                                                        precise float v13588 = select((v13585 == 0.0f), 0.0f, (v13585 * (1.0f / (v13580 + v13580))));
                                                        precise float v13594 = select((v13570 == 0.0f), 0.0f, (v13570 * (1.0f / mad(v13588, shape.z, 1.0f))));
                                                        precise float v13599 = select((v13572 == 0.0f), 0.0f, (v13572 * (1.0f / mad(shape.x, v13594, mad(v13588, shape.w, 1.0f)))));
                                                        precise float v13618, v13619, v13620;
                                                        if (((v13492 >> 2u) & 1u) != 1u) {
                                                            precise float v13616 = select((1.0f > sqrt(mad(v13599, v13599, mad(v13594, v13594, (v13588 * v13588))))), 1.0f, 0.0f);
                                                            v13618 = v13616;
                                                            v13619 = v13616;
                                                            v13620 = v13616;
                                                        } else {
                                                            precise float v13603 = select((abs(v13599) < 1.0f), 1.0f, 0.0f);
                                                            precise float v13606 = select((abs(v13588) < 1.0f), 1.0f, 0.0f);
                                                            precise float v13609 = select((abs(v13594) < 1.0f), 1.0f, 0.0f);
                                                            v13618 = v13609;
                                                            v13619 = v13606;
                                                            v13620 = v13603;
                                                        }
                                                        uint v13629 = rawView(min(v744, 0x000f423fu)).Load(min(((v13350 + ((v13466 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                        precise float v13635 = ((((0.00392156886f * v13620) * v13619) * v13618) * float((v13629 & 255u)));
                                                        precise float v13636 = (v13635 * v13472.y);
                                                        precise float v13638 = (v13635 * v13472.x);
                                                        precise float v13639 = (v13635 * v13472.z);
                                                        precise float v13671, v13672, v13673, v13674, v13675, v13676;
                                                        if ((v13492 & 3u) == 0u) {
                                                            v13665 = v13452;
                                                            v13666 = v13453;
                                                            v13667 = v13454;
                                                            v13668 = v13455;
                                                            v13669 = v13456;
                                                            v13670 = v13457;
                                                            v13671 = v13638;
                                                            v13672 = v13639;
                                                            v13673 = v13636;
                                                            v13674 = 0.0f;
                                                            v13675 = 0.0f;
                                                            v13676 = 0.0f;
                                                        } else {
                                                            precise float v13643 = (1.0f - v13635);
                                                            precise float v13653 = (-v13635);
                                                            v13665 = (v13643 * v13452);
                                                            v13666 = (v13643 * v13453);
                                                            v13667 = (v13643 * v13454);
                                                            v13668 = mad(v13653, v13455, v13455);
                                                            v13669 = mad(v13653, v13456, v13456);
                                                            v13670 = mad(v13653, v13457, v13457);
                                                            v13671 = ((v13638 - v13449) * v13635);
                                                            v13672 = ((v13639 - v13450) * v13635);
                                                            v13673 = ((v13636 - v13451) * v13635);
                                                            v13674 = ((0.0f - v13461) * v13635);
                                                            v13675 = ((0.0f - v13458) * v13635);
                                                            v13676 = ((0.0f - v13459) * v13635);
                                                        }
                                                        v13679 = (v13461 + v13674);
                                                        v13680 = (v13458 + v13675);
                                                        v13681 = (v13450 + v13672);
                                                        v13683 = (v13451 + v13673);
                                                        v13684 = (v13449 + v13671);
                                                        v13685 = (v13676 + v13459);
                                                        precise float v13687 = mad((0.0322580636f * (-1.0f + v13460)), float(((v13492 >> 8u) & 31u)), (1.0f - v13460));
                                                        v13688 = mad(v13687, v13635, v13460);
                                                        if (v13462 == v13573) {
                                                            break;
                                                        }
                                                        uint v13690 = (v13448 + 1u);
                                                        if (v13690 < 4096u) {
                                                            uint next13462 = (v13573 ^ v13462);
                                                            v13448 = v13690;
                                                            v13449 = v13684;
                                                            v13450 = v13681;
                                                            v13451 = v13683;
                                                            v13452 = v13665;
                                                            v13453 = v13666;
                                                            v13454 = v13667;
                                                            v13455 = v13668;
                                                            v13456 = v13669;
                                                            v13457 = v13670;
                                                            v13458 = v13680;
                                                            v13459 = v13685;
                                                            v13460 = v13688;
                                                            v13461 = v13679;
                                                            v13462 = next13462;
                                                            continue;
                                                        }
                                                        return;
                                                    }
                                                    v13695 = v13684;
                                                    v13696 = v13681;
                                                    v13697 = v13683;
                                                    v13698 = v13665;
                                                    v13699 = v13666;
                                                    v13700 = v13667;
                                                    v13701 = v13668;
                                                    v13702 = v13669;
                                                    v13703 = v13670;
                                                    v13704 = v13680;
                                                    v13705 = v13685;
                                                    v13706 = v13688;
                                                    v13707 = v13679;
                                                }
                                                uint v13708 = (v13426 + 1u);
                                                if (v13708 == 2u) {
                                                    break;
                                                }
                                                v13426 = v13708;
                                                v13427 = v13695;
                                                v13428 = v13696;
                                                v13429 = v13697;
                                                v13430 = v13698;
                                                v13431 = v13699;
                                                v13432 = v13700;
                                                v13433 = v13701;
                                                v13434 = v13702;
                                                v13435 = v13703;
                                                v13436 = v13704;
                                                v13437 = v13705;
                                                v13438 = v13706;
                                                v13439 = v13707;
                                            }
                                            v13712 = v13695;
                                            v13713 = v13696;
                                            v13714 = v13697;
                                            v13715 = v13698;
                                            v13716 = v13699;
                                            v13717 = v13700;
                                            v13718 = v13701;
                                            v13719 = v13702;
                                            v13720 = v13703;
                                            v13721 = v13704;
                                            v13722 = v13705;
                                            v13723 = v13706;
                                            v13724 = v13707;
                                        } else {
                                            v13712 = v13370;
                                            v13713 = v13367;
                                            v13714 = v13369;
                                            v13715 = v13195;
                                            v13716 = v13196;
                                            v13717 = v13197;
                                            v13718 = v13375;
                                            v13719 = v13374;
                                            v13720 = v13373;
                                            v13721 = v13387;
                                            v13722 = v13386;
                                            v13723 = 0.0f;
                                            v13724 = v13386;
                                        }
                                    } else {
                                        v13712 = v13370;
                                        v13713 = v13367;
                                        v13714 = v13369;
                                        v13715 = v13195;
                                        v13716 = v13196;
                                        v13717 = v13197;
                                        v13718 = v13375;
                                        v13719 = v13374;
                                        v13720 = v13373;
                                        v13721 = v13387;
                                        v13722 = v13386;
                                        v13723 = 0.0f;
                                        v13724 = v13386;
                                    }
                                    bool v13725 = (0.0f < v13722);
                                    precise float v13726 = (1.0f / v13722);
                                    precise float v13729 = select((v13721 == 0.0f), 0.0f, (v13726 * v13721));
                                    precise float v13732 = select((v13724 == 0.0f), 0.0f, (v13726 * v13724));
                                    precise float v13733 = select(v13725, v13729, v13721);
                                    precise float v13961, v13962, v13963;
                                    if (!(0.0f == v13723)) {
                                        v13961 = 0.0f;
                                        v13962 = 0.0f;
                                        v13963 = 0.0f;
                                    } else {
                                        float4 v13736 = constants1[33u];
                                        float4 v13741 = constants1[34u];
                                        float4 v13746 = constants1[35u];
                                        precise float v13759 = mad(v13746.z, v13348, mad(v13746.y, v13347, (v13746.x * v13346)));
                                        precise float v13760 = (v13736.w + mad(v13736.z, v13348, mad(v13736.y, v13347, (v13736.x * v13346))));
                                        precise float v13761 = (v13741.w + mad(v13741.z, v13348, mad(v13741.y, v13347, (v13741.x * v13346))));
                                        precise float v13763 = mad(v13760, 2.0f, -1.0f);
                                        precise float v13765 = mad(v13761, 2.0f, -1.0f);
                                        bool v13773 = or((abs(v13765) > 1.0f), (abs(v13763) > 1.0f));
                                        precise float v13774 = select(v13773, 0.0f, v13761);
                                        precise float v13775 = select(v13773, 1.0f, v13760);
                                        precise float v13776 = select(v13773, 0.0f, v13759);
                                        precise float v13777 = select(v13773, 0.0f, v13763);
                                        precise float v13791, v13792, v13793, v13794;
                                        if (v13773) {
                                            v13791 = v13775;
                                            v13792 = v13774;
                                            v13793 = v13776;
                                            v13794 = v13777;
                                        } else {
                                            float4 v13779 = image20.SampleLevel(filter2, float2(v13760, v13761), 1.0f);
                                            precise float v13785 = max(asfloat((0x7fffffffu & asuint(v13763))), asfloat((0x7fffffffu & asuint(v13765))));
                                            v13791 = saturate((10.0f * (-0.899999976f + v13785)));
                                            v13792 = v13779.x;
                                            v13793 = v13779.y;
                                            v13794 = v13779.z;
                                        }
                                        float3 v13801 = records2.Load<float3>((1996u + v251));
                                        precise float v13812 = mad(v13801.z, v13346, v13801.x);
                                        precise float v13813 = mad(v13801.z, v13347, v13801.y);
                                        float4 v13814 = layers23.SampleLevel(filter2, float3(v13812, v13813, 0.0f), 0.0f);
                                        float4 v13818 = layers13.SampleLevel(filter2, float3(v13812, v13813, 0.0f), 0.0f);
                                        float4 v13824 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v13125)))), 0.0f);
                                        float4 v13830 = constants0[134u];
                                        float4 v13832 = constants0[148u];
                                        uint4 v13834 = asuint(constants1[3u]);
                                        float4 v13836 = constants0[162u];
                                        float4 v13838 = constants0[161u];
                                        precise float v13841 = saturate((v13830.w * v13125));
                                        float4 v13843 = constants0[68u];
                                        float4 v13846 = constants0[69u];
                                        precise float v13852 = select(isinf(-2.0f), 2.0f, -2.0f);
                                        precise float v13854 = saturate((mad(v13832.z, max(max(v13718, v13719), v13720), -1.0f) * v13852));
                                        precise float v13859 = (v13854 * v13733);
                                        precise float v13862 = (-1.44269502f * min(v13794, max(0.0f, mad(v13793, (v13746.w + v13759), (-v13792)))));
                                        precise float v13867 = mad((-v13859), v13859, 1.0f);
                                        precise float v13870 = saturate((exp2(v13862) + v13843.y));
                                        precise float v13871 = (1.5f * log2(mad((-(v13143 + v13143)), v13859, mad(v13859, v13859, 1.0f))));
                                        precise float v13874 = params1.Load<float>((1224u + v13170));
                                        precise float v13879 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                        precise float v13882 = mad((v13843.z - v13870), v13791, v13870);
                                        precise float v13886 = select((v13867 == 0.0f), 0.0f, (v13867 * (1.0f / exp2(v13871))));
                                        precise float v13887 = (0.0795774683f * v13886);
                                        precise float v13892 = (v13882 * v13264);
                                        precise float v13905 = mad((historyScale * (0.886227548f * (v13814.z - v13818.z))), v13841, (historyScale * (0.886227548f * v13818.z)));
                                        precise float v13907 = mad((historyScale * (0.886227548f * (v13814.y - v13818.y))), v13841, (historyScale * (0.886227548f * v13818.y)));
                                        precise float v13908 = mad((historyScale * (0.886227548f * (v13814.x - v13818.x))), v13841, (historyScale * (0.886227548f * v13818.x)));
                                        precise float v13912 = saturate((1.33333337f * (-0.25f + v13882)));
                                        precise float v13913 = (v13838.z * v13264);
                                        precise float v13917 = select(v13725, v13732, 1.0f);
                                        precise float v13921 = ((v13178.x * v13194) * v13912);
                                        precise float v13922 = ((v13178.y * v13194) * v13912);
                                        precise float v13923 = ((v13178.z * v13194) * v13912);
                                        precise float v13925 = ((v13908 * v13917) * v13913);
                                        precise float v13926 = ((v13907 * v13917) * v13913);
                                        precise float v13928 = ((v13905 * v13917) * v13913);
                                        precise float v13951 = mad(mad((v13879 * ((v13846.x * v13892) * v13824.x)), v13887, v13925), v13718, ((v13836.w * v13717) * v13925));
                                        precise float v13952 = mad(mad((v13879 * ((v13846.y * v13892) * v13824.y)), v13887, v13926), v13719, ((v13836.w * v13716) * v13926));
                                        precise float v13954 = mad(mad((v13879 * ((v13846.z * v13892) * v13824.z)), v13887, v13928), v13720, ((v13836.w * v13715) * v13928));
                                        precise float v13955 = select(and((v13834.w == 0u), v13725), v13732, 1.0f);
                                        precise float v13956 = mad((max(min(v13921, 0.0f), min(max(v13921, 0.0f), v13874)) * v13264), v13955, v13951);
                                        precise float v13957 = mad((max(min(v13922, 0.0f), min(max(v13922, 0.0f), v13874)) * v13264), v13955, v13952);
                                        precise float v13958 = mad((max(min(v13923, 0.0f), min(max(v13923, 0.0f), v13874)) * v13264), v13955, v13954);
                                        v13961 = v13958;
                                        v13962 = v13957;
                                        v13963 = v13956;
                                    }
                                    precise float v13964 = (-1.44269502f * v13120);
                                    precise float v13972 = exp2((v13964 * v13712));
                                    precise float v13973 = exp2((v13964 * v13714));
                                    precise float v13974 = exp2((v13964 * v13713));
                                    precise float v13983 = (-200.0f + (v12982 - v12983));
                                    precise float v13985 = (((1.0f - v13974) * v13961) * (1.0f / max(9.99999997e-07f, v13713)));
                                    precise float v13986 = (((1.0f - v13972) * v13963) * (1.0f / max(9.99999997e-07f, v13712)));
                                    precise float v13987 = (((1.0f - v13973) * v13962) * (1.0f / max(9.99999997e-07f, v13714)));
                                    precise float v13989 = (200.0f + v12983);
                                    precise float v14825, v14826, v14827, v14828, v14830, v14831;
                                    uint v14829;
                                    if (!(0.0f < v13983)) {
                                        v14825 = v13985;
                                        v14826 = v13974;
                                        v14827 = v13973;
                                        v14828 = v13972;
                                        v14829 = asuint(v13987);
                                        v14830 = v13986;
                                        v14831 = v13192;
                                    } else {
                                        precise float v13994 = min(v13983, max(0.00999999978f, (v13111 - v13989)));
                                        precise float v13997 = saturate((v13107.x * v13989));
                                        precise float v13998 = min(mad(0.5f, v13994, v13989), v13111);
                                        precise float v13999 = mad(v13998, v520, v12987);
                                        precise float v14000 = mad(v13998, v514, v12989);
                                        precise float v14001 = mad(v13998, v750, v12991);
                                        precise float v14002 = (v13999 - v12927.y);
                                        precise float v14003 = (v14000 - v12927.x);
                                        precise float v14004 = (v12934.z + v14001);
                                        precise float v14008 = sqrt(mad(v14004, v14004, mad(v14003, v14003, (v14002 * v14002))));
                                        precise float v14010 = (v13101.w * (v13101.z - v13997));
                                        precise float v14011 = (v14008 - v12934.z);
                                        precise float v14014 = (v13101.z * v13997);
                                        precise float v14018 = select((v14014 == 0.0f), 0.0f, (v14014 * (1.0f / (v14010 + v13997))));
                                        precise float v14024 = mad(((-1.0f + v13997) * v13155), (1.0f / ((1.00000095f - v13997) - v14010)), 1.0f);
                                        precise float v14025 = select((v13101.z > v13997), v14018, v14024);
                                        precise float v14034 = exp2((log2(saturate((0.000250000012f * v14011))) * 0.5f));
                                        float4 v14036 = image16.SampleLevel(filter2, float2(v14034, 0.375f), 0.0f);
                                        float4 v14040 = image16.SampleLevel(filter2, float2(v14034, 0.125f), 0.0f);
                                        float4 v14044 = image16.SampleLevel(filter2, float2(v14034, 0.625f), 0.0f);
                                        precise float v14048 = (mad(v13192, saturate(mad(v14008, v13107.y, v13107.z)), v13105.x) * mad(v13166, saturate(v14025), 1.0f));
                                        precise float v14049 = (v14036.z * v14048);
                                        precise float v14050 = (v14036.y * v14048);
                                        precise float v14051 = (v14036.x * v14048);
                                        precise float v14052 = (v14044.z * v14048);
                                        precise float v14053 = (v14044.y * v14048);
                                        precise float v14055 = max(max(v14051, v14050), v14049);
                                        precise float v14056 = (v14044.x * v14048);
                                        precise float v14113, v14114, v14115, v14116, v14117, v14118;
                                        precise float v14119, v14120;
                                        if (!(v13172 > v14001)) {
                                            v14113 = v14052;
                                            v14114 = v14053;
                                            v14115 = v14056;
                                            v14116 = 0.0f;
                                            v14117 = 0.0f;
                                            v14118 = 0.0f;
                                            v14119 = 1.0f;
                                            v14120 = 0.0f;
                                        } else {
                                            float4 v14063 = constants0[33u];
                                            float4 v14066 = constants0[34u];
                                            float4 v14073 = constants0[167u];
                                            float4 v14075 = constants0[179u];
                                            float4 v14077 = image22.SampleLevel(filter0, float2(mad(v14063.x, v14000, v14066.x), mad((-v14063.y), v13999, (1.0f - v14066.y))), 0.0f);
                                            precise float v14083 = (v14077.x - v14001);
                                            precise float v14087 = select((v14083 == 0.0f), 0.0f, (v14083 * (1.0f / (1.00000001e-07f + v14073.w))));
                                            precise float v14090 = (saturate(v14087) * v14077.z);
                                            precise float v14091 = select((v14001 < (v14077.y - v14075.x)), 0.0f, 1.0f);
                                            if (!(0.0f < v14090)) {
                                                v14113 = v14052;
                                                v14114 = v14053;
                                                v14115 = v14056;
                                                v14116 = 0.0f;
                                                v14117 = 0.0f;
                                                v14118 = 0.0f;
                                                v14119 = v14091;
                                                v14120 = 0.0f;
                                            } else {
                                                float4 v14094 = constants0[51u];
                                                float4 v14098 = constants0[57u];
                                                precise float v14102 = (v14094.x * v14090);
                                                precise float v14103 = (v14094.y * v14090);
                                                precise float v14104 = (v14094.z * v14090);
                                                v14113 = mad(v14098.z, v14090, v14052);
                                                v14114 = mad(v14098.y, v14090, v14053);
                                                v14115 = mad(v14098.x, v14090, v14056);
                                                v14116 = v14102;
                                                v14117 = v14103;
                                                v14118 = v14104;
                                                v14119 = v14091;
                                                v14120 = max(max(v14102, v14103), v14104);
                                            }
                                        }
                                        precise float v14121 = (-v14011);
                                        precise float v14124 = select((v14121 == 0.0f), 0.0f, (v14121 * v13267));
                                        precise float v14126 = saturate((v14124 + 1.0f));
                                        float4 v14131 = image24.SampleLevel(filter6, float2(mad(mad(v13278.z, v14126, v14000), v13281.x, 0.5f), mad(mad(v13278.w, v14126, v13999), v13281.x, 0.5f)), 0.0f);
                                        precise float v14137 = saturate(mad((-(v14011 - v13283.x)), v13283.y, 1.0f));
                                        precise float v14140 = saturate(mad((-(v14011 - v13287.x)), v13287.y, 1.0f));
                                        precise float v14146 = mad(v13287.z, ((v14140 * v14140) * v14140), (v13283.z * ((v14137 * v14137) * v14137)));
                                        precise float v14158 = (max(max((v13274.x * v14146), (v13274.y * v14146)), (v13274.z * v14146)) + v14120);
                                        precise float v14177;
                                        if (abs(v14131.x) > 0.0f) {
                                            float4 v14166 = constants0[131u];
                                            float4 v14168 = constants0[169u];
                                            precise float v14172 = mad(-20.0f, (saturate(((v14011 - v12930.x) * v12930.z)) - (-0.0500000007f + v14166.w)), 1.0f);
                                            v14177 = (v14168.w * (saturate(v14172) * v14131.x));
                                        } else {
                                            v14177 = 0.0f;
                                        }
                                        precise float v14181 = (v256.x + v14000);
                                        precise float v14182 = (v256.y + v13999);
                                        precise float v14183 = (v256.z + v14001);
                                        precise float v14184 = mad(v13359.z, v14177, mad(v13291.z, v14146, v14113));
                                        precise float v14187 = mad(v13359.y, v14177, mad(v13291.y, v14146, v14114));
                                        precise float v14190 = select((v14182 == 0.0f), 0.0f, (v14182 * v13368));
                                        precise float v14193 = select((v14181 == 0.0f), 0.0f, (v14181 * v13368));
                                        precise float v14196 = select((v14183 == 0.0f), 0.0f, (v14183 * v13368));
                                        precise float v14197 = (v14158 + max(max((v13355.x * v14177), (v13355.y * v14177)), (v13355.z * v14177)));
                                        precise float v14198 = mad(v13359.x, v14177, mad(v13291.x, v14146, v14115));
                                        precise float v14200 = saturate(mad(v14190, 0.5f, 0.5f));
                                        precise float v14202 = saturate(mad(v14193, 0.5f, 0.5f));
                                        precise float v14204 = saturate(mad(v14196, 0.5f, 0.5f));
                                        precise float v14205 = (v14197 + v14055);
                                        precise float v14209 = mad(v13355.z, v14177, mad(v13274.z, v14146, v14118));
                                        precise float v14210 = mad(v13355.y, v14177, mad(v13274.y, v14146, v14117));
                                        precise float v14211 = mad(v13355.x, v14177, mad(v13274.x, v14146, v14116));
                                        precise float v14212 = mad(v13188.y, v14197, (v13188.x * v14055));
                                        precise float v14528, v14529, v14530, v14531, v14532, v14533;
                                        precise float v14534, v14535, v14536, v14537, v14538, v14539;
                                        precise float v14540;
                                        if (and((0.0f < v14204), and((0.0f < v14202), (0.0f < v14200)))) {
                                            if (and((1.0f > v14204), and((1.0f > v14200), (1.0f > v14202)))) {
                                                precise float v14227 = (v13352.x + -1.0f);
                                                uint v14242 = 0u;
                                                precise float v14243 = v14184;
                                                precise float v14244 = v14187;
                                                precise float v14245 = v14198;
                                                precise float v14246 = v14211;
                                                precise float v14247 = v14210;
                                                precise float v14248 = v14209;
                                                precise float v14249 = v14049;
                                                precise float v14250 = v14050;
                                                precise float v14251 = v14051;
                                                precise float v14252 = v14212;
                                                precise float v14253 = v14205;
                                                precise float v14254 = 0.0f;
                                                precise float v14255 = v14205;
                                                precise float v14511, v14512, v14513, v14514, v14515, v14516;
                                                precise float v14517, v14518, v14519, v14520, v14521, v14522;
                                                precise float v14523;
                                                [loop] while (true) {
                                                    uint4 v14257 = volume9.Load(int4(uint(min(v14227, float(uint((v13352.x * v14202))))), uint(min(v14227, float(uint((v13352.x * v14200))))), (v14242 + uint((min(v14227, float(uint((v13352.x * v14204)))) * 2.0f))), 0u));
                                                    uint v14259 = WaveActiveBitOr(v14257.x);
                                                    if (v14259 == 0u) {
                                                        v14511 = v14243;
                                                        v14512 = v14244;
                                                        v14513 = v14245;
                                                        v14514 = v14246;
                                                        v14515 = v14247;
                                                        v14516 = v14248;
                                                        v14517 = v14249;
                                                        v14518 = v14250;
                                                        v14519 = v14251;
                                                        v14520 = v14252;
                                                        v14521 = v14253;
                                                        v14522 = v14254;
                                                        v14523 = v14255;
                                                    } else {
                                                        uint v14264 = 0u;
                                                        precise float v14265 = v14243;
                                                        precise float v14266 = v14244;
                                                        precise float v14267 = v14245;
                                                        precise float v14268 = v14246;
                                                        precise float v14269 = v14247;
                                                        precise float v14270 = v14248;
                                                        precise float v14271 = v14249;
                                                        precise float v14272 = v14250;
                                                        precise float v14273 = v14251;
                                                        precise float v14274 = v14252;
                                                        precise float v14275 = v14253;
                                                        precise float v14276 = v14254;
                                                        precise float v14277 = v14255;
                                                        uint v14278 = v14259;
                                                        precise float v14481, v14482, v14483, v14484, v14485, v14486;
                                                        precise float v14495, v14496, v14497, v14499, v14500, v14501;
                                                        precise float v14504;
                                                        [loop] while (true) {
                                                            uint v14279 = uint(firstbitlow(v14278));
                                                            uint v14280 = (v14279 + (v14242 << 5u));
                                                            uint v14282 = (v14280 * 9u);
                                                            uint v14285 = ((v14282 + 1443u) << 4u);
                                                            float4 v14288 = values7[min(((v14280 << 1u) | 1u), 0x07ffffffu)];
                                                            uint v14292 = ((v14282 + 1448u) << 4u);
                                                            uint v14293 = (v13350 + v14285);
                                                            ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                            precise float3 origin = volumeRow3(volume, v14293);
                                                            uint v14308 = volume.Load(min((v13350 + (v14285 + 28u)), 0x7fffffc0u));
                                                            uint v14310 = (v13350 + v14292);
                                                            precise float3 axisX = volumeRow3(volume, v14310);
                                                            precise float3 axisY = volumeRow3(volume, v14310 + 16u);
                                                            precise float3 axisZ = volumeRow3(volume, v14310 + 32u);
                                                            precise float4 shape = volumeRow4(volume, v14310 + 48u);
                                                            precise float v14372 = (v14181 - origin.x);
                                                            precise float v14373 = (v14182 - origin.y);
                                                            precise float v14374 = (v14183 - origin.z);
                                                            precise float v14386 = mad(axisZ.z, v14374, mad(axisY.z, v14373, (axisX.z * v14372)));
                                                            precise float v14387 = mad(axisZ.y, v14374, mad(axisY.y, v14373, (axisX.y * v14372)));
                                                            precise float v14388 = mad(axisZ.x, v14374, mad(axisY.x, v14373, (axisX.x * v14372)));
                                                            uint v14389 = (1u << (v14279 & 31u));
                                                            precise float v14393 = mad((-shape.z), v14387, mad(shape.y, v14386, 1.0f));
                                                            precise float v14396 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                            precise float v14401 = (sqrt(mad((4.0f * v14387), v14396, (v14393 * v14393))) - v14393);
                                                            precise float v14404 = select((v14401 == 0.0f), 0.0f, (v14401 * (1.0f / (v14396 + v14396))));
                                                            precise float v14410 = select((v14386 == 0.0f), 0.0f, (v14386 * (1.0f / mad(v14404, shape.z, 1.0f))));
                                                            precise float v14415 = select((v14388 == 0.0f), 0.0f, (v14388 * (1.0f / mad(shape.x, v14410, mad(v14404, shape.w, 1.0f)))));
                                                            precise float v14434, v14435, v14436;
                                                            if (((v14308 >> 2u) & 1u) != 1u) {
                                                                precise float v14432 = select((1.0f > sqrt(mad(v14415, v14415, mad(v14410, v14410, (v14404 * v14404))))), 1.0f, 0.0f);
                                                                v14434 = v14432;
                                                                v14435 = v14432;
                                                                v14436 = v14432;
                                                            } else {
                                                                precise float v14419 = select((abs(v14415) < 1.0f), 1.0f, 0.0f);
                                                                precise float v14422 = select((abs(v14404) < 1.0f), 1.0f, 0.0f);
                                                                precise float v14425 = select((abs(v14410) < 1.0f), 1.0f, 0.0f);
                                                                v14434 = v14425;
                                                                v14435 = v14422;
                                                                v14436 = v14419;
                                                            }
                                                            uint v14445 = rawView(min(v744, 0x000f423fu)).Load(min(((v13350 + ((v14282 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                            precise float v14451 = ((((0.00392156886f * v14436) * v14435) * v14434) * float((v14445 & 255u)));
                                                            precise float v14452 = (v14451 * v14288.y);
                                                            precise float v14454 = (v14451 * v14288.x);
                                                            precise float v14455 = (v14451 * v14288.z);
                                                            precise float v14487, v14488, v14489, v14490, v14491, v14492;
                                                            if ((v14308 & 3u) == 0u) {
                                                                v14481 = v14268;
                                                                v14482 = v14269;
                                                                v14483 = v14270;
                                                                v14484 = v14271;
                                                                v14485 = v14272;
                                                                v14486 = v14273;
                                                                v14487 = v14454;
                                                                v14488 = v14455;
                                                                v14489 = v14452;
                                                                v14490 = 0.0f;
                                                                v14491 = 0.0f;
                                                                v14492 = 0.0f;
                                                            } else {
                                                                precise float v14459 = (1.0f - v14451);
                                                                precise float v14469 = (-v14451);
                                                                v14481 = mad(v14469, v14268, v14268);
                                                                v14482 = mad(v14469, v14269, v14269);
                                                                v14483 = mad(v14469, v14270, v14270);
                                                                v14484 = (v14459 * v14271);
                                                                v14485 = (v14459 * v14272);
                                                                v14486 = (v14459 * v14273);
                                                                v14487 = ((v14454 - v14267) * v14451);
                                                                v14488 = ((v14455 - v14265) * v14451);
                                                                v14489 = ((v14452 - v14266) * v14451);
                                                                v14490 = ((0.0f - v14277) * v14451);
                                                                v14491 = ((0.0f - v14274) * v14451);
                                                                v14492 = ((0.0f - v14275) * v14451);
                                                            }
                                                            v14495 = (v14277 + v14490);
                                                            v14496 = (v14274 + v14491);
                                                            v14497 = (v14265 + v14488);
                                                            v14499 = (v14266 + v14489);
                                                            v14500 = (v14267 + v14487);
                                                            v14501 = (v14492 + v14275);
                                                            precise float v14503 = mad((0.0322580636f * (-1.0f + v14276)), float(((v14308 >> 8u) & 31u)), (1.0f - v14276));
                                                            v14504 = mad(v14503, v14451, v14276);
                                                            if (v14278 == v14389) {
                                                                break;
                                                            }
                                                            uint v14506 = (v14264 + 1u);
                                                            if (v14506 < 4096u) {
                                                                uint next14278 = (v14389 ^ v14278);
                                                                v14264 = v14506;
                                                                v14265 = v14497;
                                                                v14266 = v14499;
                                                                v14267 = v14500;
                                                                v14268 = v14481;
                                                                v14269 = v14482;
                                                                v14270 = v14483;
                                                                v14271 = v14484;
                                                                v14272 = v14485;
                                                                v14273 = v14486;
                                                                v14274 = v14496;
                                                                v14275 = v14501;
                                                                v14276 = v14504;
                                                                v14277 = v14495;
                                                                v14278 = next14278;
                                                                continue;
                                                            }
                                                            return;
                                                        }
                                                        v14511 = v14497;
                                                        v14512 = v14499;
                                                        v14513 = v14500;
                                                        v14514 = v14481;
                                                        v14515 = v14482;
                                                        v14516 = v14483;
                                                        v14517 = v14484;
                                                        v14518 = v14485;
                                                        v14519 = v14486;
                                                        v14520 = v14496;
                                                        v14521 = v14501;
                                                        v14522 = v14504;
                                                        v14523 = v14495;
                                                    }
                                                    uint v14524 = (v14242 + 1u);
                                                    if (v14524 == 2u) {
                                                        break;
                                                    }
                                                    v14242 = v14524;
                                                    v14243 = v14511;
                                                    v14244 = v14512;
                                                    v14245 = v14513;
                                                    v14246 = v14514;
                                                    v14247 = v14515;
                                                    v14248 = v14516;
                                                    v14249 = v14517;
                                                    v14250 = v14518;
                                                    v14251 = v14519;
                                                    v14252 = v14520;
                                                    v14253 = v14521;
                                                    v14254 = v14522;
                                                    v14255 = v14523;
                                                }
                                                v14528 = v14511;
                                                v14529 = v14512;
                                                v14530 = v14513;
                                                v14531 = v14514;
                                                v14532 = v14515;
                                                v14533 = v14516;
                                                v14534 = v14517;
                                                v14535 = v14518;
                                                v14536 = v14519;
                                                v14537 = v14520;
                                                v14538 = v14521;
                                                v14539 = v14522;
                                                v14540 = v14523;
                                            } else {
                                                v14528 = v14184;
                                                v14529 = v14187;
                                                v14530 = v14198;
                                                v14531 = v14211;
                                                v14532 = v14210;
                                                v14533 = v14209;
                                                v14534 = v14049;
                                                v14535 = v14050;
                                                v14536 = v14051;
                                                v14537 = v14212;
                                                v14538 = v14205;
                                                v14539 = 0.0f;
                                                v14540 = v14205;
                                            }
                                        } else {
                                            v14528 = v14184;
                                            v14529 = v14187;
                                            v14530 = v14198;
                                            v14531 = v14211;
                                            v14532 = v14210;
                                            v14533 = v14209;
                                            v14534 = v14049;
                                            v14535 = v14050;
                                            v14536 = v14051;
                                            v14537 = v14212;
                                            v14538 = v14205;
                                            v14539 = 0.0f;
                                            v14540 = v14205;
                                        }
                                        bool v14541 = (0.0f < v14538);
                                        precise float v14542 = (1.0f / v14538);
                                        precise float v14545 = select((v14537 == 0.0f), 0.0f, (v14542 * v14537));
                                        precise float v14548 = select((v14540 == 0.0f), 0.0f, (v14542 * v14540));
                                        precise float v14549 = select(v14541, v14545, v14537);
                                        precise float v14779, v14780, v14781;
                                        if (!(0.0f == v14539)) {
                                            v14779 = 0.0f;
                                            v14780 = 0.0f;
                                            v14781 = 0.0f;
                                        } else {
                                            float4 v14552 = constants1[33u];
                                            float4 v14557 = constants1[34u];
                                            float4 v14562 = constants1[35u];
                                            precise float v14575 = mad(v14562.z, v14183, mad(v14562.y, v14182, (v14562.x * v14181)));
                                            precise float v14576 = (v14552.w + mad(v14552.z, v14183, mad(v14552.y, v14182, (v14552.x * v14181))));
                                            precise float v14577 = (v14557.w + mad(v14557.z, v14183, mad(v14557.y, v14182, (v14557.x * v14181))));
                                            precise float v14579 = mad(v14576, 2.0f, -1.0f);
                                            precise float v14581 = mad(v14577, 2.0f, -1.0f);
                                            bool v14589 = or((abs(v14581) > 1.0f), (abs(v14579) > 1.0f));
                                            precise float v14590 = select(v14589, 0.0f, v14576);
                                            uint v14591 = select(v14589, 0x3f800000u, (0x7fffffffu & asuint(v14579)));
                                            precise float v14592 = select(v14589, 0.0f, v14577);
                                            precise float v14593 = select(v14589, 0.0f, v14575);
                                            uint v14608;
                                            precise float v14609, v14610, v14611;
                                            if (v14589) {
                                                v14608 = v14591;
                                                v14609 = v14590;
                                                v14610 = v14592;
                                                v14611 = v14593;
                                            } else {
                                                precise float v14598 = (-0.899999976f + max(asfloat(v14591), asfloat((0x7fffffffu & asuint(v14581)))));
                                                float4 v14602 = image20.SampleLevel(filter2, float2(v14576, v14577), 1.0f);
                                                v14608 = asuint(saturate((10.0f * v14598)));
                                                v14609 = v14602.x;
                                                v14610 = v14602.y;
                                                v14611 = v14602.z;
                                            }
                                            float4 v14622 = constants0[134u];
                                            float4 v14624 = constants0[148u];
                                            float4 v14626 = constants0[161u];
                                            float4 v14628 = constants0[162u];
                                            uint4 v14630 = asuint(constants1[3u]);
                                            float3 v14633 = records2.Load<float3>((1996u + v251));
                                            precise float v14645 = (-1.44269502f * min(v14611, max(0.0f, mad(v14610, (v14562.w + v14575), (-v14609)))));
                                            float4 v14646 = constants0[68u];
                                            float4 v14649 = constants0[69u];
                                            float4 v14655 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v14001)))), 0.0f);
                                            precise float v14660 = saturate((v14622.w * v14001));
                                            precise float v14662 = (v14626.z * v14119);
                                            precise float v14665 = mad(v14633.z, v14181, v14633.x);
                                            precise float v14666 = mad(v14633.z, v14182, v14633.y);
                                            precise float v14667 = select(isinf(-2.0f), 2.0f, -2.0f);
                                            precise float v14669 = saturate((mad(v14624.z, max(max(v14531, v14532), v14533), -1.0f) * v14667));
                                            float4 v14672 = layers13.SampleLevel(filter2, float3(v14665, v14666, 0.0f), 0.0f);
                                            float4 v14676 = layers23.SampleLevel(filter2, float3(v14665, v14666, 0.0f), 0.0f);
                                            precise float v14680 = (v14669 * v14549);
                                            precise float v14682 = saturate((exp2(v14645) + v14646.y));
                                            precise float v14684 = params1.Load<float>((1224u + v13170));
                                            precise float v14689 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                            precise float v14694 = mad((-v14680), v14680, 1.0f);
                                            precise float v14699 = mad((v14646.z - v14682), asfloat(v14608), v14682);
                                            precise float v14701 = (v14699 * v14119);
                                            precise float v14705 = saturate((1.33333337f * (-0.25f + v14699)));
                                            precise float v14708 = (1.5f * log2(mad((-(v13143 + v13143)), v14680, mad(v14680, v14680, 1.0f))));
                                            precise float v14709 = ((v14040.y * v14048) * v14705);
                                            precise float v14710 = ((v14040.x * v14048) * v14705);
                                            precise float v14711 = ((v14040.z * v14048) * v14705);
                                            precise float v14731 = select((v14694 == 0.0f), 0.0f, (v14694 * (1.0f / exp2(v14708))));
                                            precise float v14732 = (0.0795774683f * v14731);
                                            precise float v14754 = mad((historyScale * (0.886227548f * (v14676.x - v14672.x))), v14660, (historyScale * (0.886227548f * v14672.x)));
                                            precise float v14755 = mad((historyScale * (0.886227548f * (v14676.y - v14672.y))), v14660, (historyScale * (0.886227548f * v14672.y)));
                                            precise float v14756 = mad((historyScale * (0.886227548f * (v14676.z - v14672.z))), v14660, (historyScale * (0.886227548f * v14672.z)));
                                            precise float v14757 = select(v14541, v14548, 1.0f);
                                            precise float v14761 = ((v14754 * v14757) * v14662);
                                            precise float v14762 = ((v14755 * v14757) * v14662);
                                            precise float v14763 = ((v14756 * v14757) * v14662);
                                            precise float v14770 = mad(mad((v14689 * ((v14649.x * v14701) * v14655.x)), v14732, v14761), v14531, ((v14628.w * v14536) * v14761));
                                            precise float v14771 = mad(mad((v14689 * ((v14649.y * v14701) * v14655.y)), v14732, v14762), v14532, ((v14628.w * v14535) * v14762));
                                            precise float v14772 = mad(mad((v14689 * ((v14649.z * v14701) * v14655.z)), v14732, v14763), v14533, ((v14628.w * v14534) * v14763));
                                            precise float v14773 = select(and((v14630.w == 0u), v14541), v14548, 1.0f);
                                            precise float v14774 = mad((max(min(v14710, 0.0f), min(max(v14710, 0.0f), v14684)) * v14119), v14773, v14770);
                                            precise float v14775 = mad((max(min(v14709, 0.0f), min(max(v14709, 0.0f), v14684)) * v14119), v14773, v14771);
                                            precise float v14776 = mad((max(min(v14711, 0.0f), min(max(v14711, 0.0f), v14684)) * v14119), v14773, v14772);
                                            v14779 = v14776;
                                            v14780 = v14775;
                                            v14781 = v14774;
                                        }
                                        precise float v14782 = (-1.44269502f * v13994);
                                        precise float v14790 = exp2((v14782 * v14530));
                                        precise float v14791 = exp2((v14782 * v14529));
                                        precise float v14792 = exp2((v14782 * v14528));
                                        precise float v14799 = ((1.0f - v14791) * v14780);
                                        precise float v14803 = mad((((1.0f - v14790) * v14781) * (1.0f / max(9.99999997e-07f, v14530))), v13972, v13986);
                                        precise float v14808 = guardedProduct(v14790, v13972);
                                        uint v14811 = asuint(mad((v14799 * (1.0f / max(9.99999997e-07f, v14529))), v13973, v13987));
                                        precise float v14816 = guardedProduct(v14791, v13973);
                                        precise float v14817 = mad((((1.0f - v14792) * v14779) * (1.0f / max(9.99999997e-07f, v14528))), v13974, v13985);
                                        precise float v14822 = guardedProduct(v14792, v13974);
                                        v14825 = v14817;
                                        v14826 = v14822;
                                        v14827 = v14816;
                                        v14828 = v14808;
                                        v14829 = v14811;
                                        v14830 = v14803;
                                        v14831 = v14799;
                                    }
                                    v14845 = mad((-1.0f + v14826), v12902, 1.0f);
                                    v14846 = (v14825 * v12902);
                                    v14847 = mad((-1.0f + v14827), v12902, 1.0f);
                                    v14848 = (v14830 * v12902);
                                    v14849 = (asfloat(v14829) * v12902);
                                    v14850 = v14829;
                                    v14851 = v14831;
                                    v14852 = mad((-1.0f + v14828), v12902, 1.0f);
                                }
                            }
                            float4 v14853 = constants0[161u];
                            precise float v14858 = max(0.0500000007f, saturate(mad(v643, v14853.x, v14853.y)));
                            precise float v14859 = (v14858 * v14852);
                            precise float v14860 = (v14858 * v14847);
                            precise float v14861 = (v14858 * v14845);
                            float4 v14862 = constants0[135u];
                            uint v14993, v14999;
                            precise float v14994, v14995, v14996, v14997, v14998, v15000;
                            precise float v15001;
                            if (!(v12892 < abs(v14862.x))) {
                                v14993 = v769;
                                v14994 = v14861;
                                v14995 = v14846;
                                v14996 = v14860;
                                v14997 = v14848;
                                v14998 = v14849;
                                v14999 = v14850;
                                v15000 = v14851;
                                v15001 = v14859;
                            } else {
                                precise float v14867 = abs(v514);
                                precise float v14868 = abs(v520);
                                precise float v14869 = abs(v750);
                                bool v14872 = and((v14869 >= v14867), (v14869 >= v14868));
                                bool v14873 = (v14868 >= v14867);
                                precise float v14874 = select(v14873, v520, v514);
                                precise float v14875 = select(v14872, v750, v14874);
                                bool v14877 = (v520 < 0.0f);
                                precise float v14878 = (-v520);
                                precise float v14879 = select(v14877, v765, v750);
                                precise float v14880 = select(v14873, v14879, v14878);
                                precise float v14881 = select(v14872, v14878, v14880);
                                bool v14882 = (v750 < 0.0f);
                                bool v14883 = (v514 < 0.0f);
                                precise float v14884 = select(v14882, v759, v514);
                                precise float v14885 = select(v14883, v750, v765);
                                precise float v14886 = select(v14873, v514, v14885);
                                precise float v14887 = select(v14872, v14884, v14886);
                                precise float v14889 = (1.0f / abs((v14875 * 2.0f)));
                                uint v14890 = select(v14882, 5u, 4u);
                                uint v14891 = select(v14877, 3u, 2u);
                                uint v14892 = select(v14883, 1u, 0u);
                                uint v14893 = select(v14873, v14891, v14892);
                                uint v14894 = select(v14872, v14890, v14893);
                                precise float v14896 = ((v14887 * v14889) + 1.5f);
                                precise float v14899 = mad(v14896, 2.0f, -3.0f);
                                precise float v14900 = mad(((v14881 * v14889) + 1.5f), 2.0f, -3.0f);
                                precise float v14901 = (-v14899);
                                precise float v14902 = (-v14900);
                                bool v14903 = (v14894 == 1u);
                                precise float v14904 = select(v14903, -1.0f, 1.0f);
                                bool v14905 = (v14894 == 2u);
                                bool v14906 = (v14894 == 3u);
                                bool v14908 = (v14894 == 4u);
                                precise float v14910 = select(or(v14908, or(v14906, v14905)), v14899, v14904);
                                bool v14911 = (v14894 == 5u);
                                precise float v14912 = select(v14911, v14901, v14910);
                                precise float v14913 = select(v14905, 1.0f, v14902);
                                precise float v14914 = select(v14906, -1.0f, v14913);
                                precise float v14915 = select(v14903, v14899, v14901);
                                precise float v14916 = select(v14905, v14900, v14915);
                                precise float v14917 = select(v14906, v14902, v14916);
                                precise float v14918 = select(v14908, 1.0f, v14917);
                                precise float v14919 = select(v14911, -1.0f, v14918);
                                float4 v14920 = cubeMap26.SampleLevel(filter2, float3(v14912, v14914, v14919), 0.0f);
                                uint v14923 = asuint(v14920.y);
                                float2 v14926 = records2.Load<float2>((600u + v251));
                                float4 v14929 = constants0[62u];
                                float4 v14932 = constants0[145u];
                                precise float v14941 = (v768 - v14926.y);
                                precise float v14942 = (v12879 - v14926.y);
                                precise float v14943 = (v12878 - v14926.x);
                                precise float v14944 = (v763 - v14926.x);
                                precise float v14945 = (v14932.z + v757);
                                precise float v14948 = (v14932.z + v674);
                                precise float v14951 = mad(v14945, v14945, mad(v14944, v14944, (v14941 * v14941)));
                                precise float v14957 = (sqrt(mad(v14948, v14948, mad(v14943, v14943, (v14942 * v14942)))) - v14932.z);
                                bool v14964 = (0.0f < saturate((((sqrt(v14951) - v14932.z) - v14929.x) * v14929.z)));
                                bool v14965 = (0.0f < saturate(((v14957 - v14929.x) * v14929.z)));
                                precise float v14966 = (historyScale * v14920.z);
                                precise float v14967 = (historyScale * v14920.y);
                                precise float v14968 = (historyScale * v14920.x);
                                bool v14970 = select(v14965, v14964, (v14964 != true));
                                if (v14970) {
                                    v14993 = asuint(v14951);
                                    v14994 = v14861;
                                    v14995 = v14846;
                                    v14996 = v14860;
                                    v14997 = v14848;
                                    v14998 = v14849;
                                    v14999 = v14923;
                                    v15000 = v14896;
                                    v15001 = v14859;
                                } else {
                                    float4 v14972 = cubeMap27.SampleLevel(filter2, float3(v14912, v14914, v14919), 0.0f);
                                    bool v14985 = and(v14965, v1702);
                                    precise float v14986 = select(v14985, mad(v14972.x, v14848, v14968), mad(v14968, v14859, v14848));
                                    precise float v14987 = select(v14985, mad(v14972.y, v14849, v14967), mad(v14967, v14860, v14849));
                                    precise float v14988 = select(v14985, mad(v14972.z, v14846, v14966), mad(v14966, v14861, v14846));
                                    v14993 = asuint(v14972.x);
                                    v14994 = (v14972.z * v14861);
                                    v14995 = v14988;
                                    v14996 = (v14972.y * v14860);
                                    v14997 = v14986;
                                    v14998 = v14987;
                                    v14999 = v14923;
                                    v15000 = v14896;
                                    v15001 = (v14972.x * v14859);
                                }
                            }
                            v15015 = v14993;
                            v15016 = (v14995 * v12871);
                            v15017 = asuint(mad((-1.0f + v15001), v12871, 1.0f));
                            v15018 = asuint(mad((-1.0f + v14994), v12871, 1.0f));
                            v15019 = mad((-1.0f + v14996), v12871, 1.0f);
                            v15020 = (v14997 * v12871);
                            v15021 = (v14998 * v12871);
                            v15022 = v14999;
                            v15023 = v15000;
                        }
                        bool v15026 = (v681 != true);
                        precise float v16203, v16204, v16205, v16208, v16209, v16210;
                        precise float v16211, v16212, v16213, v16215;
                        uint v16206, v16207, v16214;
                        if (and((((updateFlags.y >> 22u) & 1u) == 1u), or(v12877, v681))) {
                            bool v15032 = and(v679, and(v678, v1702));
                            precise float v15035 = select(v15032, 0.0f, 1.0f);
                            bool v15036 = and(v12877, v15026);
                            precise float v15037 = select(and(v15032, v12873), min(v643, v12887), v643);
                            precise float v15039 = select(v15036, v12887, v15035);
                            precise float v15041 = select(v15036, max(9.99999975e-05f, (v15037 - v12887)), v15037);
                            precise float v15043 = mad(v15039, v514, v12878);
                            precise float v15044 = mad(v15039, v520, v12879);
                            uint4 v15045 = asuint(constants0[115u]);
                            uint4 v15050 = asuint(constants0[116u]);
                            uint v15161, v15162, v15163, v15164, v15165, v15166;
                            uint v15167;
                            precise float v15168;
                            if ((v15045.w & 8u) == 0u) {
                                v15161 = v15045.z;
                                v15162 = v15045.y;
                                v15163 = v15045.x;
                                v15164 = v15050.z;
                                v15165 = v15050.x;
                                v15166 = v15050.y;
                                v15167 = v15022;
                                v15168 = v15023;
                            } else {
                                float4 v15057 = constants4[0u];
                                float4 v15062 = constants4[1u];
                                precise float v15068 = (v15043 - v15062.x);
                                precise float v15070 = (v15043 - v15057.x);
                                precise float v15076 = select((v15068 == 0.0f), 0.0f, (v15068 * (1.0f / v15062.z)));
                                precise float v15079 = mad((-(v15044 - v15062.y)), (1.0f / v15062.w), 1.0f);
                                precise float v15082 = select((v15070 == 0.0f), 0.0f, (v15070 * (1.0f / v15057.z)));
                                precise float v15084 = mad((-(v15044 - v15057.y)), (1.0f / v15057.w), 1.0f);
                                float4 v15085 = image30.SampleLevel(filter2, float2(v15076, v15079), 0.0f);
                                float4 v15090 = image29.SampleLevel(filter2, float2(v15082, v15084), 0.0f);
                                float4 v15095 = image31.SampleLevel(filter2, float2(v15076, v15079), 0.0f);
                                float4 v15101 = image28.SampleLevel(filter2, float2(v15082, v15084), 0.0f);
                                precise float v15114 = abs((mad(-0.5f, v15062.z, v15043) - v15062.x));
                                precise float v15117 = select((v15114 == 0.0f), 0.0f, (v15114 * (1.0f / (v15062.z * 0.5f))));
                                precise float v15119 = abs((mad(-0.5f, v15062.w, v15044) - v15062.y));
                                precise float v15122 = select((v15119 == 0.0f), 0.0f, (v15119 * (1.0f / (v15062.w * 0.5f))));
                                precise float v15127 = saturate((5.00000048f * (-0.800000012f + max(saturate(v15117), saturate(v15122)))));
                                precise float v15130 = ((v15127 * v15127) * mad(-2.0f, v15127, 3.0f));
                                precise float v15140 = mad(v15130, (v15090.w - v15085.w), v15085.w);
                                precise float v15145 = mad(v15130, (v15101.w - v15095.w), v15095.w);
                                v15161 = asuint((mad(v15130, (v15090.z - v15085.z), v15085.z) * v15140));
                                v15162 = asuint((mad(v15130, (v15090.y - v15085.y), v15085.y) * v15140));
                                v15163 = asuint((mad(v15130, (v15090.x - v15085.x), v15085.x) * v15140));
                                v15164 = asuint((mad(v15130, (v15101.z - v15095.z), v15095.z) * v15145));
                                v15165 = asuint((mad(v15130, (v15101.x - v15095.x), v15095.x) * v15145));
                                v15166 = asuint((mad(v15130, (v15101.y - v15095.y), v15095.y) * v15145));
                                v15167 = asuint(v15095.y);
                                v15168 = v15095.w;
                            }
                            uint v15198, v15199, v15200, v15201, v15202, v15203;
                            if ((v15045.w & 40u) != 40u) {
                                v15198 = v15161;
                                v15199 = v15162;
                                v15200 = v15163;
                                v15201 = v15164;
                                v15202 = v15165;
                                v15203 = v15166;
                            } else {
                                v15198 = asuint((asfloat(v15045.z) * asfloat(v15161)));
                                v15199 = asuint((asfloat(v15045.y) * asfloat(v15162)));
                                v15200 = asuint((asfloat(v15045.x) * asfloat(v15163)));
                                v15201 = asuint((asfloat(v15050.z) * asfloat(v15164)));
                                v15202 = asuint((asfloat(v15050.x) * asfloat(v15165)));
                                v15203 = asuint((asfloat(v15050.y) * asfloat(v15166)));
                            }
                            uint v15242, v15243, v15244, v15245, v15246, v15247;
                            if ((v15045.w & 16u) == 0u) {
                                v15242 = v15198;
                                v15243 = v15199;
                                v15244 = v15200;
                                v15245 = v15201;
                                v15246 = v15202;
                                v15247 = v15203;
                            } else {
                                float4 v15207 = constants0[112u];
                                float4 v15212 = constants0[113u];
                                precise float v15216 = asfloat(v15200);
                                precise float v15218 = asfloat(v15199);
                                precise float v15220 = asfloat(v15198);
                                precise float v15222 = asfloat(v15202);
                                precise float v15224 = asfloat(v15203);
                                precise float v15226 = asfloat(v15201);
                                v15242 = asuint(mad(v15207.w, (v15207.z - v15220), v15220));
                                v15243 = asuint(mad(v15207.w, (v15207.y - v15218), v15218));
                                v15244 = asuint(mad(v15207.w, (v15207.x - v15216), v15216));
                                v15245 = asuint(mad(v15207.w, (v15212.z - v15226), v15226));
                                v15246 = asuint(mad(v15207.w, (v15212.x - v15222), v15222));
                                v15247 = asuint(mad(v15207.w, (v15212.y - v15224), v15224));
                            }
                            precise float v15248 = (v256.x + v15043);
                            precise float v15249 = ((v15039 * v750) + v378);
                            precise float v15250 = (v256.y + v15044);
                            precise float v15252 = asfloat(v15244);
                            precise float v15253 = max(asfloat(v15246), v15252);
                            precise float v15255 = asfloat(v15243);
                            precise float v15256 = max(asfloat(v15247), v15255);
                            precise float v15258 = asfloat(v15242);
                            precise float v15259 = max(asfloat(v15245), v15258);
                            precise float v16119, v16120, v16121, v16123;
                            uint v16122;
                            if (v15026) {
                                v16119 = 0.0f;
                                v16120 = 0.0f;
                                v16121 = 0.0f;
                                v16122 = v15167;
                                v16123 = v15168;
                            } else {
                                precise float v15264 = sqrt(mad(v15249, v15249, mad(v15248, v15248, (v15250 * v15250))));
                                float3 v15266 = records2.Load<float3>((1756u + v251));
                                precise float v15271 = records2.Load<float>((1784u + v251));
                                precise float v15274 = records2.Load<float>((1792u + v251));
                                precise float v15276 = (v15248 - v15266.x);
                                precise float v15278 = (v15250 - v15266.y);
                                precise float v15280 = (v15249 - v15266.z);
                                precise float v15289 = max(asfloat((0x7fffffffu & asuint(v15276))), asfloat((0x7fffffffu & asuint(v15278))));
                                uint v15293 = uint(log2((v15274 * max(v15289, asfloat((0x7fffffffu & asuint(v15280)))))));
                                uint v15331;
                                if (6u <= v15293) {
                                    v15331 = 0xffffffffu;
                                } else {
                                    precise float v15300 = (1.0f / ((0.03125f * v15271) * float((1u << (v15293 & 31u)))));
                                    precise float v15303 = select((v15276 == 0.0f), 0.0f, (v15276 * v15300));
                                    precise float v15306 = select((v15278 == 0.0f), 0.0f, (v15278 * v15300));
                                    precise float v15309 = select((v15280 == 0.0f), 0.0f, (v15280 * v15300));
                                    uint v15314 = records2.Load((1772u + v251));
                                    precise float v15316 = float(int(v15314));
                                    uint v15326 = ((((v15314 * v15293) + uint((v15316 * mad(v15303, 0.5f, 0.5f)))) * v15314) + uint((v15316 * mad(v15306, 0.5f, 0.5f))));
                                    v15331 = ((v15326 * v15314) + uint((v15316 * mad(v15309, 0.5f, 0.5f))));
                                }
                                bool v15332 = (0xffffffffu != v15331);
                                uint v15335 = select(and(v15332, v1702), (v15331 << 3u), 0xffffffffu);
                                uint v15349, v15350, v15351;
                                if (v15332) {
                                    float4 v15339 = values10[min(v15335, 0x07ffffffu)];
                                    uint v15341 = asuint(v15339.x);
                                    uint v15347 = select(and((0u == (0xffffff7fu & v15341)), v1702), 0xffffffffu, 0u);
                                    v15349 = v15347;
                                    v15350 = (0xffffff00u & v15341);
                                    v15351 = (255u & v15341);
                                } else {
                                    v15349 = 0xffffffffu;
                                    v15350 = 0u;
                                    v15351 = 0u;
                                }
                                if (0xffffffffu == v15349) {
                                    v16119 = 0.0f;
                                    v16120 = 0.0f;
                                    v16121 = 0.0f;
                                    v16122 = v15167;
                                    v16123 = v15168;
                                } else {
                                    precise float v15355 = (0.0250000004f * v15264);
                                    uint v15359 = ((biasWords.x >> 28u) & 12u);
                                    uint v15364 = 0u;
                                    precise float v15365 = 0.0f;
                                    precise float v15366 = 0.0f;
                                    precise float v15367 = 0.0f;
                                    precise float v15368 = v15168;
                                    uint v15387;
                                    precise float v16109, v16110, v16111, v16112;
                                    [loop] while (true) {
                                        if (v15364 == 0u) {
                                            v15387 = v15350;
                                        } else {
                                            uint v15384;
                                            if (0u != ((1u << ((v15364 + 0xffffffffu) & 31u)) & v15351)) {
                                                float4 v15380 = values10[min((v15364 + v15335), 0x07ffffffu)];
                                                v15384 = asuint(v15380.x);
                                            } else {
                                                v15384 = 0u;
                                            }
                                            v15387 = v15384;
                                        }
                                        if (v15387 == 0u) {
                                            v16109 = v15365;
                                            v16110 = v15366;
                                            v16111 = v15367;
                                            v16112 = v15368;
                                        } else {
                                            uint v15393 = 0u;
                                            precise float v15394 = v15365;
                                            precise float v15395 = v15366;
                                            precise float v15396 = v15367;
                                            uint v15397 = v15387;
                                            precise float v15398 = v15368;
                                            precise float v16097, v16098, v16099, v16100;
                                            [loop] while (true) {
                                                uint v15399 = uint(firstbitlow(v15397));
                                                uint v15401 = (1u << (v15399 & 31u));
                                                if (0u != (v15401 & v15387)) {
                                                    uint v15407 = ((((v15364 << 5u) + 0xfffffff8u) + v15399) << 9u);
                                                    uint v15409 = min((v15407 + v15359), 0x7fffffc0u);
                                                    float3 v15410 = records0.Load<float3>(v15409);
                                                    uint v15416 = min(((v15407 + 16u) + v15359), 0x7fffffc0u);
                                                    uint3 v15417 = records0.Load3(v15416);
                                                    uint v15421 = (0x7fffffc0u - v15359);
                                                    uint4 v15424 = records0.Load4((min((v15407 | 32u), v15421) + v15359));
                                                    precise float v15430 = f16tof32((v15417.y >> 16u));
                                                    precise float v15432 = (v15410.y - v15250);
                                                    precise float v15433 = (v15410.x - v15248);
                                                    precise float v15435 = f16tof32((v15424.x >> 16u));
                                                    precise float v15437 = (v15410.z - v15249);
                                                    precise float v15438 = f16tof32(v15417.y);
                                                    precise float v15442 = f16tof32(v15424.x);
                                                    precise float v15444 = f16tof32(v15424.w);
                                                    uint v15445 = asuint(v15444);
                                                    precise float v15446 = f16tof32(v15417.z);
                                                    precise float v15449 = f16tof32((v15424.w >> 16u));
                                                    uint v15450 = asuint(v15449);
                                                    precise float v15451 = f16tof32(v15424.y);
                                                    precise float v15455 = max(mad(v15446, v15446, mad(v15438, v15438, (v15430 * v15430))), 1.17549435e-38f);
                                                    precise float v15456 = rsqrt(v15455);
                                                    precise float v15457 = mad(v15437, v15437, mad(v15433, v15433, (v15432 * v15432)));
                                                    precise float v15458 = max(mad(v15451, v15451, mad(v15442, v15442, (v15435 * v15435))), 1.17549435e-38f);
                                                    precise float v15459 = rsqrt(v15458);
                                                    precise float v15461 = rsqrt(max(v15457, 1.17549435e-38f));
                                                    precise float v15462 = (v15456 * v15438);
                                                    precise float v15463 = (v15456 * v15430);
                                                    precise float v15464 = (v15456 * v15446);
                                                    precise float v15465 = (v15459 * v15435);
                                                    precise float v15466 = (v15459 * v15442);
                                                    precise float v15467 = (v15459 * v15451);
                                                    precise float v15475 = mad(v15467, v15463, (-(v15465 * v15464)));
                                                    precise float v15477 = mad(v15466, v15464, (-(v15467 * v15462)));
                                                    precise float v15479 = mad(v15465, v15462, (-(v15466 * v15463)));
                                                    uint v15484 = v15416 == 0x7fffffc0u ? v15417.x : v15417.z;
                                                    precise float v15553;
                                                    if ((v15417.z & 0x00020000u) != 0u) {
                                                        v15553 = 0.0f;
                                                    } else {
                                                        precise float v15488 = select((((v15484 >> 20u) & 1u) == 1u), 0.0f, 1.0f);
                                                        precise float v15539;
                                                        if ((v15484 & 0x01000000u) == 0u) {
                                                            v15539 = v15488;
                                                        } else {
                                                            uint v15495 = records0.Load(min(((v15407 + 60u) + v15359), 0x7fffffc0u));
                                                            precise float v15529;
                                                            if (v15495 < 0x01000000u) {
                                                                v15529 = 1.0f;
                                                            } else {
                                                                uint v15504 = 0u;
                                                                precise float v15505 = 1.0f;
                                                                precise float v15525;
                                                                [loop] while (true) {
                                                                    uint v15507 = (v15504 + 1u);
                                                                    float4 v15514 = records0.Load<float4>((min((v15407 + (((v15504 << 5u) | 16u) + 144u)), v15421) + v15359));
                                                                    precise float v15522 = (mad((-v15437), v15514.z, mad((-v15433), v15514.x, ((-v15432) * v15514.y))) + v15514.w);
                                                                    precise float v15523 = saturate(v15522);
                                                                    v15525 = ((v15523 * v15523) * v15505);
                                                                    if (v15507 >= (v15495 >> 24u)) {
                                                                        break;
                                                                    }
                                                                    v15504 = v15507;
                                                                    v15505 = v15525;
                                                                }
                                                                v15529 = v15525;
                                                            }
                                                            precise float v15535 = select((((v15484 >> 27u) & 1u) == 1u), (1.0f - v15529), v15529);
                                                            v15539 = (v15488 * v15535);
                                                        }
                                                        precise float v15544 = ((1.0f / max(9.99999975e-05f, (4.99999987e-06f * v15264))) * f16tof32(v15424.w));
                                                        v15553 = ((f16tof32((32736u & (v15417.x >> 17u))) * v15539) * saturate(v15544));
                                                    }
                                                    uint v15559 = (v15484 >> 30u);
                                                    precise float v16083, v16084, v16085, v16086, v16087;
                                                    if (or((0.0f < v15553), (0.0f > v15553))) {
                                                        precise float v15569 = f16tof32(v15424.w);
                                                        precise float v15570 = (v15569 * v15569);
                                                        precise float v15573 = mad(v15437, v15464, mad(v15433, v15462, (v15432 * v15463)));
                                                        float2 v15576 = records0.Load<float2>(min(((v15407 + 56u) + v15359), 0x7fffffc0u));
                                                        float2 v15582 = records0.Load<float2>(min(((v15407 + 88u) + v15359), 0x7fffffc0u));
                                                        uint v15585 = asuint(v15582.y);
                                                        precise float v15586 = f16tof32(asuint(v15576.y));
                                                        precise float v16067, v16068, v15756, v15757, v15758;
                                                        if (v15559 != 1u) {
                                                            if (v15559 != 0u) {
                                                                if (v15559 != 2u) {
                                                                    precise float v16064, v16065;
                                                                    if (-0.0f > v15573) {
                                                                        precise float v15769 = (-v15433);
                                                                        precise float v15779 = (-v15437);
                                                                        precise float v15780 = mad(v15779, v15467, mad(v15769, v15466, (-(v15432 * v15465))));
                                                                        precise float v15781 = mad(v15779, v15479, mad(v15769, v15475, (-(v15432 * v15477))));
                                                                        bool v15787 = (0.0f <= v15780);
                                                                        precise float v15788 = (-v15781);
                                                                        precise float v15789 = (-v15432);
                                                                        precise float v15794 = mad(v15465, v15444, (-(v15477 * v15449)));
                                                                        uint v15796 = select(v15787, v15445, (v15445 ^ 0x80000000u));
                                                                        precise float v15798 = mad(v15466, v15444, (-(v15475 * v15449)));
                                                                        precise float v15800 = mad(v15467, v15444, (-(v15479 * v15449)));
                                                                        precise float v15802 = (v15794 + v15432);
                                                                        precise float v15804 = (-asfloat(v15796));
                                                                        precise float v15805 = mad(v15804, v15465, mad(v15788, v15477, v15789));
                                                                        precise float v15806 = mad(v15804, v15466, mad(v15788, v15475, v15769));
                                                                        precise float v15808 = mad((-v15477), v15449, mad(v15444, (-v15465), v15432));
                                                                        precise float v15809 = mad(v15804, v15467, mad(v15788, v15479, v15779));
                                                                        precise float v15810 = (v15798 + v15433);
                                                                        precise float v15814 = mad((-v15475), v15449, mad(v15444, (-v15466), v15433));
                                                                        precise float v15817 = mad((-v15479), v15449, mad(v15444, (-v15467), v15437));
                                                                        precise float v15819 = (v15800 + v15437);
                                                                        bool v15822 = (0.0f <= v15781);
                                                                        precise float v15824 = mad(v15477, v15449, mad(v15465, v15444, v15432));
                                                                        precise float v15825 = (v15433 - v15798);
                                                                        precise float v15826 = (v15432 - v15794);
                                                                        precise float v15827 = mad(v15475, v15449, mad(v15466, v15444, v15433));
                                                                        precise float v15828 = max(mad(v15809, v15809, mad(v15806, v15806, (v15805 * v15805))), 1.17549435e-38f);
                                                                        precise float v15829 = rsqrt(v15828);
                                                                        precise float v15830 = mad(v15479, v15449, mad(v15467, v15444, v15437));
                                                                        precise float v15831 = (-v15780);
                                                                        uint v15835 = select(v15822, v15450, (v15450 ^ 0x80000000u));
                                                                        precise float v15841 = (-asfloat(v15835));
                                                                        precise float v15842 = mad(v15841, v15477, mad(v15831, v15465, v15789));
                                                                        precise float v15845 = mad(v15841, v15475, mad(v15831, v15466, v15769));
                                                                        precise float v15846 = mad(v15841, v15479, mad(v15831, v15467, v15779));
                                                                        precise float v15849 = max(mad(v15819, v15819, mad(v15810, v15810, (v15802 * v15802))), 1.17549435e-38f);
                                                                        precise float v15850 = rsqrt(v15849);
                                                                        precise float v15852 = (v15437 - v15800);
                                                                        precise float v15855 = max(mad(v15817, v15817, mad(v15814, v15814, (v15808 * v15808))), 1.17549435e-38f);
                                                                        precise float v15856 = rsqrt(v15855);
                                                                        uint4 v15858 = records0.Load4(v15409);
                                                                        uint4 v15860 = records0.Load4(v15416);
                                                                        precise float v15863 = mad((v15829 * v15809), v15467, mad((v15829 * v15806), v15466, ((v15829 * v15805) * v15465)));
                                                                        uint v15864 = asuint(v15863);
                                                                        precise float v15865 = (v15850 * v15819);
                                                                        precise float v15866 = max(mad(v15830, v15830, mad(v15827, v15827, (v15824 * v15824))), 1.17549435e-38f);
                                                                        precise float v15867 = rsqrt(v15866);
                                                                        precise float v15868 = (v15850 * v15802);
                                                                        precise float v15869 = (v15850 * v15810);
                                                                        precise float v15871 = (v15856 * v15814);
                                                                        precise float v15872 = (v15856 * v15817);
                                                                        precise float v15874 = (v15856 * v15808);
                                                                        precise float v15875 = max(mad(v15846, v15846, mad(v15845, v15845, (v15842 * v15842))), 1.17549435e-38f);
                                                                        precise float v15876 = rsqrt(v15875);
                                                                        precise float v15881 = (v15867 * v15830);
                                                                        precise float v15883 = mad(v15869, v15872, (-(v15865 * v15871)));
                                                                        precise float v15885 = mad(v15865, v15874, (-(v15868 * v15872)));
                                                                        precise float v15887 = (v15867 * v15827);
                                                                        precise float v15888 = (v15867 * v15824);
                                                                        precise float v15891 = max(mad(v15852, v15852, mad(v15825, v15825, (v15826 * v15826))), 1.17549435e-38f);
                                                                        precise float v15892 = rsqrt(v15891);
                                                                        precise float v15894 = mad(v15868, v15871, (-(v15869 * v15874)));
                                                                        precise float v15898 = mad(v15887, v15865, (-(v15881 * v15869)));
                                                                        precise float v15902 = mad(v15881, v15868, (-(v15888 * v15865)));
                                                                        precise float v15906 = (v15892 * v15852);
                                                                        precise float v15907 = (v15892 * v15826);
                                                                        precise float v15908 = max(mad(v15894, v15894, mad(v15885, v15885, (v15883 * v15883))), 1.17549435e-38f);
                                                                        precise float v15909 = rsqrt(v15908);
                                                                        precise float v15910 = (v15892 * v15825);
                                                                        precise float v15912 = mad(v15888, v15869, (-(v15887 * v15868)));
                                                                        precise float v15920 = (v15909 * v15885);
                                                                        precise float v15922 = mad(v15910, v15881, (-(v15906 * v15887)));
                                                                        precise float v15924 = mad(v15906, v15888, (-(v15907 * v15881)));
                                                                        precise float v15926 = max(mad(v15912, v15912, mad(v15902, v15902, (v15898 * v15898))), 1.17549435e-38f);
                                                                        precise float v15927 = rsqrt(v15926);
                                                                        precise float v15931 = mad(v15907, v15872, (-(v15906 * v15874)));
                                                                        precise float v15933 = mad(v15906, v15871, (-(v15910 * v15872)));
                                                                        precise float v15936 = mad(v15907, v15887, (-(v15910 * v15888)));
                                                                        precise float v15938 = (v15909 * v15883);
                                                                        precise float v15940 = (v15927 * v15898);
                                                                        precise float v15942 = mad(v15910, v15874, (-(v15907 * v15871)));
                                                                        precise float v15944 = (v15927 * v15902);
                                                                        precise float v15948 = max(mad(v15936, v15936, mad(v15924, v15924, (v15922 * v15922))), 1.17549435e-38f);
                                                                        precise float v15949 = rsqrt(v15948);
                                                                        precise float v15950 = (v15909 * v15894);
                                                                        precise float v15952 = (v15927 * v15912);
                                                                        uint v15955 = select(v15787, (v15864 ^ 0x80000000u), v15864);
                                                                        precise float v15956 = max(mad(v15942, v15942, mad(v15931, v15931, (v15933 * v15933))), 1.17549435e-38f);
                                                                        precise float v15957 = rsqrt(v15956);
                                                                        precise float v15958 = mad((v15876 * v15846), v15479, mad((v15876 * v15845), v15475, ((v15876 * v15842) * v15477)));
                                                                        uint v15959 = asuint(v15958);
                                                                        precise float v15960 = mad(v15950, v15952, mad(v15920, v15944, (v15938 * v15940)));
                                                                        precise float v15961 = (v15949 * v15922);
                                                                        precise float v15962 = (v15949 * v15924);
                                                                        precise float v15963 = (v15949 * v15936);
                                                                        uint v15965 = select(v15822, (v15959 ^ 0x80000000u), v15959);
                                                                        precise float v15966 = abs(v15960);
                                                                        precise float v15970 = (v15957 * v15933);
                                                                        precise float v15971 = (v15957 * v15931);
                                                                        precise float v15974 = (v15957 * v15942);
                                                                        precise float v15977 = mad(mad(mad(-0.00436013239f, v15966, 0.0194674674f), v15966, -0.0451302677f), v15966, 0.087973088f);
                                                                        precise float v15978 = mad(v15952, v15963, mad(v15944, v15962, (v15940 * v15961)));
                                                                        precise float v15979 = sqrt((1.0f - v15966));
                                                                        precise float v15983 = abs(v15978);
                                                                        precise float v15986 = mad(v15963, v15974, mad(v15962, v15971, (v15961 * v15970)));
                                                                        precise float v15987 = mad(v15974, v15950, mad(v15971, v15920, (v15970 * v15938)));
                                                                        precise float v15988 = mad(mad(v15977, v15966, -0.214532927f), v15966, 1.57079637f);
                                                                        precise float v15991 = (f16tof32(v15858.w) * v15457);
                                                                        precise float v15992 = abs(v15986);
                                                                        precise float v15994 = abs(v15987);
                                                                        precise float v15997 = mad(mad(mad(-0.00436013239f, v15983, 0.0194674674f), v15983, -0.0451302677f), v15983, 0.087973088f);
                                                                        precise float v16005 = mad(mad(mad(-0.00436013239f, v15992, 0.0194674674f), v15992, -0.0451302677f), v15992, 0.087973088f);
                                                                        precise float v16006 = sqrt((1.0f - v15983));
                                                                        precise float v16007 = mad(mad(v15997, v15983, -0.214532927f), v15983, 1.57079637f);
                                                                        precise float v16008 = mad(mad(mad(-0.00436013239f, v15994, 0.0194674674f), v15994, -0.0451302677f), v15994, 0.087973088f);
                                                                        precise float v16010 = sqrt((1.0f - v15992));
                                                                        precise float v16014 = mad(mad(v16005, v15992, -0.214532927f), v15992, 1.57079637f);
                                                                        precise float v16018 = sqrt((1.0f - v15994));
                                                                        precise float v16026 = select((-0.0f > v15960), (v15988 * v15979), mad((-v15988), v15979, 3.14159274f));
                                                                        precise float v16029 = mad(mad(v16008, v15994, -0.214532927f), v15994, 1.57079637f);
                                                                        precise float v16035 = saturate(mad(asfloat(v15955), f16tof32(v15860.w), f16tof32((v15860.w >> 16u))));
                                                                        precise float v16041 = saturate(mad(asfloat(v15965), f16tof32(v15424.z), f16tof32((v15424.z >> 16u))));
                                                                        precise float v16042 = select((-0.0f > v15978), (v16007 * v16006), mad((-v16007), v16006, 3.14159274f));
                                                                        precise float v16051 = select((-0.0f > v15986), (v16014 * v16010), mad((-v16014), v16010, 3.14159274f));
                                                                        precise float v16054 = (((v15582.x * v15553) * saturate(mad(v15457, v15586, v15576.x))) * mad(-2.0f, v16035, 3.0f));
                                                                        precise float v16055 = ((saturate(mad((-v15991), v15991, 1.0f)) * v16035) * v16041);
                                                                        precise float v16057 = select((-0.0f > v15987), (v16029 * v16018), mad((-v16029), v16018, 3.14159274f));
                                                                        precise float v16060 = max(0.0f, ((((-6.28318548f + v16026) + v16042) + v16051) + v16057));
                                                                        v16064 = v16060;
                                                                        v16065 = (((v16054 * mad(v16041, -2.0f, 3.0f)) * (v16055 * v16055)) * v16060);
                                                                    } else {
                                                                        v16064 = v15479;
                                                                        v16065 = 0.0f;
                                                                    }
                                                                    v16067 = v16064;
                                                                    v16068 = v16065;
                                                                } else {
                                                                    float4 v15704 = records0.Load<float4>(v15409);
                                                                    precise float v15710 = (v15449 * v15463);
                                                                    precise float v15711 = (v15449 * v15462);
                                                                    precise float v15712 = (v15449 * v15464);
                                                                    precise float v15716 = mad(-0.5f, v15449, -0.0f);
                                                                    precise float v15717 = mad(v15463, v15716, v15704.y);
                                                                    precise float v15718 = mad(v15462, v15716, v15704.x);
                                                                    precise float v15719 = mad(v15464, v15716, v15704.z);
                                                                    precise float v15728 = mad((v15249 - v15719), v15712, mad((v15248 - v15718), v15711, ((v15250 - v15717) * v15710)));
                                                                    precise float v15729 = (v15728 * (1.0f / mad(v15712, v15712, mad(v15711, v15711, (v15710 * v15710)))));
                                                                    precise float v15731 = select((v15728 == 0.0f), 0.0f, v15729);
                                                                    precise float v15732 = saturate(v15731);
                                                                    precise float v15733 = mad(v15732, v15710, (v15717 - v15250));
                                                                    precise float v15735 = mad(v15732, v15711, (v15718 - v15248));
                                                                    precise float v15737 = mad(v15732, v15712, (v15719 - v15249));
                                                                    precise float v15739 = mad(v15737, v15737, mad(v15735, v15735, (v15733 * v15733)));
                                                                    precise float v15741 = (v15739 * f16tof32(asuint(v15704.w)));
                                                                    precise float v15747 = saturate(mad((-v15741), v15741, 1.0f));
                                                                    precise float v15753 = select((v15570 == 0.0f), 0.0f, (v15570 * (1.0f / (v15739 + v15355))));
                                                                    v15756 = (((v15747 * v15747) * v15553) * saturate(mad(v15586, v15739, v15576.x)));
                                                                    v15757 = v15753;
                                                                    v15758 = (v15582.x * v15757);
                                                                    v16067 = v15758;
                                                                    v16068 = (v15758 * v15756);
                                                                }
                                                            } else {
                                                                uint v15683 = records0.Load(min(((v15407 + 12u) + v15359), 0x7fffffc0u));
                                                                precise float v15690 = select((v15570 == 0.0f), 0.0f, ((1.0f / (v15457 + v15355)) * v15570));
                                                                precise float v15691 = (v15582.x * v15690);
                                                                precise float v15693 = (f16tof32(v15683) * v15457);
                                                                precise float v15696 = saturate(mad((-v15693), v15693, 1.0f));
                                                                precise float v15700 = (v15691 * (((v15696 * v15696) * v15553) * saturate(mad(v15457, v15586, v15576.x))));
                                                                v16067 = v15691;
                                                                v16068 = v15700;
                                                            }
                                                        } else {
                                                            uint4 v15588 = records0.Load4(v15409);
                                                            uint4 v15590 = records0.Load4(v15416);
                                                            precise float v15596 = mad(v15462, v15573, (-v15433));
                                                            precise float v15599 = mad(v15464, v15573, (-v15437));
                                                            precise float v15602 = (f16tof32(v15588.w) * v15457);
                                                            precise float v15604 = mad(v15463, v15573, (-v15432));
                                                            precise float v15607 = saturate(mad((-v15602), v15602, 1.0f));
                                                            uint2 v15618 = records0.Load2(min(((v15407 + 64u) + v15359), 0x7fffffc0u));
                                                            precise float v15624 = mad((-v15464), (v15461 * v15437), mad(v15462, (-(v15461 * v15433)), (-(v15463 * (v15461 * v15432)))));
                                                            precise float v15630 = saturate(mad(saturate(v15624), f16tof32(v15590.w), f16tof32((v15590.w >> 16u))));
                                                            precise float v15631 = (v15630 * v15630);
                                                            precise float v15632 = (-v15630);
                                                            precise float v15639 = f16tof32((v15618.y >> 16u));
                                                            precise float v15643 = ((((v15607 * v15607) * v15553) * saturate(mad(v15457, v15586, v15576.x))) * v15630);
                                                            precise float v15644 = (0.00392156886f * float((v15618.x >> 24u)));
                                                            precise float v15645 = mad((v15631 * v15631), mad(v15632, v15630, mad(v15632, v15630, 3.0f)), mad(v15630, v15632, v15630));
                                                            precise float v15649 = mad(v15644, v15463, v15432);
                                                            precise float v15650 = mad(v15644, v15462, v15433);
                                                            precise float v15651 = mad(v15644, v15464, v15437);
                                                            precise float v15658 = saturate((max(0.0f, ((-v15573) - f16tof32((v15585 >> 16u)))) * f16tof32(v15585)));
                                                            precise float v15664 = ((v15570 + v15355) + mad(v15651, v15651, mad(v15650, v15650, (v15649 * v15649))));
                                                            precise float v15665 = mad(((v15658 * v15658) * (f16tof32(v15618.y) - v15639)), mad(v15658, -2.0f, 3.0f), v15639);
                                                            precise float v15667 = (v15665 * sqrt(mad(v15599, v15599, mad(v15596, v15596, (v15604 * v15604)))));
                                                            precise float v15668 = saturate(v15667);
                                                            precise float v15673 = select((v15570 == 0.0f), 0.0f, (v15570 * (1.0f / v15664)));
                                                            precise float v15676 = ((v15643 * v15645) * mad((-(v15668 * v15668)), mad(v15668, -2.0f, 3.0f), 1.0f));
                                                            v15756 = v15676;
                                                            v15757 = v15673;
                                                            v15758 = (v15582.x * v15757);
                                                            v16067 = v15758;
                                                            v16068 = (v15758 * v15756);
                                                        }
                                                        float4 v16074 = records3.Load<float4>((((v15417.x & 511u) << 4u) + ((biasWords.x >> 22u) & 12u)));
                                                        v16083 = v16067;
                                                        v16084 = v16068;
                                                        v16085 = (v16074.z * v16074.w);
                                                        v16086 = (v16074.y * v16074.w);
                                                        v16087 = (v16074.x * v16074.w);
                                                    } else {
                                                        v16083 = v15479;
                                                        v16084 = 0.0f;
                                                        v16085 = 0.0f;
                                                        v16086 = 0.0f;
                                                        v16087 = 0.0f;
                                                    }
                                                    bool v16088 = (0.0f < v16084);
                                                    precise float v16089 = (0.0795774683f * v16084);
                                                    precise float v16091 = select(v16088, mad(v16089, v16087, v15396), v15396);
                                                    precise float v16093 = select(v16088, mad(v16089, v16086, v15394), v15394);
                                                    precise float v16095 = select(v16088, mad(v16089, v16085, v15395), v15395);
                                                    v16097 = v16093;
                                                    v16098 = v16095;
                                                    v16099 = v16091;
                                                    v16100 = v16083;
                                                } else {
                                                    v16097 = v15394;
                                                    v16098 = v15395;
                                                    v16099 = v15396;
                                                    v16100 = v15398;
                                                }
                                                if (v15397 == v15401) {
                                                    break;
                                                }
                                                uint v16104 = (v15393 + 1u);
                                                if (v16104 < 4096u) {
                                                    uint next15397 = (v15401 ^ v15397);
                                                    v15393 = v16104;
                                                    v15394 = v16097;
                                                    v15395 = v16098;
                                                    v15396 = v16099;
                                                    v15397 = next15397;
                                                    v15398 = v16100;
                                                    continue;
                                                }
                                                return;
                                            }
                                            v16109 = v16097;
                                            v16110 = v16098;
                                            v16111 = v16099;
                                            v16112 = v16100;
                                        }
                                        uint v16113 = (v15364 + 1u);
                                        if (v16113 == 8u) {
                                            break;
                                        }
                                        v15364 = v16113;
                                        v15365 = v16109;
                                        v15366 = v16110;
                                        v15367 = v16111;
                                        v15368 = v16112;
                                    }
                                    v16119 = v16109;
                                    v16120 = v16110;
                                    v16121 = v16111;
                                    v16122 = v15387;
                                    v16123 = v16112;
                                }
                            }
                            precise float v16124 = min(150.0f, v15041);
                            precise float v16136 = select((v15252 == 0.0f), 0.0f, (v15252 * (1.0f / v15253)));
                            precise float v16137 = exp2(((-1.44269502f * v15253) * v16124));
                            precise float v16140 = select((v15255 == 0.0f), 0.0f, (v15255 * (1.0f / v15256)));
                            precise float v16142 = exp2(((-1.44269502f * v15256) * v16124));
                            precise float v16145 = select((v15258 == 0.0f), 0.0f, (v15258 * (1.0f / v15259)));
                            precise float v16147 = exp2(((-1.44269502f * v15259) * v16124));
                            precise float v16150 = saturate((1.0f - v16137));
                            precise float v16155 = ((v16136 * v16121) * v16150);
                            precise float v16157 = saturate((1.0f - v16147));
                            precise float v16158 = ((v16140 * v16119) * saturate((1.0f - v16142)));
                            precise float v16159 = ((v16145 * v16120) * v16157);
                            precise float v16184, v16185;
                            uint v16186;
                            if (or(v12877, v15026)) {
                                v16184 = v16137;
                                v16185 = v16142;
                                v16186 = asuint(v16147);
                            } else {
                                precise float v16163 = mad(-1.32249999f, mad(v750, v776, 1.0f), 1.0f);
                                precise float v16169 = select((0.0f <= v16163), mad(-1.14999998f, v750, (mad(-1.14999998f, v750, sqrt(v16163)) * -1.0f)), 0.0f);
                                precise float v16173 = select(and((abs(v16169) > 0.0f), v1702), 1.0f, 0.0f);
                                bool v16175 = (v16173 == 0.0f);
                                precise float v16176 = select(v16175, 0.0f, (v16173 * v16137));
                                precise float v16178 = select(v16175, 0.0f, (v16173 * v16142));
                                precise float v16180 = select(v16175, 0.0f, (v16173 * v16147));
                                v16184 = v16176;
                                v16185 = v16178;
                                v16186 = asuint(v16180);
                            }
                            precise float v16187 = select(v681, -1.0f, 1.0f);
                            precise float v16190 = (1.0f - max(9.99999975e-05f, (v16187 * v776)));
                            precise float v16191 = (v16190 * v16190);
                            precise float v16194 = mad(((v16191 * v16191) * v16190), -0.980000019f, 0.980000019f);
                            precise float v16195 = select(v15036, v16194, v16187);
                            precise float v16197 = select(v15036, (v16194 * v16155), v16155);
                            precise float v16199 = select(v15036, (v16194 * v16158), v16158);
                            precise float v16201 = select(v15036, (v16194 * v16159), v16159);
                            v16203 = v16195;
                            v16204 = v16184;
                            v16205 = v16185;
                            v16206 = v16186;
                            v16207 = asuint(v16150);
                            v16208 = v16201;
                            v16209 = v16157;
                            v16210 = v16119;
                            v16211 = v16121;
                            v16212 = v16197;
                            v16213 = v16199;
                            v16214 = v16122;
                            v16215 = v16123;
                        } else {
                            v16203 = v378;
                            v16204 = 1.0f;
                            v16205 = 1.0f;
                            v16206 = 0x3f800000u;
                            v16207 = v15015;
                            v16208 = 0.0f;
                            v16209 = v12878;
                            v16210 = v12879;
                            v16211 = v12871;
                            v16212 = 0.0f;
                            v16213 = 0.0f;
                            v16214 = v15022;
                            v16215 = v15023;
                        }
                        precise float v16218 = asfloat(v16206);
                        precise float v16219 = mad(v16218, v15016, v16208);
                        precise float v16220 = asfloat(v15018);
                        precise float v16221 = mad(v16208, v16220, v15016);
                        precise float v16223 = asfloat(v15017);
                        precise float v16227 = (v16220 * asfloat(v12827));
                        precise float v16229 = (v15019 * asfloat(v12829));
                        precise float v16231 = (v16223 * asfloat(v12828));
                        precise float v16232 = select(v681, v16219, v16221);
                        precise float v16233 = mad(v16227, v16218, v16232);
                        precise float v16235 = select(v681, mad(v16205, v15021, v16213), mad(v16213, v15019, v15021));
                        precise float v16236 = mad(v16229, v16205, v16235);
                        precise float v16238 = select(v681, mad(v16204, v15020, v16212), mad(v16212, v16223, v15020));
                        uint v16240 = asuint(mad(v16231, v16204, v16238));
                        v16243 = v16240;
                        v16244 = v16236;
                        v16245 = v16233;
                        v16246 = v16203;
                        v16247 = v16229;
                        v16248 = v16204;
                        v16249 = v16205;
                        v16250 = v16206;
                        v16251 = v16207;
                        v16252 = v16227;
                        v16253 = v16231;
                        v16254 = v16209;
                        v16255 = v16210;
                        v16256 = v16219;
                        v16257 = asuint(v16221);
                        v16258 = v16211;
                        v16259 = v15017;
                        v16260 = asuint(v16233);
                        v16261 = v16240;
                        v16262 = asuint(v16236);
                        v16263 = v15018;
                        v16264 = v16214;
                        v16265 = v16215;
                    }
                    if ((updateFlags.y & 64u) == 0u) {
                        v16285 = v16243;
                        v16286 = v16244;
                        v16287 = v16245;
                        v16288 = v16246;
                        v16289 = v16247;
                        v16290 = v16248;
                        v16291 = v16249;
                        v16292 = v16250;
                        v16293 = v16251;
                        v16294 = v16252;
                        v16295 = v16253;
                        v16296 = v16254;
                        v16297 = v16255;
                        v16298 = v16256;
                        v16299 = v16257;
                        v16300 = v16258;
                        v16301 = v16259;
                        v16302 = v16260;
                        v16303 = v16261;
                        v16304 = v16262;
                        v16305 = v16263;
                        v16306 = v16264;
                        v16307 = v16265;
                    } else {
                        bool v16279 = or((abs(asfloat(v624)) > 0.0f), or((abs(asfloat(v625)) > 0.0f), (abs(asfloat(v626)) > 0.0f)));
                        uint v16280 = select(v16279, v626, v16261);
                        uint v16281 = select(v16279, v625, v16262);
                        uint v16282 = select(v16279, v624, v16260);
                        v16285 = v16243;
                        v16286 = v16244;
                        v16287 = v16245;
                        v16288 = v16246;
                        v16289 = v16247;
                        v16290 = v16248;
                        v16291 = v16249;
                        v16292 = v16250;
                        v16293 = v16251;
                        v16294 = v16252;
                        v16295 = v16253;
                        v16296 = v16254;
                        v16297 = v16255;
                        v16298 = v16256;
                        v16299 = v16257;
                        v16300 = v16258;
                        v16301 = v16259;
                        v16302 = v16282;
                        v16303 = v16280;
                        v16304 = v16281;
                        v16305 = v16263;
                        v16306 = v16264;
                        v16307 = v16265;
                    }
                } else {
                    v16285 = v529;
                    v16286 = v520;
                    v16287 = v514;
                    v16288 = v378;
                    v16289 = v717;
                    v16290 = v674;
                    v16291 = v505;
                    v16292 = v517;
                    v16293 = v510;
                    v16294 = v377;
                    v16295 = v375;
                    v16296 = v627;
                    v16297 = v628;
                    v16298 = v629;
                    v16299 = v670;
                    v16300 = v648;
                    v16301 = v630;
                    v16302 = v631;
                    v16303 = v632;
                    v16304 = v734;
                    v16305 = v719;
                    v16306 = 0u;
                    v16307 = v274;
                }
                uint v20777, v20778, v20779;
                if (v652) {
                    v20777 = v16302;
                    v20778 = v16303;
                    v20779 = v16304;
                } else {
                    precise float v16309 = (v16295 - v256.x);
                    precise float v16310 = (v16294 - v256.y);
                    precise float v16311 = asfloat(v16285);
                    bool v16312 = (0.0f > v16311);
                    float4 v16313 = constants0[145u];
                    float4 v16316 = constants0[62u];
                    precise float v16321 = records2.Load<float>((1820u + v251));
                    precise float v16323 = (v16313.z + v16290);
                    precise float v16324 = (v16323 * v16323);
                    precise float v16456, v16457;
                    uint v16458, v16459, v16460;
                    if (v16312) {
                        precise float v16327 = (-v16311);
                        precise float v16329 = max(0.0f, v16290);
                        precise float v16332 = select((v16329 == 0.0f), 0.0f, (v16329 * (1.0f / v16327)));
                        uint v16336 = (biasWords.x & 12u);
                        float2 v16338 = params1.Load<float2>((1772u + v16336));
                        float2 v16342 = params1.Load<float2>((1760u + v16336));
                        float4 v16348 = image32.SampleLevel(filter2, float2(mad(v16342.x, mad(v16332, v16287, v16309), v16338.x), mad(v16342.y, mad(v16332, v16286, v16310), v16338.y)), 0.0f);
                        float2 v16354 = records2.Load<float2>((600u + v251));
                        precise float v16362 = (v16310 - v16354.y);
                        precise float v16363 = (v16309 - v16354.x);
                        precise float v16368 = ((sqrt(mad(v16363, v16363, mad(v16362, v16362, v16324))) - v16313.z) - v16316.x);
                        precise float v16371 = (historyScale * v16348.x);
                        precise float v16372 = (historyScale * v16348.y);
                        precise float v16373 = (historyScale * v16348.z);
                        precise float v16450, v16451;
                        uint v16452, v16453, v16454;
                        if (0.0f < saturate((v16368 * v16316.z))) {
                            precise float v16378 = abs(v16287);
                            precise float v16379 = abs(v16286);
                            precise float v16380 = abs(v16311);
                            bool v16383 = and((v16380 >= v16378), (v16380 >= v16379));
                            bool v16384 = (v16379 >= v16378);
                            precise float v16385 = select(v16384, v16286, v16287);
                            precise float v16386 = select(v16383, v16311, v16385);
                            bool v16388 = (v16286 < 0.0f);
                            precise float v16389 = (-v16286);
                            precise float v16390 = select(v16388, v16327, v16311);
                            precise float v16391 = select(v16384, v16390, v16389);
                            precise float v16392 = select(v16383, v16389, v16391);
                            precise float v16394 = (1.0f / abs((v16386 * 2.0f)));
                            bool v16395 = (v16311 < 0.0f);
                            bool v16396 = (v16287 < 0.0f);
                            precise float v16398 = select(v16395, (-v16287), v16287);
                            precise float v16399 = select(v16396, v16311, v16327);
                            precise float v16400 = select(v16384, v16287, v16399);
                            precise float v16401 = select(v16383, v16398, v16400);
                            uint v16402 = select(v16395, 5u, 4u);
                            uint v16403 = select(v16388, 3u, 2u);
                            uint v16404 = select(v16396, 1u, 0u);
                            uint v16405 = select(v16384, v16403, v16404);
                            uint v16406 = select(v16383, v16402, v16405);
                            precise float v16411 = mad(((v16401 * v16394) + 1.5f), 2.0f, -3.0f);
                            precise float v16412 = mad(((v16392 * v16394) + 1.5f), 2.0f, -3.0f);
                            precise float v16413 = (-v16411);
                            precise float v16414 = (-v16412);
                            bool v16415 = (v16406 == 1u);
                            precise float v16416 = select(v16415, -1.0f, 1.0f);
                            bool v16417 = (v16406 == 2u);
                            bool v16418 = (v16406 == 3u);
                            bool v16420 = (v16406 == 4u);
                            precise float v16422 = select(or(v16420, or(v16418, v16417)), v16411, v16416);
                            bool v16423 = (v16406 == 5u);
                            precise float v16424 = select(v16423, v16413, v16422);
                            precise float v16425 = select(v16417, 1.0f, v16414);
                            precise float v16426 = select(v16418, -1.0f, v16425);
                            precise float v16427 = select(v16415, v16411, v16413);
                            precise float v16428 = select(v16417, v16412, v16427);
                            precise float v16429 = select(v16418, v16414, v16428);
                            precise float v16430 = select(v16420, 1.0f, v16429);
                            precise float v16431 = select(v16423, -1.0f, v16430);
                            float4 v16432 = cubeMap26.SampleLevel(filter2, float3(v16424, v16426, v16431), 0.0f);
                            float4 v16437 = cubeMap27.SampleLevel(filter2, float3(v16424, v16426, v16431), 0.0f);
                            v16450 = mad(v16437.x, v16371, (historyScale * v16432.x));
                            v16451 = mad(v16437.y, v16372, (historyScale * v16432.y));
                            v16452 = asuint(mad(v16437.z, v16373, (historyScale * v16432.z)));
                            v16453 = asuint(v16432.x);
                            v16454 = asuint(v16437.x);
                        } else {
                            v16450 = v16371;
                            v16451 = v16372;
                            v16452 = asuint(v16373);
                            v16453 = asuint(v16348.z);
                            v16454 = v16305;
                        }
                        v16456 = v16450;
                        v16457 = v16451;
                        v16458 = v16452;
                        v16459 = v16453;
                        v16460 = v16454;
                    } else {
                        v16456 = v16290;
                        v16457 = v16300;
                        v16458 = v16301;
                        v16459 = v16302;
                        v16460 = v16305;
                    }
                    precise float v16828, v16829, v16834;
                    uint v16830, v16831, v16832, v16833;
                    if (v16312) {
                        v16828 = v16456;
                        v16829 = v16457;
                        v16830 = v16458;
                        v16831 = v16459;
                        v16832 = v16460;
                        v16833 = v16306;
                        v16834 = v16307;
                    } else {
                        float2 v16466 = records2.Load<float2>((600u + v251));
                        precise float v16469 = (v16310 - v16466.y);
                        precise float v16470 = (v16309 - v16466.x);
                        precise float v16475 = ((sqrt(mad(v16470, v16470, mad(v16469, v16469, v16324))) - v16313.z) - v16316.x);
                        precise float v16476 = sqrt(mad(v16288, v16288, mad(v16295, v16295, (v16294 * v16294))));
                        precise float v16483 = select((0.0f >= saturate((v16475 * v16316.z))), saturate((0.0199999996f * (-100.0f + v16476))), 0.0f);
                        precise float v16707, v16709, v16711;
                        uint v16708, v16710;
                        if (0.0f < v16483) {
                            uint4 v16487 = asuint(constants0[173u]);
                            float4 v16489 = constants0[174u];
                            precise float v16491 = float(v16487.w);
                            uint v16492 = asuint(v16491);
                            precise float v16493 = (1.0f / v16491);
                            uint v16494 = asuint(v16493);
                            precise float v16496 = (v16489.x * mad(v16493, 0.5f, 1.0f));
                            precise float v16697, v16698, v16699, v16701;
                            uint v16700;
                            if (or((abs(v16294) > v16496), (abs(v16295) > v16496))) {
                                v16697 = 0.0f;
                                v16698 = 0.0f;
                                v16699 = 0.0f;
                                v16700 = v16306;
                                v16701 = v16307;
                            } else {
                                uint v16535;
                                if ((((v16492 >> 23u) & 255u) - 1u) <= 250u) {
                                    uint v16508 = ((v16492 & 0x007fffffu) | 0x00800000u);
                                    precise float v16517 = ((asfloat((v16494 & 0x7fffffffu)) * asfloat((v16492 & 0x7f800000u))) * 1.1920929e-07f);
                                    precise float v16520 = round((float(int((v16508 * ((v16494 & 0x007fffffu) | 0x00800000u)))) * v16517));
                                    uint v16522 = (v16494 - uint(int(v16520)));
                                    uint v16526 = ((v16508 * ((v16522 & 0x007fffffu) | 0x00800000u)) << 1u);
                                    uint v16529 = select((int(v16526) > int(v16508)), 1u, 0u);
                                    uint v16532 = select((int(v16526) < int((0u - v16508))), 1u, 0u);
                                    v16535 = ((v16522 - v16529) + v16532);
                                } else {
                                    v16535 = v16494;
                                }
                                precise float v16540 = (0.5f * v16291);
                                precise float v16541 = (1.0f / v16489.x);
                                precise float v16542 = asfloat(v16293);
                                precise float v16543 = asfloat(v16292);
                                precise float v16549 = (1.0f / ((abs(v16287) + v16311) + abs(v16286)));
                                uint v16550 = uint((4.29496678e+09f * asfloat(v16535)));
                                precise float v16553 = mad(v16491, mad(v16309, v16541, 1.0f), -0.5f);
                                precise float v16554 = mad(v16491, mad(v16310, v16541, 1.0f), -0.5f);
                                uint v16557 = uint(int(v16553));
                                uint v16558 = uint(int(v16554));
                                uint v16559 = highProduct(v16550, ((0u - v16487.w) * v16550));
                                precise float v16561 = frac(v16553);
                                precise float v16563 = select((v16561 >= 1.0f), 0.99999994f, v16561);
                                uint v16564 = (v16550 + v16559);
                                uint v16565 = (1u + v16557);
                                uint v16566 = highProduct(v16558, v16564);
                                uint v16568 = highProduct(v16557, v16564);
                                uint v16570 = (1u + v16558);
                                uint4 v16571 = asuint(constants0[177u]);
                                uint v16573 = highProduct(v16565, v16564);
                                uint v16575 = highProduct(v16570, v16564);
                                precise float v16579 = frac(v16554);
                                precise float v16581 = select((v16579 >= 1.0f), 0.99999994f, v16579);
                                uint v16584 = (v16558 - (v16566 * v16487.w));
                                uint v16585 = (v16557 - (v16568 * v16487.w));
                                uint v16588 = (v16565 - (v16573 * v16487.w));
                                uint v16594 = (v16570 - (v16575 * v16487.w));
                                uint v16595 = select((v16487.w <= v16584), (v16584 - v16487.w), v16584);
                                uint v16597 = select((v16487.w <= v16585), (v16585 - v16487.w), v16585);
                                precise float v16599 = float(v16571.x);
                                uint v16603 = select((v16487.w <= v16588), (v16588 - v16487.w), v16588);
                                uint v16610 = select((v16487.w <= v16595), (v16595 - v16487.w), v16595);
                                uint v16611 = select((v16487.w <= v16594), (v16594 - v16487.w), v16594);
                                precise float v16612 = (mad((v16540 * (v16542 - v16543)), v16549, 0.5f) * v16599);
                                uint v16613 = select((v16487.w <= v16597), (v16597 - v16487.w), v16597);
                                precise float v16614 = (-0.5f + v16599);
                                precise float v16615 = (mad((v16540 * (v16543 + v16542)), v16549, 0.5f) * v16599);
                                precise float v16618 = (1.0f / float((v16571.x * v16487.w)));
                                precise float v16622 = max(min(v16612, 0.5f), min(max(v16612, 0.5f), v16614));
                                precise float v16626 = max(min(v16615, 0.5f), min(max(v16615, 0.5f), v16614));
                                uint v16628 = select((v16487.w <= v16603), (v16603 - v16487.w), v16603);
                                precise float v16632 = mad(v16599, float(int(v16610)), v16622);
                                precise float v16634 = mad(v16599, float(int(v16613)), v16626);
                                uint v16635 = select((v16487.w <= v16611), (v16611 - v16487.w), v16611);
                                precise float v16638 = select((v16632 == 0.0f), 0.0f, (v16632 * v16618));
                                precise float v16639 = mad(v16599, float(int(v16628)), v16626);
                                precise float v16642 = select((v16634 == 0.0f), 0.0f, (v16634 * v16618));
                                precise float v16653 = select((v16639 == 0.0f), 0.0f, (v16639 * v16618));
                                precise float v16654 = mad(v16599, float(int(v16635)), v16622);
                                float4 v16655 = image19.SampleLevel(filter2, float2(v16642, v16638), 0.0f);
                                float4 v16659 = image19.SampleLevel(filter2, float2(v16653, v16638), 0.0f);
                                precise float v16663 = (1.0f - v16563);
                                precise float v16666 = select((v16654 == 0.0f), 0.0f, (v16654 * v16618));
                                float4 v16667 = image19.SampleLevel(filter2, float2(v16642, v16666), 0.0f);
                                float4 v16671 = image19.SampleLevel(filter2, float2(v16653, v16666), 0.0f);
                                precise float v16675 = (1.0f - v16581);
                                precise float v16676 = (v16675 * v16663);
                                precise float v16677 = (v16675 * v16563);
                                precise float v16681 = (v16663 * v16581);
                                precise float v16685 = (v16581 * v16563);
                                precise float v16689 = mad(v16671.z, v16685, mad(v16667.z, v16681, mad(v16659.z, v16677, (v16655.z * v16676))));
                                precise float v16690 = mad(v16671.y, v16685, mad(v16667.y, v16681, mad(v16659.y, v16677, (v16655.y * v16676))));
                                precise float v16691 = mad(v16671.x, v16685, mad(v16667.x, v16681, mad(v16659.x, v16677, (v16655.x * v16676))));
                                v16697 = (historyScale * v16689);
                                v16698 = (historyScale * v16691);
                                v16699 = (historyScale * v16690);
                                v16700 = asuint(v16581);
                                v16701 = v16677;
                            }
                            v16707 = (v16697 * v16483);
                            v16708 = asuint((v16699 * v16483));
                            v16709 = (v16698 * v16483);
                            v16710 = v16700;
                            v16711 = v16701;
                        } else {
                            v16707 = 0.0f;
                            v16708 = 0u;
                            v16709 = 0.0f;
                            v16710 = v16306;
                            v16711 = v16307;
                        }
                        precise float v16713 = asfloat(v16708);
                        precise float v16718 = select(and((0.0f == v16707), and((0.0f == v16713), (0.0f == v16709))), 0.0f, v16483);
                        precise float v16797, v16799;
                        uint v16798;
                        if (1.0f > v16718) {
                            precise float v16722 = abs(v16287);
                            precise float v16723 = abs(v16286);
                            precise float v16724 = abs(v16311);
                            bool v16727 = and((v16724 >= v16722), (v16724 >= v16723));
                            bool v16728 = (v16723 >= v16722);
                            precise float v16729 = select(v16728, v16286, v16287);
                            precise float v16730 = select(v16727, v16311, v16729);
                            bool v16732 = (v16286 < 0.0f);
                            precise float v16733 = (-v16286);
                            precise float v16734 = (-v16311);
                            precise float v16735 = select(v16732, v16734, v16311);
                            precise float v16736 = select(v16728, v16735, v16733);
                            precise float v16737 = select(v16727, v16733, v16736);
                            bool v16738 = (v16311 < 0.0f);
                            bool v16739 = (v16287 < 0.0f);
                            precise float v16741 = select(v16738, (-v16287), v16287);
                            precise float v16742 = select(v16739, v16311, v16734);
                            precise float v16743 = select(v16728, v16287, v16742);
                            precise float v16744 = select(v16727, v16741, v16743);
                            uint v16745 = select(v16738, 5u, 4u);
                            uint v16746 = select(v16732, 3u, 2u);
                            uint v16747 = select(v16739, 1u, 0u);
                            uint v16748 = select(v16728, v16746, v16747);
                            uint v16749 = select(v16727, v16745, v16748);
                            precise float v16751 = (1.0f / abs((v16730 * 2.0f)));
                            precise float v16763 = mad(((v16744 * v16751) + 1.5f), 2.0f, -3.0f);
                            precise float v16764 = mad(((v16737 * v16751) + 1.5f), 2.0f, -3.0f);
                            precise float v16765 = (-v16763);
                            precise float v16766 = (-v16764);
                            bool v16767 = (v16749 == 1u);
                            precise float v16768 = select(v16767, -1.0f, 1.0f);
                            bool v16769 = (v16749 == 2u);
                            bool v16770 = (v16749 == 3u);
                            bool v16772 = (v16749 == 4u);
                            precise float v16774 = select(or(v16772, or(v16770, v16769)), v16763, v16768);
                            bool v16775 = (v16749 == 5u);
                            precise float v16776 = select(v16775, v16765, v16774);
                            precise float v16777 = select(v16769, 1.0f, v16766);
                            precise float v16778 = select(v16770, -1.0f, v16777);
                            precise float v16779 = select(v16767, v16763, v16765);
                            precise float v16780 = select(v16769, v16764, v16779);
                            precise float v16781 = select(v16770, v16766, v16780);
                            precise float v16782 = select(v16772, 1.0f, v16781);
                            precise float v16783 = select(v16775, -1.0f, v16782);
                            float4 v16784 = cubeMap33.SampleLevel(filter2, float3(v16776, v16778, v16783), 0.0f);
                            precise float v16788 = (1.0f - v16718);
                            v16797 = mad(historyScale, (v16784.z * v16788), v16707);
                            v16798 = asuint(mad(historyScale, (v16784.y * v16788), v16713));
                            v16799 = mad(historyScale, (v16784.x * v16788), v16709);
                        } else {
                            v16797 = v16707;
                            v16798 = v16708;
                            v16799 = v16709;
                        }
                        precise float v16802 = records2.Load<float>((1824u + v251));
                        precise float v16805 = records2.Load<float>((1832u + v251));
                        precise float v16807 = (1.0f / v16802);
                        uint v16808 = asuint(v16807);
                        uint v16809 = (0x7fffffffu & v16808);
                        uint v16811 = select(isinf(v16807), v16809, v16808);
                        precise float v16815 = select((v16476 == 0.0f), 0.0f, (asfloat(v16811) * v16476));
                        precise float v16817 = mad(saturate(v16815), (1.0f - v16321), v16321);
                        v16828 = (v16805 * (v16817 * v16799));
                        v16829 = (v16805 * (v16817 * asfloat(v16798)));
                        v16830 = asuint((v16805 * (v16817 * v16797)));
                        v16831 = v16798;
                        v16832 = v16809;
                        v16833 = v16710;
                        v16834 = v16711;
                    }
                    precise float v20223, v20224;
                    uint v20225, v20226, v20227;
                    if ((v733 & 0x00400020u) == 0u) {
                        v20223 = v16828;
                        v20224 = v16829;
                        v20225 = v16830;
                        v20226 = v16831;
                        v20227 = v16832;
                    } else {
                        bool v16841 = (0.0f < v16311);
                        precise float v16843 = (v16313.w + v16313.w);
                        precise float v16845 = ((v256.z + asfloat(v16299)) - v16288);
                        precise float v16848 = select(or(v16841, v16312), (1.0f / v16311), 0.0f);
                        precise float v16851 = select((v16845 == 0.0f), 0.0f, (v16845 * v16848));
                        precise float v16852 = max(9.99999975e-05f, v16851);
                        precise float v18813, v18814, v18815, v18816, v18817, v18818;
                        precise float v18819;
                        if ((v733 & 32u) == 0u) {
                            v18813 = 1.0f;
                            v18814 = 0.0f;
                            v18815 = 1.0f;
                            v18816 = 1.0f;
                            v18817 = 0.0f;
                            v18818 = 0.0f;
                            v18819 = v16834;
                        } else {
                            float4 v16858 = constants0[183u];
                            precise float v16863 = mad(sqrt(mad(v16288, v16288, mad(v16295, v16295, (v16294 * v16294)))), v16858.z, v16858.w);
                            precise float v16867 = (saturate(v16863) * saturate(mad(v16843, v16858.x, v16858.y)));
                            precise float v18792, v18793, v18794, v18795, v18796, v18797;
                            precise float v18798;
                            if (or((0.0f == v16867), and(v16312, v681))) {
                                v18792 = 1.0f;
                                v18793 = 0.0f;
                                v18794 = 1.0f;
                                v18795 = 1.0f;
                                v18796 = 0.0f;
                                v18797 = 0.0f;
                                v18798 = v16834;
                            } else {
                                bool v16872 = select(v16312, false, v681);
                                precise float v16873 = select(v16872, v16843, 1.0f);
                                precise float v16876 = select(v16872, mad(v16852, v16311, v16288), asfloat(v16833));
                                precise float v16878 = select(v16872, mad(v16852, v16286, v16294), v16294);
                                precise float v16880 = select(v16872, mad(v16852, v16287, v16295), v16295);
                                precise float v16881 = select(v16312, v16852, v16843);
                                precise float v16882 = select(v681, v16873, v16881);
                                precise float v16883 = select(v681, v16876, v16288);
                                precise float v16885 = (v16316.x + v16313.z);
                                precise float v16887 = mad(v16311, v16311, mad(v16287, v16287, (v16286 * v16286)));
                                precise float v16888 = (4.0f * v16887);
                                bool v16889 = (0.0f == v16887);
                                float2 v16891 = records2.Load<float2>((600u + v251));
                                precise float v16894 = (v16310 - v16891.y);
                                precise float v16895 = (v16309 - v16891.x);
                                precise float v16898 = mad(v16895, v16895, mad(v16894, v16894, v16324));
                                precise float v16904 = (mad(v16323, v16311, mad(v16895, v16287, (v16894 * v16286))) * 2.0f);
                                precise float v16908 = mad(v16904, v16904, (-(v16888 * mad((-v16885), v16885, v16898))));
                                bool v16913 = or((0.0f > v16908), v16889);
                                precise float v16914 = sqrt(v16908);
                                precise float v16916 = (1.0f / (v16887 + v16887));
                                precise float v16918 = ((-v16904) - v16914);
                                precise float v16919 = (v16914 - v16904);
                                precise float v16922 = select((v16918 == 0.0f), 0.0f, (v16918 * v16916));
                                precise float v16923 = select(v16913, -1.0f, v16922);
                                precise float v16926 = select((v16919 == 0.0f), 0.0f, (v16919 * v16916));
                                precise float v16927 = select(v16913, -1.0f, v16926);
                                bool v16928 = (0.0f < saturate((((sqrt(v16898) - v16313.z) - v16316.x) * v16316.z)));
                                precise float v16929 = min(v16923, v16927);
                                precise float v16932 = select((0.0f > v16929), v16843, v16929);
                                precise float v16934 = select(v16928, v16882, max(v16923, v16927));
                                precise float v16935 = min(v16934, v16882);
                                precise float v16936 = select(v16928, min(v16932, v16882), 0.0f);
                                if (!(v16936 < v16935)) {
                                    v18792 = 1.0f;
                                    v18793 = 0.0f;
                                    v18794 = 1.0f;
                                    v18795 = 1.0f;
                                    v18796 = 0.0f;
                                    v18797 = 0.0f;
                                    v18798 = v16834;
                                } else {
                                    precise float v16939 = (v16878 - v256.y);
                                    precise float v16940 = (v16880 - v256.x);
                                    precise float v16941 = (v16883 - v256.z);
                                    precise float v16942 = (v16316.y + v16313.z);
                                    precise float v16943 = (v16939 - v16891.y);
                                    precise float v16944 = (v16940 - v16891.x);
                                    precise float v16945 = (v16313.z + v16941);
                                    precise float v16952 = (mad(v16945, v16311, mad(v16944, v16287, (v16943 * v16286))) * 2.0f);
                                    precise float v16954 = mad((-v16942), v16942, mad(v16945, v16945, mad(v16944, v16944, (v16943 * v16943))));
                                    precise float v16957 = mad(v16952, v16952, (-(v16888 * v16954)));
                                    bool v16959 = or((0.0f > v16957), v16889);
                                    precise float v16960 = sqrt(v16957);
                                    precise float v16962 = ((-v16952) - v16960);
                                    precise float v16963 = (v16960 - v16952);
                                    precise float v16966 = select((v16962 == 0.0f), 0.0f, (v16962 * v16916));
                                    precise float v16967 = select(v16959, -1.0f, v16966);
                                    precise float v16970 = select((v16963 == 0.0f), 0.0f, (v16963 * v16916));
                                    precise float v16971 = select(v16959, -1.0f, v16970);
                                    float4 v16972 = constants2[2u];
                                    precise float v16978 = mad(0.00100000005f, v16939, (-v16972.z));
                                    precise float v16982 = mad(0.00100000005f, v16940, (-v16972.y));
                                    precise float v16984 = (v16972.x + mad(0.00100000005f, v16941, (-v16972.w)));
                                    precise float v16990 = (mad(v16984, v16311, mad(v16982, v16287, (v16978 * v16286))) * 2.0f);
                                    precise float v16992 = mad((-v16972.x), v16972.x, mad(v16984, v16984, mad(v16982, v16982, (v16978 * v16978))));
                                    precise float v16995 = mad(v16990, v16990, (-(v16888 * v16992)));
                                    bool v16997 = or((0.0f > v16995), v16889);
                                    precise float v16998 = sqrt(v16995);
                                    precise float v17000 = ((-v16990) - v16998);
                                    precise float v17001 = (v16998 - v16990);
                                    precise float v17004 = select((v17000 == 0.0f), 0.0f, (v17000 * v16916));
                                    precise float v17005 = select(v16997, -1.0f, v17004);
                                    precise float v17008 = select((v17001 == 0.0f), 0.0f, (v17001 * v16916));
                                    precise float v17009 = select(v16997, -1.0f, v17008);
                                    precise float v17010 = (1000.0f * v17005);
                                    precise float v17012 = (1000.0f * v17009);
                                    bool v17015 = and((0.0f < v17012), (0.0f < v17010));
                                    precise float v17031;
                                    uint v17032;
                                    if (v17015) {
                                        precise float v17023 = params4.Load<float>((56u + ((biasWords.x >> 6u) & 12u)));
                                        bool v17025 = (v17023 < v16935);
                                        precise float v17028 = select(v17025, min(min(v16935, v17010), v17012), v17009);
                                        uint v17029 = select(v17025, 0u, 1u);
                                        v17031 = v17028;
                                        v17032 = v17029;
                                    } else {
                                        v17031 = v17009;
                                        v17032 = asuint(v17010);
                                    }
                                    uint v17033 = select(v17015, v17032, 1u);
                                    precise float v17040 = select(or((0.0f < v16967), (0.0f < v16971)), min(v16935, max(v16967, v16971)), 0.0f);
                                    precise float v17041 = select((0u != v17033), v17040, v17031);
                                    precise float v17043 = rsqrt(max(v16887, 1.17549435e-38f));
                                    float4 v17045 = constants0[73u];
                                    float4 v17049 = constants0[128u];
                                    float4 v17051 = constants2[11u];
                                    float4 v17055 = constants2[12u];
                                    float4 v17057 = constants2[14u];
                                    precise float v17061 = min(v17049.z, v17041);
                                    precise float v17062 = (v17061 - v16936);
                                    precise float v17069 = max(9.99999997e-07f, (v17062 * (1.0f / max(1.0f, round((0.00499999989f * v17062))))));
                                    precise float v17070 = min(v17069, max(0.00999999978f, v17062));
                                    precise float v17072 = min(mad(0.5f, v17070, v16936), v17061);
                                    precise float v17073 = mad(v17072, v16286, v16939);
                                    precise float v17074 = mad(v17072, v16287, v16940);
                                    precise float v17075 = mad(v17072, v16311, v16941);
                                    precise float v17076 = (v17073 - v16891.y);
                                    precise float v17077 = (v17074 - v16891.x);
                                    precise float v17078 = (v16313.z + v17075);
                                    precise float v17084 = saturate((v17057.x * v16936));
                                    precise float v17089 = sqrt(mad(v17078, v17078, mad(v17077, v17077, (v17076 * v17076))));
                                    precise float v17090 = mad(v17045.z, (v17043 * v16311), mad(v17045.x, (v17043 * v16287), (v17045.y * (v17043 * v16286))));
                                    precise float v17091 = (v17051.w * (v17051.z - v17084));
                                    precise float v17093 = min(max(v17090, -1.0f), 1.0f);
                                    precise float v17094 = (v17089 - v16313.z);
                                    precise float v17097 = (v17051.z * v17084);
                                    precise float v17101 = select((v17097 == 0.0f), 0.0f, (v17097 * (1.0f / (v17091 + v17084))));
                                    precise float v17105 = (1.0f - v17051.z);
                                    precise float v17108 = mad(((-1.0f + v17084) * v17105), (1.0f / ((1.00000095f - v17084) - v17091)), 1.0f);
                                    precise float v17109 = select((v17051.z > v17084), v17101, v17108);
                                    precise float v17117 = exp2((log2(saturate((0.000250000012f * v17094))) * 0.5f));
                                    precise float v17118 = (v17051.y + -1.0f);
                                    uint v17122 = (biasWords.x & 12u);
                                    precise float v17124 = params1.Load<float>((1756u + v17122));
                                    float4 v17126 = image16.SampleLevel(filter2, float2(v17117, 0.375f), 0.0f);
                                    float4 v17130 = image16.SampleLevel(filter2, float2(v17117, 0.125f), 0.0f);
                                    float4 v17134 = image16.SampleLevel(filter2, float2(v17117, 0.625f), 0.0f);
                                    float4 v17138 = constants0[72u];
                                    precise float v17142 = (v17055.y - v17055.x);
                                    precise float v17144 = (mad(v17142, saturate(mad(v17089, v17057.y, v17057.z)), v17055.x) * mad(v17118, saturate(v17109), 1.0f));
                                    precise float v17145 = (v17126.z * v17144);
                                    precise float v17146 = (v17126.y * v17144);
                                    precise float v17147 = (v17126.x * v17144);
                                    precise float v17150 = max(max(v17147, v17146), v17145);
                                    precise float v17151 = (v17134.z * v17144);
                                    precise float v17152 = (v17134.y * v17144);
                                    precise float v17153 = (v17134.x * v17144);
                                    precise float v17209, v17210, v17211, v17212, v17213, v17214;
                                    precise float v17215, v17216;
                                    if (!(v17124 > v17075)) {
                                        v17209 = v17153;
                                        v17210 = v17151;
                                        v17211 = v17152;
                                        v17212 = 0.0f;
                                        v17213 = 0.0f;
                                        v17214 = 1.0f;
                                        v17215 = 0.0f;
                                        v17216 = 0.0f;
                                    } else {
                                        float4 v17159 = constants0[33u];
                                        float4 v17162 = constants0[34u];
                                        float4 v17169 = constants0[167u];
                                        float4 v17171 = constants0[179u];
                                        float4 v17173 = image22.SampleLevel(filter0, float2(mad(v17159.x, v17074, v17162.x), mad((-v17159.y), v17073, (1.0f - v17162.y))), 0.0f);
                                        precise float v17179 = (v17173.x - v17075);
                                        precise float v17182 = select((v17179 == 0.0f), 0.0f, (v17179 * (1.0f / (1.00000001e-07f + v17169.w))));
                                        precise float v17185 = (saturate(v17182) * v17173.z);
                                        precise float v17187 = select((v17075 < (v17173.y - v17171.x)), 0.0f, 1.0f);
                                        if (!(0.0f < v17185)) {
                                            v17209 = v17153;
                                            v17210 = v17151;
                                            v17211 = v17152;
                                            v17212 = 0.0f;
                                            v17213 = 0.0f;
                                            v17214 = v17187;
                                            v17215 = 0.0f;
                                            v17216 = 0.0f;
                                        } else {
                                            float4 v17190 = constants0[51u];
                                            float4 v17194 = constants0[57u];
                                            precise float v17198 = (v17190.x * v17185);
                                            precise float v17199 = (v17190.y * v17185);
                                            precise float v17200 = (v17190.z * v17185);
                                            v17209 = mad(v17194.x, v17185, v17153);
                                            v17210 = mad(v17194.z, v17185, v17151);
                                            v17211 = mad(v17194.y, v17185, v17152);
                                            v17212 = v17198;
                                            v17213 = v17199;
                                            v17214 = v17187;
                                            v17215 = v17200;
                                            v17216 = max(max(v17198, v17199), v17200);
                                        }
                                    }
                                    precise float v17217 = (1.0f / v16316.x);
                                    precise float v17218 = (-v17094);
                                    precise float v17221 = select((v17218 == 0.0f), 0.0f, (v17218 * v17217));
                                    precise float v17223 = saturate((v17221 + 1.0f));
                                    float4 v17224 = constants0[50u];
                                    float4 v17228 = constants0[132u];
                                    float4 v17231 = constants0[63u];
                                    float4 v17233 = constants0[66u];
                                    float4 v17237 = constants0[67u];
                                    float4 v17241 = constants0[56u];
                                    precise float v17252 = saturate(mad((-(v17094 - v17237.x)), v17237.y, 1.0f));
                                    float4 v17253 = image24.SampleLevel(filter6, float2(mad(mad(v17228.z, v17223, v17074), v17231.x, 0.5f), mad(mad(v17228.w, v17223, v17073), v17231.x, 0.5f)), 0.0f);
                                    precise float v17258 = saturate(mad((-(v17094 - v17233.x)), v17233.y, 1.0f));
                                    precise float v17264 = mad(v17237.z, ((v17252 * v17252) * v17252), (v17233.z * ((v17258 * v17258) * v17258)));
                                    precise float v17276 = (max(max((v17224.x * v17264), (v17224.y * v17264)), (v17224.z * v17264)) + v17216);
                                    precise float v17295;
                                    if (abs(v17253.x) > 0.0f) {
                                        float4 v17284 = constants0[131u];
                                        float4 v17286 = constants0[169u];
                                        precise float v17290 = mad(-20.0f, (saturate(((v17094 - v16316.x) * v16316.z)) - (-0.0500000007f + v17284.w)), 1.0f);
                                        v17295 = (v17286.w * (saturate(v17290) * v17253.x));
                                    } else {
                                        v17295 = 0.0f;
                                    }
                                    precise float v17296 = (v256.x + v17074);
                                    precise float v17297 = (v256.y + v17073);
                                    precise float v17298 = (v256.z + v17075);
                                    uint v17300 = select(v742, (v740 << 4u), 0u);
                                    float2 v17302 = asfloat(rawView(min(v744, 0x000f423fu)).Load2((v17300 + 23072u)));
                                    float4 v17305 = constants0[52u];
                                    float4 v17309 = constants0[58u];
                                    precise float v17313 = (v17302.y * 0.5f);
                                    precise float v17317 = mad(v17309.z, v17295, mad(v17241.z, v17264, v17210));
                                    precise float v17318 = (1.0f / v17313);
                                    precise float v17319 = mad(v17309.y, v17295, mad(v17241.y, v17264, v17211));
                                    precise float v17320 = mad(v17309.x, v17295, mad(v17241.x, v17264, v17209));
                                    precise float v17323 = mad(v17305.z, v17295, mad(v17224.z, v17264, v17215));
                                    precise float v17324 = mad(v17305.y, v17295, mad(v17224.y, v17264, v17213));
                                    precise float v17325 = mad(v17305.x, v17295, mad(v17224.x, v17264, v17212));
                                    precise float v17326 = (v17276 + max(max((v17305.x * v17295), (v17305.y * v17295)), (v17305.z * v17295)));
                                    precise float v17329 = select((v17297 == 0.0f), 0.0f, (v17297 * v17318));
                                    precise float v17332 = select((v17296 == 0.0f), 0.0f, (v17296 * v17318));
                                    precise float v17335 = select((v17298 == 0.0f), 0.0f, (v17298 * v17318));
                                    precise float v17336 = (v17326 + v17150);
                                    precise float v17337 = mad(v17138.y, v17326, (v17138.x * v17150));
                                    precise float v17339 = saturate(mad(v17329, 0.5f, 0.5f));
                                    precise float v17341 = saturate(mad(v17332, 0.5f, 0.5f));
                                    precise float v17343 = saturate(mad(v17335, 0.5f, 0.5f));
                                    precise float v17662, v17663, v17664, v17665, v17666, v17667;
                                    precise float v17668, v17669, v17670, v17671, v17672, v17673;
                                    precise float v17674;
                                    if (and((0.0f < v17343), and((0.0f < v17341), (0.0f < v17339)))) {
                                        if (and((1.0f > v17343), and((1.0f > v17339), (1.0f > v17341)))) {
                                            precise float v17361 = (v17302.x + -1.0f);
                                            uint v17376 = 0u;
                                            precise float v17377 = v17320;
                                            precise float v17378 = v17317;
                                            precise float v17379 = v17319;
                                            precise float v17380 = v17145;
                                            precise float v17381 = v17146;
                                            precise float v17382 = v17147;
                                            precise float v17383 = v17325;
                                            precise float v17384 = v17324;
                                            precise float v17385 = v17323;
                                            precise float v17386 = v17337;
                                            precise float v17387 = v17336;
                                            precise float v17388 = 0.0f;
                                            precise float v17389 = v17336;
                                            precise float v17645, v17646, v17647, v17648, v17649, v17650;
                                            precise float v17651, v17652, v17653, v17654, v17655, v17656;
                                            precise float v17657;
                                            [loop] while (true) {
                                                uint4 v17391 = volume9.Load(int4(uint(min(v17361, float(uint((v17302.x * v17341))))), uint(min(v17361, float(uint((v17302.x * v17339))))), (v17376 + uint((min(v17361, float(uint((v17302.x * v17343)))) * 2.0f))), 0u));
                                                uint v17393 = WaveActiveBitOr(v17391.x);
                                                if (v17393 == 0u) {
                                                    v17645 = v17377;
                                                    v17646 = v17378;
                                                    v17647 = v17379;
                                                    v17648 = v17380;
                                                    v17649 = v17381;
                                                    v17650 = v17382;
                                                    v17651 = v17383;
                                                    v17652 = v17384;
                                                    v17653 = v17385;
                                                    v17654 = v17386;
                                                    v17655 = v17387;
                                                    v17656 = v17388;
                                                    v17657 = v17389;
                                                } else {
                                                    uint v17398 = 0u;
                                                    precise float v17399 = v17377;
                                                    precise float v17400 = v17378;
                                                    precise float v17401 = v17379;
                                                    precise float v17402 = v17380;
                                                    precise float v17403 = v17381;
                                                    precise float v17404 = v17382;
                                                    precise float v17405 = v17383;
                                                    precise float v17406 = v17384;
                                                    precise float v17407 = v17385;
                                                    precise float v17408 = v17386;
                                                    precise float v17409 = v17387;
                                                    precise float v17410 = v17388;
                                                    precise float v17411 = v17389;
                                                    uint v17412 = v17393;
                                                    precise float v17615, v17616, v17617, v17618, v17619, v17620;
                                                    precise float v17629, v17630, v17631, v17633, v17634, v17635;
                                                    precise float v17638;
                                                    [loop] while (true) {
                                                        uint v17413 = uint(firstbitlow(v17412));
                                                        uint v17414 = (v17413 + (v17376 << 5u));
                                                        uint v17416 = (v17414 * 9u);
                                                        float4 v17419 = values7[min(((v17414 << 1u) | 1u), 0x07ffffffu)];
                                                        uint v17424 = ((v17416 + 1443u) << 4u);
                                                        uint v17426 = (v17300 + v17424);
                                                        ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                        precise float3 origin = volumeRow3(volume, v17426);
                                                        uint v17441 = volume.Load(min((v17300 + (v17424 + 28u)), 0x7fffffc0u));
                                                        uint v17443 = ((v17416 + 1448u) << 4u);
                                                        uint v17444 = (v17300 + v17443);
                                                        precise float3 axisX = volumeRow3(volume, v17444);
                                                        precise float3 axisY = volumeRow3(volume, v17444 + 16u);
                                                        precise float3 axisZ = volumeRow3(volume, v17444 + 32u);
                                                        precise float4 shape = volumeRow4(volume, v17444 + 48u);
                                                        precise float v17506 = (v17296 - origin.x);
                                                        precise float v17507 = (v17297 - origin.y);
                                                        precise float v17508 = (v17298 - origin.z);
                                                        precise float v17520 = mad(axisZ.z, v17508, mad(axisY.z, v17507, (axisX.z * v17506)));
                                                        precise float v17521 = mad(axisZ.y, v17508, mad(axisY.y, v17507, (axisX.y * v17506)));
                                                        precise float v17522 = mad(axisZ.x, v17508, mad(axisY.x, v17507, (axisX.x * v17506)));
                                                        uint v17523 = (1u << (v17413 & 31u));
                                                        precise float v17527 = mad((-shape.z), v17521, mad(shape.y, v17520, 1.0f));
                                                        precise float v17530 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                        precise float v17535 = (sqrt(mad((4.0f * v17521), v17530, (v17527 * v17527))) - v17527);
                                                        precise float v17538 = select((v17535 == 0.0f), 0.0f, (v17535 * (1.0f / (v17530 + v17530))));
                                                        precise float v17544 = select((v17520 == 0.0f), 0.0f, (v17520 * (1.0f / mad(v17538, shape.z, 1.0f))));
                                                        precise float v17549 = select((v17522 == 0.0f), 0.0f, (v17522 * (1.0f / mad(shape.x, v17544, mad(v17538, shape.w, 1.0f)))));
                                                        precise float v17568, v17569, v17570;
                                                        if (((v17441 >> 2u) & 1u) != 1u) {
                                                            precise float v17566 = select((1.0f > sqrt(mad(v17549, v17549, mad(v17544, v17544, (v17538 * v17538))))), 1.0f, 0.0f);
                                                            v17568 = v17566;
                                                            v17569 = v17566;
                                                            v17570 = v17566;
                                                        } else {
                                                            precise float v17553 = select((abs(v17549) < 1.0f), 1.0f, 0.0f);
                                                            precise float v17556 = select((abs(v17538) < 1.0f), 1.0f, 0.0f);
                                                            precise float v17559 = select((abs(v17544) < 1.0f), 1.0f, 0.0f);
                                                            v17568 = v17559;
                                                            v17569 = v17556;
                                                            v17570 = v17553;
                                                        }
                                                        uint v17579 = rawView(min(v744, 0x000f423fu)).Load(min(((v17300 + ((v17416 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                        precise float v17585 = ((((0.00392156886f * v17570) * v17569) * v17568) * float((v17579 & 255u)));
                                                        precise float v17586 = (v17585 * v17419.y);
                                                        precise float v17588 = (v17585 * v17419.x);
                                                        precise float v17589 = (v17585 * v17419.z);
                                                        precise float v17621, v17622, v17623, v17624, v17625, v17626;
                                                        if ((v17441 & 3u) == 0u) {
                                                            v17615 = v17402;
                                                            v17616 = v17403;
                                                            v17617 = v17404;
                                                            v17618 = v17405;
                                                            v17619 = v17406;
                                                            v17620 = v17407;
                                                            v17621 = v17588;
                                                            v17622 = v17589;
                                                            v17623 = v17586;
                                                            v17624 = 0.0f;
                                                            v17625 = 0.0f;
                                                            v17626 = 0.0f;
                                                        } else {
                                                            precise float v17593 = (1.0f - v17585);
                                                            precise float v17603 = (-v17585);
                                                            v17615 = (v17593 * v17402);
                                                            v17616 = (v17593 * v17403);
                                                            v17617 = (v17593 * v17404);
                                                            v17618 = mad(v17603, v17405, v17405);
                                                            v17619 = mad(v17603, v17406, v17406);
                                                            v17620 = mad(v17603, v17407, v17407);
                                                            v17621 = ((v17588 - v17399) * v17585);
                                                            v17622 = ((v17589 - v17400) * v17585);
                                                            v17623 = ((v17586 - v17401) * v17585);
                                                            v17624 = ((0.0f - v17411) * v17585);
                                                            v17625 = ((0.0f - v17408) * v17585);
                                                            v17626 = ((0.0f - v17409) * v17585);
                                                        }
                                                        v17629 = (v17411 + v17624);
                                                        v17630 = (v17408 + v17625);
                                                        v17631 = (v17400 + v17622);
                                                        v17633 = (v17401 + v17623);
                                                        v17634 = (v17399 + v17621);
                                                        v17635 = (v17626 + v17409);
                                                        precise float v17637 = mad((0.0322580636f * (-1.0f + v17410)), float(((v17441 >> 8u) & 31u)), (1.0f - v17410));
                                                        v17638 = mad(v17637, v17585, v17410);
                                                        if (v17412 == v17523) {
                                                            break;
                                                        }
                                                        uint v17640 = (v17398 + 1u);
                                                        if (v17640 < 4096u) {
                                                            uint next17412 = (v17523 ^ v17412);
                                                            v17398 = v17640;
                                                            v17399 = v17634;
                                                            v17400 = v17631;
                                                            v17401 = v17633;
                                                            v17402 = v17615;
                                                            v17403 = v17616;
                                                            v17404 = v17617;
                                                            v17405 = v17618;
                                                            v17406 = v17619;
                                                            v17407 = v17620;
                                                            v17408 = v17630;
                                                            v17409 = v17635;
                                                            v17410 = v17638;
                                                            v17411 = v17629;
                                                            v17412 = next17412;
                                                            continue;
                                                        }
                                                        return;
                                                    }
                                                    v17645 = v17634;
                                                    v17646 = v17631;
                                                    v17647 = v17633;
                                                    v17648 = v17615;
                                                    v17649 = v17616;
                                                    v17650 = v17617;
                                                    v17651 = v17618;
                                                    v17652 = v17619;
                                                    v17653 = v17620;
                                                    v17654 = v17630;
                                                    v17655 = v17635;
                                                    v17656 = v17638;
                                                    v17657 = v17629;
                                                }
                                                uint v17658 = (v17376 + 1u);
                                                if (v17658 == 2u) {
                                                    break;
                                                }
                                                v17376 = v17658;
                                                v17377 = v17645;
                                                v17378 = v17646;
                                                v17379 = v17647;
                                                v17380 = v17648;
                                                v17381 = v17649;
                                                v17382 = v17650;
                                                v17383 = v17651;
                                                v17384 = v17652;
                                                v17385 = v17653;
                                                v17386 = v17654;
                                                v17387 = v17655;
                                                v17388 = v17656;
                                                v17389 = v17657;
                                            }
                                            v17662 = v17645;
                                            v17663 = v17646;
                                            v17664 = v17647;
                                            v17665 = v17648;
                                            v17666 = v17649;
                                            v17667 = v17650;
                                            v17668 = v17651;
                                            v17669 = v17652;
                                            v17670 = v17653;
                                            v17671 = v17654;
                                            v17672 = v17655;
                                            v17673 = v17656;
                                            v17674 = v17657;
                                        } else {
                                            v17662 = v17320;
                                            v17663 = v17317;
                                            v17664 = v17319;
                                            v17665 = v17145;
                                            v17666 = v17146;
                                            v17667 = v17147;
                                            v17668 = v17325;
                                            v17669 = v17324;
                                            v17670 = v17323;
                                            v17671 = v17337;
                                            v17672 = v17336;
                                            v17673 = 0.0f;
                                            v17674 = v17336;
                                        }
                                    } else {
                                        v17662 = v17320;
                                        v17663 = v17317;
                                        v17664 = v17319;
                                        v17665 = v17145;
                                        v17666 = v17146;
                                        v17667 = v17147;
                                        v17668 = v17325;
                                        v17669 = v17324;
                                        v17670 = v17323;
                                        v17671 = v17337;
                                        v17672 = v17336;
                                        v17673 = 0.0f;
                                        v17674 = v17336;
                                    }
                                    bool v17675 = (0.0f < v17672);
                                    precise float v17676 = (1.0f / v17672);
                                    precise float v17679 = select((v17671 == 0.0f), 0.0f, (v17676 * v17671));
                                    precise float v17682 = select((v17674 == 0.0f), 0.0f, (v17676 * v17674));
                                    precise float v17683 = select(v17675, v17679, v17671);
                                    precise float v17911, v17912, v17913;
                                    if (!(0.0f == v17673)) {
                                        v17911 = 0.0f;
                                        v17912 = 0.0f;
                                        v17913 = 0.0f;
                                    } else {
                                        float4 v17686 = constants1[33u];
                                        float4 v17691 = constants1[34u];
                                        float4 v17696 = constants1[35u];
                                        precise float v17709 = mad(v17696.z, v17298, mad(v17696.y, v17297, (v17696.x * v17296)));
                                        precise float v17710 = (v17686.w + mad(v17686.z, v17298, mad(v17686.y, v17297, (v17686.x * v17296))));
                                        precise float v17711 = (v17691.w + mad(v17691.z, v17298, mad(v17691.y, v17297, (v17691.x * v17296))));
                                        precise float v17713 = mad(v17710, 2.0f, -1.0f);
                                        precise float v17715 = mad(v17711, 2.0f, -1.0f);
                                        bool v17723 = or((abs(v17715) > 1.0f), (abs(v17713) > 1.0f));
                                        precise float v17724 = select(v17723, 0.0f, v17710);
                                        precise float v17725 = select(v17723, 1.0f, v17711);
                                        precise float v17726 = select(v17723, 0.0f, v17713);
                                        precise float v17727 = select(v17723, 0.0f, v17709);
                                        precise float v17741, v17742, v17743, v17744;
                                        if (v17723) {
                                            v17741 = v17725;
                                            v17742 = v17724;
                                            v17743 = v17726;
                                            v17744 = v17727;
                                        } else {
                                            float4 v17729 = image20.SampleLevel(filter2, float2(v17710, v17711), 1.0f);
                                            precise float v17735 = max(asfloat((0x7fffffffu & asuint(v17713))), asfloat((0x7fffffffu & asuint(v17715))));
                                            v17741 = saturate((10.0f * (-0.899999976f + v17735)));
                                            v17742 = v17729.x;
                                            v17743 = v17729.y;
                                            v17744 = v17729.z;
                                        }
                                        float3 v17751 = records2.Load<float3>((1996u + v251));
                                        precise float v17762 = mad(v17751.z, v17296, v17751.x);
                                        precise float v17763 = mad(v17751.z, v17297, v17751.y);
                                        float4 v17764 = layers23.SampleLevel(filter2, float3(v17762, v17763, 0.0f), 0.0f);
                                        float4 v17768 = layers13.SampleLevel(filter2, float3(v17762, v17763, 0.0f), 0.0f);
                                        float4 v17774 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v17075)))), 0.0f);
                                        float4 v17780 = constants0[134u];
                                        float4 v17782 = constants0[148u];
                                        uint4 v17784 = asuint(constants1[3u]);
                                        float4 v17786 = constants0[162u];
                                        float4 v17788 = constants0[161u];
                                        precise float v17791 = saturate((v17780.w * v17075));
                                        float4 v17793 = constants0[68u];
                                        float4 v17796 = constants0[69u];
                                        precise float v17802 = select(isinf(-2.0f), 2.0f, -2.0f);
                                        precise float v17804 = saturate((mad(v17782.z, max(max(v17668, v17669), v17670), -1.0f) * v17802));
                                        precise float v17809 = (v17804 * v17683);
                                        precise float v17812 = (-1.44269502f * min(v17744, max(0.0f, mad(v17743, (v17696.w + v17709), (-v17742)))));
                                        precise float v17817 = mad((-v17809), v17809, 1.0f);
                                        precise float v17820 = saturate((exp2(v17812) + v17793.y));
                                        precise float v17821 = (1.5f * log2(mad((-(v17093 + v17093)), v17809, mad(v17809, v17809, 1.0f))));
                                        precise float v17824 = params1.Load<float>((1224u + v17122));
                                        precise float v17829 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                        precise float v17832 = mad((v17793.z - v17820), v17741, v17820);
                                        precise float v17836 = select((v17817 == 0.0f), 0.0f, (v17817 * (1.0f / exp2(v17821))));
                                        precise float v17837 = (0.0795774683f * v17836);
                                        precise float v17842 = (v17832 * v17214);
                                        precise float v17855 = mad((historyScale * (0.886227548f * (v17764.z - v17768.z))), v17791, (historyScale * (0.886227548f * v17768.z)));
                                        precise float v17857 = mad((historyScale * (0.886227548f * (v17764.y - v17768.y))), v17791, (historyScale * (0.886227548f * v17768.y)));
                                        precise float v17858 = mad((historyScale * (0.886227548f * (v17764.x - v17768.x))), v17791, (historyScale * (0.886227548f * v17768.x)));
                                        precise float v17862 = saturate((1.33333337f * (-0.25f + v17832)));
                                        precise float v17863 = (v17788.z * v17214);
                                        precise float v17867 = select(v17675, v17682, 1.0f);
                                        precise float v17871 = ((v17130.x * v17144) * v17862);
                                        precise float v17872 = ((v17130.y * v17144) * v17862);
                                        precise float v17873 = ((v17130.z * v17144) * v17862);
                                        precise float v17875 = ((v17858 * v17867) * v17863);
                                        precise float v17876 = ((v17857 * v17867) * v17863);
                                        precise float v17878 = ((v17855 * v17867) * v17863);
                                        precise float v17901 = mad(mad((v17829 * ((v17796.x * v17842) * v17774.x)), v17837, v17875), v17668, ((v17786.w * v17667) * v17875));
                                        precise float v17902 = mad(mad((v17829 * ((v17796.y * v17842) * v17774.y)), v17837, v17876), v17669, ((v17786.w * v17666) * v17876));
                                        precise float v17904 = mad(mad((v17829 * ((v17796.z * v17842) * v17774.z)), v17837, v17878), v17670, ((v17786.w * v17665) * v17878));
                                        precise float v17905 = select(and((v17784.w == 0u), v17675), v17682, 1.0f);
                                        precise float v17906 = mad((max(min(v17871, 0.0f), min(max(v17871, 0.0f), v17824)) * v17214), v17905, v17901);
                                        precise float v17907 = mad((max(min(v17872, 0.0f), min(max(v17872, 0.0f), v17824)) * v17214), v17905, v17902);
                                        precise float v17908 = mad((max(min(v17873, 0.0f), min(max(v17873, 0.0f), v17824)) * v17214), v17905, v17904);
                                        v17911 = v17908;
                                        v17912 = v17907;
                                        v17913 = v17906;
                                    }
                                    precise float v17914 = (-1.44269502f * v17070);
                                    precise float v17922 = exp2((v17914 * v17662));
                                    precise float v17923 = exp2((v17914 * v17664));
                                    precise float v17924 = exp2((v17914 * v17663));
                                    precise float v17933 = (-200.0f + (v16935 - v16936));
                                    precise float v17935 = (((1.0f - v17924) * v17911) * (1.0f / max(9.99999997e-07f, v17663)));
                                    precise float v17936 = (((1.0f - v17922) * v17913) * (1.0f / max(9.99999997e-07f, v17662)));
                                    precise float v17937 = (((1.0f - v17923) * v17912) * (1.0f / max(9.99999997e-07f, v17664)));
                                    precise float v17938 = (200.0f + v16936);
                                    precise float v18773, v18774, v18775, v18776, v18777, v18778;
                                    precise float v18779;
                                    if (!(0.0f < v17933)) {
                                        v18773 = v17924;
                                        v18774 = v17923;
                                        v18775 = v17922;
                                        v18776 = v17935;
                                        v18777 = v17937;
                                        v18778 = v17936;
                                        v18779 = v17313;
                                    } else {
                                        precise float v17943 = min(v17933, max(0.00999999978f, (v17061 - v17938)));
                                        precise float v17946 = saturate((v17057.x * v17938));
                                        precise float v17947 = min(mad(0.5f, v17943, v17938), v17061);
                                        precise float v17948 = mad(v17947, v16286, v16939);
                                        precise float v17949 = mad(v17947, v16287, v16940);
                                        precise float v17950 = mad(v17947, v16311, v16941);
                                        precise float v17951 = (v17948 - v16891.y);
                                        precise float v17952 = (v17949 - v16891.x);
                                        precise float v17953 = (v16313.z + v17950);
                                        precise float v17957 = sqrt(mad(v17953, v17953, mad(v17952, v17952, (v17951 * v17951))));
                                        precise float v17959 = (v17051.w * (v17051.z - v17946));
                                        precise float v17960 = (v17957 - v16313.z);
                                        precise float v17963 = (v17051.z * v17946);
                                        precise float v17967 = select((v17963 == 0.0f), 0.0f, (v17963 * (1.0f / (v17959 + v17946))));
                                        precise float v17973 = mad(((-1.0f + v17946) * v17105), (1.0f / ((1.00000095f - v17946) - v17959)), 1.0f);
                                        precise float v17974 = select((v17051.z > v17946), v17967, v17973);
                                        precise float v17983 = exp2((log2(saturate((0.000250000012f * v17960))) * 0.5f));
                                        float4 v17985 = image16.SampleLevel(filter2, float2(v17983, 0.375f), 0.0f);
                                        float4 v17989 = image16.SampleLevel(filter2, float2(v17983, 0.125f), 0.0f);
                                        float4 v17993 = image16.SampleLevel(filter2, float2(v17983, 0.625f), 0.0f);
                                        precise float v17997 = (mad(v17142, saturate(mad(v17957, v17057.y, v17057.z)), v17055.x) * mad(v17118, saturate(v17974), 1.0f));
                                        precise float v17998 = (v17985.z * v17997);
                                        precise float v17999 = (v17985.y * v17997);
                                        precise float v18000 = (v17985.x * v17997);
                                        precise float v18001 = (v17993.z * v17997);
                                        precise float v18002 = (v17993.y * v17997);
                                        precise float v18004 = max(max(v18000, v17999), v17998);
                                        precise float v18005 = (v17993.x * v17997);
                                        precise float v18062, v18063, v18064, v18065, v18066, v18067;
                                        precise float v18068, v18069;
                                        if (!(v17124 > v17950)) {
                                            v18062 = v18001;
                                            v18063 = v18002;
                                            v18064 = v18005;
                                            v18065 = 0.0f;
                                            v18066 = 0.0f;
                                            v18067 = 0.0f;
                                            v18068 = 1.0f;
                                            v18069 = 0.0f;
                                        } else {
                                            float4 v18012 = constants0[33u];
                                            float4 v18015 = constants0[34u];
                                            float4 v18022 = constants0[167u];
                                            float4 v18024 = constants0[179u];
                                            float4 v18026 = image22.SampleLevel(filter0, float2(mad(v18012.x, v17949, v18015.x), mad((-v18012.y), v17948, (1.0f - v18015.y))), 0.0f);
                                            precise float v18032 = (v18026.x - v17950);
                                            precise float v18036 = select((v18032 == 0.0f), 0.0f, (v18032 * (1.0f / (1.00000001e-07f + v18022.w))));
                                            precise float v18039 = (saturate(v18036) * v18026.z);
                                            precise float v18040 = select((v17950 < (v18026.y - v18024.x)), 0.0f, 1.0f);
                                            if (!(0.0f < v18039)) {
                                                v18062 = v18001;
                                                v18063 = v18002;
                                                v18064 = v18005;
                                                v18065 = 0.0f;
                                                v18066 = 0.0f;
                                                v18067 = 0.0f;
                                                v18068 = v18040;
                                                v18069 = 0.0f;
                                            } else {
                                                float4 v18043 = constants0[51u];
                                                float4 v18047 = constants0[57u];
                                                precise float v18051 = (v18043.x * v18039);
                                                precise float v18052 = (v18043.y * v18039);
                                                precise float v18053 = (v18043.z * v18039);
                                                v18062 = mad(v18047.z, v18039, v18001);
                                                v18063 = mad(v18047.y, v18039, v18002);
                                                v18064 = mad(v18047.x, v18039, v18005);
                                                v18065 = v18051;
                                                v18066 = v18052;
                                                v18067 = v18053;
                                                v18068 = v18040;
                                                v18069 = max(max(v18051, v18052), v18053);
                                            }
                                        }
                                        precise float v18070 = (-v17960);
                                        precise float v18073 = select((v18070 == 0.0f), 0.0f, (v18070 * v17217));
                                        precise float v18075 = saturate((v18073 + 1.0f));
                                        float4 v18080 = image24.SampleLevel(filter6, float2(mad(mad(v17228.z, v18075, v17949), v17231.x, 0.5f), mad(mad(v17228.w, v18075, v17948), v17231.x, 0.5f)), 0.0f);
                                        precise float v18086 = saturate(mad((-(v17960 - v17233.x)), v17233.y, 1.0f));
                                        precise float v18089 = saturate(mad((-(v17960 - v17237.x)), v17237.y, 1.0f));
                                        precise float v18095 = mad(v17237.z, ((v18089 * v18089) * v18089), (v17233.z * ((v18086 * v18086) * v18086)));
                                        precise float v18107 = (max(max((v17224.x * v18095), (v17224.y * v18095)), (v17224.z * v18095)) + v18069);
                                        precise float v18126;
                                        if (abs(v18080.x) > 0.0f) {
                                            float4 v18115 = constants0[131u];
                                            float4 v18117 = constants0[169u];
                                            precise float v18121 = mad(-20.0f, (saturate(((v17960 - v16316.x) * v16316.z)) - (-0.0500000007f + v18115.w)), 1.0f);
                                            v18126 = (v18117.w * (saturate(v18121) * v18080.x));
                                        } else {
                                            v18126 = 0.0f;
                                        }
                                        precise float v18130 = (v256.x + v17949);
                                        precise float v18131 = (v256.y + v17948);
                                        precise float v18132 = (v256.z + v17950);
                                        precise float v18133 = mad(v17309.z, v18126, mad(v17241.z, v18095, v18062));
                                        precise float v18136 = mad(v17309.y, v18126, mad(v17241.y, v18095, v18063));
                                        precise float v18139 = select((v18131 == 0.0f), 0.0f, (v18131 * v17318));
                                        precise float v18142 = select((v18130 == 0.0f), 0.0f, (v18130 * v17318));
                                        precise float v18145 = select((v18132 == 0.0f), 0.0f, (v18132 * v17318));
                                        precise float v18146 = (v18107 + max(max((v17305.x * v18126), (v17305.y * v18126)), (v17305.z * v18126)));
                                        precise float v18147 = mad(v17309.x, v18126, mad(v17241.x, v18095, v18064));
                                        precise float v18149 = saturate(mad(v18139, 0.5f, 0.5f));
                                        precise float v18151 = saturate(mad(v18142, 0.5f, 0.5f));
                                        precise float v18153 = saturate(mad(v18145, 0.5f, 0.5f));
                                        precise float v18154 = (v18146 + v18004);
                                        precise float v18158 = mad(v17305.z, v18126, mad(v17224.z, v18095, v18067));
                                        precise float v18159 = mad(v17305.y, v18126, mad(v17224.y, v18095, v18066));
                                        precise float v18160 = mad(v17305.x, v18126, mad(v17224.x, v18095, v18065));
                                        precise float v18161 = mad(v17138.y, v18146, (v17138.x * v18004));
                                        precise float v18477, v18478, v18479, v18480, v18481, v18482;
                                        precise float v18483, v18484, v18485, v18486, v18487, v18488;
                                        precise float v18489;
                                        if (and((0.0f < v18153), and((0.0f < v18151), (0.0f < v18149)))) {
                                            if (and((1.0f > v18153), and((1.0f > v18149), (1.0f > v18151)))) {
                                                precise float v18176 = (v17302.x + -1.0f);
                                                uint v18191 = 0u;
                                                precise float v18192 = v18133;
                                                precise float v18193 = v18136;
                                                precise float v18194 = v18147;
                                                precise float v18195 = v18160;
                                                precise float v18196 = v18159;
                                                precise float v18197 = v18158;
                                                precise float v18198 = v17998;
                                                precise float v18199 = v17999;
                                                precise float v18200 = v18000;
                                                precise float v18201 = v18161;
                                                precise float v18202 = v18154;
                                                precise float v18203 = 0.0f;
                                                precise float v18204 = v18154;
                                                precise float v18460, v18461, v18462, v18463, v18464, v18465;
                                                precise float v18466, v18467, v18468, v18469, v18470, v18471;
                                                precise float v18472;
                                                [loop] while (true) {
                                                    uint4 v18206 = volume9.Load(int4(uint(min(v18176, float(uint((v17302.x * v18151))))), uint(min(v18176, float(uint((v17302.x * v18149))))), (v18191 + uint((min(v18176, float(uint((v17302.x * v18153)))) * 2.0f))), 0u));
                                                    uint v18208 = WaveActiveBitOr(v18206.x);
                                                    if (v18208 == 0u) {
                                                        v18460 = v18192;
                                                        v18461 = v18193;
                                                        v18462 = v18194;
                                                        v18463 = v18195;
                                                        v18464 = v18196;
                                                        v18465 = v18197;
                                                        v18466 = v18198;
                                                        v18467 = v18199;
                                                        v18468 = v18200;
                                                        v18469 = v18201;
                                                        v18470 = v18202;
                                                        v18471 = v18203;
                                                        v18472 = v18204;
                                                    } else {
                                                        uint v18213 = 0u;
                                                        precise float v18214 = v18192;
                                                        precise float v18215 = v18193;
                                                        precise float v18216 = v18194;
                                                        precise float v18217 = v18195;
                                                        precise float v18218 = v18196;
                                                        precise float v18219 = v18197;
                                                        precise float v18220 = v18198;
                                                        precise float v18221 = v18199;
                                                        precise float v18222 = v18200;
                                                        precise float v18223 = v18201;
                                                        precise float v18224 = v18202;
                                                        precise float v18225 = v18203;
                                                        precise float v18226 = v18204;
                                                        uint v18227 = v18208;
                                                        precise float v18430, v18431, v18432, v18433, v18434, v18435;
                                                        precise float v18444, v18445, v18446, v18448, v18449, v18450;
                                                        precise float v18453;
                                                        [loop] while (true) {
                                                            uint v18228 = uint(firstbitlow(v18227));
                                                            uint v18229 = (v18228 + (v18191 << 5u));
                                                            uint v18231 = (v18229 * 9u);
                                                            float4 v18234 = values7[min(((v18229 << 1u) | 1u), 0x07ffffffu)];
                                                            uint v18239 = ((v18231 + 1443u) << 4u);
                                                            uint v18240 = (v17300 + v18239);
                                                            ByteAddressBuffer volume = rawView(min(v744, 0x000f423fu));
                                                            precise float3 origin = volumeRow3(volume, v18240);
                                                            uint v18255 = volume.Load(min((v17300 + (v18239 + 28u)), 0x7fffffc0u));
                                                            uint v18258 = ((v18231 + 1448u) << 4u);
                                                            uint v18259 = (v17300 + v18258);
                                                            precise float3 axisX = volumeRow3(volume, v18259);
                                                            precise float3 axisY = volumeRow3(volume, v18259 + 16u);
                                                            precise float3 axisZ = volumeRow3(volume, v18259 + 32u);
                                                            precise float4 shape = volumeRow4(volume, v18259 + 48u);
                                                            precise float v18321 = (v18130 - origin.x);
                                                            precise float v18322 = (v18131 - origin.y);
                                                            precise float v18323 = (v18132 - origin.z);
                                                            precise float v18334 = mad(axisZ.z, v18323, mad(axisY.z, v18322, (axisX.z * v18321)));
                                                            precise float v18335 = mad(axisZ.y, v18323, mad(axisY.y, v18322, (axisX.y * v18321)));
                                                            uint v18337 = (1u << (v18228 & 31u));
                                                            precise float v18338 = mad(axisZ.x, v18323, mad(axisY.x, v18322, (axisX.x * v18321)));
                                                            precise float v18342 = mad((-shape.z), v18335, mad(shape.y, v18334, 1.0f));
                                                            precise float v18345 = select(or((shape.z < 0.0f), (shape.z > 0.0f)), shape.z, 9.99999975e-05f);
                                                            precise float v18350 = (sqrt(mad((4.0f * v18335), v18345, (v18342 * v18342))) - v18342);
                                                            precise float v18353 = select((v18350 == 0.0f), 0.0f, (v18350 * (1.0f / (v18345 + v18345))));
                                                            precise float v18359 = select((v18334 == 0.0f), 0.0f, (v18334 * (1.0f / mad(v18353, shape.z, 1.0f))));
                                                            precise float v18364 = select((v18338 == 0.0f), 0.0f, (v18338 * (1.0f / mad(shape.x, v18359, mad(v18353, shape.w, 1.0f)))));
                                                            precise float v18383, v18384, v18385;
                                                            if (((v18255 >> 2u) & 1u) != 1u) {
                                                                precise float v18381 = select((1.0f > sqrt(mad(v18364, v18364, mad(v18359, v18359, (v18353 * v18353))))), 1.0f, 0.0f);
                                                                v18383 = v18381;
                                                                v18384 = v18381;
                                                                v18385 = v18381;
                                                            } else {
                                                                precise float v18368 = select((abs(v18364) < 1.0f), 1.0f, 0.0f);
                                                                precise float v18371 = select((abs(v18353) < 1.0f), 1.0f, 0.0f);
                                                                precise float v18374 = select((abs(v18359) < 1.0f), 1.0f, 0.0f);
                                                                v18383 = v18374;
                                                                v18384 = v18371;
                                                                v18385 = v18368;
                                                            }
                                                            uint v18394 = rawView(min(v744, 0x000f423fu)).Load(min(((v17300 + ((v18231 + 1447u) << 4u)) | 12u), 0x7fffffc0u));
                                                            precise float v18400 = ((((0.00392156886f * v18385) * v18384) * v18383) * float((v18394 & 255u)));
                                                            precise float v18404 = (v18400 * v18234.z);
                                                            precise float v18405 = (v18400 * v18234.y);
                                                            precise float v18406 = (v18400 * v18234.x);
                                                            precise float v18436, v18437, v18438, v18439, v18440, v18441;
                                                            if ((v18255 & 3u) == 0u) {
                                                                v18430 = v18217;
                                                                v18431 = v18218;
                                                                v18432 = v18219;
                                                                v18433 = v18220;
                                                                v18434 = v18221;
                                                                v18435 = v18222;
                                                                v18436 = v18406;
                                                                v18437 = v18405;
                                                                v18438 = v18404;
                                                                v18439 = 0.0f;
                                                                v18440 = 0.0f;
                                                                v18441 = 0.0f;
                                                            } else {
                                                                precise float v18408 = (1.0f - v18400);
                                                                precise float v18418 = (-v18400);
                                                                v18430 = mad(v18418, v18217, v18217);
                                                                v18431 = mad(v18418, v18218, v18218);
                                                                v18432 = mad(v18418, v18219, v18219);
                                                                v18433 = (v18408 * v18220);
                                                                v18434 = (v18408 * v18221);
                                                                v18435 = (v18408 * v18222);
                                                                v18436 = ((v18406 - v18216) * v18400);
                                                                v18437 = ((v18405 - v18215) * v18400);
                                                                v18438 = ((v18404 - v18214) * v18400);
                                                                v18439 = ((0.0f - v18223) * v18400);
                                                                v18440 = ((0.0f - v18226) * v18400);
                                                                v18441 = ((0.0f - v18224) * v18400);
                                                            }
                                                            v18444 = (v18226 + v18440);
                                                            v18445 = (v18223 + v18439);
                                                            v18446 = (v18214 + v18438);
                                                            v18448 = (v18215 + v18437);
                                                            v18449 = (v18216 + v18436);
                                                            v18450 = (v18441 + v18224);
                                                            precise float v18452 = mad((0.0322580636f * (-1.0f + v18225)), float(((v18255 >> 8u) & 31u)), (1.0f - v18225));
                                                            v18453 = mad(v18452, v18400, v18225);
                                                            if (v18227 == v18337) {
                                                                break;
                                                            }
                                                            uint v18455 = (v18213 + 1u);
                                                            if (v18455 < 4096u) {
                                                                uint next18227 = (v18337 ^ v18227);
                                                                v18213 = v18455;
                                                                v18214 = v18446;
                                                                v18215 = v18448;
                                                                v18216 = v18449;
                                                                v18217 = v18430;
                                                                v18218 = v18431;
                                                                v18219 = v18432;
                                                                v18220 = v18433;
                                                                v18221 = v18434;
                                                                v18222 = v18435;
                                                                v18223 = v18445;
                                                                v18224 = v18450;
                                                                v18225 = v18453;
                                                                v18226 = v18444;
                                                                v18227 = next18227;
                                                                continue;
                                                            }
                                                            return;
                                                        }
                                                        v18460 = v18446;
                                                        v18461 = v18448;
                                                        v18462 = v18449;
                                                        v18463 = v18430;
                                                        v18464 = v18431;
                                                        v18465 = v18432;
                                                        v18466 = v18433;
                                                        v18467 = v18434;
                                                        v18468 = v18435;
                                                        v18469 = v18445;
                                                        v18470 = v18450;
                                                        v18471 = v18453;
                                                        v18472 = v18444;
                                                    }
                                                    uint v18473 = (v18191 + 1u);
                                                    if (v18473 == 2u) {
                                                        break;
                                                    }
                                                    v18191 = v18473;
                                                    v18192 = v18460;
                                                    v18193 = v18461;
                                                    v18194 = v18462;
                                                    v18195 = v18463;
                                                    v18196 = v18464;
                                                    v18197 = v18465;
                                                    v18198 = v18466;
                                                    v18199 = v18467;
                                                    v18200 = v18468;
                                                    v18201 = v18469;
                                                    v18202 = v18470;
                                                    v18203 = v18471;
                                                    v18204 = v18472;
                                                }
                                                v18477 = v18460;
                                                v18478 = v18461;
                                                v18479 = v18462;
                                                v18480 = v18463;
                                                v18481 = v18464;
                                                v18482 = v18465;
                                                v18483 = v18466;
                                                v18484 = v18467;
                                                v18485 = v18468;
                                                v18486 = v18469;
                                                v18487 = v18470;
                                                v18488 = v18471;
                                                v18489 = v18472;
                                            } else {
                                                v18477 = v18133;
                                                v18478 = v18136;
                                                v18479 = v18147;
                                                v18480 = v18160;
                                                v18481 = v18159;
                                                v18482 = v18158;
                                                v18483 = v17998;
                                                v18484 = v17999;
                                                v18485 = v18000;
                                                v18486 = v18161;
                                                v18487 = v18154;
                                                v18488 = 0.0f;
                                                v18489 = v18154;
                                            }
                                        } else {
                                            v18477 = v18133;
                                            v18478 = v18136;
                                            v18479 = v18147;
                                            v18480 = v18160;
                                            v18481 = v18159;
                                            v18482 = v18158;
                                            v18483 = v17998;
                                            v18484 = v17999;
                                            v18485 = v18000;
                                            v18486 = v18161;
                                            v18487 = v18154;
                                            v18488 = 0.0f;
                                            v18489 = v18154;
                                        }
                                        bool v18490 = (0.0f < v18487);
                                        precise float v18491 = (1.0f / v18487);
                                        precise float v18494 = select((v18486 == 0.0f), 0.0f, (v18491 * v18486));
                                        precise float v18497 = select((v18489 == 0.0f), 0.0f, (v18491 * v18489));
                                        precise float v18498 = select(v18490, v18494, v18486);
                                        precise float v18728, v18729, v18730;
                                        if (!(0.0f == v18488)) {
                                            v18728 = 0.0f;
                                            v18729 = 0.0f;
                                            v18730 = 0.0f;
                                        } else {
                                            float4 v18501 = constants1[33u];
                                            float4 v18506 = constants1[34u];
                                            float4 v18511 = constants1[35u];
                                            precise float v18524 = mad(v18511.z, v18132, mad(v18511.y, v18131, (v18511.x * v18130)));
                                            precise float v18525 = (v18501.w + mad(v18501.z, v18132, mad(v18501.y, v18131, (v18501.x * v18130))));
                                            precise float v18526 = (v18506.w + mad(v18506.z, v18132, mad(v18506.y, v18131, (v18506.x * v18130))));
                                            precise float v18528 = mad(v18525, 2.0f, -1.0f);
                                            precise float v18530 = mad(v18526, 2.0f, -1.0f);
                                            bool v18538 = or((abs(v18530) > 1.0f), (abs(v18528) > 1.0f));
                                            precise float v18539 = select(v18538, 0.0f, v18525);
                                            uint v18540 = select(v18538, 0x3f800000u, (0x7fffffffu & asuint(v18530)));
                                            precise float v18541 = select(v18538, 0.0f, v18526);
                                            precise float v18542 = select(v18538, 0.0f, v18524);
                                            uint v18557;
                                            precise float v18558, v18559, v18560;
                                            if (v18538) {
                                                v18557 = v18540;
                                                v18558 = v18539;
                                                v18559 = v18541;
                                                v18560 = v18542;
                                            } else {
                                                precise float v18547 = (-0.899999976f + max(asfloat((0x7fffffffu & asuint(v18528))), asfloat(v18540)));
                                                float4 v18551 = image20.SampleLevel(filter2, float2(v18525, v18526), 1.0f);
                                                v18557 = asuint(saturate((10.0f * v18547)));
                                                v18558 = v18551.x;
                                                v18559 = v18551.y;
                                                v18560 = v18551.z;
                                            }
                                            float4 v18571 = constants0[134u];
                                            float4 v18573 = constants0[148u];
                                            float4 v18575 = constants0[161u];
                                            float4 v18577 = constants0[162u];
                                            uint4 v18579 = asuint(constants1[3u]);
                                            float3 v18582 = records2.Load<float3>((1996u + v251));
                                            precise float v18594 = (-1.44269502f * min(v18560, max(0.0f, mad(v18559, (v18511.w + v18524), (-v18558)))));
                                            float4 v18595 = constants0[68u];
                                            float4 v18598 = constants0[69u];
                                            float4 v18604 = curve21.SampleLevel(filter2, exp2((0.25f * log2((0.000125000006f * v17950)))), 0.0f);
                                            precise float v18609 = saturate((v18571.w * v17950));
                                            precise float v18611 = (v18575.z * v18068);
                                            precise float v18614 = mad(v18582.z, v18130, v18582.x);
                                            precise float v18615 = mad(v18582.z, v18131, v18582.y);
                                            precise float v18616 = select(isinf(-2.0f), 2.0f, -2.0f);
                                            precise float v18618 = saturate((mad(v18573.z, max(max(v18480, v18481), v18482), -1.0f) * v18616));
                                            float4 v18621 = layers13.SampleLevel(filter2, float3(v18614, v18615, 0.0f), 0.0f);
                                            float4 v18625 = layers23.SampleLevel(filter2, float3(v18614, v18615, 0.0f), 0.0f);
                                            precise float v18629 = (v18618 * v18498);
                                            precise float v18631 = saturate((exp2(v18594) + v18595.y));
                                            precise float v18633 = params1.Load<float>((1224u + v17122));
                                            precise float v18638 = params2.Load<float>((240u + ((biasWords.x >> 2u) & 12u)));
                                            precise float v18643 = mad((-v18629), v18629, 1.0f);
                                            precise float v18648 = mad((v18595.z - v18631), asfloat(v18557), v18631);
                                            precise float v18650 = (v18648 * v18068);
                                            precise float v18654 = saturate((1.33333337f * (-0.25f + v18648)));
                                            precise float v18657 = (1.5f * log2(mad((-(v17093 + v17093)), v18629, mad(v18629, v18629, 1.0f))));
                                            precise float v18658 = ((v17989.y * v17997) * v18654);
                                            precise float v18659 = ((v17989.x * v17997) * v18654);
                                            precise float v18660 = ((v17989.z * v17997) * v18654);
                                            precise float v18680 = select((v18643 == 0.0f), 0.0f, (v18643 * (1.0f / exp2(v18657))));
                                            precise float v18681 = (0.0795774683f * v18680);
                                            precise float v18703 = mad((historyScale * (0.886227548f * (v18625.x - v18621.x))), v18609, (historyScale * (0.886227548f * v18621.x)));
                                            precise float v18704 = mad((historyScale * (0.886227548f * (v18625.y - v18621.y))), v18609, (historyScale * (0.886227548f * v18621.y)));
                                            precise float v18705 = mad((historyScale * (0.886227548f * (v18625.z - v18621.z))), v18609, (historyScale * (0.886227548f * v18621.z)));
                                            precise float v18706 = select(v18490, v18497, 1.0f);
                                            precise float v18710 = ((v18703 * v18706) * v18611);
                                            precise float v18711 = ((v18704 * v18706) * v18611);
                                            precise float v18712 = ((v18705 * v18706) * v18611);
                                            precise float v18719 = mad(mad((v18638 * ((v18598.x * v18650) * v18604.x)), v18681, v18710), v18480, ((v18577.w * v18485) * v18710));
                                            precise float v18720 = mad(mad((v18638 * ((v18598.y * v18650) * v18604.y)), v18681, v18711), v18481, ((v18577.w * v18484) * v18711));
                                            precise float v18721 = mad(mad((v18638 * ((v18598.z * v18650) * v18604.z)), v18681, v18712), v18482, ((v18577.w * v18483) * v18712));
                                            precise float v18722 = select(and((v18579.w == 0u), v18490), v18497, 1.0f);
                                            precise float v18723 = mad((max(min(v18659, 0.0f), min(max(v18659, 0.0f), v18633)) * v18068), v18722, v18719);
                                            precise float v18724 = mad((max(min(v18658, 0.0f), min(max(v18658, 0.0f), v18633)) * v18068), v18722, v18720);
                                            precise float v18725 = mad((max(min(v18660, 0.0f), min(max(v18660, 0.0f), v18633)) * v18068), v18722, v18721);
                                            v18728 = v18725;
                                            v18729 = v18724;
                                            v18730 = v18723;
                                        }
                                        precise float v18731 = (-1.44269502f * v17943);
                                        precise float v18738 = exp2((v18731 * v18477));
                                        precise float v18739 = exp2((v18731 * v18479));
                                        precise float v18740 = exp2((v18731 * v18478));
                                        precise float v18744 = ((1.0f - v18738) * v18728);
                                        precise float v18752 = mad((((1.0f - v18739) * v18730) * (1.0f / max(9.99999997e-07f, v18479))), v17922, v17936);
                                        precise float v18757 = guardedProduct(v18739, v17922);
                                        precise float v18764 = guardedProduct(v18738, v17924);
                                        precise float v18765 = mad((((1.0f - v18740) * v18729) * (1.0f / max(9.99999997e-07f, v18478))), v17923, v17937);
                                        precise float v18770 = guardedProduct(v18740, v17923);
                                        v18773 = v18764;
                                        v18774 = v18770;
                                        v18775 = v18757;
                                        v18776 = mad((v18744 * (1.0f / max(9.99999997e-07f, v18477))), v17924, v17935);
                                        v18777 = v18765;
                                        v18778 = v18752;
                                        v18779 = v18744;
                                    }
                                    v18792 = mad((-1.0f + v18773), v16867, 1.0f);
                                    v18793 = (v18776 * v16867);
                                    v18794 = mad((-1.0f + v18774), v16867, 1.0f);
                                    v18795 = mad((-1.0f + v18775), v16867, 1.0f);
                                    v18796 = (v18777 * v16867);
                                    v18797 = (v18778 * v16867);
                                    v18798 = v18779;
                                }
                            }
                            if (10000.0f <= v16843) {
                                v18813 = v18792;
                                v18814 = v18793;
                                v18815 = v18794;
                                v18816 = v18795;
                                v18817 = v18796;
                                v18818 = v18797;
                                v18819 = v18798;
                            } else {
                                float4 v18801 = constants0[161u];
                                precise float v18806 = max(0.0500000007f, saturate(mad(v16843, v18801.x, v18801.y)));
                                v18813 = (v18806 * v18792);
                                v18814 = v18793;
                                v18815 = (v18806 * v18794);
                                v18816 = (v18806 * v18795);
                                v18817 = v18796;
                                v18818 = v18797;
                                v18819 = v18798;
                            }
                        }
                        bool v18822 = (v681 != true);
                        precise float v20092, v20093, v20095, v20096, v20097, v20098;
                        uint v20094;
                        if (and((((v733 >> 22u) & 1u) == 1u), or(v16312, v681))) {
                            precise float v18828 = select(v681, 0.0f, v18819);
                            precise float v18829 = select(v16841, min(v16843, v16852), v16843);
                            precise float v18830 = select(v681, v18829, 1.0f);
                            bool v18831 = and(v16312, v18822);
                            precise float v18833 = select(v18831, v16852, v18828);
                            precise float v18835 = select(v18831, max(9.99999975e-05f, (v16843 - v16852)), v18830);
                            precise float v18837 = mad(v18833, v16287, v16309);
                            precise float v18838 = mad(v18833, v16286, v16310);
                            uint4 v18839 = asuint(constants0[115u]);
                            uint4 v18844 = asuint(constants0[116u]);
                            uint v18954, v18955, v18956, v18957, v18958, v18959;
                            if ((v18839.w & 8u) == 0u) {
                                v18954 = v18839.z;
                                v18955 = v18839.y;
                                v18956 = v18839.x;
                                v18957 = v18844.y;
                                v18958 = v18844.z;
                                v18959 = v18844.x;
                            } else {
                                float4 v18851 = constants4[0u];
                                float4 v18856 = constants4[1u];
                                precise float v18862 = (v18837 - v18856.x);
                                precise float v18864 = (v18837 - v18851.x);
                                precise float v18870 = select((v18862 == 0.0f), 0.0f, (v18862 * (1.0f / v18856.z)));
                                precise float v18875 = select((v18864 == 0.0f), 0.0f, (v18864 * (1.0f / v18851.z)));
                                precise float v18877 = mad((-(v18838 - v18851.y)), (1.0f / v18851.w), 1.0f);
                                precise float v18880 = mad((-(v18838 - v18856.y)), (1.0f / v18856.w), 1.0f);
                                float4 v18882 = image30.SampleLevel(filter2, float2(v18870, v18880), 0.0f);
                                float4 v18887 = image29.SampleLevel(filter2, float2(v18875, v18877), 0.0f);
                                float4 v18892 = image31.SampleLevel(filter2, float2(v18870, v18880), 0.0f);
                                float4 v18897 = image28.SampleLevel(filter2, float2(v18875, v18877), 0.0f);
                                precise float v18907 = abs((mad(-0.5f, v18856.z, v18837) - v18856.x));
                                precise float v18910 = select((v18907 == 0.0f), 0.0f, (v18907 * (1.0f / (v18856.z * 0.5f))));
                                precise float v18912 = abs((mad(-0.5f, v18856.w, v18838) - v18856.y));
                                precise float v18915 = select((v18912 == 0.0f), 0.0f, (v18912 * (1.0f / (v18856.w * 0.5f))));
                                precise float v18920 = saturate((5.00000048f * (-0.800000012f + max(saturate(v18910), saturate(v18915)))));
                                precise float v18923 = ((v18920 * v18920) * mad(-2.0f, v18920, 3.0f));
                                precise float v18934 = mad(v18923, (v18887.w - v18882.w), v18882.w);
                                precise float v18937 = mad(v18923, (v18897.w - v18892.w), v18892.w);
                                v18954 = asuint((mad(v18923, (v18887.z - v18882.z), v18882.z) * v18934));
                                v18955 = asuint((mad(v18923, (v18887.y - v18882.y), v18882.y) * v18934));
                                v18956 = asuint((mad(v18923, (v18887.x - v18882.x), v18882.x) * v18934));
                                v18957 = asuint((mad(v18923, (v18897.y - v18892.y), v18892.y) * v18937));
                                v18958 = asuint((mad(v18923, (v18897.z - v18892.z), v18892.z) * v18937));
                                v18959 = asuint((mad(v18923, (v18897.x - v18892.x), v18892.x) * v18937));
                            }
                            uint v18989, v18990, v18991, v18992, v18993, v18994;
                            if ((v18839.w & 40u) != 40u) {
                                v18989 = v18954;
                                v18990 = v18955;
                                v18991 = v18956;
                                v18992 = v18957;
                                v18993 = v18958;
                                v18994 = v18959;
                            } else {
                                v18989 = asuint((asfloat(v18839.z) * asfloat(v18954)));
                                v18990 = asuint((asfloat(v18839.y) * asfloat(v18955)));
                                v18991 = asuint((asfloat(v18839.x) * asfloat(v18956)));
                                v18992 = asuint((asfloat(v18844.y) * asfloat(v18957)));
                                v18993 = asuint((asfloat(v18844.z) * asfloat(v18958)));
                                v18994 = asuint((asfloat(v18844.x) * asfloat(v18959)));
                            }
                            uint v19033, v19034, v19035, v19036, v19037, v19038;
                            if ((v18839.w & 16u) == 0u) {
                                v19033 = v18989;
                                v19034 = v18990;
                                v19035 = v18991;
                                v19036 = v18992;
                                v19037 = v18993;
                                v19038 = v18994;
                            } else {
                                float4 v18998 = constants0[112u];
                                float4 v19003 = constants0[113u];
                                precise float v19007 = asfloat(v18991);
                                precise float v19009 = asfloat(v18990);
                                precise float v19011 = asfloat(v18989);
                                precise float v19013 = asfloat(v18994);
                                precise float v19015 = asfloat(v18992);
                                precise float v19017 = asfloat(v18993);
                                v19033 = asuint(mad(v18998.w, (v18998.z - v19011), v19011));
                                v19034 = asuint(mad(v18998.w, (v18998.y - v19009), v19009));
                                v19035 = asuint(mad(v18998.w, (v18998.x - v19007), v19007));
                                v19036 = asuint(mad(v18998.w, (v19003.y - v19015), v19015));
                                v19037 = asuint(mad(v18998.w, (v19003.z - v19017), v19017));
                                v19038 = asuint(mad(v18998.w, (v19003.x - v19013), v19013));
                            }
                            precise float v19039 = ((v18833 * v16311) + v16288);
                            precise float v19041 = asfloat(v19035);
                            precise float v19042 = max(asfloat(v19038), v19041);
                            precise float v19044 = asfloat(v19034);
                            precise float v19045 = max(asfloat(v19036), v19044);
                            precise float v19047 = asfloat(v19033);
                            precise float v19048 = max(asfloat(v19037), v19047);
                            precise float v19049 = (v256.x + v18837);
                            precise float v19050 = (v256.y + v18838);
                            precise float v20011, v20012, v20013;
                            if (v18822) {
                                v20011 = 0.0f;
                                v20012 = 0.0f;
                                v20013 = 0.0f;
                            } else {
                                float3 v19053 = records2.Load<float3>((1756u + v251));
                                precise float v19058 = records2.Load<float>((1784u + v251));
                                precise float v19061 = records2.Load<float>((1792u + v251));
                                precise float v19063 = (v19049 - v19053.x);
                                precise float v19065 = (v19050 - v19053.y);
                                precise float v19067 = (v19039 - v19053.z);
                                precise float v19076 = max(asfloat((0x7fffffffu & asuint(v19063))), asfloat((0x7fffffffu & asuint(v19065))));
                                precise float v19083 = sqrt(mad(v19039, v19039, mad(v19049, v19049, (v19050 * v19050))));
                                uint v19084 = uint(log2((v19061 * max(v19076, asfloat((0x7fffffffu & asuint(v19067)))))));
                                uint v19122;
                                if (6u > v19084) {
                                    precise float v19092 = (1.0f / ((0.03125f * v19058) * float((1u << (v19084 & 31u)))));
                                    precise float v19095 = select((v19063 == 0.0f), 0.0f, (v19063 * v19092));
                                    precise float v19098 = select((v19065 == 0.0f), 0.0f, (v19065 * v19092));
                                    precise float v19101 = select((v19067 == 0.0f), 0.0f, (v19067 * v19092));
                                    uint v19106 = records2.Load((1772u + v251));
                                    precise float v19108 = float(int(v19106));
                                    uint v19118 = ((((v19106 * v19084) + uint((v19108 * mad(v19095, 0.5f, 0.5f)))) * v19106) + uint((v19108 * mad(v19098, 0.5f, 0.5f))));
                                    v19122 = ((v19118 * v19106) + uint((v19108 * mad(v19101, 0.5f, 0.5f))));
                                } else {
                                    v19122 = 0xffffffffu;
                                }
                                bool v19123 = (0xffffffffu != v19122);
                                uint v19125 = select(v19123, (v19122 << 3u), 0xffffffffu);
                                uint v19138, v19139, v19140;
                                if (v19123) {
                                    float4 v19129 = values10[min(v19125, 0x07ffffffu)];
                                    uint v19131 = asuint(v19129.x);
                                    uint v19136 = select((0u != (0xffffff7fu & v19131)), 1u, 0u);
                                    v19138 = (0xffffff00u & v19131);
                                    v19139 = (255u & v19131);
                                    v19140 = v19136;
                                } else {
                                    v19138 = 0u;
                                    v19139 = 0u;
                                    v19140 = 0u;
                                }
                                if (0u != v19140) {
                                    precise float v19145 = (0.0250000004f * v19083);
                                    uint v19149 = ((biasWords.x >> 28u) & 12u);
                                    uint v19154 = 0u;
                                    precise float v19155 = 0.0f;
                                    precise float v19156 = 0.0f;
                                    precise float v19157 = 0.0f;
                                    precise float v20003, v20004, v20005;
                                    [loop] while (true) {
                                        uint v19176;
                                        if (v19154 == 0u) {
                                            v19176 = v19138;
                                        } else {
                                            uint v19173;
                                            if (0u != ((1u << ((v19154 + 0xffffffffu) & 31u)) & v19139)) {
                                                float4 v19169 = values10[min((v19154 + v19125), 0x07ffffffu)];
                                                v19173 = asuint(v19169.x);
                                            } else {
                                                v19173 = 0u;
                                            }
                                            v19176 = v19173;
                                        }
                                        if (v19176 == 0u) {
                                            v20003 = v19155;
                                            v20004 = v19156;
                                            v20005 = v19157;
                                        } else {
                                            uint v19182 = 0u;
                                            precise float v19183 = v19155;
                                            precise float v19184 = v19156;
                                            precise float v19185 = v19157;
                                            uint v19186 = v19176;
                                            precise float v19991, v19992, v19993;
                                            [loop] while (true) {
                                                uint v19187 = uint(firstbitlow(v19186));
                                                uint v19189 = (1u << (v19187 & 31u));
                                                if (0u != (v19189 & v19176)) {
                                                    uint v19195 = ((((v19154 << 5u) + 0xfffffff8u) + v19187) << 9u);
                                                    uint v19197 = min((v19195 + v19149), 0x7fffffc0u);
                                                    float3 v19198 = records0.Load<float3>(v19197);
                                                    uint v19204 = min(((v19195 + 16u) + v19149), 0x7fffffc0u);
                                                    uint3 v19205 = records0.Load3(v19204);
                                                    uint v19209 = (0x7fffffc0u - v19149);
                                                    uint4 v19212 = records0.Load4((min((v19195 | 32u), v19209) + v19149));
                                                    precise float v19218 = f16tof32((v19205.y >> 16u));
                                                    precise float v19220 = (v19198.y - v19050);
                                                    precise float v19221 = (v19198.x - v19049);
                                                    precise float v19223 = f16tof32((v19212.x >> 16u));
                                                    precise float v19225 = (v19198.z - v19039);
                                                    precise float v19226 = f16tof32(v19205.y);
                                                    precise float v19230 = f16tof32(v19212.x);
                                                    precise float v19232 = f16tof32(v19212.w);
                                                    uint v19233 = asuint(v19232);
                                                    precise float v19234 = f16tof32(v19205.z);
                                                    precise float v19237 = f16tof32((v19212.w >> 16u));
                                                    uint v19238 = asuint(v19237);
                                                    precise float v19239 = f16tof32(v19212.y);
                                                    precise float v19243 = max(mad(v19234, v19234, mad(v19226, v19226, (v19218 * v19218))), 1.17549435e-38f);
                                                    precise float v19244 = rsqrt(v19243);
                                                    precise float v19245 = mad(v19225, v19225, mad(v19221, v19221, (v19220 * v19220)));
                                                    precise float v19246 = max(mad(v19239, v19239, mad(v19230, v19230, (v19223 * v19223))), 1.17549435e-38f);
                                                    precise float v19247 = rsqrt(v19246);
                                                    precise float v19249 = rsqrt(max(v19245, 1.17549435e-38f));
                                                    precise float v19250 = (v19244 * v19226);
                                                    precise float v19251 = (v19244 * v19218);
                                                    precise float v19252 = (v19244 * v19234);
                                                    precise float v19253 = (v19247 * v19223);
                                                    precise float v19254 = (v19247 * v19230);
                                                    precise float v19255 = (v19247 * v19239);
                                                    precise float v19263 = mad(v19255, v19251, (-(v19253 * v19252)));
                                                    precise float v19265 = mad(v19254, v19252, (-(v19255 * v19250)));
                                                    precise float v19267 = mad(v19253, v19250, (-(v19254 * v19251)));
                                                    uint v19272 = v19204 == 0x7fffffc0u ? v19205.x : v19205.z;
                                                    precise float v19450;
                                                    if ((v19205.z & 0x00020000u) != 0u) {
                                                        v19450 = 0.0f;
                                                    } else {
                                                        precise float v19276 = select((((v19272 >> 20u) & 1u) == 1u), 0.0f, 1.0f);
                                                        precise float v19436;
                                                        if ((v19272 & 0x01000000u) == 0u) {
                                                            v19436 = v19276;
                                                        } else {
                                                            uint v19283 = records0.Load(min(((v19195 + 60u) + v19149), 0x7fffffc0u));
                                                            precise float v19426 = lightPlaneMask(v19195, v19149, v19283 >> 24u, -float3(v19221, v19220, v19225), false);
                                                            precise float v19432 = select((((v19272 >> 27u) & 1u) == 1u), (1.0f - v19426), v19426);
                                                            v19436 = (v19276 * v19432);
                                                        }
                                                        precise float v19441 = ((1.0f / max(9.99999975e-05f, (4.99999987e-06f * v19083))) * f16tof32(v19212.w));
                                                        v19450 = ((f16tof32((32736u & (v19205.x >> 17u))) * v19436) * saturate(v19441));
                                                    }
                                                    uint v19456 = (v19272 >> 30u);
                                                    precise float v19978, v19979, v19980, v19981;
                                                    if (or((0.0f < v19450), (0.0f > v19450))) {
                                                        precise float v19466 = f16tof32(v19212.w);
                                                        precise float v19467 = (v19466 * v19466);
                                                        precise float v19470 = mad(v19225, v19252, mad(v19221, v19250, (v19220 * v19251)));
                                                        float2 v19473 = records0.Load<float2>(min(((v19195 + 56u) + v19149), 0x7fffffc0u));
                                                        float2 v19479 = records0.Load<float2>(min(((v19195 + 88u) + v19149), 0x7fffffc0u));
                                                        uint v19482 = asuint(v19479.y);
                                                        precise float v19483 = f16tof32(asuint(v19473.y));
                                                        precise float v19963, v19653, v19654;
                                                        if (v19456 != 1u) {
                                                            if (v19456 != 0u) {
                                                                if (v19456 != 2u) {
                                                                    precise float v19961;
                                                                    if (-0.0f > v19470) {
                                                                        precise float v19667 = (-v19221);
                                                                        precise float v19677 = (-v19225);
                                                                        precise float v19678 = mad(v19677, v19255, mad(v19667, v19254, (-(v19220 * v19253))));
                                                                        precise float v19679 = mad(v19677, v19267, mad(v19667, v19263, (-(v19220 * v19265))));
                                                                        bool v19684 = (0.0f <= v19678);
                                                                        precise float v19685 = (-v19679);
                                                                        precise float v19686 = (-v19220);
                                                                        precise float v19691 = mad(v19253, v19232, (-(v19265 * v19237)));
                                                                        uint v19693 = select(v19684, v19233, (v19233 ^ 0x80000000u));
                                                                        precise float v19695 = mad(v19254, v19232, (-(v19263 * v19237)));
                                                                        precise float v19697 = mad(v19255, v19232, (-(v19267 * v19237)));
                                                                        precise float v19699 = (v19691 + v19220);
                                                                        precise float v19701 = (-asfloat(v19693));
                                                                        precise float v19702 = mad(v19701, v19253, mad(v19685, v19265, v19686));
                                                                        precise float v19703 = mad(v19701, v19254, mad(v19685, v19263, v19667));
                                                                        precise float v19705 = mad((-v19265), v19237, mad(v19232, (-v19253), v19220));
                                                                        precise float v19706 = mad(v19701, v19255, mad(v19685, v19267, v19677));
                                                                        precise float v19707 = (v19695 + v19221);
                                                                        precise float v19711 = mad((-v19263), v19237, mad(v19232, (-v19254), v19221));
                                                                        precise float v19714 = mad((-v19267), v19237, mad(v19232, (-v19255), v19225));
                                                                        precise float v19716 = (v19697 + v19225);
                                                                        bool v19719 = (0.0f <= v19679);
                                                                        precise float v19721 = mad(v19265, v19237, mad(v19253, v19232, v19220));
                                                                        precise float v19722 = (v19221 - v19695);
                                                                        precise float v19723 = (v19220 - v19691);
                                                                        precise float v19724 = mad(v19263, v19237, mad(v19254, v19232, v19221));
                                                                        precise float v19725 = max(mad(v19706, v19706, mad(v19703, v19703, (v19702 * v19702))), 1.17549435e-38f);
                                                                        precise float v19726 = rsqrt(v19725);
                                                                        precise float v19727 = mad(v19267, v19237, mad(v19255, v19232, v19225));
                                                                        precise float v19728 = (-v19678);
                                                                        uint v19732 = select(v19719, v19238, (v19238 ^ 0x80000000u));
                                                                        precise float v19738 = (-asfloat(v19732));
                                                                        precise float v19739 = mad(v19738, v19265, mad(v19728, v19253, v19686));
                                                                        precise float v19742 = mad(v19738, v19263, mad(v19728, v19254, v19667));
                                                                        precise float v19743 = mad(v19738, v19267, mad(v19728, v19255, v19677));
                                                                        precise float v19746 = max(mad(v19716, v19716, mad(v19707, v19707, (v19699 * v19699))), 1.17549435e-38f);
                                                                        precise float v19747 = rsqrt(v19746);
                                                                        precise float v19749 = (v19225 - v19697);
                                                                        precise float v19752 = max(mad(v19714, v19714, mad(v19711, v19711, (v19705 * v19705))), 1.17549435e-38f);
                                                                        precise float v19753 = rsqrt(v19752);
                                                                        uint4 v19755 = records0.Load4(v19197);
                                                                        uint4 v19757 = records0.Load4(v19204);
                                                                        precise float v19760 = mad((v19726 * v19706), v19255, mad((v19726 * v19703), v19254, ((v19726 * v19702) * v19253)));
                                                                        uint v19761 = asuint(v19760);
                                                                        precise float v19762 = (v19747 * v19716);
                                                                        precise float v19763 = max(mad(v19727, v19727, mad(v19724, v19724, (v19721 * v19721))), 1.17549435e-38f);
                                                                        precise float v19764 = rsqrt(v19763);
                                                                        precise float v19765 = (v19747 * v19699);
                                                                        precise float v19766 = (v19747 * v19707);
                                                                        precise float v19768 = (v19753 * v19711);
                                                                        precise float v19769 = (v19753 * v19714);
                                                                        precise float v19771 = (v19753 * v19705);
                                                                        precise float v19772 = max(mad(v19743, v19743, mad(v19742, v19742, (v19739 * v19739))), 1.17549435e-38f);
                                                                        precise float v19773 = rsqrt(v19772);
                                                                        precise float v19778 = (v19764 * v19727);
                                                                        precise float v19780 = mad(v19766, v19769, (-(v19762 * v19768)));
                                                                        precise float v19782 = mad(v19762, v19771, (-(v19765 * v19769)));
                                                                        precise float v19784 = (v19764 * v19724);
                                                                        precise float v19785 = (v19764 * v19721);
                                                                        precise float v19788 = max(mad(v19749, v19749, mad(v19722, v19722, (v19723 * v19723))), 1.17549435e-38f);
                                                                        precise float v19789 = rsqrt(v19788);
                                                                        precise float v19791 = mad(v19765, v19768, (-(v19766 * v19771)));
                                                                        precise float v19795 = mad(v19784, v19762, (-(v19778 * v19766)));
                                                                        precise float v19799 = mad(v19778, v19765, (-(v19785 * v19762)));
                                                                        precise float v19803 = (v19789 * v19749);
                                                                        precise float v19804 = (v19789 * v19723);
                                                                        precise float v19805 = max(mad(v19791, v19791, mad(v19782, v19782, (v19780 * v19780))), 1.17549435e-38f);
                                                                        precise float v19806 = rsqrt(v19805);
                                                                        precise float v19807 = (v19789 * v19722);
                                                                        precise float v19809 = mad(v19785, v19766, (-(v19784 * v19765)));
                                                                        precise float v19817 = (v19806 * v19782);
                                                                        precise float v19819 = mad(v19807, v19778, (-(v19803 * v19784)));
                                                                        precise float v19821 = mad(v19803, v19785, (-(v19804 * v19778)));
                                                                        precise float v19823 = max(mad(v19809, v19809, mad(v19799, v19799, (v19795 * v19795))), 1.17549435e-38f);
                                                                        precise float v19824 = rsqrt(v19823);
                                                                        precise float v19828 = mad(v19804, v19769, (-(v19803 * v19771)));
                                                                        precise float v19830 = mad(v19803, v19768, (-(v19807 * v19769)));
                                                                        precise float v19833 = mad(v19804, v19784, (-(v19807 * v19785)));
                                                                        precise float v19835 = (v19806 * v19780);
                                                                        precise float v19837 = (v19824 * v19795);
                                                                        precise float v19839 = mad(v19807, v19771, (-(v19804 * v19768)));
                                                                        precise float v19841 = (v19824 * v19799);
                                                                        precise float v19845 = max(mad(v19833, v19833, mad(v19821, v19821, (v19819 * v19819))), 1.17549435e-38f);
                                                                        precise float v19846 = rsqrt(v19845);
                                                                        precise float v19847 = (v19806 * v19791);
                                                                        precise float v19849 = (v19824 * v19809);
                                                                        uint v19852 = select(v19684, (v19761 ^ 0x80000000u), v19761);
                                                                        precise float v19853 = max(mad(v19839, v19839, mad(v19828, v19828, (v19830 * v19830))), 1.17549435e-38f);
                                                                        precise float v19854 = rsqrt(v19853);
                                                                        precise float v19855 = mad((v19773 * v19743), v19267, mad((v19773 * v19742), v19263, ((v19773 * v19739) * v19265)));
                                                                        uint v19856 = asuint(v19855);
                                                                        precise float v19857 = mad(v19847, v19849, mad(v19817, v19841, (v19835 * v19837)));
                                                                        precise float v19858 = (v19846 * v19819);
                                                                        precise float v19859 = (v19846 * v19821);
                                                                        precise float v19860 = (v19846 * v19833);
                                                                        uint v19862 = select(v19719, (v19856 ^ 0x80000000u), v19856);
                                                                        precise float v19863 = abs(v19857);
                                                                        precise float v19867 = (v19854 * v19830);
                                                                        precise float v19868 = (v19854 * v19828);
                                                                        precise float v19871 = (v19854 * v19839);
                                                                        precise float v19874 = mad(mad(mad(-0.00436013239f, v19863, 0.0194674674f), v19863, -0.0451302677f), v19863, 0.087973088f);
                                                                        precise float v19875 = mad(v19849, v19860, mad(v19841, v19859, (v19837 * v19858)));
                                                                        precise float v19876 = sqrt((1.0f - v19863));
                                                                        precise float v19880 = abs(v19875);
                                                                        precise float v19883 = mad(v19860, v19871, mad(v19859, v19868, (v19858 * v19867)));
                                                                        precise float v19884 = mad(v19871, v19847, mad(v19868, v19817, (v19867 * v19835)));
                                                                        precise float v19885 = mad(mad(v19874, v19863, -0.214532927f), v19863, 1.57079637f);
                                                                        precise float v19888 = (f16tof32(v19755.w) * v19245);
                                                                        precise float v19889 = abs(v19883);
                                                                        precise float v19891 = abs(v19884);
                                                                        precise float v19894 = mad(mad(mad(-0.00436013239f, v19880, 0.0194674674f), v19880, -0.0451302677f), v19880, 0.087973088f);
                                                                        precise float v19902 = mad(mad(mad(-0.00436013239f, v19889, 0.0194674674f), v19889, -0.0451302677f), v19889, 0.087973088f);
                                                                        precise float v19903 = sqrt((1.0f - v19880));
                                                                        precise float v19904 = mad(mad(v19894, v19880, -0.214532927f), v19880, 1.57079637f);
                                                                        precise float v19905 = mad(mad(mad(-0.00436013239f, v19891, 0.0194674674f), v19891, -0.0451302677f), v19891, 0.087973088f);
                                                                        precise float v19907 = sqrt((1.0f - v19889));
                                                                        precise float v19911 = mad(mad(v19902, v19889, -0.214532927f), v19889, 1.57079637f);
                                                                        precise float v19915 = sqrt((1.0f - v19891));
                                                                        precise float v19923 = select((-0.0f > v19857), (v19885 * v19876), mad((-v19885), v19876, 3.14159274f));
                                                                        precise float v19926 = mad(mad(v19905, v19891, -0.214532927f), v19891, 1.57079637f);
                                                                        precise float v19932 = saturate(mad(asfloat(v19852), f16tof32(v19757.w), f16tof32((v19757.w >> 16u))));
                                                                        precise float v19938 = saturate(mad(asfloat(v19862), f16tof32(v19212.z), f16tof32((v19212.z >> 16u))));
                                                                        precise float v19939 = select((-0.0f > v19875), (v19904 * v19903), mad((-v19904), v19903, 3.14159274f));
                                                                        precise float v19948 = select((-0.0f > v19883), (v19911 * v19907), mad((-v19911), v19907, 3.14159274f));
                                                                        precise float v19951 = (((v19479.x * v19450) * saturate(mad(v19245, v19483, v19473.x))) * mad(-2.0f, v19932, 3.0f));
                                                                        precise float v19952 = ((saturate(mad((-v19888), v19888, 1.0f)) * v19932) * v19938);
                                                                        precise float v19954 = select((-0.0f > v19884), (v19926 * v19915), mad((-v19926), v19915, 3.14159274f));
                                                                        precise float v19959 = (((v19951 * mad(v19938, -2.0f, 3.0f)) * (v19952 * v19952)) * max(0.0f, ((((-6.28318548f + v19923) + v19939) + v19948) + v19954)));
                                                                        v19961 = v19959;
                                                                    } else {
                                                                        v19961 = 0.0f;
                                                                    }
                                                                    v19963 = v19961;
                                                                } else {
                                                                    float4 v19601 = records0.Load<float4>(v19197);
                                                                    precise float v19607 = (v19237 * v19251);
                                                                    precise float v19608 = (v19237 * v19250);
                                                                    precise float v19609 = (v19237 * v19252);
                                                                    precise float v19613 = mad(-0.5f, v19237, -0.0f);
                                                                    precise float v19614 = mad(v19251, v19613, v19601.y);
                                                                    precise float v19615 = mad(v19250, v19613, v19601.x);
                                                                    precise float v19616 = mad(v19252, v19613, v19601.z);
                                                                    precise float v19625 = mad((v19039 - v19616), v19609, mad((v19049 - v19615), v19608, ((v19050 - v19614) * v19607)));
                                                                    precise float v19626 = (v19625 * (1.0f / mad(v19609, v19609, mad(v19608, v19608, (v19607 * v19607)))));
                                                                    precise float v19628 = select((v19625 == 0.0f), 0.0f, v19626);
                                                                    precise float v19629 = saturate(v19628);
                                                                    precise float v19630 = mad(v19629, v19607, (v19614 - v19050));
                                                                    precise float v19632 = mad(v19629, v19608, (v19615 - v19049));
                                                                    precise float v19634 = mad(v19629, v19609, (v19616 - v19039));
                                                                    precise float v19636 = mad(v19634, v19634, mad(v19632, v19632, (v19630 * v19630)));
                                                                    precise float v19638 = (v19636 * f16tof32(asuint(v19601.w)));
                                                                    precise float v19644 = saturate(mad((-v19638), v19638, 1.0f));
                                                                    precise float v19650 = select((v19467 == 0.0f), 0.0f, (v19467 * (1.0f / (v19636 + v19145))));
                                                                    v19653 = (((v19644 * v19644) * v19450) * saturate(mad(v19483, v19636, v19473.x)));
                                                                    v19654 = v19650;
                                                                    v19963 = ((v19479.x * v19654) * v19653);
                                                                }
                                                            } else {
                                                                uint v19580 = records0.Load(min(((v19195 + 12u) + v19149), 0x7fffffc0u));
                                                                precise float v19587 = select((v19467 == 0.0f), 0.0f, ((1.0f / (v19245 + v19145)) * v19467));
                                                                precise float v19590 = (f16tof32(v19580) * v19245);
                                                                precise float v19593 = saturate(mad((-v19590), v19590, 1.0f));
                                                                precise float v19597 = ((v19479.x * v19587) * (((v19593 * v19593) * v19450) * saturate(mad(v19245, v19483, v19473.x))));
                                                                v19963 = v19597;
                                                            }
                                                        } else {
                                                            uint4 v19485 = records0.Load4(v19197);
                                                            uint4 v19487 = records0.Load4(v19204);
                                                            precise float v19493 = mad(v19250, v19470, (-v19221));
                                                            precise float v19496 = mad(v19252, v19470, (-v19225));
                                                            precise float v19499 = (f16tof32(v19485.w) * v19245);
                                                            precise float v19501 = mad(v19251, v19470, (-v19220));
                                                            precise float v19504 = saturate(mad((-v19499), v19499, 1.0f));
                                                            uint2 v19515 = records0.Load2(min(((v19195 + 64u) + v19149), 0x7fffffc0u));
                                                            precise float v19522 = mad((-v19252), (v19249 * v19225), mad(v19250, (-(v19249 * v19221)), (-(v19251 * (v19249 * v19220)))));
                                                            precise float v19528 = saturate(mad(saturate(v19522), f16tof32(v19487.w), f16tof32((v19487.w >> 16u))));
                                                            precise float v19529 = (v19528 * v19528);
                                                            precise float v19530 = (-v19528);
                                                            precise float v19537 = f16tof32((v19515.y >> 16u));
                                                            precise float v19541 = ((((v19504 * v19504) * v19450) * saturate(mad(v19245, v19483, v19473.x))) * v19528);
                                                            precise float v19542 = (0.00392156886f * float((v19515.x >> 24u)));
                                                            precise float v19543 = mad((v19529 * v19529), mad(v19530, v19528, mad(v19530, v19528, 3.0f)), mad(v19528, v19530, v19528));
                                                            precise float v19547 = mad(v19542, v19251, v19220);
                                                            precise float v19548 = mad(v19542, v19250, v19221);
                                                            precise float v19549 = mad(v19542, v19252, v19225);
                                                            precise float v19555 = saturate((max(0.0f, ((-v19470) - f16tof32((v19482 >> 16u)))) * f16tof32(v19482)));
                                                            precise float v19561 = ((v19467 + v19145) + mad(v19549, v19549, mad(v19548, v19548, (v19547 * v19547))));
                                                            precise float v19562 = mad(((v19555 * v19555) * (f16tof32(v19515.y) - v19537)), mad(v19555, -2.0f, 3.0f), v19537);
                                                            precise float v19564 = (v19562 * sqrt(mad(v19496, v19496, mad(v19493, v19493, (v19501 * v19501)))));
                                                            precise float v19565 = saturate(v19564);
                                                            precise float v19570 = select((v19467 == 0.0f), 0.0f, (v19467 * (1.0f / v19561)));
                                                            precise float v19573 = ((v19541 * v19543) * mad((-(v19565 * v19565)), mad(v19565, -2.0f, 3.0f), 1.0f));
                                                            v19653 = v19573;
                                                            v19654 = v19570;
                                                            v19963 = ((v19479.x * v19654) * v19653);
                                                        }
                                                        float4 v19969 = records3.Load<float4>((((v19205.x & 511u) << 4u) + ((biasWords.x >> 22u) & 12u)));
                                                        v19978 = v19963;
                                                        v19979 = (v19969.z * v19969.w);
                                                        v19980 = (v19969.y * v19969.w);
                                                        v19981 = (v19969.x * v19969.w);
                                                    } else {
                                                        v19978 = 0.0f;
                                                        v19979 = 0.0f;
                                                        v19980 = 0.0f;
                                                        v19981 = 0.0f;
                                                    }
                                                    bool v19982 = (0.0f < v19978);
                                                    precise float v19983 = (0.0795774683f * v19978);
                                                    precise float v19985 = select(v19982, mad(v19983, v19981, v19185), v19185);
                                                    precise float v19987 = select(v19982, mad(v19983, v19980, v19184), v19184);
                                                    precise float v19989 = select(v19982, mad(v19983, v19979, v19183), v19183);
                                                    v19991 = v19989;
                                                    v19992 = v19987;
                                                    v19993 = v19985;
                                                } else {
                                                    v19991 = v19183;
                                                    v19992 = v19184;
                                                    v19993 = v19185;
                                                }
                                                if (v19186 == v19189) {
                                                    break;
                                                }
                                                uint v19997 = (v19182 + 1u);
                                                if (v19997 < 4096u) {
                                                    uint next19186 = (v19189 ^ v19186);
                                                    v19182 = v19997;
                                                    v19183 = v19991;
                                                    v19184 = v19992;
                                                    v19185 = v19993;
                                                    v19186 = next19186;
                                                    continue;
                                                }
                                                return;
                                            }
                                            v20003 = v19991;
                                            v20004 = v19992;
                                            v20005 = v19993;
                                        }
                                        uint v20006 = (v19154 + 1u);
                                        if (v20006 == 8u) {
                                            break;
                                        }
                                        v19154 = v20006;
                                        v19155 = v20003;
                                        v19156 = v20004;
                                        v19157 = v20005;
                                    }
                                    v20011 = v20003;
                                    v20012 = v20004;
                                    v20013 = v20005;
                                } else {
                                    v20011 = 0.0f;
                                    v20012 = 0.0f;
                                    v20013 = 0.0f;
                                }
                            }
                            precise float v20015 = min(150.0f, v18835);
                            precise float v20026 = select((v19041 == 0.0f), 0.0f, (v19041 * (1.0f / v19042)));
                            precise float v20027 = exp2(((-1.44269502f * v19042) * v20015));
                            precise float v20030 = select((v19044 == 0.0f), 0.0f, (v19044 * (1.0f / v19045)));
                            precise float v20031 = (v20026 * v20013);
                            precise float v20032 = exp2(((-1.44269502f * v19045) * v20015));
                            precise float v20035 = select((v19047 == 0.0f), 0.0f, (v19047 * (1.0f / v19048)));
                            precise float v20037 = exp2(((-1.44269502f * v19048) * v20015));
                            precise float v20043 = (v20031 * saturate((1.0f - v20027)));
                            precise float v20046 = ((v20030 * v20012) * saturate((1.0f - v20032)));
                            precise float v20047 = ((v20035 * v20011) * saturate((1.0f - v20037)));
                            precise float v20072, v20073, v20074, v20075;
                            if (or(v16312, v18822)) {
                                v20072 = v20037;
                                v20073 = v20031;
                                v20074 = v20032;
                                v20075 = v20027;
                            } else {
                                precise float v20050 = (v16311 * -1.0f);
                                precise float v20053 = mad(-1.32249999f, mad((-v20050), v20050, 1.0f), 1.0f);
                                precise float v20058 = mad(-1.14999998f, v16311, (mad(1.14999998f, v20050, sqrt(v20053)) * -1.0f));
                                precise float v20059 = select((0.0f <= v20053), v20058, 0.0f);
                                precise float v20062 = select((abs(v20059) > 0.0f), 1.0f, 0.0f);
                                bool v20064 = (v20062 == 0.0f);
                                precise float v20065 = select(v20064, 0.0f, (v20062 * v20027));
                                precise float v20067 = select(v20064, 0.0f, (v20062 * v20032));
                                precise float v20069 = select(v20064, 0.0f, (v20062 * v20037));
                                v20072 = v20069;
                                v20073 = v20053;
                                v20074 = v20067;
                                v20075 = v20065;
                            }
                            precise float v20078 = (1.0f - max(9.99999975e-05f, (-v16311)));
                            precise float v20079 = (v20078 * v20078);
                            precise float v20082 = mad(((v20079 * v20079) * v20078), -0.980000019f, 0.980000019f);
                            precise float v20083 = select(v18831, v20082, v20073);
                            precise float v20086 = select(v18831, (v20082 * v20043), v20043);
                            precise float v20088 = select(v18831, (v20082 * v20046), v20046);
                            precise float v20090 = select(v18831, (v20082 * v20047), v20047);
                            v20092 = v20072;
                            v20093 = v20090;
                            v20094 = asuint(v20083);
                            v20095 = v20074;
                            v20096 = v20075;
                            v20097 = v20086;
                            v20098 = v20088;
                        } else {
                            v20092 = 1.0f;
                            v20093 = 0.0f;
                            v20094 = asuint(v16843);
                            v20095 = 1.0f;
                            v20096 = 1.0f;
                            v20097 = 0.0f;
                            v20098 = 0.0f;
                        }
                        precise float v20103 = mad(v20093, v18813, v18814);
                        precise float v20106 = (v20096 * v18816);
                        precise float v20107 = (v20092 * v18813);
                        precise float v20108 = select(v681, mad(v20096, v18818, v20097), mad(v20097, v18816, v18818));
                        precise float v20109 = select(v681, mad(v20092, v18814, v20093), v20103);
                        precise float v20110 = select(v681, mad(v20095, v18817, v20098), mad(v20098, v18815, v18817));
                        precise float v20111 = (v20095 * v18815);
                        precise float v20210, v20211, v20212, v20213, v20214, v20215;
                        if (v16312) {
                            float2 v20115 = records2.Load<float2>((600u + v251));
                            precise float v20118 = (v16310 - v20115.y);
                            precise float v20119 = (v16309 - v20115.x);
                            precise float v20124 = ((sqrt(mad(v20119, v20119, mad(v20118, v20118, v16324))) - v16313.z) - v16316.x);
                            if (0.0f < saturate((v20124 * v16316.z))) {
                                precise float v20130 = abs(v16287);
                                precise float v20131 = abs(v16286);
                                precise float v20132 = abs(v16311);
                                bool v20135 = and((v20132 >= v20130), (v20132 >= v20131));
                                bool v20136 = (v20131 >= v20130);
                                precise float v20137 = select(v20136, v16286, v16287);
                                precise float v20138 = select(v20135, v16311, v20137);
                                bool v20140 = (v16286 < 0.0f);
                                precise float v20141 = (-v16286);
                                precise float v20142 = (-v16311);
                                precise float v20143 = select(v20140, v20142, v16311);
                                precise float v20144 = select(v20136, v20143, v20141);
                                precise float v20145 = select(v20135, v20141, v20144);
                                bool v20146 = (v16311 < 0.0f);
                                bool v20147 = (v16287 < 0.0f);
                                precise float v20149 = select(v20146, (-v16287), v16287);
                                precise float v20150 = select(v20147, v16311, v20142);
                                precise float v20151 = select(v20136, v16287, v20150);
                                precise float v20152 = select(v20135, v20149, v20151);
                                precise float v20154 = (1.0f / abs((v20138 * 2.0f)));
                                uint v20155 = select(v20146, 5u, 4u);
                                uint v20156 = select(v20140, 3u, 2u);
                                uint v20157 = select(v20147, 1u, 0u);
                                uint v20158 = select(v20136, v20156, v20157);
                                uint v20159 = select(v20135, v20155, v20158);
                                precise float v20171 = mad(((v20152 * v20154) + 1.5f), 2.0f, -3.0f);
                                precise float v20172 = mad(((v20145 * v20154) + 1.5f), 2.0f, -3.0f);
                                precise float v20173 = (-v20171);
                                precise float v20174 = (-v20172);
                                bool v20175 = (v20159 == 1u);
                                precise float v20176 = select(v20175, -1.0f, 1.0f);
                                bool v20177 = (v20159 == 2u);
                                bool v20178 = (v20159 == 3u);
                                bool v20180 = (v20159 == 4u);
                                precise float v20182 = select(or(v20180, or(v20178, v20177)), v20171, v20176);
                                bool v20183 = (v20159 == 5u);
                                precise float v20184 = select(v20183, v20173, v20182);
                                precise float v20185 = select(v20177, 1.0f, v20174);
                                precise float v20186 = select(v20178, -1.0f, v20185);
                                precise float v20187 = select(v20175, v20171, v20173);
                                precise float v20188 = select(v20177, v20172, v20187);
                                precise float v20189 = select(v20178, v20174, v20188);
                                precise float v20190 = select(v20180, 1.0f, v20189);
                                precise float v20191 = select(v20183, -1.0f, v20190);
                                float4 v20192 = cubeMap26.SampleLevel(filter2, float3(v20184, v20186, v20191), 0.0f);
                                float4 v20196 = cubeMap27.SampleLevel(filter2, float3(v20184, v20186, v20191), 0.0f);
                                v20210 = mad(v20196.x, v20108, (historyScale * v20192.x));
                                v20211 = (v20196.z * v20107);
                                v20212 = (v20196.x * v20106);
                                v20213 = (v20196.y * v20111);
                                v20214 = mad(v20196.z, v20109, (historyScale * v20192.z));
                                v20215 = mad(v20196.y, v20110, (historyScale * v20192.y));
                            } else {
                                v20210 = v20108;
                                v20211 = v20107;
                                v20212 = v20106;
                                v20213 = v20111;
                                v20214 = v20109;
                                v20215 = v20110;
                            }
                        } else {
                            v20210 = v20108;
                            v20211 = v20107;
                            v20212 = v20106;
                            v20213 = v20111;
                            v20214 = v20109;
                            v20215 = v20110;
                        }
                        v20223 = mad(v20212, v16828, v20210);
                        v20224 = mad(v20213, v16829, v20215);
                        v20225 = asuint(mad(v20211, asfloat(v16830), v20214));
                        v20226 = v20094;
                        v20227 = asuint(v20103);
                    }
                    float3 v20233 = params3.Load<float3>((328u + ((biasWords.x >> 4u) & 12u)));
                    precise float v20240 = select(v349, 1.0f, 0.0f);
                    precise float v20244 = (mad((v20233.x + -1.0f), v20240, 1.0f) * v20223);
                    precise float v20246 = (mad((v20233.z + -1.0f), v20240, 1.0f) * asfloat(v20225));
                    precise float v20247 = (mad((v20233.y + -1.0f), v20240, 1.0f) * v20224);
                    bool v20248 = select(v16312, v681, true);
                    precise float v20763, v20764, v20765;
                    if (v20248) {
                        v20763 = v20246;
                        v20764 = v20244;
                        v20765 = v20247;
                    } else {
                        precise float v20250 = (10000.0f - v256.z);
                        precise float v20251 = (10000.0f - v256.x);
                        precise float v20252 = (10000.0f - v256.y);
                        precise float v20253 = (v16313.z + v20250);
                        precise float v20254 = (v20253 * v20253);
                        bool v20255 = (-0.0f < v16311);
                        precise float v20384, v20385, v20386, v20387, v20388, v20391;
                        uint v20389, v20390, v20392, v20393;
                        if (v20255) {
                            precise float v20259 = max(0.0f, v20250);
                            precise float v20262 = select((v20259 == 0.0f), 0.0f, (v20259 * (1.0f / v16311)));
                            uint v20266 = (biasWords.x & 12u);
                            float2 v20268 = params1.Load<float2>((1772u + v20266));
                            float2 v20272 = params1.Load<float2>((1760u + v20266));
                            float4 v20278 = image32.SampleLevel(filter2, float2(mad(v20272.x, mad(v20262, v16287, v20251), v20268.x), mad(v20272.y, mad(v20262, v16286, v20252), v20268.y)), 0.0f);
                            float2 v20285 = records2.Load<float2>((600u + v251));
                            precise float v20293 = (v20252 - v20285.y);
                            precise float v20294 = (v20251 - v20285.x);
                            precise float v20296 = mad(v20294, v20294, mad(v20293, v20293, v20254));
                            precise float v20303 = (historyScale * v20278.x);
                            precise float v20305 = (historyScale * v20278.y);
                            precise float v20307 = (historyScale * v20278.z);
                            if (0.0f >= saturate((((sqrt(v20296) - v16313.z) - v16316.x) * v16316.z))) {
                                v20384 = v16286;
                                v20385 = v16287;
                                v20386 = v20294;
                                v20387 = v20307;
                                v20388 = v20278.x;
                                v20389 = asuint(v20278.y);
                                v20390 = asuint(v20278.z);
                                v20391 = v20296;
                                v20392 = asuint(v20305);
                                v20393 = asuint(v20303);
                            } else {
                                precise float v20309 = (-v16311);
                                precise float v20310 = abs(v16287);
                                precise float v20311 = abs(v16286);
                                precise float v20312 = abs(v16311);
                                bool v20315 = and((v20312 >= v20310), (v20312 >= v20311));
                                bool v20316 = (v20311 >= v20310);
                                precise float v20317 = select(v20316, v16286, v16287);
                                precise float v20318 = select(v20315, v20309, v20317);
                                bool v20320 = (v16286 < 0.0f);
                                precise float v20321 = (-v16286);
                                precise float v20322 = select(v20320, v16311, v20309);
                                precise float v20323 = select(v20316, v20322, v20321);
                                precise float v20324 = select(v20315, v20321, v20323);
                                precise float v20326 = (1.0f / abs((v20318 * 2.0f)));
                                bool v20327 = (v20309 < 0.0f);
                                bool v20328 = (v16287 < 0.0f);
                                precise float v20330 = select(v20327, (-v16287), v16287);
                                precise float v20331 = select(v20328, v20309, v16311);
                                precise float v20332 = select(v20316, v16287, v20331);
                                precise float v20333 = select(v20315, v20330, v20332);
                                uint v20334 = select(v20327, 5u, 4u);
                                uint v20335 = select(v20320, 3u, 2u);
                                uint v20336 = select(v20328, 1u, 0u);
                                uint v20337 = select(v20316, v20335, v20336);
                                uint v20338 = select(v20315, v20334, v20337);
                                precise float v20343 = mad(((v20333 * v20326) + 1.5f), 2.0f, -3.0f);
                                precise float v20344 = mad(((v20324 * v20326) + 1.5f), 2.0f, -3.0f);
                                precise float v20345 = (-v20343);
                                precise float v20346 = (-v20344);
                                bool v20347 = (v20338 == 1u);
                                precise float v20348 = select(v20347, -1.0f, 1.0f);
                                bool v20349 = (v20338 == 2u);
                                bool v20350 = (v20338 == 3u);
                                bool v20352 = (v20338 == 4u);
                                precise float v20354 = select(or(v20352, or(v20350, v20349)), v20343, v20348);
                                bool v20355 = (v20338 == 5u);
                                precise float v20356 = select(v20355, v20345, v20354);
                                precise float v20357 = select(v20349, 1.0f, v20346);
                                precise float v20358 = select(v20350, -1.0f, v20357);
                                precise float v20359 = select(v20347, v20343, v20345);
                                precise float v20360 = select(v20349, v20344, v20359);
                                precise float v20361 = select(v20350, v20346, v20360);
                                precise float v20362 = select(v20352, 1.0f, v20361);
                                precise float v20363 = select(v20355, -1.0f, v20362);
                                float4 v20364 = cubeMap26.SampleLevel(filter2, float3(v20356, v20358, v20363), 0.0f);
                                float4 v20370 = cubeMap27.SampleLevel(filter2, float3(v20356, v20358, v20363), 0.0f);
                                precise float v20377 = mad(v20370.x, v20303, (historyScale * v20364.x));
                                precise float v20379 = mad(v20370.y, v20305, (historyScale * v20364.y));
                                precise float v20381 = mad(v20370.z, v20307, (historyScale * v20364.z));
                                v20384 = v20377;
                                v20385 = v20379;
                                v20386 = v20294;
                                v20387 = v20381;
                                v20388 = v20381;
                                v20389 = asuint(v20364.y);
                                v20390 = asuint(v20364.z);
                                v20391 = v20370.y;
                                v20392 = asuint(v20379);
                                v20393 = asuint(v20377);
                            }
                        } else {
                            v20384 = v16286;
                            v20385 = v16287;
                            v20386 = v20251;
                            v20387 = v20223;
                            v20388 = v16291;
                            v20389 = v16292;
                            v20390 = v16293;
                            v20391 = v20254;
                            v20392 = v20226;
                            v20393 = v20227;
                        }
                        precise float v20742;
                        uint v20743, v20744;
                        if (v20255) {
                            v20742 = v20387;
                            v20743 = v20392;
                            v20744 = v20393;
                        } else {
                            float2 v20396 = records2.Load<float2>((600u + v251));
                            precise float v20399 = (v20252 - v20396.y);
                            precise float v20400 = (v20386 - v20396.x);
                            precise float v20405 = ((sqrt(mad(v20400, v20400, mad(v20399, v20399, v20391))) - v16313.z) - v16316.x);
                            bool v20408 = (0.0f < saturate((v20405 * v16316.z)));
                            precise float v20409 = select(v20408, 0.0f, 1.0f);
                            precise float v20626, v20627, v20628;
                            if (0.0f >= v20409) {
                                v20626 = 0.0f;
                                v20627 = 0.0f;
                                v20628 = 0.0f;
                            } else {
                                uint4 v20412 = asuint(constants0[173u]);
                                float4 v20414 = constants0[174u];
                                precise float v20416 = float(v20412.w);
                                uint v20417 = asuint(v20416);
                                precise float v20418 = (1.0f / v20416);
                                uint v20419 = asuint(v20418);
                                precise float v20618, v20619, v20620;
                                if (10000.0f > (v20414.x * mad(v20418, 0.5f, 1.0f))) {
                                    v20618 = 0.0f;
                                    v20619 = 0.0f;
                                    v20620 = 0.0f;
                                } else {
                                    uint v20456;
                                    if ((((v20417 >> 23u) & 255u) - 1u) <= 250u) {
                                        uint v20429 = ((v20417 & 0x007fffffu) | 0x00800000u);
                                        precise float v20438 = ((asfloat((v20419 & 0x7fffffffu)) * asfloat((v20417 & 0x7f800000u))) * 1.1920929e-07f);
                                        precise float v20441 = round((float(int((v20429 * ((v20419 & 0x007fffffu) | 0x00800000u)))) * v20438));
                                        uint v20443 = (v20419 - uint(int(v20441)));
                                        uint v20447 = ((v20429 * ((v20443 & 0x007fffffu) | 0x00800000u)) << 1u);
                                        uint v20450 = select((int(v20447) > int(v20429)), 1u, 0u);
                                        uint v20453 = select((int(v20447) < int((0u - v20429))), 1u, 0u);
                                        v20456 = ((v20443 - v20450) + v20453);
                                    } else {
                                        v20456 = v20419;
                                    }
                                    precise float v20459 = (0.5f * v20388);
                                    precise float v20460 = (1.0f / v20414.x);
                                    uint v20463 = uint((4.29496678e+09f * asfloat(v20456)));
                                    precise float v20464 = mad(v20416, mad(v20386, v20460, 1.0f), -0.5f);
                                    precise float v20468 = mad(v20416, mad(v20252, v20460, 1.0f), -0.5f);
                                    uint v20469 = highProduct(v20463, ((0u - v20412.w) * v20463));
                                    uint v20471 = WaveReadLaneFirst(uint(int(v20464)));
                                    uint v20472 = (v20463 + v20469);
                                    uint v20473 = uint(int(v20468));
                                    precise float v20474 = asfloat(v20390);
                                    precise float v20475 = asfloat(v20389);
                                    uint v20478 = highProduct(v20471, v20472);
                                    precise float v20480 = frac(v20464);
                                    precise float v20482 = select((v20480 >= 1.0f), 0.99999994f, v20480);
                                    uint v20485 = (v20471 - (v20478 * v20412.w));
                                    uint v20490 = select((v20412.w <= v20485), (v20485 - v20412.w), v20485);
                                    uint v20491 = highProduct(v20473, v20472);
                                    uint v20496 = select((v20412.w <= v20490), (v20490 - v20412.w), v20490);
                                    uint v20497 = (v20473 - (v20491 * v20412.w));
                                    uint4 v20498 = asuint(constants0[177u]);
                                    uint v20504 = select((v20412.w <= v20497), (v20497 - v20412.w), v20497);
                                    precise float v20508 = (1.0f / ((abs(v20385) - v16311) + abs(v20384)));
                                    uint v20509 = select((v20412.w <= v20504), (v20504 - v20412.w), v20504);
                                    uint v20510 = (v20471 + 1u);
                                    uint v20512 = highProduct(v20510, v20472);
                                    precise float v20514 = frac(v20468);
                                    precise float v20516 = select((v20514 >= 1.0f), 0.99999994f, v20514);
                                    precise float v20518 = (1.0f - v20482);
                                    uint v20519 = (v20510 - (v20512 * v20412.w));
                                    uint v20523 = select((v20412.w <= v20519), (v20519 - v20412.w), v20519);
                                    precise float v20526 = float(v20498.x);
                                    uint v20529 = select((v20412.w <= v20523), (v20523 - v20412.w), v20523);
                                    uint v20530 = (v20473 + 1u);
                                    uint v20531 = highProduct(v20530, v20472);
                                    precise float v20533 = (mad((v20459 * (v20475 + v20474)), v20508, 0.5f) * v20526);
                                    precise float v20535 = (mad((v20459 * (v20474 - v20475)), v20508, 0.5f) * v20526);
                                    precise float v20536 = (-0.5f + v20526);
                                    uint v20539 = (v20530 - (v20531 * v20412.w));
                                    precise float v20540 = (1.0f / float((v20498.x * v20412.w)));
                                    precise float v20544 = max(min(v20535, 0.5f), min(max(v20535, 0.5f), v20536));
                                    precise float v20548 = max(min(v20533, 0.5f), min(max(v20533, 0.5f), v20536));
                                    uint v20552 = select((v20412.w <= v20539), (v20539 - v20412.w), v20539);
                                    precise float v20553 = mad(v20526, float(int(v20496)), v20548);
                                    precise float v20554 = mad(v20526, float(int(v20509)), v20544);
                                    precise float v20557 = mad(v20526, float(int(v20529)), v20548);
                                    uint v20558 = select((v20412.w <= v20552), (v20552 - v20412.w), v20552);
                                    precise float v20561 = select((v20553 == 0.0f), 0.0f, (v20553 * v20540));
                                    precise float v20565 = select((v20554 == 0.0f), 0.0f, (v20554 * v20540));
                                    precise float v20566 = mad(v20526, float(int(v20558)), v20544);
                                    precise float v20569 = select((v20557 == 0.0f), 0.0f, (v20557 * v20540));
                                    float4 v20570 = image19.SampleLevel(filter2, float2(v20561, v20565), 0.0f);
                                    precise float v20574 = (1.0f - v20516);
                                    precise float v20584 = select((v20566 == 0.0f), 0.0f, (v20566 * v20540));
                                    float4 v20585 = image19.SampleLevel(filter2, float2(v20569, v20565), 0.0f);
                                    precise float v20589 = (v20574 * v20518);
                                    precise float v20590 = (v20574 * v20482);
                                    float4 v20591 = image19.SampleLevel(filter2, float2(v20561, v20584), 0.0f);
                                    float4 v20595 = image19.SampleLevel(filter2, float2(v20569, v20584), 0.0f);
                                    precise float v20599 = (v20518 * v20516);
                                    precise float v20606 = (v20516 * v20482);
                                    precise float v20610 = mad(v20595.z, v20606, mad(v20591.z, v20599, mad(v20585.z, v20590, (v20570.z * v20589))));
                                    precise float v20611 = mad(v20595.y, v20606, mad(v20591.y, v20599, mad(v20585.y, v20590, (v20570.y * v20589))));
                                    precise float v20612 = mad(v20595.x, v20606, mad(v20591.x, v20599, mad(v20585.x, v20590, (v20570.x * v20589))));
                                    v20618 = (historyScale * v20610);
                                    v20619 = (historyScale * v20612);
                                    v20620 = (historyScale * v20611);
                                }
                                v20626 = (v20620 * v20409);
                                v20627 = (v20619 * v20409);
                                v20628 = (v20618 * v20409);
                            }
                            precise float v20635 = select(or(and((0.0f == v20628), and((0.0f == v20626), (0.0f == v20627))), v20408), 0.0f, 1.0f);
                            precise float v20713, v20714, v20715;
                            if (!(1.0f > v20635)) {
                                v20713 = v20626;
                                v20714 = v20627;
                                v20715 = v20628;
                            } else {
                                precise float v20638 = (-v16311);
                                precise float v20639 = abs(v20385);
                                precise float v20640 = abs(v20384);
                                precise float v20641 = abs(v16311);
                                bool v20644 = and((v20641 >= v20639), (v20641 >= v20640));
                                bool v20645 = (v20640 >= v20639);
                                precise float v20646 = select(v20645, v20384, v20385);
                                precise float v20647 = select(v20644, v20638, v20646);
                                bool v20649 = (v20384 < 0.0f);
                                precise float v20650 = (-v20384);
                                precise float v20651 = select(v20649, v16311, v20638);
                                precise float v20652 = select(v20645, v20651, v20650);
                                precise float v20653 = select(v20644, v20650, v20652);
                                bool v20654 = (v20638 < 0.0f);
                                bool v20655 = (v20385 < 0.0f);
                                precise float v20657 = select(v20654, (-v20385), v20385);
                                precise float v20658 = select(v20655, v20638, v16311);
                                precise float v20659 = select(v20645, v20385, v20658);
                                precise float v20660 = select(v20644, v20657, v20659);
                                uint v20661 = select(v20654, 5u, 4u);
                                uint v20662 = select(v20649, 3u, 2u);
                                uint v20663 = select(v20655, 1u, 0u);
                                uint v20664 = select(v20645, v20662, v20663);
                                uint v20665 = select(v20644, v20661, v20664);
                                precise float v20667 = (1.0f / abs((v20647 * 2.0f)));
                                precise float v20668 = (1.0f - v20635);
                                precise float v20680 = mad(((v20660 * v20667) + 1.5f), 2.0f, -3.0f);
                                precise float v20681 = mad(((v20653 * v20667) + 1.5f), 2.0f, -3.0f);
                                precise float v20682 = (-v20680);
                                precise float v20683 = (-v20681);
                                bool v20684 = (v20665 == 1u);
                                precise float v20685 = select(v20684, -1.0f, 1.0f);
                                bool v20686 = (v20665 == 2u);
                                bool v20687 = (v20665 == 3u);
                                bool v20689 = (v20665 == 4u);
                                precise float v20691 = select(or(v20689, or(v20687, v20686)), v20680, v20685);
                                bool v20692 = (v20665 == 5u);
                                precise float v20693 = select(v20692, v20682, v20691);
                                precise float v20694 = select(v20686, 1.0f, v20683);
                                precise float v20695 = select(v20687, -1.0f, v20694);
                                precise float v20696 = select(v20684, v20680, v20682);
                                precise float v20697 = select(v20686, v20681, v20696);
                                precise float v20698 = select(v20687, v20683, v20697);
                                precise float v20699 = select(v20689, 1.0f, v20698);
                                precise float v20700 = select(v20692, -1.0f, v20699);
                                float4 v20701 = cubeMap33.SampleLevel(filter2, float3(v20693, v20695, v20700), 0.0f);
                                v20713 = mad(historyScale, (v20701.y * v20668), v20626);
                                v20714 = mad(historyScale, (v20701.x * v20668), v20627);
                                v20715 = mad(historyScale, (v20701.z * v20668), v20628);
                            }
                            precise float v20718 = records2.Load<float>((1824u + v251));
                            precise float v20721 = records2.Load<float>((1832u + v251));
                            precise float v20723 = (1.0f / v20718);
                            uint v20724 = asuint(v20723);
                            uint v20727 = select(isinf(v20723), (0x7fffffffu & v20724), v20724);
                            precise float v20731 = mad(saturate((17320.5078f * asfloat(v20727))), (1.0f - v16321), v16321);
                            v20742 = (v20721 * (v20731 * v20715));
                            v20743 = asuint((v20721 * (v20731 * v20713)));
                            v20744 = asuint((v20721 * (v20731 * v20714)));
                        }
                        precise float v20753 = (1.0f - min(max((-v16311), 9.99999975e-05f), 1.0f));
                        precise float v20754 = (v20753 * v20753);
                        precise float v20757 = mad(((v20754 * v20754) * v20753), 0.980000019f, 0.0199999996f);
                        v20763 = mad(v20757, (v20742 - v20246), v20246);
                        v20764 = mad(v20757, (asfloat(v20744) - v20244), v20244);
                        v20765 = mad(v20757, (asfloat(v20743) - v20247), v20247);
                    }
                    v20777 = asuint(((v16289 * v16297) * v20763));
                    v20778 = asuint(((v16289 * v16298) * v20764));
                    v20779 = asuint(((v16289 * v16296) * v20765));
                }
                precise float sampleLuma = mad(0.0720999986f, asfloat(v20777), mad(0.212500006f, asfloat(v20778), (0.715399981f * asfloat(v20779))));
                float4 v20786 = image46.Load(int3(v474, v475, 0u));
                float4 meter = image39.Load(int3(0u, 0u, 0u));
                float4 v20799 = constants3[33u];
                precise float v20805 = mad(0.212500006f, (historyScale * v20786.x), (0.715399981f * (historyScale * v20786.y)));
                precise float historyLuma = mad(0.0720999986f, (historyScale * v20786.z), v20805);
                precise float v20815 = (1.0f / max(max(0.00999999978f, (sampleLuma * meter.x)), (historyLuma * meter.x)));
                uint v20818 = select((v20799.w <= ((abs((sampleLuma - historyLuma)) * abs(meter.x)) * v20815)), 0xffffffffu, 0u);
                requeueMask = v20818;
            } else {
                requeueMask = 0u;
            }
        } else {
            requeueMask = 0u;
        }
        // Only selected lanes participate. Reserve a single contiguous range
        // and retain their increasing lane order, even for sparse waves.
        if (requeueMask == 0xffffffffu) {
            uint count = WaveActiveCountBits(true);
            uint rank = WavePrefixCountBits(true);
            uint first = 0u;
            if (WaveIsFirstLane()) {
                uint slot = min(counterView & 0x0fffffffu, 999999u);
                storageView(slot).InterlockedAdd(72u + ((counterView >> 26u) & 12u), count, first);
            }
            uint dst = WaveReadLaneFirst(first) + rank;
            float key = asfloat((primary.y & 0x0fffffffu) | (primary.x << 29u));
            output1[min(dst, 0x07ffffffu)] = float4(key, asfloat(probeId), key, key);
            output0[sourceIndex] = asfloat(0xffffffffu).xxxx;
        }
    }
}
