// The sun's ray-traced shadows (the twenty RTShadowTrace32HQ and RTShadowTrace32TemporalHQ programs) test the texture of a leaf.
//
// The console has three ways with a triangle that is not opaque, by its record R of 116 bytes (instance +52 and the triangle's geometry index):
// - R +4 bit 5: a texture laid over the world decides. That one is left as it is.
// - (R & 7) == 3, a card of leaves: it takes the whole triangle for a shadow, so trees throw angular blocks and not the shape of their leaves.
// - every other kind is let through by the ray: a chain-link fence or a grating has no shadow at all.
// The lamps' shadows look at the triangle's own texture for the last two. So does sun_leaf_commits, with the same reads:
// - no shadow where R & 0x3c000 is not 0, as on the PS5 Pro; no test, and the console's answer, where the cutoff at R +84 is not above 0;
// - the three corners from the buffer at R +12, their UVs from that at R +16, the scale and offset of the UV at R +68, the texture at R +52;
// - a hit where alpha is at least the cutoff, and with R bit 18 where that of a second texture is at least 0.125 too: one of 64 rows by the second byte
//   of the first corner's colour, in the table of layers at entry 6 of the frame's inputs (+0x210 and +0x290 its UV, +0x790 its texture).
// A kind the console lets through counts as in the game's own pass over such hits (3d121c93c7f9a057): never with R bit 9, and from behind only where
// bit 8 says that the material has two sides. Without that a road marking, whose back the ray from the road meets, would shadow the road.
//
// The textures are looked at as the PS5 Pro does in its programs of the same names (as AyyLMAO reads them, GPL-3.0-or-later) and both consoles do for the
// lamps: at a level by how wide the sun's light is where the ray meets the leaf, at the most down to 64 texels. Gaps far narrower than the soft edge
// of the shadow are closed there, so rays side by side agree: a soft shape in the place of grain, for no ray more.
//
// SUN_LEAF_MARK: the console's. A block all of whose hits are leaves is marked for the next frame, which then traces fewer of its pixels.
//
// After sun_leaf_alpha.hlsli of VODKA PRO and Fidelity (808squigg), GPL-3.0-or-later. Needs view_shifts (t253 space1) of the file that includes it.
#ifndef LARP_SUN_LEAF_ALPHA_INCLUDED
#define LARP_SUN_LEAF_ALPHA_INCLUDED

#include "view_heap_layout.hlsli"

static const uint SUN_LEAF_MARK = 16u;

// The triangle the program's loop is at. (Its bodies do not get it handed.)
static uint sun_leaf_primitive;
static float2 sun_leaf_bary;
static bool sun_leaf_front;
static float sun_leaf_far;
// The table of the frame's inputs, as the program has it.
static uint sun_leaf_tables;
// The textures' level one length from where the ray starts.
static float sun_leaf_level;

// `cosine`: of half the sun's width, from which the program makes the ray's way. The light is four times the angle wide (as small as it is, its sine),
// and the level 7 + log2 of that: once for a pixel, as only the logarithm of the way is another for each leaf.
void sun_leaf_width(float cosine) { sun_leaf_level = 9.0f + 0.5f * log2(saturate(1.0f - cosine * cosine)); }

bool sun_leaf_candidate(uint primitive, float2 bary, bool front, float far)
{
    sun_leaf_primitive = primitive;
    sun_leaf_bary = bary;
    sun_leaf_front = front;
    sun_leaf_far = far;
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

// A place on the triangle, of a stream with two numbers for each corner.
float2 sun_leaf_at(ByteAddressBuffer uvs, uint shift, uint stream, uint3 corner)
{
    bool floats = (stream & 15u) == 2u;
    uint stride = (stream >> 3u) & 60u;
    uint first = shift + ((stream >> 7u) & 0x1fffffcu);
    float scale = floats ? 0.0f : asfloat(uvs.Load(shift + 124u));
    return (1.0f - sun_leaf_bary.x - sun_leaf_bary.y) * sun_leaf_uv(uvs, corner.x * stride + first, floats, scale)
         + sun_leaf_bary.x * sun_leaf_uv(uvs, corner.y * stride + first, floats, scale)
         + sun_leaf_bary.y * sun_leaf_uv(uvs, corner.z * stride + first, floats, scale);
}

// Whether the triangle takes the sun away. `whole`: the console's answer. `materials`: the place in the view heap of the buffer of records; `record`: the
// byte in it where this triangle's starts, with the view's shift. `s`: a sampler that repeats.
bool sun_leaf_commits(bool whole, uint materials, uint record, SamplerState s)
{
    ByteAddressBuffer material = sun_leaf_buffer(materials);
    uint kind = material.Load(record);
    if ((kind & 0x3c000u) != 0u || (!whole && ((kind & 0x200u) != 0u || (!sun_leaf_front && (kind & 0x100u) == 0u))))
        return false;
    float cutoff = asfloat(material.Load(record + 84u));
    if (!(cutoff > 0.0f))
        return whole;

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
    float2 uv = sun_leaf_at(uvs, shift, uvs.Load(shift + 12u), corner);
    float4 fit = asfloat(material.Load4(record + 68u));
    uint2 images = material.Load2(record + 52u);
    Texture2D<float4> leaf = sun_leaf_texture(NonUniformResourceIndex(sun_leaf_slot(images.x)));
    uint wide, high;
    leaf.GetDimensions(wide, high);
    float level = clamp(sun_leaf_level + log2(sun_leaf_far), 0.0f, max(log2(float(min(wide, high))) - 6.0f, 0.0f));
    if (!(leaf.SampleLevel(s, uv * fit.xy + fit.zw, level).w >= cutoff))
        return false;
    if ((kind & 0x40000u) == 0u)
        return true;

    uint colours = uvs.Load(shift + 4u);
    uint colour = uvs.Load(shift + ((colours >> 7u) & 0x1fffffcu) + corner.x * ((colours >> 3u) & 60u));
    uint row = 16u * uint((63.0f / 255.0f) * float((colour >> 8u) & 255u)) + images.y;
    slot = min(table_lists.Load(((sun_leaf_tables + 192u) >> 5u) << 2u), TITLE_LIMIT);
    ByteAddressBuffer layers = sun_leaf_buffer(slot);
    row += sun_leaf_shift(slot);
    float3 u = asfloat(layers.Load3(row + 0x210u)), v = asfloat(layers.Load3(row + 0x290u));
    uv = sun_leaf_at(uvs, shift, uvs.Load(shift + 16u), corner);
    Texture2D<float4> second = sun_leaf_texture(NonUniformResourceIndex(sun_leaf_slot(layers.Load(row + 0x790u))));
    return second.SampleLevel(s, float2(dot(u.xy, uv) + u.z, dot(v.xy, uv) + v.z), level).w >= 0.125f;
}

#endif
