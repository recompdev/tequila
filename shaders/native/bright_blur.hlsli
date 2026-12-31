// The two passes of a 13-tap blur that holds bright texels back: 3d002bca51069e01 along x, f753697c1c03772b along y.
// The including source names the axes: ALONG is the one the taps lie on, ACROSS the other. LINE is how far apart two
// lines of the group's texels are.
//
// A group's 64 pixels share the 160 texels they need, of which each reads 13. Lanes are numbered along x, so texels that
// are neighbours in x have to be neighbours in group memory: lanes that read eight texels apart meet in the same bank.
// Form 0 lays them out so for the pass along y alone, and its pass along x takes a third longer than that one. Three of
// its barriers are gone, as nothing is read between the stores, and the weights are constants and not looked up in a
// table. The arithmetic and its order are form 0's, with the halves it rounds the texels to and, before taps 1 and 4,
// the sums.
cbuffer Roots : register(b0, space0) { uint4 roots[2]; }
cbuffer Frame : register(b128, space1) { uint4 frame[4096]; }
ByteAddressBuffer scales : register(t128, space1);
ByteAddressBuffer sizes : register(t0, space2);
Texture2D<float4> source : register(t1, space2);
Texture2D<float4> strength : register(t2, space2);
RWTexture2D<float4> blurred : register(u0, space2);

groupshared uint2 texels[192];

uint place(uint along, uint across)
{
    uint2 at;
    at.ALONG = along;
    at.ACROSS = across;
    return at.y * LINE + at.x;
}
void keep(uint at, float4 v)
{
    const uint4 h = f32tof16(v);
    texels[at] = h.xz | h.yw << 16;
}
float4 kept(uint at)
{
    const uint2 h = texels[at];
    return f16tof32(uint4(h.x, h.x >> 16, h.y, h.y >> 16));
}

// A texel's colour over 1 + its brightness, and that weight.
float4 weigh(int2 at, int2 low, int2 high, float2 scale, float k)
{
    const float3 c = source.Load(int3(max(low, min(high, at)), 0)).xyz * scale.x;
    const float d = mad(mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)), k, 1.0f);
    precise const float weight = 1.0f / d;
    precise const float3 product = c * weight;
    return float4(select(c == 0.0f, 0.0f, product) * scale.y, any(or(c < 0.0f, c > 0.0f)) ? weight : 0.0f);
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint index : SV_GroupIndex)
{
    const uint2 size = sizes.Load2(min((roots[1].z << 5) + ((roots[1].w >> 28) & 12u), 0x7fffffc0u));
    const float2 scale = asfloat(scales.Load2((roots[1].w & 3u) << 2));
    float k = 0.0f;
    if (frame[3].z != 0u)
        k = strength.Load(int3(0, 0, 0)).x;

    const int2 low = min(0, int2(size) - 1), high = max(0, int2(size) - 1);
    const uint2 local = uint2(index & 7u, index >> 3), pixel = group.xy * 8u + local;
    const uint along = local.ALONG, across = local.ACROSS;
    int2 first = int2(pixel), step = 0;
    first.ALONG -= 6;
    step.ALONG = 8;

    keep(place(along, across), weigh(first, low, high, scale, k));
    keep(place(along + 8u, across), weigh(first + step, low, high, scale, k));
    if (along < 4u)
        keep(place(along + 16u, across), weigh(first + step * 2, low, high, scale, k));
    GroupMemoryBarrierWithGroupSync();

    if (all(pixel < size)) {
        static const float weights[7] = { 0.1824951171875f, 0.1644287109375f, 0.1201171875f, 0.0711669921875f, 0.034210205078125f, 0.013336181640625f, 0.00421905517578125f };
        const uint middle = place(along + 6u, across), next = place(1u, 0u);
        float4 sum = weights[0] * kept(middle);
        [unroll] for (uint i = 1u; i < 7u; ++i) {
            if (i == 1u || i == 4u)
                sum = f16tof32(f32tof16(sum));
            sum = mad(kept(middle + i * next), weights[i], sum);
            sum = mad(kept(middle - i * next), weights[i], sum);
        }
        precise const float whole = 1.0f / max(sum.w, 0.00010001659393310547f);
        precise const float3 result = float3(sum.xy * whole, mad(sum.z, whole, 0.0f));
        blurred[pixel] = float4(result, 1.0f);
    }
}
