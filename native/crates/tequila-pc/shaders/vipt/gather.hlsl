// Runs on the root signatures of indirect_diffuse_lighting:CS_FinalGather.
// They hand its view and its surfaces to the tracer.
// GATHER_B: 940c2635dc1312f4, else 2dc364df5d3278b8.
// (Not as VIPT 0.4.2 has it: "gbufferFull" reads what it keeps before it writes, and leaves out pictures it has no use for.)
#include "shared.hlsli"
#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
#endif
cbuffer CbMain : register(b128, space1) { uint4 cbMain_d[32]; };
cbuffer CbTile : register(b129, space1) { uint4 cbTile_d[181]; };
cbuffer CbCam : register(b130, space1) { uint4 cbCam_d[13]; };
ByteAddressBuffer camBuf : register(t128, space1);
ByteAddressBuffer giBuf : register(t129, space1);
ByteAddressBuffer envBuf : register(t130, space1);
ByteAddressBuffer expBuf : register(t131, space1);
#ifdef GATHER_B
Texture2D<float4> depthTex : register(t4, space2);
Texture2D<float4> altDepthTex : register(t6, space2);
Texture2D<float4> normalTex : register(t12, space2);
Texture2D<float4> bentTex : register(t16, space2);
Texture2D<float4> treesLow : register(t13, space2);
Texture2D<float4> treesHigh : register(t14, space2);
#else
Texture2D<float4> depthTex : register(t3, space2);
Texture2D<float4> altDepthTex : register(t5, space2);
Texture2D<float4> normalTex : register(t6, space2);
Texture2D<float4> bentTex : register(t11, space2);
Texture2D<float4> treesLow : register(t9, space2);
Texture2D<float4> treesHigh : register(t10, space2);
#endif
Texture2D<uint4> sorts : register(t7, space2); // the title's stencil: 8 lets light through
RWByteAddressBuffer world : register(u247, space1);

#ifdef NUMBERS
uint srvBias(uint i) { return startOf(i); }
#else
uint srvBias(uint i) { return ((ud[1].w >> (i << 1)) & 3u) << 2; }
#endif
float3 decodeOct24(float3 rgb)
{
    uint3 n8 = uint3(255.0 * rgb);
    uint n24 = n8.x | (n8.y << 8) | (n8.z << 16);
    float2 e = 0.000488400517 * float2(n24 & 4095u, (n24 >> 12) & 4095u) - 1.0;
    float nz = 1.0 - abs(e.x) - abs(e.y), t = saturate(-nz);
    float2 xy = e + float2(e.x >= 0.0 ? -t : t, e.y >= 0.0 ? -t : t);
    return normalize(float3(xy, nz));
}
void view(out float4 c8, out float4 c24, out float3 c40, out float4 c68)
{
    uint b = srvBias(0);
    c8 = asfloat(camBuf.Load4(b + 8)); c24 = asfloat(camBuf.Load4(b + 24));
    c40 = asfloat(camBuf.Load3(b + 40)); c68 = asfloat(camBuf.Load4(b + 68));
}
// Linear depth of output pixel "pix", as the title computes it.
float linearDepth(uint2 pix, float4 c8, float4 c68)
{
    float own = depthTex.Load(int3(pix, 0)).x;
    if (own == 0.0) return 0.0;
    float2 uv = saturate((float2(pix) + 0.5) * asfloat(cbMain_d[1].zw));
    uint2 full = uint2(c68.xy * uv);
    float d = (cbMain_d[20].y & 1u) ? abs(altDepthTex.Load(int3(full, 0)).x) : all(full == pix) ? own : depthTex.Load(int3(full, 0)).x;
    return c8.x / ((c8.y + 1.0) - d);
}

