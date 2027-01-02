// Runs on the root signature of standard:CS_RaytracingResolve
// (32738648a576fea0): where the title keeps what its materials are made of.
//  944 material lists and constants   952 instance table
//  960 instance looks                 968 instance tint rows      976 set
#include "shared.hlsli"
#include "starts.hlsli"
#ifndef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[4]; };
#endif
ByteAddressBuffer lists : register(t252, space1);
ByteAddressBuffer shifts : register(t253, space1);
RWByteAddressBuffer world : register(u247, space1);
#ifdef NUMBERS
// (None, where the build names none: an empty view reads as a table full of zeros, and that as a colour.)
uint2 bufferAt(uint place) { uint slot = lists.Load(place); return slot >= 999999u ? 0u : uint2(slot, BEGINS(place, slot)); }
uint2 bufferOf(uint entry) { return bufferAt((ud[1].x >> 5u << 2u) + entry * 4u); }
#else
uint2 bufferOf(uint entry)
{
    uint v = lists.Load((ud[1].x >> 5u << 2u) + entry * 4u);
    if (v >> 31u) return uint2(606783u, v << 4u);
    uint slot = min(v & 0xfffffffu, 999999u);
    return uint2(slot, shifts.Load(slot << 2u));
}
#endif
[numthreads(1, 1, 1)]
void materials()
{
    world.Store4(944, uint4(bufferOf(81u), bufferOf(2u)));
    world.Store4(960, uint4(bufferOf(83u), bufferOf(68u)));
    // What makes surfaces glow: the state of each light, and the hour's part.
    uint2 hour = bufferOf(52u);
    ByteAddressBuffer scene = ResourceDescriptorHeap[hour.x];
    world.Store2(OFF_PATH + 484u, bufferOf(44u));
    world.Store2(OFF_PATH + 492u, uint2(scene.Load(1576u + hour.y), scene.Load(1804u + hour.y)));
    world.Store2(OFF_PATH + 568u, bufferOf(80u)); // and what is said of each
    world.Store4(OFF_WORN, uint4(bufferOf(38u), bufferOf(22u))); // what people wear, and of which cloths
    world.Store2(OFF_WORN + 16u, bufferOf(14u)); // the same of weapons
    uint2 plain = bufferOf(26u);
    ByteAddressBuffer paints = ResourceDescriptorHeap[plain.x];
#ifdef NUMBERS
    world.Store2(OFF_WORN + 24u, plain.x ? paints.Load2(56u + plain.y) : 0u);
#else
    world.Store2(OFF_WORN + 24u, paints.Load2(56u + plain.y));
#endif
    // the paints and marks of vehicles that have none of their own
    world.Store4(OFF_WORN + 32u, uint4(bufferOf(43u), bufferOf(45u))); // the coats of paint of vehicles, and what is painted on them
    world.Store2(OFF_STATES, bufferOf(72u)); // how dirty and worn each vehicle is
    // The map of where waves throw light, and what stretch of the world it is of ("putWaves").
    world.Store3(OFF_WORN + 48u, uint3(bufferOf(31u), lists.Load((ud[1].x >> 5u << 2u) + 372u)));
    // How the pictures of moving signs, and the cells of sheets of pictures, lie.
    world.Store2(OFF_MOVES, bufferOf(47u));
    world.Store2(OFF_SHARED, bufferOf(61u));
    world.Store(OFF_MOVES + 16u, scene.Load(1544u + hour.y));
    world.Store(976, 1u);
}
// The same on standard_inst:CS_RaytracingResolve (008f3e09ac72b1e0), which alone of
// the plain ones holds what is said of each thing of a series: 128 bytes each.
[numthreads(1, 1, 1)]
void series()
{
#ifdef NUMBERS
    world.Store2(OFF_MOVES + 8u, bufferAt((ud[1].y >> 5u << 2u) + 28u));
#else
    uint v = lists.Load((ud[1].y >> 5u << 2u) + 28u);
    world.Store2(OFF_MOVES + 8u, v >> 31u ? uint2(606783u, v << 4u) : uint2(min(v, 999999u), shifts.Load(min(v, 999999u) << 2u)));
#endif
}
