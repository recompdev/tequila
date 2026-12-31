// 573d1857e903fab5, pixel. Palette-tinted, detail-mapped five-target G-buffer.
#ifndef QUAD_MASK
// BINDS: bc2092d74ff1fcac
#else
// BINDS: f42cabc3002da2bd
#endif
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 573d1857e903fab5.pixel.dxil shaders/native/573d1857e903fab5.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -D QUAD_MASK=1 -Fo 573d1857e903fab5.quad-mask-pixel.dxil shaders/native/573d1857e903fab5.pixel.hlsl
// DXC packs TEXCOORD9 into 4.w, the first free scalar, and the mesh program
// writes it to 6.w. So, as in build_gbuffer.py, for each of the two (V=pixel,
// V=quad-mask-pixel), with asm.exe from native/tools/meshes/asm.cpp:
// Build: dxc -dumpbin $V.tmp | sed -E -e '/!"TEXCOORD"/s/i8 1, i32 4, i8 3,/i8 1, i32 6, i8 3,/' -e 's/(\[34 x i32\] \[(i32 [0-9]+, ){21})(i32 [0-9]+, )((i32 [0-9]+, ){7})i32 0, /\1i32 0, \4\3/' > $V.ll
// Build: asm.exe $V.ll 573d1857e903fab5.$V.dxil
//
// What differs from form 0:
// - The records are read as whole rows. Their bases are far below the 2 GB
//   limit of a raw view, so the clamp of each word is never reached.
// - The projected mask is read only by draws that use it. That test and every
//   other branch around a texture read is the same for the whole draw.
// - One packed quad exchange replaces the two sums. Both terms are never
//   negative, so a sum is above zero where any of its terms is.
// - The detail height is kept as h = 2z - 1, which turns the overlay curves
//   of the occlusion into min(m, 1 - m) * h.
// - x == 0 tests before a saturate are gone: 0 * inf is NaN, which saturates
//   to the same zero.

// Rebuild with -D LARP_PC_573D_DETAIL=0 for the previous native program.
#ifndef LARP_PC_573D_DETAIL
#define LARP_PC_573D_DETAIL 1
#endif

cbuffer Roots    : register(b0, space0)   { uint4 root[5]; }
cbuffer Material : register(b128, space1) { float4 material[4096]; }
cbuffer View     : register(b129, space1) { float4 view[4096]; }

SamplerComparisonState compareSampler : register(s0, space0);
SamplerState depthSampler   : register(s1, space0);
SamplerState surfaceSampler : register(s1, space2);
SamplerState colorSampler   : register(s16, space2);
SamplerState detailSampler  : register(s9, space2);
SamplerState pointSampler   : register(s0, space2);

ByteAddressBuffer tables     : register(t252, space1);
ByteAddressBuffer projection : register(t128, space1);
ByteAddressBuffer draw       : register(t131, space1);
ByteAddressBuffer camera     : register(t130, space1);
ByteAddressBuffer frame      : register(t129, space1);
ByteAddressBuffer textures   : register(t0, space2);
ByteAddressBuffer instances  : register(t3, space2);
Texture2D<float4> compareMap : register(t7, space2);
Texture2D<float4> depthMap   : register(t6, space2);
Texture2DArray<float4> offsets : register(t5, space2);
ByteAddressBuffer rampIDs    : register(t2, space2);
ByteAddressBuffer ramps      : register(t1, space2);
Texture2D<float4> maskMap    : register(t4, space2);

static const float TINY = 1.17549435e-38f;
static const float BYTE = 0.00392156886f;
static const float3 LUMA = float3(0.2125f, 0.7154f, 0.0721f);

struct Input {
    noperspective float4 pos : SV_Position;
    float4 color0   : COLOR0;
    float4 color1   : COLOR1;
    float4 uv       : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float4 tangent  : TEXCOORD4;
    float3 relative : TEXCOORD3;
    float  scale    : TEXCOORD9;
    float4 prev     : TEXCOORD10;
};

