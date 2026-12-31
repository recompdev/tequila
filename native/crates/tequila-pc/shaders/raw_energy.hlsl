// Max Ray Tracing (Beer RR): the raw samples of what is mirrored, weighed as the engine's own passes would have on average (src/render/raw.rs).
// From Tequila's crates/larp-gpu/src/rrraw/energy.rs (GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -Fo raw_energy.dxil raw_energy.hlsl
uint pack_title_rgb9e5(float3 color) {
    color = float3(color.r > 0.0 ? min(color.r, 65408.0) : 0.0,
                   color.g > 0.0 ? min(color.g, 65408.0) : 0.0,
                   color.b > 0.0 ? min(color.b, 65408.0) : 0.0);
    float peak = max(asfloat(0x37800000u), max(color.r, max(color.g, color.b)));
    uint bias_bits = (asuint(peak) + 0x07804000u) & 0x7f800000u;
    precise float3 mantissa = color + asfloat(bias_bits);
    uint3 m = asuint(mantissa) & 511u;
    uint exponent = (bias_bits << 4u) + 0x10000000u;
    return m.r | (m.g << 9u) | (m.b << 18u) | exponent;
}

cbuffer Set : register(b0) {
    uint width;
    uint height;
    /// One word of a ray stands for two pixels each way.
    uint half_rays;
    /// The engine writes two targets, and not one.
    uint two;
    /// The card counted the groups of the engine's dispatch: with none it wrote nothing, and there is nothing to do.
    uint counted;
    /// A sample that is no number, or endless, is none on every way out (`LARP_RR_RAW_FINITE`).
    uint finite_only;
    /// Surfaces rougher than this keep what the engine's own passes made of the rays (1: none do).
    float rough_cutoff;
    /// So many of the 81 pixels around one at least face and shine as it does, or it keeps the engine's too (0: none do).
    uint min_alike;
};
static const float max_rough_diff = 0.1;
Texture2D<float4> samples : register(t0);
Texture2D<uint> rays : register(t1);
Texture2D<float4> material : register(t2);
Texture2D<float4> exposure : register(t3);
ByteAddressBuffer scales_buf : register(t4);
ByteAddressBuffer frame_buf : register(t5);
ByteAddressBuffer engine_groups : register(t6);
RWTexture2D<uint> lit : register(u0);
RWTexture2D<uint> second_lit : register(u1);

static const float3 LUMA = float3(0.2125, 0.7154, 0.0721);

// Each pixel looks at the 9x9 around it, and their weights come from the 9x9 around each of those: a tile reaches eight pixels past its group. For
// 16x16 pixels that makes four times as many cells as pixels, so one group of every four does the 32x32 of all of them, from a tile of 48x48, and
// the other three do nothing.
/// How bright a cell is; from the second weights on, those.
groupshared float tile_y[2304];
/// How it faces, in whole 511ths, and how rough it is, as half floats. Such whole numbers are exact in them, and the 256 roughnesses of the engine's
/// texture all stay on their side of `max_rough_diff`.
groupshared uint2 tile_nr[2304];
/// Of each 4x4 of the tile, whether all cells of the 12x12 around it are alike.
groupshared uint tile_even[144];
/// First the least and the most in each 4x4 of the tile, then for each pixel its first weight over the mean of those around it.
groupshared uint tile_kept[1024];
groupshared uint tile_has_traced;

uint hash_u32(uint x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return x;
}

float3 decode_normal(uint p) {
    float2 o = float2(p & 0xfffu, (p >> 12) & 0xfffu) * (2.0 / 4095.0) - 1.0;
    float z = 1.0 - abs(o.x) - abs(o.y);
    float t = saturate(-z);
    o.x += (o.x >= 0.0) ? -t : t;
    o.y += (o.y >= 0.0) ? -t : t;
    return normalize(float3(o.x, o.y, z));
}

uint2 pack_nr(float3 n, float r) {
    float3 q = round(clamp(n, -1.0, 1.0) * 511.0);
    return uint2(f32tof16(q.x) | (f32tof16(q.y) << 16), f32tof16(q.z) | (f32tof16(r) << 16));
}

