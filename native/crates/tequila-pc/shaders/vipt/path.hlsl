// The whole of the light on every pixel of the picture, a few paths each and
// nothing smoothed: DLSS Ray Reconstruction makes the picture of it.
//  - cellsFind and the cells' own passes: the light cache (cache.hlsli) gets new
//    light;
//  - one way out of each pixel and what light it finds, kept with those of the
//    frames before (ReSTIR: Ouyang and others 2021);
//  - the ways of a few pixels around as well, one of them looked at again and
//    used; the title's own lamps, each behind a ray; all of it put together:
//    light, and gleam, what the surface mirrors.
// Here is what they are made of; stages.hlsl has the passes, small ones that
// follow each other, for speed. "paths" does the second in one go: for the
// reference, which keeps its sums where the others keep what they pass on.
// The sun itself stays with the title's shading, behind our shadow of it.
#include "trace.hlsl"
#include "cache.hlsli"

struct Pixel
{
    float3 p, n, g, back; // place, shading and geometric normals, to the eye
    float3 from;          // where its rays start
    float z, rough, alpha, nv;
    float3 t;             // along the threads of what is woven
    float much;           // how much rougher it is that way; 0: not woven
    float slant;          // of the eye's way ("stretch")
    float2 even;          // of the light it spreads: "spreads"
    float green;          // how much it is among plants
    bool person;
};
float depthAt(int2 q)
{
    // Negative coordinates become larger than any supported picture.
    return any(uint2(q) >= gFull) ? 0.0 : asfloat(world.Load(OFF_FG + (uint(q.y) * gFull.x + uint(q.x)) * 16u));
}
// The normal of the surface as drawn, from the nearer neighbours' places.
float3 plane(int2 id, float3 p, float z, float3 n)
{
    float l = depthAt(id - int2(1, 0)), r = depthAt(id + int2(1, 0)), u = depthAt(id - int2(0, 1)), d = depthAt(id + int2(0, 1));
    bool right = r > 0.0 && (l <= 0.0 || abs(r - z) < abs(l - z)), down = d > 0.0 && (u <= 0.0 || abs(d - z) < abs(u - z));
    float3 across = viewRay(uint2(id + int2(right ? 1 : -1, 0)));
    float3 vertical = viewRay(uint2(id + int2(0, down ? 1 : -1)));
    float3 x = right ? across * r - p : p - across * l;
    float3 y = down ? vertical * d - p : p - vertical * u;
    float3 g = cross(x, y);
    float size = length(g);
    if (!(size > 1e-14) || !isfinite(size)) return n;
    g /= size;
    if (dot(g, p) > 0.0) g = -g;
    return dot(g, n) > 0.35 ? g : n;
}
// A roughness of the viewer's own picture: from the title's normals where
// their place is known, else what the light pass binds beside its own.
float roughnessAt(uint2 id, float bound)
{
    uint slot = world.Load(868);
    if (world.Load(896) != 0u && slot != 0u && all(world.Load2(800) == gFull))
    {
        Texture2D<float4> t = ResourceDescriptorHeap[slot];
        return saturate(1.0 - t.Load(int3(id, 0)).x);
    }
    return bound;
}

uint pack9(float3 rgb)
{
    float3 c = min(max(rgb, 0.0), 65000.0);
    float m = max(1.52587891e-05, max(c.x, max(c.y, c.z)));
    uint e = (asuint(m) + 125845504u) & 2139095040u;
    float b = asfloat(e);
    return ((e << 4) + 268435456u) | (asuint(b + c.z) << 18) | ((asuint(b + c.y) & 511u) << 9) | (asuint(b + c.x) & 511u);
}
float3 bounded(float3 v, float top)
{
    float l = lum(v);
    if (!isfinite(l) || !all(v >= 0.0)) return 0.0;
    return l > top ? v * (top / l) : v;
}
float3 unpack9(uint v)
{
    float s = exp2(float(v >> 27) - 24.0);
    return float3(v & 511u, (v >> 9) & 511u, (v >> 18) & 511u) * s;
}
groupshared uint gsSum[4]; // rays, missed, light in steps of the level, pixels

