// What DLSS wants to know of a picture to take the noise out of its rays, made of the engine's own targets (src/render/rr.rs).
// From Tequila's crates/larp-gpu/src/rr/convert.rs and rrdecode.rs, parts of them after larp-more-better v0.6.3 and NEAT v0.2.0 (GPL-3.0-or-later).
//
// Build: dxc -T cs_6_0 -E main -Fo guides.dxil guides.hlsl
//
// EnvBRDFApprox2 is the one NVIDIA's guide for it gives (after Ray Tracing Gems, chapter 32).
// Surface capture, signed distances and virtual-image motion adapted from VK v0.9.2 (GPL-3.0-or-later).
#define KEEP_WATER (1u << 13)
#define WATER (1u << 14)
#define KEEP_RAYS (1u << 15)
#define SCENE_RAYS (1u << 16)
#define WATER_RAYS (1u << 17)
#define MOTION (1u << 18)
#define OBJECTS (1u << 19)
#define WATER_HIT (1u << 20)
#define MISS 65504.0
#define LARP_SKY_HIT 64.0
#define LARP_ROUGH_CUTOFF 0.48
#define LARP_FADE_START 0.36
// Between these the engine itself goes from tracing every pixel to tracing none (its High quality; see TRACED_REACH in rr.rs).
#define LARP_TRACED_CUTOFF 0.75
#define LARP_TRACED_START 0.5
#define LARP_MIN_HIT 0.12
#define LARP_DEPTH_EDGE 0.04
#define LARP_DEPTH_EDGE_MIN 0.08
#define SKIP_HIT (1u << 6)
#define ROUGH_IN_NORMAL (1u << 7)
#define FIREFLY_BIAS_FIX (1u << 8)
#define TRACED_REACH (1u << 9)
#define RAW_RAYS (1u << 11)
#define UNTRACED (1u << 12)

// How rough a surface may be to have its distance whole (x), and at all (y). Set at the start of `main`.
static float2 larp_reach = float2(LARP_FADE_START, LARP_ROUGH_CUTOFF);

float larp_valid(float value, float fallback)
{
    return isfinite(value) && value >= 0.0 ? value : fallback;
}

float3 larp_valid3(float3 v)
{
    return float3(larp_valid(v.x, 0.0), larp_valid(v.y, 0.0), larp_valid(v.z, 0.0));
}

float larp_linear_depth(float d, bool inverted, float near_plane, float far_plane)
{
    float rz = inverted ? d : 1.0 - d;
    if (!(rz > 1e-6) || !isfinite(rz))
        return 0.0;
    return (near_plane * far_plane) / (near_plane + rz * (far_plane - near_plane));
}

