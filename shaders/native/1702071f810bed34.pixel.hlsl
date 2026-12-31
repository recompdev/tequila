// 1702071f810bed34, pixel. Deferred shading of one class of tiles: clustered
// sphere, spot, tube and rectangle lights, ambient light, rain and the grid lines.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 1702071f810bed34.pixel.dxil shaders/native/1702071f810bed34.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 1702071f810bed34.quad-mask-pixel.dxil shaders/native/1702071f810bed34.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 8ae1c9f9b46b7775
#else
// BINDS: b042e4a383356aa8
#endif

// Build with -D LARP_CLUSTER_LIGHTS=0 for the original schedule.
// LARP_PC_NATIVE_SHADERS=0 selects the pack at run time.
#ifndef LARP_CLUSTER_LIGHTS
#define LARP_CLUSTER_LIGHTS 1
#endif

// A light's record is at its number times 512, below 2^30 for any word of a
// cluster, so the clamps of form 0 against the end of a raw view never act.

ByteAddressBuffer frame    : register(t129, space1);
ByteAddressBuffer config   : register(t128, space1);
ByteAddressBuffer global   : register(t252, space1);
ByteAddressBuffer lunar    : register(t131, space1);
ByteAddressBuffer rim      : register(t130, space1);
Texture2D<float4> gNormal    : register(t31, space2); // Smoothness, octahedral normal
Texture2D<float4> gAlbedo    : register(t22, space2); // Albedo, material bits
Texture2D<float4> gObject    : register(t27, space2); // Translucency mask, object
Texture2D<uint4>  gStencil   : register(t17, space2);
Texture2D<float4> gSpecular  : register(t24, space2);
Texture2D<uint4>  rainRows   : register(t20, space2);
Texture2D<float4> gDepth     : register(t26, space2);
ByteAddressBuffer objects    : register(t5, space2);
ByteAddressBuffer materials  : register(t4, space2);
Texture2D<float4> surfaceDepth : register(t35, space2);
Texture2D<float4> coverDepth : register(t23, space2);
Texture2D<float4> mapInner0  : register(t25, space2);
Texture2D<float4> mapOuter0  : register(t21, space2);
Texture2D<float4> mapInner1  : register(t33, space2);
Texture2D<float4> mapOuter1  : register(t18, space2);
Texture2D<float4> scatterMap : register(t16, space2);
Texture2D<float4> maskMap    : register(t34, space2);
Texture2D<float4> rainMap    : register(t36, space2); // Half resolution, packed
Texture2D<float4> rainDepth  : register(t13, space2);
Texture2D<float4> rippleWarp : register(t15, space2);
Texture2D<float4> rippleMap  : register(t14, space2);
ByteAddressBuffer exposure   : register(t8, space2);
Texture1D<float4> airLight   : register(t32, space2);
Texture3D<uint4>  clusters   : register(t12, space2);
ByteAddressBuffer lights     : register(t0, space2);
ByteAddressBuffer shadowPages : register(t3, space2);
Texture2D<uint4>  shadowTiles : register(t10, space2);
Texture2D<uint4>  shadowAtlas : register(t11, space2);
Texture2D<float4> horizonMap : register(t9, space2);
ByteAddressBuffer lightNear  : register(t1, space2);
ByteAddressBuffer lightColors : register(t2, space2);
ByteAddressBuffer output     : register(t6, space2);
Texture2D<float4> brdfMap    : register(t29, space2);
Texture2D<float4> skySpecular : register(t19, space2);
Texture2D<float4> skyDiffuse : register(t28, space2);
ByteAddressBuffer occlusion  : register(t7, space2);
Texture2D<float4> bentMap    : register(t30, space2);
cbuffer Roots  : register(b0) { uint4 root[5]; }
cbuffer Camera : register(b129, space1) { float4 camera[4096]; }
cbuffer World  : register(b128, space1) { float4 world[4096]; }
cbuffer Maps   : register(b130, space1) { float4 maps[4096]; }
SamplerState clampLinear : register(s0);
SamplerState clampMips   : register(s1);
SamplerState wrapMips    : register(s2);
SamplerState borderMips  : register(s3);
SamplerState skySampler  : register(s4);

static const float TINY = 1.17549435e-38f;
static const float BYTE = 0.00392156886f;
static const float INV_PI = 0.318309873f;

float  mul0(float x, float r)   { return x == 0.0f ? 0.0f : x * r; }
float2 mul0(float2 x, float2 r) { return select(x == 0.0f, 0.0f, x * r); }
float3 mul0(float3 x, float r)  { return select(x == 0.0f, 0.0f, x * r); }
// The order of the products is the one of form 0.
float  dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float  len2(float3 v)           { return dot3(v, v); }
float3 unit(float3 v)           { return rsqrt(max(len2(v), TINY)) * v; }
float  lo16(uint x)             { return f16tof32(x); }
float  hi16(uint x)             { return f16tof32(x >> 16); }
float  byteOf(uint x, uint at)  { return BYTE * float((x >> at) & 255u); }
float  fract1(float x)          { return min(frac(x), 0.99999994f); }
float  luminance(float3 c)      { return mad(0.0721f, c.z, mad(0.2125f, c.x, 0.7154f * c.y)); }
// The clamp of form 0, for when the bounds may be out of order.
float  within(float x, float r) { return max(min(x, -r), min(max(x, -r), r)); }

struct Output {
    float4 color : SV_Target0;
    uint   light : SV_Target1;
};

// What the lights need to know of the pixel.
struct Surface {
    float3 at;       // World position
    float3 n;
    float3 view;     // From the camera
    float3 mirror;
    float  nv;
    float  roughness, alpha, gloss;
    float3 f0;
    float  f90;
    float3 extinction;
    float  dull;     // Of the colours: moves them towards their luminance
};

// One light as this pixel sees it.
struct Lit {
    float  dist2;
    float3 toward;   // Diffuse direction
    float3 across;   // Of the nearest point to the view ray
    float3 mirror;   // Of the nearest point to the reflected ray
    float  invMirror;
    float  power, wrap, back, specular;
    float3 cookie, diffuseMap, specularMap;
};

struct Shape { float3 pos; float3 n, t, b; float radius, size; };

float2 horizon(float nl, float attenuation)
{
    const float r = sqrt(abs(nl));
    return horizonMap.SampleLevel(clampLinear, float2(mad(0.0f > nl ? -r : r, 0.5f, 0.5f),
        sqrt(saturate(mad(rsqrt(attenuation), 0.0101010101f, -0.0101010101f)))), 0.0f).xy;
}

// Project to a face and then reconstruct the cube direction. At an edge, z wins
// ties, then y, then x. Keep the rounded face offsets: at seams the original
// direction would filter differently.
float3 cubeDirection(float3 d)
{
    const bool useZ = abs(d.z) >= abs(d.x) && abs(d.z) >= abs(d.y);
    const bool useY = !useZ && abs(d.y) >= abs(d.x);
    const float major = useZ ? d.z : useY ? d.y : d.x;
    const float scale = rcp(abs(major * 2.0f));
    // Both signs of a face offset are not the same number after the rounding.
    const float u = useZ ? (d.z < 0.0f ? -d.x : d.x) : useY ? d.x : (d.x < 0.0f ? d.z : -d.z);
    const float v = useZ ? -d.y : useY ? (d.y < 0.0f ? -d.z : d.z) : -d.y;
    const float2 face = mad(float2(u, v) * scale + 1.5f, 2.0f, -3.0f);
    const float side = major < 0.0f ? -1.0f : 1.0f;
    return float3(useZ ? (d.z < 0.0f ? -face.x : face.x) : useY ? face.x : side,
                  useZ ? -face.y : useY ? side : -face.y,
                  useZ ? side : useY ? (d.y < 0.0f ? -face.y : face.y) : (d.x < 0.0f ? face.x : -face.x));
}

