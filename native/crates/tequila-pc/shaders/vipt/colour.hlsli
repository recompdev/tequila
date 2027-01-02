// The title's own base colours, read as its resolve programs read them: the
// material's texture list and constants, the palette row of the instance, the
// vertex colours and the paint layers.
#include "rules.hlsli"
static uint4 gLists; // material buffer, instance table: slot, shift
static uint4 gLooks; // instance looks, tint rows
static bool gKnown;
static uint gVb, gVs;
static uint3 gV;
static float3 gW3;
static float gArea, gFoot;
static bool gShaped;

void materialHeader()
{
    gLists = world.Load4(944); gLooks = world.Load4(960);
    gKnown = world.Load(976) == 1u && all(gLists.xz != 0u) && all(gLooks.xz != 0u);
}
uint rawWord(uint2 view, uint at) { ByteAddressBuffer b = ResourceDescriptorHeap[view.x]; return b.Load(at + view.y); }
uint matWord(uint at) { return rawWord(gLists.xy, at); }
float matReal(uint at) { return asfloat(matWord(at)); }
uint3 vertexAt(uint header)
{
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    uint f = b.Load(header + gVs);
    return ((f >> 3) & 60u) * gV + ((f >> 7) & 0x1fffffcu) + gVs;
}
float4 bytes4(uint v) { return float4(v & 255u, (v >> 8) & 255u, (v >> 16) & 255u, v >> 24); }
float4 vertexColour(uint header)
{
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    uint3 at = vertexAt(header);
    return (bytes4(b.Load(at.x)) * gW3.x + bytes4(b.Load(at.y)) * gW3.y + bytes4(b.Load(at.z)) * gW3.z) / 255.0;
}
uint3 paletteIndex(uint shift)
{
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    uint3 at = vertexAt(4u);
    return (uint3(b.Load(at.x), b.Load(at.y), b.Load(at.z)) >> shift) & 255u;
}
struct Uv { float2 at, e, f; };
Uv coordinates(uint header)
{
    float2 a, b, c;
    texcoords(gVb, gV, a, b, c, header);
    Uv u; u.at = a * gW3.x + b * gW3.y + c * gW3.z; u.e = b - a; u.f = c - a;
    if (!all(isfinite(u.at))) { u.at = 0; u.e = 0; u.f = 0; }
    return u;
}
Uv either(bool first, Uv a, Uv b)
{
    Uv u; u.at = select(first, a.at, b.at); u.e = select(first, a.e, b.e); u.f = select(first, a.f, b.f);
    return u;
}
Uv moved(Uv u, float2 scale, float2 shift) { u.at = u.at * scale + shift; u.e *= scale; u.f *= scale; return u; }
float4 tap(uint handle, Uv u, float4 none)
{
    uint slot = handle & 0x7ffffffu;
    if (slot == 0u || slot >= 606782u) return none;
    Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    float2 size; float mips;
    t.GetDimensions(0, size.x, size.y, mips);
    if (size.x < 1.0) return none;
    float2 e = u.e * size, f = u.f * size;
    float density = sqrt(abs(e.x * f.y - e.y * f.x) / max(gArea, 1e-6));
    float lod = gShaped ? log2(max(density * gFoot, 1.0)) : mips - 5.0;
    float4 v = t.SampleLevel(wrapLinear, u.at, clamp(lod, 0.0, max(mips - 1.0, 0.0)));
    return all(isfinite(v)) ? v : none;
}
float3 paletteTint(uint handle, uint row, uint3 index)
{
    uint slot = handle & 0x7ffffffu;
    if (slot == 0u || slot >= 606782u) return 1.0;
    Texture1D<float4> p = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    uint w; p.GetDimensions(w);
    uint k = w & 7u, rows = w >> (8u - k);
    if (rows == 0u) return 1.0;
    uint from = min(row, rows - 1u) * (256u >> k);
    float3 v = p.Load(int2(from + index.x, 0)).rgb * gW3.x + p.Load(int2(from + index.y, 0)).rgb * gW3.y
             + p.Load(int2(from + index.z, 0)).rgb * gW3.z;
    return all(isfinite(v)) ? v : 1.0;
}
// Materials of things that stand in series ("prop_batch" and its kin): the 64 bytes that each of them has
// of its own say which row, not their kind. All bears in the bay were yellow in the water.
static const uint SERIES[12] = { 0x08000000u, 0x00010200u, 0x00000000u, 0x20040102u, 0x00000800u, 0x00000040u, 0x00800040u, 0x00200000u, 0x90040002u, 0x02000060u, 0x00000080u, 0x00000002u };
bool inSeries(uint number) { return number < 384u && ((SERIES[number >> 5] >> (number & 31u)) & 1u); }
// Which row of its palettes this instance wears; the material's own if none.
uint tintRow(uint number, uint instance, uint constants)
{
    if (inSeries(number))
    {
        // (Among the materials' own lists or in a list apart; with neither the title has it from the scene.)
        uint list = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 56u), at = (instance & 1023u) << 6 | 52u;
        if (list != 0xffffffffu)
        {
            uint row_ = 0u;
            if (list >> 31)
            {
                ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(viewOf(list))];
                row_ = b.Load(at + shiftOf(viewOf(list))) >> 24;
            }
            else row_ = matWord(at + list) >> 24;
            return row_ & 128u ? 0u : row_;
        }
    }
    uint look = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 20u);
    uint which = rawWord(gLooks.xy, look * 48u) & 65535u;
    float row = asfloat(rawWord(gLooks.zw, which << 3));
    if (!(row >= 0.0)) row = matReal(constants);
    return uint(clamp(row, 0.0, 65535.0));
}
// A picture as its surface wears it now: turned, shifted or scaled by a matrix of
// this very thing (scrolling signs, or the one ad of a sheet that a screen shows).
Uv carried(Uv u, uint instance, uint at, float2 part)
{
    uint2 table = world.Load2(OFF_MOVES);
    float which = matReal(at);
    if (table.x == 0u || !(which >= 0.0)) return u;
    uint look = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 20u);
    uint row = (rawWord(gLooks.xy, look * 48u + 4u) >> 16) * 96u + min(uint(which), 3u) * 12u + table.y;
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(table.x)];
    float3 x = asfloat(b.Load3(row)), y = asfloat(b.Load3(row + 48u));
    if (!all(isfinite(x)) || !all(isfinite(y)) || !(any(x.xy != 0.0) || any(y.xy != 0.0))) return u;
    Uv v;
    v.at = float2(dot(x.xy, u.at), dot(y.xy, u.at)) + float2(x.z, y.z) * part;
    v.e = float2(dot(x.xy, u.e), dot(y.xy, u.e));
    v.f = float2(dot(x.xy, u.f), dot(y.xy, u.f));
    return v;
}
// Things that stand in series: each may show a cell of its own of the picture.
//  constants: how far each is from the next; then from where (2), how large (2), whole ones
Uv celled(Uv u, uint number, uint instance, uint constants)
{
    uint apart = constants + (number == 34u ? 72u : (number == 322u ? 76u : (number == 167u ? 68u : 24u)));
    uint from = constants + (number == 167u ? 72u : ((number == 34u || number == 322u) ? 80u : 32u));
    float2 start = float2(matReal(from), matReal(from + 4u)), size = float2(matReal(from + 8u), matReal(from + 12u));
    if (matWord(from + 16u) != 0u) { float2 n = round(size); size = select(n == 0.0, 0.0, n / select(size == 0.0, 1.0, size)); }
    uint2 table = world.Load2(OFF_MOVES + 8u);
    if (table.x != 0u)
    {
        ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(table.x)];
        uint3 own = b.Load3((instance & 1023u) * 128u + 108u + table.y);
        float2 step_ = float2(f16tof32(own.x & 65535u), f16tof32(own.x >> 16)) * matReal(apart);
        if (own.z >> 31 && all(abs(step_) < 64.0)) start += step_;
    }
    if (!all(isfinite(start)) || !all(isfinite(size))) return u;
    return moved(u, size, -start * size);
}
// What the material of that number does to its coordinates, either set of them.
Uv placed(Uv u, uint number, uint instance, uint constants)
{
    uint how = (MOVES[number >> 2] >> ((number & 3u) * 8u)) & 255u;
    if (how == 0u) return u;
    if (how & 64u) u = celled(u, number, instance, constants);
    if ((how & 63u) == 0u) return u;
    return carried(u, instance, constants + ((how & 63u) - 1u) * 4u, (how & 128u) ? float2(matReal(constants + 4u), matReal(constants + 8u)) : 1.0);
}
float smooth3(float x) { return x * x * (3.0 - 2.0 * x); }
float3 linearOf(float3 c) { return select(c > 0.04045, pow(max((c + 0.055) / 1.055, 0.0), 2.4), c / 12.92); }

