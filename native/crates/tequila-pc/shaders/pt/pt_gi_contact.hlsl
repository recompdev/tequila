// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -WX -I native/crates/tequila-pc/shaders/pt -Fo pt_gi_bounce.dxil native/crates/tequila-pc/shaders/pt/pt_gi_contact.hlsl
// (dxcompiler 1.8.2502.11 gives the tracked bytes.)

#define PT_SHARED_SUN_HELPER
#include "pt_common.hlsli"
#include "pt_contact_filter.hlsli"
#include "pt_irradiance_cache.hlsli"

Texture2D<float4>   in_stock : register(t2);
RWTexture2D<float4> gi_out   : register(u0);

#define STRIKE_RAY (RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_CULL_NON_OPAQUE)
#define SUN_RAY (STRIKE_RAY | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH)

static const uint DIFFUSE_MASK = 0x58u;
static const uint SUN_MASK = 0xE5u;

static const uint STOCK_FROM_SHADED = 4u;
static const uint SHADED_FROM_CACHE = 8u;

static const float NEAREST_STRIKE = 0.05;
static const float CONTACT_SHARE = 0.45;
static const float CONTACT_FLOOR = 0.68;
static const float BOUNCE_FIREFLY = 5.0;
static const float BOUNCE_LEAST_LIMIT = 1.0 / 32.0;
static const float SUN_RAY_START = 0.03;
static const float SUN_RAY_END = 40.0;
static const float SUN_AIR_HEIGHT = 0.25;
static const float LUMA_MOST = 256.0;
static const float BRIGHTEST_SUN = 65504.0;
static const float LUMA_STEPS = 256.0;

static const uint SUN_LIGHT_RGB = 0x12Cu;
static const uint SUN_SCALE_FACTOR = 0x54u;
static const uint SUN_CLOUD_SHARE = 0x114u;
static const uint SUN_CLOUD_VISIBILITY = 0x244u;

static const uint STAT_HIT = 0u;
static const uint STAT_MISS = 1u;
static const uint STAT_TOTAL = 2u;
static const uint STAT_POSITIONS = 3u;
static const uint STAT_NO_POSITIONS = 4u;
static const uint STAT_CACHE_LIT = 5u;
static const uint STAT_CACHE_OUTSIDE = 6u;
static const uint STAT_CACHE_UNLIT = 7u;
static const uint STAT_PROBES_HIDDEN = 8u;
static const uint STAT_SCREEN_ALBEDO = 9u;
static const uint STAT_FIREFLY = 10u;
static const uint STAT_PROBES_TESTED = 11u;
static const uint STAT_SUN_LIT = 12u;
static const uint STAT_STOCK_LUMA = 13u;
static const uint STAT_FINAL_LUMA = 14u;

// What the rays of a pixel, eight at most, add to the counts above. It stays in two registers while
// they are traced: four bits for what a ray adds one to, eight for its probes. An array that is
// indexed while the shader runs would go to memory instead.
static const uint ONE_HIT          = 1u;
static const uint ONE_POSITIONS    = 1u << 4u;
static const uint ONE_NO_POSITIONS = 1u << 8u;
static const uint ONE_CACHE_LIT    = 1u << 12u;
static const uint ONE_OUTSIDE      = 1u << 16u;
static const uint ONE_UNLIT        = 1u << 20u;
static const uint ONE_ALBEDO       = 1u << 24u;
static const uint ONE_FIREFLY      = 1u << 28u;
// The second register.
static const uint ONE_TESTED       = 1u;
static const uint ONE_HIDDEN       = 1u << 8u;
static const uint ONE_SUN_LIT      = 1u << 16u;

void Count(uint at, uint found) {
    if (found != 0u) stats.InterlockedAdd(4u * at, found);
}

// Each conversion must be valid independently. Two bad signs can otherwise
// cancel in the product, and an invalid sample would still replace stock GI.
float Exposure(uint at) {
    float v = asfloat(in_exposure.Load(exposure_shift + at));
    return PtFinite1(v) && v > 0.0 && v < 65504.0 ? v : 0.0;
}

float Max3(float3 v) { return max(v.x, max(v.y, v.z)); }

float Luma(float3 light) { return dot(light, float3(0.2126, 0.7152, 0.0722)); }