float3 sampleCube(uint slot, SamplerState s, float3 d, float mip)
{
    TextureCube<float4> map = ResourceDescriptorHeap[min(slot, 606782u)];
    return map.SampleLevel(s, cubeDirection(d), mip).xyz;
}

float3 sampleMap(uint slot, SamplerState s, float2 uv, float mip)
{
    Texture2D<float4> map = ResourceDescriptorHeap[min(slot, 606782u)];
    return map.SampleLevel(s, uv, mip).xyz;
}

// acos(-x), by a polynomial.
float angleOf(float x)
{
    const float a = abs(x);
    const float p = mad(mad(mad(mad(mad(-0.0043601324f, a, 0.019467467f), a, -0.045130268f), a, 0.08797309f), a, -0.21453293f), a, 1.57079637f);
    const float s = sqrt(1.0f - a);
    return -0.0f > x ? p * s : mad(-p, s, 3.14159274f);
}

float3 edgeNormal(float3 a, float3 b)
{
    return unit(mad(b.zxy, a.yzx, -(b.yzx * a.zxy)));
}

// 1 lit, 0 shadowed.
float lightShadow(uint page, uint2 pixel, uint shifts, uint mode, uint columns)
{
    const uint2 offset = shadowPages.Load2((page << 3) + ((shifts >> 22) & 12u));
    const int2 at = int2(offset + pixel);
    const uint2 tile = uint2((at + int2(uint2(at >> 31) >> 29)) >> 3);
    const uint entry = shadowTiles.Load(int3(tile, 0)).x;
    [branch]
    if (entry <= 255u) return float(entry) * rcp(mode == 1u ? 15.0f : 255.0f);

    // Two pixels share a byte in the second mode, four bits each. The entry is
    // the number of an 8x8 block of the atlas. Form 0 divides through floats.
    const uint block = entry - 256u;
    const uint row = block / columns;
    const uint texel = shadowAtlas.Load(int3(
        ((pixel.x >> mode) & (7u ^ (mode << 2))) + (8u >> mode) * (block - row * columns),
        (row << 3) | (pixel.y & 7u), 0)).x;
    return mode == 0u ? BYTE * float(texel)
                      : 0.0666666701f * float((texel >> ((pixel.x & 1u) << 2)) & 15u);
}

// The functions below return a power of zero for a light that has no effect
// here, before any of its textures is read.

void sphereLight(Shape s, Surface p, float3 d, float3 l, float d2, float fade, float falloff,
                 float intensity, uint cookie, uint map, float mips, inout Lit o)
{
    const float attenuation = mul0(s.radius * s.radius, rcp(d2));
    const float scale = (falloff * falloff) * fade;
    o.power = (intensity * attenuation) * scale;
    [branch]
    if (!(0.0f < o.power)) return;
    const float2 share = horizon(dot3(p.n, l), attenuation);
    o.wrap = o.power * share.x;
    o.back = o.power * share.y;

    const float3 r = mad(dot3(d, p.mirror), p.mirror, -d);
    const float3 v = mad(-dot3(p.view, d), -p.view, -d);
    const float3 nearR = mad(saturate(mul0(s.radius, rsqrt(len2(r)))), r, d);
    const float3 nearV = mad(saturate(mul0(s.radius, rsqrt(len2(v)))), v, d);
    o.invMirror = rsqrt(len2(nearR));
    o.mirror = mul0(nearR, o.invMirror);
    o.specular = (o.invMirror * o.invMirror) * scale;
    o.across = unit(nearV);

    const float3 local = float3(dot3(s.b, l), -dot3(s.t, l), dot3(s.n, l));
    [branch]
    if (cookie != 0u) o.cookie = sampleCube(cookie, clampLinear, local, 0.0f);
    [branch]
    if (map != 0u)
    {
        o.diffuseMap = sampleCube(map, wrapMips, local, 40.0f * s.radius);
        const float3 m = mad(l - o.mirror, p.roughness, o.mirror);
        const float along = dot3(m, d);
        const float3 k = mad(along - sqrt(mad(along, along, s.radius * s.radius - d2)), m, -d);
        o.specularMap = sampleCube(map, wrapMips, float3(-dot3(s.b, k), dot3(s.t, k), -dot3(s.n, k)), mips);
    }
}

void tubeLight(Shape s, Surface p, float fade, uint4 r3, float invRange2,
               float intensity, uint cookie, uint map, float mips, inout Lit o)
{
    const float3 axis = s.size * s.n;
    const float3 end = s.pos - s.n * (s.size * 0.5f);
    const float size2 = s.size * s.size;
    const float t = saturate(mul0(dot3(axis, p.at - end),
        rcp(mad(axis.z, axis.z, mad(axis.y, axis.y, axis.x * axis.x)))));
    const float3 closest = mad(t, axis, end);
    const float3 d = closest - p.at;
    o.dist2 = len2(d);
    const float inv = rsqrt(o.dist2);
    o.toward = mul0(d, inv);
    const float attenuation = mul0(s.radius * s.radius, rcp(o.dist2));
    const float reach = invRange2 * o.dist2;
    const float falloff = saturate(mad(-reach, reach, 1.0f));
    const float scale = ((falloff * falloff) * fade) * saturate(mad(o.dist2, lo16(r3.w), asfloat(r3.z)));
    o.power = (intensity * attenuation) * scale;
    [branch]
    if (!(0.0f < o.power)) return;
    const float2 share = horizon(dot3(p.n, o.toward), attenuation);
    o.wrap = o.power * share.x;
    o.back = o.power * share.y;

    // The points of the axis nearest to both rays, then of its surface.
    const float3 e = end - p.at;
    const float3 bent = mad(mad(d, inv, -p.mirror), p.alpha * p.alpha, p.mirror);
    const float av = -dot3(p.view, axis);
    const float ar = dot3(axis, bent);
    const float ae = -dot3(axis, e);
    const float tv = saturate(mul0(mad(av, dot3(e, -p.view), ae), rcp(mad(-av, av, size2))));
    const float tr = saturate(mul0(mad(ar, dot3(bent, e), ae), rcp(mad(-ar, ar, size2))));
    const float3 onV = mad(axis, tv, e);
    const float3 onR = mad(axis, tr, e);
    const float3 v = mad(-dot3(p.view, onV), -p.view, -onV);
    const float3 r = mad(dot3(onR, bent), bent, -onR);
    const float kr = saturate(mul0(s.radius, rsqrt(0.0001f + len2(r))));
    const float3 nearV = mad(saturate(mul0(s.radius, rsqrt(len2(v)))), v, onV);
    const float3 nearR = mad(kr, r, onR);
    o.across = unit(nearV);
    o.invMirror = rsqrt(0.0001f + len2(nearR));
    o.mirror = mul0(nearR, o.invMirror);
    o.specular = (o.invMirror * o.invMirror) * scale;

    const float3 middle = mad(byteOf(r3.x, 24u), s.pos - closest, d);
    const float3 local = float3(dot3(s.b, middle), -dot3(s.t, middle), dot3(s.n, middle));
    [branch]
    if (cookie != 0u) o.cookie = sampleCube(cookie, clampLinear, local, 0.0f);
    [branch]
    if (map != 0u)
    {
        o.diffuseMap = sampleCube(map, wrapMips, local, 40.0f * s.radius);
        const float3 m = mul0(mad(-(kr * r), p.roughness, nearR), o.invMirror);
        const float along = dot3(m, onR);
        const float3 k = mad(along - sqrt(mad(along, along, s.radius * s.radius - len2(onR))), m, p.at - s.pos);
        o.specularMap = sampleCube(map, wrapMips, float3(-dot3(s.b, k), dot3(s.t, k), -dot3(s.n, k)), mips);
    }
}

