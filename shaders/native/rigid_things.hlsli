
// Things out of a list, of which a small piece stands several times in a group: 9bfc2a16c35cb95b, 8f690b0f5dbbce02,
// 41746154e1045330 and 3a087a87f2a2ad3c. Each says what it hands on and where its words lie:
//   WITH_TINT     a colour out of a palette (its number at TINT_AT of the draw's words), else the vertex's own
//   WITH_SURFACE  a texture coordinate and a first direction (which rows move it: at SHIFT_AT of the material's words)
//   WITH_COLOUR   the thing's own colour
//   CAMERA_BOUND  the camera is b128, space1
//   drawWord(at), thingWord(table word, number)
ByteAddressBuffer thingsNow : register(t1, space2);
ByteAddressBuffer thingsThen : register(t2, space2);

struct Out {
    precise float4 pos : SV_Position;
#ifdef WITH_TINT
    float4 tint : COLOR1;
#else
    float4 own : COLOR0;
#endif
#ifdef WITH_SURFACE
    float2 uv : TEXCOORD0;
#ifdef WITH_COLOUR
    float scale : TEXCOORD9;
#endif
#endif
    float3 normal : TEXCOORD1;
#ifdef WITH_SURFACE
    float4 tangent : TEXCOORD4;
#endif
    float3 at : TEXCOORD3;
#ifdef WITH_COLOUR
    float4 colour : COLOR2;
#endif
    float4 prev : TEXCOORD10;
    nointerpolation float4 looks : TEXCOORD17;
};

#ifdef CAMERA_BOUND
Rows4 boundRows(uint at) {
    Rows4 v;
    v.x = camera[at];
    v.y = camera[at + 1];
    v.z = camera[at + 2];
    v.w = camera[at + 3];
    return v;
}
#endif

// Which piece of the mesh and which thing the n-th place of a draw stands for: the list says it, or the pieces of one
// thing after the other.
struct List {
    bool there;
    uint slot, base, last, total, pieces;
    uint wordAt(uint n) {
        Buffer<float4> list = ResourceDescriptorHeap[slot];
        return asuint(list[min(base + min(last, n), 134217727u)].x);
    }
    uint2 of(uint n) {
        uint w = ~0u;
        [branch] if (there) w = wordAt(n);
        [branch] if ((int)w >= 0) return uint2(w & 65535u, w >> 16);
        const uint q = n / pieces;
        return uint2(n - q * pieces, q);
    }
    void of4(uint4 n, out uint4 piece, out uint4 thing) {
        uint4 w = ~0u;
        [branch] if (there) w = uint4(wordAt(n.x), wordAt(n.y), wordAt(n.z), wordAt(n.w));
        piece = w & 65535u;
        thing = w >> 16;
        [branch] if (any((int4)w < 0)) {
            const uint4 q = n / pieces;
            piece = select((int4)w < 0, n - q * pieces, piece);
            thing = select((int4)w < 0, q, thing);
        }
    }
};
List listOf(uint cmd, uint head, uint a0) {
    List l;
    l.there = false;
    l.slot = l.base = l.total = 0;
    l.last = ~0u;
    l.pieces = head & 131071u;
    [branch] if (cmd & 268435456u) {
        [branch] if (cmd & 134217728u) {
            const uint w = drawWord((cmd << 2) & 536870908u), slot = buf(tables.Load(a0 + 200)).L(2040);
            if ((cmd >> 29) != 0) { l.total = w >> 15; l.last = l.total - 1; }
            l.there = (w & 32767u) != 32767u;
            l.base = (w & 32767u) << 4;
            l.slot = min(slot & 134217727u, 606782u);
        } else {
            l.there = true;
            l.base = (cmd >> 6) & 2097136u;
            l.slot = cmd & 1023;
        }
    }
    return l;
}

