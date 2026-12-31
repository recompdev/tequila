// What the neural model sees of the engine's picture, and what becomes of its answer (src/render/neural.rs).
//
//   dxc -T cs_6_6 -E main -Fo neural.dxil neural.hlsl
//
// The model is shown an 8-bit, display-encoded picture at its working size: the "proxy". The encode pass makes it from the engine's picture: an
// ordinary one as it is (or smaller), an HDR10 one (PQ, BT.2020) brought to linear BT.709 relative to the paper white and pressed into [0, 1) by
// one hue-keeping scalar (x / sqrt(x^2 + 1) on the peak channel: midtones stay nearly as they are, the paper white lands at 0.71, nothing clips).
//
// The resolve pass lays the model's answer on the engine's picture at its own size, per channel, in linear light:
//
//     result = (original + K) * (given + K) / (shown + K) - K
//
// with `shown` what the model was shown and `given` what it gave (both enlarged where it worked smaller). Where the picture is what the model was
// shown, that is the model's own answer; where the picture is finer or brighter, the model's change is carried over as a ratio, which an 8-bit
// step of the proxy cannot blow up. Near black it is the change itself; in HDR10, less of it the nearer to black the picture is (`HELD`). From
// Darner's `neural.hlsl` (GPL-3.0-or-later).

cbuffer Params : register(b0) {
    uint g_mode;       // 0 encode, 1 resolve
    uint g_hdr;        // the picture is HDR10: PQ over BT.2020
    uint g_first;      // where this pass's four views begin
    uint g_same_size;  // the model works at the picture's size
    uint g_src_w;
    uint g_src_h;
    uint g_work_w;
    uint g_work_h;
    float g_white;     // HDR10: the nits that are 1.0 (paper white)
    float g_max_ratio; // HDR10: the most a pixel's light is raised
    float g_colour;    // resolve: how much of the model's change in colour counts, 0 to 1
    float g_lights;    // resolve: the least of a light's own brightness that stays, 0 to 1 (0: as the model has it)
};

static Texture2D<float4> g_src = ResourceDescriptorHeap[g_first];         // the engine's picture
static Texture2D<float4> g_proxy = ResourceDescriptorHeap[g_first + 1];   // resolve: what the model was shown
static Texture2D<float4> g_model = ResourceDescriptorHeap[g_first + 2];   // resolve: what the model gave
static RWTexture2D<float4> g_dst = ResourceDescriptorHeap[g_first + 3];   // encode: the proxy. resolve: the picture
SamplerState g_linear : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Where the resolve goes from a change (below) to a ratio (above), in
// linear light with white (SDR) or the paper white (HDR10) at 1.
static const float K = 0.05;

// HDR10: the light, with the paper white at 1, at which half of the model's
// change counts. The darkest step of the 8-bit proxy is 0.0003 of the paper
// white, which is nothing on an ordinary screen but some 45 steps of ten bits
// in PQ: as they are, the model's changes by one step would show black as a
// mottled grey and cut off what is darker than the step. Weighted by
// light / (light + HELD), black stays black, what is dark never reaches it,
// and from a hundredth of the paper white on the change is nearly whole.
static const float HELD = 0.002;

float3 finite_or_zero(float3 v) {
    return float3(isfinite(v.x) ? v.x : 0.0, isfinite(v.y) ? v.y : 0.0, isfinite(v.z) ? v.z : 0.0);
}

float3 srgb_to_linear(float3 v) {
    v = saturate(v);
    return lerp(v / 12.92, pow((v + 0.055) / 1.055, 2.4), step(0.04045, v));
}

float3 linear_to_srgb(float3 v) {
    v = saturate(v);
    return lerp(v * 12.92, 1.055 * pow(max(v, 1e-8), 1.0 / 2.4) - 0.055, step(0.0031308, v));
}

// SMPTE ST 2084.
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;

float3 pq_to_nits(float3 e) {
    float3 p = pow(saturate(e), 1.0 / PQ_M2);
    return 10000.0 * pow(max(p - PQ_C1, 0.0) / max(PQ_C2 - PQ_C3 * p, 1e-6), 1.0 / PQ_M1);
}