// ------------------------------------------------------------------- mirrors
// (Threads and brushed metal are not as rough each way.)
float2 eachWay(Pixel s, float alpha) { return clamp(alpha * float2(1.0 + s.much, 1.0 - s.much), 0.0025, 1.0); }
float stretch(Pixel s, float alpha, float3 d)
{
    float c = dot(s.n, d);
    [branch] if (s.much == 0.0) return sqrt(alpha * alpha * (1.0 - c * c) + c * c);
    return length(float3(eachWay(s, alpha) * float2(dot(s.t, d), dot(cross(s.t, s.n), d)), c));
}
float shadowing(Pixel s, float3 d) { float c = max(dot(d, s.n), 1e-4); return 2.0 * c / (c + stretch(s, s.alpha, d)); }
float facets(Pixel s, float alpha, float3 h)
{
    float c = dot(s.n, h);
    [branch] if (s.much == 0.0)
    {
        float a2 = alpha * alpha, e = c * c * (a2 - 1.0) + 1.0;
        return INV_PI * a2 / max(e * e, 1e-12);
    }
    float2 a = eachWay(s, alpha);
    float3 k = float3(float2(dot(s.t, h), dot(cross(s.t, s.n), h)) / a, c);
    float d = dot(k, k);
    return INV_PI / max(a.x * a.y * d * d, 1e-12);
}
// How much of an even white light the surface mirrors, F0 = 1: the title
// multiplies what it finds here by the mirror's share, F0 and all. (Fitted to
// the integral, within 0.03.)
float whole(float rough, float nv)
{
    static const float4x4 M = { 0.9822, 0.5320, -1.4401, 0.8958, -0.6917, 0.3815, 5.2881, -4.4081, 2.1251, -10.6845, 7.1271, -0.2010, -1.5012, 8.2942, -9.7171, 3.3019 };
    float r2 = rough * rough, v2 = nv * nv;
    return clamp(mul(float4(1.0, rough, r2, r2 * rough), mul(M, float4(1.0, nv, v2, v2 * nv))), 0.25, 1.0);
}
// The title's lamps do not light a rough surface evenly from everywhere: more
// back to where they are, less along it. Relief shows by it. This is by how much
// a way counts, 1 all in all: what the title makes of light from around has the
// sum in it already. x: (1 - nv)^5; y: 1 / the sum, 0: evenly.
float2 spreads(float alpha, float nv)
{
    float v = 1.0 - nv, v2 = v * v, v5 = v2 * v2 * v;
    float3 of = mul(float3(1.0, alpha, alpha * alpha), float3x3(0.9533, -0.9498, -0.0083, -0.2478, 1.6789, 0.1070, -0.0248, -0.4197, -0.0380));
    return float2(v5, 1.0 / max(dot(of, float3(1.0, v5, v2)), 0.2));
}
float spread(Pixel s, float nl, float vh)
{
    if (s.even.y == 0.0) return 1.0;
    float l = 1.0 - nl, l2 = l * l, l5 = l2 * l2 * l, r = 2.0 * s.alpha * vh * vh, k = 0.5 * s.alpha - 1.0;
    return (1.0 - 0.33775 * s.alpha) * s.even.y * (((r - 1.0) * s.even.x * l5 + l5 + s.even.x) * r + (1.0 + k * l5) * (1.0 + k * s.even.x));
}
// A facet the eye can see, by its share (Heitz 2018).
float3 facet(float3 v, float2 alpha, float2 u)
{
    float3 h = normalize(float3(alpha * v.xy, v.z));
    float l2 = dot(h.xy, h.xy);
    float3 a = l2 > 1e-9 ? float3(-h.y, h.x, 0.0) * rsqrt(l2) : float3(1, 0, 0), b = cross(h, a);
    float r = sqrt(u.x), phi = 6.28318530718 * u.y, x = r * cos(phi), y = r * sin(phi);
    float s = 0.5 * (1.0 + h.z);
    y = lerp(sqrt(max(1.0 - x * x, 0.0)), y, s);
    float3 m = a * x + b * y + h * sqrt(max(1.0 - x * x - y * y, 0.0));
    return normalize(float3(alpha * m.xy, max(m.z, 0.0)));
}
// How wide a pixel of the finished picture is, a metre away: what mirrors show
// is as fine as what the eye sees itself.
#define MIRROR_PIXEL 0.00045
// How wide the ways of a mirror spread. The title takes smooth things for
// flawless mirrors: so do ours, but brushed metal is no chrome. What is duller
// spreads as it really does, or stone and paint would look like plastic,
// and from a half on one way does for light and mirror both.
float mirrorSpread(float rough)
{
    return rough * rough * lerp(1.0, lerp(rough, 1.0, smoothstep(0.12, 0.3, rough)), SHARP);
}
// Where a way of the mirror goes, by its share. ("one": of those that do for light and
// mirror both, which "counts" weighs by how wide the surface really spreads them.)
float3 mirrorWay(Pixel s, float2 u, bool one = false)
{
    float3 t = s.t, b = cross(s.t, s.n);
    if (s.much == 0.0) frame(s.n, t, b);
    float2 a = one ? eachWay(s, s.alpha) : clamp(mirrorSpread(s.rough) * float2(1.0 + s.much, 1.0 - s.much), REFERENCE ? 0.0025 * (1.0 - SHARP) + 1e-5 : 1e-5, 1.0);
    float3 h = facet(float3(dot(s.back, t), dot(s.back, b), s.nv), a, u);
    return reflect(-s.back, t * h.x + b * h.y + s.n * h.z);
}
// --------------------------------------------------------------------- paths
float3 skyFine(float3 d)
{
    float2 at = octEncode(normalize(float3(d.xy, max(d.z, 0.004)))) * float(FINE_N) - 0.5, f = frac(at);
    int2 base = int2(floor(at));
    float3 v = 0;
    [unroll] for (uint i = 0; i < 4; i++)
    {
        uint2 q = uint2(clamp(base + int2(i & 1u, i >> 1), 0, int(FINE_N) - 1));
        v += unpackHalf4(world.Load2(OFF_FINE + (q.y * FINE_N + q.x) * 8u)).rgb * (((i & 1u) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y));
    }
    return d.z >= 0.0 ? v : v * 0.35;
}
static uint gRays, gMissed;
static bool gDark = false; // the first way out of the scene counts for nothing
// ------------------------------------------------- what only the picture has
// Grass, small plants and thin things are drawn but not in the rays' scene:
// the first stretch of a ray looks for them in the picture's own depth.
static float3 gX, gY, gZ;
void axes(Camera c)
{
    float3 yz = cross(c.y, c.z), zx = cross(c.z, c.x), xy = cross(c.x, c.y);
    float det = 1.0 / dot(c.x, yz);
    gX = yz * det; gY = zx * det; gZ = xy * det;
}
// Hair in a mirror: its records have no picture and no colour. The head itself is often in
// the title's picture too (the player's nearly always is), and its hair has one there.
float3 hairColour(float3 p)
{
    if (!any(gZ != 0.0)) axes(gCam);
    float3 sum = 0.0;
    float n = 0.0, c = dot(p, gZ);
    uint slot = world.Load(892);
    if (c > 0.1 && slot != 0u && slot < 999999u && all(world.Load2(800) == gFull))
    {
        Texture2D<float4> t = ResourceDescriptorHeap[slot];
        [loop] for (uint i = 0; i < 6u; i++)
        {
            float2 uv = (float2(dot(p, gX), -dot(p, gY)) + (rnd2() - 0.5) * 0.3) / c * 0.5 + 0.5;
            if (any(uv <= 0.0) || any(uv >= 1.0)) continue;
            uint2 q = min(uint2(uv * float2(gFull)), gFull - 1u);
            float4 v = t[q];
            if ((uint(255.0 * v.w) & 31u) == 6u && abs(depthAt(int2(q)) - c) < 0.4) { sum += v.rgb; n += 1.0; }
        }
    }
    return n > 0.0 ? clamp(sum / n, 0.01, 0.6) : float3(0.08, 0.055, 0.04);
}
bool among(Pixel s, float3 o, float3 d, float u, out uint at)
{
    float far = plantsReach * clamp(0.06 * s.z, 0.3, 1.5);
    at = 0u;
    [loop] for (uint i = 0; i < 8u; i++)
    {
        float k = (float(i) + u) / 8.0, t = far * k * sqrt(k) + 0.004;
        float3 p = o + d * t;
        float c = dot(p, gZ);
        if (c <= 0.05) return false;
        float2 uv = float2(dot(p, gX), -dot(p, gY)) / c * 0.5 + 0.5;
        if (any(uv < 0.0) || any(uv >= 1.0)) return false;
        uint2 q = min(uint2(uv * float2(gFull)), gFull - 1u);
        float gap = c - depthAt(int2(q));
        if (gap > 0.006 + 0.0025 * s.z && gap < 0.12 + 0.25 * t + 0.004 * s.z) { at = q.y * gFull.x + q.x; return depthAt(int2(q)) > 0.0; }
    }
    return false;
}
// What such a thing sends on: of the light it had, and of the sun if it has it.
float3 plantLight(uint at, bool green)
{
    float3 e = max(unpackHalf4(world.Load2(OFF_LIGHT + at * 8u)).rgb, 0.0) / max(gCam.exposure * strength, 1e-20);
    uint4 sun = world.Load4(48);
    if (sun.w) e += asfloat(world.Load3(64)) * (0.5 * INV_PI * unpackSun(world.Load(OFF_SUN + at * 4u)).x);
    return all(isfinite(e)) ? e * (green ? float3(0.09, 0.12, 0.04) : float3(0.14, 0.14, 0.14)) : 0.0;
}
// How much of the light all around gets to a pixel between blades and leaves,
// by the title's own measure and its own rule: a cone narrowed by a power of
// how open the place is. "wide" is that openness.
float opened(int2 id, float3 n, out float wide, out float3 way)
{
    static const int2 beside[5] = { int2(0, 0), int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
    float sum = 0.0, total = 0.0;
    way = 0.0;
    [unroll] for (uint i = 0; i < 5u; i++)
    {
        int2 q = clamp(id + beside[i], 0, int2(gFull) - 1);
        uint v = world.Load(OFF_FG + (uint(q.y) * gFull.x + uint(q.x)) * 16u + 12u);
        float3 c = float3(v & 255u, (v >> 8) & 255u, (v >> 16) & 255u) / 127.5 - 1.0;
        float w = i == 0u ? 1.0 : dot(c, n) > 0.0 ? 0.8 : 0.0;
        sum += length(c) * w; total += w; way += c * w;
    }
    wide = saturate(sum / total);
    way = dot(way, way) > 1e-6 ? normalize(way) : n;
    float2 rule = asfloat(uint2(world.Load(1008), world.Load(1020)));
    if (!(rule.x > 0.5 && rule.x < 8.0 && rule.y > 0.0 && rule.y <= 1.0)) rule = float2(3.0, 0.97);
    float c = rule.y * (1.0 - pow(wide, rule.x));
    return 1.0 - c * c;
}
// How much of what a surface mirrors gets out of a narrow place: the title's
// two rules, one in its gather, by the way the surface faces, and one in its
// final shading, by how much of the mirror's own cone is in the open one.
float veil(Pixel s, float3 way, float wide)
{
    float2 rule = asfloat(world.Load2(1012)); // far, near
    float fade = tanh(min(0.02 * s.z, 10.0)), power = max(rule.y, rule.x * fade * fade);
    if (!(power >= 0.0 && power < 16.0)) power = 1.0;
    float left = pow(max(saturate(1.1764705 * wide * dot(way, s.n)), 1e-3), power);
    float a = max(s.rough, 0.1), gap = abs(a - wide) * PI;
    float3 r = 2.0 * s.nv * s.n - s.back;
    float t = dot(normalize(lerp(way, s.n, wide)), r) / max(wide, 1e-4);
    float angle = (-0.698131 * t * t - 0.872664) * t + 1.5707964;
    return left * saturate(1.0 - (angle - gap) / max(PI * (a + wide) - gap, 1e-4));
}
// What shines on a place the picture shows was found for the last frame, with
// all its bounces: below 0 where it does not show it. The lamps the title
// lights the picture with itself are not in it.
float3 shown(Hit h)
{
    float c = dot(h.position, gZ);
    if (c <= 0.1) return -1.0;
    float2 uv = float2(dot(h.position, gX), -dot(h.position, gY)) / c * 0.5 + 0.5;
    if (any(uv <= 0.0) || any(uv >= 1.0)) return -1.0;
    // One of the pixels around, each time another: no blotch stays.
    int2 q = int2(uv * float2(gFull) + (rnd2() - 0.5) * 3.0);
    if (any(q < 0) || any(q >= int2(gFull))) return -1.0;
    uint at = uint(q.y) * gFull.x + uint(q.x);
    uint2 g = world.Load2(OFF_FG + at * 16u);
    if (abs(asfloat(g.x) - c) > 0.02 + 0.012 * c) return -1.0;
    float3 n = unpackNormal(g.y);
    if (dot(n, h.normal) < 0.75) return -1.0;
    float4 v = unpackHalf4(world.Load2(OFF_LIGHT + at * 8u));
    if (v.w > 0.5 || !all(isfinite(v.rgb))) return -1.0; // people: see "skin"
    float3 e = max(v.rgb, 0.0) / max(gCam.exposure * strength, 1e-20);
    uint4 sun = world.Load4(48);
    float s = dot(n, asfloat(sun.xyz));
    if (sun.w && s > 0.0)
        e += asfloat(world.Load3(64)) * (s * INV_PI * unpackSun(world.Load(OFF_SUN + at * 4u)).x * cloudAt(h.position + gCam.position - asfloat(world.Load3(80))));
    return e;
}
// What the varnish of a painted thing, or its metal, shows to whoever looks at
// it in a mirror: the sky or what stands there, and the sun. Without it cars in
// windows looked like clay.
float3 varnish(Hit h, float3 d, float3 a, float2 finish)
{
    float nv = saturate(-dot(h.normal, d)), rough = saturate(finish.y), alpha = max(rough * rough, 0.02);
    float3 f = lerp(0.04, a, saturate(finish.x));
    f += (max(1.0 - rough, f) - f) * pow(1.0 - nv, 5.0);
    // Polished paint is a mirror; what is dull sends each way its own share, as a facet of it lies.
    float3 t, k;
    frame(h.normal, t, k);
    float3 lean_ = facet(float3(-dot(d, t), -dot(d, k), max(nv, 0.02)), mirrorSpread(rough).xx, rnd2());
    float3 o = h.position + h.normal * 0.012, r = reflect(d, t * lean_.x + k * lean_.y + h.normal * lean_.z), light = 0.0;
    uint4 sun = world.Load4(48);
    float3 l = asfloat(sun.xyz), m = normalize(l - d);
    float nl = dot(h.normal, l);
    if (sun.w && nl > 0.0)
    {
        float nh = saturate(dot(h.normal, m)), lh = saturate(dot(l, m)), a2 = alpha * alpha, e = nh * nh * (a2 - 1.0) + 1.0;
        float g = min(a2 * INV_PI * nl / max(e * e * 4.0 * lh * lh, 1e-6), 8.0);
        if (g > 0.02 && clear(o, l, sunReach))
            light += f * g * asfloat(world.Load3(64)) * cloudAt(h.position + gCam.position - asfloat(world.Load3(80)));
    }
    if (dot(r, h.normal) <= 0.0) return light;
    gRays++;
    Hit q = beyond(o, r, 0.0, reach);
    if (q.kind == 0u) return light + f * (rough < 0.35 ? skyFine(r) : skyLight(r));
    uint what, level;
    float foot = 0.01 + (0.05 + 0.5 * alpha) * q.t, size = cellSize(length(q.position), level);
    float3 b = albedo(q, foot, what);
    light += f * glow(q, r, foot);
    Lit c = lightOn(q.position, q.normal, size, level);
    if (c.known) light += f * b * INV_PI * c.all;
    return light;
}
// What water shows to whoever looks at it in a mirror: the sky and what stands around it, off its
// waves; the ground where it is shallow; its own colour where it is deep. "there": it was met. If
// not it is the sea beyond all that the rays' scene holds, and only the sky is over it.
#ifndef SEA_SLOPE
#define SEA_SLOPE 0.11 // how steep its waves are
#endif
#define SEA_TAKES (float3(0.50, 0.07, 0.08) + 0.40) // as "under" has it (glass.hlsl)
#ifndef SEA_OWN
#define SEA_OWN float3(0.03, 0.09, 0.11) // what the deep sends back of the light that falls on it
#endif
bool ofWater(uint record) { return isWater(recordWord(record, 0)); }
float3 sea(float3 p, float3 d, float t, bool there)
{
    uint4 sun = world.Load4(48);
    float3 up = float3(0.0, 0.0, 1.0), l = asfloat(sun.xyz), day = 0.0;
    if (sun.w && l.z > 0.0) day = asfloat(world.Load3(64)) * cloudAt(p + gCam.position - asfloat(world.Load3(80)));
    float2 u = rnd2();
    float lean = SEA_SLOPE * sqrt(-log(max(1.0 - u.x, 1e-4)));
    float3 n = normalize(float3(lean * cos(2.0 * PI * u.y), lean * sin(2.0 * PI * u.y), 1.0)), r = reflect(d, n);
    r = normalize(float3(r.xy, max(abs(r.z), 0.01)));
    float k = 1.0 - saturate(max(-dot(d, n), 0.0)), f = 0.02 + 0.98 * k * k * k * k * k;
    uint what, level;
    Lit c = (Lit)0;
    if (there)
    {
        float size = cellSize(length(p), level);
        c = lightOn(p, up, size, level);
    }
    // The sun's glitter, as wide as the waves are steep. One ray says whether the sun gets there, for
    // that and for what the cell does not know yet: a pool under a roof flashed as it came in sight.
    float g = 0.0;
    if (any(day > 0.0))
    {
        float3 h = normalize(l - d);
        float a2 = SEA_SLOPE * SEA_SLOPE, e = h.z * h.z * (a2 - 1.0) + 1.0, m = 1.0 - saturate(dot(l, h));
        g = min(a2 * INV_PI / (e * e) * 0.25 / max(-d.z, 0.05) * (0.02 + 0.98 * m * m * m * m * m), 8.0);
        if (there && (g > 0.01 || !c.known) && !clear(p + up * 0.02, l, sunReach)) day = 0.0;
    }
    // Two ways: what it mirrors, and (from the water itself: some lies thin) the ground below.
    float3 above = 0.0, own = SEA_OWN;
    bool open_ = true;
    [loop] for (uint i = 0; i < 2u && there && (i == 0u || t < 800.0); i++)
    {
        bool down = i != 0u;
        float3 way = down ? refract(d, up, 0.75) : r;
        gRays++;
        Hit q = beyond(down ? p : p + up * 0.02, way, down ? 0.002 : 0.003, down ? 12.0 : min(reach, 600.0));
        if (!q.kind) continue;
        float foot = down ? 0.05 + 0.002 * t : 0.01 + 0.15 * q.t;
        float3 b = albedo(q, foot, what);
        if (down)
        {
            float3 left = exp(-SEA_TAKES * (2.0 * q.t));
            own = own * (1.0 - left) + left * b;
            continue;
        }
        open_ = false;
        above = glow(q, r, foot);
        float size = cellSize(length(q.position), level);
        Lit e = lightOn(q.position, q.normal, size, level);
        if (e.known) above += b * INV_PI * e.all;
    }
    if (open_) above = skyFine(r);
    if (g > 0.01) above += day * (g / max(f, 0.02));
    // All the light that falls on it.
    float3 falls = c.all;
    if (!c.known) falls = day * max(l.z, 0.0) + (open_ ? 0.5 * PI * (skyLight(up) + skyLight(normalize(float3(-l.xy, 0.5)))) : 0.0);
    return f * above + (1.0 - f) * own * INV_PI * falls;
}
// What the place a way has met gives by itself: its glow, and all the light the
// cache has there (true: the way ends). "spread" is how wide the ray is a metre
// away; "behind" what the sun adds through a leaf if nothing hides it from it.
// Light that has bounced twice needs no such care ("gCoarse"): neither what a
// cell gets nor what a way finds after its first place.
// ("goOn" is never at the first place of a way: it needs none of that.)
static bool gCoarse = false;
#ifdef GOING
#define FIRST(b) false
#else
#define FIRST(b) ((b) == 0u)
#endif
bool meet(Hit h, float3 d, uint b, float spread, inout float3 through, inout float3 light, out float3 behind)
{
    uint what, level;
    float foot = (FIRST(b) && spread < 0.1 ? 0.0015 : 0.004) + (FIRST(b) ? spread : 0.15) * h.t, size = cellSize(length(h.position), level);
    float3 a = albedo(h, foot, what), came = through;
    bool painted_ = gVarnish && FIRST(b) && spread < 0.1;
    float2 finish = gFinish;
    gRooms = FIRST(b) ? saturate((0.12 - spread) / 0.03) : 0.0;
    light += through * glow(h, d, foot);
    // A wide way that went farther than a cell is large takes all the light
    // the cache has there. In corners, and where a mirror shows more than
    // the cells do, it looks itself for the sun and the lamps and goes on.
    bool wide = !FIRST(b) || spread >= 0.1, all_ = USE_CACHE && (gCoarse || (wide ? h.t > size * (1.0 + rnd()) : foot > size));
    // (What a lit figure sends out itself is in no cell: "throughFigure", as the way goes on.)
    if (!wide && all_ && besideFigure(h.position)) all_ = false;
    // Leaves with the sun behind them glow: it comes through, yellower.
    behind = 0.0;
    if (gCut && a.g > 1.2 * a.b && a.g > 0.75 * a.r)
    {
        uint4 sun = world.Load4(48);
        float back = -dot(h.normal, asfloat(sun.xyz));
        if (sun.w && back > 0.0)
            behind = through * a * float3(0.9, 1.0, 0.5) * asfloat(world.Load3(64)) * (back * INV_PI * cloudAt(h.position + gCam.position - asfloat(world.Load3(80))));
    }
    through *= painted_ ? a * (1.0 - saturate(finish.x)) : a;
    if (painted_) light += came * varnish(h, d, a, finish);
    if (!all_) return false;
    Lit l = lightOn(h.position, h.normal, size, level);
    if (l.known) light += through * INV_PI * l.all;
    return l.known;
}
// From a place the cache does not know: the sun and the lamps on it, and where
// the way goes from there (false: nowhere).
// From how much on a mirror is soft: the noise of single ways is evened in it, but not that of
// the cells, that go up and down each on its own. On a floor near a wall its foot came and went
// in patches as large as they are. ("goOn" sets it lower; panes and water are as they were.)
#define SOFT_MIRROR 0.02
#define FIGURE_THIN 0.5 // ("throughFigure")
float throughOf(float thin);
static float gSoft = 0.1;
#ifdef WATER
static float3 gLitThere = 0.0; // what the sun and the lamps add at a way's first place ("glassMix")
#endif
bool onward(Hit h, uint b, float spread, inout float3 through, inout float3 light, out float3 o, out float3 d)
{
    o = h.position + h.normal * 0.012; d = h.normal;
    if (USE_PICTURE && (b > 0u || spread >= gSoft))
    {
        float3 e = shown(h);
        if (e.x >= 0.0)
        {
            light += through * (e + (gKept ? INV_PI * direct<1>(h.position, h.normal, h.normal, 1u, min(0.04 * h.t * h.t, 1.0), true) : 0.0));
            return false;
        }
    }
    // A path that ends right beside a lamp is a rare bright dot: it counts as
    // far from it as the path is wide.
    float close = REFERENCE ? 0.0 : (b == 0u ? 0.08 : 0.2) * h.t;
    // What a mirror shows is looked at closely: two lamps each time, and what
    // bounces there as the cache has it, not one way's luck.
    bool shown_ = USE_CACHE && b == 0u && spread < gSoft;
    gWorth = REFERENCE ? 0.0 : lum(through) * INV_PI * gCam.exposure / gLevel;
    gPlain = b == 0u && spread < 0.1;
#ifdef WATER
    float3 without = light;
#endif
    light += through * INV_PI * direct<2>(h.position, h.normal, h.normal, shown_ ? 2u : 1u, min(close * close, 1.0), false);
    if (gPlain)
    {
        float3 skin, e = drawnLight(h.position, h.normal, skin);
        light += through * INV_PI * (e + skin * throughOf(FIGURE_THIN)); // (as "throughFigure")
    }
#ifdef WATER
    if (b == 0u) gLitThere = light - without;
#endif
    gWorth = 0.0; gPlain = false;
    if (b + 1u >= bounces) return false;
    if (shown_)
    {
        uint level;
        float size = cellSize(length(h.position), level);
        Lit l = lightOn(h.position, h.normal, size, level);
        // A cell alone is worth a few rays: those around know as much.
        float3 t_, k_, all_ = l.rest; float n_ = l.known ? 1.0 : 0.0;
        frame(h.normal, t_, k_);
        [unroll] for (uint i = 0u; i < 4u; i++)
        {
            float2 u = (rnd2() - 0.5) * 3.0 * size;
            Lit q = cellLight(cellAt(h.position + gCam.position + t_ * u.x + k_ * u.y, h.normal, size, level, false));
            if (q.known) { all_ += q.rest; n_ += 1.0; }
        }
        if (n_ > 0.0) { light += through * INV_PI * all_ / n_; return false; }
    }
    // Dark surfaces send little on: fewer paths go on from them, each for more.
    // Slightly tighter unbiased Russian Roulette on tail bounces (b >= 1) trims
    // low-contribution secondary rays while preserving full energy via through /= keep.
    float peak = max(through.x, max(through.y, through.z));
    float keep = REFERENCE ? 1.0 : clamp(peak * (b == 0u ? 2.0 : 1.15), 0.05, b == 0u ? 0.95 : 0.85);
    if (rnd() >= keep) return false;
    through /= keep;
    d = cosineSample(h.normal, rnd2());
    return true;
}
// What the lamp inside of a large lit figure ("figureAround") sends out through its skin: the title
// lights it so where the picture shows it, and in the water it was black. A ray does not know how
// thin a skin is: the bears' own.
float3 throughFigure(Hit h)
{
    float3 e = 0.0;
    [loop] for (uint k = 0; k < gFigures; k++)
    {
        float3 l; float dist;
        uint i = world.Load(figureAt(k));
        if (i < world.Load(OFF_FAR + 4u) && (world.Load(OFF_LAMP + i * LAMP_SIZE + 76u) & 1u)) continue; // (those of vehicles)
        float3 v = lampLight(i, h.position, -h.normal, l, dist);
        if (dist < FIGURE_WIDE && any(v > 0.0) && all(isfinite(v)) && onFigure(h.position + l * dist, -l, dist)) e += v;
    }
    return e * (throughOf(FIGURE_THIN) * INV_PI);
}
// The light that comes to "o" from "d": what is there, what shines on it, and
// on from there; or, if "met", the light a way still finds from "h" on. "face"
// is which way the place faces that it comes from.
float3 lead(Hit h, bool met, float3 through, float3 o, float3 d, float start, float spread, out float away, out float3 face)
{
    float3 light = 0.0;
    away = 10000.0; face = -d;
    gCoarse = false;
    float sole = 0.0;
    [loop] for (uint b = 0; b < bounces; b++)
    {
        bool shows = met || FIRST(b), ends = false;
        if (!met)
        {
            gRays++;
            gMirror = FIRST(b) && spread < 0.1;
            uint lift;
            h = fromFloor(o, d, 0.0, start, reach, sole, lift);
            gMirror = false;
#ifdef SHOWS_SEA
            bool mirrors = gSea;
            gSea = false; // (only what it shows itself ends at water)
            if (FIRST(b) && mirrors && (h.kind ? ofWater(h.record) : d.z < 0.0))
            {
                if (h.kind) { away = h.t; face = h.normal; }
                light += through * sea(h.kind ? h.position : o + d * reach, d, h.t, h.kind != 0u);
                break;
            }
#endif
            if (h.kind == 0u)
            {
                if (!FIRST(b) || !gDark) light += through * (FIRST(b) && spread < 0.1 ? skyFine(d) : skyLight(d));
                if (FIRST(b)) gMissed++;
                break;
            }
            if (FIRST(b)) { away = h.t; face = h.normal; if (spread < 0.1) h.normal = rounded(h, d); }
            float3 behind;
            ends = meet(h, d, b, spread, through, light, behind);
            if (any(behind > 0.0) && clear(h.position - h.normal * 0.012, asfloat(world.Load3(48)), sunReach)) light += behind;
        }
        if (shows && gFigures) light += through * throughFigure(h);
        if (ends) break;
        met = false;
        if (!onward(h, b, spread, through, light, o, d)) break;
        gCoarse = !REFERENCE;
        // (From 12 mm off what was met. With 3 more of them left out, a way down from the foot of a
        // thing went past the floor it stands on, and the sky or the room below shone in.)
        start = 0.0;
        sole = -0.012 * h.normal.z; // (it is above the floor itself, but a face that looks down puts the start lower)
    }
    return light;
}
float3 follow(float3 o, float3 d, float start, float spread, out float away, out float3 face)
{
    return lead((Hit)0, false, 1.0, o, d, start, spread, away, face);
}

// ----------------------------------------------------------- the light cache
// Which of the cells get new light in this frame: new ones, and of all that
// were asked for lately each in its turn, as many as the frame has rays for.
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void cellsFind(uint cell : SV_DispatchThreadID)
{
    gTick = world.Load(0);
    bool used = cell < CELLS && world.Load(OFF_KEY + cell * 4u) != 0u && gTick - world.Load(OFF_ASKED + cell * 4u) <= 2u, lit = false;
    if (used)
    {
        float often = min(float(BUDGET) / max(float(world.Load(OFF_CACHE + 12u)), 1.0), 1.0);
        lit = f16tof32(world.Load(OFF_LIT + cell * 32u + 12u)) < CELL_SURE // a young one
            || frac(float(hash32(cell) >> 8) / 16777216.0 + float(gTick & 4095u) * often) < often;
    }
    // A wave counts its own and takes room in the list for all of them at once.
    uint many = WaveActiveCountBits(used), n = WaveActiveCountBits(lit), at = WavePrefixCountBits(lit), first = 0u, unused;
    if (many && WaveIsFirstLane()) { world.InterlockedAdd(OFF_CACHE + 4u, many, unused); if (n) world.InterlockedAdd(OFF_CACHE, n, first); }
    at += WaveReadLaneFirst(first);
    if (lit && at < TODO_MAX) world.Store(OFF_TODO + at * 4u, cell);
}
// --------------------------------------------------------------------- lamps
// What of a tube a surface mirrors, as the title has it: the place along it that is nearest to the
// mirrored ray ("spot", from the surface), a rough surface's bent to the nearest place of all; and
// which way the tube's own width goes from there. "near2": how far that nearest place is, squared.
float3 alongTube(uint i, Pixel s, float3 r, float alpha, out float3 off, out float near2)
{
    float3 axis = lampB(i).xyz, v = lampA(i).xyz - s.p;
    float half_ = 0.5 * f16tof32(lampC(i).x >> 16);
    float3 near = v + axis * clamp(-dot(v, axis), -half_, half_);
    near2 = dot(near, near);
    r = lerp(r, near * rsqrt(max(near2, 1e-8)), alpha * alpha);
    float b = dot(axis, r), at = (b * dot(r, v) - dot(axis, v)) / max(1.0 - b * b, 1e-4);
    float3 spot = v + axis * clamp(at, -half_, half_);
    off = dot(spot, r) * r - spot;
    return spot;
}
// The lamp's highlight without its colour and the mirror's share. A lamp has a
// size: its nearest place to the mirrored ray counts, spread as wide as it is.
// (Of a tube with how far that place is and how much the surface faces it, in place of
// its nearest one's: metal beside a long tube showed one spot of light at its middle.)
float shine(uint i, Pixel s, float3 r)
{
    float3 v = lampA(i).xyz - s.p, off;
    float size = lampR(i).x, near2 = 0.0;
    bool tube = lampC(i).y == 2u;
    if (tube) v = alongTube(i, s, r, s.alpha, off, near2);
    else off = dot(v, r) * r - v;
    v += off * saturate(size * rsqrt(max(dot(off, off), 1e-8)));
    float away = rsqrt(max(dot(v, v), 1e-6));
    float3 l = v * away, h = normalize(l + s.back);
    float nl = max(saturate(dot(s.n, l)), 1e-3);
    // Some lamps are made to shine softer on everything.
    float more = float((lampMore(i) >> 16) & 255u) / 255.0, alpha = s.alpha;
    if (more > 0.0) { alpha = lerp(s.rough, 1.0, more); alpha = max(alpha * alpha, 0.0025); }
    float a2 = alpha * alpha, soft = f16tof32(lampMore(i)) * away, e = (0.001 + saturate(dot(s.back, h))) * a2;
    e /= max(0.25 * soft * (3.0 * alpha + soft) + e, 1e-12);
    float away_ = stretch(s, alpha, l), slant = s.slant;
    if (more > 0.0) slant = stretch(s, alpha, s.back);
    float all_ = facets(s, alpha, h) * e * 0.5 / max(nl * slant + s.nv * away_, 1e-6) * lampR(i).y;
    return tube ? all_ * saturate(dot(s.n, l)) * (near2 + 1e-4) / (dot(v, v) + 1e-4) : all_;
}
// What the lamp's picture of itself makes of its highlight, and of its light.
float3 inside(uint i, Pixel s, float3 r, float3 l, out float3 soft)
{
    uint4 w = world.Load4(OFF_CLIP + i * 256u + 192u);
    soft = 1.0;
    if (w.x == 0u) return 1.0;
    uint a = OFF_LAMP + i * LAMP_SIZE, type = lampC(i).y, slot = min(w.x, 606782u);
    if (NO_VIEW(slot)) return 1.0; // (no picture of its own: nothing is cut away)
    float3 axis = lampB(i).xyz, side = asfloat(world.Load3(a + 80u)), across = cross(axis, side);
    float size = max(lampR(i).x, 1e-3), sizes = float((w.y >> 8) & 15u), more = float((lampMore(i) >> 16) & 255u) / 255.0;
    float3 v = lampA(i).xyz - s.p, off = dot(v, r) * r - v, t, u;
    off *= min(1.0, (type == 3u ? 2.0 : 1.0) * size * rsqrt(max(dot(off, off), 1e-10)));
    float blur = sizes * lerp(s.rough, 1.0, more);
    if (type == 0u || type == 2u)
    {
        TextureCube<float4> round_ = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        float3 k = -normalize(off - r * sqrt(max(size * size - dot(off, off), 1e-8)));
        if (type == 2u)
        {
            // Of a tube, seen from its middle.
            float near2, rough_ = lerp(s.rough, 1.0, more);
            float3 spot = alongTube(i, s, r, rough_ * rough_, off, near2);
            float3 to = spot + off * saturate(size * rsqrt(max(dot(off, off), 1e-8))) * (1.0 - rough_);
            to *= rsqrt(max(dot(to, to), 1e-8));
            float m = dot(to, spot);
            k = v - to * (m - sqrt(max(m * m + size * size - dot(spot, spot), 0.0)));
            k *= rsqrt(max(dot(k, k), 1e-8));
        }
        t = round_.SampleLevel(wrapLinear, float3(dot(across, k), -dot(side, k), dot(axis, k)), blur).rgb;
        u = round_.SampleLevel(wrapLinear, float3(dot(across, l), -dot(side, l), dot(axis, l)), max(sizes - 1.0, 0.0)).rgb;
    }
    else
    {
        Texture2D<float4> flat_ = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        float2 middle = float2(f16tof32(w.w & 65535u), f16tof32(w.w >> 16));
        float2 at = middle + float2(dot(off, side) * f16tof32(w.z & 65535u), -dot(off, across) * f16tof32(w.z >> 16));
        t = flat_.SampleLevel(wrapLinear, saturate(at), blur).rgb;
        u = flat_.SampleLevel(wrapLinear, saturate(middle), max(sizes - 1.0, 0.0)).rgb;
    }
    if (all(isfinite(u))) soft = lerp(1.0, max(u, 0.0), float(w.y & 255u) / 255.0);
    return all(isfinite(t)) ? clamp(t, 0.0, 100.0) : 1.0;
}
groupshared uint gsList[MAX_LAMPS], gsListed, gsZlo, gsZhi;
// How much a lamp counts at a place, unseen what stands between: the lamps are
// chosen by it.
float weigh(uint i, Pixel s, float3 r, bool two, Pixel c, float3 rc)
{
    if (lampBarred(i)) return 0.0;
    // (First whether it reaches this place: nothing more is read of one that does not.)
    // Of a tube the highlight does not go by how much its nearest place is faced: it can shine on
    // what looks away from that. (Not one that lies all behind the surface.)
    float leans, w = guessed(i, s.p, s.n, leans);
    if (w <= 0.0) return 0.0;
    if (leans <= 0.0 && !two && dot(lampA(i).xyz - s.p, s.n) + abs(dot(lampB(i).xyz, s.n)) * 0.5 * f16tof32(lampC(i).x >> 16) <= 0.0) return 0.0;
    uint clip_ = lampClip(i);
    if (clip_ & (s.person ? 512u : 1024u)) return 0.0;
    w *= clipped(i, s.p, clip_);
    if (w <= 0.0) return 0.0;
    return w * (leans * INV_PI + 0.3 * min(two ? max(shine(i, s, r), shine(i, c, rc)) : shine(i, s, r), 1000.0));
}
// What the last frames know of the lamps around this tile (OFF_SEEN): the light of
// those that are seen for sure is worked out as it is, without chance, and the rays
// go where it is not known. Whatever is known, right or wrong, only changes how
// much noise is left: each ray corrects what was taken for granted.
#define SEEN_LEAST 0.12
#define NO_LAMP 1023u
groupshared uint2 gsRec[SEEN_N];
groupshared uint gsRecAt[SEEN_N]; // which of our lamps
float seenMean(uint2 e) { return float((e.x >> 10) & 2047u) / 2047.0; }
float seenLow(uint2 e) { return float(e.x >> 21) / 2047.0; }
float seenSure(uint2 e) { return smoothstep(0.85, 0.97, seenLow(e)) * saturate((float(e.y & 255u) - 12.0) / 24.0); }
// How often a ray has to ask for it.
float seenNeed(uint2 e)
{
    float v = seenMean(e), c = seenSure(e);
    return lerp(1.0, max(sqrt(v * (1.0 - c) * (1.0 - c) + (1.0 - v) * c * c), SEEN_LEAST), saturate(float(e.y & 255u) / 24.0));
}
uint recordOf(uint i)
{
    uint at = SEEN_N;
    [unroll] for (uint k = 0; k < SEEN_N; k++) if (gsRecAt[k] == i) at = k;
    return at;
}
// Which way the end of a way faces, in 2 x 8 bits.
uint packEnd(float3 n) { uint v = packNormal(n); return ((v >> 8) & 255u) | ((v >> 16) & 65280u); }
float3 endFace(uint v) { return unpackNormal((v & 255u) << 8 | 128u | (v & 65280u) << 16 | 0x800000u); }
// How much wider or narrower a place looks from here than from where it was
// found; 0: too different to be taken over.
float bent(float3 way, float far, float3 to, float r2, float3 face)
{
    float there = -dot(way, face), here = -dot(to, face) * rsqrt(max(r2, 1e-10));
    if (!(here > 0.02)) return 0.0;
    float k = far * far / max(r2, 1e-10) * here / max(there, 0.02);
    return k > 0.33 && k < 3.0 ? k : 0.0;
}
// The way this place found light along in the last frames (ReSTIR), or failing
// that one like it close by: the sun on a wall that one ray in many finds is
// not lost again. "stands": for how much of all ways it does, seen from here.
// The Jacobian of the two places it is seen from is in it.
bool recallPath(Pixel s, out float3 way, out float far, out float3 face, out float3 came, out float stands, out float age)
{
    way = s.n; face = -s.n; far = 0.0; came = 0.0; stands = 0.0; age = 0.0;
    uint side = (gTick & 1u) ^ 1u;
    if (world.Load(OFF_SLOT + 4104u + 4u * side) + 1u != gTick) return false;
    Camera old = camera(side);
    float3 moved = old.position - gCam.position, p = s.p - moved;
    axes(old);
    float c = dot(p, gZ);
    float2 at = float2(dot(p, gX), -dot(p, gY)) / max(c, 1e-4) * 0.5 + 0.5;
    axes(gCam);
    if (!(c > 0.05) || !(old.exposure > 0.0) || any(at < 0.0) || any(at >= 1.0)) return false;
    [loop] for (uint k = 0; k < 4u; k++)
    {
        // First a pixel beside, each time another: the same choice kept on the
        // same pixel for long would look like a stain.
        int2 q = int2(floor(at * float2(gFull)));
        if (k != 1u) q += int2(round((float2(rnd(), rnd()) - 0.5) * (k == 0u ? 2.9 : 8.0 * float(k))));
        if (any(q < 0) || any(q >= int2(gFull))) continue;
        uint which = uint(q.y) * gFull.x + uint(q.x);
        uint4 v = world.Load4(pathAt(which, side));
        uint many = v.w >> 26;
        float z = f16tof32(v.w & 65535u);
        if (many == 0u || abs(z - c) > 0.02 + 0.03 * c) continue;
        uint a = (v.w >> 16) & 31u, b = (v.w >> 21) & 31u;
        if (dot(unpackNormal((a << 11) | 1024u | (((b << 11) | 1024u) << 16)), s.n) < 0.85) continue;
        float2 uv = (float2(q) + 0.5) / float2(gFull);
        float3 from = (old.x * (uv.x * 2.0 - 1.0) + old.y * (1.0 - 2.0 * uv.y) + old.z) * z + moved;
        // As far away and facing about the same is 17 cm of depth at 5 m: the wall a hand behind a shoe, a coat on a rail or a
        // lamp's shade took their way and their light as the camera uncovered it, and shade trailed behind them until the
        // view stood still. So in the face's own plane too, as the ways lent by those beside are asked ("shared", stages.hlsl).
        if (FIX(FIX_RECALL) && abs(dot(from - s.p, s.n)) > 0.01 + 0.006 * s.z) continue;
        age = float(k > 1u ? min(many, 2u) : many);
        stands = f16tof32(v.z >> 16);
        if (!(stands > 0.0)) { stands = 0.0; return true; }
        way = unpackNormal(v.x);
        far = f16tof32(v.z & 65535u);
        came = unpack9(v.y) / old.exposure;
        if (far > 5000.0) return true; // the sky: as far from everywhere
        // From this place to where that way ended.
        float3 to = from + way * far - s.p;
        face = endFace(world.Load(endAt(which, side)));
        float r2 = dot(to, to), ratio = bent(way, far, to, r2, face);
        if (!(ratio > 0.0) || (k != 1u && far < 4.0 * distance(from, s.p))) { stands = 0.0; age = 0.0; continue; }
        way = to * rsqrt(r2); far = sqrt(r2); stands *= ratio;
        return true;
    }
    stands = 0.0; age = 0.0;
    return false;
}

// ------------------------------------------------------------ every pixel's
groupshared bool gsLeaf[9]; // whether this tile or one beside it has leaves
groupshared bool gsPlant[9]; // the same by what its matter says, for the shade among plants
groupshared uint gsMirrored, gsPeople; // what people of the tile mirror, all together; how many
void leaves(uint2 group, uint lane)
{
    if (lane >= 9u) return;
    int2 tile = int2(group) + int2(lane % 3u, lane / 3u) - 1, tiles = int2((gFull + 7u) / 8u);
    bool there = all(tile >= 0) && all(tile < tiles);
    uint at = OFF_LEAF + uint(tile.y * tiles.x + tile.x) * 4u, told = there ? world.Load(at) : 0u, low = told & 0xffffu, high = told >> 16;
    bool leaf = leafFresh(low, gTick), plant = leafFresh(high, gTick);
    gsLeaf[lane] = leaf;
    gsPlant[lane] = FIX(FIX_PLANTS) ? plant : leaf;
    // (What is old is taken out, by the tile itself: see "leafStamp".)
    uint keep = (leaf ? low : 0u) | (plant ? high : 0u) << 16;
    if (lane == 4u && keep != told) world.Store(at, keep);
}
// A tile is told to have leaves if one pixel of it lets light through, and its neighbours with it: all of their pixels were
// lit as a leaf is, from both sides and without the shade of what is small. A wall beside a curtain, a lamp's shade or clothes
// on a rail: as the camera turned, the tiles they lay in changed, and their shade with them. The title's stencil says it of
// each pixel ("gbufferFull"; not of one with a second layer, that has no leaf under it).
bool stencilled(uint4 g) { return !(g.w >> 31) && (g.z & 256u) != 0u; }
bool ownLeaf(uint4 g) { return !FIX(FIX_OWN) || stencilled(g); }
// Where the light of a pixel lies between the two passes if no way is kept.
uint looseAt(uint index) { return REFERENCE ? heldAt(index, 0u) : pathAt(index, gTick & 1u); }
struct Place
{
    Pixel s, c;       // the surface; the varnish or the water on it
    bool coat, leaf;
    float thin;       // how much light comes through from behind, but for leaves
    bool behind;      // whether the lamps behind are asked for: that, or a leaf
    bool around;      // whether a ray asks for what is all around there too
    bool spare;       // whether its own ways rest every other frame
    float green;      // how sure it is a leaf
    bool sort;        // whether it is of the two sorts of matter that leaves are in
    float both;       // leaves: one hand of lamps for both sides, and how much more the far one counts
    bool coatRay;     // whether what is on top mirrors sharply enough for a ray
    bool velvet;      // whether that is the sheen of cloth
    bool one;         // whether one way does for its light and its mirror
    bool keep;        // whether its ways are kept
};
// How much light lampshades, frosted glass and thin cloth let through ("matter"):
// for what is all around behind, and for a lamp there; and how much less then
// comes back of what shines on the front. The title's own formulas.
float thinAt(uint index)
{
    uint stuff = world.Load(stuffAt(index));
    return ((stuff >> 23) & 7u) == (gTick & 7u) ? float(stuff >> 26) / 63.0 : 0.0;
}
bool thinEnough(float thin) { return thin > 0.05; }
// Whether that is a leaf (of what "thinAt" finds thin), and how sure that is: 0 to 1. "sort":
// it is of the two sorts of matter that leaves are in.
float leafShare(uint index, out bool sort)
{
    uint stuff = world.Load(stuffAt(index)) & 0x7fffffu, sure = stuff & STUFF_LEAF;
    sort = (stuff & ~STUFF_LEAF) == 32u << 16 && sure > 0u;
    return sort ? float(sure - 1u) / float(STUFF_LEAF - 1u) : 0.0;
}
float leafShare(uint index) { bool unused; return leafShare(index, unused); }
bool leafAt(uint index) { return leafShare(index) > 0.0; }
float throughOf(float thin)
{
    float a = saturate(thin + thin), e = exp2((a * a * 0.0913707 - 0.0961797) / max(0.2 * thin, 1e-4));
    return thin > 0.0 ? 0.75 * e * (e * e + 3.0) : 0.0;
}
float frontOf(float thin) { return 1.0 - 0.6 * saturate(thin + thin); }
// Of a leaf as measured on real ones: a thin one lets through about as much light as
// it sends back, more of the green (16 parts of a hundred to 12) and little of the blue
// (Jacquemoud and Ustin, a fresh poplar leaf); a thick one less, by the title's word.
float3 leafThrough(float thin) { return throughOf(thin) / 3.0 * float3(0.6, 1.3, 0.5); }
// The same for what may be no leaf ("leafShare"). A lamp shines through that as the title has it.
// Of the light all around as much comes through what is of the leaves' sorts as through a leaf, in
// its own colour: with all of it a figure that stands before the sun was brighter than its lit
// side, but for spots where the title's picture of it is thick.
float3 lampThrough(float thin, float leaf) { return lerp(throughOf(thin).xxx, leafThrough(thin), leaf); }
float3 dayThrough(float thin, float leaf, bool sort) { return lerp((sort ? lum(leafThrough(thin)) : throughOf(thin)).xxx, leafThrough(thin), leaf); }
// "asked": how far before the surface its rays start is known already, from
// the sun's pass or from the one before.
Place place(uint2 id, uint index, uint4 g, float z, bool asked)
{
    Place o;
    Pixel s;
    s.green = 0.0; s.z = z; s.n = unpackNormal(g.y); s.p = viewRay(id) * z; s.back = -normalize(s.p);
    s.g = plane(int2(id), s.p, z, s.n);
    s.rough = roughnessAt(id, float(g.z & 127u) / 127.0);
    // Normal maps lean surfaces away from the eye: never quite.
    s.nv = dot(s.n, s.back);
    if (s.nv < 0.02) { s.n = normalize(s.n + s.back * (0.02 - s.nv)); s.nv = max(dot(s.n, s.back), 0.02); }
    uint kept = world.Load(OFF_SUN + index * 4u);
    Outer outer;
    if (!unpackOuter(kept, outer) || !asked)
    {
        gHere = id;
        outer = outside(s.p, s.g, s.back, z);
        world.Store(OFF_SUN + index * 4u, (kept & 65535u) | packOuter(outer));
    }
    s.person = outer.person;
    s.from = startOf(outer, s.p, s.g, s.back, z);
    o.leaf = false; o.sort = false;
    [unroll] for (uint i = 0; i < 9u; i++) o.leaf = o.leaf || gsLeaf[i];
    o.leaf = o.leaf && !s.person && ownLeaf(g);
    gIndoor = FIX(FIX_INDOOR) && stencilled(g);
    // How much this place is among plants, evenly from tile to tile.
    float2 inTile = (float2(id & 7u) + 0.5) / 8.0 - 0.5;
    int2 step_ = int2(inTile.x < 0.0 ? -1 : 1, inTile.y < 0.0 ? -1 : 1);
    inTile = abs(inTile);
    // (Its matter tells a leaf by the colour, and indoors a dark bag, clothes and brown wood have that too: none of it there.)
    s.green = s.person || (FIX(FIX_PLANTS) && stencilled(g)) ? 0.0 : lerp(lerp(gsPlant[4], gsPlant[uint(4 + step_.x)], inTile.x),
        lerp(gsPlant[uint(4 + 3 * step_.y)], gsPlant[uint(4 + 3 * step_.y + step_.x)], inTile.x), inTile.y);
    // Car paint and wet things: "s" is what lies under, "c" what is on it, which
    // the title takes for the first mirror.
    o.coat = (g.w >> 31) != 0u && (mode & 4u) && !s.person;
    if (o.coat) s.rough = float(g.z & 127u) / 127.0;
    s.alpha = max(s.rough * s.rough, 0.0025);
    s.t = 0.0; s.much = 0.0;
    uint stuff = world.Load(stuffAt(index));
    if (((stuff >> 23) & 7u) != (gTick & 7u) || !(stuff >> 16)) stuff = 32u << 16;
    float much = (float((stuff >> 16) & 63u) - 32.0) / 32.0;
    if (much != 0.0)
    {
        float3 along = octDecode(float2(stuff & 255u, (stuff >> 8) & 255u) / 255.0);
        along -= s.n * dot(along, s.n);
        if (dot(along, along) > 0.05)
        {
            s.t = normalize(along); s.much = much;
        }
    }
    s.slant = stretch(s, s.alpha, s.back);
    s.even = s.person || o.leaf ? 0.0 : spreads(s.alpha, s.nv);
    o.velvet = o.coat && (stuff & STUFF_VELVET);
    Pixel c = s;
    if (o.coat)
    {
        c.n = oct24(g.z >> 8);
        c.rough = float((g.w >> 24) & 127u) / 127.0;
        c.alpha = max(c.rough * c.rough, 0.0025);
        c.nv = dot(c.n, c.back);
        if (c.nv < 0.02) { c.n = normalize(c.n + c.back * (0.02 - c.nv)); c.nv = max(dot(c.n, c.back), 0.02); }
        c.t = 0.0; c.much = 0.0;
        c.slant = stretch(c, c.alpha, c.back);
        o.leaf = false;
    }
    o.coatRay = o.coat && c.rough < 0.55 && !o.velvet; // a dull one mirrors nearly all around: the light there does for it
    o.thin = s.person || o.leaf || o.coatRay ? 0.0 : thinAt(index);
    if (!thinEnough(o.thin)) o.thin = 0.0;
    o.behind = o.leaf || o.thin > 0.0;
    // A tree fills the picture with thousands of leaves. From some way off as much
    // light lies on one side of them as on the other: no ray is sent for that.
    o.green = o.thin > 0.0 ? leafShare(index, o.sort) : 0.0;
    bool leafy = o.green > 0.0;
    o.around = o.behind && !(leafy && z > 20.0 + float(hash32(index) >> 24) * (10.0 / 256.0));
    o.spare = leafy && o.around;
    o.both = leafy ? lum(lampThrough(o.thin, o.green)) : 0.0;
    // A rough surface mirrors nearly all around: one way does for both, sent
    // either way and counted for each by how likely it was.
    o.one = (mode & 4u) && s.rough >= (o.coat ? 0.25 : float((mode >> 8) & 255u) / 100.0);
    // People move by themselves: nothing is taken over on them.
    o.keep = KEEP_PATHS != 0u && !s.person;
    o.s = s; o.c = c;
    return o;
}
// How much light from "d" counts for the light on a surface and, if one way
// does for both, for its mirror; "lobe": how likely the mirror's own way is.
float2 counts(Pixel s, float3 d, bool one, out float lobe)
{
    float nl = dot(d, s.n);
    lobe = 0.0;
    if (!(nl > 0.0)) return 0.0;
    float3 h = normalize(d + s.back);
    float light = nl * INV_PI * spread(s, nl, saturate(dot(h, s.back)));
    if (!one) return float2(light, 0.0);
    lobe = facets(s, s.alpha, h) / (2.0 * (s.nv + s.slant));
    return float2(light, shadowing(s, d) * lobe);
}
// What the ways are chosen by: mostly the light, a little the mirror.
float worth(float3 light, float2 c) { return lum(light) * (c.x + 0.25 * c.y); }

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void paths(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex, uint3 group : SV_GroupID)
{
    header();
    if (any(group.xy * 8u >= gFull) || gFull.x * gFull.y > PIXELS) return;
    leaves(group.xy, lane);
    loadLamps();
    if (lane < 4u) gsSum[lane] = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (all(group.xy == 0u) && lane == 0u) { MARK(3u) world.Store(OFF_PATH + 400u, gTick); if (KEEP_PATHS) world.Store(OFF_SLOT + 4104u + 4u * (gTick & 1u), gTick); }
    uint index = id.y * gFull.x + id.x;
    uint4 g = all(id.xy < gFull) ? world.Load4(OFF_FG + index * 16u) : 0u;
    float z = asfloat(g.x);
    if (z > 0.0 && z < farFade)
    {
        // The sun's pass came before the frame was counted.
        bool asked = world.Load(OFF_SLOT + 4112u) + 1u == gTick && world.Load(896) == 1u && all(world.Load2(900) == gFull);
        Place o = place(id.xy, index, g, z, asked);
        Pixel s = o.s, c = o.c;
        float start = s.person ? 0.03 : 0.0, top = clampMax * gLevel / max(gCam.exposure, 1e-20);
        float3 light = 0, gleam = 0, other = 0;
        float away = 0.0, ends = 0.0, alone = 0.0, coatAway = 0.0;
        float2 facetAt = 0;
        axes(gCam);
        gSeed = hash32(index + 0x2f6b2c1du) ^ hash32(gTick >> 10u);
        gDimension = 0u;
        float3 way = s.n, had = 0.0, face = -s.n;
        float far = 0.0, stands = 0.0, age = 0.0;
        bool past = o.keep && recallPath(s, way, far, face, had, stands, age);
        // Every other pixel may rest while it still knows a way.
        bool rest = (HALF_OF_THEM || o.spare) && past && ((id.x ^ id.y ^ gTick) & 1u);
        // Skin spreads its light around before the picture is made, and its
        // noise with it: people near the eye get more paths (and "skin").
        uint many = samples * (s.person && z < 14.0 ? 2u : 1u), count = 2u * many;
        bool plants = plantsReach > 0.0 && !s.person && z < 150.0;
        float tried = 0.0, sentFar = 0.0;
        float3 sentWay = s.n, sentLight = 0.0, sentFace = -s.n;
        // One call of "follow" for the kinds of path: it is long.
        [loop] for (uint k = 0; k < count + (o.around || o.coatRay ? 1u : 0u); k++)
        {
            uint kind = k == count ? (o.coatRay ? 3u : 2u) : k & 1u;
            if ((o.one && kind == 1u) || (kind == 0u && rest)) continue;
            float3 from = s.from, d;
            float begin = start, spread = 0.12, weight = 1.0, shiny = 0.0, most = s.person ? 0.4 * top : top, first, chance = 1.0;
            float2 part = 0.0;
            bool go;
            if (kind == 0u)
            {
                // All around, by how much each way counts.
                gSeed = hash32(index + (k >> 1) * 0x51ed270bu) ^ hash32(gTick >> 10u);
                gDimension = 0u;
                float2 u = rnd2();
                facetAt = rnd2();
                d = cosineSample(s.n, u);
                if (o.one && rnd() < 0.5)
                {
                    d = mirrorWay(s, facetAt, true);
                }
                float lobe;
                part = counts(s, d, o.one, lobe);
                chance = max(dot(d, s.n), 0.0) * INV_PI;
                if (o.one) chance = 0.5 * (chance + lobe);
                go = part.x > 0.0 && dot(d, s.g) > 0.0;
                weight = part.x / max(chance, 1e-20); shiny = part.y / max(chance, 1e-20);
            }
            else if (kind == 1u)
            {
                // The way it mirrors.
                if (rest) facetAt = rnd2();
                d = mirrorWay(s, facetAt);
                float nl = dot(d, s.n), low = dot(d, s.g);
                // (as in "aim")
                if (nl > 0.0 && low < 0.01) { d = normalize(d + s.g * (0.01 - low)); nl = dot(d, s.n); }
                go = (mode & 4u) && nl > 0.0 && dot(d, s.g) > -0.02;
                spread = MIRROR_PIXEL + 0.5 * mirrorSpread(s.rough);
                weight = shadowing(s, d);
                most = 4.0 * top;
            }
            else if (kind == 3u)
            {
                d = mirrorWay(c, rnd2());
                float nl = dot(d, c.n), low = dot(d, s.g);
                go = nl > 0.0;
                // Never into the car itself: that would be a black dot.
                if (low < 0.01) d = normalize(d + s.g * (0.01 - low));
                spread = MIRROR_PIXEL + 0.5 * mirrorSpread(c.rough);
                weight = shadowing(c, d);
                most = 4.0 * top;
            }
            else
            {
                // Through leaves, from behind.
                d = cosineSample(-s.n, rnd2());
                go = dot(d, s.g) < 0.0;
                from = s.p - s.g * (0.02 + 0.0014 * z); begin = 0.01;
            }
            if (!go) continue;
            uint at;
            float3 came, its;
            if (plants && kind == 0u && among(s, from, d, rnd(), at)) { came = plantLight(at, o.leaf); first = 0.2; its = -d; }
            else came = follow(from, d, begin, spread, first, its);
            // Under low plants it is dark: the bare ground there is not.
            if (plants && kind == 2u && o.leaf) came *= lerp(1.0, saturate(first / 0.6), saturate(plantsReach));
            if (!all(isfinite(came))) continue;
            float3 seen = bounded(came * weight, most);
            if (kind == 0u)
            {
                float value = lum(came) > 0.0 && weight > 0.0 ? lum(seen) / lum(came * weight) : 0.0; // what the bound left of it
                light += seen;
                gleam += bounded(came * shiny, 4.0 * top);
                if (o.one) { away += 1.0 / max(first, 1e-3); ends += 1.0; } else alone = first;
                if (o.keep && value > 0.0)
                {
                    float3 whole_ = came * value;
                    float its_ = worth(whole_, part) / chance;
                    tried += its_;
                    if (rnd() * tried < its_)
                    {
                        sentWay = d; sentFar = first; sentLight = whole_; sentFace = its;
                        // Its end as seen from the surface itself, not from where the ray began.
                        if (first < 5000.0) { float3 to = from + d * first - s.p; sentFar = max(length(to), 1e-3); sentWay = to / sentFar; }
                    }
                }
            }
            else if (kind == 1u) { gleam += seen; away += 1.0 / max(first, 1e-3); ends += 1.0; }
            else { other = seen; coatAway = first; }
        }
        light /= float(many); gleam /= float(many);
        away = away > 0.0 ? ends / away : alone; // (as in "settle")
        if (rest && o.one) away = far;
        if (o.keep)
        {
            float lobe, parts = rest ? 0.0 : float(many);
            bool fresh = true;
            if (past)
            {
                // Where lamps blink less is kept.
                age = min(age, min(float(1u << KEEP_PATHS), max(0.25 * asfloat(world.Load(996)), 2.0)));
                float2 part = counts(s, way, o.one, lobe);
                float had_ = 0.0;
                if (stands > 0.0 && dot(way, s.g) > 0.0 && part.x > 0.0)
                {
                    stands = min(stands, 2.0 * top / max(lum(had) * part.x, 1e-20));
                    had_ = age * stands * worth(had, part);
                }
                parts += age;
                tried += had_;
                if (had_ > 0.0 && rnd() * tried < had_) { sentWay = way; sentFar = far; sentLight = had; sentFace = face; fresh = false; }
            }
            float aim = worth(sentLight, counts(s, sentWay, o.one, lobe)), stand = aim > 0.0 && parts > 0.0 ? tried / (parts * aim) : 0.0;
            if (!isfinite(stand)) stand = 0.0;
            uint n = packNormal(s.n);
            world.Store4(pathAt(index, gTick & 1u), uint4(packNormal(sentWay), pack9(sentLight * gCam.exposure), f32tof16(sentFar) | (f32tof16(min(stand, 60000.0)) << 16),
                f32tof16(z) | (((n >> 11) & 31u) << 16) | (((n >> 27) & 31u) << 21) | (clamp(uint(parts + 0.5), 1u, 63u) << 26)));
            world.Store(endAt(index, gTick & 1u), packEnd(sentFace) | (fresh ? 0x10000u : 0u));
            // What was found just now, should the way chosen be blocked.
            world.Store2(heldAt(index, gTick & 1u), packHalf4(light * gCam.exposure, 0.0));
            if (rest && o.one) gleam = 0.0;
        }
        else
        {
            world.Store2(looseAt(index), packHalf4(light * gCam.exposure, 0.0));
            if (KEEP_PATHS) world.Store(pathAt(index, gTick & 1u) + 12u, 0u);
        }
        world.Store2(OFF_GLOW + index * 8u, packHalf4(gleam * gCam.exposure, o.coatRay ? coatAway : away));
        world.Store(OFF_THRU + index * 4u, pack9(other * gCam.exposure));
        InterlockedAdd(gsSum[0], gRays);
        InterlockedAdd(gsSum[1], gMissed);
    }
    else if (KEEP_PATHS && all(id.xy < gFull)) world.Store(pathAt(index, gTick & 1u) + 12u, 0u);
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0u) { world.InterlockedAdd(OFF_CNT, gsSum[0]); world.InterlockedAdd(OFF_CNT + 4u, gsSum[1]); }
}

