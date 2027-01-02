// Max Ray Tracing (Beer RR): what water mirrors, with the light of the few rays that find a lamp kept over the frames (src/render/rr_glow.rs).
//
//   dxc -T cs_6_0 -E main -Qstrip_reflect -Qstrip_debug -Fo raw_water.dxil raw_water.hlsl
//
// Water goes up and down between two pixels, so that few of its rays find a lamp, and others in each picture: they flash. What such a ray has above
// what is usual around it is taken from it and given to a glow, which gathers it over many frames and moves as what is mirrored does. The rest stays as
// it came. The glow is that of all waves that went by; how the water slopes now, against how it sloped where rays found the lamp, says which of them has
// how much of it. Where lamps are mirrored in earnest many rays find them, and what is usual there is bright.
cbuffer Set : register(b0) {
    uint2 extent;
    /// The engine writes two targets, and not one.
    uint two;
    /// Bit 0: the card counted the groups of the engine's dispatch (none: no water). 1: there is a glow of before. 2: how the camera moved is known.
    uint flags;
    float2 lens;
    float2 old_lens;
    float2 depth_ab;
    /// A ray keeps so many times what is usual around it.
    float times;
    /// Over how many frames the glow is gathered.
    float frames;
    float4 old_right;
    float4 old_up;
    float4 old_back;
    uint stamp;
    /// How much of the glow goes to what is around it in each frame.
    float spread;
    /// How readily a glow of few rays is spread along the reflection (0: never).
    float evenly;
    /// How much the waves of now shape the glow (0: not at all).
    float waves;
    /// How many times as bright the glow is shown as it is (1: as it is).
    float gain;
    uint3 unused;
};
Texture2D<float4> samples : register(t0);
Texture2D<uint> owners : register(t1);
Texture2D<float> depths : register(t2);
Texture2D<float> hits : register(t3);
Texture2D<float4> grid : register(t4);
/// The glow, and of how many frames it is (0: there was no water).
Texture2D<float4> old_glow : register(t5);
/// One over how far away it is by the way of the mirror (0: nobody knows; what is endlessly far has a little), and the mean square of what each frame gave it.
Texture2D<float2> old_near : register(t6);
/// How the water slopes: its normal.
Texture2D<float4> surface : register(t7);
/// The mean normal where rays found the light of the glow (the shorter, the more they differ), and how well the waves fitted it in the mean.
Texture2D<float4> old_slope : register(t8);
ByteAddressBuffer engine_groups : register(t9);
RWTexture2D<uint> lit : register(u0);
RWTexture2D<uint> second_lit : register(u1);
RWTexture2D<float4> glow : register(u2);
RWTexture2D<float2> near : register(u3);
RWTexture2D<float4> slope : register(u4);

static const float3 LUMA = float3(0.2125, 0.7154, 0.0721);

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

bool sample_at(int2 p, out float3 color) {
    color = 0.0;
    if (any(p < 0) || any(p >= int2(extent))) return false;
    uint word = owners[p];
    if (word == 0xffffffffu || (word & (1u << 29u)) != 0u) return false;
    color = samples[p].rgb;
    return all(color >= 0.0) && all(color <= 65504.0);
}

