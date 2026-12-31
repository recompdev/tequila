// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -WX -I . -Fo pt_sun_shadow.dxil pt_sun_shadow.hlsl
#define PT_SUN_ALPHA
#ifndef PT_LEAN
#define PT_LEAN 1
#endif
#include "pt_scene.hlsli"

Texture2D<float>          in_stock : register(t2);
RWTexture2D<unorm float>  mask_out : register(u0);
#define SUN_ROOT PT_BINDLESS_ROOT \
    ", SRV(t2, space=1, flags=DATA_VOLATILE), SRV(t3, space=1, flags=DATA_VOLATILE)" \
    ", SRV(t4, space=2, flags=DATA_VOLATILE), SRV(t5, space=2, flags=DATA_VOLATILE)" \
    ", SRV(t6, space=2, flags=DATA_VOLATILE), SRV(t7, space=2, flags=DATA_VOLATILE)" \
    ", SRV(t8, space=2, flags=DATA_VOLATILE), SRV(t9, space=2, flags=DATA_VOLATILE)" \
    ", StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP, addressW=TEXTURE_ADDRESS_CLAMP, maxLOD=12.0)" \
    ", StaticSampler(s1, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_WRAP, addressV=TEXTURE_ADDRESS_WRAP, addressW=TEXTURE_ADDRESS_WRAP)"

ByteAddressBuffer sun_constants : register(t4, space2);
ByteAddressBuffer sun_material : register(t5, space2);
ByteAddressBuffer sun_instances : register(t6, space2);
ByteAddressBuffer sun_projections : register(t7, space2);
ByteAddressBuffer sun_cloud_buf : register(t8, space2);
ByteAddressBuffer sun_cloud_proj : register(t9, space2);

static const float FAR_RAY = 4096.0;
static const uint NEAR_MASK = 0xE5u;
static const uint FAR_MASK = 0xA0u;
static const uint FAR_FACES = RAY_FLAG_CULL_FRONT_FACING_TRIANGLES;
static const float STOCK_DARK = 0.1;
static const float CUTOUT_FOOTPRINT = 0.00925;
static const uint SURFACE_MASKED = 3u;
static const uint SURFACE_TWO_SIDED = 0x100u;
static const uint SURFACE_NO_SHADOW = 0x200u;
static const uint SURFACE_LAYERED = 0x3C000u;

static const uint STAT_BLOCKED = 0u;
static const uint STAT_CANDIDATE = 1u;
static const uint STAT_CLEAR = 2u;
static const uint STAT_TOTAL = 3u;
static const uint STAT_DARK_BUT_CLEAR = 4u;
static const uint STAT_RECEIVER_SKIPPED = 5u;
static const uint STAT_UNKNOWN_RECORD = 6u;
static const uint STAT_ALPHA_TESTED = 7u;
static const uint STAT_ALPHA_COMMITTED = 8u;
static const uint STAT_ALPHA_SKIP = 9u;
static const uint STAT_ALPHA_UNKNOWN = 10u;
static const uint STAT_ALPHA_LIMIT = 11u;
static const uint STAT_LIVE_BIAS = 12u;
static const uint STAT_LIVE_PARALLAX = 13u;
static const uint STAT_LIVE_CLOUDS = 14u;
static const uint SUN_STATS_BOUND = 4u;
static const uint SUN_CLOUDS_VALID = 8u;
static const uint SUN_CLOUDS_REQUIRED = 16u;
static const uint MAX_CANDIDATES = 64u;
static const uint HIT_CLEAR = 0u;
static const uint HIT_BLOCKED = 1u;
static const uint HIT_UNKNOWN = 2u;

float CutoutMip(Texture2D<float4> image, float t) {
    uint width, height;
    image.GetDimensions(width, height);
    float coarsest = max(log2(float(min(width, height))) - 6.0, 0.0);
    return min(max(log2(t * CUTOUT_FOOTPRINT) + 7.0, 0.0), coarsest);
}

// What a pixel counts stays in registers through all of its rays.
#if PT_LEAN
struct SunTally {
    uint rays;   // blocked, candidate << 8, receiver skipped << 16, unknown record << 24
    uint alpha;  // committed, skipped << 16
    uint unsure; // unknown, limit << 16
};

