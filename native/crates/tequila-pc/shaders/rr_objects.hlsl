// Reflection TLAS history. Adapted from Darner (PengVIn, GPL-3.0-or-later).
// Build: dxc -T cs_6_0 -E take -Fo rr_objects_take.dxil rr_objects.hlsl
// Build: dxc -T cs_6_0 -E ask -Fo rr_objects_ask.dxil rr_objects.hlsl
// Build: dxc -T cs_6_0 -E pair -Fo rr_objects_pair.dxil rr_objects.hlsl
// Build: dxc -T cs_6_0 -E reset -Fo rr_objects_reset.dxil rr_objects.hlsl
// Build: dxc -T cs_6_0 -E keep -Fo rr_objects_keep.dxil rr_objects.hlsl

#define ROOT "RootConstants(num32BitConstants=6, b0), SRV(t0), UAV(u0), UAV(u1), UAV(u2)"
cbuffer Constants : register(b0) {
    float3 eye_step;
    uint count;
    uint build;
    uint frame;
};
ByteAddressBuffer built : register(t0);
RWByteAddressBuffer now : register(u0);
RWByteAddressBuffer before : register(u1);
RWByteAddressBuffer pairs : register(u2);
static const uint MOST = 32767;
static const int NEAR = 4;
// An instance that moved farther between two upscalings is another one.
static const float REACH = 4.0;
static const uint HASH_BUCKETS = 65536;
static const uint HASH_MASK = HASH_BUCKETS - 1;
static const uint TAKERS = 16 + 48 * 32768;
static const uint ASKED = TAKERS + 4 * 32768;
static const uint NEXT = ASKED + 4 * 32768;
static const uint HEADS = NEXT + 4 * 32768;

uint blas_bucket(uint2 blas) {
    uint h = blas.x ^ (blas.y * 0x9e3779b9u);
    h ^= h >> 16;
    h *= 0x7feb352du;
    h ^= h >> 15;
    return h & HASH_MASK;
}

// A build of the traced top level: its instances as the host builds them.
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void take(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0) {
        now.Store2(0, uint2(count, build));
    }
    if (id.x >= count) {
        return;
    }
    // (Read inside the build's instances whatever the compiler does with the test above.)
    uint from = 64 * min(id.x, count - 1);
    for (uint part = 0; part < 64; part += 16) {
        uint4 words = built.Load4(from + part);
        // Only our private copy reuses the contribution/flags word for ID confidence.
        if (part == 48) words.y = 0;
        now.Store4(16 + 64 * id.x + part, words);
    }
}

// InstanceID contains title metadata. A match counts only after two independent
// nearest-neighbour wins for this BLAS and low 24 bits. Never compare the mask.
// A tie cannot teach the next frame, and duplicate IDs get no preference.
static const uint ID_MASK = 0xffffff;
static const uint TIED = 1u << 31;
struct Search {
    float best;
    uint nearest;
    uint ties;
    uint matching;
    uint preferred;
};

void consider(uint2 blas, float3 place, uint name, uint other, inout Search s) {
    uint at = 16 + 64 * other;
    uint4 meta = before.Load4(at + 48);
    if (any(meta.zw != blas)) return;
    float3 was = asfloat(uint3(before.Load(at + 12), before.Load(at + 28), before.Load(at + 44)));
    float3 delta = place - was - eye_step;
    float d = dot(delta, delta);
    if (!(d < REACH * REACH && d <= s.best)) return;
    if (d < s.best) {
        s.best = d;
        s.nearest = other;
        s.ties = s.matching = 0;
        s.preferred = MOST;
    }
    s.nearest = min(s.nearest, other);
    ++s.ties;
    if (name != 0 && (meta.x & ID_MASK) == name) {
        ++s.matching;
        if (meta.y >= 2) s.preferred = other;
    }
}

// A nearer object always wins. Among equally close claimants, keep a
// deterministic index order. All ones in the low 15 bits means unmatched.
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void ask(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    uint at = 16 + 64 * id.x;
    uint4 meta = now.Load4(at + 48);
    uint2 blas = meta.zw;
    uint name = meta.x & ID_MASK;
    float3 place = asfloat(uint3(now.Load(at + 12), now.Load(at + 28), now.Load(at + 44)));
    uint2 old = before.Load2(0);
    Search s = { REACH * REACH, MOST, 0, 0, MOST };
    if (now.Load(4) == build && old.y == frame - 1 && any(blas != 0)) {
        uint last = min(old.x, MOST);
        uint first = uint(max(0, int(id.x) - NEAR));
        uint end = min(last, id.x + NEAR + 1);
        for (uint i = first; i < end; ++i) consider(blas, place, name, i, s);
        // Most static instances are still beside their old index.
        if (s.best > 0.002 * 0.002) {
            uint entry = pairs.Load(HEADS + 4 * blas_bucket(blas));
            for (uint step = 0; step < 512 && entry != 0 && entry <= last; ++step) {
                uint other = entry - 1;
                // Ahead of its instance, for both reads to be under way together. Nothing here writes the links.
                entry = pairs.Load(NEXT + 4 * other);
                if (other < first || other >= end) consider(blas, place, name, other, s);
            }
        }
    }
    uint found = s.matching == 1 && s.preferred != MOST ? s.preferred : s.nearest;
    pairs.Store(ASKED + 4 * id.x, (s.ties > 1 ? TIED : 0) | found);
    if (found != MOST) {
        uint ignored;
        pairs.InterlockedMin(TAKERS + 4 * found, (uint(sqrt(s.best) * 1000.0) << 15) | id.x, ignored);
    }
}

