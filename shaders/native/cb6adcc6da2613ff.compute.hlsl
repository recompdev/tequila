// cb6adcc6da2613ff, compute: screen-space tracing for 128 rays per probe.
// BINDS: d566036a86e08a74
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo cb6adcc6da2613ff.compute.dxil shaders/native/cb6adcc6da2613ff.compute.hlsl
#include "words.hlsli"

cbuffer Roots : register(b0, space0) { uint4 c[2]; }
cbuffer Trace : register(b128, space1) { uint4 trace[4096]; }
cbuffer Camera : register(b129, space1) { float4 camera[4096]; }
ByteAddressBuffer view : register(t128, space1);
ByteAddressBuffer exposure : register(t129, space1);
ByteAddressBuffer dimensions : register(t130, space1);
ByteAddressBuffer frame : register(t131, space1);
ByteAddressBuffer gain : register(t132, space1);
ByteAddressBuffer materials : register(t0, space2);
ByteAddressBuffer properties : register(t1, space2);
ByteAddressBuffer probes : register(t2, space2);
Texture2D<float4> depth : register(t3, space2);
Texture2D<float4> kinds : register(t4, space2);
Texture2D<float4> motion : register(t5, space2);
Texture2D<float4> depthA : register(t7, space2);
Texture2D<float4> depthB : register(t8, space2);
Texture2D<float4> ids : register(t9, space2);
Buffer<float4> budgets : register(t10, space2);
Buffer<float4> sizes : register(t11, space2);
Texture2D<float4> previousDepth : register(t12, space2);
Texture2D<float4> normals : register(t13, space2);
Texture2D<float4> history : register(t14, space2);
Texture2D<float4> fineDepth : register(t15, space2);
SamplerState nearest : register(s0, space0);
SamplerState linearSample : register(s1, space0);
RWByteAddressBuffer bins : register(u0, space2);
RWByteAddressBuffer movement : register(u1, space2);
RWBuffer<float4> rays : register(u2, space2);
RWBuffer<float4> distances : register(u3, space2);
RWBuffer<float4> radiance : register(u4, space2);

static const uint RAW_LIMIT = 2147483584u;

// Keep a single rounded product in a chain of multiplies.
float product(float a, float b) { return mad(a, b, -0.0f); }
float3 product(float3 a, float b) { return mad(a, b, -0.0f); }

float3 direction(uint packed) {
    const float2 xy = mad(float2(packed & 8191, (packed >> 13) & 8191) * 0.000122085214f, 2, -1);
    precise float z = 1 - (abs(xy.x) + abs(xy.y)), r = 1 - abs(z);
    precise float slope = (abs(xy.y) - abs(xy.x)) * (1.0f / r);
    const float angle = r != 0 ? product(0.785398185f, slope + 1) : 0;
    const float turns = angle * 0.159154937f, f = turns - trunc(turns);
    const float a = (f - round(f)) * 6.28318548f;
    const float rr = -r * r;
    const float3 v = abs(float3(cos(a), sin(a), rr + 1));
    const float3 signedV = select(float3(xy, z) < 0, -v, v);
    const float radial = r * sqrt(rr + 2);
    return float3(signedV.xy * radial, signedV.z);
}

float jitter(uint ray) {
    const uint mask = 0xffffffu;
    uint x = ray * 12616645u + 1013904223u;
    uint y = (trace[2].z & mask) * 12616645u + 1013904223u;
    x += (y & mask) * 3110692u;
    y += (x & mask) * 3110692u;
    uint z = (x & mask) * (y & mask) + 1026520868u;
    x ^= x >> 12; y ^= y >> 12; z ^= z >> 12;
    return float((x + y * z) & mask) * 5.96046448e-08f;
}

float3 project(float3 p) {
    const float4 q = camera[25] + mad(camera[24], p.z, mad(camera[23], p.y, camera[22] * p.x));
    return product(q.xyz, 1.0f / q.w);
}

// Where a step looks hangs on its number alone, yet a read in each turn made every
// turn wait for the card. After EngineHook's `sun_march`, four steps read together
// and wait once. What the steps behind a hit have read is not looked at.
//
// The steps' places are the sums they were: the same additions in the same order,
// the first of them in the loop too. DXC would make t + inv + inv into t + 2 * inv,
// which rounds otherwise, and `precise` would spread to all that t is made from. A
// mad by a one that no compiler can know (n * (n + 1) is even) does neither.
static const int STEPS_AHEAD = 4;
// A shorter walk ends before the reads in front pay for themselves.
static const int STEPS_WORTH = 12;

