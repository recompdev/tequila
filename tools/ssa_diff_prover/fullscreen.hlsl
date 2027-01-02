// Build: dxc -T vs_6_0 -E main -Fo fullscreen.dxil fullscreen.hlsl
struct Vertex {
    float4 position : SV_Position;
    float4 uv : TEXCOORD0;
};

Vertex main(uint id : SV_VertexID) {
    Vertex v;
    float2 uv = float2((id << 1) & 2, id & 2);
    v.position = float4(uv * float2(2, -2) + float2(-1, 1), 0.5, 1);
    v.uv = float4(uv, 0.25, 1);
    return v;
}