#ifdef WITH_SURFACE
// The two rows a texture coordinate is moved with, or none (shiftOf, out of a view of the draw's own).
Shift2 shiftIn(uint prop, float which) {
    Shift2 s;
    s.u = float3(1, 0, 0);
    s.v = float3(0, 1, 0);
    [branch] if (!(which < 0)) {
        const uint base = (c[4].z >> 22) & 12, at = (prop >> 16) * 96 + (uint)which * 12, limit = LIMIT - base;
        s.u = shifts.Load<float3>(min(at, limit) + base);
        s.v = shifts.Load<float3>(min(at + 48, limit) + base);
    }
    return s;
}
#endif

// The camera's place is a cell of 32 and what is over.
float inCell(float at, float eye, float cell) {
    const float n = trunc(0.03125 * at);
    return mad(32, n - cell, mad(-32, n, at - eye));
}
struct Rigid3 {
    float4 x, y, z;
    float3 origin(float4 eye) {
        const int cells = asint(eye.w);
        return float3(inCell(x.w, eye.x, (float)((cells << 16) >> 16)), inCell(y.w, eye.y, (float)(cells >> 16)), z.w - eye.z);
    }
    float3 of(float3 p, float3 from) { return mad(p.z, z.xyz, mad(p.y, y.xyz, x.xyz * p.x)) + from; }
    float3 turned(float3 v) { return mad(v.z, z.xyz, mad(v.y, y.xyz, x.xyz * v.x)); }
};
struct Thing {
    uint word;
    uint3 looks;
    Rigid3 now, then_;
    bool hidden;
};
Thing thingAt(uint word, Buf hiding) {
    const uint which = word & 65535u, a = (which << 6) + ((c[4].z >> 26) & 12), b = (which << 6) + ((c[4].z >> 24) & 12);
    Thing t;
    t.word = word;
    t.looks = thingsNow.Load3(a + 52);
    t.now.x = thingsNow.Load<float4>(a);
    t.now.y = thingsNow.Load<float4>(a + 16);
    t.now.z = thingsNow.Load<float4>(a + 32);
    t.then_.x = thingsThen.Load<float4>(b);
    t.then_.y = thingsThen.Load<float4>(b + 16);
    t.then_.z = thingsThen.Load<float4>(b + 32);
    t.hidden = (hiding.L((which >> 5) << 2) & (1u << (word & 31))) != 0;
    return t;
}
uint tintStart(uint width, uint looks) {
    width = ((width - 1) & 65535u) + 1;
    const uint stride = 256u >> (width & 7), many = width >> (8 - (width & 7)), row = (looks & 0x80000000u) ? 0 : looks >> 24;
    return (row >= many ? many - 1 : row) * stride;
}

struct Words {
    uint2 pos;
    uint frame;
#ifdef WITH_SURFACE
    uint2 uv;
#endif
#ifdef WITH_TINT
    uint blue;
#else
    uint4 colour;
#endif
};
struct Draw {
    uint4 h, lo;
    float4 scale, eye;
    Rows4 view, viewThen;
    float2 jitter;
    uint slot, width;
#ifdef WITH_SURFACE
    Shift2 shift_;
#endif

