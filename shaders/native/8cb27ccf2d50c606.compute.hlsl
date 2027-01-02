// Probe-radiance tile update, one 8x8 octahedral tile per group.
// BINDS: 2c0323276486eb40
// Preserve both grid walks, list traversal, and moment accumulation order.
// The first walk avoids zero-weight visibility queries. Two 32-lane waves
// exchange the final clamp count through a single shared word.
// What the second walk needs of an entry is the same for all 64 lanes. One lane
// describes one entry for the group ahead of the walk, and every lane adds the
// descriptions up in the order of the lists.
// Keep the group's memory below 4096 bytes: an RTX 4080 loses 7 % above that.
// How long a probe remembers is not the title's rule but Denny's ("42-calmer-and-quick", GPL-3.0-or-later):
// - at least one whole round of 32 frames, unless the title wants next to none;
// - four frames when nearly all directions change the same way (a lamp goes on or out, a door opens);
// - in clutter, where few probes look at the same place, the memory is not cut to the range of this frame's few rays.
// What is kept is a mean with weights above zero and at most 31 parts in 32 of the old: no pattern can grow in it.
// shaders/replace/8cb27ccf2d50c606.compute.hlsl has the same rules, for cards other than NVIDIA's.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 8cb27ccf2d50c606.compute.dxil shaders/native/8cb27ccf2d50c606.compute.hlsl

cbuffer UserData : register(b0) { uint4 ud[2]; };
cbuffer Parameters : register(b128, space1) { uint4 P[4096]; };
ByteAddressBuffer frame    : register(t130, space1);
ByteAddressBuffer grid     : register(t128, space1);
ByteAddressBuffer scaleB   : register(t131, space1);
ByteAddressBuffer exposure : register(t129, space1);
ByteAddressBuffer tables   : register(t252, space1);
ByteAddressBuffer tiles    : register(t0, space2);
ByteAddressBuffer lists    : register(t1, space2);
Texture2D<float4> radiance : register(t2, space2);
Texture2D<float4> hitDist  : register(t3, space2);
Buffer<float4> entryRgbe   : register(t4, space2);
Buffer<float4> entryAux    : register(t5, space2);
Buffer<float4> entryKey    : register(t6, space2);
Buffer<float4> tileRgbe    : register(t7, space2);
Texture2D<float4> probeRgb : register(t8, space2);
Texture2D<float4> probeDist: register(t9, space2);
Texture2D<float4> one      : register(t10, space2);
Texture2D<float4> jitter   : register(t11, space2);
RWBuffer<float4> tileState : register(u0, space2);
RWBuffer<float4> tilePack  : register(u1, space2);
RWBuffer<float4> tileCount : register(u2, space2);
SamplerState smp : register(s0, space0);

// What every entry of the second walk is held against.
struct Tile
{
    float3 m0, m1, m2;       // projection rows
    float3 at;               // world position of the probe
    float2 scale, ndc, size; // of a pixel, of the probe, of the grid under the weight
    float depth, inverse;
};

// An entry of the second walk as every lane needs it.
struct Entry
{
    float4 q0; // depth weight (-1: no entry), weight, way from the probe in x and y
    float4 q1; // t1134, t1127, t1131, the way in z
    float4 q2; // t1124, t1126, ex, ez
    float4 q3; // ew, facing for the summary, unused, atlas index
};

groupshared float4 nbr[64]; // w is unused
groupshared uint otherClamped;
groupshared float historyKey;
groupshared uint historyMask;

// First the first entries of the 25 or 9 cells around the probe, in the order of
// the walk, then the others in the list of the probe's own cell.
static const uint ENTRIES = 38u;
groupshared float4 entry[ENTRIES * 4u];
// For the tile's summary: facing times weight and the normalized colour of a
// cell's first entry. All zero where it takes nothing, which adds nothing.
groupshared float4 entrySum[25];
groupshared float moment[7];
// Of each wave: how its directions changed, that squared, and their weight.
groupshared float3 turned[2];
groupshared Tile walk;

static const float K2_255 = asfloat(0x3c008081u);
static const float LUM_R = asfloat(0x3e59999au);
static const float LUM_G = asfloat(0x3f372474u);
static const float LUM_B = asfloat(0x3d93a92au);

// v_mul_legacy_f32: zero when either operand is zero.
float lm2(float a, float b) { return (a == 0.0f || b == 0.0f) ? 0.0f : a * b; }
// The translation checks only `a` where the other operand cannot be zero.
float lm1(float a, float b) { return a == 0.0f ? 0.0f : a * b; }
// lm2 with an FMad(a, b, -0) product (bitwise a * b), where DXC would otherwise move a
// later constant factor into the product and reassociate it.
float lm2x(float a, float b) { return select(a == 0.0f || b == 0.0f, 0.0f, mad(a, b, -0.0f)); }
// sqrt above 1, the value itself otherwise (both computed, then selected).
float sq1(float x) { float r = sqrt(x); return 1.0f < x ? r : x; }

// The five-bit RGBE exponent gives exact, positive powers of two from 2^-24 to 2^7.
float rgbeScale(uint rgbe) { return asfloat(((rgbe >> 27) + (127u - 24u)) << 23); }

float atanPoly(float t)
{
    float p = mad(t, asfloat(0xbccdf082u), asfloat(0x3d2ba368u));
    p = mad(p, t, asfloat(0x3db4962eu));
    p = mad(p, t, asfloat(0xbe7d450eu));
    p = mad(p, t, asfloat(0x3bc9c25au));
    return mad(p, t, asfloat(0x3f22dfbeu));
}

// Octahedral coordinates of direction (x, y, z): u = px + py, v = px - py, in [-1, 1].
void octa(float x, float y, float z, out float u, out float v)
{
    float ax = abs(x), ay = abs(y);
    float hi = max(ax, ay), lo = min(ax, ay);
    // Components are bounded frame rotations. The epsilon keeps the reciprocal
    // finite and positive at the pole, and lo is an absolute value.
    float t = lo * (1.0f / (asfloat(0x1f800000u) + hi));
    float q = atanPoly(t);
    float a1 = mad(-q, t, asfloat(0x3f7fffbcu));
    float a2 = mad(q, t, asfloat(0x36887c4bu));
    float a = (ax < ay) ? a1 : a2;
    float s = sqrt(1.0f - abs(z));
    float m0 = mad(-a, s, 1.0f);
    float m1 = mad(s, -a, s);
    float m2 = 1.0f - m1;
    // t is in [0, 1.001] including reciprocal rounding. Horner bounds
    // give 0.38 < q < 0.65, so both a1 and a2 are strictly positive.
    // At either pole sqrt(1 - abs(z)) is +0, so a * s already returns +0.
    float m3 = a * s;
    bool neg = 0.0f > z;
    uint w0 = asuint(neg ? m0 : m1);
    uint w1 = asuint(neg ? m2 : m3);
    float px = asfloat(w0 ^ (asuint(x) & 0x80000000u));
    float py = asfloat(w1 ^ (asuint(y) & 0x80000000u));
    u = py + px;
    v = px - py;
}

