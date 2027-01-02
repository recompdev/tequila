// Runs on the root signature of CS_ScreenProbes_TraceRays..WithFar
// (f22a76fcb967ee59): notes where this frame's material records are.
#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
#endif
ByteAddressBuffer lists : register(t252, space1);
ByteAddressBuffer shifts : register(t253, space1);
RWByteAddressBuffer world : register(u247, space1);
#ifdef NUMBERS
#define ITS BEGINS(((ud[1].x + 608u) >> 5) << 2, slot)
#else
#define ITS shifts.Load(min(slot, 2097151u) << 2)
#endif
[numthreads(1, 1, 1)]
void records()
{
    uint slot = lists.Load(((ud[1].x + 608u) >> 5) << 2);
    world.Store4(32, uint4(min(slot, 999999u), ITS, world.Load(0), slot));
    ByteAddressBuffer b = ResourceDescriptorHeap[min(slot, 999999u)];
    uint size; b.GetDimensions(size);
    world.Store(544, size);
    uint s = ITS;
    for (uint i = 0; i < 28; i++) world.Store(560 + 4 * i, b.Load(s + i * 116u));
}
