// Fuse ../guides.hlsl conversion and VIPT guides without a scene hit filter.
// Surface and material decoding adapted from Tequila, VK v0.9.2 and NEAT v0.2.0 (GPL-3.0-or-later).
#include "shared.hlsli"
#define HAS_MASK 2u
#define HAS_LIGHT 16u
#define HAS_THROUGH 32u
#define ROUGH_IN_NORMAL 128u
#define FIREFLY_BIAS_FIX 256u
#define RAW_RAYS 2048u
#define WATER (1u << 14)
#define WATER_RAYS (1u << 17)
#define HAS_DEPTH (1u << 20)
#define LARP_ROUGH_CUTOFF 0.48

cbuffer Constants : register(b0) {
    uint width;
    uint height;
    uint rr_flags;
    uint vipt_flags;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    float nov;
    uint stamp;
    uint pad0;
    uint pad1;
    uint pad2;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> rough_in : register(t2);
Texture2D<float4> specular_in : register(t3);
Texture2D<float4> color_in : register(t4);
Texture2D<float> depth_in : register(t5);
Texture2D<float> reactive_in : register(t6);
Texture2D<float> transparency_in : register(t7);
Texture2D<float4> water_in : register(t8);
Texture2D<float> water_depth_in : register(t9);
Texture2D<float> water_hit_in : register(t10);
Texture2D<float4> water_grid : register(t11);
ByteAddressBuffer paths : register(t12);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);
RWTexture2D<unorm float> mask_out : register(u4);
RWTexture2D<float4> color_out : register(u5);
RWTexture2D<float> quick_out : register(u6);
#define STUFF_AT OFF_STUFF
#define GLOW_AT OFF_GLOW
#define FACE_AT OFF_FG
#define SEA_AT OFF_WATER
#define SEA_PIXELS PIXELS
#define RAISE paths
#define RAISE_FACE OFF_FG
#define RAISE_LIGHT OFF_LIGHT
#define RAISE_SUN OFF_SUN
#define RAISE_FROM OFF_RISE
#include "raise.hlsli"

// The picture's light without the values no light has: one of those stays in Ray
// Reconstruction's history and spreads.
float3 clean(float3 c) {
    return float3(isfinite(c.r) && c.r > 0.0 ? min(c.r, 65000.0) : 0.0,
        isfinite(c.g) && c.g > 0.0 ? min(c.g, 65000.0) : 0.0,
        isfinite(c.b) && c.b > 0.0 ? min(c.b, 65000.0) : 0.0);
}

float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return n;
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

float3 view_ray(uint2 pixel) {
    float2 ndc = float2(((float)pixel.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)pixel.y + 0.5) / height * 2.0);
    return normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
}

