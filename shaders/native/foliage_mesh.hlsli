// What the mesh programs of props' plants have in common: which piece of which instance a lane works for,
// the vertex as the file has it, the bones, and the wind (`foliage_wind.hlsli`).
//
// LISTED:  a draw may name its pieces one by one. Those programs have no bones.
// SKINNED: up to four bones a vertex.
//
// Besides what the wind wants, a program says where in the scene's table PATCHES, LISTS and, with SKINNED,
// BONES stand.
#include "foliage_wind.hlsli"

// What stands at a place of the draw: a piece of the mesh and an instance. A packed draw also says how
// many places it has.
struct Piece { uint meshlet, instance, places; };

Piece pieceOf(uint place, bool single, uint4 draw, uint sceneTable, uint meshletCount)
{
    uint quotient;
    Piece p;
    p.places = 0u;
#ifdef LISTED
    uint word = 0xffffffffu;
    if ((draw.y & 268435456u) != 0u) {
        if ((draw.y & 134217728u) == 0u) {
            Buffer<float4> list = ResourceDescriptorHeap[draw.y & 1023u];
            word = asuint(list.Load(min(((draw.y >> 6u) & 2097136u) + place, 0x7ffffffu)).x);
        } else {
            uint listView = descriptors.Load(sceneTable + LISTS);
            ByteAddressBuffer lists = ResourceDescriptorHeap[buf(listView).slot];
            uint packed = lists.Load(min(((draw.y << 2u) & 536870908u) + buf(listView).base, 0x7fffffc0u));
            uint at = place;
            if (!single) {
                p.places = packed >> 15u;
                at = min(p.places + 0xffffffffu, place);
            }
            if ((packed & 32767u) != 32767u) {
                uint details = descriptors.Load(sceneTable + DETAILS);
                ByteAddressBuffer detail = ResourceDescriptorHeap[buf(details).slot];
                Buffer<float4> list = ResourceDescriptorHeap[textureSlot(detail.Load(2040u + buf(details).base))];
                word = asuint(list.Load(min(((packed & 32767u) << 4u) + at, 0x7ffffffu)).x);
            }
        }
    }
    if (-1 < int(word)) {
        p.meshlet = 65535u & word;
        p.instance = word >> 16u;
        return p;
    }
#else
    if (!single && (draw.y & 134217728u) != 0u) {
        uint listView = descriptors.Load(sceneTable + LISTS);
        ByteAddressBuffer lists = ResourceDescriptorHeap[buf(listView).slot];
        p.places = lists.Load(min(((draw.y << 2u) & 536870908u) + buf(listView).base, 0x7fffffc0u)) >> 15u;
    }
#endif
    p.meshlet = groupRemainder(place, meshletCount, quotient);
    p.instance = quotient;
    return p;
}

// What a lane has to do with its group.
struct Part {
    bool single;                // One piece a group, or several small ones?
    uint first, slots;          // The group's first place, and how many it has at the most.
    uint meshletCount;
    Piece piece;                // Of the lane's vertex.
    uint vertexSlot, primitiveSlot;
    uint vertexStart, triangles, unused;
    uint index;                 // Of the vertex.
    bool hasVertex, hasTriangle;
    uint packedTriangle;
    uint waveVertices, waveTriangles;
    uint doubled;               // The first word of the piece, twice: a leftover of form 0.
};