// The hit distance at `id` of a `size` scene of roughness `rough` (see `crate::rrdecode`).
float larp_hit_distance(Texture2D<float> hit_tex, Texture2D<float> depth_tex, uint2 id, uint2 size, uint2 hit_size,
    float rough, bool has_hit, bool has_depth, bool inverted, float near_plane, float far_plane)
{
    float hit = LARP_SKY_HIT;
    if (!has_hit || !(rough < larp_reach.y) || hit_size.x == 0u || hit_size.y == 0u)
        return hit;
    int2 hit_max = int2(int(hit_size.x) - 1, int(hit_size.y) - 1);
    int2 full_max = int2(int(size.x) - 1, int(size.y) - 1);
    float2 uv = (float2(id) + 0.5) / float2(size);
    int2 hc = clamp(int2(floor(uv * float2(hit_size))), int2(0, 0), hit_max);
    float zc = has_depth ? larp_linear_depth(depth_tex[id], inverted, near_plane, far_plane) : 0.0;
    float eps = zc > 0.0 ? max(zc * LARP_DEPTH_EDGE, LARP_DEPTH_EDGE_MIN) : 1e9;
    // The scene's texel over one of the snapshot goes by column and by row: ten divisions, not one for each tap.
    int2 over[5];
    [unroll] for (int n = 0; n < 5; ++n)
        over[n] = clamp(int2(((2u * uint2(clamp(hc + n - 2, int2(0, 0), hit_max)) + 1u) * size - 1u) / (2u * hit_size)), int2(0, 0), full_max);
    float inv_sum = 0.0;
    float w_sum = 0.0;
    [unroll] for (int dy = -2; dy <= 2; ++dy)
    {
        [unroll] for (int dx = -2; dx <= 2; ++dx)
        {
            int2 q = clamp(hc + int2(dx, dy), int2(0, 0), hit_max);
            float raw = hit_tex.Load(int3(q, 0));
            float d = abs(raw);
            if (!isfinite(raw) || d <= 0.001)
                continue;
            float w = (dx == 0 && dy == 0) ? 3.0 : 1.0 / (1.0 + 0.5 * float(dx * dx + dy * dy));
            if (has_depth && zc > 0.0 && (dx != 0 || dy != 0))
            {
                int2 dq = int2(over[dx + 2].x, over[dy + 2].y);
                float zq = larp_linear_depth(depth_tex.Load(int3(dq, 0)), inverted, near_plane, far_plane);
                if (zq <= 0.0 || abs(zq - zc) > eps)
                    continue;
            }
            inv_sum += w / clamp(d, LARP_MIN_HIT, LARP_SKY_HIT);
            w_sum += w;
        }
    }
    if (inv_sum > 0.0)
        hit = lerp(LARP_SKY_HIT, clamp(w_sum / inv_sum, LARP_MIN_HIT, LARP_SKY_HIT),
            saturate((larp_reach.y - rough) / (larp_reach.y - larp_reach.x)));
    return hit;
}

// `larp_hit_distance` of a scene with two texels to one of the snapshot each way (keep the two alike).
// The texels it reads around the pixels of an 8x8 group are 8x8 in all: each thread reads one for the group.
// MOTION keeps its own texels in the same memory: no dispatch does both. A group's memory counts against how many groups
// run at once even in modes that never touch it. An RTX 4080 slows down from 2 KB on, and this is 1732 bytes.
groupshared uint2 tile[144]; // larp_tap: the hit distance (0: does not count) and the linear depth there. MOTION: load_motion
groupshared float tile_z[144];
groupshared uint larp_glossy; // whether a pixel of the group takes them

float2 larp_tap(Texture2D<float> hit_tex, Texture2D<float> depth_tex, int2 q, uint2 hit_size,
    bool has_depth, bool inverted, float near_plane, float far_plane)
{
    q = clamp(q, int2(0, 0), int2(int(hit_size.x) - 1, int(hit_size.y) - 1));
    float raw = hit_tex.Load(int3(q, 0));
    float d = abs(raw);
    float z = 0.0;
    [branch] if (has_depth)
        z = larp_linear_depth(depth_tex.Load(int3(2 * q, 0)), inverted, near_plane, far_plane);
    return float2(!isfinite(raw) || d <= 0.001 ? 0.0 : d, z);
}

// The hit distance of the pixel at `at` in its group, `zc` its linear depth.
float larp_hit_shared(uint2 at, float zc, float rough, bool has_depth)
{
    float hit = LARP_SKY_HIT;
    if (!(rough < larp_reach.y))
        return hit;
    int2 hc = int2(at / 2u) + 2;
    bool edges = has_depth && zc > 0.0;
    float eps = zc > 0.0 ? max(zc * LARP_DEPTH_EDGE, LARP_DEPTH_EDGE_MIN) : 1e9;
    float inv_sum = 0.0;
    float w_sum = 0.0;
    [unroll] for (int dy = -2; dy <= 2; ++dy)
    {
        [unroll] for (int dx = -2; dx <= 2; ++dx)
        {
            float2 tap = asfloat(tile[(hc.y + dy) * 8 + hc.x + dx]);
            bool centre = dx == 0 && dy == 0;
            float w = centre ? 3.0 : 1.0 / (1.0 + 0.5 * float(dx * dx + dy * dy));
            bool other = !centre && edges && (tap.y <= 0.0 || abs(tap.y - zc) > eps);
            w = tap.x == 0.0 || other ? 0.0 : w;
            inv_sum += w / clamp(tap.x, LARP_MIN_HIT, LARP_SKY_HIT);
            w_sum += w;
        }
    }
    if (inv_sum > 0.0)
        hit = lerp(LARP_SKY_HIT, clamp(w_sum / inv_sum, LARP_MIN_HIT, LARP_SKY_HIT),
            saturate((larp_reach.y - rough) / (larp_reach.y - larp_reach.x)));
    return hit;
}