// How much of the light all around cloth gives back as sheen (a fit of Charlie's
// lobe: the finer its fibres, the more it is along the edges).
float sheen_of(float nov, float rough) {
    float r = max(rough, 0.07), q = r * r;
    float a = r < 0.25 ? -339.2 * q + 161.4 * r - 25.9 : -8.48 * q + 14.3 * r - 9.95;
    float b = r < 0.25 ? 44.0 * q - 23.7 * r + 3.26 : 1.97 * q - 3.27 * r + 0.72;
    return saturate((exp(a * saturate(nov) + b) + (r < 0.25 ? 0.0 : 0.1 * (r - 0.25))) / 3.14159265);
}
// As much of the relief as is asked for.
float relief(uint2 pixel) {
    float part = (float)(vipt_flags >> 24) / 255.0;
    return part > 0.0 ? pow(raised(int2(pixel), int2(width, height)), part) : 1.0;
}
// The sun's shadows in the water, which the title has none of (glass.hlsl, `drowned`): they take
// from the light that comes out of it, not from what it mirrors. What it did, for `look`.
uint drown(uint2 pixel) {
    if (any(paths.Load2(SEA_AT + 16u) != uint2(width, height))) return 1u;
    if (paths.Load(SEA_AT + 184u) != paths.Load(0)) return 2u;
    uint side = paths.Load(SEA_AT) & 1u, index = pixel.y * width + pixel.x;
    uint2 mine = paths.Load2(SEA_AT + 256u + (side * SEA_PIXELS + index) * 8u);
    if (mine.y >> 26 == 0u) return 3u;
    // Something solid may stand before it.
    float front = asfloat(paths.Load(FACE_AT + index * 16u));
    if (front > 0.0 && f16tof32(mine.y) > front * 1.002 + 0.02) return 4u;
    float sum = 0.0, many = 0.0, root = 0.0, rays = 0.0;
    for (int y = -2; y <= 2; ++y) {
        for (int x = -2; x <= 2; ++x) {
            int2 q = int2(pixel) + int2(x, y);
            if (any(q < 0) || q.x >= int(width) || q.y >= int(height)) continue;
            // (pane.hlsl, `waterPut`, put them there; its mirror's share is never 0)
            uint raw = paths.Load(SEA_AT + 256u + ((side ^ 1u) * SEA_PIXELS + uint(q.y) * width + uint(q.x)) * 8u);
            if (raw >> 25 == 0u) continue;
            float w = 1.0 / (1.0 + 0.3 * (float)(x * x + y * y));
            root += w * (float)(raw >> 25) / 127.0;
            rays += w;
            if ((raw & 0x1000000u) == 0u) continue;
            sum += w * (float)((raw >> 16) & 255u) / 255.0;
            many += w;
        }
    }
    if (!(many > 0.0)) return 5u;
    float left = sum / many;
    if (left > 0.995) return 6u;
    float share = root / rays;
    float3 all_of = clean(color_in[pixel].rgb);
    float3 mirrored = min(float3(mine.x & 511u, (mine.x >> 9) & 511u, (mine.x >> 18) & 511u) * (exp2((float)(mine.x >> 27) - 24.0) * share * share), all_of);
    color_out[pixel] = float4(mirrored + (all_of - mirrored) * left, 1.0);
    return 7u;
}

// To find a fault: the colour says what `drown` did, a dark one that the guides have no water here.
void look(uint2 pixel, uint did, bool known) {
    float3 tint = float3(did & 1u, (did >> 1) & 1u, did >> 2) * (known ? 1.0 : 0.3);
    color_out[pixel] = float4(clean(color_in[pixel].rgb) * 0.15 + tint * 2.0, 1.0);
}

float larp_valid(float value, float fallback)
{
    return isfinite(value) && value >= 0.0 ? value : fallback;
}

float3 larp_valid3(float3 v)
{
    return float3(larp_valid(v.x, 0.0), larp_valid(v.y, 0.0), larp_valid(v.z, 0.0));
}

float view_angle(uint2 pixel, float3 n) {
    return (vipt_flags & 64u) != 0u ? dot(n, -view_ray(pixel)) : nov;
}

float write_bias(uint2 pixel, float roughness) {
    float bias;
    if ((rr_flags & HAS_LIGHT) != 0u) {
        bias = saturate(larp_valid(reactive_in[pixel], 0.0));
    } else {
        float3 c = color_in[pixel].rgb;
        float3 safe = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
        float luma = dot(safe, float3(0.2126, 0.7152, 0.0722));
        bias = saturate((luma - 4.0) / 12.0) * 0.85;
        // A bright single ray is weak evidence of a changing pixel. Fade
        // out that guess towards rough surfaces. Sky has no surface.
        if ((rr_flags & FIREFLY_BIAS_FIX) != 0u && roughness <= 1.0) {
            // With raw rays a smooth surface is as noisy: a spark that forgets the
            // frames before it glimmers, on paint more than anywhere.
            bias *= (rr_flags & RAW_RAYS) != 0u ? 0.0 : 1.0 - smoothstep(0.0, LARP_ROUGH_CUTOFF, roughness);
        }
    }
    // Real particle, glass and reactive weights always take precedence.
    if ((rr_flags & HAS_THROUGH) != 0u) {
        bias = max(bias, saturate(larp_valid(transparency_in[pixel], 0.0)));
    }
    return bias;
}