// There are at most 16 samples of 192 candidates. The clear and all samples and the
// tested candidates follow from the others.
void Count(inout SunTally tally, uint stat) {
    if (stat == STAT_BLOCKED) tally.rays += 1u;
    else if (stat == STAT_CANDIDATE) tally.rays += 1u << 8u;
    else if (stat == STAT_RECEIVER_SKIPPED) tally.rays += 1u << 16u;
    else if (stat == STAT_UNKNOWN_RECORD) tally.rays += 1u << 24u;
    else if (stat == STAT_ALPHA_COMMITTED) tally.alpha += 1u;
    else if (stat == STAT_ALPHA_SKIP) tally.alpha += 1u << 16u;
    else if (stat == STAT_ALPHA_UNKNOWN) tally.unsure += 1u;
    else if (stat == STAT_ALPHA_LIMIT) tally.unsure += 1u << 16u;
}

void Unpack(SunTally tally, uint samples, inout uint counts[STAT_WORDS]) {
    counts[STAT_BLOCKED] = tally.rays & 0xFFu;
    counts[STAT_CANDIDATE] = (tally.rays >> 8u) & 0xFFu;
    counts[STAT_CLEAR] = samples - counts[STAT_BLOCKED] - counts[STAT_CANDIDATE];
    counts[STAT_TOTAL] = samples;
    counts[STAT_RECEIVER_SKIPPED] = (tally.rays >> 16u) & 0xFFu;
    counts[STAT_UNKNOWN_RECORD] = tally.rays >> 24u;
    counts[STAT_ALPHA_COMMITTED] = tally.alpha & 0xFFFFu;
    counts[STAT_ALPHA_SKIP] = tally.alpha >> 16u;
    counts[STAT_ALPHA_UNKNOWN] = tally.unsure & 0xFFFFu;
    counts[STAT_ALPHA_LIMIT] = tally.unsure >> 16u;
    counts[STAT_ALPHA_TESTED] = counts[STAT_ALPHA_COMMITTED] + counts[STAT_ALPHA_SKIP] + counts[STAT_ALPHA_UNKNOWN];
}

// The record, then the slots, then the corners: each round reads all it can at once.
// The caller does not ask why a candidate is unknown.
uint SunCandidate(HitKey key, float3 hit_pos, float2 bary, float t, bool front_face) {
    uint index = (key.contribution & PT_HIT_CONTRIBUTION_MASK) + (key.geometry & 0x00FFFFFFu);
    if (((key.contribution | key.geometry) >> 24u) != 0u || index >= sun_hit_record_count) return PT_STATUS_UNKNOWN;
    uint at = PT_HIT_RECORD_BYTES * index;
    uint4 r0 = pt_hit_records.Load4(at);       // dw0..dw3
    uint3 r1 = pt_hit_records.Load3(at + 16u); // dw4..dw6
    uint image_slot = pt_hit_records.Load(at + 52u) & PT_HIT_SLOT_MASK;
    float4 placement = asfloat(pt_hit_records.Load4(at + 68u));
    float threshold = asfloat(pt_hit_records.Load(at + 84u));

    if ((r0.y & 32u) != 0u) {
        uint instance = (key.instanceID >> 10u) & 8191u;
        if (sun_projection_bytes < 32u || instance >= sun_instance_bytes / 68u) return PT_STATUS_UNKNOWN;
        uint4 words = sun_instances.Load4(instance * 68u + 48u);
        uint slot = words.x & PT_HIT_SLOT_MASK;
        uint projection = (words.w >> 16u) + (key.instanceID & 1023u);
        if (projection >= sun_projection_bytes / 32u || slot == 0u || slot >= sun_slot_meta_count) return PT_STATUS_UNKNOWN;
        uint head = pt_slot_meta.Load(12u * slot);
        float4 row0 = asfloat(sun_projections.Load4(projection * 32u));
        float4 row1 = asfloat(sun_projections.Load4(projection * 32u + 16u));
        float4 position = float4(hit_pos, 1.0);
        float2 uv = float2(dot(row0, position), dot(row1, position));
        if ((head >> 24u) != PT_SLOT_KIND_TEX2D || ((head >> 16u) & PT_SLOT_FLAG_RESIDENT) == 0u
            || !all(isfinite(uv)) || !isfinite(threshold)) return PT_STATUS_UNKNOWN;
        Texture2D<float4> image = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
        float coverage = image.SampleLevel(pt_linear_clamp, uv, 0.0).g;
        return f16tof32(f32tof16(coverage)) >= threshold ? PT_STATUS_HIT : PT_STATUS_MISS;
    }

    uint surface = r0.x;
    bool masked = (surface & 7u) == SURFACE_MASKED;
    if ((surface & SURFACE_LAYERED) != 0u || !(threshold > 0.0)) return masked ? PT_STATUS_HIT : PT_STATUS_MISS;
    bool culled = (surface & SURFACE_NO_SHADOW) != 0u || (!front_face && (surface & SURFACE_TWO_SIDED) == 0u);
    if (!masked && culled) return PT_STATUS_MISS;

    float2 uv0, uv1, uv2;
    if (!PtReadCornersUV0(r1.x & PT_HIT_SLOT_MASK, r0.w & PT_HIT_SLOT_MASK, image_slot, r0.y, r1.z, key.primitive,
                          uv0, uv1, uv2)) return PT_STATUS_UNKNOWN;
    float2 uv = (uv0 * (1.0 - bary.x - bary.y) + uv1 * bary.x + uv2 * bary.y) * placement.xy + placement.zw;
    if (!all(isfinite(uv))) return PT_STATUS_UNKNOWN;
    Texture2D<float4> image = ResourceDescriptorHeap[NonUniformResourceIndex(image_slot)];
    float coverage = image.SampleLevel(pt_linear_wrap, frac(uv), CutoutMip(image, t)).a;
    return coverage >= threshold ? PT_STATUS_HIT : PT_STATUS_MISS;
}
#else
typedef uint SunTally[STAT_WORDS];