// A base and one to three layers over it, each where its mask and the vertices'
// red leave it: which settings are where, says LAYERS.
float3 layered(uint list, uint constants, Uv uv0, uint row, uint which)
{
    #define PLACE(word, byte) ((((word) >> ((byte) * 8u)) & 255u) * 4u)
    #define SET(word, byte) matReal(constants + PLACE(word, byte))
    uint at = which * LAYER_ROW, h = LAYERS[at], whole = LAYERS[at + 1u], many = min(h & 255u, 3u);
    Uv uv1 = coordinates(16u);
    uint palette = matWord(list + 4u);
    float3 ta = paletteTint(palette, row, paletteIndex(16u)), tb = paletteTint(palette, row + 1u, paletteIndex(24u));
    float3 colour = tap(matWord(list), either(SET(h, 1u) == 1.0, uv0, uv1), float4(1, 1, 1, 1)).rgb;
    colour *= lerp(1.0, SET(h, 3u) > 1.05 ? tb : ta, saturate(SET(h, 2u)));
    float red = vertexColour(48u).r, most = SET(whole, 0u), from = SET(whole, 1u), part = red;
    if (many > 1u) red = saturate(min(most, 3.0) * red + from);
    [loop] for (uint i = 0u; i < many; i++)
    {
        // Of several, each has its stretch of the red.
        if (many == 2u) part = saturate(i ? 2.0408163 * (red - 0.51) : 2.0 * red);
        else if (many == 3u) part = saturate(i == 0u ? 3.0 * red : (i == 1u ? 3.0 * (red - 0.34) : 3.0612247 * (red - 0.6733333)));
        if (many > 1u && !(part > 0.0)) break;
        uint x = LAYERS[at + 2u + i * 3u], y = LAYERS[at + 3u + i * 3u], z = LAYERS[at + 4u + i * 3u], w = constants + PLACE(z, 0u);
        float4 mask = tap(matWord(list + PLACE(x, 1u)), either(SET(y, 2u) == 1.0, uv0, uv1), 0.0);
        float amount = dot(mask, float4(matReal(w), matReal(w + 4u), matReal(w + 8u), matReal(w + 12u)));
        if (SET(y, 3u) != 0.0) amount = 1.0 - amount;
        amount = saturate(amount * part + part);
        float hard = SET(z, 1u), q = 1.0 / max(0.001, hard * hard);
        amount = saturate(amount / max(0.01, (1.0 - q) * amount + q));
        if (many == 1u) amount = saturate(amount * most + from);
        if (!(amount > 0.004)) continue;
        Uv over = either(SET(x, 2u) == 1.0, uv0, uv1);
        float su = SET(x, 3u), sv = SET(z, 3u);
        over.at = float2(over.at.x * su, 1.0 - sv * (1.0 - over.at.y)); over.e *= float2(su, sv); over.f *= float2(su, sv);
        float4 b = tap(matWord(list + PLACE(x, 0u)), over, float4(1, 1, 1, 0));
        if (SET(z, 2u) == 0.0) amount *= b.a;
        colour = lerp(colour, b.rgb * lerp(1.0, SET(y, 1u) > 1.05 ? tb : ta, saturate(SET(y, 0u))), saturate(amount));
    }
    return colour;
}
// One of the four paints of a wall, as often as it covers the place.
float3 walls(uint list, uint c, Uv uv0, float u, uint moved16)
{
    uint late = c + moved16 * 16u - 128u; // where those after 288 are, less that
    Uv uv1 = coordinates(16u), uv2 = coordinates(56u);
    float ma = matReal(c + 112u), pa = matReal(c + 120u);
    float3 m = tap(matWord(list + 8u), either(ma == 1.0, uv0, either(ma == 2.0, uv1, uv2)), float4(1, 0, 0, 0)).rgb;
    float4 paint = vertexColour(48u);
    float4 w = lerp(float4(m, saturate(1.0 - m.x - m.y - m.z)), float4(paint.rgb, saturate(1.0 - paint.r - paint.g - paint.b)), paint.a);
    w = max(w, 0.0);
    float sum = w.x + w.y + w.z + w.w;
    uint i = 0u;
    if (sum > 1e-4)
    {
        u *= sum;
        i = u < w.x ? 0u : (u < w.x + w.y ? 1u : (u < w.x + w.y + w.z ? 2u : 3u));
    }
    static const uint at[4] = { 56u, 48u, 36u, 52u };
    bool first = matReal(c + 32u + 4u * i) == 1.0;
    float4 place = float4(matReal(c + (first ? 0u : 16u)), matReal(c + (first ? 4u : 20u)), matReal(c + (first ? 8u : 24u)), matReal(c + (first ? 12u : 28u)));
    Uv uv = either(first, uv0, uv1);
    float4 t = tap(matWord(list + at[i]), moved(uv, place.xy, place.zw), float4(0.5, 0.5, 0.5, 1));
    float3 before = t.rgb;
    float4 tint = vertexColour(4u);
    if (matReal(late + 384u) != 0.0)
    {
        float3 over = linearOf(tint.rgb) * matReal(late + 352u + 4u * i);
        before = lerp(before, matReal(late + 336u + 4u * i) == 1.0 ? saturate(over * t.rgb) : over * lum(t.rgb), saturate(matReal(late + 368u + 4u * i)));
    }
    float3 hue = tap(matWord(list + 64u), either(pa == 1.0, uv0, either(pa == 2.0, uv1, uv2)), float4(1, 1, 1, 1)).rgb * matReal(late + 304u + 4u * i);
    float strong = saturate(matReal(late + 320u + 4u * i));
    float3 after = lerp(before, matReal(late + 288u + 4u * i) == 1.0 ? saturate(hue * before) : hue * lum(before), strong);
    return lerp(after, before, saturate(tint.a));
}
// Vehicles: each part (the vertex's alpha) wears one of the paints of its
// instance: a colour, three that turn into each other, or a row of the
// material's table of paints that change. Where between its ends a paint is, the
// second colour of the part's own picture says; and the picture itself may lie
// over the paint. The title's own rule ("standard_vehicle_2lyr").
// Parked and far cars wear a simpler material (10), their rims another (186).
// How much of the picture lies over the paint each program keeps in a place of
// its own: read from another's, the picture showed raw (yellow bodies, red rims,
// pink lamps), for it holds places in the paint, not colours.
void unruled(uint number)
{
    // For the log: which numbers no rule is known for.
    uint old_;
    if (!((world.Load(OFF_UNKNOWN + (number >> 5) * 4u) >> (number & 31u)) & 1u)) world.InterlockedOr(OFF_UNKNOWN + (number >> 5) * 4u, 1u << (number & 31u), old_);
}
// For the log: a row of its own for each key, as long as there are any left.
bool newRow(uint first, uint size, uint many, uint key, out uint at)
{
    at = first;
    [loop] for (uint i = 0; i < many; i++, at += size)
    {
        uint was = world.Load(at);
        if (!was) world.InterlockedCompareExchange(at, 0u, key, was);
        if (!was) return true;
        if (was == key) return false;
    }
    return false;
}
// What a vehicle's colour was made of, for the log, and panes likewise: with -DNOTES
// only (shaders.ps1 -Notes). To write it down for every ray that met a car took
// longer than to find its colour.
#ifdef NOTES
static uint gCar[23];
#define NOTE(at, value) gCar[at] = value;
#else
#define NOTE(at, value)
#endif
static bool gVarnish = false; // it is painted: see "varnish"
static float2 gFinish;        // how much of a metal it is, and how rough
// Dust and mud on a vehicle: a colour, how much of it, and from how much on it hides
// the paint, in 1580 bytes that each has of its own; where it gathers, a picture of
// the part and the vertices say. The title's rule ("standard_vehicle_2lyr").
//  finish: metal, roughness; coat: how much varnish, its roughness; fold: how much
// light gets into the folds.
float eased(float x) { x = saturate(x); return x * x * (3.0 - 2.0 * x); }
float rise(float x, float from, float to) { x -= from; return x == 0.0 ? 0.0 : eased(x / (to - from)); }
float grown(float x, float2 from, float power) { float k = rise(x, from.x, from.y); return power == 0.0 ? 1.0 : (k > 0.0 ? pow(k, power) : 0.0); }
float pickOf(float3 v, uint which) { return which == 2u ? v.z : (which == 1u ? v.y : v.x); }
// Dust, grime along the edges, spray from the wheels and mud: what is said of this
// vehicle, times a picture of where each gathers, times how low on the body it is.
void soiled(uint list, uint look, uint flags, bool spared, float bare, inout float3 colour, inout float2 finish, inout float2 coat, inout float fold)
{
    uint2 states = world.Load2(OFF_STATES);
    if (states.x == 0u || (flags & 4u)) return;
    ByteAddressBuffer b = ResourceDescriptorHeap[states.x];
    uint s = states.y + (rawWord(gLooks.xy, look * 48u + 36u) >> 16) * 1580u;
    float much = asfloat(b.Load(s + 536u));
    if (!(much > 0.0)) return;
    float size = asfloat(b.Load(s + 956u));
    float3 mask = tap(matWord(list + 72u), moved(coordinates(16u), size * asfloat(b.Load(s + 484u)), 0.0), 0.0).xyz, on = vertexColour(48u).rgb;
    float4 low = asfloat(b.Load4(s + 512u)), one = asfloat(b.Load4(s + 828u)), two = asfloat(b.Load4(s + 844u)), all4 = asfloat(b.Load4(s + 392u)), lots = asfloat(b.Load4(s + 412u));
    float2 edges = asfloat(b.Load2(s + 440u)), span = asfloat(b.Load2(s + 700u));
    float from = asfloat(b.Load(s + 552u));
    float mud = grown(on.r, asfloat(b.Load2(s + 496u)), two.w) * mask.z * two.z * all4.w;
    float grime = max(grown(on.r, asfloat(b.Load2(s + 528u)), one.y) * mask.x * one.x * all4.x, spared ? 0.0 : mask.x * asfloat(b.Load(s + 352u)));
    grime = max(grime, max(grown(on.r, low.zw, one.w) * mask.y * one.z * all4.y, grown(on.r, low.xy, two.y) * mask.z * two.x * all4.z));
    grime = max(grime, edges.y * saturate((bare * on.b - from) / max(1.0 - from, 1e-4)));
    [branch] if (lots.x != 0.0 || edges.x != 0.0)
    {
        float3 p = tap(matWord(list + 20u), coordinates(60u), 0.5).xyz;
        uint2 which = b.Load2(s + 736u);
        grime += lots.x * (pickOf(p, which.x) - 0.5) * saturate(on.b * 2.0 - 1.0) + edges.x * (pickOf(p, which.y) - 0.5) * saturate(1.0 - 2.0 * on.b);
    }
    [branch] if (!(flags & 0x10000u) && any(lots.yzw != 0.0))
    {
        float3 p = tap(matWord(list + 36u), moved(coordinates(56u), size * asfloat(b.Load(s + 488u)), 0.0), 0.5).xyz - 0.5;
        grime += lots.y * saturate(1.0 - 2.0 * on.g) * p.x + lots.z * saturate(4.0 * on.g - 3.0) * p.y + lots.w * saturate(2.0 * on.g - 1.0) * p.z;
    }
    float all_ = much * max(lerp(span.x, span.y, max(saturate(grime), mud)), mud);
    mud *= much;
    if (!(all_ > 0.0)) return;
    float4 wet = asfloat(b.Load4(s + 748u)), at = asfloat(b.Load4(s + 660u)), its = asfloat(b.Load4(s + 324u));
    float2 hides = asfloat(b.Load2(s + 692u)), fills = asfloat(b.Load2(s + 556u));
    float damp = rise(on.r, wet.y - wet.z, wet.y) * max(asfloat(b.Load(s + 620u)) * mud, wet.x), dull = rise(all_, asfloat(b.Load(s + 872u)), 1.0);
    colour = lerp(colour, asfloat(b.Load3(s + 240u)) * (1.0 - wet.w * damp), rise(all_, hides.x, hides.y));
    finish.x = lerp(finish.x, its.z, rise(all_, at.x, at.y));
    finish.y = lerp(finish.y, lerp(its.x, asfloat(b.Load(s + 764u)), damp), rise(all_, at.z, at.w));
    coat = saturate(coat + dull * float2(-asfloat(b.Load(s + 40u)), asfloat(b.Load(s + 200u))));
    fold = lerp(fold, 1.0, mud == fills.x ? 0.0 : saturate((mud - fills.x) / (fills.y - fills.x)));
    NOTE(16, asuint(all_)) NOTE(4, asuint(rise(all_, hides.x, hides.y)))
}
// A paint's picture: along it, the row and which of the pile.
float3 coatOf(uint table, uint row, float along)
{
    table &= 0x7ffffffu;
    if (table == 0u || table >= 606782u || (row & 0xffffu) == 0xffffu) return 0.0;
    Texture2DArray<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(table)];
    return t.SampleLevel(wrapLinear, float3(clamp(along, 0.004, 0.996), (float(row & 255u) + 0.5) / 256.0, float((row >> 8) & 255u)), 0.0).rgb;
}
// Wear. Where the vertex colours and a picture say so the paint is gone: to the bare
// metal, the third coat of each paint, rusty or not; around it to the undercoat, the second.
float3 rubbed(uint2 said, uint at, float3 seen, float3 on)
{
    float3 v = saturate(on * (bytes4(rawWord(said, at)).rgb * seen + bytes4(rawWord(said, at + 4u)).rgb) / 255.0), hard = bytes4(rawWord(said, at + 8u)).rgb;
    return select(v > 0.0, pow(max(v, 1e-6), 100.0 / max(0.0015379 * hard * hard, 0.001)), 0.0);
}
float past(float v, uint word, uint from) { return (v * 255.0 - float((word >> from) & 255u)) / max(float((word >> (from + 8u)) & 255u), 0.001); }
bool worn(uint2 said, uint row, uint look, uint flags, uint list, bool far, float spots, out float bare, out float under, out float2 along)
{
    bare = 0.0; under = 0.0; along = 0.0;
    uint2 states = world.Load2(OFF_STATES);
    uint how = said.x ? rawWord(said, row + 48u) : 0u;
    if (states.x == 0u || !(how & 1u) || (flags & 768u) == 768u) return false;
    ByteAddressBuffer b = ResourceDescriptorHeap[states.x];
    uint s = states.y + (rawWord(gLooks.xy, look * 48u + 36u) >> 16) * 1580u;
    float2 most = asfloat(b.Load2(s + 544u));
    if (!(max(most.x, most.y) > 0.0)) return false;
    uint which = b.Load(s + 944u), a = rawWord(said, row + 36u), c = rawWord(said, row + 20u);
    float3 on = vertexColour(which == 1u ? 48u : (which == 2u ? 52u : 4u)).rgb;
    float size = asfloat(b.Load(s + 956u));
    Uv u = coordinates(16u);
    float3 seen = tap(matWord(list + (far ? 32u : 40u)), moved(u, size * f16tof32(a), float2((a >> 16) & 255u, a >> 24) / 255.0), 0.0).rgb;
    if (!(flags & 512u))
    {
        float3 m = rubbed(said, row + 24u, seen, on);
        float4 v = float4(m, f16tof32(rawWord(said, row + 52u)) * spots);
        uint2 p = uint2(rawWord(said, row + 64u), rawWord(said, row + 68u)), q = uint2(rawWord(said, row + 80u), rawWord(said, row + 84u));
        float4 soft = 255.0 / max(bytes4(rawWord(said, row + 88u)), 0.001);
        bare = saturate(most.x * saturate(saturate(past(v.x, p.x, 0u)) + saturate(past(v.y, p.y, 0u)) + saturate(past(v.z, p.y, 16u)) + saturate(past(v.w, p.x, 16u))));
        along.x = max(saturate(saturate(past(v.x, q.x, 0u) * soft.x) + saturate(past(v.y, q.y, 0u) * soft.y) + saturate(past(v.z, q.y, 16u) * soft.z)), saturate(past(v.w, q.x, 16u) * soft.w));
    }
    if (!(flags & 256u) && bare < 1.0)
    {
        if (!(how & 2u)) seen = tap(matWord(list + (far ? 64u : 76u)), moved(u, size * f16tof32(c), float2((c >> 16) & 255u, c >> 24) / 255.0), 0.0).rgb;
        uint p = rawWord(said, row + 72u);
        float3 m = rubbed(said, row + 8u, seen, float3(saturate(on.x - (on.y + on.z) * float((p >> 16) & 255u) / 255.0), on.yz));
        float all_ = saturate(m.x + m.y + m.z);
        under = saturate(past(all_, p, 0u)) * (1.0 - bare) * most.y;
        along.y = saturate(past(all_, rawWord(said, row + 76u), 0u));
    }
    return bare + under > 0.0;
}
// Stripes, signs and names over the paint, each in a frame of its own. The
// title's: a picture that is the colour, or says where three colours go.
void marked(uint2 rows, uint which, inout float3 colour)
{
    uint at = which * 64u + rows.y;
    ByteAddressBuffer b = ResourceDescriptorHeap[rows.x];
    uint4 w = b.Load4(at);
    uint form = w.x & 255u, picture = b.Load(at + 36u);
    if (picture == 0u) return;
    Uv u = coordinates(form < 3u ? (form == 1u ? 12u : 16u) : (form > 3u ? 60u : 56u)), v;
    float2 x = float2(f16tof32(w.z), f16tof32(w.z >> 16)), y = float2(f16tof32(w.w), f16tof32(w.w >> 16));
    v.at = float2(dot(u.at, x), dot(u.at, y)) + float2(f16tof32(w.y), f16tof32(w.y >> 16));
    v.e = float2(dot(u.e, x), dot(u.e, y)); v.f = float2(dot(u.f, x), dot(u.f, y));
    if (any(v.at <= 0.0) || any(v.at >= 1.0)) return;
    float4 c = tap(picture, v, 0.0);
    float much = c.a;
    float3 its = c.rgb * c.a;
    if (asfloat(b.Load(at + 48u)) != 0.0)
    {
        uint3 of = b.Load3(at + 20u);
        float4 one = bytes4(of.x) / 255.0, two = bytes4(of.y) / 255.0, three = bytes4(of.z) / 255.0;
        float3 k = c.rgb * float3(one.a, two.a, three.a);
        much = saturate((k.x + k.y + k.z) * c.a);
        its = saturate((one.rgb * k.x + two.rgb * k.y + three.rgb * k.z) * c.a);
    }
    colour = colour * (1.0 - much) + its * much;
}
bool carPart(uint number)
{
    return number == 1u || number == 10u || number == 16u || number == 40u || number == 58u || number == 145u || number == 147u || number == 156u
        || number == 186u || number == 191u || number == 204u || number == 264u || number == 300u;
}
// Those that glow (the numbers of GLOWS below), a bit each.
static const uint GLOWING[16] = { 0x0u, 0x2004u, 0x1u, 0x24100000u, 0x40000000u, 0x440080u, 0x10000000u, 0x4000u, 0x10002000u, 0x1000001u, 0x4u, 0x40u, 0x0u, 0x0u, 0x0u, 0x0u };
// Of them the ones with a room behind (ROOMS below).
bool roomy(uint number) { return number == 64u || number == 178u || number == 220u || number == 288u; }
bool glowing(uint number) { return number < 512u && ((GLOWING[number >> 5] >> (number & 31u)) & 1u); }
// Materials whose colour takes long to find: vehicles, people, layers of paint,
// walls, and what glows. "shade" (-DLIGHT_ONES) leaves them to "shadeHeavy", for in
// one program for all every ray pays for what the longest needs to remember.
bool heavy(uint head)
{
    uint number = head >> 22;
    if (!gKnown || number >= 512u) return false;
    uint kind = ruleOf(number) & 7u;
    return carPart(number) || glowing(number) || kind == 2u || kind == 3u || kind == 6u || (kind == 0u && (head & 7u) == 2u);
}
bool painted(uint number, uint family, uint record, uint instance, out float3 colour)
{
    [unroll] for (uint i = 0; i < 23u; i++) { NOTE(i, 0u) }
    colour = 0.05;
    if (number == 16u || number == 147u) return true;                  // tyres
    bool rim = number == 156u || number == 40u || number == 186u, far = number == 10u;
    bool ours = rim || far || number == 1u || number == 58u || number == 300u || number == 264u || number == 145u || number == 191u || number == 204u;
    // One whose number was never seen, but the title calls it a vehicle.
    if (!ours && !(family == 2u && ((ruleOf(number)) & 7u) == 0u)) return false;
    colour = rim ? 0.30 : 0.28;
    if (!ours) unruled(number);
    // 255: none, or not known.
    uint over = (number == 156u || number == 40u) ? 196u : (number == 204u ? 224u : ((!ours || number == 191u) ? 255u : 208u));
    uint2 coats = world.Load2(OFF_WORN + 32u), said = world.Load2(OFF_PATH + 568u);
    uint paints = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 48u) & 0x7ffffffu;
    NOTE(14, paints)
    // As the title does: a vehicle without paints of its own wears the plain ones.
    if (paints == 0u) paints = world.Load(OFF_WORN + 24u) & 0x7ffffffu;
    if (coats.x == 0u || paints == 0u || paints >= 606782u) return true;
    ByteAddressBuffer vb = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    ByteAddressBuffer p = ResourceDescriptorHeap[NonUniformResourceIndex(paints)];
    uint shift = shiftOf(paints), part = vb.Load(vertexAt(4u).x) >> 24;
    uint paint = p.Load(part * 4u + shift), first = p.Load(1024u + shift);
    NOTE(1, part) NOTE(8, first) NOTE(9, paint) NOTE(17, shift) NOTE(21, vb.Load(vertexAt(4u).x))
    // An empty list is no paint: the first of all coats made every car alike.
    if (first == 0u) return true;
    if (paint >= 256u) paint = 0u;
    uint list = recordWord(record, 64), constants = recordWord(record, 96);
    float4 own = tap(matWord(list), either(matReal(constants + 20u) == 1.0, coordinates(12u), coordinates(16u)), 0.5);
    float along = saturate(own.y);
    uint coat = (first + paint) * 228u, rgb = rawWord(coats, coat + 16u) & 0xffffffu;
    NOTE(3, rgb) NOTE(4, rawWord(coats, coat + 20u)) NOTE(5, over == 255u ? 0u : matWord(constants + over)) NOTE(6, rawWord(coats, coat + 24u))
    NOTE(7, uint(own.r * 255.0) | uint(own.g * 255.0) << 8 | uint(own.b * 255.0) << 16) NOTE(10, rawWord(coats, coat)) NOTE(20, rawWord(coats, coat + 4u))
    NOTE(18, said.x ? rawWord(said, (first + paint) * 100u + 48u) : 0u)
    if (rgb != 0u)
    {
        colour = bytes4(rgb).rgb / 255.0;
        if (said.x != 0u && (rawWord(said, (first + paint) * 100u + 48u) & 0x10000000u))
            colour = (bytes4(rawWord(coats, coat + 4u)).rgb * saturate(1.0 - 2.0 * along)
                    + bytes4(rawWord(coats, coat + 80u)).rgb * saturate(1.0 - 2.0 * abs(along - 0.5))
                    + bytes4(rawWord(coats, coat + 156u)).rgb * saturate(2.0 * along - 1.0)) / 255.0;
    }
    else
    {
        uint row = rawWord(coats, coat + 20u), table = matWord(list + (far ? 28u : 32u)) & 0x7ffffffu;
        if (table == 0u || table >= 606782u || (row & 0xffffu) == 0xffffu) return true; // (all ones: none)
        // A pile of pictures: the row's second byte says which. Read as how
        // blurred the first one is, whole cars came out magenta.
        colour = coatOf(table, row, along);
    }
    if (over != 255u) colour = lerp(colour, own.rgb, saturate(matReal(constants + over)));
    // How much of a metal, and how rough: from, to, as a picture says; and how
    // much light gets into the folds.
    float fold = 1.0;
    float3 wear = 0.5;
    float2 coated = 0.0; // how much varnish there is on it, and how rough that is
    if (number != 191u)
    {
        wear = tap(matWord(list + (far ? 60u : 68u)), either(matReal(constants + 20u) == 1.0, coordinates(12u), coordinates(16u)), float4(0.5, 0.5, 1.0, 1.0)).xyz;
        // (A paint that turns from one into the next is all three of them, each for its part.)
        bool turns = said.x != 0u && (rawWord(said, (first + paint) * 100u + 48u) & 0x10000000u);
        float3 parts = turns ? float3(saturate(1.0 - 2.0 * along), saturate(1.0 - 2.0 * abs(along - 0.5)), saturate(2.0 * along - 1.0)) : float3(1.0, 0.0, 0.0);
        gFinish = 0.0;
        [loop] for (uint i = 0; i < (turns ? 3u : 1u); i++)
        {
            float4 finish = bytes4(rawWord(coats, coat + i * 76u + 24u)) / 255.0;
            uint top = rawWord(coats, coat + i * 76u + 60u);
            if ((top >> 24) & 1u) finish.zw = float((top >> 16) & 255u) / 255.0; // as rough everywhere
            gFinish += parts[i] * float2(lerp(finish.x, finish.y, wear.x), lerp(finish.z, finish.w, wear.y));
            coated += parts[i] * float2(top & 255u, (top >> 8) & 255u) / 255.0;
        }
        gVarnish = true;
        fold = wear.z;
    }
    uint row_ = ((instance >> 10) & 8191u) * 68u, flags = rawWord(gLists.zw, row_ + 16u), look = rawWord(gLists.zw, row_ + 20u);
    float bare, under;
    float2 how;
    if (ours && !rim && number != 191u && worn(said, (first + paint) * 100u, look, flags, list, far, own.z, bare, under, how))
    {
        uint table = matWord(list + (far ? 28u : 32u)), third = coat + 152u, second = coat + 76u;
        float3 metal = lerp(bytes4(rawWord(coats, third + 16u)).rgb / 255.0, coatOf(table, rawWord(coats, third + 20u), saturate(own.x)), how.x);
        colour = colour * (1.0 - bare - under) + metal * bare + coatOf(table, rawWord(coats, second + 20u), how.y) * under;
        float4 a = bytes4(rawWord(coats, third + 24u)) / 255.0, b = bytes4(rawWord(coats, second + 24u)) / 255.0;
        gFinish = gFinish * (1.0 - bare - under) + float2(lerp(a.x, a.y, wear.x), lerp(a.z, a.w, wear.y)) * bare + float2(lerp(b.x, b.y, wear.x), lerp(b.z, b.w, wear.y)) * under;
        coated.x *= 1.0 - bare - under;
    }
    if (ours && !rim && !far)
    {
        uint marks = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 60u) & 0x7ffffffu;
        if (marks == 0u) marks = world.Load(OFF_WORN + 28u) & 0x7ffffffu;
        uint2 rows = world.Load2(OFF_WORN + 40u);
        if (rows.x != 0u && marks != 0u && marks < 606782u)
        {
            ByteAddressBuffer m = ResourceDescriptorHeap[NonUniformResourceIndex(marks)];
            uint2 which = uint2(m.Load(part * 16u + 8u + shiftOf(marks)), m.Load(part * 16u + shiftOf(marks))) & 65535u;
            NOTE(15, which.x) NOTE(16, which.y)
            if (which.x) marked(rows, which.x, colour);
            if (which.y) marked(rows, which.y, colour);
        }
    }
    if (number != 191u)
    {
        // The varnish makes it as smooth as itself: polished paint and dull paint differ by that alone.
        if (ours && !rim && !far) soiled(list, look, flags, said.x != 0u && (rawWord(said, (first + paint) * 100u + 48u) & 8u), 1.0 - own.y, colour, gFinish, coated, fold);
        gFinish.y = lerp(gFinish.y, max(coated.y * coated.y, 0.001), saturate(coated.x));
        colour *= fold;
    }
    return true;
}
bool vehicle(uint number, uint family, uint record, uint instance, out float3 colour)
{
    if (!painted(number, family, record, instance, colour)) return false;
#ifdef NOTES
    uint row;
    if (number != 16u && number != 147u && newRow(OFF_CARS, 96u, 12u, 1u + number + (instance << 10), row))
    {
        gCar[0] = instance; gCar[2] = record; gCar[19] = recordWord(record, 0);
        gCar[11] = asuint(colour.r); gCar[12] = asuint(colour.g); gCar[13] = asuint(colour.b);
        [loop] for (uint i = 0; i < 23u; i++) world.Store(row + 4u + i * 4u, gCar[i]);
    }
#endif
    return true;
}
// People. What they wear is a mask and up to three rows of a palette, which of
// them is said for each; or, of several cloths, a picture of which cloth is
// where, and of each a dark, a middle and a light colour (its print is left out).
//  how: 0, 4 the place of the mask; 8 and more, less 4, that of a picture that is
//  the colour itself: skin, faces, eyes; 32 cloths, 33 a weapon's
float3 person(uint record, uint instance, uint how)
{
    uint list = recordWord(record, 64);
    if (how >= 8u && how < 32u) return tap(matWord(list + (how - 4u) * 4u), coordinates(12u), float4(0.3, 0.2, 0.15, 1)).rgb;
    uint2 worn = world.Load2(OFF_WORN), cloths = world.Load2(OFF_WORN + (how == 33u ? 16u : 8u));
    if (worn.x == 0u || cloths.x == 0u) return 0.2;
    uint mine = (((rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 52u) >> 13) & 8191u) + ((recordWord(record, 92) >> 8) & 255u)) * 48u;
    if (how >= 32u)
    {
        uint at = how == 32u ? rawWord(worn, mine + 28u) : recordWord(record, 56), which;
        if (rawWord(cloths, at + 3600u) & (1u << (((recordWord(record, 108) >> 24) + 1u) & 31u)))
        {
            uint slot = rawWord(cloths, at) & 0x7ffffffu;
            if (slot == 0u || slot >= 606782u) return 0.2;
            Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
            uint2 size; t.GetDimensions(size.x, size.y);
            which = uint(63.0 * t.Load(int3(int2(frac(coordinates(12u).at) * float2(size)), 0)).x);
        }
        else
        {
            ByteAddressBuffer vb = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
            which = uint(0.2470588 * float((vb.Load(vertexAt(4u).x) >> 8) & 255u));
        }
        at += min(which, 7u) * 16u;
        // How light its weave is, over all of it.
        float weave = 0.5;
        uint slot = rawWord(cloths, at + 1936u) & 0x7ffffffu;
        if (slot != 0u && slot < 606782u)
        {
            Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
            weave = saturate(t.SampleLevel(wrapLinear, 0.5, 16.0).y);
        }
        float4 mid = bytes4(rawWord(cloths, at + 2324u)) / 255.0;
        float3 end = bytes4(rawWord(cloths, at + (weave < 0.5 ? 2320u : 2328u))).rgb / 255.0;
        return lerp(weave, lerp(mid.rgb, end, abs(weave - 0.5) * 2.0), mid.a);
    }
    float3 m = tap(matWord(list + how * 4u), coordinates(12u), 0.5).rgb;
    uint slot = recordWord(record, 60) & 0x7ffffffu, rows = rawWord(worn, mine + 4u);
    if (slot == 0u || slot >= 606782u || (rows & 255u) == 255u) return m;
    Texture2D<float4> p = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    float step_ = asfloat(rawWord(worn, mine)), along = clamp(m.y, 0.002, 0.998);
    float3 colour = p.SampleLevel(wrapLinear, float2(along, step_ * (0.5 + float(rows & 255u))), 0.0).rgb;
    uint second = (rows >> 8) & 255u, third = (rows >> 16) & 255u;
    if (second != 255u) colour = lerp(colour, p.SampleLevel(wrapLinear, float2(along, step_ * (0.5 + float(second))), 0.0).rgb, m.x);
    if (third != 255u) colour = lerp(colour, p.SampleLevel(wrapLinear, float2(along, step_ * (0.5 + float(third))), 0.0).rgb, m.z);
    return colour;
}
// False where the material's program is not one of those known.
bool titleColour(uint4 head, uint record, uint instance, float u, out float3 colour)
{
    colour = 0;
    uint number = head.x >> 22;
    if (!gKnown || number >= 512u) return false;
#ifndef LIGHT_ONES
    if (vehicle(number, head.x & 7u, record, instance, colour)) return true;
#endif
    uint rule = ruleOf(number), kind = rule & 7u;
    if (kind == 0u)
    {
        if (rule != 0u)
        {
            // Road signs: the board. Their letters, each drawn from a list, are left out.
            uint board = recordWord(record, 96) + (rule >> 3);
            colour = saturate(float3(matReal(board), matReal(board + 4u), matReal(board + 8u)));
            return true;
        }
        unruled(number);
        uint strange;
        if (newRow(OFF_STRANGE, 32u, 8u, 1u + number, strange))
        {
            world.Store3(strange + 4u, uint3(head.x, head.y, instance));
            world.Store4(strange + 16u, uint4(recordWord(record, 52), recordWord(record, 60), recordWord(record, 64), recordWord(record, 96)));
        }
        return false;
    }
    uint list = recordWord(record, 64), constants = recordWord(record, kind == 3u ? 56 : 96);
    Uv uv0 = placed(coordinates(12u), number, instance, constants);
#ifndef LIGHT_ONES
    if (kind == 6u) { colour = person(record, instance, rule >> 3); return true; }
    if (kind == 3u) { colour = walls(list, constants, uv0, u, rule >> 3); return true; }
#endif
    if (kind == 7u) { colour = tap(matWord(list), uv0, float4(0.3, 0.3, 0.3, 1)).rgb; return true; }
    uint row = tintRow(number, instance, constants);
#ifndef LIGHT_ONES
    if (kind == 2u) { colour = layered(list, constants, uv0, row, rule >> 3); return true; }
#endif
    uint palette = matWord(list + (kind == 1u ? 8u : (kind == 5u ? 12u : 4u)));
    float3 tint = paletteTint(palette, row, paletteIndex(16u));
    if (kind == 4u) { colour = tint; return true; }
    float3 base = tap(matWord(list + (kind == 5u ? 4u : 0u)), uv0, float4(1, 1, 1, 1)).rgb;
    uint edge = EDGES[rule >> 3];
    if (edge != 0u)
    {
        // Worn edges: the tint gives way, or another paint takes over.
        float width = (edge & 255u) == 255u ? 0.0 : matReal(constants + (edge & 255u) * 4u);
        float amount = matReal(constants + ((edge >> 8) & 255u) * 4u);
        if (width != 0.0 || amount != 0.0)
        {
            float wear = 0.0;
            if (width != 0.0) wear = kind == 5u ? tap(matWord(list + 16u), uv0, 0.0).z : 1.0 - tap(matWord(list + 4u), uv0, float4(1, 1, 1, 1)).w;
            float keep = 1.0 - wear * width, sharp = smooth3(saturate(2.0 * keep));
            tint = lerp(1.0, tint, amount * (sharp - keep) + keep);
            uint at = constants + (edge >> 16) * 4u;
            float3 other = linearOf(float3(matReal(at), matReal(at + 4u), matReal(at + 8u)));
            tint = lerp(tint, other, saturate(amount * smooth3(saturate(1.0 - 2.0 * wear * width))));
        }
    }
    colour = saturate(tint * base);
    return true;
}

