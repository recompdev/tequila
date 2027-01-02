// Build: dxc -T ps_6_6 -E main -Fo 8653e7e2dc1e88dc.pixel.dxil 8653e7e2dc1e88dc.pixel.hlsl
Texture2D<float4> source : register(t0, space2);
SamplerState pointSampler : register(s0);

float4 main(float4 position : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    return source.Sample(pointSampler, uv);
}
