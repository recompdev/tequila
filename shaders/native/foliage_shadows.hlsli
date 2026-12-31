// The foliage of props in the shadow maps. Five programs of one kind:
//
//   55157e536826fe12   props that stand still
//   93b71ecaee341239   FLUTTERS: their leaves flutter, too
//   9b330a4c15bc3e97   SKINNED: props with bones
//   ff2afa5e9a460ff0   both
//   910b4be059bfb28f   both, seen from a LAMP: it hands on places relative to that
//
// MESH_VIEW: where the view of the mesh's own numbers stands in its table. The others follow it.
cbuffer CB0 : register(b0, space0) { uint4 root[5]; };
SamplerState nearest : register(s0, space0);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer vertexData : register(t3, space1);
ByteAddressBuffer windData : register(t128, space1);
ByteAddressBuffer volumes : register(t0, space2);
ByteAddressBuffer gusts : register(t1, space2);
Texture2D<float4> noise : register(t2, space2);
Texture1D<float4> curve : register(t3, space2);
Texture2D<float4> gustMap : register(t4, space2);
Texture3D<float4> nearFlow : register(t5, space2);
Texture3D<float4> turbulence : register(t6, space2);
Texture2D<float4> waveMap : register(t7, space2);
Texture3D<float4> midFlow : register(t8, space2);
Texture3D<float4> fineFlow : register(t9, space2);
Texture2D<float4> swellMap : register(t10, space2);
Texture3D<float4> wideFlow : register(t11, space2);

#ifdef LAMP
static const uint BONES = 20u, KINDS = 100u, DETAILS = 200u, TIMES = 220u, TILES = 296u, LISTS = 344u, PATCHES = 356u, GROUND = 588u;
#else
static const uint BONES = 8u, KINDS = 60u, DETAILS = 128u, TIMES = 144u, TILES = 192u, LISTS = 232u, PATCHES = 236u, GROUND = 376u;
#endif
// These hand on so little that a card holds no fewer groups for what sixteen instances share.
#define SHARERS 16u
#include "foliage_mesh.hlsli"

