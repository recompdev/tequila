// 51e19585b4753814, compute: motion blur's 16 x 16 tile and half-resolution velocity with depth.
// BINDS: 78f7086f197ce741
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 51e19585b4753814.compute.dxil shaders/native/51e19585b4753814.compute.hlsl
//
// Each lane gathers one 2 x 2 block for both outputs. Exchange all four values of the second
// wave together. Form 0 reuses one word four times, with a barrier before and after each read.
cbuffer Motion : register(b128, space1) { float4 params[4096]; }
Texture2D<float4> velocity : register(t0, space2);
Texture2D<float4> depth : register(t1, space2);
RWTexture2D<float4> tiles : register(u0, space2);
RWTexture2D<float4> halfSize : register(u1, space2);
SamplerState samp : register(s0);

groupshared float4 secondHalf;

float2 pick(float4 key, float4 x, float4 y)
{
    const float2 left = key.x > key.y ? float2(x.x, y.x) : float2(x.y, y.y);
    const float2 right = key.z > key.w ? float2(x.z, y.z) : float2(x.w, y.w);
    return max(key.x, key.y) > max(key.z, key.w) ? left : right;
}

// xy is the velocity at the maximum squared speed, zw the maximum and minimum.
// Strict comparison keeps the local vector on ties, including between waves.
float4 combine(float4 a, float4 b)
{
    return float4(b.z > a.z ? b.xy : a.xy, max(b.z, a.z), min(b.w, a.w));
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint index : SV_GroupIndex)
{
    // Assign the wave containing thread zero to the top half. No assumption about
    // which group indices happen to map to adjacent lanes is needed.
    const uint i = WaveGetLaneIndex() + (WaveActiveAnyTrue(index == 0) ? 0 : 32);
    const uint2 pixel = group.xy * 8 + uint2(i & 7, i >> 3);
    const float2 uv = float2(pixel * 2 + 1) * params[3].xy;
    const float4 x = velocity.GatherRed(samp, uv);
    const float4 y = velocity.GatherGreen(samp, uv);
    const float4 z = depth.GatherRed(samp, uv);
    const float scale = params[6].x, limit = params[6].y;

    const float4 speed2 = mad(y, y, x * x);
    float4 tile = float4(pick(speed2, x, y),
        max(max(speed2.x, speed2.y), max(speed2.z, speed2.w)),
        min(min(speed2.x, speed2.y), min(speed2.z, speed2.w)));

    // The pack compares the two quads across rows before it compares the halves of a row.
    const uint lane = WaveGetLaneIndex();
    tile = combine(tile, WaveReadLaneAt(tile, lane ^ 1));
    tile = combine(tile, WaveReadLaneAt(tile, lane ^ 2));
    tile = combine(tile, WaveReadLaneAt(tile, lane ^ 8));
    tile = combine(tile, WaveReadLaneAt(tile, lane ^ 16));
    tile = combine(tile, WaveReadLaneAt(tile, lane ^ 4));
    if (i == 32)
        secondHalf = tile;

    GroupMemoryBarrierWithGroupSync();
    if (i == 0) {
        tile = combine(tile, secondHalf);
        const float longest = scale * sqrt(tile.z);
        const float high = min(limit, longest);
        const float low = min(limit, scale * sqrt(tile.w));
        const float invLength = rsqrt(tile.z), invScale = rcp(scale);
        const float inverse = invLength == 0 || invScale == 0 ? 0 : invLength * invScale;
        const float shorten = longest > 1e-6f ? high * inverse : 0;
        precise float2 scaled = scale * tile.xy;
        tiles[group.xy] = float4(scaled * shorten, high, low);
    }

    const float2 v = scale * pick(z, x, y);
    // Add the depth bias before subtracting the sample, as in form 0.
    precise float nearZ = max(max(z.x, z.y), max(z.z, z.w));
    precise float linearZ = select(params[4].z == 0, 0.0f, params[4].z * rcp((1 + params[4].w) - nearZ));
    const float length2 = mad(v.x, v.x, v.y * v.y);
    const float speed = sqrt(length2);
    const float clipped = min(limit, speed);
    const float factor = select(speed > 1e-6f && clipped != 0, clipped * rsqrt(length2), 0.0f);
    halfSize[pixel] = float4(v * factor, linearZ, clipped);
}
