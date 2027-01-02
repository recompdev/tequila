// What Ray Reconstruction is told of the surfaces, where the light is the path tracer's. The host has made
// its guides from the title's own surfaces; this pass, right before NVIDIA's, gives them on with what the
// title does not know: how far our mirrored rays went, varnish and wet films, sheen, relief, the sun's
// shadows in water. The guides themselves stay as they are: what is changed goes to textures of ours.
#include "shared.hlsli"
cbuffer Constants : register(b0) {
    uint width;
    uint height;
    uint flags; // 1 hit distance, 2 mask, 4 roughness of its own, 8 quick, 16 drown, 32 look, 64 camera, 128 respect split, 65536 people; 8..15 quick, 24..31 relief
    uint pad;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    float pad2;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> specular_in : register(t1);
Texture2D<float4> normals_in : register(t2);
Texture2D<float4> rough_in : register(t3);
Texture2D<float> hit_in : register(t4);
Texture2D<float> mask_in : register(t5);
Texture2D<float4> color_in : register(t6);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> rough_out : register(u3);
RWTexture2D<float> hit_out : register(u4);
RWTexture2D<unorm float> mask_out : register(u5);
RWTexture2D<float4> color_out : register(u6);
RWTexture2D<float> quick_out : register(u7);
ByteAddressBuffer paths : register(t7);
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
    float part = (float)(flags >> 24) / 255.0;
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

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) return;
    // The picture the light was made for is this one.
    bool same = paths.Load(16) == width && paths.Load(20) == height;
    // On the engine's side putGleam and putLight left its light alone. Keep its
    // guides too, including the hit distance and the bias of bright pixels.
    if (same && (flags & 128u) != 0u && id.x < splitEdge(width, asfloat(paths.Load(108)))) {
        albedo_out[id.xy] = albedo_in[id.xy];
        specular_out[id.xy] = specular_in[id.xy];
        normals_out[id.xy] = normals_in[id.xy];
        if ((flags & 4u) != 0u) rough_out[id.xy] = rough_in[id.xy].r;
        hit_out[id.xy] = (flags & 1u) != 0u ? hit_in[id.xy] : 0.0;
        mask_out[id.xy] = (flags & 2u) != 0u ? mask_in[id.xy] : 0.0;
        if ((flags & 8u) != 0u) quick_out[id.xy] = 0.0;
        if ((flags & 16u) != 0u) color_out[id.xy] = float4(clean(color_in[id.xy].rgb), 1.0);
        return;
    }
    if ((flags & 8u) != 0u) quick_out[id.xy] = (float)((flags >> 8) & 255u) / 255.0;
    float3 albedo = albedo_in[id.xy].rgb, specular = specular_in[id.xy].rgb;
    float4 texel = normals_in[id.xy];
    float roughness = (flags & 4u) != 0u ? rough_in[id.xy].r : texel.a;
    float theirs = (flags & 1u) != 0u ? hit_in[id.xy] : 0.0, hit = theirs;
    if (same) {
        float away = f16tof32(paths.Load(GLOW_AT + (id.y * width + id.x) * 8u + 4u) >> 16);
        hit = away > 5000.0 ? 65504.0 : max(away, 1e-3); // the sky as RR knows it
    }
    // The host lets bright pixels go past the denoiser. Our light is as noisy there: of its mask only what
    // stands for glass and such is kept.
    float mask = (flags & 2u) != 0u ? mask_in[id.xy] : 0.0;
    float bright = saturate((dot(clean(color_in[id.xy].rgb), float3(0.2126, 0.7152, 0.0722)) - 4.0) / 12.0) * 0.85;
    mask_out[id.xy] = mask > bright + 0.006 ? mask : 0.0;

    float n_dot_v = 0.5;
    float3 n = texel.rgb;
    bool known = false;
    if (any(n)) {
        n = normalize(n);
        if ((flags & 64u) != 0u) n_dot_v = dot(n, -view_ray(id.xy));
        // Water: the host gives it no colour, and the mirror of water.
        float3 wet = EnvBRDFApprox2(float3(0.02, 0.02, 0.02), roughness * roughness, saturate(n_dot_v));
        known = !any(albedo) && all(abs(specular - wet) < 0.004 + 0.02 * wet);
        if (known) {
            // Foam is rough and white: told that it had no colour either, Ray Reconstruction took its
            // light for a reflection, which moves otherwise than the foam does.
            float foam = smoothstep(0.15, 0.35, roughness);
            albedo = foam * float3(0.6, 0.6, 0.6);
            hit = foam < 0.5 ? theirs : 0.0;
        } else if (same) {
            // Car paint and wet things: what mirrors is the varnish or the water on them, smoother than the
            // surface the title's normals are of.
            uint index = id.y * width + id.x;
            // "place" traces no second layer on people. Use the same classification
            // that "together" wrote for "skin", even on wet skin and velvet clothing.
            bool person = (flags & 65536u) != 0u && f16tof32(paths.Load(OFF_LIGHT + index * 8u + 4u) >> 16) > 0.5;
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
    }
    albedo_out[id.xy] = float4(albedo, 1.0);
    specular_out[id.xy] = float4(specular, 1.0);
    normals_out[id.xy] = float4(n, roughness);
    if ((flags & 4u) != 0u) rough_out[id.xy] = roughness;
    hit_out[id.xy] = hit;
    if ((flags & 16u) != 0u) {
        color_out[id.xy] = float4(clean(color_in[id.xy].rgb), 1.0);
        uint did = drown(id.xy);
        if ((flags & 32u) != 0u && (did != 3u || known)) look(id.xy, did, known);
    }
}