struct Output {
    float4 color  : SV_Target0;
    float4 normal : SV_Target1;
    float4 spec   : SV_Target2;
    float4 params : SV_Target3;
    float2 motion : SV_Target4;
};

float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float unitScale(float len2)    { return rsqrt(max(len2, TINY)); }
uint  textureSlot(uint word)   { return min(word & 0x07ffffffu, 606782u); }

// Turns to radians in -pi..pi.
float angle(float x, float turns) { return mad(turns, x, -round(turns * x)) * 6.28318548f; }

// Projected occlusion, from a compare map or from an exponential depth map.
float projectedMask(float3 at, uint shift, uint mode, uint packed)
{
    [branch] if ((mode & 1u) == 0u) {
        const float3 uv = mad(projection.Load<float3>(148u + shift), at, projection.Load<float3>(160u + shift));
        return compareMap.SampleCmpLevelZero(compareSampler, uv.xy, saturate(uv.z));
    }
    const float3 uv = mad(projection.Load<float3>(172u + shift), at, projection.Load<float3>(184u + shift));
    const uint2 range = projection.Load2(468u + shift);
    const float depth = depthMap.Sample(depthSampler, uv.xy).x;
    const float low = f16tof32(range.y >> 16u);
    const float base = f16tof32(packed);
    const float t = saturate(((saturate(uv.z) - depth) - low) * rcp(f16tof32(range.y) - low));
    const float e = exp2(-1.44269502f * t * f16tof32(range.x >> 16u));
    return saturate((e - base) * rcp(f16tof32(range.x) - base));
}

// The tangent-space slope in xy, and the height as -1..1 in z.
float3 detailAt(float2 uv, float scale, float2 mask, uint slot, uint zero)
{
    const float4 tiling = material[16u + zero];
#if LARP_PC_573D_DETAIL
    const float4 params = material[17u + zero];
    // Literal zero scales all three detail channels to zero. A negative
    // value selects the per-pixel mask, so keep all lanes for the gradients.
    [branch] if (params.x == 0.0f || (tiling.z == 24.0f && tiling.w == 24.0f))
        return 0.0f;
#else
    [branch] if (tiling.z == 24.0f && tiling.w == 24.0f)
        return 0.0f;

    const float4 params = material[17u + zero];
#endif
    [branch] if (asuint(params.w) != 0u) {
        float s, c;
        sincos(angle(params.w, 0.00277777761f), s, c);
        uv = mad(c, uv, float2(-(s * uv.y), s * uv.x));
    }
    uv *= tiling.zw * scale;

    float layer = trunc(params.y);
    if (!(params.y >= 0.0f)) {
        const uint bit = (uint(16.0f * mask.y) << 1u) & 31u;
        const uint3 parts = (asuint(material[20u + zero].xyz) >> bit) & 3u;
        layer = float(parts.x | (parts.y << 2u) | (parts.z << 4u));
    }

    Texture2DArray<float4> detail = ResourceDescriptorHeap[slot];
    float3 texel;
    [branch] if (params.z == 0.0f) {
        texel = detail.Sample(detailSampler, float3(uv, layer)).xyz;
    } else {
        // Two taps at offsets taken from noise. The offsets do not move the
        // footprint, which is the one of the coordinates before them.
        const float2 dx = ddx_coarse(uv), dy = ddy_coarse(uv);
        const float tile = 8.0f * offsets.SampleLevel(pointSampler, float3(0.02f * uv, 0.0f), 0.0f).x;
        const float cell = floor(tile);
        const float s0 = sin(angle(cell, 0.477464795f));
        const float s1 = sin(angle(1.0f + cell, 0.477464795f));
        const float3 a = detail.SampleGrad(detailSampler, float3(uv + s0, layer), dx, dy).xyz;
        const float3 b = detail.SampleGrad(detailSampler, float3(uv + s1, layer), dx, dy).xyz;
        const float3 d = b - a;
        texel = mad(d, saturate(mad(0.1f, d.x + d.y + d.z, tile - cell)), a);
    }
    const float3 slope = mad(texel, 2.0f, -1.0f) * (params.x < 0.0f ? mask.x : params.x);
    return float3(slope.xy * tiling.y, slope.z);
}