float4 unpack_nr(uint2 p) {
    return float4(f16tof32(p.x), f16tof32(p.x >> 16), f16tof32(p.y), f16tof32(p.y >> 16));
}

static const float NORMAL_DOT_MIN = 235009.0;

/// Two that face and shine alike.
bool alike(float4 a, float4 b) {
    return (abs(a.w - b.w) <= max_rough_diff) & (dot(a.xyz, b.xyz) >= NORMAL_DOT_MIN);
}

void store_sample(uint2 p, float3 rgb) {
    uint word = pack_title_rgb9e5(rgb);
    lit[p] = word;
    if (two != 0u) second_lit[p] = word;
}

static float s1;
static float s2;
static uint group_size;

struct Cell {
    uint word;
    bool inside;
    /// A ray was traced for it, and how rough it is is known.
    bool traced;
    float roughness;
    float3 rgb;
    float y;
    uint2 nr;
};

Cell load_cell(int2 coord) {
    Cell c;
    // All three are read before any is looked at: nearly every cell needs them all.
    uint word = rays[half_rays ? (uint2(coord) >> 1) : uint2(coord)];
    float4 mat = material[uint2(coord)];
    float3 rgb = samples[uint2(coord)].rgb;
    c.inside = coord.x >= 0 && coord.y >= 0 && coord.x < int(width) && coord.y < int(height);
    c.word = c.inside ? word : 0xffffffffu;
    c.traced = c.word != 0xffffffffu && (c.word & 0x20000000u) == 0u && isfinite(mat.a) && mat.a >= 0.0 && mat.a <= 1.0;
    c.roughness = mat.a;
    c.rgb = 0.0;
    c.y = 0.0;
    // (Faces nowhere: like no other.)
    c.nr = pack_nr(0.0, -1.0);
    if (c.traced) {
        c.rgb = select(isfinite(rgb), max(rgb, 0.0), 0.0);
        c.y = dot(c.rgb, LUMA);
        uint3 b = uint3(saturate(mat.rgb) * 255.0 + 0.5);
        c.nr = pack_nr(decode_normal(b.r | (b.g << 8) | (b.b << 16)), mat.a);
    }
    return c;
}

/// The `i`th of the 1280 cells around the 32x32.
uint halo(uint i) {
    uint2 at;
    if (i < 768u) {
        at = uint2(i % 48u, i / 48u);
        if (i >= 384u) at.y += 32u;
    } else {
        i -= 768u;
        at = uint2((i & 7u) + (i & 8u) * 5u, 8u + (i >> 4u));
    }
    return at.y * 48u + at.x;
}

/// The `i`th of the 1600 cells that the pixels look at: by 4x4s, two and two of them side by side.
uint seen_cell(uint i) {
    uint piece = i >> 4u;
    return ((piece / 10u) * 4u + 4u + ((i >> 2u) & 3u)) * 48u + (piece % 10u) * 4u + 4u + (i & 3u);
}

