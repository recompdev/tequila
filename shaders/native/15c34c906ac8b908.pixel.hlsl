// 15c34c906ac8b908, pixel. One volumetric spot light at half resolution: the
// span of the view ray inside the cone, the medium at its middle, six steps of
// in-scattering along it, and the depth bounds and depth slices for the resolve.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 15c34c906ac8b908.pixel.dxil shaders/native/15c34c906ac8b908.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 15c34c906ac8b908.quad-mask-pixel.dxil shaders/native/15c34c906ac8b908.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 2d59a54e2c6fd7f7
#else
// BINDS: c4a714c739ed6113
#endif
// The bases of the light record and of the local media are far below the 2 GB
// limit of a raw view, so whole rows are read where form 0 clamps each word.
// Reads stand where the measured time is least, and the six steps are written out.
// The bits are those of the loop there was, for 11 to 24 % less time on an RTX 4080
// and 40 to 54 % less where local media are listed (made-up scenes, not the game).

ByteAddressBuffer frame  : register(t129, space1);
ByteAddressBuffer global : register(t252, space1);
ByteAddressBuffer config : register(t128, space1);
ByteAddressBuffer ground : register(t130, space1);
ByteAddressBuffer output : register(t131, space1);
Texture2D<float4> halfDepth      : register(t16, space2); // Sample of the quad, distance limit
ByteAddressBuffer lights         : register(t1, space2);
Texture2DArray<float4> blueNoise : register(t15, space2);
Texture2D<float4> splitDepth     : register(t17, space2);
Texture2D<float4> tileDepth      : register(t13, space2);
Texture2D<float4> airProfile     : register(t9, space2);
Texture3D<float4> cloudCover     : register(t11, space2);
Texture3D<float4> cloudDetail    : register(t8, space2);
Texture2D<float4> groundFog      : register(t10, space2);
Texture2D<float4> fogCover       : register(t12, space2);
Texture3D<uint4> mediaTiles      : register(t4, space2);
Buffer<float4> mediaColors       : register(t2, space2);
Texture3D<float4> mediaNoise     : register(t3, space2);
Texture3D<float4> transmittance  : register(t14, space2);
Texture2DArray<float4> profiles  : register(t7, space2);
ByteAddressBuffer materials      : register(t0, space2);
Texture2D<float4> defaultColor   : register(t6, space2);
Texture2D<float4> defaultMask    : register(t5, space2);
cbuffer Roots    : register(b0) { uint4 root[4]; }
cbuffer Camera   : register(b129, space1) { float4 camera[4096]; }
cbuffer Instance : register(b131, space1) { uint4 instance[4096]; }
cbuffer Air      : register(b128, space1) { float4 air[4096]; }
cbuffer Exposure : register(b130, space1) { float4 curve[4096]; }
SamplerState profileSampler  : register(s0);
SamplerState cloudSampler    : register(s1);
SamplerState detailSampler   : register(s2);
SamplerState groundSampler   : register(s3);
SamplerState materialSampler : register(s4);
SamplerState volumeSampler   : register(s5);

static const float TINY = 1.17549435e-38f;
static const float FAR  = 3.40282347e+38f;
static const uint  RAW_LAST = 0x7fffffc0u;
static const uint  STEPS = 6u;

float  mul0(float x, float r)   { return x == 0.0f ? 0.0f : x * r; }
float3 mul0(float3 x, float3 r) { return select(x == 0.0f, 0.0f, x * r); }
float  max3(float3 v)           { return max(max(v.x, v.y), v.z); }
// The order of the products is the one of form 0.
float  dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float  len2(float3 v)           { return dot3(v, v); }

// A product dxc leaves where it stands. It sorts the factors of plain ones, by a
// rule that asks for the loop they are in, and another order rounds otherwise.
float  product(float a, float b)   { return mad(a, b, -0.0f); }
float3 product(float a, float3 b)  { return mad(a, b, -0.0f); }
float3 product(float3 a, float3 b) { return mad(a, b, -0.0f); }

struct Input {
    float4 position : SV_Position;
    float4 unused : TEXCOORD1;
    nointerpolation uint light : TEXCOORD2;
};

struct Output {
    float4 scattered : SV_Target0; // Behind the split depth
    float4 inFront   : SV_Target1;
    float4 motion    : SV_Target2;
};

