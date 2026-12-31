// 9a33a94e28209a2f, compute: CS_TemporalResolve2_Water. Lays the water's traced reflections over those of the frames before.
// BINDS: 9eddeaaf2eb7ce98
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 9a33a94e28209a2f.compute.dxil shaders/native/9a33a94e28209a2f.compute.hlsl
//
// Writes the bits of the title's program. What a lane does, for the 2 x 2 pixels its ray stands for (or for the one, where every pixel has a ray):
//   1. Its ray's colour, or that of the first of four rays around it that has one, goes through the tone map.
//   2. The mirrored point of each pixel is looked up in the frame before, there and at nine places around it. The place whose surface mirrors
//      the view most nearly the same way is the one.
//   3. The colour there is held within the spread of the 3 x 3 rays around the lane's own, and mixed in.
//
// The translation has step 1 written out 85 times: four rays, and four ways for each to have no colour, every one with its own copy of the rays
// that come after. The registers it hands from copy to copy are all written again before anything reads them.
// - A group loads the 12 x 12 rays it needs once, and takes them through the tone map once. Each lane loaded its 3 x 3 and those behind them for
//   itself, one after another.
// - All that does not hang on another read is loaded before the first of it is looked at.
// - Every pixel has a ray (`resolve<1>`): nothing is worked out for the three pixels that lane does not write.
//
// The last bit. The card's compiler joins products and sums, and turns their order about, wherever it may, and it does so in the title's program:
// - `times` is a product that is rounded by itself. A plain `a * b` would be drawn into the sum behind it.
// - `mulz` is the console's product, nought times anything is nought. It stays where a colour without end can meet the factor nought, or a
//   divisor can vanish. In `dimmed` each channel has a question of its own: one for all three lets the compiler join the products behind it.
// - `turned` changes the sign as a whole number, which keeps the sum before it as it stands.
cbuffer UserData : register(b0) { uint4 ud[3]; };
cbuffer FrameConstants : register(b128, space1) { uint4 frame[4096]; };
cbuffer HistoryConstants : register(b129, space1) { uint4 history[4096]; };

ByteAddressBuffer camera : register(t129, space1);
ByteAddressBuffer tableSlots : register(t252, space1);
ByteAddressBuffer exposure : register(t128, space1);
ByteAddressBuffer prevExposure : register(t130, space1);
Buffer<float4> tiles : register(t8, space2);
Texture2D<float4> sceneScale : register(t7, space2);
Texture2D<float4> surface : register(t6, space2);
Texture2D<float4> depth : register(t5, space2);
Texture2D<float4> radiance : register(t0, space2);
Texture2D<float4> hitDistance : register(t1, space2);
Texture2D<uint4> historyMask : register(t2, space2);
Texture2D<float4> historyData : register(t3, space2);
Texture2D<float4> historyAux : register(t4, space2);

static const float LUMA_R = asfloat(0x3e59999au), LUMA_G = asfloat(0x3f372474u), LUMA_B = asfloat(0x3d93a92au);
// A ray that was sorted out before it was traced. Nobody writes its colour (TibixDev, iceboerg00/larp-amd #720).
static const uint NOT_TRACED = 1u << 29;
static const float FARTHEST = 10000.0f;

float turned(float x) { return asfloat(asuint(x) ^ 0x80000000u); }
float times(float a, float b) { return mad(a, b, -0.0f); }
float3 times(float3 a, float b) { return float3(times(a.x, b), times(a.y, b), times(a.z, b)); }
float mulz(float a, float b) { return a == 0.0f || b == 0.0f ? 0.0f : a * b; }
float3 dimmed(float3 c, float by) { return float3(mulz(c.x, by), mulz(c.y, by), mulz(c.z, by)); }
bool lit(float3 c) { return abs(c.x) > 0.0f || abs(c.y) > 0.0f || abs(c.z) > 0.0f; }
float lumaOf(float3 c) { return mad(LUMA_B, c.z, mad(LUMA_R, c.x, LUMA_G * c.y)); }
// The tone map's factor. Nought for a colour without end.
float toneOf(float3 c, float knee) { return rcp(mad(lumaOf(c), knee, 1.0f)); }

// With no exposure at all nothing is seen, a colour without end neither.
float3 shown(float3 colour, float gain) { return gain == 0.0f ? 0.0f : colour; }