// ----------------------------------------------------------- what glows
// Signs, screens, tubes, lit panels: as the title's resolve programs make
// their light. Places in the material's constants and texture list, 255 none:
//  number, picture, its turn, hour (day, night), colour, share of the base,
//  other coordinates, facing, power, mask
struct Glow { uint number, picture, turn, hour, colour, share, other, facing, power, mask; };
static const Glow GLOWS[16] = {
    { 122u, 24u, 52u, 24u, 32u, 44u, 64u, 76u, 80u, 255u },
    { 125u, 24u, 84u, 52u, 64u, 76u, 96u, 108u, 112u, 255u },
    { 284u, 24u, 216u, 188u, 196u, 208u, 228u, 240u, 244u, 255u },
    { 116u, 28u, 132u, 100u, 112u, 124u, 144u, 156u, 160u, 255u },
    { 34u, 24u, 52u, 24u, 32u, 44u, 64u, 108u, 112u, 255u },
    { 322u, 24u, 56u, 28u, 36u, 48u, 68u, 112u, 116u, 255u },
    { 238u, 28u, 52u, 24u, 32u, 44u, 255u, 72u, 80u, 24u },
    { 167u, 28u, 52u, 24u, 32u, 44u, 255u, 100u, 112u, 24u },
    { 312u, 32u, 52u, 24u, 32u, 44u, 255u, 84u, 96u, 24u },
    { 45u, 32u, 52u, 24u, 32u, 44u, 255u, 76u, 80u, 24u },
    { 358u, 255u, 255u, 24u, 255u, 44u, 255u, 76u, 80u, 255u },
    { 158u, 255u, 255u, 24u, 255u, 44u, 255u, 76u, 80u, 255u },
    { 182u, 28u, 52u, 24u, 32u, 44u, 64u, 76u, 80u, 255u },
    { 269u, 28u, 52u, 24u, 32u, 44u, 64u, 76u, 80u, 255u },
    { 288u, 40u, 52u, 24u, 32u, 44u, 64u, 80u, 84u, 255u },
    { 1023u, 255u, 255u, 255u, 255u, 255u, 255u, 255u, 255u, 255u } };
