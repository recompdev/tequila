// 2ee026ab4e20bbd5, mesh. Position, camera-relative place and one UV; one meshlet or several small ones a group.
// BINDS: 8e7ba5cea4cf663d
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -nologo -WX -Qstrip_reflect -Fo 2ee026ab4e20bbd5.mesh.dxil shaders/native/2ee026ab4e20bbd5.mesh.hlsl
//
// Against form 0: what does not hang on the meshlet is read beside its description, the words of the
// triangle and of the vertex are read together before any branch, each triangle is written once, and
// a quotient of thread numbers is one float division. Every user-data row keeps its zero (USER_ZERO, #2811).
// Meshlets put together in one group are alike. Were they not, a slot past the end of its own
// meshlet would give an empty triangle and a zero vertex, where form 0 gives leftover registers.
//
// Groups of one meshlet and of several look for theirs in branches of their own, and have to. With one
// slot for both, a sum with a quotient of the thread's number, NVIDIA's 621.14 loses that slot where the
// draw has no list: every group then drew piece 0 of instance 0, or whatever the register held.
//
// Sums and products of places are mad(): one rounding, as in form 0. A plain operator could be reordered
// with its neighbours, and `precise` would reach every FMad before it, which form 0 leaves free.
cbuffer Roots : register(b0, space0) { uint4 c[5]; }
cbuffer Rows : register(b128, space1) { float4 k[4096]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer vertices_ : register(t3, space1);
ByteAddressBuffer meshlets : register(t0, space2);
ByteAddressBuffer lists : register(t2, space2);
ByteAddressBuffer transforms : register(t1, space2);

static const uint LIMIT = 2147483584u;

struct Vertex {
    float4 pos : SV_Position;
    float3 at : TEXCOORD0;
    float2 uv : TEXCOORD1;
};

struct Buf {
    uint slot, base;
};
Buf buf(uint w, uint shift) {
    const bool raw = (int)w < 0;
    Buf b;
    b.slot = min(raw ? 606783u : w & 268435455u, 999999u);
    b.base = raw ? w << 4 : shift;
    return b;
}
Buf buf(uint w) { return buf(w, (w >> 26) & 12); }

uint bits7(uint x, uint from) { return (x >> from) & 127; }
uint place(uint head, uint vtx) { return ((head >> 3) & 60) * vtx + ((head >> 7) & 33554428u); }

// Both are at most 128. The half keeps the quotient 1/256 and more from the next
// integer, so that the rounding of the division never shows.
uint ratio(uint x, uint by) { return (uint)(((float)x + 0.5) / (float)by); }

float4 plus(float4 x, float4 y) { return mad(-x, -1, y); }
float3 plus(float3 x, float3 y) { return mad(-x, -1, y); }
float2 plus(float2 x, float2 y) { return mad(-x, -1, y); }
float3 minus(float3 x, float3 y) { return mad(y, -1, x); }
float2 minus(float2 x, float2 y) { return mad(y, -1, x); }
float4 times(float4 x, float y) { return mad(x, y, -0.0); }
float3 times(float3 x, float y) { return mad(x, y, -0.0); }
float2 times(float2 x, float y) { return mad(x, y, -0.0); }

// The word of the culled list for this meshlet, negative where there is none.
int listed(uint cmd, uint shifts, uint user, uint slot, inout uint total) {
    uint at, view;
    if (cmd & 0x08000000) {
        const uint w = lists.Load(((cmd << 2) & 536870908u) + ((shifts >> 24) & 12));
        if (cmd >> 29) {
            total = w >> 15;
            slot = min(total - 1, slot);
        }
        if ((w & 32767) == 32767) return -1;
        const Buf b = buf(tables.Load(((user >> 5) << 2) + 200));
        ByteAddressBuffer views = ResourceDescriptorHeap[b.slot];
        view = min(views.Load(b.base + 2040) & 134217727u, 606782u);
        at = ((w & 32767) << 4) + slot;
    } else {
        view = cmd & 1023;
        at = ((cmd >> 6) & 2097136u) + slot;
    }
    Buffer<float4> list = ResourceDescriptorHeap[view];
    return asint(list[min(at, 134217727u)].x);
}

// Which meshlet of which instance: x and y. By the list, or counted through the pieces of one instance after the other.
uint2 found(uint cmd, uint shifts, uint user, uint slot, uint pieces, inout uint total) {
    int word = -1;
    [branch] if (cmd & 0x10000000) word = listed(cmd, shifts, user, slot, total);
    const uint instance = slot / max(pieces, 1u);
    return select(word >= 0, uint2((uint)word & 65535u, (uint)word >> 16), uint2(slot - instance * pieces, instance));
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID,
          out vertices Vertex verts[128], out indices uint3 tris[128]) {
    const uint zero = c[4].y;
    const uint2 user = c[2 + zero].xy;
    const uint cmd = c[3 + zero].y;
    const uint shifts = c[4 + zero].z;
    const uint merge = cmd >> 29;
    const uint mesh = (shifts >> 28) & 12;
    const uint table = (user.y >> 5) << 2;

    // The same for every thread of the draw.
    const uint4 head = meshlets.Load4(mesh);
    const uint2 perInstance = tables.Load2(table + 12);
    const uint viewWord = tables.Load(table + 28);
    const uint4 streams = vertices_.Load4(0);
    const float4 low = vertices_.Load<float4>(96), scale = vertices_.Load<float4>(112);

    // The meshlet of this thread's vertex and triangle, counted from the first of the group.
    const uint pieces = head.x & 131071u;
    uint first = group.x & 33554431u, ofVertex = 0, ofTriangle = 0, total = 0;
    uint2 mine;
    [branch] if (merge == 0) {
        mine = found(cmd, shifts, user.x, first, pieces, total);
    } else {
        first <<= merge;
        ofVertex = ratio(tid, bits7(head.w, 0) + 1);
        ofTriangle = ratio(tid, bits7(head.w, 7) + 1);
        mine = found(cmd, shifts, user.x, first + ofVertex, pieces, total);
    }

    const uint2 desc = meshlets.Load2(mesh + 12 + (mine.x << 4));
    const Buf ids = buf(perInstance.x), hides = buf(perInstance.y);
    ByteAddressBuffer idData = ResourceDescriptorHeap[ids.slot];
    const uint id = idData.Load(min(mine.y << 2, LIMIT - ids.base) + ids.base);

    // Both words at once and before every branch: a thread whose number is past the end reads one in vain.
    const uint start = ((head.x << 4) & 2097136u) | 12u;
    const uint nv = bits7(desc.x, 0) + 1, np = bits7(desc.x, 7) + 1;
    const uint triangleAt = start + (((((desc.x << 1) & 65536u) | (desc.y >> 16)) + tid - np * ofTriangle) << 2);
    const uint vertexAt = start + (head.y << 2)
                        + (((((desc.x << 2) & 65536u) | (desc.y & 65535u)) + tid - nv * ofVertex) << 1);
    const uint corners = meshlets.Load(min(triangleAt, LIMIT - mesh) + mesh);
    const uint pair = meshlets.Load(min(mesh + (vertexAt & 0x7ffffffc), LIMIT));

    uint verticesHere = nv, trianglesHere = np;     // what this thread's meshlet gives,
    uint numVertices = nv, numTriangles = np;       // and what the group declares
    bool none = false;
    [branch] if (merge != 0) {
        const uint n = min(first + (1u << merge), total) - first;
        verticesHere = n * nv;
        trianglesHere = n * np;
        numVertices = WaveReadLaneFirst(verticesHere);
        numTriangles = WaveReadLaneFirst(trianglesHere);
        none = numVertices - 1 >= 128 || numTriangles - 1 >= 128;
    }

    SetMeshOutputCounts(none ? 1 : numVertices, none ? 1 : numTriangles);
    if (none) {
        if (tid == 0) tris[tid] = uint3(0, 0, 0);
        return;
    }
    if (tid < numTriangles) {
        uint3 t = uint3(0, 0, 0);
        if (tid < trianglesHere) {
            t = uint3(bits7(corners, 0), bits7(corners, 7), bits7(corners, 14)) + nv * ofTriangle;
            t = all(t < numVertices) ? t : uint3(0, 0, 0);
        }
        tris[tid] = t;
    }
    if (tid >= numVertices) return;

    Vertex v = (Vertex)0;
    if (tid < verticesHere) {
        const uint vtx = (vertexAt & 2) ? pair >> 16 : pair & 65535u;

        // Two floats, or two shorts in one word. The second read stays inside the vertex.
        const uint2 p = vertices_.Load2(place(streams.x, vtx));
        const uint uvAt = place(streams.w, vtx);
        const bool whole = (streams.w & 15) == 2;
        const uint u0 = vertices_.Load(uvAt), u1 = vertices_.Load(uvAt + select(whole, 4u, 0u));

        // (These rows before the branches cost more in registers than the wait for them.)
        ByteAddressBuffer hideData = ResourceDescriptorHeap[hides.slot];
        const bool hidden = (hideData.Load(hides.base + ((id >> 3) & 8188)) >> (id & 31)) & 1;
        const uint row = ((id & 65535u) << 6) + ((shifts >> 26) & 12);
        const float4 m0 = transforms.Load<float4>(row);
        const float4 m1 = transforms.Load<float4>(row + 16);
        const float4 m2 = transforms.Load<float4>(row + 32);
        const Buf view = buf(viewWord, 0);
        ByteAddressBuffer viewData = ResourceDescriptorHeap[view.slot];
        const float4 origin = asfloat(viewData.Load4(view.base + 208));

        const float3 xyz = mad(float3(uint3(p.x >> 8, (p.x & 255) | ((p.y << 8) & 16776960u), p.y >> 16)),
                               scale.xyz, low.xyz);
        const uint order = asuint(low.w);
        const float3 local = select(order == 0, xyz.zyx, select(order == 1, xyz.yzx, xyz));

        // Rounding is symmetric and the two products add up to exactly 1 at 32767:
        // only -32768 needs a limit.
        const float2 s = float2((int)(u0 << 16) >> 16, (int)u0 >> 16);
        precise float2 uv = s * 3.05175781e-05 + s * 9.31350996e-10;
        v.uv = select(whole, asfloat(uint2(u0, u1)), scale.w * max(uv, -1));

        const float3 turned = mad(local.z, m2.xyz, mad(local.y, m1.xyz, times(m0.xyz, local.x)));

        // The place less the camera's, taken through an origin and 32 m tiles in x and y.
        const float2 tile = float2((int)(asuint(origin.w) << 16) >> 16, asint(origin.w) >> 16);
        const float3 camera = k[25 + zero].xyz, base = float3(m0.w, m1.w, m2.w);
        const float2 cell = trunc(times(base.xy, 0.03125)), cameraCell = trunc(times(camera.xy, 0.03125));
        const float3 fromOrigin = minus(base, origin.xyz);
        const float2 inTile = mad(32, minus(cell, tile), mad(-32, cell, fromOrigin.xy));
        const float3 moved = plus(turned, float3(inTile, fromOrigin.z));
        const float2 xy = minus(plus(moved.xy, origin.xy), camera.xy);
        v.at.xy = mad(-32, minus(cameraCell, tile), mad(32, cameraCell, xy));
        v.at.z = minus(moved, minus(camera, origin.xyz)).z;

        const float4 clip = plus(k[32 + zero], mad(k[31 + zero], v.at.z, mad(k[30 + zero], v.at.y, times(k[29 + zero], v.at.x))));
        v.pos = select(hidden, float4(0, 0, 0, 1), clip);
    }
    verts[tid] = v;
}
