// Max Ray Tracing: the picture before Ray Reconstruction, steady over some frames, for what mirrors show of it (src/render/raw_seen.rs).
//
// Each frame draws its picture moved by a part of a pixel. A mirror that shows such a picture shakes with it. Here every place is taken where it is
// without that, and mixed with what was there before.
//
//   dxc -T cs_6_0 -E main -Fo seen_keep.dxil seen_keep.hlsl
cbuffer Set : register(b0) {
    uint2 extent;
    /// What lies at a place is drawn so many pixels beside it.
    float2 jitter;
    /// What makes pixels of how things moved.
    float2 moved;
    /// How bright the last picture counts in this one (0: there is none).
    float before;
    /// Near is the larger depth.
    uint inverted;
};
Texture2D<float4> picture : register(t0);
Texture2D<float4> movement : register(t1);
Texture2D<float4> depth : register(t2);
Texture2D<float4> last : register(t3);
RWTexture2D<float4> steady : register(u0);
SamplerState smooth : register(s0);

/// Over so many frames.
static const float MOST = 16.0;

float3 sound(float3 c) {
    // (What is no number is not above nought.)
    return float3(c.r > 0.0 ? min(c.r, 60000.0) : 0.0, c.g > 0.0 ? min(c.g, 60000.0) : 0.0, c.b > 0.0 ? min(c.b, 60000.0) : 0.0);
}

float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

/// Catmull-Rom of five even taps; the corners are left out.
float4 before_at(float2 at, float2 size) {
    float2 mid = floor(at - 0.5) + 0.5, f = at - mid;
    float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2, p0 = (mid - 1.0) / size, p3 = (mid + 2.0) / size, p12 = (mid + w2 / w12) / size;
    float4 sum = last.SampleLevel(smooth, p12, 0) * (w12.x * w12.y);
    sum += last.SampleLevel(smooth, float2(p12.x, p0.y), 0) * (w12.x * w0.y);
    sum += last.SampleLevel(smooth, float2(p0.x, p12.y), 0) * (w0.x * w12.y);
    sum += last.SampleLevel(smooth, float2(p3.x, p12.y), 0) * (w3.x * w12.y);
    sum += last.SampleLevel(smooth, float2(p12.x, p3.y), 0) * (w12.x * w3.y);
    return sum / (w12.x * w12.y + w12.x * w0.y + w0.x * w12.y + w3.x * w12.y + w12.x * w3.y);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= extent)) return;
    int2 edge = int2(extent) - 1;
    float2 place = id.xy + 0.5, drawn = place + jitter;
    int2 base = clamp(int2(floor(drawn)), 0, edge);

    float3 near[9];
    float weights[9];
    float bright = 0.0, nearest = inverted != 0u ? -1.0 : 2.0;
    int2 front = base;
    int i = 0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++, i++) {
            int2 at = clamp(base + int2(x, y), 0, edge);
            float2 off = float2(base + int2(x, y)) + 0.5 - drawn;
            near[i] = sound(picture[at].rgb);
            weights[i] = exp(-2.29 * dot(off, off));
            bright += luma(near[i]);
            float z = depth[at].x;
            if (inverted != 0u ? z > nearest : z < nearest) { nearest = z; front = at; }
        }
    }
    // One bright dot is not to outweigh all around it, however bright the scene is.
    float dim = 1.0 / max(bright / 9.0 * 4.0, 1e-6);
    float3 now = 0.0, mean = 0.0, square = 0.0;
    float weight = 0.0;
    for (i = 0; i < 9; i++) {
        float3 c = near[i] / (1.0 + luma(near[i]) * dim);
        now += c * weights[i];
        weight += weights[i];
        mean += c / 9.0;
        square += c * c / 9.0;
    }
    now /= weight;

    float frames = 0.0;
    float2 went = movement[front].xy * moved, from = place + went;
    // (Off the picture, or no number: there is nothing to go on with.)
    if (before > 0.0 && all(from > 0.0) && all(from < float2(extent))) {
        float4 then = before_at(from, float2(extent));
        float3 c = sound(then.rgb * before);
        c /= 1.0 + luma(c) * dim;
        // What cannot be there any more goes; where nothing moves there is more room for what a single frame happens to miss.
        float3 room = sqrt(max(square - mean * mean, 0.0)) * lerp(2.5, 1.25, saturate(length(went)));
        float3 kept = clamp(c, mean - room, mean + room);
        float gone = saturate(luma(abs(c - kept)) / max(luma(c), 1e-6));
        frames = clamp(then.a, 0.0, MOST - 1.0) * (1.0 - 0.75 * gone);
        now = lerp(kept, now, 1.0 / (frames + 1.0));
    }
    float3 c = max(now, 0.0);
    steady[id.xy] = float4(sound(c / max(1.0 - luma(c) * dim, 1e-3)), frames + 1.0);
}