// A miss still supplies the position used for the distance. Only a confirmed
// hit needs motion, previous depth, normals and history. The watchdog aborts
// before any output, including the unresolved-ray counter.
bool march(float3 pos, float3 dir, float z, uint ray, out float3 sampleAt, out bool hit) {
    const float2 bounds = asfloat(trace[10].zw);
    const float scale = product(asfloat(trace[30].x), z) * (1.0f / camera[5].y);
    const float length_ = min(min(z, bounds.x * max(1.0f, scale)), bounds.y);
    const float3 from = project(pos), to = project(mad(dir, length_, pos));
    const float3 delta = to - from;
    const float major = max(abs(delta.x), abs(delta.y));
    const float axis = major == abs(delta.x) ? from.x : from.y;
    const float clip = min(1.0f, (1 - abs(axis)) * (1.0f / major));
    const float3 start = float3(mad(from.xy, float2(0.5f, -0.5f), 0.5f), from.z);
    const float3 step = float3(product(delta.x, clip) * 0.5f, product(delta.y, clip) * -0.5f, delta.z * clip);
    const int steps = int(trace[19].w);
    const float inv = 1.0f / float(steps);
    const float tolerance = inv * product(asfloat(trace[19].z), abs(step.z));
    float fraction = 1, behind = 0;
    hit = false;
    if (steps > 1) {
        float t = product(jitter(ray), inv);
        float previous = 0;
        const uint n = trace[2].z;
        const float one = asfloat(0x3f800000u | ((n * (n + 1u)) & 1u));
        const int count = min(steps - 1, 4097);
        const bool wide = steps >= STEPS_WORTH;
        [loop] for (int i = 0; i < count; i += wide ? STEPS_AHEAD : 1) {
            // A step that is not read lies far in front of everything.
            float4 at, gap = 1;
            at.x = mad(inv, one, t);
            at.y = mad(inv, one, at.x);
            at.z = mad(inv, one, at.y);
            at.w = mad(inv, one, at.z);
            const float4 z = mad(step.z, at, start.z);
            [branch] if (wide) {
                gap.x = depth.SampleLevel(nearest, mad(step.xy, at.x, start.xy), 0).x;
                gap.y = depth.SampleLevel(nearest, mad(step.xy, at.y, start.xy), 0).x;
                gap.z = depth.SampleLevel(nearest, mad(step.xy, at.z, start.xy), 0).x;
                gap.w = depth.SampleLevel(nearest, mad(step.xy, at.w, start.xy), 0).x;
                gap = z - gap;
            } else gap.x = z.x - depth.SampleLevel(nearest, mad(step.xy, at.x, start.xy), 0).x;
            const bool4 inside = i + int4(0, 1, 2, 3) < count;
            const bool4 near = and(abs(tolerance + gap) < tolerance, inside);
            const bool4 below = and(gap < 0, inside);
            // The first step behind a surface, unless one before it hits.
            if (behind == 0)
                behind = below.x ? at.x : near.x ? 0 : below.y ? at.y : near.y ? 0 : below.z ? at.z : near.z ? 0 : below.w ? at.w : 0;
            if (any(near)) {
                const float2 g = near.x ? float2(previous, gap.x) : near.y ? gap.xy : near.z ? gap.yz : gap.zw;
                const float r = 1.0f / max(0.0001f, g.x - g.y);
                const float blend = saturate(-g.y * r);
                fraction = product(blend, -inv) + (near.x ? at.x : near.y ? at.y : near.z ? at.z : at.w);
                hit = true;
                break;
            }
            previous = wide ? gap.w : gap.x;
            t = wide ? at.w : at.x;
        }
        // The watchdog stops a walk that has more steps than it allows.
        if (!hit && steps > 4097) { sampleAt = 0; return false; }
    }
    sampleAt = mad(step, saturate(fraction), start);
    if (hit) {
        const float4 g = fineDepth.GatherRed(nearest, sampleAt.xy);
        const float closest = min(min(min(g.x, g.y), g.z), g.w);
        hit = abs(closest - sampleAt.z) < tolerance;
        if (hit) sampleAt.z = closest;
    }
    if (!hit && behind > 0)
        sampleAt = mad(step, max(0.0f, -2 * inv + behind), start);
    return true;
}

struct Basis {
    float3 x, y, z;
    float3 at(float2 p) { return mad(x, p.x, mad(y, p.y, z)); }
};

