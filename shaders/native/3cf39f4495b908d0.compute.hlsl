// 3cf39f4495b908d0, compute. Skin positions, tangent frames and motion for the ray tracing scene
// (bvh_skinning, CSComputeSkinningDefaultVelocity). A section without joints passes through as it is.
// BINDS: 777c2c08cbe46f6c
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 3cf39f4495b908d0.compute.dxil shaders/native/3cf39f4495b908d0.compute.hlsl
cbuffer User : register(b0) { uint4 userData[4]; }
cbuffer Root : register(b128, space1) { float4 rootData[4096]; }
ByteAddressBuffer viewBias : register(t253, space1);
ByteAddressBuffer bones : register(t0, space2);
ByteAddressBuffer sections : register(t1, space2);
ByteAddressBuffer auxiliary : register(t2, space2);
ByteAddressBuffer instances : register(t3, space2);
RWByteAddressBuffer positions : register(u0, space2);

#include "scene_skinning.hlsli"

uint packMotion(float3 delta)
{
    float3 a = min(max(abs(delta), 0.0f), 65408.0f);
    float largest = max(max(max(1.5258789e-05f, a.x), a.y), a.z);
    uint exponent = (0x07804000u + asuint(largest)) & 0x7f800000u;
    uint3 mantissa = asuint(asfloat(exponent) + a);
    uint sign = (delta.x >= 0 ? 0u : 1u) | (delta.y >= 0 ? 0u : 512u) | (delta.z >= 0 ? 0u : 0x40000u);
    uint yz = (mantissa.z << 18) | (mantissa.y << 9) | ((exponent << 4) + 0x10000000u);
    return sign | (mantissa.x & 510u) | (yz & 0xfffbfc00u);
}

uint motion(uint instance, uint bias, float3 current, float3 previous)
{
    uint a = instance << 7;
    uint b = a + 64u;
    float3 ax = instances.Load<float3>(min(a + bias, 0x7fffffc0u));
    float3 ay = instances.Load<float3>(min(a + 16u + bias, 0x7fffffc0u));
    float3 az = instances.Load<float3>(min(a + 32u + bias, 0x7fffffc0u));
    float3 ao = instances.Load<float3>(min(a + 48u + bias, 0x7fffffc0u));
    float3 bx = instances.Load<float3>(min(b + bias, 0x7fffffc0u));
    float3 by = instances.Load<float3>(min(b + 16u + bias, 0x7fffffc0u));
    float3 bz = instances.Load<float3>(min(b + 32u + bias, 0x7fffffc0u));
    float3 bo = instances.Load<float3>(min(b + 48u + bias, 0x7fffffc0u));
    float3 p = mad(az, current.z, mad(ay, current.y, mad(ax, current.x, ao)));
    float3 d = mad(-by, previous.y, mad(-bx, previous.x, p)) - bo;
    return packMotion(mad(-bz, previous.z, d));
}

[numthreads(32, 1, 1)]
void main(uint group : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint4 job = userData[2];
    uint shifts = userData[3].x;
    uint sectionBias = (shifts >> 26) & 12u, auxBias = (shifts >> 24) & 12u, boneBias = (shifts >> 28) & 12u;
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
    float2 history = sections.Load<float2>(record + 168u);
    uint2 pos = row0.xy, joints = row1.zw, palette = row3.zw;
    uint base = uint(asfloat(row7.x)), objectOffset = row7.z;
    uint view = min(where.x & 0x7ffffffu, 606782u);
    uint outputIndex = id + (where.y & 0xffffffu);
    uint streamBias = viewBias.Load(view * 4u);
    ByteAddressBuffer stream = ResourceDescriptorHeap[NonUniformResourceIndex(view)];

    // Every read of the vertex starts here, and none waits for the work on another. (A packed position has two words: the third is not looked at.)
    bool whole = pos.y == 12u;
    uint3 placeBits = stream.Load3(address(vertex * pos.y + pos.x, streamBias));
    uint2 normals = row0.zw, tangents = row1.xy;
    bool own = tangents.y != 0u;
    uint frameBits = stream.Load(address(normals.x + vertex * normals.y, streamBias)), tangentBits = 0u;
    if (own)
        tangentBits = stream.Load(address(tangents.x + vertex * tangents.y, streamBias));
    float4 origin = 0;
    float3 stepSize = 0;
    if (!whole)
    {
        origin = stream.Load<float4>(96u + streamBias);
        stepSize = stream.Load<float3>(112u + streamBias);
    }
    uint stride = palette.y >> 24, target = min(palette.y & 0xffffffu, 606782u), dst = outputIndex * stride;
    uint positionAt = address(outputIndex * 12u, (shifts >> 20) & 12u);
    RWBuffer<float4> packed = ResourceDescriptorHeap[NonUniformResourceIndex(target)];

    if (joints.y == 0u)
    {
        positions.Store3(positionAt, asuint(unpackPosition(placeBits, whole, origin, stepSize)));
        packed[min(dst, 0x7ffffffu)] = asfloat(packFrame(unpackFrame(frameBits, tangentBits, own))).xxxx;
        if (stride >= 2u)
            packed[min(dst + 1u, 0x7ffffffu)] = 0.0f;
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

    // Two-word outputs want the place of the pose before too: the same influences, another palette.
    bool moving = stride >= 2u;
    uint then = uint(history.y);
    bool4 on = firstOf(skin.w), onMore = upTo(skin.extra, on.w);
    Transform current, prior = (Transform)0;
    if (moving)
    {
        Four now = four(palette.x, skin.first, boneBias), before = four(then, skin.first, boneBias);
        current = blendFirst(now, skin.w, on);
        prior = blendFirst(before, skin.w, on);
    }
    else
        current = blendFirst(four(palette.x, skin.first, boneBias), skin.w, on);
    if (onMore.x)
    {
        current = blendMore(current, four(palette.x, skin.second, boneBias), skin.extra, onMore);
        if (moving) prior = blendMore(prior, four(then, skin.second, boneBias), skin.extra, onMore);
    }

    float3 p = unpackPosition(placeBits, whole, origin, stepSize);
    Frame frame = unpackFrame(frameBits, tangentBits, own);
    bool deforming = hasAux && base == 0u && table == ~0u && job.y != ~0u;
    if (deforming)
        p = deform(p, current, objectOffset, job.y, auxBias);
    float3 result = 0;
    if (valid(current))
    {
        result = transformPoint(current, p);
        frame.n = unitVector(rotate(current, frame.n));
        frame.t = unitVector(rotate(current, frame.t));
    }
    if (hasAux && !deforming && objectOffset != ~0u)
    {
        Placement local = placement(objectOffset, auxBias);
        result = placePoint(local, result);
        frame.n = placeVector(local, frame.n);
        frame.t = placeVector(local, frame.t);
        p = placeVector(local, p) + local.offset;
    }

    positions.Store3(positionAt, asuint(result));
    packed[min(dst, 0x7ffffffu)] = asfloat(packFrame(frame)).xxxx;
    if (moving)
    {
        float3 previous = valid(prior) ? transformPoint(prior, p) : result;
        packed[min(dst + 1u, 0x7ffffffu)] = asfloat(motion(uint(history.x), (shifts >> 22) & 12u, result, previous)).xxxx;
    }
}