cbuffer Constants : register(b0) {
    uint width;
    uint height;
    float nov;
    uint camera;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    // bit 0: how far mirrored light went is bound; 1: the mask is made; 2: depth; 3: depth inverted; 4: the engine's mask; 5: its mask of what is
    // seen through; 6: raw rays supply the distance; 7: t1 and t2 are identical; 8: protect rough reflections; 9: distances reach as far as
    // the engine traces; 10: half-size hit input; 11: the picture has raw rays; 12: fill untraced raw hits here
    uint flags;
    uint hit_width;
    uint hit_height;
    float near_plane;
    float far_plane;
    uint stamp;
    uint turn;
    float2 pixel_scale;
    float2 old_lens;
    float2 depth_ab;
    float4 old_right;
    float4 old_up;
    float4 old_back;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> rough_in : register(t2);
Texture2D<float4> specular_in : register(t3);
// The active region of the reflections' hit distance (src/render/rr_hit.rs), signed metres in red.
Texture2D<float> hit_in : register(t4);
Texture2D<float4> color_in : register(t5);
Texture2D<float> depth_in : register(t6);
Texture2D<float> reactive_in : register(t7);
Texture2D<float> transparency_in : register(t8);
Texture2D<float4> water_in : register(t9);
Texture2D<float> water_depth_in : register(t10);
Texture2D<float> water_hit_in : register(t11);
Texture2D<float4> scene_grid : register(t12);
Texture2D<float4> water_grid : register(t13);
// t14 is the title's frame constants during capture and its three hit
// words per pixel during object motion. t15 is the compact displacement table.
ByteAddressBuffer frame_in : register(t14);
ByteAddressBuffer instance_pairs : register(t15);
// Auxiliary dispatches reuse u0 for the surface, ray grid or specular motion, and u3 for depth or signed metres.
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);
RWTexture2D<unorm float> reactive_out : register(u4);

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

// N.V at `pixel`, from the camera if there is one.
float view_angle(uint2 pixel, float3 n) {
    float n_dot_v = nov;
    if (camera != 0) {
        float2 ndc = float2(((float)pixel.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)pixel.y + 0.5) / height * 2.0);
        float3 ray = normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
        n_dot_v = dot(n, -ray);
    }
    return n_dot_v;
}

void write_bias(uint2 pixel, float roughness) {
    float bias;
    if ((flags & 16u) != 0u) {
        bias = saturate(larp_valid(reactive_in[pixel], 0.0));
    } else {
        float3 c = color_in[pixel].rgb;
        float3 safe = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
        float luma = dot(safe, float3(0.2126, 0.7152, 0.0722));
        bias = saturate((luma - 4.0) / 12.0) * 0.85;
        // A bright single ray is weak evidence of a changing pixel. Fade
        // out that guess towards rough surfaces. Sky has no surface.
        if ((flags & FIREFLY_BIAS_FIX) != 0u && roughness <= 1.0) {
            // With raw rays a smooth surface is as noisy: a spark that forgets the
            // frames before it glimmers, on paint more than anywhere.
            bias *= (flags & RAW_RAYS) != 0u ? 0.0 : 1.0 - smoothstep(0.0, LARP_ROUGH_CUTOFF, roughness);
        }
    }
    // Real particle, glass and reactive weights always take precedence.
    if ((flags & 32u) != 0u) {
        bias = max(bias, saturate(larp_valid(transparency_in[pixel], 0.0)));
    }
    reactive_out[pixel] = bias;
}