float linearChannel(float v)
{
    return v > 0.0404499993f ? exp2(2.4000001f * log2(0.947867334f * (0.0549999997f + v)))
                             : 0.0773993805f * v;
}

// Three-colour ramp over the luminance of the palette, for instances with one.
float3 rampAt(float3 color, uint word, uint shifts, uint zero)
{
    const int id = rampIDs.Load<int>((word & 0xffffu) * 8u + ((shifts >> 24u) & 12u));
    [branch] if (id < 0)
        return color;
    const uint at = uint(id) * 36u + ((shifts >> 26u) & 12u);
    const float4 r0 = ramps.Load<float4>(at);
    const float4 r1 = ramps.Load<float4>(at + 16u);
    const float r2 = ramps.Load<float>(at + 32u);
    const float3 low = r0.xyz, mid = float3(r0.w, r1.xy), high = float3(r1.zw, r2);
    const float3 stops = material[5u + zero].xyz;
    const float2 t = saturate((dot3(color.xzy, LUMA.xzy) - stops.xy) * rcp(max(1.0e-4f, stops.yz - stops.xy)));
    const float3 c = mad(mid - low, t.x, low);
    return mad(high - c, t.y, c);
}

// The opacity of the instance, when below one, else the one of the material.
float instanceFade(uint word, uint table, uint zero)
{
    const uint entry = tables.Load(((table >> 5u) << 2u) + 56u);
    const bool none = int(entry) < 0;
    ByteAddressBuffer properties = ResourceDescriptorHeap[min(none ? 606783u : (entry & 0x0fffffffu), 999999u)];
    const uint at = ((word >> 16u) << 5u) + (none ? entry << 4u : (entry >> 26u) & 12u);
    const float fade = BYTE * float((properties.Load(min(at, 0x7fffffc0u)) >> 16u) & 255u);
    return fade < 1.0f ? fade : material[1u + zero].y;
}

// Occlusion size over depth. Both sides of the bias curve share one division.
float distanceCurve(float w, float4 params)
{
    const float f = saturate((w - params.x) * rcp(params.y - params.x));
    float k = 1.0f - sqrt(abs(params.z));
    if (params.z > 0.0f) k = rcp(k);
    const float bias = (params.w - f) * k;
    const bool low = params.w > f;
    const float num = low ? params.w * f : (1.0f - params.w) * (f - 1.0f);
    const float den = low ? bias + f : (1.00000095f - f) - bias;
    return saturate(mad(num, rcp(den), low ? 0.0f : 1.0f));
}

