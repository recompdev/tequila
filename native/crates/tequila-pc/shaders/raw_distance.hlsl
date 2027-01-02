// Max Ray Tracing (Beer RR): how far mirrored light went, from the rays themselves (src/render/raw.rs).
// From Tequila's crates/larp-gpu/src/rrraw/distance.rs (GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -Fo raw_distance.dxil raw_distance.hlsl

cbuffer Constants : register(b0) {
    uint width;
    uint height;

    uint grid_width;
    uint grid_height;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    float depth_scale;
    float depth_bias;
    /// Nought: nothing was traced for this picture.
    uint traced;
};

Texture2D<float4> normals_in : register(t0);
Texture2D<float2> hit_in : register(t1);
Texture2D<uint> owner_in : register(t2);
Texture2D<float> depth_in : register(t3);
RWTexture2D<float> hit_out : register(u0);

#define finite(x) ((asuint(x) & 0x7f800000u) != 0x7f800000u)

bool unwritten_normal(float length_squared) {
    return !(finite(length_squared) && length_squared > 0.25);
}

bool traced_word(uint packed_owner) {
    return (packed_owner & 0x80000000u) != 0u && (packed_owner & 0x20000000u) == 0u && packed_owner != 0xffffffffu;
}

uint2 pack_hn(float sh, float3 on) {
    return uint2(f32tof16(sh) | (f32tof16(on.x) << 16u), f32tof16(on.y) | (f32tof16(on.z) << 16u));
}

float3 unpack_n(uint2 phn) {
    return float3(f16tof32(phn.x >> 16u), f16tof32(phn.y & 0xffffu), f16tof32(phn.y >> 16u));
}

// Keep groupshared memory below 2 KB (1,732 B vs 2,884 B before) so NVIDIA keeps full occupancy.
// `sm_hn`: 4xFP16 (sh, on.x, on.y, on.z) for the 12x12 tile in `full` and slots 0..35 in `!full`;
//          slots 36..71 store uint2 owner coordinates in `!full`.
// `sm_z`:  owner linear depth in 0..143 (`full`) / 0..35 (`!full`); 0.95 * sqrt(len2) in 36..71 (`!full`).
groupshared uint tile_need_halo;
groupshared uint2 sm_hn[144];
groupshared float sm_z[144];

