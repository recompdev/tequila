// BINDS: 1f074af35dc199ca
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -validator-version 1.6 -WX -Fo "$env:TEMP\ca2eb17ebc82d5bf.mesh.obj" ca2eb17ebc82d5bf.mesh.hlsl
/*
Finish in x64 Developer PowerShell from shaders/native with SDK 10.0.26100.0 x64
dxc on PATH. Run the Build line first. As in build_gbuffer.py, restore contraction
only for explicit FMad and put TEXCOORD9 in 6.w. DXC omits empty PSG1. Insert it
before validation in a temporary copy of the SDK assembler driver.

$stem = "$env:TEMP\ca2eb17ebc82d5bf.mesh"
$asm = Get-Content -Raw ..\..\native\tools\meshes\asm.cpp
$part = @'
  std::vector<char> b0((char*)o->GetBufferPointer(), (char*)o->GetBufferPointer()+o->GetBufferSize());
  auto word = [&](size_t n)->UINT32& { return ((UINT32*)b0.data())[n]; };
  if (word(7)<4 || memcmp(b0.data()+word(11),"PSV0",4)) return 2;
  b0.insert(b0.begin()+44, 4, 0);
  UINT32 at=word(12)+4, empty[]={0x31475350,8,0,8};
  b0.insert(b0.begin()+at,(char*)empty,(char*)(empty+4));
  word(6)+=20; word(7)++; word(11)=at;
  for (UINT32 j=8;j<8+word(7);j++) if (j!=11) word(j)+=j<11?4:20;
  ComPtr<IDxcBlobEncoding> updated;
  if (FAILED(u->CreateBlob(b0.data(),(UINT32)b0.size(),DXC_CP_ACP,&updated))) return 3;
  o=updated;
'@
$hook = '  ComPtr<IDxcOperationResult> q;'
$asm.Replace($hook, $part + [char]10 + $hook) | Set-Content -Encoding ascii "$stem.cpp"
cl.exe /nologo /EHsc /O2 "$stem.cpp" "/Fo$stem.asm.obj" "/Fe$stem.exe"
$ir = (dxc -dumpbin "$stem.obj") -join [char]10
$ir = $ir -replace '(@dx\.op\.tertiary\.f32\(i32 46, [^)]+\)), !dx\.precise !\d+', '$1'
$ir = $ir.Replace('i8 1, i32 4, i8 3,', 'i8 1, i32 6, i8 3,')
$ir | Set-Content -Encoding ascii "$stem.ll"
& "$stem.exe" "$stem.ll" "$stem.dxil"
*/
// Wind-deformed palette mesh. The current and the previous place of a vertex
// come out of one walk, so that what both frames need is read and worked out
// once. What is read when, and by which lane, is meant: see main.
// LARP_PC_NATIVE_SHADERS=0 runs the pack's program instead.
#include "gbuffer_words.hlsli"

cbuffer Roots : register(b0) { uint4 root[5]; }
SamplerState smp0 : register(s0);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer vertexData : register(t3, space1);
ByteAddressBuffer windData : register(t128, space1);
ByteAddressBuffer gusts : register(t1, space2);
ByteAddressBuffer volumes : register(t0, space2);
ByteAddressBuffer previousGusts : register(t2, space2);
static const uint LIMIT = 0x7fffffc0u;

static const uint coefficients[] = {
    0x3e633333u, 0x3eaa4a8cu, 0x3ebfc7c5u, 0x3ebac92au, 0x3e99999au, 0x3e6147aeu, 0x3df5c28fu, 0x00000000u,
    0x3f41080bu, 0x3ecc3fc4u, 0x3e0488c6u, 0x3cc955b4u, 0x00000000u, 0xbc23d70au, 0xbca3d70au, 0x00000000u,
    0x3ee33333u, 0x3f2a4a8cu, 0x3f3fc7c5u, 0x3f3ac92au, 0x3f19999au, 0x3ee147aeu, 0x3e75c28fu, 0x00000000u,
    0x4041080bu, 0x3fcc3fc4u, 0x3f0488c6u, 0x3dc955b4u, 0x00000000u, 0xbd23d70au, 0x3da3d70au, 0x00000000u,
    0xbf810000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
    0xbf9f0000u, 0xbf9f0000u, 0xbf9f0000u,
};

// Use 16-bit limbs for mulhi so this shader needs no 64-bit capability.
uint mulHigh(uint a, uint b)
{
    uint lo = a & 65535u, hi = a >> 16u;
    uint x = b & 65535u, y = b >> 16u;
    uint carry = hi * x + ((lo * x) >> 16u);
    return hi * y + (carry >> 16u) + (((carry & 65535u) + lo * y) >> 16u);
}

uint groupRemainder(uint index, uint count, out uint quotient)
{
    uint r = uint(4294966784.0f * (1.0f / float(count)));
    r += mulHigh(r, (0u - count) * r);
    quotient = mulHigh(index, r);
    uint rem = index - quotient * count;
    [unroll] for (uint step = 0; step < 2; ++step)
    {
        quotient += uint(rem >= count);
        rem = rem >= count ? rem - count : rem;
    }
    return rem;
}

float4 project(ByteAddressBuffer camera, uint at, float3 p)
{
    float4 x = camera.Load<float4>(at);
    float4 y = camera.Load<float4>(at + 16);
    float4 z = camera.Load<float4>(at + 32);
    float4 origin = camera.Load<float4>(at + 48);
    return origin + mad(z, p.z, mad(y, p.y, x * p.x));
}

uint tableSlot(uint at) { return min(descriptors.Load(at) & 0x0fffffffu, 999999u); }

// The two frames round alike but for one thing: the translation tests the
// components of the current one for zero, and puts a floor under the squared
// length of the previous one. Both are kept, so every bit stays as it was.
float dot3(float3 p, float3 q) { return mad(p.z, q.z, mad(p.y, q.y, p.x * q.x)); }
float along(float3 p, float3 q) { return mad(p.z, q.z, mad(p.x, q.x, p.y * q.y)); }
float3 turned(float3 x, float3 y, float3 z, float3 p) { return mad(p.z, z, mad(p.y, y, p.x * x)); }
float3 crossed(float3 u, float3 v) { return mad(v.zxy, u.yzx, -(v.yzx * u.zxy)); }
float2 fraction(float2 p) { float2 f = frac(p); return select(f >= 1.0f, 0.99999994f, f); }
float2 halfPair(uint w) { return f16tof32(uint2(w, w >> 16)); }
float3 times0(float3 v, float r, bool old) { return select(!old & (v == 0), 0.0f, v * r); }
float overRoot(float square, bool old) { return rsqrt(old ? max(square, TINY) : square); }
float3 unit(float3 v, bool old) { return times0(v, overRoot(len2(v), old), old); }
// Where x lies between the two halves of a word.
float ramp(float x, uint range)
{
    float2 r = halfPair(range);
    return saturate(mul0(x - r.x, 1.0f / (r.y - r.x)));
}

// The lanes that take the wind of one frame of an instance together: how many
// they are, which one this is, and where the lane of a number is in the wave
// (first + step * number). The volumes and the gusts are dealt out to them, as
// each one costs two waits: for its record, and for a sample that hangs on it.
// What they find is then added up in the records' order, to the same bits.
struct Team { uint size, mine, first, step; uint lane(uint number) { return first + step * number; } };

