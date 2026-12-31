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

groupshared uint tile_need_halo;
groupshared float sm_hit[144];
groupshared float sm_z[144];
groupshared float3 sm_n[144];

[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID, uint3 id : SV_DispatchThreadID) {
    uint flat = gtid.y * 8u + gtid.x;
    if (flat == 0u) {
        tile_need_halo = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    bool in_bounds = id.x < width && id.y < height;
    if (traced == 0u) {
        if (in_bounds) {
            float3 normal = normals_in[id.xy].xyz;
            hit_out[id.xy] = unwritten_normal(dot(normal, normal)) ? 65504.0 : 0.0;
        }
        return;
    }
    bool is_unwritten = false;
    float3 n = float3(0.0, 0.0, 1.0);
    float depth_tol = 0.1;
    float z = 0.0;
    float hit_distance = 0.0;
    uint2 grid = uint2(grid_width, grid_height);
    float4 trace_right = float4(right, scale_x);
    float4 trace_up = float4(up, scale_y);
    float4 trace_back = float4(back, depth_scale);
    float trace_bias = depth_bias;
    bool full = all(grid == uint2(width, height));
    bool need_halo = false;

    if (in_bounds) {
        float3 normal = normals_in[id.xy].xyz;
        float length_squared = dot(normal, normal);
        is_unwritten = unwritten_normal(length_squared);
        if (!is_unwritten) {
            n = normal * rsqrt(length_squared);
            float2 ndc = float2(((float)id.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)id.y + 0.5) / height * 2.0);
            float3 ray = normalize(ndc.x / trace_right.w * trace_right.xyz + ndc.y / trace_up.w * trace_up.xyz - trace_back.xyz);
            float n_dot_v = saturate(dot(n, -ray));
            depth_tol = 0.01 / max(n_dot_v, 0.1);
            z = trace_back.w / (depth_in[id.xy] + trace_bias);
            if (full && finite(z) && z > 0.0) {
                uint packed_owner = owner_in[id.xy];
                bool budgeted_full = packed_owner != 0xffffffffu && (packed_owner & 0xa0000000u) == 0xa0000000u;
                if (traced_word(packed_owner)) {
                    float distance = hit_in[id.xy].x;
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

    if (need_halo) {
        InterlockedOr(tile_need_halo, 1u);
    }
    GroupMemoryBarrierWithGroupSync();

    if (tile_need_halo != 0u) {
        int2 tile_base = int2(gid.xy) * 8 - 2;
        for (uint idx = flat; idx < 144u; idx += 64u) {
            uint ty = idx / 12u;
            uint tx = idx - ty * 12u;
            int2 at = tile_base + int2(tx, ty);
            float sh = 0.0;
            float sz = 0.0;
            float3 sn = 0.0;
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
                    sh = fh ? 65504.0 : d;
                    sz = oz;
                    sn = on * rsqrt(ol);
                }
            }
            sm_hit[ty * 12u + tx] = sh;
            sm_z[ty * 12u + tx] = sz;
            sm_n[ty * 12u + tx] = sn;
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
        const int2 offsets[24] = {
            int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
            int2(-1, -1), int2(-1, 1), int2(1, -1), int2(1, 1),
            int2(-2, 0), int2(2, 0), int2(0, -2), int2(0, 2),
            int2(-2, -1), int2(-2, 1), int2(2, -1), int2(2, 1),
            int2(-1, -2), int2(1, -2), int2(-1, 2), int2(1, 2),
            int2(-2, -2), int2(-2, 2), int2(2, -2), int2(2, 2)
        };
        float best = 32.0;
        int2 local = int2(gtid.xy) + int2(2, 2);
        [loop]
        for (uint i = 0u; i < 24u; ++i) {
            if (i == 8u && hit_distance > 0.0) {
                break;
            }
            int2 at = local + offsets[i];
            float sh = sm_hit[at.y * 12u + at.x];
            if (!(sh > 0.0)) {
                continue;
            }
            float2 delta = float2(offsets[i]);
            float separation = dot(delta, delta);
            float oz = sm_z[at.y * 12u + at.x];
            if (separation >= best || abs(z - oz) > depth_tol * min(z, oz)) {
                continue;
            }
            if (dot(n, sm_n[at.y * 12u + at.x]) > 0.95) {
                hit_distance = sh;
                best = separation;
            }
        }
    } else if (!full && finite(z) && z > 0.0) {
        const int2 offsets[9] = {
            int2(0, 0),
            int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
            int2(-1, -1), int2(-1, 1), int2(1, -1), int2(1, 1)
        };
        float best = 32.0;
        [loop]
        for (uint i = 0u; i < 9u; ++i) {
            int2 sample_pos = int2(id.xy / 2) + offsets[i];
            if (any(sample_pos < 0) || any(sample_pos >= int2(grid))) {
                continue;
            }
            float distance = hit_in[sample_pos].x;
            uint packed_owner = owner_in[sample_pos];
            uint2 owner = uint2(sample_pos * 2) + ((packed_owner >> uint2(24, 25)) & 1);
            bool ray = traced_word(packed_owner);
            if (!ray || any(owner >= uint2(width, height))
                    || !finite(distance) || distance == 0.0 || distance >= 65504.0) {
                continue;
            }
            float2 delta = float2(owner) - float2(id.xy);
            float separation = dot(delta, delta);
            float owner_z = trace_back.w / (depth_in[owner] + trace_bias);
            if (separation >= best || !finite(owner_z) || owner_z <= 0.0
                    || abs(z - owner_z) > depth_tol * min(z, owner_z)) {
                continue;
            }
            float3 owner_n = normals_in[owner].xyz;
            float owner_length = dot(owner_n, owner_n);
            if (finite(owner_length) && owner_length > 0.25 && dot(n, owner_n) > 0.95 * sqrt(owner_length)) {
                hit_distance = distance < 0.0 ? 65504.0 : distance;
                best = separation;
                if (i == 0u) {
                    break;
                }
            }
        }
    }
    hit_out[id.xy] = hit_distance;
}
