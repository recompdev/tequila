// Deferred ground cover. Define QUAD_MASK for the coverage-masked PS.
// Form 0 uses two distinct layouts. In particular the quad form promotes
// the samplers and uses USER_ZERO to index both 64 KiB constant buffers.
// Keep SV_Target1 declared xyzw with only xyz written, exactly as packed.
// DXC reports the unused w component when validating this signature.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders/replace -Fo d9fcb8a4425fc59b.pixel.dxil shaders/native/d9fcb8a4425fc59b.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -I shaders/replace -Fo d9fcb8a4425fc59b.quad-mask-pixel.dxil shaders/native/d9fcb8a4425fc59b.pixel.hlsl
#ifndef LARP_PC_D9FC_FRAME
#define LARP_PC_D9FC_FRAME 1
#endif
#ifndef LARP_PC_D9FC_IDS
#define LARP_PC_D9FC_IDS 1
#endif
#ifndef LARP_PC_D9FC_UNIFORM
#define LARP_PC_D9FC_UNIFORM 1
#endif
#ifndef LARP_PC_D9FC_FADE
#define LARP_PC_D9FC_FADE 1
#endif

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0)
{
    uint4 ud[5];
};

#ifdef QUAD_MASK
cbuffer MatCb : register(b128, space1) { uint4 mat_cb[4096]; }
cbuffer ViewCb : register(b129, space1) { uint4 view_cb[4096]; }
SamplerState samp_alb : register(s15, space2);
SamplerState samp_mat : register(s0, space2);
ByteAddressBuffer frame_buf : register(t128, space1);
ByteAddressBuffer jit_buf   : register(t131, space1);
ByteAddressBuffer flag_buf  : register(t130, space1);
ByteAddressBuffer cut_buf   : register(t129, space1);
#else
cbuffer MatCb : register(b128, space1) { uint4 mat_cb[17]; }
cbuffer ViewCb : register(b129, space1) { uint4 view_cb[13]; }
ByteAddressBuffer frame_buf : register(t128, space1);
ByteAddressBuffer cut_buf   : register(t129, space1);
ByteAddressBuffer flag_buf  : register(t130, space1);
ByteAddressBuffer jit_buf   : register(t131, space1);
#endif
ByteAddressBuffer tex_ids   : register(t0, space2);   // slot 0 entry 86

static const uint RAW_MAX_OFFSET = 2147483584u;
static const uint TITLE_INDEX_MASK = 0x07ffffffu;
static const uint SIGN = 0x80000000u;
static const float FLT_MIN_N = asfloat(0x00800000u);

// v_fract_f32: never 1.0.
float sat_frac(float x)
{
    float r = frac(x);
    return (r >= 1.0f) ? asfloat(0x3f7fffffu) : r;
}

// v_mul_legacy_f32 of a value and a reciprocal: 0 * anything is 0. Used for the octahedral
// encoding's sign tests, whose result cannot reach an output through a NaN (the encoded value is
// then NaN either way).
float mul_legacy_rcp(float x, float r)
{
    return (x == 0.0f) ? 0.0f : x * r;
}

// a * b by an FMad with a -0.0 addend: the same single rounding (and sign of zero) as the
// multiply, but opaque to dxc, which otherwise reassociates `fast` multiply chains into another
// order than the translation's. (`precise` would also do it, but dxc spreads it to every
// operation above and to the branch conditions before it, and a precise FMad is not fused.)
float mul_kept(float a, float b)
{
    return mad(a, b, -0.0f);
}

// IEEE `x >= 0` / `x <= 0` on the bits (false for NaN), immune to fast-math predicate rewrites.
bool ge_zero_bits(float x)
{
    const uint b = asuint(x);
    return or(b <= 0x7f800000u, b == SIGN);
}

bool le_zero_bits(float x)
{
    const uint b = asuint(x);
    return or(b == 0u, and(b >= SIGN, b <= 0xff800000u));
}

// IEEE `x == 0` (either zero; false for NaN) on the bits.
bool is_zero_bits(float x)
{
    return (asuint(x) << 1u) == 0u;
}

// Whether any non-helper lane of the 2x2 quad is live.
bool quad_any_live(bool live)
{
    uint v = (uint)and(live, !IsHelperLane()); // no short-circuit branch
    v |= QuadReadAcrossX(v);
    v |= QuadReadAcrossY(v);
    return v != 0u;
}