// Where the ray `v` meets the plane of the light, but never behind it.
float3 onPlane(float3 n, float3 v, float bias, float distance, float3 from)
{
    const float3 w = mad(n, -(0.001f + saturate(bias)), v);
    return mad(w, mul0(distance, rcp(dot3(n, w))), from);
}

void spotLight(Shape s, Surface p, float3 d, float3 l, float nd, float d2, float fade, float falloff,
               uint4 r1, uint4 r2, uint4 r4, uint4 r5, uint4 r7, uint nearAt,
               uint cookie, uint map, float mips, inout Lit o)
{
    const float cone = saturate(mad(saturate(-dot3(s.n, l)), lo16(r1.w), hi16(r1.w)));
    const float cone2 = cone * cone;
    const float soft = mad(cone2 * cone2, mad(-cone, cone, mad(-cone, cone, 3.0f)), mad(cone, -cone, cone));
    const float barn = saturate(max(0.0f, -nd - hi16(r5.w)) * lo16(r5.w));
    const float width = mad((lo16(r4.y) - hi16(r4.y)) * (barn * barn), mad(barn, -2.0f, 3.0f), hi16(r4.y));
    const float rim = saturate(width * sqrt(len2(mad(s.n, nd, -d))));
    const float gate = -nd <= lightNear.Load<float>(nearAt) ? 1.0f : 0.0f;
    const float scale = ((((falloff * falloff) * (gate * fade)) * cone) * soft)
                      * mad(-(rim * rim), mad(rim, -2.0f, 3.0f), 1.0f);

    const float shift = byteOf(r4.x, 24u);
    const float3 e = mad(s.n, shift, s.pos) - p.at;
    const float e2 = len2(e);
    const float attenuation = mul0(s.radius * s.radius, rcp(s.radius * s.radius + e2));
    o.power = (asfloat(r5.z) * attenuation) * scale;
    [branch]
    if (!(0.0f < o.power)) return;
    const float2 share = horizon(dot3(p.n, l), attenuation);
    o.wrap = o.power * share.x;
    o.back = o.power * share.y;
    o.toward = unit(e);

    const float depth = -nd - shift;
    const float3 v = onPlane(s.n, p.view, mad(dot3(s.n, p.view), 1.1f, 0.2f), depth, -e);
    const float3 r = onPlane(s.n, p.mirror, dot3(p.mirror, s.n), dot3(s.n, e), -e);
    const float3 nearV = mad(v, saturate(mul0(s.radius, rsqrt(len2(v)))), e);
    const float3 nearR = mad(saturate(mul0(s.radius, rsqrt(len2(r)))), r, e);
    o.across = 0.0001f < len2(nearV) ? unit(nearV) : l;
    o.invMirror = rsqrt(1e-06f + len2(nearR));
    o.mirror = mul0(nearR, o.invMirror);
    o.specular = (o.invMirror * o.invMirror) * scale;

    [branch]
    if (cookie != 0u)
    {
        const float inv = rcp(hi16(r2.z) * dot3(s.n, l));
        const float2 q = mul0(lo16(r2.z) * float2(dot3(s.b, l), dot3(s.t, l)), inv.xx);
        o.cookie = sampleMap(cookie, borderMips,
            mad(float2(0.5f, -0.5f) * float2(lo16(r7.x), hi16(r7.x)), q, 0.5f), 0.0f);
    }
    [branch]
    if (map != 0u)
    {
        const float2 size = float2(lo16(r7.y), -hi16(r7.y)), offset = float2(lo16(r7.z), hi16(r7.z));
        const float2 q = -float2(dot3(e, s.b), dot3(e, s.t));
        o.diffuseMap = sampleMap(map, clampMips, mad(size * q, rcp(1.0f + depth), offset),
            float((r1.x >> 18) & 15u) * saturate(depth * lo16(r5.x)));
        o.specularMap = sampleMap(map, clampMips, mad(float2(dot3(s.b, r), dot3(s.t, r)), size, offset), mips);
    }
}

void rectangleLight(Shape s, Surface p, float3 d, float3 l, float nd, float fade, float reach,
                    uint4 r1, uint4 r2, uint4 r5, uint4 r7, uint cookie, uint map, float mips, inout Lit o)
{
    const float db = -dot3(d, s.b), dt = -dot3(d, s.t);

    // Two pairs of barn doors.
    const float3 sideB = unit(mad(-(0.0f <= db ? s.size : -s.size), s.b, mad(-dt, s.t, -d)));
    const float3 sideT = unit(mad(-(0.0f <= dt ? s.radius : -s.radius), s.t, mad(-db, s.b, -d)));
    const float cosB = dot3(s.b, sideB), cosT = dot3(s.t, sideT);
    const float doorB = saturate(mad(0.0f <= db ? -cosB : cosB, lo16(r2.z), hi16(r2.z)));
    const float doorT = saturate(mad(0.0f <= dt ? -cosT : cosT, lo16(r1.w), hi16(r1.w)));
    const float doors = (saturate(mad(-reach, reach, 1.0f)) * doorT) * doorB;
    const float scale = ((fade * mad(-2.0f, doorT, 3.0f)) * mad(doorB, -2.0f, 3.0f)) * (doors * doors);
    [branch]
    if (!(-0.0f > nd) || !(0.0f < scale)) return;

    // The solid angle, from the angles between the planes through the edges.
    const float3 t = s.radius * s.t, b = s.size * s.b, diagonal = t - b;
    const float3 c0 = unit((d - t) - b), c1 = unit(diagonal + d);
    const float3 c2 = unit(b + (t + d)), c3 = unit(d - diagonal);
    const float3 e0 = edgeNormal(c0, c1), e1 = edgeNormal(c1, c2);
    const float3 e2 = edgeNormal(c2, c3), e3 = edgeNormal(c3, c0);
    const float solid = (((-6.28318548f + angleOf(dot3(e0, e1))) + angleOf(dot3(e1, e2)))
                       + angleOf(dot3(e2, e3))) + angleOf(dot3(e3, e0));
    o.power = (asfloat(r5.z) * scale) * max(0.0f, solid);
    [branch]
    if (!(0.0f < o.power)) return;
    const float4 corner = float4(dot3(p.n, c1), dot3(p.n, c0), dot3(p.n, c2), dot3(p.n, c3));
    const float4 front = saturate(corner), behind = saturate(-corner);
    o.wrap = (0.0397887342f * o.power) * mad(4.0f, saturate(dot3(p.n, l)), ((front.x + front.y) + front.z) + front.w);
    o.back = (0.0795774683f * o.power) * (((behind.x + behind.y) + behind.z) + behind.w);

    const float3 v = onPlane(s.n, p.view, mad(dot3(s.n, p.view), 1.1f, 0.2f), nd, -d);
    const float3 r = onPlane(s.n, p.mirror, dot3(p.mirror, s.n), nd, -d);
    const float rb = dot3(s.b, r), rt = dot3(s.t, r);
    const float3 nearV = mad(s.b, within(dot3(s.b, v), s.size), mad(s.t, within(dot3(s.t, v), s.radius), d));
    const float3 nearR = mad(s.b, within(rb, s.size), mad(s.t, within(rt, s.radius), d));
    o.across = unit(nearV);
    o.invMirror = rsqrt(1e-06f + len2(nearR));
    o.mirror = mul0(nearR, o.invMirror);
    o.specular = ((o.invMirror * o.invMirror) * scale) * saturate(-dot3(s.n, o.mirror));

    const float inv = rcp(1.0f - nd);
    [branch]
    if (cookie != 0u)
        o.cookie = sampleMap(cookie, clampLinear, mad(
            float2(lo16(r7.x) * (hi16(r5.x) * db), -(hi16(r7.x) * (lo16(r5.x) * dt))), inv * 0.5f, 0.5f), 0.0f);
    [branch]
    if (map != 0u)
    {
        const float2 size = float2(lo16(r7.y), -hi16(r7.y)), offset = float2(lo16(r7.z), hi16(r7.z));
        o.diffuseMap = sampleMap(map, clampMips, mad(size * float2(db, dt), inv, offset),
            float((r1.x >> 18) & 15u) * saturate((-0.5f * nd) * (hi16(r5.x) + lo16(r5.x))));
        o.specularMap = sampleMap(map, clampMips, mad(float2(rb, rt), size, offset), mips);
    }
}

