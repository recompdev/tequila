// Which of up to 248 lights reach each cell of the grids around the eye: d3e5b737ea7cc150, and 55d2bce91ec9abcc, whose
// form 0 is the same program byte for byte. A group is 4 x 4 x 4 cells of one of the grids, each twice as wide as the last.
//
// Form 0 goes through the lights 64 at a time, with four barriers a round to do in two waves what the title does in one,
// and each cell then loads every light of its round and decodes it. Here lane n first looks at lights n, n + 64, n + 128
// and n + 192 for the group, as form 0 does, but at once. The lights that are left are then given out to the lanes, up to
// 64 at a time, and each is decoded once for all cells. A cell looks at its distance before the cone and the planes, and
// stops at the first that leaves the light out. The arithmetic and its order are form 0's.
cbuffer Draw : register(b0, space0) { uint4 draw[2]; }
ByteAddressBuffer user : register(t252, space1);
ByteAddressBuffer lights : register(t0, space2);
ByteAddressBuffer about : register(t1, space2);
Buffer<float4> bounds : register(t2, space2);
Buffer<float4> probes : register(t3, space2);

static const uint END = 0x7fffffc0u, LAST = 0x07ffffffu;
static const float TINY = 1.1754944e-38f;

groupshared uint near[8];
groupshared uint4 held[256];   // four for each light, see hold()

float along(float3 a, float3 v) { return mad(a.z, v.z, mad(a.x, v.x, a.y * v.y)); }
float square(float3 v) { return along(v, v); }
uint offset() { return (draw[1].w >> 28) & 12u; }

// The cells of a group in the order of form 0's lanes.
uint3 place(uint n) { return uint3((n & 1u) | ((n >> 2) & 2u), ((n >> 1) & 1u) | ((n >> 3) & 2u), ((n >> 2) & 1u) | ((n >> 4) & 2u)); }

// The farthest corner of a box along a direction, or the nearest where "turned".
float corner(float4 f, float3 least, float3 most, bool turned)
{
    const bool3 up = select(f.xyz >= 0.0f, !turned, turned);
    return mad(f.x, up.x ? most.x : least.x, mad(f.y, up.y ? most.y : least.y, mad(f.z, up.z ? most.z : least.z, f.w)));
}

// Whether good probes surround the cell in the finest of the probe grids that hold it.
bool covered(float3 p, float cell, uint g)
{
    const uint top = END - g, count = about.Load(1840u + g);
    float3 u;
    uint c = 0u;
    for (;;) {
        const float scale = asfloat(about.Load(min((c << 4) + 1600u, top) + g));
        const float4 o = asfloat(about.Load4(min((c << 4) + 1668u, top) + g));
        u = float3(mad(scale, p.x, o.x), mad(scale, p.y, o.y), mad(o.w, p.z, o.z));
        if (!any(abs(u) >= 1.0f) || count - 1u <= c || ++c >= 4096u) break;
    }
    if (!(1.0f > max(max(abs(u.x), abs(u.y)), abs(u.z)) || count - 1u != c)) return false;

    const uint2 size = about.Load2(1420u + g);
    const float2 side = float2(size);
    const float2 span = asfloat(uint2(about.Load(min((c << 4) + 1440u, top) + g), about.Load(min((c << 4) + 1520u, top) + g)));
    const float2 one = 1.0f / side, part = span * one;
    if (!all(cell < select(span == 0.0f, 0.0f, part))) return false;
    const int3 at = int3(floor(mad(side.xxy, mad(u, 0.5f, 0.5f), -0.5f)));
    if (any(at < 0) || any(at + 1 >= int3(size.xxy))) return false;
    const uint line_ = size.y, sheet = size.y * size.x, base = line_ * uint(at.y) + uint(at.z) + sheet * uint(at.x) + sheet * size.x * c;
    bool good = true;
    [unroll] for (uint n = 0u; n < 8u; ++n) {
        const uint v = asuint(probes[min(base + (n & 1u) + ((n >> 1) & 1u) * line_ + (n >> 2) * sheet, LAST)].x);
        good = and(good, and(v != 0xffffffffu, (v & 0x1ffe0000u) != 0u));
    }
    return good;
}

// What the cells ask of a light: where it is and how far it reaches; its axis, and its flags with its number in the low
// half; the cosine of its cone, the square of the sine, its length and its planes; the shape of its cone's edge.
void hold(uint slot, uint light)
{
    const uint r = (light << 9) + offset();
    const uint4 a = lights.Load4(min(r, END)), b = lights.Load4(min(r + 16u, END));
    const uint w44 = lights.Load(min(r + 44u, END)), w60 = lights.Load(min(r + 60u, END));
    const uint w68 = lights.Load(min(r + 68u, END)), w92 = lights.Load(min(r + 92u, END));
    const float3 raw = float3(f16tof32(b.y), f16tof32(b.y >> 16), f16tof32(b.z));
    const float3 axis = rsqrt(max(square(raw), TINY)) * raw;
    precise const float one = 1.0f / f16tof32(b.w), k = -f16tof32(b.w >> 16) * one;
    const float first = f16tof32(w68 >> 16);
    held[slot * 4u] = uint4(a.xyz, asuint(f16tof32(a.w >> 16)));
    held[slot * 4u + 1u] = uint4(asuint(axis), (b.z & 0xffff0000u) | light);
    held[slot * 4u + 2u] = uint4(asuint(k), asuint(mad(-k, k, 1.0f)), asuint(f16tof32(w44 >> 16)), w60 >> 24);
    held[slot * 4u + 3u] = asuint(float4(first, f16tof32(w68) - first, f16tof32(w92 >> 16), f16tof32(w92)));
}