void Count(inout SunTally tally, uint stat) { tally[stat] += 1u; }

uint MeshCandidate(HitKey key, uint at, uint bin, float2 bary, float t, bool front_face) {
    uint surface = pt_hit_records.Load(at);
    bool masked = (surface & 7u) == SURFACE_MASKED;
    float threshold = asfloat(pt_hit_records.Load(at + 84u));
    if ((surface & SURFACE_LAYERED) != 0u || !(threshold > 0.0)) return masked ? PT_STATUS_HIT : PT_STATUS_MISS;
    bool culled = (surface & SURFACE_NO_SHADOW) != 0u || (!front_face && (surface & SURFACE_TWO_SIDED) == 0u);
    if (!masked && culled) return PT_STATUS_MISS;

    uint4 geometry = pt_hit_records.Load4(at + 4u);
    uint vertex_slot = geometry.w & PT_HIT_SLOT_MASK;
    uint image_slot = pt_hit_records.Load(at + 52u) & PT_HIT_SLOT_MASK;
    uint vertex_bias, vertex_bytes, image_bias, image_bytes;
    if (!PtValidateSlot(vertex_slot, PT_SLOT_KIND_RAW_BUFFER, bin, vertex_bias, vertex_bytes)
        || !PtValidateSlot(image_slot, PT_SLOT_KIND_TEX2D, bin, image_bias, image_bytes)) return PT_STATUS_UNKNOWN;
    uint3 corners;
    uint indexed = PtDecodeIndices(geometry.z & PT_HIT_SLOT_MASK, geometry.x, pt_hit_records.Load(at + 24u),
                                   key.primitive, bin, corners);
    if (indexed != PT_STATUS_HIT) return indexed;
    ByteAddressBuffer vertices = ResourceDescriptorHeap[NonUniformResourceIndex(vertex_slot)];
    float2 uv0, uv1, uv2;
    if (!PtDecodeVertexUV0(vertices, vertex_bias, vertex_bytes, corners.x, bin, uv0)
        || !PtDecodeVertexUV0(vertices, vertex_bias, vertex_bytes, corners.y, bin, uv1)
        || !PtDecodeVertexUV0(vertices, vertex_bias, vertex_bytes, corners.z, bin, uv2)) return PT_STATUS_INVALID;
    float4 placement = asfloat(pt_hit_records.Load4(at + 68u));
    float2 uv = (uv0 * (1.0 - bary.x - bary.y) + uv1 * bary.x + uv2 * bary.y) * placement.xy + placement.zw;
    if (!all(isfinite(uv))) return PT_STATUS_UNKNOWN;
    Texture2D<float4> image = ResourceDescriptorHeap[NonUniformResourceIndex(image_slot)];
    float coverage = image.SampleLevel(pt_linear_wrap, frac(uv), CutoutMip(image, t)).a;
    return coverage >= threshold ? PT_STATUS_HIT : PT_STATUS_MISS;
}