    Words wordsOf(uint vtx) {
        Words w;
        w.pos = vertices_.Load2(place(h.x, vtx));
        w.frame = vertices_.Load(place(h.z, vtx));
#ifdef WITH_SURFACE
        w.uv = uvWords(h.w, vtx);
#endif
#ifdef WITH_TINT
        w.blue = vertices_.Load(place(h.y, vtx) + ((h.y & 15) == 6 ? 0 : 8));
#else
        w.colour = colourWords(h.y, vtx);
#endif
        return w;
    }
#ifdef WITH_TINT
    float4 tintOf(Words w, uint start) {
        const float blue = (h.y & 15) == 6 ? unorms(w.blue).z : asfloat(w.blue);
        return texelOf(slot, start + (uint)mad(255, blue, 0.5));
    }
#else
    float4 tintOf(Words w, uint start) { return colourFrom(h.y, w.colour); }
#endif
    Out vertexOf(Words w, Thing t, float4 tint, float3 origin, float3 originThen) {
        Out v;
        const float3 local = localFrom(w.pos, lo, scale.xyz);
        float3 n, s;
        framesFrom(w.frame, n, s);
        n = t.now.turned(n);
        v.normal = f16tof32(f32tof16(rsqrt(max(len2(n), TINY)) * n));
#ifdef WITH_SURFACE
        v.tangent = f16tof32(f32tof16(float4(t.now.turned(s), (w.frame & 0x40000000) ? -1 : 1)));
        v.uv = shift_.of(uvFrom(h.w, w.uv, scale.w));
#endif
#ifdef WITH_TINT
        v.tint = tint;
#else
        v.own = tint;
#endif
        v.at = t.now.of(local, origin);
        const float4 pos = view.of(v.at), was = viewThen.of(t.then_.of(local, originThen));
        v.pos = t.hidden ? float4(0, 0, 0, 1) : pos;
        precise float2 xy = jitter * (float2(0.5, -0.5) * was.xy);
        v.prev = float4(xy, was.zw);
        v.looks = float4(0.00392156886 * (float)bits(t.word, 16, 8), (float)(t.word & 65535u), 0.00392156886 * float2(bits(t.looks.z, 16, 8), t.looks.z >> 24));
#ifdef WITH_COLOUR
#ifdef WITH_SURFACE
        v.scale = sqrt(len2(t.now.x.xyz));
#endif
        v.colour = float4(0.00392156886 * float3(t.looks.x & 255, bits(t.looks.x, 8, 8), bits(t.looks.x, 16, 8)), (t.looks.x & 0x80000000u) ? 0.00787401572 * (float)bits(t.looks.x, 24, 7) : 1);
#endif
        return v;
    }
};

