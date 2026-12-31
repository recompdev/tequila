// Vehicle paint, six G-buffer targets: PS_VehicleLivery*Deferred, with and without the hull's dents.
// Two programs of the game under nine hashes (their files name them). With DETAIL_MAPS: the one that lays detail maps against the
// side of the object a pixel faces. With QUAD_MASK: one that fades by leaving out pixels of each quad.
//
// Every value is worked out in the title's order, and what is written has the same bits as the translation's in 32-bit targets.
// Build with -Gis: the sums that the driver joins or turns round in the translation (a - b - c, a * x + b * x) are written that way here.
//
// What it saves against the translation:
// - The kind of a special surface comes from a table on one word. The title asks for each of its kinds in turn whether the
//   four pixels of the quad have it and whether an earlier one was taken; translated, that is some 190 tests of flags
//   for every pixel of plain paint, and 20 reads of the neighbours. Two are left.
// - Dirt that is nought for the draw or the instance is not worked out, nor are traits whose byte in the paint's record is nought.
// - Words of a record that are read together come in one read. Handles of textures are read where they are used but for the first four:
//   those together, or each texture waits for the one before.

cbuffer Root : register(b0, space0) { uint4 root[5]; };
cbuffer Frame128 : register(b128, space1) { float4 cb128[4096]; };
cbuffer Frame129 : register(b129, space1) { uint4 cb129[4096]; };
ByteAddressBuffer FrameData : register(t128, space1);
ByteAddressBuffer Exposure : register(t129, space1);
ByteAddressBuffer MaterialBase : register(t130, space1);
ByteAddressBuffer CoatRough : register(t131, space1);
ByteAddressBuffer DrawId : register(t132, space1);
ByteAddressBuffer Instances : register(t0, space2);
#ifdef DETAIL_MAPS
ByteAddressBuffer Paints : register(t1, space2);
ByteAddressBuffer Decals : register(t2, space2);
#else
ByteAddressBuffer Decals : register(t1, space2);
ByteAddressBuffer Paints : register(t2, space2);
#endif
ByteAddressBuffer Materials : register(t3, space2);
ByteAddressBuffer Handles : register(t4, space2);
ByteAddressBuffer DecalSets : register(t5, space2);
ByteAddressBuffer Objects : register(t6, space2);
ByteAddressBuffer Draws : register(t7, space2);
ByteAddressBuffer Dirt : register(t8, space2);
ByteAddressBuffer Jitter : register(t9, space2);

static const float byteScale = 0.003921569f;
static const float byteSteps = 254.99998f;

struct Input {
    noperspective float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    nointerpolation uint color3 : COLOR3;
    nointerpolation uint uv20 : TEXCOORD20;
    nointerpolation uint front : SV_IsFrontFace;
    float4 uv0 : TEXCOORD0;
    float2 uv1 : TEXCOORD1;
    float2 uv2 : TEXCOORD2;
    float3 toEye : TEXCOORD3;
    float3 normal : TEXCOORD4;
    float3 uv13 : TEXCOORD13;
    float4 tangent : TEXCOORD5;
    float4 bitangent : TEXCOORD6;
#ifdef DETAIL_MAPS
    float3 along : TEXCOORD7;       // the axes of the side it faces
    float3 across : TEXCOORD8;
#endif
    float3 place : TEXCOORD10;
#ifdef DETAIL_MAPS
    float3 at : TEXCOORD11;         // on the object itself
    float3 facing : TEXCOORD12;
#endif
    float4 before : TEXCOORD19;
    nointerpolation float4 look : TEXCOORD23;
};

struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

// The console's product: nought times anything is nought.
float times(float a, float b)
{
    return (a == 0.0f) ? 0.0f : (a * b);
}

// How far x is from `from` to `to`, and the same eased.
float ramp(float x, float from, float to)
{
    return saturate(times(x - from, 1.0f / (to - from)));
}

float eased(float t)
{
    return (t * t) * mad(t, -2.0f, 3.0f);
}

float byteOf(uint word, uint index)
{
    return float((word >> (index * 8u)) & 255u);
}

float3 bytes3(uint word)
{
    return float3(uint3(word, word >> 8u, word >> 16u) & 255u);
}

// No table here comes near the 2 GiB at which the title caps an address, so one cap does for the words of a record.
uint recordAt(uint offset, uint bias)
{
    return min(offset, 0x7fffff80u) + bias;
}

Texture2D<float4> heapTexture(uint handle)
{
    return ResourceDescriptorHeap[min(handle & 0x7ffffffu, 0x9423eu)];
}

Texture2DArray<float4> heapArray(uint handle)
{
    return ResourceDescriptorHeap[min(handle & 0x7ffffffu, 0x9423eu)];
}

// A layer's mask in one channel: sharpened by a width given as a byte.
float sharpness(float width)
{
    return 100.0f * (1.0f / max(0.001f, 0.0015378703f * (width * width)));
}

float sharpened(float x, float power)
{
    return saturate(exp2((power == 0.0f) ? 0.0f : (log2(saturate(x)) * power)));
}

// How strong a trait is where the paint covers `log2(cover)`: eased by a power, cut off below a limit, or all or nothing.
float presence(float logCover, uint at, uint slot)
{
    float power = Instances.Load<float>(at + 96u + slot * 4u);
    float limit = Instances.Load<float>(at + 124u + slot * 4u);
    float p = exp2(times(power, logCover));
    [branch] if (limit < p)
        return (Instances.Load(at + 152u + slot * 4u) == 0u) ? p : 1.0f;
    return 0.0f;
}

// One over a cell's width, rounded as a division is: the title corrects the card's own reciprocal by its last bit.
float exactInverse(float x)
{
    uint a = asuint(x);
    uint b = asuint(1.0f / x);
    uint m = (a & 0x7fffffu) | 0x800000u;
    uint c = b - uint(int(round(float(int(m * ((b & 0x7fffffu) | 0x800000u))) * ((asfloat(b & 0x7fffffffu) * asfloat(a & 0x7f800000u)) * 1.1920929e-07f))));
    uint e = (m * ((c & 0x7fffffu) | 0x800000u)) << 1u;
    return asfloat(((((a >> 23u) & 0xffu) - 1u) <= 250u) ? ((c - ((int(e) > int(m)) ? 1u : 0u)) + ((int(e) < int(0u - m)) ? 1u : 0u)) : b);
}

// Flakes: one in every cell, at a place of its own. All of it is 24-bit arithmetic, whose upper bits go into the next step.
static const uint low24 = 0xffffffu;
static const float unit24 = 5.9604645e-08f;

uint cellSeed(float cell)
{
    return 0xc083c5u * (uint(cell) & low24) + 0x3c6ef35fu;
}

float flakeDistance(uint x, uint y, float2 to)
{
    uint a = 0xc083c5u * (y & low24) + x;
    uint b = 0xc083c5u * (a & low24) + y;
    a ^= a >> 12u;
    b ^= b >> 12u;
    uint c = 0xc083c5u * (b & low24) + a;
    uint d = 0xc083c5u * (c & low24) + b;
    float2 v = mad(unit24, float2((c ^ (c >> 12u)) & low24, (d ^ (d >> 12u)) & low24), to);
    return mad(v.x, v.x, v.y * v.y);
}

// The nearest one's own numbers: how rare it is, how far it leans, which way.
uint3 nearestFlake(float2 p)
{
    float2 inside = frac(p);
    inside = float2((inside.x >= 1.0f) ? 0.99999994f : inside.x, (inside.y >= 1.0f) ? 0.99999994f : inside.y);
    float2 cell = floor(p);
    uint xs[3] = { cellSeed(-1.0f + cell.x), cellSeed(cell.x), cellSeed(1.0f + cell.x) };
    uint ys[3] = { cellSeed(-1.0f + cell.y), cellSeed(cell.y), cellSeed(1.0f + cell.y) };
    float tx[3] = { -1.0f - inside.x, -inside.x, 1.0f - inside.x };
    float ty[3] = { -1.0f - inside.y, -inside.y, 1.0f - inside.y };
    // Of two as near the later one wins.
    float best = 1.0f;
    uint sx = cellSeed(0.0f);
    uint sy = sx;
    [unroll] for (uint j = 0u; j < 3u; ++j) {
        [unroll] for (uint i = 0u; i < 3u; ++i) {
            float d = flakeDistance(xs[i], ys[j], float2(tx[i], ty[j]));
            bool nearer = d <= best;
            best = nearer ? d : best;
            sx = nearer ? xs[i] : sx;
            sy = nearer ? ys[j] : sy;
        }
    }
    uint a = (sy & low24) * 0x4aee8au + sx;
    uint b = (a & low24) * 0x4aee8au + sy;
    uint c = (a & low24) * (b & low24) + 0xba4aee8au;
    a ^= a >> 12u;
    b ^= b >> 12u;
    c = (c ^ (c >> 12u));
    uint rare = (b & low24) * (c & low24) + a;
    uint lean = ((rare & low24) * (c & low24) + b) & low24;
    return uint3(rare & low24, lean, (rare * lean + c) & low24);
}

// Its normal, leaning as far as the roughness of the flakes lets it. `fine`: the pack's program fuses the last sum there and not in the octaves.
float3 flakeNormal(uint3 seed, float alpha, float2 shape, bool fine)
{
    float radius = unit24 * float(seed.y);
    float weight = mad(shape.x, saturate(shape.y * alpha), 1.0f - shape.x);
    float top = mad(-radius, weight, 1.0f);
    float below = 1.0f / mad(radius * weight, -1.0f + sqrt(mad(alpha, alpha, -min(0.0037408713f, (alpha * alpha) * 0.5f))), 1.0f);
    float turn = float(seed.z);
    turn = mad(unit24, turn, -trunc(unit24 * turn));
    float angle = (turn - round(turn)) * 6.2831855f;
    float across = fine ? sqrt(saturate((top == 0.0f) ? 1.0f : mad(-top, below, 1.0f))) : sqrt(saturate(times(-top, below) + 1.0f));
    return float3(cos(angle) * across, sin(angle) * across, sqrt(saturate(times(top, below))));
}

float2 octaveAt(float2 p, float size, float cell)
{
    float width = ((size == 0.0f) || (cell == 0.0f)) ? 0.0f : (size * cell);
    float inverse = exactInverse(width);
    return float2(times(p.x, inverse), times(p.y, inverse));
}

// A direction on the octahedron, 12 bits an axis, as one word.
uint octahedral(float3 n)
{
    float scale = 1.0f / ((abs(n.y) + abs(n.x)) + abs(n.z));
    float fold = saturate((n.z == 0.0f) ? 0.0f : (n.z * (-scale)));
    float foldX = (0.0f <= ((n.x == 0.0f) ? 0.0f : (n.x * scale))) ? fold : -fold;
    float foldY = (0.0f <= ((n.y == 0.0f) ? 0.0f : (n.y * scale))) ? fold : -fold;
    uint x = uint(mad(2047.5f, mad(n.x, scale, foldX), 2047.5f));
    uint y = uint(mad(2047.5f, mad(n.y, scale, foldY), 2047.5f));
    return (y << 12u) | x;
}