// Preserve only the active corner. The title writes its size on the GPU.
void capture(uint2 p) {
    if ((flags & KEEP_WATER) != 0u) {
        float4 water = water_in[p];
        uint bits = uint(round(saturate(water.a) * 255.0)) & 63u;
        albedo_out[p] = float4(water.rgb, float(bits | (turn << 6)) / 255.0);
        hit_out[p] = water_depth_in[p];
        return;
    }
    float2 traced = asfloat(frame_in.Load2(0));
    uint2 extent = uint2(width, height);
    uint2 grid = uint2(round(clamp(traced, 0.0, 16384.0)));
    bool valid = all(isfinite(traced)) && all(grid > 0u) && all(grid <= uint2(hit_width, hit_height))
        && (all(grid == extent) || all(grid == extent / 2) || all(grid == (extent + 1) / 2));
    if (all(p == 0u)) albedo_out[p] = float4(valid ? grid : uint2(0, 0), stamp, 0);
    if (valid && all(p < grid)) {
        float d = hit_in[p];
        hit_out[p] = !isfinite(d) ? 0.0 : (d < 0.0 ? MISS : min(d, MISS));
    }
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
    return (bits >> 6) == turn && any(texel.rgb) && texel.a > 0.0
        && depth > 0.0 && depth <= 1.0 && behind >= 0.0 && depth >= behind * 0.999;
}

float surface_z(uint2 p, out bool wet) {
    float d = depth_in[p];
    wet = false;
    [branch] if ((flags & WATER) != 0u) {
        float4 texel;
        float w;
        wet = water_at(p, d, texel, w);
        if (wet) d = w;
    }
    return d > 0.0 && d <= 1.0 ? depth_ab.y / (d + depth_ab.x) : 0.0;
}

// MOTION reads the completed normal and hit guides through t1 and t4, and title vectors through t0.
bool project(float3 ray, float k, float2 ndc, out float2 pixels) {
    float4 v = float4(ray, k);
    float3 prev = float3(dot(old_right, v), dot(old_up, v), dot(old_back, v));
    pixels = 0.0;
    if (!(prev.z < -0.0001)) return false;
    pixels = (prev.xy * old_lens / -prev.z - ndc) * float2(0.5, -0.5) * float2(width, height);
    return all(isfinite(pixels));
}

// One 12x12 tile supplies all 64 overlapping 5x5 footprints. Negative Z marks water.
// Out-of-range Texture2D loads return zero, including the halo of a partial group.
// Normals and distances come from FP16 textures, so packing them as such again loses nothing.
float4 load_motion(uint2 group, uint i, out float2 tap) {
    uint2 q = group * 8 + uint2(i % 12, i / 12) - 2;
    float4 nr = normals_in[q];
    float d = hit_in[q];
    float z = 0.0;
    [branch] if (d > 0.0 && isfinite(d) && nr.a < 0.65 && dot(nr.xyz, nr.xyz) >= 0.5) {
        bool wet;
        z = surface_z(q, wet);
        z = z > 0.0 && isfinite(z) ? (wet ? -z : z) : 0.0;
    }
    tile[i] = f32tof16(nr.xy) | f32tof16(float2(nr.z, d)) << 16;
    tile_z[i] = z;
    tap = float2(z, d);
    return nr;
}

// Where the `i`th of the 80 texels around the group's own 64 is in the tile: two rows, two columns at either side, two rows.
uint2 halo_xy(uint i) {
    if (i < 24u) return uint2(i < 12u ? i : i - 12u, i < 12u ? 0u : 1u);
    if (i >= 56u) {
        uint j = i - 56u;
        return uint2(j < 12u ? j : j - 12u, j < 12u ? 10u : 11u);
    }
    i -= 24u;
    return uint2((i & 3u) + (i & 2u) * 4u, 2u + (i >> 2u));
}

uint halo(uint i) {
    uint2 xy = halo_xy(i);
    return xy.y * 12u + xy.x;
}