// Repair untraced pixels in ray space. Negative rays were sky misses, never nearby hits.
float resolved(Texture2D<float> rays, float4 info, uint2 p) {
    if (info.z != float(stamp) || any(info.xy <= 0.0)) return 0.0;
    int2 grid = int2(info.xy);
    int2 center = int2(p * uint2(grid) / uint2(width, height));
    float d = rays[center];
    if (d != 0.0) return d;
    int2 q0 = center + int2(-1, 0), q1 = center + int2(1, 0), q2 = center + int2(0, -1), q3 = center + int2(0, 1);
    float d0 = all(q0 >= 0) && all(q0 < grid) ? rays[q0] : 0.0;
    float d1 = all(q1 >= 0) && all(q1 < grid) ? rays[q1] : 0.0;
    float d2 = all(q2 >= 0) && all(q2 < grid) ? rays[q2] : 0.0;
    float d3 = all(q3 >= 0) && all(q3 < grid) ? rays[q3] : 0.0;
    if (d0 != 0.0) return d0;
    if (d1 != 0.0) return d1;
    if (d2 != 0.0) return d2;
    if (d3 != 0.0) return d3;
    int2 q4 = center + int2(-1, -1), q5 = center + int2(1, -1), q6 = center + int2(-1, 1), q7 = center + int2(1, 1);
    float d4 = all(q4 >= 0) && all(q4 < grid) ? rays[q4] : 0.0;
    float d5 = all(q5 >= 0) && all(q5 < grid) ? rays[q5] : 0.0;
    float d6 = all(q6 >= 0) && all(q6 < grid) ? rays[q6] : 0.0;
    float d7 = all(q7 >= 0) && all(q7 < grid) ? rays[q7] : 0.0;
    if (d4 != 0.0) return d4;
    if (d5 != 0.0) return d5;
    if (d6 != 0.0) return d6;
    if (d7 != 0.0) return d7;
    return 0.0;
}

// Reversed depth. The upper two alpha bits identify the prepass that wrote this texel.
bool water_at(uint2 p, float behind, out float4 texel, out float depth) {
    texel = water_in[p];
    depth = water_depth_in[p];
    uint bits = uint(round(saturate(texel.a) * 255.0));
    texel.a = float(bits & 63u) / 63.0;
    return (bits >> 6) == ((rr_flags >> 24) & 3u) && any(texel.rgb) && texel.a > 0.0
        && depth > 0.0 && depth <= 1.0 && behind >= 0.0 && depth >= behind * 0.999;
}