// The parts of the light through the surface that are the same for each light.
struct Skin {
    bool   passes;
    float  surface;  // What is left for the surface
    float3 tint;
    float  amount, lobe, lobe2, bend;
};

struct Sums { float3 tinted, diffuse, specular; };

// One light of a cluster. Form 0 reads parts of its record up to four times and
// samples its textures even where no light arrives.
void addLight(inout Sums sums, Surface p, Skin skin, uint id, uint2 pixel, uint shifts, uint2 pages,
              bool person, bool splits, float share, float exposed, uint spotRange)
{
    const uint at = (id << 9) + ((shifts >> 28) & 12u);
    const uint4 r0 = lights.Load4(at);
    const uint4 r1 = lights.Load4(at + 16u);
    const uint4 r3 = lights.Load4(at + 48u);
    const uint4 r5 = lights.Load4(at + 80u);
    const uint flags = r1.z;
    const float3 d = asfloat(r0.xyz) - p.at;

    // Whom it lights, and through which planes.
    const bool forAll = (flags & 0x20000u) == 0u;
    [branch]
    if (!(forAll || person) || ((flags & 0x4000000u) != 0u && (!forAll || person))) return;
    float fade = !splits ? 1.0f : (flags & 0x800000u) != 0u ? 1.0f - share : (flags & 0x400000u) != 0u ? share : 1.0f;
    fade = (flags & 0x100000u) != 0u ? fade * exposed : fade;
    fade = (flags & 0x200000u) != 0u ? fade * (1.0f - exposed) : fade;
    [branch]
    if ((flags & 0x1000000u) != 0u)
    {
        const uint count = min(r3.w >> 24, 128u);
        float inside = 1.0f;
        [loop]
        for (uint i = 0u; i < count; ++i)
        {
            const float4 plane = lights.Load<float4>(at + 160u + (i << 5));
            const float x = saturate(plane.w - dot3(d, plane.xyz));
            inside = (x * x) * inside;
        }
        fade = ((flags & 0x8000000u) != 0u ? 1.0f - inside : inside) * fade;
    }
    [branch]
    if (!(abs(fade) > 0.0f)) return;

#if LARP_CLUSTER_LIGHTS
    // Only tubes measure range from the closest point on the axis.
    // Every other shape scales its power by the squared falloff.
    const uint shape = flags >> 30;
    const float d2 = len2(d);
    const float invRange2 = lo16(r0.w);
    const float reach = invRange2 * d2;
    const float falloff = saturate(mad(-reach, reach, 1.0f));
    [branch]
    if (shape != 2u && falloff == 0.0f) return;
#endif

    const uint2 r6 = lights.Load2(at + 96u);
#if LARP_CLUSTER_LIGHTS
    // Overlap the remaining light record with the shadow lookup.
    const uint4 r2 = lights.Load4(at + 32u);
    const uint4 r4 = lights.Load4(at + 64u);
    const uint4 r7 = uint4(lights.Load3(at + 112u), 0u);
#endif
    const uint page = r5.y & 511u;
    float shadow = 1.0f;
    [branch]
    if (page != 511u && (!LARP_CLUSTER_LIGHTS || (r6.x >> 24) != 0u))
        shadow = lightShadow(page, pixel, shifts, pages.x, pages.y);
    fade = mad(BYTE * (-1.0f + shadow), float(r6.x >> 24), 1.0f) * fade;
    [branch]
    if (!(abs(fade) > 0.0f)) return;

#if !LARP_CLUSTER_LIGHTS
    const uint4 r2 = lights.Load4(at + 32u);
    const uint4 r4 = lights.Load4(at + 64u);
    const uint4 r7 = uint4(lights.Load3(at + 112u), 0u);
#endif
    Shape s;
    s.pos = asfloat(r0.xyz);
    s.n = unit(float3(lo16(r1.y), hi16(r1.y), lo16(r1.z)));
    s.t = unit(float3(lo16(r2.x), hi16(r2.x), lo16(r2.y)));
    s.b = s.n.yzx * s.t.zxy - s.n.zxy * s.t.yzx;
    s.radius = lo16(r2.w);
    s.size = hi16(r2.w);

    // A light may be softer than the surface.
    const float soften = byteOf(r4.w, 24u);
    [flatten]
    if (0.0f < soften)
    {
        p.roughness = mad(soften, 1.0f - p.roughness, p.roughness);
    }
    p.alpha = max(0.00100000005f, p.roughness * p.roughness);
    p.gloss = saturate(1.08695652f * (-0.0799999982f + p.roughness));
    const float a2 = p.alpha * p.alpha;

#if !LARP_CLUSTER_LIGHTS
    const uint shape = flags >> 30;
#endif
    [branch]
    if (shape == 1u)
    {
        const uint range = LARP_CLUSTER_LIGHTS ? spotRange : config.Load(2044u + ((shifts & 3u) << 2));
        const float r = sqrt(p.gloss);
        p.gloss = mad(saturate(mad(s.radius, hi16(range), lo16(range))), p.gloss - r, r);
    }
#if !LARP_CLUSTER_LIGHTS
    const float d2 = len2(d);
#endif
    const float3 l = rsqrt(max(d2, TINY)) * d;
    const float nd = dot3(s.n, d);
#if !LARP_CLUSTER_LIGHTS
    const float invRange2 = lo16(r0.w);
    const float reach = invRange2 * d2;
    const float falloff = saturate(mad(-reach, reach, 1.0f));
#endif
    const float ramped = saturate(mad(lo16(r3.w), d2, asfloat(r3.z))) * fade;
    const float mips = float((r1.x >> 18) & 15u) * p.gloss;
    const uint cookie = r3.x & 0xffffffu, map = r4.w & 0xffffffu;

    Lit o;
    o.dist2 = d2;
    o.toward = l;
    o.across = l;
    o.mirror = l;
    o.invMirror = 1.0f;
    o.power = 0.0f; o.wrap = 0.0f; o.back = 0.0f; o.specular = 0.0f;
    o.cookie = 1.0f; o.diffuseMap = 1.0f; o.specularMap = 1.0f;
    [branch]
    if (shape == 1u)
        spotLight(s, p, d, l, nd, d2, ramped, falloff, r1, r2, r4, r5, r7,
                  (id << 3) + ((shifts >> 26) & 12u), cookie, map, mips, o);
    else if (shape == 0u)
        sphereLight(s, p, d, l, d2, ramped, falloff, asfloat(r5.z), cookie, map, mips, o);
    else if (shape == 2u)
        tubeLight(s, p, fade, r3, invRange2, asfloat(r5.z), cookie, map, mips, o);
    else
        rectangleLight(s, p, d, l, nd, ramped, reach, r1, r2, r5, r7, cookie, map, mips, o);
    [branch]
    if (!(0.0f < o.power)) return;

    // Its colour.
    const float4 tone = lightColors.Load<float4>(((r1.x & 511u) << 4) + ((shifts >> 24) & 12u));
    float3 color = tone.xyz * tone.w;
    float tint = lo16((r4.z << 5) & 32736u);
    if (cookie != 0u)
    {
        const uint shade = r4.x & 0xffffffu;
        float3 mask = shade == 0u ? o.cookie
            : saturate(mad(BYTE, float3(uint3(shade, shade >> 8, shade >> 16) & 255u), 1.0f - o.cookie.y)) * o.cookie.x;
        mask = mad(saturate(mad(lo16(r3.y), o.dist2, asfloat(r6.y))), 1.0f - mask, mask);
        tint = (0.333333343f * tint) * ((mask.x + mask.y) + mask.z);
        color = color * mask;
    }
    if ((flags & 0x40000u) != 0u)
    {
        const float down = max(-l.z, 0.0f);
        color = (((down * down) * down) * exp2(p.extinction * sqrt(d2))) * color;
    }
    const float3 shine = color * o.specularMap;
    const float3 dulled = mad(luminance(shine) - shine, p.dull, shine);
    if (map != 0u)
        color = color * mad(byteOf(r5.y, 9u), -1.0f + o.diffuseMap, 1.0f);

    const float3 h = unit(o.mirror - p.view);
    const float ns = saturate(dot3(p.n, o.mirror)), nh = saturate(dot3(p.n, h));
    const float sh = saturate(dot3(o.mirror, h));
    const float nl = saturate(dot3(p.n, o.toward));
    const float lh = saturate(dot3(o.toward, unit(o.toward - p.view)));
    const float wrap = o.wrap;
    const float back = byteOf(r3.w, 16u) * o.back;

    // Diffuse, and what comes through.
    const float a = p.alpha;
    const float awayV = 1.0f - p.nv, awayL = 1.0f - nl;
    const float awayV2 = awayV * awayV, awayL2 = awayL * awayL;
    const float awayV5 = (awayV2 * awayV2) * awayV, awayL5 = (awayL2 * awayL2) * awayL;
    const float lh2 = lh * lh, twice = a + a;
    const float bend = skin.bend != 0.0f ? mad(a, 0.5f, -1.0f) : -0.5f;
    const float smooth0 = mad(awayL5, bend, 1.0f) * mad(bend, awayV5, 1.0f);
    const float rough0 = mad(-0.107508637f, a, INV_PI) * mad(mad(mad(lh2, twice, -1.0f) * awayV5, awayL5,
        mad(awayL2 * awayL2, awayL, awayV5)), lh2 * twice, smooth0);
    const float lobe = rsqrt(mad(skin.lobe2, -dot3(p.view, o.across), mad(skin.lobe, skin.lobe, 1.0f)));
    const float passing = skin.passes ? (skin.amount * smooth0)
        * mad(mad(-skin.lobe, skin.lobe, 1.0f), (lobe * lobe) * lobe, 2.0f) : 0.0f;

    // Specular.
    const float na = nh * a;
    const float spread = a * rcp(mad(na, na, mad(-nh, nh, 1.0f)));
    const float awayH = 1.0f - sh, awayH2 = awayH * awayH;
    const float awayH5 = (awayH2 * awayH2) * awayH;
    const float a2m = a * a;
    const float loss = mad(((-1.4594f * a) * mad(mad(mad(a, 0.73343f, -2.61748f), a, 2.77203f), a, -0.20276f)) * ns,
        mad(mad(mad(mad(ns, 4.51786f, -13.70343f), ns, 15.88844f), ns, -9.11368f), ns, 3.09507f), 1.0f);
    const float gv = sqrt(mad(p.nv * p.nv, mad(-a, a, 1.0f), a2));
    const float gl = sqrt(mad(ns * ns, mad(-a, a, 1.0f), a2m));
    const float lobes = ((spread * spread) * (INV_PI * ns)) * (rcp(mad(gl, p.nv, ns * gv)) * 0.5f);
    const float wide = (0.00100000005f + sh) * a2m;
    const float size = hi16(r4.z) * o.invMirror;
    const float peak = lobes * mul0(wide, rcp(mad(0.25f * size, mad(3.0f, a, size), wide)));
    const float gain = -1.0f + rcp(loss);
    const float3 f = mad(awayH5, p.f90 - p.f0, p.f0);
    const float3 rest = 1.0f - f;

    sums.tinted = mad(rest * skin.tint, (tone.w * wrap) * tint, sums.tinted);
    sums.diffuse = mad(mad(rest * (rough0 * skin.surface), wrap, passing * back), color, sums.diffuse);
    sums.specular = mad(dulled * ((f * peak) * mad(gain, p.f0, 1.0f)), o.specular, sums.specular);
}