Output main(Input i)
{
#ifdef QUAD_MASK
    const uint zero = root[4].z;
    const uint4 tail = root[4u + zero];
    const uint2 pixel = uint2(i.pos.xy) & 1u;
    if (((tail.y >> (pixel.x | (pixel.y << 1u))) & 1u) == 0u) discard;
    const uint shifts = tail.w;
#else
    const uint zero = root[4].y;
    const uint shifts = root[4u + zero].z;
#endif
    const uint projShift = (shifts & 3u) << 2u;
    const uint cameraShift = (shifts >> 2u) & 12u;
    const uint drawShift = (shifts >> 4u) & 12u;
    const uint frameShift = shifts & 12u;

    // The surface.
    const uint record = root[3u + zero].z + ((shifts >> 28u) & 12u);
    const uint2 slots = textures.Load2(record);
    const uint4 more = textures.Load4(record + 12u);
    const float4 p2 = material[2u + zero];
    Texture2D<float4> maskTexture    = ResourceDescriptorHeap[textureSlot(slots.y)];
    Texture2D<float4> colorTexture   = ResourceDescriptorHeap[textureSlot(slots.x)];
    Texture2D<float4> specTexture    = ResourceDescriptorHeap[textureSlot(more.z)];
    Texture2D<float4> normalTexture  = ResourceDescriptorHeap[textureSlot(more.w)];
    Texture2D<float4> paletteTexture = ResourceDescriptorHeap[textureSlot(more.x)];
    const float2 uv = i.uv.xy;
    const float2 paletteUV = float2(mad(p2.x, i.uv.z, p2.z), p2.w + mad(-p2.y, 1.0f - i.uv.w, 1.0f));
#if LARP_PC_573D_DETAIL
    // Fetch the draw index alongside the independent surface reads.
    const uint id = draw.Load(20u + drawShift);
#endif
    const float4 mask = maskTexture.Sample(surfaceSampler, uv);
    const float2 spec = specTexture.Sample(surfaceSampler, uv).xy;
    const float3 albedo = colorTexture.Sample(colorSampler, uv).xyz;
    const float2 bump = mad(normalTexture.Sample(detailSampler, uv).xy, 2.0f, -1.0f);
    const float4 palette = paletteTexture.Sample(detailSampler, paletteUV);
    const float3 detail = detailAt(uv, i.scale, mask.xy, textureSlot(more.y), zero);
    const float raised = saturate(detail.z), sunk = saturate(-detail.z);

    // The normal. Each axis is scaled once, by its length and its weight.
    const float bend = 0.5f * mad(-bump.x, detail.x, mad(-bump.y, detail.y, 2.0f));
    float2 slope = mad(bend, bump, detail.xy);
    const float rise = sqrt(max(9.99999975e-5f, mad(-slope.x, slope.x, mad(-slope.y, slope.y, 1.0f))));
    slope *= material[11u + zero].w;
    const float3 side = mad(i.normal.zxy, i.tangent.yzx, -(i.normal.yzx * i.tangent.zxy)) * i.tangent.w;
    const float3 bent = mad(i.tangent.xyz, slope.x * unitScale(dot3(i.tangent.xyz, i.tangent.xyz)),
                        mad(side, slope.y * unitScale(dot3(side, side)),
                            i.normal * (rise * unitScale(dot3(i.normal, i.normal)))));
    const float3 n = bent * unitScale(dot3(bent, bent));

    // The way to the eye. Its length does not matter until the projection.
    const float4 screen = camera.Load<float4>(68u + cameraShift);
    const float3 rowX = camera.Load<float3>(16u + cameraShift);
    const float3 rowY = camera.Load<float3>(28u + cameraShift);
    const float3 rowZ = camera.Load<float3>(40u + cameraShift);
    const float2 ndc = mad(i.pos.xy + i.pos.xy, float2(screen.z, -screen.w), float2(-1.0f, 1.0f));
    const float3 ray = float3(mad(rowX.x, ndc.x, mad(rowX.y, ndc.y, rowX.z)),
                              mad(rowY.x, ndc.x, mad(rowY.y, ndc.y, rowY.z)),
                              mad(rowZ.x, ndc.x, mad(rowZ.y, ndc.y, rowZ.z)));
    const float3 eye = ray * -rsqrt(dot3(ray, ray));

    // The vertex tint, then the tint of the material on the exposed parts.
    const float4 p14 = material[14u + zero];
    const float4 p18 = material[18u + zero];
    const float open = 1.0f - mask.w;
    const float covered = mad(-open, p14.z, 1.0f);
    float3 tint;
    [branch] if (p14.w != 0.0f) {
        const float3 c = material[15u + zero].xyz;
        const float a = saturate(covered + covered);
        const float b = saturate(mad(covered, 2.0f, -1.0f));
        const float amount = mad(p14.w, mad(a * a, mad(a, -2.0f, 3.0f), -covered), covered);
        const float blend = p14.w * ((b * b) * mad(b, -2.0f, 3.0f));
        tint = mad(amount, i.color1.xyz - 1.0f, 1.0f);
        tint = mad(float3(linearChannel(c.x), linearChannel(c.y), linearChannel(c.z)) - tint, blend, tint);
    } else {
        tint = mad(covered, i.color1.xyz - 1.0f, 1.0f);
    }
    const float3 base = (mad(raised - sunk, p18.x, 1.0f) * albedo) * tint;

    // The palette layer. Keep the coverage parameters out of the ramp calculation.
#if !LARP_PC_573D_DETAIL
    const uint id = draw.Load(20u + drawShift);
#endif
    const uint2 instance = instances.Load2(id * 48u + 12u + ((shifts >> 22u) & 12u));
#if !LARP_PC_573D_DETAIL
    const float4 p1 = material[1u + zero];
#endif
    const float4 p3 = material[3u + zero];
    const float2 p4 = material[4u + zero].xy;
    float3 layer = palette.xyz;
    // Zero palette weight cancels the ramp. Cover still affects the other targets.
    [branch] if ((!LARP_PC_573D_DETAIL || p4.x != 0.0f) && p4.y != 0.0f)
        layer = rampAt(layer, instance.y, shifts, zero);
#if LARP_PC_573D_DETAIL
    const float4 p1 = material[1u + zero];
#endif
    const float fade = instanceFade(instance.x, root[2u + zero].x, zero);
    const float opacity = palette.w * i.color0.w;
    const float cover = p1.w == 0.0f ? opacity * fade : saturate(p1.z * ((opacity - 1.0f) + fade));
    const float weight = p4.x * cover;
    [branch] if (p3.w != 0.0f) {
        const float3 grey = mad(dot3(base.xzy, LUMA.xzy) - base, weight, base);
        layer = select(layer < 0.5f, layer * (grey + grey),
                       mad(-2.0f * (1.0f - layer), 1.0f - grey, 1.0f));
    }
    const float3 color = mad(layer - base, weight, base);

    // Roughness, widened by the change of the normal across the quad.
    const float4 p6 = material[6u + zero];
    const float gloss = saturate(mad(0.5f * raised, p18.z, mad(p18.y, sunk, spec.y)));
    const float f1 = saturate(1.0f - dot3(n, eye)), f2 = f1 * f1, f4 = f2 * f2;
    float rough = saturate(mad(p3.x, cover, mad((f4 * f4) * f2 * gloss, p6.y, gloss)));
    const float widen = material[13u + zero].y;
    [branch] if (!(widen <= 0.0f)) {
        const float3 nx = ddx_coarse(n), ny = ddy_coarse(n);
        const float variance = dot3(nx, nx) + dot3(ny, ny);
        const float gain = (widen * 0.159154937f) * (frame.Load<float>(1568u + frameShift) + 1.0f);
        rough = saturate(rough + sqrt(min(0.180000007f, gain * variance)));
    }

    // Wetness. Only some draws take it from the projected masks.
    const float4 wetting = draw.Load<float4>(drawShift);
    const uint wetBits = asuint(wetting.w);
    const uint packed = projection.Load(504u + projShift);
    const float strength = 0.503921568f - f16tof32(packed >> 16u);
    const float wetLevel = BYTE * float(wetBits & 255u);
    const bool dries = (wetBits & 2048u) != 0u;
    float wet = dries ? 0.0f : wetLevel * strength;
    [branch] if (wetting.x <= 0.0f) {
        const float3 origin = view[12u + zero].xyz;
        const uint2 mode = projection.Load2(532u + projShift);
        const uint ends = projection.Load(548u + projShift);
        const float2 at = mad(asfloat(mode.y), ray.xy * i.pos.w - origin.xy, 0.5f);
        const float texel = maskMap.SampleLevel(pointSampler, at, 0.0f).x;
        const float low = f16tof32(ends), high = f16tof32(ends >> 16u);
        const float level = max(min(texel, low), min(max(texel, low), high));
        const float upward = saturate(1.53846157f * (i.normal.z - projection.Load<float>(232u + projShift)));
        const float shade = projectedMask(i.relative - origin, projShift, mode.x, packed);
        wet = max(wet, level * shade * upward * strength);
    }
    wet = mad(-saturate(mad(-10.0f, wet, 1.0f)), max(p6.x, dries ? wetLevel : 0.0f), wet);

    // Occlusion size, from the height and the angle of the surface.
    const float p0w = material[zero].w;
    const float2 limits = frame.Load<float2>(304u + frameShift);
    const float curve = distanceCurve(i.pos.w, frame.Load<float4>(312u + frameShift));
    const float height = mad(material[19u + zero].w, min(mask.z, 1.0f - mask.z) * detail.z, mask.z - 0.494117647f);
    const float extent = mad(limits.y - limits.x, curve, limits.x) * mad(p0w, height, p1.x);
    const float facing = (2.87952089f * max(0.173639998f, dot3(i.normal, eye))) * limits.y;
    const float size = extent == 0.0f ? 0.0f : extent * rcp(facing);
    const float sizeRoot = asfloat(asuint(sqrt(abs(size))) | (asuint(size) & 0x80000000u));

    // Interleaved gradient noise. Its terms are positive.
    const float2 jitter = mad(5.58823776f, float((frame.Load(1520u + frameShift) + 19u) & 63u), i.pos.xy);
    const float noise = frac(52.9829178f * frac(mad(0.0671105608f, jitter.x, 0.00583714992f * jitter.y)));
    const float dither = mad(noise, 0.00784313772f, -0.00392156886f);

    // The kind of the surface, one for the whole quad.
    const float glow = mad(-p3.y, cover, 1.0f) * saturate(material[7u + zero].x + saturate(open - p14.z));
    const uint kind = (1.0f - cover) * mask.w > 0.5f ? uint(p6.z) : 0u;
    uint any = (glow > 0.0f ? 1u : 0u) | (kind != 0u ? 2u : 0u);
    any |= QuadReadAcrossX(any);
    any |= QuadReadAcrossY(any);
    const bool glows = (any & 1u) != 0u;
    const uint steps = uint(15.0f * saturate(mad(0.13333334f, noise, glow - 0.0666666701f)));
    const float kindByte = BYTE * float((glows ? (steps << 4u) | kind : kind) & 255u);
    const float plain = glows ? glow : 0.5f;

    // Octahedral normal, twelve bits an axis.
    const float invSum = rcp((abs(n.y) + abs(n.x)) + abs(n.z));
    const float fold = saturate(-n.z * invSum);
    const float2 oct = mad(n.xy, invSum, select(n.xy >= 0.0f, fold, -fold));
    const uint2 bits = uint2(mad(2047.5f, oct, 2047.5f));
    const uint normalBits = bits.x | (bits.y << 12u);

    // Reflectance: dark colours lose the dielectric part.
    const float metal = saturate(mad(-p3.z, cover, spec.x));
    const float diffuse = 1.0f - metal;
    const float2 dark = frame.Load<float2>(1728u + frameShift);
    const float peak = max(max(color.x, color.y), color.z);
    const float lit = saturate((peak - dark.x) * rcp(dark.y - dark.x));
    const float loss = lit * saturate(mad(p6.w, 0.0399999991f, 0.0399999991f));
    const float3 reflection = mad(-metal, color, mad(-loss, diffuse, 1.0f));

    Output o;
    o.color = float4(diffuse * color, (any & 2u) != 0u ? (glows ? 27.0f * BYTE : 26.0f * BYTE)
                                                       : (glows ? 5.0f * BYTE : 0.0f));
    o.normal = float4(1.0f - rough, BYTE * float3((normalBits >> uint3(0u, 8u, 16u)) & 255u));
    o.spec = float4(sqrt(1.0f - sqrt(reflection)), (any & 2u) != 0u ? kindByte : plain);
    o.params = float4(saturate(saturate(mad(sizeRoot, 0.5f, 0.5f)) + dither), saturate(min(wet, 1.0f) + dither),
                      BYTE * float2(uint2(id, id >> 8u) & 255u));
    o.motion = mad(screen.xy, 0.5f, i.prev.xy * rcp(i.prev.w) - i.pos.xy);
    return o;
}