uint SunCandidate(HitKey key, float3 hit_pos, float2 bary, float t, bool front_face) {
    uint at, raw_bin, bin;
    if (!PtResolveRecordOffset(key, at, raw_bin, bin)) return PT_STATUS_INVALID;
    if ((pt_hit_records.Load(at + 4u) & 32u) == 0u) return MeshCandidate(key, at, bin, bary, t, front_face);
    if (sun_instance_bytes < 68u || sun_projection_bytes < 32u) return PT_STATUS_UNKNOWN;
    uint instance = (key.instanceID >> 10u) & 8191u;
    if (instance >= sun_instance_bytes / 68u) return PT_STATUS_UNKNOWN;
    uint slot = sun_instances.Load(instance * 68u + 48u) & PT_HIT_SLOT_MASK;
    uint projection = (sun_instances.Load(instance * 68u + 60u) >> 16u) + (key.instanceID & 1023u);
    if (projection >= sun_projection_bytes / 32u) return PT_STATUS_UNKNOWN;
    uint bias, length_bytes;
    if (!PtValidateSlot(slot, PT_SLOT_KIND_TEX2D, bin, bias, length_bytes)) return PT_STATUS_UNKNOWN;
    float4 row0 = asfloat(sun_projections.Load4(projection * 32u));
    float4 row1 = asfloat(sun_projections.Load4(projection * 32u + 16u));
    float4 position = float4(hit_pos, 1.0);
    float2 uv = float2(dot(row0, position), dot(row1, position));
    float threshold = asfloat(pt_hit_records.Load(at + 84u));
    if (!all(isfinite(uv)) || !isfinite(threshold)) return PT_STATUS_UNKNOWN;
    Texture2D<float4> image = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    float coverage = image.SampleLevel(pt_linear_clamp, uv, 0.0).g;
    return f16tof32(f32tof16(coverage)) >= threshold ? PT_STATUS_HIT : PT_STATUS_MISS;
}
#endif

float CutoutHits(inout RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query, uint partition, RayDesc ray,
                 inout bool unknown, inout SunTally tally) {
    float last_commit = -1.0;
    for (uint candidate = 0u; candidate < MAX_CANDIDATES; ++candidate) {
        if (!query.Proceed()) return last_commit;
#if !PT_LEAN // The query skips procedural primitives, so there is no other candidate.
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE) continue;
        Count(tally, STAT_ALPHA_TESTED);
#endif
        HitKey key;
        key.partition = partition;
        key.instanceIndex = query.CandidateInstanceIndex();
        key.instanceID = query.CandidateInstanceID();
        key.contribution = query.CandidateInstanceContributionToHitGroupIndex();
        key.geometry = query.CandidateGeometryIndex();
        key.primitive = query.CandidatePrimitiveIndex();
        float t = query.CandidateTriangleRayT();
        uint result = SunCandidate(key, ray.Origin + ray.Direction * t, query.CandidateTriangleBarycentrics(), t,
                                   query.CandidateTriangleFrontFace());
        if (result == PT_STATUS_HIT) {
            query.CommitNonOpaqueTriangleHit();
            last_commit = query.CommittedRayT();
            Count(tally, STAT_ALPHA_COMMITTED);
        } else if (result == PT_STATUS_MISS) {
            Count(tally, STAT_ALPHA_SKIP);
        } else {
            unknown = true;
            Count(tally, STAT_ALPHA_UNKNOWN);
        }
    }
    query.Abort();
    unknown = true;
    Count(tally, STAT_ALPHA_LIMIT);
    return last_commit;
}