struct Output {
    precise float4 pos : SV_Position;
#ifdef LAMP
    float3 t0 : TEXCOORD0;
    float2 t1 : TEXCOORD1;
#else
    float2 t0 : TEXCOORD0;
    float4 color : COLOR0;
#endif
};

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Output verts[128], out indices uint3 tris[128])
{
    const uint rootOffset = root[4u].y;
    const uint4 tables = root[2u + rootOffset], draw = root[3u + rootOffset];
    const uint viewBits = root[4u + rootOffset].z;
    const uint sceneTable = (tables.x >> 5u) << 2u, meshTable = (tables.y >> 5u) << 2u, constantsView = (tables.z >> 5u) << 2u;

    // The mesh's table.
    const uint recordView = descriptors.Load(meshTable);
    const uint4 t0 = descriptors.Load4(meshTable + MESH_VIEW), t16 = descriptors.Load4(meshTable + MESH_VIEW + 16u);
    const uint meshletView = t0.z, eyeView = t0.w;
    Views views;
    views.mesh = t0.x;
    views.rowsNow = t0.y;
#ifdef SKINNED
    const uint skinView = descriptors.Load(meshTable + 4u), setView = t16.x, maskView = t16.z;
    views.list = t16.y;
#ifdef LAMP
    const uint2 seen = descriptors.Load2(meshTable + 44u);
    const uint lampView = seen.x;
    views.camera = seen.y;
#else
    views.camera = descriptors.Load(meshTable + MESH_VIEW + 32u);
#endif
#else
    const uint maskView = t16.y;
    views.list = t16.x;
    views.camera = t16.w;
#endif

    const uint4 streams = vertexData.Load4(0u);
#ifdef SKINNED
    const uint3 boneStreams = vertexData.Load3(24u);
    const uint bonesView = descriptors.Load(sceneTable + BONES);
#endif
    const float4 least = vertexData.Load<float4>(96u), size = vertexData.Load<float4>(112u);
    const Part part = partOf(tid, group.x, draw, sceneTable, meshletView);
    const uint index = part.index;
    uint kind;
#ifdef LAMP
    ByteAddressBuffer lamp = ResourceDescriptorHeap[buf(lampView).slot];
    const uint lampBase = cbv(lampView).base;
    const bool blows = blowsOn(views.mesh, sceneTable, kind) & !(lamp.Load<float>(lampBase + 420u) < 0.0f);
#else
    const bool blows = blowsOn(views.mesh, sceneTable, kind);
#endif
    // The first two lanes take the two winds of the first instance, the next two those of the second.
    // In a packed group of more instances each lane works for its own vertex.
    const bool shares = blows & (part.slots <= PLACES);
    uint2 counts = uint2(part.waveVertices, part.waveTriangles);
    if (shares) {
        if (tid == 0u)
            sharedCounts = counts;
        const uint slot = tid / JOBS;
        if (slot < part.slots) {
            const uint instance = part.single ? part.piece.instance : pieceOf(part.first + slot, part.single, draw, sceneTable, part.meshletCount).instance;
            shareWind(slot, tid % JOBS, standingOf(numberOf(instance, views.list), views),
                      sceneOf(sceneTable, recordView, constantsView, views.camera, eyeView, viewBits, kind));
        }
        GroupMemoryBarrierWithGroupSync();
        counts = sharedCounts;
    }

    Output vertex = (Output)0;
    // What form 0 leaves in the vertices and triangles no piece has.
    uint leftover;
#if defined(LAMP)
    vertex.t1 = asfloat(uint2(part.primitiveSlot, part.vertexStart));
    leftover = part.unused;
#elif defined(SKINNED) && defined(FLUTTERS)
    vertex.t0 = asfloat(uint2(part.primitiveSlot, part.vertexStart));
    vertex.color.xy = asfloat(uint2(part.unused, part.triangles));
    leftover = part.piece.instance;
#elif defined(FLUTTERS)
    vertex.t0.x = asfloat(part.triangles);
    vertex.color.y = asfloat(part.single ? 0u : part.unused);
    leftover = part.primitiveSlot;
#else
    vertex.t0 = asfloat(uint2(part.single ? 0u : part.unused, part.primitiveSlot));
#ifndef SKINNED
    vertex.color.x = asfloat(part.triangles);
#endif
    leftover = part.doubled;
#endif
    if (part.hasVertex) {
#ifdef FLUTTERS
        const float3 colour = colourOf(streams.y, index);
#else
        const float4 colour = colourAlphaOf(streams.y, index);
#endif
        const float3 place = localOf(streams.x, index, least, size);
        const uint number = uint(mad(255.0f, colour.x, 0.5f));

        Shifts moved = (Shifts)0;
        Swayed wind = (Swayed)0;
        bool windy = false;
        if (shares) {
            wind = sharedWind(part.vertexSlot);
            windy = (wind.seeds.x & WINDY) != 0u;
            if (windy)
                moved = swayedBy(wind, place, number, recordView, sceneTable);
        } else if (blows) {
            const Standing it = standingOf(numberOf(part.piece.instance, views.list), views);
            windy = it.windy;
            if (windy)
                moved = swayedAlone(it, sceneOf(sceneTable, recordView, constantsView, views.camera, eyeView, viewBits, kind),
                                    place, number, recordView, sceneTable, wind);
        }

        // What the walk does not need is read behind it: its registers would keep other groups from running.
        const uint id = numberOf(part.piece.instance, views.list);
#ifdef SKINNED
        const uint weights = vertexData.Load(streamAddress(boneStreams.x, index));
#endif
#ifdef FLUTTERS
        Directions d = directionsOf(vertexData.Load(streamAddress(streams.z, index)));
#endif
        float3 now = place;
#ifdef SKINNED
        const Pose pose = poseOf(holdOf(weights, boneStreams.z, index), setOf(setView, skinView, 48u, id), bonesView);
        now = movedBy(pose.now, place);
#ifdef FLUTTERS
        d.normal = rotatedBy(pose.now, d.normal);
#ifndef LAMP
        d.tangent = rotatedBy(pose.now, d.tangent);
#endif
#endif
#endif
#ifdef FLUTTERS
        if (windy)
            moved = flutterOf(moved, colour.y, colour.z, d.tangent, bitangentOf(d), d.normal, wind, constantsView, sceneTable);
#endif
        now = now + moved.now;

        ByteAddressBuffer camera = ResourceDescriptorHeap[buf(views.camera).slot];
        const uint cameraBase = cbv(views.camera).base;
        const float4 eye = camera.Load<float4>(cameraBase + 208u);
        const Place at = placeOf(views.rowsNow, id, eye);
        float3 world = mad(now.z, at.z.xyz, mad(now.y, at.y.xyz, now.x * at.x.xyz)) + at.at;
        ByteAddressBuffer masks = ResourceDescriptorHeap[buf(maskView).slot];
        const uint hidden = masks.Load((((65535u & id) >> 5u) << 2u) + buf(maskView).base) & (1u << (id & 31u));
#ifdef LAMP
        // From the camera's cell to the lamp's place.
        const float3 stands = lamp.Load<float3>(lampBase + 400u);
        const float2 turns = trunc(0.03125f * stands.xy);
        world = float3(mad(-32.0f, turns - cellOf(eye.w), mad(32.0f, turns, (eye.xy + world.xy) - stands.xy)), world.z - (stands.z - eye.z));
        const float4 c0 = lamp.Load<float4>(lampBase + 464u), c1 = lamp.Load<float4>(lampBase + 480u);
        const float4 c2 = lamp.Load<float4>(lampBase + 496u), c3 = lamp.Load<float4>(lampBase + 512u);
#else
        const float4 c0 = camera.Load<float4>(cameraBase + 352u), c1 = camera.Load<float4>(cameraBase + 368u);
        const float4 c2 = camera.Load<float4>(cameraBase + 384u), c3 = camera.Load<float4>(cameraBase + 400u);
#endif
        precise float4 clip = c3 + mad(c2, world.z, mad(c1, world.y, c0 * world.x));

        vertex.pos = select(hidden != 0u, float4(0, 0, 0, 1), clip);
#ifdef LAMP
        vertex.t0 = world;
        vertex.t1 = coordinateOf(streams.w, index, size.w);
#else
        vertex.t0 = coordinateOf(streams.w, index, size.w);
#endif
#if defined(LAMP)
#elif defined(FLUTTERS)
        vertex.color = float4(colour, asfloat(0x3b808081u) * float((id >> 16u) & 255u));
#else
        vertex.color = colour;
#endif
#if defined(SKINNED) && defined(FLUTTERS) && !defined(LAMP)
        leftover = asuint(vertex.color.w);
#else
        leftover = hidden;
#endif
    }

    const bool invalid = any(counts == 0u) | any(counts > 128u);
    const uint vertexCount = select(invalid, 1u, counts.x), triangleCount = select(invalid, 1u, counts.y);
    SetMeshOutputCounts(vertexCount, triangleCount);
    if (tid < triangleCount)
        tris[tid] = trianglesOf(part, leftover, vertexCount, invalid);
    if (!invalid & (tid < vertexCount))
        verts[tid] = vertex;
}