// What one volume adds, and its weight. Current volumes start at zero.
// Previous volumes start at the supplied record count. Only the latter can
// reach the translated byte clamp.
float4 volumeAt(uint first, uint index, uint base, float3 position, float level, SamplerState sampler_)
{
    uint offset = (first + index) * 144u;
    uint at = base + offset, limit = LIMIT - base;
    // Zero-based walks access at most 256 records plus a 0..12 byte shift.
    // Keep the fallback for wrapped or out-of-range previous offsets.
    bool inside = (first == 0) | (offset <= limit - 128u);
    float4 info, range;
    float3 origin, lower, scale, bias, gain, strength;
    float2 size;
    if (inside) {
        info = volumes.Load<float4>(at + 128);
        origin = volumes.Load<float3>(at);
        size = volumes.Load<float2>(at + 24);
    } else {
        info = volumes.Load<float4>(base + min(offset + 128, limit));
        origin = volumes.Load<float3>(base + min(offset, limit));
        size = volumes.Load<float2>(base + min(offset + 24, limit));
    }
    // Lanes have volumes of their own here, and so maps of their own.
    Texture2D<float4> field = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(asuint(info.w)))];
    float3 delta = position - origin;
    float2 uv = float2(size.x * delta.x, mad(-delta.y, size.y, 1.0f));
    float3 wind = field.SampleLevel(sampler_, uv, info.y * delta.z).xyz;
    // The rest of the record is wanted only once the sample is there.
    if (inside) {
        strength = volumes.Load<float3>(at + 36);
        range = volumes.Load<float4>(at + 48);
        lower = volumes.Load<float3>(at + 64);
        scale = volumes.Load<float3>(at + 80);
        bias = volumes.Load<float3>(at + 96);
        gain = volumes.Load<float3>(at + 112);
    } else {
        strength.xy = volumes.Load<float2>(base + min(offset + 36, limit));
        strength.z = volumes.Load<float>(base + min(offset + 44, limit));
        range.x = volumes.Load<float>(base + min(offset + 48, limit));
        range.yz = volumes.Load<float2>(base + min(offset + 52, limit));
        range.w = volumes.Load<float>(base + min(offset + 60, limit));
        lower = volumes.Load<float3>(base + min(offset + 64, limit));
        scale = volumes.Load<float3>(base + min(offset + 80, limit));
        bias = volumes.Load<float3>(base + min(offset + 96, limit));
        gain = volumes.Load<float3>(base + min(offset + 112, limit));
    }
    wind = mad(saturate((wind - lower) * scale), gain, bias);
    uint mode = asuint(info.z);
    if (mode == 1u) {
        float d = mad(wind.x, wind.x, wind.y * wind.y);
        wind.xy = mul0(wind.xy, d > 0.0001f ? rsqrt(d) : 0.0f);
    } else if (mode == 2u) {
        float d = len2(wind);
        wind = mul0(wind, d > 0.0001f ? rsqrt(d) : 0.0f);
    }
    float hi = saturate(((position.z - level) - range.z) * range.w);
    float lo = saturate((range.x + (level - position.z)) * range.y);
    float weight = info.x * (hi < 1.0f ? 1.0f : 0.0f);
    float lateral = hi > 0 ? strength.y * hi : strength.x * lo;
    float vertical = (strength.z * wind.z) * (1.0f - max(hi, lo));
    return float4(lateral * wind.xy, vertical, weight);
}
float3 volumeWind(uint first, uint end, uint base, float3 position, float level, SamplerState sampler_, Team team)
{
    if (first >= end) return 0;
    uint count = min(256u, end - first);
    float3 sum = 0;
    [loop] for (uint from = 0; from < count; from += team.size) {
        float4 mine = 0;
        if (from + team.mine < count) mine = volumeAt(first, from + team.mine, base, position, level, sampler_);
        uint turns = min(team.size, count - from);
        [loop] for (uint i = 0; i < turns; ++i) {
            float4 one = WaveReadLaneAt(mine, team.lane(i));
            sum = mad(one.xyz, one.w, sum);
        }
    }
    return sum;
}

// The wind over the ground: it follows the slope below p, and fades with height.
float3 groundWind(float3 p, uint w, bool old, uint tableX, uint volumeBase, Team team)
{
    Texture2D<float4> ground = ResourceDescriptorHeap[tableSlot(tableX + 588u)];
    SamplerState volumeSampler = SamplerDescriptorHeap[64];
    float2 size = float2(((dimensions(ground).xy - 1u) & 65535u) + 1u);
    float4 base = windData.Load<float4>(w + 160u);
    float2 heights = windData.Load<float2>(w + 176u);
    float3 fall = windData.Load<float3>(w + 224u);
    float3 origin = windData.Load<float3>(w + 236u);
    float3 scale = windData.Load<float3>(w + 256u);
    float3 slope = windData.Load<float3>(w + 268u);
    uint count = windData.Load(w);
    float2 uv = float2(scale.y * (p.x - origin.x), mad(-(p.y - origin.y), scale.z, 1.0f));
    float4 g = ground.GatherRed(smp0, uv);
    float2 f = fraction(mad(size, uv, -0.5f));
    float dx = g.x - g.w, dz = g.z - g.w, twice = slope.y + slope.y;
    float row = mad(dz, f.x, g.w);
    float level = mad(scale.x, mad(mad(g.y - g.x, f.x, g.x) - row, f.y, row), origin.z);
    float cross_ = mad(slope.z, g.y, mad(-slope.z, dz, -(slope.z * g.x)));
    float3 normal = float3(twice * mad(cross_, f.y, slope.z * dz),
                           (slope.x * -2.0f) * mad(slope.z * ((g.y - g.z) - dx), f.x, slope.z * dx),
                           -(twice * (slope.x + slope.x)));
    normal = unit(normal, old);
    float3 sum = volumeWind(old ? count : 0u, old ? count << 1u : count, volumeBase, p, level, volumeSampler, team);
    float3 wind = sum + base.xyz * mad(heights.y - heights.x, saturate(base.w * p.z), heights.x);
    float3 tangent = mad(normal, -along(normal, wind), wind);
    float square = len2(tangent), speed = sqrt(dot3(wind, wind));
    float3 flat = select(asfloat(0x3a83126fu) < square, times0(tangent, overRoot(square, old), old) * speed, 0.0f);
    return mad(fall.z * saturate((fall.x + (level - p.z)) * fall.y), flat - wind, wind);
}

// The strongest of up to 256 gusts, on top of the wind.
float3 gustWind(float3 wind, float3 p, uint w, bool old, uint tableX, uint viewBits, Team team)
{
    uint count = min(windData.Load(w + 284u), 256u);
    float3 top = 0, blow = 0;
    if (count != 0) {
        SamplerState fieldSampler = SamplerDescriptorHeap[66];
        Texture2D<float4> wideMap = ResourceDescriptorHeap[tableSlot(tableX + 732u)];
        Texture2D<float4> pushMap = ResourceDescriptorHeap[tableSlot(tableX + 612u)];
        Texture2D<float4> gustMap = ResourceDescriptorHeap[tableSlot(tableX + 724u)];
        float4 a = windData.Load<float4>(w + 184u);
        float3 b = windData.Load<float3>(w + 200u), amount = windData.Load<float3>(w + 212u);
        float3 wide = amount * wideMap.SampleLevel(fieldSampler, b.z * (p.xy - b.xy), 0.0f).xyz;
        float3 push = pushMap.SampleLevel(fieldSampler, a.z * (p.xy - a.xy), 0.0f).xyz;
        float2 off = a.w * mad(push.xy, 2.0f, -1.0f);
        float square = len2(push);
        float3 much = select(asfloat(0x3a83126fu) < square, times0(push, overRoot(square, old), old), 0.0f);
        uint base = (viewBits >> (old ? 24u : 26u)) & 12u;
        [loop] for (uint from = 0; from < count; from += team.size) {
            float3 mine = 0, way = 0;
            if (from + team.mine < count) {
                uint at = base + (from + team.mine) * 60u;
                float4 g0, g1, g2;
                float2 g3;
                if (old) {
                    g0 = previousGusts.Load<float4>(at);
                    g1 = previousGusts.Load<float4>(at + 16u);
                    g2 = previousGusts.Load<float4>(at + 32u);
                    g3 = previousGusts.Load<float2>(at + 52u);
                } else {
                    g0 = gusts.Load<float4>(at);
                    g1 = gusts.Load<float4>(at + 16u);
                    g2 = gusts.Load<float4>(at + 32u);
                    g3 = gusts.Load<float2>(at + 52u);
                }
                float3 r = float3((p.xy - g0.xy) + off, p.z - g0.z);
                float2 uv = g3.x * float2(mad(g2.w, r.z, mad(g2.y, r.x, g2.z * r.y)),
                                          mad(-g1.y, r.z, -mad(g0.w, r.x, g1.x * r.y)));
                float3 e = (g3.y * wide) * gustMap.SampleLevel(fieldSampler, uv, 0.0f).xyz;
                mine = float3(e.xy * much.xy, times0(e, much.z, old).z);
                way = float3(g1.zw, g2.x);
            }
            uint turns = min(team.size, count - from);
            [loop] for (uint i = 0; i < turns; ++i) {
                float3 its = WaveReadLaneAt(way, team.lane(i));
                top = max(top, WaveReadLaneAt(mine, team.lane(i)));
                blow = select(abs(its) > abs(blow), its, blow);
            }
        }
    }
    return mad((top.y + top.x) + top.z, blow, wind);
}

