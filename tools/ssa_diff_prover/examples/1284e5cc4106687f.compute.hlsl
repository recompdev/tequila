// Build: dxc -T cs_6_6 -E main -Fo 1284e5cc4106687f.compute.dxil 1284e5cc4106687f.compute.hlsl
Texture2D<float4> source : register(t0, space2);
RWTexture2D<float4> result : register(u0, space2);

[numthreads(1, 1, 1)]
void main(uint3 id : SV_GroupID) {
    float x = source.Load(int3(id.xy, 0)).x;
    result[id.xy] = (x < 1e6 ? x : 0).xxxx;
}