struct Light {
    float3 position; float radius;
    float3 axis;     uint ids;
    float3 right;    float cosOuter;
    float sinOuter, rangeScale, intensity;
    float4 plane;
    uint color;
    float2 uv;
};

// What the test of the cone needs, and with it what shares a row. A ray that
// misses the cone needs no more.
Light readCone(uint index, uint shift)
{
    const uint at = index * 92u + shift;
    const float4 a = lights.Load<float4>(at);
    const float4 b = lights.Load<float4>(at + 16u);
    const float4 c = lights.Load<float4>(at + 32u);
    const float3 d = lights.Load<float3>(at + 48u);
    Light l;
    l.position = a.xyz;  l.radius = a.w;
    l.axis = b.xyz;      l.ids = asuint(b.w);
    l.right = c.xyz;     l.cosOuter = c.w;
    l.sinOuter = d.x;    l.rangeScale = d.y;  l.intensity = d.z;
    l.plane = 0.0f;
    l.color = 0u;
    l.uv = 0.0f;
    return l;
}

void readRest(inout Light l, uint index, uint shift)
{
    const uint at = index * 92u + shift;
    const float4 a = lights.Load<float4>(at + 64u);
    const float3 b = lights.Load<float3>(at + 80u);
    l.plane = a;
    l.color = asuint(b.x);
    l.uv = b.yz;
}

// The colour of the light's material. Its coordinates come with the light and
// are the same for the whole triangle, so the mip is always the first and one
// read serves every step. Form 0 reads it again at each of them.
float3 lightMaterial(Light l, uint shifts, uint materialCount)
{
    const uint id = (l.ids >> 8) & 0xffffu;
    [branch]
    if (id < materialCount)
    {
        const uint4 record = materials.Load4(id * 16u + ((shifts >> 28) & 12u));
        const float2 uv = asfloat(record.xy) + l.uv;
        const uint2 slot = min(record.zw & 0x07ffffffu, 606782u);
        Texture2D<float4> colorMap = ResourceDescriptorHeap[NonUniformResourceIndex(slot.x)];
        Texture2D<float4> maskMap = ResourceDescriptorHeap[NonUniformResourceIndex(slot.y)];
        return maskMap.SampleLevel(materialSampler, uv, 0.0f).x * colorMap.SampleLevel(materialSampler, uv, 0.0f).xyz;
    }
    [branch]
    if ((asuint(l.uv.x) | asuint(l.uv.y)) != 0u)
        return defaultMask.SampleLevel(materialSampler, l.uv, 0.0f).x
             * defaultColor.SampleLevel(materialSampler, l.uv, 0.0f).xyz;
    return 1.0f;
}

// Distances along the ray where it is inside the capped cone. No span is empty
// with near = FAR. `d` goes from the camera to the light, `n` is the unit ray.
bool coneSpan(Light l, float3 d, float3 n, float dist2, float along, out float near, out float far)
{
    near = FAR;
    far = -FAR;
    const float tangent = mul0(l.sinOuter, rcp(l.cosOuter));
    const float size = abs(l.radius);
    const float radius = rcp(tangent) > 0.0f ? size : 0.0f;
    const float3 axis = radius * l.axis;
    const float radius2 = radius * radius;
    const float base = radius * tangent;
    const float da = mad(-d.z, axis.z, mad(-d.x, axis.x, -(d.y * axis.y)));
    const float na = dot3(axis, n);
    const float invDa2 = rcp(da * da);
    const float slant = mul0(radius2, rcp(mad(base, base, radius2)));
    const float scale = mul0(radius2, invDa2);
    const float a = mad(slant, scale, -(mul0(na, invDa2) * na));
    const float b = mad(scale * along, slant, -(mul0(da, invDa2) * na));
    const float disc = mad(b, b, -(mad(scale * dist2, slant, -1.0f) * a));
    [branch]
    if (!(0.0f < 0.1f + disc)) return false;

    // The disc that closes the cone.
    const float3 toBase = mad(-radius, l.axis, -d);
    const float behind = dot3(toBase, axis);
    const float3 cap = mad(na, toBase, -(behind * n));
    const float reach = base * na;
    const bool capHit = len2(cap) < reach * reach;
    const float capAt = mul0(-behind, rcp(na));
    float lo = capHit ? min(FAR, capAt) : FAR;
    float hi = capHit ? max(-FAR, capAt) : -FAR;

    // The side.
    const float rootDisc = sqrt(max(0.0f, disc));
    const float invA = rcp(a);
    const float2 side = float2(mul0(-b - rootDisc, invA), mul0(rootDisc - b, invA));
    const float2 height = mad(side, na, da);
    const bool2 inside = and(0.0f <= 0.1f + height, height <= radius2);
    lo = inside.x ? min(lo, side.x) : lo;
    hi = inside.x ? max(hi, side.x) : hi;
    lo = inside.y ? min(lo, side.y) : lo;
    hi = inside.y ? max(hi, side.y) : hi;

    // The sphere of its range.
    const float sphere = mad(size, size, mad(along, along, -dist2));
    const float halfChord = sqrt(sphere);
    near = max(lo, 0.0f < sphere ? -along - halfChord : FAR);
    far = min(hi, 0.0f < sphere ? halfChord - along : -FAR);
    return true;
}