float edge(float3 d) { return max(max(abs(d.x), abs(d.y)), abs(d.z)); }

// The wind at the root of an instance: a box around the eye, a wider one, the
// ground outside of both, and the gusts. A plain mesh takes the ground's alone.
float3 rootWind(float3 p, uint w, bool old, bool plain, uint tableX, uint viewBits, Team team)
{
    float3 wind = 0;
    float cover = 0;
    bool other = false;
    if (!plain) {
        SamplerState volumeSampler = SamplerDescriptorHeap[64];
        other = (windData.Load(w + 140u) & 4u) != 0;
        uint box = w + (other ? 488u : 296u);
        float3 q = windData.Load<float3>(box + 36u) * (p - windData.Load<float3>(box));
        float k = windData.Load<float>(box + 52u);
        float3 d = mad(q, k, -0.5f);
        if (all(abs(d) <= 0.5f)) {
            uint at = tableX + (other ? (old ? 500u : 736u) : (old ? 540u : 492u));
            Texture3D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(tableSlot(at))];
            wind = map.SampleLevel(volumeSampler, k * q, 0.0f).xyz;
            cover = saturate((other ? -10.0f : -5.0f) * (-0.5f + edge(d)));
        }
        if (1.0f > cover) {
            float3 place = windData.Load<float>(w + 444u) * (p - windData.Load<float3>(w + 392u));
            float3 scale = windData.Load<float3>(w + 428u), m = mad(place, scale, -0.5f);
            if (all(abs(m) <= 0.5f)) {
                Texture3D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(tableSlot(tableX + (old ? 388u : 620u)))];
                float3 g = map.SampleLevel(volumeSampler, scale * place, 0.0f).xyz;
                float4 base = windData.Load<float4>(w + 160u);
                float2 heights = windData.Load<float2>(w + 176u);
                float k2 = windData.Load<float>(w + 288u);
                float high = mad(heights.y - heights.x, saturate(base.w * p.z), heights.x);
                float3 e = mad(-high, base.xyz, g);
                wind = mad(mad(-e, k2, mad(-high, base.xyz, wind)), cover, mad(k2, e, base.xyz * high));
                cover = saturate(-10.0f * (-0.5f + edge(m)));
            }
        }
        if ((1.0f > cover) | !other) wind = gustWind(wind, p, w, old, tableX, viewBits, team);
    }
    if (1.0f > cover) {
        float3 low = groundWind(p, w, old, tableX, (viewBits >> 28u) & 12u, team);
        wind = plain ? low : mad(wind - low, cover, low);
    }
    return windData.Load<float>(w + 280u) * wind;
}

// What a map of the four tiles around the eye says of the shelter at a place.
float shelterAt(Buf tiles, float2 place)
{
    float2 tile = 0.001953125f * (place - asfloat(tiles.L2(0)));
    if (!(all(0.0f <= tile) && all(2.0f > tile))) return 0;
    uint at = 8u + (((uint(tile.y) << 1u) + uint(tile.x)) << 2u);
    Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(textureSlot(tiles.L(min(at, LIMIT - tiles.base))))];
    SamplerState curveSampler = SamplerDescriptorHeap[65];
    float2 uv = fraction(tile);
    return map.SampleLevel(curveSampler, float2(uv.x, 1.0f - uv.y), 0.0f).y;
}

// Hashes use the low 24 bits of each factor, but all 32 bits in the xor steps.
static const uint MASK24 = 0x00ffffffu, K = 12616645u, C = 0x3c6ef35fu;
static const float INV24 = asfloat(0x33800000u);
uint3 mix3(uint3 s)
{
    s.x += (s.y & MASK24) * (s.z & MASK24);
    s.y += (s.x & MASK24) * (s.z & MASK24);
    s.z += (s.x & MASK24) * (s.y & MASK24);
    s ^= s >> 12;
    s.x = (s.x + s.y * s.z) & MASK24;
    s.y = (s.y + s.x * s.z) & MASK24;
    s.z = (s.z + s.x * s.y) & MASK24;
    return s;
}
uint2 mix2(uint seed)
{
    uint a = (seed & MASK24) * K + C, b = (a & MASK24) * K + C;
    a += (b & MASK24) * K; b += (a & MASK24) * K;
    a ^= a >> 12; b ^= b >> 12;
    a += (b & MASK24) * K; b += (a & MASK24) * K;
    return (uint2(a, b) ^ (uint2(a, b) >> 12)) & MASK24;
}
// The components are multiples of 2^-23. Nothing but zero is under the floor
// that the previous frame has for a squared length, so the frames agree.
float2 direction(uint2 h)
{
    float2 d = mad(asfloat(0x34000000u), float2(h), -1.0f);
    return mul0(d, rsqrt(mad(d.x, d.x, d.y * d.y)));
}

// Where the wind goes in the space of an instance, and how fast.
float projected(float3 axis, float square, float3 wind)
{
    return 0.0f < square ? mul0(dot3(axis, wind), rsqrt(square)) : 0.0f;
}
struct Air { float3 dir; float speed; };
Air airIn(float3 x, float3 y, float3 z, float3 wind, bool old)
{
    float3 a = float3(projected(x, len2(x), wind), projected(y, len2(y), wind), projected(z, len2(z), wind));
    float square = dot3(a, a);
    Air air;
    air.speed = sqrt(square);
    air.dir = select(asfloat(0x38d1b717u) < air.speed, times0(a, overRoot(square, old), old), 0.0f);
    return air;
}