/// The second weight of a cell, and its first over the mean of those of the cells it was made of. `even`: all around it are alike.
void weigh(uint at, int2 base, float4 nr0, bool even, out float w2, out float w1_ratio) {
    float y0 = tile_y[at];
    float w1_0 = 1.0 / (1.0 + s1 * y0);
    float sum_wy = w1_0 * y0;
    float sum_w1 = w1_0;
    uint cnt = 1u;

    int2 gpos = base + int2(at % 48u, at / 48u);
    uint h0 = hash_u32(uint(gpos.x) * 1973u ^ uint(gpos.y) * 9277u ^ 17u);
    // Pixel k of the 81 around this one, row by row; each step goes `stride` on, and round again. Nine are read at a time.
    uint k = h0 % 81u;
    uint stride = 11u + 3u * ((h0 >> 8) & 15u);
    uint corner = at - 4u * 48u - 4u;
    // With one that has to look the whole wave has to.
    bool look = !WaveActiveAllTrue(even);

    [branch]
    if (look) {
        [loop]
        for (uint step = 0u; step < 81u && cnt < group_size; step += 9u) {
            float ys[9];
            uint2 nrs[9];
            bool own[9];
            [unroll]
            for (uint i = 0u; i < 9u; ++i) {
                // (k + 39 * (k / 9), as a row of the tile has 48. The product is k / 9 for every k below 81.)
                uint there = corner + k + 39u * ((k * 57u) >> 9u);
                ys[i] = tile_y[there];
                nrs[i] = tile_nr[there];
                own[i] = k == 40u;
                k += stride;
                if (k >= 81u) k -= 81u;
            }
            [unroll]
            for (uint j = 0u; j < 9u; ++j) {
                if (!own[j] & alike(unpack_nr(nrs[j]), nr0) & (cnt < group_size)) {
                    float w1n = 1.0 / (1.0 + s1 * ys[j]);
                    sum_wy += w1n * ys[j];
                    sum_w1 += w1n;
                    cnt += 1u;
                }
            }
        }
    } else {
        [loop]
        for (uint step = 0u; step < 81u && cnt < group_size; step += 9u) {
            float ys[9];
            bool own[9];
            [unroll]
            for (uint i = 0u; i < 9u; ++i) {
                ys[i] = tile_y[corner + k + 39u * ((k * 57u) >> 9u)];
                own[i] = k == 40u;
                k += stride;
                if (k >= 81u) k -= 81u;
            }
            [unroll]
            for (uint j = 0u; j < 9u; ++j) {
                if (!own[j] & (cnt < group_size)) {
                    float w1n = 1.0 / (1.0 + s1 * ys[j]);
                    sum_wy += w1n * ys[j];
                    sum_w1 += w1n;
                    cnt += 1u;
                }
            }
        }
    }
    w2 = 1.0 / (1.0 + s2 * (sum_wy / sum_w1));
    w1_ratio = w1_0 / (sum_w1 / float(cnt));
}