uint LumaSteps(float luma) { return uint(min(max(luma, 0.0), LUMA_MOST) * LUMA_STEPS + 0.5); }

bool NearestOpaque(RaytracingAccelerationStructure scene, RayDesc ray, out Struck struck) {
    RayQuery<STRIKE_RAY> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, DIFFUSE_MASK, ray);
    query.Proceed(); // Nothing it could stop at: only opaque triangles are left.
    struck = (Struck)0;
    if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return false;
    struck.t = query.CommittedRayT();
    struck.instance = query.CommittedInstanceIndex();
    struck.geometry = query.CommittedGeometryIndex();
    struck.primitive = query.CommittedPrimitiveIndex();
    struck.to_object = query.CommittedWorldToObject3x4();
    return true;
}

bool Strikes(float3 origin, float3 dir, float reach, out Struck struck) {
    bool hit = NearestOpaque(near_scene, MakeRay(origin, dir, RAY_START, reach), struck);
    float leave = SphereExit(origin, dir);
    if (!hit && Has(FAR_BOUND) && leave < reach) {
        hit = NearestOpaque(far_scene, MakeRay(origin, dir, leave, reach), struck);
        struck.far = true;
    }
    return hit;
}

float3 HitAlbedo(float3 at, inout uint2 counts) {
    float3 yz = cross(ray_y, ray_z);
    float inv_volume = 1.0 / dot(ray_x, yz);
    float z = dot(at, cross(ray_x, ray_y)) * inv_volume;
    if (!Has(ALBEDO_BOUND) || !(z > 0.0)) return bounce_albedo;
    float2 ndc = float2(dot(at, yz), dot(at, cross(ray_z, ray_x))) * (inv_volume / z);
    float2 pixel = float2(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y) / inv_size + jitter;
    if (!all(pixel >= 0.0) || !all(pixel < float2(size))) return bounce_albedo;
    float depth = DepthAt(int2(pixel));
    if (IsSky(depth) || !(abs(LinearZ(depth) - z) <= max(0.1, 0.01 * z))) return bounce_albedo;
    counts.x += ONE_ALBEDO;
    return saturate(in_albedo.Load(int3(pixel, 0)).rgb);
}

bool SeesSun(float3 from) {
    RayQuery<SUN_RAY> query;
    query.TraceRayInline(near_scene, RAY_FLAG_NONE, SUN_MASK, MakeRay(from, to_sun, SUN_RAY_START, SUN_RAY_END));
    query.Proceed();
    return query.CommittedStatus() != COMMITTED_TRIANGLE_HIT;
}

float3 LiveSunColor() {
    bool has_light = Has(SUN_LIGHT_BOUND);
    bool has_scale = Has(SUN_SCALE_BOUND);
    bool has_clouds = Has(SUN_CLOUDS_BOUND);
    float3 light_rgb = has_light ? asfloat(in_sun_light.Load3(sun_light_shift + PT_SUN_LIGHT_RGB)) : 1.0;
    float scale_factor = has_scale ? asfloat(in_sun_scale.Load(sun_scale_shift + PT_SUN_SCALE_FACTOR)) : 1.0;
    bool clouds_valid = true;
    float through = has_clouds ? PtSunThroughCloudsBuf(in_sun_clouds, sun_clouds_shift, clouds_valid) : 1.0;
    bool refused = false;
    return PtFoldLiveSunColor(
        Has(BOUNCE_SUN), sun_color, has_light, light_rgb, has_scale, scale_factor, has_clouds, through, clouds_valid, refused
    );
}

float3 SunAt(float3 from, float3 normal, float3 live_sun, inout uint2 counts) {
    float facing = dot(normal, to_sun);
    if (!any(live_sun > 0.0) || !(facing > 0.0) || !SeesSun(from)) return 0.0;
    bool air_valid = false;
    float3 air = PtSampleSunAir(sun_air, linear_clamp, air_valid);
    if (!air_valid) return 0.0;
    counts.y += ONE_SUN_LIT;
    return live_sun * air * facing;
}