int glowRow(uint number)
{
    if (!glowing(number)) return -1;
    [loop] for (uint i = 0; i < 15u; i++) if (GLOWS[i].number == number) return int(i);
    return -1;
}
// The switch, dimmer, colour and blinking of this very sign.
float3 stateOf(uint instance)
{
    uint2 states = world.Load2(OFF_PATH + 484u);
    if (states.x == 0u) return 1.0;
    uint look = rawWord(gLists.zw, ((instance >> 10) & 8191u) * 68u + 20u);
    uint at = (rawWord(gLooks.xy, look * 48u + 16u) >> 16) * 24u;
    uint rgb = rawWord(states, at + 4u), curve = rawWord(states, at + 12u);
    float3 v = asfloat(rawWord(states, at)) / 255.0 * bytes4(rgb).rgb;
    if (int(curve) >= 0)
    {
        uint a = rawWord(states, at + 16u) & 0x7ffffffu, b = rawWord(states, at + 20u) & 0x7ffffffu;
        float2 uv = float2(asfloat(rawWord(states, at + 8u)), asfloat(curve));
        if (a != 0u && a < 606782u) { Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(a)]; v *= t.SampleLevel(wrapLinear, uv, 0.0).rgb; }
        if (b != 0u && b < 606782u) { Texture2D<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(b)]; v *= t.SampleLevel(wrapLinear, uv, 0.0).x; }
    }
    return all(isfinite(v)) ? max(v, 0.0) : 0.0;
}
// Things that stand in series (tubes, signs, screens) each have a light of their own, not that of their
// kind: its colour and how strong it is, or the colour that a group shares, or that of the lamp it belongs
// to. Read as the others are they all had one state, and that of something else: screens were dark in
// mirrors, or far too bright. "paint": the colour alone, which some of them wear.
// (One that blinks shines steadily here, and the flicker of its lamp is left out.)
bool inRow(uint number) { return number == 34u || number == 167u || number == 322u; }
float3 stateOfOne(uint instance, out float3 paint)
{
    paint = 0.0;
    uint row = ((instance >> 10) & 8191u) * 68u, each = (instance & 1023u) << 7;
    uint own = rawWord(gLists.zw, row + 56u), lamp = rawWord(gLists.zw, row + 60u);
    if (own == 0xffffffffu) return 0.0;
    own += each;
    uint name = matWord(own + 116u), way = (name >> 16) & 32767u;
    float power = matReal(own + 124u);
    paint = bytes4(matWord(own + 112u)).rgb / 255.0;
    if (name == 0xffffffffu || !(name & 32768u))
    {
        uint2 from = way < 248u ? world.Load2(OFF_SHARED) : gLists.xy;
        uint at = way < 248u ? way * 16u : lamp + each + 32u;
        if (way < 248u ? from.x != 0u : lamp != 0xffffffffu)
        {
            // (Neighbouring rays may ask the one and the other.)
            ByteAddressBuffer said = ResourceDescriptorHeap[NonUniformResourceIndex(from.x)];
            float4 v = asfloat(said.Load4(from.y + at));
            // The less of it the more its own first byte says: towards grey.
            paint = lerp(v.rgb, dot(v.rgb, float3(0.2125, 0.7154, 0.0721)), paint.x);
            power *= v.w;
        }
        else if (way >= 248u && way < 384u) paint = 0.0;
        // A build that does not say where the groups' colours are: as before, by its kind. Its own bytes are no colour here.
        else if (way < 248u) { paint = 1.0; return stateOf(instance); }
    }
    float3 v = paint * power;
    if (!all(isfinite(paint))) paint = 1.0;
    return all(isfinite(v)) ? max(v, 0.0) : 0.0;
}
// What a screen shows. Its other picture is the grid of its diodes, many times over
// the screen; this one has coordinates of its own, and a matrix that says which part
// of a sheet of ads is on. Read as the grid is, the sheet came out as many times.
float3 shown(Glow g, uint list, uint c, uint instance)
{
    Uv uv = coordinates(16u);
    if (g.number == 167u) uv = celled(uv, g.number, instance, c);
    Uv now = carried(uv, instance, c + 8u, 1.0);
    if (g.number == 45u)
    {
        // Wavy: another picture says how far off each point is.
        uv.at += matReal(c + 64u) * (tap(matWord(list + 28u), now, 0.5).xy * 2.0 - 1.0);
        return tap(matWord(list + g.mask), uv, 1.0).rgb;
    }
    float3 one = tap(matWord(list + g.mask), now, 1.0).rgb;
    if (g.number != 312u) return one;
    // A third picture that slides over it.
    Uv over = coordinates(56u);
    over.at += float2(matReal(c + 64u), matReal(c + 68u)) * asfloat(world.Load(OFF_MOVES + 16u)) * 0.1591549;
    float4 two = tap(matWord(list + 28u), over, 0.0);
    float3 screen = 1.0 - saturate(1.0 - one) * saturate(1.0 - two.rgb), both = two.rgb;
    uint how = uint(max(matReal(c + 72u), 0.0));
    if (how == 1u) both = min(one, two.rgb);
    else if (how == 2u) both = one * two.rgb;
    else if (how == 3u) both = screen;
    else if (how == 4u) both = lerp(2.0 * one * two.rgb, 2.0 * screen - 1.0, round(one));
    else if (how > 4u) both = 1.0;
    return lerp(one, both, two.a);
}
float3 titleGlow(uint row, uint record, uint instance, float facing)
{
    Glow g = GLOWS[row];
    uint list = recordWord(record, 64), c = recordWord(record, 96);
    float day = matReal(c + g.hour), night = matReal(c + g.hour + 4u);
    float amount = night < 0.0 ? day : lerp(day, night, asfloat(world.Load(OFF_PATH + 492u)));
    if (!(amount > 0.0) || !isfinite(amount)) return 0.0;
    float3 paint = 1.0, light = (inRow(g.number) ? stateOfOne(instance, paint) : stateOf(instance)) * amount;
    if (!any(light > 0.0)) return 0.0;
    if (g.facing != 255u) { float k = matReal(c + g.facing); if (k > 0.0) light *= pow(facing, k); }
    Uv uv0 = placed(coordinates(12u), g.number, instance, c), uv = uv0;
    if (g.other != 255u && round(matReal(c + g.other)) != 0.0) uv = placed(coordinates(16u), g.number, instance, c);
    // (Two of them take no colour from their corners, and those of 358 and 158 is black to the rays.)
    float3 hue = g.number == 358u || g.number == 158u ? 0.0 : (g.number == 288u ? 1.0 : vertexColour(48u).rgb);
    if (g.colour != 255u) hue *= float3(matReal(c + g.colour), matReal(c + g.colour + 4u), matReal(c + g.colour + 8u));
    if (g.picture != 255u)
    {
        float2 r = float2(matReal(c + g.turn), matReal(c + g.turn + 4u));
        uv.at = float2(r.x * uv.at.x - r.y * uv.at.y, r.y * uv.at.x + r.x * uv.at.y);
        uv.e = float2(r.x * uv.e.x - r.y * uv.e.y, r.y * uv.e.x + r.x * uv.e.y);
        uv.f = float2(r.x * uv.f.x - r.y * uv.f.y, r.y * uv.f.x + r.x * uv.f.y);
        hue *= tap(matWord(list + g.picture), uv, 0.0).rgb;
    }
    if (g.mask != 255u) hue *= shown(g, list, c, instance);
    float3 p = float3(matReal(c + g.power), matReal(c + g.power + 4u), matReal(c + g.power + 8u));
    light *= select(p == 0.0, 1.0, pow(max(hue, 1e-8), p));
    float4 base = tap(matWord(list), uv0, float4(1, 1, 1, 1));
    // Cut out, where the material is: of 116 the corners say how dirty it is, not how much of it there is.
    if (g.number != 288u && (recordWord(record, 0) & 256u) && (g.number == 116u ? 1.0 : vertexColour(4u).w) * base.w <= 0.0001) return 0.0;
    // Its base is painted like that of any other thing: without that a sign in turquoise and pink was as
    // good as white in what mirrors it, and brighter than the sign. (Those of vehicles have no such paint.)
    if (g.number != 182u && g.number != 269u)
        base.rgb *= inRow(g.number) && matReal(c + (g.number == 167u ? 92u : 100u)) > 0.0 ? paint : paletteTint(matWord(list + 8u), tintRow(g.number, instance, c), paletteIndex(16u));
    light *= lerp(1.0, base.rgb, saturate(matReal(c + g.share)));
    return all(isfinite(light)) ? clamp(light, 0.0, 65000.0) : 0.0;
}
// The rooms behind windows are no more than a box: its walls are a picture all around,
// the light on them another one, and curtains hang before it. What comes out through
// the pane, as the title draws it when one looks at it. Its rays alone would light only
// some of the windows, each in a colour of its own: a tower that is all alight stood in
// the water with two windows out of three dark. Places in the constants (of the
// glass, 36 bytes; of the sizes, 24; how thick a curtain is, its light, 20) and in the
// list of pictures; the strength of the lamp and how it fades aside, 0: as other lights.
struct Room { uint number, glass, size, veil, walls, lamps, curtain, lamp, power, facing; };
static const Room ROOMS[4] = {
    { 288u, 240u, 280u, 304u, 24u, 36u, 32u, 0u, 0u, 0u },
    { 220u, 288u, 328u, 356u, 16u, 44u, 28u, 48u, 264u, 352u },
    { 178u, 288u, 328u, 356u, 16u, 44u, 28u, 48u, 264u, 352u },
    { 64u, 304u, 344u, 372u, 16u, 44u, 28u, 48u, 284u, 368u } };