Part partOf(uint tid, uint group, uint4 draw, uint sceneTable, uint meshletView)
{
    ByteAddressBuffer mesh = ResourceDescriptorHeap[buf(meshletView).slot];
    const uint base = buf(meshletView).base, limit = 0x7fffffc0u - base;
    const uint2 header = mesh.Load2(base);
    const uint groupIndex = group & 33554431u, shift = draw.y >> 29u;
    Part p;
    p.single = shift == 0u;
    p.first = groupIndex;
    p.vertexSlot = p.primitiveSlot = 0u;
    uint lanes = 128u;
    if (!p.single) {
        const uint most = mesh.Load(12u + base);
        // Both divisors are seven-bit counts plus one; tid is below 128.
        p.first = groupIndex << shift;
        lanes = (most & 127u) + 1u;
        p.vertexSlot = tid / lanes;
        p.primitiveSlot = tid / (((most >> 7u) & 127u) + 1u);
    }
    p.meshletCount = header.x & 131071u;
    p.piece = pieceOf(p.first + p.vertexSlot, p.single, draw, sceneTable, p.meshletCount);
    const uint2 meshlet = mesh.Load2(min(12u + (p.piece.meshlet << 4u), limit) + base);
    const uint indexStart = ((header.x << 4u) & 2097136u) | 12u;
    const uint vertices = 1u + (127u & meshlet.x), triangles = 1u + ((meshlet.x >> 7u) & 127u);
    p.vertexStart = ((meshlet.x << 2u) & 65536u) | (65535u & meshlet.y);
    p.triangles = (meshlet.x >> 7u) & 127u;
    p.doubled = meshlet.x << 1u;
    p.slots = 1u;
    p.unused = 127u & meshlet.x;
    uint bias = 0u, vertexLimit = vertices, vertexLane = tid, triangleLimit = triangles, triangleLane = tid;
    if (!p.single) {
        const uint count = min(p.first + (1u << shift), p.piece.places) - p.first;
        // Pieces of several sizes do not say which of these places have a vertex.
        p.slots = min(p.meshletCount > 1u ? 128u : count, 127u / lanes + 1u);
        bias = vertices * p.primitiveSlot;
        p.unused = triangles * p.primitiveSlot;
        triangleLimit = count * triangles;
        triangleLane = tid - p.unused;
        vertexLimit = count * vertices;
        vertexLane = tid - vertices * p.vertexSlot;
    }
    p.waveVertices = WaveReadLaneFirst(vertexLimit);
    p.waveTriangles = WaveReadLaneFirst(triangleLimit);
    p.hasVertex = tid < vertexLimit;
    p.hasTriangle = tid < triangleLimit;
    // Both words are read at once, before anybody asks whether the lane has a vertex and a triangle.
    const uint vertexAt = (vertexLane << 1u) + ((p.vertexStart << 1u) + (indexStart + (header.y << 2u)));
    const uint triangleAt = ((triangleLane + (((meshlet.x << 1u) & 65536u) | (meshlet.y >> 16u))) << 2u) + indexStart;
    const uint vertexWord = mesh.Load(min((2147483644u & vertexAt) + base, 0x7fffffc0u)), word = mesh.Load(min(triangleAt, limit) + base);
    p.index = ((vertexAt >> 1u) & 1u) == 1u ? vertexWord >> 16u : 65535u & vertexWord;
    // Of a triangle only its packed word has to outlive the walks.
    p.packedTriangle = (((127u & word) + bias) | ((((word >> 7u) & 127u) + bias) << 10u)) | ((((word >> 14u) & 127u) + bias) << 20u);
    return p;
}

// Some meshes and kinds of them have no wind at all. The whole group agrees on that.
bool blowsOn(uint meshView, uint sceneTable, out uint kind)
{
    ByteAddressBuffer meshData = ResourceDescriptorHeap[buf(meshView).slot];
    const uint patch = meshData.Load(20u + buf(meshView).base);
    const uint patchView = descriptors.Load(sceneTable + PATCHES), kinds = descriptors.Load(sceneTable + KINDS);
    ByteAddressBuffer patches = ResourceDescriptorHeap[buf(patchView).slot], kindData = ResourceDescriptorHeap[buf(kinds).slot];
    kind = (patches.Load(min(patch * 48u + 36u, 0x7fffffc0u - buf(patchView).base) + buf(patchView).base) & 65535u) * 76u;
    return !(abs(meshData.Load<float>(buf(meshView).base)) > 0.0f)
        & ((1u & kindData.Load(min((kind + 72u) + buf(kinds).base, 0x7fffffc0u))) == 0u);
}

// The views of the mesh's table that lead to an instance.
struct Views {
    uint mesh, rowsNow, list, camera;
#ifdef LAST_FRAME
    uint rowsThen;
#endif
};

uint numberOf(uint instance, uint listView)
{
    ByteAddressBuffer lists = ResourceDescriptorHeap[buf(listView).slot];
    uint list = buf(listView).base;
    return lists.Load(min(instance << 2u, 0x7fffffc0u - list) + list);
}

Standing standingOf(uint id, Views views)
{
    ByteAddressBuffer camera = ResourceDescriptorHeap[buf(views.camera).slot];
    float4 eye = camera.Load<float4>(cbv(views.camera).base + 208u);
    ByteAddressBuffer rows = ResourceDescriptorHeap[buf(views.rowsNow).slot];
    uint more = rows.Load(min(((65535u & id) << 6u) + 60u + buf(views.rowsNow).base, 0x7fffffc0u));
    Standing it;
    it.now = placeOf(views.rowsNow, id, eye);
#ifdef LAST_FRAME
    it.then = placeOf(views.rowsThen, id, eye);
#endif
    it.seed = seedOf(it.now, more, views.mesh, it.windy);
    return it;
}

// ---- The vertex as the file has it.

