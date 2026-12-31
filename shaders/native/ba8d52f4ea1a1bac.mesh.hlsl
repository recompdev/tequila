// ba8d52f4ea1a1bac, mesh. One thing a draw: a colour out of a palette and two texels of a second texture.
// BINDS: adcd10b48cfdfa34
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo ba8d52f4ea1a1bac.mesh.dxil shaders/native/ba8d52f4ea1a1bac.mesh.hlsl
#include "rigid_fours.hlsli"

struct Out {
    precise float4 pos : SV_Position;
    float4 colour : COLOR0;
    float4 tint : COLOR1;
    float2 uv : TEXCOORD0;
    float4 normal : TEXCOORD1;
    float4 tangent : TEXCOORD4;
    float4 at : TEXCOORD3;
    float3 stripA : TEXCOORD21;
    float3 stripB : TEXCOORD14;
};

float3 stripAt(uint slot, float u, float v) {
    Texture2D<float4> strips = ResourceDescriptorHeap[slot];
    SamplerState smooth = SamplerDescriptorHeap[65];
    return f16tof32(f32tof16(strips.SampleLevel(smooth, float2(u, v), 0).rgb));
}

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, a2 = (c[2].z >> 5) << 2, shift = (c[4].z >> 28) & 12;
    const uint wIds = tables.Load(a0 + 336), wProps = tables.Load(a0 + 356), wRow = tables.Load(a0 + 288);
    const uint wShift = tables.Load(a0 + 184), wStrip = tables.Load(a0 + 12);
    const uint wWho = tables.Load(a1 + 8), wWorld = tables.Load(a1 + 20), wCam = tables.Load(a1 + 28), wK = tables.Load(a2);
    const uint4 h = vertices_.Load4(0), lo = vertices_.Load4(96);
    const uint h12 = vertices_.Load(48);
    const float4 scale = vertices_.Load<float4>(112);
    const Piece p = pieceAt(group.x, shift);
    SetMeshOutputCounts(p.nv, p.np);

    const Buf ids = buf(wIds), props = buf(wProps), world = buf(wWorld), cam = cbv(wCam);
    const uint slot = paletteSlot(ids.L(min(c[3].z + 8, LIMIT - ids.base))), strips = paletteSlot(ids.L(min(c[3].z + 12, LIMIT - ids.base)));
    const uint who = buf(wWho).L(20);
    const float3 k = row3(cbv(wK), 0);
    const uint4 t4 = triangles4(p, shift, tid), v4 = vertices4(p, shift, tid);

    const uint2 prop = props.L2(min(who * 48, LIMIT - props.base));
    const uint stripProp = props.L(min(who * 48 + 44, LIMIT - props.base));
    const uint width = widthOf(slot);
    const Rows4 now = rows4(world, 0), view = rows4(cam, 352);
    uint2 posW[4], uvW[4];
    uint frameW[4], stripW[4];
    uint4 colourW[4];
    uint q;
    [unroll] for (q = 0; q < 4; q++) {
        posW[q] = vertices_.Load2(place(h.x, v4[q]));
        uvW[q] = uvWords(h.w, v4[q]);
        frameW[q] = vertices_.Load(place(h.z, v4[q]));
        stripW[q] = vertices_.Load(place(h12, v4[q]));
        colourW[q] = colourWords(h.y, v4[q]);
    }
    const uint start = rowStart(width, keptRow(wRow, prop.x), k.x);
    const float along = keptRow(wStrip, stripProp >> 16);
    const Shift2 s = shiftOf(wShift, prop.y, k.z);
    const float size = lengthOf(now.x.xyz);

    float4 colour[4], tint[4];
    float3 stripA[4], stripB[4];
    [unroll] for (q = 0; q < 4; q++) {
        colour[q] = colourFrom(h.y, colourW[q]);
        tint[q] = texelOf(slot, start + (uint)mad(255, colour[q].z, 0.5));
        stripA[q] = stripB[q] = 1;
    }
    [branch] if (!(along < 0)) {
        [unroll] for (q = 0; q < 4; q++) {
            const float4 at = unorms(stripW[q]);
            stripB[q] = stripAt(strips, along + at.x, mad(at.y, 0.25, 0.125));
            stripA[q] = stripAt(strips, along + at.x, mad(at.y, 0.25, 0.625));
        }
    }

    [unroll] for (q = 0; q < 4; q++) {
        const uint i = tid * 4 + q;
        if (i < p.np) tris[i] = indicesOf(t4[q], p.nv);
        [branch] if (i < p.nv) {
            Out v;
            v.colour = f16tof32(f32tof16(colour[q]));
            v.tint = f16tof32(f32tof16(tint[q]));
            const float3 local = localFrom(posW[q], lo, scale.xyz);
            v.uv = s.of(uvFrom(h.w, uvW[q], scale.w));
            float3 n, t;
            framesFrom(frameW[q], n, t);
            n = now.turned(n);
            v.normal = f16tof32(f32tof16(float4(rsqrt(max(len2(n), TINY)) * n, size)));
            v.tangent = f16tof32(f32tof16(float4(now.turned(t), (frameW[q] & 0x40000000) ? -1 : 1)));
            const float4 at = now.of(local);
            v.at = float4(at.xyz, 0);
            v.pos = view.of(at);
            v.stripA = stripA[q];
            v.stripB = stripB[q];
            verts[i] = v;
        }
    }
}