uint NearBlocker(float3 origin, float3 dir, float least, inout bool unknown,
                 inout SunTally tally) {
    for (uint walk = 0u; walk < 2u; ++walk) {
        RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
        RayDesc ray = MakeRay(origin, dir, least, FAR_RAY);
        query.TraceRayInline(near_scene, RAY_FLAG_NONE, NEAR_MASK, ray);
        float cutout = CutoutHits(query, 0u, ray, unknown, tally);
        if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return HIT_CLEAR;

        float t = query.CommittedRayT();
        if (t == cutout || query.CommittedTriangleFrontFace() || t >= 0.4) return HIT_BLOCKED;
        uint record = (query.CommittedInstanceContributionToHitGroupIndex() & 0x3FFFu)
                    + query.CommittedGeometryIndex();
        if (record >= sun_hit_record_count) {
            Count(tally, STAT_UNKNOWN_RECORD);
            return HIT_UNKNOWN;
        }
        if (walk == 1u || (pt_hit_records.Load(PT_HIT_RECORD_BYTES * record) & (1u << 13u)) == 0u) return HIT_BLOCKED;
        Count(tally, STAT_RECEIVER_SKIPPED);
        least = t + 0.001;
    }
    return HIT_UNKNOWN;
}

bool FarBlocker(RayDesc ray, inout bool unknown, inout SunTally tally) {
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
    query.TraceRayInline(far_scene, RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | FAR_FACES, FAR_MASK, ray);
    CutoutHits(query, 1u, ray, unknown, tally);
    return query.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
}

float3 SampleCone(float2 u, float3 axis, float3 t, float3 bt) {
    float drop = u.x * cone_height;
    float sin_t = sqrt(saturate(drop * (2.0 - drop)));
    float phi = TWO_PI * u.y;
    return normalize(t * (sin_t * cos(phi)) + bt * (sin_t * sin(phi)) + axis * (1.0 - drop));
}

float SampleVisibility(float3 origin, float3 dir, float least, float stock, float cover, inout SunTally tally) {
    bool unknown = false;
    uint near_hit = NearBlocker(origin, dir, least, unknown, tally);
    bool blocked = near_hit == HIT_BLOCKED;
    unknown = unknown || near_hit == HIT_UNKNOWN;
    if (near_hit == HIT_CLEAR && Has(FAR_BOUND)) {
        RayDesc ray = MakeRay(origin, dir, SphereExit(origin, dir), FAR_RAY);
        blocked = FarBlocker(ray, unknown, tally);
    }
    uint outcome = blocked ? STAT_BLOCKED : unknown ? STAT_CANDIDATE : STAT_CLEAR;
    Count(tally, outcome);
#if !PT_LEAN
    Count(tally, STAT_TOTAL);
#endif
    return blocked ? 0.0 : unknown ? stock * stock : cover;
}

float CloudCover(float3 P, out bool live) {
    live = false;
    if ((sun_bias_bound & SUN_CLOUDS_VALID) == 0u || sun_cloud_tex_slot == 0u) return 1.0;
    float2 k = asfloat(sun_cloud_buf.Load2(580u));
    float4 c0 = asfloat(sun_cloud_proj.Load4(528u));
    float4 c1 = asfloat(sun_cloud_proj.Load4(544u));
    float4 c2 = asfloat(sun_cloud_proj.Load4(560u));
    if (!all(isfinite(k)) || !all(isfinite(c0)) || !all(isfinite(c1)) || !all(isfinite(c2))) return 1.0;
    float3 c = float3(
        dot(c0.xyz, P) + c0.w,
        dot(c1.xyz, P) + c1.w,
        dot(c2.xyz, P) + c2.w
    );
    float2 s = abs(c.xy * 2.0 - 1.0);
    float3 cloud = 0.0;
    float edge = 1.0;
    [branch] if (s.x <= 1.0 && s.y <= 1.0) {
        Texture2D<float4> cloud_tex = ResourceDescriptorHeap[sun_cloud_tex_slot];
        cloud = cloud_tex.SampleLevel(pt_linear_clamp, c.xy, 1.0).xyz;
        edge = saturate(10.0 * (max(s.x, s.y) - 0.9));
    }
    float o = min(cloud.z, max(0.0, mad(cloud.y, c.z, -cloud.x)));
    float through = saturate(exp2(-1.442695 * o) + k.y);
    float cover = mad(k.x - through, edge, through);
    if (!isfinite(cover)) return 1.0;
    live = true;
    return saturate(cover);
}

