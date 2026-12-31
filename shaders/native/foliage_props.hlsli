// The foliage of props as the pictures' buffers want it, with where each vertex was in the last frame:
// adc5c689b0552cc2 (props that stand still) and, SKINNED, 89a622617919c92a (with bones).
#define LAST_FRAME
#define FLUTTERS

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
Texture2D<float4> swellMap : register(t8, space2);
Texture3D<float4> midFlow : register(t9, space2);
Texture3D<float4> fineFlow : register(t10, space2);
Texture3D<float4> wideFlow : register(t11, space2);
Texture3D<float4> nearFlowThen : register(t12, space2);
Texture3D<float4> midFlowThen : register(t13, space2);
Texture3D<float4> wideFlowThen : register(t14, space2);
Texture3D<float4> fineFlowThen : register(t15, space2);

static const uint BONES = 20u, KINDS = 100u, DETAILS = 200u, TIMES = 220u, GUSTS_THEN = 248u, TILES = 296u, LISTS = 344u, PATCHES = 356u, GROUND = 588u;
#include "foliage_mesh.hlsli"

struct Output {
    precise float4 pos : SV_Position;
    float4 t0 : TEXCOORD0;
    float3 t1 : TEXCOORD1;
    float color3 : COLOR3;
    float3 t11 : TEXCOORD11;
    float3 t2 : TEXCOORD2;
    float3 t3 : TEXCOORD3;
    float3 t4 : TEXCOORD4;
    nointerpolation uint t5 : TEXCOORD5;
    float4 color1 : COLOR1;
    float4 t6 : TEXCOORD6;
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
    const uint4 t0 = descriptors.Load4(meshTable), t16 = descriptors.Load4(meshTable + 16u), t32 = descriptors.Load4(meshTable + 32u);
    const uint recordView = t0.x;
    Views views;
    views.rowsThen = t0.z;
    views.mesh = t0.w;
#ifdef SKINNED
    const uint skinView = t0.y, setsThen = t16.x, meshletView = t16.z, eyeView = t16.w, setsNow = t32.x, maskView = t32.z;
    views.rowsNow = t16.y;
    views.list = t32.y;
    views.camera = descriptors.Load(meshTable + 48u);
#else
    const uint meshletView = t16.y, eyeView = t16.z, maskView = t32.x;
    views.rowsNow = t16.x;
    views.list = t16.w;
    views.camera = t32.z;
#endif