// Everything here is uniform over the tile.
Entry describe(Tile t, uint3 e, uint idx)
{
    float ey = asfloat(e.y);
    float hx1 = 0.5f + float(e.x & 8191u);
    float hy1 = 0.5f + float((e.x >> 13) & 8191u);
    float t1181 = t.size.x * mad(hx1, t.scale.x, -t.ndc.x);
    float t1186 = t.size.y * mad(hy1, t.scale.y, -t.ndc.y);
    float e0 = mad(K2_255, float((e.z >> 8) & 255u), -1.0f);
    float e1 = mad(K2_255, float(e.z & 255u), -1.0f);
    float e2 = mad(K2_255, float((e.z >> 16) & 255u), -1.0f);
    float er = rsqrt(mad(e2, e2, mad(e1, e1, e0 * e0)));
    float ew = e1 * er;
    float ex = e0 * er;
    float ez = e2 * er;
    float d1139 = abs(ey - t.depth);
    float t1139 = t.inverse == 0.0f ? 0.0f : d1139 * t.inverse;
    float t1145 = saturate(mad(t1139, -4.0f, 1.0f));
    float t1192 = lm1(t1145, 1.0f / mad(t1181, t1181, mad(t1186, t1186, 1.0f)));
    float esg = ez >= 0.0f ? 1.0f : -1.0f;
    float ra2 = 1.0f / mad(e2, er, esg);
    float t1119 = ex * ra2;
    float t1124 = ew * t1119;
    float t1126 = mad(t1119, ex, -esg);
    float t1127 = t1124 * esg;
    float t1130 = ew * ra2;
    float t1131 = ew * esg;
    float t1134 = mad(t1130, t1131, -1.0f);
    float vX = mad(t.scale.x * hx1, 2.0f, -1.0f);
    float vY = mad(t.scale.y * hy1, -2.0f, 1.0f);
    float epx = lm2(ey, mad(t.m0.x, vX, mad(t.m0.y, vY, t.m0.z)));
    float epy = lm2(ey, mad(t.m1.x, vX, mad(t.m1.y, vY, t.m1.z)));
    float epz = lm2(ey, mad(t.m2.x, vX, mad(t.m2.y, vY, t.m2.z)));
    Entry o;
    o.q0 = float4(t1145, t1192, epx - t.at.x, epy - t.at.y);
    o.q1 = float4(t1134, t1127, t1131, epz - t.at.z);
    o.q2 = float4(t1124, t1126, ex, ez);
    o.q3 = float4(ew, 0.0f, 0.0f, asfloat(idx));
    return o;
}

// Cosine between the way from the probe to a hit and the lane's direction. With a
// normal squared length all factors are finite and the reciprocal is not zero, so
// the legacy products are plain ones but for the sign of a zero, which the callers'
// subtraction from a constant and saturate drop. Any other length takes the guards.
float cosine(float3 h, float3 dir)
{
    float h2 = mad(h.z, h.z, mad(h.y, h.y, h.x * h.x));
    float hr = rsqrt(h2);
    // Precise, or a driver may factor hr out of the sum and round otherwise.
    precise float3 g = h * hr;
    precise float gd = g.x * dir.y;
    float c = mad(g.z, dir.z, mad(g.y, dir.x, gd));
    [branch]
    if (asuint(h2) - 0x00800000u >= 0x7f000000u)
        c = mad(lm2(h.z, hr), dir.z, mad(lm2(h.y, hr), dir.x, lm2(lm2(h.x, hr), dir.y)));
    return c;
}

// The second walk's sums.
struct Sums
{
    float A1, Wsum;
    float R, G, B, R2, G2, B2, Rw, Gw, Bw;
};

// Adds an entry. No component of a decoded normal is zero, so no term of its frame
// is, and a direction has at most two zero components: the sign of a zero product
// never reaches ux, uy or uz, and their products need no zero test.
void gather(inout Sums s, Entry e, float3 dir, float ownHit, float exposed, float lum, float2 tsz)
{
    float t1145 = e.q0.x;
    uint idx = asuint(e.q3.w);
    float t1192 = e.q0.y;
    float t1295 = dir.x * e.q1.x;
    float t1298 = dir.x * e.q2.x;
    float t1301 = dir.x * e.q3.x;
    float ux = mad(e.q1.z, dir.z, mad(e.q1.y, dir.y, t1295));
    float uy = mad(e.q2.z, dir.z, mad(e.q2.y, dir.y, t1298));
    float uz = mad(e.q2.w, dir.z, mad(e.q2.z, dir.y, t1301));
    float ou1, ov1;
    octa(ux, uy, uz, ou1, ov1);
    float tyb = float((idx >> 5) & 134217720u);
    float u1 = mad(ou1, 4.0f, 4.0f);
    float v1 = mad(ov1, 4.0f, 4.0f);
    float txb = float((idx << 3) & 2040u);
    float3 smpc = radiance.SampleLevel(smp, float2(tsz.x * (min(max(u1, 0.5f), 7.5f) + txb),
                                                  tsz.y * (min(max(v1, 0.5f), 7.5f) + tyb)), 0.0f).xyz;
    // Issue the conditional hit load before consuming the radiance sample.
    float wu = 0.0f < uz ? t1145 : 0.0f;
    float t1457 = 0.0f;
    // Zero depth weight makes t1192 +0. Saturate maps NaN
    // to zero, so lm1(occ, +0) is +0 for every possible hit.
    [branch]
    if (wu != 0.0f)
    {
        float hd = min(ownHit, hitDist.Load(int3(((idx << 3) & 2040u) + uint(min(7.0f, u1)),
                                                ((idx >> 5) & 134217720u) + uint(min(7.0f, v1)), 0)).x);
        float hx2 = mad(hd, dir.y, e.q0.w);
        float hy2 = mad(hd, dir.x, e.q0.z);
        float hz2 = mad(hd, dir.z, e.q1.w);
        float cosg = cosine(float3(hx2, hy2, hz2), dir);
        float occ = saturate(asfloat(0x419ffffeu) * (asfloat(0xbf733333u) + cosg));
        t1457 = select(occ == 0.0f, 0.0f, occ * t1192);
    }
    float sG = lm2(exposed, smpc.y);
    float sR = lm2(exposed, smpc.x);
    float sB = lm2(exposed, smpc.z);
    float iw = 1.0f / mad(mad(LUM_B, sB, mad(LUM_R, sR, LUM_G * sG)), lum, 1.0f);
    // t1457 is finite: only its own zero can meet a non-finite reciprocal.
    float t1462 = lm1(t1457, iw);
    // t1145 is saturated (NaN becomes zero). Multiplication by
    // the hemisphere's 0/1 mask is exact, and A1 starts at one.
    s.A1 += wu;
    s.Wsum = mad(t1457, iw, s.Wsum);
    s.Rw = mad(t1462, sR, s.Rw);
    s.Gw = mad(t1462, sG, s.Gw);
    s.Bw = mad(t1462, sB, s.Bw);
    s.G = mad(wu, sG, s.G);
    s.R = mad(wu, sR, s.R);
    s.B = mad(wu, sB, s.B);
    s.B2 = mad(sB * sB, wu, s.B2);
    s.R2 = mad(sR * sR, wu, s.R2);
    s.G2 = mad(sG * sG, wu, s.G2);
}