// A branch and what its hash gives: the same for the two frames, as is how far
// along it the next one sits.
struct Branch {
    float3 u, v;
    float2 uv, dir, hz, amount;
    float gain, reach, displacement, slope;
    uint range;
};
// A branch as it is kept, in 80 bytes: how it bends, what it hangs on, and its
// two directions. The view ends before the translated byte clamp, so a record
// past it reads as zeros with the clamp and without.
struct Record { uint header; uint4 words; float gain; float3 u, v; };
Record recordAt(ByteAddressBuffer profiles, uint at)
{
    uint4 first = profiles.Load4(at), second = profiles.Load4(at + 16u);
    Record r;
    r.header = first.x; r.words = uint4(first.w, second.xyz); r.gain = asfloat(second.w);
    r.u = profiles.Load<float3>(at + 32u);
    r.v = profiles.Load<float3>(at + 44u);
    return r;
}
Branch branchOf(Record r, float s, float2 tree, uint index, inout uint seed)
{
    Branch b;
    uint2 place = mix2(seed + index), way = mix2(place.x);
    seed = way.x;
    b.u = r.u; b.v = r.v; b.gain = r.gain;
    b.uv = INV24 * (float2(place) + tree);
    b.dir = direction(way);
    b.reach = f16tof32(r.words.x >> 16);
    b.range = r.words.y;
    b.hz = halfPair(r.words.z) * asfloat(0x3c23d70au);
    b.amount = halfPair(r.words.w);
    uint kind = (r.header >> 8u) & 7u;
    float s2 = s * s;
    b.displacement = mad(asfloat(coefficients[kind + 8u]), s2 * s2, s2 * asfloat(coefficients[kind]));
    b.slope = mad(s2, asfloat(coefficients[kind + 24u]), asfloat(coefficients[kind + 16u])) * s;
    return b;
}
struct Basis { float3 x, y, z; };
// By how much the wind moves the tip of a branch. Turns the basis with it.
float3 bend(Branch b, float stiff, Air air, float time, bool old, inout Basis basis,
            Texture1D<float4> curve, Texture2D<float4> noise)
{
    SamplerState curveSampler = SamplerDescriptorHeap[65], noiseSampler = SamplerDescriptorHeap[67];
    float2 phase = b.hz * time;
    float strength = curve.SampleLevel(curveSampler, ramp(air.speed, b.range), 0.0f).x * b.reach;
    float2 first = noise.SampleLevel(noiseSampler, mad(phase.x, b.dir, b.uv), 0.0f).xy;
    float2 second = noise.SampleLevel(noiseSampler, mad(phase.y, b.dir, b.uv), 0.0f).xy;
    float2 shake = mad((second - first) * 2.0f, strength, mad(first, 2.0f, -1.0f))
                 * mad(strength, b.amount.y - b.amount.x, b.amount.x);
    float3 u = turned(basis.x, basis.y, basis.z, b.u), v = turned(basis.x, basis.y, basis.z, b.v);
    float3 axis = crossed(u, v);
    float2 force = mad(float2(along(u, air.dir), along(v, air.dir)), strength * b.gain, shake);
    float slopeBy = b.slope * stiff;
    if (!old & (b.slope == 0)) slopeBy = 0;
    float2 slope = slopeBy * force, step_ = b.displacement * force, square = mad(slope, slope, 1.0f);
    float2 shift = select(asfloat(0x3a83126fu) < abs(slope),
        float2(mul0(step_.x, 1.0f / slope.x), mul0(step_.y, 1.0f / slope.y)) * (-1.0f + sqrt(square)), 0.0f);
    float3 dx = mad(shift.x, axis, -(step_.x * u)), dy = mad(shift.y, axis, -(step_.y * v));
    basis.x = unit(mad(axis, -slope.x, u), old);
    basis.y = unit(mad(axis, -slope.y, v), old);
    basis.z = unit(mad(slope.y, v, mad(slope.x, u, axis)), old);
    return mad(-dy, rsqrt(square.y), -mul0(dx, rsqrt(square.x)));
}
float stiffness(uint header) { return 1.0f / max(asfloat(0x38d1b717u), f16tof32(header >> 16)); }

// The flutter of a leaf along the tangent, bitangent and normal.
float3 flutter(float speed, float time, float blue, float2 uv, float2 dir, float4 range, float4 amount, float3 more,
               Texture1D<float4> curve, Texture2D<float4> noise)
{
    SamplerState curveSampler = SamplerDescriptorHeap[65], noiseSampler = SamplerDescriptorHeap[67];
    float2 phase = (asfloat(0x3c23d70au) * range.zw) * mad(more.z, blue, time);
    float3 a = noise.SampleLevel(noiseSampler, mad(dir, phase.x, uv), 0.0f).xyz;
    float3 b = noise.SampleLevel(noiseSampler, mad(dir, phase.y, uv), 0.0f).xyz;
    float x = saturate(mul0(speed - range.x, 1.0f / (range.y - range.x)));
    float w = saturate(curve.SampleLevel(curveSampler, x, 0.0f).y);
    float3 low = float3(amount.xz, more.x), high = float3(amount.yw, more.y);
    return ((asfloat(0x3c23d70au) * blue) * mad(w, (b - a) * 2.0f, mad(a, 2.0f, -1.0f))) * mad(w, high - low, low);
}

// A plain mesh leans over a pivot on its axis, and is pushed along the wind.
float3 leaning(float3 p, float pivot, float3 x, float3 y, float3 z, float3 air, float phase, float over, float push, bool old)
{
    const float SMALL = asfloat(0x34000000u);
    float turn = mad(phase, asfloat(0x3e22f983u), -trunc(asfloat(0x3e22f983u) * phase));
    float gust = sin((turn - round(turn)) * asfloat(0x40c90fdbu));
    float3 wind = mad(0.25f * air, gust, air);
    float3 a = float3(projected(x, len2(x), wind), projected(y, len2(y), wind), projected(z, len2(z), wind));
    float height = p.z - pivot;
    float2 side = a.xy * over;
    float square = mad(side.x, side.x, side.y * side.y);
    float3 from = float3(0, 0, height), q = float3(p.xy, 0);
    if (0.0f < square) {
        float3 d = times0(float3(side, height), rsqrt(max(SMALL, mad(height, height, square))), old);
        from = d * abs(height);
        d *= select(0.0f <= from.z, 1.0f, -1.0f);
        float flat = mad(d.y, d.y, d.x * d.x);
        float2 t = times0(float3(-d.y, d.x, 0), overRoot(flat, old), old).xy;
        t = select(0.0f < sqrt(flat), t, 0.0f);
        float s = mad(t.x, p.x, t.y * p.y);
        q = float3(mad(mad(t, -s, p.xy), d.z, s * t), mad(p.y, -d.y, -(d.x * p.x)));
    }
    square = mad(q.z, q.z, mad(q.y, q.y, q.x * q.x));
    float3 n = times0(q, rsqrt(max(SMALL, square)), old), m = times0(a, rsqrt(max(SMALL, len2(a))), old);
    float3 r = mad(a * push, saturate(1.5f + along(n, m)), q);
    return mad(times0(r, rsqrt(max(SMALL, len2(r))), old), sqrt(square), float3(from.xy, pivot + from.z));
}

struct Vertex {
    precise float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float2 uv : TEXCOORD0;
    float2 uv1 : TEXCOORD11;
    float3 normal : TEXCOORD1;
    float4 tangent : TEXCOORD4;
    float3 world : TEXCOORD3;
    float scale : TEXCOORD9;
    float3 mask : TEXCOORD21;
    float4 prev : TEXCOORD10;
    nointerpolation float4 coverage : TEXCOORD17;
};

float4 unpackColor(uint w)
{
    float4 f = float4((w >> uint4(0, 8, 16, 24)) & 255u);
    // The split products already round to exactly one at 255.
    return f * 0.00390625f + f * 1.53186284e-05f;
}

