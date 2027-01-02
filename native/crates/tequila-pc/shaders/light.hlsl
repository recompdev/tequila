// How bright a picture is on the whole: the mean of 32 x 32 of its texels (src/render/anr_light.rs).
//
//   dxc -T cs_6_0 -E main -Fo light.dxil light.hlsl
cbuffer Params : register(b0) {
    uint width;
    uint height;
};

Texture2D<float4> picture : register(t0);
RWTexture2D<float> mean : register(u0);

[numthreads(1, 1, 1)]
void main() {
    float sum = 0.0;
    [loop] for (uint i = 0; i < 1024; i++) {
        uint2 at = (2 * uint2(i % 32, i / 32) + 1) * uint2(width, height) / 64;
        float3 c = picture.Load(int3(at, 0)).rgb;
        sum += all(isfinite(c)) ? dot(max(c, 0.0), float3(0.2126, 0.7152, 0.0722)) : 0.0;
    }
    mean[uint2(0, 0)] = sum / 1024.0;
}
