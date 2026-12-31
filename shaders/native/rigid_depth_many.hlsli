// The depth of rigid things in lists: the title's MS_VS_CascadeShadows_drawTexture. A group draws one piece of one thing,
// or up to 128 small things with one piece each. An entry says
//   SHIFTS         the word with the byte shifts of the raw views
//   THINGS         the entry in table 1 of the things' numbers; the next one has a bit for each that is hidden
//   TEXTURED       a texture coordinate is handed on, too
//
// The title puts every vertex of a hidden thing into one point. Here a hidden thing is left out like one beyond the
// picture, and those that stay close up: the card gets neither their vertices nor their triangles.
#define STREAM t2
#include "rigid.hlsli"

ByteAddressBuffer mesh : register(t0, space2);
ByteAddressBuffer places : register(t1, space2);
ByteAddressBuffer records : register(t2, space2);
cbuffer Camera : register(b128, space1) { float4 camera[26]; }

struct Out {
    precise float4 pos : SV_Position;
#ifdef TEXTURED
    float2 uv : TEXCOORD0;
#endif
    float4 colour : COLOR0;
};

// The place of the bit that has n set ones below it.
uint nthOf(uint mask, uint n) {
    uint at = 0;
    [unroll] for (uint half_ = 16; half_ != 0; half_ >>= 1) {
        const uint below = countbits((mask >> at) & ((1u << half_) - 1));
        if (n >= below) {
            n -= below;
            at += half_;
        }
    }
    return at;
}
// i / n for whole numbers up to 128: the half keeps the quotient away from the whole numbers rounding could miss.
uint share(uint i, float each) { return (uint)(((float)i + 0.5) * each); }

[numthreads(LANES, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint command = c[3].x, pack = command >> 29, shift = (SHIFTS >> 28) & 12, first = (group.x & 33554431u) << pack;
    const uint2 head = mesh.Load2(shift), named = tables.Load2(((c[2].y >> 5) << 2) + THINGS * 4);
    const uint record = records.Load(((command << 2) & 536870908u) + ((SHIFTS >> 24) & 12));
    const uint shared_ = tables.Load(((c[2].x >> 5) << 2) + 128);
    const uint4 h = vertices_.Load4(0);
    const float4 lo = vertices_.Load<float4>(96), scale = vertices_.Load<float4>(112);
    const Buf ids = buf(named.x), hides = buf(named.y);
    Rows v;
    v.x = camera[22];
    v.y = camera[23];
    v.z = camera[24];
    v.w = camera[25];

    // The list the draw's things stand in, if any, and where in it this group begins.
    uint limit = 0, slot = command & 1023, from = (command >> 6) & 2097136u;
    bool listed = (command >> 28 & 1) != 0;
    [branch] if ((command >> 27 & 3) == 3) {
        limit = record >> 15;
        listed = (record & 32767) != 32767;
        slot = min(buf(shared_).L(2040) & 134217727u, 606782u);
        from = (record & 32767) << 4;
    }
    // (Of more than 32 things a group none has a triangle: 128 vertices leave each less than three.)
    const uint many = pack == 0 ? 1 : min(first + (1u << pack), limit) - first, mine = pack == 0 ? 0 : tid;

    // Each thread looks at one of them: where it is, and whether it is hidden or beyond the picture.
    uint piece = 0, seen = 0;
    Rows m = (Rows)0;
    [branch] if (mine < many && pack < 6) {
        const uint number = first + mine;
        uint item = 0xffffffff;
        [branch] if (listed) {
            Buffer<float4> list = ResourceDescriptorHeap[slot];
            item = asuint(list[min(from + number, 134217727u)].x);
        }
        uint thing = item >> 16;
        piece = item & 65535;
        [branch] if ((int)item < 0) {
            piece = number % (head.x & 131071u);
            thing = number / (head.x & 131071u);
        }
        const uint id = ids.L(min(thing << 2, LIMIT - ids.base)), at = ((id & 65535) << 6) + ((SHIFTS >> 26) & 12);
        const uint hidden = (hides.L(bits(id, 5, 11) << 2) >> (id & 31)) & 1;
        m = seenFrom(places.Load<float4>(at), places.Load<float4>(at + 16), places.Load<float4>(at + 32), camera[13]);
        seen = hidden != 0 || beyond(m, v, lo, scale.xyz) ? 0 : 1u << mine;
    }
    seen = WaveActiveBitOr(seen);

    Piece p = (Piece)0;
    uint nv = 0, np = 0, outside = 15, k;
    Out o[TURNS];
    [branch] if (seen != 0) {
        p = pieceFrom(head, mesh.Load2(min(12 + (WaveReadLaneFirst(piece) << 4), LIMIT - shift) + shift));
        const bool fits = many * p.nv <= 128 && many * p.np <= 128;
        nv = fits ? countbits(seen) * p.nv : 0;
        np = fits ? countbits(seen) * p.np : 0;
        uint numberAt[TURNS], numbers[TURNS], whose[TURNS];
        uint2 xyz[TURNS];
        uint4 colour[TURNS];
#ifdef TEXTURED
        uint2 uv[TURNS];
#endif
        const float each = rcp((float)p.nv);
        [unroll] for (k = 0; k < TURNS; k++) {
            // (Vertex 0 where there is none, for no place is safe to read but a vertex's.)
            const uint i = tid * TURNS + k < nv ? tid * TURNS + k : 0, nth = share(i, each);
            whose[k] = nthOf(seen, nth);
            numberAt[k] = p.vertexAt + ((i - nth * p.nv) << 1);
            numbers[k] = mesh.Load(shift + (numberAt[k] & ~3u));
        }
        [unroll] for (k = 0; k < TURNS; k++) {
            const uint vtx = (numberAt[k] & 2) ? numbers[k] >> 16 : numbers[k] & 65535u;
            xyz[k] = xyzWords(h.x, vtx);
            colour[k] = colourWords(h.y, vtx);
#ifdef TEXTURED
            uv[k] = uvWords(h.w, vtx);
#endif
        }
        [unroll] for (k = 0; k < TURNS; k++) {
            const float3 q = localFrom(xyz[k], lo, scale.xyz);
            const float3 x = WaveReadLaneAt(m.x.xyz, whose[k]), y = WaveReadLaneAt(m.y.xyz, whose[k]);
            const float3 z = WaveReadLaneAt(m.z.xyz, whose[k]), w = WaveReadLaneAt(m.w.xyz, whose[k]);
            precise float3 at = w + mad(z, q.z, mad(y, q.y, x * q.x));
            precise float4 clip = v.w + mad(v.z, at.z, mad(v.y, at.y, v.x * at.x));
            o[k].pos = clip;
#ifdef TEXTURED
            o[k].uv = uvFrom(h.w, uv[k], scale.w);
#endif
            o[k].colour = colourFrom(h.y, colour[k]);
            if (tid * TURNS + k < nv) outside &= sidesOf(clip);
        }
    }
    const bool none = WaveActiveBitAnd(outside) != 0;
    SetMeshOutputCounts(none ? 0 : nv, none ? 0 : np);
    if (none) return;
    const float each = rcp((float)p.np);
    [unroll] for (k = 0; k < TURNS; k++) {
        const uint i = tid * TURNS + k;
        if (i < np) {
            const uint nth = share(i, each), at = ((i - nth * p.np) << 2) + p.triAt;
            tris[i] = indicesOf(mesh.Load(min(at, LIMIT - shift) + shift), p.nv) + nth * p.nv;
        }
        if (i < nv) verts[i] = o[k];
    }
}
