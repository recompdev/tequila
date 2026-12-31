// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -WX -I native/crates/tequila-pc/shaders/pt -Fo pt_gi_real_bounce.dxil native/crates/tequila-pc/shaders/pt/pt_gi_bounce.hlsl
// (dxcompiler 1.8.2502.11 gives the tracked bytes.)

// Nothing ever turns the counts per material bin on for this pass (pt_diag_enabled), and they are
// some 300 atomic operations and a test for each.
#define PT_NO_BIN_DIAG
#include "pt_gi_shared.hlsli"

// The counts of a pixel's rays, eight at most: four bits each. Only a light that a ray cannot tell
// about has eight, since a ray can meet two. Arrays that are indexed while the shader runs would go
// to memory instead.
struct Tally {
    uint rays;
    uint more;
    uint2 reasons;
    uint cases;
};

static const uint ONE_HIT         = 1u;
static const uint ONE_MISS        = 1u << 4u;
static const uint ONE_UNKNOWN     = 1u << 8u;
static const uint ONE_SUN_LIT     = 1u << 12u;
static const uint ONE_RIS_LIT     = 1u << 16u;
static const uint ONE_INVALID     = 1u << 20u;
static const uint ONE_BELOW       = 1u << 24u;
static const uint ONE_IC_FALLBACK = 1u << 28u;
// Of `more`
static const uint ONE_VIS_UNKNOWN = 1u;
static const uint ONE_SUN_REFUSED = 1u << 8u;
static const uint ONE_LAST_CASE   = 1u << 12u;

void TallyReason(uint reason, inout Tally tally) {
    if (reason < 8u) {
        tally.reasons.x += 1u << (4u * reason);
    } else if (reason < PT_UNKNOWN_REASONS) {
        tally.reasons.y += 1u << (4u * (reason - 8u));
    }
}

// CountUnknown for a light
void TallyLight(inout Tally tally) {
    tally.rays += ONE_UNKNOWN;
    TallyReason(PT_UNKNOWN_LIGHT_RAY, tally);
}

// RecordReason
void TallyFailure(uint reason, inout Tally tally) {
    TallyReason(reason, tally);
    if (reason == PT_UNKNOWN_INDEX_RANGE && pt_oob_subcase < PT_OOB_SUBCASES) {
        if (pt_oob_subcase < 8u) {
            tally.cases += 1u << (4u * pt_oob_subcase);
        } else {
            tally.more += ONE_LAST_CASE;
        }
        if (pt_oob_subcase >= PT_OOB_P53_F_GT_LEN) {
            tally.cases += 1u << (4u * PT_OOB_PACKED53_TRI);
            [branch] if ((pt_scene_flags & PT_SCENE_FLAG_PACKED53_SAMPLE) != 0u) {
                CapturePacked53Failure(pt_failed_key, pt_oob_subcase);
            }
        }
    }
    if (reason == PT_UNKNOWN_GEOMETRY_SLOT || reason == PT_UNKNOWN_TEXTURE_SLOT) TallyReason(pt_unknown_slot, tally);
}

void Count(uint at, uint found) {
    if (found != 0u) stats.InterlockedAdd(4u * at, found);
}

// Two counts of a wave in one sum: 128 lanes with 16 each stay far below 65536.
void CountPair(uint at, uint own, uint other_at, uint other) {
    uint found = WaveActiveSum(own | (other << 16u));
    if (WaveIsFirstLane()) {
        Count(at, found & 0xFFFFu);
        Count(other_at, found >> 16u);
    }
}

uint Four(uint packed, uint n) { return (packed >> (4u * n)) & 15u; }