[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID, uint3 id : SV_DispatchThreadID) {
    bool in_bounds = id.x < width && id.y < height;
    // Uniform early-out before touching groupshared memory or barriers.
    if (traced == 0u) {
        if (in_bounds) {
            float3 normal = normals_in[id.xy].xyz;
            hit_out[id.xy] = unwritten_normal(dot(normal, normal)) ? 65504.0 : 0.0;
        }
        return;
    }

    uint flat = gtid.y * 8u + gtid.x;
    uint2 grid = uint2(grid_width, grid_height);
    float4 trace_right = float4(right, scale_x);
    float4 trace_up = float4(up, scale_y);
    float4 trace_back = float4(back, depth_scale);
    float trace_bias = depth_bias;
    bool full = all(grid == uint2(width, height));

    if (!full) {
        // Half-res path: an 8x8 pixel tile touches only a 4x4 grid tile + 1-cell halo = 36 unique cells.
        // Issue this thread's reads together with the cooperative preload so latency overlaps before the barrier.
        bool is_unwritten = true;
        float3 normal = 0.0;
        float length_squared = 0.0;
        float raw_depth = 0.0;
        if (in_bounds) {
            normal = normals_in[id.xy].xyz;
            raw_depth = depth_in[id.xy];
        }

        uint2 phn_pre = uint2(0u, 0u);
        uint2 owner_pre = uint2(0u, 0u);
        float oz_pre = 0.0;
        float othr_pre = 0.0;
        if (flat < 36u) {
            uint sy = flat / 6u;
            uint sx = flat - sy * 6u;
            int2 sample_pos = int2(gid.xy * 4u) + int2(int(sx) - 1, int(sy) - 1);
            if (all(sample_pos >= 0) && all(sample_pos < int2(grid))) {
                float distance = hit_in[sample_pos].x;
                uint packed_owner = owner_in[sample_pos];
                uint2 owner = uint2(sample_pos * 2) + ((packed_owner >> uint2(24u, 25u)) & 1u);
                if (traced_word(packed_owner) && all(owner < uint2(width, height))
                        && finite(distance) && distance != 0.0 && distance < 65504.0) {
                    float owner_z = trace_back.w / (depth_in[owner] + trace_bias);
                    float3 owner_n = normals_in[owner].xyz;
                    float owner_length = dot(owner_n, owner_n);
                    if (finite(owner_z) && owner_z > 0.0 && finite(owner_length) && owner_length > 0.25) {
                        float sh = distance < 0.0 ? 65504.0 : distance;
                        phn_pre = pack_hn(sh, owner_n);
                        owner_pre = owner;
                        oz_pre = owner_z;
                        othr_pre = 0.95 * sqrt(owner_length);
                    }
                }
            }
            sm_hn[flat] = phn_pre;
            if ((phn_pre.x & 0xffffu) != 0u) {
                sm_hn[36u + flat] = owner_pre;
                sm_z[flat] = oz_pre;
                sm_z[36u + flat] = othr_pre;
            }
        }

        // Compute this thread's normal, ray and depth tolerance while the preload finishes.
        float z = 0.0;
        float3 n = 0.0;
        float depth_tol = 0.1;
        if (in_bounds) {
            length_squared = dot(normal, normal);
            is_unwritten = unwritten_normal(length_squared);
            if (!is_unwritten) {
                z = trace_back.w / (raw_depth + trace_bias);
                if (finite(z) && z > 0.0) {
                    n = normal * rsqrt(length_squared);
                    float2 ndc = float2(((float)id.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)id.y + 0.5) / height * 2.0);
                    float3 ray = normalize(ndc.x / trace_right.w * trace_right.xyz + ndc.y / trace_up.w * trace_up.xyz - trace_back.xyz);
                    float n_dot_v = saturate(dot(n, -ray));
                    depth_tol = 0.01 / max(n_dot_v, 0.1);
                }
            }
        }
        GroupMemoryBarrierWithGroupSync();

        if (!in_bounds) {
            return;
        }
        if (is_unwritten) {
            hit_out[id.xy] = 65504.0;
            return;
        }
        float hit_distance = 0.0;
        if (finite(z) && z > 0.0) {
            const int2 offsets[9] = {
                int2(0, 0),
                int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
                int2(-1, -1), int2(-1, 1), int2(1, -1), int2(1, 1)
            };
            int2 local = int2(gtid.xy >> 1u) + int2(1, 1);
            float best = 32.0;
            [loop]
            for (uint i = 0u; i < 9u; ++i) {
                int2 cell = local + offsets[i];
                uint slot = uint(cell.y) * 6u + uint(cell.x);
                uint2 phn = sm_hn[slot];
                uint sh16 = phn.x & 0xffffu;
                if (sh16 == 0u) {
                    continue;
                }
                uint2 owner = sm_hn[36u + slot];
                float2 delta = float2(owner) - float2(id.xy);
                float separation = dot(delta, delta);
                float owner_z = sm_z[slot];
                if (separation >= best || abs(z - owner_z) > depth_tol * min(z, owner_z)) {
                    continue;
                }
                float3 owner_n = unpack_n(phn);
                if (dot(n, owner_n) > sm_z[36u + slot]) {
                    hit_distance = f16tof32(sh16);
                    best = separation;
                    if (i == 0u) {
                        break;
                    }
                }
            }
        }
        hit_out[id.xy] = hit_distance;
        return;
    }

    // Full-res path: launch all four pixel reads together instead of chaining four dependent stalls.
    if (flat == 0u) {
        tile_need_halo = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    bool is_unwritten = false;
    float3 normal = 0.0;
    float length_squared = 0.0;
    float z = 0.0;
    float hit_distance = 0.0;
    bool need_halo = false;

    if (in_bounds) {
        normal = normals_in[id.xy].xyz;
        float raw_depth = depth_in[id.xy];
        uint packed_owner = owner_in[id.xy];
        float distance = hit_in[id.xy].x;
        length_squared = dot(normal, normal);
        is_unwritten = unwritten_normal(length_squared);
        if (!is_unwritten) {
            z = trace_back.w / (raw_depth + trace_bias);
            if (finite(z) && z > 0.0) {
                bool budgeted_full = packed_owner != 0xffffffffu && (packed_owner & 0xa0000000u) == 0xa0000000u;
                if (traced_word(packed_owner)) {
                    if (finite(distance) && distance < 0.0) {
                        hit_distance = 65504.0;
                    } else if (finite(distance) && distance > 0.0 && distance < 65504.0) {
                        hit_distance = distance;
                    } else {
                        need_halo = true;
                    }
                } else if (budgeted_full) {
                    need_halo = true;
                }
            }
        }
    }

    if (WaveActiveAnyTrue(need_halo) && WaveIsFirstLane()) {
        InterlockedOr(tile_need_halo, 1u);
    }
    GroupMemoryBarrierWithGroupSync();

    if (tile_need_halo != 0u) {
        // Reuse each thread's own interior cell directly from registers instead of re-fetching it.
        uint interior = (gtid.y + 2u) * 12u + (gtid.x + 2u);
        sm_hn[interior] = hit_distance > 0.0 ? pack_hn(hit_distance, normal) : uint2(0u, 0u);
        sm_z[interior] = hit_distance > 0.0 ? z : 0.0;

        // Cooperatively load only the 80 border halo cells: 0..23 top 2 rows, 24..47 bottom 2 rows,
        // 48..79 left+right 2-col strips for ty = 2..9.
        int2 tile_base = int2(gid.xy) * 8 - 2;
        for (uint bidx = flat; bidx < 80u; bidx += 64u) {
            uint ty, tx;
            if (bidx < 24u) {
                ty = bidx / 12u;
                tx = bidx - ty * 12u;
            } else if (bidx < 48u) {
                uint b = bidx - 24u;
                uint r = b / 12u;
                ty = 10u + r;
                tx = b - r * 12u;
            } else {
                uint b = bidx - 48u;
                uint row = b >> 2u;
                uint col = b & 3u;
                ty = 2u + row;
                tx = col < 2u ? col : col + 8u;
            }
            int2 at = tile_base + int2(int(tx), int(ty));
            uint2 phn = uint2(0u, 0u);
            float sz = 0.0;
            if (at.x >= 0 && at.y >= 0 && at.x < int(width) && at.y < int(height)) {
                // All four are read before any is looked at: nearly every pixel here needs them all.
                uint po = owner_in[at];
                float d = hit_in[at].x;
                float oz = trace_back.w / (depth_in[at] + trace_bias);
                float3 on = normals_in[at].xyz;
                float ol = dot(on, on);
                bool fh = finite(d) & (d < 0.0);
                bool hit = fh | (finite(d) & (d > 0.0) & (d < 65504.0));
                if (traced_word(po) & hit & finite(oz) & (oz > 0.0) & finite(ol) & (ol > 0.25)) {
                    phn = pack_hn(fh ? 65504.0 : d, on);
                    sz = oz;
                }
            }
            uint dst = ty * 12u + tx;
            sm_hn[dst] = phn;
            sm_z[dst] = sz;
        }
        GroupMemoryBarrierWithGroupSync();
    }

    if (!in_bounds) {
        return;
    }
    if (is_unwritten) {
        hit_out[id.xy] = 65504.0;
        return;
    }

    if (need_halo) {
        float3 n = normal * rsqrt(length_squared);
        float2 ndc = float2(((float)id.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)id.y + 0.5) / height * 2.0);
        float3 ray = normalize(ndc.x / trace_right.w * trace_right.xyz + ndc.y / trace_up.w * trace_up.xyz - trace_back.xyz);
        float n_dot_v = saturate(dot(n, -ray));
        float depth_tol = 0.01 / max(n_dot_v, 0.1);

        // Offsets are ordered by monotonically non-decreasing squared distance (1, 2, 4, 5, 8),
        // so the first valid donor is strictly the closest.
        const int2 offsets[24] = {
            int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
            int2(-1, -1), int2(-1, 1), int2(1, -1), int2(1, 1),
            int2(-2, 0), int2(2, 0), int2(0, -2), int2(0, 2),
            int2(-2, -1), int2(-2, 1), int2(2, -1), int2(2, 1),
            int2(-1, -2), int2(1, -2), int2(-1, 2), int2(1, 2),
            int2(-2, -2), int2(-2, 2), int2(2, -2), int2(2, 2)
        };
        int2 local = int2(gtid.xy) + int2(2, 2);
        [loop]
        for (uint i = 0u; i < 24u; ++i) {
            int2 at = local + offsets[i];
            uint slot = uint(at.y) * 12u + uint(at.x);
            uint2 phn = sm_hn[slot];
            uint sh16 = phn.x & 0xffffu;
            if (sh16 == 0u) {
                continue;
            }
            float oz = sm_z[slot];
            if (abs(z - oz) > depth_tol * min(z, oz)) {
                continue;
            }
            float3 on = unpack_n(phn);
            precise float3 sn = on * rsqrt(dot(on, on));
            if (dot(n, sn) > 0.95) {
                hit_distance = f16tof32(sh16);
                break;
            }
        }
    }
    hit_out[id.xy] = hit_distance;
}
