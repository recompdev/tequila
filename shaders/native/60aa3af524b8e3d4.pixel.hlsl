// 60aa3af524b8e3d4 | Deferred lighting and packed irradiance
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 60aa3af524b8e3d4.pixel.dxil shaders/native/60aa3af524b8e3d4.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 60aa3af524b8e3d4.quad-mask-pixel.dxil shaders/native/60aa3af524b8e3d4.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 8ae30cb0c62db5f3
#else
// BINDS: 410568fb87aa797b
#endif
// Scalar v numbers follow the unmasked program to make rounding points and
// branch merges traceable. Keep the explicit mad chains and zero guards.
cbuffer UserData : register(b0, space0) { uint4 root[5]; }
cbuffer Camera : register(b128, space1) { float4 camera[4096]; }
cbuffer Scene : register(b129, space1) { float4 scene[4096]; }

SamplerState samp0 : register(s0, space0);
SamplerState samp1 : register(s1, space0);
SamplerState samp2 : register(s2, space0);
SamplerState samp3 : register(s3, space0);
SamplerState samp4 : register(s4, space0);

ByteAddressBuffer frame : register(t128, space1);
ByteAddressBuffer rays : register(t129, space1);
ByteAddressBuffer buffer130 : register(t130, space1);
ByteAddressBuffer buffer131 : register(t131, space1);
ByteAddressBuffer buffer132 : register(t132, space1);
ByteAddressBuffer descriptors : register(t252, space1);

ByteAddressBuffer lights : register(t0, space2);
ByteAddressBuffer data1 : register(t1, space2);
ByteAddressBuffer data2 : register(t2, space2);
ByteAddressBuffer data3 : register(t3, space2);
ByteAddressBuffer shadowOffsets : register(t4, space2);
ByteAddressBuffer layerTable : register(t5, space2);
ByteAddressBuffer materialTable : register(t6, space2);
ByteAddressBuffer data7 : register(t7, space2);
ByteAddressBuffer data8 : register(t8, space2);
Texture2D<float4> tex9 : register(t9, space2);
Texture2D<uint4> shadowTiles : register(t10, space2);
Texture2D<uint4> shadowAtlas : register(t11, space2);
Texture2D<float4> tex12 : register(t12, space2);
Texture2D<float4> tex13 : register(t13, space2);
Texture3D<uint4> lightGrid : register(t14, space2);
Texture2DArray<float4> tex15 : register(t15, space2);
Texture2D<float4> tex16 : register(t16, space2);
Texture2D<float4> tex17 : register(t17, space2); // Declared in the pack, never read.
Texture2D<float4> tex18 : register(t18, space2);
Texture2D<float4> tex19 : register(t19, space2);
Texture2D<float4> tex20 : register(t20, space2);
Texture2D<float4> tex21 : register(t21, space2);
Texture1D<float4> tex22 : register(t22, space2);
Texture2D<float4> surface : register(t23, space2);
Texture2D<float4> tex24 : register(t24, space2);
Texture2D<uint4> tiles : register(t25, space2);
Texture2D<float4> tex26 : register(t26, space2);
Texture2D<float4> baseColor : register(t27, space2);
Texture2D<float4> tex28 : register(t28, space2);
Texture2D<float4> responseMap : register(t29, space2);
Texture2D<float4> tex30 : register(t30, space2);
Texture2D<float4> tex31 : register(t31, space2);
Texture2D<float4> tex32 : register(t32, space2);
Texture2D<float4> depthMap : register(t33, space2);
Texture2D<float4> materials : register(t34, space2);
Texture2D<float4> tex35 : register(t35, space2);
Texture2D<float4> tex36 : register(t36, space2);
Texture2D<float4> encodedNormals : register(t37, space2);
Texture2D<float4> tex38 : register(t38, space2);
Texture2D<float4> tex39 : register(t39, space2);
Texture2D<float4> tex40 : register(t40, space2);
Texture2D<float4> tex41 : register(t41, space2);
Buffer<float4> data42 : register(t42, space2);

// A negative descriptor is a 16-byte offset in the shared buffer.
ByteAddressBuffer resolveBuffer(uint table, uint slot, out uint base)
{
    uint word = descriptors.Load(((table >> 5) << 2) + slot);
    bool sharedBuffer = asint(word) < 0;
    base = sharedBuffer ? word << 4 : 0u;
    uint index = min(sharedBuffer ? 606783u : word & 0x0fffffffu, 999999u);
    ByteAddressBuffer resource = ResourceDescriptorHeap[index];
    return resource;
}

// Only negative infinity changes sign. Preserve signed zero and NaN payloads.
float positiveInfRcp(float v)
{
    precise float r = 1.0f / v;
    return asuint(r) == 0xff800000u ? asfloat(0x7f800000u) : r;
}

// The grid's cell boundaries depend on the low bits of the reciprocal.
// Retain the mantissa residual and the final one-ulp rounding correction.
float gridRcp(float v)
{
    precise float r = 1.0f / v;
    uint bits = asuint(v);
    uint expBits = bits & 0x7f800000u;
    uint m = (bits & 0x007fffffu) | 0x00800000u;
    uint n = (asuint(r) & 0x007fffffu) | 0x00800000u;
    precise float scale = (abs(r) * asfloat(expBits)) * 1.1920928955078125e-7f;
    precise float residual = float(asint(m * n)) * scale;
    uint corrected = asuint(r) - asuint(int(round(residual)));
    uint trial = (corrected & 0x007fffffu) | 0x00800000u;
    int error = asint((m * trial) << 1);
    corrected -= uint(error > int(m));
    corrected += uint(error < -int(m));
    return ((expBits >> 23) - 1u <= 250u) ? asfloat(corrected) : r;
}

float cellFrac(float x)
{
    precise float f = frac(x);
    return f >= 1.0f ? asfloat(0x3f7fffffu) : f;
}

// One pair of four-corner samples. Before the xor shifts, keep the 24-bit
// multiplicands and the full 32-bit sums. After the shifts only the low
// 24 bits reach the float conversions, so intermediate masks are redundant.
struct CellSamples
{
    uint4 a, b;
};

CellSamples cellSamples(uint x, uint y)
{
    const uint mask = 0xffffffu;
    const uint multiplier = 12616645u;
    const uint increment = 1013904223u;
    uint seed = mad(x & mask, multiplier, 1640531513u);
    uint sx = mad(multiplier, x & mask, increment);
    uint sy = mad(multiplier, y & mask, increment);
    uint sz = mad(multiplier, seed & mask, increment);
    uint p = mad(sy & mask, sz & mask, sx);
    uint2 q = mad(p & mask, uint2(15614726u, 5876295u), sy);
    uint2 r = mad(p & mask, q & mask, uint2(0u - 1729215738u, 0u - 1822840249u));
    uint2 s = mad(q & mask, r & mask, sz);
    p ^= p >> 12;
    q ^= q >> 12;
    r ^= r >> 12;
    s ^= s >> 12;
    uint2 c0 = mad(q, s, p);
    uint2 c1 = mad(c0, r, q);
    uint2 c2 = mad(c0, c1, r);
    uint2 c3 = mad(c1, c2, s);
    CellSamples samples;
    samples.a = uint4(c0.x, c1.x, c2.x, c3.x) & mask;
    samples.b = uint4(c0.y, c1.y, c2.y, c3.y) & mask;
    return samples;
}

// Preserve X, Y, diagonal order. The sample count and sums exclude the
// same lanes, including when the center itself does not contribute.
float4 quadTotals(bool enabled, float3 value, out bool3 neighbors)
{
    uint flag = uint(enabled);
    neighbors.x = QuadReadAcrossX(flag) != 0u;
    neighbors.y = QuadReadAcrossY(flag) != 0u;
    neighbors.z = QuadReadAcrossDiagonal(flag) != 0u;
    precise float4 sum = enabled ? float4(value, 1.0f) : 0.0f;
    float3 x = QuadReadAcrossX(value);
    float3 y = QuadReadAcrossY(value);
    float3 d = QuadReadAcrossDiagonal(value);
    sum = neighbors.x ? float4(x, 1.0f) + sum : sum;
    sum = neighbors.y ? float4(y, 1.0f) + sum : sum;
    sum = neighbors.z ? float4(d, 1.0f) + sum : sum;
    return sum;
}

// Each shadow tile is either a constant or an index into the 8x8 atlas.
// Packed tiles store two adjacent 4-bit samples per byte.
float readShadow(uint id, uint2 pixel, uint shifts, uint packed, uint columns)
{
    uint bias = (shifts >> 20) & 12u;
    int2 offset = asint(shadowOffsets.Load2((id << 3) + bias) + pixel);
    uint code = shadowTiles.Load(int3(offset / 8, 0)).x;
    if (code <= 255u)
    {
        precise float inv = 1.0f / (packed != 0u ? 15.0f : 255.0f);
        return float(code) * inv;
    }

    // The source implements unsigned division with a reciprocal estimate,
    // two high products and two corrections. The other divisor is 1 or 2.
    uint index = code - 256u;
    uint row = index / max(columns, 1u);
    // Degenerate width: the saturated reciprocal is UINT_MAX, giving
    // mul_hi(index, UINT_MAX) followed by two unconditional increments.
    if (columns == 0u) row = max(index, 1u) + 1u;
    uint column = index - row * columns;
    uint2 uv = uint2((column << (3u - packed)) + ((pixel.x & 7u) >> packed),
                      (row << 3) | (pixel.y & 7u));
    uint sampleBits = shadowAtlas.Load(int3(uv, 0)).x;
    if (packed != 0u)
        return float((sampleBits >> ((pixel.x & 1u) << 2)) & 15u) * asfloat(0x3d888889u);
    return float(sampleBits) * asfloat(0x3b808081u);
}

float luma(float3 rgb)
{
    precise float y = mad(0.0721f, rgb.b, mad(0.2125f, rgb.r, 0.7154f * rgb.g));
    return y;
}

// Each row is 16-byte aligned. At or beyond the address cap the original
// four scalar clamps all select the very same word.
float4 materialRow(ByteAddressBuffer params, uint address)
{
    if (address >= 0x7fffffc0u)
        return params.Load<float>(0x7fffffc0u).xxxx;
    return params.Load<float4>(address);
}

float evaluateRow(float4 row, float luminance, float roughness)
{
    precise float2 endpoints = mad(row.yw - row.xz, luminance, row.xz);
    precise float value = mad(endpoints.y - endpoints.x, roughness, endpoints.x);
    return value;
}

// Rectangle solid angle. Accumulate the corner cosines as soon as the
// directions are available, before evaluating the polynomial on the edges.
float orderedDot(float3 a, float3 b)
{
    precise float d = mad(a.z, b.z, mad(a.x, b.x, a.y * b.y));
    return d;
}

float3 safeUnit(float3 v)
{
    precise float3 n = v * rsqrt(max(orderedDot(v, v), asfloat(0x00800000u)));
    return n;
}

float3 edgeNormal(float3 a, float3 b)
{
    precise float3 edge = mad(a.zxy, b.yzx, -(a.yzx * b.zxy));
    return safeUnit(edge);
}

float edgeAngle(float3 a, float3 b)
{
    precise float d = orderedDot(a, b);
    float x = abs(d);
    precise float p = mad(-0.0043601324f, x, 0.019467467f);
    p = mad(p, x, -0.045130268f);
    p = mad(p, x, 0.08797309f);
    p = mad(p, x, -0.21453293f);
    p = mad(p, x, 1.5707964f);
    precise float s = sqrt(1.0f - x);
    return d < 0.0f ? p * s : mad(-p, s, 3.1415927f);
}

float2 rectangleTerms(float3 delta, float3 axisU, float3 axisV, float3 normal)
{
    precise float3 a = safeUnit((delta - axisU) - axisV);
    precise float3 b = safeUnit((axisU - axisV) + delta);
    precise float3 c = safeUnit(axisV + (axisU + delta));
    precise float3 d = safeUnit(delta - (axisU - axisV));
    precise float cosine = saturate(orderedDot(normal, b)) + saturate(orderedDot(normal, a));
    cosine += saturate(orderedDot(normal, c));
    cosine += saturate(orderedDot(normal, d));

    float3 ab = edgeNormal(b, a);
    float3 bc = edgeNormal(c, b);
    float3 cd = edgeNormal(d, c);
    float3 da = edgeNormal(a, d);
    precise float omega = -6.2831855f + edgeAngle(ab, bc);
    omega += edgeAngle(bc, cd);
    omega += edgeAngle(cd, da);
    omega += edgeAngle(da, ab);
    return float2(max(0.0f, omega), cosine);
}

// Evaluate the same four-corner distribution for the three cell scales.
// Keep the two rows separate: the second uses the unrounded product in mad.
float cellCoverage(float2 uv, float exponent, float density, float tail, float logTail)
{
    CellSamples samples = cellSamples(uint(floor(uv.x)), uint(floor(uv.y)));
    precise float4 u = 5.9604645e-8f * float4(samples.a);
    precise float4 v = mad(1.1920929e-7f, float4(samples.b), -1.0f);
    precise float mean = density * (-1.0f + exponent);
    precise float4 k = floor(mad(v, sqrt(mean * tail), mean));
    precise float4 height = 1.0f + max(min(k, 0.0f), min(max(k, 0.0f), exponent));

    precise float probability = exp2(select(exponent == 0.0f, 0.0f, logTail * exponent));
    precise float cutoff = 1.0f - probability;
    precise float width = (0.1f * saturate(10.0f * cutoff)) * saturate(10.0f * probability);
    precise float4 coverage;
    if (1.0e-7f < width)
        coverage = saturate((-0.5f * (1.0f / width)) * (u - (width + cutoff)));
    else
        coverage = select(u < cutoff, 1.0f.xxxx, 0.0f.xxxx);

    float x = cellFrac(uv.x);
    float y = cellFrac(uv.y);
    precise float a = height.x * coverage.x;
    precise float b = height.y * coverage.y;
    precise float da = mad(height.z, coverage.z, -a);
    precise float db = mad(height.w, coverage.w, -b);
    precise float dy = mad(-da, x, mad(-height.x, coverage.x, mad(db, x, b)));
    precise float value = mad(dy, y, mad(da, x, a));
    return value;
}

struct CellGrid
{
    float2 offset0, offset1, offset2;
    float3 exponents, weights;
};

float filteredDistribution(float4 sums, bool3 neighbors, float2 projected, CellGrid grid)
{
    precise float invCount = 1.0f / sums.w;
    precise float3 avg = select(sums.xyz == 0.0f, 0.0f.xxx, invCount * sums.xyz);
    precise float ratio = select(avg.y == 0.0f, 0.0f, avg.y * (1.0f / avg.x));
    precise float density = avg.z * ratio;
    precise float tail = mad(-avg.z, ratio, 1.0f);
    float logTail = log2(tail);
    float invScale = gridRcp(avg.z);
    float2 p = abs(projected);
    // The first scale uses a fused offset. The others share a rounded product.
    precise float2 uv0 = mad(invScale, p, grid.offset0);
    precise float2 uv = select(p == 0.0f, 0.0f.xx, p * invScale);
    precise float value = cellCoverage(uv0, grid.exponents.x, density, tail, logTail) * grid.weights.x;
    value = mad(cellCoverage(uv + grid.offset1, grid.exponents.y, density, tail, logTail), grid.weights.y, value);
    value = mad(cellCoverage(uv + grid.offset2, grid.exponents.z, density, tail, logTail), grid.weights.z, value);

    // This second average always counts the center, even for a helper lane.
    float x = QuadReadAcrossX(value);
    float y = QuadReadAcrossY(value);
    float d = QuadReadAcrossDiagonal(value);
    precise float sum = select(neighbors.x, x + value, value);
    sum = select(neighbors.y, y + sum, sum);
    sum = select(neighbors.z, d + sum, sum);
    uint count = 1u + uint(neighbors.x) + uint(neighbors.y) + uint(neighbors.z);
    precise float scale = 4.0f * avg.x;
    precise float factor = select(scale == 0.0f, 0.0f, scale * invScale);
    precise float result = factor * (sum * (1.0f / float(count)));
    return result;
}

struct Targets
{
    float4 color : SV_Target0;
    uint packedLight : SV_Target1;
};