// What is left of a cone's light at a point: 1 on its axis, 0 where the shape of its edge ends.
float edge(float3 e, float3 axis, float4 shape)
{
    const float al = along(axis, e), u = saturate(max(0.0f, al - shape.z) * shape.w);
    const float radius = sqrt(square(mad(-al, axis, e)));
    const float v = saturate(mad(shape.y * (u * u), mad(-2.0f, u, 3.0f), shape.x) * radius);
    return mad(-(v * v), mad(v, -2.0f, 3.0f), 1.0f);
}

bool reaches(uint slot, float3 p, float h, float cell, bool inside, out uint light)
{
    const uint4 one = held[slot * 4u + 1u], two = held[slot * 4u + 2u];
    const float4 place_ = asfloat(held[slot * 4u]);
    const float3 at = place_.xyz, axis = asfloat(one.xyz), d = p - at;
    const float range = place_.w;
    const uint flags = one.w, kind = flags & 0xc0000000u;
    light = flags & 0xffffu;
    // A light that fills in where there are no probes.
    if ((flags & (1u << 21)) != 0u && inside) return false;

    float3 centre = at;
    if (kind == 0x80000000u) {
        const float t = along(axis, d), length_ = asfloat(two.z), low = length_ * -0.5f;
        centre = mad(max(min(t, low), min(max(t, low), length_ * 0.5f)), axis, at);
    }
    if (!(square(max(0.0f, abs(p - centre) - h)) <= range * range)) return false;

    // Form 0 says (p - h) - at for the first, and NVIDIA's driver makes this of it.
    precise const float3 least = p - (at + h), most = (h + p) - at;
    if (kind == 0x40000000u) {
        const float k = asfloat(two.x), s2 = asfloat(two.y), al = along(axis, d), wide = 0.866025f * cell;
        if (!(wide >= mad(sqrt(mad(-al, al, square(d))), k, -(sqrt(s2) * al)) && -wide <= al && al <= range + wide)) return false;
        if (!(0.0f < along(axis, float3(axis.x >= 0.0f ? most.x : least.x, axis.y >= 0.0f ? most.y : least.y, axis.z >= 0.0f ? most.z : least.z)))) return false;
        const float3 e = max(0.0f, abs(mad(axis, along(axis, at - p), d)) - h);
        const float q = along(axis, e);
        if (!(s2 * (range * range) >= mad(-q, q, square(e)))) return false;
        const float4 shape = asfloat(held[slot * 4u + 3u]);
        const float3 aside = mad(-al, axis, d);
        const float a2 = square(aside), turn = rsqrt(max(a2, TINY));
        const float3 to = mad(min(wide, sqrt(a2)), -(turn * aside), p);
        if (0.0f >= edge(to - at, axis, shape) && 0.0f >= edge(mad(axis, wide, -at) + to, axis, shape)
            && !(0.0f < edge((to - wide * axis) - at, axis, shape))) return false;
    }
    if ((flags & (1u << 24)) == 0u) return true;

    const bool turned = (flags & (1u << 27)) != 0u;
    const uint shift = offset();
    bool all_ = true;
    [loop] for (uint n = 0u; n < two.w && all_; ++n)
        all_ = 0.0f < corner(asfloat(lights.Load4(min((light << 9) + (n << 5) + 144u, END - shift) + shift)), least, most, turned);
    return turned ? !all_ : all_;
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    const uint2 names = user.Load2(((draw[1].y >> 5) << 2) + 8u);
    const bool far = int(names.y) < 0;
    const uint base = far ? names.y << 4 : 0u;
    ByteAddressBuffer frame = ResourceDescriptorHeap[min(far ? 0x9423fu : names.y & 0x0fffffffu, 0xf423fu)];
    RWBuffer<float4> grid = ResourceDescriptorHeap[min(names.x & 0x0fffffffu, 0xf423fu)];
    const uint g = (draw[1].w >> 26) & 12u;
    const uint side = about.Load(1772u + g), count = about.Load(1776u + g);
    const float3 eye = asfloat(about.Load3(1756u + g));
    const float unit = 0.03125f * asfloat(about.Load(1784u + g));

    // A wider grid leaves out the cells in its middle. The first cell that is not left out stands for the group.
    const uint level = (group.z * 4u) / side, inner = (side >> 2) - 3u;
    uint head = 0u;
    if (level != 0u)
        for (; head < 64u; ++head) {
            uint3 of = group * 4u + place(head);
            of.z %= side;
            if (any(of - (side >> 1) >= inner)) break;
        }
    uint3 at = group * 4u + place(lane), at0 = group * 4u + place(head);
    at.z %= side;
    at0.z %= side;
    const bool live = level == 0u || any(at - (side >> 1) >= inner);

    const float power = float(1u << (level & 31u)), whole = mad(unit, power, unit * power);
    precise const float one = 1.0f / float(side), part = one * whole;
    const float cell = whole == 0.0f ? 0.0f : part, h = 0.5f * cell;
    precise const float3 share = (0.5f + float3(at)) * one, share0 = (0.5f + float3(at0)) * one;
    const float3 p = mad(h * mad(share, 2.0f, -1.0f), float(side), eye);
    const float3 p0 = mad(h * mad(share0, 2.0f, -1.0f), float(side), eye);

    if (lane < 8u) near[lane] = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (live) {
        const float3 centre = mad(3.0f, h, p0);
        const float reach = h * 4.0f, wide = 6.9282f * h;
        [unroll] for (uint k = 0u; k < 4u; ++k) {
            const uint n = lane + k * 64u;
            if (n < count) {
                const float4 ball = bounds[n * 2u], cone = bounds[n * 2u + 1u];
                bool hit = square(max(0.0f, abs(centre - ball.xyz) - reach)) <= abs(ball.w) * abs(ball.w);
                if (hit && 0.0f > ball.w) {
                    const float3 v = centre - ball.xyz;
                    const float al = along(cone.xyz, v), a2 = mad(-al, al, square(v)), s = sqrt(mad(-cone.w, cone.w, 1.0f)) * al;
                    hit = !(al > abs(ball.w) + wide || mad(sqrt(a2), cone.w, -s) > wide || -wide > al);
                }
                if (hit) InterlockedOr(near[k * 2u + (lane >> 5)], 1u << (lane & 31u));
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint ahead[8], many = 0u;
    [unroll] for (uint w = 0u; w < 8u; ++w) { ahead[w] = many; many += countbits(near[w]); }

    // Whether the cell lies in the box where the probes fill in, and whether it touches one of the outlines, if any.
    const uint4 state = frame.Load4(base + 4096u);
    const float3 low = p - h, high = h + p;
    bool inside = false;
    if ((state.x & 0x10000u) != 0u
        && all(float3(f16tof32(state.y), f16tof32(state.y >> 16), f16tof32(state.w)) <= low)
        && all(float3(f16tof32(state.z), f16tof32(state.z >> 16), f16tof32(state.w >> 16)) >= high))
        inside = covered(p, cell, g);
    uint bits = 128u;
    if ((state.x & 0x20000u) != 0u) {
        bits = 0u;
        for (uint n = 0u; n < (state.x & 0xffffu) && bits == 0u; ++n) {
            bool all_ = true;
            [unroll] for (uint m = 0u; m < 4u; ++m)
                all_ = and(all_, 0.0f < corner(asfloat(frame.Load4(min(base + n * 64u + m * 16u, END))), low, high, false));
            if (all_) bits = 128u;
        }
    }

    uint kept[8] = { 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u };
    [loop] for (uint done = 0u; done < many; done += 64u) {
        // Lane n decodes the light that is number done + n of the group's.
        const uint mine = done + lane;
        if (mine < many) {
            uint word = 0u, skip = mine;
            [unroll] for (uint i = 1u; i < 8u; ++i) if (ahead[i] <= mine) { word = i; skip = mine - ahead[i]; }
            uint left = near[word];
            for (; skip != 0u; --skip) left &= left - 1u;
            hold(lane, word * 32u + firstbitlow(left));
        }
        GroupMemoryBarrierWithGroupSync();
        if (live)
            [loop] for (uint n = 0u; n < min(many - done, 64u); ++n) {
                uint light;
                if (reaches(n, p, h, cell, inside, light))
                    [unroll] for (uint i = 0u; i < 8u; ++i) if (i == light >> 5) kept[i] |= 1u << (light & 31u);
            }
        GroupMemoryBarrierWithGroupSync();
    }
    if (!live) return;

    // The first eight bits say which of the seven words after the first have lights. The lights begin behind them, and a
    // word without any is not written.
    const uint to = (((side * level + at.x) * side + at.y) * side + at.z) << 3;
    const uint words = min(min((count + 31u) >> 5, 8u) + 1u, 8u);
    [unroll] for (uint j = 1u; j < 8u; ++j) {
        const uint word = (kept[j - 1u] >> 24) | (kept[j] << 8);
        if (j < words && word != 0u) {
            bits |= 1u << (j - 1u);
            grid[min(to + j, LAST)] = asfloat(word);
        }
    }
    grid[min(to, LAST)] = asfloat(bits | (kept[0] << 8));
}