[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void main(uint tid : SV_GroupIndex, uint3 group : SV_GroupID, out vertices Out verts[128], out indices uint3 tris[128]) {
    const uint a0 = (c[2].x >> 5) << 2, a1 = (c[2].y >> 5) << 2, shift = (c[4].z >> 28) & 12;
    const uint cmd = c[3].y, pack = cmd >> 29, first = (group.x & 33554431u) << pack;
    const uint3 named = tables.Load3(a1 + 20);
    const uint2 head = mesh.Load2(shift);
    Draw d;
    d.h = vertices_.Load4(0);
    d.lo = vertices_.Load4(96);
    d.scale = vertices_.Load<float4>(112);
    d.jitter = row2(buf(named.x), 68);
#ifdef CAMERA_BOUND
    d.eye = camera[13];
    d.view = boundRows(22);
    d.viewThen = boundRows(26);
#else
    const Buf cam = cbv(tables.Load(a1 + 36));
    d.eye = row4(cam, 208);
    d.view = rows4(cam, 352);
    d.viewThen = rows4(cam, 416);
#endif
    const Buf hiding = buf(named.z);
#ifdef WITH_SURFACE
    const uint wWho = tables.Load(a1 + 8), wProps = tables.Load(a0 + 356), wK = tables.Load((c[2].z >> 5) << 2);
    const uint who = buf(wWho).L(20);
    const Buf props = buf(wProps);
    const float which = asfloat(cbv(wK).L(SHIFT_AT));
    const uint prop = props.L(min((who * 48) | 4, LIMIT - props.base));
#endif
#ifdef WITH_TINT
    d.slot = paletteSlot(drawWord(c[3].z + TINT_AT));
    d.width = widthOf(d.slot);
#else
    d.slot = d.width = 0;
#endif
    const List list = listOf(cmd, head.x, a0);

    // First what is handed on, and where the vertices' and triangles' words are. A group is a piece of one thing, or
    // several things with the same small piece. (The half keeps a quotient clear of whole numbers.)
    uint q, nv, np, word[4], vtx[4], tri[4], onto[4];
    bool none = false;
    Piece one;
    [branch] if (pack == 0) {
        const uint2 it = list.of(first);
        one = pieceFrom(head, mesh.Load2(min(12 + (it.x << 4), LIMIT - shift) + shift));
        nv = one.nv;
        np = one.np;
        word[0] = it.y;
    } else {
        const uint small = mesh.Load(shift + 12), many = min(first + (1u << pack), list.total) - first;
        const float perV = 1.0 / (float)((small & 127) + 1), perT = 1.0 / (float)(bits(small, 7, 7) + 1);
        const uint4 inst4 = (uint4)(((float4)(tid * 4 + uint4(0, 1, 2, 3)) + 0.5) * perV);
        uint4 piece, thing;
        list.of4(first + inst4, piece, thing);
        [unroll] for (q = 0; q < 4; q++) {
            const uint i = tid * 4 + q, inst = (uint)(((float)i + 0.5) * perT);
            const Piece p = pieceFrom(head, mesh.Load2(min(12 + (piece[q] << 4), LIMIT - shift) + shift));
            word[q] = thing[q];
            if (q == 0) {
                nv = many * p.nv;
                np = many * p.np;
            }
            onto[q] = inst * p.nv;
            tri[q] = p.triAt + ((i - inst * p.np) << 2);
            vtx[q] = p.vertexAt + ((i - inst4[q] * p.nv) << 1);
        }
        nv = WaveReadLaneFirst(nv);
        np = WaveReadLaneFirst(np);
        none = nv > 128 || np > 128 || nv == 0 || np == 0;
    }
    SetMeshOutputCounts(none ? 1 : nv, none ? 1 : np);

    Words w[4];
    float4 tint[4];
    [branch] if (pack == 0) {
        const uint4 t4 = triangles4(one, shift, tid), v4 = vertices4(one, shift, tid);
        const Thing t = thingAt(thingWord(named.y, word[0]), hiding);
        [unroll] for (q = 0; q < 4; q++) w[q] = d.wordsOf(v4[q]);
#ifdef WITH_SURFACE
        d.shift_ = shiftIn(prop, which);
#endif
        const uint start = tintStart(d.width, t.looks.x);
        const float3 origin = t.now.origin(d.eye), originThen = t.then_.origin(d.eye);
        [unroll] for (q = 0; q < 4; q++) tint[q] = d.tintOf(w[q], start);
        [unroll] for (q = 0; q < 4; q++) {
            const uint i = tid * 4 + q;
            if (i < np) tris[i] = indicesOf(t4[q], nv);
            [branch] if (i < nv) verts[i] = d.vertexOf(w[q], t, tint[q], origin, originThen);
        }
    } else {
        [branch] if (none) {
            if (tid == 0) tris[0] = 0;
            return;
        }
        Thing t[4];
        [unroll] for (q = 0; q < 4; q++) {
            const uint two = mesh.Load(shift + (vtx[q] & ~3u));
            tri[q] = mesh.Load(shift + tri[q]);
            word[q] = thingWord(named.y, word[q]);
            vtx[q] = tid * 4 + q < nv ? ((vtx[q] & 2) ? two >> 16 : two & 65535u) : 0;
        }
        [unroll] for (q = 0; q < 4; q++) {
            t[q] = thingAt(word[q], hiding);
            w[q] = d.wordsOf(vtx[q]);
        }
#ifdef WITH_SURFACE
        d.shift_ = shiftIn(prop, which);
#endif
        [unroll] for (q = 0; q < 4; q++) tint[q] = d.tintOf(w[q], tintStart(d.width, t[q].looks.x));
        [unroll] for (q = 0; q < 4; q++) {
            const uint i = tid * 4 + q;
            if (i < np) {
                const uint3 at = uint3(tri[q] & 127, bits(tri[q], 7, 7), bits(tri[q], 14, 7)) + onto[q];
                tris[i] = all(at < nv) ? at : uint3(0, 0, 0);
            }
            [branch] if (i < nv) verts[i] = d.vertexOf(w[q], t[q], tint[q], t[q].now.origin(d.eye), t[q].then_.origin(d.eye));
        }
    }
}