// A ray's colour in group memory: Y and Cg behind the tone map, Co before it, and the factor.
struct Spread { float y, g, o; };
float4 packed(float3 colour, float gain, float knee)
{
    colour = shown(colour, gain);
    const float3 c = times(colour, gain);
    const float tone = toneOf(c, knee);
    const float3 t = dimmed(c, tone);
    const float y = mad(0.25f, tone == 0.0f ? 0.0f : times(tone, times(gain, colour.z + colour.x)), 0.5f * t.y);
    const float g = mad(-0.25f, t.z, mad(t.y, 0.5f, -(0.25f * t.x)));
    return float4(y, g, times(gain, (colour.x - colour.z) * 0.5f), tone);
}
// Noughts, which change no sum. The factor's sign says that there is no colour: a real one is never less than nought.
static const float4 EMPTY = float4(0.0f, 0.0f, 0.0f, asfloat(0x80000000u));
bool there(float4 ray) { return asuint(ray.w) != 0x80000000u; }

#define SIDE 12
groupshared float4 rays[SIDE * SIDE];

// Twelve bits each of x and y, folded over the lower half. Of 8388608 + n the low bits are the whole number n: no slow conversions.
float3 normalOf(float3 texel)
{
    const uint3 b = asuint(mad(texel, 255.0f, 8388608.0f));
    const float x = mad(asfloat(0x3a000801u), asfloat((b.y & 15u) << 8 | b.x) - 8388608.0f, -1.0f);
    const float y = mad(asfloat(0x3a000801u), asfloat(0x4b000000u | (b.z & 255u) << 4 | (b.y >> 4 & 15u)) - 8388608.0f, -1.0f);
    const float z = (1.0f - abs(x)) - abs(y), fold = saturate(-z);
    const float3 n = float3((0.0f <= x ? -fold : fold) + x, (0.0f <= y ? -fold : fold) + y, z);
    return times(n, rsqrt(mad(n.z, n.z, mad(n.x, n.x, n.y * n.y))));
}

// Which of the 2 x 2 pixels at `even` has the ray of a frame.
uint2 tracedAt(uint2 even, uint2 frameBits)
{
    const uint a = 0x3c6ef35fu + even.y * 0x19660du, b = 0x3c6ef35fu + (a + even.x) * 0x19660du;
    const uint c = b * 0x19660du + a, d = c >> 16 ^ c;
    const uint e = (b >> 16 ^ b) + d * 0x19660du, f = e * 0x19660du + d;
    return uint2((e >> 16 ^ e ^ frameBits.x) & 1u, (f >> 16 ^ f ^ frameBits.y) & 1u);
}

bool within(int2 p, uint2 limit) { return uint(p.x) < limit.x && uint(p.y) < limit.y; }

struct View { float3 x, y, middle; };
float3 rayOf(View v, float2 ndc)
{
    return float3(mad(v.x.x, ndc.x, mad(v.y.x, ndc.y, v.middle.x)), mad(v.x.y, ndc.x, mad(v.y.y, ndc.y, v.middle.y)),
                  mad(v.x.z, ndc.x, mad(v.y.z, ndc.y, v.middle.z)));
}

float along(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, times(a.y, b.y))); }

// 9 bits a channel and 5 of exponent.
uint shared9(float3 c)
{
    c = min(max(c, 0.0f), 65408.0f);
    const uint e = 0x7f800000u & (0x7804000u + asuint(max(max(max(asfloat(0x37800000u), c.x), c.y), c.z)));
    const float3 m = asfloat(e) + c;
    return asuint(m.z) << 18 | ((e << 4) + 0x10000000u) | asuint(m.y) << 9 | (511u & asuint(m.x));
}