// Opaque near-TLAS hits only. Water has a separate trace, and a neighbour's
// repaired distance cannot supply a missing hit index. Adapted from Darner's
// rr_motion.hlsl (PengVIn, GPL-3.0-or-later).
float3 object_motion(uint2 p, float3 ray, float z, float d, float3 normal) {
    uint2 hit = frame_in.Load2(12 * (p.y * width + p.x) + 4);
    uint instance = hit.x >> 17;
    if ((hit.y & 0xa0000000) != 0x80000000 || instance >= instance_pairs.Load(0)) return 0;
    uint offset = 16 + 48 * instance;
    float4 x = asfloat(instance_pairs.Load4(offset));
    float4 y = asfloat(instance_pairs.Load4(offset + 16));
    float4 w = asfloat(instance_pairs.Load4(offset + 32));
    [branch] if (!any(x) && !any(y) && !any(w)) return 0;
    normal = normalize(normal);
    float3x3 to_view = float3x3(right, up, back);
    float3 direction = mul(ray, to_view);
    if (dot(direction, normal) >= 0.0) return 0;
    float4 position = float4(direction * z + reflect(normalize(direction), normal) * d, 1);
    float3 shift = float3(dot(x, position), dot(y, position), dot(w, position));
    float reach = length(shift);
    if (!(reach > 1e-4 * (1.0 + length(position.xyz)) && reach <= 4.0)) return 0;
    return mul(to_view, reflect(shift, normal));
}

struct Mirror {
    float2 surface; // the title's vector
    float2 ndc;
    float3 ray;
    float fallback;
};

// Whether the pixel gets motion of its own. If not, `surface` is the answer.
bool mirrors(uint2 p, float2 surface, float4 nr, float z, out Mirror m) {
    m = (Mirror)0;
    if (!all(isfinite(surface)) || any(abs(surface) > MISS)) return false;
    m.surface = surface;
    bool wet = z < 0.0;
    z = abs(z);
    if (z == 0.0 || (flags & (wet ? WATER_RAYS : SCENE_RAYS)) == 0u) return false;
    m.ndc = (float2(p) + 0.5) / float2(width, height) * float2(2, -2) + float2(-1, 1);
    m.ray = float3(m.ndc / float2(scale_x, scale_y), -1.0);
    m.fallback = saturate((nr.a - 0.45) / 0.20);
    // A moving reflector or glass needs the title vector. On water that vector describes the ground.
    if (!wet) {
        float2 rigid;
        if (transparency_in[p] > 0.1 || !project(m.ray, rcp(z), m.ndc, rigid)) return false;
        m.fallback = max(m.fallback, smoothstep(0.75, 1.25, length(rigid - surface * pixel_scale)));
        if (m.fallback >= 1.0) return false;
    }
    return true;
}

float2 reflected(uint2 p, uint2 at, float4 nr, float2 tap, Mirror m) {
    int center = (at.y + 2) * 12 + at.x + 2;
    float2 surface = m.surface;
    float2 ndc = m.ndc;
    float3 ray = m.ray;
    float z = abs(tap.x);
    float d = tap.y;
    bool wet = tap.x < 0.0;
    // Average inverse virtual depth only over the same surface. Sky translates by zero.
    float inv_length = rsqrt(dot(ray, ray));
    float sum = d >= MISS ? 0.0 : rcp(z + d * inv_length);
    float count = 1.0;
    [unroll] for (int y = -2; y <= 2; ++y) {
        [unroll] for (int x = -2; x <= 2; ++x) {
            if (x == 0 && y == 0) continue;
            int i = center + y * 12 + x;
            [branch] if (abs(tile_z[i] - tap.x) <= 0.02 * z) {
                uint2 other = tile[i];
                if (dot(nr.xyz, float3(f16tof32(other), f16tof32(other.x >> 16))) >= 0.95) {
                    float other_d = f16tof32(other.y >> 16);
                    sum += other_d >= MISS ? 0.0 : rcp(z + other_d * inv_length);
                    count += 1.0;
                }
            }
        }
    }
    float2 pixels;
    float k = sum / count;
    [branch] if (!wet && (flags & OBJECTS) != 0u && d < MISS) {
        ray += k * object_motion(p, ray, z, d, nr.xyz);
    }
    if (!project(ray, k, ndc, pixels)) return surface;
    float2 mv = pixels / pixel_scale;
    return all(isfinite(mv)) && all(abs(mv) <= MISS) ? lerp(mv, surface, m.fallback) : surface;
}