// One of the four kinds of cloud, six rows apart by seven in the constants.
float cloudLayer(uint row, float cover, float height, float4 detail, float4 erosion, float before)
{
    [branch]
    if (!(0.0f < cover)) return before;
    const float4 low = air[row], high = air[row + 1u], shape = air[row + 2u];
    const float4 coarse = air[row + 3u], fine = air[row + 4u];
    const float3 profile = mad(high.xyw - low.xyw, saturate(mad(height, shape.w, shape.z)), low.xyw);
    const float2 waves = mad(fine.xy, detail.yw, coarse.xy * detail.xz);
    const float amount = mad(waves.x, profile.x, mad(waves.y, profile.y, mad(fine.w - coarse.w, cover, coarse.w)));
    const float density = max(0.0f, (profile.z * saturate(shape.x * cover)) * amount);
    const float edge = saturate(mad(abs(cover - density), erosion.y, erosion.x));
    return max(before, mad(erosion.w - erosion.z, edge, erosion.z) * density);
}

struct Medium {
    float3 base;       // Scattering of the air
    float3 weather;    // Of clouds
    float3 fog;        // Of ground fog, height fog and local media
    float3 extinction;
    float  anisotropy; // Weighted by `total`
    float  total;
};

// Local media of the froxel, in form 0's order. The words are the wave's, so
// that every read of a record is uniform.
void addLocalMedia(inout Medium m, uint2 tile, float slice, float3 at, ByteAddressBuffer media, uint mediaBase)
{
    const uint first = uint(32.0f * slice) * 6u;
    const uint words = WaveActiveBitOr(mediaTiles.Load(int4(tile, first + 5u, 0)).x);
    [branch]
    if (words == 0u) return;
    const uint last = firstbithigh(words);
    [loop]
    for (uint word = firstbitlow(words); word <= last; ++word)
    {
        uint pending = WaveActiveBitOr(mediaTiles.Load(int4(tile, first + word, 0)).x);
        [loop]
        while (pending != 0u)
        {
            const uint id = firstbitlow(pending) + (word << 5);
            pending &= pending - 1u;

            #define ROW(n) media.Load4(min(mediaBase + ((id * 9u + n) << 4), RAW_LAST))
            const uint4 r2 = ROW(2u), r3 = ROW(3u), r6 = ROW(6u);
            const float4 r7 = asfloat(ROW(7u)), r8 = asfloat(ROW(8u));
            const float4 r9 = asfloat(ROW(9u)), r10 = asfloat(ROW(10u));
            const float3 fogColor = mediaColors.Load(id << 1).xyz;
            const float3 extinctionColor = mediaColors.Load((id << 1) | 1u).xyz;

            // Into the box, whose sides may taper.
            const float3 d = at - asfloat(r2.xyz);
            const float3 local = mad(r9.xyz, d.z, mad(r8.xyz, d.y, r7.xyz * d.x));
            const float taper = mad(-r10.z, local.y, mad(r10.y, local.z, 1.0f));
            const float bend = abs(r10.z) > 0.0f ? r10.z : 0.0001f;
            const float y = mul0(sqrt(mad(4.0f * local.y, bend, taper * taper)) - taper, rcp(bend + bend));
            const float z = mul0(local.z, rcp(mad(y, r10.z, 1.0f)));
            const float x = mul0(local.x, rcp(mad(r10.x, z, mad(y, r10.w, 1.0f))));

            // A box fades by axis, an ellipsoid by the radius.
            const bool box = (r3.w & 4u) != 0u;
            const float3 edge = box ? abs(float3(x, y, z)) : sqrt(mad(x, x, mad(z, z, y * y))).xxx;
            const float3 falloff = float3(f16tof32(r2.w >> 16), f16tof32(r2.w), f16tof32(r3.w >> 16));
            const float3 inner = float3(r7.w, r8.w, r9.w);
            const float3 fade = saturate(exp2(log2(saturate(mad(inner, -edge, inner))) * falloff));
            const float weight = (((0.003921569f * fade.x) * fade.y) * fade.z) * float(r6.w & 255u);

            // Where nothing of it is, it adds noughts and keeps what it would replace.
            [branch]
            if (weight == 0.0f) continue;

            float density = weight;
            const float noiseScale = f16tof32(r3.y >> 16), noiseBias = f16tof32(r3.y);
            [branch]
            if (!(1e+04f <= noiseScale || 0.0f == noiseBias))
            {
                const uint4 r4 = ROW(4u);
                const float3 uvw = float3(
                    mad(f16tof32(r4.x >> 16), x, f16tof32(r4.x)),
                    mad(f16tof32(r4.w >> 16), y, f16tof32(r4.y >> 16)),
                    mad(f16tof32(r4.w), z, f16tof32(r4.y)));
                const float noise = saturate(mad(
                    mediaNoise.SampleLevel(detailSampler, uvw, 1.0f).x, noiseScale, noiseBias));
                // The noise is not negative: an infinite reciprocal is positive.
                density = saturate(mul0((weight - 1.0f) + noise, rcp(noise)));
            }
            #undef ROW

            float3 fog = density * fogColor;
            float3 extinction = density * extinctionColor;
            float amount = max3(fog);
            float anisotropy = amount * f16tof32(r3.z >> 16);
            [branch]
            if ((r3.w & 3u) != 0u)
            {
                // Replaces what is there instead of adding to it.
                const float keep = 1.0f - weight;
                m.base *= keep;
                m.weather *= keep;
                fog = (fog - m.fog) * weight;
                extinction = (extinction - m.extinction) * weight;
                amount = (amount - m.total) * weight;
                anisotropy = (anisotropy - m.anisotropy) * weight;
            }
            m.fog += fog;
            m.extinction += extinction;
            m.anisotropy += anisotropy;
            m.total += amount;
        }
    }
}