bool validHistory(float2 uv, float3 pos, float z) {
    if (!all(and(uv >= 0, uv <= 1))) return false;
    const float4 g = abs(previousDepth.GatherRed(nearest, uv));
    const float prior = max(max(max(g.x, g.y), g.z), g.w);
    const float2 screen = mad(uv, float2(2, -2), float2(-1, 1));
    const float3 x = asfloat(uint3(trace[21].x, trace[22].x, trace[23].x));
    const float3 y = asfloat(uint3(trace[21].y, trace[22].y, trace[23].y));
    const float3 bias = asfloat(uint3(trace[21].z, trace[22].z, trace[23].z));
    const float3 dir = bias + mad(x, screen.x, y * screen.y);
    const float3 delta = asfloat(trace[24].xyz) + mad(-prior, dir, pos);
    const float relative = product(abs(prior - z), 1.0f / max(0.00001f, prior));
    return min(saturate(sqrt(len2(delta))), saturate(8 * relative)) < 0.5f;
}

bool backFacing(float3 stored, float3 dir) {
    const uint3 b = uint3(stored * 255);
    const uint word = b.x | (b.y << 8) | (b.z << 16);
    const float2 e = mad(float2(word & 4095, (word >> 12) & 4095) * 0.000244200259f, 2, -1);
    const float z = (1 - abs(e.x)) - abs(e.y);
    const float3 v = float3(folded(e, z), z);
    const float3 n = product(v, rsqrt(max(len2(v), TINY)));
    return mad(n.z, dir.z, mad(n.x, dir.x, n.y * dir.y)) > 0;
}

uint kindAt(int2 p, uint shifts) {
    const uint kind = asuint(kinds[p].y) & 7;
    // The kind-2 alpha test could only choose between 2 and the input 2.
    if ((frame.Load(1804 + ((shifts >> 4) & 12)) & 2097152u) != 0 &&
        (kind == 0 || (kind & 3) == 1)) {
        const uint2 id = uint2(ids[p].zw * 255);
        const uint ps = (shifts >> 26) & 12;
        const uint at = (id.x | (id.y << 8)) * 48 + 12;
        const uint prop = properties.Load(min(at, RAW_LIMIT - ps) + ps) >> 16;
        if ((materials.Load(prop * 32 + 24 + ((shifts >> 28) & 12)) & 255) != 0) return 2;
    }
    return kind;
}

uint packColor(float3 rgb) {
    const float3 v = min(max(rgb, 0.0f), 65408.0f);
    const float peak = max(max(max(1.52587891e-05f, v.x), v.y), v.z);
    const uint bias = (asuint(peak) + 125845504u) & 0x7f800000u;
    const uint3 m = asuint(asfloat(bias) + v);
    return ((bias << 4) + 0x10000000u) | (m.z << 18) | (m.y << 9) | (m.x & 511u);
}

uint highProduct(uint x, uint y) { return (uint)(((uint64_t)x * y) >> 32); }
uint quotient(uint p, uint d, uint r) {
    uint q = highProduct(p, r), rem = p - q * d;
    if (rem >= d) { ++q; rem -= d; }
    return q + uint(rem >= d);
}

// The 32 rays of a group are of one probe and so of one tile: the counters of a wave differ in the three bits of the bin
// alone. The first ray of each bin adds for all of them, or every ray would queue for the same few words of a dozen tiles.
void countRay(uint slot, uint shift) {
    uint4 same = WaveActiveBallot(true);
    [unroll] for (uint n = 0; n < 3; ++n) {
        const bool on = (slot >> n & 1) != 0;
        const uint4 set = WaveActiveBallot(on);
        same &= on ? set : ~set;
    }
    // The rays of the same bin in the lanes below this one. (A wave may have up to 128.)
    const uint lane = WaveGetLaneIndex(), word = lane >> 5;
    const uint4 words = uint4(0, 1, 2, 3);
    const uint4 below = select(words < word, ~0u, select(words == word, (1u << (lane & 31)) - 1u, 0u));
    if (!any(same & below)) {
        const uint4 count = countbits(same);
        bins.InterlockedAdd(min(slot << 2, RAW_LIMIT - shift) + shift, count.x + count.y + count.z + count.w);
    }
}