// Two 12-bit octahedral coordinates in three UNORM bytes.
float3 unpackNormal(float3 channels)
{
    const uint3 bytes = uint3(channels * 255.0f);
    const uint lo = bytes.x | (bytes.y << 8);
    const uint hi = (lo | (bytes.z << 16)) >> 12;
    float2 e = mad(0.0004884005f, float2(lo & 4095u, hi & 4095u), -1.0f);
    const float z = (1.0f - abs(e.x)) - abs(e.y);
    const float fold = saturate(-z);
    e += select(e >= 0.0f, -fold, fold);
    return unit(float3(e, z));
}

// Rain on the surface at half resolution, with the depths deciding what counts.
// x is of puddles, y of streaks. Form 0 has this twice, by which of its two
// masks is set, with the same arithmetic.
float2 rainOn(uint2 pixel, float2 invSize, float4 lens, float distance, float3 rel, float3 n,
              float2 amount, float2 curve, uint shifts, uint zero)
{
    const uint4 packed = asuint(rainMap.GatherRed(clampLinear, invSize * (1.0f + float2(pixel))));
    const float4 puddles = saturate(0.0322580636f * float4((packed >> 6) & 31u));
    const float4 streaks = saturate(0.0322580636f * float4((packed >> 11) & 31u));
    [branch]
    if (!(any(0.0f < puddles) || any(0.0f < streaks))) return 0.0f;

    const uint2 last = uint2(frame.Load<float2>(68u + (shifts & 12u)) - 1.0f);
    const uint2 even = pixel & 0xfffffffeu;
    const uint2 p0 = min(last, even), p1 = min(last, 2u + even);
    const float4 depth = float4(rainDepth.Load(int3(p0.x, p1.y, 0)).x, rainDepth.Load(int3(p1, 0)).x,
                                rainDepth.Load(int3(p1.x, p0.y, 0)).x, rainDepth.Load(int3(p0, 0)).x);
    const float4 apart = abs(mad(lens.w * lens.z, rcp(mad(lens.w - lens.z, depth, lens.z)), -distance));
    const float4 same = select(apart < 0.125f * max(1e-05f, distance), 1.0f, 0.0f);
    const float2 f = min(frac(0.5f * float2(pixel)), 0.99999994f), g = 1.0f - f;
    const float4 weights = float4(g.x * f.y, f.y * f.x, g.y * f.x, g.y * g.x) * same;
    const float inv = rcp(mad(g.x * f.y, same.x, weights.y) + mad(g.y * f.x, same.z, weights.w));
    #define GATHERED(v) mad((v).z, weights.z, mad((v).w, weights.w, mad((v).x, weights.x, (v).y * weights.y)))
    const float height = GATHERED(saturate(0.0158730168f * float4(packed & 63u)));
    const float depthOfWater = saturate(mul0(height, inv));
    const float dry = saturate(mul0(-height, inv) + 1.0f);
    const float deeper = 0.2f + depthOfWater;
    const float edge = mad(rcp(deeper * deeper), 0.04f, -0.0286f);
    const float2 wet = float2(
        (amount.x * saturate(mul0(GATHERED(puddles), inv))) * mad(curve.y, edge - dry, dry),
        amount.y * (dry * saturate(mul0(GATHERED(streaks), inv))));
    #undef GATHERED
    [branch]
    if (!(0.0f < wet.y || 0.0f < wet.x)) return wet;

    // One of the three planes, by a dither.
    const uint sceneShift = (shifts & 3u) << 2;
    const float jitter = 5.588238f * float(config.Load(1520u + sceneShift) & 63u);
    const float drift = 0.023873242f * config.Load<float>(1544u + sceneShift);
    const float2 moved = jitter + float2(pixel);
    const float3 side = saturate((abs(n) - 0.5f) * 2.0f);
    const float upTo = side.x + side.y;
    const float pick = (upTo + side.z)
        * fract1(52.9829178f * fract1(mad(0.0671105608f, moved.x, 0.00583714992f * moved.y)));
    const float2 plane = float2(pick < side.x ? rel.y : rel.x,
        pick < side.x || pick < upTo ? mul0(rel.z, exp2(mad(-curve.x, depthOfWater, -0.5f))) : rel.y);
    const float4 ripple = world[118u + zero];
    const float2 warp = rippleWarp.SampleLevel(wrapMips,
        float2(0.075f * (ripple.y * plane.x), 0.075f * mad(ripple.y, plane.y, drift)), 0.0f).yz;
    const float mip = max(0.0f, log2(mad(world[172u + zero].w * depthOfWater, ripple.w, 1.0f)));
    const float waves = rippleMap.SampleLevel(wrapMips, float2(
            (mad(ripple.y, plane.x, 0.5f) - drift) - warp.x, mad(ripple.y, plane.y, 0.5f) - warp.y), mip).z
        + rippleMap.SampleLevel(wrapMips, float2(
            mad(ripple.y, plane.x, drift) + warp.x, mad(ripple.y, plane.y, warp.y)), mip).z;
    return (world[117u + zero].w * (waves * 0.5f)) * wet;
}