// The medium at `at`, relative to the camera. `rel` is the same in the space
// of the weather.
Medium mediumAt(float3 rel, float3 at, float light, float4 centre, uint shifts, uint zero,
                uint2 tile, float slice, ByteAddressBuffer media, uint mediaBase)
{
    const float4 layer = air[62u + zero];
    const float4 anisotropies = air[72u + zero];
    const float cloudScale = air[63u + zero].x;
    const float planet = air[145u + zero].z;
    const float4 tone = curve[11u + zero], tone1 = curve[14u + zero];
    const float2 toneRange = curve[12u + zero].xy;

    const float distance = sqrt(mad(planet + rel.z, planet + rel.z,
        mad(rel.x - centre.z, rel.x - centre.z, (rel.y - centre.w) * (rel.y - centre.w))));
    const float altitude = distance - planet;
    const float height = saturate((altitude - layer.x) * layer.z);

    const float dim = saturate(tone1.x * light);
    const float knee = tone.w * (tone.z - dim);
    const float shaped = tone.z > dim
        ? mul0(tone.z * dim, rcp(knee + dim))
        : mad((-1.0f + dim) * (1.0f - tone.z), rcp((1.00000095f - dim) - knee), 1.0f);
    const float gain = mad(toneRange.y - toneRange.x, saturate(mad(distance, tone1.y, tone1.z)), toneRange.x)
                     * mad(tone.y - 1.0f, saturate(shaped), 1.0f);

    Medium m;
    const float profile = sqrt(saturate(0.00025f * altitude));
    m.base = airProfile.SampleLevel(profileSampler, float2(profile, 0.375f), 0.0f).xyz * gain;
    m.extinction = airProfile.SampleLevel(profileSampler, float2(profile, 0.625f), 0.0f).xyz * gain;
    m.weather = 0.0f;
    const float air0 = max3(m.base);
    m.total = air0;

    // Clouds.
    [branch]
    if (0.0f < height && 1.0f > height)
    {
        const float4 cover = cloudCover.SampleLevel(cloudSampler,
            float3(mad(cloudScale, rel.xy, 0.5f), height), 0.0f);
        float amount = 0.0f;
        [branch]
        if (any(0.0f < cover))
        {
            const float2 scales = air[150u + zero].xy;
            const float4 erosion = air[149u + zero];
            const float4 detail = mad(float4(
                cloudDetail.SampleLevel(detailSampler, mad(scales.x, rel, air[123u + zero].xyz), 0.0f).xy,
                cloudDetail.SampleLevel(detailSampler, mad(scales.y, rel, air[124u + zero].xyz), 0.0f).xy), 2.0f, -1.0f);
            const float4 kinds = saturate(32.0f * height) * cover;
            amount = cloudLayer(186u + zero, kinds.x, height, detail, erosion, amount);
            amount = cloudLayer(193u + zero, kinds.y, height, detail, erosion, amount);
            amount = cloudLayer(200u + zero, kinds.z, height, detail, erosion, amount);
            amount = cloudLayer(207u + zero, kinds.w, height, detail, erosion, amount);
        }
        amount = saturate(amount);
        m.weather = air[53u + zero].xyz * amount;
        m.extinction = mad(air[59u + zero].xyz, amount, m.extinction);
        m.total = max3(m.weather) + air0;
    }

    // Fog on the ground.
    m.fog = 0.0f;
    float total = 0.0f;
    [branch]
    if (ground.Load<float>(1756u + ((shifts >> 2) & 12u)) > rel.z)
    {
        const float4 scale = air[33u + zero], offset = air[34u + zero];
        const float4 fog = groundFog.SampleLevel(groundSampler,
            float2(mad(scale.x, rel.x, offset.x), mad(-scale.y, rel.y, 1.0f - offset.y)), 0.0f);
        const float amount = saturate(mul0(fog.x - rel.z, rcp(1.00000001e-07f + air[167u + zero].w))) * fog.z;
        [branch]
        if (0.0f < amount)
        {
            m.fog = air[51u + zero].xyz * amount;
            m.extinction = mad(air[57u + zero].xyz, amount, m.extinction);
            total = max3(m.fog);
        }
    }

    // Two exponents of height fog.
    const float4 drift = air[132u + zero];
    const float low = saturate(mul0(-altitude, rcp(layer.x)) + 1.0f);
    const float cover = fogCover.SampleLevel(materialSampler,
        mad(mad(drift.zw, low, rel.xy), cloudScale, 0.5f), 0.0f).x;
    const float3 fog0 = air[66u + zero].xyz, fog1 = air[67u + zero].xyz;
    const float fall0 = saturate(mad(-(altitude - fog0.x), fog0.y, 1.0f));
    const float fall1 = saturate(mad(-(altitude - fog1.x), fog1.y, 1.0f));
    const float heightFog = mad(fog1.z, (fall1 * fall1) * fall1, fog0.z * ((fall0 * fall0) * fall0));
    const float3 heightColor = air[50u + zero].xyz;
    m.fog = mad(heightColor, heightFog, m.fog);
    m.extinction = mad(air[56u + zero].xyz, heightFog, m.extinction);
    total = max3(heightColor * heightFog) + total;

    // Fog under the clouds.
    const float under = height - (-0.0500000007f + air[131u + zero].w);
    const float mist = air[169u + zero].w * (saturate(mad(-20.0f, under, 1.0f)) * cover);
    const float3 mistColor = air[52u + zero].xyz;
    m.fog = mad(mistColor, mist, m.fog);
    m.extinction = mad(air[58u + zero].xyz, mist, m.extinction);
    total = total + max3(mistColor * mist);
    m.anisotropy = mad(anisotropies.y, total, anisotropies.x * air0);
    m.total = total + m.total;

    addLocalMedia(m, tile, slice, at, media, mediaBase);
    return m;
}