float3 normal_at(int2 p) {
    uint3 b = (uint3)round(saturate(surface[p].rgb) * 255.0);
    uint v = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(v & 0xfff), (float)((v >> 12) & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return normalize(n);
}

// The mean of the logarithms: one ray in fifty that is ten thousand times as bright as the rest moves it by a fifth.
float usual(int2 p) {
    float sum = 0.0;
    float count = 0.0;
    float3 c;
    [loop] for (int y = -4; y <= 4; ++y) {
        [loop] for (int x = -4; x <= 4; ++x) {
            if (sample_at(p + int2(x, y), c)) {
                sum += log2(dot(c, LUMA) + 1e-4);
                count += 1.0;
            }
        }
    }
    return count < 9.0 ? -1.0 : exp2(sum / count);
}

float3 held(float3 color, float most) {
    float bright = dot(color, LUMA);
    return bright > most ? color * (most / bright) : color;
}

// Where the light that comes from `ray`, one over `k` away, was in the picture before.
bool before(float3 ray, float k, out float2 at) {
    float4 v = float4(ray, k);
    float3 old = float3(dot(old_right, v), dot(old_up, v), dot(old_back, v));
    at = 0.0;
    if (!(old.z < -0.0001)) return false;
    float2 ndc = old.xy * old_lens / -old.z;
    at = (ndc * float2(0.5, -0.5) + 0.5) * float2(extent) - 0.5;
    return all(isfinite(at)) && all(at > -1.0) && all(at < float2(extent));
}

float4 glow_at(float2 at, out float k, out float square, out float4 tilt) {
    int2 base = int2(floor(at));
    float2 f = at - float2(base);
    float4 sum = 0.0;
    float far = 0.0;
    float weights = 0.0;
    float lights = 0.0;
    float known = 0.0;
    float fits = 0.0;
    square = 0.0;
    tilt = 0.0;
    [unroll] for (int i = 0; i < 4; ++i) {
        int2 o = int2(i & 1, i >> 1);
        int2 p = base + o;
        if (any(p < 0) || any(p >= int2(extent))) continue;
        float4 g = old_glow[p];
        if (!(g.a > 0.0)) continue;
        float w = (o.x ? f.x : 1.0 - f.x) * (o.y ? f.y : 1.0 - f.y);
        sum += w * g;
        float2 n = old_near[p];
        float l = w * dot(g.rgb, LUMA);
        far += l * n.x;
        known += n.x > 0.0 ? l : 0.0;
        lights += l;
        square += w * n.y;
        float4 s = old_slope[p];
        tilt += float4(l * s.xyz, s.w > 0.0 ? w * s.w : 0.0);
        fits += s.w > 0.0 ? w : 0.0;
        weights += w;
    }
    k = known > 0.0 ? far / known : 0.0;
    square = weights > 0.01 ? square / weights : 0.0;
    tilt = float4(lights > 0.0 ? tilt.xyz / lights : 0.0, fits > 0.0 ? tilt.w / fits : 0.0);
    return weights > 0.01 ? sum / weights : 0.0;
}

// How far away the light around is, for the edge that a moving light comes to: there was none at that place itself. (0: none around.)
float far_around(int2 p) {
    float far = 0.0;
    float lights = 0.0;
    [loop] for (int y = -2; y <= 2; ++y) {
        [loop] for (int x = -2; x <= 2; ++x) {
            int2 q = p + int2(3 * x, 3 * y);
            if (any(q < 0) || any(q >= int2(extent))) continue;
            float4 g = old_glow[q];
            if (!(g.a > 0.0)) continue;
            float l = dot(g.rgb, LUMA) * exp(-0.3 * float(x * x + y * y));
            float k = old_near[q].x;
            far += l * k;
            lights += k > 0.0 ? l : 0.0;
        }
    }
    return lights > 0.0 ? far / lights : 0.0;
}

// The glow of a wider place, higher than wide as reflections on water are. In `a`: the mean square of what each frame gave it.
// `varies`: how much that differs from frame to frame, each place by itself (the edge of a lamp's light is no difference).
float4 wide_at(float2 at, out float k, out float varies, out float4 tilt) {
    int2 base = int2(round(at));
    float4 sum = 0.0;
    float far = 0.0;
    float lights = 0.0;
    float known = 0.0;
    float weights = 0.0;
    float fits = 0.0;
    varies = 0.0;
    tilt = 0.0;
    [loop] for (int y = -3; y <= 3; ++y) {
        [loop] for (int x = -3; x <= 3; ++x) {
            int2 p = base + int2(2 * x, 4 * y);
            if (any(p < 0) || any(p >= int2(extent))) continue;
            float4 g = old_glow[p];
            if (!(g.a > 0.0)) continue;
            float2 n = old_near[p];
            float w = exp(-0.22 * float(x * x + y * y));
            float l = w * dot(g.rgb, LUMA);
            sum += w * float4(g.rgb, n.y);
            varies += w * max(n.y - pow(dot(g.rgb, LUMA), 2.0), 0.0);
            far += l * n.x;
            known += n.x > 0.0 ? l : 0.0;
            lights += l;
            weights += w;
            float4 s = old_slope[p];
            tilt += float4(l * s.xyz, s.w > 0.0 ? w * s.w : 0.0);
            fits += s.w > 0.0 ? w : 0.0;
        }
    }
    k = known > 0.0 ? far / known : 0.0;
    varies = weights > 0.0 ? varies / weights : 0.0;
    tilt = float4(lights > 0.0 ? tilt.xyz / lights : 0.0, fits > 0.0 ? tilt.w / fits : 0.0);
    return weights > 0.0 ? sum / weights : 0.0;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) return;
    int2 p = int2(id.xy);
    uint word = owners[p];
    bool none = (flags & 1u) != 0u && any(engine_groups.Load3(0u) == 0u);
    if (none || word == 0xffffffffu) {
        glow[p] = 0.0;
        near[p] = 0.0;
        slope[p] = 0.0;
        return;
    }
    // (What the engine filled from history stays, but the glow goes on below it.)
    bool filled = (word & (1u << 29u)) != 0u;
    float3 own = samples[p].rgb;
    if (!(all(own >= 0.0) && all(own <= 65504.0))) own = 0.0;

    float typical = usual(p);
    float most = typical >= 0.0 ? times * typical : 65504.0;
    float2 ndc = (float2(p) + 0.5) / float2(extent) * float2(2.0, -2.0) + float2(-1.0, 1.0);
    float3 ray = float3(ndc / lens, -1.0);
    float inv_length = rsqrt(dot(ray, ray));
    float d = depths[p];
    float z = d > 0.0 && d <= 1.0 ? depth_ab.y / (d + depth_ab.x) : 0.0;
    float4 info = grid[uint2(0, 0)];
    // (The next frame's lists may be recorded before the frame is counted: one off is still this frame.)
    bool traced = abs(info.z - float(stamp)) < 1.5 && all(info.xy > 0.0);

    // What the rays around have too much, and how far away that is.
    float3 more = 0.0;
    float weights = 0.0;
    float bright = 0.0;
    float k = 0.0;
    float told = 0.0;
    float3 found = 0.0;
    float3 c;
    [loop] for (int y = -3; y <= 3; ++y) {
        [loop] for (int x = -3; x <= 3; ++x) {
            int2 q = p + int2(x, y);
            if (!sample_at(q, c)) continue;
            float w = exp(-0.17 * float(x * x + y * y));
            weights += w;
            float3 e = c - held(c, most);
            float l = w * dot(e, LUMA);
            if (l > 0.0) {
                more += w * e;
                bright += l;
                found += l * normal_at(q);
                float hit = traced ? hits[int2(uint2(q) * uint2(info.xy) / extent)] : 0.0;
                k += hit > 0.0 && hit < 65504.0 && z > 0.0 ? l * rcp(z + hit * inv_length) : 0.0;
                told += hit > 0.0 && z > 0.0 ? l : 0.0;
            }
        }
    }
    more = weights > 0.0 ? more / weights : 0.0;
    k = told > 0.0 ? max(k / told, 1e-7) : -1.0;
    found = bright > 0.0 ? found / bright : 0.0;
    bright = weights > 0.0 ? bright / weights : 0.0;

    float4 old = 0.0;
    float old_k = 0.0;
    float guess = k;
    float old_square = 0.0;
    float4 wide = 0.0;
    float few = 0.0;
    float ignored;
    float4 ignored_too;
    float4 old_tilt = 0.0;
    float4 wide_tilt = 0.0;
    if ((flags & 2u) != 0u) {
        float2 at = float2(p);
        bool there = true;
        if ((flags & 4u) != 0u) {
            if (guess < 0.0) {
                // No ray says how far away it is, but the glow of before knows.
                glow_at(at, guess, ignored, ignored_too);
                bool lone = guess <= 0.0;
                [branch] if (lone) guess = far_around(p);
                there = before(ray, guess, at);
                if (there && !lone) {
                    // (Where it ends nobody knows: then the first answer stays, or its light would stay behind.)
                    float again;
                    glow_at(at, again, ignored, ignored_too);
                    if (again > 0.0) {
                        guess = again;
                        there = before(ray, guess, at);
                    }
                }
            } else {
                there = before(ray, guess, at);
            }
        }
        if (there) {
            old = glow_at(at, old_k, old_square, old_tilt);
            if (spread > 0.0 && old.a > 0.0) {
                float4 beside = 0.0;
                float count = 0.0;
                static const float2 AT[4] = { float2(2.0, 0.0), float2(-2.0, 0.0), float2(0.0, 2.0), float2(0.0, -2.0) };
                [unroll] for (int i = 0; i < 4; ++i) {
                    float other;
                    float4 g = glow_at(at + AT[i], other, ignored, ignored_too);
                    beside += g.a > 0.0 ? g : 0.0;
                    count += g.a > 0.0 ? 1.0 : 0.0;
                }
                if (count > 0.0) old.rgb = lerp(old.rgb, beside.rgb / count, spread);
            }
            if ((evenly > 0.0 || waves > 0.0) && old.a > 0.0) {
                // Where few rays find a lamp each one is a spot that comes and goes. How far the mean of the frames may be off, as a part of it, says so.
                float wide_k;
                float varies;
                wide = wide_at(at, wide_k, varies, wide_tilt);
                float mean = dot(wide.rgb, LUMA);
                float off = mean > 0.0 ? sqrt(varies / old.a) / mean : 0.0;
                few = smoothstep(0.1, 0.5, off * evenly);
                // What is kept is spread by what all its frames will tell, so that a new glow does not run out.
                float later = mean > 0.0 ? sqrt(varies / frames) / mean : 0.0;
                float to = 0.3 * smoothstep(0.1, 0.5, later * evenly);
                float here = dot(old.rgb, LUMA) * (1.0 - to);
                float there_too = mean * to;
                old_tilt.xyz = here + there_too > 0.0 ? (here * old_tilt.xyz + there_too * wide_tilt.xyz) / (here + there_too) : old_tilt.xyz;
                old_k = old_k > 0.0 && wide_k > 0.0 && here + there_too > 0.0 ? (here * old_k + there_too * wide_k) / (here + there_too) : max(old_k, wide_k);
                old.rgb = lerp(old.rgb, wide.rgb, to);
                // The mean of a wider place differs less: it is that of about six such as each has. Else what is spread would seem worse, and be
                // spread on and on.
                old_square = lerp(old_square, mean * mean + varies / 6.0, to);
            }
        }
    }
    float n = min(old.a + 1.0, frames);
    float part = rcp(max(n, 1.0));
    float3 sum = lerp(old.rgb, more, part);
    float old_bright = dot(old.rgb, LUMA) * (1.0 - part);
    float new_bright = bright * part;
    // (If no ray says how far away it is, it stays as far as it was, or is as far as what is around.)
    if (k < 0.0) old_k = old_k > 0.0 ? old_k : max(guess, 0.0);
    else if (!(old_k > 0.0)) old_k = k;
    float far = k >= 0.0 && old_bright + new_bright > 0.0 ? (old_bright * old_k + new_bright * k) / (old_bright + new_bright) : old_k;
    glow[p] = float4(min(sum, 65504.0), n);
    near[p] = float2(far, lerp(old_square, bright * bright, part));

    // How well this wave mirrors the light of the glow, against all that went by here and around.
    float3 tilt = old_bright + new_bright > 0.0 ? (old_bright * old_tilt.xyz + new_bright * found) / (old_bright + new_bright) : old_tilt.xyz;
    float usually = old_tilt.w > 0.0 && wide_tilt.w > 0.0 ? lerp(old_tilt.w, wide_tilt.w, 0.3) : max(old_tilt.w, wide_tilt.w);
    float shape = 1.0;
    float3 lamp = dot(tilt, tilt) > 0.01 ? tilt : wide_tilt.xyz;
    float length_squared = dot(lamp, lamp);
    [branch] if (waves > 0.0 && length_squared > 0.01) {
        float3 close = 0.0;
        float3 around = 0.0;
        float close_count = 0.0;
        float around_count = 0.0;
        [loop] for (int y = -2; y <= 2; ++y) {
            [loop] for (int x = -2; x <= 2; ++x) {
                int2 q = p + int2(x, y);
                if (any(q < 0) || any(q >= int2(extent)) || owners[q] == 0xffffffffu) continue;
                float3 m = normal_at(q);
                around += m;
                around_count += 1.0;
                if (max(abs(x), abs(y)) <= 1) {
                    close += m;
                    close_count += 1.0;
                }
            }
        }
        around /= around_count;
        close /= close_count;
        // (Waves too small to be seen, and rays that found the lamp from all of them, leave the glow even.)
        float differs = max(1.0 - length_squared, 0.0) + max(1.0 - dot(around, around), 0.0) + 2e-4;
        float3 apart = normalize(close) - lamp * rsqrt(length_squared);
        float fits = max(exp(-waves * dot(apart, apart) / differs), 1e-3);
        usually = usually > 0.0 ? lerp(usually, fits, part) : fits;
        shape = lerp(1.0, min(fits / max(usually, 0.05), 5.0), saturate(n / 8.0));
    }
    slope[p] = float4(tilt, usually);
    if (filled) return;
    // A glow of few frames flashes as the rays do: it comes up slowly.
    // (What a lone ray has just given shows when it is spread: from the next frame on.)
    float3 seen = lerp(sum, wide.rgb, few);
    uint packed = pack_title_rgb9e5(held(own, most) + gain * shape * seen * saturate(n / min(8.0, frames)));
    lit[p] = packed;
    if (two != 0u) second_lit[p] = packed;
}