// Only local lights use extinction and the two slices of the scattering table.
// All six texture reads here have explicit LODs.
Skin lightSurface(float3 rel, float4 albedoWord, float objectMask, float specularMask,
                  uint bits, uint zero, out float3 extinction)
{
    const float translucency = saturate(((bits & 31u) == 27u
        ? 0.0666666701f * float((uint(255.0f * specularMask) >> 4) & 15u) : specularMask) * (1.0f - objectMask));

    // Two maps of the world around the camera, or two colours, by the flags.
    const uint4 tint0 = asuint(world[115u + zero]);
    const float4 tint1 = world[116u + zero];
    const uint tintMode = tint0.w;
    float3 near0 = asfloat(tint0.xyz), near1 = tint1.xyz;
    [branch]
    if ((tintMode & 8u) != 0u)
    {
        const float4 outer = maps[zero], inner = maps[1u + zero];
        const float2 fromInner = rel.xy - inner.xy, fromOuter = rel.xy - outer.xy;
        const float2 uvInner = float2(mul0(fromInner.x, rcp(inner.z)), mad(-fromInner.y, rcp(inner.w), 1.0f));
        const float2 uvOuter = float2(mul0(fromOuter.x, rcp(outer.z)), mad(-fromOuter.y, rcp(outer.w), 1.0f));
        const float4 i0 = mapInner0.SampleLevel(clampLinear, uvInner, 0.0f);
        const float4 i1 = mapInner1.SampleLevel(clampLinear, uvInner, 0.0f);
        const float4 o0 = mapOuter0.SampleLevel(clampLinear, uvOuter, 0.0f);
        const float4 o1 = mapOuter1.SampleLevel(clampLinear, uvOuter, 0.0f);
        const float2 halfSize = inner.zw * 0.5f;
        const float2 border = saturate(mul0(abs((rel.xy - halfSize) - inner.xy), rcp(halfSize)));
        const float edge = saturate(5.00000048f * (-0.800000012f + max(border.x, border.y)));
        const float blend = (edge * edge) * mad(-2.0f, edge, 3.0f);
        const float4 m0 = mad(blend, o0 - i0, i0), m1 = mad(blend, o1 - i1, i1);
        near0 = m0.xyz * m0.w;
        near1 = m1.xyz * m1.w;
    }
    if ((tintMode & 40u) == 40u)
    {
        near0 = asfloat(tint0.xyz) * near0;
        near1 = tint1.xyz * near1;
    }
    [branch]
    if ((tintMode & 16u) != 0u)
    {
        const float4 over0 = world[112u + zero];
        const float3 over1 = world[113u + zero].xyz;
        near0 = mad(over0.w, over0.xyz - near0, near0);
        near1 = mad(over0.w, over1 - near1, near1);
    }
    extinction = -1.44269502f * max(near1, near0);

    // Light through the surface.
    const float scaledBlue = max(0.0f, 15.0f * albedoWord.z);
    const float layer = floor(scaledBlue);
    const float2 inLayer = mad(albedoWord.xy, float2(0.05859375f, 0.9375f), float2(0.001953125f, 0.03125f));
    const float3 scatter0 = scatterMap.SampleLevel(clampMips, float2(mad(0.0625f, layer, inLayer.x), inLayer.y), 0.0f).xyz;
    const float3 scatter1 = scatterMap.SampleLevel(clampMips, float2(mad(0.0625f, 1.0f + layer, inLayer.x), inLayer.y), 0.0f).xyz;
    Skin skin;
    const float through = 0.200000003f * translucency;
    const float through2 = saturate(translucency + translucency);
    const float ramp = exp2(rcp(max(0.0001f, through)) * mad(through2 * through2, 0.0913706869f, -0.0961796716f));
    const float amount = 0.0f < through ? (0.25f * ramp) * mad(ramp, ramp, 3.0f) : 0.0f;
    const float dense = saturate((translucency - 0.5f) * 2.0f);
    skin.passes = 0.0f < amount;
    skin.surface = mad(-0.600000024f, through2, 1.0f);
    skin.tint = skin.surface * (INV_PI * mad(scatter1 - scatter0, fract1(scaledBlue), scatter0));
    skin.amount = (INV_PI * amount) * mad(-0.828380287f, dense, 1.0f);
    skin.lobe = 0.899999976f * dense;
    skin.lobe2 = 1.79999995f * dense;
    skin.bend = 0.0f == amount ? 1.0f : 0.0f;
    return skin;
}