[numthreads(32, 1, 1)]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID) {
    const uint divisor = trace[4].z;
    precise float estimate = 4294966784.0f * (1.0f / float(divisor));
    const uint shifts = c[1].w, vs = (shifts & 3) << 2;
    // The probe is index >> 7 and the ray index & 127, written so that the probe is seen to be one for the group.
    const uint own = (group.x + c[1].z) & 0x07ffffffu, index = (own << 5) + tid;
    const uint probe = own >> 2, ray = ((own & 3) << 5) + tid, at = min(index, 134217727u);
    const uint2 size = dimensions.Load2(1796 + ((shifts >> 2) & 12));
    if (probe >= size.x * size.y * trace[31].y) return;
    const uint packed = asuint(rays[at].x);
    const uint3 info = probes.Load3(12 * probe + ((shifts >> 24) & 12));
    const float z = asfloat(info.y);
    if (!(z >= 0)) return;
    if ((int)packed < 0) return;

    const bool reserved = (info.x & (1u << 26)) != 0 && ray >= 120;
    bool skip = false;
    if (ray >= 32 && !reserved) {
        const uint budget = asuint(budgets[probe].x);
        const uint n = asuint(sizes[budget >> 8].x);
        precise float ratio = n != 0 ? float(budget & 255) * (1.0f / float(n)) : 1;
        skip = ray - 32 > uint(ratio * float(min(trace[28].x, n)));
    }
    const uint2 pixel = uint2(info.x, info.x >> 13) & 8191;
    const float4 dims = asfloat(view.Load4(vs + 68));
    // Bytes 8 to 51: two words of the depth, then three rows of three.
    const float4 v0 = asfloat(view.Load4(vs + 8)), v1 = asfloat(view.Load4(vs + 24));
    const float3 a = float3(v0.zw, v1.x), b = v1.yzw, d = asfloat(view.Load3(vs + 40));
    Basis basis;
    basis.x = float3(a.x, b.x, d.x);
    basis.y = float3(a.y, b.y, d.y);
    basis.z = float3(a.z, b.z, d.z);
    const float2 screen = mad(dims.zw * (float2(pixel) + 0.5f), float2(2, -2), float2(-1, 1));
    const float3 pos = product(basis.z + mad(basis.x, screen.x, basis.y * screen.y), z);
    float3 end = pos;
    bool resolved = false;
    if (!skip && !reserved) {
        const float3 dir = direction(packed);
        float3 p;
        bool hit;
        if (!march(pos, dir, z, ray, p, hit)) return;
        const float2 unpack = v0.xy;
        const float bias = unpack.y + 1;
        const float sampleZ = product(unpack.x, 1.0f / (bias - p.z));
        if (!hit) {
            end = basis.at(mad(float2(p.x, 1 - p.y), 2, -1)) * sampleZ;
        } else if (trace[2].x != 0) {
            const float2 offset = dims.zw * motion.SampleLevel(nearest, p.xy, 0).xy;
            const float2 uv = offset + p.xy;
            const int2 texel = int2(dims.xy * p.xy);
            // Read beside the motion and the old depth, not behind them.
            const float3 facing = normals[texel].xyz;
            if (and(validHistory(uv, pos, sampleZ), !backFacing(facing, dir))) {
                resolved = true;
                const float3 color = history.SampleLevel(linearSample, uv, 0).xyz;
                if ((info.z >> 24) != kindAt(texel, shifts)) {
                    const float raw = (trace[20].y & 1) == 0 ? depthA[texel].x : abs(depthB[texel].x);
                    const float hitZ = mul0(unpack.x, 1.0f / (bias - raw));
                    const float2 scale = dims.zw + dims.zw;
                    const float2 xy = mad(float2(uint2(texel)) + 0.5f, float2(scale.x, -scale.y), float2(-1, 1));
                    const float3 world = product(basis.at(xy), hitZ);
                    const float4 q = camera[29] + mad(camera[28], world.z,
                        mad(camera[27], world.y, camera[26] * world.x));
                    const float2 delta = mad(float2(-0.5f, 0.5f), mul0(q.xy, 1.0f / q.w), p.xy - 0.5f) + offset;
                    const float2 err = abs(delta);
                    const float error = sqrt(mad(err.y, err.y, err.x * err.x));
                    movement.InterlockedAdd((probe << 2) + ((shifts >> 20) & 12), uint(255 * saturate(16 * error)));
                }
                const float g = asfloat(gain.Load((shifts >> 6) & 12));
                const float e = asfloat(exposure.Load(4 + (shifts & 12)));
                radiance[at] = float4(asfloat(packColor(e * product(color, g))), 0, 0, 0);
            }
        }
    }

    const float3 diff = end - pos;
    distances[at] = sqrt(mad(diff.z, diff.z, mad(diff.y, diff.y, diff.x * diff.x)));
    rays[at] = asfloat((packed & 0x1fffffffu) | (uint(resolved) << 30) | (uint(skip) << 31));
    if (!resolved && !skip) {
        const uint seed = uint(estimate), r = seed + highProduct(seed, (0u - divisor) * seed);
        const uint tx = quotient(pixel.x, divisor, r) >> 4, ty = quotient(pixel.y, divisor, r) >> 4;
        const uint slot = ((ty * trace[9].x + tx) << 3) | ((packed >> 26) & 7);
        countRay(slot, (shifts >> 22) & 12);
    }
}
