// A made-up frame for the tests of VIPT's passes: a sky, a ground that runs to the horizon, blocks on it, water and people, noise on all of it.
// The views come as they are listed in the test, to be written, from place 160 of the heap on.
#include "shared.hlsli"
#include "starts.hlsli"
RWByteAddressBuffer world : register(u247, space1);
#define W 1707u
#define H 960u
#define OUT(type, n) RWTexture2D<type> out##n = ResourceDescriptorHeap[160u + n]
uint h(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; return x ^ (x >> 16); }
float r(uint2 p, uint n) { return float(h(p.x + p.y * 4096u + h(n)) >> 8) / 16777216.0; }

struct Spot { float z; float3 n; float rough; bool water, person, coat, leaf; };
Spot spot(uint2 p)
{
    Spot s;
    float y = (float(p.y) + 0.5) / float(H);
    uint2 b = p / uint2(90u, 120u);
    s.z = 0.0; s.n = float3(0.0, 0.0, 1.0);
    bool wall = y > 0.12 && r(b, 1u) < 0.35;
#ifdef NO_SKY
    bool sky = false;
#else
    bool sky = y < 0.3;
#endif
    if (wall) { s.z = 4.0 + 90.0 * r(b, 2u) + 0.01 * float(p.x % 90u); s.n = float3(r(b, 3u) - 0.5, r(b, 4u) - 0.5, 0.1); }
    else if (!sky) s.z = min(1.6 / max(y - 0.3, 0.001), 900.0);
    s.n = normalize(s.n + 0.25 * (float3(r(p, 5u), r(p, 6u), r(p, 7u)) - 0.5));
    s.rough = 0.1 + 0.85 * r(b, 8u);
#ifdef DRY
    s.water = false;
#else
    s.water = !wall && s.z > 0.0 && p.x > 1100u;
#endif
    s.person = wall && r(b, 9u) < 0.2;
    s.coat = wall && !s.person && r(b, 10u) < 0.3;
    s.leaf = wall && !s.person && !s.coat && r(b, 11u) < 0.3;
    return s;
}
// (As the title packs them.)
float3 packed24(float3 n)
{
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 e = n.xy;
    if (n.z < 0.0) e = (1.0 - abs(n.yx)) * float2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    uint2 q = uint2(round((e * 0.5 + 0.5) * 4095.0));
    uint v = q.x | q.y << 12;
    return float3(v & 255u, (v >> 8) & 255u, v >> 16) / 255.0;
}
uint nine(float3 c) { uint e = 15u + 9u; c *= exp2(24.0 - float(20u)); uint3 m = uint3(clamp(c, 0.0, 511.0)); return m.x | m.y << 9 | m.z << 18 | 20u << 27; }