// The normal and the tangent, out of one word in either of two forms.
struct Facing { float3 normal, tangent; };
Facing facingOf(uint v654)
{
    float normalZ, tangentZ, normalY, normalX, tangentY, tangentX;
    if ((0 > asint(v654))) {
        float v735 = mad(asfloat(0x3b002008u), float((1023u & v654)), -1.0f);
        float v736 = mad(asfloat(0x3b002008u), float(bits(v654, 10u, 10u)), -1.0f);
        float v737 = mad(float(bits(v654, 20u, 10u)), asfloat(0x3bc9422cu), asfloat(0xc0490fdbu));
        float v743 = ((1.0f - abs(v735)) - abs(v736));
        uint v747 = asuint(saturate((-v743)));
        uint v748 = (v747 ^ 0x80000000u);
        float v752 = (asfloat(select((0.0f <= v736), v748, v747)) + v736);
        float v755 = (asfloat(select((0.0f <= v735), v748, v747)) + v735);
        float v759 = rsqrt(mad(v743, v743, mad(v755, v755, (v752 * v752))));
        float v762 = select((v743 == 0.0f), 0.0f, (v759 * v743));
        float v765 = select((v752 == 0.0f), 0.0f, (v752 * v759));
        float v767 = mad(v737, asfloat(0x3e22f983u), (-trunc((asfloat(0x3e22f983u) * v737))));
        float v770 = select((v755 == 0.0f), 0.0f, (v755 * v759));
        float v772 = select((0.0f <= v762), 1.0f, -1.0f);
        float v776 = ((v767 - round(v767)) * asfloat(0x40c90fdbu));
        float v777 = sin(v776);
        float v778 = (v772 * v770);
        float v779 = (1.0f / mad(v759, v743, v772));
        float v780 = cos(v776);
        float v783 = select((v765 == 0.0f), 0.0f, (v765 * v779));
        float v787 = (v783 * v770);
        float v790 = mad(select((v770 == 0.0f), 0.0f, (v779 * v770)), v778, -1.0f);
        float v796 = mad(v790, v780, (-(v787 * v777)));
        float v798 = mad((v772 * v787), v780, (-(mad(v783, v765, (-v772)) * v777)));
        float v800 = mad(v778, v780, (-(v765 * v777)));
        normalZ = v762;
        tangentZ = v800;
        normalY = v765;
        normalX = v770;
        tangentY = v798;
        tangentX = v796;
    } else {
        float v665 = mad(asfloat(0x3c008081u), float((v654 & 255u)), -1.0f);
        float v667 = mad(asfloat(0x3c008081u), float(bits(v654, 8u, 8u)), -1.0f);
        float v668 = mad(asfloat(0x3c810204u), float(bits(v654, 16u, 7u)), -1.0f);
        float v671 = mad(asfloat(0x3c810204u), float(bits(v654, 23u, 7u)), -1.0f);
        float v676 = ((1.0f - abs(v665)) - abs(v667));
        float v678 = ((1.0f - abs(v668)) - abs(v671));
        uint v681 = asuint(saturate((-v676)));
        uint v684 = asuint(saturate((-v678)));
        uint v685 = (v681 ^ 0x80000000u);
        float v689 = (asfloat(select((0.0f <= v667), v685, v681)) + v667);
        uint v690 = (v684 ^ 0x80000000u);
        float v694 = (asfloat(select((0.0f <= v671), v690, v684)) + v671);
        float v698 = (asfloat(select((0.0f <= v665), v685, v681)) + v665);
        float v702 = (asfloat(select((0.0f <= v668), v690, v684)) + v668);
        float v708 = rsqrt(mad(v676, v676, mad(v698, v698, (v689 * v689))));
        float v709 = rsqrt(mad(v678, v678, mad(v702, v702, (v694 * v694))));
        float v712 = select((v698 == 0.0f), 0.0f, (v698 * v708));
        float v715 = select((v689 == 0.0f), 0.0f, (v689 * v708));
        float v718 = select((v676 == 0.0f), 0.0f, (v708 * v676));
        float v721 = select((v702 == 0.0f), 0.0f, (v702 * v709));
        float v724 = select((v694 == 0.0f), 0.0f, (v694 * v709));
        float v727 = select((v678 == 0.0f), 0.0f, (v709 * v678));
        normalZ = v718;
        tangentZ = v727;
        normalY = v715;
        normalX = v712;
        tangentY = v724;
        tangentX = v721;
    }
    Facing facing;
    facing.normal = float3(normalX, normalY, normalZ);
    facing.tangent = float3(tangentX, tangentY, tangentZ);
    return facing;
}

// The rows of an instance, and its place against the eye. Whole cells of 32
// units and their remainders are subtracted separately.
struct Pose { float4 x, y, z; };
Pose poseIn(ByteAddressBuffer rows, uint base, uint instanceID)
{
    uint at = base + (instanceID << 6u);
    Pose pose;
    pose.x = rows.Load<float4>(min(at, LIMIT));
    pose.y = rows.Load<float4>(min(at + 16u, LIMIT));
    pose.z = rows.Load<float4>(min(at + 32u, LIMIT));
    return pose;
}
Pose poseOf(uint view, uint instanceID)
{
    Buf from = buf(view);
    ByteAddressBuffer rows = ResourceDescriptorHeap[from.slot];
    return poseIn(rows, from.base, instanceID);
}
float3 rootOf(Pose pose, float4 cameraOrigin)
{
    uint cells = asuint(cameraOrigin.w);
    float2 cell = float2(asint(cells << 16) >> 16, asint(cells) >> 16);
    float2 origin = float2(pose.x.w, pose.y.w), grid = trunc(0.03125f * origin);
    return float3(mad(32.0f, grid - cell, mad(-32.0f, grid, origin - cameraOrigin.xy)), pose.z.w - cameraOrigin.z);
}

float2 readUV(uint stream, uint index, float scale)
{
    uint at = streamAddress(stream, index);
    if ((stream & 15u) == 2u) return vertexData.Load<float2>(at);
    uint word = vertexData.Load(at);
    float2 f = float2(asint(word << 16u) >> 16, asint(word) >> 16);
    // Round-to-nearest is symmetric. Only -32768 falls outside [-1,1].
    return scale * max(-1.0f, f * 3.05175781e-05f + f * 9.31350996e-10f);
}

