// 3811b0734e389cd6, compute: a 9 x 9 blur of a value that keeps to surfaces of about the same depth.
// BINDS: f192136b6dfca147
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 3811b0734e389cd6.compute.dxil shaders/native/3811b0734e389cd6.compute.hlsl
//
// Form 0 loads the 81 texels of every pixel one after another and works out a root and two reciprocals for each. Here a
// group's 64 pixels share the 16 x 16 texels around them, and the weight by distance is worked out once for each of the
// distances there are. The sums run in form 0's order: down each column, from the left.
cbuffer Roots : register(b0, space0) { uint4 roots[2]; }
cbuffer View : register(b128, space1) { float4 view[4096]; }
cbuffer Shade : register(b129, space1) { float4 shade[4096]; }
Texture2D<float4> source : register(t0, space2);
RWTexture2D<float4> blurred : register(u0, space2);

// Value and depth of the group's 8 x 8 texels and of four more on each side.
groupshared float2 taps[256];

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    const float2 size = shade[32].xy;
    const int2 corner = int2(group.xy * 8u) - 4;
    [unroll] for (uint n = 0u; n < 4u; ++n) {
        const uint2 at = local.xy + uint2(n & 1u, n >> 1) * 8u;
        const int2 texel = corner + int2(at);
        // A texel outside is left out. One without depth has no weight, which comes to the same.
        const bool inside = all(texel >= 0) && all(float2(texel) < size);
        taps[at.y * 16u + at.x] = inside ? source.Load(int3(texel, 0)).xy : 0.0f;
    }
    GroupMemoryBarrierWithGroupSync();

    const uint2 pixel = group.xy * 8u + local.xy;
    const uint middle = (local.y + 4u) * 16u + local.x + 4u;
    float depth = taps[middle].y;
    [branch] if (any(float2(pixel) >= size))
        depth = source.Load(int3(pixel, 0)).y;

    float sum = 0.0f, weights = 0.0f;
    [branch] if (depth > 0.0f) {
        const float span = (view[5].y * size.y) * 0.5f;
        precise const float ratio = span * (1.0f / depth);
        const float slope = saturate(span == 0.0f ? 0.0f : ratio);
        // `group.z` is nought. It leaves the roots to the card, whose last bit is not always the compiler's.
        float near[33];
        [unroll] for (int a = 0; a <= 4; ++a) [unroll] for (int b = a; b <= 4; ++b)
            near[a * a + b * b] = 1.0f / mad(sqrt(float(uint(a * a + b * b) + group.z)), slope, 1.0f);

        [unroll] for (int x = -4; x <= 4; ++x) [unroll] for (int y = -4; y <= 4; ++y) {
            const float2 t = taps[middle + y * 16 + x];
            const float close = saturate(mad(abs(t.y - depth) * (1.0f / max(0.001f, t.y)), -20.0f, 1.0f));
            const float open = exp2(-5.770780086517334f * t.x);
            precise const float weight = (t.y > 0.0f ? near[x * x + y * y] : 0.0f) * close;
            precise const float product = weight * open;
            weights = mad(weight, open, weights);
            sum = mad(weight == 0.0f ? 0.0f : product, t.x, sum);
        }
    }
    precise const float mean = sum * (1.0f / weights);
    float value = weights > 0.0f ? (sum == 0.0f ? 0.0f : mean) : 1.0f;
    if (roots[1].z == 1u)
        value = mad(shade[32].w, mad(value, value, -1.0f), 1.0f);
    blurred[pixel] = float4(value, depth, 0.0f, 0.0f);
}
