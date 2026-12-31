// e06a21f3cea46973, compute. Skin positions and normals of far pedestrians for the ray tracing scene (bvh_skinning,
// CSComputeSkinningSlodPed). The tangent is the second axis of the bones.
// BINDS: e6c3d63f5965fde8
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo e06a21f3cea46973.compute.dxil shaders/native/e06a21f3cea46973.compute.hlsl
cbuffer User : register(b0) { uint4 userData[4]; }
cbuffer Root : register(b128, space1) { float4 rootData[4096]; }
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer bones : register(t0, space2);
ByteAddressBuffer auxiliary : register(t1, space2);
ByteAddressBuffer sections : register(t2, space2);
RWByteAddressBuffer positions : register(u0, space2);

#include "scene_skinning.hlsli"

[numthreads(32, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint4 job = userData[2];
    uint shifts = userData[3].x;
    uint sectionBias = (shifts >> 24) & 12u, auxBias = (shifts >> 26) & 12u, boneBias = (shifts >> 28) & 12u;
    uint id = ((group + job.w) << 5) + lane;
    uint index, vertex;
    uint2 where;
    if (!findSection(userData[1].z, userData[1].w, id, sectionBias, index, vertex, where)) return;

    // The section's record in whole rows behind one bound, which lies past the end of any buffer.
    uint record = address(index * SECTION, sectionBias);
    uint4 row0 = sections.Load4(record), row1 = sections.Load4(record + 16u);
    uint4 row2 = sections.Load4(record + 32u), row3 = sections.Load4(record + 48u);
    uint word96 = sections.Load(record + 96u);
    uint3 row7 = sections.Load3(record + 116u);
    uint2 pos = row0.xy, joints = row1.zw, palette = row3.zw;
    uint base = uint(asfloat(row7.x)), objectOffset = row7.z;
    uint view = min(where.x & 0x7ffffffu, 606782u);
    uint outputIndex = id + (where.y & 0xffffffu);
    uint streamBias = viewBias.Load(view * 4u);
    ByteAddressBuffer stream = ResourceDescriptorHeap[NonUniformResourceIndex(view)];

    // Every read of the vertex starts here, and none waits for the work on another. (A packed position has two words: the third is not looked at.)
    bool whole = pos.y == 12u;
    uint3 placeBits = stream.Load3(address(vertex * pos.y + pos.x, streamBias));
    uint normalBits = stream.Load(address(row0.z + vertex * row0.w, streamBias));
    float4 origin = 0;
    float3 stepSize = 0;
    if (!whole)
    {
        origin = stream.Load<float4>(96u + streamBias);
        stepSize = stream.Load<float3>(112u + streamBias);
    }
    uint stride = palette.y >> 24, target = min(palette.y & 0xffffffu, 606782u), dst = outputIndex * stride;
    uint positionAt = address(outputIndex * 12u, (shifts >> 22) & 12u);
    RWBuffer<float4> packed = ResourceDescriptorHeap[NonUniformResourceIndex(target)];

    Frame frame;
    frame.n = unpack10(normalBits);
    frame.t = float3(0.0f, 1.0f, 0.0f);
    frame.negative = false;
    if (joints.y == 0u)
    {
        positions.Store3(positionAt, asuint(unpackPosition(placeBits, whole, origin, stepSize)));
        packed[min(dst, 0x7ffffffu)] = asfloat(packFrame(frame)).xxxx;
        return;
    }

    uint2 weights = row2.xy, extra = row2.zw;
    Skin skin = (Skin)0;
    skin.first = indices(stream, streamBias, vertex, joints) + base;
    skin.w = float4(bytes(stream.Load(address(weights.x + vertex * weights.y, streamBias)))) * 0.003921569f;
    if (extra.y)
    {
        uint2 more = row3.xy;
        skin.second = indices(stream, streamBias, vertex, extra) + base;
        skin.extra = float4(bytes(stream.Load(address(more.x + vertex * more.y, streamBias)))) * 0.003921569f;
    }

    bool hasAux = (job.x & 2u) != 0u;
    uint table = ~0u;
    if (hasAux)
        table = uint(asfloat(word96));
    if (table != ~0u)
    {
        // Only the low twelve bits address the palette.
        [unroll] for (uint j = 0; j < 4; ++j)
            skin.first[j] = remap(skin.first[j], table, auxBias);
        if (extra.y)
        {
            [unroll] for (uint k = 0; k < 4; ++k)
                skin.second[k] = remap(skin.second[k], table, auxBias);
        }
    }

    bool4 on = firstOf(skin.w);
    Transform current = blendFirst(four(palette.x, skin.first, boneBias), skin.w, on);
    bool4 onMore = upTo(skin.extra, on.w);
    if (onMore.x)
        current = blendMore(current, four(palette.x, skin.second, boneBias), skin.extra, onMore);

    float3 p = unpackPosition(placeBits, whole, origin, stepSize);
    bool deforming = hasAux && base == 0u && table == ~0u && job.y != ~0u;
    if (deforming)
        p = deform(p, current, objectOffset, job.y, auxBias);
    float3 result = 0;
    if (valid(current))
    {
        result = transformPoint(current, p);
        frame.n = unitVector(rotate(current, frame.n));
        frame.t = unitVector(float3(current.x.y, current.y.y, current.z.y));
    }
    if (hasAux && !deforming && objectOffset != ~0u)
    {
        Placement local = placement(objectOffset, auxBias);
        result = placePoint(local, result);
        frame.n = placeVector(local, frame.n);
        frame.t = placeVector(local, frame.t);
    }
    positions.Store3(positionAt, asuint(result));
    packed[min(dst, 0x7ffffffu)] = asfloat(packFrame(frame)).xxxx;
}
