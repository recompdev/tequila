// GPL-3.0-or-later. Prepares G-buffer guides and unpacks the title's opaque
// reflection signal for AMD FSR Ray Regeneration (SIGNAL_INDIRECT_SPECULAR).
// Octahedral normal encoding matches AMD FidelityFX SDK 2.4.0 UnitVector.hlsli (MIT).

#define RS "CBV(b0), DescriptorTable(SRV(t0, numDescriptors=5), UAV(u0, numDescriptors=6))"
cbuffer PrepConstants : register(b0) {
    uint width;
    uint height;
    uint flags;
    float sky_depth;
    float inv_sx;
    float inv_sy;
    float proj_a;
    float proj_b;
    float prev_sx;
    float prev_sy;
    float near_z;
    float far_z;
    float4 c2p_r0;
    float4 c2p_r1;
    float4 c2p_r2;
    float4 c2p_r3;
    float3 cam_right;
    float cam_scale_x;
    float3 cam_up;
    float cam_scale_y;
    float3 cam_back;
    float nov_default;
    uint out_width;
    uint out_height;
    uint scale_shift;
    uint pad0;
};

Texture2D<float4> normals_in : register(t0);
Texture2D<float4> rough_in : register(t1);
Texture2D<float4> specular_in : register(t2);
Texture2D<float> depth_in : register(t3);
Texture2D<float> hit_in : register(t4);

RWTexture2D<float> linear_depth_out : register(u0);
RWTexture2D<float4> motion_vectors_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float4> specular_albedo_out : register(u3);
RWTexture2D<float4> signal_in_out : register(u4);
RWTexture2D<uint> lit_in : register(u5);

float3 unpack_title_rgb9e5(uint word) {
    float scale = exp2(float(int(word >> 27u) - 24));
    float3 c = float3(word & 511u, (word >> 9u) & 511u, (word >> 18u) & 511u) * scale;
    return all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
}

float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfffu), (float)((p >> 12u) & 0xfffu)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return n;
}

float2 encode_oct(float3 u) {
    float denom = max(abs(u.x) + abs(u.y) + abs(u.z), 1e-12);
    u.xy /= denom;
    if (u.z < 0.0) {
        float2 k = float2(u.x > 0.0 ? 1.0 : -1.0, u.y > 0.0 ? 1.0 : -1.0);
        u.xy = (1.0 - abs(u.yx)) * k;
    }
    return saturate(u.xy * 0.5 + 0.5);
}