// Six steps of growing length. The share of the span behind step `t`.
float stepShare(float t, float bend)
{
    const float s = saturate(0.166666672f * t);
    return saturate(1.0f > s ? mul0(s, rcp(mad(bend, saturate(mad(t, -0.166666672f, 1.0f)), s))) : 1.0f);
}

float sliceOf(float distance, float invRange, float2 depthCurve)
{
    return mul0(depthCurve.x, log2(mad(saturate(mul0(distance, invRange)), depthCurve.y, 1.0f)));
}

Output main(Input input)
{
    const uint2 pixel = uint2(input.position.xy);
#ifdef QUAD_MASK
    const uint zero = root[3].x;
    const uint4 user = root[2u + zero];
    const uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    clip(select((user.w & (1u << lane)) == 0u, -1.0f, 1.0f));
    const uint shifts = root[3u + zero].y;
#else
    const uint zero = root[2].w;
    const uint4 user = root[2u + zero];
    const uint shifts = root[3u + zero].x;
#endif

    Output o;
    o.scattered = float4(0.0f, 0.0f, 0.0f, 1.0f);
    o.inFront = float4(0.0f, 0.0f, 0.0f, 1.0f);
    o.motion = 0.0f;

    const uint word = global.Load((user.x >> 5) * 4u + 692u);
    const uint frameShift = shifts & 12u;
    const float4 f16 = frame.Load<float4>(16u + frameShift);
    const float4 f32 = frame.Load<float4>(32u + frameShift);
    const float2 f48 = frame.Load<float2>(48u + frameShift);
    const float2 picked = halfDepth.Load(int3(pixel, 0)).xy;
    const uint lightIndex = instance[zero].x + input.light;
    Light light = readCone(lightIndex, (shifts >> 26) & 12u);

    // The full-resolution pixel this one stands for.
    const uint which = uint(picked.x);
    const uint2 full = (pixel << 1) | uint2(which == 1u || which == 2u, which == 2u || which == 3u);
    const float2 uv = air[27u + zero].xy * (0.5f + float2(full));
    const float2 ndc = mad(uv, float2(2.0f, -2.0f), float2(-1.0f, 1.0f));
    const float3 ray = float3(mad(f16.x, ndc.x, mad(ndc.y, f16.y, f16.z)),
                              mad(f16.w, ndc.x, mad(ndc.y, f32.x, f32.y)),
                              mad(f32.z, ndc.x, mad(ndc.y, f32.w, f48.x)));
    const float3 n = rsqrt(max(len2(ray), TINY)) * ray;

    // From the camera to the light, by cells of 32 m.
    const float4 eye = camera[13u + zero];
    const float2 cell = trunc(0.03125f * light.position.xy);
    const float2 cells = cell - float2(int2(asint(eye.w) << 16, asint(eye.w)) >> 16);
    const float3 d = float3(mad(32.0f, cells, mad(-32.0f, cell, light.position.xy - eye.xy)),
                            light.position.z - eye.z);
    const float dist2 = mad(d.z, d.z, mad(d.y, d.y, d.x * d.x));
    const float along = mad(-d.z, n.z, mad(-d.x, n.x, -(d.y * n.y)));

    // The first read of the media stands before any branch. With it behind the test
    // below, the reads of their records took up to twice the time.
    const bool based = int(word) < 0;
    const uint mediaBase = based ? word << 4 : 0u;
    ByteAddressBuffer media = ResourceDescriptorHeap[min(based ? 606783u : word & 0x0fffffffu, 999999u)];
    const float4 froxels = media.Load<float4>(mediaBase + 8u);

    float near, far;
    const bool crossed = coneSpan(light, d, n, dist2, along, near, far);
    near = max(0.0f, near);
    const float3 forward = camera[10u + zero].xyz;
    const float facing = mad(-forward.z, n.z, mad(-forward.x, n.x, -(forward.y * n.y)));
    float begin = facing * near;

    // Form 0 goes through this twice. The bounds of its second span are always
    // the largest and the lowest float, which is never a span.
    [branch]
    if (!(crossed && begin <= picked.y && far > near)) return o;

    readRest(light, lightIndex, (shifts >> 26) & 12u);
    const uint sceneShift = (shifts & 3u) << 2;
    const float4 depthCurve = config.Load<float4>(592u + sceneShift);
    const float range = config.Load<float>(576u + sceneShift);
    const uint materialCount = config.Load(556u + sceneShift);
    const uint2 tile = uint2(froxels.xy * uv);
    const float limit = tileDepth.Load(int3(tile, 0)).y;
    const float split = splitDepth.Load(int3(pixel, 0)).x;
    const float3 origin = camera[12u + zero].xyz;

    const float span = facing * (far - near);
    const float middle = min(picked.y, mad(0.5f, span, begin));
    const float froxelFar = max(min(limit, f48.y), min(max(limit, f48.y), froxels.w));
    const float slice = saturate(mul0(middle - froxels.z, rcp(froxelFar - froxels.z)));
    const float invRange = rcp(range);
    // Not needed before the march, but on its way while the medium is worked out.
    float3 through = transmittance.SampleLevel(volumeSampler,
        float3(uv, sliceOf(begin, invRange, depthCurve.xy)), 0.0f).xyz;
    const Medium m = mediumAt(mad(middle, ray, -origin), middle * ray, middle, depthCurve,
                              shifts, zero, tile, slice, media, mediaBase);

    const float3 lightAt = origin + light.position;
    const float farAway = sqrt(len2(far * n - lightAt));
    const float nearAway = sqrt(len2(near * n - lightAt));
    const float invAway = rcp(farAway + nearAway);
    const float g = 0.0f < m.total ? mul0(m.anisotropy, rcp(m.total)) : m.anisotropy;
    const float end = min(facing * far, picked.y);
    const float2 resolve = air[29u + zero].xy;
    const uint2 target = uint2(resolve * uv);
    // One pixel of nine writes the depth slices.
    const bool writes = ((pixel.x % 3u) | (pixel.y % 3u)) == 0u;
    const uint3 views = min(global.Load3((user.y >> 5) * 4u + 48u) & 0x0fffffffu, 999999u); // Lasts, slices, firsts

    float3 scattered = 0.0f;
    float3 inFront = 0.0f;
    float3 middles = 0.0f;
    float weight = 0.0f;
    uint firstSlice = 68u;
    uint lastSlice = 0u;
    bool parted = false;
    [branch]
    if (begin < end)
    {
        const float skew = mad(saturate(mad(nearAway, invAway, mul0(nearAway, invAway))), -0.800000012f, 0.800000012f);
        const float bend0 = 1.0f - sqrt(abs(skew));
        const float bend = 0.0f < skew ? rcp(bend0) : bend0;
        const float back = mad(-0.142857149f * g, float((light.color >> 25) & 7u), g);
        const float phase0 = mad(-back, back, 1.0f);
        const float phase1 = mad(back, back, 1.0f);
        const float phase2 = back + back;
        const float3 attenuation = -1.44269502f * m.extinction;
        const float3 invExtinction = rcp(max(9.99999997e-07f, m.extinction));
        const float3 color = float3(uint3(light.color, light.color >> 8, light.color >> 16) & 255u);
        const float3 material = lightMaterial(light, shifts, materialCount);
        const float3 medium = (m.weather + m.base) + m.fog;
        const float strength = light.intensity * (0.0795774683f * 0.00392156886f);
        const uint profileId = light.ids & 255u;
        const float3 side = mad(light.right.zxy, light.axis.yzx, -(light.right.yzx * light.axis.zxy));
        const bool clipped = any(abs(light.plane.xyz) > 0.0f);
        const float invSize2 = rcp(light.radius * light.radius);
        const float jump = max(0.0f, span);

        // A dither over four frames, in the order 0 2 1 3. For a later frame the
        // table of form 0 has numbers so large that no fraction is left.
        const uint turn = uint(int(air[75u + zero].x)) & 0x3fffffffu;
        const float order = float(((turn & 1u) << 1) | (turn >> 1));
        const float jitter = turn > 3u ? 0.0f : min(frac(mad(0.25f, order,
            blueNoise.Load(int4(full & 63u, 0, 0)).x)), 0.99999994f);

        float share = 0.0f;
        [unroll]
        for (uint i = 1u; i <= STEPS; ++i)
        {
            // With a number dxc knows it would round the shares itself.
            const float nextShare = stepShare(float(i + zero), bend);
            const float size = min((nextShare - share) * jump, end - begin);
            share = nextShare;
            const float at = mad(size, jitter, begin);

            // The light as this step sees it.
            const float3 away = mad(ray, -at, d);
            const float away2 = len2(away);
            const float3 dir = rsqrt(max(away2, TINY)) * away;
            const float onAxis = dot3(light.axis, dir);
            const float cone = saturate((saturate(-onAxis) - light.cosOuter) * light.rangeScale);
            const float cone2 = cone * cone;
            const float soft = mad(cone2 * cone2, mad(-cone, cone, mad(-cone, cone, 3.0f)), mad(cone, -cone, cone));
            const float window0 = mul0(away2, invSize2);
            const float window = saturate(mad(-window0, window0, 1.0f));
            float lit = product(window * window, product(soft, cone));
            float3 tint = 1.0f;
            const float cut = saturate(light.plane.w - dot3(light.plane.xyz, away));
            lit = abs(lit) > 0.0f ? product(product(clipped ? cut * cut : 1.0f, lit),
                                            rcp(9.99999944e-11f + max(0.0f, away2))) : lit;
            [branch]
            if (profileId != 255u)
            {
                const float invAxis = rcp(onAxis * light.sinOuter);
                const float u = dot3(side, dir) * light.cosOuter;
                const float v = light.cosOuter * dot3(light.right, dir);
                tint = profiles.SampleLevel(profileSampler, float3(mad(mul0(u, invAxis), 0.5f, 0.5f),
                    mad(mul0(v, invAxis), -0.5f, 0.5f), float(profileId)), 0.0f).xyz;
            }

            // x^-1.5 of a number that is not negative.
            const float invPhase = rsqrt(mad(phase2, -dot3(n, dir), phase1));
            const float phase = phase0 == 0.0f ? 0.0f : product(product(invPhase * invPhase, phase0), invPhase);
            // Already divided by the extinction.
            const float3 source = product(product(product(product(product(
                product(phase, product(strength, lit)), color), medium), invExtinction), material), tint);
            const float next = size + begin;

            // What is in front of the transparent surface so far.
            [branch]
            if (split < next && begin < split)
            {
                inFront = mad((1.0f - exp2(attenuation * (split - begin))) * source, through, inFront + scattered);
                parted = true;
            }

            const float3 kept = exp2(attenuation * size);
            const float3 gained = (1.0f - kept) * source;
            const float3 seen = gained * through;
            const float strongest = max3(gained);
            scattered = mad(gained, through, scattered);
            through = mul0(through, kept);
            middles = mad(strongest, at * ray, middles);
            weight = strongest + weight;
            [branch]
            if (writes)
            {
                const uint depthSlice = uint(int(sliceOf(begin, invRange, float2(68.0f * depthCurve.x, depthCurve.y))));
                const uint3 levels = uint3(1023.0f * saturate(0.03125f * sqrt(seen)));
                RWTexture3D<uint> slices = ResourceDescriptorHeap[views.y];
                InterlockedAdd(slices[uint3(target, depthSlice)], (levels.x << 20) | (levels.y << 10) | levels.z);
                firstSlice = min(firstSlice, depthSlice);
                lastSlice = max(lastSlice, depthSlice);
            }
            begin = next;
            if (next >= end) break;
        }
    }

    if (end <= split && !parted) inFront += scattered;

    [branch]
    if (writes)
    {
        RWTexture2D<uint> firsts = ResourceDescriptorHeap[views.z];
        RWTexture2D<uint> lasts = ResourceDescriptorHeap[views.x];
        InterlockedMin(firsts[target], firstSlice);
        InterlockedMax(lasts[target], lastSlice);
    }

    // Where the middle of what was seen was in the frame before.
    [branch]
    if (0.0f < weight)
    {
        const float3 c = mul0(middles, rcp(weight).xxx);
        const float4 before = camera[29u + zero] + mad(camera[28u + zero], c.z,
            mad(camera[27u + zero], c.y, camera[26u + zero] * c.x));
        const float invW = rcp(before.w);
        const float2 moved = mad(float2(0.5f, -0.5f), float2(mul0(before.x, invW), mul0(before.y, invW)), 0.5f - uv);
        const float depth = mad(-forward.z, c.z, mad(-forward.x, c.x, -forward.y * c.y));
        o.motion = float4(float3(moved, depth) * weight, weight);
    }

    const float exposure = output.Load<float>(4u + ((shifts >> 4) & 12u));
    o.scattered.xyz = exposure * scattered;
    o.inFront.xyz = exposure * inFront;
    return o;
}