void FlushTally(Tally tally, bool exposed, bool replaced) {
    CountPair(STAT_REAL_HIT, Four(tally.rays, 0u), STAT_REAL_MISS, Four(tally.rays, 1u));
    CountPair(STAT_REAL_UNKNOWN, Four(tally.rays, 2u), STAT_REAL_SUN_LIT, Four(tally.rays, 3u));
    CountPair(STAT_REAL_RIS_LIT, Four(tally.rays, 4u), STAT_REAL_INVALID, Four(tally.rays, 5u));
    CountPair(STAT_REAL_BELOW_HORIZON, Four(tally.rays, 6u), STAT_REAL_IC_FALLBACK, Four(tally.rays, 7u));
    CountPair(STAT_REAL_VIS_UNKNOWN, tally.more & 255u, STAT_REAL_SUN_REFUSED, Four(tally.more, 2u));
    CountPair(STAT_REAL_EXPOSURE, uint(exposed), STAT_REAL_NO_EXPOSURE, uint(!exposed));
    CountPair(STAT_REAL_REPLACED, uint(replaced), STAT_REAL_FALLBACK, uint(!replaced));
    uint traced = WaveActiveSum(exposed ? clamp(spp, 1u, 8u) : 0u);
    if (WaveIsFirstLane()) {
        Count(STAT_REAL_TOTAL, traced);
        stats.InterlockedMax(4u * STAT_TICK, frame_index);
    }
    // Every subcase has a reason as well, so most waves are done here.
    if (!WaveActiveAnyTrue(any(tally.reasons != 0u))) return;
    [unroll] for (uint r = 0u; r < 8u; ++r) {
        uint late = r + 8u;
        if (late < PT_UNKNOWN_REASONS) {
            CountPair(STAT_REAL_REASONS + r, Four(tally.reasons.x, r), STAT_REAL_REASONS + late, Four(tally.reasons.y, r));
        } else {
            CountPair(STAT_REAL_REASONS + r, Four(tally.reasons.x, r), STAT_REAL_REASONS + r, 0u);
        }
    }
    [unroll] for (uint c = 0u; c < 8u; c += 2u) {
        CountPair(STAT_REAL_OOB_SUBCASES + c, Four(tally.cases, c), STAT_REAL_OOB_SUBCASES + c + 1u, Four(tally.cases, c + 1u));
    }
    CountPair(STAT_REAL_OOB_SUBCASES + 8u, Four(tally.more, 3u), STAT_REAL_OOB_SUBCASES + 8u, 0u);
}