[numthreads(1, 1, 1)]
void begin()
{
    uint tick = world.Load(4) == MAGIC ? world.Load(0) + 1u : 1u;
    if (tick == 0u) tick = 2u;
    float2 size = asfloat(cbMain_d[1].xy);
    uint2 full = uint2(size + 0.5), last = world.Load2(16);
    if (any(last != full)) tick = 1u;
    world.Store2(0, uint2(tick, MAGIC));
    world.Store2(16, full);
    float4 c8, c24, c68; float3 c40;
    view(c8, c24, c40, c68);
    float exposure = asfloat(expBuf.Load(srvBias(3) + 4));
    uint a = OFF_CAM + (tick & 1u) * 96u;
    world.Store4(a, uint4(asuint(float3(c8.z, c24.y, c40.x)), asuint(exposure)));
    world.Store4(a + 16, uint4(asuint(float3(c8.w, c24.z, c40.y)), 0));
    world.Store4(a + 32, uint4(asuint(float3(c24.x, c24.w, c40.z)), 0));
    world.Store4(a + 48, uint4(asuint(-asfloat(cbCam_d[12].xyz)), 0));
    world.Store(28, asuint(exposure));
    world.Store4(896, uint4(world.Load(808), world.Load2(800), 0));
    world.Store(808, 0);
    MARK(1u)
    // The title does not go over its lamps in every frame: what was taken out
    // of them ("lampsKnown") holds for this one only.
    world.Store(OFF_PATH + 388u, world.Load(OFF_PATH + 396u));
    world.Store(OFF_PATH + 396u, 0u);
    world.Store(OFF_PATH + 636u, 0u); // tiles that show a bulb
    world.Store(OFF_PATH + 512u, 0u);
    world.Store3(OFF_PATH + 528u, world.Load3(OFF_PATH + 516u)); // the haze, for the log
    world.Store3(OFF_PATH + 516u, 0u);
    world.Store2(OFF_PATH + 548u, world.Load2(OFF_PATH + 540u)); // what is woven, and velvet
    world.Store2(OFF_PATH + 540u, 0u);
    world.Store2(OFF_PATH + 560u, uint2(0u, world.Load(OFF_PATH + 560u))); // what lets light through
    world.Store4(1008, uint4(cbMain_d[14].x, cbMain_d[14].w, cbMain_d[14].z, cbMain_d[13].w));
}

// Far off the rays' scene has no trees, and under a forest there was as much light as in
// a field: up to five times the title's. The title has a map of its woods, how high the
// ground is and how thick they stand, and takes light off by it at the end of this pass:
// near by little, where it has the trees themselves, from 150 m all of it. By as much
// here, but where the rays find the trees (to 40 m, most are gone at 60) they alone say it.
#define WOODS_FROM 40.0
#define WOODS_ALL 60.0
float onMap(Texture2D<float4> map, float2 uv)
{
    // (By hand: not every build hands its samplers over.)
    uint2 size;
    map.GetDimensions(size.x, size.y);
    float2 at = saturate(uv) * float2(size) - 0.5, f = frac(at);
    int2 i = int2(floor(at)), last = int2(size) - 1;
    #define M(a, b) map.Load(int3(clamp(i + int2(a, b), 0, last), 0)).x
    return lerp(lerp(M(0, 0), M(1, 0), f.x), lerp(M(0, 1), M(1, 1), f.x), f.y);
}
float woods(uint2 id, float z, float4 c8, float4 c68)
{
    uint gi = srvBias(1u), env = srvBias(2u);
    float4 a = asfloat(giBuf.Load4(gi + 1944u)); // with the distance: slope, start; how high woods are, how soon they count
    if (all(id == 0u)) world.Store3(928, giBuf.Load3(gi + 1972u)); // what is left of the light under them
    // (So far off that none counts: no need to ask the maps.)
    float fade = 1.0 - saturate(z * a.x + a.y);
    if (!(z > WOODS_FROM) || !(fade > 0.0) || (sorts.Load(int3(id, 0)).y & 8u)) return 0.0;
    float4 c24 = asfloat(camBuf.Load4(srvBias(0u) + 24u));
    float3 c40 = asfloat(camBuf.Load3(srvBias(0u) + 40u));
    float2 ndc = float2(2.0 * c68.z * (float(id.x) + 0.5) - 1.0, 1.0 - 2.0 * c68.w * (float(id.y) + 0.5));
    float3 p = float3(c8.z * ndc.x + c8.w * ndc.y + c24.x, c24.y * ndc.x + c24.z * ndc.y + c24.w, c40.x * ndc.x + c40.y * ndc.y + c40.z) * z - asfloat(cbCam_d[12].xyz);
    float low = asfloat(envBuf.Load(env + 1744u));
    float3 to = asfloat(envBuf.Load3(env + 1756u));
    float2 uv = to.yz * p.xy + asfloat(envBuf.Load2(env + 1772u));
    float ground = onMap(treesLow, uv), thick = onMap(treesHigh, uv);
    float above = p.z - low - (to.x - low) * ground - asfloat(giBuf.Load(gi + 1988u));
    float v = saturate(thick * a.w) * (1.0 - saturate(above / a.z - thick)) * fade * saturate((z - WOODS_FROM) / (WOODS_ALL - WOODS_FROM));
    return v > 0.0 && v <= 1.0 ? v : 0.0;
}