float3 nits_to_pq(float3 nits) {
    float3 y = pow(saturate(nits / 10000.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

float3 bt2020_to_bt709(float3 c) {
    return float3(
        dot(c, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(c, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(c, float3(-0.0181508, -0.1005789, 1.1187297)));
}

float3 bt709_to_bt2020(float3 c) {
    return float3(
        dot(c, float3(0.6274040, 0.3292820, 0.0433136)),
        dot(c, float3(0.0690970, 0.9195400, 0.0113612)),
        dot(c, float3(0.0163916, 0.0880132, 0.8955950)));
}

// The picture's value as linear light: SDR in [0, 1], HDR10 in BT.709
// with the paper white at 1 (below zero outside BT.709).
float3 decode(float3 c) {
    if (g_hdr != 0) {
        return finite_or_zero(bt2020_to_bt709(pq_to_nits(c)) / max(g_white, 1.0));
    }
    return srgb_to_linear(c);
}

// The inverse of `decode`, in what the picture stores.
float3 encode(float3 lin) {
    if (g_hdr != 0) {
        return nits_to_pq(max(bt709_to_bt2020(lin), 0.0) * max(g_white, 1.0));
    }
    return linear_to_srgb(lin);
}

// Linear light into the proxy's range: one scalar on the peak channel, so
// no hue moves and no channel clips.
float3 to_proxy(float3 lin) {
    lin = max(lin, 0.0);
    if (g_hdr == 0) {
        return saturate(lin);
    }
    float m = max(lin.r, max(lin.g, lin.b));
    return m > 1e-6 ? lin * rsqrt(m * m + 1.0) : lin;
}

// The model turns what is bright in a dark scene grey: lamps, signs, beacons. What is bright as shown (from `LIT_FROM` on, wholly from `LIT_FULL`)
// keeps `g_lights` of each of its colours: the result goes toward the picture as it was by the smallest share that is enough. What the model does
// not darken stays as it made it. The rule and its numbers are Coroq's (`nr/shader.hlsl`, GPL-3.0-or-later).
static const float LIT_FROM = 0.6;
static const float LIT_FULL = 0.9;

float3 keep_lights(float3 before, float3 result) {
    float3 seen = linear_to_srgb(to_proxy(before));
    float level = max(seen.r, max(seen.g, seen.b));
    float3 least = before * (g_lights * smoothstep(LIT_FROM, LIT_FULL, level));
    float3 part = select(result < least, (least - result) / max(before - result, 1e-6), 0.0);
    return lerp(result, before, max(part.r, max(part.g, part.b)));
}

float4 load_src(int2 at) {
    int2 q = clamp(at, int2(0, 0), int2((int)g_src_w - 1, (int)g_src_h - 1));
    return g_src.Load(int3(q, 0));
}

void encode_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    // At the same size the four taps below are all this pixel, and the mean
    // of four equal values is the value, to the bit.
    if (g_same_size != 0) {
        g_dst[tid] = float4(linear_to_srgb(to_proxy(decode(load_src(int2(tid)).rgb))), 1.0);
        return;
    }
    // Four taps across the pixel's footprint in the picture, averaged in
    // the proxy's linear light.
    float2 span = float2((float)g_src_w / (float)g_work_w, (float)g_src_h / (float)g_work_h);
    float2 centre = (float2(tid) + 0.5) * span;
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 offset = float2((i & 1) != 0 ? 0.25 : -0.25, (i & 2) != 0 ? 0.25 : -0.25) * span;
        int2 at = int2(floor(centre + offset));
        sum += to_proxy(decode(load_src(at).rgb));
    }
    g_dst[tid] = float4(linear_to_srgb(sum * 0.25), 1.0);
}

// Darner 91a50d0 (GPL-3.0-or-later).
// `now`'s light in the colours of `was`: what the model changed in colour is left out.
float3 in_old_colours(float3 was, float3 now) {
    float light = max(dot(now, LUMA), 0.0);
    // (By the ratio of the light; near black, where that says little, by the difference.)
    static const float FLOOR = 0.002;
    float3 c = max((was + FLOOR) * (light + FLOOR) / (dot(was, LUMA) + FLOOR) - FLOOR, 0.0);
    float most = max(c.r, max(c.g, c.b));
    if (g_hdr == 0 && most > 1.0 && light < 1.0) {
        // More than the screen has of one colour: paler, not darker.
        c = light + (c - light) * (1.0 - light) / (most - light);
    }
    return c;
}

void resolve_pass(uint2 tid) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) {
        return;
    }
    float4 source = g_src.Load(int3(tid, 0));
    float3 original = decode(source.rgb);
    float3 shown;
    float3 given;
    if (g_same_size != 0) {
        shown = g_proxy.Load(int3(tid, 0)).rgb;
        given = g_model.Load(int3(tid, 0)).rgb;
    } else {
        float2 uv = (float2(tid) + 0.5) / float2(g_src_w, g_src_h);
        shown = g_proxy.SampleLevel(g_linear, uv, 0).rgb;
        given = g_model.SampleLevel(g_linear, uv, 0).rgb;
    }
    float3 before = max(original, 0.0);
    // (Written so that no change leaves the picture exactly, near black too.)
    float3 was_shown = srgb_to_linear(shown);
    float3 change = (before + K) * (srgb_to_linear(given) - was_shown) / (was_shown + K);
    if (g_hdr != 0) {
        // (By the brightest channel, so that all three are held alike.)
        float light = max(before.r, max(before.g, before.b));
        change *= light / (light + HELD);
    }
    float3 result = before + change;
    if (g_hdr != 0) {
        // Brightening is held to `g_max_ratio` of the pixel's light (plus
        // a floor): a highlight in a part the model brightened as a whole.
        float was = dot(before, LUMA);
        float now = dot(max(result, 0.0), LUMA);
        float most = was * g_max_ratio + 0.02;
        if (now > most) {
            result *= most / now;
        }
    }
    if (g_colour < 1.0) {
        result = lerp(in_old_colours(before, result), result, g_colour);
    }
    if (g_lights > 0.0) {
        result = keep_lights(before, result);
    }
    // Colour outside BT.709, which the proxy cannot hold, is kept as it was.
    result += min(original, 0.0);
    // (What the way there and back loses near black, some steps of ten bits in PQ, is not the model's change.)
    float3 lost = source.rgb - encode(original);
    g_dst[tid] = float4(encode(finite_or_zero(result)) + lost, source.a);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (g_mode == 0) {
        encode_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