// Store the displacement form of M_prev * inverse(M_curr). Subtracting
// identity and folding in old_eye - eye here leaves three dots per hit.
// Both TLAS transforms are eye-relative, so a stationary world object
// has t_prev - t_curr + eye_step == 0 even while the camera moves.
void displacement(uint at, uint old, out float4 x, out float4 y, out float4 z) {
    x = y = z = 0;
    float4 a = asfloat(now.Load4(at)), b = asfloat(now.Load4(at + 16)), c = asfloat(now.Load4(at + 32));
    float4 p = asfloat(before.Load4(old)), q = asfloat(before.Load4(old + 16)), r = asfloat(before.Load4(old + 32));
    float3 t = float3(a.w, b.w, c.w);
    float3 delta = float3(p.w, q.w, r.w) - t + eye_step;
    bool translation = all(a.xyz == p.xyz) && all(b.xyz == q.xyz) && all(c.xyz == r.xyz);
    [branch] if (translation && all(delta == 0)) return;
    float3 col0 = cross(b.xyz, c.xyz);
    float det = dot(a.xyz, col0);
    if (!(abs(det) > 1e-12) || !isfinite(det)) return;
    [branch] if (translation) {
        x.w = delta.x;
        y.w = delta.y;
        z.w = delta.z;
        return;
    }
    // Rows of transpose(inverse(A)). Using (B-A) * inverse(A) avoids
    // cancelling nearly equal positions for a small rotation far from the eye.
    float3x3 invT = float3x3(col0, cross(c.xyz, a.xyz), cross(a.xyz, b.xyz)) / det;
    x.xyz = mul(invT, p.xyz - a.xyz);
    y.xyz = mul(invT, q.xyz - b.xyz);
    z.xyz = mul(invT, r.xyz - c.xyz);
    x.w = delta.x - dot(x.xyz, t);
    y.w = delta.y - dot(y.xyz, t);
    z.w = delta.z - dot(z.xyz, t);
}

[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void pair(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0) pairs.Store(0, now.Load(4) == build ? count : 0);
    if (id.x >= count) return;
    uint asked = pairs.Load(ASKED + 4 * id.x);
    uint found = asked & MOST;
    float4 x = 0, y = 0, z = 0;
    if (found != MOST && (pairs.Load(TAKERS + 4 * found) & MOST) == id.x) {
        uint at = 16 + 64 * id.x;
        uint old = 16 + 64 * found;
        displacement(at, old, x, y, z);
        uint name = now.Load(at + 48) & ID_MASK;
        if ((asked & TIED) == 0 && name != 0 && (before.Load(old + 48) & ID_MASK) == name)
            now.Store(at + 52, min(2u, before.Load(old + 52) + 1));
    }
    uint dst = 16 + 48 * id.x;
    pairs.Store4(dst, asuint(x));
    pairs.Store4(dst + 16, asuint(y));
    pairs.Store4(dst + 32, asuint(z));
}

// Clears the hash buckets and partner claims ahead of `keep`.
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void reset(uint3 id : SV_DispatchThreadID) {
    if (id.x < HASH_BUCKETS / 4) {
        pairs.Store4(HEADS + 16 * id.x, uint4(0, 0, 0, 0));
    }
    if (id.x < (MOST + 1) / 4) {
        pairs.Store4(TAKERS + 16 * id.x, uint4(0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff));
    }
}

// The instances of this upscaling, for the next one, indexed by bottom-level address.
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void keep(uint3 id : SV_DispatchThreadID) {
    uint2 head = now.Load2(0);
    if (id.x == 0) {
        before.Store2(0, uint2(head.y == build ? count : 0, frame));
    }
    if (head.y != build || id.x >= count) {
        return;
    }
    uint at = 16 + 64 * id.x;
    for (uint part = 0; part < 64; part += 16) {
        before.Store4(at + part, now.Load4(at + part));
    }
    uint2 blas = now.Load4(at + 48).zw;
    if (any(blas != 0)) {
        uint prev;
        pairs.InterlockedExchange(HEADS + 4 * blas_bucket(blas), id.x + 1, prev);
        pairs.Store(NEXT + 4 * id.x, prev);
    }
}
