// Runs on the root signature of tiled_lighting:CS_GenerateMaterialMasks
// (f0c91b4d2578f5bf), after it: which way the threads of satin and the grain of
// brushed metal run, before the title forgets it. Its shading alone reads it
// later, for lamps and mirrors that ours stand in for. And how much light
// comes through from behind: lampshades, frosted glass, thin cloth.
#include "shared.hlsli"
RWByteAddressBuffer world : register(u247, space1);
#ifdef LISTS
// VODKA's plain translation of the pass: its textures by their place in the lists.
cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
ByteAddressBuffer lists : register(t252, space1);
uint slotOf(uint at) { return min(lists.Load((ud[1].x >> 5u << 2u) + at), 999999u); }
#else
// VODKA's own version of it (shaders/replace, ".tsrvs"): each has its table.
Texture2D<float4> sorts : register(t6, space2);
Texture2D<float4> normals : register(t10, space2);
Texture2D<float4> more : register(t14, space2);
Texture2D<float4> shines : register(t11, space2);
Texture2D<float4> beside : register(t13, space2);
#endif

[numthreads(8, 8, 1)]
void matter(uint3 id : SV_DispatchThreadID)
{
    uint2 f = world.Load2(16);
    if (world.Load(4) != MAGIC || any(id.xy >= f) || f.x * f.y > PIXELS) return;
#ifdef LISTS
    Texture2D<float4> sorts = ResourceDescriptorHeap[slotOf(292u)], normals = ResourceDescriptorHeap[slotOf(584u)], more = ResourceDescriptorHeap[slotOf(632u)],
                      shines = ResourceDescriptorHeap[slotOf(376u)], beside = ResourceDescriptorHeap[slotOf(500u)];
#endif
    uint kind = uint(255.0 * sorts.Load(int3(id.xy, 0)).w) & 31u, v = 0u;
    bool woven = kind == 2u || kind == 13u || kind == 18u || kind == 19u, velvet = kind == 7u || kind == 18u || kind == 19u || kind == 20u;
    // As the title's own gather of the light around has it (940c2635dc1312f4).
    // Leaves too, 5 and 27: a fern lit from behind was black against its wall.
    float through = 0.0;
    if ((1u << kind) & 0x181418BCu)
    {
        float thick = shines.Load(int3(id.xy, 0)).w;
        if (kind == 27u) thick = float(uint(255.0 * thick) >> 4u) / 15.0;
        through = saturate((1.0 - beside.Load(int3(id.xy, 0)).y) * thick);
    }
    uint thin = uint(through * 63.0 + 0.5);
    if (woven || velvet || thin) v = (velvet ? STUFF_VELVET : 0u) | ((world.Load(0) + 1u) & 7u) << 23 | 32u << 16 | thin << 26;
    if (kind == 7u)
    {
        uint3 c = uint3(saturate(more.Load(int3(id.xy, 0)).xyz) * float3(31.0, 63.0, 31.0) + 0.5);
        v |= c.x | c.y << 5 | c.z << 11;
    }
    else if (velvet && !woven) v |= 3u | 6u << 5 | 3u << 11; // (a tenth: its own is not known)
    else if (thin && !woven && (kind == 5u || kind == 27u))
    {
        // The title keeps white plastic, petals and the panes of lamps in the same two sorts. A
        // leaf has a colour, green to brown, with little blue in it, or it is dark, as twigs are: what
        // is grey, or bright orange or pink, lets light through as it is. (By degrees: a brown leaf
        // has all of these colours side by side.)
        float3 own = sorts.Load(int3(id.xy, 0)).xyz;
        float blue = own.z / max(max(own.x, own.y), 1e-4), brown = own.y / max(own.x, 1e-4);
        uint sure = 1u + uint(14.0 * min(saturate((0.75 - blue) * 5.0), saturate(max((brown - 0.48) * 6.0, (0.2 - own.x) * 12.0))) + 0.5);
        v |= sure;
        // What is among plants was told by the title's stencil alone. That is set indoors on what has nothing of a leaf,
        // varnished wood beside a lamp's shade, and not on a bush outdoors: what is surely a leaf tells its tile here.
        // (The tick is the last frame's still.)
        if (sure >= 8u)
        {
            uint tile = OFF_LEAF + ((id.y >> 3) * ((f.x + 7u) >> 3) + (id.x >> 3)) * 4u;
            world.Store(tile, (world.Load(tile) & 0xffffu) | leafStamp(world.Load(0)) << 16);
        }
    }
    if (woven)
    {
        uint3 q = uint3(255.0 * normals.Load(int3(id.xy, 0)).yzw);
        float3 n = oct24(q.x | q.y << 8 | q.z << 16);
        float2 m = more.Load(int3(id.xy, 0)).xy;
        // As the title unpacks it: the thread's angle, and how much rougher the
        // surface is along it than across.
        uint turned = uint(m.y * 1.9921874 + 0.0039216) & 1u;
        float much = 2.0 * saturate(2.007874 * (m.y - 0.5019608 * float(turned))) - 1.0;
        if (kind == 13u)
        {
            // Under a varnish: always as much, and both signs beside the angle.
            uint signs = uint(m.x * 3.9843748 + 0.0039216);
            m.x = saturate(4.0476189 * (m.x - 0.2509804 * float(signs)));
            turned = signs & 1u; much = (signs & 2u) ? -0.8 : 0.8;
        }
        much = clamp(much, -0.95, 0.95);
        float s = 0.7071068 * m.x, c = sqrt(1.0 - s * s);
        float along = turned ? s : c, across = turned ? c : s;
        float up = n.z >= 0.0 ? 1.0 : -1.0, a = 1.0 / (up + n.z), b = n.y * a;
        float3 t = float3(b * n.x * along + (up * n.x * n.x * a - 1.0) * across, (b * n.y - up) * along + across * up * b * n.x, along * n.y + across * up * n.x);
        uint2 o = uint2(octEncode(normalize(t)) * 255.0 + 0.5);
        v = (v & ~(63u << 16)) | o.x | o.y << 8 | uint(much * 32.0 + 32.5) << 16;
    }
    world.Store(stuffAt(id.y * f.x + id.x), v);
    // For the log.
    uint2 sum = uint2(WaveActiveCountBits(woven), WaveActiveCountBits(velvet));
    uint unused, thins = WaveActiveCountBits(thin > 3u);
    if (WaveIsFirstLane())
    {
        if (thins) world.InterlockedAdd(OFF_PATH + 560u, thins, unused);
        if (sum.x) world.InterlockedAdd(OFF_PATH + 540u, sum.x, unused);
        if (sum.y) world.InterlockedAdd(OFF_PATH + 544u, sum.y, unused);
    }
}