float3 EnvBRDFApprox2(float3 SpecularColor, float alpha, float NoV) {
    NoV = saturate(abs(NoV));
    float4 X;
    X.x = 1.f;
    X.y = NoV;
    X.z = NoV * NoV;
    X.w = NoV * X.z;
    float4 Y;
    Y.x = 1.f;
    Y.y = alpha;
    Y.z = alpha * alpha;
    Y.w = alpha * Y.z;
    float2x2 M1 = float2x2(0.99044f, -1.28514f, 1.29678f, -0.755907f);
    float3x3 M2 = float3x3(1.f, 2.92338f, 59.4188f, 20.3225f, -27.0302f, 222.592f, 121.563f, 626.13f, 316.627f);
    float2x2 M3 = float2x2(0.0365463f, 3.32707f, 9.0632f, -9.04756f);
    float3x3 M4 = float3x3(1.f, 3.59685f, -1.36772f, 9.04401f, -16.3174f, 9.22949f, 5.56589f, 19.7886f, -20.2123f);
    float bias = dot(mul(M1, X.xy), Y.xy) * rcp(dot(mul(M2, X.xyw), Y.xyw));
    float scale = dot(mul(M3, X.xy), Y.xy) * rcp(dot(mul(M4, X.xzw), Y.xyw));
    bias *= saturate(SpecularColor.g * 50);
    return mad(SpecularColor, max(0, scale), max(0, bias));
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= out_width || id.y >= out_height) {
        return;
    }

    bool depth_inv = (flags & 2u) != 0u;
    uint2 max_p = uint2(width - 1u, height - 1u);
    uint2 rep = id.xy;
    float d = 0.0;
    float3 rad = float3(0.0, 0.0, 0.0);
    float hit_dist = 65504.0;
    uint2 hit_size = uint2(1u, 1u);
    if ((flags & 1u) != 0u) {
        hit_in.GetDimensions(hit_size.x, hit_size.y);
    }

    if (scale_shift == 0u) {
        d = depth_in[rep];
        rad = unpack_title_rgb9e5(lit_in[rep]);
        if ((flags & 1u) != 0u) {
            uint2 hc = min(rep * hit_size / uint2(width, height), hit_size - 1u);
            float h = hit_in[hc];
            hit_dist = (!isfinite(h) || h < 0.0) ? 65504.0 : clamp(h, 0.0, 65504.0);
        }
    } else {
        uint2 base_p = id.xy * 2u;
        bool found = false;
        float best_d = depth_inv ? -1.0 : 2.0;
        rep = min(base_p, max_p);
        [unroll]
        for (uint dy = 0u; dy < 2u; ++dy) {
            [unroll]
            for (uint dx = 0u; dx < 2u; ++dx) {
                uint2 q = min(base_p + uint2(dx, dy), max_p);
                float qd = depth_in[q];
                bool qsky = !isfinite(qd) || (depth_inv ? (qd <= 1e-7) : (qd >= 1.0 - 1e-7));
                if (!qsky && (!found || (depth_inv ? (qd > best_d) : (qd < best_d)))) {
                    found = true;
                    best_d = qd;
                    rep = q;
                }
            }
        }
        d = found ? best_d : depth_in[rep];
        float rep_lin = sky_depth;
        if (found && (flags & 8u) != 0u) {
            float denom_r = d + proj_a;
            float zr = (abs(denom_r) > 1e-9) ? (-proj_b / denom_r) : sky_depth;
            if (isfinite(zr) && zr < 0.0 && abs(zr) <= far_z * 1.01) {
                rep_lin = zr;
            }
        }
        float3 rad_sum = float3(0.0, 0.0, 0.0);
        float accepted = 0.0;
        float min_hit = 65504.0;
        bool any_hit = false;
        float tol = max(0.02 * abs(rep_lin), 1e-3);
        [unroll]
        for (uint dy2 = 0u; dy2 < 2u; ++dy2) {
            [unroll]
            for (uint dx2 = 0u; dx2 < 2u; ++dx2) {
                uint2 q = min(base_p + uint2(dx2, dy2), max_p);
                bool accept = all(q == rep);
                if (!accept) {
                    float qd = depth_in[q];
                    bool qsky = !isfinite(qd) || (depth_inv ? (qd <= 1e-7) : (qd >= 1.0 - 1e-7));
                    if (!found && qsky) {
                        accept = true;
                    } else if (found && !qsky && (flags & 8u) != 0u) {
                        float denom_q = qd + proj_a;
                        float zq = (abs(denom_q) > 1e-9) ? (-proj_b / denom_q) : sky_depth;
                        if (isfinite(zq) && zq < 0.0 && abs(zq - rep_lin) <= tol) {
                            accept = true;
                        }
                    }
                }
                if (accept) {
                    rad_sum += unpack_title_rgb9e5(lit_in[q]);
                    accepted += 1.0;
                    if ((flags & 1u) != 0u) {
                        uint2 hc = min(q * hit_size / uint2(width, height), hit_size - 1u);
                        float h = hit_in[hc];
                        if (isfinite(h) && h >= 0.0) {
                            min_hit = min(min_hit, clamp(h, 0.0, 65504.0));
                            any_hit = true;
                        }
                    }
                }
            }
        }
        rad = accepted > 0.0 ? (rad_sum / accepted) : float3(0.0, 0.0, 0.0);
        hit_dist = any_hit ? min_hit : 65504.0;
    }
    signal_in_out[id.xy] = float4(rad, hit_dist);

    bool sky = !isfinite(d) || (depth_inv ? (d <= 1e-7) : (d >= 1.0 - 1e-7));
    float2 uv = (float2(rep) + 0.5) / float2(width, height);
    float2 ndc = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    float lin_z = sky_depth;
    float3 mv = float3(0.0, 0.0, 0.0);
    if (!sky && (flags & 8u) != 0u) {
        float denom = d + proj_a;
        float z = (abs(denom) > 1e-9) ? (-proj_b / denom) : sky_depth;
        if (isfinite(z) && z < 0.0 && abs(z) <= far_z * 1.01) {
            lin_z = z;
            if ((flags & 4u) != 0u) {
                float3 p_view = float3(ndc.x * inv_sx * (-lin_z), ndc.y * inv_sy * (-lin_z), lin_z);
                float3 p_prev = c2p_r0.xyz * p_view.x + c2p_r1.xyz * p_view.y + c2p_r2.xyz * p_view.z + c2p_r3.xyz;
                float min_prev = max(near_z * 0.1, 1e-3);
                if (p_prev.z < -min_prev && isfinite(p_prev.z)) {
                    float2 prev_ndc = float2(p_prev.x * prev_sx, p_prev.y * prev_sy) / (-p_prev.z);
                    float2 prev_uv = float2(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
                    float3 cand = float3(prev_uv - uv, p_prev.z - lin_z);
                    if (all(isfinite(cand)) && all(abs(cand.xy) <= 16.0) && abs(cand.z) <= 65504.0) {
                        mv = cand;
                    }
                }
            }
        }
    }
    linear_depth_out[id.xy] = lin_z;
    motion_vectors_out[id.xy] = float4(mv, 0.0);

    float4 normal_texel = normals_in[rep];
    float3 specular = specular_in[rep].rgb;
#if OCT24
    bool unwritten = !any(normal_texel.gba) && !any(specular);
#else
    bool unwritten = !any(normal_texel.rgb) && !any(specular);
#endif
    if (unwritten) {
        normals_out[id.xy] = float4(0.5, 0.5, 1.0, 0.0);
        specular_albedo_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        return;
    }

#if OCT24
    float3 n = oct24(normal_texel.gba);
#else
    float3 n = normal_texel.rgb;
#endif
    float length_squared = dot(n, n);
    n = length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    float roughness = saturate(rough_in[rep][ROUGH_CHANNEL]);
#if GLOSS
    roughness = 1.0 - roughness;
#endif
#if SPECULAR == 2
    float3 x2 = specular * specular;
    specular = x2 * (2.0 - x2);
#endif
    float n_dot_v = nov_default;
    if ((flags & 8u) != 0u) {
        float3 ray = normalize(ndc.x / cam_scale_x * cam_right + ndc.y / cam_scale_y * cam_up - cam_back);
        n_dot_v = dot(n, -ray);
    }
#if SPECULAR != 0
    specular = EnvBRDFApprox2(specular, roughness * roughness, n_dot_v);
#endif
    normals_out[id.xy] = float4(encode_oct(n), roughness, 0.0);
    specular_albedo_out[id.xy] = float4(all(isfinite(specular)) ? saturate(specular) : float3(0.0, 0.0, 0.0), 1.0);
}