void camera(uint at, float shift)
{
    world.Store4(at, uint4(asuint(float3(1.0, 0.0, 0.0)), asuint(0.5)));
    world.Store4(at + 16u, uint4(asuint(float3(0.0, 0.0, 0.6)), 0u));
    world.Store4(at + 32u, uint4(asuint(float3(0.0, 1.0, 0.1)), 0u));
    world.Store4(at + 48u, uint4(asuint(float3(100.0 + shift, 200.0, 12.0)), 0u));
}
#define TICK 77u
void head()
{
    [loop] for (uint i = 0u; i < 65536u; i += 16u) if (i >= 9216u && i < 16384u) world.Store4(i, 0u);
    world.Store4(0, uint4(TICK, MAGIC, 0u, 0u));
    world.Store4(16, uint4(W, H, 0u, asuint(0.5)));
    world.Store4(48, uint4(asuint(normalize(float3(0.4, 0.3, 0.7))), 1u));
    world.Store4(64, uint4(asuint(float3(9.0, 8.0, 7.0)), 200u));
    world.Store4(80, uint4(asuint(float3(100.0, 200.0, 12.0)), TICK));
    world.Store2(104, uint2(asuint(1.0), asuint(0.0)));
#ifdef HALF_SHOWN
    world.Store(108, asuint(0.5));
#endif
    world.Store2(112, uint2(50u << 26 | 3u << 16 | 15u, asuint(600.0)));
    world.Store(124, asuint(0.05));
    camera(OFF_CAM, 0.0); camera(OFF_CAM + 96u, 0.1);
    world.Store3(928, asuint(float3(0.3, 0.4, 0.35)));
    world.Store(OFF_PATH + 392u, 15u);
    world.Store4(OFF_RISE, uint4(asuint(2.0), 0u, 0u, 0u));
    world.Store4(OFF_WATER, uint4(5u, 0u, 0u, 0u));
    world.Store2(OFF_WATER + 16u, uint2(W, H));
    world.Store(OFF_WATER + 184u, TICK);
}
void surfaces(uint2 p)
{
    uint i = p.y * W + p.x, side = TICK & 1u;
    Spot s = spot(p);
    uint3 top = uint3(packed24(normalize(s.n + 0.1)) * 255.0 + 0.5);
    world.Store4(OFF_FG + i * 16u, uint4(asuint(s.z), s.z > 0.0 ? packNormal(s.n) : 0u,
        uint(s.rough * 255.0) | top.x << 8 | top.y << 16 | top.z << 24,
        h(i) & 0xffffffu | uint(127.0 * r(p / 40u, 20u)) << 24 | (s.coat ? 0x80000000u : 0u)));
    float3 light = float3(r(p, 21u), r(p, 22u), r(p, 23u)) * (0.2 + 3.0 * r(p / 70u, 24u));
    world.Store2(OFF_LIGHT + i * 8u, packHalf4(light, s.person ? 1.0 : 0.0));
    world.Store2(OFF_GLOW + i * 8u, packHalf4(light.zyx * 0.5, r(p / 30u, 25u) < 0.1 ? 9000.0 : 50.0 * r(p, 26u)));
    world.Store(OFF_THRU + i * 4u, s.person || (s.leaf && r(p, 27u) < 0.8) ? nine(light.yzx) : 0xffffffffu);
    world.Store(OFF_SUN + i * 4u, r(p / 50u, 28u) < 0.5 ? uint(r(p, 29u) < 0.9) | 0x8000u : 0u);
    world.Store(stuffAt(i), r(p / 60u, 30u) < 0.3 ? 0x400000u | (TICK & 7u) << 23 | 32u << 16 | h(p.x / 60u) & 0xffffu : 0u);
    // (What people had, and have.)
    world.Store4(pathAt(i, side), s.person ? uint4(nine(light), packNormal(s.n), 0u, f32tof16(s.z) | peopleMark(TICK)) : uint4(h(i), h(i + 1u), 7u, 0x80001234u));
    world.Store4(pathAt(i, side ^ 1u), s.person && r(p, 31u) < 0.9 ? uint4(nine(light), packNormal(s.n), nine(light * 1.1), f32tof16(s.z * 1.01) | peopleMark(TICK - 1u) | (h(i) & 7u) << 23) : uint4(h(i), 0u, 7u, 0x80001234u));
    world.Store2(heldAt(i, side), uint2(nine(light.zxy), 0u));
    world.Store2(heldAt(i, side ^ 1u), uint2(0u, nine(light.zxy * 0.9)));
    // What the water had: this frame's, and its rays' in the other half.
    uint wet = s.water ? f32tof16(s.z) | 3u << 26 : 0u;
    world.Store2(OFF_WATER + 256u + (PIXELS + i) * 8u, uint2(nine(light), wet));
    world.Store2(OFF_WATER + 256u + i * 8u, uint2(s.water ? f32tof16(20.0) | (r(p, 32u) < 0.5 ? 256u | uint(255.0 * r(p / 20u, 33u)) : 0u) << 16 | (1u + uint(100.0 * r(p, 34u))) << 25 : 0u, 0u));
    world.Store(OFF_LEAF + ((p.y >> 3) * ((W + 7u) >> 3) + (p.x >> 3)) * 4u, 0u);
    if (all((p & 7u) == 0u))
    {
        uint2 t = p >> 3;
        uint at = OFF_RISE + 16u + (t.y * ((W + 7u) >> 3) + t.x) * 16u;
        float3 a = float3(r(t, 40u), r(t, 41u), r(t, 42u)) * 2.0 - 1.0, b = float3(r(t, 43u), r(t, 44u), r(t, 45u)) * 2.0 - 1.0;
        world.Store4(at, uint4(f32tof16(a.x) | f32tof16(a.y) << 16, f32tof16(a.z), f32tof16(b.x) | f32tof16(b.y) << 16, f32tof16(b.z)));
    }
}