// All the light of a pixel put together: "lit" what came from around, the lamps'
// beside it, as the title's shading takes them.
void together(uint index, Place o, bool known, float3 lit, float3 gleam, float away, float3 lampLit, float3 lampSpots, float3 lampBack, float3 coatSpots, float3 open, float shade, float wide, float top, bool lacks)
{
    uint through = 0xffffffffu;
    if (known)
    {
        Pixel s = o.s;
        float power = gCam.exposure * strength, rough = s.rough, nv = s.nv;
        float3 other = unpack9(world.Load(OFF_THRU + index * 4u)) / gCam.exposure, light = lit;
        // Skin spreads a single bright dot into a stain. Its light is smoothed
        // after this ("skin"); what it mirrors is only kept from standing out
        // of all that is mirrored around.
        if (s.person) gleam = bounded(gleam, 6.0 * float(gsMirrored) / (256.0 * float(max(gsPeople, 1u))) * gLevel / gCam.exposure);
        // The rays did not meet what only the title's measure knows of: grass
        // on their way, hair and folds, the small holes of rough things.
        // ("lacks": of what the rays' scene has it counts by the setting alone. Smooth
        // things have a way of their own, that finds what is before them: never there.)
        float part = lacks ? 1.0 : float(shades >> 20) / 100.0, left = pow(max(veil(s, open, wide), 1e-3), lerp(part * smoothstep(0.2, 0.55, s.rough), 1.0, s.person ? 1.0 : s.green));
        // The other side of a leaf, or the layer on top.
        float3 third = 0.0;
        if (o.coat)
        {
            float over = pow(max(veil(o.c, open, wide), 1e-3), part * smoothstep(0.2, 0.55, o.c.rough));
            // Velvet glances all around: the light there does for it, lamps' and all.
            third = o.velvet ? (light + lampLit) * over : (o.coatRay ? other : light * whole(o.c.rough, o.c.nv)) * over + bounded(coatSpots, 32.0 * top);
        }
        else if (o.leaf) third = other * sqrt(shade) + lampBack;
        light *= shade;
        // Its place takes all the light, whichever side it comes from.
        if (o.thin > 0.0)
        {
            light += (o.around ? other : lit) * sqrt(shade) * dayThrough(o.thin, o.green, o.sort) + lampBack * lampThrough(o.thin, o.green);
            lampLit *= lerp(frontOf(o.thin), 1.0, o.green);
        }
        gleam = gleam * left + lampSpots;
        if (!s.person) { light += lampLit; lampLit = 0.0; }
        // While the camera rests all the frames count (the reference).
        if (REFERENCE)
        {
            // (of this pixel: at an edge some frames show it a surface and some none)
            uint at = OFF_SUMS + index * 40u, n = world.Load(24) ? world.Load(at + 36u) : 0u;
            float3 parts[3] = { light + lampLit, gleam, third };
            [unroll] for (uint i = 0; i < 3u; i++)
            {
                float3 sum = (n ? asfloat(world.Load3(at + i * 12u)) : 0.0) + (all(isfinite(parts[i])) ? parts[i] : 0.0);
                world.Store3(at + i * 12u, asuint(sum));
                parts[i] = sum / float(n + 1u);
            }
            world.Store(at + 36u, n + 1u);
            light = parts[0]; gleam = parts[1]; third = parts[2]; lampLit = 0.0;
        }
        if (o.coat)
        {
            // The title mirrors with what is on top; what lies under it goes
            // where it has the other layer.
            through = pack9(gleam * (power / whole(rough, nv)));
            gleam = third;
            rough = o.c.rough; nv = o.c.nv;
        }
        else if (o.leaf) through = pack9(third * power);
        else if (s.person) through = pack9(lampLit * power);
        light *= power;
        gleam *= power / (o.velvet ? 1.0 : whole(rough, nv));
        lit = light;
        InterlockedAdd(gsSum[2], uint(min(lum(light) / gLevel, 64.0) * 256.0));
        InterlockedAdd(gsSum[3], 1u);
    }
    else if (REFERENCE && !world.Load(24)) world.Store(OFF_SUMS + index * 40u + 36u, 0u);
    world.Store2(OFF_LIGHT + index * 8u, packHalf4(lit, known && o.s.person ? 1.0 : 0.0));
    world.Store(OFF_THRU + index * 4u, through);
    world.Store2(OFF_GLOW + index * 8u, packHalf4(gleam, away));
}
// How bright the picture is, for the next frame.
void weighLevel()
{
    if (gsSum[3] > 0u && gsSum[2] > 0u)
    {
        float mean = float(gsSum[2]) / (256.0 * float(gsSum[3])) * gLevel;
        world.InterlockedAdd(704, uint(clamp(log2(max(mean, 1e-6)) + 24.0, 0.0, 48.0) * 256.0));
        world.InterlockedAdd(708, 1u);
    }
}