uint groupEntry(uint command, uint groupSlot, uint shift, uint tableAt, Buf scene, out uint limit)
{
    limit = 0;
    if (!(command & 0x10000000u)) return ~0u;
    uint slot = command & 1023u;
    uint index = ((command >> 6) & 0x1ffff0u) + groupSlot;
    if (command & 0x08000000u) {
        ByteAddressBuffer list = ResourceDescriptorHeap[scene.slot];
        uint entry = list.Load(min(scene.base + ((command << 2) & 0x1ffffffcu), LIMIT));
        if (shift) {
            limit = entry >> 15;
            groupSlot = min(groupSlot, limit - 1u);
        }
        if ((entry & 32767u) == 32767u) return ~0u;
        slot = textureSlot(buf(descriptors.Load(tableAt + 200)).L(2040));
        index = ((entry & 32767u) << 4) + groupSlot;
    }
    Buffer<float4> entries = ResourceDescriptorHeap[slot];
    return asuint(entries.Load(min(index, 0x07ffffffu)).x);
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128])
{
    uint zero = root[4].y;
    uint4 tables = root[2 + zero];
    uint2 draw = root[3 + zero].yz;
    uint viewBits = root[4 + zero].z;
    uint volumeBase = (viewBits >> 28) & 12;
    uint3 tableAt = (tables.xyz >> 5) << 2;
    uint4 sceneViews = descriptors.Load4(tableAt.x + 344);
    uint4 meshViews = descriptors.Load4(tableAt.y + 8);
    Buf scene = buf(sceneViews.x);
    Buf geometry = buf(meshViews.w);
    ByteAddressBuffer mesh = ResourceDescriptorHeap[geometry.slot];
    uint meshBase = geometry.base;
    uint2 header = mesh.Load2(meshBase);

    // Words of the draw. They are read beside the chain that finds the vertex,
    // so that after the walks only what depends on it is left to wait for.
    const uint4 views = descriptors.Load4(tableAt.y + 24u);
    const uint cameraWord = descriptors.Load(tableAt.y + 44u);
    const uint4 streams = vertexData.Load4(0);
    const uint secondUV = vertexData.Load(16);
    const uint2 aux = vertexData.Load2(48);
    const float4 low = vertexData.Load<float4>(96), scale = vertexData.Load<float4>(112);
    Buf params = cbv(descriptors.Load(tableAt.z));
    ByteAddressBuffer paramData = ResourceDescriptorHeap[params.slot];
    Buf settings = buf(meshViews.y), material = buf(sceneViews.w);
    const bool plain = paramData.Load(params.base + 36) == 0u;
    const uint useInstancePhase = settings.L(36);
    const float phaseOverride = asfloat(settings.L(0));
    const uint materialWord = material.L(min(settings.L(20) * 48u + 4u, LIMIT - material.base));
    const uint paletteWord = scene.L(min(draw.y + 8u, LIMIT - scene.base));

    uint shift = draw.x >> 29;
    uint first = (group.x & 0x01ffffffu) << shift;
    uint vertexSlot = 0, primitiveSlot = 0;
    if (shift) {
        uint counts = mesh.Load(meshBase + 12);
        // Both divisors are in [1,128]. The two translated reciprocal
        // corrections reduce to exact integer division over these lanes.
        vertexSlot = tid / (1 + (counts & 127u));
        primitiveSlot = tid / (1 + bits(counts, 7, 7));
    }
    uint limit;
    uint groupSlot = first + vertexSlot;
    uint entry = groupEntry(draw.x, groupSlot, shift, tableAt.x, scene, limit);
    uint meshletIndex, instanceIndex;
    if (asint(entry) >= 0) {
        meshletIndex = entry & 65535u;
        instanceIndex = entry >> 16;
    } else {
        meshletIndex = groupRemainder(groupSlot, header.x & 131071u, instanceIndex);
    }

    Buf instances = buf(views.y);
    const uint instanceWord = instances.L(min(instanceIndex << 2, LIMIT - instances.base));
    const uint instanceID = instanceWord & 65535u;
    uint2 piece = mesh.Load2(meshBase + min(12u + (meshletIndex << 4), LIMIT - meshBase));
    uint indexStart = ((header.x << 4) & 0x1ffff0u) | 12u;
    uint vertexStart = ((piece.x << 2) & 65536u) | (piece.y & 65535u);
    uint primitiveStart = ((piece.x << 1) & 65536u) | (piece.y >> 16);
    uint nv = (piece.x & 127u) + 1;
    uint np = bits(piece.x, 7, 7) + 1;
    uint copies = shift ? min(first + (1u << shift), limit) - first : 1u;
    uint vertexLimit = nv * copies, primitiveLimit = np * copies;
    uint waveVertices = WaveReadLaneFirst(vertexLimit);
    uint waveTriangles = WaveReadLaneFirst(primitiveLimit);

    // The triangle and the vertex are read together: one wait, and no branch
    // before it. A lane past the last one reads the first and drops it.
    uint triangleAt = indexStart + ((primitiveStart + (tid < primitiveLimit ? tid - np * primitiveSlot : 0u)) << 2);
    uint vertexAt = indexStart + (header.y << 2) + ((vertexStart + (tid < vertexLimit ? tid - nv * vertexSlot : 0u)) << 1);
    uint word = mesh.Load(meshBase + min(triangleAt, LIMIT - meshBase));
    uint pair = mesh.Load(min((vertexAt & 0x7ffffffcu) + meshBase, LIMIT));

    // Keep only the packed triangle live across the walks.
    uint packed = 0;
    bool hasTriangle = tid < primitiveLimit;
    if (hasTriangle) {
        uint3 t = ((word >> uint3(0, 7, 14)) & 127u) + nv * primitiveSlot;
        packed = t.x | (t.y << 10) | (t.z << 20);
    }

    Vertex vertex = (Vertex)0;
    if (tid < vertexLimit) {
        const uint vertexIndex = (vertexAt & 2u) ? pair >> 16 : pair & 65535u;
        const uint2 xy = vertexData.Load2(streamAddress(streams.x, vertexIndex));
        const float3 raw = mad(float3(xy.x >> 8, (xy.x & 255u) | ((xy.y << 8) & 0xffff00u), xy.y >> 16), scale.xyz, low.xyz);
        const float3 local = asuint(low.w) == 0 ? raw.zyx : asuint(low.w) == 1 ? raw.yzx : raw;

        float3 bent = local, oldBent = local;
        float2 speeds = 0;      // The wind's in either frame, for the flutter of the leaves.
        float2 tree = 0;        // The tree's own hash, for the same.
        bool flutters = false;
        float windPhase = 0;
        bool still = !plain & (abs(phaseOverride) > 0.0f);
        if (!plain & !still & (useInstancePhase != 0u)) {
            Buf current = buf(meshViews.z);
            const uint windWord = current.L(min(current.base + (instanceID << 6u) + 60u, LIMIT) - current.base);
            still = bits(windWord, 16u, 8u) != 0u;
            windPhase = asfloat(0x3b808081u) * float(windWord >> 24u);
        }
        if (!still) {
            // What the walks need of the instance is read again after them
            // instead of staying in registers all the while.
            Buf cameraView = cbv(cameraWord);
            ByteAddressBuffer cameraData = ResourceDescriptorHeap[cameraView.slot];
            const float4 cameraOrigin = cameraData.Load<float4>(cameraView.base + 208);
            const float3 fieldOrigin = cameraData.Load<float3>(cameraView.base + 192);
            Buf profile = buf(descriptors.Load(tableAt.y));
            ByteAddressBuffer profiles = ResourceDescriptorHeap[profile.slot];
            const uint profileBase = profile.base, profileLimit = LIMIT - profile.base;
            float4 air = 0, oldAir = 0;
            // A wave of one instance walks through the wind once: its even
            // lanes for this frame, its odd ones for the one before. That
            // takes lanes 0 and 1 at least. In a wave with pieces of
            // several instances every lane takes both frames by itself.
            const uint lanes = WaveActiveAllEqual(instanceID) ? WaveActiveBallot(true).x : 0u;
            const uint number = lanes == ~0u ? 32u : firstbitlow(~lanes), here = WaveGetLaneIndex();
            const bool together = number > 1u;
            Team team;
            team.size = together ? number >> 1 : 1u;
            team.mine = together ? here >> 1 : 0u;
            team.first = together ? here & 1u : here;
            team.step = together ? 2u : 0u;
            uint job = team.mine >= team.size ? 2u : together ? here & 1u : 0u;
            [loop] for (; job < 2u; job += together ? 2u : 1u) {
                const bool old = job != 0u;
                // Neighbouring lanes read different views here, and different maps in rootWind.
                Buf view = buf(old ? meshViews.x : meshViews.z);
                ByteAddressBuffer rows = ResourceDescriptorHeap[NonUniformResourceIndex(view.slot)];
                const Pose pose = poseIn(rows, view.base, instanceID);
                const float3 at = rootOf(pose, cameraOrigin);
                float3 from = at - fieldOrigin;
                float shelter = 0;
                if (!plain) {
                    const uint last = ((max(dimensions(profiles).x, profileBase) - profileBase) / 80u) - 1u;
                    const float height = f16tof32(profiles.Load(min(last * 80u, profileLimit) + profileBase) >> 16) * asfloat(0x3f4ccccdu);
                    shelter = shelterAt(buf(descriptors.Load(tableAt.x + 296)), from.xy);
                    from = mad(height, pose.z.xyz, at) - fieldOrigin;
                }
                const float3 wind = rootWind(from, ((viewBits & 3u) << 2) + (old ? 680u : 0u), old, plain, tableAt.x, viewBits, team);
                const float4 found = float4(wind, shelter);
                if (old) oldAir = found; else air = found;
            }
            if (together) {
                air = WaveReadLaneAt(air, 0u);
                oldAir = WaveReadLaneAt(oldAir, 1u);
            }
            const Pose pose = poseOf(meshViews.z, instanceID), oldPose = poseOf(meshViews.x, instanceID);
            const float2 times = asfloat(buf(descriptors.Load(tableAt.x + 220)).L2(1544));
            if (plain) {
                const float3 root_ = rootOf(pose, cameraOrigin), oldRoot = rootOf(oldPose, cameraOrigin);
                const float pivot = paramData.Load<float>(params.base + 80u);
                const float2 pushes = paramData.Load<float2>(params.base + 100u);
                const float3 leans = paramData.Load<float3>(params.base + 112u);
                // The angle about the axis, by a polynomial.
                const float ratio = mul0(local.y, 1.0f / local.x), size = abs(ratio);
                const bool steep = !(size <= 1.0f);
                const float t = asfloat(select(steep, asuint(1.0f / size), 0x7fffffffu & asuint(ratio))), t2 = t * t;
                float poly = mad(t2, asfloat(0x3caaae5fu), asfloat(0xbdae5a36u));
                poly = mad(poly, t2, asfloat(0x3e3876e2u));
                poly = mad(poly, t2, asfloat(0xbea91d04u));
                poly = mad(poly, t2, asfloat(0x3f7ff738u));
                uint angle = select(steep, asuint(mad(-t, poly, asfloat(0x3fc90fdbu))), asuint(t * poly));
                angle = select(!(0.0f <= ratio), angle ^ 0x80000000u, angle);
                const float half_ = asfloat(angle);
                const bool left = 0.0f > local.x, middle = 0.0f == local.x, below = 0.0f > local.y, above = 0.0f <= local.y;
                angle = select(above & left, asuint(asfloat(0x40490fdbu) + half_), angle);
                angle = select(below & left, asuint(asfloat(0xc0490fdbu) + half_), angle);
                angle = select(middle & above, 0x3fc90fdbu, select(middle & below, 0xbfc90fdbu, angle));
                // How far out and how high the vertex sits.
                const float out_ = saturate(asfloat(0x7f800000u) * sqrt(mad(local.y, local.y, local.x * local.x)));
                const float push = pushes.y * mul0(out_, 1.0f / max(asfloat(0x3c23d70au), mad(out_, 1.0f - pushes.x, pushes.x)));
                const float up = saturate(mul0(leans.z * (local.z - pivot), 1.0f / -pivot));
                const float over = leans.y * mul0(up, 1.0f / max(asfloat(0x3c23d70au), mad(up, 1.0f - leans.x, leans.x)));
                const float high = mad(local.z, 0.5f, -trunc(0.5f * local.z));
                const float swing = asfloat(0x3f490fdbu) * saturate(push);
                const float around = asfloat(angle) + sin((high - round(high)) * asfloat(0x40c90fdbu));
                const float2 cell = fraction(asfloat(0x3dcccccdu) * (root_ - fieldOrigin).xy);
                const float2 oldCell = fraction(asfloat(0x3dcccccdu) * (oldRoot - fieldOrigin).xy);
                const float start = mad(asfloat(0x3eb33333u), times.x, mad(asfloat(0x40490fdbu), cell.x, asfloat(0x40490fdbu) * cell.y));
                const float oldStart = mad(asfloat(0x3eb33333u), times.y, mad(asfloat(0x40490fdbu), oldCell.x, asfloat(0x40490fdbu) * oldCell.y));
                bent = leaning(local, pivot, pose.x.xyz, pose.y.xyz, pose.z.xyz, air.xyz, mad(swing, around, start), over, push, false);
                oldBent = leaning(local, pivot, oldPose.x.xyz, oldPose.y.xyz, oldPose.z.xyz, oldAir.xyz, oldStart + swing * around, over, push, true);
            } else {
                // Both frames bend the same chain of branches: one walk reads
                // each branch and works its hash out once.
                const uint profileIndex = uint(mad(255.0f, unpackColor(vertexData.Load(streamAddress(aux.y, vertexIndex))).x, 0.5f));
                const uint own = profileIndex * 80u;
                const uint3 header_ = profiles.Load3(own + profileBase);
                const uint count = header_.x & 255u;
                uint phaseSeed = asuint(windPhase);
                if (useInstancePhase == 0u) {
                    uint2 given = settings.L2(40);
                    phaseSeed = given.y;
                    if ((given.x & 1u) == 0u) {
                        uint3 h = asuint(int3(10.0f * float3(pose.x.w, pose.y.w, pose.z.w))) * 0x915f77f5u + C;
                        h.x += h.y * h.z; h.y += h.x * h.z; h.z += h.x * h.y;
                        h ^= h >> 16;
                        phaseSeed = h.x + h.y * h.z;
                    }
                }
                const uint a = (phaseSeed & MASK24) * K + C, b = (a & MASK24) * K;
                const float3 hashed = float3(mix3(uint3(a, b + C, ((b + 0x4cdf5a75u) & MASK24) * K + C)));
                uint seed = asuint(INV24 * hashed.z);
                tree = hashed.xy;
                speeds = sqrt(float2(len2(air.xyz), len2(oldAir.xyz)));
                flutters = true;

                Texture1D<float4> curve = ResourceDescriptorHeap[tableSlot(tableAt.y + 40)];
                Texture2D<float4> noise = ResourceDescriptorHeap[tableSlot(tableAt.x + 480)];
                const float2 clock = times * asfloat(0x3e22f983u);
                const Air now = airIn(pose.x.xyz, pose.y.xyz, pose.z.xyz, air.xyz, false);
                const Air then = airIn(oldPose.x.xyz, oldPose.y.xyz, oldPose.z.xyz, oldAir.xyz, true);
                Basis basis, oldBasis;
                basis.x = float3(1, 0, 0); basis.y = float3(0, 1, 0); basis.z = float3(0, 0, 1);
                oldBasis = basis;
                // Only the first branch of the chain is in the lee of what stands around it.
                float2 lee = 1.0f - float2(air.w, oldAir.w);
                float3 moved = 0, oldMoved = 0;
                uint chain = header_.y, index = count != 0 ? chain & 255u : profileIndex;
                Record next = recordAt(profiles, profileBase + index * 80u);
                [loop] for (uint i = 0; i < count; ++i) {
                    const Record mine = next;
                    const uint its = index;
                    // The one after it comes while the samples of this one are on their way.
                    chain = i == 3u ? header_.z : chain >> 8u;
                    index = i + 1u < count ? chain & 255u : profileIndex;
                    next = recordAt(profiles, profileBase + index * 80u);
                    const Branch branch_ = branchOf(mine, f16tof32(next.words.x), tree, its, seed);
                    const float stiff = stiffness(mine.header);
                    moved = mad(bend(branch_, stiff, now, clock.x, false, basis, curve, noise), lee.x, moved);
                    oldMoved = mad(bend(branch_, stiff, then, clock.y, true, oldBasis, curve, noise), lee.y, oldMoved);
                    lee = 1.0f;
                }
                const float3 from = profiles.Load<float3>(own + 56u + profileBase), way = profiles.Load<float3>(own + 68u + profileBase);
                const float s = saturate(mad(local.z - from.z, way.z, mad(local.x - from.x, way.x, (local.y - from.y) * way.y)));
                const Branch last = branchOf(next, s, tree, profileIndex, seed);
                const float stiff = stiffness(next.header);
                bent = mad(bend(last, stiff, now, clock.x, false, basis, curve, noise), lee.x, moved);
                oldBent = mad(bend(last, stiff, then, clock.y, true, oldBasis, curve, noise), lee.y, oldMoved);
            }
        }

        // The rest of the vertex, read after the walks so that none of it is live across them.
        uint at = streamAddress(streams.y, vertexIndex);
        if ((streams.y & 15u) == 6u) vertex.color0 = unpackColor(vertexData.Load(at));
        else vertex.color0 = vertexData.Load<float4>(at);
        const uint tangentWord = vertexData.Load(streamAddress(streams.z, vertexIndex));
        const Facing facing = facingOf(tangentWord);
        const bool flip = bits(tangentWord, 30u, 1u) == 1u;
        if (flutters) {
            // The leaf's own hash is of the tree's and of a color.
            const uint leaf = (asuint(vertex.color0.y) & MASK24) * K + C;
            const uint3 g = mix3(uint3((asuint(INV24 * tree) & MASK24) * K + C, leaf));
            const float2 leafUV = INV24 * float2(g.xy), leafDir = direction(mix3(g * K + C).xy);
            const float2 clock = asfloat(buf(descriptors.Load(tableAt.x + 220)).L2(1544)) * asfloat(0x3e22f983u);
            const float4 range = paramData.Load<float4>(params.base + 128u), amount = paramData.Load<float4>(params.base + 144u);
            const float3 more = paramData.Load<float3>(params.base + 160u);
            Texture1D<float4> curve = ResourceDescriptorHeap[tableSlot(tableAt.y + 40)];
            Texture2D<float4> noise = ResourceDescriptorHeap[tableSlot(tableAt.x + 480)];
            const float3 f = flutter(speeds.x, clock.x, vertex.color0.z, leafUV, leafDir, range, amount, more, curve, noise);
            const float3 oldF = flutter(speeds.y, clock.y, vertex.color0.z, leafUV, leafDir, range, amount, more, curve, noise);
            const float3 t = facing.tangent, n = facing.normal;
            const float3 across = mad(n.zxy, t.yzx, -(n.yzx * t.zxy)) * select(flip, -1.0f, 1.0f);
            bent = mad(f.z, n, mad(f.x, t, mad(f.y, across, bent))) + local;
            oldBent = mad(oldF.z, n, mad(oldF.x, t, mad(oldF.y, across, oldBent))) + local;
        }

        const Pose pose = poseOf(meshViews.z, instanceID), oldPose = poseOf(meshViews.x, instanceID);
        Buf current = buf(meshViews.z);
        ByteAddressBuffer transforms = ResourceDescriptorHeap[current.slot];
        const uint now = current.base + (instanceID << 6u);
        const uint paletteRow = transforms.Load(min(now + 52u, LIMIT)), windWord = transforms.Load(min(now + 60u, LIMIT));
        Buf cameraView = cbv(cameraWord);
        ByteAddressBuffer cameraData = ResourceDescriptorHeap[cameraView.slot];
        const float4 cameraOrigin = cameraData.Load<float4>(cameraView.base + 208);

        float3 n = facing.normal;
        if (len2(n) < 0.1f) n = float3(0, 0, 1);
        n = mad(n.z, pose.z.xyz, mad(n.y, pose.y.xyz, n.x * pose.x.xyz));
        vertex.normal = halves(rsqrt(max(len2(n), TINY)) * n);
        float3 tangent = mad(facing.tangent.z, pose.z.xyz, mad(facing.tangent.y, pose.y.xyz, pose.x.xyz * facing.tangent.x));
        vertex.tangent = float4(halves(tangent), flip ? -1.0f : 1.0f);
        vertex.world = turned(pose.x.xyz, pose.y.xyz, pose.z.xyz, bent) + rootOf(pose, cameraOrigin);
        float3 was = turned(oldPose.x.xyz, oldPose.y.xyz, oldPose.z.xyz, oldBent) + rootOf(oldPose, cameraOrigin);
        vertex.scale = sqrt(len2(pose.x.xyz));

        float4 clip = project(cameraData, cameraView.base + 352u, vertex.world);
        float4 previous = project(cameraData, cameraView.base + 416u, was);
        float2 viewport = asfloat(buf(views.x).L2(68));
        vertex.prev = float4(viewport * (float2(0.5f, -0.5f) * previous.xy), previous.zw);
        uint hidden = buf(views.z).L((instanceID >> 5) << 2) & (1u << (instanceWord & 31u));
        vertex.pos = hidden ? float4(0, 0, 0, 1) : clip;
        if (!hasTriangle) packed = hidden;

        Texture1D<float4> palette = ResourceDescriptorHeap[textureSlot(paletteWord)];
        uint width = ((dimensions(palette).x - 1u) & 65535u) + 1u;
        uint shiftBits = width & 7u;
        uint rows = width >> (8u - shiftBits);
        uint row = asint(paletteRow) < 0 ? 0u : paletteRow >> 24;
        uint column = uint(mad(255.0f, vertex.color0.b, 0.5f));
        uint texel = (row >= rows ? rows - 1u : row) * (256u >> shiftBits) + column;
        vertex.color1 = palette.Load(int2(texel, 0));
        vertex.coverage = float4(asfloat(0x3b808081u) * float(bits(instanceWord, 16u, 8u)), float(instanceID),
                                 asfloat(0x3b808081u) * float2(bits(windWord, 16u, 8u), windWord >> 24u));
        vertex.mask = unpackColor(vertexData.Load(streamAddress(aux.x, vertexIndex))).rgb;

        float2 uv = readUV(streams.w, vertexIndex, scale.w);
        float2 uv1 = readUV(secondUV, vertexIndex, scale.w);
        float selector = paramData.Load<float>(params.base + 172);
        float3 u = float3(1, 0, 0), v = float3(0, 1, 0);
        if (!(selector < 0)) {
            Buf rowsView = buf(descriptors.Load(tableAt.x + 192u));
            ByteAddressBuffer uvData = ResourceDescriptorHeap[rowsView.slot];
            uint offset = (materialWord >> 16) * 96u + uint(selector) * 12u;
            // Both UV sets share the same two rows. Keep the per-word
            // clamp and uint wrap fallback in read3 for boundary cases.
            u = asfloat(read3(uvData, rowsView.base, offset));
            v = asfloat(read3(uvData, rowsView.base, offset + 48u));
        }
        float2 col0 = float2(u.x, v.x), col1 = float2(u.y, v.y), bias = float2(u.z, v.z);
        vertex.uv = mad(col0, uv.x, mad(col1, uv.y, bias));
        vertex.uv1 = mad(col0, uv1.x, mad(col1, uv1.y, bias));
    } else {
        // When a lane has fewer local vertices than the first lane, the
        // packed program passes through these words in the unused slots.
        vertex.color0 = asfloat(uint4(np * primitiveSlot, primitiveSlot, piece.x << 1, piece.y >> 16));
        vertex.mask.xy = asfloat(uint2(np - 1u, primitiveSlot));
    }

    bool invalid = ((waveVertices - 1u) >= 128u) | ((waveTriangles - 1u) >= 128u);
    uint vertexCount = invalid ? 1u : waveVertices;
    uint triangleCount = invalid ? 1u : waveTriangles;
    SetMeshOutputCounts(vertexCount, triangleCount);
    if (tid < triangleCount) {
        uint3 t = (packed >> uint3(0, 10, 20)) & 1023u;
        // Testing against the validated count also enforces the 128 limit.
        bool valid = !invalid & (asint(packed) >= 0) & all(t < vertexCount);
        tris[tid] = valid ? t : uint3(0, 0, 0);
    }
    if (!invalid & (tid < vertexCount)) verts[tid] = vertex;
}