// ------------------------------------------------ what the title's filters leave, for "putLight", "putGleam", "wideCone"
[numthreads(8, 8, 1)]
void insteadScene(uint3 id : SV_DispatchThreadID)
{
    if (all(id.xy == 0u))
    {
        head();
#ifdef CUT_TOO
        world.Store(112, 7u << 16 | 15u);
#endif
    }
    if (any(id.xy >= uint2(W, H))) return;
    surfaces(id.xy);
    Spot s = spot(id.xy);
    OUT(uint4, 0); OUT(uint4, 1); OUT(float4, 2); OUT(float4, 3); OUT(float4, 4); OUT(float4, 5); OUT(float4, 6);
    out0[id.xy] = uint4(0u, s.coat || s.leaf ? 8u : 1u, 0u, 0u);
    out1[id.xy] = uint4(0u, s.leaf ? 8u : 1u, 0u, 0u);
    out2[id.xy] = s.person ? float4(0.002, 0.001, 0.0, 0.0) : 0.0;
    float3 c = float3(r(id.xy, 60u), r(id.xy, 61u), r(id.xy, 62u));
    out3[id.xy] = float4(c, 0.0);
    out4[id.xy] = asfloat(nine(c.zyx)).xxxx;
    out5[id.xy] = asfloat(nine(c.yzx)).xxxx;
    out6[id.xy] = float4(c.zxy, 0.0);
}
[numthreads(8, 8, 1)]
void coneScene(uint3 id : SV_DispatchThreadID)
{
    if (all(id.xy == 0u)) head();
    if (any(id.xy >= uint2(W, H))) return;
    surfaces(id.xy);
    OUT(float4, 0);
    out0[id.xy] = float4(r(id.xy, 63u), r(id.xy, 64u), r(id.xy, 65u), 1.0);
}

// ------------------------------------------------ the title's surfaces, for "gbufferFull" and "paint"
[numthreads(8, 8, 1)]
void gatherScene(uint3 id : SV_DispatchThreadID)
{
    if (all(id.xy == 0u))
    {
        head();
#ifdef NO_MIRRORS
        world.Store(OFF_PATH + 392u, 11u);
#endif
    }
    if (any(id.xy >= uint2(W, H))) return;
    surfaces(id.xy);
    Spot s = spot(id.xy);
    OUT(float, 0); OUT(float, 1); OUT(float4, 2); OUT(float4, 3); OUT(float4, 4); OUT(float4, 5); OUT(uint4, 6); OUT(uint4, 7); OUT(float4, 8);
    out0[id.xy] = s.z > 0.0 ? 1.0 - 0.1 / s.z : 0.0;
    out1[id.xy] = s.z > 0.0 ? -(1.0 - 0.1 / (s.z * 1.1)) : 0.0;
    out2[id.xy] = float4(packed24(s.n), s.rough);
    out3[id.xy] = float4(r(id.xy, 66u), r(id.xy, 67u), r(id.xy, 68u), 0.0);
    if (all(id.xy < 256u)) { out4[id.xy] = r(id.xy / 8u, 69u); out5[id.xy] = r(id.xy / 8u, 70u); }
    out6[id.xy] = uint4(0u, s.leaf ? 8u : 1u, 0u, 0u);
    out7[id.xy] = uint4(0u, s.coat || s.leaf ? 8u : 1u, 0u, 0u);
    out8[id.xy] = float4(packed24(normalize(s.n + 0.1)), 0.1);
}

