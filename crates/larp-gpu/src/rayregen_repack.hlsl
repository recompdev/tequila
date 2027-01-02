// GPL-3.0-or-later. Packs AMD FSR Ray Regeneration denoised indirect specular
// radiance back into the title's RGB9E5-style uint32 reflection outputs.
// Matches pack_title_rgb9e5 in rrraw/energy.rs (from larp-more-better v0.8.1).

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

#define RS "RootConstants(num32BitConstants=8, b0), SRV(t4), SRV(t5), DescriptorTable(SRV(t0, numDescriptors=4), UAV(u0, numDescriptors=2))"
cbuffer RepackSet : register(b0) {
    uint width;
    uint height;
    uint flags;
    uint denoise_w;
    uint denoise_h;
    float proj_a;
    float proj_b;
    float sky_depth;
};

Texture2D<float4> denoised : register(t0);
Texture2D<uint> rays : register(t1);
Texture2D<float> half_depth : register(t2);
Texture2D<float> full_depth : register(t3);
ByteAddressBuffer gate : register(t4);
ByteAddressBuffer frame_buf : register(t5);
RWTexture2D<uint> lit : register(u0);
RWTexture2D<uint> second_lit : register(u1);

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if ((flags & 2u) != 0u && gate.Load(0u) == 0u) {
        return;
    }
    if (id.x >= width || id.y >= height) {
        return;
    }
    float3 rgb;
    if ((flags & 4u) == 0u) {
        rgb = denoised[id.xy].rgb;
        rgb = all(isfinite(rgb)) ? max(rgb, 0.0) : float3(0.0, 0.0, 0.0);
    } else {
        bool depth_inv = (flags & 8u) != 0u;
        float df = full_depth[id.xy];
        bool full_sky = !isfinite(df) || (depth_inv ? (df <= 1e-7) : (df >= 1.0 - 1e-7));
        float z_full = sky_depth;
        if (!full_sky) {
            float denom = df + proj_a;
            float z = (abs(denom) > 1e-9) ? (-proj_b / denom) : sky_depth;
            z_full = isfinite(z) ? z : sky_depth;
        }
        // Exact inverse of rayregen_prep.hlsl's fixed stride-2 grid (`base_p = id.xy * 2u`)
        // so odd dimensions do not drift by up to +0.5 half-res texels at the far edges.
        float2 hc = (float2(id.xy) + 0.5) * 0.5 - 0.5;
        int2 p0 = int2(floor(hc));
        float2 f = hc - float2(p0);
        int2 max_h = int2(int(denoise_w) - 1, int(denoise_h) - 1);
        float sigma = max(0.02 * abs(z_full), 1e-3);
        float3 sum_rgb = float3(0.0, 0.0, 0.0);
        float w_sum = 0.0;
        float best_dz = 1e30;
        float3 best_rgb = float3(0.0, 0.0, 0.0);
        [unroll]
        for (int dy = 0; dy < 2; ++dy) {
            float wy = (dy == 0) ? (1.0 - f.y) : f.y;
            [unroll]
            for (int dx = 0; dx < 2; ++dx) {
                float wx = (dx == 0) ? (1.0 - f.x) : f.x;
                uint2 q = uint2(clamp(p0 + int2(dx, dy), int2(0, 0), max_h));
                float3 c = denoised[q].rgb;
                c = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
                float zh = half_depth[q];
                float dz = isfinite(zh) ? abs(zh - z_full) : 1e20;
                if (dz < best_dz) {
                    best_dz = dz;
                    best_rgb = c;
                }
                float w = (wx * wy) * exp(-dz / sigma);
                sum_rgb += c * w;
                w_sum += w;
            }
        }
        rgb = (w_sum >= 1e-5) ? (sum_rgb / w_sum) : best_rgb;
    }
    uint word = pack_title_rgb9e5(rgb);
    lit[id.xy] = word;
    if ((flags & 1u) != 0u) {
        second_lit[id.xy] = word;
    }
}