struct PSInput
{
    linear float         clip0  : SV_ClipDistance0; // reg 0 x
    noperspective float4 pos    : SV_Position;      // reg 1
    nointerpolation uint4 pk    : TEXCOORD0;        // reg 2: packed halves
    linear float4        tan_u  : TEXCOORD1;        // reg 3
    linear float4        tan_v  : TEXCOORD2;        // reg 4
    linear float2        prev   : TEXCOORD4;        // reg 5 xy
    linear float2        uv     : TEXCOORD5;        // reg 5 zw
    linear float3        view   : TEXCOORD6;        // reg 6 xyz
    linear float         prev_w : TEXCOORD7;        // reg 6 w
    nointerpolation uint front  : SV_IsFrontFace;   // reg 7 x
    linear float3        bary   : SV_Barycentrics;
};

struct PSOutput
{
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float2 rt2 : SV_Target2;
};

uint3 textureIDs(uint mat, uint shift)
{
    uint limit = RAW_MAX_OFFSET - shift;
#if LARP_PC_D9FC_IDS
    // One draw-uniform load for a contiguous record, without a branch for the
    // clamp: there, 2 GiB in, both ways read behind the end of the buffer.
    return tex_ids.Load3(min(mat, limit - 8u) + shift);
#else
    return uint3(tex_ids.Load(min(mat, limit) + shift),
                 tex_ids.Load(min(mat + 4u, limit) + shift),
                 tex_ids.Load(min(mat + 8u, limit) + shift));
#endif
}

PSOutput main(PSInput i)
{
    PSOutput o; // a discarded lane writes nothing; SV_Target1.w is not written (as translated)

#ifdef QUAD_MASK
    const uint zero = ud[4].z;
    const uint2 pixel = uint2(i.pos.xy);
    const uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1);
    // The packed quad signature marks barycentric Z used. USER_ZERO
    // keeps that input live without changing the coverage bits.
    const uint4 control = ud[4u + zero];
    const uint coverage = control.y | (asuint(i.bary.z) & zero);
    clip(select((coverage & (1u << lane)) == 0u, -1.0f, 1.0f));
    const uint shifts = control.w;
    const uint row = zero;
#else
    const uint row = 0u;
    const uint zero   = ud[4].y;            // dword 17
    const uint shifts = ud[4u + zero].z;    // dword 18
#endif
    const uint mat    = ud[3u + zero].z;    // dword 14
    const uint sh128  = (shifts & 3u) << 2u;
    const uint sh129  = shifts & 12u;
    const uint sh130  = (shifts >> 2u) & 12u;
    const uint sh_ids = (shifts >> 28u) & 12u;

    // Previous-frame position: the reciprocal and its mul_legacy zero guards are not `fast`, as
    // translated (a zero w gives an infinite reciprocal the guard must see). Computed here, before
    // any branch, so `precise` reaches nothing but these attributes.
    precise float rw = 1.0f / i.prev_w;
    precise float pvx = is_zero_bits(i.prev.x) ? 0.0f : i.prev.x * rw;
    precise float pvy = is_zero_bits(i.prev.y) ? 0.0f : i.prev.y * rw;

    // Dithered fade (interleaved gradient noise) and the first test: alpha from the flat
    // attribute's high half, squared.
#if LARP_PC_D9FC_FRAME
    // The fade parameters and seed are adjacent in the same raw view.
    const uint3 fadeFrame = frame_buf.Load3(1512u + sh128);
    const uint frame = fadeFrame.z;
#else
    const uint frame = frame_buf.Load(1520u + sh128);
#endif
    const float fseed = (float)((frame + 9u) & 63u);
    const float ny0 = mad(asfloat(0x40b2d2d8u), fseed, i.pos.y);
    const float nx0 = mad(asfloat(0x40b2d2d8u), fseed, i.pos.x);
    const float ign = sat_frac(asfloat(0x4253ee82u)
        * sat_frac(mad(asfloat(0x3d897143u), nx0, asfloat(0x3bbf4590u) * ny0)));
    const float a0 = f16tof32(i.pk.y >> 16u);
    // ign > a0 * a0, ordered (a NaN alpha kills nothing, as translated), on the bits: both sides
    // are non-negative (ign is a fraction, possibly -0; a square), where float order is integer
    // order, and every NaN pattern compares above a fraction's.
    const bool kill0 = (asuint(ign) & 0x7fffffffu) > asuint(a0 * a0);

    // Neither fade needs neighbour data. Test their intersection once before texture ID reads.