float3 localOf(uint stream, uint index, float4 least, float4 size)
{
    const uint2 w = vertexData.Load2(streamAddress(stream, index));
    const float x = mad(float(w.x >> 8u), size.x, least.x);
    const float y = mad(float((w.x & 255u) | ((w.y << 8u) & 16776960u)), size.y, least.y);
    const float z = mad(float(w.y >> 16u), size.z, least.z);
    const uint order = asuint(least.w);
    return order == 0u ? float3(z, y, x) : order == 1u ? float3(y, z, x) : float3(x, y, z);
}

float3 colourOf(uint stream, uint index)
{
    const uint at = streamAddress(stream, index);
    if ((stream & 15u) != 6u)
        return vertexData.Load<float3>(at);
    const uint word = vertexData.Load(at);
    return float3(unorm8(word & 255u), unorm8((word >> 8u) & 255u), unorm8((word >> 16u) & 255u));
}

float4 colourAlphaOf(uint stream, uint index)
{
    const uint at = streamAddress(stream, index);
    if ((stream & 15u) != 6u)
        return vertexData.Load<float4>(at);
    const uint word = vertexData.Load(at);
    return float4(unorm8(word & 255u), unorm8((word >> 8u) & 255u), unorm8((word >> 16u) & 255u), unorm8(word >> 24u));
}

float2 coordinateOf(uint stream, uint index, float scale)
{
    const uint at = streamAddress(stream, index);
    if ((stream & 15u) == 2u)
        return vertexData.Load<float2>(at);
    const uint word = vertexData.Load(at);
    return scale * float2(unpackSigned(asuint(asint(word << 16u) >> 16u)), unpackSigned(asuint(asint(word) >> 16u)));
}

// Two directions in a word: both folded onto a square, or the second as an angle around the first.
struct Directions { float3 normal, tangent; float hand; };
Directions directionsOf(uint word)
{
    Directions d;
    d.hand = ((word >> 30u) & 1u) == 1u ? -1.0f : 1.0f;
    if (0 > int(word)) {
        const float2 e = mad(asfloat(0x3b002008u), float2(uint2(1023u & word, (word >> 10u) & 1023u)), -1.0f);
        const float up = (1.0f - abs(e.x)) - abs(e.y);
        const float fold = saturate(-up);
        const float2 f = select(0.0f <= e, -fold, fold) + e;
        const float angle = mad(float((word >> 20u) & 1023u), asfloat(0x3bc9422cu), asfloat(0xc0490fdbu));
        const float r = rsqrt(mad(up, up, mad(f.x, f.x, f.y * f.y)));
        const float turns = mad(angle, PER_TURN, -trunc(PER_TURN * angle));
        d.normal = mul0(float3(f, up), r);
        const float a = (turns - round(turns)) * asfloat(0x40c90fdbu), c = cos(a), s = sin(a);
        const float side = select(0.0f <= d.normal.z, 1.0f, -1.0f);
        const float sided = side * d.normal.x, over = 1.0f / mad(r, up, side);
        const float yo = mul0(d.normal.y, over), xy = yo * d.normal.x;
        d.tangent = float3(mad(mad(mul0(d.normal.x, over), sided, -1.0f), c, -(xy * s)),
                           mad(side * xy, c, -(mad(yo, d.normal.y, -side) * s)),
                           mad(sided, c, -(d.normal.y * s)));
    } else {
        const float2 e = mad(asfloat(0x3c008081u), float2(uint2(word & 255u, (word >> 8u) & 255u)), -1.0f);
        const float2 g = mad(asfloat(0x3c810204u), float2(uint2((word >> 16u) & 127u, (word >> 23u) & 127u)), -1.0f);
        const float up = (1.0f - abs(e.x)) - abs(e.y), high = (1.0f - abs(g.x)) - abs(g.y);
        const float fold = saturate(-up), bent = saturate(-high);
        const float2 f = select(0.0f <= e, -fold, fold) + e, h = select(0.0f <= g, -bent, bent) + g;
        d.normal = mul0(float3(f, up), rsqrt(mad(up, up, mad(f.x, f.x, f.y * f.y))));
        d.tangent = mul0(float3(h, high), rsqrt(mad(high, high, mad(h.x, h.x, h.y * h.y))));
    }
    return d;
}

// The third direction, across the other two.
float3 bitangentOf(Directions d)
{
    return float3(mad(d.normal.z, d.tangent.y, -(d.normal.y * d.tangent.z)),
                  mad(d.normal.x, d.tangent.z, -(d.normal.z * d.tangent.x)),
                  mad(d.normal.y, d.tangent.x, -(d.normal.x * d.tangent.y))) * d.hand;
}