#ifndef QUAD_MASK
[earlydepthstencil]
#endif
Output main(float4 position : SV_Position)
{
    const uint2 pixel = uint2(position.xy);
#ifdef QUAD_MASK
    const uint zero = root[4].x;
    const uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    clip(select((root[3u + zero].w & (1u << lane)) == 0u, -1.0f, 1.0f));
    const uint shifts = root[4u + zero].y;
#else
    const uint zero = root[3].w;
    const uint shifts = root[4u + zero].x;
#endif
    const uint frameShift = shifts & 12u;
    const uint sceneShift = (shifts & 3u) << 2;

    const uint word = global.Load((root[2u + zero].x >> 5) * 4u + 712u);
    const bool based = int(word) < 0;
    const uint tuningBase = based ? word << 4 : 0u;
    ByteAddressBuffer tuning = ResourceDescriptorHeap[min(based ? 606783u : word & 0x0fffffffu, 999999u)];

    const float4 normalWord = gNormal.Load(int3(pixel, 0));
    const float4 albedoWord = gAlbedo.Load(int3(pixel, 0));
    const float3 objectWord = gObject.Load(int3(pixel, 0)).yzw;
    const uint   stencil    = gStencil.Load(int3(pixel, 0)).y;
    const float4 specular   = gSpecular.Load(int3(pixel, 0));
    const float  depth      = gDepth.Load(int3(pixel, 0)).x;
    const float  mask       = maskMap.Load(int3(pixel, 0)).x;
    const float4 f16 = frame.Load<float4>(16u + frameShift);
    const float4 f32 = frame.Load<float4>(32u + frameShift);
    const float4 lens = frame.Load<float4>(44u + frameShift);
    const float2 invSize = frame.Load<float2>(76u + frameShift);
    const uint2 rowsSize = config.Load2(900u + sceneShift);
    const uint features = config.Load(1804u + sceneShift);
    const float3 origin = camera[12u + zero].xyz;

    // Position and normal.
    const float2 center = 0.5f + float2(pixel);
#if LARP_CLUSTER_LIGHTS
    const uint2 cluster = uint2(0.125f * center);
    const uint span = clusters.Load(int4(cluster, 0, 0)).x;
#endif
    const float2 ndc = mad(float2(center.x + center.x, -(center.y + center.y)), invSize, float2(-1.0f, 1.0f));
    const float3 ray = float3(mad(f16.x, ndc.x, mad(ndc.y, f16.y, f16.z)),
                              mad(f16.w, ndc.x, mad(f32.x, ndc.y, f32.y)),
                              mad(f32.z, ndc.x, mad(f32.w, ndc.y, lens.y)));
    const float distance = mul0(lens.w * lens.z, rcp(mad(lens.w - lens.z, abs(depth), lens.z)));
    const float3 rel = distance * ray - origin;
    Surface p;
    p.at = distance * ray;
    p.n = unpackNormal(normalWord.yzw);
    const float invRay = rsqrt(len2(ray));
    p.view = mul0(ray, invRay);
    const float facing = dot3(p.view, p.n);
    p.nv = max(0.0001f, abs(facing));
    p.mirror = mad(invRay, ray, -((facing * 2.0f) * p.n));

    // What the object and the class of the pixel say.
    const uint bits = uint(255.0f * albedoWord.w);
    const uint object = (uint(255.0f * objectWord.z) << 8) | uint(255.0f * objectWord.y);
    const bool hasObject = object != 65535u;
    const uint kind = stencil & 7u;
    const bool person = (stencil & 3u) == 1u;
    const bool splits = (features & 2097152u) != 0u;
    const bool objectSplits = splits && kind != 2u && (person || kind == 0u);
    const uint materialShift = (shifts >> 20) & 12u;
    uint materialAt = 0u, material = 0u;
    float share = splits && kind == 2u ? float((bits >> 7) & 1u) : 0.0f;
    [branch]
    if (hasObject || objectSplits)
    {
        materialAt = ((objects.Load(object * 48u + 12u + ((shifts >> 18) & 12u)) >> 16) << 5) + materialShift;
        material = materials.Load(materialAt + 4u);
        if (objectSplits) share = byteOf(materials.Load(materialAt + 24u), 0u);
        material = hasObject ? material : 0u;
    }
    const float quiet = tuning.Load<float>(tuningBase + 492u);
    p.dull = (material & 4u) != 0u ? quiet : 0.0f;
    const float exposed = max((stencil & 8u) != 0u ? 1.0f : 0.0f, mask);
#if !LARP_CLUSTER_LIGHTS
    Skin skin = lightSurface(rel, albedoWord, objectWord.x, specular.w, bits, zero, p.extinction);
#endif

    const float3 rough = config.Load<float3>(1588u + sceneShift);
    const float roughness = saturate((1.0f - normalWord.x) + rough.x);
    p.roughness = mad(rough.z, rough.y - roughness, roughness);

    // Specular colour, less under water.
    p.f0 = (specular.xyz * specular.xyz) * mad(-specular.xyz, specular.xyz, 2.0f);
    p.f90 = saturate(mad(16.5f, p.f0.z, mad(16.5f, p.f0.x, 16.5f * p.f0.y)));
    [branch]
    if ((rainRows.Load(int3(min(rowsSize - 1u, uint2(pixel.x, pixel.y >> 4)), 0)).x & (1u << (pixel.y & 15u))) != 0u)
    {
        // Form 0 measures how far under water the pixel is, takes at least 0.0001
        // of it and asks whether that is more than zero. It always is.
        const float3 r = sqrt(p.f0);
        const float3 under = mad(2.32999992f, r, -0.330000043f);
        const float3 wet = saturate(select(under == 0.0f, 0.0f, under * rcp(mad(-0.330000043f, r, 2.32999992f))));
        p.f0 = wet * wet;
    }

    // Rain, and the light it scatters.
    const float2 rainAmount = tuning.Load<float2>(tuningBase + 472u);
    float2 rain = 0.0f;
    [branch]
    if (!(rainAmount.x <= 0.0f && rainAmount.y <= 0.0f))
        rain = rainOn(pixel, invSize, lens, distance, rel, p.n, rainAmount,
                      tuning.Load<float2>(tuningBase + 484u), shifts, zero);
    Sums sums;
    sums.tinted = 0.0f;
    sums.diffuse = 0.0f;
    sums.specular = 0.0f;
    [branch]
    if (0.0f < rain.x)
    {
        const uint lunarShift = (shifts >> 4) & 12u;
        const float3 to = lunar.Load<float3>(272u + lunarShift);
        const float3 color = lunar.Load<float3>(300u + lunarShift);
        const float bright = exposure.Load<float>(84u + ((shifts >> 12) & 12u));
        const float3 air = airLight.SampleLevel(clampLinear, exp2(0.25f * log2(0.000125f * rel.z)), 0.0f).xyz;
        const float up = to.z - (to.z + to.z);
        const float grazing = 1.0f - abs(up);
        const float grazing2 = grazing * grazing;
        const float lit = saturate(mad(-up, p.n.z, mad(-to.x, p.n.x, -to.y * p.n.y)));
        sums.diffuse = ((bright * color) * air)
            * (mad(0.980000019f * grazing, grazing2 * grazing2, 0.0199999996f) * ((INV_PI * rain.x) * lit));
    }

    // The lights of the 8x8 cluster. Words and lights are the wave's, so that
    // every read of a record is uniform; each pixel takes the ones of its own.
#if !LARP_CLUSTER_LIGHTS
    const uint2 cluster = uint2(0.125f * center);
    const uint span = clusters.Load(int4(cluster, 0, 0)).x;
#endif
    [branch]
    if (span != 0xffffffffu)
    {
#if LARP_CLUSTER_LIGHTS
        Skin skin = lightSurface(rel, albedoWord, objectWord.x, specular.w, bits, zero, p.extinction);
#endif
        const uint first = WaveActiveMin(span & 0xffffu);
        const uint last = WaveActiveMax(span >> 16);
        const uint2 pages = uint2(tuning.Load(tuningBase + 136u) & 1u, tuning.Load(tuningBase + 80u));
        const uint spotRange = LARP_CLUSTER_LIGHTS ? config.Load(2044u + sceneShift) : 0u;
        uint turns = 0u;
        [loop]
        for (uint at = first; at <= last; ++at)
        {
            const uint own = clusters.Load(int4(cluster, at + 1u, 0)).x;
            uint pending = WaveActiveBitOr(own);
            [loop]
            while (pending != 0u)
            {
                const uint bit = firstbitlow(pending);
                pending &= pending - 1u;
                [branch]
                if ((own >> bit) & 1u)
                    addLight(sums, p, skin, bit + (at << 5), pixel, shifts, pages, person, splits, share, exposed, spotRange);
            }
            // Form 0's watchdog. The two maps are only named here, for the bindings.
            if (++turns == 128u && at != last)
            {
                discard;
                Output none;
                none.color = surfaceDepth.Load(int3(pixel, 0)).x + coverDepth.Load(int3(pixel, 0)).x;
                none.light = 0u;
                return none;
            }
        }
    }

    // Light from the surroundings.
    const float2 uv = invSize * center;
    const float2 scales = output.Load<float2>((shifts >> 16) & 12u);
    const float3 brdf = brdfMap.SampleLevel(clampMips, float2(p.nv, p.roughness), 0.0f).xyz;
    const float3 skyMirror = scales.x * skySpecular.SampleLevel(skySampler, uv, 0.0f).xyz;
    const float3 skyLight = skyDiffuse.SampleLevel(clampLinear, uv, 0.0f).xyz;
    const float3 fresnel = p.f90 - p.f0;
    const float gain = -1.0f + rcp(brdf.y);
    float3 mirrored = (mad(gain, p.f0, 1.0f) * mad(brdf.x, fresnel, brdf.y * p.f0))
                    * mad(luminance(skyMirror) - skyMirror, p.dull, skyMirror);
    float3 ambient = scales.x * ((mad(-brdf.x, fresnel, mad(-brdf.y, p.f0, 1.0f)) * brdf.z) * skyLight);
    [branch]
    if (person || (material & 2u) != 0u)
    {
        const uint rimShift = (shifts >> 2) & 12u;
        const float4 range = rim.Load<float4>(144u + rimShift);
        const float3 shape = rim.Load<float3>(164u + rimShift);
        const float strength = rim.Load<float>(24u + rimShift);
        const float3 color = rim.Load<float3>(rimShift);
        const float edge = (saturate(shape.z + p.n.z)
                * mad(range.z - range.y, saturate(mul0(distance, rcp(range.x))), range.y))
            * mad(shape.y - shape.x, exp2(mul0(range.w, log2(saturate(1.0f - p.nv)))), shape.x);
        const float3 added = color * (strength * edge);
        mirrored = mad(added, mirrored, mirrored);
        ambient = mad(added, ambient, ambient);
    }
    const float3 lightBelow = ambient + sums.diffuse;
    const float3 diffuse = mad(ambient, rain.y, lightBelow);
    float3 shine = mirrored + sums.specular;

    // Less reflection where the bent normal says that something is in the way.
    const float bentScale = occlusion.Load<float>(552u + ((shifts >> 14) & 12u));
    [branch]
    if (!(bentScale <= 0.0f || kind == 6u))
    {
        const float2 bentSize = float2(tuning.Load2(tuningBase + 528u));
        const float3 bent = mad(bentMap.Load(int3(uint2(bentSize * uv), 0)).xyz, 2.0f, -1.0f);
        const float bent2 = len2(bent);
        const float open = saturate(sqrt(bent2));
        [branch]
        if (1.0f > open)
        {
            const float inv = rsqrt(bent2);
            const float3 range = tuning.Load<float3>(tuningBase + 68u);
            const float width = max(0.100000001f, p.roughness);
            const float3 dir = unit(mad(mad(-inv, bent, p.n), open, mul0(bent, inv)));
            const float along = dot3(dir, p.mirror) * rcp(max(0.0001f, open));
            const float apart = abs(width - open);
            const float angle = -mad(mad(along * along, -0.698131025f, -0.872663975f), along,
                                     mad(apart, -3.14159274f, 1.57079637f));
            const float seen = saturate(mul0(angle,
                rcp(mad(3.14159274f, width + open, mad(-3.14159274f, apart, -0.0f)))) + 1.0f);
            const float invRange = rcp(range.z - range.y);
            shine *= mad(max(0.0f, mad(-range.x, p.roughness, bentScale)),
                -1.0f + saturate((isinf(invRange) ? abs(invRange) : invRange) * (seen - range.y)), 1.0f);
        }
    }
    float3 above = shine + sums.tinted;

    // Moving lines over objects that have them.
    const float lines = hasObject ? (1.0f - quiet) * byteOf(material, 24u) : 0.0f;
    [branch]
    if (lines != 0.0f)
    {
        const float phase = materials.Load<float>(materialAt + 20u);
        const float3 color = tuning.Load<float3>(tuningBase + ((14u + (14u & (material >> 2))) << 4));
        const float time = config.Load<float>(1544u + sceneShift);
        const float4 speed = tuning.Load<float4>(tuningBase + 176u);
        const float3 fade = tuning.Load<float3>(tuningBase + 208u);
        const float ease = mad(fade.x, distance, fade.y);
        const float turn = mad(speed.x, time, phase + rel.x);
        const float part = mad(turn, 0.159154937f, -trunc(0.159154937f * turn));
        const float wave = abs(sin((part - round(part)) * 6.28318548f));
        const float line_ = wave * rcp(max(0.00999999978f, mad(wave, 1.0f - fade.z, fade.z)));
        const float visible = saturate((ease * ease) * mad(-2.0f, ease, 3.0f));
        above = mad(speed.w * (((color * lines) * line_) * visible), max(0.200000003f, luminance(diffuse)), above);
    }

    above = scales.y * above;
    const float3 below = scales.y * mad(luminance(diffuse) - diffuse, p.dull, diffuse);
    const uint3 halves = f32tof16(min(65504.0f, below));
    Output o;
    o.color.xyz = mad(below, albedoWord.xyz, above);
    o.color.w = luminance(mad(tuning.Load<float>(tuningBase + 64u), below, above));
    o.light = ((halves.x << 17) & 0xffc00000u) | ((halves.y << 7) & 0x3ff000u) | ((halves.z >> 3) & 0xffcu);
    return o;
}
