// 7bdefdfde461f6e3, pixel. Multi-layer material and reflection probes.
// BINDS: 424d2e3960730684
// Compile with QUAD_MASK for the masked pass (quad bindings 06273df02bf5ba90).
// Numbered locals correspond to the unmasked translation. Keep the explicit
// mad chains, zero guards and rounding points on either side of each sample.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 7bdefdfde461f6e3.pixel.dxil shaders/native/7bdefdfde461f6e3.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 7bdefdfde461f6e3.quad-mask-pixel.dxil shaders/native/7bdefdfde461f6e3.pixel.hlsl
cbuffer CB0 : register(b0, space0) { uint4 root[5]; }
cbuffer CB128 : register(b128, space1) { uint4 material[4096]; }
cbuffer CB129 : register(b129, space1) { uint4 view[4096]; }
SamplerState pointSampler : register(s0, space0);
ByteAddressBuffer weather : register(t128, space1);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer scene : register(t130, space1);
ByteAddressBuffer instance : register(t131, space1);
ByteAddressBuffer motionData : register(t132, space1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer descriptors : register(t0, space2);
ByteAddressBuffer masks : register(t1, space2);
Texture2DArray<float4> noise : register(t2, space2);
Texture2D<float4> ground : register(t3, space2);

struct Varyings {
    noperspective float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 color2 : COLOR2;
    nointerpolation float4 color3 : COLOR3;
    float4 uv0 : TEXCOORD0;
    float3 uv1 : TEXCOORD1;
    float uv9 : TEXCOORD9;
    nointerpolation float2 uv2 : TEXCOORD2;
    nointerpolation uint face : SV_IsFrontFace;
    float3 uv3 : TEXCOORD3;
    float3 uv4 : TEXCOORD4;
    float3 uv5 : TEXCOORD5;
    float3 uv6 : TEXCOORD6;
    float3 uv7 : TEXCOORD7;
    float3 uv8 : TEXCOORD8;
    float3 uv22 : TEXCOORD22;
    float3 uv23 : TEXCOORD23;
    float4 uv19 : TEXCOORD19;
};
struct Targets {
    float4 color : SV_Target0;
    float4 normal : SV_Target1;
    float4 specular : SV_Target2;
    float4 extra : SV_Target3;
    float2 motion : SV_Target4;
    float4 response : SV_Target5;
};
#ifndef LARP_PC_7BDE_DESCRIPTOR_LOADS
#define LARP_PC_7BDE_DESCRIPTOR_LOADS 1
#endif
#ifndef LARP_PC_7BDE_PAIR_PROBES
#define LARP_PC_7BDE_PAIR_PROBES 1
#endif
#ifndef LARP_PC_7BDE_PROBE_WIDTHS
#define LARP_PC_7BDE_PROBE_WIDTHS 1
#endif

// Only the first word and the fourteen words from +8 through +60 are used.
// Keep the unsigned addition before each clamp on wrap or near the raw limit.
struct TextureIDs {
    uint base;
    uint2 pair;
    uint4 a, b, c;
};
TextureIDs readIDs(uint at, uint bias) {
    TextureIDs t;
    const uint limit = 0x7fffffc0u - bias;
    t.base = descriptors.Load(min(at, limit) + bias);
#if LARP_PC_7BDE_DESCRIPTOR_LOADS
    [branch] if (at <= limit - 60u) {
        t.pair = descriptors.Load2(at + bias + 8u);
        t.a = descriptors.Load4(at + bias + 16u);
        t.b = descriptors.Load4(at + bias + 32u);
        t.c = descriptors.Load4(at + bias + 48u);
        return t;
    }
#endif
    [unroll] for (uint i = 0; i < 2; ++i)
        t.pair[i] = descriptors.Load(min(at + 8u + 4u * i, limit) + bias);
    [unroll] for (uint j = 0; j < 4; ++j) {
        t.a[j] = descriptors.Load(min(at + 16u + 4u * j, limit) + bias);
        t.b[j] = descriptors.Load(min(at + 32u + 4u * j, limit) + bias);
        t.c[j] = descriptors.Load(min(at + 48u + 4u * j, limit) + bias);
    }
    return t;
}

// Cube projections in the material program. Ties prefer Z, then Y, then X.
// The gradients choose their own dominant axes, independently of the lookup.
struct Face {
    float2 st;
    float major;
    uint side;
};
Face projectFace(float3 d) {
    bool z = abs(d.z) >= abs(d.x) && abs(d.z) >= abs(d.y);
    bool y = abs(d.y) >= abs(d.x);
    Face f;
    f.major = 2.0f * (z ? d.z : y ? d.y : d.x);
    f.st.x = z ? (d.z < 0 ? -d.x : d.x) : y ? d.x : (d.x < 0 ? d.z : -d.z);
    f.st.y = z ? -d.y : y ? (d.y < 0 ? -d.z : d.z) : -d.y;
    f.side = z ? (d.z < 0 ? 5 : 4) : y ? (d.y < 0 ? 3 : 2) : (d.x < 0 ? 1 : 0);
    return f;
}

struct Footprint {
    float3 direction;
    float extent;
};
Footprint footprint(float3 d, Face dx, Face dy) {
    Face f = projectFace(d);
    precise float m = abs(f.major) * 0.5f;
    precise float r = 1.0f / (m * m);
    precise float2 gx = (0.5f * (m * dx.st - f.st * (0.5f * dx.major))) * r;
    precise float2 gy = (0.5f * (m * dy.st - f.st * (0.5f * dy.major))) * r;
    // Preserve the intermediate biased coordinate and both rounding points.
    precise float2 uv = f.st * (1.0f / abs(f.major)) + 1.5f;
    precise float2 st = mad(uv, 2.0f, -3.0f);
    const uint face = f.side;
    Footprint p;
    p.direction.x = face == 5 ? -st.x : face >= 2 ? st.x : face == 1 ? -1 : 1;
    p.direction.y = face == 3 ? -1 : face == 2 ? 1 : -st.y;
    p.direction.z = face == 5 ? -1 : face == 4 ? 1 : face == 3 ? -st.y :
                    face == 2 ? st.y : face == 1 ? st.x : -st.x;
    p.extent = max(sqrt(mad(gx.x, gx.x, gx.y * gx.y)), sqrt(mad(gy.x, gy.x, gy.y * gy.y)));
    return p;
}

float cubeWidth(TextureCube<float4> tex) {
    uint width, height, levels;
    tex.GetDimensions(0, width, height, levels);
    return float(width);
}

struct ProbeColor { float3 a, b; };
ProbeColor readProbes(TextureCube<float4> a, TextureCube<float4> b, SamplerState s,
                      float2 widths, Footprint p, bool clampMip, float mip) {
#if !LARP_PC_7BDE_PROBE_WIDTHS
    widths = float2(cubeWidth(a), cubeWidth(b));
#endif
    precise float2 level = log2(p.extent * widths);
    if (clampMip) level = max(level, mip);
    ProbeColor color;
    color.a = a.SampleLevel(s, p.direction, level.x).rgb;
    color.b = b.SampleLevel(s, p.direction, level.y).rgb;
    return color;
}

float3 blendEdge(float3 a, float3 b, float weight) {
    precise float3 color = mad(mad(b + a, 0.5f, -a), weight, a);
    return color;
}

// Both probes use identical face selection, gradients, seam guards and weights.
// Keep the independent mip calculations even when both cubes use the same face.
// With pairing off, each call consumes one result and DXC drops the other.
ProbeColor filterProbes(TextureCube<float4> a, TextureCube<float4> b, SamplerState s,
                        float3 d, float3 axis, Face dx, Face dy, bool clampMip,
                        float mip, uint mode, uint count, float spacing) {
    float2 widths = 0;
#if LARP_PC_7BDE_PROBE_WIDTHS
    widths = float2(cubeWidth(a), cubeWidth(b));
#endif
    ProbeColor center = readProbes(a, b, s, widths, footprint(d, dx, dy), clampMip, mip);
    if (!clampMip || !(d.z == 1.0f || d.z == -1.0f)) return center;

    uint odd = count & 1u;
    uint even = odd ^ 1u;
    precise float cells = mad(float(odd) * 2.0f, floor(0.5f * float(asint(count))),
                              float(asint((count - 1u) & (0u - even))));
    precise float radius = (mad(0.5f, float(even), float(int(cells))) * spacing) * 0.5f;
    precise float lod = saturate(0.1f * mip);
    precise float border = mad(lod, -0.0900000334f, 0.99000001f);
    bool alongY = (mode & 0xfffffffdu) == 0u && abs(d.y) > border && abs(axis.y) < radius;
    bool alongX = (mode & 0xfffffffdu) == 1u && abs(d.x) > border && abs(axis.x) < radius;
    ProbeColor first = center, second = center;
    precise float weight = 0;
    [branch] if (alongX || alongY) {
        float v = alongY ? d.y : d.x;
        precise float fold = mad(abs(v) - border, -2.0f, abs(v));
        precise float other = (v < 0 ? -1.0f : 1.0f) * fold;
        float3 p = alongY ? float3(d.x, other, d.z) : float3(other, d.y, d.z);
        float3 q = alongY ? float3(d.x, -other, d.z) : float3(-other, d.y, d.z);
        first = readProbes(a, b, s, widths, footprint(p, dx, dy), true, mip);
        second = readProbes(a, b, s, widths, footprint(q, dx, dy), true, mip);
        precise float inner = mad(lod, -0.180000067f, 0.980000019f);
        precise float inv = 1.0f / (border - inner);
        if (isinf(inv)) inv = abs(inv);
        weight = saturate(mad(-inv, fold - inner, 1.0f));
    }
    ProbeColor result;
    result.a = blendEdge(first.a, second.a, weight);
    result.b = blendEdge(first.b, second.b, weight);
    return result;
}
Targets main(Varyings input) {
    // USER_ZERO keeps the promoted rows dynamically indexed. The mask
    // precedes USER_ZERO in the quad variant.
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint2 pixel = uint2(input.pos.xy);
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    if (((root[4 + zero].y >> lane) & 1u) == 0u) discard;
    uint shifts = root[4 + zero].w;
#else
    uint zero = root[4].y;
    uint shifts = root[4 + zero].z;
#endif
    TextureIDs ids = readIDs(root[3 + zero].z, (shifts >> 28) & 12u);
    uint4 v99 = material[(5u + zero)];
    uint v108 = instance.Load<uint>((20u + ((shifts >> 4u) & 12u)));
    uint v118 = tables.Load<uint>((((root[2 + zero].x >> 5u) << 2u) + 356u));
    bool v120 = asint(v118) < asint(0u);
    uint v124 = min(select(v120, 0x9423fu, (v118 & 0xfffffffu)), 0xf423fu);
    ByteAddressBuffer v126 = ResourceDescriptorHeap[v124];
    uint v129 = select(v120, (v118 << 4u), ((v118 >> 26u) & 12u));
    uint v132 = min(((v108 * 48u) | 12u), (0x7fffffc0u - v129)) + v129;
    uint v133 = v126.Load<uint>(v132);
    uint4 v137 = material[(9u + zero)];
    bool v139 = v99.y == 0x3f800000u;
    precise float v144 = asfloat(v99.z) * select(v139, input.uv0.x, input.uv0.z);
    precise float v151 = (-asfloat(v99.w)) * (1.0f - select(v139, input.uv0.y, input.uv0.w));
    uint v152 = (v133 >> 16u) << 5u;
    bool v153 = v137.y != 0x3f800000u;
    uint v176;
    if (v153) {
        uint4 v173 = material[(8u + zero)];
        v176 = v173.z;
    } else {
        uint4 v158 = material[(8u + zero)];
        uint v163 = masks.Load<uint>((v152 + ((shifts >> 26u) & 12u)));
        precise float v167 = 0.003921569f * float((v163 >> 24u));
        uint v170 = select((1.0f > v167), asuint(v167), v158.z);
        v176 = v170;
    }

    // Base UV selection and layer weights.
    uint4 v178 = material[(7u + zero)];
    precise float4 v180 = asfloat(material[(16u + zero)]);
    precise float v188 = v151 + 1.0f;
    bool v189 = v178.z == 0x3f800000u;
    SamplerState sampler67 = SamplerDescriptorHeap[67u];
    SamplerState sampler75 = SamplerDescriptorHeap[75u];
    bool v193 = abs(v180.x) > 0.0f;
    uint v195 = min((ids.c.w & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v197 = ResourceDescriptorHeap[v195];
    precise float4 v200 = v197.Sample(sampler67, float2(select(v189, input.uv0.x, input.uv0.z), select(v189, input.uv0.y, input.uv0.w)));
    precise float4 v206 = asfloat(material[(7u + zero)]);
    precise float4 v209 = asfloat(material[(8u + zero)]);
    precise float v213 = asfloat(v137.x);
    precise float v216 = 1.0f / max(0.001f, (v213 * v213));
    uint v222 = masks.Load<uint>((v152 + ((shifts >> 26u) & 12u)));
    precise float v226 = mad(v209.w, v200.w, mad(v209.x, v200.x, (v209.y * v200.y)));
    precise float v228 = mad(asfloat(v176), v200.z, v226);
    precise float v233 = mad(select((abs(v206.w) > 0.0f), (1.0f - v228), v228), input.color1.x, input.color1.x);
    precise float v234 = saturate(v233);
    precise float v236 = float((v222 >> 24u));
    precise float v247 = v234 * (1.0f / max(0.01f, mad((1.0f - v216), v234, v216)));
    precise float v249 = select((1.0f > mad(0.003921569f, v236, asfloat(v137.y))), (0.003921569f * v236), min(asfloat(v137.z), (0.011764707f * v236)));
    precise float v252 = saturate(mad(saturate(v247), v249, asfloat(v137.w)));
    precise float v263;
    if (v193) {
        v263 = v252;
    } else {
        uint v255 = min((ids.a.y & 0x7ffffffu), 0x9423eu);
        Texture2D<float4> v257 = ResourceDescriptorHeap[v255];
        precise float4 v258 = v257.Sample(sampler75, float2(v144, v188));
        precise float v260 = v258.w * v252;
        v263 = v260;
    }

    // Sample the four material maps.
    uint4 v265 = material[(1u + zero)];
    precise float4 v268 = asfloat(material[(14u + zero)]);
    uint4 v270 = material[(0u + zero)];
    bool v271 = v265.w == 0x3f800000u;
    precise float v276 = select(v271, input.uv0.x, input.uv0.z);
    precise float v277 = select(v271, input.uv0.y, input.uv0.w);
    precise float v279 = asfloat(v270.w);
    bool v280 = v279 == 0.0f;
    uint v282 = min((ids.b.y & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v284 = ResourceDescriptorHeap[v282];
    precise float4 v285 = v284.Sample(sampler67, float2(v276, v277));
    precise float4 v291 = asfloat(material[(3u + zero)]);
    uint v294 = min((ids.base & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v296 = ResourceDescriptorHeap[v294];
    precise float4 v297 = v296.Sample(sampler75, float2(v276, v277));
    uint v303 = min((ids.b.x & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v305 = ResourceDescriptorHeap[v303];
    precise float4 v306 = v305.Sample(sampler75, float2(v276, v277));
    uint v310 = min((ids.c.y & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v312 = ResourceDescriptorHeap[v310];
    precise float4 v313 = v312.Sample(sampler67, float2(v276, v277));
    // The overlay and the light's mask start with the material's samples.
    precise float4 v3963 = asfloat(material[(12u + zero)]);
    precise float4 v3967 = asfloat(material[(13u + zero)]);
    precise float v3973 = v3967.y + mad((-v3963.w), (1.0f - input.uv0.w), 1.0f);
    uint v3975 = min((ids.c.x & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v3977 = ResourceDescriptorHeap[v3975];
    precise float4 v3978 = v3977.Sample(sampler75, float2(v276, v277));
    uint v3985 = min((ids.b.z & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v3987 = ResourceDescriptorHeap[v3985];
    precise float4 v3988 = v3987.Sample(sampler75, float2(mad(v3963.z, input.uv0.z, v3967.x), v3973));

    precise float v316 = 1.0f - v285.w;
    precise float v319 = saturate((v316 - v268.w)) + v291.z;
    uint v354;
    if (v280) {
        v354 = v270.z;
    } else {
        precise float v321 = asfloat(v270.z);
        precise float v322 = 1.0f - v321;
        precise float2 v326 = weather.Load<float2>((988u + ((shifts & 3u) << 2u)));
        precise float v331 = v313.y - v326.x;
        bool v334 = v331 == 0.0f;
        precise float v336 = saturate(select(v334, 0.0f, (v331 * (1.0f / (-v326.x)))));
        precise float v339 = saturate(select(v334, 0.0f, (v331 * (1.0f / v326.y))));
        precise float v348 = max(((v336 * v336) * mad(-2.0f, v336, 3.0f)), ((v339 * v339) * mad(v339, -2.0f, 3.0f)));
        uint v351 = asuint(mad((-v348), (v279 * v322), mad(v279, v322, v321)));
        v354 = v351;
    }
    precise float4 v356 = asfloat(material[(3u + zero)]);
    precise float v366 = input.color2.x - input.color0.x;
    precise float v369 = input.color2.y - input.color0.y;
    precise float v371 = asfloat(v265.z) * mad((-v268.w), v316, 1.0f);
    precise float v374 = input.color2.z - input.color0.z;
    uint4 v376 = material[(33u + zero)];
    precise float v378 = select((0.1f > (v356.w + -1.0f)), 0.0f, 1.0f);
    precise float v379 = mad(v378, v366, input.color0.x);
    precise float v380 = mad(v378, v369, input.color0.y);
    precise float v381 = mad(v378, v374, input.color0.z);
    precise float v390 = mad(asfloat(v265.x), (1.0f - v297.w), v313.y);
    precise float v391 = mad(v371, mad(v297.y, v380, (-v297.y)), v297.y);
    precise float v392 = mad(v371, mad(v297.x, v379, (-v297.x)), v297.x);
    precise float v393 = mad(v371, mad(v297.z, v381, (-v297.z)), v297.z);
    bool v394 = v376.w == 0u;
    precise float v415;
    precise float v416;
    if (v394) {
        v415 = v277;
        v416 = v276;
    } else {
        precise float4 v397 = asfloat(material[(33u + zero)]);
        precise float v402 = mad(0.0027777776f, v397.w, (-trunc((0.0027777776f * v397.w))));
        precise float v405 = (v402 - round(v402)) * 6.2831855f;
        precise float v406 = sin(v405);
        precise float v407 = cos(v405);
        precise float v410 = mad(v407, v277, (v406 * v276));
        precise float v412 = mad(v407, v276, (-(v406 * v277)));
        v415 = v410;
        v416 = v412;
    }

    // Detail normals and two-tap noise.
    precise float4 v420 = asfloat(material[(32u + zero)]);
    SamplerState sampler66 = SamplerDescriptorHeap[66u];
    precise float v426 = 16.0f * v285.y;
    bool v429 = (24.0f == v420.w) & (24.0f == v420.z);
    precise float v570;
    precise float v571;
    precise float v572;
    if (v429) {
        v570 = 0.0f;
        v571 = 0.0f;
        v572 = 0.5f;
    } else {
        uint4 v433 = material[(33u + zero)];
        precise float v436 = asfloat(v433.x);
        bool v440 = asfloat(v433.y) >= 0.0f;
        precise float v442 = mad(select((v436 < 0.0f), 0.0f, 1.0f), (v436 - v285.x), v285.x);
        uint v462;
        if (v440) {
            v462 = v433.y;
        } else {
            uint v445 = uint(v426) << 1u;
            uint4 v447 = material[(36u + zero)];
            uint v456 = (((v447.y >> v445) & 3u) << 2u) | ((v447.x >> v445) & 3u);
            uint v459 = asuint(float((v456 | (((v447.z >> v445) & 3u) << 4u))));
            v462 = v459;
        }
        precise float4 v466 = asfloat(material[(33u + zero)]);
        precise float v470 = (v420.w * input.uv9) * v415;
        precise float v471 = (v420.z * input.uv9) * v416;
        precise float v472 = round(trunc(asfloat(v462)));
        bool v473 = v466.z == 0.0f;
        precise float v558;
        precise float v559;
        precise float v560;
        if (v473) {
            uint v550 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
            Texture2DArray<float4> v552 = ResourceDescriptorHeap[v550];
            precise float4 v553 = v552.Sample(sampler75, float3(v471, v470, v472));
            v558 = v553.x;
            v559 = v553.y;
            v560 = v553.z;
        } else {
            uint v475 = asuint(v470);
            uint v476 = asuint(v471);
            uint v479 = QuadReadLaneAt(v476, 2u);
            uint v480 = QuadReadLaneAt(v475, 1u);
            precise float4 v481 = noise.SampleLevel(sampler66, float3((0.02f * v471), (0.02f * v470), 0.0f), 0.0f);
            uint v483 = QuadReadLaneAt(v476, 0u);
            uint v484 = QuadReadLaneAt(v476, 1u);
            precise float v486 = asfloat(v483);
            precise float v487 = asfloat(v479) - v486;
            precise float v489 = asfloat(v484) - v486;
            uint v490 = QuadReadLaneAt(v475, 0u);
            uint v491 = QuadReadLaneAt(v475, 2u);
            precise float v493 = asfloat(v490);
            precise float v494 = asfloat(v480) - v493;
            precise float v496 = asfloat(v491) - v493;
            precise float v497 = 8.0f * v481.x;
            precise float v498 = frac(v497);
            precise float v501 = floor(v497);
            precise float v503 = 1.0f + v501;
            precise float v506 = mad(0.4774648f, v501, (-trunc((0.4774648f * v501))));
            precise float v511 = sin(((v506 - round(v506)) * 6.2831855f));
            precise float v514 = mad(0.4774648f, v503, (-trunc((0.4774648f * v503))));
            precise float v518 = sin(((v514 - round(v514)) * 6.2831855f));
            uint v522 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
            Texture2DArray<float4> v524 = ResourceDescriptorHeap[v522];
            precise float4 v525 = v524.SampleGrad(sampler75, float3((v511 + v471), (v511 + v470), v472), float2(v489, v494), float2(v487, v496));
            precise float4 v531 = v524.SampleGrad(sampler75, float3((v518 + v471), (v518 + v470), v472), float2(v489, v494), float2(v487, v496));
            precise float v541 = ((((v525.x + v525.z) + v525.y) - v531.z) - v531.x) - v531.y;
            precise float v542 = mad(-0.1f, v541, select((v498 >= 1.0f), 0.99999994f, v498));
            precise float v543 = saturate(v542);
            precise float v545 = mad((v531.x - v525.x), v543, v525.x);
            precise float v546 = mad((v531.y - v525.y), v543, v525.y);
            precise float v547 = mad((v531.z - v525.z), v543, v525.z);
            v558 = v545;
            v559 = v546;
            v560 = v547;
        }
        precise float v563 = v420.y * v442;
        precise float v565 = mad((-0.5f + v560), v442, 0.5f);
        precise float v566 = v563 * mad(v558, 2.0f, -1.0f);
        precise float v567 = v563 * mad(v559, 2.0f, -1.0f);
        v570 = v566;
        v571 = v567;
        v572 = v565;
    }

    // Apply the secondary layer.
    precise float v576 = v285.z + v285.z;
    precise float v585 = -v285.z;
    precise float v587 = mad(v306.y, 2.0f, -1.0f);
    precise float v588 = mad((1.0f - v285.z), -2.0f, -0.0f);
    precise float v590 = mad(v306.x, 2.0f, -1.0f);
    precise float v591 = -0.5f + v306.y;
    precise float v592 = -0.5f + v306.x;
    precise float v593 = select((0.5f > v285.z), 0.0f, 1.0f);
    precise float v594 = mad(mad(v588, (1.0f - v572), mad((-v576), v572, 1.0f)), v593, mad(v576, v572, v585));
    precise float4 v599 = asfloat(material[(4u + zero)]);
    bool v603 = v599.y == 0.0f;
    precise float4 v606 = asfloat(material[(34u + zero)]);
    precise float v611 = asfloat(v265.y);
    bool v614 = (v611 < 1.0f) | (v611 > 1.0f);
    precise float v616 = mad(input.uv3.x, input.uv3.x, (input.uv3.y * input.uv3.y));
    precise float v619 = max(mad(input.uv3.z, input.uv3.z, v616), 1.1754944e-38f);
    precise float v620 = rsqrt(v619);
    precise float v621 = mad(v606.y, saturate(((v572 * -2.0f) + 1.0f)), saturate(v390));
    precise float v622 = mad((0.5f * saturate(mad(v572, 2.0f, -1.0f))), v606.z, v621);
    precise float v623 = saturate(v622);
    precise float v624 = input.uv3.y * v620;
    precise float v625 = input.uv3.x * v620;
    precise float v626 = input.uv3.z * v620;
    precise float v633 = 2.0f + mad(v590, (-v570), (-(v587 * v571)));
    precise float v634 = mad(v591, v633, v571);
    precise float v635 = mad(v592, v633, v570);
    precise float v641 = max(0.0001f, mad((-v635), v635, mad((-v634), v634, 1.0f)));
    precise float v643 = sqrt(v641);
    precise float v644 = select(v614, (v611 * v634), v634);
    precise float v647 = select(v271, input.uv6.y, input.uv8.y);
    precise float v651 = select(v271, input.uv6.x, input.uv8.x);
    precise float v655 = select(v271, input.uv6.z, input.uv8.z);
    precise float v657 = select(v614, (v611 * v635), v635);
    precise float v660 = select(v271, input.uv5.y, input.uv7.y);
    precise float v664 = select(v271, input.uv5.x, input.uv7.x);
    precise float v668 = select(v271, input.uv5.z, input.uv7.z);
    precise float v671 = mad(v643, input.uv4.y, mad(v657, v660, (v644 * v647)));
    precise float v673 = mad(v643, input.uv4.x, mad(v657, v664, (v644 * v651)));
    precise float v675 = mad(v643, input.uv4.z, mad(v657, v668, (v644 * v655)));
    precise float v679 = max(mad(v675, v675, mad(v673, v673, (v671 * v671))), 1.1754944e-38f);
    precise float v680 = rsqrt(v679);
    precise float v681 = v671 * v680;
    precise float v682 = v673 * v680;
    precise float v687 = v675 * v680;
    precise float v689 = mad((-v687), v626, mad(v682, (-v625), (-(v681 * v624))));
    precise float v691 = saturate((1.0f - v689));
    precise float v692 = v691 * v691;
    precise float v693 = v692 * v692;
    precise float v696 = mad((v693 * v693), (v692 * mad(v623, (v356.y + 1.0f), (-v623))), v623);
    uint v698 = min((ids.a.y & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v700 = ResourceDescriptorHeap[v698];
    precise float4 v701 = v700.SampleLevel(sampler75, float2(v144, v188), 0.0f);
    precise float4 v703 = v700.Sample(sampler75, float2(v144, v188));
    uint v709 = min((ids.c.z & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v711 = ResourceDescriptorHeap[v709];
    precise float4 v712 = v711.Sample(sampler75, float2(v144, v188));
    uint v716 = min((ids.pair.x & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v718 = ResourceDescriptorHeap[v716];
    precise float4 v719 = v718.Sample(sampler67, float2(v144, v188));
    uint v723 = min((ids.a.z & 0x7ffffffu), 0x9423eu);
    Texture2D<float4> v725 = ResourceDescriptorHeap[v723];
    precise float4 v726 = v725.Sample(sampler67, float2(v144, v188));
    precise float v731 = 1.0f - v726.w;
    precise float v734 = mad((-v268.w), v731, 1.0f);
    precise float v735 = saturate((v731 - v268.w)) + v206.x;
    uint v773;
    if (v603) {
        uint4 v770 = material[(4u + zero)];
        v773 = v770.x;
    } else {
        precise float2 v741 = weather.Load<float2>((988u + ((shifts & 3u) << 2u)));
        precise float v744 = 1.0f - v599.x;
        precise float v747 = v719.y - v741.x;
        bool v750 = v747 == 0.0f;
        precise float v752 = saturate(select(v750, 0.0f, (v747 * (1.0f / (-v741.x)))));
        precise float v755 = saturate(select(v750, 0.0f, (v747 * (1.0f / v741.y))));
        precise float v764 = max(((v752 * v752) * mad(-2.0f, v752, 3.0f)), ((v755 * v755) * mad(v755, -2.0f, 3.0f)));
        precise float v766 = mad((-v764), (v599.y * v744), mad(v599.y, v744, v599.x));
        uint v767 = asuint(v766);
        v773 = v767;
    }
    precise float v780 = 1.0f - v703.w;
    precise float v782 = asfloat(v99.x) * v734;
    precise float v783 = select((0.1f > (asfloat(v178.y) + -1.0f)), 0.0f, 1.0f);
    precise float v788 = mad(v703.x, mad(v783, v366, input.color0.x), (-v703.x));
    precise float v790 = mad(v703.y, mad(v783, v369, input.color0.y), (-v703.y));
    precise float v792 = mad(v703.z, mad(v783, v374, input.color0.z), (-v703.z));
    uint4 v794 = material[(38u + zero)];
    precise float v796 = mad(v782, v788, v703.x);
    precise float v797 = mad(v782, v790, v703.y);
    precise float v798 = mad(v599.z, v780, v719.y);
    precise float v799 = mad(v782, v792, v703.z);
    bool v800 = v794.w == 0u;
    precise float v821;
    precise float v822;
    if (v800) {
        v821 = v144;
        v822 = v188;
    } else {
        precise float4 v803 = asfloat(material[(38u + zero)]);
        precise float v808 = mad(0.0027777776f, v803.w, (-trunc((0.0027777776f * v803.w))));
        precise float v811 = (v808 - round(v808)) * 6.2831855f;
        precise float v812 = sin(v811);
        precise float v813 = cos(v811);
        precise float v816 = mad(v813, v188, (v812 * v144));
        precise float v818 = mad(v813, v144, (-(v812 * v188)));
        v821 = v818;
        v822 = v816;
    }
    precise float4 v824 = asfloat(material[(37u + zero)]);
    bool v829 = (24.0f == v824.w) & (24.0f == v824.z);
    precise float v969;
    precise float v970;
    precise float v971;
    if (v829) {
        v969 = 0.5f;
        v970 = 0.0f;
        v971 = 0.0f;
    } else {
        precise float v833 = asfloat(v794.x);
        bool v837 = asfloat(v794.y) >= 0.0f;
        precise float v839 = mad(select((v833 < 0.0f), 0.0f, 1.0f), (v833 - v726.x), v726.x);
        uint v860;
        if (v837) {
            v860 = v794.y;
        } else {
            uint v843 = uint((16.0f * v726.y)) << 1u;
            uint4 v845 = material[(41u + zero)];
            uint v854 = (((v845.y >> v843) & 3u) << 2u) | ((v845.x >> v843) & 3u);
            uint v857 = asuint(float((v854 | (((v845.z >> v843) & 3u) << 4u))));
            v860 = v857;
        }
        precise float4 v864 = asfloat(material[(38u + zero)]);
        precise float v868 = (v824.z * input.uv9) * v821;
        precise float v869 = (v824.w * input.uv9) * v822;
        precise float v870 = round(trunc(asfloat(v860)));
        bool v871 = v864.z == 0.0f;
        precise float v956;
        precise float v957;
        precise float v958;
        if (v871) {
            uint v948 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
            Texture2DArray<float4> v950 = ResourceDescriptorHeap[v948];
            precise float4 v951 = v950.Sample(sampler75, float3(v868, v869, v870));
            v956 = v951.x;
            v957 = v951.y;
            v958 = v951.z;
        } else {
            uint v873 = asuint(v868);
            uint v874 = asuint(v869);
            uint v877 = QuadReadLaneAt(v873, 2u);
            uint v878 = QuadReadLaneAt(v874, 1u);
            precise float4 v879 = noise.SampleLevel(sampler66, float3((0.02f * v868), (0.02f * v869), 0.0f), 0.0f);
            uint v881 = QuadReadLaneAt(v873, 0u);
            uint v882 = QuadReadLaneAt(v873, 1u);
            precise float v884 = asfloat(v881);
            precise float v885 = asfloat(v877) - v884;
            precise float v887 = asfloat(v882) - v884;
            uint v888 = QuadReadLaneAt(v874, 0u);
            uint v889 = QuadReadLaneAt(v874, 2u);
            precise float v891 = asfloat(v888);
            precise float v892 = asfloat(v878) - v891;
            precise float v894 = asfloat(v889) - v891;
            precise float v895 = 8.0f * v879.x;
            precise float v896 = frac(v895);
            precise float v899 = floor(v895);
            precise float v901 = 1.0f + v899;
            precise float v904 = mad(0.4774648f, v899, (-trunc((0.4774648f * v899))));
            precise float v909 = sin(((v904 - round(v904)) * 6.2831855f));
            precise float v912 = mad(0.4774648f, v901, (-trunc((0.4774648f * v901))));
            precise float v916 = sin(((v912 - round(v912)) * 6.2831855f));
            uint v920 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
            Texture2DArray<float4> v922 = ResourceDescriptorHeap[v920];
            precise float4 v923 = v922.SampleGrad(sampler75, float3((v909 + v868), (v909 + v869), v870), float2(v887, v892), float2(v885, v894));
            precise float4 v929 = v922.SampleGrad(sampler75, float3((v916 + v868), (v916 + v869), v870), float2(v887, v892), float2(v885, v894));
            precise float v939 = ((((v923.x + v923.z) + v923.y) - v929.z) - v929.x) - v929.y;
            precise float v941 = mad(-0.1f, v939, select((v896 >= 1.0f), 0.99999994f, v896));
            precise float v942 = saturate(v941);
            precise float v943 = mad((v929.x - v923.x), v942, v923.x);
            precise float v944 = mad((v929.y - v923.y), v942, v923.y);
            precise float v945 = mad((v929.z - v923.z), v942, v923.z);
            v956 = v943;
            v957 = v944;
            v958 = v945;
        }
        precise float v961 = v824.y * v839;
        precise float v964 = v961 * mad(v956, 2.0f, -1.0f);
        precise float v965 = mad((-0.5f + v958), v839, 0.5f);
        precise float v966 = v961 * mad(v957, 2.0f, -1.0f);
        v969 = v965;
        v970 = v966;
        v971 = v964;
    }

    // View-space shading and material flags.
    precise float4 v974 = asfloat(material[(6u + zero)]);
    precise float v987 = mad(mad(v712.x, 2.0f, -1.0f), (-v971), (-(mad(v712.y, 2.0f, -1.0f) * v970)));
    precise float v989 = 2.0f + v987;
    precise float v990 = mad((-0.5f + v712.y), v989, v970);
    precise float v991 = mad((-0.5f + v712.x), v989, v971);
    bool v994 = (v599.w < 1.0f) | (v599.w > 1.0f);
    uint v995 = shifts & 12u;
    precise float3 v997 = frame.Load<float3>((40u + v995));
    precise float4 v1006 = asfloat(material[(39u + zero)]);
    precise float4 v1012 = frame.Load<float4>((68u + v995));
    precise float3 v1018 = frame.Load<float3>((16u + v995));
    precise float v1022 = max(0.0001f, mad((-v991), v991, mad((-v990), v990, 1.0f)));
    precise float v1023 = select(v994, (v599.w * v990), v990);
    precise float3 v1027 = frame.Load<float3>((28u + v995));
    precise float v1033 = sqrt(v1022);
    precise float v1034 = select(v994, (v599.w * v991), v991);
    precise float v1036 = mad(v1034, select(v139, input.uv5.y, input.uv7.y), (v1023 * select(v139, input.uv6.y, input.uv8.y)));
    precise float v1043 = mad(v1034, select(v139, input.uv5.x, input.uv7.x), (v1023 * select(v139, input.uv6.x, input.uv8.x)));
    precise float v1045 = mad(v1034, select(v139, input.uv5.z, input.uv7.z), (v1023 * select(v139, input.uv6.z, input.uv8.z)));
    uint4 v1047 = material[(24u + zero)];
    precise float v1049 = mad(v1033, input.uv4.y, v1036);
    precise float4 v1051 = asfloat(material[(40u + zero)]);
    precise float v1053 = mad(v1033, input.uv4.x, v1043);
    precise float v1054 = mad(v1033, input.uv4.z, v1045);
    precise float v1063 = asfloat(v1047.w);
    bool v1066 = (v1063 < 1.0f) | (v1063 > 1.0f);
    precise float v1067 = max(mad(v1054, v1054, mad(v1053, v1053, (v1049 * v1049))), 1.1754944e-38f);
    precise float v1068 = rsqrt(v1067);
    precise float v1069 = v1049 * v1068;
    precise float v1070 = v1053 * v1068;
    precise float v1071 = v1054 * v1068;
    precise float v1074 = v726.z + v726.z;
    precise float v1077 = mad(v1006.y, saturate(mad(v969, -2.0f, 1.0f)), saturate(v798));
    precise float v1083 = mad((0.5f * saturate(mad(v969, 2.0f, -1.0f))), v1006.z, v1077);
    precise float v1084 = saturate(v1083);
    precise float v1086 = mad(mad((1.0f - v726.z), -2.0f, -0.0f), (1.0f - v969), mad((-v1074), v969, 1.0f));
    precise float v1088 = mad((-v626), v1071, mad((-v625), v1070, ((-v624) * v1069)));
    precise float v1089 = mad((input.pos.y + input.pos.y), v1012.w, -1.0f);
    precise float v1095 = saturate((1.0f - v1088));
    precise float v1096 = v1095 * v1095;
    precise float v1098 = mad(v1086, select((0.5f > v726.z), 0.0f, 1.0f), mad(v1074, v969, (-v726.z)));
    precise float v1099 = mad((input.pos.x + input.pos.x), v1012.z, -1.0f);
    precise float v1105 = v1096 * v1096;
    precise float v1115 = v974.y * mad(v1051.w, v1098, (-0.49411765f + v726.z));
    precise float v1116 = v997.z + mad(v1099, v997.x, (-(v997.y * v1089)));
    precise float v1117 = v1027.z + mad(v1099, v1027.x, (-(v1027.y * v1089)));
    precise float v1118 = v1018.z + mad(v1099, v1018.x, (-(v1018.y * v1089)));
    precise float v1119 = mad((v1105 * v1105), (v1096 * mad(v1084, (v974.w + 1.0f), (-v1084))), v1084);
    precise float v1184;
    precise float v1185;
    precise float v1186;
    precise float v1187;
    precise float v1188;
    precise float v1189;
    if (v1066) {
        v1184 = input.uv3.z;
        v1185 = input.uv3.x;
        v1186 = input.uv3.y;
        v1187 = v1116;
        v1188 = v1117;
        v1189 = v1118;
    } else {
        precise float v1122 = input.uv3.x + input.uv3.x;
        precise float v1123 = input.uv3.y + input.uv3.y;
        precise float v1125 = mad(v626, v1071, mad(v625, v1070, (v624 * v1069)));
        precise float4 v1129 = asfloat(material[(23u + zero)]);
        precise float v1131 = 1.0f / v1129.w;
        precise float v1135 = mad((-(v1131 * v1131)), mad((-v1125), v1125, 1.0f), 1.0f);
        bool v1137 = 0.0f <= v1135;
        precise float v1138 = mad(v1125, v1131, sqrt(v1135));
        precise float v1148 = select(v1137, mad(v1131, v624, (-(v1138 * v1069))), 0.0f);
        precise float v1149 = select(v1137, mad(v1131, v625, (-(v1138 * v1070))), 0.0f);
        precise float v1150 = select(v1137, mad(v1131, v626, (-(v1138 * v1071))), 0.0f);
        precise float v1153 = mad(v1150, input.uv4.z, mad(v1149, input.uv4.x, (v1148 * input.uv4.y)));
        precise float v1157 = mad((-(v1129.w * v1129.w)), mad((-v1153), v1153, 1.0f), 1.0f);
        bool v1159 = 0.0f <= v1157;
        precise float v1160 = mad(v1129.w, v1153, sqrt(v1157));
        precise float v1164 = select(v1159, mad(v1149, v1129.w, (-(v1160 * input.uv4.x))), 0.0f);
        precise float v1171 = select(v1159, mad(v1148, v1129.w, (-(v1160 * input.uv4.y))), 0.0f);
        precise float v1172 = select(v1159, mad(v1150, v1129.w, (-(v1160 * input.uv4.z))), 0.0f);
        precise float v1176 = abs(mad(v1172, v1172, mad(v1164, v1164, (v1171 * v1171))));
        bool v1177 = v1176 > 0.0f;
        precise float v1178 = input.uv3.z + input.uv3.z;
        precise float v1179 = select(v1177, v1164, v1149);
        precise float v1180 = select(v1177, v1171, v1148);
        precise float v1181 = select(v1177, v1172, v1150);
        v1184 = v1178;
        v1185 = v1122;
        v1186 = v1123;
        v1187 = v1181;
        v1188 = v1180;
        v1189 = v1179;
    }

    // Layer coordinates and projection basis.
    precise float v1193 = 20.0f * input.color3.w;
    precise float4 v1199 = asfloat(material[(22u + zero)]);
    precise float v1203 = select((0.025f > ((-0.05f * trunc(v1193)) + input.color3.w)), floor(v1193), ceil(v1193));
    precise float v1204 = round(v1199.w);
    bool v1207 = (1.0f < v1204) | (1.0f > v1204);
    uint v1217;
    if (v1207) {
        uint4 v1214 = material[(21u + zero)];
        v1217 = v1214.y;
    } else {
        uint v1211 = asuint((1.0f - input.uv2.y));
        v1217 = v1211;
    }
    bool v1218 = 1.0f == v1204;
    uint v1221 = asuint((5.0f * input.color3.y));
    precise float v1247;
    uint v1248;
    uint v1249;
    precise float v1250;
    if (v1218) {
        uint v1240 = asuint(asint(asuint(int(round((255.0f * input.color3.x))))) >> 2u);
        precise float v1242 = float(asint((1u + v1240)));
        precise float v1243 = 1.0f - input.uv2.y;
        uint v1244 = asuint(v1243);
        precise float v1245 = v1243 * input.uv2.x;
        v1247 = v1242;
        v1248 = v1244;
        v1249 = v1221;
        v1250 = v1245;
    } else {
        uint4 v1226 = material[(21u + zero)];
        precise float v1230 = 1.0f + round((31.875f * input.color3.x));
        precise float v1235 = asfloat(v1226.z) * asfloat(v1226.y);
        v1247 = v1230;
        v1248 = v1226.y;
        v1249 = v1226.x;
        v1250 = v1235;
    }
    precise float4 v1252 = asfloat(view[(12u + zero)]);
    uint v1256 = asuint(int(v1203));
    precise float v1257 = v1184 - v1252.z;
    precise float v1258 = v1186 - v1252.y;
    precise float v1259 = v1185 - v1252.x;
    precise float v1260 = asfloat(v1249);
    precise float v1264 = float(asint(v1256));
    precise float v1265 = float(asint(asuint(int(v1247))));
    precise float v1266 = (v1260 * asfloat(v1217)) * v1265;
    precise float v1267 = asfloat(v1248);
    precise float4 v1269 = asfloat(material[(20u + zero)]);
    precise float v1284 = round(v1269.w);
    precise float v1285 = v1284 * v1250;
    precise float v1287 = -input.uv23.x;
    precise float v1288 = v1285 * v1287;
    precise float v1291 = -input.uv23.y;
    precise float v1292 = v1285 * v1291;
    precise float v1295 = -input.uv23.z;
    precise float v1296 = v1285 * v1295;
    precise float v1298 = v1267 * (-0.5f + input.uv1.y);
    precise float v1300 = v1298 * input.uv23.x;
    precise float v1301 = v1298 * input.uv23.y;
    precise float v1302 = v1298 * input.uv23.z;
    precise float v1303 = (v1264 * (0.5f - input.uv1.x)) * v1267;
    precise float v1307 = v1267 * v1260;
    precise float v1308 = v1307 * 0.5f;
    precise float v1319 = mad((-(v1308 * input.uv4.x)), v1265, ((v1259 - v1300) + (v1303 * input.uv22.x)));
    precise float v1321 = mad((-(v1308 * input.uv4.y)), v1265, ((v1258 - v1301) + (v1303 * input.uv22.y)));
    precise float v1323 = mad((-(v1308 * input.uv4.z)), v1265, ((v1257 - v1302) + (v1303 * input.uv22.z)));
    uint4 v1325 = material[(21u + zero)];
    precise float v1330 = 1.0f - input.uv2.y;
    uint v1331 = asuint(v1330);
    precise float v1334 = max(mad(v1187, v1187, mad(v1189, v1189, (v1188 * v1188))), 1.1754944e-38f);
    precise float v1335 = rsqrt(v1334);
    precise float v1346 = -(asfloat(v1325.w) * v1307);
    precise float v1347 = mad(v1346, input.uv4.x, mad(v1303, input.uv22.x, (-v1300)));
    precise float v1348 = mad(v1346, input.uv4.y, mad(v1303, input.uv22.y, (-v1301)));
    precise float v1349 = mad(v1346, input.uv4.z, mad(v1303, input.uv22.z, (-v1302)));
    precise float v1350 = v1335 * v1189;
    precise float v1351 = v1335 * v1188;
    precise float v1352 = v1335 * v1187;
    precise float v1353 = v1258 + v1348;
    precise float v1354 = v1257 + v1349;
    precise float v1355 = v1259 + v1347;
    precise float v1356 = asfloat(select(v1218, v1221, v1325.x));
    precise float v1357 = asfloat(select(v1218, v1331, v1325.y));
    precise float v1361 = v1330 * input.uv2.x;
    precise float v1363 = 1.0f / (v1357 * v1264);
    precise float v1364 = 1.0f / ((v1356 * v1357) * v1265);
    precise float v1369 = select((input.uv22.x == 0.0f), 0.0f, (input.uv22.x * v1363));
    precise float v1371 = select((input.uv22.y == 0.0f), 0.0f, (input.uv22.y * v1363));
    precise float v1373 = select((input.uv22.z == 0.0f), 0.0f, (input.uv22.z * v1363));
    precise float v1375 = (-v1319) - v1252.x;
    precise float v1377 = select((input.uv4.x == 0.0f), 0.0f, (v1364 * input.uv4.x));
    precise float v1379 = select((input.uv4.z == 0.0f), 0.0f, (v1364 * input.uv4.z));
    precise float v1381 = select((input.uv4.y == 0.0f), 0.0f, (v1364 * input.uv4.y));
    precise float v1382 = select(v1218, v1361, (asfloat(v1325.y) * asfloat(v1325.z)));
    precise float v1385 = (-v1323) - v1252.z;
    precise float v1388 = 1.0f / (v1284 * v1382);
    precise float v1391 = mad(v1377, v1350, mad(v1381, v1351, (v1379 * v1352)));
    precise float v1393 = select((v1287 == 0.0f), 0.0f, (v1388 * v1287));
    precise float v1395 = select((v1291 == 0.0f), 0.0f, (v1388 * v1291));
    precise float v1397 = select((v1295 == 0.0f), 0.0f, (v1388 * v1295));
    precise float v1399 = (-v1321) - v1252.y;
    precise float v1402 = mad(v1379, v1385, mad(v1381, v1399, (v1377 * v1375)));
    precise float v1404 = mad(v1369, v1375, mad(v1371, v1399, (v1373 * v1385)));
    precise float v1407 = mad(v1393, v1375, mad(v1395, v1399, (v1397 * v1385)));
    precise float v1411 = mad(v1397, v1352, mad(v1395, v1351, (v1393 * v1350)));
    precise float v1412 = mad(v1373, v1352, mad(v1371, v1351, (v1369 * v1350)));
    precise float v1416 = max(mad(v1411, v1411, mad(v1391, v1391, (v1412 * v1412))), 1.1754944e-38f);
    precise float v1417 = rsqrt(v1416);
    precise float v1418 = v1417 * v1391;
    precise float v1419 = v1412 * v1417;
    precise float v1420 = v1411 * v1417;
    precise float v1421 = -0.5f - v1402;
    precise float v1422 = 1.0f / v1418;
    precise float v1425 = select((v1421 == 0.0f), 0.0f, (v1421 * v1422));
    precise float v1426 = 0.5f - v1402;
    precise float v1427 = mad(v1425, v1419, v1404);
    precise float v1430 = select((v1426 == 0.0f), 0.0f, (v1426 * v1422));
    precise float v1431 = 1.0f / v1420;
    precise float v1432 = 0.5f - v1407;
    precise float v1433 = mad(v1425, v1418, v1402);
    precise float v1436 = mad(v1430, v1419, v1404);
    precise float v1437 = mad(v1430, v1420, v1407);
    precise float v1438 = mad(v1430, v1418, v1402);
    precise float v1441 = select((v1432 == 0.0f), 0.0f, (v1432 * v1431));
    precise float v1442 = -0.5f - v1407;
    precise float v1445 = mad(v1441, v1419, v1404);
    precise float v1448 = select((v1442 == 0.0f), 0.0f, (v1442 * v1431));
    precise float v1449 = 1.0f / v1419;
    precise float v1450 = 0.5f - v1404;
    precise float v1451 = mad(v1441, v1418, v1402);
    precise float v1454 = mad(v1448, v1419, v1404);
    precise float v1455 = mad(v1448, v1418, v1402);
    precise float v1460 = select((v1450 == 0.0f), 0.0f, (v1450 * v1449));
    precise float v1461 = -0.5f - v1404;
    precise float v1464 = select((v1461 == 0.0f), 0.0f, (v1461 * v1449));
    precise float v1465 = mad(v1460, v1418, v1402);
    precise float v1466 = mad(v1460, v1420, v1407);
    precise float v1467 = mad(v1425, v1420, v1407);
    precise float v1468 = mad(v1464, v1418, v1402);
    precise float v1469 = mad(v1464, v1420, v1407);
    bool v1478 = (abs(v1467) < 0.5f) & (abs(v1427) < 0.5f);
    bool v1481 = (abs(v1436) < 0.5f) & (abs(v1437) < 0.5f);
    bool v1484 = (abs(v1451) < 0.5f) & (abs(v1445) < 0.5f);
    bool v1487 = (abs(v1455) < 0.5f) & (abs(v1454) < 0.5f);
    bool v1490 = (abs(v1466) < 0.5f) & (abs(v1465) < 0.5f);
    bool v1491 = (abs(v1469) < 0.5f) & (abs(v1468) < 0.5f);
    bool v1496 = v1491 | (v1490 | (v1487 | (v1484 | (v1481 | v1478))));
    uint v1629;
    precise float v1630;
    precise float v1631;
    precise float v1632;
    precise float v1633;
    precise float v1634;
    precise float v1635;
    precise float v1636;
    precise float v1637;
    if (v1496) {
        precise float v1499 = v1267 * v1264;
        precise float v1500 = v1266 * input.uv4.x;
        precise float v1501 = v1266 * input.uv4.y;
        precise float v1502 = v1266 * input.uv4.z;
        precise float v1503 = v1499 * input.uv22.x;
        precise float v1504 = v1499 * input.uv22.y;
        precise float v1505 = v1499 * input.uv22.z;
        precise float v1506 = mad(v1441, v1420, v1407);
        precise float v1507 = mad(v1448, v1420, v1407);
        precise float v1508 = mad(v1460, v1419, v1404);
        precise float v1509 = mad(v1464, v1419, v1404);
        precise float v1513 = select(v1491, min(asfloat(0x7f7fffffu), v1464), asfloat(0x7f7fffffu));
        precise float v1515 = select(v1491, max(asfloat(0xff7fffffu), v1464), asfloat(0xff7fffffu));
        bool v1516 = v1491 & (asfloat(0xff7fffffu) < v1464);
        bool v1518 = v1491 & (asfloat(0x7f7fffffu) > v1464);
        precise float v1528 = select(v1490, min(v1460, v1513), v1513);
        precise float v1530 = select(v1490, max(v1460, v1515), v1515);
        bool v1531 = v1490 & (v1460 > v1515);
        bool v1533 = v1490 & (v1460 < v1513);
        precise float v1543 = select(v1487, min(v1448, v1528), v1528);
        precise float v1545 = select(v1487, max(v1448, v1530), v1530);
        bool v1546 = v1487 & (v1448 > v1530);
        uint v1547 = select(v1546, 3u, select(v1531, 4u, select(v1516, 5u, 6u)));
        bool v1548 = v1487 & (v1448 < v1528);
        precise float v1549 = select(v1548, v1455, select(v1533, v1465, select(v1518, v1468, 0.0f)));
        precise float v1550 = select(v1548, v1454, select(v1533, v1508, select(v1518, v1509, 0.0f)));
        precise float v1551 = select(v1548, v1507, select(v1533, v1466, select(v1518, v1469, 0.0f)));
        precise float v1552 = select(v1546, v1455, select(v1531, v1465, select(v1516, v1468, 0.0f)));
        precise float v1553 = select(v1546, v1454, select(v1531, v1508, select(v1516, v1509, 0.0f)));
        precise float v1554 = select(v1546, v1507, select(v1531, v1466, select(v1516, v1469, 0.0f)));
        precise float v1558 = select(v1484, min(v1441, v1543), v1543);
        precise float v1560 = select(v1484, max(v1441, v1545), v1545);
        bool v1561 = v1484 & (v1441 > v1545);
        bool v1563 = v1484 & (v1441 < v1543);
        bool v1576 = v1481 & (v1430 > v1560);
        bool v1578 = v1481 & (v1430 < v1558);
        bool v1587 = v1478 & (v1425 > select(v1481, max(v1430, v1560), v1560));
        uint v1588 = select(v1587, 0u, select(v1576, 1u, select(v1561, 2u, v1547)));
        bool v1589 = v1478 & (v1425 < select(v1481, min(v1430, v1558), v1558));
        precise float v1590 = select(v1589, v1433, select(v1578, v1438, select(v1563, v1451, v1549)));
        precise float v1591 = select(v1589, v1427, select(v1578, v1436, select(v1563, v1445, v1550)));
        precise float v1592 = select(v1589, v1467, select(v1578, v1437, select(v1563, v1506, v1551)));
        precise float v1593 = select(v1587, v1433, select(v1576, v1438, select(v1561, v1451, v1552)));
        precise float v1594 = select(v1587, v1427, select(v1576, v1436, select(v1561, v1445, v1553)));
        precise float v1595 = select(v1587, v1467, select(v1576, v1437, select(v1561, v1506, v1554)));
        precise float v1606 = mad(v1592, v1292, mad(v1591, v1504, mad(v1590, v1501, v1321)));
        precise float v1607 = mad(v1595, v1292, mad(v1594, v1504, mad(v1593, v1501, v1321)));
        precise float v1610 = mad(v1592, v1288, mad(v1591, v1503, mad(v1590, v1500, v1319)));
        precise float v1611 = v1252.y + v1606;
        precise float v1612 = v1252.y + v1607;
        precise float v1613 = mad(v1595, v1288, mad(v1594, v1503, mad(v1593, v1500, v1319)));
        precise float v1614 = mad(v1592, v1296, mad(v1591, v1505, mad(v1590, v1502, v1323)));
        precise float v1615 = mad(v1595, v1296, mad(v1594, v1505, mad(v1593, v1502, v1323)));
        precise float v1616 = v1252.x + v1610;
        precise float v1618 = v1252.x + v1613;
        precise float v1620 = v1252.z + v1614;
        precise float v1622 = v1252.z + v1615;
        precise float v1626 = sqrt(mad(v1620, v1620, mad(v1616, v1616, (v1611 * v1611))));
        precise float v1627 = sqrt(mad(v1622, v1622, mad(v1618, v1618, (v1612 * v1612))));
        v1629 = v1588;
        v1630 = v1614;
        v1631 = v1615;
        v1632 = v1610;
        v1633 = v1606;
        v1634 = v1613;
        v1635 = v1607;
        v1636 = v1626;
        v1637 = v1627;
    } else {
        v1629 = 6u;
        v1630 = 0.0f;
        v1631 = 0.0f;
        v1632 = 0.0f;
        v1633 = 0.0f;
        v1634 = 0.0f;
        v1635 = 0.0f;
        v1636 = 0.0f;
        v1637 = 0.0f;
    }

    precise float4 v1640 = asfloat(material[(20u + zero)]);
    uint4 v1696 = material[(21u + zero)];
    bool v2051 = v1063 == 1.0f;
    precise float v2225;
    precise float v2226;
    if (v2051) {
        precise float v2054 = asfloat(v1047.y);
        bool v2057 = (v2054 < 1.0f) | (v2054 > 1.0f);
        uint v2074;
        if (v2057) {
            v2074 = v1047.x;
        } else {
            bool v2059 = 0.15686f <= v703.w;
            precise float v2067 = exp2((0.45f * log2((1.1860427f * (-0.15686f + v703.w)))));
            precise float v2069 = select(((1.0f >= v703.w) & v2059), saturate(v2067), select(v2059, 1.0f, 0.0f));
            uint v2070 = asuint(v2069);
            v2074 = v2070;
        }
        precise float v2075 = asfloat(v1047.z);
        bool v2078 = (v2075 < 1.0f) | (v2075 > 1.0f);
        uint v2095;
        if (v2078) {
            v2095 = v2074;
        } else {
            bool v2080 = 0.0f <= v696;
            precise float v2088 = select(((1.0f >= v696) & v2080), saturate(exp2((0.45f * log2(v696)))), select(v2080, 1.0f, 0.0f));
            uint v2092 = asuint(saturate((v2088 + asfloat(v2074))));
            v2095 = v2092;
        }
        precise float v2100 = trunc((0.03125f * v1633));
        precise float v2101 = trunc((0.03125f * v1635));
        precise float v2102 = trunc((0.03125f * v1634));
        precise float v2103 = trunc((0.03125f * v1632));
        uint4 v2109 = view[(13u + zero)];
        precise float4 v2115 = asfloat(material[(25u + zero)]);
        precise float4 v2118 = asfloat(view[(10u + zero)]);
        precise float v2124 = float(asint(asuint(asint(v2109.w) >> 16u)));
        precise float v2125 = asfloat(v2109.y);
        precise float v2128 = asfloat(v2109.x);
        precise float v2133 = float(asint(asuint(asint(v2109.w << 16) >> 16)));
        precise float v2136 = frame.Load<float>((shifts & 12u));
        precise float v2138 = mad(32.0f, (v2101 - v2124), (mad(-32.0f, v2101, v1635) - v2125));
        precise float v2139 = mad(32.0f, (v2100 - v2124), (mad(-32.0f, v2100, v1633) - v2125));
        precise float v2145 = mad(32.0f, (v2102 - v2133), (mad(-32.0f, v2102, v1634) - v2128));
        precise float v2146 = mad(32.0f, (v2103 - v2133), (mad(-32.0f, v2103, v1632) - v2128));
        precise float v2152 = mad((-input.uv3.x), v2118.x, (-(v2118.y * input.uv3.y)));
        precise float v2153 = asfloat(v2109.z);
        precise float v2162 = 1.0f / v2115.y;
        precise float v2164 = mad((-input.uv3.z), v2118.z, v2152);
        precise float v2166 = mad((-v1184), v2118.z, mad((-v1185), v2118.x, (-(v2118.y * v1186))));
        precise float v2168 = mad((-(v1630 - v2153)), v2118.z, mad((-v2146), v2118.x, (-(v2118.y * v2139))));
        precise float v2170 = mad((-(v1631 - v2153)), v2118.z, mad((-v2145), v2118.x, (-(v2118.y * v2138))));
        precise float v2171 = asfloat(v2095);
        precise float v2176 = asfloat(v2074);
        precise float v2179 = select((v2176 == 0.0f), 0.0f, (v2176 * v2162));
        precise float v2181 = max(0.0f, (v2166 - v2164));
        precise float v2182 = 1.0f / (128.0f * v2136);
        precise float v2183 = max(0.0f, (v2170 - v2168));
        precise float v2197 = (v1012.x * (0.03141593f * v2179)) * max((0.33333334f * v2181), (v2181 * v2181));
        precise float v2198 = (v1012.x * (0.03141593f * v2171)) * max((0.33333334f * v2183), (v2183 * v2183));
        precise float v2203 = v2179 * v2179;
        precise float v2205 = v2171 * v2171;
        precise float v2215 = mad(saturate((9.999998f * (-0.8f + v2171))), mad((-v2171), v2171, v2171), v2205);
        precise float v2216 = mad(saturate((9.999998f * mad(v2176, v2162, -0.8f))), mad((-v2179), v2179, v2179), v2203);
        precise float v2218 = mad(10.0f, v2216, log2((v2197 * (max(3.5f, v2164) * v2182))));
        precise float v2219 = mad(10.0f, v2215, log2((v2198 * (max(3.5f, v2168) * v2182))));
        precise float v2222 = max(0.0f, min(v2218, (10.0f * v2203)));
        precise float v2223 = max(0.0f, min(v2219, (10.0f * v2205)));
        v2225 = v2222;
        v2226 = v2223;
    } else {
        v2225 = 0.0f;
        v2226 = 0.0f;
    }

    // Combine reflected and sampled detail.
    precise float4 v3575 = asfloat(material[(35u + zero)]);
    precise float4 v3577 = asfloat(material[(2u + zero)]);
    precise float v3581 = -0.49411765f + v285.z;
    precise float v3583 = 0.49411765f + v356.x;
    precise float v3585 = saturate(v319);
    precise float v3586 = mad(v3577.w, mad(v3575.w, v594, v3581), v3583);
    bool v3591 = 0.0f != select(((v180.y != 0.0f) | (!v193)), v703.w, v297.w);
    uint v3948;
    uint v3949;
    uint v3950;
    precise float v3951;
    precise float v3952;
    precise float v3953;
    precise float v3954;
    uint v3955;
    precise float v3956;
    precise float v3957;
    precise float v3958;
    precise float v3959;
    if (v3591) {
        bool v3600 = (asfloat(v1047.y) != 1.0f) | (!v2051);
        precise float v3863;
        precise float v3864;
        precise float v3865;
        precise float v3866;
        uint v3867;
        precise float v3868;
        precise float v3869;
        precise float v3870;
        precise float v3871;
        precise float v3872;
        if (v3600) {
            v3863 = v682;
            v3864 = v681;
            v3865 = v687;
            v3866 = v297.w;
            v3867 = v354;
            v3868 = v393;
            v3869 = v391;
            v3870 = v392;
            v3871 = v3586;
            v3872 = v572;
        } else {
            uint v3603 = min((ids.base & 0x7ffffffu), 0x9423eu);
            Texture2D<float4> v3605 = ResourceDescriptorHeap[v3603];
            precise float4 v3606 = v3605.SampleLevel(sampler75, float2(v276, v277), v2225);
            uint v3645;
            if (v280) {
                v3645 = v270.z;
            } else {
                precise float v3612 = asfloat(v270.z);
                precise float v3613 = 1.0f - v3612;
                precise float2 v3617 = weather.Load<float2>((988u + ((shifts & 3u) << 2u)));
                precise float v3622 = v313.y - v3617.x;
                bool v3625 = v3622 == 0.0f;
                precise float v3627 = saturate(select(v3625, 0.0f, (v3622 * (1.0f / (-v3617.x)))));
                precise float v3630 = saturate(select(v3625, 0.0f, (v3622 * (1.0f / v3617.y))));
                precise float v3639 = max(((v3627 * v3627) * mad(-2.0f, v3627, 3.0f)), ((v3630 * v3630) * mad(v3630, -2.0f, 3.0f)));
                precise float v3641 = mad((-v3639), (v279 * v3613), mad(v279, v3613, v3612));
                uint v3642 = asuint(v3641);
                v3645 = v3642;
            }
            precise float v3652 = mad(v371, mad(v3606.z, v381, (-v3606.z)), v3606.z);
            precise float v3653 = mad(v371, mad(v3606.x, v379, (-v3606.x)), v3606.x);
            precise float v3654 = mad(v371, mad(v3606.y, v380, (-v3606.y)), v3606.y);
            precise float v3675;
            precise float v3676;
            if (v394) {
                v3675 = v277;
                v3676 = v276;
            } else {
                precise float4 v3657 = asfloat(material[(33u + zero)]);
                precise float v3662 = mad(0.0027777776f, v3657.w, (-trunc((0.0027777776f * v3657.w))));
                precise float v3665 = (v3662 - round(v3662)) * 6.2831855f;
                precise float v3666 = sin(v3665);
                precise float v3667 = cos(v3665);
                precise float v3671 = mad(v3667, v276, (-(v3666 * v277)));
                precise float v3672 = mad(v3667, v277, (v3666 * v276));
                v3675 = v3672;
                v3676 = v3671;
            }
            precise float v3816;
            precise float v3817;
            precise float v3818;
            if (v429) {
                v3816 = 0.0f;
                v3817 = 0.0f;
                v3818 = 0.5f;
            } else {
                uint4 v3679 = material[(33u + zero)];
                precise float v3682 = v420.z * input.uv9;
                precise float v3683 = v420.w * input.uv9;
                precise float v3684 = asfloat(v3679.x);
                bool v3688 = asfloat(v3679.y) >= 0.0f;
                precise float v3690 = mad(select((v3684 < 0.0f), 0.0f, 1.0f), (v3684 - v285.x), v285.x);
                uint v3710;
                if (v3688) {
                    v3710 = v3679.y;
                } else {
                    uint v3693 = uint(v426) << 1u;
                    uint4 v3695 = material[(36u + zero)];
                    uint v3704 = (((v3695.y >> v3693) & 3u) << 2u) | ((v3695.x >> v3693) & 3u);
                    uint v3707 = asuint(float((v3704 | (((v3695.z >> v3693) & 3u) << 4u))));
                    v3710 = v3707;
                }
                precise float4 v3712 = asfloat(material[(33u + zero)]);
                precise float v3716 = v3682 * v3676;
                precise float v3717 = v3683 * v3675;
                precise float v3718 = round(trunc(asfloat(v3710)));
                bool v3719 = v3712.z == 0.0f;
                precise float v3804;
                precise float v3805;
                precise float v3806;
                if (v3719) {
                    uint v3796 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
                    Texture2DArray<float4> v3798 = ResourceDescriptorHeap[v3796];
                    precise float4 v3799 = v3798.Sample(sampler75, float3(v3716, v3717, v3718));
                    v3804 = v3799.x;
                    v3805 = v3799.y;
                    v3806 = v3799.z;
                } else {
                    uint v3721 = asuint(v3716);
                    uint v3722 = asuint(v3717);
                    uint v3725 = QuadReadLaneAt(v3721, 2u);
                    uint v3726 = QuadReadLaneAt(v3722, 0u);
                    uint v3727 = QuadReadLaneAt(v3722, 1u);
                    precise float4 v3728 = noise.SampleLevel(sampler66, float3((0.02f * v3716), (0.02f * v3717), 0.0f), 0.0f);
                    uint v3730 = QuadReadLaneAt(v3721, 0u);
                    uint v3731 = QuadReadLaneAt(v3721, 1u);
                    precise float v3733 = asfloat(v3726);
                    precise float v3734 = asfloat(v3727) - v3733;
                    precise float v3736 = asfloat(v3730);
                    precise float v3737 = asfloat(v3731) - v3736;
                    precise float v3739 = asfloat(v3725) - v3736;
                    uint v3740 = QuadReadLaneAt(v3722, 2u);
                    precise float v3742 = asfloat(v3740) - v3733;
                    precise float v3743 = 8.0f * v3728.x;
                    precise float v3744 = frac(v3743);
                    precise float v3747 = floor(v3743);
                    precise float v3749 = 1.0f + v3747;
                    precise float v3752 = mad(0.4774648f, v3747, (-trunc((0.4774648f * v3747))));
                    precise float v3757 = sin(((v3752 - round(v3752)) * 6.2831855f));
                    precise float v3760 = mad(0.4774648f, v3749, (-trunc((0.4774648f * v3749))));
                    precise float v3764 = sin(((v3760 - round(v3760)) * 6.2831855f));
                    uint v3768 = min((ids.pair.y & 0x7ffffffu), 0x9423eu);
                    Texture2DArray<float4> v3770 = ResourceDescriptorHeap[v3768];
                    precise float4 v3771 = v3770.SampleGrad(sampler75, float3((v3757 + v3716), (v3757 + v3717), v3718), float2(v3737, v3734), float2(v3739, v3742));
                    precise float4 v3777 = v3770.SampleGrad(sampler75, float3((v3764 + v3716), (v3764 + v3717), v3718), float2(v3737, v3734), float2(v3739, v3742));
                    precise float v3785 = (((v3771.x + v3771.z) + v3771.y) - v3777.z) - v3777.x;
                    precise float v3788 = mad(-0.1f, (v3785 - v3777.y), select((v3744 >= 1.0f), 0.99999994f, v3744));
                    precise float v3789 = saturate(v3788);
                    precise float v3791 = mad((v3777.y - v3771.y), v3789, v3771.y);
                    precise float v3792 = mad((v3777.x - v3771.x), v3789, v3771.x);
                    precise float v3793 = mad((v3777.z - v3771.z), v3789, v3771.z);
                    v3804 = v3792;
                    v3805 = v3791;
                    v3806 = v3793;
                }
                precise float v3809 = v420.y * v3690;
                precise float v3811 = mad((-0.5f + v3806), v3690, 0.5f);
                precise float v3812 = v3809 * mad(v3804, 2.0f, -1.0f);
                precise float v3813 = v3809 * mad(v3805, 2.0f, -1.0f);
                v3816 = v3813;
                v3817 = v3812;
                v3818 = v3811;
            }
            precise float v3824 = 2.0f + mad(v590, (-v3817), (-(v587 * v3816)));
            precise float v3825 = mad(v591, v3824, v3816);
            precise float v3826 = mad(v592, v3824, v3817);
            precise float v3833 = max(0.0001f, mad((-v3826), v3826, mad((-v3825), v3825, 1.0f)));
            precise float v3834 = select(v614, (v611 * v3825), v3825);
            precise float v3837 = sqrt(v3833);
            precise float v3838 = select(v614, (v611 * v3826), v3826);
            precise float v3845 = mad(v3837, input.uv4.y, mad(v3838, v660, (v3834 * v647)));
            precise float v3846 = mad(v3837, input.uv4.x, mad(v3838, v664, (v3834 * v651)));
            precise float v3847 = mad(v3837, input.uv4.z, mad(v3838, v668, (v3834 * v655)));
            precise float v3852 = mad(mad(v588, (1.0f - v3818), mad((-v576), v3818, 1.0f)), v593, mad(v576, v3818, v585));
            precise float v3855 = max(mad(v3847, v3847, mad(v3846, v3846, (v3845 * v3845))), 1.1754944e-38f);
            precise float v3856 = rsqrt(v3855);
            precise float v3857 = mad(v3577.w, mad(v3575.w, v3852, v3581), v3583);
            precise float v3858 = v3846 * v3856;
            precise float v3859 = v3845 * v3856;
            precise float v3860 = v3847 * v3856;
            v3863 = v3858;
            v3864 = v3859;
            v3865 = v3860;
            v3866 = v3606.w;
            v3867 = v3645;
            v3868 = v3652;
            v3869 = v3654;
            v3870 = v3653;
            v3871 = v3857;
            v3872 = v3818;
        }
        precise float v3874 = v263 - input.color1.y;
        precise float4 v3880 = asfloat(material[(34u + zero)]);
        precise float v3884 = asfloat(v3867);
        uint v3891 = asuint(mad((asfloat(v773) - v3884), v263, v3884));
        precise float v3892 = mad((v719.x - v313.x), v263, v313.x);
        precise float4 v3896 = asfloat(material[(39u + zero)]);
        precise float v3900 = select((input.color1.y < v263), v3874, max(0.0f, v3874));
        precise float v3901 = mad((v1070 - v3863), v3900, v3863);
        precise float v3904 = mad((((0.49411765f + v974.z) + v1115) - v3871), select((0.98f < v703.w), 1.0f, 0.0f), v3871);
        precise float v3905 = mad((v1069 - v3864), v3900, v3864);
        precise float4 v3908 = asfloat(material[(23u + zero)]);
        precise float v3910 = mad((v1071 - v3865), v3900, v3865);
        precise float v3913 = mad(saturate(v3872), 2.0f, -1.0f);
        uint v3917 = asuint(int(v3908.x));
        precise float v3922 = mad(float(asint((1u - v3917))), v263, select((abs(v263) > 0.0f), float(asint(v3917)), 0.0f));
        precise float v3929 = mad(mad(saturate(v969), 2.0f, -1.0f), v3896.x, (-(v3880.x * v3913)));
        precise float v3931 = mad(v3929, v263, mad(v3913, v3880.x, 1.0f));
        precise float v3933 = mad((saturate(v735) - v3585), v263, v3585);
        precise float v3934 = v3931 * mad(v3922, (v796 - v3870), v3870);
        precise float v3936 = v3931 * mad(v3922, (v797 - v3869), v3869);
        precise float v3937 = v3931 * mad(v3922, (v799 - v3868), v3868);
        precise float v3939 = max(mad(v3910, v3910, mad(v3901, v3901, (v3905 * v3905))), 1.1754944e-38f);
        precise float v3940 = rsqrt(v3939);
        uint v3942 = asuint((v3940 * v3901));
        uint v3944 = asuint((v3940 * v3905));
        uint v3946 = asuint((v3940 * v3910));
        v3948 = v3942;
        v3949 = v3944;
        v3950 = v3946;
        v3951 = v3866;
        v3952 = v1119;
        v3953 = v3933;
        v3954 = v3892;
        v3955 = v3891;
        v3956 = v3937;
        v3957 = v3936;
        v3958 = v3934;
        v3959 = v3904;
    } else {
        uint v3593 = asuint(v681);
        uint v3594 = asuint(v682);
        uint v3595 = asuint(v687);
        v3948 = v3594;
        v3949 = v3593;
        v3950 = v3595;
        v3951 = v297.w;
        v3952 = v696;
        v3953 = v3585;
        v3954 = v313.x;
        v3955 = v354;
        v3956 = v393;
        v3957 = v391;
        v3958 = v392;
        v3959 = v3586;
    }

    // Resolve the layer maps.
    precise float v3993 = 0.003921569f * float(((v222 >> 16u) & 255u));
    bool v3994 = 1.0f > v3993;
    precise float v3995 = v180.z * v3978.z;
    precise float v3996 = v180.z * v3978.y;
    precise float v3997 = v180.z * v3978.x;
    uint v4005;
    if (v3994) {
        uint v4003 = asuint(v3993);
        v4005 = v4003;
    } else {
        uint4 v4000 = material[(10u + zero)];
        v4005 = v4000.y;
    }
    precise float v4007 = v3988.w * input.color0.w;
    precise float4 v4009 = asfloat(material[(10u + zero)]);
    bool v4011 = v4009.z == 0.0f;
    precise float v4023;
    if (v4011) {
        precise float v4021 = asfloat(v4005) * v4007;
        v4023 = v4021;
    } else {
        precise float v4018 = saturate((v4009.w * ((-1.0f + v4007) + asfloat(v4005))));
        v4023 = v4018;
    }
    bool v4026 = (0.0f < v4023) | (0.0f > v4023);
    precise float v4096;
    precise float v4097;
    precise float v4098;
    precise float v4099;
    precise float v4100;
    precise float v4101;
    precise float v4102;
    precise float v4103;
    precise float v4104;
    if (v4026) {
        precise float4 v4030 = asfloat(material[(11u + zero)]);
        bool v4033 = v4030.x == 0.0f;
        precise float v4034 = v4030.y * v4023;
        precise float v4071;
        precise float v4072;
        precise float v4073;
        if (v4033) {
            v4071 = v3988.x;
            v4072 = v3988.y;
            v4073 = v3988.z;
        } else {
            precise float v4042 = mad(0.0721f, v3956, mad(0.2125f, v3958, (0.7154f * v3957)));
            precise float v4046 = mad((v4042 - v3958), v4034, v3958);
            precise float v4047 = mad((v4042 - v3957), v4034, v3957);
            precise float v4048 = mad((v4042 - v3956), v4034, v3956);
            precise float v4056 = mad(mad((1.0f - v3988.x), -2.0f, -0.0f), (1.0f - v4046), 1.0f);
            precise float v4060 = mad(mad((1.0f - v3988.y), -2.0f, -0.0f), (1.0f - v4047), 1.0f);
            precise float v4062 = select((0.5f > v3988.x), (v3988.x * (v4046 + v4046)), v4056);
            precise float v4065 = mad(mad((1.0f - v3988.z), -2.0f, -0.0f), (1.0f - v4048), 1.0f);
            precise float v4066 = select((0.5f > v3988.y), (v3988.y * (v4047 + v4047)), v4060);
            precise float v4068 = select((0.5f > v3988.z), (v3988.z * (v4048 + v4048)), v4065);
            v4071 = v4062;
            v4072 = v4066;
            v4073 = v4068;
        }
        precise float v4075 = 1.0f - v4023;
        precise float v4084 = saturate(mad(v4030.z, v4023, v3952));
        precise float v4085 = mad((v4071 - v3958), v4034, v3958);
        precise float v4086 = mad((v4072 - v3957), v4034, v3957);
        precise float v4087 = mad((v4073 - v3956), v4034, v3956);
        precise float v4090 = saturate(mad((-v3963.y), v4023, v3954));
        precise float v4091 = mad((-v4030.w), v4023, 1.0f) * v3953;
        precise float v4092 = v4075 * v3997;
        precise float v4093 = v4075 * v3996;
        precise float v4094 = v4075 * v3995;
        v4096 = v4084;
        v4097 = v4091;
        v4098 = v4090;
        v4099 = v4093;
        v4100 = v4094;
        v4101 = v4087;
        v4102 = v4086;
        v4103 = v4085;
        v4104 = v4092;
    } else {
        v4096 = v3952;
        v4097 = v3953;
        v4098 = v3954;
        v4099 = v3996;
        v4100 = v3995;
        v4101 = v3956;
        v4102 = v3957;
        v4103 = v3958;
        v4104 = v3997;
    }
    uint v4108 = (shifts >> 2u) & 12u;
    precise float4 v4110 = scene.Load<float4>((304u + v4108));
    precise float2 v4116 = scene.Load<float2>((320u + v4108));
    uint v4120 = (shifts >> 4u) & 12u;
    precise float v4121 = instance.Load<float>(v4120);
    precise float v4125 = input.pos.w - v4110.z;
    bool v4126 = v4116.x > 0.0f;
    precise float v4127 = 1.0f / (v4110.w - v4110.z);
    uint v4128 = asuint(v4127);
    precise float v4133 = 1.0f - sqrt(abs(v4116.x));
    precise float v4135 = asfloat(select(isinf(v4127), (0x7fffffffu & v4128), v4128));
    precise float v4138 = select((v4125 == 0.0f), 0.0f, (v4135 * v4125));
    precise float v4143;
    if (v4126) {
        precise float v4141 = 1.0f / v4133;
        v4143 = v4141;
    } else {
        v4143 = v4133;
    }

    // Ground and weather response.
    precise float v4150 = saturate(v4138);
    precise float v4152 = (v4116.y - v4150) * v4143;
    precise float v4155 = v4116.y * v4150;
    precise float v4159 = select((v4155 == 0.0f), 0.0f, (v4155 * (1.0f / (v4152 + v4150))));
    precise float v4166 = mad(((1.0f - v4116.y) * (-1.0f + v4150)), (1.0f / ((1.000001f - v4150) - v4152)), 1.0f);
    precise float4 v4169 = asfloat(material[(18u + zero)]);
    precise float v4172 = saturate((1.0f - v4098));
    precise float v4175 = saturate(mad(0.04f, asfloat(v3955), 0.04f));
    precise float v4182 = mad((v4110.y - v4110.x), saturate(select((v4116.y > v4150), v4159, v4166)), v4110.x);
    precise float v4183 = v4172 * v4102;
    uint v4188 = (shifts & 3u) << 2u;
    precise float v4190 = weather.Load<float>((232u + v4188));
    precise float v4193 = weather.Load<float>((352u + v4188));
    uint v4196 = weather.Load<uint>((504u + v4188));
    precise float4 v4199 = weather.Load<float4>((536u + v4188));
    uint v4203 = asuint(v4199.w);
    uint v4205 = instance.Load<uint>((12u + v4120));
    precise float v4207 = (v4102 - v4175) * v4098;
    precise float v4208 = v4172 * v4103;
    precise float v4212 = v4172 * v4101;
    precise float v4214 = v4182 * (-0.49411765f + v3959);
    precise float v4215 = (v4103 - v4175) * v4098;
    bool v4218 = v1199.x <= 0.0f;
    precise float v4219 = mad(v4169.w, mad(v4172, v4102, -1.0f), 1.0f) * v4099;
    precise float v4221 = mad(v4169.w, mad(v4172, v4101, -1.0f), 1.0f) * v4100;
    precise float v4224 = 0.50392157f - f16tof32((v4196 >> 16u));
    precise float v4228 = f16tof32(v4203);
    precise float4 v4232 = ground.SampleLevel(sampler66, float2(mad(v4199.x, (input.uv3.x - v1252.x), 0.5f), mad(v4199.x, (input.uv3.y - v1252.y), 0.5f)), 0.0f);
    precise float v4234 = (v4101 - v4175) * v4098;
    precise float v4237 = 0.003921569f * float((v4205 & 255u));
    precise float v4239 = mad(v4169.w, mad(v4172, v4103, -1.0f), 1.0f) * v4104;
    bool v4240 = ((v4205 >> 11u) & 1u) == 1u;
    precise float v4243 = mad((-v626), input.uv4.z, mad((-v625), input.uv4.x, ((-v624) * input.uv4.y)));
    precise float v4249 = max(min(v4232.x, v4228), min(max(v4232.x, v4228), f16tof32((v4203 >> 16u))));
    precise float v4251 = (v4249 * (1.0f - v4121)) * saturate((1.5384616f * (input.uv4.z - v4190)));
    precise float v4254 = max((v4251 * v4224), select(v4240, 0.0f, (v4237 * v4224)));
    precise float v4258 = mad((-saturate(mad(-10.0f, v4254, 1.0f))), max(v4193, select(v4240, v4237, 0.0f)), v4254);
    precise float v4277;
    precise float v4278;
    precise float v4279;
    if (v4218) {
        v4277 = v4239;
        v4278 = v4219;
        v4279 = v4221;
    } else {
        precise float v4264 = select((v1199.x == 0.0f), 0.0f, (v1199.x * log2(saturate(v4243))));
        precise float v4265 = exp2(v4264);
        precise float v4268 = select((v4239 == 0.0f), 0.0f, (v4265 * v4239));
        precise float v4271 = select((v4219 == 0.0f), 0.0f, (v4265 * v4219));
        precise float v4274 = select((v4221 == 0.0f), 0.0f, (v4265 * v4221));
        v4277 = v4268;
        v4278 = v4271;
        v4279 = v4274;
    }
    precise float v4280 = -v4169.w;
    precise float4 v4290 = asfloat(material[(19u + zero)]);
    precise float v4300 = mad(input.uv4.z, v626, mad(input.uv4.x, v625, (input.uv4.y * v624)));
    precise float v4302 = max(0.0001f, abs(v4300));
    precise float v4306 = v4290.y * v4097;
    precise float v4307 = max(0.0f, mad(v4290.z, v4097, v4290.x));
    precise float v4318 = select((v1640.y < 0.0f), v4307, mad((v4307 - v1640.y), input.color0.w, v1640.y));
    precise float v4319 = select((v1640.x > 0.0f), (1.0f / v4302), v4302) * v4318;
    precise float v4324 = mad(abs(v1640.x), (min(v4290.w, v4319) - v4318), v4318);
    precise float v4326 = max(0.0f, v4324);
    precise float v4329 = ((-1.442695f * v4169.x) * mad(v4280, v4208, 1.0f)) * v4326;
    precise float v4330 = ((-1.442695f * v4169.y) * mad(v4280, v4183, 1.0f)) * v4326;
    precise float v4331 = ((-1.442695f * v4169.z) * mad(v4280, v4212, 1.0f)) * v4326;
    bool v4364 = 0.0f < v3951;

    // All that the room behind the glass gives is multiplied by v4711 below, which
    // is zero for an opaque texel. So the room is looked up and lit here, where that
    // is known. Its slopes come from the other lanes of the quad, so a quad leaves
    // it out only where none of its four lanes needs it.
    uint opens = uint((0.02f <= (1.0f - v701.w)) & (saturate((1.0f - v3951)) > 0.0f));
    opens |= QuadReadAcrossX(opens);
    opens |= QuadReadAcrossY(opens);
    precise float v4384 = 0.0f;
    precise float v4385 = 0.0f;
    precise float v4386 = 0.0f;
    precise float v4387 = 0.0f;
    precise float v4388 = 0.0f;
    precise float v4389 = 0.0f;
    precise float v4671 = 0.0f;
    precise float v4672 = 0.0f;
    precise float v4673 = 0.0f;
    precise float v4674 = 0.0f;
    precise float v4675 = 0.0f;
    precise float v4676 = 0.0f;
    [branch] if (opens != 0u) {
        // Environment projection.
        precise float v1642 = -v1252.z;
        precise float v1643 = v1642 - v1354;
        precise float v1644 = v1634 - v1319;
        precise float v1648 = v1635 - v1321;
        precise float v1649 = v1631 - v1323;
        precise float v1650 = -v1252.y;
        precise float v1651 = v1650 - v1353;
        precise float v1653 = (-v1252.x) - v1355;
        precise float v1655 = mad((-v1355), v1377, mad((-v1353), v1381, (-(v1354 * v1379))));
        precise float v1662 = mad((-v1648), input.uv23.y, (-(input.uv23.z * v1649)));
        precise float v1666 = v1637 - v1636;
        precise float v1668 = mad(v1649, input.uv22.z, mad(v1648, input.uv22.y, (v1644 * input.uv22.x)));
        precise float v1669 = mad(v1649, input.uv4.z, mad(v1648, input.uv4.y, (v1644 * input.uv4.x)));
        precise float v1671 = mad(v1377, v1252.x, (-mad(v1650, v1381, mad(v1642, v1379, v1655))));
        precise float v1673 = mad((-v1644), input.uv23.x, v1662);
        uint v1674 = asuint(int(round(v1640.z)));
        precise float v1677 = select((v1671 == 0.0f), 0.0f, (v1671 * v1422));
        precise float v1684 = mad(v1369, v1653, mad(v1371, v1651, mad(v1373, v1643, (v1419 * v1677))));
        precise float v1685 = mad(v1393, v1653, mad(v1395, v1651, mad(v1397, v1643, (v1420 * v1677))));
        bool v1686 = asint(v1674) < asint(1u);
        uint v1694;
        if (v1686) {
            uint v1692 = asuint(max(asint(1u), asint(((v1674 + v1256) + 0xffffffffu))));
            v1694 = v1692;
        } else {
            uint v1688 = v1256 * v1674;
            v1694 = v1688;
        }
        precise float v1700 = select((0u != v1694), float(asint(v1694)), 1.0f);
        precise float v1706 = asfloat(select(v1218, v1331, v1696.y));
        precise float v1708 = (v1264 * v1706) * 0.5f;
        precise float v1711 = select((v1708 == 0.0f), 0.0f, (v1708 * (1.0f / v1700)));
        bool v1712 = 0.0f == mad(-2.0f, trunc((0.5f * v1700)), v1700);
        precise float v1782;
        if (v1712) {
            precise float v1734 = v1711 + v1711;
            uint v1735 = asuint(v1734);
            uint v1738 = asuint((1.0f / v1734));
            uint v1740 = (v1735 & 0x7fffffu) | 0x800000u;
            precise float v1751 = asfloat((v1738 & 0x7fffffffu)) * asfloat((v1735 & 0x7f800000u));
            precise float v1753 = float(asint((v1740 * ((v1738 & 0x7fffffu) | 0x800000u))));
            uint v1756 = asuint(int(round((v1753 * (v1751 * 1.1920929e-07f)))));
            uint v1757 = v1738 - v1756;
            uint v1761 = (v1740 * ((v1757 & 0x7fffffu) | 0x800000u)) << 1u;
            uint v1768 = (v1757 - uint((asint(v1761) > asint(v1740)))) + uint((asint(v1761) < asint((0u - v1740))));
            uint v1769 = select(((((v1735 >> 23u) & 255u) - 1u) <= 250u), v1768, v1738);
            precise float v1770 = asfloat(v1769);
            precise float v1774 = mad((-trunc((v1668 * v1770))), v1734, v1668);
            precise float v1779 = select((0.0f > v1668), mad(v1774, v1770, 1.0f), select((v1774 == 0.0f), 0.0f, (v1774 * v1770)));
            precise float v1780 = mad(v1779, 2.0f, -1.0f);
            v1782 = v1780;
        } else {
            precise float v1717 = select((v1668 == 0.0f), 0.0f, (v1668 * (1.0f / v1711)));
            uint v1723 = select((1.0f < v1717), asuint(int(floor(((v1717 + 1.0f) * 0.5f)))), 0u);
            uint v1729 = select((-1.0f > v1717), asuint(int(ceil(((v1717 + -1.0f) * 0.5f)))), v1723);
            precise float v1732 = v1717 - float(asint((v1729 << 1u)));
            v1782 = v1732;
        }
        precise float v1786 = select((4u != v1629), select((5u != v1629), v1782, -1.0f), 1.0f);
        precise float v1799;
        if (v1218) {
            uint v1795 = asuint(asint(asuint(int(round((255.0f * input.color3.x))))) >> 2u);
            precise float v1797 = float(asint((1u + v1795)));
            v1799 = v1797;
        } else {
            precise float v1790 = 1.0f + round((31.875f * input.color3.x));
            v1799 = v1790;
        }
        uint v1800 = asuint(int(v1799));
        precise float v1803 = select((0u != v1800), float(asint(v1800)), 1.0f);
        bool v1807 = 0.0f == mad(-2.0f, trunc((0.5f * v1803)), v1803);
        precise float v1879;
        if (v1807) {
            precise float v1831 = v1356 * v1706;
            uint v1832 = asuint(v1831);
            uint v1835 = asuint((1.0f / v1831));
            uint v1837 = (v1832 & 0x7fffffu) | 0x800000u;
            precise float v1848 = asfloat((v1835 & 0x7fffffffu)) * asfloat((v1832 & 0x7f800000u));
            precise float v1850 = float(asint((v1837 * ((v1835 & 0x7fffffu) | 0x800000u))));
            uint v1853 = asuint(int(round((v1850 * (v1848 * 1.1920929e-07f)))));
            uint v1854 = v1835 - v1853;
            uint v1858 = (v1837 * ((v1854 & 0x7fffffu) | 0x800000u)) << 1u;
            uint v1865 = (v1854 - uint((asint(v1858) > asint(v1837)))) + uint((asint(v1858) < asint((0u - v1837))));
            uint v1866 = select(((((v1832 >> 23u) & 255u) - 1u) <= 250u), v1865, v1835);
            precise float v1867 = asfloat(v1866);
            precise float v1871 = mad((-trunc((v1669 * v1867))), v1831, v1669);
            precise float v1876 = select((0.0f > v1669), mad(v1871, v1867, 1.0f), select((v1871 == 0.0f), 0.0f, (v1871 * v1867)));
            precise float v1877 = mad(v1876, 2.0f, -1.0f);
            v1879 = v1877;
        } else {
            precise float v1814 = select((v1669 == 0.0f), 0.0f, (v1669 * (1.0f / ((0.5f * v1706) * v1356))));
            uint v1820 = select((1.0f < v1814), asuint(int(floor(((v1814 + 1.0f) * 0.5f)))), 0u);
            uint v1826 = select((-1.0f > v1814), asuint(int(ceil(((v1814 + -1.0f) * 0.5f)))), v1820);
            precise float v1829 = v1814 - float(asint((v1826 << 1u)));
            v1879 = v1829;
        }
        uint v1880 = asuint(int(v1284));
        precise float v1881 = float(asint(v1880));
        precise float4 v1884 = asfloat(material[(21u + zero)]);
        precise float v1889 = select((0u != v1880), v1881, 1.0f);
        precise float v1893 = select((1u != v1629), select((0u != v1629), v1879, -1.0f), 1.0f);
        precise float v1895 = v1884.y * v1884.z;
        bool v1897 = abs(mad(-2.0f, trunc((0.5f * v1889)), v1889)) > 0.0f;
        precise float v1969;
        if (v1897) {
            precise float v1950 = v1673 * (1.0f / (0.5f * select(v1218, v1361, v1895)));
            precise float v1952 = select((v1673 == 0.0f), 0.0f, v1950);
            uint v1958 = select((1.0f < v1952), asuint(int(floor(((v1952 + 1.0f) * 0.5f)))), 0u);
            uint v1964 = select((-1.0f > v1952), asuint(int(ceil(((v1952 + -1.0f) * 0.5f)))), v1958);
            precise float v1967 = v1952 - float(asint((v1964 << 1u)));
            v1969 = v1967;
        } else {
            precise float v1899 = select(v1218, v1361, v1895);
            uint v1901 = asuint(v1899);
            uint v1902 = asuint((1.0f / v1899));
            uint v1904 = (v1901 & 0x7fffffu) | 0x800000u;
            precise float v1915 = asfloat((v1902 & 0x7fffffffu)) * asfloat((v1901 & 0x7f800000u));
            precise float v1917 = float(asint((v1904 * ((v1902 & 0x7fffffu) | 0x800000u))));
            uint v1920 = asuint(int(round((v1917 * (v1915 * 1.1920929e-07f)))));
            uint v1921 = v1902 - v1920;
            uint v1925 = (v1904 * ((v1921 & 0x7fffffu) | 0x800000u)) << 1u;
            uint v1932 = (v1921 - uint((asint(v1925) > asint(v1904)))) + uint((asint(v1925) < asint((0u - v1904))));
            uint v1933 = select(((((v1901 >> 23u) & 255u) - 1u) <= 250u), v1932, v1902);
            precise float v1934 = asfloat(v1933);
            precise float v1939 = mad((-trunc((v1673 * v1934))), v1899, v1673);
            precise float v1944 = select((0.0f > v1673), mad(v1939, v1934, 1.0f), select((v1939 == 0.0f), 0.0f, (v1939 * v1934)));
            precise float v1945 = mad(v1944, 2.0f, -1.0f);
            v1969 = v1945;
        }
        precise float v1973 = select((3u != v1629), select((2u != v1629), v1969, 1.0f), -1.0f);
        precise float v1984;
        if (v1218) {
            precise float v1982 = float((3u & asuint(int(round((255.0f * input.color3.x))))));
            v1984 = v1982;
        } else {
            precise float v1976 = round((3.0f * input.color3.y));
            v1984 = v1976;
        }

        // Decode the painted layer selector.
        uint v1988 = asuint(int(v1984));
        precise float v1990 = v1881 * (0.5f - v1685);
        precise float v1991 = float(asint(v1988));
        precise float v1992 = frac((float(asint(v1694)) * (0.5f + v1684)));
        precise float v1994 = select((v1992 >= 1.0f), 0.99999994f, v1992);
        precise float v1998 = mad(0.25f, v1991, (-trunc((0.25f * v1991))));
        precise float v2001 = (v1998 - round(v1998)) * 6.2831855f;
        precise float v2002 = sin(v2001);
        precise float v2005 = frac(v1990);
        precise float v2007 = select((v2005 >= 1.0f), 0.99999994f, v2005);
        precise float v2008 = cos(v2001);
        uint v2011 = asuint(int(round((255.0f * input.color3.z))));
        precise float v2016 = mad(v2008, v1893, (-(v2002 * v1786)));
        precise float v2017 = mad(v2002, v1893, (v2008 * v1786));
        precise float v2019 = mad(v2008, v1669, (-(v2002 * v1668)));
        precise float v2020 = mad(v2002, v1669, (v2008 * v1668));
        bool v2021 = 255u != v2011;
        uint v2046;
        uint v2047;
        uint v2048;
        if (v2021) {
            // Signed divide by 15 (0x88888889 multiply-high and sign correction).
            uint v2030 = asuint(asint(v2011) / 15);
            precise float v2032 = select((asint(151u) > asint(v2011)), float(asint(v2030)), 9.0f);
            uint v2034 = asuint(int(floor(v2032)));
            uint v2036 = v2034 + (v2034 >> 31u);
            uint v2043 = asuint(int((1.0f + float(asint(asuint(asint(v2036) >> 1u))))));
            uint v2044 = uint((1u == (v2034 - (0xfffffffeu & v2036))));
            v2046 = 0u;
            v2047 = v2043;
            v2048 = v2044;
        } else {
            v2046 = 0xffffffffu;
            v2047 = 0u;
            v2048 = 0u;
        }
        // Fine gradients, mip floor and visibility.
        precise float v2229 = float(asint(v1694)) * (0.5f + v1684);
        precise float v2230 = v2007 * 0.5f;
        precise float v2236 = mad(float((1u ^ v2048)), v1994, (float(v2048) * (1.0f - v1994)));
        precise float v2237 = v2236 * 0.5f;
        // Only lane zero's fine derivatives are consumed. Read its right and
        // lower neighbors directly, including when those lanes are helpers.
        precise float2 grid = float2(v2229, v1990);
        precise float2 origin = QuadReadLaneAt(grid, 0);
        precise float2 gx = QuadReadLaneAt(grid, 1) - origin;
        precise float2 gy = QuadReadLaneAt(grid, 2) - origin;
        bool v2246 = 2u == v2047;
        precise float v2248 = select(v2246, (0.5f + v2237), v2237);
        precise float v2260;
        precise float v2261;
        if (v2246) {
            v2260 = v2248;
            v2261 = v2230;
        } else {
            bool v2250 = 3u == v2047;
            precise float v2251 = 0.5f + v2230;
            bool v2252 = asint(3u) < asint(v2047);
            precise float v2255 = select(v2250, v2248, select(v2252, (0.5f + v2248), v2248));
            precise float v2257 = select(v2250, v2251, select(v2252, v2251, v2230));
            v2260 = v2255;
            v2261 = v2257;
        }
        precise float v2283;
        precise float v2284;
        precise float v2285;
        precise float v2286;
        if (v2051) {
            uint v2274 = min((ids.a.w & 0x7ffffffu), 0x9423eu);
            Texture2D<float4> v2276 = ResourceDescriptorHeap[v2274];
            precise float4 v2277 = v2276.SampleGrad(sampler67, float2(v2260, v2261), float2(gx.x, gx.y), float2(gy.x, gy.y), int2(0, 0), v2226);
            v2283 = v2277.x;
            v2284 = v2277.y;
            v2285 = v2277.z;
            v2286 = v2277.w;
        } else {
            uint v2264 = min((ids.a.w & 0x7ffffffu), 0x9423eu);
            Texture2D<float4> v2266 = ResourceDescriptorHeap[v2264];
            precise float4 v2267 = v2266.SampleGrad(sampler67, float2(v2260, v2261), float2(gx.x, gx.y), float2(gy.x, gy.y));
            v2283 = v2267.x;
            v2284 = v2267.y;
            v2285 = v2267.z;
            v2286 = v2267.w;
        }
        bool v2291 = (abs(v1685) < 0.5f) & (abs(v1684) < 0.5f);
        bool v2296 = (!v2291) | (0xffffffffu == v2046);
        precise float v2297 = select(v2296, 0.0f, v2286);
        uint v2298 = ids.a.x & 0x7ffffffu;
        uint v2299 = min(v2298, 0x9423eu);
        TextureCube<float4> v2301 = ResourceDescriptorHeap[v2299];
        uint v2302 = uint(5.0f);
        bool v2303 = v2302 == 1u;
        bool v2305 = v2302 == 2u;
        bool v2306 = v2302 == 3u;
        bool v2308 = v2302 == 4u;
        precise float v2310 = select((v2308 | (v2306 | v2305)), 0.99f, select(v2303, -1.0f, 1.0f));
        bool v2311 = v2302 == 5u;
        precise float v2317 = select(v2306, -0.99f, select((v2305 | v2303), 0.99f, -0.99f));
        precise float4 v2320 = v2301.SampleLevel(pointSampler, float3(select(v2311, -0.99f, v2310), select(v2306, -1.0f, select(v2305, 1.0f, -0.99f)), select(v2311, -1.0f, select(v2308, 1.0f, v2317))), 0.0f);
        precise float v2333 = select(v2296, 0.0f, v2283);
        precise float v2334 = select(v2296, 0.0f, v2284);
        precise float v2335 = select(v2296, 0.0f, v2285);
        bool v2336 = (0.01f > abs((-0.4335f + v2320.y))) & (0.01f > abs((-0.4335f + v2320.x)));
        bool v2337 = (0.01f > abs((-0.4335f + v2320.z))) & v2336;
        uint v2378;
        if (v2337) {
            v2378 = 0u;
        } else {
            bool v2348 = (0.01f > abs((-0.20898f + v2320.y))) & (0.01f > abs((-0.20898f + v2320.x)));
            bool v2349 = (0.01f > abs((-0.20898f + v2320.z))) & v2348;
            uint v2372;
            if (v2349) {
                v2372 = 0xffffffffu;
            } else {
                bool v2360 = (0.01f > abs((-0.03f + v2320.y))) & (0.01f > abs((-0.03f + v2320.x)));
                bool v2361 = (0.01f > abs((-0.03f + v2320.z))) & v2360;
                if (v2361) {
                    v2372 = 0xfffffffeu;
                } else {
                    bool v2367 = (0.01f > v2320.z) & ((0.01f > v2320.y) & (0.01f > v2320.x));
                    uint v2368 = select(v2367, 0xfffffffdu, 0u);
                    v2372 = v2368;
                }
            }
            uint v2373 = WaveReadLaneFirst(v2372);
            bool v2374 = IsHelperLane();
            uint v2375 = select(v2374, v2372, v2373);
            v2378 = v2375;
        }

        // Probe selection and seam filtering.
        // Project the same lane-zero fine derivatives for both cube maps.
        precise float3 axis = float3(v2019, v2020, v1673);
        precise float3 anchor = QuadReadLaneAt(axis, 0);
        precise float3 axisX = QuadReadLaneAt(axis, 1) - anchor;
        precise float3 axisY = QuadReadLaneAt(axis, 2) - anchor;
        Face dx = projectFace(axisX);
        Face dy = projectFace(axisY);
        precise float3 dir = float3(v2016, v2017, v1973);
        precise float mip = float(asint(v2378)) + v2226;
        TextureCube<float4> probeA = ResourceDescriptorHeap[min(ids.b.w & 0x7ffffffu, 606782u)];
#if LARP_PC_7BDE_PAIR_PROBES
        ProbeColor probes = filterProbes(probeA, v2301, sampler67, dir, axis, dx, dy, v2051, mip, v1988, v1694, v1706);
#else
        ProbeColor probes;
        probes.a = filterProbes(probeA, probeA, sampler67, dir, axis, dx, dy, v2051, mip, v1988, v1694, v1706).a;
        probes.b = filterProbes(v2301, v2301, sampler67, dir, axis, dx, dy, v2051, mip, v1988, v1694, v1706).b;
#endif

        // The light of the room.
        precise float v4314 = 1.0f / v1199.y;
        uint v4315 = asuint(v4314);
        precise float v4333 = asfloat(select(isinf(v4314), (0x7fffffffu & v4315), v4315));
        precise float v4337 = saturate(select((v2297 == 0.0f), 0.0f, (v4333 * v2297)));
        precise float v4341 = mad(exp2((22.9598f * v2297)), 1.156223e-05f, 0.9661614f);
        precise float v4343 = 1.0f / v1199.z;
        uint v4344 = asuint(v4343);
        precise float v4345 = 1.0f - v4337;
        precise float v4347 = v4337 * v2333;
        precise float v4348 = v4337 * v2334;
        precise float v4349 = v4337 * v2335;
        precise float v4357 = weather.Load<float>((996u + v4188));
        precise float4 v4360 = asfloat(material[(23u + zero)]);
        precise float v4365 = asfloat(select(isinf(v4343), (0x7fffffffu & v4344), v4344));
        precise float v4368 = saturate(mad((-v4365), v1666, 1.0f));
        precise float v4369 = -(asfloat(v1696.w) * v1706);
        precise float v4373 = select((v4369 == 0.0f), 0.0f, (v4369 * v4365)) + 1.0f;
        precise float v4374 = saturate(v4373);
        precise float v4377 = -0.025f + v4357;
        precise float v4378 = v4360.y * (select((v1199.y < v2297), v4341, 1.0f) * v4337);
        precise float v4379 = mad((v4374 * v4374), v4377, 0.025f);
        precise float v4380 = mad((v4368 * v4368), v4377, 0.025f);
        precise float v4381 = mad(v4345, probes.a.x, v4378);
        precise float v4382 = mad(v4345, probes.a.y, v4378);
        precise float v4383 = mad(v4345, probes.a.z, v4378);
        v4384 = v4347 * v4379;
        v4385 = v4348 * v4379;
        v4386 = v4349 * v4379;
        v4387 = (v4345 * probes.b.x) * v4380;
        v4388 = (v4345 * probes.b.y) * v4380;
        v4389 = (v4345 * probes.b.z) * v4380;
        precise float v4390 = mad(v4345, probes.b.x, v4347);
        precise float v4391 = mad(v4345, probes.b.y, v4348);
        precise float v4392 = mad(v4345, probes.b.z, v4349);
        bool v4393 = v4364 & v2291;
        if (v4393) {
            bool v4398 = 0.1f > (0.5f - v1685);
            bool v4399 = 0.1f > (0.5f + v1684);
            bool v4400 = v4399 & v4398;
            precise float v4432;
            precise float v4433;
            precise float v4434;
            precise float v4435;
            precise float v4436;
            precise float v4437;
            if (v4400) {
                precise float v4405 = mad(-10.0f, (0.5f + v1684), 1.0f);
                precise float v4409 = mad(-10.0f, (0.5f - v1685), 1.0f);
                precise float v4410 = mad((probes.a.x - v4381), v4405, v4381);
                precise float v4411 = mad((probes.a.y - v4382), v4405, v4382);
                precise float v4414 = mad((probes.a.z - v4383), v4405, v4383);
                precise float v4417 = mad((probes.b.x - v4390), v4405, v4390);
                precise float v4418 = mad((probes.b.y - v4391), v4405, v4391);
                precise float v4420 = mad((probes.b.z - v4392), v4405, v4392);
                precise float v4424 = mad((probes.a.x - v4410), v4409, v4410);
                precise float v4426 = mad((probes.a.y - v4411), v4409, v4411);
                precise float v4427 = mad((probes.a.z - v4414), v4409, v4414);
                precise float v4428 = mad((probes.b.x - v4417), v4409, v4417);
                precise float v4429 = mad((probes.b.y - v4418), v4409, v4418);
                precise float v4430 = mad((probes.b.z - v4420), v4409, v4420);
                v4432 = v4428;
                v4433 = v4429;
                v4434 = v4430;
                v4435 = v4424;
                v4436 = v4426;
                v4437 = v4427;
            } else {
                v4432 = v4390;
                v4433 = v4391;
                v4434 = v4392;
                v4435 = v4381;
                v4436 = v4382;
                v4437 = v4383;
            }
            if (v4400) {
                v4671 = v4432;
                v4672 = v4433;
                v4673 = v4434;
                v4674 = v4435;
                v4675 = v4436;
                v4676 = v4437;
            } else {
                bool v4441 = 0.9f < (0.5f - v1685);
                bool v4442 = 0.9f < (0.5f + v1684);
                bool v4443 = v4442 & v4441;
                precise float v4475;
                precise float v4476;
                precise float v4477;
                precise float v4478;
                precise float v4479;
                precise float v4480;
                if (v4443) {
                    precise float v4451 = mad(-10.0f, (0.5f - v1684), 1.0f);
                    precise float v4455 = mad(-10.0f, (0.5f + v1685), 1.0f);
                    precise float v4456 = mad((probes.a.x - v4435), v4451, v4435);
                    precise float v4457 = mad((probes.a.y - v4436), v4451, v4436);
                    precise float v4458 = mad((probes.a.z - v4437), v4451, v4437);
                    precise float v4459 = mad((probes.b.x - v4432), v4451, v4432);
                    precise float v4460 = mad((probes.b.z - v4434), v4451, v4434);
                    precise float v4462 = mad((probes.b.y - v4433), v4451, v4433);
                    precise float v4467 = mad((probes.a.x - v4456), v4455, v4456);
                    precise float v4469 = mad((probes.a.y - v4457), v4455, v4457);
                    precise float v4470 = mad((probes.a.z - v4458), v4455, v4458);
                    precise float v4471 = mad((probes.b.x - v4459), v4455, v4459);
                    precise float v4472 = mad((probes.b.z - v4460), v4455, v4460);
                    precise float v4473 = mad((probes.b.y - v4462), v4455, v4462);
                    v4475 = v4471;
                    v4476 = v4473;
                    v4477 = v4472;
                    v4478 = v4467;
                    v4479 = v4469;
                    v4480 = v4470;
                } else {
                    v4475 = v4432;
                    v4476 = v4433;
                    v4477 = v4434;
                    v4478 = v4435;
                    v4479 = v4436;
                    v4480 = v4437;
                }
                if (v4443) {
                    v4671 = v4475;
                    v4672 = v4476;
                    v4673 = v4477;
                    v4674 = v4478;
                    v4675 = v4479;
                    v4676 = v4480;
                } else {
                    bool v4483 = v4399 | (!v4398);
                    bool v4485 = select(v4442, (v4441 | v4483), true);
                    precise float v4517;
                    precise float v4518;
                    precise float v4519;
                    precise float v4520;
                    precise float v4521;
                    precise float v4522;
                    if (v4485) {
                        v4517 = v4475;
                        v4518 = v4476;
                        v4519 = v4477;
                        v4520 = v4478;
                        v4521 = v4479;
                        v4522 = v4480;
                    } else {
                        precise float v4493 = mad(-10.0f, (0.5f - v1684), 1.0f);
                        precise float v4496 = mad(-10.0f, (0.5f - v1685), 1.0f);
                        precise float v4497 = mad((probes.a.x - v4478), v4493, v4478);
                        precise float v4498 = mad((probes.a.y - v4479), v4493, v4479);
                        precise float v4499 = mad((probes.a.z - v4480), v4493, v4480);
                        precise float v4500 = mad((probes.b.x - v4475), v4493, v4475);
                        precise float v4501 = mad((probes.b.y - v4476), v4493, v4476);
                        precise float v4502 = mad((probes.b.z - v4477), v4493, v4477);
                        precise float v4508 = mad((probes.a.x - v4497), v4496, v4497);
                        precise float v4510 = mad((probes.a.y - v4498), v4496, v4498);
                        precise float v4511 = mad((probes.a.z - v4499), v4496, v4499);
                        precise float v4512 = mad((probes.b.x - v4500), v4496, v4500);
                        precise float v4513 = mad((probes.b.y - v4501), v4496, v4501);
                        precise float v4514 = mad((probes.b.z - v4502), v4496, v4502);
                        v4517 = v4512;
                        v4518 = v4513;
                        v4519 = v4514;
                        v4520 = v4508;
                        v4521 = v4510;
                        v4522 = v4511;
                    }
                    bool v4523 = v4441 | v4398;
                    bool v4524 = v4442 & v4523;
                    if (v4524) {
                        v4671 = v4517;
                        v4672 = v4518;
                        v4673 = v4519;
                        v4674 = v4520;
                        v4675 = v4521;
                        v4676 = v4522;
                    } else {
                        bool v4526 = v4441 & v4399;
                        bool v4528 = v4442 | select(v4526, v4398, true);
                        precise float v4560;
                        precise float v4561;
                        precise float v4562;
                        precise float v4563;
                        precise float v4564;
                        precise float v4565;
                        if (v4528) {
                            v4560 = v4517;
                            v4561 = v4518;
                            v4562 = v4519;
                            v4563 = v4520;
                            v4564 = v4521;
                            v4565 = v4522;
                        } else {
                            precise float v4531 = mad(-10.0f, (0.5f + v1684), 1.0f);
                            precise float v4536 = mad((probes.a.x - v4520), v4531, v4520);
                            precise float v4537 = mad((probes.a.y - v4521), v4531, v4521);
                            precise float v4540 = mad((probes.a.z - v4522), v4531, v4522);
                            precise float v4542 = mad(-10.0f, (0.5f + v1685), 1.0f);
                            precise float v4543 = mad((probes.b.x - v4517), v4531, v4517);
                            precise float v4544 = mad((probes.b.y - v4518), v4531, v4518);
                            precise float v4546 = mad((probes.b.z - v4519), v4531, v4519);
                            precise float v4552 = mad((probes.a.x - v4536), v4542, v4536);
                            precise float v4553 = mad((probes.a.y - v4537), v4542, v4537);
                            precise float v4554 = mad((probes.a.z - v4540), v4542, v4540);
                            precise float v4555 = mad((probes.b.x - v4543), v4542, v4543);
                            precise float v4556 = mad((probes.b.y - v4544), v4542, v4544);
                            precise float v4557 = mad((probes.b.z - v4546), v4542, v4546);
                            v4560 = v4555;
                            v4561 = v4556;
                            v4562 = v4557;
                            v4563 = v4552;
                            v4564 = v4553;
                            v4565 = v4554;
                        }
                        bool v4566 = select(v4442, v4523, v4526);
                        if (v4566) {
                            v4671 = v4560;
                            v4672 = v4561;
                            v4673 = v4562;
                            v4674 = v4563;
                            v4675 = v4564;
                            v4676 = v4565;
                        } else {
                            bool v4568 = v4442 | v4483;
                            precise float v4586;
                            precise float v4587;
                            precise float v4588;
                            precise float v4589;
                            precise float v4590;
                            precise float v4591;
                            if (v4568) {
                                v4586 = v4560;
                                v4587 = v4561;
                                v4588 = v4562;
                                v4589 = v4563;
                                v4590 = v4564;
                                v4591 = v4565;
                            } else {
                                precise float v4571 = mad(-10.0f, (0.5f - v1685), 1.0f);
                                precise float v4577 = mad((probes.a.x - v4563), v4571, v4563);
                                precise float v4579 = mad((probes.a.y - v4564), v4571, v4564);
                                precise float v4580 = mad((probes.a.z - v4565), v4571, v4565);
                                precise float v4581 = mad((probes.b.x - v4560), v4571, v4560);
                                precise float v4582 = mad((probes.b.z - v4562), v4571, v4562);
                                precise float v4583 = mad((probes.b.y - v4561), v4571, v4561);
                                v4586 = v4581;
                                v4587 = v4583;
                                v4588 = v4582;
                                v4589 = v4577;
                                v4590 = v4579;
                                v4591 = v4580;
                            }
                            bool v4593 = v4398 | select(v4442, v4441, v4526);
                            if (v4593) {
                                v4671 = v4586;
                                v4672 = v4587;
                                v4673 = v4588;
                                v4674 = v4589;
                                v4675 = v4590;
                                v4676 = v4591;
                            } else {
                                bool v4596 = v4441 | (!v4399);
                                precise float v4614;
                                precise float v4615;
                                precise float v4616;
                                precise float v4617;
                                precise float v4618;
                                precise float v4619;
                                if (v4596) {
                                    v4614 = v4586;
                                    v4615 = v4587;
                                    v4616 = v4588;
                                    v4617 = v4589;
                                    v4618 = v4590;
                                    v4619 = v4591;
                                } else {
                                    precise float v4599 = mad(-10.0f, (0.5f + v1684), 1.0f);
                                    precise float v4605 = mad((probes.a.x - v4589), v4599, v4589);
                                    precise float v4607 = mad((probes.a.y - v4590), v4599, v4590);
                                    precise float v4608 = mad((probes.a.z - v4591), v4599, v4591);
                                    precise float v4609 = mad((probes.b.x - v4586), v4599, v4586);
                                    precise float v4610 = mad((probes.b.z - v4588), v4599, v4588);
                                    precise float v4611 = mad((probes.b.y - v4587), v4599, v4587);
                                    v4614 = v4609;
                                    v4615 = v4611;
                                    v4616 = v4610;
                                    v4617 = v4605;
                                    v4618 = v4607;
                                    v4619 = v4608;
                                }
                                if (v4399) {
                                    v4671 = v4614;
                                    v4672 = v4615;
                                    v4673 = v4616;
                                    v4674 = v4617;
                                    v4675 = v4618;
                                    v4676 = v4619;
                                } else {
                                    bool v4622 = v4442 | (!v4441);
                                    precise float v4640;
                                    precise float v4641;
                                    precise float v4642;
                                    precise float v4643;
                                    precise float v4644;
                                    precise float v4645;
                                    if (v4622) {
                                        v4640 = v4614;
                                        v4641 = v4615;
                                        v4642 = v4616;
                                        v4643 = v4617;
                                        v4644 = v4618;
                                        v4645 = v4619;
                                    } else {
                                        precise float v4629 = mad(-10.0f, (0.5f + v1685), 1.0f);
                                        precise float v4632 = mad((probes.a.x - v4617), v4629, v4617);
                                        precise float v4633 = mad((probes.a.y - v4618), v4629, v4618);
                                        precise float v4634 = mad((probes.a.z - v4619), v4629, v4619);
                                        precise float v4635 = mad((probes.b.x - v4614), v4629, v4614);
                                        precise float v4636 = mad((probes.b.y - v4615), v4629, v4615);
                                        precise float v4637 = mad((probes.b.z - v4616), v4629, v4616);
                                        v4640 = v4635;
                                        v4641 = v4636;
                                        v4642 = v4637;
                                        v4643 = v4632;
                                        v4644 = v4633;
                                        v4645 = v4634;
                                    }
                                    if (v4441) {
                                        v4671 = v4640;
                                        v4672 = v4641;
                                        v4673 = v4642;
                                        v4674 = v4643;
                                        v4675 = v4644;
                                        v4676 = v4645;
                                    } else {
                                        if (v4442) {
                                            precise float v4654 = mad(-10.0f, (0.5f - v1684), 1.0f);
                                            precise float v4657 = mad((probes.a.x - v4643), v4654, v4643);
                                            precise float v4658 = mad((probes.a.y - v4644), v4654, v4644);
                                            precise float v4659 = mad((probes.a.z - v4645), v4654, v4645);
                                            precise float v4660 = mad((probes.b.x - v4640), v4654, v4640);
                                            precise float v4661 = mad((probes.b.y - v4641), v4654, v4641);
                                            precise float v4662 = mad((probes.b.z - v4642), v4654, v4642);
                                            v4671 = v4660;
                                            v4672 = v4661;
                                            v4673 = v4662;
                                            v4674 = v4657;
                                            v4675 = v4658;
                                            v4676 = v4659;
                                        } else {
                                            v4671 = v4640;
                                            v4672 = v4641;
                                            v4673 = v4642;
                                            v4674 = v4643;
                                            v4675 = v4644;
                                            v4676 = v4645;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else {
            v4671 = v4390;
            v4672 = v4391;
            v4673 = v4392;
            v4674 = v4381;
            v4675 = v4382;
            v4676 = v4383;
        }
    }
    bool v4678 = (0.15686275f > v3951) & v4364;
    precise float v4686 = select(v4678, mad(-0.9f, saturate((6.375f * v3951)), 1.0f), 1.0f);
    precise float v4689 = mad(saturate((1.1860465f * (-0.15686275f + v3951))), -0.1f, 0.1f);
    precise float v4690 = select(((0.15686275f < v3951) & (!v4678)), v4689, v4686);
    bool v4694 = (0.05f < v3951) & (asfloat(v1047.z) == 1.0f);
    precise float v4702;
    if (v4694) {
        precise float4 v4698 = asfloat(material[(25u + zero)]);
        precise float v4700 = v4698.z * v4690;
        v4702 = v4700;
    } else {
        v4702 = 1.0f;
    }
    precise float v4711 = select((0.02f <= (1.0f - v701.w)), saturate((1.0f - v3951)), 0.0f);
    precise float v4713 = saturate((1.2438895f * (-0.19607f + v3951)));
    precise float v4718 = select(((0.09803922f < v3951) & (0.1764706f > v3951)), (0.4f + v4713), v4713);
    bool v4719 = (v1063 != 1.0f) | (asfloat(v1047.y) != 1.0f);
    precise float v4734;
    precise float v4735;
    if (v4719) {
        v4734 = v4718;
        v4735 = v4711;
    } else {
        precise float v4721 = -0.15686275f + v703.w;
        precise float v4723 = saturate(mad(v4721, -1.1860465f, 1.0f));
        precise float v4730 = mad((saturate((1.1860465f * v4721)) - v4718), v263, v4718);
        precise float v4731 = saturate(((v4723 * v4723) * v4723)) * v4711;
        v4734 = v4730;
        v4735 = v4731;
    }
    precise float v4737 = exp2(v4329);
    precise float v4738 = exp2(v4330);
    precise float v4739 = exp2(v4331);
    precise float v4747 = select((v4277 == 0.0f), 0.0f, (v4737 * v4277)) * v4674;
    precise float v4755 = select((v4278 == 0.0f), 0.0f, (v4738 * v4278)) * v4675;
    precise float v4756 = select((v4279 == 0.0f), 0.0f, (v4739 * v4279)) * v4676;
    uint v4761 = scene.Load<uint>((1520u + v4108));
    precise float v4775 = ((v4755 * v4702) * v4735) * mad(v4734, (v4183 - v4672), v4672);
    precise float v4779 = float(((v4761 + 19u) & 63u));
    precise float v4787 = mad((v4738 * v4738), mad(v4735, ((v4388 - v4183) + v4385), v4183), (-v4183));
    precise float v4789 = mad((v4739 * v4739), mad(v4735, ((v4389 - v4212) + v4386), v4212), (-v4212));
    precise float v4791 = ((v4747 * v4702) * v4735) * mad(v4734, (v4208 - v4671), v4671);
    precise float v4794 = mad((v4737 * v4737), mad(v4735, ((v4387 - v4208) + v4384), v4208), (-v4208));
    precise float v4796 = 1.0f / input.uv19.w;
    precise float v4797 = ((v4756 * v4702) * v4735) * mad(v4734, (v4212 - v4673), v4673);
    precise float v4799 = mad(0.06711056f, mad(5.588238f, v4779, input.pos.x), (0.00583715f * mad(5.588238f, v4779, input.pos.y)));
    precise float v4800 = mad(v4794, v780, v4208);
    precise float v4801 = mad(v4787, v780, v4183);
    precise float v4802 = mad(v4789, v780, v4212);
    precise float v4803 = frac(v4799);
    precise float v4809 = select((input.uv19.x == 0.0f), 0.0f, (input.uv19.x * v4796));
    precise float v4813 = select((input.uv19.y == 0.0f), 0.0f, (input.uv19.y * v4796));
    precise float v4814 = 52.982918f * select((v4803 >= 1.0f), 0.99999994f, v4803);
    precise float v4815 = frac(v4814);
    precise float v4817 = select((v4815 >= 1.0f), 0.99999994f, v4815);
    uint v4818 = QuadReadAcrossX(asuint(v4791));
    uint v4819 = QuadReadAcrossX(asuint(v4775));
    uint v4820 = QuadReadAcrossX(asuint(v4797));
    uint v4821 = QuadReadAcrossX(asuint(v4306));
    precise float v4823 = asfloat(v4818) + v4791;
    precise float v4826 = asfloat(v4819) + v4775;
    precise float v4829 = asfloat(v4820) + v4797;
    precise float v4832 = asfloat(v4821) + v4306;
    uint v4834 = QuadReadAcrossY(asuint(v4823));
    uint v4835 = QuadReadAcrossY(asuint(v4826));
    uint v4836 = QuadReadAcrossY(asuint(v4829));
    precise float v4838 = asfloat(v4834) + v4823;
    precise float v4840 = asfloat(v4835) + v4826;
    uint v4841 = QuadReadAcrossY(asuint(v4832));
    precise float v4843 = asfloat(v4836) + v4829;
    precise float v4845 = v4832 + asfloat(v4841);
    precise float4 v4847 = asfloat(material[(15u + zero)]);
    bool v4849 = v4847.z <= 0.0f;
    precise float v4895;
    if (v4849) {
        v4895 = v4096;
    } else {
        uint v4851 = QuadReadLaneAt(v3949, 0u);
        uint v4852 = QuadReadLaneAt(v3949, 1u);
        uint v4853 = QuadReadLaneAt(v3949, 2u);
        uint v4854 = QuadReadLaneAt(v3948, 0u);
        uint v4855 = QuadReadLaneAt(v3948, 1u);
        uint v4856 = QuadReadLaneAt(v3948, 2u);
        uint v4857 = QuadReadLaneAt(v3950, 0u);
        uint v4858 = QuadReadLaneAt(v3950, 1u);
        uint v4859 = QuadReadLaneAt(v3950, 2u);
        precise float v4861 = asfloat(v4851);
        precise float v4862 = asfloat(v4852) - v4861;
        precise float v4864 = asfloat(v4853) - v4861;
        precise float v4866 = scene.Load<float>((1568u + v4108));
        precise float v4869 = asfloat(v4854);
        precise float v4870 = asfloat(v4855) - v4869;
        precise float v4873 = asfloat(v4856) - v4869;
        precise float v4876 = asfloat(v4857);
        precise float v4877 = asfloat(v4858) - v4876;
        precise float v4879 = asfloat(v4859) - v4876;
        precise float v4884 = mad(v4879, v4879, mad(v4873, v4873, (v4864 * v4864))) + mad(v4877, v4877, mad(v4870, v4870, (v4862 * v4862)));
        precise float v4889 = min(0.18f, (((v4847.z * 0.15915494f) * v4884) * (v4866 + 1.0f)));
        precise float v4892 = saturate((sqrt(v4889) + v4096));
        v4895 = v4892;
    }
    bool v4900 = (0.0f < v4843) | ((0.0f < v4840) | (0.0f < v4838));
    bool v4901 = 0.0f < v4845;
    precise float v4902 = asfloat(v3949);
    precise float v4904 = asfloat(v3948);
    precise float v4907 = asfloat(v3950);
    precise float v4910 = 1.0f / ((abs(v4902) + abs(v4904)) + abs(v4907));
    precise float v4921 = saturate(select((v4907 == 0.0f), 0.0f, (v4907 * (-v4910))));
    uint v4922 = asuint(v4921);
    bool v4923 = 0.0f <= select((v4904 == 0.0f), 0.0f, (v4904 * v4910));
    bool v4924 = 0.0f <= select((v4902 == 0.0f), 0.0f, (v4902 * v4910));
    uint v4925 = v4922 ^ 0x80000000u;
    precise float v4929 = mad(v4904, v4910, asfloat(select(v4923, v4922, v4925)));
    precise float v4931 = mad(v4902, v4910, asfloat(select(v4924, v4922, v4925)));
    precise float v4932 = select(v4901, v4306, 0.0f);
    precise float v4933 = mad(2047.5f, v4929, 2047.5f);
    precise float v4934 = mad(2047.5f, v4931, 2047.5f);
    precise float v4999;
    precise float v5000;
    precise float v5001;
    precise float v5002;
    uint v5003;
    if (v4900) {
        precise float v4943 = motionData.Load<float>((4u + ((shifts >> 6u) & 12u)));
        precise float v4945 = v4943 * v4791;
        precise float v4946 = v4943 * v4775;
        precise float v4947 = v4943 * v4797;
        precise float v4954 = max(min(v4945, 0.0f), min(max(min(65000.0f, v4945), 0.0f), 65408.0f));
        precise float v4958 = max(min(v4946, 0.0f), min(max(min(65000.0f, v4946), 0.0f), 65408.0f));
        precise float v4962 = max(min(v4947, 0.0f), min(max(min(65000.0f, v4947), 0.0f), 65408.0f));
        uint v4966 = asuint(max(max(max(1.5258789e-05f, v4954), v4958), v4962));
        uint v4968 = 0x7f800000u & (0x7804000u + v4966);
        precise float v4969 = asfloat(v4968);
        uint v4981 = (asuint((v4969 + v4962)) << 18u) | ((v4968 << 4u) + 0x10000000u);
        uint v4983 = 0xfffbfc00u & (v4981 | (asuint((v4969 + v4958)) << 9u));
        uint v4984 = (510u & asuint((v4969 + v4954))) | v4983;
        precise float v4994 = 0.003921569f * float(((v4984 | 1u) & 255u));
        precise float v4995 = 0.003921569f * float(((v4984 >> 8u) & 255u));
        precise float v4996 = 0.003921569f * float(((v4984 >> 16u) & 255u));
        precise float v4997 = 0.003921569f * float((v4984 >> 24u));
        v4999 = v4996;
        v5000 = v4995;
        v5001 = v4997;
        v5002 = v4994;
        v5003 = 4u;
    } else {
        uint v4936 = select(v4901, 5u, 0u);
        v4999 = 0.0f;
        v5000 = 0.0f;
        v5001 = 0.0f;
        v5002 = 0.0f;
        v5003 = v4936;
    }
    uint v5004 = uint(v4933);
    uint v5007 = (uint(v4934) << 12u) | v5004;
    precise float v5019 = 1.0f - v4895;
    precise float v5020 = 0.003921569f * float((v5004 & 255u));
    precise float v5021 = 0.003921569f * float(((v5007 >> 8u) & 255u));
    precise float v5022 = 0.003921569f * float(((v5007 >> 16u) & 255u));
    precise float v5024 = 1.0f - v4175;
    precise float v5031 = mad(v4817, 0.007843138f, -0.003921569f);
    precise float v5032 = 1.0f / (v4110.y * (2.879521f * max(0.17364f, v4243)));
    precise float v5033 = (v4809 - input.pos.x) + (v1012.x * 0.5f);
    precise float v5034 = (v4813 - input.pos.y) + (v1012.y * 0.5f);
    precise float v5042 = saturate((v5031 + min(max(v4258, -1.0f), 1.0f)));
    precise float v5043 = select((0u != v5003), v4932, 0.5f);
    precise float v5044 = 0.003921569f * float((v108 & 255u));
    precise float v5047 = select((v4214 == 0.0f), 0.0f, (v4214 * v5032));
    precise float v5051 = 0.003921569f * float(((v108 >> 8u) & 255u));
    precise float v5053 = 0.003921569f * float(v5003);
    uint v5060 = (0x80000000u & asuint(v5047)) | (0x7fffffffu & asuint(sqrt(abs(v5047))));
    precise float v5062 = sqrt((1.0f - sqrt((v5024 - v4234))));
    precise float v5067 = sqrt((1.0f - sqrt((v5024 - v4207))));
    precise float v5069 = saturate((saturate(mad(asfloat(v5060), 0.5f, 0.5f)) + v5031));
    precise float v5070 = sqrt((1.0f - sqrt((v5024 - v4215))));

    Targets result;
    result.color = float4(v4800, v4801, v4802, v5053);
    result.normal = float4(v5019, v5020, v5021, v5022);
    result.specular = float4(v5070, v5067, v5062, v5043);
    result.extra = float4(v5069, v5042, v5044, v5051);
    result.motion = float2(v5033, v5034);
    result.response = float4(v5002, v5000, v4999, v5001);
    return result;
}