void convert(uint3 id, float4 water_info, out bool wet, out bool sky, out float3 albedo,
             out float3 specular, out float3 n, out float roughness, out float theirs) {
    wet = sky = false;
    theirs = 64.0;
    [branch] if ((rr_flags & (WATER | HAS_DEPTH)) == (WATER | HAS_DEPTH)) {
        float4 water;
        float depth;
        if (water_at(id.xy, depth_in[id.xy], water, depth)) {
            wet = true;
            n = normalize(oct24(water.rgb));
            roughness = water.a;
            albedo = 0.0;
            specular = EnvBRDFApprox2(0.02, water.a * water.a, saturate(view_angle(id.xy, n)));
            theirs = (rr_flags & WATER_RAYS) != 0u ? resolved(water_hit_in, water_info, id.xy) : 0.0;
            return;
        }
    }
    float4 normal_texel = normals_in[id.xy];
    float4 albedo_texel = albedo_in[id.xy];
    albedo = albedo_texel.rgb;
    specular = specular_in[id.xy].rgb;
    float rough_texel = normal_texel.r;
    if ((rr_flags & ROUGH_IN_NORMAL) == 0u)
        rough_texel = rough_in[id.xy].r;
    // Wave 12B (adapted from NEAT v0.2.0, clemthohere/NEAT-Xbox-compatibility-layer,
    // GPL-3.0-or-later, `0b50429`): an OCT24 normal lives in .gba, so a written texel can have
    // .rgb all zero (its normal's low bytes) and only .a set: the whole texel decides.
    if (!any(normal_texel) && !any(albedo) && !any(specular)) {
        sky = true;
        albedo = 0.5;
        specular = n = 0.0;
        roughness = 0.0;
        return;
    }
    albedo = larp_valid3(albedo);
    specular = larp_valid3(specular);
    bool normal_ok = all(isfinite(normal_texel)) && !any(normal_texel < 0.0);
    n = oct24(normal_texel.gba);
    float length_squared = dot(n, n);
    n = normal_ok && length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    roughness = saturate(rough_texel);
    roughness = 1.0 - roughness;
    // A texel with a broken normal or roughness is guided as a rough one.
    roughness = normal_ok && isfinite(rough_texel) ? roughness : 1.0;
    // Decode the title's packed F0 before integrating the specular albedo.
    float3 x2 = saturate(specular) * saturate(specular);
    specular = x2 * (2.0 - x2);
    // Wave 12B (NEAT `0b50429`): the material id in the albedo target's alpha (low 5 bits) says
    // where the specular target holds no coloured F0: skin, hair and SSS cloth (19, 21, 22) keep
    // a grey F0 from its red; kind 6 stores a scaled reflectance, decoded as the game's lighting
    // does (0.0464609563 * max(0.5, saturate(21.5234489 * x))).
    uint mat_id = ((uint)round(saturate(albedo_texel.a) * 255.0)) & 31u;
    if (mat_id == 19u || mat_id == 21u || mat_id == 22u) {
        specular = specular.rrr;
    } else if (mat_id == 6u) {
        specular = (0.0464609563 * max(0.5, saturate(21.5234489 * specular.x))).xxx;
    }
    float n_dot_v = view_angle(id.xy, n);
    specular = EnvBRDFApprox2(specular, roughness * roughness, n_dot_v);
    // The BRDF fit overshoots unity on a smooth white mirror at normal
    // incidence. These are reflectances, unlike the HDR radiance in color_in.
    albedo = saturate(albedo);
    specular = saturate(larp_valid3(specular));
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    float4 water_info = 0.0;
    if ((rr_flags & (WATER | WATER_RAYS)) == (WATER | WATER_RAYS))
        water_info = WaveReadLaneFirst(water_grid[uint2(0, 0)]);
    if (id.x >= width || id.y >= height) return;

    bool wet, sky;
    float3 albedo, specular, n;
    float roughness, theirs;
    convert(id, water_info, wet, sky, albedo, specular, n, roughness, theirs);
    float mask = (rr_flags & HAS_MASK) != 0u ? write_bias(id.xy, sky ? 2.0 : roughness) : 0.0;
    bool same = paths.Load(16) == width && paths.Load(20) == height;
    if (same && (vipt_flags & 128u) != 0u && id.x < splitEdge(width, asfloat(paths.Load(108)))) {
        albedo_out[id.xy] = float4(albedo, 1.0);
        specular_out[id.xy] = float4(specular, 1.0);
        normals_out[id.xy] = float4(n, sky ? 0.0 : roughness);
        hit_out[id.xy] = wet ? theirs : 64.0;
        mask_out[id.xy] = mask;
        quick_out[id.xy] = 0.0;
        color_out[id.xy] = float4(clean(color_in[id.xy].rgb), 1.0);
        return;
    }
    quick_out[id.xy] = (vipt_flags & 8u) != 0u ? (float)((vipt_flags >> 8) & 255u) / 255.0 : 0.0;
    float hit = theirs;
    if (same) {
        float away = f16tof32(paths.Load(GLOW_AT + (id.y * width + id.x) * 8u + 4u) >> 16);
        hit = away > 5000.0 ? 65504.0 : max(away, 1e-3); // the sky as RR knows it
    }
    // The host lets bright pixels go past the denoiser. Our light is as noisy there: of its mask only what
    // stands for glass and such is kept.
    float bright = saturate((dot(clean(color_in[id.xy].rgb), float3(0.2126, 0.7152, 0.0722)) - 4.0) / 12.0) * 0.85;
    mask_out[id.xy] = mask > bright + 0.006 ? mask : 0.0;

    if (wet) {
        float foam = smoothstep(0.15, 0.35, roughness);
        albedo = foam * float3(0.6, 0.6, 0.6);
        hit = foam < 0.5 ? theirs : 0.0;
    } else if (!sky && same) {
        float n_dot_v = view_angle(id.xy, n);
        // Car paint and wet things: what mirrors is the varnish or the water on them, smoother than the
        // surface the title's normals are of.
        uint index = id.y * width + id.x;
        // "place" traces no second layer on people. Use the same classification
        // that "together" wrote for "skin", even on wet skin and velvet clothing.
        bool person = (vipt_flags & 65536u) != 0u && f16tof32(paths.Load(OFF_LIGHT + index * 8u + 4u) >> 16) > 0.5;
        uint2 over = paths.Load2(FACE_AT + index * 16u + 8u);
        bool coat = !person && (over.y >> 31) != 0u;
        uint stuff = paths.Load(STUFF_AT + index * 4u);
        bool velvet = (stuff & 0x400000u) != 0u && ((stuff >> 23) & 7u) == (paths.Load(0) & 7u);
        if (coat && velvet) {
            // Velvet has no varnish: taken for one, its fibres were smoothed away.
            float fuzz = (float)((over.y >> 24) & 127u) / 127.0;
            float3 tint = ((stuff >> 16) & 63u) == 32u ? float3(stuff & 31u, (stuff >> 5) & 63u, (stuff >> 11) & 31u) / float3(31.0, 63.0, 31.0) : float3(0.1, 0.1, 0.1);
            float3 sheen = tint * sheen_of(n_dot_v, fuzz);
            specular = specular * (1.0 - max(sheen.r, max(sheen.g, sheen.b))) + sheen * relief(id.xy);
            roughness = max(roughness, fuzz);
        } else if (coat) {
            float3 top = normalize(oct24(float3((over.x >> 8) & 255u, (over.x >> 16) & 255u, over.x >> 24) / 255.0));
            float smoother = (float)((over.y >> 24) & 127u) / 127.0;
            float3 sheen = EnvBRDFApprox2(float3(0.04, 0.04, 0.04), smoother * smoother, n_dot_v);
            specular = specular * (1.0 - sheen) + sheen;
            if (smoother < roughness) {
                n = top;
                roughness = smoother;
            }
        }
        // As rough as the path tracer's own mirrors are there (path.hlsl, mirrorSpread).
        float sharp = (float)(paths.Load(112) >> 26) * 0.02;
        roughness = sqrt(roughness * roughness * lerp(1.0, lerp(roughness, 1.0, smoothstep(0.12, 0.3, roughness)), sharp));
        // For people OFF_LIGHT omits the lamps and precedes the skin filter.
        // Its relief cannot describe the light putLight took from OFF_THRU.
        if (!person) albedo *= relief(id.xy);
    }
    albedo_out[id.xy] = float4(albedo, 1.0);
    specular_out[id.xy] = float4(specular, 1.0);
    normals_out[id.xy] = float4(n, sky ? 0.0 : roughness);
    hit_out[id.xy] = hit;
    if ((vipt_flags & 16u) != 0u) {
        color_out[id.xy] = float4(clean(color_in[id.xy].rgb), 1.0);
        uint did = drown(id.xy);
        if ((vipt_flags & 32u) != 0u && (did != 3u || wet)) look(id.xy, did, wet);
    }
}