[numthreads(16, 16, 1)]
void main(uint3 gid : SV_GroupID, uint tid : SV_GroupIndex) {
    if (((gid.x | gid.y) & 1u) != 0u) return;
    if (counted != 0u && any(engine_groups.Load3(0u) == 0u)) return;
    int2 base = int2(gid.xy) * 16 - 8;

    float in_scale = asfloat(scales_buf.Load(0u));
    float out_scale = asfloat(scales_buf.Load(4u));
    float s1_const = asfloat(frame_buf.Load(0x190u));
    float s2_const = asfloat(frame_buf.Load(0x90u));
    float spatial_taps = asfloat(frame_buf.Load(0x74u));

    float exp_v = exposure[uint2(0, 0)].r;
    bool valid_params = isfinite(exp_v) && exp_v > 0.0
        && isfinite(in_scale) && in_scale > 0.0
        && isfinite(out_scale) && out_scale > 0.0
        && isfinite(s1_const) && s1_const >= 0.0
        && isfinite(s2_const) && s2_const > 0.0;
    valid_params = valid_params && isfinite(in_scale * out_scale)
        && isfinite(s1_const * in_scale * exp_v) && isfinite(s2_const * in_scale * exp_v);
    s1 = valid_params ? max(s1_const * in_scale * exp_v, 0.0) : 0.0;
    s2 = valid_params ? max(s2_const * in_scale * exp_v, 0.0) : 0.0;
    float out_mul = valid_params ? (in_scale * out_scale) : 1.0;
    group_size = (isfinite(spatial_taps) && spatial_taps >= 1.0)
        ? (1u + min(uint(round(min(spatial_taps, 24.0))), 24u))
        : 3u;

    if (tid == 0u) {
        tile_has_traced = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    // A thread has four pixels, one below the other: a row of the tile that it reads serves all four. 32 threads in a row have 16x8 pixels.
    uint2 place = uint2((tid & 15u) | ((tid >> 1u) & 16u), (((tid >> 4u) & 1u) | ((tid >> 5u) & 6u)) * 4u);
    uint2 first = gid.xy * 16u + place;
    uint own_at = (8u + place.y) * 48u + 8u + place.x;
    float3 rgbs[4];
    // The pixels that are weighed, and those of them that are not too rough for it.
    uint weighed = 0u;
    uint written = 0u;
    [unroll]
    for (uint p = 0u; p < 4u; ++p) {
        uint2 pixel = first + uint2(0u, p);
        Cell c = load_cell(int2(pixel));
        tile_y[own_at + 48u * p] = c.y;
        tile_nr[own_at + 48u * p] = c.nr;
        rgbs[p] = c.rgb;
        if (c.traced && valid_params) {
            weighed |= 1u << p;
            // One raw ray a pixel on a rough surface is more noise than Ray Reconstruction smooths away: brushed metal and rough paint turn grainy.
            // There the engine's own result, which it has just written, stays.
            if (!(rough_cutoff < 1.0 && c.roughness > rough_cutoff)) written |= 1u << p;
        } else if (c.inside) {
            // What is not weighed is stored as it is. An endless one would be packed as 65408: a white dot that is a number like any other, which
            // nothing behind this takes out again.
            float3 rgb = samples[pixel].rgb;
            if (finite_only != 0u) rgb = select(isfinite(rgb), rgb, 0.0);
            bool filled = c.word != 0xffffffffu && (c.word & 0x20000000u) != 0u;
            store_sample(pixel, filled ? 0.0 : rgb);
        }
    }
    if (weighed != 0u) {
        InterlockedOr(tile_has_traced, 1u);
    }
    GroupMemoryBarrierWithGroupSync();
    if (tile_has_traced == 0u) return;

    [unroll]
    for (uint h = 0u; h < 5u; ++h) {
        uint at = halo(tid + 256u * h);
        Cell c = load_cell(base + int2(at % 48u, at / 48u));
        tile_y[at] = c.y;
        tile_nr[at] = c.nr;
    }
    GroupMemoryBarrierWithGroupSync();

    // On an even surface all cells are alike, and only the light has to be read. That is found out for 12x12 of them at a time, which is all that the
    // 4x4 in their middle look at, from the least and the most in each 4x4.
    if (tid < 144u) {
        uint from = (tid / 12u) * 4u * 48u + (tid % 12u) * 4u;
        float4 lo = 65504.0;
        float4 hi = -65504.0;
        [unroll]
        for (uint i = 0u; i < 16u; ++i) {
            float4 nr = unpack_nr(tile_nr[from + (i & 3u) + (i >> 2u) * 48u]);
            lo = min(lo, nr);
            hi = max(hi, nr);
        }
        uint4 bounds = uint4(f32tof16(lo.xy) | (f32tof16(lo.zw) << 16), f32tof16(hi.xy) | (f32tof16(hi.zw) << 16));
        [unroll]
        for (uint j = 0u; j < 4u; ++j) tile_kept[tid * 4u + j] = bounds[j];
    }
    GroupMemoryBarrierWithGroupSync();
    if (tid < 100u) {
        uint block = (tid / 10u + 1u) * 12u + tid % 10u + 1u;
        float4 lo = 65504.0;
        float4 hi = -65504.0;
        [unroll]
        for (uint i = 0u; i < 9u; ++i) {
            uint from = (block + i % 3u + (i / 3u) * 12u - 13u) * 4u;
            uint4 bounds = uint4(tile_kept[from], tile_kept[from + 1u], tile_kept[from + 2u], tile_kept[from + 3u]);
            lo = min(lo, float4(f16tof32(bounds.xy), f16tof32(bounds.xy >> 16)));
            hi = max(hi, float4(f16tof32(bounds.zw), f16tof32(bounds.zw >> 16)));
        }
        // Rounded to 511ths every normal keeps a square of 260237 at least, so two no farther apart than this have a product of NORMAL_DOT_MIN or
        // more: 2ab = aa + bb - (a - b)(a - b). A cell without a ray has a normal of nought and is too far from all others. (With scales beyond all
        // measure a second weight can be nought, and does not count.)
        float3 apart = hi.xyz - lo.xyz;
        tile_even[block] = dot(apart, apart) <= 50455.0 && hi.w - lo.w <= max_rough_diff && s1 < 1e30 && s2 < 1e30;
    }
    GroupMemoryBarrierWithGroupSync();

    float w2s[7];
    float ratios[7];
    [unroll]
    for (uint n = 0u; n < 7u; ++n) {
        w2s[n] = -1.0;
        ratios[n] = 1.0;
        if (n < 6u || tid < 64u) {
            uint at = seen_cell(tid + 256u * n);
            float4 nr0 = unpack_nr(tile_nr[at]);
            [branch]
            if (nr0.w >= 0.0) weigh(at, base, nr0, tile_even[(at / 192u) * 12u + (at % 48u) / 4u] != 0u, w2s[n], ratios[n]);
        }
    }
    float4 own_nr[4];
    [unroll]
    for (uint o = 0u; o < 4u; ++o) own_nr[o] = unpack_nr(tile_nr[own_at + 48u * o]);
    bool even = tile_even[(2u + place.y / 4u) * 12u + 2u + place.x / 4u] != 0u;
    GroupMemoryBarrierWithGroupSync();

    // The second weights take the place of the light, which is not needed any more.
    [unroll]
    for (uint e = 0u; e < 7u; ++e) {
        if (e < 6u || tid < 64u) {
            uint at = seen_cell(tid + 256u * e);
            tile_y[at] = w2s[e];
            // (One of nought does not count.)
            if (w2s[e] == 0.0) tile_nr[at] = 0u;
            uint2 own = uint2(at % 48u, at / 48u) - 8u;
            if (all(own < 32u)) tile_kept[own.y * 32u + own.x] = asuint(ratios[e]);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (weighed == 0u) return;

    float sums[4];
    float cnts[4];
    [unroll]
    for (uint z = 0u; z < 4u; ++z) sums[z] = cnts[z] = 0.0;
    bool look = !WaveActiveAllTrue(even);
    [branch]
    if (look) {
        [loop]
        for (uint row = 0u; row < 12u; ++row) {
            uint at = own_at + row * 48u - 4u * 48u - 4u;
            float ws[9];
            float4 nrs[9];
            [unroll]
            for (uint i = 0u; i < 9u; ++i) {
                ws[i] = tile_y[at + i];
                nrs[i] = unpack_nr(tile_nr[at + i]);
            }
            [unroll]
            for (uint q = 0u; q < 4u; ++q) {
                [branch]
                if (row - q < 9u) {
                    [unroll]
                    for (uint j = 0u; j < 9u; ++j) {
                        if (alike(nrs[j], own_nr[q])) {
                            sums[q] += ws[j];
                            cnts[q] += 1.0;
                        }
                    }
                }
            }
        }
    } else {
        [loop]
        for (uint row = 0u; row < 12u; ++row) {
            uint at = own_at + row * 48u - 4u * 48u - 4u;
            float ws[9];
            [unroll]
            for (uint i = 0u; i < 9u; ++i) ws[i] = tile_y[at + i];
            [unroll]
            for (uint q = 0u; q < 4u; ++q) {
                [branch]
                if (row - q < 9u) {
                    [unroll]
                    for (uint j = 0u; j < 9u; ++j) sums[q] += ws[j];
                    cnts[q] += 9.0;
                }
            }
        }
    }

    [unroll]
    for (uint t = 0u; t < 4u; ++t) {
        // A small or thin thing (a door handle, a hinge, a screw) has too few pixels alike for Ray Reconstruction to gather what one raw ray each
        // leaves out, and stays grainy where a wall or a railing of the same metal does not. It keeps the engine's own as well.
        if ((written >> t & 1u) == 0u || cnts[t] < float(min_alike)) continue;
        float w2_0 = tile_y[own_at + 48u * t];
        float w2_m = cnts[t] > 0.0 ? (sums[t] / cnts[t]) : w2_0;
        float w1_ratio = asfloat(tile_kept[(place.y + t) * 32u + place.x]);
        float factor = w1_ratio * (w2_0 / w2_m) * out_mul;
        store_sample(first + uint2(0u, t), rgbs[t] * factor);
    }
}
