// Where the lamps are kept that the title draws one by one (OFF_LOT): by the cubes of the world they reach into.
uint mixed(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; return x ^ (x >> 16); }
// The first size of cube that is not smaller than it reaches wide.
uint penLevel(float around)
{
    uint level = 0u;
    while (level + 1u < PEN_LEVELS && penWide(level) < 2.0 * around) level++;
    return level;
}
// Lamp "n" of a set into the cubes it reaches.
void intoPens(uint side, uint n, float3 place, float around, uint seed)
{
    uint level = penLevel(around);
    float wide = penWide(level);
    int3 low = int3(floor((place - around) / wide)), high = min(int3(floor((place + around) / wide)), low + 2);
    [loop] for (int x = low.x; x <= high.x; x++) [loop] for (int y = low.y; y <= high.y; y++) [loop] for (int z = low.z; z <= high.z; z++)
    {
        int3 cube = int3(x, y, z);
        float3 off = max(max(float3(cube) * wide - place, place - float3(cube + 1) * wide), 0.0);
        if (dot(off, off) > around * around) continue;
        uint key = penKey(level, cube);
        [loop] for (uint k = 0; k < PEN_TRIES; k++)
        {
            uint pen = penAt(side, (key + k) % PENS), was, m;
            world.InterlockedCompareExchange(pen, 0u, key, was);
            if (was != 0u && was != key) continue;
            world.InterlockedAdd(pen + 4u, 1u, m);
            // More than there is room for: each has the same chance to be held.
            if (m >= PEN_HELD) { seed = mixed(seed + 0x9e3779b9u); m = seed % (m + 1u); }
            if (m < PEN_HELD) world.Store(pen + 8u + m * 4u, n);
            break;
        }
    }
}