float3 octahedralBytes(uint code)
{
    return byteScale * float3(uint3(code, code >> 8u, code >> 16u) & 255u);
}

// How far a normal turns within the quad, as a widening of the roughness.
float turned(float3 n, float gain)
{
    float3 origin = QuadReadLaneAt(n, 0u);
    float3 dx = QuadReadLaneAt(n, 1u) - origin;
    float3 dy = QuadReadLaneAt(n, 2u) - origin;
    float yy = mad(dy.z, dy.z, mad(dy.x, dy.x, dy.y * dy.y));
    float xx = mad(dx.z, dx.z, mad(dx.x, dx.x, dx.y * dx.y));
    return sqrt(min(0.18f, (0.15915494f * (yy + xx)) * (gain + 1.0f)));
}

// The two axes across the normal that whoever reads the target finds again from the stored normal.
struct Frame { float3 n, a, b; };

Frame frameOf(uint code)
{
    float x = mad(0.0004884005f, float(code & 4095u), -1.0f);
    float y = mad(0.0004884005f, float((code >> 12u) & 4095u), -1.0f);
    float z = 1.0f - (abs(x) + abs(y));
    float fold = saturate(-z);
    x = ((0.0f <= x) ? -fold : fold) + x;
    y = ((0.0f <= y) ? -fold : fold) + y;
    float scale = rsqrt(max(mad(z, z, mad(x, x, y * y)), 1.1754944e-38f));
    Frame f;
    f.n = float3(x * scale, y * scale, scale * z);
    float side = (0.0f <= f.n.z) ? 1.0f : -1.0f;
    float flipped = f.n.x * side;
    float inverse = 1.0f / (side + f.n.z);
    float slope = (f.n.y == 0.0f) ? 0.0f : (inverse * f.n.y);
    float skew = slope * f.n.x;
    f.a = float3(skew, mad(slope, f.n.y, -side), f.n.y);
    f.b = float3(mad(flipped * f.n.x, inverse, -1.0f), skew * side, flipped);
    return f;
}

float along(float3 axis, float3 v)
{
    return mad(v.z, axis.z, mad(v.x, axis.x, v.y * axis.y));
}

// A tangent in that frame, rounded with noise to so many steps.
float2 roundedTangent(Frame f, float3 tangent, float steps, float inverse, float noise)
{
    float2 t = float2(along(f.a, tangent), along(f.b, tangent));
    return inverse * float2(int2(steps * min(max(mad(1.4142135f, t, noise), -1.0f), 1.0f)));
}

// The coat's normal in that frame, on the half octahedron.
float2 coatDirection(Frame f, float3 coat)
{
    float x = along(f.a, coat);
    float y = along(f.b, coat);
    float scale = 1.0f / ((abs(y) + along(f.n, coat)) + abs(x));
    return float2(mad((x + y) * 0.5f, scale, 0.5f), mad((y - x) * 0.5f, scale, 0.5f));
}

float twoNibbles(float high, float low, float noise)
{
    return byteScale * float(((uint(15.0f * saturate(high + noise)) << 4u) | uint(15.0f * saturate(noise + low))) & 255u);
}

float toDisplay(float c)
{
    return (0.0031308f < c) ? mad(exp2(0.41666666f * log2(c)), 1.055f, -0.055f) : (12.92f * c);
}

float toSmall(float v)
{
    return max(min(v, 0.0f), min(max(min(6.5e+04f, v), 0.0f), 65408.0f));
}

// Whether the object is one of those that snow lies on.
bool underSnow(uint drawAt, uint views)
{
    uint object = Draws.Load(drawAt + 12u) >> 16u;
    return (Objects.Load(((object << 5u) | 24u) + ((views >> 16u) & 12u)) & 0x20000u) != 0u;
}

float2 decalPoint(uint4 head, Input input, bool mirrored)
{
    uint source = head.x & 255u;
    float2 p = (source > 2u) ? ((source > 3u) ? input.uv2 : input.uv1) : ((source == 1u) ? input.uv0.xy : input.uv0.zw);
    if (mirrored) p.x = 1.0f - p.x;
    return float2(mad(p.x, f16tof32(head.z), mad(p.y, f16tof32(head.z >> 16u), f16tof32(head.y))),
        mad(p.x, f16tof32(head.w), mad(p.y, f16tof32(head.w >> 16u), f16tof32(head.y >> 16u))));
}

Texture2D<float4> decalTexture(uint handle)
{
    return ResourceDescriptorHeap[NonUniformResourceIndex(min(handle & 0x7ffffffu, 0x9423eu))];
}

// What a decal paints: three inks of its own by the channels of its texture, or the texture's own colors.
struct Ink { bool mixed; float3 color; float alpha; float3 glow; float amount; };

Ink inkOf(float4 t, uint at)
{
    Ink ink;
    ink.mixed = abs(Decals.Load<float>(at + 48u)) > 0.0f;
    uint amounts = Decals.Load(at + 16u);
    uint glows = Decals.Load(at + 32u);
    [branch] if (ink.mixed) {
        uint3 inks = Decals.Load3(at + 20u);
        float a = byteScale * float(inks.x >> 24u);
        float b = byteScale * float(inks.y >> 24u);
        float c = byteScale * float(inks.z >> 24u);
        float3 first = ((byteScale * t.x) * bytes3(inks.x)) * a;
        float3 second = (byteScale * t.y) * bytes3(inks.y);
        float3 third = (byteScale * t.z) * bytes3(inks.z);
        float share = a * t.x;
        float3 each = byteScale * bytes3(glows);
        float3 lights = bytes3(amounts);
        ink.color = saturate(mad(third, c, mad(second, b, first)) * t.w);
        ink.alpha = saturate(mad(c, t.z, mad(b, t.y, share)) * t.w);
        ink.glow = mad(each.z, third * c, mad(each.y, second * b, each.x * first));
        ink.amount = mad(lights.z, c * t.z, mad(lights.y, b * t.y, lights.x * share));
    } else {
        ink.color = t.xyz * t.w;
        ink.alpha = t.w;
        ink.glow = (byteScale * float(glows & 255u)) * ink.color;
        ink.amount = (byteScale * t.w) * float(amounts & 255u);
    }
    return ink;
}