#if LARP_PC_D9FC_FRAME
    const float2 fd = asfloat(fadeFrame.xy);
    const float fade = select(mat_cb[row + 12u].z != 0u, saturate(fd.y * (i.pos.w - fd.x)), 1.0f);
#else
    float fade = 1.0f;
    [branch]
    if (mat_cb[row + 12u].z != 0u)
    {
        const float2 fd = asfloat(frame_buf.Load2(1512u + sh128));
        fade = saturate(fd.y * (i.pos.w - fd.x));
    }
#endif
    const bool live1 = !or(ign > fade, kill0);

#if LARP_PC_D9FC_FADE
    // Demote failed pixels before sampling. The gradient and normal
    // quad operations below still execute with their helper lanes.
    clip(select(live1, 1.0f, -1.0f));
#else
    [branch]
    if (!quad_any_live(live1))
    {
        discard;
        return o;
    }
#endif

    // The table offset and shifts come only from draw constants. No
    // per-lane data reaches any descriptor index, even in a partial quad.
    uint3 ids = textureIDs(mat, sh_ids) & TITLE_INDEX_MASK;
#if !LARP_PC_D9FC_UNIFORM && !defined(QUAD_MASK)
    ids = WaveReadLaneFirst(ids);
#endif
    Texture2D<float4> tex_alb  = ResourceDescriptorHeap[min(ids.x, TITLE_LIMIT)];
    Texture2D<float4> tex_spec = ResourceDescriptorHeap[min(ids.y, TITLE_LIMIT)];
    Texture2D<float4> tex_nrm  = ResourceDescriptorHeap[min(ids.z, TITLE_LIMIT)];
#ifndef QUAD_MASK
    SamplerState samp_alb = SamplerDescriptorHeap[82];
    SamplerState samp_mat = SamplerDescriptorHeap[67];
#endif

#ifdef QUAD_MASK
    // Keep the promoted sampler's implicit LOD outside wave-dependent
    // control flow, just as in the packed quad form.
    const float albedoLod = tex_alb.CalculateLevelOfDetail(samp_alb, i.uv);
#endif

    // The colour's alpha decides over the pixel, so it comes first: a quad with no
    // pixel left ends here, before its normal and gloss are read and worked out.
    // Lanes that go now still feed their neighbours, as helpers.
    const float4 alb = tex_alb.Sample(samp_alb, i.uv);

    // Final alpha test: dithered (2x) when magnified, plain cutoff otherwise.
    const float alpha = saturate((asfloat(mat_cb[row + 11u].z) * alb.w) * asfloat(cut_buf.Load(628u + sh129)));
    const float cutoff = asfloat(cut_buf.Load(12u + sh129));
    const bool keep_mag = !(ign > alpha * 2.0f);
    const bool keep_min = !(cutoff > alpha);
#ifdef QUAD_MASK
    const bool keep = select(le_zero_bits(albedoLod), keep_mag, keep_min);
#else
    // The LOD query is needed only if a live pixel disagrees between
    // magnification and minification. The vote is uniform across the wave.
    bool keep = keep_mag;
    [branch]
#if LARP_PC_D9FC_FADE
    if (WaveActiveAnyTrue(keep_mag != keep_min))
#else
    if (WaveActiveAnyTrue(and(live1, keep_mag != keep_min)))
#endif
    {
        // An unordered LOD takes the cutoff test.
        keep = select(le_zero_bits(tex_alb.CalculateLevelOfDetail(samp_alb, i.uv)), keep_mag, keep_min);
    }
#endif
#if LARP_PC_D9FC_FADE
    const bool live2 = keep;
#else
    const bool live2 = and(live1, keep);
#endif

#if LARP_PC_D9FC_FADE
    clip(select(live2, 1.0f, -1.0f));
#else
    if (!live2) discard;