// ---------------------------------------------------------------------- skin
// The light on people that came from around, not from the lamps, evened over
// the few centimetres that skin and cloth would spread it anyway: a lone ray
// that found something bright is no dot on a face. So is what they mirror, but where
// they shine (glasses, leather): skin and cloth show no picture in it.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void skin(uint3 id : SV_DispatchThreadID)
{
    header();
    if (any(id.xy >= gFull) || gFull.x * gFull.y > PIXELS) return;
    uint index = id.y * gFull.x + id.x, beside = world.Load(OFF_THRU + index * 4u);
    float4 own = unpackHalf4(world.Load2(OFF_LIGHT + index * 8u));
    if (own.w < 0.5 || beside == 0xffffffffu) return;
    uint2 g = world.Load2(OFF_FG + index * 16u);
    float z = asfloat(g.x);
    float3 n = unpackNormal(g.y), p = viewRay(id.xy) * z;
    float wide = clamp(0.03 * float(gFull.y) / max(2.0 * z * length(gCam.y), 1e-3), 2.0, 12.0);
    float turn = 6.28318530718 * float(hash32(index ^ hash32(gTick)) >> 8) / 16777216.0;
    float4 v[17];
    float3 shine[17];
    float mean = lum(own.rgb), total = 1.0, glow = 0.0;
    v[0] = float4(own.rgb, 1.0);
    bool dull = float(world.Load(OFF_FG + index * 16u + 8u) & 127u) > 0.25 * 127.0;
    shine[0] = unpackHalf4(world.Load2(OFF_GLOW + index * 8u)).rgb;
    if (!all(isfinite(shine[0]))) shine[0] = 0.0;
    glow = lum(shine[0]);
    [loop] for (uint i = 1u; i < 17u; i++)
    {
        float a = turn + 2.39996323 * float(i), r = wide * sqrt((float(i) - 0.5) / 16.0);
        int2 q = int2(id.xy) + int2(round(float2(cos(a), sin(a)) * r));
        v[i] = 0.0; shine[i] = 0.0;
        if (any(q < 0) || any(q >= int2(gFull))) continue;
        uint j = uint(q.y) * gFull.x + uint(q.x);
        float4 c = unpackHalf4(world.Load2(OFF_LIGHT + j * 8u));
        uint2 f = world.Load2(OFF_FG + j * 16u);
        if (c.w < 0.5 || !all(isfinite(c.rgb))) continue;
        float same = saturate(dot(n, unpackNormal(f.y)));
        same *= same; same *= same;
        float w = same * exp(-abs(dot(viewRay(uint2(q)) * asfloat(f.x) - p, n)) / (0.008 + 0.002 * z));
        v[i] = float4(c.rgb, w);
        mean += w * lum(c.rgb); total += w;
        if (!dull) continue;
        float3 m = unpackHalf4(world.Load2(OFF_GLOW + j * 8u)).rgb;
        shine[i] = all(isfinite(m)) ? m : 0.0;
        glow += w * lum(shine[i]);
    }
    mean /= total; glow /= total;
    float even = 0.0, evenGlow = 0.0;
    uint k;
    [loop] for (k = 0u; k < 17u; k++) { even += v[k].w * min(lum(v[k].rgb), 4.0 * mean); evenGlow += v[k].w * min(lum(shine[k]), 4.0 * glow); }
    even /= total; evenGlow /= total;
    float3 sum = 0, mirrored = 0;
    [loop] for (k = 0u; k < 17u; k++) { sum += v[k].w * bounded(v[k].rgb, 4.0 * even); mirrored += v[k].w * bounded(shine[k], 4.0 * evenGlow); }
    uint both = pack9(sum / total + unpack9(beside));
    // ("putLight" evens that with the frames before.)
    if (!REFERENCE)
    {
        world.Store4(pathAt(index, gTick & 1u), uint4(both, g.y, both, peopleMark(gTick) | f32tof16(z)));
        world.Store2(heldAt(index, gTick & 1u), pack9(dull ? mirrored / total : shine[0]));
    }
    world.Store(OFF_THRU + index * 4u, both);
}