bool IncomingDiffuse(
    uint2 pixel,
    float3 P,
    float3 Ng,
    float3 Ns,
    inout Tally tally,
    out float3 value
) {
    value = float3(0.0, 0.0, 0.0);
    bool full_est = (pt_scene_flags & PT_SCENE_FLAG_FULL_ESTIMATOR) != 0u;
    float z = length(P);
    float3 origin = BiasedOrigin(P, Ng, z);
    float3 T, B;
    Basis(Ns, T, B);

    uint state = SeedPixel(pixel, frame_index ^ 0x9E3779B9u);
    uint seed_x = NextUint(state);
    uint2 seeds = uint2(seed_x, NextUint(state));
    uint samples = clamp(spp, 1u, 8u);

    bool sun_refused = false;
    float3 live_sun = ResolveBounceLiveSun(sun_refused);
    if (sun_refused) {
        tally.more += ONE_SUN_REFUSED;
    }
    bool has_sun = any(live_sun > 0.0) && dot(to_sun, to_sun) > 0.5;
    bool has_lights = (pt_scene_flags & PT_SCENE_FLAG_LIGHTS_BOUND) != 0u && pt_pc_light_count > 0u;

    PtIcHandle ic = (PtIcHandle)0;
    bool ic_usable = false;
    float shaded_from_cache = 0.0;
    if (full_est && (pt_scene_flags & PT_SCENE_FLAG_IC_BOUND) != 0u) {
        ic = ResolveBindlessIc();
        bool ic_exp_valid = false;
        shaded_from_cache = ic.valid ? ReadExposureWord(EXPOSURE_SHADED_FROM_CACHE, ic_exp_valid) : 0.0;
        ic_usable = ic.valid && ic_exp_valid;
    }
    float fb_albedo = saturate(bounce_albedo > 0.0 ? bounce_albedo : 0.5);
    float3 sky_fallback = (full_est && (pt_scene_flags & PT_SCENE_FLAG_SKY_FALLBACK) != 0u && PtFinite3(float3(pt_sky_r, pt_sky_g, pt_sky_b)))
        ? max(float3(pt_sky_r, pt_sky_g, pt_sky_b), 0.0)
        : float3(0.0, 0.0, 0.0);

    float3 sum_rad = float3(0.0, 0.0, 0.0);
    uint valid_samples = 0u;

    for (uint i = 0u; i < samples; ++i) {
        float3 dir = CosineHemisphere(Ns, T, B, OwenSobol2(i, seeds));
        if (dot(dir, Ng) <= 0.0) {
            tally.rays += ONE_BELOW;
            continue;
        }
        Surface hit;
        uint status = TraceSurface(origin, dir, RAY_START, NEAR_RAY, DIFFUSE_MASK, hit);
        if (status == PT_STATUS_MISS) {
            tally.rays += ONE_MISS;
        } else if (status != PT_STATUS_HIT) {
            tally.rays += full_est && status == PT_STATUS_INVALID ? ONE_INVALID : ONE_UNKNOWN;
            TallyFailure(pt_unknown_reason, tally);
        }
        if (status != PT_STATUS_HIT) {
            if (!full_est) continue;
            // One lookup for the sky and for surfaces that cannot be read, so that the lanes of a
            // wave which met either make it together.
            bool sky = status == PT_STATUS_MISS;
            float3 light = sky ? sky_fallback : 0.0;
            [branch] if (ic_usable) {
                float3 ic_irrad;
                float3 lookup = sky ? origin : hit.P + hit.Ng * max(0.05, 0.0018 * length(hit.P));
                if (PtSampleBindlessIc(ic, lookup, sky ? dir : hit.Ng, ic_irrad)) {
                    if (!sky) tally.rays += ONE_IC_FALLBACK;
                    light = sky ? max(shaded_from_cache * ic_irrad * PT_INV_PI, 0.0)
                                : max(shaded_from_cache * ic_irrad * (fb_albedo * PT_INV_PI), 0.0);
                }
            }
            sum_rad += light;
            continue;
        }

        float3 V_hit = -dir;
        float3 L_out = max(hit.Le, 0.0);
        bool drop_legacy = false;

        if (has_sun) {
            float NoL_sun = dot(hit.Ns, to_sun);
            if (NoL_sun > 0.0 && dot(hit.Ng, to_sun) > 0.0) {
                float vis = 0.0;
                float3 sun_orig = hit.P + hit.Ng * max(0.015, 0.0018 * length(hit.P));
                uint vst = TraceVisibility(sun_orig, to_sun, NEAR_RAY, SUN_MASK, vis);
                if (vst == PT_STATUS_UNKNOWN) {
                    if (full_est) {
                        tally.more += ONE_VIS_UNKNOWN;
                    } else {
                        TallyLight(tally);
                        drop_legacy = true;
                    }
                } else if (vis > 0.0) {
                    tally.rays += ONE_SUN_LIT;
                    L_out += EvalBSDF(hit, V_hit, to_sun) * live_sun * (NoL_sun * vis);
                }
            }
        }

        if (!drop_legacy && has_lights) {
            bool ris_unknown = false;
            float3 local_rad = EstimateLocalRIS(hit, V_hit, state, ris_unknown);
            if (ris_unknown) {
                if (full_est) {
                    tally.more += ONE_VIS_UNKNOWN;
                } else {
                    TallyLight(tally);
                    drop_legacy = true;
                }
            } else if (any(local_rad > 0.0)) {
                tally.rays += ONE_RIS_LIT;
                L_out += local_rad;
            }
        }

        if (drop_legacy) {
            continue;
        }
        tally.rays += ONE_HIT;

        [branch] if (full_est && ic_usable) {
            float3 ic_irrad;
            float3 lookup = hit.P + hit.Ng * max(0.05, 0.0018 * length(hit.P));
            if (PtSampleBindlessIc(ic, lookup, hit.Ns, ic_irrad)) {
                L_out += PtDiffuseAlbedo(hit) * PT_INV_PI * (shaded_from_cache * ic_irrad);
            }
        }

        if (all(isfinite(L_out))) {
            sum_rad += max(L_out, 0.0);
            valid_samples += 1u;
        }
    }

    if (full_est) {
        value = sum_rad / float(samples);
        return all(isfinite(value));
    }
    if (valid_samples == 0u) {
        return false;
    }
    value = sum_rad / float(valid_samples);
    return all(isfinite(value));
}

[RootSignature(PT_SCENE_BINDLESS_ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 px = id.xy;
    if (any(px >= size)) return;

    float4 stock = in_stock.Load(int3(px, 0));
    float depth = DepthAt(px);
    gi_out[px] = stock;
    if (IsSky(depth) || LeftOfDivider(px)) return;

    if (gi_override == OVERRIDE_ZERO) {
        gi_out[px] = float4(0.0, 0.0, 0.0, stock.a);
        return;
    }
    if (gi_override != 0u) return;

    Tally tally = (Tally)0;
    bool exposed;
    bool replaced = false;
    float exp_scale = ReadExposureWord(EXPOSURE_STOCK_FROM_SHADED, exposed);
    if (exposed) {
        float z = LinearZ(depth);
        float3 P = Position(px, z);
        float3 Ns = DecodeTitleNormal(in_normal.Load(int3(px, 0)).yzw);
        float3 Ng = GeometricNormal(px, z, P, Ns);
        float3 incoming;
        replaced = IncomingDiffuse(px, P, Ng, Ns, tally, incoming);
        if (replaced) {
            float3 out_rgb = clamp(incoming * exp_scale, 0.0, 65504.0);
            gi_out[px] = float4(out_rgb, stock.a);
        }
    }
    FlushTally(tally, exposed, replaced);
}