bool Bounced(float3 origin, float3 dir, Struck struck, float3 live_sun, inout uint2 counts, out float3 light) {
    light = 0.0;
    float3 at = origin + dir * struck.t;
    float3 normal = -dir;
    bool exact = false;
    if (struck.far) {
        if (Has(FAR_POSITIONS)) exact = HitNormal(rt_far, struck, dir, normal);
    } else {
        if (Has(NEAR_POSITIONS)) exact = HitNormal(rt_near, struck, dir, normal);
    }
    counts.x += exact ? ONE_POSITIONS : ONE_NO_POSITIONS;
    float3 irradiance;
    float3 lookup = at + normal * max(0.05, 0.0018 * length(at));
    uint tested = 0u;
    uint hidden = 0u;
    uint found = IcSample(lookup, normal, tested, hidden, irradiance);
    counts.y += tested * ONE_TESTED + hidden * ONE_HIDDEN;
    counts.x += found == IC_LIT ? ONE_CACHE_LIT : found == IC_OUTSIDE ? ONE_OUTSIDE : ONE_UNLIT;
    if (found != IC_LIT) return false;
    float3 shaded = Exposure(SHADED_FROM_CACHE) * irradiance + SunAt(lookup, normal, live_sun, counts);
    light = Exposure(STOCK_FROM_SHADED) * shaded * HitAlbedo(at, counts) * (2.0 / TWO_PI);
    return PtFinite3(light);
}

float3 ClampFirefly(float3 light, float limit, inout uint2 counts) {
    float most = Max3(light);
    if (!(most > limit)) return light;
    counts.x += ONE_FIREFLY;
    return light * (limit / most);
}

float3 KeepsLuma(float3 light, float3 stock) {
    float3 safe_stock = max(stock, 0.0);
    float3 safe_light = max(light, 0.0);
    float stock_luma = Luma(safe_stock);
    float missing = CONTACT_FLOOR * stock_luma - Luma(safe_light);
    return missing > 0.0 && stock_luma > 1e-6 ? safe_light + safe_stock * (missing / stock_luma) : safe_light;
}

// SobolSecondReversed of pt_common.hlsli without its loop over the bits of the index, which for a
// steady sequence grows with the frame's. Bit k of the index adds the polynomial (x + 1)^k, so all
// together are the index with x + 1 put in for x.
uint SobolSecond(uint index) {
    index ^= index >> 16u;
    index ^= (index >> 8u) & 0x00FF00FFu;
    index ^= (index >> 4u) & 0x0F0F0F0Fu;
    index ^= (index >> 2u) & 0x33333333u;
    return index ^ ((index >> 1u) & 0x55555555u);
}

// BlockSample
float2 RaySample(BlockSequence s, uint i) {
    uint index = s.first + i;
    return float2(ToUnit(OwenScramble(index, s.seeds.x)), ToUnit(OwenScramble(SobolSecond(index), s.seeds.y)));
}