// ---------------------------------------------------------------------- haze
// What light there is in the air before the camera, but for what comes there
// straight from the sun, the sky and the lamps, which the title has: what
// walls, streets and signs send into it. "fogLight" shows it.
groupshared uint gsFogTrace;
[RootSignature(RS)]
[numthreads(4, 4, 4)]
void fog(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex)
{
    header();
    bool valid = all(id < uint3(FOG_X, FOG_Y, FOG_Z)) && gFull.x * gFull.y <= PIXELS;
    uint side = gTick & 1u;
    // What this place had in the last frame.
    float4 past = 0.0;
    Camera old = camera(side ^ 1u);
    float2 grid = float2(FOG_X, FOG_Y);
    if (valid && world.Load(OFF_FOG + 4u * (side ^ 1u)) + 1u == gTick && old.exposure > 0.0)
    {
        float2 middle = (float2(id.xy) + 0.5) / grid;
        float3 p = (gCam.x * (middle.x * 2.0 - 1.0) + gCam.y * (1.0 - 2.0 * middle.y) + gCam.z) * fogDepth(float(id.z) + 0.5) + gCam.position - old.position;
        axes(old);
        float c = dot(p, gZ);
        float2 uv = c > 0.05 ? float2(dot(p, gX), -dot(p, gY)) / c * 0.5 + 0.5 : -1.0;
        if (all(uv > 0.0) && all(uv < 1.0))
        {
            float3 at = float3(uv * grid, fogSlice(c)) - 0.5, f = frac(at);
            int3 base = int3(floor(at));
            float total = 0.0, age = 0.0;
            float3 sum = 0;
            [loop] for (uint i = 0u; i < 8u; i++)
            {
                uint3 k = uint3(i & 1u, (i >> 1) & 1u, i >> 2);
                int3 q = clamp(base + int3(k), 0, int3(FOG_X, FOG_Y, FOG_Z) - 1);
                float4 v = unpackHalf4(world.Load2(fogCell(uint3(q), side ^ 1u)));
                float3 part = lerp(1.0 - f, f, float3(k));
                float w = v.w > 0.0 && all(isfinite(v)) ? part.x * part.y * part.z : 0.0;
                sum += v.rgb * w; age += v.w * w; total += w;
            }
            if (total > 1e-3) past = float4(sum / total * (gCam.exposure / old.exposure), age / total);
        }
    }
    axes(gCam);
    gSeed = hash32(id.x + (id.y << 8) + (id.z << 16) + 0x6f670000u) ^ hash32(gTick >> 10u);
    gDimension = 0u;
    float2 u = rnd2(), way = rnd2();
    uint2 pixel = min(uint2((float2(id.xy) + u) / grid * float2(gFull)), gFull - 1u);
    float near = fogDepth(float(id.z)), z = fogDepth(float(id.z) + rnd()), ground = 0.0;
    if (valid) ground = depthAt(int2(pixel));
    float4 now = past;
    // Well behind what is seen no light is asked for. But "fogLight" reads a cell half a cell beyond its sides too:
    // where the roof of a house hides it here and the sky is open next to that, it is asked from there. (Other points
    // each frame, over all that is read from: through a narrow opening some of them see.)
    bool seen = ground <= 0.0 || near < 1.25 * ground;
    [loop] for (uint k = 0u; k < 8u && !seen; k++)
    {
        uint a = k + (k >= 4u ? 1u : 0u);
        uint2 q = uint2(clamp((float2(id.xy) + (float2(a % 3u, a / 3u) + u) * 0.6667 - 0.5) / grid * float2(gFull), 0.0, float2(gFull) - 1.0));
        float there = depthAt(int2(q));
        if (there <= 0.0 || near < 1.25 * there) { seen = true; pixel = q; ground = there; }
    }
    bool doTrace = valid && seen && (past.w < 2.0 || ((id.x ^ id.y ^ id.z ^ gTick) & 1u));
    if (lane == 0u) gsFogTrace = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (WaveActiveAnyTrue(doTrace) && WaveIsFirstLane()) InterlockedOr(gsFogTrace, 1u);
    GroupMemoryBarrierWithGroupSync();
    if (gsFogTrace != 0u) loadLamps();
    if (!valid) return;
    // What nobody sees is forgotten within some 50 frames, slower than what is seen now and then learns. It kept the
    // light it had for good: that of the day, or of a flash, came back at night as a bright rim of haze around whatever hid it.
    if (!seen) now = past.w > 0.25 ? float4(past.rgb, past.w - 0.25) : 0.0;
    // Each cell has its turn every other frame, unless it is new.
    else if (doTrace)
    {
        if (ground > 0.0) z = min(z, 0.97 * ground);
        float up = 1.0 - 2.0 * way.x, r = sqrt(max(1.0 - up * up, 0.0)), phi = 6.28318530718 * way.y, first;
        float3 face;
        gDark = true;
        float3 came = follow(viewRay(pixel) * z, float3(r * cos(phi), r * sin(phi), up), 0.0, 0.5, first, face) * gCam.exposure;
        came = bounded(came, 8.0 * gLevel);
        float age = min(past.w + 1.0, 12.0);
        now = float4(lerp(past.rgb, came, 1.0 / age), age);
    }
    world.Store2(fogCell(id, side), packHalf4(now.rgb, now.w));
    if (all(id == 0u))
    {
        world.Store(OFF_FOG + 4u * side, gTick);
        world.Store(OFF_FOG + 8u, asuint(hedge)); // how strong: this pass alone is given that in the place of "hedge"
    }
}