// Of the lane's own colour and of the 3 x 3 rays around it.
struct Sums { float count; Spread sum, squares; };
void take(inout Sums s, int n, int own)
{
    const int dx = (n * 11 >> 5) - 1, dy = n - 3 * (dx + 1) - 1;
    float4 ray = rays[own + SIDE * dy + dx];
    // One without a colour gives way to those behind it.
    [branch] if (!there(ray) && n != 4)
    {
        const float4 behind = rays[own + 2 * SIDE * dy + 2 * dx];
        if (dx != 0 && dy != 0)
        {
            const float4 across = rays[own + SIDE * dy + 2 * dx], down = rays[own + 2 * SIDE * dy + dx];
            ray = there(behind) ? behind : there(across) ? across : down;
        }
        else ray = behind;
    }
    if (there(ray)) s.count += 1.0f;
    const float o = ray.w == 0.0f ? 0.0f : times(ray.z, ray.w);
    s.sum.y = ray.x + s.sum.y;
    s.sum.g = ray.y + s.sum.g;
    s.sum.o = mad(ray.z, ray.w, s.sum.o);
    s.squares.y = mad(ray.x, ray.x, s.squares.y);
    s.squares.g = mad(ray.y, ray.y, s.squares.g);
    s.squares.o = mad(o, o, s.squares.o);
}

float kneeOf() { return mulz(asfloat(frame[9].x), sceneScale.Load(int3(0, 0, 0)).x); }
uint slotOf(uint dword) { return min(tableSlots.Load(((ud[1].y >> 5) << 2) + dword) & 0xfffffffu, 0xf423fu); }
float distanceOf(float hit) { return 0.0f <= hit ? min(FARTHEST, hit) : FARTHEST; }

// The reciprocal as the console has it, right to the last bit: at twice the size its ceiling is 2 and never 3.
float exactly(uint x)
{
    uint r = asuint(rcp(asfloat(x)));
    if ((x >> 23 & 255u) - 1u <= 250u)
    {
        const uint m = (x & 0x7fffffu) | 0x800000u;
        const float unit = asfloat(r & 0x7fffffffu) * asfloat(x & 0x7f800000u) * asfloat(0x34000000u);
        r -= uint(int(round(float(int(m * ((r & 0x7fffffu) | 0x800000u))) * unit)));
        const uint rest = (m * ((r & 0x7fffffu) | 0x800000u)) << 1;
        r = r - (int(rest) > int(m) ? 1u : 0u) + (int(rest) < int(0u - m) ? 1u : 0u);
    }
    return asfloat(r);
}