float4 ContactBounce(uint2 px, float depth, float3 stock, out float4 surface, out float reference,
                     inout uint2 counts) {
    surface = 0.0;
    reference = 0.0;
    const float4 unchanged = float4(0.0, 0.0, 0.0, 1.0);
    if (IsSky(depth) || LeftOfDivider(px)) return unchanged;
    if (gi_override != 0u) return gi_override == OVERRIDE_ZERO ? 0.0 : unchanged;
    float z = LinearZ(depth);
    float3 P = Position(px, z);
    float weight = NearWeight(P);
    float strength = gi_strength * weight * CONTACT_SHARE;
    float scale = Has(IC_BOUND) ? Exposure(SHADED_FROM_CACHE) * Exposure(STOCK_FROM_SHADED) : 0.0;
    float bounce = scale > 0.0 && scale < 65504.0 ? bounce_strength * weight : 0.0;
    if (!(strength > 0.0 || bounce > 0.0)) return unchanged;

    float3 Ns = DecodeTitleNormal(in_normal.Load(int3(px, 0)).yzw);
    surface = float4(Ns, z);
    float3 Ng = GeometricNormal(px, z, P, Ns);
    float3 origin = BiasedOrigin(P, Ng, z);
    float3 t, bt;
    Basis(Ns, t, bt);
    uint samples = clamp(spp, 1u, 8u);
    BlockSequence sequence;
    if (Has(STEADY_SAMPLES)) {
        sequence = MakeSteadyBlockSequence(px, frame_index, samples, 0x9E3779B9u);
    } else {
        uint state = SeedPixel(px, frame_index ^ 0x9E3779B9u);
        sequence.first = 0u;
        sequence.seeds.x = NextUint(state);
        sequence.seeds.y = NextUint(state);
    }
    float reach = bounce > 0.0 ? max(gi_bounce_radius, gi_radius) : gi_radius;
    // Stock is already exposed. Don't let an exposure swing raise the
    // dark-surface floor without bound. Filter relative to this pixel's
    // reference so a bright headlight cannot spill into a dark neighbour.
    reference = max(Max3(stock), saturate(scale) * BOUNCE_LEAST_LIMIT);
    float limit = BOUNCE_FIREFLY * reference;
    float3 live_sun = bounce > 0.0 ? LiveSunColor() : 0.0;
    float open = 0.0;
    float replaced = 0.0;
    float3 light = 0.0;
    for (uint i = 0u; i < samples; ++i) {
        float3 dir = CosineHemisphere(Ns, t, bt, RaySample(sequence, i));
        Struck struck;
        if (!(dot(dir, Ng) > 0.0) || !Strikes(origin, dir, reach, struck)) {
            open += 1.0;
            continue;
        }
        counts.x += ONE_HIT;
        open += smoothstep(NEAREST_STRIKE, gi_radius, struck.t);
        float share = saturate(bounce * (1.0 - smoothstep(NEAREST_STRIKE, gi_bounce_radius, struck.t)));
        float3 bounced;
        if (!(share > 0.0) || !Bounced(origin, dir, struck, live_sun, counts, bounced)) continue;
        replaced += share;
        light += share * ClampFirefly(bounced, limit, counts);
    }
    float per_sample = 1.0 / float(samples);
    float contact = max(lerp(1.0, MultiBounce(open * per_sample, bounce_albedo), strength), CONTACT_FLOOR);
    return float4(light * (per_sample / max(reference, 1e-8)), contact * (1.0 - replaced * per_sample));
}

[RootSignature(PT_ROOT IC_ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 px = id.xy;
    uint2 counts = 0u;
    float4 surface = 0.0;
    float reference = 0.0;
    float4 estimate = 0.0;
    if (all(px < size)) {
        estimate = ContactBounce(px, DepthAt(px), in_stock.Load(int3(px, 0)).rgb, surface, reference, counts);
    }
    estimate = FilterContact(surface, estimate);
    if (any(px >= size)) return;
    // Read again, so that the rays need not keep it.
    float4 stock = in_stock.Load(int3(px, 0));
    float3 lit = stock.rgb * estimate.w + estimate.rgb * reference;
    if (surface.w > 0.0) lit = min(KeepsLuma(lit, stock.rgb), 65504.0);
    gi_out[px] = float4(lit, stock.a);
    if (surface.w > 0.0 && Counts(px)) {
        uint samples = clamp(spp, 1u, 8u);
        uint hits = counts.x & 15u;
        Count(STAT_HIT, hits);
        Count(STAT_MISS, samples - hits);
        Count(STAT_TOTAL, samples);
        Count(STAT_POSITIONS, (counts.x >> 4u) & 15u);
        Count(STAT_NO_POSITIONS, (counts.x >> 8u) & 15u);
        Count(STAT_CACHE_LIT, (counts.x >> 12u) & 15u);
        Count(STAT_CACHE_OUTSIDE, (counts.x >> 16u) & 15u);
        Count(STAT_CACHE_UNLIT, (counts.x >> 20u) & 15u);
        Count(STAT_PROBES_HIDDEN, (counts.y >> 8u) & 255u);
        Count(STAT_SCREEN_ALBEDO, (counts.x >> 24u) & 15u);
        Count(STAT_FIREFLY, counts.x >> 28u);
        Count(STAT_PROBES_TESTED, counts.y & 255u);
        Count(STAT_SUN_LIT, counts.y >> 16u);
        float exposure = Has(IC_BOUND) ? Exposure(STOCK_FROM_SHADED) : 0.0;
        if (exposure > 0.0) {
            Count(STAT_STOCK_LUMA, LumaSteps(Luma(stock.rgb) / exposure));
            Count(STAT_FINAL_LUMA, LumaSteps(Luma(lit) / exposure));
        }
        stats.InterlockedMax(4u * STAT_TICK, frame_index);
    }
}