// ------------------------------------------------ the lamps far off (OFF_FAR)
#include "pens.hlsli"
// Of the lamps the title draws one by one only those in sight are drawn. With the top of a tower out of the
// picture its blue lamps went from the water too. So what stood still goes on, from the set before into the
// last one, until its place is in sight and it is not there.
#define KEEP_LEAST 0.003 // of what is bright here: some 6000 of the 16000 lamps around a bay at night, and nearly all of their light
#define KEEP_LONG 900u
#define KEEP_FROM 70.0 // nearer than that the title's rays know it themselves
bool inSight(Camera c, float3 place, out float deep, out float2 uv)
{
    axes(c);
    float3 p = place - c.position;
    deep = dot(p, gZ);
    uv = float2(dot(p, gX), -dot(p, gY)) / max(deep, 0.1) * 0.5 + 0.5;
    return deep > 0.1 && all(uv > 0.0) && all(uv < 1.0);
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void farKeep(uint3 id : SV_DispatchThreadID)
{
    uint now = world.Load(0), from = now & 1u, to = from ^ 1u, e = id.x;
    if (world.Load(OFF_LOT) == now || e >= min(world.Load(OFF_LOT + 4u + from * 4u), LOTS)) return;
    header();
    if ((mode & 2u) == 0u) return;
    uint at = lotAt(from, e);
    uint4 a = world.Load4(at), c = world.Load4(at + 48u);
    uint kind = world.Load(at + 28u) & 3u;
    float3 place = asfloat(a.xyz);
    float reach = rsqrt(max(asfloat(a.w), 1e-12)), around = reach + (kind == 2u ? f16tof32(c.y >> 16) : 0.0);
    // Is it there again?
    uint level = penLevel(around), key = penKey(level, int3(floor(place / penWide(level))));
    [loop] for (uint k = 0; k < PEN_TRIES; k++)
    {
        uint pen = penAt(to, (key + k) % PENS);
        uint2 have = world.Load2(pen);
        if (have.x == 0u) break;
        if (have.x != key) continue;
        [loop] for (uint j = 0; j < min(have.y, PEN_HELD); j++)
        {
            uint its = lotAt(to, min(world.Load(pen + 8u + j * 4u), LOTS - 1u));
            if (any(world.Load3(its) != a.xyz) || (world.Load(its + 28u) & 3u) != kind) continue;
            world.Store(its + 56u, min(c.z + 1u, 255u));
            return;
        }
        if (have.y > PEN_HELD) return; // (it may be, and was not held)
        break;
    }
    if (c.z < 4u || c.w >= KEEP_LONG) return;
    float3 p = place - gCam.position, rgb = asfloat(world.Load3(at + 16u));
    float far2 = dot(p, p), deep;
    if (far2 < KEEP_FROM * KEEP_FROM || reach * reach < 0.004 * 0.004 * far2 || lum(rgb) * asfloat(world.Load(at + 44u)) * gCam.exposure < KEEP_LEAST * gLevel * far2) return;
    float2 uv;
    if (inSight(camera(to), place, deep, uv) && inSight(gCam, place, deep, uv))
    {
        float there = depthAt(int2(uv * float2(gFull)));
        if (!(there > 0.0 && deep > there * 1.01 + 0.1)) return;
    }
    uint n;
    world.InterlockedAdd(OFF_LOT + 4u + to * 4u, 1u, n);
    if (n >= LOTS) return;
    uint at_ = lotAt(to, n);
    world.Store4(at_, a);
    uint4 b = world.Load4(at + 16u);
    b.w &= 3u; // (whether a figure is around it is asked again: "drawnLight")
    world.Store4(at_ + 16u, b);
    world.Store4(at_ + 32u, world.Load4(at + 32u));
    world.Store4(at_ + 48u, uint4(c.xyz, c.w + 1u));
    world.Store4(at_ + 64u, world.Load4(at + 64u));
    intoPens(to, n, place, around, mixed(n ^ mixed(now)));
}
// Which of them are to be among ours now. One that went out in plain sight is gone at once, one
// that is no longer looked at stays for a while.
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void farAge(uint e : SV_DispatchThreadID)
{
    if (e >= FAR_N) return;
    uint at = OFF_FAR_HEAD + e * 32u;
    uint4 a = world.Load4(at), b = world.Load4(at + 16u);
    if (a.x == 0u) return;
    header(); axes(gCam);
    uint old = gTick - a.y;
    float3 p = asfloat(b.xyz) - gCam.position;
    bool gone = (mode & 2u) == 0u || (old > 2u && a.z < 8u) || old > 1800u || dot(p, p) > 1e6;
    if (!gone && old > 2u)
    {
        float c = dot(p, gZ);
        float2 uv = float2(dot(p, gX), -dot(p, gY)) / max(c, 0.1) * 0.5 + 0.5;
        if (c > 0.1 && all(uv > 0.0) && all(uv < 1.0)) gone = c < depthAt(int2(uv * float2(gFull))) * 1.01 + 0.1;
    }
    // The same one twice, where it lies between two of the steps it is known by.
    [loop] for (uint j = 0; j < FAR_N && !gone; j++)
    {
        uint4 f = world.Load4(OFF_FAR_HEAD + j * 32u + 16u);
        if (j == e || f.w != b.w || distance(asfloat(f.xyz), asfloat(b.xyz)) > 0.05) continue;
        uint2 g = world.Load2(OFF_FAR_HEAD + j * 32u);
        gone = g.x != 0u && (gTick - g.y < old || (gTick - g.y == old && j < e));
    }
    if (gone) { world.Store(at, 0u); return; }
    // The title's rays know it now: it is there already.
    uint body = OFF_FAR_BODY + e * FAR_SIZE, ours = min(world.Load(OFF_FAR + 4u), MAX_LAMPS);
    uint3 own = uint3(world.Load(body + 12u), world.Load(body + 28u), world.Load(body + 56u));
    float3 there = asfloat(b.xyz) - asfloat(world.Load3(80));
    bool known = false;
    [loop] for (uint k = 0; k < ours && !known; k++)
    {
        uint l = OFF_LAMP + k * LAMP_SIZE;
        known = distance(asfloat(world.Load3(l)), there) < 0.05 && all(uint3(world.Load(l + 12u), world.Load(l + 28u), world.Load(l + 56u)) == own);
    }
    world.Store(at + 12u, known ? 0u : asuint(asfloat(world.Load(body + 92u)) / (dot(p, p) + 100.0)));
}
// Those that count most, behind the ones the title's rays know: as many as there is room for.
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void farAdd(uint e : SV_DispatchThreadID)
{
    if (e >= FAR_N) return;
    // farKeep reads these pens concurrently with farAge. ready publishes the tick.
    // And room for the lamps the title draws from now on, once each tick.
    uint now = world.Load(0);
    if (world.Load(OFF_LOT) != now)
    {
        if (e == 0u) world.Store(OFF_LOT + 4u + (now & 1u) * 4u, 0u);
        [loop] for (uint c = e; c < PENS; c += FAR_N) world.Store2(penAt(now & 1u, c), 0u);
    }
    uint at = OFF_FAR_HEAD + e * 32u;
    float counts = world.Load(at) ? asfloat(world.Load(at + 12u)) : 0.0;
    if (!(counts > 0.0)) return;
    uint slot = min(world.Load(OFF_FAR + 4u), MAX_LAMPS);
    [loop] for (uint j = 0; j < FAR_N; j++)
    {
        uint4 a = world.Load4(OFF_FAR_HEAD + j * 32u);
        float other = a.x ? asfloat(a.w) : 0.0;
        if (other > counts || (other == counts && j < e)) slot++;
    }
    if (slot >= MAX_LAMPS) return;
    uint body = OFF_FAR_BODY + e * FAR_SIZE, to = OFF_LAMP + slot * LAMP_SIZE, k;
    world.InterlockedMax(76, slot + 1u);
    [unroll] for (k = 0u; k < 6u; k++) world.Store4(to + k * 16u, world.Load4(body + k * 16u));
    float3 place = asfloat(world.Load3(at + 16u));
    world.Store3(to, asuint(place - asfloat(world.Load3(80))));
    // settings precedes promotion. Publish the stable far number here too.
    if (!EARLY) world.Store(OFF_SLOT + (world.Load(body + 72u) & 1023u) * 4u, slot);
    bool plain;
    // gather.begin snapshots the count at 388 and clears 396 after lampsSame.
    uint prev396 = world.Load(OFF_PATH + 396u);
    uint previous = EARLY ? (prev396 != 0u ? prev396 : world.Load(OFF_PATH + 388u)) : world.Load(OFF_PATH + 388u);
    world.Store(to + 76u, lampHandoff(world, place, world.Load(body + 76u), previous, plain));
    [unroll] for (k = 0u; k < 2u; k++) world.Store4(OFF_BEAM + slot * 32u + k * 16u, world.Load4(body + LAMP_SIZE + k * 16u));
    uint4 clip = world.Load4(body + 128u);
    clip.x = plain ? clip.x | LAMP_PLAIN : clip.x & ~LAMP_PLAIN;
    world.Store4(OFF_CLIP + slot * 256u, clip);
    [loop] for (k = 1u; k < 16u; k++) world.Store4(OFF_CLIP + slot * 256u + k * 16u, world.Load4(body + 128u + k * 16u));
}