// N: how many pixels a ray stands for, 4 or 1. The three beside the lane's own have a say in where it looks (WHOSE) with one ray a pixel, too.
// (Loops over four and loops over N are kept apart: DXC leaves one that asks `i < N` inside as a loop, with its arrays in memory.)
template <uint N> void resolve(uint2 pixel, uint2 at, uint own)
{
    const float4 size = asfloat(frame[5]);
    const uint4 raySize = frame[2];
    const uint shifts = ud[2].w, camAt = shifts & 12u;
    const float2 gains = asfloat(exposure.Load2((shifts & 3u) << 2));
    const float knee = kneeOf();
    const float4 cam0 = asfloat(camera.Load4(camAt + 8u)), cam1 = asfloat(camera.Load4(camAt + 24u));
    const float3 cam2 = asfloat(camera.Load3(camAt + 40u));
    View view;
    view.x = float3(cam0.z, cam1.y, cam2.x);
    view.y = float3(cam0.w, cam1.z, cam2.y);
    view.middle = float3(cam1.x, cam1.w, cam2.z);

    float seen[4], away[4];
    float3 normal[N], ray[4], back[N];
    [unroll] for (uint i = 0; i < 4; i++)
    {
        seen[i] = depth.Load(int3(at + uint2(i & 1u, i >> 1), 0)).x;
    }
    [unroll] for (uint i = 0; i < N; i++) normal[i] = surface.Load(int3(at + uint2(i & 1u, i >> 1), 0)).xyz;
    const float3 ownColour = radiance.Load(int3(pixel, 0)).xyz;
    const float ownHit = hitDistance.Load(int3(pixel, 0)).x;

    bool traced[N];
    const uint2 chosen = tracedAt(at & ~1u, frame[34].xy);
    [unroll] for (uint i = 0; i < 4; i++)
    {
        const uint2 p = at + uint2(i & 1u, i >> 1);
        ray[i] = rayOf(view, float2(mad(size.z + size.z, 0.5f + float(p.x), -1.0f), mad(-(size.w + size.w), 0.5f + float(p.y), 1.0f)));
        away[i] = mulz(cam0.x, rcp((cam0.y + 1.0f) - seen[i]));
    }
    [unroll] for (uint i = 0; i < N; i++)
    {
        back[i] = times(ray[i], -rsqrt(mad(ray[i].z, ray[i].z, mad(ray[i].x, ray[i].x, ray[i].y * ray[i].y))));
        normal[i] = normalOf(normal[i]);
        traced[i] = N == 1u || all(uint2(i & 1u, i >> 1) == chosen);
    }

    // The lane's own ray, and the first of four around it that has a colour.
    const bool hasOwn = there(rays[own]);
    float3 now = 0.0f;
    float hit = 0.0f;
    if (hasOwn)
    {
        const float3 c = times(shown(ownColour, gains.x), gains.x);
        now = dimmed(c, toneOf(c, knee));
        hit = distanceOf(ownHit);
    }
    float3 colour[N];
    [unroll] for (uint i = 0; i < N; i++) colour[i] = now;
    if (!hasOwn || N != 1u)
    {
        const uint2 limit = uint2(ceil(asfloat(raySize.xy)));
        int2 o = 0;
        if (within(int2(pixel) + int2(0, -1), limit) && there(rays[own - SIDE])) o = int2(0, -1);
        if (within(int2(pixel) + int2(-1, 1), limit) && there(rays[own + SIDE - 1u])) o = int2(-1, 1);
        if (within(int2(pixel) + int2(1, 1), limit) && there(rays[own + SIDE + 1u])) o = int2(1, 1);
        if (within(int2(pixel) + int2(-1, 0), limit) && there(rays[own - 1u])) o = int2(-1, 0);
        if (any(o != 0))
        {
            const int3 p = int3(int2(pixel) + o, 0);
            const float3 c = times(shown(radiance.Load(p).xyz, gains.x), gains.x);
            const float3 mixed = (dimmed(c, toneOf(c, knee)) + now) * (hasOwn ? 0.5f : 1.0f);
            [unroll] for (uint i = 0; i < N; i++) if (!traced[i] || !hasOwn) colour[i] = mixed;
            if (!hasOwn) hit = distanceOf(hitDistance.Load(p).x);
        }
    }

    if (frame[39].y != 0u)
    {
        // Where the mirrored points were, and which way the surface mirrors.
        const float4 h0 = asfloat(history[26]), h1 = asfloat(history[27]), h2 = asfloat(history[28]), h3 = asfloat(history[29]);
        int2 was[4];
        float3 mirror[N];
        [unroll] for (uint i = 0; i < 4; i++)
        {
            const float3 p = times(ray[i], away[i] + hit);
            const float w = rcp(h3.w + mad(h2.w, p.z, mad(h1.w, p.y, times(h0.w, p.x))));
            const float x = mulz(h3.x + mad(h2.x, p.z, mad(h1.x, p.y, times(h0.x, p.x))), w);
            const float y = mulz(h3.y + mad(h2.y, p.z, mad(h1.y, p.y, times(h0.y, p.x))), w);
            was[i] = int2(round(float2(mad(size.x, mad(x, 0.5f, 0.5f), -0.5f), mad(mad(y, -0.5f, 0.5f), size.y, -0.5f))));
        }
        [unroll] for (uint i = 0; i < N; i++)
        {
            const float3 v = back[i], n = normal[i];
            const float k = mad(mad(-v.z, n.z, mad(-v.x, n.x, -times(v.y, n.y))), -2.0f, -0.0f);
            mirror[i] = float3(mad(k, n.x, -v.x), mad(k, n.y, -v.y), mad(k, n.z, -v.z));
        }

        // The places: 0 to N - 1 are the pixels' own, then the nine around. Around whose the title draws from a hash of the step alone.
        static const uint WHOSE[9] = { 2, 0, 0, 0, 0, 3, 0, 0, 1 };
        const uint PLACES = N + 9u;
        const uint2 limit = uint2(ceil(size.xy));
        const int stride = int(uint(ceil(mulz(size.x, exactly(raySize.x)))));
        const uint2 whole = uint2(round(float2(mulz(size.x, asfloat(raySize.z)), mulz(size.y, asfloat(raySize.w)))));
        int2 place[PLACES];
        bool good[PLACES];
        float3 texel[PLACES];
        [unroll] for (uint i = 0; i < N; i++)
        {
            place[i] = was[i];
            good[i] = within(was[i], limit);
        }
        [unroll] for (uint i = 0; i < 9; i++)
        {
            int2 p = was[WHOSE[i]] + int2(int(i / 3u) - 1, int(i % 3u) - 1) * stride;
            bool in_ = within(p, limit);
            if (N != 1u)
            {
                // The pixel of the 2 x 2 that had the ray then. (Halved as whole numbers: PoolBoyVI, VODKA #1285.)
                const uint2 even = (uint2(p) >> 1) * whole;
                p = int2(even + tracedAt(even, frame[34].zw));
                in_ = in_ && within(p, limit);
            }
            place[N + i] = p;
            good[N + i] = in_;
        }
        [unroll] for (uint i = 0; i < PLACES; i++)
        {
            // A bit for each tile of 16 x 16 pixels that had water.
            const uint2 tile = uint2(place[i]) >> 4;
            const uint mask = historyMask.Load(int3(tile.x >> 3, tile.y >> 2, 0)).x;
            texel[i] = historyData.Load(int3(place[i], 0)).xyz;
            good[i] = good[i] && (mask >> ((tile.y & 3u) << 3 | (tile.x & 7u)) & 1u) != 0u;
        }

        float best[N];
        int2 from[N];
        [unroll] for (uint i = 0; i < N; i++)
        {
            from[i] = was[i];
            best[i] = -1.0f;
            if (good[i])
            {
                const float3 n = normalOf(texel[i]), v = 0.0f - back[i];
                const float k = along(v, n) * 2.0f;
                best[i] = along(mirror[i], float3(mad(-n.x, k, v.x), mad(-n.y, k, v.y), mad(-k, n.z, v.z)));
            }
        }
        [unroll] for (uint c = N; c < PLACES; c++)
        {
            // (With one ray a pixel, all nine without a branch are the faster.)
            if (good[c] || N == 1u)
            {
                const float2 p = asfloat(uint2(place[c]) | 0x4b000000u) - 8388607.5f;
                const float3 e = rayOf(view, float2(mad(p.x * 2.0f, size.z, -1.0f), mad(mad(p.y, -2.0f, -0.0f), size.w, 1.0f)));
                const float r = rsqrt(mad(e.z, e.z, mad(e.x, e.x, e.y * e.y)));
                const float3 n = normalOf(texel[c]);
                const float k = along(times(e, r), n) * 2.0f;
                const float3 m = float3(mad(r, e.x, -times(n.x, k)), mad(r, e.y, -times(n.y, k)), mad(r, e.z, -times(k, n.z)));
                [unroll] for (uint i = 0; i < N; i++)
                {
                    const float s = along(mirror[i], m);
                    const bool better = good[c] && s > best[i];
                    from[i] = better ? place[c] : from[i];
                    best[i] = better ? s : best[i];
                }
            }
        }

        // The spread of the colours around.
        const float3 c0 = colour[0];
        Sums s;
        s.count = 1.0f;
        s.sum.y = mad(0.25f, c0.z + c0.x, 0.5f * c0.y);
        s.sum.g = mad(-0.25f, c0.z, mad(c0.y, 0.5f, -(0.25f * c0.x)));
        s.sum.o = (c0.x - c0.z) * 0.5f;
        s.squares.y = s.sum.y * s.sum.y;
        s.squares.g = s.sum.g * s.sum.g;
        s.squares.o = s.sum.o * s.sum.o;
        [unroll] for (int n = 0; n < 9; n++) take(s, n, int(own));

        const float part = rcp(s.count), wide = asfloat(frame[8].w);
        const float3 mid = float3(times(part, s.sum.y), times(part, s.sum.g), times(part, s.sum.o));
        const float3 off = float3(sqrt(abs(mad(part, s.squares.y, turned(mid.x * mid.x)))), sqrt(abs(mad(part, s.squares.g, turned(mid.y * mid.y)))),
                                  sqrt(abs(mad(part, s.squares.o, turned(mid.z * mid.z)))));
        const float3 top = float3(mad(wide, off.x, mid.x), mad(wide, off.y, mid.y), mad(wide, off.z, mid.z));
        const float3 low = float3(mad(part, s.sum.y, -times(wide, off.x)), mad(part, s.sum.g, -times(wide, off.y)), mad(part, s.sum.o, -times(wide, off.z)));
        const float3 mean = float3(times(part, -turned(s.sum.o + s.sum.y) - s.sum.g), times(part, s.sum.g + s.sum.y), times(part, s.sum.y - (s.sum.o + s.sum.g)));

        const float gain = asfloat(prevExposure.Load((shifts >> 2) & 12u));
        const bool loose = frame[10].x == 0u;
        [unroll] for (uint i = 0; i < N; i++)
        {
            float3 old = historyAux.Load(int3(from[i], 0)).xyz;
            const bool has = -1.0f < best[i] && lit(old);
            old = shown(old, gain);
            float3 to = mean;
            if (has)
            {
                const float3 c = times(old, gain);
                const float tone = toneOf(c, knee);
                to = dimmed(c, tone);
                if (!loose)
                {
                    const float y = mad(0.25f, tone == 0.0f ? 0.0f : times(tone, times(gain, old.z + old.x)), 0.5f * to.y);
                    const float g = mad(-0.25f, to.z, mad(to.y, 0.5f, -(0.25f * to.x)));
                    const float o = tone == 0.0f ? 0.0f : times(times(gain, (old.x - old.z) * 0.5f), tone);
                    const float3 v = float3(y, g, o), held = max(min(v, low), min(max(v, low), top));
                    to = float3(-turned(held.z + held.x) - held.y, held.y + held.x, held.x - (held.z + held.y));
                }
            }
            // A pixel without a ray in this frame keeps the history as it is.
            colour[i] = has && !traced[i] ? to : mad(0.5f, to - colour[i], colour[i]);
        }
    }

    // Out of the tone map, in the picture's own format.
    const bool plain = frame[42].x == 0u;
    RWTexture2D<float4> picture = ResourceDescriptorHeap[slotOf(plain ? 64u : 72u)];
    [unroll] for (uint i = 0; i < N; i++)
    {
        const float3 c = colour[i];
        const float f = rcp(mad(-lumaOf(c), knee, 1.0f));
        float3 v = dimmed(float3(c.x == 0.0f ? 0.0f : times(c.x, f), c.y == 0.0f ? 0.0f : times(c.y, f), c.z == 0.0f ? 0.0f : times(c.z, f)), gains.y);
        if (!(abs(seen[i]) > 0.0f)) v = 0.0f;
        picture[at + uint2(i & 1u, i >> 1)] = plain ? float4(v, 0.0f) : asfloat(shared9(v)).xxxx;
    }
}

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 lane : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    // A tile is 16 x 16 pixels: one group where a ray stands for 2 x 2 of them, four where each has its own.
    // (Nerr/larp-nerr f73e22b, via aqu1nex, VODKA #533.)
    const bool sparse = asfloat(frame[2].x) < asfloat(frame[5].x);
    const uint number = group.x + ud[2].z, quarter = sparse ? 0u : number & 3u;
    const uint tile = WaveReadLaneFirst(asuint(tiles.Load(min(sparse ? number : number >> 2, 0x7ffffffu)).x));
    const uint2 corner = uint2(tile & 65535u, tile >> 16) + uint2((quarter & 1u) << 3, (quarter >> 1) << 3);

    // The group's 8 x 8 rays and two more on each side. (Beyond the picture a load gives noughts, which is no colour.)
    const float gain = asfloat(exposure.Load((ud[2].w & 3u) << 2)), knee = kneeOf();
    Texture2D<uint4> rayIds = ResourceDescriptorHeap[slotOf(24u)];
    [unroll] for (uint k = 0; k < 3; k++)
    {
        const uint n = index + 64u * k;
        if (n < SIDE * SIDE)
        {
            const uint row = (n * 171u) >> 11;   // n / 12
            const int3 p = int3(corner - 2u + uint2(n - row * SIDE, row), 0);
            const uint id = rayIds.Load(p).x;
            const float3 colour = radiance.Load(p).xyz;
            float4 ray = EMPTY;
            if ((id & NOT_TRACED) == 0u && lit(colour)) ray = packed(colour, gain, knee);
            rays[n] = ray;
        }
    }
    GroupMemoryBarrierWithGroupSync();

    const uint2 pixel = corner + lane.xy;
    const uint own = (lane.y + 2u) * SIDE + lane.x + 2u;
    if (sparse) resolve<4>(pixel, pixel << 1, own);
    else resolve<1>(pixel, pixel, own);
}