Targets main(float4 position : SV_Position)
{
    uint2 pixel = uint2(position.xy);
    // USER_ZERO keeps promoted root data dynamically indexed. The quad
    // mask occupies the word immediately before it in the masked layout.
#ifdef QUAD_MASK
    uint zero = root[4].x;
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if (((root[3 + zero].w >> lane) & 1u) == 0u) discard;
    uint shifts = root[4 + zero].y;
#else
    uint zero = root[3].w;
    uint shifts = root[4 + zero].x;
#endif
    uint2 tables = root[2 + zero].xy;
    uint frameBase = (shifts & 3u) << 2;
    uint rayBase = shifts & 12u;
    float2 invSize = rays.Load<float2>(76 + rayBase);
    uint2 tileBounds = frame.Load2(900 + frameBase);
    uint frameFlags = frame.Load(1804 + frameBase);
    float2 jitter = camera[6 + zero].xy;

    // Full resolution G-buffer and the 16-row material mask.
    float4 packedNormal = encodedNormals.Load(int3(pixel, 0));
    float4 albedo = baseColor.Load(int3(pixel, 0));
    float4 material = materials.Load(int3(pixel, 0));
    uint surfaceBits = asuint(surface.Load(int3(pixel, 0)).y);
    float4 response = responseMap.Load(int3(pixel, 0));
    uint tileBits = tiles.Load(int3(min(tileBounds - 1u, uint2(pixel.x, pixel.y >> 4)), 0)).x;
    float sceneZ = depthMap.Load(int3(pixel, 0)).x;
    bool disableLayer = (frameFlags & 0x200000u) == 0u;
    uint materialByte = uint(255.0f * albedo.a);
    uint materialID = (uint(255.0f * material.a) << 8) | uint(255.0f * material.b);

    // Two 12-bit octahedral components are interleaved across three bytes.
    uint3 bytes = uint3(255.0f * packedNormal.yzw);
    uint lo = (bytes.y << 8) | bytes.x;
    uint hi = ((lo | (bytes.z << 16)) >> 12) & 4095u;
    precise float2 oct = mad(asfloat(0x3a000801u), float2(lo & 4095u, hi), -1.0f);
    precise float z = (1.0f - abs(oct.x)) - abs(oct.y);
    float fold = saturate(-z);
    precise float2 n = select(oct >= 0.0f, -fold.xx, fold.xx) + oct;
    precise float len2 = mad(z, z, mad(n.x, n.x, n.y * n.y));
    precise float3 normal = float3(n, z) * rsqrt(max(len2, asfloat(0x00800000u)));
    precise float3 reflectance = (response.rgb * response.rgb) * mad(-response.rgb, response.rgb, 2.0f);

    // The source's second four-word load overlapped the first by one word.
    float4 row0 = rays.Load<float4>(16 + rayBase);
    float3 row1 = rays.Load<float3>(32 + rayBase);
    float4 row2 = rays.Load<float4>(44 + rayBase);
    precise float2 center = float2(pixel) + 0.5f;
    precise float ndcX = mad(center.x + center.x, invSize.x, -1.0f - jitter.x);
    precise float ndcY = mad(-(center.y + center.y), invSize.y, 1.0f) - jitter.y;
    precise float3 viewRay = mad(float3(row0.x, row0.w, row1.z), ndcX,
        mad(float3(row0.y, row1.x, row2.x), ndcY, float3(row0.z, row1.y, row2.y)));
    uint layerMask;
    if (disableLayer)
    {
        layerMask = 0u;
    }
    else
    {
        // Decode optional material and layer flags.
        uint kind = surfaceBits & 7u;
        uint weightBits = 0u;
        if (kind == 2u)
        {
            weightBits = asuint(float((materialByte >> 7) & 1u));
        }
        else if (kind == 0u || (kind & 3u) == 1u)
        {
            uint bias = (shifts >> 16) & 12u;
            uint address = min(materialID * 48u + 12u, 0x7fffffc0u - bias) + bias;
            uint layerID = materialTable.Load(address) >> 16;
            uint offset = (layerID << 5) + 24u + ((shifts >> 18) & 12u);
            uint weight = layerTable.Load(offset) & 255u;
            weightBits = asuint(0.003921569f * float(weight));
        }
        layerMask = weightBits;
    }

    // Reconstruct depth and intersect the view ray with the layer.
    bool hasLayerDepth = 0u != (tileBits & (1u << (15u & pixel.y)));
    precise float depthRange = row2.w - row2.z;
    precise float depthProduct = row2.w * row2.z;
    precise float v260 = asfloat((0x7fffffffu & asuint(sceneZ)));
    bool v264 = depthProduct == 0.0f;
    precise float viewDepth = select(v264, 0.0f, (depthProduct * (1.0f / mad(depthRange, v260, row2.z))));
    precise float worldZ = viewDepth * viewRay.z;
    precise float layerDepth;
    if (hasLayerDepth)
    {
        uint4 v270 = asuint(scene[(147u + zero)]);
        precise float v272 = asfloat(v270.x);
        bool v275 = (v272 < -1.0f) | (v272 > -1.0f);
        uint v282;
        if (v275)
        {
            v282 = v270.x;
        }
        else
        {
            uint4 v278 = asuint(scene[(116u + zero)]);
            v282 = v278.w;
        }
        precise float4 v286 = camera[(12u + zero)];
        precise float4 v290 = tex40.Load(int3(pixel.x, pixel.y, 0u));
        precise float4 v292 = tex28.Load(int3(pixel.x, pixel.y, 0u));
        bool v296 = (0.0f < v292.x) | (0.0f < v290.x);
        uint v322;
        if (v296)
        {
            bool v299 = v292.x > v290.x;
            uint v308;
            if (v299)
            {
                uint v305 = frame.Load<uint>((880u + frameBase));
                v308 = v305;
            }
            else
            {
                v308 = 0xc47a0000u;
            }
            if (v299)
            {
                v322 = v308;
            }
            else
            {
                precise float v316 = select(v264, 0.0f, (depthProduct * (1.0f / mad(depthRange, v290.x, row2.z))));
                uint v319 = asuint(mad(v316, viewRay.z, (-v286.z)));
                v322 = v319;
            }
        }
        else
        {
            v322 = 0xc47a0000u;
        }
        precise float v323 = asfloat(v322);
        uint v327 = select(((-1000.0f < v323) | (-1000.0f > v323)), v322, v282);
        precise float v331 = max(((v286.z - worldZ) + asfloat(v327)), 0.0001f);
        layerDepth = v331;
    }
    else
    {
        layerDepth = 0.0f;
    }
    // Propagate the nearest type-26 material across the quad, X before Y.
    bool otherMaterial = (materialByte & 31u) != 26u;
    uint missing = uint(otherMaterial);
    bool missX = QuadReadAcrossX(missing) != 0u;
    bool missY = QuadReadAcrossY(missing) != 0u;
    bool missD = QuadReadAcrossDiagonal(missing) != 0u;
    uint quadMaterial = otherMaterial ? 0u : uint(255.0f * response.a);
    uint diagonal = QuadReadAcrossDiagonal(quadMaterial);
    quadMaterial = (otherMaterial && missX && missY && !missD) ? diagonal : quadMaterial;
    uint acrossX = QuadReadAcrossX(quadMaterial);
    quadMaterial = (otherMaterial && !missX) ? acrossX : quadMaterial;
    uint acrossY = QuadReadAcrossY(quadMaterial);
    quadMaterial = (otherMaterial && missX && !missY) ? acrossY : quadMaterial;

    // Material overrides and normal-space response.
    precise float worldX = viewDepth * viewRay.x;
    precise float worldY = viewDepth * viewRay.y;
    uint4 v377 = asuint(scene[(115u + zero)]);
    uint4 v380 = asuint(scene[(116u + zero)]);
    precise float4 v385 = camera[(12u + zero)];
    precise float relativeX = worldX - v385.x;
    precise float relativeY = worldY - v385.y;
    bool v394 = (v377.w & 8u) == 0u;
    uint v521;
    uint v522;
    uint v523;
    uint v524;
    uint v525;
    uint v526;
    if (v394)
    {
        v521 = v380.z;
        v522 = v377.z;
        v523 = v377.y;
        v524 = v380.y;
        v525 = v377.x;
        v526 = v380.x;
    }
    else
    {
        uint params415Base;
        ByteAddressBuffer params415 = resolveBuffer(tables.x, 720u, params415Base);
        precise float4 v417 = params415.Load<float4>(params415Base);
        precise float4 v423 = params415.Load<float4>((params415Base + 16u));
        precise float v429 = relativeX - v423.x;
        precise float v431 = relativeX - v417.x;
        precise float v434 = v423.z * 0.5f;
        precise float v435 = v423.w * 0.5f;
        precise float v439 = select((v429 == 0.0f), 0.0f, (v429 * (1.0f / v423.z)));
        precise float v443 = select((v431 == 0.0f), 0.0f, (v431 * (1.0f / v417.z)));
        precise float v445 = mad((-(relativeY - v417.y)), (1.0f / v417.w), 1.0f);
        precise float v449 = mad((-(relativeY - v423.y)), (1.0f / v423.w), 1.0f);
        precise float4 v453 = tex31.SampleLevel(samp0, float2(v439, v449), 0.0f);
        precise float4 v458 = tex26.SampleLevel(samp0, float2(v443, v445), 0.0f);
        precise float4 v463 = tex38.SampleLevel(samp0, float2(v439, v449), 0.0f);
        precise float4 v468 = tex24.SampleLevel(samp0, float2(v443, v445), 0.0f);
        precise float v474 = abs(((relativeX - v434) - v423.x));
        precise float v478 = saturate(select((v474 == 0.0f), 0.0f, (v474 * (1.0f / v434))));
        precise float v479 = abs(((relativeY - v435) - v423.y));
        precise float v483 = saturate(select((v479 == 0.0f), 0.0f, (v479 * (1.0f / v435))));
        precise float v487 = saturate((5.0000005f * (-0.8f + max(v478, v483))));
        precise float v490 = (v487 * v487) * mad(-2.0f, v487, 3.0f);
        precise float v501 = mad(v490, (v458.w - v453.w), v453.w);
        precise float v505 = mad(v490, (v468.w - v463.w), v463.w);
        uint v508 = asuint((mad(v490, (v458.x - v453.x), v453.x) * v501));
        uint v510 = asuint((mad(v490, (v458.y - v453.y), v453.y) * v501));
        uint v512 = asuint((mad(v490, (v458.z - v453.z), v453.z) * v501));
        uint v514 = asuint((mad(v490, (v468.x - v463.x), v463.x) * v505));
        uint v516 = asuint((mad(v490, (v468.y - v463.y), v463.y) * v505));
        uint v518 = asuint((mad(v490, (v468.z - v463.z), v463.z) * v505));
        v521 = v518;
        v522 = v512;
        v523 = v510;
        v524 = v516;
        v525 = v508;
        v526 = v514;
    }
    bool v528 = (v377.w & 40u) != 40u;
    uint v556;
    uint v557;
    uint v558;
    uint v559;
    uint v560;
    uint v561;
    if (v528)
    {
        v556 = v521;
        v557 = v522;
        v558 = v523;
        v559 = v524;
        v560 = v525;
        v561 = v526;
    }
    else
    {
        uint v533 = asuint((asfloat(v377.x) * asfloat(v525)));
        uint v537 = asuint((asfloat(v377.y) * asfloat(v523)));
        uint v541 = asuint((asfloat(v377.z) * asfloat(v522)));
        uint v545 = asuint((asfloat(v380.x) * asfloat(v526)));
        uint v549 = asuint((asfloat(v380.y) * asfloat(v524)));
        uint v553 = asuint((asfloat(v380.z) * asfloat(v521)));
        v556 = v553;
        v557 = v541;
        v558 = v537;
        v559 = v549;
        v560 = v533;
        v561 = v545;
    }
    bool v563 = (v377.w & 16u) == 0u;
    uint v602;
    uint v603;
    uint v604;
    uint v605;
    uint v606;
    uint v607;
    if (v563)
    {
        v602 = v556;
        v603 = v557;
        v604 = v558;
        v605 = v559;
        v606 = v560;
        v607 = v561;
    }
    else
    {
        precise float4 v566 = scene[(112u + zero)];
        precise float4 v572 = scene[(113u + zero)];
        precise float v576 = asfloat(v560);
        precise float v578 = asfloat(v558);
        precise float v580 = asfloat(v557);
        precise float v582 = asfloat(v561);
        precise float v584 = asfloat(v559);
        precise float v586 = asfloat(v556);
        uint v589 = asuint(mad(v566.w, (v566.x - v576), v576));
        uint v591 = asuint(mad(v566.w, (v566.y - v578), v578));
        uint v593 = asuint(mad(v566.w, (v566.z - v580), v580));
        uint v595 = asuint(mad(v566.w, (v572.x - v582), v582));
        uint v597 = asuint(mad(v566.w, (v572.y - v584), v584));
        uint v599 = asuint(mad(v566.w, (v572.z - v586), v586));
        v602 = v599;
        v603 = v593;
        v604 = v591;
        v605 = v597;
        v606 = v589;
        v607 = v595;
    }

    // View direction and roughness inputs for the lighting terms.
    precise float peakAlbedo = max(asfloat(v607), asfloat(v606));
    precise float v619 = max(0.0f, (15.0f * albedo.b));
    precise float v620 = mad(albedo.r, 0.05859375f, 0.001953125f);
    precise float v621 = mad(albedo.g, 0.9375f, 0.03125f);
    precise float v622 = floor(v619);
    precise float v628 = max(asfloat(v602), asfloat(v603));
    precise float3 v634 = frame.Load<float3>((1588u + frameBase));
    precise float4 v638 = tex20.SampleLevel(samp1, float2(mad(0.0625f, v622, v620), v621), 0.0f);
    precise float v642 = mad(viewRay.z, viewRay.z, mad(viewRay.x, viewRay.x, (viewRay.y * viewRay.y)));
    precise float4 v643 = tex20.SampleLevel(samp1, float2(mad(0.0625f, (1.0f + v622), v620), v621), 0.0f);
    precise float v649 = max(asfloat(v605), asfloat(v604));
    precise float v652 = cellFrac(v619);
    precise float v655 = rsqrt(max(v642, 1.1754944e-38f));
    precise float v657 = mad(16.5f, reflectance.z, mad(16.5f, reflectance.x, (16.5f * reflectance.y)));
    precise float viewY = v655 * viewRay.y;
    precise float viewX = v655 * viewRay.x;
    precise float viewZ = v655 * viewRay.z;
    precise float v662 = saturate(((1.0f - packedNormal.x) + v634.x));
    precise float v663 = viewY * normal.y;
    precise float v670 = mad(viewZ, normal.z, mad(viewX, normal.x, v663)) * 2.0f;
    precise float v672 = mad((-viewZ), normal.z, mad((-viewX), normal.x, (-v663)));
    precise float roughness = mad(v634.z, (v634.y - v662), v662);
    precise float diffuseB = 0.31830987f * mad((v643.x - v638.x), v652, v638.x);
    precise float diffuseG = 0.31830987f * mad((v643.y - v638.y), v652, v638.y);
    precise float diffuseR = 0.31830987f * mad((v643.z - v638.z), v652, v638.z);
    precise float v703;
    if (v264)
    {
        v703 = 0.0f;
    }
    else
    {
        precise float v695 = (jitter.y + -1.0f) + (invSize.y * (center.y + center.y));
        precise float4 v697 = tex12.SampleLevel(samp1, float2(mad(ndcX, 0.5f, 0.5f), mad(v695, 0.5f, 0.5f)), 0.0f);
        precise float v701 = depthProduct * (1.0f / mad(depthRange, v697.x, row2.z));
        v703 = v701;
    }
    precise float v704 = v703 * viewRay.x;
    precise float v705 = v703 * viewRay.y;
    precise float v706 = v703 * viewRay.z;
    bool useMaterialRows = quadMaterial - 1u < 15u;
    precise float distributionScale;
    uint gridMode;
    uint gridParamB;
    uint gridParamA;
    if (useMaterialRows)
    {
        uint base;
        ByteAddressBuffer params = resolveBuffer(tables.x, 724u, base);
        uint start = base + quadMaterial * 48u;
        uint type = params.Load(min(start + 36u, 0x7fffffc0u));
        uint cellMode = 1u;
        float rowRoughness = roughness;
        if (type == 2u)
        {
            if (frame.Load<float>(1620u + frameBase) < 0.0f)
                cellMode = 0u;
            else if (!(frame.Load<float>(1616u + frameBase) >= 0.0f))
            {
                cellMode = 2u;
                rowRoughness = 0.0f;
            }
        }
        float luminance = luma(albedo.rgb);
        uint materialA = asuint(evaluateRow(materialRow(params, start), luminance, rowRoughness));
        uint materialB = asuint(evaluateRow(materialRow(params, start + 16u), luminance, rowRoughness));
        float scale = params.Load<float>(min(start + 32u, 0x7fffffc0u));
        precise float materialScale = 0.31830987f * max(1.0f, scale);
        distributionScale = materialScale;
        gridMode = cellMode;
        gridParamB = materialB;
        gridParamA = materialA;
    }
    else
    {
        distributionScale = 0.31830987f;
        gridMode = 1u;
        gridParamB = 0u;
        gridParamA = 0x3f800000u;
    }

    // Fine gradients are broadcast from lane zero. Keep the quad reads before the feature branch.
    precise float v842 = v704 - v385.x;
    precise float v843 = v705 - v385.y;
    precise float v844 = v706 - v385.z;
    precise float v845 = 1.0f - material.y;
    uint v848 = asuint(v843);
    precise float v850 = ddy_fine(v844);
    precise float v851 = QuadReadLaneAt(v850, 0u);
    precise float v852 = ddx_fine(v842);
    precise float v853 = QuadReadLaneAt(v852, 0u);
    precise float v854 = ddy_fine(v843);
    precise float v855 = QuadReadLaneAt(v854, 0u);
    precise float v856 = ddx_fine(v844);
    precise float v857 = QuadReadLaneAt(v856, 0u);
    precise float v858 = ddy_fine(v842);
    precise float v859 = QuadReadLaneAt(v858, 0u);
    precise float v861 = ddx_fine(v843);
    precise float v862 = QuadReadLaneAt(v861, 0u);
    precise float v865 = mad(v857, v859, (-(v853 * v851)));
    precise float v868 = mad(v862, v851, (-(v857 * v855)));
    precise float v871 = mad(v853, v855, (-(v862 * v859)));
    precise float v875 = ddx_fine(v704);
    precise float v876 = QuadReadLaneAt(v875, 0u);
    precise float v878 = abs(rsqrt(mad(v871, v871, mad(v868, v868, (v865 * v865)))));
    precise float v879 = abs(v871);
    precise float v883 = abs(v865);
    precise float v886 = select((v883 == 0.0f), 0.0f, (v883 * v878));
    precise float v887 = abs(v868);
    precise float v890 = select((v887 == 0.0f), 0.0f, (v887 * v878));
    uint v891 = QuadReadAcrossX(gridParamA);
    precise float v893 = max(max(v890, v886), select((v879 == 0.0f), 0.0f, (v878 * v879)));
    precise float v896 = asfloat(v891) + asfloat(gridParamA);
    bool v898 = v893 == v890;
    precise float v900 = ddy_fine(v705);
    precise float v901 = QuadReadLaneAt(v900, 0u);
    uint v902 = asuint(v901);
    precise float v903 = ddy_fine(v704);
    precise float v904 = QuadReadLaneAt(v903, 0u);
    precise float v906 = ddx_fine(v705);
    precise float v907 = QuadReadLaneAt(v906, 0u);
    uint v908 = asuint(v907);
    precise float v909 = ddx_fine(v706);
    precise float v910 = QuadReadLaneAt(v909, 0u);
    precise float v912 = ddy_fine(v706);
    precise float v913 = QuadReadLaneAt(v912, 0u);
    bool v917 = (v893 == v886) | v898;
    uint v921 = QuadReadAcrossX(select(v898, v902, asuint(v904)));
    uint v922 = QuadReadAcrossX(select(v898, v908, asuint(v876)));
    uint v923 = QuadReadAcrossX(select(v917, asuint(v910), v908));
    uint v925 = QuadReadAcrossX(select(v917, asuint(v913), v902));
    precise float v928 = asfloat(v921) + select(v898, v901, v904);
    precise float v932 = asfloat(v922) + select(v898, v907, v876);
    precise float v936 = asfloat(v923) + select(v917, v910, v907);
    uint v938 = QuadReadAcrossX(gridParamB);
    precise float v941 = asfloat(v925) + select(v917, v913, v901);
    uint v943 = QuadReadAcrossY(asuint(v896));
    uint v944 = QuadReadAcrossX(select(v898, v848, asuint(v842)));
    uint v945 = QuadReadAcrossY(asuint(v936));
    uint v946 = QuadReadAcrossY(asuint(v928));
    uint v947 = QuadReadAcrossX(select(v917, asuint(v844), v848));
    uint v948 = QuadReadAcrossY(asuint(v941));
    uint v949 = QuadReadAcrossY(asuint(v932));
    precise float v956 = asfloat(v947) + select(v917, v844, v843);
    precise float v960 = asfloat(v938) + asfloat(gridParamB);
    uint v962 = QuadReadAcrossX(gridMode);
    precise float v965 = asfloat(v944) + select(v898, v843, v842);
    uint v973 = min(gridMode, v962);
    precise float v974 = 0.25f * (asfloat(v945) + v936);
    precise float v975 = 0.25f * (asfloat(v946) + v928);
    uint v976 = QuadReadAcrossY(asuint(v960));
    uint v978 = QuadReadAcrossY(asuint(v956));
    uint v979 = QuadReadAcrossY(asuint(v965));
    precise float v980 = 0.25f * (asfloat(v948) + v941);
    precise float v981 = 0.25f * (asfloat(v949) + v932);
    precise float v985 = asfloat(v978) + v956;
    precise float v987 = mad(mad(0.25f, (v896 + asfloat(v943)), -1.0f), v845, 1.0f);
    precise float v989 = asfloat(v979) + v965;
    uint v991 = QuadReadAcrossY(v973);
    precise float v993 = mad(v980, v981, (-(v975 * v974)));
    precise float v994 = (12.5f * v845) * (v960 + asfloat(v976));
    bool validBasis = abs(v993) > 0.0f;
    precise float v1802;
    precise float v1803;
    precise float v1804;
    precise float v1805;
    precise float v1806;
    precise float v1807;
    precise float v1808;
    precise float v1809;
    precise float v1810;
    precise float v1811;
    precise float v1812;
    precise float v1813;
    uint hasGrid;
    if (validBasis)
    {
        // Build the procedural cell basis and interpolate its parameters.
        precise float v999 = 1.0f / v993;
        precise float v1002 = select((v980 == 0.0f), 0.0f, (v980 * v999));
        precise float v1003 = -v975;
        precise float v1006 = select((v1003 == 0.0f), 0.0f, (v1003 * v999));
        precise float v1007 = -v974;
        precise float v1010 = select((v1007 == 0.0f), 0.0f, (v1007 * v999));
        precise float v1013 = select((v981 == 0.0f), 0.0f, (v981 * v999));
        precise float v1017 = mad(v1010, v1010, (v1002 * v1002));
        precise float v1018 = mad(v1013, v1013, (v1006 * v1006));
        precise float v1019 = mad(v1010, v1013, (v1006 * v1002));
        precise float v1023 = buffer130.Load<float>((288u + ((shifts >> 2u) & 12u)));
        precise float v1025 = v1018 + v1017;
        precise float v1027 = 0.5000006f * v1025;
        precise float v1031 = sqrt(mad(v1027, v1027, mad(v1019, v1019, (-(v1018 * v1017)))));
        precise float v1033 = mad(0.5000006f, v1025, (-v1031));
        precise float v1034 = mad(0.5000006f, v1025, v1031);
        precise float v1039 = sqrt(v1034);
        precise float v1041 = mad((-v1013), v1013, mad((-v1006), v1006, v1033));
        precise float v1049 = rsqrt(max(mad(v1041, v1041, (v1019 * v1019)), 1.1754944e-38f));
        precise float v1050 = min(1024.0f, select((v1039 == 0.0f), 0.0f, (rsqrt(v1033) * v1039)));
        precise float v1053 = v1049 * v1019;
        precise float v1054 = v1041 * v1049;
        bool v1057 = -0.0f < v1054;
        precise float v1060 = -v1054;
        precise float v1063 = select((v1060 == 0.0f), 0.0f, (v1060 * (1.0f / v1053)));
        precise float v1065 = exp2(float(asint(asuint(int(log2(v1050))))));
        precise float v1067 = abs(v1063);
        bool v1068 = !(v1067 <= 1.0f);
        uint v1071 = select(v1068, asuint((1.0f / v1067)), (0x7fffffffu & asuint(v1063)));
        precise float v1072 = asfloat(v1071);
        precise float v1073 = v1072 * v1072;
        bool v1075 = 0.0f > v1053;
        precise float v1077 = mad(mad(mad(v1073, 0.0208351f, -0.085133f), v1073, 0.180141f), v1073, -0.3302995f);
        precise float v1078 = mad(v1077, v1073, 0.999866f);
        precise float v1084 = max(1.0f, v1065);
        uint v1086 = select(v1068, asuint(mad((-v1072), v1078, 1.5707964f)), asuint((v1072 * v1078)));
        precise float v1088 = max(v1065, 2.0f);
        precise float v1122 = gridRcp(v1084);
        precise float v1123 = v1050 - v1084;
        uint v1125 = select((!(0.0f <= v1063)), (v1086 ^ 0x80000000u), v1086);
        bool v1126 = -0.0f >= v1054;
        precise float v1127 = 1.0f / v1088;
        precise float v1129 = asfloat(v1125);
        bool v1136 = v1123 == 0.0f;
        precise float v1139 = saturate((select(v1136, 0.0f, ((-v1122) * v1123)) + 1.0f));
        uint v1141 = select((v1126 & v1075), asuint((3.1415927f + v1129)), v1125);
        bool v1142 = 0.0f == v1053;
        precise float v1143 = 1.5707964f * v1127;
        uint v1146 = select((v1075 & v1057), asuint((-3.1415927f + v1129)), v1141);
        precise float v1147 = log2(max(0.0001f, (v1023 * (rsqrt(v1034) * 0.5f))));
        precise float v1183 = gridRcp(v1143);
        uint v1185 = select((v1142 & v1126), 0x3fc90fdbu, select((v1142 & v1057), 0xbfc90fdbu, v1146));
        precise float v1188 = cellFrac(v1147);
        precise float v1189 = asfloat(v1185);
        uint v1193 = asuint(int(select((v1189 == 0.0f), 0.0f, (v1189 * v1183))));
        precise float v1194 = float(asint(v1193));
        precise float v1196 = v1194 * v1143;
        precise float v1198 = (0.5f + v1194) * v1143;
        bool v1200 = v1189 < v1198;
        uint v1201 = select(v1200, asuint(v1196), asuint(v1198));
        bool v1202 = 1.0f == v1084;
        precise float v1205 = saturate(select(v1136, 0.0f, (v1122 * v1123)));
        precise float v1206 = select(v1200, v1196, v1198);
        precise float v1207 = v1189 - v1206;
        uint v1209 = asuint((3.1415927f + v1206));
        precise float v1210 = mad(0.3926991f, v1127, v1206);
        precise float v1211 = mad(0.7853982f, v1127, v1206);
        precise float v1213 = saturate((v1207 * (1.2732395f * v1088)));
        precise float v1244;
        uint v1245;
        uint v1246;
        uint v1247;
        uint v1248;
        uint v1249;
        uint v1250;
        uint v1251;
        uint v1252;
        uint v1253;
        uint v1254;
        uint v1255;
        uint v1256;
        if (v1202)
        {
            bool v1222 = v1188 > v1139;
            uint v1236;
            uint v1237;
            uint v1238;
            uint v1239;
            uint v1240;
            uint v1241;
            if (v1222)
            {
                precise float v1227 = (-1.0f + v1188) + v1205;
                precise float v1231 = saturate(select((v1227 == 0.0f), 0.0f, ((1.0f / v1205) * v1227)));
                bool v1232 = v1231 <= v1213;
                uint v1233 = select(v1232, 0u, 0x3f800000u);
                uint v1234 = select(v1232, 0x3f800000u, 0u);
                v1236 = v1233;
                v1237 = v1234;
                v1238 = v1234;
                v1239 = v1233;
                v1240 = 0u;
                v1241 = 0x3f800000u;
            }
            else
            {
                v1236 = 0u;
                v1237 = 0u;
                v1238 = 0x3f800000u;
                v1239 = 0x3f800000u;
                v1240 = 0x3f800000u;
                v1241 = 0u;
            }
            precise float v1242 = v1213 * v1205;
            v1244 = v1242;
            v1245 = v1236;
            v1246 = v1241;
            v1247 = v1237;
            v1248 = v1241;
            v1249 = v1236;
            v1250 = v1238;
            v1251 = v1239;
            v1252 = 0x3f800000u;
            v1253 = v1240;
            v1254 = v1241;
            v1255 = 0u;
            v1256 = v1237;
        }
        else
        {
            uint v1215 = asuint(v985);
            uint v1216 = asuint(v987);
            uint v1217 = asuint(v989);
            uint v1218 = asuint(v1123);
            uint v1219 = asuint(v1139);
            uint v1220 = asuint(v1207);
            v1244 = v1213;
            v1245 = v1220;
            v1246 = asuint(v1122);
            v1247 = v1201;
            v1248 = v1218;
            v1249 = v1209;
            v1250 = v1216;
            v1251 = v1215;
            v1252 = v1217;
            v1253 = 0u;
            v1254 = 0u;
            v1255 = v1219;
            v1256 = 0u;
        }
        uint v1406;
        uint v1407;
        uint v1408;
        uint v1409;
        uint v1410;
        uint v1411;
        uint v1412;
        uint v1413;
        uint v1414;
        uint v1415;
        uint v1416;
        uint v1417;
        if (v1202)
        {
            v1406 = v1245;
            v1407 = v1246;
            v1408 = v1247;
            v1409 = v1248;
            v1410 = v1249;
            v1411 = v1250;
            v1412 = v1251;
            v1413 = v1252;
            v1414 = v1253;
            v1415 = v1254;
            v1416 = v1255;
            v1417 = v1256;
        }
        else
        {
            bool v1261 = ((v1244 + v1244) < v1205) & (0.5f > v1244);
            uint v1290;
            uint v1291;
            uint v1292;
            uint v1293;
            uint v1294;
            uint v1295;
            uint v1296;
            uint v1297;
            uint v1298;
            uint v1299;
            if (v1261)
            {
                bool v1267 = v1188 > asfloat(v1255);
                uint v1286;
                uint v1287;
                uint v1288;
                if (v1267)
                {
                    precise float v1270 = v1244 + v1244;
                    precise float v1272 = 1.0f / v1205;
                    precise float v1273 = (-1.0f + v1188) + v1205;
                    bool v1282 = saturate(select((v1273 == 0.0f), 0.0f, (v1272 * v1273))) <= saturate(select((v1270 == 0.0f), 0.0f, (v1270 * v1272)));
                    uint v1283 = select(v1282, 0x3f000000u, 0u);
                    uint v1284 = select(v1282, 0u, 0x3f800000u);
                    v1286 = v1283;
                    v1287 = v1284;
                    v1288 = 0x3f800000u;
                }
                else
                {
                    v1286 = 0u;
                    v1287 = 0u;
                    v1288 = 0u;
                }
                v1290 = 0u;
                v1291 = 0u;
                v1292 = v1286;
                v1293 = v1287;
                v1294 = v1288;
                v1295 = 0x3f000000u;
                v1296 = 0x3f800000u;
                v1297 = 0x3f800000u;
                v1298 = v1288;
                v1299 = 0u;
            }
            else
            {
                uint v1264 = asuint((v1244 + v1244));
                v1290 = v1264;
                v1291 = v1246;
                v1292 = v1247;
                v1293 = v1248;
                v1294 = v1249;
                v1295 = v1250;
                v1296 = v1252;
                v1297 = v1253;
                v1298 = v1254;
                v1299 = v1255;
            }
            uint v1394;
            uint v1395;
            uint v1396;
            uint v1397;
            uint v1398;
            uint v1399;
            uint v1400;
            uint v1401;
            uint v1402;
            uint v1403;
            if (v1261)
            {
                v1394 = v1290;
                v1395 = v1291;
                v1396 = v1292;
                v1397 = v1293;
                v1398 = v1294;
                v1399 = v1295;
                v1400 = v1296;
                v1401 = v1297;
                v1402 = v1298;
                v1403 = v1299;
            }
            else
            {
                precise float v1302 = mad((-0.5f + v1244), -2.0f, 1.0f);
                bool v1303 = v1302 > v1205;
                uint v1352;
                uint v1353;
                uint v1354;
                uint v1355;
                uint v1356;
                uint v1357;
                uint v1358;
                uint v1359;
                uint v1360;
                uint v1361;
                if (v1303)
                {
                    precise float v1310 = asfloat(v1299);
                    bool v1311 = !(v1188 < v1310);
                    uint v1344;
                    uint v1345;
                    uint v1346;
                    uint v1347;
                    uint v1348;
                    uint v1349;
                    uint v1350;
                    if (v1311)
                    {
                        v1344 = 0x3f800000u;
                        v1345 = 0u;
                        v1346 = 0x3f000000u;
                        v1347 = 0x3f800000u;
                        v1348 = 0x3f000000u;
                        v1349 = 0x3f800000u;
                        v1350 = 0x3f800000u;
                    }
                    else
                    {
                        precise float v1314 = mad(v1310, -0.5f, 0.5f);
                        precise float v1317 = mad(v1310, 0.5f, 0.5f) - v1314;
                        precise float v1318 = v1244 - v1314;
                        precise float v1329 = select((v1188 == 0.0f), 0.0f, (positiveInfRcp(v1310) * v1188));
                        precise float v1335 = select((v1318 == 0.0f), 0.0f, (positiveInfRcp(v1317) * v1318));
                        bool v1337 = saturate(v1329) <= saturate(v1335);
                        uint v1338 = select(v1337, 0x3f800000u, 0u);
                        uint v1339 = select(v1337, 0x3f000000u, 0x3f800000u);
                        uint v1340 = select(v1337, 0u, 0x3f800000u);
                        uint v1341 = select(v1337, 0x3f800000u, 0x3f000000u);
                        v1344 = v1341;
                        v1345 = v1340;
                        v1346 = v1338;
                        v1347 = v1340;
                        v1348 = v1339;
                        v1349 = v1338;
                        v1350 = 0u;
                    }
                    v1352 = v1344;
                    v1353 = v1345;
                    v1354 = v1346;
                    v1355 = v1347;
                    v1356 = v1347;
                    v1357 = v1348;
                    v1358 = v1349;
                    v1359 = 0u;
                    v1360 = v1350;
                    v1361 = 0u;
                }
                else
                {
                    precise float v1305 = -0.5f + v1244;
                    uint v1307 = asuint(v1302);
                    uint v1308 = asuint((v1305 + v1305));
                    v1352 = v1308;
                    v1353 = v1307;
                    v1354 = v1292;
                    v1355 = v1293;
                    v1356 = v1294;
                    v1357 = v1295;
                    v1358 = v1296;
                    v1359 = v1297;
                    v1360 = v1298;
                    v1361 = v1299;
                }
                if (v1303)
                {
                    v1394 = v1352;
                    v1395 = v1353;
                    v1396 = v1354;
                    v1397 = v1355;
                    v1398 = v1356;
                    v1399 = v1357;
                    v1400 = v1358;
                    v1401 = v1359;
                    v1402 = v1360;
                    v1403 = v1361;
                }
                else
                {
                    bool v1364 = !(v1188 > asfloat(v1361));
                    uint v1386;
                    uint v1387;
                    uint v1388;
                    uint v1389;
                    uint v1390;
                    if (v1364)
                    {
                        v1386 = 0u;
                        v1387 = 0x3f800000u;
                        v1388 = 0u;
                        v1389 = 0u;
                        v1390 = 0x3f800000u;
                    }
                    else
                    {
                        precise float v1368 = 1.0f / v1205;
                        precise float v1369 = (-1.0f + v1188) + v1205;
                        precise float v1371 = (-1.0f + v1205) + asfloat(v1352);
                        bool v1380 = saturate(select((v1369 == 0.0f), 0.0f, (v1368 * v1369))) <= saturate(select((v1371 == 0.0f), 0.0f, (v1368 * v1371)));
                        uint v1381 = select(v1380, 0x3f800000u, 0u);
                        uint v1382 = select(v1380, 0u, 0x3f800000u);
                        uint v1383 = select(v1380, 0x3f800000u, 0x3f000000u);
                        v1386 = v1381;
                        v1387 = v1383;
                        v1388 = 0x3f800000u;
                        v1389 = v1382;
                        v1390 = v1382;
                    }
                    v1394 = 0x3f800000u;
                    v1395 = v1386;
                    v1396 = v1387;
                    v1397 = v1388;
                    v1398 = v1389;
                    v1399 = 0x3f000000u;
                    v1400 = 0x3f800000u;
                    v1401 = v1390;
                    v1402 = v1388;
                    v1403 = 0x3f800000u;
                }
            }
            v1406 = v1394;
            v1407 = v1395;
            v1408 = v1396;
            v1409 = v1397;
            v1410 = v1398;
            v1411 = v1399;
            v1412 = v1400;
            v1413 = v1400;
            v1414 = v1401;
            v1415 = v1402;
            v1416 = v1403;
            v1417 = 0u;
        }
        uint v1418 = asuint(int(v1147));
        precise float v1422 = float(asint(v1418));
        precise float v1423 = float(asint((1u + v1418)));
        precise float v1424 = exp2(v1422);
        precise float v1425 = exp2(v1423);
        precise float v1426 = 32.0f * v987;
        precise float v1427 = 0.25f * v989;
        precise float v1428 = 0.25f * v985;
        precise float v1434 = floor(center.x);
        precise float v1435 = floor(center.y);
        precise float v1436 = asfloat(v1406);
        precise float v1437 = v1436 - v1244;
        precise float v1438 = asfloat(v1407);
        precise float v1440 = asfloat(v1412);
        uint v1451 = (uint(mad(-2.0f, trunc((0.5f * v1434)), v1434)) << 1u) + uint(mad(-2.0f, trunc((0.5f * v1435)), v1435));
        bool v1452 = 1u == v1451;
        bool v1453 = 2u == v1451;
        bool v1454 = 3u == v1451;
        precise float v1461 = asfloat(v1416) - v1436;
        precise float v1463 = asfloat(v1413) - v1438;
        uint v1464 = select(v1454, v1407, select(v1453, v1413, select(v1452, v1414, v1415)));
        uint v1469 = uint(asfloat(v1464));
        uint v1470 = select(v1454, v1406, select(v1453, v1411, select(v1452, v1416, v1408)));
        precise float v1472 = asfloat(v1470);
        uint v1474 = uint((v1472 + v1472));
        uint v1478 = select((1u == v1474), asuint(v1210), select((0.0f >= v1206), v1209, v1201));
        precise float v1481 = asfloat(v1408) - v1436;
        uint v1486 = select(((0u == v1469) & v1202), 0u, select((2u == v1474), asuint(v1211), v1478));
        precise float v1494 = asfloat(v1410) - v1440;
        uint v1496 = select(v1454, v1412, select(v1453, v1410, select(v1452, v1409, v1417)));
        precise float v1497 = asfloat(select((3u != v1474), v1486, 0u));
        precise float v1501 = trunc((0.15915494f * v1497));
        bool v1502 = 1u == uint(asfloat(v1496));
        precise float v1504 = mad(v1497, 0.15915494f, (-v1501));
        precise float v1506 = select((1u == v1469), (v1084 + v1084), v1084);
        precise float v1507 = 0.1031f * v1506;
        precise float v1510 = (v1504 - round(v1504)) * 6.2831855f;
        precise float v1511 = sin(v1510);
        precise float v1512 = 0.1031f * mad(-6.2831855f, v1501, v1497);
        precise float v1513 = select(v1502, v1425, v1424);
        precise float v1516 = 0.1031f * select(v1502, v1423, v1422);
        precise float v1519 = cellFrac(v1507);
        precise float v1520 = cos(v1510);
        precise float v1523 = cellFrac(v1512);
        precise float v1526 = cellFrac(v1516);
        precise float v1532 = select(v1502, (v1425 * v1425), (v1424 * v1424)) * v1506;
        precise float v1533 = mad(v1520, v1427, (v1511 * v1428));
        precise float v1535 = mad(v1520, v1428, (-(v1511 * v1427)));
        precise float v1542 = 1.0f / (asfloat(v1411) - v1436);
        precise float v1546 = select((v1535 == 0.0f), 0.0f, (v1535 * (1.0f / (v1506 * v1513))));
        precise float v1549 = mad(-0.57735026f, v1546, select((v1533 == 0.0f), 0.0f, (v1533 * (1.0f / v1513))));
        precise float v1550 = mad(v1519, (33.33f + v1526), mad(v1526, (33.33f + v1519), (v1523 * (33.33f + v1523))));
        precise float v1551 = 1.1547005f * v1546;
        precise float v1557 = select((v1494 == 0.0f), 0.0f, (v1494 * v1542));
        precise float v1560 = cellFrac(v1549);
        precise float v1565 = cellFrac(v1551);
        precise float v1569 = mad(2.0f, v1550, (v1523 + v1526)) * (v1550 + v1519);
        precise float v1570 = -select((v1463 == 0.0f), 0.0f, (v1463 * v1542));
        uint v1572 = asuint(int(floor(v1549)));
        precise float v1573 = (1.0f - v1560) - v1565;
        uint v1574 = asuint(int(floor(v1551)));
        precise float v1578 = mad(v1570, v1481, (asfloat(v1415) - v1438));
        precise float v1579 = mad(v1570, v1437, (v1438 - v1205));
        precise float v1581 = 1.0f / mad(v1570, v1461, (asfloat(v1414) - v1438));
        precise float v1583 = -v1557;
        precise float v1584 = mad(v1583, v1461, (asfloat(v1409) - v1440));
        precise float v1588 = select((-0.0f < v1573), 0.0f, 1.0f);
        uint v1589 = asuint(int(v1588));
        uint v1592 = mad(0xc083c5u, (uint((4.2949673e+09f * cellFrac(v1569))) & 0xffffffu), 0x3c6ef35fu);
        precise float v1595 = select((v1584 == 0.0f), 0.0f, (v1584 * v1581));
        uint v1598 = asuint(int((1.0f - v1588)));
        precise float v1600 = mad((-v1578), v1595, mad(v1583, v1481, (asfloat(v1417) - v1440)));
        precise float v1601 = mad(v1579, v1595, mad(v1557, v1437, (v1188 - v1440)));
        uint v1603 = mad(0xc083c5u, ((v1589 + v1572) & 0xffffffu), 0x3c6ef35fu);
        uint v1605 = mad(0xc083c5u, ((v1589 + v1574) & 0xffffffu), 0x3c6ef35fu);
        precise float v1608 = 1.0f / v1600;
        uint v1609 = v1605 & 0xffffffu;
        uint v1610 = v1592 & 0xffffffu;
        uint v1611 = mad(v1609, v1610, v1603);
        uint v1613 = mad(0xc083c5u, ((v1598 + v1574) & 0xffffffu), 0x3c6ef35fu);
        uint v1615 = mad(0xc083c5u, ((v1598 + v1572) & 0xffffffu), 0x3c6ef35fu);
        uint v1616 = v1611 & 0xffffffu;
        uint v1617 = mad(v1616, v1610, v1605);
        uint v1619 = mad((v1613 & 0xffffffu), v1610, v1603);
        uint v1620 = mad(v1609, v1610, v1615);
        uint v1623 = v1619 & 0xffffffu;
        uint v1624 = mad(v1623, v1610, v1613);
        uint v1625 = v1620 & 0xffffffu;
        uint v1626 = mad(v1625, v1610, v1605);
        uint v1628 = mad(v1616, (v1617 & 0xffffffu), v1592);
        uint v1630 = (v1617 >> 12u) ^ v1617;
        uint v1632 = mad(v1623, (v1624 & 0xffffffu), v1592);
        uint v1635 = mad(v1625, (v1626 & 0xffffffu), v1592);
        uint v1644 = (v1628 >> 12u) ^ v1628;
        uint v1645 = (v1626 >> 12u) ^ v1626;
        uint v1646 = (v1635 >> 12u) ^ v1635;
        uint v1647 = (v1624 >> 12u) ^ v1624;
        uint v1648 = (v1632 >> 12u) ^ v1632;
        precise float v1651 = select((v1601 == 0.0f), 0.0f, (v1601 * v1608));
        uint v1653 = v1644 & 0xffffffu;
        uint v1656 = v1646 & 0xffffffu;
        uint v1661 = v1648 & 0xffffffu;
        precise float v1663 = mad(v1651, v1578, v1579);
        uint v1664 = 0xffffffu & mad((v1630 & 0xffffffu), v1653, ((v1611 >> 12u) ^ v1611));
        uint v1665 = 0xffffffu & mad((v1645 & 0xffffffu), v1656, ((v1620 >> 12u) ^ v1620));
        uint v1666 = 0xffffffu & mad((v1647 & 0xffffffu), v1661, ((v1619 >> 12u) ^ v1619));
        precise float v1667 = -v1663;
        precise float v1670 = select((v1667 == 0.0f), 0.0f, (v1667 * v1581));
        precise float v1676 = mad(1.1920929e-07f, float(v1664), -1.0f);
        precise float v1679 = mad(1.1920929e-07f, float(v1666), -1.0f);
        precise float v1681 = mad(1.1920929e-07f, float(v1665), -1.0f);
        precise float v1683 = mad(v1651, v1481, mad(v1670, v1461, v1437));
        precise float v1684 = abs(v1676);
        precise float v1688 = abs(v1679);
        precise float v1690 = abs(v1681);
        precise float v1692 = -v1683;
        precise float v1696 = max(0.0f, (-0.247836f + v1684));
        precise float v1697 = mad(v1683, v1542, mad(v1663, v1581, mad((-v1601), v1608, 1.0f)));
        precise float v1698 = max(0.0f, (-0.247836f + v1688));
        precise float v1699 = max(0.0f, (-0.247836f + v1690));
        precise float v1700 = select(v1453, select((v1692 == 0.0f), 0.0f, (v1692 * v1542)), select(v1452, v1670, v1651));
        precise float v1704 = select(v1454, v1697, v1700);
        precise float v1706 = mad(v1588, 2.0f, -1.0f);
        precise float v1712 = -v1706;
        precise float v1715 = v1573 * v1706;
        uint v1716 = select((abs(v1676) > 0.0f), (0x3f800000u | (0x80000000u & asuint(v1676))), 0u);
        uint v1727 = select((abs(v1679) > 0.0f), (0x3f800000u | (0x80000000u & asuint(v1679))), 0u);
        uint v1730 = mad(v1664, v1653, v1630) & 0xffffffu;
        precise float v1733 = -(0.256091f * log2(mad(-1.76662f, (v1696 * v1696), 1.0f)));
        precise float v1736 = -(0.256091f * log2(mad(-1.76662f, (v1698 * v1698), 1.0f)));
        precise float v1740 = -(0.256091f * log2(mad(-1.76662f, (v1699 * v1699), 1.0f)));
        uint v1743 = select((abs(v1681) > 0.0f), (0x3f800000u | (0x80000000u & asuint(v1681))), 0u);
        precise float v1745 = mad((mad(1.2533141f, v1684, v1733) * v994), asfloat(v1716), v1426);
        precise float v1748 = mad((mad(1.2533141f, v1688, v1736) * v994), asfloat(v1727), v1426);
        precise float v1752 = mad((mad(1.2533141f, v1690, v1740) * v994), asfloat(v1743), v1426);
        uint v1763 = mad(v1666, v1661, v1647) & 0xffffffu;
        uint v1766 = mad(v1665, v1656, v1645) & 0xffffffu;
        precise float v1773 = exp2((1.442695f * min(max(v1745, 0.0f), 50.0f))) * v1532;
        precise float v1777 = exp2((1.442695f * min(max(v1748, 0.0f), 50.0f))) * v1532;
        precise float v1778 = exp2((1.442695f * min(max(v1752, 0.0f), 50.0f))) * v1532;
        precise float v1779 = max(0.0001f, v1777);
        precise float v1780 = 3.0517578e-05f * float(v1730);
        precise float v1782 = max(0.0001f, v1773);
        precise float v1783 = max(0.0001f, v1778);
        precise float v1784 = 3.0517578e-05f * float((0xffffffu & mad(v1664, v1730, v1644)));
        precise float v1786 = 3.0517578e-05f * float(v1763);
        precise float v1787 = 3.0517578e-05f * float(v1766);
        precise float v1788 = 3.0517578e-05f * float((0xffffffu & mad(v1666, v1763, v1648)));
        precise float v1789 = 3.0517578e-05f * float((0xffffffu & mad(v1665, v1766, v1646)));
        precise float v1792 = v1782 * v1704;
        precise float v1793 = v1779 * v1704;
        precise float v1794 = v1783 * v1704;
        precise float v1798 = select((v1715 == 0.0f), 0.0f, (v1715 * (1.0f / (-v1782))));
        precise float v1799 = (1.0f / v1779) * mad(v1565, v1712, v1588);
        precise float v1800 = (1.0f / v1783) * mad(v1712, v1560, v1588);
        v1802 = v1780;
        v1803 = v1794;
        v1804 = v1784;
        v1805 = v1786;
        v1806 = v1787;
        v1807 = v1788;
        v1808 = v1789;
        v1809 = v1792;
        v1810 = v1798;
        v1811 = v1793;
        v1812 = v1799;
        v1813 = v1800;
        hasGrid = 1u;
    }
    else
    {
        v1802 = 0.0f;
        v1803 = 0.0f;
        v1804 = 0.0f;
        v1805 = 0.0f;
        v1806 = 0.0f;
        v1807 = 0.0f;
        v1808 = 0.0f;
        v1809 = 0.0f;
        v1810 = 0.0f;
        v1811 = 0.0f;
        v1812 = 0.0f;
        v1813 = 0.0f;
        hasGrid = 0u;
    }

    // Apply the material response to each color channel.
    CellGrid grid;
    grid.offset0 = float2(v1802, v1804);
    grid.offset1 = float2(v1805, v1807);
    grid.offset2 = float2(v1806, v1808);
    grid.exponents = float3(v1809, v1811, v1803);
    grid.weights = float3(v1810, v1812, v1813);
    precise float alpha = max(0.001f, (roughness * roughness));
    precise float v1819 = saturate((1.0869565f * (-0.08f + roughness)));
    bool v1820 = 0.0f < layerDepth;
    precise float v1851;
    precise float v1852;
    precise float v1853;
    if (v1820)
    {
        precise float v1823 = sqrt(reflectance.x);
        precise float v1824 = sqrt(reflectance.y);
        precise float v1825 = sqrt(reflectance.z);
        precise float v1831 = mad(2.33f, v1823, -0.33000004f);
        precise float v1832 = mad(2.33f, v1824, -0.33000004f);
        precise float v1834 = mad(2.33f, v1825, -0.33000004f);
        precise float v1837 = select((v1831 == 0.0f), 0.0f, (v1831 * (1.0f / mad(-0.33000004f, v1823, 2.33f))));
        precise float v1838 = saturate(v1837);
        precise float v1841 = select((v1832 == 0.0f), 0.0f, (v1832 * (1.0f / mad(-0.33000004f, v1824, 2.33f))));
        precise float v1842 = saturate(v1841);
        precise float v1843 = v1838 * v1838;
        precise float v1846 = select((v1834 == 0.0f), 0.0f, (v1834 * (1.0f / mad(-0.33000004f, v1825, 2.33f))));
        precise float v1847 = saturate(v1846);
        precise float v1848 = v1842 * v1842;
        precise float v1849 = v1847 * v1847;
        v1851 = v1849;
        v1852 = v1848;
        v1853 = v1843;
    }
    else
    {
        v1851 = reflectance.z;
        v1852 = reflectance.y;
        v1853 = reflectance.x;
    }
    uint settingsBase;
    ByteAddressBuffer settings = resolveBuffer(tables.x, 712u, settingsBase);
    bool v1854 = 0xffffu != materialID;
    precise float desaturation;
    if (v1854)
    {
        uint v1860 = (shifts >> 16u) & 12u;
        uint v1863 = min(((materialID * 48u) + 12u), (0x7fffffc0u - v1860)) + v1860;
        uint v1864 = materialTable.Load<uint>(v1863);
        uint v1872 = layerTable.Load<uint>(((((v1864 >> 16u) << 5u) + 4u) + ((shifts >> 18u) & 12u)));
        bool v1875 = 1u == ((v1872 >> 2u) & 1u);
        if (v1875)
        {
            precise float4 v1892 = settings.Load<float4>((settingsBase + 480u));
            desaturation = v1892.w;
        }
        else
        {
            desaturation = 0.0f;
        }
    }
    else
    {
        desaturation = 0.0f;
    }
    uint v1910 = settings.Load<uint>((settingsBase + 48u));
    bool v1912 = v1910 == 0u;
    uint v2100;
    if (v1912)
    {
        v2100 = 0u;
    }
    else
    {
        // Filter surrounding texels with the indexed kernel.
        precise float2 v1920 = rays.Load<float2>((68u + rayBase));
        uint v1928 = (uint(v1920.x) + 15u) >> 4u;
        uint v1934 = ((v1928 * (pixel.y >> 4u)) + (pixel.x >> 4u)) + ((((uint(v1920.y) + 15u) >> 4u) * v1928) << 1u);
        precise float4 v1936 = data42[min(v1934, 0x7ffffffu)];
        precise float4 v1938 = tex13.Load(int3(pixel.x, pixel.y, 0u));
        precise float v1941 = v1938.x * v1938.x;
        bool v1943 = 1u == ((asuint(v1936.x) >> 14u) & 1u);
        uint v2097;
        if (v1943)
        {
            uint v1947 = 0xffffffffu + pixel.x;
            uint v1948 = 0xffffffffu + pixel.y;
            uint v1949 = 1u + pixel.x;
            uint v1950 = 1u + pixel.y;
            uint v1951 = 0xfffffffeu + pixel.x;
            uint v1952 = 0xfffffffeu + pixel.y;
            uint v1953 = 2u + pixel.y;
            uint v1954 = 0xfffffffcu + pixel.x;
            uint v1955 = 4u + pixel.x;
            uint v1956 = 0xfffffffcu + pixel.y;
            uint v1957 = 4u + pixel.y;
            precise float v1958 = 0.00275f * v260;
            precise float4 v1959 = tex12.Load(int3(v1947, v1948, 0u));
            precise float4 v1961 = tex12.Load(int3(v1949, v1948, 0u));
            precise float4 v1963 = tex13.Load(int3(v1947, v1948, 0u));
            precise float4 v1965 = tex12.Load(int3(v1947, v1950, 0u));
            precise float4 v1967 = tex13.Load(int3(v1949, v1948, 0u));
            precise float4 v1969 = tex12.Load(int3(v1949, v1950, 0u));
            precise float4 v1971 = tex13.Load(int3(v1947, v1950, 0u));
            precise float4 v1973 = tex12.Load(int3(v1951, pixel.y, 0u));
            precise float4 v1975 = tex13.Load(int3(v1949, v1950, 0u));
            uint v1977 = 2u + pixel.x;
            precise float4 v1978 = tex12.Load(int3(v1977, pixel.y, 0u));
            precise float4 v1980 = tex13.Load(int3(v1951, pixel.y, 0u));
            precise float4 v1982 = tex12.Load(int3(pixel.x, v1952, 0u));
            precise float4 v1984 = tex13.Load(int3(v1977, pixel.y, 0u));
            precise float4 v1986 = tex12.Load(int3(pixel.x, v1953, 0u));
            precise float4 v1988 = tex13.Load(int3(pixel.x, v1952, 0u));
            precise float4 v1990 = tex12.Load(int3(v1954, pixel.y, 0u));
            precise float4 v1992 = tex13.Load(int3(pixel.x, v1953, 0u));
            precise float4 v1994 = tex12.Load(int3(v1955, pixel.y, 0u));
            precise float4 v1996 = tex13.Load(int3(v1954, pixel.y, 0u));
            precise float4 v1998 = tex12.Load(int3(pixel.x, v1956, 0u));
            precise float4 v2000 = tex13.Load(int3(v1955, pixel.y, 0u));
            precise float4 v2002 = tex12.Load(int3(pixel.x, v1957, 0u));
            precise float4 v2004 = tex13.Load(int3(pixel.x, v1956, 0u));
            precise float4 v2006 = tex13.Load(int3(pixel.x, v1957, 0u));
            bool v2011 = abs((v1959.x - v260)) < v1958;
            precise float v2013 = select(v2011, 2.0f, 1.0f);
            bool v2015 = abs((v1961.x - v260)) < v1958;
            precise float v2016 = select(v2011, mad(v1963.x, v1963.x, v1941), v1941);
            bool v2021 = abs((v1965.x - v260)) < v1958;
            precise float v2022 = select(v2015, (1.0f + v2013), v2013);
            precise float v2023 = select(v2015, mad(v1967.x, v1967.x, v2016), v2016);
            bool v2028 = abs((v1969.x - v260)) < v1958;
            precise float v2029 = select(v2021, (1.0f + v2022), v2022);
            precise float v2030 = select(v2021, mad(v1971.x, v1971.x, v2023), v2023);
            bool v2034 = abs((v1973.x - v260)) < v1958;
            precise float v2035 = select(v2028, (1.0f + v2029), v2029);
            precise float v2038 = select(v2028, mad(v1975.x, v1975.x, v2030), v2030);
            precise float v2040 = select(v2034, (1.0f + v2035), v2035);
            bool v2043 = abs((v1978.x - v260)) < v1958;
            precise float v2045 = select(v2034, mad(v1980.x, v1980.x, v2038), v2038);
            precise float v2047 = select(v2043, (1.0f + v2040), v2040);
            bool v2050 = abs((v1982.x - v260)) < v1958;
            precise float v2052 = select(v2043, mad(v1984.x, v1984.x, v2045), v2045);
            precise float v2054 = select(v2050, (1.0f + v2047), v2047);
            bool v2057 = abs((v1986.x - v260)) < v1958;
            precise float v2059 = select(v2050, mad(v1988.x, v1988.x, v2052), v2052);
            precise float v2061 = select(v2057, (1.0f + v2054), v2054);
            bool v2064 = abs((v1990.x - v260)) < v1958;
            precise float v2066 = select(v2057, mad(v1992.x, v1992.x, v2059), v2059);
            precise float v2068 = select(v2064, (1.0f + v2061), v2061);
            bool v2071 = abs((v1994.x - v260)) < v1958;
            precise float v2073 = select(v2064, mad(v1996.x, v1996.x, v2066), v2066);
            precise float v2076 = select(v2071, (1.0f + v2068), v2068);
            bool v2079 = abs((v1998.x - v260)) < v1958;
            precise float v2081 = select(v2071, mad(v2000.x, v2000.x, v2073), v2073);
            bool v2083 = abs((v2002.x - v260)) < v1958;
            precise float v2084 = select(v2079, (1.0f + v2076), v2076);
            precise float v2087 = select(v2079, mad(v2004.x, v2004.x, v2081), v2081);
            precise float v2091 = select(v2083, mad(v2006.x, v2006.x, v2087), v2087);
            precise float v2094 = select((v2091 == 0.0f), 0.0f, (v2091 * (1.0f / select(v2083, (1.0f + v2084), v2084))));
            uint v2095 = asuint(v2094);
            v2097 = v2095;
        }
        else
        {
            uint v1945 = asuint(v1941);
            v2097 = v1945;
        }
        v2100 = v2097;
    }
    uint params2113Base;
    ByteAddressBuffer params2113 = resolveBuffer(tables.y, 44u, params2113Base);
    precise float4 v2116 = params2113.Load<float4>((params2113Base + 528u));
    precise float4 v2122 = params2113.Load<float4>((params2113Base + 544u));
    precise float4 v2128 = params2113.Load<float4>((params2113Base + 560u));
    precise float2 v2139 = buffer130.Load<float2>((580u + ((shifts >> 2u) & 12u)));
    precise float v2145 = mad(v2116.z, worldZ, mad(v2116.y, worldY, (v2116.x * worldX)));
    precise float v2146 = mad(v2122.z, worldZ, mad(v2122.y, worldY, (v2122.x * worldX)));
    precise float v2147 = mad(v2128.z, worldZ, mad(v2128.y, worldY, (v2128.x * worldX)));
    precise float v2148 = v2116.w + v2145;
    precise float v2149 = v2122.w + v2146;
    precise float v2150 = v2128.w + v2147;
    precise float v2151 = mad(v2148, 2.0f, -1.0f);
    precise float v2152 = mad(v2149, 2.0f, -1.0f);
    bool v2157 = (abs(v2152) > 1.0f) | (abs(v2151) > 1.0f);
    precise float v2177;
    precise float v2178;
    precise float v2179;
    precise float v2180;
    if (v2157)
    {
        v2177 = 1.0f;
        v2178 = 0.0f;
        v2179 = 0.0f;
        v2180 = 0.0f;
    }
    else
    {
        precise float4 v2165 = tex32.SampleLevel(samp0, float2(v2148, v2149), 1.0f);
        precise float v2171 = max(asfloat((0x7fffffffu & asuint(v2151))), asfloat((0x7fffffffu & asuint(v2152))));
        precise float v2174 = saturate((10.0f * (-0.9f + v2171)));
        v2177 = v2174;
        v2178 = v2165.x;
        v2179 = v2165.y;
        v2180 = v2165.z;
    }
    precise float v2187 = worldZ - v385.z;
    precise float4 v2192 = tex39.Load(int3(pixel.x, pixel.y, 0u));
    precise float v2193 = -1.442695f * min(v2180, max(0.0f, mad(v2179, v2150, (-v2178))));
    precise float4 v2209 = settings.Load<float4>((settingsBase + 464u));
    precise float v2214 = saturate((exp2(v2193) + v2139.y));
    precise float v2218 = mad((v2139.x - v2214), v2177, v2214);
    precise float v2220 = max(select((1u == ((surfaceBits >> 3u) & 1u)), 1.0f, 0.0f), v2192.x);
    bool v2221 = (v2209.z <= 0.0f) & (v2209.w <= 0.0f);
    precise float v2788;
    uint v2789;
    if (v2221)
    {
        v2788 = 0.0f;
        v2789 = 0u;
    }
    else
    {
        // Gather and decode four packed samples before filtering.
        uint v2223 = shifts & 3u;
        uint v2226 = frame.Load<uint>((1520u + (v2223 << 2u)));
        uint v2236 = 0xfffffffeu & pixel.x;
        uint v2237 = 0xfffffffeu & pixel.y;
        precise float4 v2239 = rays.Load<float4>((68u + rayBase));
        precise float4 v2246 = tex41.GatherRed(samp0, float2((v2239.z * (1.0f + float(pixel.x))), (v2239.w * (1.0f + float(pixel.y)))));
        uint v2248 = asuint(v2246.x);
        uint v2250 = asuint(v2246.y);
        uint v2252 = asuint(v2246.z);
        uint v2254 = asuint(v2246.w);
        precise float v2260 = saturate((0.032258064f * float(((v2248 >> 6u) & 31u))));
        precise float v2263 = saturate((0.032258064f * float(((v2250 >> 6u) & 31u))));
        uint v2264 = 63u & v2254;
        precise float v2269 = saturate((0.032258064f * float(((v2252 >> 6u) & 31u))));
        precise float v2274 = saturate((0.032258064f * float(((v2254 >> 6u) & 31u))));
        precise float v2279 = saturate((0.032258064f * float(((v2248 >> 11u) & 31u))));
        precise float v2283 = saturate((0.015873017f * float((63u & v2248))));
        precise float v2287 = saturate((0.032258064f * float(((v2250 >> 11u) & 31u))));
        precise float v2291 = saturate((0.015873017f * float((63u & v2250))));
        precise float v2295 = saturate((0.032258064f * float(((v2252 >> 11u) & 31u))));
        precise float v2299 = saturate((0.015873017f * float((63u & v2252))));
        precise float v2303 = saturate((0.032258064f * float(((v2254 >> 11u) & 31u))));
        precise float v2304 = float(v2264);
        precise float v2306 = saturate((0.015873017f * v2304));
        bool v2309 = (0.0f < v2274) | ((0.0f < v2269) | ((0.0f < v2263) | (0.0f < v2260)));
        precise float v2544;
        precise float v2545;
        precise float v2546;
        uint v2547;
        uint v2548;
        uint v2549;
        precise float v2550;
        precise float v2551;
        precise float v2552;
        precise float v2553;
        precise float v2554;
        precise float v2555;
        if (v2309)
        {
            precise float v2316 = 0.5f * float(pixel.x);
            uint v2317 = uint((v2239.x + -1.0f));
            uint v2318 = uint((v2239.y + -1.0f));
            precise float v2319 = 0.5f * float(pixel.y);
            precise float v2320 = row2.w - row2.z;
            precise float v2323 = cellFrac(v2316);
            uint v2324 = min(v2317, v2236);
            uint v2325 = min(v2318, (2u + v2237));
            uint v2326 = min(v2317, (2u + v2236));
            uint v2327 = min(v2318, v2237);
            precise float v2330 = cellFrac(v2319);
            precise float v2332 = 1.0f - v2323;
            precise float v2333 = row2.w * row2.z;
            precise float4 v2334 = tex12.Load(int3(v2324, v2325, 0u));
            precise float4 v2336 = tex12.Load(int3(v2326, v2325, 0u));
            precise float4 v2338 = tex12.Load(int3(v2324, v2327, 0u));
            precise float4 v2340 = tex12.Load(int3(v2326, v2327, 0u));
            precise float v2342 = 1.0f - v2330;
            precise float v2343 = 0.125f * max(1e-05f, viewDepth);
            precise float v2346 = v2342 * v2323;
            precise float v2347 = v2332 * v2330;
            precise float4 v2349 = scene[(172u + zero)];
            precise float3 v2365 = settings.Load<float3>((settingsBase + 480u));
            precise float v2375 = -viewDepth;
            precise float v2378 = abs(mad(v2333, (1.0f / mad(v2320, v2334.x, row2.z)), v2375));
            precise float v2382 = abs(mad(v2333, (1.0f / mad(v2320, v2336.x, row2.z)), v2375));
            precise float v2385 = abs(mad(v2333, (1.0f / mad(v2320, v2338.x, row2.z)), v2375));
            precise float v2387 = abs(mad(v2333, (1.0f / mad(v2320, v2340.x, row2.z)), v2375));
            precise float v2390 = (v2330 * v2323) * select((v2382 < v2343), 1.0f, 0.0f);
            precise float v2391 = select((v2378 < v2343), 1.0f, 0.0f);
            precise float v2392 = v2347 * v2391;
            precise float v2394 = (v2342 * v2332) * select((v2385 < v2343), 1.0f, 0.0f);
            precise float v2399 = select((v2387 < v2343), 1.0f, 0.0f);
            precise float v2400 = v2346 * v2399;
            precise float v2409 = 1.0f / (mad(v2347, v2391, v2390) + mad(v2346, v2399, v2394));
            precise float v2410 = mad(v2299, v2400, mad(v2306, v2394, mad(v2283, v2392, (v2291 * v2390))));
            precise float v2411 = mad(v2269, v2400, mad(v2274, v2394, mad(v2260, v2392, (v2263 * v2390))));
            precise float v2412 = mad(v2295, v2400, mad(v2303, v2394, mad(v2279, v2392, (v2287 * v2390))));
            precise float v2416 = saturate(select((v2410 == 0.0f), 0.0f, (v2410 * v2409)));
            precise float v2417 = -v2410;
            precise float v2422 = saturate((select((v2417 == 0.0f), 0.0f, (v2417 * v2409)) + 1.0f));
            precise float v2431 = 0.2f + v2416;
            precise float v2432 = v2209.z * saturate(select((v2411 == 0.0f), 0.0f, (v2411 * v2409)));
            precise float v2434 = mad((-v2365.y), v2416, -0.5f);
            precise float v2435 = v2422 * saturate(select((v2412 == 0.0f), 0.0f, (v2412 * v2409)));
            precise float v2437 = v2209.w * v2435;
            precise float v2442 = mad(v2365.z, (mad((1.0f / (v2431 * v2431)), 0.04f, -0.0286f) - v2422), v2422);
            precise float v2444 = v2432 * v2442;
            precise float v2445 = v2349.w * v2416;
            precise float v2449 = select((v2187 == 0.0f), 0.0f, (exp2(v2434) * v2187));
            bool v2450 = (0.0f < v2444) | (0.0f < v2437);
            precise float v2533;
            precise float v2534;
            precise float v2535;
            uint v2536;
            uint v2537;
            uint v2538;
            precise float v2539;
            precise float v2540;
            precise float v2541;
            precise float v2542;
            if (v2450)
            {
                precise float v2462 = 5.588238f * float((v2226 & 63u));
                precise float v2468 = saturate(((abs(normal.x) + -0.5f) * 2.0f));
                precise float v2472 = frame.Load<float>((1544u + (v2223 << 2u)));
                precise float v2474 = mad(0.06711056f, (v2462 + float(pixel.x)), (0.00583715f * (v2462 + float(pixel.y))));
                precise float4 v2480 = scene[(117u + zero)];
                precise float4 v2483 = scene[(118u + zero)];
                precise float v2489 = v2468 + saturate(((abs(normal.y) + -0.5f) * 2.0f));
                precise float v2490 = 52.982918f * cellFrac(v2474);
                precise float v2495 = (v2489 + saturate(((abs(normal.z) + -0.5f) * 2.0f))) * cellFrac(v2490);
                precise float v2496 = 0.023873242f * v2472;
                bool v2499 = v2495 < v2468;
                precise float v2502 = select((v2499 | (v2495 < v2489)), v2449, relativeY);
                precise float v2504 = select(v2499, relativeY, relativeX);
                precise float v2507 = mad(v2483.y, v2502, 0.5f);
                precise float v2511 = mad(v2483.y, v2504, 0.5f) - v2496;
                precise float v2512 = max(0.0f, log2(mad(v2445, v2483.w, 1.0f)));
                uint v2513 = asuint(v2512);
                precise float4 v2514 = tex19.SampleLevel(samp2, float2((0.075f * (v2483.y * v2504)), (0.075f * mad(v2483.y, v2502, v2496))), 0.0f);
                precise float v2517 = mad(v2483.y, v2502, v2514.z);
                uint v2518 = asuint(v2517);
                precise float v2519 = mad(v2483.y, v2504, v2496) + v2514.y;
                precise float4 v2522 = tex16.SampleLevel(samp2, float2((v2511 - v2514.y), (v2507 - v2514.z)), v2512);
                precise float4 v2524 = tex16.SampleLevel(samp2, float2(v2519, v2517), v2512);
                precise float v2528 = v2480.w * ((v2522.z + v2524.z) * 0.5f);
                precise float v2529 = v2528 * v2437;
                uint v2531 = asuint((v2528 * v2444));
                v2533 = v2529;
                v2534 = v2528;
                v2535 = v2524.z;
                v2536 = v2513;
                v2537 = v2531;
                v2538 = v2518;
                v2539 = v2519;
                v2540 = v2511;
                v2541 = v2496;
                v2542 = v2507;
            }
            else
            {
                uint v2452 = asuint(v2444);
                uint v2453 = asuint(v2445);
                uint v2454 = asuint(v2449);
                v2533 = v2437;
                v2534 = float(pixel.y);
                v2535 = float(pixel.x);
                v2536 = v2453;
                v2537 = v2452;
                v2538 = v2454;
                v2539 = relativeY;
                v2540 = v2434;
                v2541 = v2269;
                v2542 = v2411;
            }
            v2544 = v2533;
            v2545 = v2534;
            v2546 = v2535;
            v2547 = v2536;
            v2548 = v2537;
            v2549 = v2538;
            v2550 = v2539;
            v2551 = v2540;
            v2552 = v2541;
            v2553 = v2542;
            v2554 = v2416;
            v2555 = v2410;
        }
        else
        {
            v2544 = v2304;
            v2545 = float(pixel.y);
            v2546 = float(pixel.x);
            v2547 = v2237;
            v2548 = v2264;
            v2549 = v2236;
            v2550 = relativeY;
            v2551 = v2260;
            v2552 = v2269;
            v2553 = v2263;
            v2554 = v2283;
            v2555 = v2291;
        }
        precise float v2784;
        uint v2785;
        if (v2309)
        {
            v2784 = v2544;
            v2785 = v2548;
        }
        else
        {
            bool v2563 = (0.0f < v2303) | ((0.0f < v2295) | ((0.0f < v2279) | (0.0f < v2287)));
            if (v2563)
            {
                precise float v2570 = 0.5f * v2546;
                uint v2571 = uint((v2239.x + -1.0f));
                uint v2572 = uint((v2239.y + -1.0f));
                precise float v2573 = 0.5f * v2545;
                precise float v2574 = row2.w - row2.z;
                precise float v2577 = cellFrac(v2570);
                uint v2578 = min(v2571, v2549);
                uint v2579 = min(v2572, (2u + v2547));
                uint v2580 = min(v2571, (2u + v2549));
                uint v2581 = min(v2572, v2547);
                precise float v2584 = cellFrac(v2573);
                precise float v2586 = 1.0f - v2577;
                precise float v2587 = row2.w * row2.z;
                precise float4 v2588 = tex12.Load(int3(v2578, v2579, 0u));
                precise float4 v2590 = tex12.Load(int3(v2580, v2579, 0u));
                precise float4 v2592 = tex12.Load(int3(v2578, v2581, 0u));
                precise float4 v2594 = tex12.Load(int3(v2580, v2581, 0u));
                precise float v2596 = 1.0f - v2584;
                precise float v2597 = 0.125f * max(1e-05f, viewDepth);
                precise float v2600 = v2596 * v2577;
                precise float v2601 = v2586 * v2584;
                precise float4 v2603 = scene[(172u + zero)];
                precise float3 v2619 = settings.Load<float3>((settingsBase + 480u));
                precise float v2629 = -viewDepth;
                precise float v2632 = abs(mad(v2587, (1.0f / mad(v2574, v2588.x, row2.z)), v2629));
                precise float v2636 = abs(mad(v2587, (1.0f / mad(v2574, v2590.x, row2.z)), v2629));
                precise float v2639 = abs(mad(v2587, (1.0f / mad(v2574, v2592.x, row2.z)), v2629));
                precise float v2641 = abs(mad(v2587, (1.0f / mad(v2574, v2594.x, row2.z)), v2629));
                precise float v2644 = (v2584 * v2577) * select((v2636 < v2597), 1.0f, 0.0f);
                precise float v2645 = select((v2632 < v2597), 1.0f, 0.0f);
                precise float v2646 = v2601 * v2645;
                precise float v2648 = (v2596 * v2586) * select((v2639 < v2597), 1.0f, 0.0f);
                precise float v2653 = select((v2641 < v2597), 1.0f, 0.0f);
                precise float v2654 = v2600 * v2653;
                precise float v2663 = 1.0f / (mad(v2601, v2645, v2644) + mad(v2600, v2653, v2648));
                precise float v2664 = mad(v2299, v2654, mad(v2306, v2648, mad(v2554, v2646, (v2555 * v2644))));
                precise float v2665 = mad(v2552, v2654, mad(v2274, v2648, mad(v2551, v2646, (v2553 * v2644))));
                precise float v2666 = mad(v2295, v2654, mad(v2303, v2648, mad(v2279, v2646, (v2287 * v2644))));
                precise float v2670 = saturate(select((v2664 == 0.0f), 0.0f, (v2664 * v2663)));
                precise float v2671 = -v2664;
                precise float v2676 = saturate((select((v2671 == 0.0f), 0.0f, (v2671 * v2663)) + 1.0f));
                precise float v2685 = 0.2f + v2670;
                precise float v2686 = v2209.z * saturate(select((v2665 == 0.0f), 0.0f, (v2665 * v2663)));
                precise float v2689 = v2676 * saturate(select((v2666 == 0.0f), 0.0f, (v2666 * v2663)));
                precise float v2691 = v2209.w * v2689;
                precise float v2696 = mad(v2619.z, (mad((1.0f / (v2685 * v2685)), 0.04f, -0.0286f) - v2676), v2676);
                precise float v2698 = v2686 * v2696;
                precise float v2699 = v2603.w * v2670;
                precise float v2703 = select((v2187 == 0.0f), 0.0f, (exp2(mad((-v2619.y), v2670, -0.5f)) * v2187));
                bool v2704 = (0.0f < v2698) | (0.0f < v2691);
                if (v2704)
                {
                    precise float v2714 = 5.588238f * float((v2226 & 63u));
                    precise float v2720 = saturate(((abs(normal.x) + -0.5f) * 2.0f));
                    precise float v2724 = frame.Load<float>((1544u + (v2223 << 2u)));
                    precise float v2726 = mad(0.06711056f, (v2714 + v2546), (0.00583715f * (v2714 + v2545)));
                    precise float4 v2732 = scene[(117u + zero)];
                    precise float4 v2735 = scene[(118u + zero)];
                    precise float v2741 = v2720 + saturate(((abs(normal.y) + -0.5f) * 2.0f));
                    precise float v2742 = 52.982918f * cellFrac(v2726);
                    precise float v2747 = (v2741 + saturate(((abs(normal.z) + -0.5f) * 2.0f))) * cellFrac(v2742);
                    precise float v2748 = 0.023873242f * v2724;
                    bool v2751 = v2747 < v2720;
                    precise float v2754 = select((v2751 | (v2747 < v2741)), v2703, v2550);
                    precise float v2755 = select(v2751, v2550, relativeX);
                    precise float v2764 = max(0.0f, log2(mad(v2699, v2735.w, 1.0f)));
                    precise float4 v2765 = tex19.SampleLevel(samp2, float2((0.075f * (v2735.y * v2755)), (0.075f * mad(v2735.y, v2754, v2748))), 0.0f);
                    precise float4 v2772 = tex16.SampleLevel(samp2, float2(((mad(v2735.y, v2755, 0.5f) - v2748) - v2765.y), (mad(v2735.y, v2754, 0.5f) - v2765.z)), v2764);
                    precise float4 v2774 = tex16.SampleLevel(samp2, float2((mad(v2735.y, v2755, v2748) + v2765.y), mad(v2735.y, v2754, v2765.z)), v2764);
                    precise float v2778 = v2732.w * ((v2772.z + v2774.z) * 0.5f);
                    precise float v2779 = v2778 * v2691;
                    uint v2781 = asuint((v2778 * v2698));
                    v2784 = v2779;
                    v2785 = v2781;
                }
                else
                {
                    uint v2706 = asuint(v2698);
                    v2784 = v2691;
                    v2785 = v2706;
                }
            }
            else
            {
                v2784 = 0.0f;
                v2785 = 0u;
            }
        }
        v2788 = v2784;
        v2789 = v2785;
    }

    // Prepare the reflected view vector and the specular distribution.
    uint quadMode = min(v973, v991);
    precise float absNoV = max(0.0001f, abs(v672));
    precise float noVSquared = absNoV * absNoV;
    precise float v2795 = alpha * alpha;
    precise float v2796 = mad((-alpha), alpha, 1.0f);
    precise float v2802 = -v670;
    bool v2809 = viewDepth == 0.0f;
    precise float v2810 = saturate(v657);
    precise float reflectedX = mad(normal.x, v2802, viewX);
    precise float reflectedY = mad(normal.y, v2802, viewY);
    precise float reflectedZ = mad(normal.z, v2802, viewZ);
    precise float v2814 = sqrt(mad(noVSquared, v2796, v2795));
    uint v2815 = QuadReadAcrossX(v2100);
    precise float v2817 = asfloat(v2100);
    precise float v2818 = asfloat(v2815) + v2817;
    uint v2820 = QuadReadAcrossY(asuint(v2818));
    bool v2823 = 0.0f < (v2818 + asfloat(v2820));
    precise float initialR;
    precise float initialG;
    precise float initialB;
    precise float v4047;
    precise float v4048;
    precise float v4049;
    if (v2823)
    {
        // Evaluate the directional lighting contribution.
        uint v2833 = (shifts >> 2u) & 12u;
        precise float2 v2835 = buffer130.Load<float2>((280u + v2833));
        precise float3 v2839 = buffer130.Load<float3>((1996u + v2833));
        precise float3 v2844 = buffer130.Load<float3>((236u + v2833));
        precise float4 v2849 = buffer130.Load<float4>((264u + v2833));
        precise float v2856 = mad(v2839.z, worldX, v2839.x);
        precise float v2857 = mad(v2839.z, worldY, v2839.y);
        precise float4 v2860 = tex15.SampleLevel(samp0, float3(v2856, v2857, 0.0f), 0.0f);
        precise float4 v2865 = tex15.SampleLevel(samp0, float3(v2856, v2857, 2.0f), 0.0f);
        precise float v2870 = 1.0233277f * v2844.z;
        precise float v2871 = v2844.z * (0.8580852f * v2844.x);
        precise float4 v2872 = tex15.SampleLevel(samp0, float3(v2856, v2857, 1.0f), 0.0f);
        precise float v2877 = 1.0233277f * v2844.y;
        precise float v2878 = 0.8580852f * v2844.y;
        precise float v2879 = 1.0233277f * v2844.x;
        precise float v2882 = v2844.z * v2878;
        uint v2884 = (shifts >> 4u) & 12u;
        precise float3 v2886 = buffer131.Load<float3>((272u + v2884));
        precise float3 v2891 = buffer131.Load<float3>((300u + v2884));
        precise float3 v2896 = rays.Load<float3>((72u + rayBase));
        precise float v2900 = -v2886.y;
        precise float v2907 = data8.Load<float>((84u + ((shifts >> 12u) & 12u)));
        precise float v2909 = -v2886.x;
        precise float v2914 = data7.Load<float>((8u + ((shifts >> 14u) & 12u)));
        precise float v2916 = -v2886.z;
        precise float v2917 = mad(v2916, normal.z, mad(v2909, normal.x, (v2900 * normal.y)));
        uint v2920 = asuint(sqrt(abs(v2917)));
        precise float v2924 = asfloat(select((0.0f > v2917), (v2920 ^ 0x80000000u), v2920));
        precise float4 v2930 = tex15.SampleLevel(samp0, float3(v2856, v2857, 3.0f), 0.0f);
        precise float4 v2935 = tex15.SampleLevel(samp0, float3(v2856, v2857, 4.0f), 0.0f);
        precise float4 v2941 = tex15.SampleLevel(samp0, float3(v2856, v2857, 6.0f), 0.0f);
        precise float v2946 = mad(v2877, v2872.x, mad(v2870, v2865.x, (0.88622755f * v2860.x)));
        precise float v2947 = mad(v2877, v2872.y, mad(v2870, v2865.y, (0.88622755f * v2860.y)));
        precise float4 v2948 = tex15.SampleLevel(samp0, float3(v2856, v2857, 5.0f), 0.0f);
        precise float4 v2953 = tex30.SampleLevel(samp1, float2((v2896.y * center.x), (v2896.z * center.y)), 0.0f);
        precise float4 v2957 = tex22.SampleLevel(samp0, exp2((0.25f * log2((0.000125f * v2187)))), 0.0f);
        precise float4 v2961 = tex9.SampleLevel(samp0, float2(mad(v2924, 0.5f, 0.5f), 1.0f), 0.0f);
        precise float v2964 = mad(v2877, v2872.z, mad(v2870, v2865.z, (0.88622755f * v2860.z)));
        precise float v2966 = v2844.x * v2878;
        precise float v2968 = mad(0.7431249f, (v2844.z * v2844.z), -0.24770829f);
        precise float3 v2971 = buffer131.Load<float3>((328u + v2884));
        precise float v2976 = 0.4290426f * ((v2844.x * v2844.x) - (v2844.y * v2844.y));
        precise float v2977 = v2907 * v2891.x;
        precise float v2978 = v2907 * v2891.z;
        precise float v2980 = v2849.w * (1.0f - v2218);
        precise float v2984 = mad(v2871, v2930.y, mad(v2882, v2935.y, mad(v2879, v2872.w, v2947)));
        precise float v2985 = mad(v2871, v2930.x, mad(v2882, v2935.x, mad(v2879, v2860.w, v2946)));
        precise float v2986 = mad(v2871, v2930.z, mad(v2882, v2935.z, mad(v2879, v2865.w, v2964)));
        precise float v2994 = v2907 * v2891.y;
        precise float v2995 = mad(v2976, v2935.w, mad(v2968, v2941.y, mad(v2966, v2948.y, v2984)));
        precise float v2996 = mad(v2976, v2930.w, mad(v2968, v2941.x, mad(v2966, v2948.x, v2985)));
        precise float v2997 = 1.0f / max(0.001f, v2218);
        precise float v2998 = mad(v2976, v2948.w, mad(v2968, v2941.z, mad(v2966, v2948.z, v2986)));
        precise float v3014 = mad((-v2994), v2957.y, ((v2849.z * max(0.0f, (v2914 * v2995))) * v2997));
        precise float v3017 = mad((-v2977), v2957.x, ((v2849.z * max(0.0f, (v2914 * v2996))) * v2997));
        precise float v3019 = mad((-v2978), v2957.z, ((v2849.z * max(0.0f, (v2914 * v2998))) * v2997));
        precise float v3025 = mad((v2971.y + -1.0f), v2220, 1.0f);
        precise float v3030 = mad((v2971.x + -1.0f), v2220, 1.0f);
        precise float v3031 = (mad(v2980, v3014, (v2994 * v2957.y)) * v2817) * v2953.y;
        precise float v3032 = mad((v2971.z + -1.0f), v2220, 1.0f);
        precise float v3033 = (mad(v2980, v3017, (v2977 * v2957.x)) * v2817) * v2953.x;
        precise float v3034 = (mad(v2980, v3019, (v2978 * v2957.z)) * v2817) * v2953.z;
        precise float v3036 = v3031 * v3025;
        precise float v3037 = v3033 * v3030;
        precise float v3038 = v3034 * v3032;
        precise float v3041 = mad(v2916, reflectedZ, mad(v2909, reflectedX, (v2900 * reflectedY)));
        precise float v3042 = saturate(v3041);
        precise float v3044 = mad((v2849.x - v2849.y), v2218, v2849.y);
        precise float v3045 = mad(0.0721f, v3038, mad(0.2125f, v3037, (0.7154f * v3036)));
        precise float v3047 = mad(v3030, (-v3033), v3045);
        precise float v3049 = mad(v3025, (-v3031), v3045);
        precise float v3051 = mad(v3032, (-v3034), v3045);
        bool v3052 = v2835.y > v3042;
        precise float v3077;
        precise float v3078;
        precise float v3079;
        if (v3052)
        {
            precise float v3055 = mad(v2886.z, v3042, reflectedZ);
            precise float v3056 = mad(v2886.y, v3042, reflectedY);
            precise float v3057 = mad(v2886.x, v3042, reflectedX);
            precise float v3064 = rsqrt(mad(v3055, v3055, mad(v3057, v3057, (v3056 * v3056))));
            precise float v3065 = mad((v2835.x * v3056), v3064, v2900);
            precise float v3066 = mad((v2835.x * v3057), v3064, v2909);
            precise float v3067 = mad((v2835.x * v3055), v3064, v2916);
            precise float v3071 = max(mad(v3067, v3067, mad(v3066, v3066, (v3065 * v3065))), 1.1754944e-38f);
            precise float v3072 = rsqrt(v3071);
            precise float v3073 = v3066 * v3072;
            precise float v3074 = v3065 * v3072;
            precise float v3075 = v3067 * v3072;
            v3077 = v3074;
            v3078 = v3073;
            v3079 = v3075;
        }
        else
        {
            v3077 = reflectedY;
            v3078 = reflectedX;
            v3079 = reflectedZ;
        }
        precise float v3080 = mad(-2.0f, viewZ, viewZ);
        precise float v3081 = 0.0f - v2886.x;
        precise float v3082 = 0.0f - v2886.y;
        precise float v3083 = 0.0f - v2886.z;
        precise float v3087 = saturate(mad(v3083, v3080, mad(v3081, viewX, (v3082 * viewY))));
        precise float v3088 = mad(v2886.x, v3087, viewX);
        precise float v3089 = mad(v2886.y, v3087, viewY);
        precise float v3090 = mad(v2886.z, v3087, v3080);
        bool v3091 = v2835.y > v3087;
        precise float v3111;
        if (v3091)
        {
            precise float v3100 = rsqrt(mad(v3090, v3090, mad(v3088, v3088, (v3089 * v3089))));
            precise float v3101 = mad((v2835.x * v3089), v3100, v2900);
            precise float v3102 = mad((v2835.x * v3088), v3100, v2909);
            precise float v3103 = mad((v2835.x * v3090), v3100, v2916);
            precise float v3107 = max(mad(v3103, v3103, mad(v3102, v3102, (v3101 * v3101))), 1.1754944e-38f);
            precise float v3109 = v3103 * rsqrt(v3107);
            v3111 = v3109;
        }
        else
        {
            v3111 = v3080;
        }
        precise float v3112 = v3077 - viewY;
        precise float v3113 = v3082 - viewY;
        precise float v3114 = v3081 - viewX;
        precise float v3115 = v3078 - viewX;
        precise float v3118 = v3079 - viewZ;
        precise float v3120 = v3083 - viewZ;
        precise float4 v3124 = camera[(5u + zero)];
        precise float v3127 = max(mad(v3118, v3118, mad(v3115, v3115, (v3112 * v3112))), 1.1754944e-38f);
        precise float v3128 = rsqrt(v3127);
        uint v3129 = shifts & 3u;
        precise float2 v3132 = frame.Load<float2>((1640u + (v3129 << 2u)));
        precise float v3135 = max(mad(v3120, v3120, mad(v3114, v3114, (v3113 * v3113))), 1.1754944e-38f);
        precise float v3136 = rsqrt(v3135);
        precise float v3137 = v3128 * v3112;
        precise float v3138 = v3128 * v3115;
        precise float v3139 = v3128 * v3118;
        precise float v3153 = v3132.y + v3132.x;
        precise float v3155 = select(v2809, 0.0f, (viewDepth * (1.0f / (v3124.y * v2896.x))));
        precise float v3156 = mad(normal.z, v3079, mad(normal.x, v3078, (normal.y * v3077)));
        precise float v3157 = mad(v3079, v3139, mad(v3078, v3138, (v3077 * v3137)));
        precise float v3158 = mad(normal.z, v3139, mad(normal.x, v3138, (normal.y * v3137)));
        precise float v3159 = mad(v3083, (v3136 * v3120), mad(v3081, (v3136 * v3114), (v3082 * (v3136 * v3113))));
        bool v3160 = v3153 > v3155;
        precise float v3174;
        if (v3160)
        {
            precise float v3163 = -v3132.y;
            precise float v3172 = saturate((positiveInfRcp(v3163) * (v3155 - v3153)));
            v3174 = v3172;
        }
        else
        {
            v3174 = v3111;
        }
        precise float v3196;
        if (v3160)
        {
            v3196 = v3174;
        }
        else
        {
            precise float2 v3178 = frame.Load<float2>((1648u + (v3129 << 2u)));
            precise float v3181 = v3178.x - v3178.y;
            bool v3182 = v3181 < v3155;
            if (v3182)
            {
                precise float v3193 = saturate((positiveInfRcp(v3178.y) * (v3155 - v3181)));
                v3196 = v3193;
            }
            else
            {
                v3196 = 0.0f;
            }
        }
        precise float v3199 = frame.Load<float>((1624u + (v3129 << 2u)));
        precise float sunBlend = max(v3199, v3196);
        bool v3202 = 0.0f < v3044;
        precise float sunAlpha;
        precise float sunAlpha2;
        precise float v3217;
        precise float v3218;
        if (v3202)
        {
            precise float v3206 = mad(v3044, (1.0f - roughness), roughness);
            precise float v3208 = max(0.001f, (v3206 * v3206));
            precise float v3209 = v3208 * v3208;
            precise float v3211 = mad((-v3208), v3208, 1.0f);
            precise float v3213 = sqrt(mad(noVSquared, v3211, v3209));
            sunAlpha = v3208;
            sunAlpha2 = v3209;
            v3217 = v3211;
            v3218 = v3213;
        }
        else
        {
            sunAlpha = alpha;
            sunAlpha2 = v2795;
            v3217 = v2796;
            v3218 = v2814;
        }
        precise float v3220 = saturate(v3156);
        precise float v3221 = saturate(v3158);
        precise float v3222 = saturate(v3159);
        precise float v3223 = 1.0f - absNoV;
        precise float v3224 = 1.0f - saturate(v2917);
        precise float v3225 = sunAlpha * v3221;
        precise float v3229 = v3223 * v3223;
        precise float v3230 = v3224 * v3224;
        precise float v3235 = v3230 * v3230;
        precise float v3236 = mad(v3222, v3222, (v3222 * v3222));
        precise float v3239 = (v3229 * v3229) * v3223;
        precise float v3240 = v3235 * v3224;
        precise float v3243 = mad(sunAlpha, 0.5f, -1.0f);
        precise float v3247 = sunAlpha * (1.0f / mad(v3225, v3225, mad((-v3221), v3221, 1.0f)));
        precise float v3249 = mad((v3240 * v3239), mad(v3236, sunAlpha, -1.0f), mad(v3235, v3224, v3239));
        precise float v3251 = mad(sqrt(mad((v3220 * v3220), v3217, sunAlpha2)), absNoV, (v3218 * v3220));
        precise float sunDistribution = 0.31830987f * (v3247 * v3247);
        precise float v3255 = mad(mad(v3243, v3240, 1.0f), mad(v3243, v3239, 1.0f), (v3249 * (v3236 * sunAlpha)));
        bool v3256 = 1u == quadMode;
        precise float v3970;
        if (v3256)
        {
            // Filter the distribution across the quad at three cell scales.
            uint count3259 = uint(1.0f > sunBlend);
            count3259 += QuadReadAcrossX(count3259);
            bool v3266 = (count3259 + QuadReadAcrossY(count3259)) != 0u;
            if (v3266)
            {
                precise float ratio3269 = sunAlpha * (1.0f / sunAlpha2);
                bool3 neighbors3269;
                float4 sums3269 = quadTotals(hasGrid != 0u && !otherMaterial,
                    float3((ratio3269 * ratio3269) * distributionScale, sunDistribution, min(0.9999f, sunAlpha)), neighbors3269);
                precise float v3966;
                if ((sums3269.w > 0.0f))
                {
                    precise float v3964 = filteredDistribution(sums3269, neighbors3269,
                        float2(v3138, v3137), grid);
                    v3966 = v3964;
                }
                else
                {
                    v3966 = sunDistribution;
                }
                precise float v3968 = mad((sunDistribution - v3966), sunBlend, v3966);
                v3970 = v3968;
            }
            else
            {
                v3970 = sunDistribution;
            }
        }
        else
        {
            v3970 = sunDistribution;
        }
        precise float v3975 = saturate(v3157);
        precise float v3976 = mad(-0.33774835f, sunAlpha, 1.0f);
        precise float v3982 = sunAlpha2 * (0.001f + v3975);
        precise float v3983 = 1.0f - v3975;
        precise float v3986 = 1.0f / mad((0.25f * v2835.x), mad(3.0f, sunAlpha, v2835.x), v3982);
        precise float v3990 = ((((1.0f / v3251) * 0.5f) * v3220) * v3970) * select((v3982 == 0.0f), 0.0f, (v3982 * v3986));
        precise float v3992 = v3983 * v3983;
        precise float v3997 = mad(mad(mad(sunAlpha, 0.73343f, -2.61748f), sunAlpha, 2.77203f), sunAlpha, -0.20276f);
        precise float v3998 = (v3992 * v3992) * v3983;
        precise float v3999 = mad(mad(mad(v3220, 4.51786f, -13.70343f), v3220, 15.88844f), v3220, -9.11368f);
        precise float v4003 = mad(v3998, (v2810 - v1853), v1853);
        precise float v4007 = ((-1.4594f * v3220) * mad(v3999, v3220, 3.09507f)) * sunAlpha;
        precise float v4014 = mad(v3998, (v2810 - v1852), v1852);
        precise float v4018 = -1.0f + (1.0f / mad(v4007, v3997, 1.0f));
        precise float v4023 = ((v4003 * mad(v3047, desaturation, v3037)) * v3990) * mad(v4018, v1853, 1.0f);
        precise float v4027 = ((v4014 * mad(v3049, desaturation, v3036)) * v3990) * mad(v4018, v1852, 1.0f);
        precise float v4029 = mad(v3998, (v2810 - v1851), v1851);
        precise float v4036 = ((v4029 * mad(v3051, desaturation, v3038)) * v3990) * mad(v4018, v1851, 1.0f);
        precise float v4040 = (v2961.x * v3037) * (((0.31830987f * (1.0f - v4003)) * v3976) * v3255);
        precise float v4041 = (v2961.x * v3036) * (((0.31830987f * (1.0f - v4014)) * v3976) * v3255);
        precise float v4042 = (v2961.x * v3038) * (((0.31830987f * (1.0f - v4029)) * v3976) * v3255);
        initialR = v4023;
        initialG = v4027;
        initialB = v4036;
        v4047 = v4042;
        v4048 = v4041;
        v4049 = v4040;
    }
    else
    {
        initialR = 0.0f;
        initialG = 0.0f;
        initialB = 0.0f;
        v4047 = 0.0f;
        v4048 = 0.0f;
        v4049 = 0.0f;
    }
    precise float v4050 = asfloat(v2789);
    bool v4051 = 0.0f < v4050;
    precise float v4108;
    precise float v4109;
    precise float v4110;
    if (v4051)
    {
        // Accumulate the additional directional term.
        precise float4 v4060 = tex22.SampleLevel(samp0, exp2((0.25f * log2((0.000125f * (worldZ - v385.z))))), 0.0f);
        precise float v4067 = data8.Load<float>((84u + ((shifts >> 12u) & 12u)));
        uint v4070 = (shifts >> 4u) & 12u;
        precise float3 v4072 = buffer131.Load<float3>((272u + v4070));
        precise float3 v4077 = buffer131.Load<float3>((300u + v4070));
        precise float v4086 = v4072.z - (v4072.z + v4072.z);
        precise float v4090 = mad((-v4086), normal.z, mad((-v4072.x), normal.x, ((-v4072.y) * normal.y)));
        precise float v4093 = 1.0f - abs(v4086);
        precise float v4095 = v4093 * v4093;
        precise float v4100 = mad((0.98f * v4093), (v4095 * v4095), 0.02f) * ((0.31830987f * v4050) * saturate(v4090));
        precise float v4104 = mad(((v4067 * v4077.x) * v4060.x), v4100, v4049);
        precise float v4105 = mad(((v4067 * v4077.y) * v4060.y), v4100, v4048);
        precise float v4106 = mad(((v4067 * v4077.z) * v4060.z), v4100, v4047);
        v4108 = v4106;
        v4109 = v4105;
        v4110 = v4104;
    }
    else
    {
        v4108 = v4047;
        v4109 = v4048;
        v4110 = v4049;
    }

    // Wave-wide bounds and set bits must be shared by the active lanes.
    uint2 tile = uint2(0.125f * center);
    uint tileRange = lightGrid.Load(int4(tile, 0, 0)).x;
    precise float3 direct = float3(initialR, initialG, initialB);
    precise float3 indirect = float3(v4108, v4109, v4110);
    precise float lightingW = 0.0f;
    precise float2 aux = 0.0f;
    if (tileRange != 0xffffffffu)
    {
        uint first = WaveActiveMin(tileRange & 65535u);
        uint last = WaveActiveMax(tileRange >> 16);
        uint lightBias = (shifts >> 28) & 12u;
        // Surface kind 1 tests bit 26. All other kinds test bit 17.
        uint rejectBit = (surfaceBits & 3u) == 1u ? 0x4000000u : 0x20000u;
        uint shadowPacking = settings.Load(settingsBase + 136u) & 1u;
        uint shadowColumns = settings.Load(settingsBase + 80u);
        [loop] for (uint word = first; word <= last; ++word)
        {
            if (word - first >= 128u)
            {
                discard;
                return (Targets)0;
            }
            uint localBits = lightGrid.Load(int4(tile, word + 1u, 0)).x;
            uint mask = WaveActiveBitOr(localBits);
            // Clearing one set bit each time bounds this loop by 32 iterations.
            [loop] while (mask != 0u)
            {
                uint bit = firstbitlow(mask);
                uint lightIndex = (word << 5) + bit;
                bool active = ((1u << bit) & localBits) != 0u;
                mask &= mask - 1u;
                if (!active) continue;

                // Fetch the active 512-byte light record and compute distance attenuation.
                // The 16-bit word index bounds every light address below the 2 GiB cap.
                uint recordOffset = (lightIndex << 9u) + lightBias;
                precise float4 positionRadius = lights.Load<float4>(recordOffset);
                precise float lightY = positionRadius.y - worldY;
                precise float lightX = positionRadius.x - worldX;
                precise float lightZ = positionRadius.z - worldZ;
                uint4 lightParams = lights.Load4(recordOffset + 16u);
                uint lightFlags = lightParams.z;
                // Keep rejected lanes in the quad reductions with an exact zero.
                uint v4370 = 0u;
                if ((lightFlags & rejectBit) == 0u)
                {
                    precise float weight = 1.0f;
                    if (!disableLayer)
                    {
                        weight = select((lightFlags & 0x400000u) != 0u, asfloat(layerMask), 1.0f);
                        weight = select((lightFlags & 0x800000u) != 0u, 1.0f - asfloat(layerMask), weight);
                    }
                    weight = select((lightFlags & 0x100000u) != 0u, weight * v2220, weight);
                    weight = select((lightFlags & 0x200000u) != 0u, weight * (1.0f - v2220), weight);
                    if ((lightFlags & 0x1000000u) != 0u)
                    {
                        uint planeLimit = min(lights.Load(recordOffset + 60u) >> 24u, 128u);
                        precise float planeWeight = 1.0f;
                        [loop] for (uint plane = 0u; plane < planeLimit; ++plane)
                        {
                            uint address = recordOffset + (plane << 5) + 160u;
                            float4 eq = lights.Load<float4>(address);
                            precise float d = mad(-lightZ, eq.z, mad(-lightX, eq.x, -lightY * eq.y));
                            precise float w = saturate(d + eq.w);
                            planeWeight = (w * w) * planeWeight;
                        }
                        weight = select((lightFlags & 0x8000000u) != 0u, 1.0f - planeWeight, planeWeight) * weight;
                    }
                    v4370 = asuint(weight);
                }
                uint v4371 = QuadReadAcrossX(v4370);
                precise float attenuation = asfloat(v4370);
                precise float v4374 = asfloat(v4371) + attenuation;
                uint v4376 = QuadReadAcrossY(asuint(v4374));
                bool quadLit = abs((v4374 + asfloat(v4376))) > 0.0f;
                uint4 v4660 = lights.Load<uint4>(recordOffset + 64u);
                uint v4174 = v4660.w;
                precise float v4185 = 0.003921569f * float((v4174 >> 24u));
                bool v4186 = 0.0f >= v4185;
                precise float lightAlpha;
                precise float v4203;
                precise float v4204;
                precise float v4205;
                if (v4186)
                {
                    lightAlpha = alpha;
                    v4203 = v2814;
                    v4204 = roughness;
                    v4205 = v1819;
                }
                else
                {
                    precise float v4189 = mad(v4185, (1.0f - roughness), roughness);
                    precise float v4192 = max(0.001f, (v4189 * v4189));
                    precise float v4194 = saturate((1.0869565f * (-0.08f + v4189)));
                    precise float v4198 = mad(noVSquared, mad((-v4192), v4192, 1.0f), (v4192 * v4192));
                    precise float v4199 = sqrt(v4198);
                    lightAlpha = v4192;
                    v4203 = v4199;
                    v4204 = v4189;
                    v4205 = v4194;
                }
                precise float v6498;
                precise float v6499;
                precise float v6500;
                precise float v6501;
                precise float v6502;
                precise float v6503;
                precise float v6504;
                precise float localBlend;
                uint v6506;
                precise float v6507;
                precise float v6508;
                precise float v6509;
                precise float v6510;
                precise float v6511;
                precise float v6512;
                precise float v6513;
                precise float v6514;
                precise float v6515;
                precise float v6516;
                if (quadLit)
                {
                    // Shadow visibility and per-light material response.
                    precise float4 v4652 = lights.Load<float4>(recordOffset + 80u);
                    uint v4388 = asuint(v4652.y);
                    uint shadowID = v4388 & 511u;
                    bool v4391 = shadowID == 511u;
                    precise float shadow;
                    if (v4391)
                    {
                        shadow = 1.0f;
                    }
                    else
                    {
                        float atlasValue = readShadow(shadowID, uint2(int2(center)), shifts, shadowPacking, shadowColumns);
                        shadow = atlasValue;
                    }
                    uint v4614 = lights.Load<uint>(recordOffset + 96u);
                    precise float v4618 = mad((0.003921569f * (-1.0f + shadow)), float((v4614 >> 24u)), 1.0f);
                    precise float visibility = v4618 * attenuation;
                    uint v4621 = QuadReadAcrossX(asuint(visibility));
                    precise float v4623 = mad(v4618, attenuation, asfloat(v4621));
                    uint v4625 = QuadReadAcrossY(asuint(v4623));
                    bool quadVisible = abs((v4623 + asfloat(v4625))) > 0.0f;
                    if (quadVisible)
                    {
                        // Decode the light axes, packed intensities and projected texture indices.
                        uint4 lightShape = lights.Load4(recordOffset + 32u);
                        uint2 packedAxis = lightShape.xy;
                        uint2 shape = lightShape.zw;
                        precise float v4224 = f16tof32(lightParams.y);
                        precise float v4225 = f16tof32((lightParams.y >> 16u));
                        precise float v4227 = f16tof32(packedAxis.x);
                        precise float v4228 = f16tof32((packedAxis.x >> 16u));
                        precise float v4229 = f16tof32(lightFlags);
                        precise float v4230 = f16tof32(packedAxis.y);
                        precise float v4238 = mad(lightX, lightX, (lightY * lightY));
                        precise float v4240 = max(mad(v4229, v4229, mad(v4225, v4225, (v4224 * v4224))), 1.1754944e-38f);
                        precise float v4241 = rsqrt(v4240);
                        precise float v4243 = max(mad(v4230, v4230, mad(v4228, v4228, (v4227 * v4227))), 1.1754944e-38f);
                        precise float v4244 = rsqrt(v4243);
                        precise float axisX = v4224 * v4241;
                        precise float axisY = v4225 * v4241;
                        precise float axisZ = v4229 * v4241;
                        precise float v4248 = v4230 * v4244;
                        precise float v4249 = v4228 * v4244;
                        precise float v4250 = v4227 * v4244;
                        precise float v4257 = (v4248 * axisY) - (v4249 * axisZ);
                        precise float v4258 = (v4250 * axisZ) - (v4248 * axisX);
                        precise float v4259 = (v4249 * axisX) - (v4250 * axisY);
                        uint projection = lightFlags >> 30u;
                        precise float extentU = f16tof32(shape.y);
                        precise float4 v4645 = lights.Load<float4>(recordOffset + 48u);
                        uint v4669 = lightParams.x;
                        uint falloff = lightParams.w;
                        bool v4683 = projection != 1u;
                        precise float v4700;
                        if (v4683)
                        {
                            v4700 = v4205;
                        }
                        else
                        {
                            uint v4688 = frame.Load<uint>((2044u + frameBase));
                            precise float v4694 = saturate(mad(extentU, f16tof32((v4688 >> 16u)), f16tof32(v4688)));
                            precise float v4695 = sqrt(v4205);
                            precise float v4697 = mad(v4694, (v4205 - v4695), v4695);
                            v4700 = v4697;
                        }
                        precise float distance2 = mad(lightZ, lightZ, v4238);
                        uint v4704 = asuint(v4645.x);
                        uint v4705 = asuint(v4652.x);
                        precise float v4706 = rsqrt(max(distance2, 1.1754944e-38f));
                        uint cookieIndex = v4704 & 0xffffffu;
                        uint secondCookieIndex = v4660.w & 0xffffffu;
                        uint lightType = (v4669 >> 18u) & 15u;
                        precise float dirX = v4706 * lightX;
                        precise float dirY = v4706 * lightY;
                        precise float dirZ = v4706 * lightZ;
                        precise float v4717 = mad(axisZ, lightZ, mad(axisX, lightX, (axisY * lightY)));
                        bool hasCookie = cookieIndex != 0u;
                        precise float v4720 = f16tof32(v4705);
                        bool hasSecondCookie = secondCookieIndex != 0u;
                        precise float v4724 = float(lightType);
                        bool v4727 = projection == 1u;
                        precise float v4729 = f16tof32(asuint(positionRadius.w));
                        precise float v4730 = f16tof32(asuint(v4645.w));
                        precise float noL = mad(normal.z, dirZ, mad(normal.x, dirX, (normal.y * dirY)));
                        precise float v4733 = v4724 * v4700;
                        precise float v6175;
                        precise float v6176;
                        precise float v6177;
                        precise float v6178;
                        precise float v6179;
                        precise float v6180;
                        precise float v6181;
                        precise float v6182;
                        precise float v6183;
                        precise float v6184;
                        uint v6185;
                        precise float v6186;
                        precise float v6187;
                        precise float v6188;
                        precise float v6189;
                        precise float v6190;
                        precise float v6191;
                        precise float v6192;
                        precise float v6193;
                        precise float v6194;
                        if (v4727)
                        {
                            // Project into the light texture.
                            uint3 v4673 = lights.Load<uint3>(recordOffset + 112u);
                            precise float v5915 = extentU * extentU;
                            uint v5916 = asuint(v4652.w);
                            precise float v5919 = 0.003921569f * float((v4660.x >> 24u));
                            precise float v5920 = mad(axisY, v5919, positionRadius.y);
                            precise float v5921 = v5920 - worldY;
                            precise float v5922 = mad(axisX, v5919, positionRadius.x);
                            precise float v5923 = v5922 - worldX;
                            precise float v5925 = mad(axisZ, v5919, positionRadius.z);
                            precise float v5926 = v5925 - worldZ;
                            uint v5930 = asuint(sqrt(abs(noL)));
                            precise float v5931 = mad(v5926, v5926, mad(v5923, v5923, (v5921 * v5921)));
                            precise float v5942 = asfloat(select((0.0f > noL), (v5930 ^ 0x80000000u), v5930));
                            precise float v5946 = mad(axisZ, v5926, mad(axisX, v5923, (axisY * v5921)));
                            precise float v5948 = -v4717;
                            precise float v5952 = select((v5915 == 0.0f), 0.0f, (v5915 * (1.0f / (v5915 + v5931))));
                            precise float v5954 = mad(axisX, v4717, (-lightX));
                            precise float v5958 = mad(axisZ, v4717, (-lightZ));
                            precise float v5965 = sqrt(saturate(mad(rsqrt(v5952), 0.01010101f, -0.01010101f)));
                            precise float4 v5966 = tex9.SampleLevel(samp0, float2(mad(v5942, 0.5f, 0.5f), v5965), 0.0f);
                            uint v5970 = (shifts >> 24u) & 12u;
                            precise float v5974 = data2.Load<float>(((lightIndex << 3u) + v5970));
                            precise float v5978 = f16tof32((v4660.y >> 16u));
                            precise float v5982 = mad(reflectedZ, axisZ, mad(axisX, reflectedX, (axisY * reflectedY)));
                            precise float v5985 = -(0.001f + saturate(v5982));
                            precise float v5986 = mad(axisY, v5985, reflectedY);
                            precise float v5987 = mad(axisX, v5985, reflectedX);
                            precise float v5988 = mad(axisZ, v5985, reflectedZ);
                            precise float v5993 = 1.0f / mad(axisZ, v5988, mad(axisX, v5987, (axisY * v5986)));
                            precise float v5996 = select((v5946 == 0.0f), 0.0f, (v5946 * v5993));
                            precise float v5997 = mad(v5986, v5996, (worldY - v5920));
                            precise float v5998 = mad(v5987, v5996, (worldX - v5922));
                            precise float v5999 = mad(v5988, v5996, (worldZ - v5925));
                            precise float v6001 = mad(axisY, v4717, (-lightY));
                            precise float v6004 = axisY * dirY;
                            precise float v6005 = v4729 * distance2;
                            precise float v6007 = max(0.0f, (v5948 - f16tof32((v5916 >> 16u)))) * f16tof32(v5916);
                            precise float v6008 = saturate(v6007);
                            precise float v6017 = saturate(mad((-axisZ), dirZ, mad(axisX, (-dirX), (-v6004))));
                            precise float v6020 = saturate(mad((-v6005), v6005, 1.0f));
                            precise float v6023 = rsqrt(mad(v5999, v5999, mad(v5998, v5998, (v5997 * v5997))));
                            precise float v6025 = saturate(mad(v6017, f16tof32(falloff), f16tof32((falloff >> 16u))));
                            precise float v6030 = sqrt(mad(v5958, v5958, mad(v5954, v5954, (v6001 * v6001))));
                            precise float v6031 = -v6025;
                            precise float v6033 = mad(((f16tof32(v4660.y) - v5978) * (v6008 * v6008)), mad(v6008, -2.0f, 3.0f), v5978);
                            precise float v6036 = (v6020 * v6020) * (select((v5948 <= v5974), 1.0f, 0.0f) * visibility);
                            precise float v6040 = saturate(select((extentU == 0.0f), 0.0f, (extentU * v6023)));
                            precise float v6041 = v6025 * v6025;
                            precise float v6044 = v5948 - v5919;
                            precise float v6045 = mad(v6040, v5997, v5921);
                            precise float v6046 = mad(v6040, v5998, v5923);
                            precise float v6047 = mad(v6040, v5999, v5926);
                            precise float v6050 = saturate((v6033 * v6030));
                            precise float v6053 = mad((v6041 * v6041), mad(v6031, v6025, mad(v6031, v6025, 3.0f)), mad(v6025, v6031, v6025));
                            precise float v6061 = ((v6036 * saturate(mad(v4730, distance2, v4645.z))) * v6025) * v6053;
                            precise float v6062 = 1e-06f + mad(v6047, v6047, mad(v6046, v6046, (v6045 * v6045)));
                            precise float v6063 = v6061 * mad((-(v6050 * v6050)), mad(v6050, -2.0f, 3.0f), 1.0f);
                            precise float v6064 = rsqrt(v6062);
                            precise float v6065 = (v4652.z * v5952) * v6063;
                            precise float v6069 = select((v6047 == 0.0f), 0.0f, (v6047 * v6064));
                            precise float v6072 = select((v6045 == 0.0f), 0.0f, (v6045 * v6064));
                            precise float v6075 = select((v6046 == 0.0f), 0.0f, (v6046 * v6064));
                            precise float v6076 = (v6064 * v6064) * v6063;
                            precise float v6122;
                            precise float v6123;
                            precise float v6124;
                            if (hasCookie)
                            {
                                precise float v6099 = f16tof32(shape.x);
                                precise float v6101 = f16tof32((shape.x >> 16u)) * mad(axisZ, dirZ, mad(axisX, dirX, v6004));
                                precise float v6102 = v6099 * mad(v4259, dirZ, mad(v4257, dirX, (v4258 * dirY)));
                                precise float v6103 = 1.0f / v6101;
                                precise float v6104 = v6099 * mad(v4248, dirZ, mad(v4250, dirX, (v4249 * dirY)));
                                precise float v6111 = mad((0.5f * f16tof32(v4673.x)), select((v6102 == 0.0f), 0.0f, (v6102 * v6103)), 0.5f);
                                precise float v6113 = mad(mad(-0.5f, f16tof32((v4673.x >> 16u)), -0.0f), select((v6104 == 0.0f), 0.0f, (v6104 * v6103)), 0.5f);
                                uint v6114 = min(cookieIndex, 0x9423eu);
                                Texture2D<float4> v6116 = ResourceDescriptorHeap[v6114];
                                precise float4 v6117 = v6116.SampleLevel(samp3, float2(v6111, v6113), 0.0f);
                                v6122 = v6117.x;
                                v6123 = v6117.y;
                                v6124 = v6117.z;
                            }
                            else
                            {
                                v6122 = 1.0f;
                                v6123 = 1.0f;
                                v6124 = 1.0f;
                            }
                            precise float v6126 = rsqrt(max(v5931, 1.1754944e-38f));
                            precise float v6127 = v6065 * v5966.x;
                            precise float v6128 = v5926 * v6126;
                            precise float v6129 = v5921 * v6126;
                            precise float v6130 = v5923 * v6126;
                            uint v6131 = asuint(v6065);
                            v6175 = v6127;
                            v6176 = v6076;
                            v6177 = distance2;
                            v6178 = v6069;
                            v6179 = v6072;
                            v6180 = v6064;
                            v6181 = v6075;
                            v6182 = v6130;
                            v6183 = v6129;
                            v6184 = v6128;
                            v6185 = v6131;
                            v6186 = v6122;
                            v6187 = v6123;
                            v6188 = v6124;
                            if (hasSecondCookie)
                            {
                                precise float v4722 = f16tof32(v4673.y);
                                precise float v4723 = f16tof32(v4673.z);
                                precise float v4725 = f16tof32((v4673.y >> 16u));
                                precise float v4726 = f16tof32((v4673.z >> 16u));
                                precise float v6137 = -v5923;
                                precise float v6144 = 1.0f / (1.0f + v6044);
                                precise float v6145 = -v5926;
                                precise float v6149 = v4722 * mad(v6145, v4259, mad(v6137, v4257, (-(v4258 * v5921))));
                                precise float v6150 = v4725 * mad(v6145, v4248, mad(v6137, v4250, (-(v4249 * v5921))));
                                uint v6154 = min(secondCookieIndex, 0x9423eu);
                                Texture2D<float4> v6156 = ResourceDescriptorHeap[v6154];
                                precise float4 v6157 = v6156.SampleLevel(samp1, float2(mad(v6149, v6144, v4723), mad((-v6150), v6144, v4726)), (v4724 * saturate((v6044 * v4720))));
                                precise float v6167 = mad(mad(v4259, v5999, mad(v4257, v5998, (v4258 * v5997))), v4722, v4723);
                                precise float v6169 = mad((-mad(v4248, v5999, mad(v4250, v5998, (v4249 * v5997)))), v4725, v4726);
                                precise float4 v6170 = v6156.SampleLevel(samp1, float2(v6167, v6169), v4733);
                                v6189 = v6170.x;
                                v6190 = v6170.y;
                                v6191 = v6170.z;
                                v6192 = v6157.x;
                                v6193 = v6157.y;
                                v6194 = v6157.z;
                            }
                            else
                            {
                                v6189 = 1.0f;
                                v6190 = 1.0f;
                                v6191 = 1.0f;
                                v6192 = 1.0f;
                                v6193 = 1.0f;
                                v6194 = 1.0f;
                            }
                        }
                        else
                        {
                            bool v4735 = projection != 0u;
                            if (v4735)
                            {
                                precise float extentV = f16tof32((shape.y >> 16u));
                                bool v5039 = projection != 2u;
                                if (v5039)
                                {
                                    bool v5439 = -0.0f > v4717;
                                    precise float v5881;
                                    precise float v5882;
                                    precise float v5883;
                                    precise float v5884;
                                    precise float v5885;
                                    precise float v5886;
                                    uint v5887;
                                    precise float v5888;
                                    precise float v5889;
                                    precise float v5890;
                                    precise float v5891;
                                    precise float v5892;
                                    precise float v5893;
                                    precise float v5894;
                                    precise float v5895;
                                    precise float v5896;
                                    if (v5439)
                                    {
                                        // Planar projection.
                                        precise float2 rectangle = rectangleTerms(float3(lightX, lightY, lightZ),
                                            float3(v4250, v4249, v4248) * extentU, float3(v4257, v4258, v4259) * extentV, normal);
                                        precise float v5443 = f16tof32((v4705 >> 16u));
                                        precise float v5449 = -lightX;
                                        precise float v5454 = 0.0f - extentU;
                                        precise float v5456 = -lightZ;
                                        precise float v5457 = mad(v5456, v4248, mad(v5449, v4250, (-(v4249 * lightY))));
                                        precise float v5458 = mad(v5456, v4259, mad(v5449, v4257, (-(v4258 * lightY))));
                                        precise float v5459 = 0.0f - extentV;
                                        bool v5461 = 0.0f <= v5457;
                                        precise float v5462 = -v5458;
                                        precise float v5463 = -lightY;
                                        bool v5466 = 0.0f <= v5458;
                                        precise float v5468 = -v5457;
                                        precise float v5472 = -select(v5461, extentU, v5454);
                                        precise float v5473 = mad(v5472, v4249, mad(v5462, v4258, v5463));
                                        precise float v5474 = mad(v5472, v4250, mad(v5462, v4257, v5449));
                                        precise float v5475 = mad(v5472, v4248, mad(v5462, v4259, v5456));
                                        precise float v5478 = -select(v5466, extentV, v5459);
                                        precise float v5479 = mad(v5478, v4258, mad(v5468, v4249, v5463));
                                        precise float v5481 = mad(v5478, v4257, mad(v5468, v4250, v5449));
                                        precise float v5482 = mad(v5478, v4259, mad(v5468, v4248, v5456));
                                        precise float v5493 = max(mad(v5475, v5475, mad(v5474, v5474, (v5473 * v5473))), 1.1754944e-38f);
                                        precise float v5494 = rsqrt(v5493);
                                        precise float v5500 = max(mad(v5482, v5482, mad(v5481, v5481, (v5479 * v5479))), 1.1754944e-38f);
                                        precise float v5501 = rsqrt(v5500);
                                        precise float v5514 = mad(v4248, (v5494 * v5475), mad(v4250, (v5494 * v5474), (v4249 * (v5494 * v5473))));
                                        uint v5515 = asuint(v5514);
                                        precise float v5527 = mad(asfloat(select(v5461, (v5515 ^ 0x80000000u), v5515)), f16tof32(falloff), f16tof32((falloff >> 16u)));
                                        precise float v5528 = saturate(v5527);
                                        precise float v5545 = mad(v4259, (v5501 * v5482), mad(v4257, (v5501 * v5481), (v4258 * (v5501 * v5479))));
                                        uint v5546 = asuint(v5545);
                                        precise float v5552 = v4729 * distance2;
                                        precise float v5612 = mad(asfloat(select(v5466, (v5546 ^ 0x80000000u), v5546)), f16tof32(shape.x), f16tof32((shape.x >> 16u)));
                                        precise float v5613 = saturate(v5612);
                                        precise float v5629 = (saturate(mad((-v5552), v5552, 1.0f)) * v5528) * v5613;
                                        precise float v5664 = (saturate(mad(v4730, distance2, v4645.z)) * visibility) * mad(-2.0f, v5528, 3.0f);
                                        precise float v5670 = mad(reflectedZ, axisZ, mad(axisX, reflectedX, (axisY * reflectedY)));
                                        precise float v5684 = -(0.001f + saturate(v5670));
                                        precise float v5685 = mad(axisY, v5684, reflectedY);
                                        precise float v5691 = mad(axisX, v5684, reflectedX);
                                        precise float v5697 = mad(axisZ, v5684, reflectedZ);
                                        precise float v5712 = 1.0f / mad(axisZ, v5697, mad(axisX, v5691, (axisY * v5685)));
                                        precise float v5729 = select((v4717 == 0.0f), 0.0f, (v4717 * v5712));
                                        precise float v5735 = mad(v5685, v5729, (worldY - positionRadius.y));
                                        precise float v5739 = mad(v5691, v5729, (worldX - positionRadius.x));
                                        precise float v5745 = mad(v5697, v5729, (worldZ - positionRadius.z));
                                        precise float v5752 = mad(v4248, v5745, mad(v4250, v5739, (v4249 * v5735)));
                                        precise float v5755 = mad(v4259, v5745, mad(v4257, v5739, (v4258 * v5735)));
                                        precise float v5759 = max(min(v5752, v5454), min(max(v5752, v5454), extentU));
                                        precise float v5770 = max(min(v5755, v5459), min(max(v5755, v5459), extentV));
                                        precise float v5775 = mad(v4258, v5770, mad(v4249, v5759, lightY));
                                        precise float v5780 = mad(v4257, v5770, mad(v4250, v5759, lightX));
                                        precise float v5784 = mad(v4259, v5770, mad(v4248, v5759, lightZ));
                                        precise float v5792 = (v5664 * mad(v5613, -2.0f, 3.0f)) * (v5629 * v5629);
                                        precise float v5799 = 1e-06f + mad(v5784, v5784, mad(v5780, v5780, (v5775 * v5775)));
                                        precise float v5802 = (v4652.z * v5792) * rectangle.x;
                                        uint3 v4673 = lights.Load<uint3>(recordOffset + 112u);
                                        precise float v5803 = rsqrt(v5799);
                                        precise float v5806 = (0.039788734f * v5802) * mad(4.0f, saturate(noL), rectangle.y);
                                        precise float v5809 = select((v5780 == 0.0f), 0.0f, (v5780 * v5803));
                                        precise float v5812 = select((v5775 == 0.0f), 0.0f, (v5775 * v5803));
                                        precise float v5815 = select((v5784 == 0.0f), 0.0f, (v5784 * v5803));
                                        precise float v5822 = mad(axisZ, (-v5815), (-mad(axisX, v5809, (axisY * v5812))));
                                        precise float v5824 = ((v5803 * v5803) * v5792) * saturate(v5822);
                                        precise float v5848;
                                        precise float v5849;
                                        precise float v5850;
                                        if (hasCookie)
                                        {
                                            precise float v5832 = (1.0f / (1.0f - v4717)) * 0.5f;
                                            precise float v5839 = mad((-(f16tof32((v4673.x >> 16u)) * (v4720 * v5457))), v5832, 0.5f);
                                            uint v5840 = min(cookieIndex, 0x9423eu);
                                            Texture2D<float4> v5842 = ResourceDescriptorHeap[v5840];
                                            precise float4 v5843 = v5842.SampleLevel(samp0, float2(mad((f16tof32(v4673.x) * (v5443 * v5458)), v5832, 0.5f), v5839), 0.0f);
                                            v5848 = v5843.x;
                                            v5849 = v5843.y;
                                            v5850 = v5843.z;
                                        }
                                        else
                                        {
                                            v5848 = 1.0f;
                                            v5849 = 1.0f;
                                            v5850 = 1.0f;
                                        }
                                        uint v5851 = asuint(v5802);
                                        v5881 = v5806;
                                        v5882 = v5824;
                                        v5883 = v5815;
                                        v5884 = v5812;
                                        v5885 = v5803;
                                        v5886 = v5809;
                                        v5887 = v5851;
                                        v5888 = v5848;
                                        v5889 = v5849;
                                        v5890 = v5850;
                                        if (hasSecondCookie)
                                        {
                                            precise float v4722 = f16tof32(v4673.y);
                                            precise float v4723 = f16tof32(v4673.z);
                                            precise float v4725 = f16tof32((v4673.y >> 16u));
                                            precise float v4726 = f16tof32((v4673.z >> 16u));
                                            precise float v5857 = 1.0f / (1.0f - v4717);
                                            uint v5869 = min(secondCookieIndex, 0x9423eu);
                                            Texture2D<float4> v5871 = ResourceDescriptorHeap[v5869];
                                            precise float4 v5872 = v5871.SampleLevel(samp1, float2(mad((v4722 * v5458), v5857, v4723), mad((-(v4725 * v5457)), v5857, v4726)), (v4724 * saturate(((-0.5f * v4717) * (v5443 + v4720)))));
                                            precise float4 v5876 = v5871.SampleLevel(samp1, float2(mad(v5755, v4722, v4723), mad((-v5752), v4725, v4726)), v4733);
                                            v5891 = v5876.x;
                                            v5892 = v5876.y;
                                            v5893 = v5876.z;
                                            v5894 = v5872.x;
                                            v5895 = v5872.y;
                                            v5896 = v5872.z;
                                        }
                                        else
                                        {
                                            v5891 = 1.0f;
                                            v5892 = 1.0f;
                                            v5893 = 1.0f;
                                            v5894 = 1.0f;
                                            v5895 = 1.0f;
                                            v5896 = 1.0f;
                                        }
                                    }
                                    else
                                    {
                                        v5881 = 0.0f;
                                        v5882 = 0.0f;
                                        v5883 = dirZ;
                                        v5884 = dirY;
                                        v5885 = 1.0f;
                                        v5886 = dirX;
                                        v5887 = 0u;
                                        v5888 = 1.0f;
                                        v5889 = 1.0f;
                                        v5890 = 1.0f;
                                        v5891 = 1.0f;
                                        v5892 = 1.0f;
                                        v5893 = 1.0f;
                                        v5894 = 1.0f;
                                        v5895 = 1.0f;
                                        v5896 = 1.0f;
                                    }
                                    v6175 = v5881;
                                    v6176 = v5882;
                                    v6177 = distance2;
                                    v6178 = v5883;
                                    v6179 = v5884;
                                    v6180 = v5885;
                                    v6181 = v5886;
                                    v6182 = dirX;
                                    v6183 = dirY;
                                    v6184 = dirZ;
                                    v6185 = v5887;
                                    v6186 = v5888;
                                    v6187 = v5889;
                                    v6188 = v5890;
                                    v6189 = v5891;
                                    v6190 = v5892;
                                    v6191 = v5893;
                                    v6192 = v5894;
                                    v6193 = v5895;
                                    v6194 = v5896;
                                }
                                else
                                {
                                    // Oriented cube projection.
                                    precise float v5041 = extentU * extentU;
                                    precise float v5042 = extentV * 0.5f;
                                    precise float v5043 = extentV * axisX;
                                    precise float v5044 = extentV * axisY;
                                    precise float v5048 = positionRadius.y - (axisY * v5042);
                                    precise float v5049 = positionRadius.x - (axisX * v5042);
                                    precise float v5052 = positionRadius.z - (axisZ * v5042);
                                    precise float v5055 = extentV * axisZ;
                                    precise float v5060 = 1.0f / mad(v5055, v5055, mad(v5044, v5044, (v5043 * v5043)));
                                    precise float v5061 = mad(v5055, (worldZ - v5052), mad(v5043, (worldX - v5049), (v5044 * (worldY - v5048))));
                                    precise float v5062 = v5048 - worldY;
                                    precise float v5067 = saturate(select((v5061 == 0.0f), 0.0f, (v5061 * v5060)));
                                    precise float v5069 = mad(v5067, v5044, v5048);
                                    precise float v5070 = mad(v5067, v5043, v5049);
                                    precise float v5071 = mad(v5067, v5055, v5052);
                                    precise float v5072 = v5049 - worldX;
                                    precise float v5073 = v5052 - worldZ;
                                    precise float v5074 = v5069 - worldY;
                                    precise float v5075 = v5070 - worldX;
                                    precise float v5076 = v5071 - worldZ;
                                    precise float v5081 = mad(v5076, v5076, mad(v5075, v5075, (v5074 * v5074)));
                                    precise float v5082 = rsqrt(v5081);
                                    precise float v5086 = select((v5074 == 0.0f), 0.0f, (v5074 * v5082));
                                    precise float v5089 = select((v5075 == 0.0f), 0.0f, (v5075 * v5082));
                                    precise float v5092 = select((v5076 == 0.0f), 0.0f, (v5076 * v5082));
                                    precise float v5096 = select((v5041 == 0.0f), 0.0f, (v5041 * (1.0f / v5081)));
                                    precise float v5100 = mad(normal.z, v5092, mad(normal.x, v5089, (normal.y * v5086)));
                                    uint v5103 = asuint(sqrt(abs(v5100)));
                                    precise float v5107 = sqrt(saturate(mad(rsqrt(v5096), 0.01010101f, -0.01010101f)));
                                    precise float v5112 = asfloat(select((0.0f > v5100), (v5103 ^ 0x80000000u), v5103));
                                    precise float4 v5114 = tex9.SampleLevel(samp0, float2(mad(v5112, 0.5f, 0.5f), v5107), 0.0f);
                                    precise float v5116 = lightAlpha * lightAlpha;
                                    precise float v5121 = mad(mad(v5075, v5082, (-reflectedX)), v5116, reflectedX);
                                    precise float v5122 = mad(mad(v5074, v5082, (-reflectedY)), v5116, reflectedY);
                                    precise float v5123 = mad(mad(v5076, v5082, (-reflectedZ)), v5116, reflectedZ);
                                    precise float v5128 = mad(v5055, v5123, mad(v5043, v5121, (v5044 * v5122)));
                                    precise float v5133 = mad(v5128, mad(v5123, v5073, mad(v5121, v5072, (v5122 * v5062))), (-mad(v5055, v5073, mad(v5043, v5072, (v5044 * v5062)))));
                                    precise float v5137 = select((v5133 == 0.0f), 0.0f, (v5133 * (1.0f / mad((-v5128), v5128, (extentV * extentV)))));
                                    precise float v5138 = saturate(v5137);
                                    precise float v5139 = mad(v5044, v5138, v5062);
                                    precise float v5140 = mad(v5043, v5138, v5072);
                                    precise float v5141 = mad(v5055, v5138, v5073);
                                    precise float v5144 = mad(v5141, v5123, mad(v5140, v5121, (v5139 * v5122)));
                                    precise float v5146 = mad(v5144, v5122, (-v5139));
                                    precise float v5148 = mad(v5144, v5121, (-v5140));
                                    precise float v5150 = mad(v5144, v5123, (-v5141));
                                    precise float v5154 = 0.0001f + mad(v5150, v5150, mad(v5148, v5148, (v5146 * v5146)));
                                    precise float v5159 = saturate(select((extentU == 0.0f), 0.0f, (rsqrt(v5154) * extentU)));
                                    precise float v5160 = mad(v5159, v5146, v5139);
                                    precise float v5161 = mad(v5159, v5148, v5140);
                                    precise float v5162 = mad(v5159, v5150, v5141);
                                    precise float v5163 = v4729 * v5081;
                                    precise float v5169 = saturate(mad((-v5163), v5163, 1.0f));
                                    precise float v5174 = 0.0001f + mad(v5162, v5162, mad(v5161, v5161, (v5160 * v5160)));
                                    precise float v5175 = ((v5169 * v5169) * visibility) * saturate(mad(v5081, v4730, v4645.z));
                                    precise float v5176 = rsqrt(v5174);
                                    precise float v5177 = (v4652.z * v5096) * v5175;
                                    precise float v5181 = select((v5161 == 0.0f), 0.0f, (v5161 * v5176));
                                    precise float v5184 = select((v5160 == 0.0f), 0.0f, (v5160 * v5176));
                                    precise float v5187 = select((v5162 == 0.0f), 0.0f, (v5162 * v5176));
                                    precise float v5188 = (v5176 * v5176) * v5175;
                                    precise float v5192 = 0.003921569f * float((v4704 >> 24u));
                                    precise float v5194 = mad(v5192, (positionRadius.y - v5069), v5074);
                                    precise float v5196 = mad(v5192, (positionRadius.x - v5070), v5075);
                                    precise float v5200 = mad(v5192, (positionRadius.z - v5071), v5076);
                                    precise float v5204 = mad(v4259, v5200, mad(v4257, v5196, (v4258 * v5194)));
                                    precise float v5207 = mad((-v4248), v5200, (-mad(v4250, v5196, (v4249 * v5194))));
                                    precise float v5208 = mad(axisZ, v5200, mad(axisX, v5196, (axisY * v5194)));
                                    precise float v5274;
                                    precise float v5275;
                                    precise float v5276;
                                    if (hasCookie)
                                    {
                                        precise float v5211 = abs(v5204);
                                        precise float v5212 = abs(v5207);
                                        precise float v5213 = abs(v5208);
                                        bool v5216 = (v5213 >= v5211) & (v5213 >= v5212);
                                        bool v5217 = v5212 >= v5211;
                                        precise float v5220 = select(v5216, v5208, select(v5217, v5207, v5204)) * 2.0f;
                                        bool v5221 = v5208 < 0.0f;
                                        bool v5222 = v5204 < 0.0f;
                                        precise float v5224 = -v5208;
                                        precise float v5228 = select(v5216, select(v5221, (-v5204), v5204), select(v5217, v5204, select(v5222, v5208, v5224)));
                                        bool v5229 = v5207 < 0.0f;
                                        precise float v5230 = -v5207;
                                        precise float v5233 = select(v5216, v5230, select(v5217, select(v5229, v5224, v5208), v5230));
                                        precise float v5235 = 1.0f / abs(v5220);
                                        uint v5240 = select(v5216, select(v5221, 5u, 4u), select(v5217, select(v5229, 3u, 2u), uint(v5222)));
                                        uint v5245 = min(cookieIndex, 0x9423eu);
                                        TextureCube<float4> v5247 = ResourceDescriptorHeap[v5245];
                                        precise float v5248 = mad(((v5228 * v5235) + 1.5f), 2.0f, -3.0f);
                                        precise float v5249 = mad(((v5233 * v5235) + 1.5f), 2.0f, -3.0f);
                                        precise float v5250 = -v5248;
                                        precise float v5251 = -v5249;
                                        bool v5252 = v5240 == 1u;
                                        bool v5254 = v5240 == 2u;
                                        bool v5255 = v5240 == 3u;
                                        bool v5257 = v5240 == 4u;
                                        precise float v5259 = select((v5257 | (v5255 | v5254)), v5248, select(v5252, -1.0f, 1.0f));
                                        bool v5260 = v5240 == 5u;
                                        precise float v5266 = select(v5255, v5251, select(v5254, v5249, select(v5252, v5248, v5250)));
                                        precise float4 v5269 = v5247.SampleLevel(samp0, float3(select(v5260, v5250, v5259), select(v5255, -1.0f, select(v5254, 1.0f, v5251)), select(v5260, -1.0f, select(v5257, 1.0f, v5266))), 0.0f);
                                        v5274 = v5269.x;
                                        v5275 = v5269.y;
                                        v5276 = v5269.z;
                                    }
                                    else
                                    {
                                        v5274 = 1.0f;
                                        v5275 = 1.0f;
                                        v5276 = 1.0f;
                                    }
                                    precise float v5277 = v5177 * v5114.x;
                                    uint v5278 = asuint(v5177);
                                    v6175 = v5277;
                                    v6176 = v5188;
                                    v6177 = v5081;
                                    v6178 = v5187;
                                    v6179 = v5184;
                                    v6180 = v5176;
                                    v6181 = v5181;
                                    v6182 = v5089;
                                    v6183 = v5086;
                                    v6184 = v5092;
                                    v6185 = v5278;
                                    v6186 = v5274;
                                    v6187 = v5275;
                                    v6188 = v5276;
                                    if (hasSecondCookie)
                                    {
                                        precise float v5282 = abs(v5204);
                                        precise float v5283 = abs(v5207);
                                        precise float v5284 = abs(v5208);
                                        bool v5287 = (v5284 >= v5282) & (v5284 >= v5283);
                                        bool v5288 = v5283 >= v5282;
                                        precise float v5291 = select(v5287, v5208, select(v5288, v5207, v5204)) * 2.0f;
                                        bool v5292 = v5207 < 0.0f;
                                        precise float v5293 = -v5207;
                                        precise float v5294 = -v5208;
                                        precise float v5297 = select(v5287, v5293, select(v5288, select(v5292, v5294, v5208), v5293));
                                        bool v5298 = v5208 < 0.0f;
                                        bool v5299 = v5204 < 0.0f;
                                        uint v5304 = select(v5287, select(v5298, 5u, 4u), select(v5288, select(v5292, 3u, 2u), uint(v5299)));
                                        precise float v5309 = select(v5287, select(v5298, (-v5204), v5204), select(v5288, v5204, select(v5299, v5208, v5294)));
                                        precise float v5311 = 1.0f / abs(v5291);
                                        uint v5320 = min(secondCookieIndex, 0x9423eu);
                                        TextureCube<float4> v5322 = ResourceDescriptorHeap[v5320];
                                        precise float v5323 = mad(((v5309 * v5311) + 1.5f), 2.0f, -3.0f);
                                        precise float v5324 = mad(((v5297 * v5311) + 1.5f), 2.0f, -3.0f);
                                        precise float v5325 = -v5323;
                                        precise float v5326 = -v5324;
                                        bool v5327 = v5304 == 1u;
                                        bool v5329 = v5304 == 2u;
                                        bool v5330 = v5304 == 3u;
                                        bool v5332 = v5304 == 4u;
                                        precise float v5334 = select((v5332 | (v5330 | v5329)), v5323, select(v5327, -1.0f, 1.0f));
                                        bool v5335 = v5304 == 5u;
                                        precise float v5341 = select(v5330, v5326, select(v5329, v5324, select(v5327, v5323, v5325)));
                                        precise float4 v5344 = v5322.SampleLevel(samp2, float3(select(v5335, v5325, v5334), select(v5330, -1.0f, select(v5329, 1.0f, v5326)), select(v5335, -1.0f, select(v5332, 1.0f, v5341))), (40.0f * extentU));
                                        precise float v5351 = mad(v4204, (v5140 - v5161), v5161) * v5176;
                                        precise float v5355 = mad(v4204, (v5139 - v5160), v5160) * v5176;
                                        precise float v5356 = mad(v4204, (v5141 - v5162), v5162) * v5176;
                                        precise float v5357 = (extentU * extentU) - mad(v5141, v5141, mad(v5140, v5140, (v5139 * v5139)));
                                        precise float v5360 = mad(v5356, v5141, mad(v5351, v5140, (v5355 * v5139)));
                                        precise float v5364 = v5360 - sqrt(mad(v5360, v5360, v5357));
                                        precise float v5366 = mad(v5364, v5355, (worldY - positionRadius.y));
                                        precise float v5367 = mad(v5364, v5351, (worldX - positionRadius.x));
                                        precise float v5375 = mad(v5364, v5356, (worldZ - positionRadius.z));
                                        precise float v5376 = mad(v4248, v5375, mad(v4250, v5367, (v4249 * v5366)));
                                        precise float v5377 = mad(v4259, v5375, mad(v4257, v5367, (v4258 * v5366)));
                                        precise float v5378 = mad(axisZ, v5375, mad(axisX, v5367, (axisY * v5366)));
                                        precise float v5379 = -v5377;
                                        precise float v5380 = -v5378;
                                        precise float v5381 = abs(v5377);
                                        precise float v5382 = abs(v5376);
                                        precise float v5383 = abs(v5378);
                                        bool v5386 = (v5383 >= v5381) & (v5383 >= v5382);
                                        bool v5387 = v5382 >= v5381;
                                        precise float v5390 = select(v5386, v5380, select(v5387, v5376, v5379)) * 2.0f;
                                        bool v5391 = v5376 < 0.0f;
                                        precise float v5392 = -v5376;
                                        precise float v5395 = select(v5386, v5392, select(v5387, select(v5391, v5378, v5380), v5392));
                                        bool v5396 = v5380 < 0.0f;
                                        bool v5397 = v5379 < 0.0f;
                                        precise float v5401 = select(v5386, select(v5396, v5377, v5379), select(v5387, v5379, select(v5397, v5380, v5378)));
                                        uint v5406 = select(v5386, select(v5396, 5u, 4u), select(v5387, select(v5391, 3u, 2u), uint(v5397)));
                                        precise float v5408 = 1.0f / abs(v5390);
                                        precise float v5413 = mad(((v5401 * v5408) + 1.5f), 2.0f, -3.0f);
                                        precise float v5414 = mad(((v5395 * v5408) + 1.5f), 2.0f, -3.0f);
                                        precise float v5415 = -v5413;
                                        precise float v5416 = -v5414;
                                        bool v5417 = v5406 == 1u;
                                        bool v5419 = v5406 == 2u;
                                        bool v5420 = v5406 == 3u;
                                        bool v5422 = v5406 == 4u;
                                        precise float v5424 = select((v5422 | (v5420 | v5419)), v5413, select(v5417, -1.0f, 1.0f));
                                        bool v5425 = v5406 == 5u;
                                        precise float v5431 = select(v5420, v5416, select(v5419, v5414, select(v5417, v5413, v5415)));
                                        precise float4 v5434 = v5322.SampleLevel(samp2, float3(select(v5425, v5415, v5424), select(v5420, -1.0f, select(v5419, 1.0f, v5416)), select(v5425, -1.0f, select(v5422, 1.0f, v5431))), v4733);
                                        v6189 = v5434.x;
                                        v6190 = v5434.y;
                                        v6191 = v5434.z;
                                        v6192 = v5344.x;
                                        v6193 = v5344.y;
                                        v6194 = v5344.z;
                                    }
                                    else
                                    {
                                        v6189 = 1.0f;
                                        v6190 = 1.0f;
                                        v6191 = 1.0f;
                                        v6192 = 1.0f;
                                        v6193 = 1.0f;
                                        v6194 = 1.0f;
                                    }
                                }
                            }
                            else
                            {
                                // Cube projection.
                                precise float v4737 = extentU * extentU;
                                uint v4742 = asuint(sqrt(abs(noL)));
                                precise float v4743 = v4729 * distance2;
                                precise float v4746 = select((v4737 == 0.0f), 0.0f, (v4737 * (1.0f / distance2)));
                                precise float v4749 = saturate(mad((-v4743), v4743, 1.0f));
                                precise float v4754 = asfloat(select((0.0f > noL), (v4742 ^ 0x80000000u), v4742));
                                precise float v4758 = sqrt(saturate(mad(rsqrt(v4746), 0.01010101f, -0.01010101f)));
                                precise float4 v4759 = tex9.SampleLevel(samp0, float2(mad(v4754, 0.5f, 0.5f), v4758), 0.0f);
                                precise float v4763 = mad(lightZ, reflectedZ, mad(lightX, reflectedX, (lightY * reflectedY)));
                                precise float v4765 = mad(v4763, reflectedY, (-lightY));
                                precise float v4767 = mad(v4763, reflectedX, (-lightX));
                                precise float v4769 = mad(v4763, reflectedZ, (-lightZ));
                                precise float v4773 = rsqrt(mad(v4769, v4769, mad(v4767, v4767, (v4765 * v4765))));
                                precise float v4777 = saturate(select((extentU == 0.0f), 0.0f, (v4773 * extentU)));
                                precise float v4778 = mad(v4777, v4765, lightY);
                                precise float v4779 = mad(v4777, v4767, lightX);
                                precise float v4780 = mad(v4777, v4769, lightZ);
                                precise float v4787 = ((v4749 * v4749) * visibility) * saturate(mad(v4730, distance2, v4645.z));
                                precise float v4789 = (v4652.z * v4746) * v4787;
                                precise float v4790 = rsqrt(mad(v4780, v4780, mad(v4779, v4779, (v4778 * v4778))));
                                precise float v4793 = select((v4780 == 0.0f), 0.0f, (v4780 * v4790));
                                precise float v4796 = select((v4779 == 0.0f), 0.0f, (v4779 * v4790));
                                precise float v4799 = select((v4778 == 0.0f), 0.0f, (v4778 * v4790));
                                precise float v4801 = (v4790 * v4790) * v4787;
                                precise float v4808 = mad(v4259, dirZ, mad(v4257, dirX, (v4258 * dirY)));
                                precise float v4811 = mad((-v4248), dirZ, (-mad(v4250, dirX, (v4249 * dirY))));
                                precise float v4812 = mad(axisZ, dirZ, mad(axisX, dirX, (axisY * dirY)));
                                precise float v4878;
                                precise float v4879;
                                precise float v4880;
                                if (hasCookie)
                                {
                                    precise float v4815 = abs(v4808);
                                    precise float v4816 = abs(v4811);
                                    precise float v4817 = abs(v4812);
                                    bool v4820 = (v4817 >= v4815) & (v4817 >= v4816);
                                    bool v4821 = v4816 >= v4815;
                                    precise float v4824 = select(v4820, v4812, select(v4821, v4811, v4808)) * 2.0f;
                                    bool v4825 = v4812 < 0.0f;
                                    bool v4826 = v4808 < 0.0f;
                                    precise float v4828 = -v4812;
                                    precise float v4832 = select(v4820, select(v4825, (-v4808), v4808), select(v4821, v4808, select(v4826, v4812, v4828)));
                                    bool v4833 = v4811 < 0.0f;
                                    precise float v4834 = -v4811;
                                    precise float v4837 = select(v4820, v4834, select(v4821, select(v4833, v4828, v4812), v4834));
                                    precise float v4839 = 1.0f / abs(v4824);
                                    uint v4844 = select(v4820, select(v4825, 5u, 4u), select(v4821, select(v4833, 3u, 2u), uint(v4826)));
                                    uint v4849 = min(cookieIndex, 0x9423eu);
                                    TextureCube<float4> v4851 = ResourceDescriptorHeap[v4849];
                                    precise float v4852 = mad(((v4832 * v4839) + 1.5f), 2.0f, -3.0f);
                                    precise float v4853 = mad(((v4837 * v4839) + 1.5f), 2.0f, -3.0f);
                                    precise float v4854 = -v4852;
                                    precise float v4855 = -v4853;
                                    bool v4856 = v4844 == 1u;
                                    bool v4858 = v4844 == 2u;
                                    bool v4859 = v4844 == 3u;
                                    bool v4861 = v4844 == 4u;
                                    precise float v4863 = select((v4861 | (v4859 | v4858)), v4852, select(v4856, -1.0f, 1.0f));
                                    bool v4864 = v4844 == 5u;
                                    precise float v4870 = select(v4859, v4855, select(v4858, v4853, select(v4856, v4852, v4854)));
                                    precise float4 v4873 = v4851.SampleLevel(samp0, float3(select(v4864, v4854, v4863), select(v4859, -1.0f, select(v4858, 1.0f, v4855)), select(v4864, -1.0f, select(v4861, 1.0f, v4870))), 0.0f);
                                    v4878 = v4873.x;
                                    v4879 = v4873.y;
                                    v4880 = v4873.z;
                                }
                                else
                                {
                                    v4878 = 1.0f;
                                    v4879 = 1.0f;
                                    v4880 = 1.0f;
                                }
                                precise float v4881 = v4789 * v4759.x;
                                uint v4882 = asuint(v4789);
                                v6175 = v4881;
                                v6176 = v4801;
                                v6177 = distance2;
                                v6178 = v4793;
                                v6179 = v4799;
                                v6180 = v4790;
                                v6181 = v4796;
                                v6182 = dirX;
                                v6183 = dirY;
                                v6184 = dirZ;
                                v6185 = v4882;
                                v6186 = v4878;
                                v6187 = v4879;
                                v6188 = v4880;
                                if (hasSecondCookie)
                                {
                                    precise float v4889 = abs(v4808);
                                    precise float v4890 = abs(v4811);
                                    precise float v4891 = abs(v4812);
                                    bool v4894 = (v4891 >= v4889) & (v4891 >= v4890);
                                    bool v4895 = v4890 >= v4889;
                                    precise float v4898 = select(v4894, v4812, select(v4895, v4811, v4808)) * 2.0f;
                                    bool v4899 = v4811 < 0.0f;
                                    precise float v4900 = -v4811;
                                    precise float v4901 = -v4812;
                                    precise float v4904 = select(v4894, v4900, select(v4895, select(v4899, v4901, v4812), v4900));
                                    bool v4905 = v4812 < 0.0f;
                                    bool v4906 = v4808 < 0.0f;
                                    uint v4911 = select(v4894, select(v4905, 5u, 4u), select(v4895, select(v4899, 3u, 2u), uint(v4906)));
                                    precise float v4916 = select(v4894, select(v4905, (-v4808), v4808), select(v4895, v4808, select(v4906, v4812, v4901)));
                                    precise float v4918 = 1.0f / abs(v4898);
                                    precise float v4926 = mad(v4204, (dirZ - v4793), v4793);
                                    uint v4927 = min(secondCookieIndex, 0x9423eu);
                                    TextureCube<float4> v4929 = ResourceDescriptorHeap[v4927];
                                    precise float v4930 = mad(((v4916 * v4918) + 1.5f), 2.0f, -3.0f);
                                    precise float v4931 = mad(((v4904 * v4918) + 1.5f), 2.0f, -3.0f);
                                    precise float v4932 = -v4930;
                                    precise float v4933 = -v4931;
                                    bool v4934 = v4911 == 1u;
                                    bool v4936 = v4911 == 2u;
                                    bool v4937 = v4911 == 3u;
                                    bool v4939 = v4911 == 4u;
                                    precise float v4941 = select((v4939 | (v4937 | v4936)), v4930, select(v4934, -1.0f, 1.0f));
                                    bool v4942 = v4911 == 5u;
                                    precise float v4948 = select(v4937, v4933, select(v4936, v4931, select(v4934, v4930, v4932)));
                                    precise float4 v4951 = v4929.SampleLevel(samp2, float3(select(v4942, v4932, v4941), select(v4937, -1.0f, select(v4936, 1.0f, v4933)), select(v4942, -1.0f, select(v4939, 1.0f, v4948))), (40.0f * extentU));
                                    precise float v4957 = mad(v4204, (dirY - v4799), v4799);
                                    precise float v4958 = mad(v4204, (dirX - v4796), v4796);
                                    precise float v4961 = mad(v4926, lightZ, mad(v4958, lightX, (v4957 * lightY)));
                                    precise float v4964 = v4961 - sqrt(mad(v4961, v4961, ((extentU * extentU) - distance2)));
                                    precise float v4965 = mad(v4964, v4957, (-lightY));
                                    precise float v4966 = mad(v4964, v4958, (-lightX));
                                    precise float v4967 = mad(v4964, v4926, (-lightZ));
                                    precise float v4974 = mad(v4248, v4967, mad(v4250, v4966, (v4249 * v4965)));
                                    precise float v4975 = mad(v4259, v4967, mad(v4257, v4966, (v4258 * v4965)));
                                    precise float v4976 = mad(axisZ, v4967, mad(axisX, v4966, (axisY * v4965)));
                                    precise float v4977 = -v4975;
                                    precise float v4978 = -v4976;
                                    precise float v4979 = abs(v4975);
                                    precise float v4980 = abs(v4974);
                                    precise float v4981 = abs(v4976);
                                    bool v4984 = (v4981 >= v4979) & (v4981 >= v4980);
                                    bool v4985 = v4980 >= v4979;
                                    precise float v4988 = select(v4984, v4978, select(v4985, v4974, v4977)) * 2.0f;
                                    bool v4989 = v4974 < 0.0f;
                                    precise float v4990 = -v4974;
                                    precise float v4993 = select(v4984, v4990, select(v4985, select(v4989, v4976, v4978), v4990));
                                    bool v4994 = v4978 < 0.0f;
                                    bool v4995 = v4977 < 0.0f;
                                    precise float v4999 = select(v4984, select(v4994, v4975, v4977), select(v4985, v4977, select(v4995, v4978, v4976)));
                                    uint v5004 = select(v4984, select(v4994, 5u, 4u), select(v4985, select(v4989, 3u, 2u), uint(v4995)));
                                    precise float v5006 = 1.0f / abs(v4988);
                                    precise float v5011 = mad(((v4999 * v5006) + 1.5f), 2.0f, -3.0f);
                                    precise float v5012 = mad(((v4993 * v5006) + 1.5f), 2.0f, -3.0f);
                                    precise float v5013 = -v5011;
                                    precise float v5014 = -v5012;
                                    bool v5015 = v5004 == 1u;
                                    bool v5017 = v5004 == 2u;
                                    bool v5018 = v5004 == 3u;
                                    bool v5020 = v5004 == 4u;
                                    precise float v5022 = select((v5020 | (v5018 | v5017)), v5011, select(v5015, -1.0f, 1.0f));
                                    bool v5023 = v5004 == 5u;
                                    precise float v5029 = select(v5018, v5014, select(v5017, v5012, select(v5015, v5011, v5013)));
                                    precise float4 v5032 = v4929.SampleLevel(samp2, float3(select(v5023, v5013, v5022), select(v5018, -1.0f, select(v5017, 1.0f, v5014)), select(v5023, -1.0f, select(v5020, 1.0f, v5029))), v4733);
                                    v6189 = v5032.x;
                                    v6190 = v5032.y;
                                    v6191 = v5032.z;
                                    v6192 = v4951.x;
                                    v6193 = v4951.y;
                                    v6194 = v4951.z;
                                }
                                else
                                {
                                    v6189 = 1.0f;
                                    v6190 = 1.0f;
                                    v6191 = 1.0f;
                                    v6192 = 1.0f;
                                    v6193 = 1.0f;
                                    v6194 = 1.0f;
                                }
                            }
                        }

                        // Combine the light profile, cookies, and shadow terms.
                        precise float v6203 = 0.003921569f * float(((asuint(v4652.y) >> 9u) & 255u));
                        precise float v6205 = mad(v6203, (-1.0f + v6192), 1.0f);
                        precise float v6206 = mad(v6203, (-1.0f + v6194), 1.0f);
                        precise float v6208 = mad(v6203, (-1.0f + v6193), 1.0f);
                        precise float v6209 = f16tof32((32736u & (v4660.z << 5u)));
                        precise float4 v6213 = data3.Load<float4>((((v4669 & 511u) << 4u) + ((shifts >> 22u) & 12u)));
                        precise float v6218 = v6213.x * v6213.w;
                        precise float v6219 = v6213.y * v6213.w;
                        precise float v6220 = v6213.z * v6213.w;
                        precise float v6272;
                        precise float v6273;
                        precise float v6274;
                        precise float v6275;
                        if (hasCookie)
                        {
                            uint v6223 = v4660.x & 0xffffffu;
                            bool v6224 = v6223 == 0u;
                            precise float v6244;
                            precise float v6245;
                            precise float v6246;
                            if (v6224)
                            {
                                v6244 = v6186;
                                v6245 = v6187;
                                v6246 = v6188;
                            }
                            else
                            {
                                precise float v6228 = 1.0f - v6187;
                                precise float v6232 = saturate(mad(0.003921569f, float((v4660.x & 255u)), v6228));
                                precise float v6236 = saturate(mad(0.003921569f, float(((v6223 >> 8u) & 255u)), v6228));
                                precise float v6239 = v6232 * v6186;
                                precise float v6240 = v6236 * v6186;
                                precise float v6241 = saturate(mad(0.003921569f, float((v6223 >> 16u)), v6228)) * v6186;
                                v6244 = v6239;
                                v6245 = v6240;
                                v6246 = v6241;
                            }
                            precise float v6258 = lights.Load<float>(recordOffset + 100u);
                            precise float v6261 = saturate(mad(f16tof32(asuint(v4645.y)), v6177, v6258));
                            precise float v6262 = mad(v6261, (1.0f - v6244), v6244);
                            precise float v6263 = mad(v6261, (1.0f - v6245), v6245);
                            precise float v6264 = mad(v6261, (1.0f - v6246), v6246);
                            precise float v6266 = v6219 * v6263;
                            precise float v6267 = v6220 * v6264;
                            precise float v6269 = v6218 * v6262;
                            precise float v6270 = (0.33333334f * v6209) * ((v6262 + v6263) + v6264);
                            v6272 = v6269;
                            v6273 = v6266;
                            v6274 = v6267;
                            v6275 = v6270;
                        }
                        else
                        {
                            v6272 = v6218;
                            v6273 = v6219;
                            v6274 = v6220;
                            v6275 = v6209;
                        }
                        bool v6277 = (lightFlags & 0x40000u) == 0u;
                        precise float v6291;
                        precise float v6292;
                        precise float v6293;
                        if (v6277)
                        {
                            v6291 = 1.0f;
                            v6292 = 1.0f;
                            v6293 = 1.0f;
                        }
                        else
                        {
                            precise float v6279 = sqrt(distance2);
                            precise float v6286 = exp2(((-1.442695f * peakAlbedo) * v6279));
                            precise float v6287 = exp2(((-1.442695f * v649) * v6279));
                            precise float v6288 = exp2(((-1.442695f * v628) * v6279));
                            v6291 = v6288;
                            v6292 = v6287;
                            v6293 = v6286;
                        }
                        bool v6295 = ((lightFlags >> 18u) & 1u) == 1u;
                        precise float v6306;
                        precise float v6307;
                        precise float v6308;
                        if (v6295)
                        {
                            precise float v6299 = max((-dirZ), 0.0f);
                            precise float v6301 = (v6299 * v6299) * v6299;
                            precise float v6302 = v6301 * v6293;
                            precise float v6303 = v6301 * v6292;
                            precise float v6304 = v6301 * v6291;
                            v6306 = v6304;
                            v6307 = v6303;
                            v6308 = v6302;
                        }
                        else
                        {
                            v6306 = v6291;
                            v6307 = v6292;
                            v6308 = v6293;
                        }
                        precise float v6309 = v6183 - viewY;
                        precise float v6310 = v6179 - viewY;
                        precise float v6311 = v6182 - viewX;
                        precise float v6312 = v6181 - viewX;
                        precise float v6315 = v6184 - viewZ;
                        precise float v6317 = v6178 - viewZ;
                        precise float v6320 = v6307 * v6273;
                        precise float v6323 = max(mad(v6315, v6315, mad(v6311, v6311, (v6309 * v6309))), 1.1754944e-38f);
                        precise float v6324 = rsqrt(v6323);
                        precise float v6325 = v6308 * v6272;
                        precise float v6327 = v6306 * v6274;
                        precise float v6329 = max(mad(v6317, v6317, mad(v6312, v6312, (v6310 * v6310))), 1.1754944e-38f);
                        precise float v6330 = rsqrt(v6329);
                        uint v6333 = (v4669 >> 9u) & 511u;
                        precise float v6334 = mad(normal.z, v6184, mad(normal.x, v6182, (normal.y * v6183)));
                        precise float v6336 = mad(normal.z, v6178, mad(normal.x, v6181, (normal.y * v6179)));
                        bool v6337 = v6333 == 511u;
                        precise float v6338 = v6330 * v6310;
                        precise float v6341 = v6330 * v6312;
                        precise float v6346 = v6330 * v6317;
                        precise float v6349 = mad(v6184, (v6324 * v6315), mad(v6182, (v6324 * v6311), (v6183 * (v6324 * v6309))));
                        precise float v6351 = mad(v6178, v6346, mad(v6181, v6341, (v6179 * v6338)));
                        precise float v6352 = mad(normal.z, v6346, mad(normal.x, v6341, (normal.y * v6338)));
                        precise float v6353 = f16tof32((v4660.z >> 16u)) * v6180;
                        uint v6366;
                        if (v6337)
                        {
                            v6366 = 0xffffffffu;
                        }
                        else
                        {
                            uint v6359 = data1.Load<uint>(((v6333 * 136u) + ((shifts >> 26u) & 12u)));
                            uint v6363 = select((((v6359 >> 5u) & 1u) != 0u), 0xffffffffu, 0u);
                            v6366 = v6363;
                        }
                        bool v6367 = 0xffffffffu == v6366;
                        // Both fade thresholds and their shared width are consecutive frame words.
                        float3 fade = frame.Load<float3>(1628u + frameBase);
                        precise float v6381 = v6367 ? fade.y : fade.x;
                        bool v6382 = v6381 >= 1.0f;
                        precise float v6405;
                        if (v6382)
                        {
                            v6405 = 0.0f;
                        }
                        else
                        {
                            precise float v6387 = fade.z;
                            precise float v6391 = saturate((v6381 - max(0.0001f, v6387)));
                            precise float v6392 = v6381 - v6391;
                            precise float v6402 = saturate((positiveInfRcp(v6392) * mad(v6177, v4729, (-v6391))));
                            v6405 = v6402;
                        }
                        bool v6406 = 1.0f > v6405;
                        precise float v6464;
                        if (v6406)
                        {
                            precise float4 v6410 = camera[(5u + zero)];
                            precise float v6414 = rays.Load<float>((72u + (shifts & 12u)));
                            float4 bounds = frame.Load<float4>(1640u + frameBase);
                            precise float2 v6419 = bounds.xy;
                            precise float v6423 = v6419.y + v6419.x;
                            precise float v6426 = select(v2809, 0.0f, (viewDepth * (1.0f / (v6410.y * v6414))));
                            bool v6427 = v6423 > v6426;
                            precise float v6441;
                            precise float v6442;
                            if (v6427)
                            {
                                precise float v6430 = -v6419.y;
                                precise float v6433 = v6426 - v6423;
                                precise float v6439 = saturate((positiveInfRcp(v6430) * v6433));
                                v6441 = v6433;
                                v6442 = v6439;
                            }
                            else
                            {
                                v6441 = v6426;
                                v6442 = 0.0f;
                            }
                            if (v6427)
                            {
                                v6464 = v6442;
                            }
                            else
                            {
                                precise float2 v6446 = bounds.zw;
                                precise float v6449 = v6446.x - v6446.y;
                                bool v6450 = v6449 < v6441;
                                if (v6450)
                                {
                                    precise float v6461 = saturate((positiveInfRcp(v6446.y) * (v6441 - v6449)));
                                    v6464 = v6461;
                                }
                                else
                                {
                                    v6464 = 0.0f;
                                }
                            }
                        }
                        else
                        {
                            v6464 = 0.0f;
                        }
                        precise float v6466 = max(v6405, v6464);
                        precise float v6467 = (v6213.w * v6175) * v6275;
                        precise float v6477;
                        precise float v6478;
                        precise float v6479;
                        precise float v6480;
                        precise float v6481;
                        precise float v6482;
                        if (hasSecondCookie)
                        {
                            precise float v6470 = v6325 * v6205;
                            precise float v6471 = v6327 * v6206;
                            precise float v6472 = v6320 * v6208;
                            precise float v6473 = v6189 * v6325;
                            precise float v6474 = v6190 * v6320;
                            precise float v6475 = v6191 * v6327;
                            v6477 = v6472;
                            v6478 = v6470;
                            v6479 = v6471;
                            v6480 = v6475;
                            v6481 = v6474;
                            v6482 = v6473;
                        }
                        else
                        {
                            v6477 = v6320;
                            v6478 = v6325;
                            v6479 = v6327;
                            v6480 = v6327;
                            v6481 = v6320;
                            v6482 = v6325;
                        }
                        precise float v6483 = saturate(v6334);
                        precise float v6484 = saturate(v6336);
                        precise float v6485 = saturate(v6349);
                        precise float v6486 = saturate(v6351);
                        precise float v6487 = saturate(v6352);
                        precise float v6490 = mad(0.0721f, v6480, mad(0.2125f, v6482, (0.7154f * v6481)));
                        precise float v6494 = mad((v6490 - v6482), desaturation, v6482);
                        precise float v6495 = mad((v6490 - v6481), desaturation, v6481);
                        precise float v6496 = mad((v6490 - v6480), desaturation, v6480);
                        v6498 = v6175;
                        v6499 = v6176;
                        v6500 = v6353;
                        v6501 = v6467;
                        v6502 = v6477;
                        v6503 = v6478;
                        v6504 = v6479;
                        localBlend = v6466;
                        v6506 = v6185;
                        v6507 = v6484;
                        v6508 = v6486;
                        v6509 = v6496;
                        v6510 = v6495;
                        v6511 = v6494;
                        v6512 = v6338;
                        v6513 = v6341;
                        v6514 = v6483;
                        v6515 = v6485;
                        v6516 = v6487;
                    }
                    else
                    {
                        v6498 = 0.0f;
                        v6499 = 0.0f;
                        v6500 = 0.0f;
                        v6501 = 0.0f;
                        v6502 = 0.0f;
                        v6503 = 0.0f;
                        v6504 = 0.0f;
                        localBlend = 0.0f;
                        v6506 = 0u;
                        v6507 = 0.0f;
                        v6508 = 0.0f;
                        v6509 = 0.0f;
                        v6510 = 0.0f;
                        v6511 = 0.0f;
                        v6512 = 0.0f;
                        v6513 = 0.0f;
                        v6514 = 0.0f;
                        v6515 = 0.0f;
                        v6516 = 0.0f;
                    }
                }
                else
                {
                    v6498 = 0.0f;
                    v6499 = 0.0f;
                    v6500 = 0.0f;
                    v6501 = 0.0f;
                    v6502 = 0.0f;
                    v6503 = 0.0f;
                    v6504 = 0.0f;
                    localBlend = 0.0f;
                    v6506 = 0u;
                    v6507 = 0.0f;
                    v6508 = 0.0f;
                    v6509 = 0.0f;
                    v6510 = 0.0f;
                    v6511 = 0.0f;
                    v6512 = 0.0f;
                    v6513 = 0.0f;
                    v6514 = 0.0f;
                    v6515 = 0.0f;
                    v6516 = 0.0f;
                }
                uint v6517 = QuadReadAcrossX(v6506);
                precise float v6520 = asfloat(v6517) + asfloat(v6506);
                uint v6522 = QuadReadAcrossY(asuint(v6520));
                bool contributes = 0.0f < (v6520 + asfloat(v6522));
                if (contributes)
                {
                    // Evaluate the local specular distribution.
                    precise float v6528 = 1.0f - v6514;
                    precise float v6529 = 1.0f - absNoV;
                    precise float v6530 = v6516 * lightAlpha;
                    precise float v6537 = v6528 * v6528;
                    precise float v6539 = v6529 * v6529;
                    precise float v6540 = lightAlpha + lightAlpha;
                    precise float v6541 = mad((v6507 * v6507), mad((-lightAlpha), lightAlpha, 1.0f), (lightAlpha * lightAlpha));
                    precise float v6542 = v6537 * v6537;
                    precise float v6545 = v6515 * v6515;
                    precise float v6546 = mad(lightAlpha, 0.5f, -1.0f);
                    precise float v6547 = v6542 * v6528;
                    precise float v6549 = (v6539 * v6539) * v6529;
                    precise float v6552 = lightAlpha * (1.0f / mad(v6530, v6530, mad((-v6516), v6516, 1.0f)));
                    precise float v6556 = mad(sqrt(v6541), absNoV, (v6507 * v4203));
                    precise float v6559 = mad((mad(v6545, v6540, -1.0f) * v6549), v6547, mad(v6542, v6528, v6549));
                    precise float v6562 = mad(v6559, (v6545 * v6540), (mad(v6547, v6546, 1.0f) * mad(v6546, v6549, 1.0f)));
                    precise float localDistribution = 0.31830987f * (v6552 * v6552);
                    bool v6564 = 1u == quadMode;
                    precise float v7280;
                    if (v6564)
                    {
                        uint count6567 = uint(1.0f > localBlend);
                        count6567 += QuadReadAcrossX(count6567);
                        bool v6574 = (count6567 + QuadReadAcrossY(count6567)) != 0u;
                        if (v6574)
                        {
                            precise float ratio6577 = lightAlpha * (1.0f / (lightAlpha * lightAlpha));
                            bool3 neighbors6577;
                            float4 sums6577 = quadTotals(hasGrid != 0u && !otherMaterial,
                                float3((ratio6577 * ratio6577) * distributionScale, localDistribution, min(0.9999f, lightAlpha)), neighbors6577);
                            precise float v7276;
                            if ((sums6577.w > 0.0f))
                            {
                                precise float v7274 = filteredDistribution(sums6577, neighbors6577,
                                    float2(v6513, v6512), grid);
                                v7276 = v7274;
                            }
                            else
                            {
                                v7276 = localDistribution;
                            }
                            precise float v7278 = mad((localDistribution - v7276), localBlend, v7276);
                            v7280 = v7278;
                        }
                        else
                        {
                            v7280 = localDistribution;
                        }
                    }
                    else
                    {
                        v7280 = localDistribution;
                    }
                    precise float v7288 = (0.001f + v6508) * (lightAlpha * lightAlpha);
                    precise float v7293 = 1.0f / mad((0.25f * v6500), mad(3.0f, lightAlpha, v6500), v7288);
                    precise float v7297 = ((((1.0f / v6556) * 0.5f) * v6507) * v7280) * select((v7288 == 0.0f), 0.0f, (v7288 * v7293));
                    precise float v7298 = 1.0f - v6508;
                    precise float v7299 = v7298 * v7298;
                    precise float v7301 = (v7299 * v7299) * v7298;
                    precise float v7304 = mad(mad(lightAlpha, 0.73343f, -2.61748f), lightAlpha, 2.77203f);
                    precise float v7305 = mad(v7301, (v2810 - v1853), v1853);
                    precise float v7308 = (-1.4594f * lightAlpha) * mad(v7304, lightAlpha, -0.20276f);
                    precise float v7314 = mad(mad(mad(v6507, 4.51786f, -13.70343f), v6507, 15.88844f), v6507, -9.11368f);
                    precise float v7315 = mad(-0.10750864f, lightAlpha, 0.31830987f) * v6562;
                    precise float v7319 = 1.0f / mad((v7308 * v6507), mad(v7314, v6507, 3.09507f), 1.0f);
                    precise float v7320 = mad(v7301, (v2810 - v1852), v1852);
                    precise float v7321 = mad(v7301, (v2810 - v1851), v1851);
                    precise float v7324 = -1.0f + v7319;
                    precise float v7327 = 1.0f - v7321;
                    precise float v7334 = 1.0f - v7320;
                    precise float v7336 = 1.0f - v7305;
                    precise float v7345 = mad((diffuseB * v7336), v6501, aux.y);
                    precise float v7346 = mad((diffuseG * v7334), v6501, aux.x);
                    precise float v7347 = mad((v6503 * v6498), (v7315 * v7336), indirect.z);
                    precise float v7348 = mad((v6502 * v6498), (v7315 * v7334), indirect.y);
                    precise float v7349 = mad((v6504 * v6498), (v7315 * v7327), indirect.x);
                    precise float v7350 = mad((diffuseR * v7327), v6501, lightingW);
                    precise float v7351 = mad((((v6511 * v7305) * v7297) * mad(v7324, v1853, 1.0f)), v6499, direct.x);
                    precise float v7352 = mad((((v6510 * v7320) * v7297) * mad(v7324, v1852, 1.0f)), v6499, direct.y);
                    precise float v7353 = mad((((v6509 * v7321) * v7297) * mad(v7324, v1851, 1.0f)), v6499, direct.z);
                    direct = float3(v7351, v7352, v7353);
                    lightingW = v7350;
                    indirect = float3(v7349, v7348, v7347);
                    aux = float2(v7346, v7345);
                }
            }
        }
    }

    // Combine accumulated light with the view-dependent response.
    bool noMaterial = 0xffffu == materialID;
    precise float4 brdf = tex21.SampleLevel(samp1, float2(absNoV, roughness), 0.0f);
    precise float v7418 = mad(brdf.x, (v2810 - v1853), (brdf.y * v1853));
    precise float v7419 = mad(brdf.x, (v2810 - v1852), (brdf.y * v1852));
    precise float v7420 = mad(brdf.x, (v2810 - v1851), (brdf.y * v1851));
    precise float v7421 = -1.0f + (1.0f / brdf.y);
    precise float uvY = invSize.y * center.y;
    precise float uvX = invSize.x * center.x;
    precise float2 v7429 = data7.Load<float2>(((shifts >> 14u) & 12u));
    precise float exposure = v7429.y;
    precise float4 v7432 = tex35.SampleLevel(samp0, float2(uvX, uvY), 0.0f);
    precise float4 v7436 = tex18.SampleLevel(samp4, float2(uvX, uvY), 0.0f);
    precise float v7440 = v7429.x * v7436.y;
    precise float v7441 = v7429.x * v7436.x;
    precise float v7446 = v7429.x * v7436.z;
    precise float v7455 = mad(0.0721f, v7446, mad(0.2125f, v7441, (0.7154f * v7440)));
    precise float v7458 = v7429.x * (((1.0f - v7419) * brdf.z) * v7432.y);
    precise float v7459 = -v7429.x;
    precise float v7463 = v7429.x * (((1.0f - v7418) * brdf.z) * v7432.x);
    precise float v7467 = v7429.x * (((1.0f - v7420) * brdf.z) * v7432.z);
    precise float v7468 = (mad(v7421, v1853, 1.0f) * v7418) * mad(mad(v7436.x, v7459, v7455), desaturation, v7441);
    precise float v7469 = (mad(v7421, v1852, 1.0f) * v7419) * mad(mad(v7436.y, v7459, v7455), desaturation, v7440);
    precise float v7470 = (mad(v7421, v1851, 1.0f) * v7420) * mad(mad(v7459, v7436.z, v7455), desaturation, v7446);
    uint v7473 = uint((1u == (3u & surfaceBits)));
    uint v7496;
    if (noMaterial)
    {
        v7496 = v7473;
    }
    else
    {
        uint v7478 = (shifts >> 16u) & 12u;
        uint v7481 = min(((materialID * 48u) + 12u), (0x7fffffc0u - v7478)) + v7478;
        uint v7482 = materialTable.Load<uint>(v7481);
        uint v7490 = layerTable.Load<uint>(((((v7482 >> 16u) << 5u) + 4u) + ((shifts >> 18u) & 12u)));
        uint v7493 = ((v7490 >> 1u) & 1u) | v7473;
        v7496 = v7493;
    }
    bool v7497 = 0u != v7496;
    precise float v7552;
    precise float v7553;
    precise float v7554;
    precise float v7555;
    precise float v7556;
    precise float v7557;
    if (v7497)
    {
        // Layer-dependent lighting adjustment.
        uint v7506 = (shifts >> 6u) & 12u;
        precise float4 v7508 = buffer132.Load<float4>((144u + v7506));
        precise float3 v7514 = buffer132.Load<float3>((164u + v7506));
        precise float v7521 = select((v7508.w == 0.0f), 0.0f, (v7508.w * log2(saturate((1.0f - absNoV)))));
        precise float v7523 = buffer132.Load<float>((24u + v7506));
        precise float3 v7525 = buffer132.Load<float3>(v7506);
        precise float v7536 = saturate(select(v2809, 0.0f, (viewDepth * (1.0f / v7508.x))));
        precise float v7539 = saturate((v7514.z + normal.z)) * mad((v7508.z - v7508.y), v7536, v7508.y);
        precise float v7541 = v7523 * (v7539 * mad((v7514.y - v7514.x), exp2(v7521), v7514.x));
        precise float v7542 = v7525.x * v7541;
        precise float v7543 = v7525.y * v7541;
        precise float v7544 = v7525.z * v7541;
        precise float v7545 = mad(v7542, v7463, v7463);
        precise float v7546 = mad(v7543, v7458, v7458);
        precise float v7547 = mad(v7544, v7467, v7467);
        precise float v7548 = mad(v7542, v7468, v7468);
        precise float v7549 = mad(v7543, v7469, v7469);
        precise float v7550 = mad(v7544, v7470, v7470);
        v7552 = v7546;
        v7553 = v7545;
        v7554 = v7547;
        v7555 = v7550;
        v7556 = v7549;
        v7557 = v7548;
    }
    else
    {
        v7552 = v7458;
        v7553 = v7463;
        v7554 = v7467;
        v7555 = v7470;
        v7556 = v7469;
        v7557 = v7468;
    }
    precise float v7563 = mad(v7553, v2788, (v7553 + indirect.z));
    precise float v7564 = mad(v7552, v2788, (v7552 + indirect.y));
    precise float v7565 = mad(v7554, v2788, (v7554 + indirect.x));
    precise float v7566 = v7557 + direct.x;
    precise float v7567 = v7556 + direct.y;
    precise float v7568 = v7555 + direct.z;
    precise float v7572 = buffer130.Load<float>((552u + ((shifts >> 2u) & 12u)));
    bool v7575 = (v7572 <= 0.0f) | (6u == (7u & surfaceBits));
    precise float v7703;
    precise float v7704;
    precise float v7705;
    if (v7575)
    {
        v7703 = v7568;
        v7704 = v7567;
        v7705 = v7566;
    }
    else
    {
        // Reflected-light contribution.
        uint2 v7593 = settings.Load<uint2>((settingsBase + 528u));
        precise float4 v7602 = tex36.Load(int3(uint((float(v7593.x) * uvX)), uint((float(v7593.y) * uvY)), 0u));
        precise float v7606 = mad(v7602.y, 2.0f, -1.0f);
        precise float v7607 = mad(v7602.x, 2.0f, -1.0f);
        precise float v7608 = mad(v7602.z, 2.0f, -1.0f);
        precise float v7611 = mad(v7608, v7608, mad(v7607, v7607, (v7606 * v7606)));
        precise float v7613 = saturate(sqrt(v7611));
        bool v7614 = 1.0f > v7613;
        if (v7614)
        {
            precise float v7617 = rsqrt(v7611);
            precise float v7621 = -v7617;
            precise float v7628 = max(0.1f, roughness);
            precise float v7629 = mad(mad(v7621, v7606, normal.y), v7613, select((v7606 == 0.0f), 0.0f, (v7617 * v7606)));
            precise float v7633 = mad(mad(v7621, v7607, normal.x), v7613, select((v7607 == 0.0f), 0.0f, (v7617 * v7607)));
            precise float4 v7648 = settings.Load<float4>((settingsBase + 64u));
            precise float v7654 = mad(mad(v7621, v7608, normal.z), v7613, select((v7608 == 0.0f), 0.0f, (v7617 * v7608)));
            precise float v7659 = max(mad(v7654, v7654, mad(v7633, v7633, (v7629 * v7629))), 1.1754944e-38f);
            precise float v7660 = rsqrt(v7659);
            precise float v7666 = v7648.w - v7648.z;
            precise float v7667 = mad((v7633 * v7660), reflectedX, ((v7629 * v7660) * reflectedY));
            precise float v7668 = abs((v7628 - v7613));
            precise float v7673 = mad(3.1415927f, (v7628 + v7613), mad(-3.1415927f, v7668, -0.0f));
            precise float v7674 = mad((v7654 * v7660), reflectedZ, v7667) * (1.0f / max(0.0001f, v7613));
            precise float v7681 = mad(mad((v7674 * v7674), -0.698131f, -0.872664f), v7674, mad(v7668, -3.1415927f, 1.5707964f));
            precise float v7683 = -v7681;
            precise float v7687 = select((v7683 == 0.0f), 0.0f, (v7683 * (1.0f / v7673))) + 1.0f;
            precise float v7694 = saturate((positiveInfRcp(v7666) * (saturate(v7687) - v7648.z)));
            precise float v7697 = mad(max(0.0f, mad((-v7648.y), roughness, v7572)), (-1.0f + v7694), 1.0f);
            precise float v7698 = v7697 * v7566;
            precise float v7699 = v7697 * v7567;
            precise float v7700 = v7697 * v7568;
            v7703 = v7700;
            v7704 = v7699;
            v7705 = v7698;
        }
        else
        {
            v7703 = v7568;
            v7704 = v7567;
            v7705 = v7566;
        }
    }
    precise float v7706 = v7705 + aux.y;
    precise float v7707 = v7704 + aux.x;
    precise float v7708 = v7703 + lightingW;
    precise float v7852;
    precise float v7853;
    precise float v7854;
    if (noMaterial)
    {
        v7852 = v7706;
        v7853 = v7707;
        v7854 = v7708;
    }
    else
    {
        // Optional material lookup before the final resolve.
        uint v7713 = (shifts >> 16u) & 12u;
        uint v7716 = min(((materialID * 48u) + 12u), (0x7fffffc0u - v7713)) + v7713;
        uint v7717 = materialTable.Load<uint>(v7716);
        precise float4 v7733 = settings.Load<float4>((settingsBase + 480u));
        uint v7736 = v7717 >> 16u;
        uint v7742 = layerTable.Load<uint>((((v7736 << 5u) + 4u) + ((shifts >> 18u) & 12u)));
        precise float v7747 = (1.0f - v7733.w) * (0.003921569f * float((v7742 >> 24u)));
        bool v7749 = 0u != asuint(v7747);
        if (v7749)
        {
            precise float v7760 = layerTable.Load<float>((((v7736 << 5u) + 20u) + ((shifts >> 18u) & 12u)));
            uint v7776 = settingsBase + ((14u + (14u & (v7742 >> 2u))) << 4u);
            bool v7777 = v7776 <= 0xfffffff4u;
            precise float v7793;
            precise float v7794;
            precise float v7795;
            if (v7777)
            {
                precise float3 v7788 = settings.Load<float3>(v7776);
                v7793 = v7788.x;
                v7794 = v7788.y;
                v7795 = v7788.z;
            }
            else
            {
                precise float v7779 = settings.Load<float>(v7776);
                precise float v7782 = settings.Load<float>((v7776 + 4u));
                precise float v7785 = settings.Load<float>((v7776 + 8u));
                v7793 = v7779;
                v7794 = v7782;
                v7795 = v7785;
            }
            precise float v7799 = frame.Load<float>((1544u + frameBase));
            precise float4 v7802 = settings.Load<float4>((settingsBase + 176u));
            precise float3 v7806 = settings.Load<float3>((settingsBase + 208u));
            precise float v7810 = mad(v7806.x, viewDepth, v7806.y);
            precise float v7815 = mad(v7802.x, v7799, (v7760 + relativeX));
            precise float v7819 = mad(v7815, 0.15915494f, (-trunc((0.15915494f * v7815))));
            precise float v7825 = abs(sin(((v7819 - round(v7819)) * 6.2831855f)));
            precise float v7828 = 1.0f / max(0.01f, mad(v7825, (1.0f - v7806.z), v7806.z));
            precise float v7829 = v7825 * v7828;
            precise float v7835 = saturate(((v7810 * v7810) * mad(-2.0f, v7810, 3.0f)));
            precise float v7843 = mad(0.0721f, v7565, mad(0.2125f, v7563, (0.7154f * v7564)));
            precise float v7846 = max(0.2f, v7843);
            precise float v7847 = mad((v7802.w * (((v7793 * v7747) * v7829) * v7835)), v7846, v7706);
            precise float v7848 = mad((v7802.w * (((v7794 * v7747) * v7829) * v7835)), v7846, v7707);
            precise float v7849 = mad((v7802.w * (((v7795 * v7747) * v7829) * v7835)), v7846, v7708);
            v7852 = v7847;
            v7853 = v7848;
            v7854 = v7849;
        }
        else
        {
            v7852 = v7706;
            v7853 = v7707;
            v7854 = v7708;
        }
    }
    // Resolve direct and reflected light. RT1 keeps ten bits of each
    // half value, with the low two bits of the word clear.
    precise float3 diffuse = float3(v7563, v7564, v7565);
    precise float3 lit = exposure * mad(luma(diffuse) - diffuse, desaturation, diffuse);
    precise float3 specular = exposure * float3(v7852, v7853, v7854);
    float luminanceScale = settings.Load<float>(settingsBase + 64u);
    uint3 halfBits = f32tof16(min(65504.0f, lit));
    Targets result;
    result.color = float4(mad(lit, albedo.rgb, specular), luma(mad(luminanceScale, lit, specular)));
    result.packedLight = ((halfBits.x << 17) & 0xffc00000u)
                       | ((halfBits.y << 7) & 0x003ff000u)
                       | ((halfBits.z >> 3) & 0x00000ffcu);
    return result;
}