// ---- The bones.

#ifdef SKINNED
struct Bones { float4 x, y, z; };

float3 rotatedBy(Bones b, float3 v)
{
    return float3(mad(b.x.z, v.z, mad(b.x.y, v.y, b.x.x * v.x)),
                  mad(b.y.z, v.z, mad(b.y.y, v.y, b.y.x * v.x)),
                  mad(b.z.z, v.z, mad(b.z.y, v.y, b.z.x * v.x)));
}
float3 movedBy(Bones b, float3 v) { return rotatedBy(b, v) + float3(b.x.w, b.y.w, b.z.w); }

// Which bones an instance has: its own set, or the one the mesh names at byte `own`.
uint setOf(uint setsView, uint meshView, uint own, uint id)
{
    ByteAddressBuffer sets = ResourceDescriptorHeap[buf(setsView).slot], meshOwn = ResourceDescriptorHeap[buf(meshView).slot];
    const uint set = sets.Load(min(((65535u & id) << 2u) + buf(setsView).base, 0x7fffffc0u)), other = meshOwn.Load(own + buf(meshView).base);
    return set == 0xffffffffu ? other : set;
}

struct Hold { float4 weights; uint4 bones; };
Hold holdOf(uint weights, uint boneStream, uint index)
{
    const uint at = streamAddress(boneStream, index);
    Hold h;
    h.weights = float4(unorm8(weights & 255u), unorm8((weights >> 8u) & 255u), unorm8((weights >> 16u) & 255u), unorm8(weights >> 24u));
    if ((boneStream & 15u) == 5u) {
        const uint n = vertexData.Load(at);
        h.bones = uint4(n & 255u, (n >> 8u) & 255u, (n >> 16u) & 255u, n >> 24u);
    } else {
        h.bones = vertexData.Load4(at);
    }
    h.bones &= 4095u;
    return h;
}

Bones boneOf(ByteAddressBuffer rows, uint base, uint number)
{
    const uint at = number * 48u, limit = 0x7fffffc0u - base;
    Bones b;
    b.x = rows.Load<float4>(min(at, limit) + base);
    b.y = rows.Load<float4>(min(at + 16u, limit) + base);
    b.z = rows.Load<float4>(min(at + 32u, limit) + base);
    return b;
}
Bones begun(Bones b, float weight)
{
    b.x *= weight;
    b.y *= weight;
    b.z *= weight;
    return b;
}
Bones added(Bones sum, Bones b, float weight)
{
    sum.x = mad(b.x, weight, sum.x);
    sum.y = mad(b.y, weight, sum.y);
    sum.z = mad(b.z, weight, sum.z);
    return sum;
}

// The first bone without weight ends the sum. Both frames' bones are read together.
struct Pose {
    Bones now;
#ifdef LAST_FRAME
    Bones then;
#endif
};
#ifdef LAST_FRAME
#define BONE(n) { const Bones a = boneOf(rows, base, sets.x + h.bones[n]), b = boneOf(rows, base, sets.y + h.bones[n]); p.now = added(p.now, a, h.weights[n]); p.then = added(p.then, b, h.weights[n]); }
#else
#define BONE(n) { p.now = added(p.now, boneOf(rows, base, sets.x + h.bones[n]), h.weights[n]); }
#endif
Pose poseOf(Hold h, uint2 sets, uint bonesView)
{
    ByteAddressBuffer rows = ResourceDescriptorHeap[buf(bonesView).slot];
    const uint base = buf(bonesView).base;
    Pose p;
    p.now = boneOf(rows, base, sets.x + h.bones[0]);
#ifdef LAST_FRAME
    p.then = begun(boneOf(rows, base, sets.y + h.bones[0]), h.weights[0]);
#endif
    p.now = begun(p.now, h.weights[0]);
    [branch] if (abs(h.weights[1]) > 0.0f) {
        BONE(1)
        [branch] if (abs(h.weights[2]) > 0.0f) {
            BONE(2)
            [branch] if (abs(h.weights[3]) > 0.0f)
                BONE(3)
        }
    }
    return p;
}
#endif

// ---- What the group hands on.

// Retain form 0's one-degenerate-triangle fallback for invalid counts, and its leftovers for triangles
// that no piece has.
uint3 trianglesOf(Part p, uint leftover, uint vertexCount, bool invalid)
{
    const uint packed = select(p.hasTriangle, p.packedTriangle, leftover);
    const uint3 indices = (packed >> uint3(0, 10, 20)) & 1023u;
    const bool valid = !invalid & (asint(packed) >= 0) & all(indices < vertexCount);
    return valid ? indices : uint3(0, 0, 0);
}