float ReceiverParallax(uint2 px, float depth, float3 normal) {
    if ((sun_bias_bound & 2u) == 0u || min(sun_surface_depth_slot, min(sun_height_slot, sun_flags_slot)) == 0u) return 0.0;
    Texture2D<float4> surface_depth = ResourceDescriptorHeap[sun_surface_depth_slot];
    float flat_depth = surface_depth.Load(int3(px, 0)).x;
    if (!(abs(depth - flat_depth) >= 1e-5)) return 0.0;
    Texture2D<uint4> surface_flags = ResourceDescriptorHeap[sun_flags_slot];
    uint flags = surface_flags.Load(int3(px, 0)).y;
    if ((flags & 3u) == 1u || (flags & 7u) == 2u || (flags & 64u) != 0u) return 0.0;
    float height_limit = 0.5 * asfloat(sun_material.Load(308u));
    if (!isfinite(height_limit) || !(height_limit > 0.0)) return 0.0;
    Texture2D<float4> heights = ResourceDescriptorHeap[sun_height_slot];
    float height = heights.Load(int3(px, 0)).x * 2.0 - 1.0;
    float shift = abs(height) * height * 5.759041786 * height_limit;
    float along = -dot(normal, normalize(ViewRay(px)));
    return 0.5 * min(abs(shift), height_limit) + 1.5 * abs(clamp(shift * along, -height_limit, height_limit));
}

[RootSignature(SUN_ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 px = id.xy;
    if (any(px >= size)) return;
    float stock = in_stock.Load(int3(px, 0));
    float depth = DepthAt(px);
    mask_out[px] = stock;
    if (IsSky(depth) || LeftOfDivider(px) || sun_override == OVERRIDE_ONE) return;
    if (sun_override == OVERRIDE_ZERO) {
        mask_out[px] = 0.0;
        return;
    }
    float z = LinearZ(depth);
    float3 P = Position(px, z);
    float weight = NearWeight(P);
    if (!(weight > 0.0)) return;
    float3 N = DecodeTitleNormal(in_normal.Load(int3(px, 0)).yzw);
    if (!(dot(N, to_sun) > 0.0)) return;

    float live_k = (sun_bias_bound & 1u) != 0u ? asfloat(sun_constants.Load(208u)) : -1.0;
    bool live_bias = isfinite(live_k) && live_k >= 0.0;
    float parallax = ReceiverParallax(px, depth, N);
    bool live_clouds = false;
    float cover = CloudCover(P, live_clouds);
    if ((sun_bias_bound & SUN_CLOUDS_REQUIRED) != 0u && !live_clouds) return;
    float k = live_bias ? live_k : 0.0005;
    float lift = 0.0025 * abs(z);
    float3 origin = live_bias ? P + N * lift : P * 0.9995 + N * max(0.015, lift);
    float least = max(0.001, 2.0 * k * abs(z) + parallax);
    float3 t, bt;
    Basis(to_sun, t, bt);
    uint samples = clamp(spp, 1u, 16u);
    BlockSequence sequence = MakeBlockSequence(px, frame_index, samples, 0u);
    uint counts[STAT_WORDS] = (uint[STAT_WORDS])0;
    counts[STAT_LIVE_BIAS] = live_bias ? 1u : 0u;
    counts[STAT_LIVE_PARALLAX] = parallax > 0.0 ? 1u : 0u;
    counts[STAT_LIVE_CLOUDS] = live_clouds ? 1u : 0u;
    float visible = 0.0;
#if PT_LEAN
    SunTally tally = (SunTally)0;
#else
#define tally counts
#endif
    for (uint i = 0u; i < samples; ++i) {
        visible += SampleVisibility(origin, SampleCone(BlockSample(sequence, i), to_sun, t, bt), least, stock, cover, tally);
    }
    visible = lerp(stock * stock, visible / float(samples), weight);
    mask_out[px] = sqrt(saturate(visible));
    if ((sun_bias_bound & SUN_STATS_BOUND) == 0u) return;
#if PT_LEAN
    Unpack(tally, samples, counts);
#endif

    [unroll]
    for (uint i = STAT_RECEIVER_SKIPPED; i <= STAT_LIVE_CLOUDS; ++i) {
        uint total = WaveActiveSum(counts[i]);
        if (WaveIsFirstLane() && total != 0u) stats.InterlockedAdd(4u * i, total);
        counts[i] = 0u;
    }
    if (Counts(px)) {
        counts[STAT_DARK_BUT_CLEAR] = stock < STOCK_DARK && counts[STAT_CLEAR] == samples ? 1u : 0u;
        AddCounts(counts);
    }
}