// ------------------------------------------------ lamps
float3 lampAt(uint n) { return float3(r(uint2(n, 0u), 80u) * 120.0 - 60.0, r(uint2(n, 1u), 80u) * 120.0 - 60.0, r(uint2(n, 2u), 80u) * 12.0 - 6.0); }
// One of the 128 words the title keeps of lamp "n".
uint lampWordOf(uint n, uint at)
{
    uint x = h(n * 128u + at);
    float u = float(x >> 8) / 16777216.0;
    if (at < 12u) return asuint(lampAt(n)[at >> 2]);
    if (at == 12u) return f32tof16(5.0 + 20.0 * u) | x << 16;
    if (at == 16u) return (x & 0x3fe01ffu) | (f32tof16(0.5 + u) & 32736u) << 17;
    if (at == 20u || at == 32u) return f32tof16(u - 0.5) | f32tof16(0.3) << 16;
    if (at == 24u) return f32tof16(-0.7) | (x & 3u) << 30 | (x & 0x0f000000u) | ((x >> 4) % 5u == 0u ? 0x1de0000u & h(x) : 0u);
    if (at == 36u) return f32tof16(0.2);
    if (at == 44u) return f32tof16(0.1 + u) | f32tof16(0.3) << 16;
    if (at == 60u) return f32tof16(u) | (x & 0xff0000u) | (x % 9u) << 24;
    if (at == 88u) return n % 37u == 5u ? 0u : asuint(1.0 + 5.0 * u);
    return x;
}
// (One lane of the picture for each word.)
#define LAMP_WORDS(buffer, lamps, id) { uint k_ = id.y * 1712u + id.x; if (k_ < (lamps) * 128u) buffer.Store(k_ * 4u, lampWordOf(k_ >> 7, (k_ & 127u) << 2)); }
[numthreads(8, 8, 1)]
void lampsScene(uint3 id : SV_DispatchThreadID)
{
    RWByteAddressBuffer frame = ResourceDescriptorHeap[160];
    RWBuffer<float> cells = ResourceDescriptorHeap[161];
    uint k = id.y * 1712u + id.x;
    if (k < 1024u && k != 443u) frame.Store(k * 4u, asuint(1.0));
    [loop] for (uint i = 0u; i < 8u; i++) if (k * 8u + i < 1572864u)
        cells[k * 8u + i] = asfloat(i == 0u ? h(k) & 0x0f00107fu : h(k + i) & h(k * 3u + i));
    if (k > 0u) return;
    head();
    frame.Store(1772u, 32u);
    world.Store4(OFF_MASK, 0u); world.Store4(OFF_MASK + 16u, 0u);
}
// Ours beside the title's own list: every fifth of its lamps, and some that only nearly are one of its.
[numthreads(8, 8, 1)]
void knownScene(uint3 id : SV_DispatchThreadID)
{
    RWByteAddressBuffer lights = ResourceDescriptorHeap[160];
    uint k = id.y * 1712u + id.x;
    LAMP_WORDS(lights, 1024u, id)
    if (k < 200u)
    {
        uint n = k * 5u, a = OFF_LAMP + k * LAMP_SIZE;
        bool nearly = k % 11u == 3u;
        world.Store4(a, uint4(asuint(lampAt(n)), asuint(f16tof32(lampWordOf(n, 12u) & 65535u)) + uint(k % 7u == 2u)));
        world.Store4(a + 16u, uint4(0u, 0u, 0u, lampWordOf(n, 24u) >> 30 ^ uint(nearly)));
        world.Store4(a + 48u, uint4(0u, 0u, lampWordOf(n, 28u), 0u));
        world.Store4(a + 64u, uint4(lampWordOf(n, 44u), 0u, 0u, h(k) & ~3u | (k % 13u == 0u) | (k % 3u == 0u ? 2u : 0u)));
    }
    if (k < 4096u) world.Store(OFF_GONE + (k & 1023u) * 4u, 0u);
    if (k < 1024u) world.Store(OFF_NAME + k * 4u, k % 5u == 0u ? k / 5u : 255u);
    if (k > 0u) return;
    head();
    world.Store(76, 200u);
    world.Store(OFF_PATH + 436u, 0x7f7fffffu);
}
// Ours in this frame, and what the title was told to leave out in the last: some the same, some a little moved, some of another kind beside them.
[numthreads(8, 8, 1)]
void sameScene(uint3 id : SV_DispatchThreadID)
{
    uint k = id.y * 1712u + id.x;
    if (k < 256u)
    {
        uint a = OFF_LAMP + k * LAMP_SIZE, n = (k * 7u + 3u) % 256u;
        world.Store3(a, asuint(lampAt(k)));
        world.Store(a + 76u, h(k));
        float3 p = lampAt(n) + float3(100.0, 200.0, 12.0) + (n % 3u == 0u ? 4.0 : n % 5u == 0u ? 0.05 : 0.0);
        world.Store4(OFF_GONE + k * 16u, uint4(asuint(p), (n % 5u == 1u ? h(n + 999u) : h(n)) & ~3u | (h(k) & 1u)));
        world.Store(OFF_CLIP + k * 256u, h(k) & 0xffffu);
    }
    if (k > 0u) return;
    head();
    world.Store(76, 200u);
    world.Store(OFF_PATH + 396u, 239u);
}