#endif

    // Octahedral vertex normal from the packed halves of pk.z.
    const float ox = mad(f16tof32(i.pk.z), 2.0f, -1.0f);
    const float oy = mad(f16tof32(i.pk.z >> 16u), 2.0f, -1.0f);
    const float oz = (1.0f - abs(ox)) - abs(oy);
    const uint sb = asuint(saturate(-oz));
    const float vny = asfloat((0.0f <= oy) ? (sb ^ SIGN) : sb) + oy;
    const float vnx = asfloat((0.0f <= ox) ? (sb ^ SIGN) : sb) + ox;
    const float vr = rsqrt(max(mad(oz, oz, mad(vnx, vnx, vny * vny)), FLT_MIN_N));
    // The rounded products: USER_ZERO is 0, which the driver cannot know, or it
    // fuses them into the blend with the mapped normal below, now that no branch
    // stands between the two.
    const float vNy = asfloat(asuint(vny * vr) | zero);
    const float vNx = asfloat(asuint(vnx * vr) | zero);
    const float vNz = asfloat(asuint(vr * oz) | zero);

    const uint face_sign = i.front != 0u ? 0u : SIGN;
    const float blend_ovr = asfloat(flag_buf.Load(24u + sh130));
    const float sx = asfloat(asuint(i.tan_u.x) ^ face_sign);
    const float sy = asfloat(asuint(i.tan_u.y) ^ face_sign);
    const float sz = asfloat(asuint(i.tan_u.z) ^ face_sign);

    // Tangent-space normal map (BC5-style xy, z = fast sqrt bit trick of the console code).
    const float2 nm = tex_nrm.Sample(samp_mat, i.uv).xy;
    // Build the scaled bitangent after issuing the normal sample.
    const float cz = mad(i.tan_u.y, i.tan_v.x, -(i.tan_u.x * i.tan_v.y));
    const float cx = mad(i.tan_u.z, i.tan_v.y, -(i.tan_u.y * i.tan_v.z));
    const float cy = mad(i.tan_u.x, i.tan_v.z, -(i.tan_u.z * i.tan_v.x));
    const float bsign = f16tof32(i.pk.w >> 16u);
    const float nstr = asfloat(mat_cb[row + 2u].w);
    const float tx = nstr * i.tan_v.x;
    const float ty = nstr * i.tan_v.y;
    const float tz = nstr * i.tan_v.z;
    // Kept products: dxc would reassociate (nstr * (bsign * c)) * tny into
    // ((nstr * bsign) * tny) * c.
    const float bx = mul_kept(nstr, mul_kept(bsign, cx));
    const float by = mul_kept(nstr, mul_kept(bsign, cy));
    const float bz = mul_kept(nstr, mul_kept(bsign, cz));
    const float tny = mad(nm.y, 2.0f, -1.0f);
    const float tnx = mad(nm.x, 2.0f, -1.0f);
    const float tnz2 = max(asfloat(0x38d1b717u), mad(-tnx, tnx, mad(-tny, tny, 1.0f)));
    const float tnz = asfloat((asint(tnz2) >> 1) + 532487669);
    const float mnx = mad(tnz, sx, mad(tx, tnx, bx * tny));
    const float mny = mad(tnz, sy, mad(ty, tnx, by * tny));
    const float mnz = mad(tnz, sz, mad(tz, tnx, bz * tny));

    const float3 spec = tex_spec.Sample(samp_mat, i.uv).xyz;

    const uint flags = flag_buf.Load(sh130);
    const bool tint_tex = (flags & 1u) == 1u;

    const float3 vofs = asfloat(view_cb[row + 12u].xyz);
    const float vz = vofs.z + i.view.z;
    const float vy = vofs.y + i.view.y;
    const float vx = vofs.x + i.view.x;

    const float blend = asfloat(select(ge_zero_bits(blend_ovr), asuint(blend_ovr), mat_cb[row + 11u].x));
    const float bw = saturate(i.tan_u.w + blend);

    // Blend the mapped normal toward the vertex normal, renormalize.
    const float fny = mad(bw, vNy - mny, mny);
    const float fnx = mad(bw, vNx - mnx, mnx);
    const float fnz = mad(bw, vNz - mnz, mnz);
    const uint tint_on = mat_cb[row + 11u].w;
    const float rough_base = saturate(i.tan_v.w + spec.y);
    const float fr = rsqrt(max(mad(fnz, fnz, mad(fnx, fnx, fny * fny)), FLT_MIN_N));
    const float Nx = fnx * fr;
    const float Ny = fny * fr;
    const float Nz = fnz * fr;

    // Fresnel-style roughness boost from the view direction.
    const float vr2 = rsqrt(max(mad(vz, vz, mad(vx, vx, vy * vy)), FLT_MIN_N));
    // Kept products: Ny * (vy * vr2) would become (vy * Ny) * vr2.
    const float Vy = mul_kept(vy, vr2);
    const float Vx = mul_kept(vx, vr2);
    const float Vz = mul_kept(vz, vr2);
    const float ndv = mad(-Nz, Vz, mad(Nx, -Vx, -(Ny * Vy)));
    const float f1 = saturate(1.0f - ndv);
    const float f2 = f1 * f1;
    const float f4 = f2 * f2;
    const float f10 = (f4 * f4) * f2;
    const float rough = mad(f10, mad(asfloat(mat_cb[row + 16u].x) + 1.0f, rough_base, -rough_base), rough_base);

    // Albedo vertex tint.
    const float tint_lo_r = f16tof32(i.pk.x);
    const float tint_lo_g = f16tof32(i.pk.x >> 16u);
    const float tint_lo_b = f16tof32(i.pk.y);
    float3 col;
    [branch]
    if (or(tint_on == 0u, !tint_tex))
    {
        const float ta = asfloat(tint_on);
        col.x = mad(ta, tint_lo_r - 1.0f, 1.0f) * alb.x;
        col.y = mad(ta, tint_lo_g - 1.0f, 1.0f) * alb.y;
        col.z = mad(ta, tint_lo_b - 1.0f, 1.0f) * alb.z;
    }
    else
    {
        const float ta = spec.z;
        const float luma = mad(asfloat(0x3d93a92au), alb.z,
            mad(asfloat(0x3e59999au), alb.x, asfloat(0x3f372474u) * alb.y));
        const float k = saturate((16.0f * asfloat(tint_on)) * luma);
        col.y = mad(mad(k, tint_lo_g, -alb.y), ta, alb.y);
        col.x = mad(mad(k, tint_lo_r, -alb.x), ta, alb.x);
        col.z = mad(mad(k, tint_lo_b, -alb.z), ta, alb.z);
    }

    // Only motion output consumes jitter. Keep it out of the material samples.
    const uint sh131 = (shifts >> 4u) & 12u;
    const float2 jit = asfloat(jit_buf.Load2(68u + sh131));

    // Specular anti-aliasing from the quad's coarse normal derivatives (lane 0 relative), on
    // every lane of the quad: killed lanes and helpers feed their neighbours.
    const float3 N = float3(Nx, Ny, Nz);
    const float3 q0 = QuadReadLaneAt(N, 0u);
    const float3 dNdx = QuadReadLaneAt(N, 1u) - q0;
    const float3 dNdy = QuadReadLaneAt(N, 2u) - q0;

    const float var_x = mad(dNdx.z, dNdx.z, mad(dNdx.x, dNdx.x, dNdx.y * dNdx.y));
    const float var_y = mad(dNdy.z, dNdy.z, mad(dNdy.x, dNdy.x, dNdy.y * dNdy.y));
    const float aa_bias = asfloat(frame_buf.Load(1568u + sh128));
    const float spec_aa = sqrt(min(asfloat(0x3e3851ecu),
        (asfloat(0x3e22f983u) * (var_y + var_x)) * (aa_bias + 1.0f)));

    // Octahedral normal encoding.
    const float il1 = 1.0f / ((abs(Ny) + abs(Nx)) + abs(Nz));
    const float eny = mul_legacy_rcp(Ny, il1);
    const float enx = mul_legacy_rcp(Nx, il1);
    const uint eb = asuint(saturate(mul_legacy_rcp(Nz, -il1)));
    const float encx = mad(mad(Nx, il1, asfloat((0.0f <= enx) ? eb : (eb ^ SIGN))), 0.5f, 0.5f);
    const float ency = mad(mad(Ny, il1, asfloat((0.0f <= eny) ? eb : (eb ^ SIGN))), 0.5f, 0.5f);

    // rough + spec_aa as an FMad by a 1.0 dxc cannot see (USER_ZERO is 0): the same single
    // rounding as the translation's fadd, and dxc cannot turn 1 - (a + b) into (1 - a) - b.
    const float one = asfloat(0x3f800000u | zero);
    o.rt0 = float4(col, saturate(1.0f - mad(spec_aa, one, rough)));
    o.rt1.xyz = float3(encx, ency, 1.0f - spec.x);
    o.rt2 = float2(jit.x * 0.5f + (pvx - i.pos.x), jit.y * 0.5f + (pvy - i.pos.y));
    return o;
}