    const uint4 streams = vertexData.Load4(0u);
    const uint secondStream = vertexData.Load(48u);
#ifdef SKINNED
    const uint3 boneStreams = vertexData.Load3(24u);
    const uint bonesView = descriptors.Load(sceneTable + BONES);
#endif
    const float4 least = vertexData.Load<float4>(96u), size = vertexData.Load<float4>(112u);
    const Part part = partOf(tid, group.x, draw, sceneTable, meshletView);
    const uint index = part.index;
    uint kind;
    const bool blows = blowsOn(views.mesh, sceneTable, kind);
    // The first four lanes take the four winds of the first instance, the next four those of the second.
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
    // What form 0 leaves in the vertices no piece has.
    vertex.t0 = asfloat(uint4(part.primitiveSlot, part.vertexStart, part.unused, part.triangles));
#ifdef SKINNED
    uint leftover = part.piece.instance;
#else
    uint leftover = 0u;
#endif
    if (part.hasVertex) {
        const float3 colour = colourOf(streams.y, index);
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
        const uint directions = vertexData.Load(streamAddress(streams.z, index));
        const uint second = vertexData.Load(streamAddress(secondStream, index));
#ifdef SKINNED
        const uint weights = vertexData.Load(streamAddress(boneStreams.x, index));
#endif
        Directions d = directionsOf(directions);
        float3 now = place, then = place;
#ifdef SKINNED
        {
            const uint2 sets = uint2(setOf(setsNow, skinView, 48u, id), setOf(setsThen, skinView, 52u, id));
            const Pose pose = poseOf(holdOf(weights, boneStreams.z, index), sets, bonesView);
            now = movedBy(pose.now, place);
            then = movedBy(pose.then, place);
            d.normal = rotatedBy(pose.now, d.normal);
            d.normal = mul0(d.normal, rsqrt(len2(d.normal)));
            d.tangent = rotatedBy(pose.now, d.tangent);
            d.tangent = mul0(d.tangent, rsqrt(len2(d.tangent)));
        }
#endif
        if (windy)
            moved = flutterOf(moved, colour.y, colour.z, d.tangent, bitangentOf(d), d.normal, wind, constantsView, sceneTable);
        now = moved.now + now;
        then = moved.then + then;

        const float2 uv = coordinateOf(streams.w, index, size.w);
        const Standing it = standingOf(id, views);
        ByteAddressBuffer rows = ResourceDescriptorHeap[buf(views.rowsNow).slot];
        const uint words = rows.Load(min(((65535u & id) << 6u) + 52u + buf(views.rowsNow).base, 0x7fffffc0u));
        const float3 world = mad(now.z, it.now.z.xyz, mad(now.y, it.now.y.xyz, now.x * it.now.x.xyz)) + it.now.at;
        const float3 before = mad(then.z, it.then.z.xyz, mad(then.y, it.then.y.xyz, then.x * it.then.x.xyz)) + it.then.at;
        const float3 normal = mad(d.normal.z, it.now.z.xyz, mad(d.normal.y, it.now.y.xyz, it.now.x.xyz * d.normal.x));
        const float3 tangent = mad(d.tangent.z, it.now.z.xyz, mad(d.tangent.y, it.now.y.xyz, it.now.x.xyz * d.tangent.x));

        ByteAddressBuffer masks = ResourceDescriptorHeap[buf(maskView).slot];
        const uint bit = 1u << (id & 31u), hidden = masks.Load((((65535u & id) >> 5u) << 2u) + buf(maskView).base) & bit;
        ByteAddressBuffer camera = ResourceDescriptorHeap[buf(views.camera).slot];
        const uint cameraBase = cbv(views.camera).base;
        const float3 v0 = camera.Load<float3>(cameraBase), v1 = camera.Load<float3>(cameraBase + 16u);
        const float3 v2 = camera.Load<float3>(cameraBase + 32u), v3 = camera.Load<float3>(cameraBase + 48u);
        const float4 c0 = camera.Load<float4>(cameraBase + 352u), c1 = camera.Load<float4>(cameraBase + 368u);
        const float4 c2 = camera.Load<float4>(cameraBase + 384u), c3 = camera.Load<float4>(cameraBase + 400u);
        const float4 d0 = camera.Load<float4>(cameraBase + 416u), d1 = camera.Load<float4>(cameraBase + 432u);
        const float4 d2 = camera.Load<float4>(cameraBase + 448u), d3 = camera.Load<float4>(cameraBase + 464u);
        ByteAddressBuffer eyes = ResourceDescriptorHeap[buf(eyeView).slot];
        const float2 jitter = eyes.Load<float2>(68u + buf(eyeView).base);
        precise float4 clip = c3 + mad(c2, world.z, mad(c1, world.y, c0 * world.x));
        const float4 clipThen = d3 + mad(d2, before.z, mad(d1, before.y, d0 * before.x));

        vertex.pos = select(hidden != 0u, float4(0, 0, 0, 1), clip);
        vertex.t0 = float4(uv, 1.0f, 1.0f);
        vertex.t1 = normal;
        vertex.color3 = asfloat(0x3b808081u) * float((id >> 16u) & 255u);
        vertex.t11 = v3 + mad(v2, world.z, mad(v1, world.y, v0 * world.x));
        vertex.t2 = tangent;
        vertex.t3 = float3(mad(tangent.y, normal.z, -(tangent.z * normal.y)),
                           mad(tangent.z, normal.x, -(tangent.x * normal.z)),
                           mad(tangent.x, normal.y, -(tangent.y * normal.x))) * d.hand;
        vertex.t4 = world;
        vertex.t5 = ((number << 16u) & 16711680u) | (65535u & id);
        vertex.color1 = float4(asfloat(0x3b808081u) * float3(uint3(words & 255u, (words >> 8u) & 255u, (words >> 16u) & 255u)),
                               select((words >> 31u) == 1u, asfloat(0x3c010204u) * float((words >> 24u) & 127u), 1.0f) * unorm8(second >> 24u));
        vertex.t6 = float4(jitter.x * (clipThen.x * 0.5f), jitter.y * (-0.5f * clipThen.y), clipThen.zw);
#ifdef SKINNED
        leftover = bit;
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
