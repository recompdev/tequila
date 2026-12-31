// cf43bdbfc75c9296, mesh. One thing a draw: a colour out of a palette and two texture coordinates.
// BINDS: 044deafba5013be1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo cf43bdbfc75c9296.mesh.dxil shaders/native/cf43bdbfc75c9296.mesh.hlsl
// Build step 2: place_texcoord9 on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#include "rigid_fours.hlsli"

struct Out {
    precise float4 pos : SV_Position;
    float4 colour : COLOR0;
    float4 tint : COLOR1;
    float4 uv : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float4 tangent : TEXCOORD4;
    float3 at : TEXCOORD3;
    float scale : TEXCOORD9;
    float4 prev : TEXCOORD10;
};

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, a2 = (c[2].z >> 5) << 2, shift = (c[4].z >> 28) & 12;
    const uint4 meta = tables.Load4(a0 + 344), named = tables.Load4(a1 + 4);
    const uint wCam = tables.Load(a1 + 20), wRow = tables.Load(a0 + 292), wShift = tables.Load(a0 + 192), wK = tables.Load(a2);
    const uint4 h = vertices_.Load4(0), lo = vertices_.Load4(96);
    const uint h1 = vertices_.Load(16);
    const float4 scale = vertices_.Load<float4>(112);
    const Piece p = pieceAt(group.x, shift);
    SetMeshOutputCounts(p.nv, p.np);

    const Buf ids = buf(meta.x), props = buf(meta.w), world = buf(named.w), cam = cbv(wCam), k_ = cbv(wK);
    const uint slot = paletteSlot(ids.L(min(c[3].z + 8, LIMIT - ids.base)));
    const uint who = buf(named.x).L(20);
    const float3 k = row3(k_, 0);
    const float second = asfloat(k_.L(92));
    const float2 jitter = row2(buf(named.z), 68);
    const uint4 t4 = triangles4(p, shift, tid), v4 = vertices4(p, shift, tid);

    const uint2 prop = props.L2(min(who * 48, LIMIT - props.base));
    const uint width = widthOf(slot);
    const Rows4 now = rows4(world, 0), then_ = rows4(world, 64), view = rows4(cam, 352), viewThen = rows4(cam, 416);
    uint2 posW[4], uvW[4], uv1W[4];
    uint frameW[4];
    uint4 colourW[4];
    uint q;
    [unroll] for (q = 0; q < 4; q++) {
        posW[q] = vertices_.Load2(place(h.x, v4[q]));
        uvW[q] = uvWords(h.w, v4[q]);
        uv1W[q] = uvWords(h1, v4[q]);
        frameW[q] = vertices_.Load(place(h.z, v4[q]));
        colourW[q] = colourWords(h.y, v4[q]);
    }
    const uint start = rowStart(width, keptRow(wRow, prop.x), k.x);
    const Shift2 s = shiftOf(wShift, prop.y, k.z);
    const float size = lengthOf(now.x.xyz);

    float4 col[4], tint[4];
    [unroll] for (q = 0; q < 4; q++) { col[q] = colourFrom(h.y, colourW[q]); tint[q] = texelOf(slot, start + (uint)mad(255, col[q].z, 0.5)); }
    [unroll] for (q = 0; q < 4; q++) {
        const uint i = tid * 4 + q;
        if (i < p.np) tris[i] = indicesOf(t4[q], p.nv);
        [branch] if (i < p.nv) {
            Out v;
            v.colour = col[q];
            v.tint = tint[q];
            const float3 local = localFrom(posW[q], lo, scale.xyz);
            const float2 uv1 = uvFrom(h1, uv1W[q], scale.w);
            v.uv = float4(s.of(uvFrom(h.w, uvW[q], scale.w)), second == 0 ? uv1 : s.of(uv1));
            float3 n, t;
            framesFrom(frameW[q], n, t);
            n = now.turned(n);
            v.normal = f16tof32(f32tof16(rsqrt(len2(n)) * n));
            v.tangent = f16tof32(f32tof16(float4(now.turned(t), (frameW[q] & 0x40000000) ? -1 : 1)));
            const float4 at = now.of(local);
            v.at = at.xyz;
            v.scale = size;
            v.pos = view.of(at);
            const float4 was = viewThen.of(then_.of(local));
            precise float2 xy = jitter * (float2(0.5, -0.5) * was.xy);
            v.prev = float4(xy, was.zw);
            verts[i] = v;
        }
    }
}