Output main(Input input)
{
    Output output;
    uint4 last = root[4u];
#ifdef QUAD_MASK
    uint bias = last.z;
    uint4 mine = root[4u + bias];
    if (((mine.y >> ((uint(input.pos.x) & 1u) | ((uint(input.pos.y) & 1u) << 1u))) & 1u) == 0u) discard;
    uint views = mine.w;
#else
    uint bias = last.y;
    uint views = root[4u + bias].z;
#endif
    uint handleAt = recordAt(root[3u + bias].z, (views >> 20u) & 12u);
    uint frameBias = (views & 3u) << 2u;
    uint materialBias = (views >> 22u) & 12u;
#ifdef DETAIL_MAPS
    uint paintBias = (views >> 26u) & 12u;
    uint decalBias = (views >> 24u) & 12u;
#else
    uint paintBias = (views >> 24u) & 12u;
    uint decalBias = (views >> 26u) & 12u;
#endif
    uint features = cb129[bias].x;

    uint handle0 = Handles.Load(handleAt);
    uint2 handles48 = Handles.Load2(handleAt + 48u);
    uint handle68 = Handles.Load(handleAt + 68u);

    uint draw = DrawId.Load(20u + ((views >> 6u) & 12u));
    uint drawAt = recordAt(draw * 48u, (views >> 14u) & 12u);
    uint instanceAt = (Draws.Load(drawAt + 36u) >> 16u) * 1580u + ((views >> 28u) & 12u);

    uint material = input.color3 & 255u;
    uint materialBase = MaterialBase.Load(1024u + ((views >> 2u) & 12u));
    uint materialIndex = materialBase + material;
    uint materialAt = recordAt(materialIndex * 100u, materialBias);
    uint paintAt = recordAt(materialIndex * 228u, paintBias);
    uint4 traits = Materials.Load4(materialAt + 48u);
    uint kinds = traits.x;
    uint3 decalSet = DecalSets.Load3((((input.color3 >> 8u) & 255u) << 4u) + ((views >> 18u) & 12u));
    bool mirrored = 1.0f == input.look.z;

    float4 frame0 = cb128[bias];
    float coatDefault = CoatRough.Load<float>(308u + ((views >> 4u) & 12u));
    float4 frame12 = cb128[12u + bias];
    float2 uv = (asuint(cb128[1u + bias].y) == 0x3f800000u) ? input.uv0.xy : input.uv0.zw;
    SamplerState smooth = SamplerDescriptorHeap[75u];
    SamplerState surfaces = SamplerDescriptorHeap[67u];
    SamplerState wrapped = SamplerDescriptorHeap[64u];
    float2 baseSlope = heapTexture(handles48.x).Sample(smooth, uv).xy;
    float covered = heapTexture(handles48.y).Sample(surfaces, uv).w;
    float3 mask = heapTexture(handle0).Sample(smooth, uv).xyz;
    float3 surface = heapTexture(handle68).Sample(surfaces, uv).xyz;    // metal, rough, occlusion
    float2 slope = frame0.w * mad(saturate(-0.0019607844f + baseSlope), 2.0f, -1.0f);

#ifdef DETAIL_MAPS
    // The side of the object a pixel faces, and how squarely. The detail maps lie flat against it.
    bool detailed = (features & 8u) == 0u;
    float2 plane = 0.0f;
    float squarely = 0.0f;
    [branch] if (detailed) {
        float scale = abs(rsqrt(mad(input.facing.z, input.facing.z, mad(input.facing.x, input.facing.x, input.facing.y * input.facing.y))));
        float3 a = float3(times(abs(input.facing.x), scale), times(abs(input.facing.y), scale), times(abs(input.facing.z), scale));
        float3 a2 = a * a;
        float inverse = 1.0f / max(1e-05f, mad(a2.z, a2.z, mad(a2.y, a2.y, a2.x * a2.x)));
        bool onX = (a.x > a.z) && (a.x > a.y);
        bool onY = a.y > a.z;
        plane = float2(onX ? input.at.z : input.at.x, onX ? input.at.y : (onY ? input.at.z : input.at.y));
        float most = onX ? a2.x : (onY ? a2.y : a2.z);
        squarely = inverse * (most * most);
    }
#endif

    // Relief of the decals.
    float2 relief = 0.0f;
    [branch] if ((features & 0x2000u) == 0u) {
        [branch] if ((decalSet.z >> 16u) != 0u) {
            uint at = ((decalSet.z >> 16u) << 6u) + decalBias;
            uint handle = Decals.Load(at + 36u);
            [branch] if (handle != 0u)
                relief = mad(decalTexture(handle).Sample(wrapped, decalPoint(Decals.Load4(at), input, mirrored)).xy, 2.0f, -1.0f);
        }
        [branch] if ((decalSet.x >> 16u) != 0u) {
            uint at = ((decalSet.x >> 16u) << 6u) + decalBias;
            uint handle = Decals.Load(at + 36u);
            [branch] if (handle != 0u)
                relief = mad(2.0f, decalTexture(handle).Sample(wrapped, decalPoint(Decals.Load4(at), input, mirrored)).xy, -1.0f + relief);
        }
    }

    // Dirt. How much of either kind there is at all is told by two bytes for the draw and a number for the instance:
    // where they are nought, so is all this.
    float dirtA = 0.0f;
    float dirtB = 0.0f;
    [branch] if ((features & 0x10014u) != 0x10014u) {
        uint dirts = Dirt.Load(20u + ((views >> 12u) & 12u));
        float weather = Instances.Load<float>(instanceAt + 536u);
        [branch] if (((dirts & 0xffffu) != 0u) && (weather != 0.0f)) {
            uint decal = decalSet.y & 0xffffu;
            float3 wearing = input.color1.xyz;
            float3 worn = heapTexture(Handles.Load(handleAt + 80u)).Sample(surfaces, (Instances.Load<float>(instanceAt + 484u) * input.look.w) * input.uv0.zw).xyz;
            float3 sides = 0.0f;
            [branch] if ((features & 0x10000u) == 0u) {
                float3 t = heapTexture(Handles.Load(handleAt + 36u)).Sample(surfaces, (Instances.Load<float>(instanceAt + 488u) * input.look.w) * input.uv1).xyz;
                sides = float3(saturate((wearing.y + -0.5f) * 2.0f) * (-0.5f + t.z), saturate((-0.75f + wearing.y) * 4.0f) * (-0.5f + t.y),
                    saturate((0.5f - wearing.y) * 2.0f) * (-0.5f + t.x));
            }
            float2 ends = 0.0f;
            [branch] if ((features & 4u) == 0u) {
                float3 t = heapTexture(Handles.Load(handleAt + 20u)).Sample(surfaces, input.uv2).xyz;
                uint2 pick = Instances.Load2(instanceAt + 736u);
                ends.x = (-0.5f + ((pick.y == 2u) ? t.z : ((pick.y == 1u) ? t.y : t.x))) * saturate((0.5f - wearing.z) * 2.0f);
                ends.y = (-0.5f + ((pick.x == 2u) ? t.z : ((pick.x == 1u) ? t.y : t.x))) * saturate((wearing.z + -0.5f) * 2.0f);
            }
            float4 edgeA = Instances.Load<float4>(instanceAt + 504u);
            float4 edgeB = Instances.Load<float4>(instanceAt + 520u);
            float4 powers = Instances.Load<float4>(instanceAt + 828u);
            float2 powerB = Instances.Load<float2>(instanceAt + 844u);
            float2 powerA = Instances.Load<float2>(instanceAt + 860u);
            float3 shares = Instances.Load<float3>(instanceAt + 392u);
            float bare = Instances.Load<float>(instanceAt + 352u);
            float4 weights = Instances.Load<float4>(instanceAt + 408u);
            float weightZ = Instances.Load<float>(instanceAt + 424u);
            float2 low = Instances.Load<float2>(instanceAt + 440u);
            float lineAt = Instances.Load<float>(instanceAt + 552u);

            float r = (powers.y == 0.0f) ? 0.0f : (powers.y * log2(eased(ramp(wearing.x, edgeB.z, edgeB.w))));
            float g = times(powers.w, log2(eased(ramp(wearing.x, edgeB.x, edgeB.y))));
            float b = times(powerB.y, log2(eased(ramp(wearing.x, edgeA.z, edgeA.w))));
            float a = times(powerA.y, log2(eased(ramp(wearing.x, edgeA.x, edgeA.y))));
            float streaks = weights.x * (powerA.x * ((worn.z == 0.0f) ? 0.0f : (exp2(a) * worn.z)));
            float below = saturate(times(mad(1.0f - mask.y, wearing.z, -lineAt), 1.0f / (1.0f - lineAt)));
            float cleared = (((kinds & 8u) != 0u) && underSnow(drawAt, views)) ? 0.0f : 1.0f;
            float most = max(max(max(shares.x * (powers.x * ((worn.x == 0.0f) ? 0.0f : (exp2(r) * worn.x))), bare * (worn.x * cleared)), low.y * below),
                max(shares.y * (powers.z * ((worn.y == 0.0f) ? 0.0f : (exp2(g) * worn.y))), shares.z * (powerB.x * ((worn.z == 0.0f) ? 0.0f : (exp2(b) * worn.z)))));
            float amount = saturate(mad(weightZ, sides.x, mad(weights.w, sides.y, mad(weights.z, sides.z, mad(low.x, ends.x, mad(weights.y, ends.y, most))))));
            [branch] if (((features & 0x20000u) == 0u) && (decal != 0u)) {
                uint at = (decal << 6u) + decalBias;
                uint handle = Decals.Load(at + 36u);
                [branch] if (handle != 0u)
                    amount = saturate(mad(decalTexture(handle).Sample(wrapped, decalPoint(Decals.Load4(at), input, false)).x, 2.0f, -1.0f + amount));
            }
            float2 span = Instances.Load<float2>(instanceAt + 908u);
            dirtA = weather * ((byteScale * streaks) * byteOf(dirts, 1u));
            dirtB = ((byteScale * weather) * mad(span.y - span.x, max(amount, streaks), span.x)) * float(dirts & 255u);
        }
    }

    // Scratches.
    float scratch = 0.0f;
    float deep = 0.0f;
    [branch] if (((features & 0x4000u) == 0u) && ((decalSet.y >> 16u) != 0u)) {
        uint at = ((decalSet.y >> 16u) << 6u) + decalBias;
        uint handle = Decals.Load(at + 36u);
        [branch] if (handle != 0u) {
            float3 t = decalTexture(handle).Sample(wrapped, decalPoint(Decals.Load4(at), input, mirrored)).xyz;
            deep = saturate((t.z + -0.5f) * 2.0f);
            relief = ((0.9f > deep) && (0.1f < deep)) ? mad(2.0f, t.xy, -1.0f + relief) : relief;
            scratch = saturate(t.z + t.z);
        }
    }

    float2 coatSlope = (abs(frame12.z) > 0.0f) ? slope : 0.0f;
    float2 wearUv = 0.0f;
    [branch] if (((kinds & 1u) != 0u) && ((features & 0x300u) != 0x300u)) {
        uint wearScale = Materials.Load(materialAt + 36u);
        wearUv = mad(byteScale, float2(float((wearScale >> 16u) & 255u), float(wearScale >> 24u)), (f16tof32(wearScale) * input.look.w) * input.uv0.zw);
    }
    float3 painted = input.color0.xyz * byteScale;

    // Worn paint: what the mask of the wear and the vertex color leave of the top layer.
    float standing = 0.0f;      // how high the edge stands
    float edge = 0.0f;
    float bared = deep;
    float gone = 0.0f;
    [branch] if ((features & 0x200u) == 0u) {
        [branch] if (((kinds & 1u) != 0u) && (1.0f > dirtB)) {
            uint3 m24 = Materials.Load3(materialAt + 24u);
            uint2 m64 = Materials.Load2(materialAt + 64u);
            uint3 m80 = Materials.Load3(materialAt + 80u);
            Texture2D<float4> wearMap = heapTexture(Handles.Load(handleAt + 40u));
            float3 t = wearMap.Sample(surfaces, wearUv).xyz;
            float3 gains = bytes3(m24.x);
            float3 offsets = bytes3(m24.y);
            float3 widths = bytes3(m24.z);
            float3 powers = float3(sharpness(widths.x), sharpness(widths.y), sharpness(widths.z));
            float r = sharpened(painted.x * mad(gains.x, t.x, offsets.x), powers.x);
            float g = sharpened(painted.y * mad(gains.y, t.y, offsets.y), powers.y);
            float b = sharpened(painted.z * mad(gains.z, t.z, offsets.z), powers.z);
            float left = saturate((g + r) + b);
            float hollow = f16tof32(traits.y);
            float shown = (saturate((byteSteps * (1.0f / byteOf(m64.y, 1u))) * mad(-byteScale, float(m64.y & 255u), g))
                + saturate((byteSteps * (1.0f / byteOf(m64.x, 1u))) * mad(-byteScale, float(m64.x & 255u), r)))
                + saturate(mad(-byteScale, byteOf(m64.y, 2u), b) * (byteSteps * (1.0f / float(m64.y >> 24u))));
            float rim = saturate(((byteSteps * (1.0f / byteOf(m80.y, 1u))) * mad(-byteScale, float(m80.y & 255u), g)) * (byteSteps * (1.0f / byteOf(m80.z, 1u))))
                + saturate(((byteSteps * (1.0f / byteOf(m80.x, 1u))) * mad(-byteScale, float(m80.x & 255u), r)) * (byteSteps * (1.0f / float(m80.z & 255u))));
            bared = Instances.Load<float>(instanceAt + 544u) * max(deep, saturate(saturate(mad(hollow, mask.z, mad(-byteScale, byteOf(m64.x, 2u), -0.0f)) * (byteSteps * (1.0f / float(m64.x >> 24u))))
                + saturate(shown)));
            edge = max(saturate(rim + saturate((mad(-byteScale, byteOf(m80.y, 2u), b) * (byteSteps * (1.0f / float(m80.y >> 24u)))) * (byteSteps * (1.0f / byteOf(m80.z, 2u))))),
                saturate((mad(hollow, mask.z, mad(-byteScale, byteOf(m80.x, 2u), -0.0f)) * (byteSteps * (1.0f / float(m80.x >> 24u)))) * (byteSteps * (1.0f / float(m80.z >> 24u)))));
            gone = saturate(bared);
            [branch] if (asuint(left) != 0u) {
                uint m40 = Materials.Load(materialAt + 40u);
                float from = byteOf(m40, 2u);
                float per = byteSteps * (1.0f / (float(m40 >> 24u) - from));
                float height = f16tof32(m40);
                [branch] if ((kinds & 0x20000u) == 0u) {
                    // The slope of the edge, from the mask a pixel to either side.
                    float2 origin = QuadReadLaneAt(wearUv, 0u);
                    float2 reach = max(abs(QuadReadLaneAt(wearUv, 1u) - origin), abs(QuadReadLaneAt(wearUv, 2u) - origin));
                    float radius = sqrt(mad(reach.y, reach.y, reach.x * reach.x));
                    float3 x = wearMap.Sample(surfaces, float2(radius + wearUv.x, wearUv.y)).xyz;
                    float3 y = wearMap.Sample(surfaces, float2(wearUv.x, radius + wearUv.y)).xyz;
                    float inverse = 1.0f / (0.0001f + radius);
                    float leftX = saturate((sharpened(painted.y * mad(gains.y, x.y, offsets.y), powers.y) + sharpened(painted.x * mad(gains.x, x.x, offsets.x), powers.x))
                        + sharpened(painted.z * mad(gains.z, x.z, offsets.z), powers.z));
                    float leftY = saturate((sharpened(painted.y * mad(gains.y, y.y, offsets.y), powers.y) + sharpened(painted.x * mad(gains.x, y.x, offsets.x), powers.x))
                        + sharpened(painted.z * mad(gains.z, y.z, offsets.z), powers.z));
                    float here = saturate(mad(-byteScale, from, left) * per);
                    float2 fall;
                    fall.x = 0.010000001f * (inverse * (saturate(mad(-byteScale, from, leftX) * per) - here));
                    fall.y = (0.010000001f * inverse) * (saturate(mad(-byteScale, from, leftY) * per) - here);
                    relief = mad(fall, height, relief);
                    coatSlope = mad(fall, height, coatSlope);
                } else {
                    standing = saturate(mad(-byteScale, from, left) * per) * (-height);
                }
            }
        }
    }

    // A second paint through a mask.
    float through = scratch;
    float tinted = 0.0f;
    [branch] if (((features & 0x100u) == 0u) && ((kinds & 1u) != 0u) && (1.0f > gone)) {
        float amount = Instances.Load<float>(instanceAt + 548u);
        [branch] if (amount != 0.0f) {
            uint4 m8 = Materials.Load4(materialAt + 8u);
            uint m20 = m8.w;
            uint m72 = Materials.Load(materialAt + 72u);
            float3 a = heapTexture(Handles.Load(handleAt + 84u)).Sample(surfaces, mad(byteScale, float2(float((m20 >> 16u) & 255u), float(m20 >> 24u)), (f16tof32(m20) * input.look.w) * input.uv0.zw)).xyz;
            float3 b = heapTexture(Handles.Load(handleAt + 40u)).Sample(surfaces, wearUv).xyz;
            float3 t = ((kinds & 2u) != 0u) ? b : a;
            float3 gains = bytes3(m8.x);
            float3 offsets = bytes3(m8.y);
            float3 widths = bytes3(m8.z);
            float red = (byteScale * mad(gains.x, t.x, offsets.x)) * saturate(mad(mad(-byteScale, input.color0.z + input.color0.y, -0.0f), byteOf(m72, 2u), input.color0.x));
            float g = sharpened(painted.y * mad(gains.y, t.y, offsets.y), sharpness(widths.y));
            float r = sharpened(red, sharpness(widths.x));
            float blue = sharpened(painted.z * mad(gains.z, t.z, offsets.z), sharpness(widths.z));
            through = max(scratch, saturate((g + r) + blue));
            tinted = amount * (saturate(mad(-byteScale, float(m72 & 255u), through) * (byteSteps * (1.0f / byteOf(m72, 1u)))) * (1.0f - bared));
        }
    }

    // Two decals over the paint.
    float left = 1.0f - (bared + tinted);
    float3 glow = 0.0f;
    float glowAmount = 0.0f;
    float rough = 0.0f;
    float occlusion = surface.z;
    float metal = 0.0f;
    float3 color = 0.0f;
    float keep = 1.0f;
    [branch] if ((features & 0x1000u) == 0u) {
        SamplerState clamped = SamplerDescriptorHeap[71u];
        float room = left;
        float open = 1.0f;
        [branch] if ((decalSet.z & 0xffffu) != 0u) {
            uint at = ((decalSet.z & 0xffffu) << 6u) + decalBias;
            uint4 head = Decals.Load4(at);
            float2 p = decalPoint(head, input, mirrored);
            [branch] if (all(p < 1.0f) && all(0.0f < p)) {
                uint2 maps = Decals.Load2(at + 36u);
                uint over = (head.x >> 8u) & 255u;
                bool has = maps.x != 0u;
                [branch] if (has) {
                    float4 t = decalTexture(maps.x).Sample(clamped, p);
                    Ink ink = inkOf(t, at);
                    glow = ink.mixed ? ((left * t.w) * ink.glow) : ink.glow;
                    glowAmount = ink.mixed ? ((byteScale * left) * (t.w * ink.amount)) : ink.amount;
                    float rest = 1.0f - ink.alpha;
                    if (over > 1u) { bared = rest * bared; tinted = rest * tinted; }
                    if (over > 2u) dirtB = rest * dirtB;
                    room = 1.0f - (bared + tinted);
                    color = (ink.alpha * ink.color) * room;
                    open = (over != 0u) ? rest : 1.0f;
                    left = (over != 0u) ? (room * rest) : room;
                    keep = (over != 0u) ? 1.0f : rest;
                }
                [branch] if (maps.y != 0u) {
                    float4 s = decalTexture(maps.y).Sample(wrapped, p);
                    float share = (has ? keep : s.w) * room;
                    rough = share * s.y;
                    occlusion = mad(share, s.z - occlusion, occlusion);
                    metal = share * s.x;
                }
            }
        }
        [branch] if ((decalSet.x & 0xffffu) != 0u) {
            uint at = ((decalSet.x & 0xffffu) << 6u) + decalBias;
            uint4 head = Decals.Load4(at);
            float2 p = decalPoint(head, input, mirrored);
            [branch] if (all(p < 1.0f) && all(0.0f < p)) {
                uint2 maps = Decals.Load2(at + 36u);
                uint over = (head.x >> 8u) & 255u;
                bool has = maps.x != 0u;
                float alpha = 0.0f;
                [branch] if (has) {
                    float4 t = decalTexture(maps.x).Sample(clamped, p);
                    Ink ink = inkOf(t, at);
                    glow = (ink.mixed ? ((left * (keep * ink.glow)) * t.w) : ink.glow) + glow;
                    glowAmount = (ink.mixed ? ((keep * (byteScale * (left * ink.amount))) * t.w) : ink.amount) + glowAmount;
                    alpha = ink.alpha;
                    float rest = 1.0f - alpha;
                    if (over > 1u) { bared = rest * bared; tinted = rest * tinted; }
                    if (over > 2u) dirtB = rest * dirtB;
                    keep = rest * keep;
                    room = (1.0f - (bared + tinted)) * open;
                    color = mad(alpha * ink.color, room, color);
                    left = (over == 0u) ? room : (room * rest);
                    keep = (over == 0u) ? (keep * rest) : keep;
                }
                [branch] if (maps.y != 0u) {
                    float4 s = decalTexture(maps.y).Sample(wrapped, p);
                    float share = (has ? alpha : s.w) * room;
                    rough = mad(share, s.y, rough);
                    occlusion = mad(share, s.z - occlusion, occlusion);
                    metal = mad(share, s.x, metal);
                }
            }
        }
    }

#ifdef DETAIL_MAPS
    // Detail of the bare metal's and the paint's own, blended where one gives way to the other.
    float rowShift = 0.0f;
    float roughShift = 0.0f;
    [branch] if (detailed) {
        bool metalMore = bared > left;
        float share = metalMore ? min(saturate(mad(left, -2.0f, 1.0f)), bared) : min(saturate(mad(bared, -2.0f, 1.0f)), left);
        uint partAt = paintAt + (metalMore ? 152u : 0u);
        uint scales = Paints.Load(partAt);
        uint far = Paints.Load(partAt + 36u);
        uint heights = Paints.Load(partAt + 44u);
        uint close = Paints.Load(partAt + 52u);
        float strength = Instances.Load<float>(instanceAt + 540u);
        float given = cb128[20u + bias].y;
        bool turnedPlane = (kinds & 0x10000u) != 0u;
        float2 p = turnedPlane ? plane.yx : plane.xy;
        Texture2DArray<float4> reliefs = heapArray(Handles.Load(handleAt + 12u));
        Texture2DArray<float4> values = heapArray(Handles.Load(handleAt + 16u));
        float2 closeAt = (f16tof32(scales >> 16u) * input.look.w) * p;
        float2 farAt = (f16tof32(scales) * input.look.w) * p;
        float closeLayer = float(close & 127u);
        float farLayer = float(far & 127u);
        float3 v0 = values.Sample(smooth, float3(closeAt, closeLayer)).xyz;
        float2 n0 = reliefs.Sample(smooth, float3(closeAt, round(trunc((given >= 0.0f) ? given : closeLayer)))).xy;
        float3 v1 = values.Sample(smooth, float3(farAt, farLayer)).xyz;
        float2 n1 = reliefs.Sample(smooth, float3(farAt, round(trunc((given >= 0.0f) ? given : farLayer)))).xy;
        float weight = squarely * (share + share);
        float2 bump = mad(mad(n1, 2.0f, -1.0f), byteScale * byteOf(far, 1u), mad(n0, 2.0f, -1.0f) * (byteScale * byteOf(close, 1u))) * share;
        bump = strength * (turnedPlane ? bump.yx : bump);
        // Either in the paint itself, or for paint with a coat of its own in the coat.
        bool onCoat = ((kinds & 0x1000u) != 0u) && ((Paints.Load(paintAt + 36u) & 0x80u) != 0u) && !metalMore;
        if (onCoat) coatSlope = bump + coatSlope;
        else relief = bump + relief;
        standing = mad(strength, (weight * (-0.50196f + v1.x)) * mad(0.007874016f, byteOf(heights, 2u), -1.0f), standing);
        rowShift = strength * (weight * mad(mad(0.007874016f, float(far >> 24u), -1.0f), -0.50196f + v1.y, mad(0.007874016f, float(close >> 24u), -1.0f) * (-0.50196f + v0.y)));
        roughShift = (strength * weight) * mad(mad(0.007874016f, byteOf(far, 2u), -1.0f), -0.50196f + v1.z, mad(0.007874016f, byteOf(close, 2u), -1.0f) * (-0.50196f + v0.z));
    }
    #define ROW(x) (rowShift + (x))
#else
    #define ROW(x) (x)
#endif

    Texture2DArray<float4> colorRows = heapArray(Handles.Load(handleAt + 32u));
    float coat = 0.0f;
    float ownColor = 0.0f;      // how much of the color comes out of the rows
    [branch] if ((0.0f < bared) && ((features & 0x200u) == 0u)) {
        uint3 p = Paints.Load3(paintAt + 168u);
        float3 t = colorRows.SampleLevel(wrapped, float3(saturate(ROW(mask.x)), 0.00390625f * (0.5f + float(p.y & 255u)), byteOf(p.y, 1u)), 0.0f).xyz;
        float3 c = bytes3(p.x);
        float share = byteScale * bared;
        rough = mad(share, mad(float(p.z >> 24u) - byteOf(p.z, 2u), surface.y, byteOf(p.z, 2u)), rough);
        metal = mad(share, mad(byteOf(p.z, 1u) - float(p.z & 255u), surface.x, float(p.z & 255u)), metal);
        coat = (-0.039215688f * bared) * float(traits.z >> 24u);
        color = mad(mad(mad(-byteScale, c, t), edge, byteScale * c), bared, color);
        ownColor = bared * edge;
    }
    [branch] if ((0.0f < tinted) && ((features & 0x100u) == 0u)) {
        uint m76 = Materials.Load(materialAt + 76u);
        uint2 p = Paints.Load2(paintAt + 96u);
        float3 t = colorRows.SampleLevel(wrapped, float3(saturate(mad(-byteScale, float(m76 & 255u), through) * (byteSteps * (1.0f / byteOf(m76, 1u)))),
            0.00390625f * (0.5f + float(p.x & 255u)), byteOf(p.x, 1u)), 0.0f).xyz;
        float share = byteScale * tinted;
        rough = mad(share, mad(float(p.y >> 24u) - byteOf(p.y, 2u), surface.y, byteOf(p.y, 2u)), rough);
        metal = mad(share, mad(byteOf(p.y, 1u) - float(p.y & 255u), surface.x, float(p.y & 255u)), metal);
        coat = mad(-0.039215688f * tinted, float(traits.z >> 24u), coat);
        color = mad(t, tinted, color);
    }

    // The texture of the grain, further down, is on its way while the paint is read.
    uint m92 = 0u;
    float3 grainMap = 0.0f;
    [branch] if ((features & 0x40u) == 0u) {
        m92 = Materials.Load(materialAt + 92u);
        float2 shift = Instances.Load<float2>(instanceAt + 76u);
        float size = (0.19607845f * input.look.w) * float(m92 >> 24u);
        grainMap = heapTexture(Handles.Load(handleAt + 92u)).Sample(surfaces, mad(size, input.uv0.zw, shift)).xyz;
    }

    // The paint itself. Traits few paints have (a glow, flakes, sheen, streaks, a profile) come with bytes that are nought for all others,
    // and each has a curve of its own over how much of the paint shows.
    float coatRough = 0.0f;
    float special = 0.0f;       // a second color of its own for what is reflected
    float3 specialColor = 0.0f;
    float3 flake = 0.0f;        // how many, how large, how rough
    float streak = 0.0f;
    float profileCover = 0.0f;
    uint profile = 0u;
    uint kept = 0u;
    float sheetPower = 0.0f;
    float sheet = 0.0f;
    float3 sheen = 0.0f;
    float dielectric = frame0.z;
    uint type = 0u;
    uint tangentOf = 0u;
    [branch] if (0.0f < left) {
        float row = ROW(mask.y);
        [branch] if ((kinds & 0x8000000u) != 0u) {
            float3 axis = Instances.Load<float3>(instanceAt + 64u);
            float2 span = Instances.Load<float2>(instanceAt + 56u);
            row = mad(span.x, mad(axis.z, input.place.z, mad(axis.x, input.place.x, axis.y * input.place.y)), span.y);
        }
        row = saturate(row);
        uint4 p16 = Paints.Load4(paintAt + 16u);
        uint4 p60 = Paints.Load4(paintAt + 60u);
        bool ramped = (kinds & 0x10000000u) != 0u;
        float fromMiddle = -0.5f + row;
        float3 shares = float3(saturate(mad(row, -2.0f, 1.0f)), saturate(mad(abs(fromMiddle), -2.0f, 1.0f)), saturate(fromMiddle + fromMiddle));

        float3 one = byteScale * bytes3(p16.x);
        bool rows = (p16.x & 0xffffffu) == 0u;   // no color of its own: it is in the rows
        uint few = p60.y | (p60.z & 0xffffff00u) | p60.w;
        uint4 second = 0u;
        uint4 third = 0u;
        [branch] if (ramped) {
            second = Paints.Load4(paintAt + 76u + 60u);
            third = Paints.Load4(paintAt + 152u + 60u);
            few |= second.y | (second.z & 0xff0000u) | third.y | (third.z & 0xff0000u);
        }
        float cover = left * (1.0f - dirtB);
        float logCover = log2(cover);
        // The glow.
        float lit = 0.0f;
        [branch] if ((p60.w >> 24u) != 0u) lit = (byteScale * presence(logCover, instanceAt, 1u)) * float(p60.w >> 24u);
        glow = ((kinds & 0x100u) != 0u) ? mad(lit, one, glow) : glow;
        glow = ((kinds & 0x40000000u) != 0u) ? mad(lit, mask, glow) : glow;
        float3 first = one;
        [branch] if ((kinds & 0x30000000u) != 0u) {
            float3 mixed = byteScale * mad(bytes3(Paints.Load(paintAt + 156u)), shares.z, mad(bytes3(Paints.Load(paintAt + 80u)), shares.y, bytes3(Paints.Load(paintAt + 4u)) * shares.x));
            glow = ((kinds & 0x20000000u) != 0u) ? mad(mixed, lit, glow) : glow;
            first = ramped ? mixed : one;
        }
        float3 tone = first;
        [branch] if (rows) {
            float3 t = colorRows.SampleLevel(wrapped, float3(row, 0.00390625f * (0.5f + float(p16.y & 255u)), byteOf(p16.y, 1u)), 0.0f).xyz;
            tone = (t - first) + first;     // two roundings, as the title's
        }
        tone = mad(frame12.y, mask - tone, tone);

        // The color of what is reflected.
        [branch] if (((kinds & 0x10u) == 0u) && (((kinds & 0x400u) != 0u) || ramped)) {
            uint c0 = ((kinds & 0x400u) != 0u) ? (Paints.Load(paintAt + 32u) & 0xffffffu) : 0u;
            float4 s = float4(byteScale * bytes3(c0), (c0 != 0u) ? 1.0f : 0.0f);
            [branch] if (ramped) {
                uint c1 = Paints.Load(paintAt + 108u) & 0xffffffu;
                uint c2 = Paints.Load(paintAt + 184u) & 0xffffffu;
                s = mad(float4(byteScale * bytes3(c2), (c2 != 0u) ? 1.0f : 0.0f), shares.z,
                    mad(float4(byteScale * bytes3(c1), (c1 != 0u) ? 1.0f : 0.0f), shares.y, s * shares.x));
            }
            float p = presence(logCover, instanceAt, 2u);
            special = s.w * p;
            specialColor = s.xyz * p;
        }

        // Metal and roughness between two values each.
        bool solid = (p60.x & 0x1000000u) != 0u;
        float bothEnds = byteScale * byteOf(p60.x, 2u);
        float2 ends = solid ? bothEnds : (byteScale * float2(byteOf(p16.z, 2u), float(p16.z >> 24u)));
        float2 metals = float2(p16.z & 255u, (p16.z >> 8u) & 255u);
        float2 coats = byteScale * float2(p60.x & 255u, (p60.x >> 8u) & 255u);
        [branch] if (ramped) {
            uint s24 = Paints.Load(paintAt + 100u);
            uint t24 = Paints.Load(paintAt + 176u);
            float2 s = ((second.x & 0x1000000u) != 0u) ? (byteScale * byteOf(second.x, 2u)) : (byteScale * float2(byteOf(s24, 2u), float(s24 >> 24u)));
            float2 t = ((third.x & 0x1000000u) != 0u) ? (byteScale * byteOf(third.x, 2u)) : (byteScale * float2(byteOf(t24, 2u), float(t24 >> 24u)));
            ends = mad(t, shares.z, mad(s, shares.y, ends * shares.x));
            metals = mad(float2(t24 & 255u, (t24 >> 8u) & 255u), shares.z, mad(float2(s24 & 255u, (s24 >> 8u) & 255u), shares.y, metals * shares.x));
            coats = mad(byteScale, mad(float2(third.x & 255u, (third.x >> 8u) & 255u), shares.z, float2(second.x & 255u, (second.x >> 8u) & 255u) * shares.y), coats * shares.x);
        }
        float ownMetal = byteScale * mad(metals.y - metals.x, surface.x, metals.x);
        rough = mad(mad(ends.y - ends.x, surface.y, ends.x), left, rough);
        metal = mad(left, ownMetal, metal);
        coat = mad(coats.x, left, coat);
        coatRough = coats.y * left;
        kept = (p60.x >> 27u) & 1u;

        [branch] if (few != 0u) {
            float3 f = bytes3(p60.y);
            float strands = float(p60.y >> 24u);
            float emits = byteOf(p60.z, 2u);
            [branch] if (ramped) {
                f = mad(bytes3(third.y), shares.z, mad(bytes3(second.y), shares.y, f * shares.x));
                strands = mad(float(third.y >> 24u), shares.z, mad(float(second.y >> 24u), shares.y, strands * shares.x));
                emits = mad(byteOf(third.z, 2u), shares.z, mad(byteOf(second.z, 2u), shares.y, emits * shares.x));
            }
            flake = byteScale * f;
            [branch] if (strands != 0.0f) streak = (byteScale * strands) * presence(logCover, instanceAt, 3u);
            [branch] if (emits != 0.0f) glowAmount = mad(byteScale * emits, presence(logCover, instanceAt, 4u), glowAmount);
            [branch] if ((p60.w & 255u) != 0u) {
                float s = (byteScale * presence(logCover, instanceAt, 5u)) * float(p60.w & 255u);
                [branch] if (0.01f < s) {
                    float3 roots = sqrt(tone);
                    float3 other = bytes3(Paints.Load(paintAt + 32u));
                    float given = ((kinds & 0x10u) != 0u) ? 1.0f : 0.0f;
                    sheen = mad(given, mad(byteScale, other, -roots), roots) * s;
                    tone = (byteScale * byteOf(p60.w, 1u)) * tone;
                    dielectric = mad(0.007843138f, byteOf(p60.w, 2u), -1.0f);
                    type = 8u;
                }
            }
            [branch] if ((p60.z & 0xff00u) != 0u) {
                float p = presence(log2(left), instanceAt, 6u);
                sheetPower = 0.5f * (-1.0f + mad(mad(0.011764707f, float(p60.z & 255u), -1.0f), p, 1.0f));
                sheet = (0.011764707f * p) * byteOf(p60.z, 1u);
            }
            profile = p60.z >> 24u;
            profileCover = (profile != 0u) ? cover : 0.0f;
            [branch] if ((kinds & 0x2000u) != 0u) {
                streak = mad(byteScale * left, float(p60.y >> 24u), streak);
                tangentOf = material;
            }
        }
        color = mad(keep * left, tone, color);
        ownColor = mad(rows ? 1.0f : 0.0f, left, ownColor);
    }

    // Grain: one texture over all of it that shifts tone, roughness and coat.
    float shade = 0.0f;
    float3 grain = 0.0f;        // coat off, rough on, coat roughness on
    [branch] if ((features & 0x40u) == 0u) {
        uint2 m0 = Materials.Load2(materialAt);
        float2 contrast = Instances.Load<float2>(instanceAt + 44u);
        float3 g = saturate(contrast.y * mad(-contrast.x, 1.0f - grainMap, 1.0f));
        float one = saturate((byteScale * mad(float(m0.y & 255u), input.color0.w, byteOf(m0.y, 1u))) * g.y);
        float two = (byteScale * g.x) * byteOf(m92, 1u);
        float three = (byteScale * g.z) * byteOf(m92, 2u);
        shade = mad(mad(0.007843138f, float(traits.w >> 24u), -1.0f), three, mad(mad(0.007843138f, byteOf(traits.w, 1u), -1.0f), two,
            (byteScale * mad(float(m0.x & 255u), input.color0.w, byteOf(m0.x, 1u))) * g.y));
        shade = min(max(shade, -1.0f), 1.0f);
        uint3 bits = uint3(kinds, kinds >> 1u, kinds >> 2u);        // 18, 21, 24 and up: coat off, coat roughness, rough
        bool3 onTwo = (bits & 0x40000u) != 0u;
        bool3 onThree = (bits & 0x200000u) != 0u;
        bool3 onOne = (bits & 0x1000000u) != 0u;
        float3 sum = saturate((select(onThree, three, 0.0f) + select(onTwo, two, 0.0f)) + select(onOne, one, 0.0f));
        grain.x = (0.039215688f * sum.x) * float(traits.w & 255u);
        grain.y = sum.z;
        grain.z = (0.039215688f * sum.y) * byteOf(traits.w, 2u);
    }

    // Tone by hue, saturation and value.
    float high = max(color.y, color.z);
    float lowest = min(color.y, color.z);
    bool blueOver = color.y < color.z;
    float middle = min(color.x, high);
    float value = max(color.x, high);
    float chroma = value - min(middle, lowest);
    float saturation = times(chroma, 1.0f / (1e-10f + value));
    float hue = abs(mad(middle - lowest, 1.0f / mad(6.0f, chroma, 1e-10f), (color.x < high) ? (blueOver ? 0.6666667f : -0.33333334f) : (blueOver ? -1.0f : 0.0f)));
    float ofPaint = float(traits.z & 255u);
    float ofTint = byteOf(traits.z, 1u);
    float ofWear = byteOf(traits.z, 2u) * bared;
#ifdef DETAIL_MAPS
    float uneven = (1.0f - ownColor) * mad(2.0f, -0.5f + mask.y, rowShift);
    rough = rough + roughShift;
#else
    float uneven = (-0.5f + mask.y) * ((1.0f - ownColor) * 2.0f);
#endif
    uint own28 = Paints.Load(paintAt + 28u);
    uint worn28 = Paints.Load(paintAt + 180u);
    [branch] if (0.0f > uneven) {
        float k = mad(-byteScale * mad(byteOf(own28, 2u), tinted + left, byteOf(worn28, 2u) * bared), saturate(-uneven), 1.0f);
        value = k * value;
        saturation = mad(-k, 1.0f - saturation, 1.0f);
    } else {
        float k = mad(-byteScale * mad(float(own28 >> 24u), tinted + left, float(worn28 >> 24u) * bared), saturate(uneven), 1.0f);
        value = mad(-k, 1.0f - value, 1.0f);
        saturation = k * saturation;
    }
    float grained = mad(ofTint, tinted, mad(ofPaint, left, ofWear));
    [branch] if ((0.0f < shade) || (0.0f > shade)) {
        float k = mad(mad(-byteScale, mad(byteOf(worn28, 1u), bared, byteOf(own28, 1u) * (left + tinted)), -0.0f), (byteScale * shade) * grained, 1.0f);
        value = mad(-k, 1.0f - value, 1.0f);
        saturation = k * saturation;
    }
    coatRough = saturate(mad((byteScale * left) * grain.z, ofPaint, coatRough));
    coat = saturate(mad(-((byteScale * left) * grain.x), ofPaint, coat));
    rough = saturate(mad(byteScale * mad(ofPaint, left, mad(ofTint, tinted, ofWear)), grain.y, rough));
    float3 base;
    base.x = mad(-1.0f + saturate(abs(mad(hue, 6.0f, -3.0f)) + -1.0f), saturation, 1.0f) * value;
    base.y = mad(-1.0f + saturate(2.0f - abs(mad(6.0f, hue, -2.0f))), saturation, 1.0f) * value;
    base.z = mad(-1.0f + saturate(2.0f - abs(mad(6.0f, hue, -4.0f))), saturation, 1.0f) * value;

#ifdef DETAIL_MAPS
    float2 running = 0.0f;      // the relief of what runs down
#endif
    [branch] if ((features & 4u) == 0u) {
        [branch] if (0.0f < (dirtB + dirtA)) {
            float d = max(dirtB, dirtA);
            float layer = float(Instances.Load(instanceAt + 716u));
            float gain = Instances.Load<float>(instanceAt + 628u);
            float4 s660 = Instances.Load<float4>(instanceAt + 660u);
            float spread = Instances.Load<float>(instanceAt + 592u);
            float2 s692 = Instances.Load<float2>(instanceAt + 692u);
            float3 mud = Instances.Load<float3>(instanceAt + 240u);
            float2 s564 = Instances.Load<float2>(instanceAt + 564u);
            float start = Instances.Load<float>(instanceAt + 872u);
            float4 s324 = Instances.Load<float4>(instanceAt + 324u);
            float2 s764 = Instances.Load<float2>(instanceAt + 764u);
            float4 s748 = Instances.Load<float4>(instanceAt + 748u);
            float offCoat = Instances.Load<float>(instanceAt + 40u);
            float onCoat = Instances.Load<float>(instanceAt + 200u);
#ifdef DETAIL_MAPS
            float2 p = (Instances.Load<float>(instanceAt + 492u) * input.look.w) * plane;
            Texture2DArray<float4> reliefs = heapArray(Handles.Load(handleAt + 12u));
            float given = cb128[20u + bias].y;
            float2 thick = reliefs.Sample(smooth, float3(p, round(trunc((given >= 0.0f) ? given : layer)))).xy;
            float2 s608 = Instances.Load<float2>(instanceAt + 608u);
            float thickness = Instances.Load<float>(instanceAt + 596u) * squarely;
#else
            float2 p = 0.0f;
#endif
            float t = heapArray(Handles.Load(handleAt + 16u)).Sample(smooth, float3(p, layer)).z;
            float wet = saturate(times(input.color1.x - (s748.y - s748.z), 1.0f / s748.z));
            float a = ramp(d, s660.z, s660.w);
            float b = ramp(d, s660.x, s660.y);
            float over = dirtA - s564.x;
            float per = 1.0f / (s564.y - s564.x);
            float hidden = saturate(times(over, per));
            float seen = saturate(times(-over, per) + 1.0f);
            float damp = eased(wet) * max(s748.x, gain * dirtA);
            float c = saturate(times(d - start, 1.0f / (1.0f - start)));
            float shown = eased(ramp(d, s692.x, s692.y));
            float bump = ((-0.5f + t) * spread) * 2.0f;
            float r = mad(s324.y - s324.x, bump, s324.x);
            slope = seen * slope;
#ifdef DETAIL_MAPS
            [branch] if (0.0f < dirtA) {
                float2 q = (Instances.Load<float>(instanceAt + 732u) * input.look.w) * plane;
                float2 n = reliefs.Sample(smooth, float3(q, round(trunc((given >= 0.0f) ? given : float(Instances.Load(instanceAt + 720u)))))).xy;
                float3 s644 = Instances.Load<float3>(instanceAt + 644u);
                running = ((s644.x * squarely) * mad(n, 2.0f, -1.0f)) * ramp(dirtA, s644.y, s644.z);
            }
            relief = mad(mad(thickness * mad(thick, 2.0f, -1.0f), ramp(d, s608.x, s608.y), -relief), d, relief);
#else
            relief = mad(-d, relief, relief);
#endif
            coatSlope = seen * coatSlope;
            standing = mad(-hidden, standing, standing);
            rough = mad((a * a) * mad(damp, mad(s764.y - s764.x, bump, s764.x - r), r - rough), mad(a, -2.0f, 3.0f), rough);
            occlusion = mad(hidden, 1.0f - occlusion, occlusion);
            metal = mad((b * b) * mad(s324.w - s324.z, bump, s324.z - metal), mad(b, -2.0f, 3.0f), metal);
            base = mad(mad(mad(-s748.w, damp, 1.0f), mud, -base), shown, base);
            coat = saturate(mad(-(offCoat * (c * c)), mad(c, -2.0f, 3.0f), coat));
            coatRough = saturate(mad(onCoat * (c * c), mad(c, -2.0f, 3.0f), coatRough));
            left = (1.0f - d) * left;
        }
        // Snow, from a middle outwards.
        [branch] if (((kinds & 8u) != 0u) && underSnow(drawAt, views)) {
            float4 snow = Instances.Load<float4>(instanceAt + 272u);
            float amount = saturate(snow.w);
            [branch] if (0.0f < amount) {
                float4 ball = Instances.Load<float4>(instanceAt + 288u);
                float3 away = input.place - ball.xyz;
                float k = saturate(3.3333333f * mad(-sqrt(mad(away.z, away.z, mad(away.x, away.x, away.y * away.y))), 1.0f / ball.w, 1.0f)) * amount;
                [branch] if (0.0f < k) {
                    float given = cb128[20u + bias].y;
                    float layer = round(trunc((given >= 0.0f) ? given : float(Instances.Load(instanceAt + 716u))));
#ifdef DETAIL_MAPS
                    float2 p = (Instances.Load<float>(instanceAt + 492u) * input.look.w) * plane;
#else
                    float2 p = 0.0f;
#endif
                    float2 t = heapArray(Handles.Load(handleAt + 12u)).Sample(smooth, float3(p, layer)).xy;
                    float bump = Instances.Load<float>(instanceAt + 596u);
                    float2 span = Instances.Load<float2>(instanceAt + 608u);
                    float grown = saturate(times(k - span.x, 1.0f / (span.y - span.x)));
                    metal = mad(-k, metal, metal);
                    rough = mad(k, 1.0f - rough, rough);
                    base = mad(snow.xyz - base, k, base);
                    relief = mad(mad(bump * mad(t, 2.0f, -1.0f), grown, -relief), k, relief);
                    left = saturate(left - k);
                    uint p72 = Paints.Load(paintAt + 72u);
                    [branch] if ((p72 & 255u) != 0u) {
                        float s = (byteScale * presence(log2(k), instanceAt, 5u)) * float(p72 & 255u);
                        [branch] if (0.01f < s) {
                            float3 roots = sqrt(base);
                            float3 other = bytes3(Paints.Load(paintAt + 32u));
                            float own = ((kinds & 0x10u) != 0u) ? 1.0f : 0.0f;
                            sheen = mad(mad(own, mad(byteScale, other, -roots), roots), s, sheen);
                            base = (byteScale * byteOf(p72, 1u)) * base;
                            dielectric = mad(0.007843138f, byteOf(p72, 2u), -1.0f);
                            type = 8u;
                        }
                    }
                }
            }
        }
    }

    // Which way streaks and profiles lie.
    float2 lie = float2(1.0f, 0.0f);
    bool lies = false;
    [branch] if (((features & 0x400u) == 0u) && ((0.0f < profileCover) || (0.0f < streak))) {
        lies = true;
        uint lies44 = Paints.Load(recordAt((materialBase + tangentOf) * 228u, paintBias) + 44u);
#ifdef DETAIL_MAPS
        float2 p = (Instances.Load<float>(instanceAt + 956u) * f16tof32(lies44)) * plane;
#else
        float2 p = 0.0f;
#endif
        lie = mad(heapArray(Handles.Load(handleAt + 60u)).Sample(smooth, float3(p, float(lies44 >> 24u))).xy, 2.0f, -1.0f);
        type |= (0.0f < streak) ? 4u : 0u;
    }

    // Flakes: the nearest one to the pixel, or two octaves of them where they are smaller than one.
    [branch] if (((features & 0x80u) == 0u) && (0.0f < flake.x)) {
        type |= 0x100u;
        float strength = presence(log2(left), instanceAt, 0u);
        float2 p = mad(Instances.Load<float>(instanceAt + 956u), input.uv0.zw, 256.0f);
        float3 filter = FrameData.Load<float3>(1656u + frameBias);
        float2 p0 = QuadReadLaneAt(p, 0u);
        float2 reach = abs(QuadReadLaneAt(p, 2u) - p0) + abs(QuadReadLaneAt(p, 1u) - p0);
        float cell = 1.0f / float(uint(ceil(sqrt(max(1.0f, 7698.0044f * (1.0f / max(0.0001f, flake.y * flake.y)))))));
        float cells = 1.0f / cell;
        float level = max(0.0f, log2(max(0.0001f, filter.x * max(times(reach.x, cells), times(reach.y, cells)))));
        float density = (flake.x * flake.x) * flake.x;
        float alpha = flake.z * flake.z;
        [branch] if (0.0001f > level) {
            float inverse = exactInverse(cell);
            uint3 seed = nearestFlake(float2(times(p.x, inverse), times(p.y, inverse)));
            [branch] if ((unit24 * float(seed.x)) < density)
                relief = mad(flakeNormal(seed, alpha, filter.yz, true).xy, strength, relief);
        } else {
            float sharp = exp2(-level);
            float a = times(flake.z, sharp);
            rough = sqrt(mad(alpha * density, 1.0f - sharp, rough * rough));
            alpha = a * a;
            [branch] if (0.0001f <= alpha) {
                float octave = floor(level);
                float between = frac(level);
                between = (between >= 1.0f) ? 0.99999994f : between;
                uint3 seed = nearestFlake(octaveAt(p, exp2(octave), cell));
                bool hit = (unit24 * float(seed.x)) < density;
                float3 a0 = float3(0.0f, 0.0f, 1.0f);
                [branch] if (hit) a0 = flakeNormal(seed, alpha, filter.yz, false);
                seed = nearestFlake(octaveAt(p, exp2(1.0f + octave), cell));
                bool hit1 = (unit24 * float(seed.x)) < density;
                float3 a1 = float3(0.0f, 0.0f, 1.0f);
                [branch] if (hit1) a1 = flakeNormal(seed, alpha, filter.yz, false);
                float3 n = mad(a1 - a0, between, a0);
                float scale = rsqrt(max(mad(n.z, n.z, mad(n.x, n.x, n.y * n.y)), 1.1754944e-38f));
                if ((0.5f > between) ? hit : hit1) relief = mad(scale * n.xy, strength, relief);
            }
        }
    }

    float angle = mad(input.bitangent.w, 0.5f, -trunc(input.bitangent.w * 0.5f));
    angle = (angle - round(angle)) * 6.2831855f;
    float sine = sin(angle);
    float cosine = cos(angle);
    float handed = input.tangent.w;
    float3 tangent = float3(0.0f, 0.0f, 1.0f);
    [branch] if (lies) {
        float l = lie.y * handed;
        float2 k = float2(mad(lie.x, cosine, -(l * sine)), mad(l, cosine, lie.x * sine));
        tangent = mad(k.x, input.tangent.xyz, k.y * input.bitangent.xyz);
#ifdef DETAIL_MAPS
        if (detailed) tangent = mad(lie.y, input.across, lie.x * input.along);
#endif
        tangent = rsqrt(max(mad(tangent.z, tangent.z, mad(tangent.x, tangent.x, tangent.y * tangent.y)), 1.1754944e-38f)) * tangent;
    }

    // What the last two targets hold is told by one word a pixel. These bits come from what stands above:
    // 0x40 a glow of its own color, 0x8200 a plain glow, 0x8000 and 0x18000 a surface with a profile, 2 a thin sheet,
    // any of 4, 8 and 0x100 (streaks, sheen, flakes) together, and bit 0 for a clear coat on any but the glows.
    bool glows = 0.0f < glowAmount;
    bool colored = any(abs(glow) > 0.0f);
    bool shines = colored || glows;
    type = colored ? 0x40u : (glows ? 0x8200u : ((0.0f < profileCover) ? ((32u < profile) ? 0x18000u : 0x8000u) : ((0.01f >= sheet) ? type : 2u)));

    float across = relief.y * handed;
#ifdef DETAIL_MAPS
    // On a side with detail the relief lies along that side's axes, on top of the paint's own slope and of what runs down it.
    slope = detailed ? slope : float2(mad(-across, sine, mad(relief.x, cosine, slope.x)), mad(across, cosine, mad(relief.x, sine, slope.y)));
    float up = sqrt(max(0.0001f, mad(-slope.x, slope.x, mad(-slope.y, slope.y, 1.0f))));
    float3 normal = mad(up, input.normal, mad(slope.y, input.bitangent.xyz, slope.x * input.tangent.xyz));
    float3 tangentAxis = input.tangent.xyz;
    float3 bitangentAxis = input.bitangent.xyz;
    [branch] if (detailed) {
        [branch] if (0.0f < dirtA) {
            float h = sqrt(max(0.0001f, mad(-running.x, running.x, mad(-running.y, running.y, 1.0f))));
            float3 n = mad(h, input.normal, mad(running.y, input.across, mad(running.x, input.along, -input.normal)));
            float agreed = mad(normal.z, n.z, mad(normal.x, n.x, normal.y * n.y));
            n = mad(mad(mad(-0.25f, normal, -0.0f), agreed, n), dirtA, normal);
            normal = n * rsqrt(max(mad(n.z, n.z, mad(n.x, n.x, n.y * n.y)), 1.1754944e-38f));
        }
        float3 u = input.along;
        float3 v = input.across;
        float3 c = float3(mad(u.y, v.z, -(u.z * v.y)), mad(u.z, v.x, -(u.x * v.z)), mad(u.x, v.y, -(u.y * v.x)));
        c = rsqrt(max(mad(c.z, c.z, mad(c.x, c.x, c.y * c.y)), 1.1754944e-38f)) * c;
        float hand = mad(input.normal.z, c.z, mad(input.normal.x, c.x, input.normal.y * c.y));
        float3 a = float3(mad(normal.z, v.y, -(normal.y * v.z)), mad(normal.x, v.z, -(normal.z * v.x)), mad(normal.y, v.x, -(normal.x * v.y)));
        float scale = rsqrt(mad(a.z, a.z, mad(a.x, a.x, a.y * a.y)));
        a = hand * a;
        a = float3(times(a.x, scale), times(a.y, scale), times(a.z, scale));
        float3 b = float3(mad(a.z, normal.y, -(a.y * normal.z)), mad(a.x, normal.z, -(a.z * normal.x)), mad(a.y, normal.x, -(a.x * normal.y)));
        b = times(hand, rsqrt(mad(b.z, b.z, mad(b.x, b.x, b.y * b.y)))) * b;
        float h = sqrt(max(0.0001f, mad(-relief.x, relief.x, mad(-relief.y, relief.y, 1.0f))));
        normal = mad(b, relief.y, mad(h, normal, a * relief.x));
        tangentAxis = a;
        bitangentAxis = b;
    }
#else
    slope = float2(mad(relief.x, cosine, -(across * sine)) + slope.x, mad(across, cosine, mad(relief.x, sine, slope.y)));
    float up = sqrt(max(0.0001f, mad(-slope.x, slope.x, mad(-slope.y, slope.y, 1.0f))));
    float3 normal = mad(up, input.normal, mad(slope.x, input.tangent.xyz, slope.y * input.bitangent.xyz));

#endif
    coat = shines ? 0.0f : coat;
    float coatRoughness = shines ? 0.0f : coatRough;
    float3 coatNormal = 0.0f;
    [branch] if (0.0f < coat) {
        type |= 1u;
        across = coatSlope.y * handed;
        float2 s = float2(mad(coatSlope.x, cosine, -(across * sine)), mad(across, cosine, coatSlope.x * sine));
        float h = sqrt(max(0.0001f, mad(-s.x, s.x, mad(-s.y, s.y, 1.0f))));
        coatNormal = mad(h, input.normal, mad(s.x, input.tangent.xyz, s.y * input.bitangent.xyz));
#ifdef DETAIL_MAPS
        if (detailed) {
            h = sqrt(max(0.0001f, mad(-coatSlope.x, coatSlope.x, mad(-coatSlope.y, coatSlope.y, 1.0f))));
            coatNormal = mad(h, input.normal, mad(bitangentAxis, coatSlope.y, tangentAxis * coatSlope.x));
        }
#endif
    }

    float2 bright = FrameData.Load<float2>(1728u + frameBias);
    float4 range = FrameData.Load<float4>(304u + frameBias);
    float2 curve = FrameData.Load<float2>(320u + frameBias);
    uint frameNumber = FrameData.Load(1520u + frameBias);
    float turnGain = FrameData.Load<float>(1568u + frameBias);
    uint frameFlags = FrameData.Load(1804u + frameBias);
    float2 jitter = Jitter.Load<float2>(68u + ((views >> 10u) & 12u));

    float above = max(max(base.x, base.y), base.z) - bright.x;
    float brightScale = 1.0f / (bright.y - bright.x);
    brightScale = isinf(brightScale) ? abs(brightScale) : brightScale;
    float plain = saturate(mad(0.04f, dielectric, 0.04f));
    float lit = saturate((above == 0.0f) ? 0.0f : (brightScale * above));
    float share = saturate(1.0f - metal);
    float3 reflected = mad(mad(plain, -lit, base), metal, lit * plain);
    [branch] if (any(abs(float4(specialColor, special)) > 0.0f)) {
        share = mad(saturate(1.0f - max(max(specialColor.x, specialColor.y), specialColor.z)) - share, special, share);
        reflected = mad(specialColor - reflected, special, reflected);
    }

    float extra = saturate(1.0f - (cb128[14u + bias].z + covered));

    // One word for the quad: whether any of the four has an extra value, a profile, a glow, a coat.
    uint word = type | ((0.0f < extra) ? 0x80000000u : 0u) | ((0u != profile) ? 0x40000000u : 0u);
    word |= QuadReadAcrossX(word);
    word |= QuadReadAcrossY(word);
    bool anyExtra = (word & 0x80000000u) != 0u;
    // Decals can leave parts below nought in these, so they are summed as the title does.
    float4 glowSum = 0.0f;
    [branch] if ((word & 0x240u) != 0u) {
        glowSum = float4(glow, glowAmount);
        glowSum += QuadReadAcrossX(glowSum);
        glowSum += QuadReadAcrossY(glowSum);
    }
    // The title asks its neighbours within a branch. On NVIDIA's cards a pixel that is not in it answers nought, for the coat below too:
    // here all four are, and say so themselves.
    bool sheeny = (type & 8u) != 0u;
    float widened;
    [branch] if ((word & 8u) == 0u) {
        widened = turned(normal, turnGain);
    } else {
        float plainTurn = turned(sheeny ? 0.0f : normal, turnGain);
        float sheenTurn = turned(sheeny ? normal : 0.0f, turnGain);
        widened = sheeny ? sheenTurn : plainTurn;
    }
    float roughness = sheeny ? rough : saturate(widened + rough);
    [branch] if ((word & 1u) != 0u) {
        float w = turned(coatNormal, turnGain);
        if ((type & 1u) != 0u) coatRoughness = saturate(w + coatRoughness);
    }

    float seed = float((frameNumber + 19u) & 63u);
    float noise = frac(mad(0.06711056f, mad(5.588238f, seed, input.pos.x), 0.00583715f * mad(5.588238f, seed, input.pos.y)));
    noise = frac(52.982918f * ((noise >= 1.0f) ? 0.99999994f : noise));
    noise = (noise >= 1.0f) ? 0.99999994f : noise;

    uint code = octahedral(normal);
    // What is not told apart below: 5 with an extra value in the quad, else 0.
    uint mode = anyExtra ? 5u : 0u;
    float side = anyExtra ? extra : 0.5f;
    float4 packed = 0.0f;
    [branch] if (type != 0u) {
        float extraOrNone = anyExtra ? extra : 0.0f;
        float coatSide = mad(0.49803922f, coat, 0.5019608f * float(kept));
        bool coated = (type & 1u) != 0u;
        [branch] if ((type & 0x8007u) == 1u) {
            mode = 1u;
            side = coatSide;
            packed = float4(coatRoughness, octahedralBytes(octahedral(coatNormal)));
        } else if ((type & 0x40u) != 0u) {
            [branch] if (any(0.0f < glowSum.xyz)) {
                mode = 4u;
                side = extraOrNone;
                float exposure = Exposure.Load<float>(4u + (views & 12u));
                float r = toSmall(exposure * glow.x);
                float g = toSmall(exposure * glow.y);
                float b = toSmall(exposure * glow.z);
                uint exponent = 0x7f800000u & (0x7804000u + asuint(max(max(max(1.5258789e-05f, r), g), b)));
                float step = asfloat(exponent);
                uint bits = ((((asuint(step + b) << 18u) | ((exponent << 4u) + 0x10000000u)) | (asuint(step + g) << 9u)) & 0xfffbfc00u) | (0x1feu & asuint(step + r));
                packed = byteScale * float4(uint4(bits, bits >> 8u, bits >> 16u, bits >> 24u) & 255u);
            }
        } else if ((type & 0x8000u) != 0u) {
            uint held = 248u & ((profile << 3u) + 248u);
            [branch] if ((type & 0x10000u) != 0u) {
                mode = coated ? 15u : 12u;
                side = extraOrNone;
                packed = float4(profileCover, byteScale * float(held), sheen.z, coatDefault);
                [branch] if (coated) {
                    side = twoNibbles(coatRoughness, coat, mad(noise, 0.13333334f, -0.06666667f));
                    packed = float4(profileCover, byteScale * float(held | kept), coatDirection(frameOf(code), coatNormal));
                }
            } else {
                bool emits = (type & 0x200u) != 0u && 0.0f < glowSum.w;
                [branch] if (coated || (word & 0x40000000u) != 0u) {
                    mode = coated ? 14u : 11u;
                    side = coated ? coatSide : (emits ? glowAmount : extraOrNone);
                    float2 t = roundedTangent(frameOf(code), tangent, 255.0f, 0.003921569f, mad(noise, 0.007843138f, -0.003921569f));
                    uint order = ((abs(t.x) < abs(t.y)) ? 1u : 0u) | ((0.0f > t.x) ? 2u : 0u) | ((0.0f > t.y) ? 4u : 0u);
                    packed = float4(profileCover, byteScale * float(order | held), min(abs(t.x), abs(t.y)), coated ? coatRoughness : coatDefault);
                } else if (emits) {
                    mode = 25u;
                    side = glowAmount;
                }
            }
        } else if ((type & 2u) != 0u) {
            mode = coated ? 16u : 3u;
            side = extraOrNone;
            packed = float4(1.0f, 0.33333334f * sheet, saturate(sheetPower), 1.0f);
            [branch] if (coated) {
                side = twoNibbles(coatRoughness, coat, mad(noise, 0.13333334f, -0.06666667f));
                packed = float4(0.33333334f * sheet, mad(0.49803922f, saturate(sheetPower), 0.5019608f * float(kept)), coatDirection(frameOf(code), coatNormal));
            }
        } else if ((type & 4u) != 0u) {
            Frame frame = frameOf(code);
            [branch] if (coated) {
                mode = 13u;
                side = coatSide;
                float2 t = roundedTangent(frame, tangent, 63.0f, 0.015873017f, mad(noise, 0.031746034f, -0.015873017f));
                bool crossed = 0.0f > (t.y * t.x);
                uint order = ((crossed != (abs(t.x) < abs(t.y))) ? 1u : 0u) | (crossed ? 2u : 0u);
                packed = float4(mad(0.2509804f, float(order), 0.24705882f * min(abs(t.x), abs(t.y))), coatRoughness, coatDirection(frame, coatNormal));
            } else {
                mode = sheeny ? 18u : 2u;
                side = extraOrNone;
                float2 t = roundedTangent(frame, tangent, 127.0f, 0.007874016f, mad(noise, 0.015748031f, -0.007874016f));
                bool crossed = 0.0f > (t.y * t.x);
                                packed.x = min(abs(t.x), abs(t.y));
                packed.y = mad(0.5019608f, (crossed != (abs(t.x) < abs(t.y))) ? 1.0f : 0.0f, mad(0.24901961f, crossed ? -streak : streak, 0.24901961f));
                [branch] if (sheeny) {
                    float bias = mad(noise, 0.019354839f, -0.009677419f);
                    uint3 c = uint3(31.0f * toDisplay(saturate(bias + sheen.x)), 31.0f * toDisplay(saturate(bias + sheen.y)), 31.0f * toDisplay(saturate(bias + sheen.z)));
                    uint bits = (c.z << 10u) | ((c.y << 5u) | c.x);
                    packed.zw = byteScale * float2(uint2(bits, bits >> 8u) & 255u);
                }
            }
        } else if (sheeny) {
            mode = 7u;
            side = extraOrNone;
            packed = float4(sheen.x, sheen.y, sheen.z, saturate(widened + coatDefault));
        }
    }

    float away = input.pos.w - range.z;
    float awayScale = 1.0f / (range.w - range.z);
    awayScale = isinf(awayScale) ? abs(awayScale) : awayScale;
    float bend = 1.0f - sqrt(abs(curve.x));
    bend = (curve.x > 0.0f) ? (1.0f / bend) : bend;
    float fromNear = saturate((away == 0.0f) ? 0.0f : (awayScale * away));
    float bent = (curve.y - fromNear) * bend;
    float bentNear = curve.y * fromNear;
    float height = mad(range.y - range.x, saturate((curve.y > fromNear) ? ((bentNear == 0.0f) ? 0.0f : (bentNear * (1.0f / (bent + fromNear))))
        : mad((1.0f - curve.y) * (-1.0f + fromNear), 1.0f / (1.000001f - (fromNear + bent)), 1.0f)), range.x) * mad(standing, 0.5f, 0.5f + -0.49411765f);
    float3 eye = input.toEye * rsqrt(max(mad(input.toEye.z, input.toEye.z, mad(input.toEye.x, input.toEye.x, input.toEye.y * input.toEye.y)), 1.1754944e-38f));
    float facing = max(0.17364f, mad(-input.normal.z, eye.z, mad(input.normal.x, -eye.x, -(input.normal.y * eye.y))));
    height = (height == 0.0f) ? 0.0f : (height * (1.0f / (range.y * (2.879521f * facing))));
    float dither = mad(noise, 0.007843138f, -0.003921569f);

    uint kind = mode;
    [branch] if ((frameFlags & 0x200000u) != 0u) {
        uint heldBit = underSnow(drawAt, views) ? (128u & (kinds << 4u)) : 0u;
        kind = (mode & 127u) | heldBit;
    }

    float w = 1.0f / input.before.w;
    output.rt0 = float4((share * base) * occlusion, byteScale * float(kind));
    output.rt1 = float4(1.0f - roughness, octahedralBytes(code));
    output.rt2 = float4(sqrt(1.0f - sqrt(1.0f - (reflected * occlusion))), side);
    output.rt3 = float4(saturate(saturate(mad(asfloat((0x80000000u & asuint(height)) | asuint(sqrt(abs(height)))), 0.5f, 0.5f)) + dither), saturate(dither),
        byteScale * float2(uint2(draw, draw >> 8u) & 255u));
    output.rt4.x = (((input.before.x == 0.0f) ? 0.0f : (input.before.x * w)) - input.pos.x) + (jitter.x * 0.5f);
    output.rt4.y = (((input.before.y == 0.0f) ? 0.0f : (input.before.y * w)) - input.pos.y) + (jitter.y * 0.5f);
    output.rt5 = packed;
    return output;
}