// Return linear roughness for the hit filter and bias mask. Sky returns 2.
float convert(uint3 id, float4 scene_info, float4 water_info, out bool wet) {
    wet = false;
    [branch] if ((flags & WATER) != 0u) {
        float4 water;
        float depth;
        if (water_at(id.xy, depth_in[id.xy], water, depth)) {
            float3 n = normalize(oct24(water.rgb));
            float angle = saturate(view_angle(id.xy, n));
            albedo_out[id.xy] = float4(0, 0, 0, 1);
            specular_out[id.xy] = float4(EnvBRDFApprox2(0.02, water.a * water.a, angle), 1);
            normals_out[id.xy] = float4(n, water.a);
            float hit = 0.0;
            if ((flags & WATER_RAYS) != 0u) hit = resolved(water_hit_in, water_info, id.xy);
            hit_out[id.xy] = hit;
            wet = true;
            return water.a;
        }
    }
    float4 normal_texel = normals_in[id.xy];
    float4 albedo_texel = albedo_in[id.xy];
    float3 albedo = albedo_texel.rgb;
    float3 specular = specular_in[id.xy].rgb;
    float rough_texel = normal_texel.r;
    if ((flags & ROUGH_IN_NORMAL) == 0u)
        rough_texel = rough_in[id.xy].r;
    // Wave 12B (adapted from NEAT v0.2.0, clemthohere/NEAT-Xbox-compatibility-layer,
    // GPL-3.0-or-later, `0b50429`): an OCT24 normal lives in .gba, so a written texel can have
    // .rgb all zero (its normal's low bytes) and only .a set: the whole texel decides.
    if (!any(normal_texel) && !any(albedo) && !any(specular)) {
        // No surface (the sky, a cleared texel): neutral albedo, no specular or
        // normal guide, and the sky's steady hit distance unless raw rays supply it.
        albedo_out[id.xy] = float4(0.5, 0.5, 0.5, 1.0);
        specular_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        normals_out[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        if ((flags & SKIP_HIT) == 0u)
            hit_out[id.xy] = (flags & SCENE_RAYS) != 0u ? MISS : LARP_SKY_HIT;
        return 2.0;
    }
    albedo = larp_valid3(albedo);
    specular = larp_valid3(specular);
    bool normal_ok = all(isfinite(normal_texel)) && !any(normal_texel < 0.0);
    float3 n = oct24(normal_texel.gba);
    float length_squared = dot(n, n);
    n = normal_ok && length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    float roughness = saturate(rough_texel);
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
    albedo_out[id.xy] = float4(saturate(albedo), 1.0);
    specular_out[id.xy] = float4(saturate(larp_valid3(specular)), 1.0);
    normals_out[id.xy] = float4(n, roughness);
    [branch] if ((flags & SCENE_RAYS) != 0u)
        hit_out[id.xy] = resolved(hit_in, scene_info, id.xy);
    return roughness;
}

float larp_hit_full_shared(uint2 at, float rough, bool has_depth)
{
    float hit = LARP_SKY_HIT;
    if (!(rough < larp_reach.y))
        return hit;
    int2 hc = int2(at) + 2;
    float zc = has_depth ? asfloat(tile[hc.y * 12 + hc.x]).y : 0.0;
    bool edges = has_depth && zc > 0.0;
    float eps = zc > 0.0 ? max(zc * LARP_DEPTH_EDGE, LARP_DEPTH_EDGE_MIN) : 1e9;
    float inv_sum = 0.0;
    float w_sum = 0.0;
    [unroll] for (int dy = -2; dy <= 2; ++dy)
    {
        [unroll] for (int dx = -2; dx <= 2; ++dx)
        {
            float2 tap = asfloat(tile[(hc.y + dy) * 12 + hc.x + dx]);
            bool centre = dx == 0 && dy == 0;
            float w = centre ? 3.0 : 1.0 / (1.0 + 0.5 * float(dx * dx + dy * dy));
            bool other = !centre && edges && (tap.y <= 0.0 || abs(tap.y - zc) > eps);
            w = tap.x == 0.0 || other ? 0.0 : w;
            inv_sum += w / clamp(tap.x, LARP_MIN_HIT, LARP_SKY_HIT);
            w_sum += w;
        }
    }
    if (inv_sum > 0.0)
        hit = lerp(LARP_SKY_HIT, clamp(w_sum / inv_sum, LARP_MIN_HIT, LARP_SKY_HIT),
            saturate((larp_reach.y - rough) / (larp_reach.y - larp_reach.x)));
    return hit;
}

// `convert` with the group's reads of the hit distance in place of each pixel's own, where bit 10 of `flags` says that
// two texels each way lie over one of the snapshot, or full-size hit distance using the same 12x12 tile.
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint3 at : SV_GroupThreadID, uint index : SV_GroupIndex) {
    [branch] if ((flags & MOTION) != 0u) {
        // The group's own texels first. Sky, matte and moving surfaces keep the title's vector:
        // a group of nothing else does not read the 80 texels around it.
        if (index == 0u) larp_glossy = 0u;
        bool inside = id.x < width && id.y < height;
        float2 surface_mv = inside ? albedo_in[id.xy].xy : 0.0;
        float2 tap;
        float4 nr = load_motion(group.xy, (at.y + 2) * 12 + at.x + 2, tap);
        Mirror m;
        bool own = mirrors(id.xy, surface_mv, nr, tap.x, m) && inside;
        GroupMemoryBarrierWithGroupSync();
        if (WaveActiveAnyTrue(own) && WaveIsFirstLane()) InterlockedOr(larp_glossy, 1u);
        GroupMemoryBarrierWithGroupSync();
        [branch] if (larp_glossy == 0u) {
            if (inside) albedo_out[id.xy] = float4(m.surface, 0, 0);
            return;
        }
        float2 unused;
        load_motion(group.xy, halo(index), unused);
        if (index < 16u) load_motion(group.xy, halo(index + 64u), unused);
        GroupMemoryBarrierWithGroupSync();
        float2 motion = m.surface;
        [branch] if (own) motion = reflected(id.xy, at.xy, nr, tap, m);
        if (inside) albedo_out[id.xy] = float4(motion, 0, 0);
        return;
    }
    // Behind raw_distance.hlsl, which knows only the rays of solid things and has written those of the ground below.
    [branch] if ((flags & WATER_HIT) != 0u) {
        float4 water;
        float depth;
        if (id.x < width && id.y < height && water_at(id.xy, depth_in[id.xy], water, depth))
            hit_out[id.xy] = (flags & WATER_RAYS) != 0u ? resolved(water_hit_in, water_grid[uint2(0,0)], id.xy) : 0.0;
        return;
    }
    [branch] if ((flags & (KEEP_WATER | KEEP_RAYS)) != 0u) {
        if (id.x < width && id.y < height) capture(id.xy);
        return;
    }
    if ((flags & TRACED_REACH) != 0u)
        larp_reach = float2(LARP_TRACED_START, LARP_TRACED_CUTOFF);
    // Uniform across the dispatch: read ray-grid headers once per wave instead of per lane.
    float4 scene_info = 0.0;
    float4 water_info = 0.0;
    if ((flags & SCENE_RAYS) != 0u)
        scene_info = WaveReadLaneFirst(scene_grid[uint2(0, 0)]);
    if ((flags & (WATER | WATER_RAYS)) == (WATER | WATER_RAYS))
        water_info = WaveReadLaneFirst(water_grid[uint2(0, 0)]);
    float rough = 2.0;
    if (id.x < width && id.y < height) {
        bool wet;
        rough = convert(id, scene_info, water_info, wet);
        if ((flags & 2u) != 0u)
            write_bias(id.xy, rough);
        if (wet) rough = 2.0;
    }
    // Uniform across the dispatch, including every lane of partial groups.
    [branch] if ((flags & (SKIP_HIT | SCENE_RAYS)) != 0u) {
        // raw_distance.hlsl with traced == 0 tests the stored normal's length.
        // convert writes zero only for sky (rough == 2), a unit vector otherwise.
        if ((flags & UNTRACED) != 0u && id.x < width && id.y < height)
            hit_out[id.xy] = rough > 1.0 ? 65504.0 : 0.0;
        return;
    }
    bool has_depth = (flags & 4u) != 0u;
    bool inverted = (flags & 8u) != 0u;
    float hit = LARP_SKY_HIT;
    [branch] if ((flags & 1024u) != 0u) {
        if (index == 0u) {
            larp_glossy = 0u;
        }
        GroupMemoryBarrierWithGroupSync();
        if (WaveActiveAnyTrue(rough < larp_reach.y) && WaveIsFirstLane()) {
            InterlockedOr(larp_glossy, 1u);
        }
        GroupMemoryBarrierWithGroupSync();
        [branch] if (larp_glossy != 0u) {
            tile[index] = asuint(larp_tap(hit_in, depth_in, int2(group.xy * 4u + at.xy) - 2, uint2(hit_width, hit_height),
                has_depth, inverted, near_plane, far_plane));
            GroupMemoryBarrierWithGroupSync();
            float zc = 0.0;
            [branch] if (has_depth && rough < larp_reach.y) {
                zc = larp_linear_depth(depth_in[id.xy], inverted, near_plane, far_plane);
            }
            hit = larp_hit_shared(at.xy, zc, rough, has_depth);
        }
    } else if ((flags & 1u) != 0u && hit_width == width && hit_height == height && width > 0u && height > 0u) {
        if (index == 0u) {
            larp_glossy = 0u;
        }
        GroupMemoryBarrierWithGroupSync();
        if (WaveActiveAnyTrue(rough < larp_reach.y) && WaveIsFirstLane()) {
            InterlockedOr(larp_glossy, 1u);
        }
        GroupMemoryBarrierWithGroupSync();
        [branch] if (larp_glossy != 0u) {
            int2 full_max = int2(int(width) - 1, int(height) - 1);
            int2 tile_base = int2(group.xy * 8u) - 2;
            uint2 h0 = halo_xy(index);
            int2 q0 = clamp(int2(id.xy), int2(0, 0), full_max);
            int2 q1 = clamp(tile_base + int2(h0), int2(0, 0), full_max);
            float raw0 = hit_in.Load(int3(q0, 0));
            float raw1 = hit_in.Load(int3(q1, 0));
            float dz0 = 0.0, dz1 = 0.0;
            if (has_depth) {
                dz0 = depth_in.Load(int3(q0, 0));
                dz1 = depth_in.Load(int3(q1, 0));
            }
            float raw2 = 0.0, dz2 = 0.0;
            uint2 h2 = uint2(0u, 0u);
            if (index < 16u) {
                h2 = halo_xy(index + 64u);
                int2 q2 = clamp(tile_base + int2(h2), int2(0, 0), full_max);
                raw2 = hit_in.Load(int3(q2, 0));
                if (has_depth) dz2 = depth_in.Load(int3(q2, 0));
            }
            float d0 = abs(raw0);
            float z0 = has_depth ? larp_linear_depth(dz0, inverted, near_plane, far_plane) : 0.0;
            tile[(at.y + 2u) * 12u + at.x + 2u] = asuint(float2(!isfinite(raw0) || d0 <= 0.001 ? 0.0 : d0, z0));
            float d1 = abs(raw1);
            float z1 = has_depth ? larp_linear_depth(dz1, inverted, near_plane, far_plane) : 0.0;
            tile[h0.y * 12u + h0.x] = asuint(float2(!isfinite(raw1) || d1 <= 0.001 ? 0.0 : d1, z1));
            if (index < 16u) {
                float d2 = abs(raw2);
                float z2 = has_depth ? larp_linear_depth(dz2, inverted, near_plane, far_plane) : 0.0;
                tile[h2.y * 12u + h2.x] = asuint(float2(!isfinite(raw2) || d2 <= 0.001 ? 0.0 : d2, z2));
            }
            GroupMemoryBarrierWithGroupSync();
            hit = larp_hit_full_shared(at.xy, rough, has_depth);
        }
    } else {
        hit = larp_hit_distance(hit_in, depth_in, id.xy, uint2(width, height), uint2(hit_width, hit_height),
            rough, (flags & 1u) != 0u, has_depth, inverted, near_plane, far_plane);
    }
    if (rough <= 1.0) {
        hit_out[id.xy] = hit;
    }
}