[WaveSize(32)]
[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID, uint gi : SV_GroupIndex)
{
    uint tile = gid.x + ud[1].z;
    uint shifts = ud[1].w;
    uint tsh = (shifts >> 28) & 12u;
    uint tlim = 2147483584u - tsh;
    uint3 rec = tiles.Load3(min(tile * 12u, tlim) + tsh);
    float depth = asfloat(rec.y);
    if (depth < 0.0f)
        return;
    uint tx = gtid.x, ty = gtid.y;

    // Probe normal and its orthonormal frame.
    float n0 = mad(K2_255, float((rec.z >> 8) & 255u), -1.0f);
    float n1 = mad(K2_255, float(rec.z & 255u), -1.0f);
    float n2 = mad(K2_255, float((rec.z >> 16) & 255u), -1.0f);
    float rn = rsqrt(mad(n2, n2, mad(n1, n1, n0 * n0)));
    float fz = n2 * rn;
    float fx = n0 * rn;
    float fy = n1 * rn;
    float sgn = fz >= 0.0f ? 1.0f : -1.0f;
    float ra = 1.0f / mad(n2, rn, sgn);
    float bx = fx * ra;
    float by = fy * ra;
    float sy = fy * sgn;
    float bxy = fy * bx;
    float t186 = mad(by, sy, -1.0f);
    float t188 = mad(bx, fx, -sgn);
    float t189 = sgn * bxy;

    // Probe texel position and world position.
    uint px0 = rec.x & 8191u;
    uint py0 = (rec.x >> 13) & 8191u;
    float hy = 0.5f + float(py0);
    float hx = 0.5f + float(px0);
    float2 scale = frame.Load<float2>(76u + ((shifts >> 2) & 12u));
    float3 m0 = frame.Load<float3>(16u + ((shifts >> 2) & 12u));
    float3 m2 = frame.Load<float3>(40u + ((shifts >> 2) & 12u));
    float3 m1 = frame.Load<float3>(28u + ((shifts >> 2) & 12u));
    float ndcY0 = scale.y * hy;
    float ndcX0 = scale.x * hx;
    float vy = mad(ndcY0, -2.0f, 1.0f);
    float vx = mad(ndcX0, 2.0f, -1.0f);
    float wpx = lm2(depth, mad(m0.x, vx, mad(m0.y, vy, m0.z)));
    float wpy = lm2(depth, mad(m1.x, vx, mad(m1.y, vy, m1.z)));
    float wpz = lm2(depth, mad(m2.x, vx, mad(m2.y, vy, m2.z)));

    // This lane's octahedral direction.
    float ox = mad(0.25f, float(tx), -0.875f);
    float oy = mad(0.25f, float(ty), -0.875f);
    float ou = (ox + oy) * 0.5f;
    float ov = (ox - oy) * 0.5f;
    // These are exact eighths. |ou| + |ov| = max(|ox|, |oy|) <= 7/8.
    float t151 = max(abs(ox), abs(oy));
    float ang = asfloat(0x3f490fdbu) * mad(abs(ov) - abs(ou), 1.0f / t151, 1.0f);
    uint ybase = (tile >> 5) & 134217720u;
    uint xbase = (tile << 3) & 2040u;
    uint2 pixel = uint2(xbase | tx, ybase + ty);
    float dz = mad(-t151, t151, 1.0f);
    uint3 dims = grid.Load3(1796u + ((shifts & 3u) << 2));
    float2 jit = jitter.Load(int3(px0, py0, 0)).xy;
    float sq = sqrt(mad(-t151, t151, 2.0f));
    float ownHit = hitDist.Load(int3(pixel, 0)).x;
    // ang is in [0, pi/2] up to rounding, so both trunc(turn) and round(turn) are zero.
    float turn = mad(ang, asfloat(0x3e22f983u), -0.0f);
    float rad = turn * asfloat(0x40c90fdbu);
    float rr = sq * t151;
    uint cb = asuint(cos(rad)) & 0x7fffffffu;
    // The exact eighths cancel to +0 on the diagonals.
    float dx = asfloat(cb | (asuint(ou) & 0x80000000u));
    uint sb = asuint(sin(rad)) & 0x7fffffffu;
    float dy = asfloat(sb | (asuint(ov) & 0x80000000u));
    float cut = asfloat(P[7].x);
    int count = asint(P[31].y);
    float zbias = asfloat(P[16].w);
    float3 c23 = asfloat(P[23].xyz);
    float rdx = lm1(dx, rr);
    float rdy = lm1(dy, rr);
    // sy and t189 are products of nonzero decoded normal components and frame factors.
    float t283 = lm1(rdx, sy);
    // For every decoded normal, |z| > 0.002. The product in t186 (also
    // t519 and t1134) is y*y/(1+|z|) <= 1-|z| before rounding, so the
    // subtraction cannot round to zero. Keep the direction's zero test.
    float t292 = lm1(rdx, t186);
    float t296 = lm1(rdx, t189);
    float W = float(dims.x);
    float H = float(dims.y);
    float invCut = 1.0f / (1.0f - cut);
    float fade = isinf(invCut) ? asfloat(asuint(invCut) & 0x7fffffffu) : invCut;
    float dirX = mad(fy, dz, mad(rdy, bxy, t292));
    float dirY = mad(fx, dz, mad(rdy, t188, t296));
    float dirZ = mad(fz, dz, mad(fx, rdy, t283));
    float jx = lm2(scale.x, jit.x + hx);
    float jy = lm2(scale.y, jit.y + hy);
    int cx0 = int(mad(W, jx, -0.5f));
    int cy0 = int(mad(H, jy, -0.5f));
    float iz = 1.0f / max(asfloat(0x3727c5acu), depth);
    uint listLimit = min(uint(count), 4096u);
    uint cellStride = dims.x * dims.y;
    uint lsh = (shifts >> 26) & 12u;
    uint llim = 2147483584u - lsh;

    uint q1, q2;
    if (dims.z != 0u)
    {
        // hx and hy are exact half-integers below 8192. For D <= 8192,
        // reciprocal and multiply rounding together shift the numerator
        // by < 0.01, well inside the half-unit margin to any multiple of D.
        // For larger D both quotients are strictly below one.
        float invCell = 1.0f / float(dims.z);
        q1 = uint(hx * invCell);
        q2 = uint(hy * invCell);
    }
    else
    {
        q1 = max(px0, 1u) + 1u;
        q2 = max(py0, 1u) + 1u;
    }

    // First walk: the 2x2 cells around the probe, each cell's list in order.
    float a384 = 0.0f, a385 = 0.0f, a386 = 0.0f, a387 = 0.0f;
    float a388 = 0.0f;
    float a389 = 0.0f, a390 = 0.0f, a391 = 0.0f, a392 = 0.0f, a393 = 0.0f, a394 = 0.0f;
    float a395 = 0.0f;
    {
        uint cell = 0u;
        uint k = 0u;
        [loop]
        for (;;)
        {
            int cx = int(cell >> 1) + cx0;
            int cy = int(cell & 1u) + cy0;
            bool more = false;
            if ((cy | cx) >= 0 && uint(cx) < dims.x && uint(cy) < dims.y && count > 0)
            {
                uint idx = dims.x * uint(cy) + uint(cx) + cellStride * k;
                uint3 e = lists.Load3(min(idx * 12u, llim) + lsh);
                float ey = asfloat(e.y);
                if (!(ey < 0.0f))
                {
                    uint key = asuint(entryKey[min(idx, 134217727u)].x);
                    uint aux = asuint(entryAux[min(idx, 134217727u)].x);
                    float hy1 = 0.5f + float((e.x >> 13) & 8191u);
                    float hx1 = 0.5f + float(e.x & 8191u);
                    float edepth = zbias + ey;
                    // A live cell implies both grid dimensions are positive.
                    float t448 = H * mad(scale.y, -hy1, ndcY0);
                    float t453 = W * mad(scale.x, -hx1, ndcX0);
                    float d460 = abs(ey - depth);
                    float d464 = abs(edepth - depth);
                    // Scaling by the same positive reciprocal preserves the minimum.
                    float m476 = select(iz == 0.0f, 0.0f, min(d460, d464) * iz);
                    float t468 = mad(0.25f, mad(t453, t453, t448 * t448), 1.0f);
                    float t491 = saturate(mad(m476, -4.0f, 1.0f));
                    a391 = t491 + a391;
                    a392 = mad(float(key), t491, a392);
                    float e0 = mad(K2_255, float((e.z >> 8) & 255u), -1.0f);
                    float e1 = mad(K2_255, float(e.z & 255u), -1.0f);
                    float e2 = mad(K2_255, float((e.z >> 16) & 255u), -1.0f);
                    float er = rsqrt(mad(e2, e2, mad(e1, e1, e0 * e0)));
                    float ez = e2 * er;
                    float ex = e0 * er;
                    float t485 = fx * ex;
                    float t492 = 1.0f / t468;
                    float ew = e1 * er;
                    float t498 = mad(fz, ez, mad(fy, ew, t485));
                    float t502 = lm1(t491, t492);
                    float t507 = max(0.0f, t498);
                    a395 = mad(t507, t491, a395);
                    float w720 = t507 * t491; // finite nonnegative weights
                    a393 = mad(float(aux), w720, a393);
                    if (((e.x >> 26) & 1u) != 0u && k == 0u)
                    {
                        uint rgbe = asuint(entryRgbe[min(idx, 134217727u)].x);
                        float w529 = lm2(t502, t507);
                        a387 = mad(t502, t507, a387);
                        float ex2 = rgbeScale(rgbe);
                        // lm2 already supplies +0 and the RGBE scale is finite and positive.
                        float w547 = w529 * ex2;
                        a385 = mad(w547, float(rgbe & 511u), a385);
                        a386 = mad(w547, float((rgbe >> 9) & 511u), a386);
                        a384 = mad(w547, float((rgbe >> 18) & 511u), a384);
                    }
                    float esg = 0.0f <= ez ? 1.0f : -1.0f;
                    float t503 = 1.0f / mad(e2, er, esg);
                    float t505 = esg * ew;
                    float t511 = ex * t503;
                    float t514 = t503 * ew;
                    float t518 = t511 * ew;
                    float t519 = mad(t514, t505, -1.0f);
                    float t521 = mad(t511, ex, -esg);
                    float t522 = esg * t518;
                    float t563 = dirX * t519;
                    float t566 = dirX * t518;
                    float t569 = dirX * ew;
                    float ux = mad(t505, dirZ, mad(t522, dirY, t563));
                    float uy = mad(ex, dirZ, mad(t521, dirY, t566));
                    float uz = mad(ez, dirZ, mad(ex, dirY, t569));
                    float ou1, ov1;
                    octa(ux, uy, uz, ou1, ov1);
                    uint ox1 = min(7u, uint(mad(ou1, 4.0f, 4.0f)));
                    uint oy1 = min(7u, uint(mad(ov1, 4.0f, 4.0f)));
                    uint2 et = uint2(((idx << 3) & 2040u) | ox1, ((idx >> 5) & 134217720u) | oy1);
                    // Depth rejection is tile-uniform. t502 is +0 on rejection
                    // and saturate makes vis finite for any hit. Keep the RGB
                    // MADs even then, including their non-finite behavior.
                    float3 pc = probeRgb.Load(int3(et, 0)).xyz;
                    float w724 = 0.0f;
                    [branch] if (t502 != 0.0f)
                    {
                        float pd = probeDist.Load(int3(et, 0)).x;
                        float ndcX1 = scale.x * hx1;
                        float ndcY1 = scale.y * hy1;
                        float vY = mad(ndcY1, -2.0f, 1.0f);
                        float vX = mad(ndcX1, 2.0f, -1.0f);
                        float3 c22 = asfloat(P[22].xyz);
                        float ewz = mad(c23.x, vX, mad(c23.y, vY, c23.z));
                        float ewy = mad(c22.x, vX, mad(c22.y, vY, c22.z));
                        float3 c21 = asfloat(P[21].xyz);
                        float ewx = mad(c21.x, vX, mad(c21.y, vY, c21.z));
                        float hd = min(ownHit, pd);
                        float hx2 = mad(hd, dirY, mad(ewy, edepth, -wpy));
                        float hy2 = mad(hd, dirX, mad(ewx, edepth, -wpx));
                        float hz2 = mad(hd, dirZ, mad(ewz, edepth, -wpz));
                        float cosg = cosine(float3(hx2, hy2, hz2), float3(dirX, dirY, dirZ));
                        // Where a legacy product is zero, a plain one is zero
                        // or NaN, and saturate makes both zero.
                        float vis = saturate(fade * (cosg - cut));
                        float w718 = t502 * vis;
                        w724 = 0.0f < uz ? w718 : 0.0f;
                        a394 += w724;
                    }
                    a388 = mad(w724, pc.z, a388);
                    a389 = mad(w724, pc.y, a389);
                    a390 = mad(w724, pc.x, a390);
                    more = (e.x >> 31) != 0u && k + 1u < listLimit;
                }
            }
            cell += more ? 0u : 1u;
            if (cell == 4u || count <= 0)
                break;
            k = more ? k + 1u : 0u;
        }
    }

    // Normalize the first walk.
    float c5y = asfloat(P[5].y);
    float oneX = one.Load(int3(0, 0, 0)).x;
    float ownScale = scaleB.Load<float>((shifts >> 4) & 12u);
    float2 expo = exposure.Load<float2>(shifts & 12u);
    float3 own = radiance.Load(int3(pixel, 0)).xyz;
    float lum = lm2(c5y, oneX);
    bool pos394 = 0.0f < a394;
    // The two walks accumulate at most 16384 and 4120 bounded weights.
    // Even a zero sum gives a nonzero reciprocal (+inf). Only the
    // numerator needs the legacy zero check for these normalizations.
    float iw394 = 1.0f / a394;
    float g822 = lm2(ownScale, lm1(a390, iw394));
    float g821 = lm2(ownScale, lm1(a389, iw394));
    float g820 = lm2(ownScale, lm1(a388, iw394));
    uint b395 = asuint(a395);
    uint inv395 = asuint(1.0f / a395);
    uint ex395 = ((b395 >> 23) & 255u) - 1u;
    if (ex395 <= 250u)
    {
        uint mx = (b395 & 8388607u) | 8388608u;
        uint mr = (inv395 & 8388607u) | 8388608u;
        float sc = mad(asfloat(inv395 & 0x7fffffffu), asfloat(b395 & 0x7f800000u), -0.0f);
        float est = mad(float(int(mx * mr)), mad(sc, asfloat(0x34000000u), -0.0f), -0.0f);
        uint r846 = inv395 - uint(int(round(est)));
        int e850 = int(mx * ((r846 & 8388607u) | 8388608u)) << 1;
        inv395 = r846 - (e850 > int(mx) ? 1u : 0u) + (e850 < -int(mx) ? 1u : 0u);
    }
    float t862 = mad(a393, asfloat(inv395), 0.5f);
    bool pos387 = !(0.0f >= a387);
    int r = (cellStride <= tile) ? 1 : 2;
    uint t908 = 0.0f < a395 ? uint(t862) : 0u;
    bool pos391 = 0.0f < a391;
    float oG = lm2(expo.x, own.y);
    float oR = lm2(expo.x, own.x);
    float oB = lm2(expo.x, own.z);
    float oW = 1.0f / mad(mad(LUM_B, oB, mad(LUM_R, oR, LUM_G * oG)), lum, 1.0f);

    // The neighbourhood excludes index zero. Use it for lane 0's summary
    // so its RGB values need no live registers across the second walk.
    if (gi == 0u)
    {
        float iw387 = 1.0f / a387;
        float n901 = lm2(ownScale, lm1(a385, iw387));
        float n902 = lm2(ownScale, lm1(a386, iw387));
        float n900 = lm2(ownScale, lm1(a384, iw387));
        nbr[0] = float4(n901, n902, n900, 0.0f); // only read when pos387
        historyKey = lm1(a392, 1.0f / a391); // only read when pos391
        uint flags = rec.z >> 24;
        bool compareKey = pos391 && (flags & 3u) != 1u && (flags & 7u) != 2u;
        historyMask = (compareKey ? 1u : 0u) | (pos387 ? 2u : 0u);
    }
    else
        nbr[gi] = float4(own, 0.0f);

    // Second walk: the (2r+1)^2 cells around the probe's cell. Lists of the other
    // cells contribute their first entry only.
    float s968 = t908 == 0u ? 0.0625f : 0.5f;
    Tile self;
    self.m0 = m0;
    self.m1 = m1;
    self.m2 = m2;
    self.at = float3(wpx, wpy, wpz);
    self.scale = scale;
    self.ndc = float2(ndcX0, ndcY0);
    self.size = float2(s968 * W, s968 * H);
    self.depth = depth;
    self.inverse = iz;
    // Only thread zero writes tileState/tilePack/tileCount. The seven summary
    // moments never feed radiance, A1 or a wave vote. They are summed in list
    // order behind the walk, so that no lane holds them across it.
    bool ownFirst = (rec.x & (1u << 26)) != 0u;
    uint centerLimit = (rec.x >> 31) != 0u ? listLimit : 0u;
    uint cells = r == 1 ? 9u : 25u;
    if (gi == 0u)
        walk = self;
    if (gi < ENTRIES && (gi < cells || gi - cells + 1u < centerLimit))
    {
        // Exact thirds and fifths of the numbers below 9 and 25.
        uint column = r == 1 ? (gi * 11u) >> 5 : (gi * 13u) >> 6;
        int xo = gi < cells ? int(column) - r : 0;
        int yo = gi < cells ? int(gi - column * (r == 1 ? 3u : 5u)) - r : 0;
        uint k = gi < cells ? 0u : gi - cells + 1u;
        int cx = xo + int(q1);
        int cy = yo + int(q2);
        uint idx = dims.x * uint(cy) + uint(cx) + cellStride * k;
        // Reject apron cells before forming a raw load at a wrapped index.
        bool inGrid = (cy | cx) >= 0 && uint(cx) < dims.x && uint(cy) < dims.y && count != 0;
        uint3 e = 0;
        [branch] if (inGrid) e = tiles.Load3(min(idx * 12u, tlim) + tsh);
        Entry o = (Entry)0;
        o.q0.x = -1.0f;
        float4 sum = 0.0f;
        // An entry: a cell inside the grid with a list, not its end marker.
        [branch] if (inGrid && !(asfloat(e.y) < 0.0f))
        {
            o = describe(self, e, idx);
            [branch] if (k == 0u && ownFirst && ((e.x >> 26) & 1u) == 1u)
            {
                uint rgbe = asuint(tileRgbe[min(idx, 134217727u)].x);
                float ex2 = rgbeScale(rgbe);
                float cg = float((rgbe >> 9) & 511u) * ex2;
                float cb2 = float((rgbe >> 18) & 511u) * ex2;
                float cr = float(rgbe & 511u) * ex2;
                float eG = lm2(expo.x, cg);
                float eR = lm2(cr, expo.x);
                float eB = lm2(expo.x, cb2);
                float iw = 1.0f / mad(mad(LUM_B, eB, mad(LUM_R, eR, LUM_G * eG)), lum, 1.0f);
                float facing = saturate(mad(fz, o.q2.w, mad(o.q3.x, fy, o.q2.z * fx)));
                o.q3.y = facing;
                sum = float4(facing == 0.0f ? 0.0f : o.q0.y * facing, lm2(eR, iw), lm2(eG, iw), lm2(eB, iw));
            }
        }
        entry[gi * 4u] = o.q0;
        entry[gi * 4u + 1u] = o.q1;
        entry[gi * 4u + 2u] = o.q2;
        entry[gi * 4u + 3u] = o.q3;
        if (gi < 25u)
            entrySum[gi] = sum;
    }
    GroupMemoryBarrierWithGroupSync();

    float2 tsz = grid.Load<float2>(1812u + ((shifts & 3u) << 2));
    Sums s;
    s.A1 = 1.0f;
    s.B = oB;
    s.G = oG;
    s.R = oR;
    s.R2 = oR * oR;
    s.B2 = oB * oB;
    s.G2 = oG * oG;
    s.Bw = lm2(oB, oW);
    s.Gw = lm2(oG, oW);
    s.Rw = lm2(oR, oW);
    s.Wsum = oW;
    // The second walk treats negative counts as unsigned list lengths.
    {
        float3 dir = float3(dirX, dirY, dirZ);
        uint last = count == 0 ? 0u : cells - 1u;
        uint center = cells >> 1;
        uint cell = 0u, k = 0u;
        // The list of the center ends within the group's share, or may go on behind it.
        [branch] if (centerLimit <= ENTRIES - cells + 1u || entry[ENTRIES * 4u - 4u].x < 0.0f)
        {
            [loop]
            for (;;)
            {
                uint slot = (k == 0u ? cell : cells + k - 1u) * 4u;
                Entry e;
                e.q0 = entry[slot];
                e.q3 = entry[slot + 3u];
                bool live = e.q0.x >= 0.0f;
                if (live && asuint(e.q3.w) != tile)
                {
                    e.q1 = entry[slot + 1u];
                    e.q2 = entry[slot + 2u];
                    gather(s, e, dir, ownHit, expo.x, lum, tsz);
                }
                // Only the center can extend its list, so the last cell always ends the walk.
                bool more = live & (cell == center) & (k + 1u < centerLimit);
                if (cell == last)
                    break;
                cell += more ? 0u : 1u;
                k = more ? k + 1u : 0u;
            }
        }
        else
        {
            [loop]
            for (;;)
            {
                Entry e;
                e.q0 = entry[cell * 4u];
                e.q1 = entry[cell * 4u + 1u];
                e.q2 = entry[cell * 4u + 2u];
                e.q3 = entry[cell * 4u + 3u];
                bool live = e.q0.x >= 0.0f;
                if (k != 0u)
                {
                    // Every lane describes the others itself, from what the group
                    // holds: nothing of this path stays in the registers of the one above.
                    uint2 size = grid.Load2(1796u + ((shifts & 3u) << 2));
                    uint idx = asuint(e.q3.w) + size.x * size.y * k;
                    uint3 other = tiles.Load3(min(idx * 12u, tlim) + tsh);
                    live = !(asfloat(other.y) < 0.0f);
                    e = describe(walk, other, idx);
                }
                if (live && asuint(e.q3.w) != tile)
                    gather(s, e, dir, ownHit, expo.x, lum, tsz);
                bool more = live & (cell == center) & (k + 1u < centerLimit);
                if (cell == last)
                    break;
                cell += more ? 0u : 1u;
                k = more ? k + 1u : 0u;
            }
        }
    }
    float A1 = s.A1, B = s.B, G = s.G, R = s.R, R2 = s.R2, B2 = s.B2, G2 = s.G2;
    float Bw = s.Bw, Gw = s.Gw, Rw = s.Rw, Wsum = s.Wsum;

    bool posW = 0.0f < Wsum;
    float invW = 1.0f / Wsum;
    float nRw = lm2(Rw, invW);
    float nGw = lm2(Gw, invW);
    float nBw = lm2(Bw, invW);
    float g1619 = posW ? nRw : Rw;
    float g1620 = posW ? nGw : Gw;
    float g1925 = posW ? nBw : Bw;

    uint mode = P[2].x;
    bool pack = P[2].w != 0u;
    float t1940 = 0.0f;
    int t1936 = 1;
    bool clamped = false;
    float g2132 = g1620;
    float g2133 = g1925;
    float g2134 = g1619;
    bool lightTurned = false;
    if (mode != 0u)
    {
        // 3x3 neighbourhood in column order. Skip the summary at (0,0) as in the translation.
        float n1776 = A1;
        float nB = B, nG = G, nR = R, nR2 = R2, nB2 = B2, nG2 = G2;
        // Recover the 8x8 lane coordinates from the flattened index
        // here instead of carrying them through both walks.
        uint xStart = (gi & 7u) - 1u, yStart = (gi >> 3) - 1u;
        [unroll]
        for (uint shift = 0u; shift < 18u; shift += 2u)
        {
            // Packed two-bit coordinates in the original column order.
            uint qx = xStart + ((0x2a540u >> shift) & 3u);
            uint qy = yStart + ((0x24924u >> shift) & 3u);
            if (qx < 8u && qy < 8u && (qx | qy) != 0u)
            {
                float3 c = nbr[qy * 8u + qx].xyz;
                n1776 = 1.0f + n1776;
                float pR = lm2(expo.x, c.x);
                float pG = lm2(expo.x, c.y);
                float pB = lm2(expo.x, c.z);
                nB = mad(expo.x, c.z, nB);
                nG = mad(expo.x, c.y, nG);
                nR = mad(expo.x, c.x, nR);
                nG2 = mad(pG, pG, nG2);
                nB2 = mad(pB, pB, nB2);
                nR2 = mad(pR, pR, nR2);
            }
        }
        // A1 starts at one and adds at most 4096 + 24 saturated
        // weights. Even with nine taps both count reciprocals are nonzero.
        float ic = 1.0f / n1776;
        float mG = lm1(nG, ic);
        float mG2 = lm1(nG2, ic);
        float mR = lm1(nR, ic);
        float mR2 = lm1(nR2, ic);
        float mB = lm1(nB, ic);
        float mB2 = lm1(nB2, ic);
        float sdG = sqrt(abs(mad(-mG, mG, mG2)));
        float sdR = sqrt(abs(mad(-mR, mR, mR2)));
        float sdB = sqrt(abs(mad(-mB, mB, mB2)));
        // About two rays lie behind each direction, so one direction, or the few that face a lamp, says little about whether the light
        // changed. Noise is up in some and down in others; a lamp switched on or off moves nearly all of them the same way.
        float was = mad(LUM_B, g820, mad(LUM_R, g822, LUM_G * g821));
        float now = mad(LUM_B, mB, mad(LUM_R, mR, LUM_G * mG));
        float turn = (now - was) / (now + was + 1e-5f);
        bool counts = pos394 && isfinite(turn);
        float3 sums = WaveActiveSum(counts ? float3(turn * dz, turn * dz * (turn * dz), dz) : 0.0f);
        // (As below: do not assume which group index starts the second wave.)
        uint half_ = WaveActiveAnyTrue(gi == 0u) ? 0u : 1u;
        if (WaveIsFirstLane())
            turned[half_] = sums;
        GroupMemoryBarrierWithGroupSync();
        sums = turned[0] + turned[1];
        lightTurned = (sums.x * sums.x > 20.25f * sums.y) && (abs(sums.x) > 0.1f * sums.z) && (sums.z > 8.0f);

        uint lim = asuint(P[28].z);
        bool keeps = lim >= 8u;
        lim = keeps ? max(lim, 32u) : lim;
        t1936 = int(min(lim, t908 + 1u));
        t1936 = lightTurned ? min(t1936, 4) : t1936;
        float most = asfloat(P[3].z);
        t1940 = min(keeps ? max(most, 0.96875f) : most, 1.0f - 1.0f / float(t1936));
        if (pos394)
        {
            float3 c33 = asfloat(P[33].xyz);
            float ex2 = mad(c33.x, oneX, c33.y);
            float lG = lm2x(ex2, g821);
            float lMG = lm2x(ex2, mG);
            float lSG = lm2x(ex2, sdG);
            float lR = lm2(ex2, g822);
            float lMR = lm2(ex2, mR);
            float lSR = lm2(ex2, sdR);
            float lB = lm2(ex2, g820);
            float lSB = lm2(ex2, sdB);
            float lMB = lm2(ex2, mB);
            float y0 = mad(LUM_B, lB, mad(LUM_R, lR, LUM_G * lG));
            float y1 = mad(LUM_B, lSB, mad(LUM_R, lSR, LUM_G * lSG));
            float y2 = mad(LUM_B, lMB, mad(LUM_R, lMR, LUM_G * lMG));
            float cR = clamp(g822, mad(nR, ic, -sdR), mad(nR, ic, sdR));
            float cG = clamp(g821, mad(nG, ic, -sdG), mad(nG, ic, sdG));
            float cB = clamp(g820, mad(nB, ic, -sdB), mad(nB, ic, sdB));
            float y1c = max(asfloat(0x3c23d70au), y1);
            float d0 = sq1(y0) - sq1(y2);
            float bl = mad(-c33.z, sq1(y1c), abs(d0));
            // The title draws the memory into this frame's range. In the open two dozen probes make that range; in clutter it is a few rays,
            // and one frame without a hit on the lamp wiped the lamp out of the memory.
            float open = saturate(mad((A1 - 1.0f) / float(cells - 1u), 3.3333333f, -1.1666666f));
            open = lightTurned ? 1.0f : open;
            clamped = lightTurned || (bl > 0.0f && open > 0.5f);
            float k2078 = (lightTurned || bl > 0.0f) ? open : 0.0f;
            float hG = mad(k2078, cG - g821, g821);
            float hR = mad(k2078, cR - g822, g822);
            float hB = mad(k2078, cB - g820, g820);
            float sR0 = sq1(g1619);
            float sG0 = sq1(g1620);
            float sB0 = sq1(g1925);
            float sR1 = sq1(hR);
            float sG1 = sq1(hG);
            float sB1 = sq1(hB);
            float fR = mad(sR1 - sR0, t1940, sR0);
            float fG = mad(sG1 - sG0, t1940, sG0);
            float fB = mad(sB1 - sB0, t1940, sB0);
            g2134 = 1.0f < fR ? fR * fR : fR;
            g2132 = 1.0f < fG ? fG * fG : fG;
            float fB2 = fB * fB;
            g2133 = 1.0f < fB ? fB2 : fB;
        }
    }
    // Seven moments of the first entries for the tile's summary, a lane for each:
    // weight, then red, green and blue with their squares. Each is one chain of sums
    // in the order of the walk. The first takes the unrounded product.
    if (gi < 7u)
    {
        float sum = 0.0f;
        [branch] if (ownFirst)
        {
            uint channel = (gi + 1u) >> 1;
            [loop]
            for (uint n = 0u; n < cells; ++n)
            {
                float v = entrySum[n][channel];
                if (gi == 0u)
                    sum = mad(entry[n * 4u].y, entry[n * 4u + 3u].y, sum);
                else
                    sum = mad(entrySum[n].x, (gi & 1u) != 0u ? v : v * v, sum);
            }
        }
        moment[gi] = sum;
    }
    // The only earlier return is tile-uniform. All 64 lanes reach both barriers.
    uint waveClamped = WaveActiveCountBits(clamped);
    float expoY = expo.y;
    float oBt = lm2(expoY, g2133);
    // Thread zero already owns its wave's count. Only the other wave
    // writes, so no initialization or shared atomic is needed. Do not
    // assume that a particular group index starts the second wave.
    bool summaryWave = WaveActiveAnyTrue(gi == 0u);
    if (!summaryWave && WaveIsFirstLane())
        otherClamped = waveClamped;
    GroupMemoryBarrierWithGroupSync();
    float oRt = lm2(expoY, g2134);
    float oGt = lm2(expoY, g2132);
    uint4 word;
    uint slot = tables.Load(((ud[1].y >> 5) << 2) + (pack ? 56u : 52u));
    if (pack)
    {
        float cR = min(max(oRt, 0.0f), 65408.0f);
        float cG = min(max(oGt, 0.0f), 65408.0f);
        float cB = min(max(oBt, 0.0f), 65408.0f);
        uint e = (asuint(max(max(max(asfloat(0x37800000u), cR), cG), cB)) + 125845504u) & 0x7f800000u;
        float bias = asfloat(e);
        word = ((asuint(bias + cB) << 18) | ((e << 4) + 268435456u) | (asuint(bias + cG) << 9) | (asuint(bias + cR) & 511u)).xxxx;
    }
    else
    {
        word = uint4(asuint(oRt), asuint(oGt), asuint(oBt), 0u);
    }
    RWTexture2D<float4> target = ResourceDescriptorHeap[min(slot & 268435455u, 999999u)];
    target[pixel] = asfloat(word);
    if (gi != 0u)
        return;

    // Lane 0: the tile's summary.
    float A0 = moment[0], A3 = moment[1], A6 = moment[2], A4 = moment[3], A7 = moment[4], A2 = moment[5], A5 = moment[6];
    uint hits = waveClamped + otherClamped;
    float t2256 = 0.0f;
    if (hits != 0u)
    {
        // For every n in 0..64, float(n * 2047) * asfloat(0x3a001002) rounds to n.
        float frac = float(hits) * (1.0f / 64.0f);
        float h = saturate(asfloat(0x3f8e38e4u) * (asfloat(0xbdcccccdu) + saturate(lm2(asfloat(P[29].y), frac))));
        t2256 = exp2(asfloat(0x3e19999au) * log2(h));
    }
    uint ti = min(tile, 134217727u);
    float4 st = tileState[ti];
    float t2282 = 0.0f;
    uint flags = historyMask;
    if ((flags & 1u) != 0u)
        t2282 = saturate(lm2(asfloat(P[30].y), asfloat(0x3b808081u) * abs(float(asuint(st.x)) - historyKey)));
    float hist = max(t2256, t2282);
    float invA0 = 1.0f / A0;
    bool posA0 = 0.0f < A0;
    float nA3 = lm1(A3, invA0);
    float nA2 = lm1(A2, invA0);
    float nA4 = lm1(A4, invA0);
    float g1621 = posA0 ? nA3 : A3;
    float g1622 = posA0 ? nA2 : A2;
    float g1624 = posA0 ? nA4 : A4;
    float oR2 = g1621, oG2 = g1624, oB2 = g1622;
    if ((flags & 2u) != 0u)
    {
        float3 rgb = nbr[0].xyz;
        float tl = mad(LUM_B, rgb.z, mad(LUM_R, rgb.x, LUM_G * rgb.y));
        float lg = log2(1.0f - t2256);
        float vA7 = lm1(A7, invA0);
        float vA6 = lm1(A6, invA0);
        float vA5 = lm1(A5, invA0);
        float iw = 1.0f / mad(tl, lum, 1.0f);
        // Lane zero has exactly three taps besides the excluded origin.
        // A1 counts at most 4096 list entries plus 24 neighbours and the seed.
        float ic = 1.0f / (A1 + 3.0f);
        float mA4 = lm1(A4, ic);
        float mA3 = lm1(A3, ic);
        float mA2 = lm1(A2, ic);
        float sd4 = sqrt(abs(mad(-mA4, mA4, vA7)));
        float sd3 = sqrt(abs(mad(-mA3, mA3, vA6)));
        float sd2 = sqrt(abs(mad(-mA2, mA2, vA5)));
        float w902 = lm2(iw, rgb.y);
        float w901 = lm2(iw, rgb.x);
        float w900 = lm2(iw, rgb.z);
        float k4 = clamp(w902, mad(A4, ic, -sd4), mad(A4, ic, sd4));
        float bl = exp2(lm2(asfloat(P[8].x), lg));
        float k3 = clamp(w901, mad(A3, ic, -sd3), mad(A3, ic, sd3));
        float k2 = clamp(w900, mad(A2, ic, -sd2), mad(A2, ic, sd2));
        float b2381 = lm2(bl, t1940);
        float hG = mad(b2381, k4 - g1624, g1624);
        float hR = mad(b2381, k3 - g1621, g1621);
        float hB = mad(b2381, k2 - g1622, g1622);
        float iv = 1.0f / mad(-mad(LUM_B, hB, mad(LUM_R, hR, LUM_G * hG)), lum, 1.0f);
        oR2 = lm2(hR, iv);
        oG2 = lm2(hG, iv);
        oB2 = lm2(hB, iv);
    }
    float cR = min(max(lm2(expoY, oR2), 0.0f), 65408.0f);
    float cG = min(max(lm2(expoY, oG2), 0.0f), 65408.0f);
    float cB = min(max(lm2(expoY, oB2), 0.0f), 65408.0f);
    uint e = (asuint(max(max(max(asfloat(0x37800000u), cR), cG), cB)) + 125845504u) & 0x7f800000u;
    float bias = asfloat(e);
    uint packed = (asuint(bias + cB) << 18) | ((e << 4) + 268435456u) | (asuint(bias + cG) << 9) | (asuint(bias + cR) & 511u);
    int frames = lightTurned ? t1936 : int((1.0f - hist) * float(t1936));
    tileState[ti] = float4(st.x, asfloat((uint(15.0f * t2282) << 4) | uint(15.0f * t2256)), st.z, st.w);
    tilePack[ti] = float4(asfloat(packed), 0.0f, 0.0f, 0.0f);
    tileCount[ti] = asfloat(uint(max(frames, 1))).xxxx;
}
