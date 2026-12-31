// The sun's ray-traced shadows (the twenty RTShadowTrace32HQ and RTShadowTrace32TemporalHQ programs) test the texture of a leaf.
//
// The console has three ways with a triangle that is not opaque, by its record R of 116 bytes (instance +52 and the triangle's geometry index):
// - R +4 bit 5: a texture laid over the world decides. That one is left as it is.
// - (R & 7) == 3, a card of leaves: it takes the whole triangle for a shadow, so trees throw angular blocks and not the shape of their leaves.
// - every other kind is let through by the ray: a chain-link fence or a grating has no shadow at all.
// The lamps' shadows look at the triangle's own texture for the last two. So does sun_leaf_commits, with the same reads:
// - no test, and the console's answer, where R & 0x3c000 is not 0 or the cutoff at R +84 is not above 0;
// - the three corners from the buffer at R +12, their UVs from that at R +16, the scale and offset of the UV at R +68, the texture at R +52;
// - a hit where alpha is at least the cutoff.
// A kind the console lets through counts as in the game's own pass over such hits (3d121c93c7f9a057): never with R bit 9, and from behind only where
// bit 8 says that the material has two sides. Without that a road marking, whose back the ray from the road meets, would shadow the road.
//
// Unlike with the lamps the texture's finest level is read (their level goes by a factor of their pass), the UV is taken into 0..1 here (the sampler is
// the body's own), and the second texture of R bit 18 is not looked at.
//
// SUN_LEAF_MARK: a block all of whose hits are leaves was marked for the next frame, which then traced few of its pixels: enough for a blot, and too few
// for leaves in the wind. It is not marked any more.
//
// After sun_leaf_alpha.hlsli of VODKA PRO and Fidelity (808squigg), GPL-3.0-or-later. Needs view_shifts (t253 space1) of the file that includes it.
#ifndef LARP_SUN_LEAF_ALPHA_INCLUDED
#define LARP_SUN_LEAF_ALPHA_INCLUDED

#include "view_heap_layout.hlsli"

static const uint SUN_LEAF_MARK = 0u;

// The triangle the program's loop is at. (Its bodies do not get it handed.)
static uint sun_leaf_primitive;
static float2 sun_leaf_bary;
static bool sun_leaf_front;

bool sun_leaf_candidate(uint primitive, float2 bary, bool front)
{
    sun_leaf_primitive = primitive;
    sun_leaf_bary = bary;
    sun_leaf_front = front;
    return true;
}

ByteAddressBuffer sun_leaf_buffer(uint slot) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b; }
Texture2D<float4> sun_leaf_texture(uint slot) { Texture2D<float4> t = ResourceDescriptorHeap[slot]; return t; }

uint sun_leaf_slot(uint word) { return min(word & 0x07ffffffu, TITLE_LIMIT); }

// A raw view starts up to 12 bytes before its data.
uint sun_leaf_shift(uint slot) { return view_shifts.Load(slot * 4u); }

// One of a cluster's 16-bit indices.
uint sun_leaf_corner(ByteAddressBuffer geometry, uint shift, uint at)
{
    uint w = geometry.Load(shift + min(at & 0x7ffffffcu, 0x7fffffc0u));
    return (at & 2u) != 0u ? w >> 16u : w & 0xffffu;
}

float2 sun_leaf_uv(ByteAddressBuffer uvs, uint at, bool floats, float scale)
{
    if (floats)
        return asfloat(uvs.Load2(at));
    uint w = uvs.Load(at);
    return scale * max(float2(int2(asint(w << 16u) >> 16, asint(w) >> 16)) / 32767.0f, -1.0f);
}

// Whether the triangle takes the sun away. `whole`: the console's answer. `materials`: the place in the view heap of the buffer of records; `record`: the
// byte in it where this triangle's starts, with the view's shift.
bool sun_leaf_commits(bool whole, uint materials, uint record, SamplerState s)
{
    ByteAddressBuffer material = sun_leaf_buffer(materials);
    uint kind = material.Load(record);
    float cutoff = asfloat(material.Load(record + 84u));
    if ((kind & 0x3c000u) != 0u || !(cutoff > 0.0f))
        return whole;
    if (!whole && ((kind & 0x200u) != 0u || (!sun_leaf_front && (kind & 0x100u) == 0u)))
        return false;

    uint2 streams = material.Load2(record + 12u);
    uint slot = sun_leaf_slot(streams.x);
    ByteAddressBuffer geometry = sun_leaf_buffer(NonUniformResourceIndex(slot));
    uint shift = sun_leaf_shift(slot);
    uint2 head = geometry.Load2(shift);
    uint triangles = ((head.x << 4u) & 0x1ffff0u) | 12u;
    uint corners = geometry.Load(shift + min((sun_leaf_primitive << 2u) + triangles, 0x7fffffc0u));
    uint2 cluster = geometry.Load2(shift + 12u + ((corners >> 17u) & 0x7ff0u));
    uint list = triangles + (head.y << 2u) + ((((cluster.x << 2u) & 0x10000u) | (cluster.y & 0xffffu)) << 1u);
    uint3 corner = uint3(sun_leaf_corner(geometry, shift, list + ((corners << 1u) & 254u)),
                         sun_leaf_corner(geometry, shift, list + ((corners >> 6u) & 254u)),
                         sun_leaf_corner(geometry, shift, list + ((corners >> 13u) & 254u)));
    if ((material.Load(record + 4u) & 64u) != 0u)
        corner = corner.zyx;

    slot = sun_leaf_slot(streams.y);
    ByteAddressBuffer uvs = sun_leaf_buffer(NonUniformResourceIndex(slot));
    shift = sun_leaf_shift(slot);
    uint stream = uvs.Load(shift + 12u);
    bool floats = (stream & 15u) == 2u;
    uint stride = (stream >> 3u) & 60u;
    uint first = shift + ((stream >> 7u) & 0x1fffffcu);
    float scale = floats ? 0.0f : asfloat(uvs.Load(shift + 124u));
    float2 uv = (1.0f - sun_leaf_bary.x - sun_leaf_bary.y) * sun_leaf_uv(uvs, corner.x * stride + first, floats, scale)
              + sun_leaf_bary.x * sun_leaf_uv(uvs, corner.y * stride + first, floats, scale)
              + sun_leaf_bary.y * sun_leaf_uv(uvs, corner.z * stride + first, floats, scale);
    float4 fit = asfloat(material.Load4(record + 68u));
    uint image = sun_leaf_slot(material.Load(record + 52u));
    return sun_leaf_texture(NonUniformResourceIndex(image)).SampleLevel(s, frac(uv * fit.xy + fit.zw), 0.0f).w >= cutoff;
}

#endif