int roomRow(uint number)
{
    if (!roomy(number)) return -1;
    return number == 288u ? 0 : number == 220u ? 1 : number == 178u ? 2 : 3;
}
float3 around(uint handle, float3 way, float size)
{
    uint slot = handle & 0x7ffffffu;
    if (slot == 0u || slot >= 606782u) return 0.0;
    TextureCube<float4> t = ResourceDescriptorHeap[NonUniformResourceIndex(slot)];
    float2 wide; float mips;
    t.GetDimensions(0, wide.x, wide.y, mips);
    if (wide.x < 1.0) return 0.0;
    float3 v = t.SampleLevel(wrapLinear, way, clamp(log2(max(wide.x * gFoot / size, 1.0)), 0.0, max(mips - 1.0, 0.0))).rgb;
    return all(isfinite(v)) ? max(v, 0.0) : 0.0;
}
// Where in its cell, -1 to 1, of so many in a row around the middle.
float inCell(float at, float cell, float many) { return 2.0 * frac(at / cell + 0.5 * fmod(many, 2.0)) - 1.0; }
float3 roomLight(uint row, uint record, float3 n, float3 d, bool mirrored)
{
    Room r = ROOMS[row];
    float3 light = 1.0;
    uint list = recordWord(record, 64), c = recordWord(record, 96);
    bool two = r.lamp != 0u;
    // What of the window is pane, and what is frame or wall.
    Uv uv0 = coordinates(two && matReal(c + 28u) == 1.0 ? 56u : 12u);
    float4 base = tap(matWord(list), uv0, float4(0, 0, 0, 1));
    float pane = base.w < 0.98 ? 1.0 - base.w : 0.0;
    if (pane <= 0.0) return 0.0;
    if (two)
    {
        Uv over = coordinates(matReal(c + 24u) == 1.0 ? 56u : 12u);
        float2 s = float2(matReal(c + 88u), matReal(c + 92u));
        over.at = float2(over.at.x * s.x, 1.0 - s.y * (1.0 - over.at.y)); over.e *= s; over.f *= s;
        if (tap(matWord(list + 20u), over, 0.0).w > 0.98) return 0.0;
        light *= matReal(c + r.power) * tap(matWord(list + r.lamp), uv0, float4(1, 1, 1, 1)).rgb * lerp(1.0, base.rgb, saturate(matReal(c + r.glass + 12u)));
        float k = matReal(c + r.facing);
        if (k > 0.0) light *= pow(saturate(-dot(d, n)), k);
    }
    // Through the glass.
    float nv = max(-dot(d, n), 0.0001), deep = max(matReal(c + r.glass + 16u), 0.0), lean = matReal(c + r.glass + 32u);
    deep += abs(lean) * (min(matReal(c + r.glass + 28u), (lean > 0.0 ? 1.0 / nv : nv) * deep) - deep);
    light *= exp2(-1.442695 * float3(matReal(c + r.glass), matReal(c + r.glass + 4u), matReal(c + r.glass + 8u)) * (1.0 - matReal(c + r.glass + 12u) * base.rgb) * max(deep, 0.0));
    // How large the room is, and how it is turned: of the material, or of the wall's corners.
    ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(gVb)];
    uint4 told = (b.Load(vertexAt(52u).x) >> uint4(0u, 8u, 16u, 24u)) & 255u;
    float2 at = coordinates(56u).at, own = coordinates(60u).at;
    bool each = round(matReal(c + r.veil + 8u)) == 1.0;
    float unit = each ? 1.0 - own.y : matReal(c + r.size + 12u), tall = each ? unit * own.x : unit * matReal(c + r.size + 16u);
    float cell = unit * (each ? float(told.y) / 51.0 : matReal(c + r.size + 8u)), depths = each ? 1.0 + float(told.x >> 2) : 1.0 + round(0.125 * float(told.x));
    float wide = max(round(float(told.w) * 0.0784314), 1.0), floors = max(round(matReal(c + r.size + 4u)), 1.0), more = round(matReal(c + r.size));
    float rooms = more < 1.0 ? max(more + wide - 1.0, 1.0) : wide * more, turned = each ? float(told.x & 3u) : round(float(told.y) / 85.0);
    float3 box = float3(cell * depths, unit * wide, floors * tall);
    if (!all(box > 0.01) || !all(isfinite(box))) return 0.0;
    float3 along = normalize(float3(-n.y, n.x, 1e-5)) * (mirrored ? -1.0 : 1.0), down = float3(0.0, 0.0, -1.0);
    // From the pane, half a box before its middle, to the wall behind.
    float3 from = float3(0.5, at.x - 0.5, (0.5 - at.y) * unit / box.z) * box, way = float3(min(dot(d, n), -0.001), dot(d, along), dot(d, down));
    float3 far = (select(way < 0.0, -0.5, 0.5) * box - from) / select(abs(way) < 1e-5, 1e-5, way);
    float gone = max(min(far.x, min(far.y, far.z)), 0.0);
    float3 to = from + way * gone;
    float x = far.x <= gone ? -1.0 : inCell(to.x, cell, depths);
    float y = far.y <= gone ? (way.y < 0.0 ? -1.0 : 1.0) : inCell(to.y, box.y / rooms, rooms);
    float z = far.z <= gone ? (way.z < 0.0 ? -1.0 : 1.0) : inCell(to.z, tall, floors);
    float2 q = float2(cos(turned * PI * 0.5), sin(turned * PI * 0.5));
    float3 look = float3(q.x * x - q.y * y, q.y * x + q.x * y, z);
    float3 walls = around(matWord(list + r.walls), look, unit), lamps = around(matWord(list + r.lamps), look, unit);
    // The curtains: four pairs in one picture, each of them also the other way round.
    if (told.z != 255u)
    {
        uint which = told.z < 151u ? told.z / 15u : 9u, place = 1u + which / 2u;
        Uv hang = coordinates(56u);
        float2 cut = float2(frac(at.x * rooms), frac(floors * (0.5 + (at.y - 0.5) * unit / box.z)));
        if (which & 1u) cut.x = 1.0 - cut.x;
        hang.at = 0.5 * (cut + float2(place == 2u || place > 3u, place >= 3u));
        hang.e *= 0.5 * float2(rooms, floors); hang.f *= 0.5 * float2(rooms, floors);
        float4 cloth = tap(matWord(list + r.curtain), hang, 0.0);
        float hides = saturate(cloth.w / max(matReal(c + r.veil), 1e-3));
        walls = lerp(walls, cloth.rgb, hides);
        lamps = lerp(lamps, matReal(c + r.veil + 16u), hides);
    }
    light *= pane * lamps * lerp(walls, base.rgb, saturate(1.2438895 * (base.w - 0.19607)));
    return all(isfinite(light)) ? clamp(light, 0.0, 65000.0) : 0.0;
}
