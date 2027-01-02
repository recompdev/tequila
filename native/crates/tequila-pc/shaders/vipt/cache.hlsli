// The light cache: how much light falls on the surfaces of the world, kept in
// cells of space that grow with their distance from the camera, by the way they
// face. A path that lands on a known cell ends there with all the light of the
// place, however often it bounced before. Each frame some of the cells in use
// get new light ("cells"): the sun, lamps, and what one ray around finds, which
// ends on a cell itself. The idea of NVIDIA's SHaRC; the code is our own.
#define CELL_M 0.125      // the smallest, up to CELL_NEAR metres away
#define CELL_NEAR 10.0
#define CELL_SURE 3.0    // from so many turns of light on a cell is believed
#define CELL_OLD 7.0    // and no more than so many are remembered
#define NO_CELL 0xffffffffu
float cellSize(float away, out uint level)
{
    level = uint(clamp(ceil(log2(max(away, 1e-3) / CELL_NEAR)), 0.0, 15.0));
    return CELL_M * float(1u << level);
}
// One of 54: the axis it is nearest to, and whether it leans to the others.
// Walls and floors are never on the edge of two.
uint facing(float3 n)
{
    float3 a = abs(n);
    uint axis = a.x > a.y && a.x > a.z ? 0u : a.y > a.z ? 1u : 2u;
    float3 m = axis == 0u ? n.xyz : axis == 1u ? n.yzx : n.zxy;
    uint u = m.y > 0.4 ? 2u : m.y < -0.4 ? 0u : 1u, v = m.z > 0.4 ? 2u : m.z < -0.4 ? 0u : 1u;
    return (axis * 2u + (m.x < 0.0 ? 1u : 0u)) * 9u + u * 3u + v;
}
// The key of a cell and the first of the eight places it can be at.
uint2 cellKey(float3 p, float3 n, float size, uint level)
{
    int3 c = int3(floor((p + n * (0.13 * size)) / size));
    uint side = level | facing(n) << 4;
    uint h = hash32(uint(c.x) ^ hash32(uint(c.y) ^ hash32(uint(c.z) ^ hash32(side + 0x51ed270bu))));
    uint check = hash32(h ^ (uint(c.x) * 0x9e3779b1u + uint(c.y) * 0x85ebca77u + uint(c.z) * 0xc2b2ae3du + side)) | 1u;
    return uint2(check, h & (CELLS - 8u));
}
uint cellFind(uint2 key)
{
    uint4 a = world.Load4(OFF_KEY + key.y * 4u), b = world.Load4(OFF_KEY + key.y * 4u + 16u);
    bool4 c = a == key.x, d = b == key.x;
    if (any(c)) return key.y + (c.x ? 0u : c.y ? 1u : c.z ? 2u : 3u);
    return any(d) ? key.y + (d.x ? 4u : d.y ? 5u : d.z ? 6u : 7u) : NO_CELL;
}
// The cell of a place (absolute). "make": a new one if there is none, in the
// place of one that nothing asked for lately if there is no room.
uint cellAt(float3 p, float3 n, float size, uint level, bool make)
{
    uint2 key = cellKey(p, n, size, level);
    uint check = key.x, first = key.y, i;
    uint keys[8];
    uint4 a = world.Load4(OFF_KEY + first * 4u), b = world.Load4(OFF_KEY + first * 4u + 16u);
    keys[0] = a.x; keys[1] = a.y; keys[2] = a.z; keys[3] = a.w; keys[4] = b.x; keys[5] = b.y; keys[6] = b.z; keys[7] = b.w;
    [unroll] for (i = 0; i < 8u; i++) if (keys[i] == check) return first + i;
    if (!make) return NO_CELL;
    a = world.Load4(OFF_ASKED + first * 4u); b = world.Load4(OFF_ASKED + first * 4u + 16u);
    uint asked[8];
    asked[0] = a.x; asked[1] = a.y; asked[2] = a.z; asked[3] = a.w; asked[4] = b.x; asked[5] = b.y; asked[6] = b.z; asked[7] = b.w;
    uint best = 8u, age = 8u;
    [unroll] for (i = 0; i < 8u; i++)
    {
        uint its = keys[i] == 0u ? 0xffffffffu : gTick - asked[i];
        if (its > age) { age = its; best = i; }
    }
    if (best == 8u) return NO_CELL;
    uint was = keys[best], old;
    best += first;
    world.InterlockedCompareExchange(OFF_KEY + best * 4u, was, check, old);
    if (old == check) return best;
    if (old != was) return NO_CELL;
    // The cells grow and shrink as the camera goes: the one that was there until now
    // says how much light there is, and new rays soon count for more than it does.
    // Else each step left dark squares on the walls.
    uint4 lit = 0u, lit1 = 0u;
    uint from = cellFind(cellKey(p, n, size * 2.0, level + 1u));
    bool grew = from == NO_CELL && level > 0u;
    if (grew && !FIX(FIX_SEED)) from = cellFind(cellKey(p, n, size * 0.5, level - 1u));
    if (grew && FIX(FIX_SEED))
    {
        // It covers several of the smaller ones: the mean of that at the place it is asked for and of
        // those around it on the surface, not the one alone.
        float3 t, k, sum = 0.0, sum1 = 0.0;
        float parts = 0.0;
        frame(n, t, k);
        [loop] for (uint j = 0u; j < 5u; j++)
        {
            float3 q = j == 0u ? p : p + (((j & 1u) ? t : -t) + ((j & 2u) ? k : -k)) * (0.25 * size);
            uint one = cellFind(cellKey(q, n, size * 0.5, level - 1u));
            if (one == NO_CELL) continue;
            uint4 a_ = world.Load4(OFF_LIT + one * 32u), b_ = world.Load4(OFF_LIT + one * 32u + 16u);
            if (!(f16tof32(a_.w) >= CELL_SURE) || !all(isfinite(asfloat(a_.xyz))) || !all(isfinite(asfloat(b_.xyz)))) continue;
            if (parts == 0.0) { lit.w = (a_.w & 0xffff0000u) | f32tof16(CELL_SURE); lit1.w = b_.w; }
            sum += asfloat(a_.xyz); sum1 += asfloat(b_.xyz); parts += 1.0;
        }
        if (parts > 0.0) { lit.xyz = asuint(sum / parts); lit1.xyz = asuint(sum1 / parts); }
    }
    else if (from != NO_CELL)
    {
        lit = world.Load4(OFF_LIT + from * 32u); lit1 = world.Load4(OFF_LIT + from * 32u + 16u);
        if (f16tof32(lit.w) >= CELL_SURE) lit.w = (lit.w & 0xffff0000u) | f32tof16(CELL_SURE); else { lit = 0u; lit1 = 0u; }
    }
    world.Store4(OFF_LIT + best * 32u, lit);
    world.Store4(OFF_LIT + best * 32u + 16u, lit1);
    return best;
}
// 32 bytes each: the light that comes there straight from the sun and lamps, for
// how many turns it counts (half) and when it last had one (16 bits); the light
// that comes from all else, and how both go lately (2 halves).
struct Lit { bool known; float3 all, rest; }; // "rest": what of it has bounced
Lit cellLight(uint cell)
{
    Lit l;
    uint4 v = cell == NO_CELL ? 0u : world.Load4(OFF_LIT + cell * 32u);
    l.known = f16tof32(v.w) >= CELL_SURE;
    l.rest = l.known ? asfloat(world.Load3(OFF_LIT + cell * 32u + 16u)) : 0.0;
    l.all = l.known ? asfloat(v.xyz) + l.rest : 0.0;
    if (!all(isfinite(l.all))) l.known = false;
    return l;
}
// The light on a place (from the camera) as the cache has it. The first to ask
// in a frame leaves the place behind, for the light the cell gets next.
Lit lightOn(float3 p, float3 n, float size, uint level)
{
    float3 at = p + gCam.position, t, k;
    uint own = cellAt(at, n, size, level, true);
    if (own != NO_CELL && world.Load(OFF_ASKED + own * 4u) != gTick)
    {
        // (Not the later of both: the count starts anew with another size of the picture, and
        // the date from before then stood for as long as that had run, with no light at all.)
        uint old;
        world.InterlockedExchange(OFF_ASKED + own * 4u, gTick, old);
        if (old != gTick) world.Store4(OFF_PLACE + own * 16u, uint4(asuint(at), packNormal(n)));
    }
    // One of the cells around, by how near they are: no edge of a cell shows.
    frame(n, t, k);
    float2 u = float2(rnd(), rnd()) - 0.5;
    Lit l = cellLight(cellAt(at + (t * u.x + k * u.y) * size, n, size, level, false));
    if (!l.known) l = cellLight(own);
    return l;
}