// Every pixel of the picture, with what the fourth channel holds.
[numthreads(8, 8, 1)]
void gbufferFull(uint3 id : SV_DispatchThreadID)
{
    uint2 f = world.Load2(16);
    if (any(id.xy >= f.xy) || f.x * f.y > PIXELS) return;
    float4 c8 = asfloat(camBuf.Load4(srvBias(0u) + 8u)), c68 = asfloat(camBuf.Load4(srvBias(0u) + 68u));
    float z = linearDepth(id.xy, c8, c68);
    float4 t = normalTex.Load(int3(id.xy, 0));
    uint at = OFF_FG + (id.y * f.x + id.x) * 16u;
    // How open the place is: "wideCone" kept it before it changed it.
    uint cone;
    if (world.Load(OFF_PATH + 392u) & 4u) cone = world.Load(at + 12u) & 0xffffffu;
    else
    {
        uint3 c = uint3(saturate(bentTex.Load(int3(id.xy, 0)).xyz) * 255.0 + 0.5);
        cone = c.x | c.y << 8 | c.z << 16;
    }
    // (Bit 8 of the third word, for a pixel without a second layer, which has that one's normal there: the title's stencil
    // has 8. That is what lets light through, and where its lighting takes the place for indoors whatever else says.)
    uint third = uint(saturate(t.w) * 255.0 + 0.5) | ((sorts.Load(int3(id.xy, 0)).y & 8u) ? 256u : 0u);
    world.Store4(at, uint4(asuint(z), z > 0.0 ? packNormal(decodeOct24(t.xyz)) : 0u, third,
                           cone | uint(woods(id.xy, z, c8, c68) * 127.0 + 0.5) << 24));
}

#ifdef PAINT
// Car paint and wet things have two surfaces: the normals' picture is of what
// lies under (its last channel: 7 bits of roughness), "layer" of the varnish or
// the water on it. The title marks them with 8; leaves too, which its own
// stencil tells apart (8 there: lets light through).
#ifdef GATHER_B
Texture2D<uint4> kinds : register(t20, space2);
Texture2D<float4> layer : register(t22, space2);
#else
Texture2D<uint4> kinds : register(t14, space2);
Texture2D<float4> layer : register(t16, space2);
#endif
[numthreads(8, 8, 1)]
void paint(uint3 id : SV_DispatchThreadID)
{
    uint2 f = world.Load2(16);
    if (any(id.xy >= f.xy) || f.x * f.y > PIXELS) return;
    uint gi = kinds.Load(int3(id.xy, 0)).y;
    if ((gi & 8u) == 0u) return;
    if (transmitsLight(sorts.Load(int3(id.xy, 0)).y, gi))
    {
        // Leaves and curtains are told before they are lit ("leaves"), not only after
        // ("putLight"): when the camera turns they come to tiles that had none, and
        // were lit there for a frame as a wall is, in squares.
        uint tile = OFF_LEAF + ((id.y >> 3) * ((f.x + 7u) >> 3) + (id.x >> 3)) * 4u;
        world.Store(tile, (world.Load(tile) & 0xffff0000u) | leafStamp(world.Load(0)));
        return;
    }
    float4 t = layer.Load(int3(id.xy, 0));
    uint3 n = uint3(255.0 * t.xyz + 0.5);
    uint at = OFF_FG + (id.y * f.x + id.x) * 16u + 8u;
    uint2 v = world.Load2(at);
    v.x = (v.x & 255u) | n.x << 8 | n.y << 16 | n.z << 24;
    v.y = (v.y & 0xffffffu) | uint(saturate(t.w) * 127.0 + 0.5) << 24 | 0x80000000u;
    world.Store2(at, v);
    if (all((id.xy & 7u) == 3u)) world.InterlockedAdd(OFF_PATH + 512u, 1u);
}
#endif
