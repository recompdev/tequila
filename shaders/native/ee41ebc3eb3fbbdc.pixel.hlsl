// ee41ebc3eb3fbbdc | Facades: two layers with relief, and rooms behind the glass
// v numbers trace rounding and branch joins to the unmasked form-0 program.
// The room is worked out only where some of it shows through, and the reads that
// do not wait for it start before it.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo ee41ebc3eb3fbbdc.pixel.dxil shaders/native/ee41ebc3eb3fbbdc.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo ee41ebc3eb3fbbdc.quad-mask-pixel.dxil shaders/native/ee41ebc3eb3fbbdc.pixel.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#ifndef QUAD_MASK
// BINDS: d4da1e5a1aa48930
#else
// BINDS: 4ee8e35acbdeeaa1
#endif
#pragma dxc diagnostic ignored "-Winline-asm"

cbuffer Roots : register(b0, space0) { uint4 root[5]; }
ByteAddressBuffer ids : register(t0, space2);
ByteAddressBuffer instance : register(t131, space1);
cbuffer Material : register(b128, space1) { float4 material[4096]; }
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer frame : register(t129, space1);
ByteAddressBuffer weather : register(t128, space1);
ByteAddressBuffer masks : register(t1, space2);
Texture2DArray<float4> noise : register(t2, space2);
ByteAddressBuffer camera : register(t130, space1);
cbuffer View : register(b129, space1) { float4 view[4096]; }
SamplerState corner : register(s0, space0);
Texture2D<float4> ground : register(t3, space2);
ByteAddressBuffer exposure : register(t132, space1);
#include "gbuffer_layers.hlsli"

// The relief of a wall: one tap where the view enters it and up to fifteen steps
// down the view, then the crossing between the last two. Only the first height is
// lifted, by the title's 1e-6. The footprint is the quad's, not the step's.
float2 traceRelief(Texture2D<float4> heights, SamplerState state, float2 uv, float2 along,
                   float lift, float depth, float stepSize)
{
    Slopes s = quadSlopes(uv);
    float2 entry = lift * along;
    float2 travel = depth * (-along);
    float2 at = entry + uv;
    float2 advance = stepSize * travel;
    float level = 1.0f, height = 1e-06f + heights.SampleGrad(state, at, s.dx, s.dy).z;
    float levelBefore = level, heightBefore = height;
    [loop] for (uint i = 1u; i < 16u && height < level; ++i) {
        levelBefore = level;
        heightBefore = height;
        at = advance + at;
        level = level - stepSize;
        height = heights.SampleGrad(state, at, s.dx, s.dy).z;
    }
    float after = level - height, before = levelBefore - heightBefore;
    float span = before - after;
    float hit = 0.0f < span ? ((level * before) - (levelBefore * after)) * (1.0f / span) : height;
    return ((1.0f - saturate(hit)) * travel) + entry;
}

// A place on a face of the room's cube, with 0 to 1 across the face in 1 to 2.
float3 onFace(uint face, float2 place)
{
    float2 p = mad(place, 2.0f, -3.0f);
    bool west = face == 1u, north = face == 2u, south = face == 3u, up = face == 4u, down = face == 5u;
    return float3(down ? -p.x : ((up || (south || north)) ? p.x : (west ? -1.0f : 1.0f)),
                  south ? -1.0f : (north ? 1.0f : -p.y),
                  down ? -1.0f : (up ? 1.0f : (south ? -p.y : (north ? p.y : (west ? p.x : -p.x)))));
}

uint4 cubeSize(TextureCube<float4> cube)
{
    uint4 size = 0u;
    cube.GetDimensions(0u, size.x, size.y, size.w);
    return size;
}

// What one ray into a room carries. The walls and the furniture have a cube each.
struct Ray {
    bool v2818, v3151, v3152, v3158;
    uint v2461, v2755;
    float v2473, v2740, v2783, v2784, v2786, v2787, v3148, v3149, v3150, v3162, v3163, v3168, v3171, v3172, v3173, v3175, v3200, v3213, v3221, v3226, v3227, v3235, v3242, v3255, v3261, v3262, v3263, v3264, v3265;
};

float3 roomColor(TextureCube<float4> cube, SamplerState state, Ray r)
{
    float v3802, v3803, v3804;
    [branch] if (r.v2818) {
        uint4 v3345 = cubeSize(cube);
        float4 v3351 = cube.SampleLevel(state, onFace(uint(r.v3175), float2(r.v3255, r.v3261)), max(log2(max(sqrt(mad(r.v3262, r.v3262, r.v3263 * r.v3263)), sqrt(mad(r.v3264, r.v3264, r.v3265 * r.v3265))) * float(v3345.x)), r.v3200));
        float v3798, v3799, v3800;
        [branch] if (((-1.0f) == r.v2740) || (1.0f == r.v2740)) {
            uint v3359 = 1u & r.v2461;
            uint v3362 = 0xfffffffdu & r.v2755;
            uint v3363 = 1u ^ v3359;
            float v3374 = saturate(0.1f * r.v3200);
            float v3376 = mad(v3374, -0.09000003f, 0.99f);
            float v3381 = (mad(0.5f, float(v3363), float(int(uint(int(mad(float(v3359) * 2.0f, floor(0.5f * float(int(r.v2461))), float(int(((0xffffffffu + r.v2461) & (0u - v3363)))))))))) * r.v2473) * 0.5f;
            float v3573, v3574, v3575, v3576, v3577, v3578, v3579;
            [branch] if ((abs(r.v2787) < v3381) && ((r.v3149 > v3376) && (0u == v3362))) {
                float v3389 = -r.v2740;
                float v3391 = mad(r.v3149 - v3376, -2.0f, r.v3149);
                float v3398 = asfloat(((abs(r.v2784) > 0.0f) ? (0x3f800000u | (0x80000000u & asuint(r.v2784))) : 0u)) * v3391;
                float v3399 = abs(v3398);
                bool v3401 = r.v3151 && (r.v3150 >= v3399);
                bool v3402 = v3399 >= r.v3148;
                float v3407 = v3401 ? r.v3162 : (v3402 ? r.v2783 : r.v3163);
                bool v3408 = v3398 < 0.0f;
                float v3409 = -v3398;
                float v3412 = v3401 ? v3409 : (v3402 ? (v3408 ? v3389 : r.v2740) : v3409);
                float v3413 = abs((v3401 ? r.v2740 : (v3402 ? v3398 : r.v2783)) * 2.0f);
                float v3414 = 1.0f / v3413;
                float v3415 = v3413 * 0.5f;
                float v3416 = v3407 * r.v3213;
                float v3417 = v3407 * r.v3227;
                float v3437 = 1.0f / (v3415 * v3415);
                float v3438 = (0.5f * ((v3415 * r.v3221) - v3416)) * v3437;
                float v3439 = (0.5f * ((v3415 * r.v3226) - (v3412 * r.v3213))) * v3437;
                float v3440 = (0.5f * ((v3415 * r.v3235) - v3417)) * v3437;
                float v3441 = (0.5f * ((v3415 * r.v3242) - (v3412 * r.v3227))) * v3437;
                uint4 v3477 = cubeSize(cube);
                float v3479 = float(v3477.x);
                float4 v3483 = cube.SampleLevel(state, onFace(uint((v3401 ? r.v3171 : (v3402 ? (v3408 ? 3.0f : 2.0f) : r.v3173))), float2((v3407 * v3414) + 1.5f, (v3412 * v3414) + 1.5f)), max(log2(max(sqrt(mad(v3438, v3438, v3439 * v3439)), sqrt(mad(v3440, v3440, v3441 * v3441))) * v3479), r.v3200));
                bool v3490 = v3409 < 0.0f;
                float v3493 = v3401 ? v3398 : (v3402 ? (v3490 ? v3389 : r.v2740) : v3398);
                float v3497 = abs((v3401 ? r.v2740 : (v3402 ? v3409 : r.v2783)) * 2.0f);
                float v3498 = 1.0f / v3497;
                float v3499 = v3497 * 0.5f;
                float v3519 = 1.0f / (v3499 * v3499);
                float v3520 = (0.5f * ((v3499 * r.v3221) - v3416)) * v3519;
                float v3521 = (0.5f * ((v3499 * r.v3226) - (v3493 * r.v3213))) * v3519;
                float v3522 = (0.5f * ((v3499 * r.v3235) - v3417)) * v3519;
                float v3523 = (0.5f * ((v3499 * r.v3242) - (v3493 * r.v3227))) * v3519;
                float4 v3556 = cube.SampleLevel(state, onFace(uint((v3401 ? r.v3171 : (v3402 ? (v3490 ? 3.0f : 2.0f) : r.v3173))), float2((v3407 * v3498) + 1.5f, (v3493 * v3498) + 1.5f)), max(log2(max(sqrt(mad(v3520, v3520, v3521 * v3521)), sqrt(mad(v3522, v3522, v3523 * v3523))) * v3479), r.v3200));
                float v3560 = mad(v3374, -0.18000007f, 0.98f);
                float v3563 = 1.0f / (v3376 - v3560);
                v3573 = v3556.x;
                v3574 = v3556.y;
                v3575 = v3556.z;
                v3576 = v3483.x;
                v3577 = v3483.y;
                v3578 = v3483.z;
                v3579 = saturate(mad(-unsignedInf(v3563), v3391 - v3560, 1.0f));
            } else {
                v3573 = v3351.x;
                v3574 = v3351.y;
                v3575 = v3351.z;
                v3576 = v3351.x;
                v3577 = v3351.y;
                v3578 = v3351.z;
                v3579 = 0.0f;
            }
            uint v3580 = asuint(r.v2783);
            float v3778, v3779, v3780, v3781, v3782, v3783, v3784;
            [branch] if ((abs(r.v2786) < v3381) && ((asfloat((0x7fffffffu & v3580)) > v3376) && (1u == v3362))) {
                float v3591 = -r.v2740;
                float v3592 = -r.v2784;
                float v3594 = mad(r.v3148 - v3376, -2.0f, r.v3148);
                float v3601 = asfloat(((abs(r.v2783) > 0.0f) ? (0x3f800000u | (0x80000000u & v3580)) : 0u)) * v3594;
                float v3602 = abs(v3601);
                bool v3604 = (r.v3150 >= v3602) && r.v3152;
                bool v3605 = r.v3149 >= v3602;
                bool v3609 = v3601 < 0.0f;
                float v3610 = -v3601;
                float v3614 = v3604 ? (r.v3158 ? v3610 : v3601) : (v3605 ? v3601 : (v3609 ? r.v2740 : v3591));
                float v3616 = v3604 ? v3592 : (v3605 ? r.v3168 : v3592);
                float v3617 = abs((v3604 ? r.v2740 : (v3605 ? r.v2784 : v3601)) * 2.0f);
                float v3618 = 1.0f / v3617;
                float v3619 = v3617 * 0.5f;
                float v3622 = v3616 * r.v3213;
                float v3633 = v3616 * r.v3227;
                float v3641 = 1.0f / (v3619 * v3619);
                float v3642 = (0.5f * ((v3619 * r.v3221) - (v3614 * r.v3213))) * v3641;
                float v3643 = (0.5f * ((v3619 * r.v3226) - v3622)) * v3641;
                float v3644 = (0.5f * ((v3619 * r.v3235) - (v3614 * r.v3227))) * v3641;
                float v3645 = (0.5f * ((v3619 * r.v3242) - v3633)) * v3641;
                uint4 v3681 = cubeSize(cube);
                float v3683 = float(v3681.x);
                float4 v3687 = cube.SampleLevel(state, onFace(uint((v3604 ? r.v3171 : (v3605 ? r.v3172 : (v3609 ? 1.0f : 0.0f)))), float2((v3614 * v3618) + 1.5f, (v3616 * v3618) + 1.5f)), max(log2(max(sqrt(mad(v3642, v3642, v3643 * v3643)), sqrt(mad(v3644, v3644, v3645 * v3645))) * v3683), r.v3200));
                bool v3694 = v3610 < 0.0f;
                float v3698 = v3604 ? (r.v3158 ? v3601 : v3610) : (v3605 ? v3610 : (v3694 ? r.v2740 : v3591));
                float v3699 = abs((v3604 ? r.v2740 : (v3605 ? r.v2784 : v3610)) * 2.0f);
                float v3700 = v3699 * 0.5f;
                float v3702 = 1.0f / v3699;
                float v3724 = 1.0f / (v3700 * v3700);
                float v3725 = (0.5f * ((v3700 * r.v3221) - (v3698 * r.v3213))) * v3724;
                float v3726 = (0.5f * ((v3700 * r.v3226) - v3622)) * v3724;
                float v3727 = (0.5f * ((v3700 * r.v3235) - (v3698 * r.v3227))) * v3724;
                float v3728 = (0.5f * ((v3700 * r.v3242) - v3633)) * v3724;
                float4 v3761 = cube.SampleLevel(state, onFace(uint((v3604 ? r.v3171 : (v3605 ? r.v3172 : (v3694 ? 1.0f : 0.0f)))), float2((v3698 * v3702) + 1.5f, (v3616 * v3702) + 1.5f)), max(log2(max(sqrt(mad(v3725, v3725, v3726 * v3726)), sqrt(mad(v3727, v3727, v3728 * v3728))) * v3683), r.v3200));
                float v3765 = mad(v3374, -0.18000007f, 0.98f);
                float v3768 = 1.0f / (v3376 - v3765);
                v3778 = v3761.x;
                v3779 = v3761.y;
                v3780 = v3761.z;
                v3781 = v3687.x;
                v3782 = v3687.y;
                v3783 = v3687.z;
                v3784 = saturate(mad(-unsignedInf(v3768), v3594 - v3765, 1.0f));
            } else {
                v3778 = v3573;
                v3779 = v3574;
                v3780 = v3575;
                v3781 = v3576;
                v3782 = v3577;
                v3783 = v3578;
                v3784 = v3579;
            }
            v3798 = mad(mad(v3778 + v3781, 0.5f, -v3781), v3784, v3781);
            v3799 = mad(mad(v3779 + v3782, 0.5f, -v3782), v3784, v3782);
            v3800 = mad(mad(v3780 + v3783, 0.5f, -v3783), v3784, v3783);
        } else {
            v3798 = v3351.x;
            v3799 = v3351.y;
            v3800 = v3351.z;
        }
        v3802 = v3798;
        v3803 = v3799;
        v3804 = v3800;
    } else {
        uint4 v3300 = cubeSize(cube);
        float4 v3305 = cube.SampleLevel(state, onFace(uint(r.v3175), float2(r.v3255, r.v3261)), log2(max(sqrt(mad(r.v3262, r.v3262, r.v3263 * r.v3263)), sqrt(mad(r.v3264, r.v3264, r.v3265 * r.v3265))) * float(v3300.x)));
        v3802 = v3305.x;
        v3803 = v3305.y;
        v3804 = v3305.z;
    }
    return float3(v3802, v3803, v3804);
}

struct Input {
    noperspective float4 pos : SV_Position;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 color2 : COLOR2;
    nointerpolation float4 color3 : COLOR3;
    float4 uv0 : TEXCOORD0;
    float3 uv1 : TEXCOORD1;
    float uv9 : TEXCOORD9;
    nointerpolation float2 uv2 : TEXCOORD2;
    nointerpolation uint front : SV_IsFrontFace;
    float3 uv3 : TEXCOORD3;
    float uv10 : TEXCOORD10;
    float3 uv4 : TEXCOORD4;
    float3 uv5 : TEXCOORD5;
    float3 uv6 : TEXCOORD6;
    float3 uv7 : TEXCOORD7;
    float3 uv8 : TEXCOORD8;
    float3 uv22 : TEXCOORD22;
    float3 uv23 : TEXCOORD23;
    float4 uv19 : TEXCOORD19;
};
struct Output {
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 rt4 : SV_Target4;
    float4 rt5 : SV_Target5;
};

Output main(Input input)
{
    Output output;
#ifdef QUAD_MASK
    uint zero = root[4].z;
    uint2 pixel = uint2(input.pos.xy);
    uint lane = (pixel.x & 1u) | ((pixel.y & 1u) << 1u);
    if (((root[4u + zero].y >> lane) & 1u) == 0u) discard;
    uint shifts = root[4u + zero].w;
#else
    uint zero = root[4].y;
    uint shifts = root[4u + zero].z;
#endif
    uint4 v10 = root[2u + zero];
    uint4 v12 = root[3u + zero];
    uint v34 = (shifts >> 28u) & 12u;
    uint v35 = 0x7fffffc0u - v34;
    uint v38 = ids.Load(min(v12.z, v35) + v34);
    uint v42 = ids.Load(min(v12.z + 8u, v35) + v34);
    uint v46 = ids.Load(min(v12.z + 12u, v35) + v34);
    uint v54 = ids.Load(min(v12.z + 20u, v35) + v34);
    uint v58 = ids.Load(min(v12.z + 24u, v35) + v34);
    uint v66 = ids.Load(min(v12.z + 32u, v35) + v34);
    uint v70 = ids.Load(min(v12.z + 36u, v35) + v34);
    uint v74 = ids.Load(min(v12.z + 40u, v35) + v34);
    uint v82 = ids.Load(min(v12.z + 48u, v35) + v34);
    uint v86 = ids.Load(min(v12.z + 52u, v35) + v34);
    uint v90 = ids.Load(min(v12.z + 56u, v35) + v34);
    uint v94 = ids.Load(min(v12.z + 60u, v35) + v34);
    uint v101 = instance.Load(20u + ((shifts >> 4u) & 12u));
    uint4 v106 = asuint(material[5u + zero]);
    float4 v109 = material[6u + zero];
    uint4 v113 = asuint(material[1u + zero]);
    bool v117 = v113.w == 0x3f800000u;
    bool v118 = v106.w == 0x3f800000u;
    float v134 = (input.uv3.z * input.uv3.z) + ((input.uv3.x * input.uv3.x) + (input.uv3.y * input.uv3.y));
    float v136 = rsqrt(max((input.uv4.z * input.uv4.z) + ((input.uv4.x * input.uv4.x) + (input.uv4.y * input.uv4.y)), 1.1754944e-38f));
    float v138 = rsqrt(max(v134, 1.1754944e-38f));
    float v142 = input.uv3.y * v138;
    float v146 = input.uv3.x * v138;
    float v147 = input.uv3.z * v138;
    uint v154 = tables.Load(((v10.x >> 5u) << 2u) + 356u);
    bool v156 = int(v154) < int(0u);
    ByteAddressBuffer tex162 = ResourceDescriptorHeap[min(v156 ? 0x9423fu : (v154 & 0xfffffffu), 0xf423fu)];
    uint v165 = v156 ? (v154 << 4u) : ((v154 >> 26u) & 12u);
    uint v169 = tex162.Load(min((v101 * 48u) | 12u, 0x7fffffc0u - v165) + v165);
    float v174 = 1.0f - input.uv1.z;
    float v179 = abs(((input.uv4.z * v136) * v147) + (((input.uv4.x * v136) * v146) + ((input.uv4.y * v136) * v142)));
    uint v190 = uint(int(((saturate((0.8f * input.uv10) + (0.2f * v179)) * (-14.0f)) + 15.0f)));
    float v191 = float(int(v190));
    float v197 = saturate((1.0f - v179) * 4.0f) * (((1.0f - input.uv10) * v174) * saturate(v191 + (-1.0f)));
    float v205 = v109.x * (v118 ? input.uv0.x : input.uv0.z);
    float v208 = ((-v109.y) * (1.0f - (v118 ? input.uv0.y : input.uv0.w))) + 1.0f;
    uint v209 = v117 ? asuint(input.uv0.x) : asuint(input.uv0.z);
    uint v210 = v117 ? asuint(input.uv0.y) : asuint(input.uv0.w);
    bool v211 = 0.0f < v197;
    SamplerState surface = SamplerDescriptorHeap[67u];
    uint v924, v925;
    float v926, v927, v928, v929, v930, v931;
    [branch] if (v211) {
        bool v235 = int(1u) > int(v190);
        uint v238 = frame.Load(1520u + (shifts & 12u));
        float v243 = weather.Load<float>(964u + ((shifts & 3u) << 2u));
        float4 v249 = material[2u + zero];
        float v251 = 5.588238f * float(((v238 + 3u) & 63u));
        float v265 = (input.uv4.z * v147) + ((input.uv4.x * v146) + (input.uv4.y * v142));
        float v266 = frac((0.06711056f * (v251 + input.pos.x)) + (0.00583715f * (v251 + input.pos.y)));
        float v269 = v249.w * v197;
        float v272 = frac(52.982918f * (belowOne(v266)));
        float v275 = (v243 * (1.0f - saturate(0.06666666f * sqrt(v134)))) * (belowOne(v272));
        float v591, v592;
        [branch] if ((0.0f == v269) || v235) {
            v591 = 0.0f;
            v592 = 0.0f;
        } else {
            float4 v279 = material[3u + zero];
            float v298 = 1.0f / v265;
            float v305 = (((v117 ? input.uv6.z : input.uv8.z) * v147) + (((v117 ? input.uv6.x : input.uv8.x) * v146) + ((v117 ? input.uv6.y : input.uv8.y) * v142))) * v298;
            float v306 = (((v117 ? input.uv5.z : input.uv7.z) * v147) + (((v117 ? input.uv5.x : input.uv7.x) * v146) + ((v117 ? input.uv5.y : input.uv7.y) * v142))) * v298;
            Texture2D<float4> tex330 = ResourceDescriptorHeap[textureSlot(v70)];
            float2 shift = traceRelief(tex330, surface, float2(asfloat(v209), asfloat(v210)), float2(v306, v305), v279.x * v197, v269, 1.0f / (v191 + v275));
            v592 = shift.x;
            v591 = shift.y;
        }
        float4 v595 = material[7u + zero];
        float v597 = v109.w * v197;
        float v598 = v595.x * v197;
        float v913, v914;
        [branch] if ((0.0f == v597) || v235) {
            v913 = 0.0f;
            v914 = 0.0f;
        } else {
            float v620 = 1.0f / v265;
            float v628 = (((v118 ? input.uv5.z : input.uv7.z) * v147) + (((v118 ? input.uv5.x : input.uv7.x) * v146) + ((v118 ? input.uv5.y : input.uv7.y) * v142))) * v620;
            float v629 = (((v118 ? input.uv6.z : input.uv8.z) * v147) + (((v118 ? input.uv6.x : input.uv8.x) * v146) + ((v118 ? input.uv6.y : input.uv8.y) * v142))) * v620;
            Texture2D<float4> tex651 = ResourceDescriptorHeap[textureSlot(v58)];
            float2 shift = traceRelief(tex651, surface, float2(v205, v208), float2(v628, v629), v598, v597, 1.0f / (v191 + v275));
            v914 = shift.x;
            v913 = shift.y;
        }
        v924 = asuint(((v117 ? input.uv0.y : input.uv0.w) + v591));
        v925 = asuint(((v117 ? input.uv0.x : input.uv0.z) + v592));
        v926 = v591;
        v927 = v592;
        v928 = v913;
        v929 = v914;
        v930 = v205 + v914;
        v931 = v208 + v913;
    } else {
        v924 = v210;
        v925 = v209;
        v926 = 0.0f;
        v927 = 0.0f;
        v928 = 0.0f;
        v929 = 0.0f;
        v930 = v205;
        v931 = v208;
    }
    uint4 v933 = asuint(material[8u + zero]);
    float4 v936 = material[17u + zero];
    bool v940 = v933.z == 0x3f800000u;
    SamplerState colors = SamplerDescriptorHeap[75u];
    bool v948 = abs(v936.y) > 0.0f;
    float4 v950 = material[8u + zero];
    uint4 v953 = asuint(material[9u + zero]);
    uint4 v959 = asuint(material[10u + zero]);
    uint v967 = masks.Load(((v169 >> 16u) << 5u) + ((shifts >> 26u) & 12u));
    float v969 = asfloat(v959.x);
    bool v972 = abs(v950.w) > 0.0f;
    float v974 = float(v967 >> 24u);
    float v980 = 0.003921569f * v974;
    float v982 = 1.0f / max(0.001f, v969 * v969);
    float v988 = v929 - v927;
    float v992 = saturate(mad(input.color1.x, v972 ? 1.0f : 0.0f, input.color1.x));
    float v994 = 1.0f - v982;
    float v997 = 1.0f / max(0.01f, mad(v994, v992, v982));
    float v1000 = v928 - v926;
    float v1001 = (1.0f > mad(0.003921569f, v974, asfloat(v959.y))) ? v980 : min(asfloat(v959.z), 0.011764707f * v974);
    float v1002 = asfloat(v959.w);
    float v1004 = saturate(mad(saturate(v992 * v997), v1001, v1002));
    Texture2D<float4> tex1010 = ResourceDescriptorHeap[textureSlot(v94)];
    float4 v1011 = tex1010.Sample(surface, float2(mad(v1004, v988, v927 + (v940 ? input.uv0.x : input.uv0.z)), mad(v1004, v1000, v926 + (v940 ? input.uv0.y : input.uv0.w))));
    float v1025 = mad(asfloat((((1.0f > v980) && (v959.y == 0x3f800000u)) ? asuint(v980) : v953.z)), v1011.z, mad(asfloat(v953.w), v1011.w, mad(asfloat(v953.x), v1011.x, asfloat(v953.y) * v1011.y)));
    float v1029 = saturate(mad(v972 ? (1.0f - v1025) : v1025, input.color1.x, input.color1.x));
    float v1032 = 1.0f / max(0.01f, mad(v994, v1029, v982));
    float v1036 = saturate(mad(saturate(v1029 * v1032), v1001, v1002));
    float v1047;
    [branch] if (v948) {
        v1047 = v1036;
    } else {
        Texture2D<float4> tex1041 = ResourceDescriptorHeap[textureSlot(v54)];
        float4 v1042 = tex1041.Sample(colors, float2(v930, v931));
        v1047 = v1042.w * v1036;
    }
    bool v1056 = 0.0f < v1047;
    float v1057 = v1056 ? v1047 : max(0.0f, v1047);
    Texture2D<float4> tex1063 = ResourceDescriptorHeap[textureSlot(v70)];
    float v1064 = asfloat(v925);
    float v1065 = asfloat(v924);
    float4 v1066 = tex1063.Sample(surface, float2(v1064, v1065));
    Texture2D<float4> tex1077 = ResourceDescriptorHeap[textureSlot(v38)];
    float4 v1078 = tex1077.Sample(colors, float2(v1064, v1065));
    Texture2D<float4> tex1086 = ResourceDescriptorHeap[textureSlot(v66)];
    float4 v1087 = tex1086.Sample(colors, float2(v1064, v1065));
    Texture2D<float4> tex1093 = ResourceDescriptorHeap[textureSlot(v86)];
    float4 v1094 = tex1093.Sample(surface, float2(v1064, v1065));
    uint4 v1157 = asuint(material[34u + zero]);
    bool v1175 = v1157.w == 0u;
    uint v1198, v1199;
    [branch] if (v1175) {
        v1198 = v924;
        v1199 = v925;
    } else {
        float4 v1178 = material[34u + zero];
        float v1183 = mad(0.0027777776f, v1178.w, -trunc(0.0027777776f * v1178.w));
        float v1186 = (v1183 - round(v1183)) * 6.2831855f;
        float v1187 = sin(v1186);
        float v1188 = cos(v1186);
        v1198 = asuint(mad(v1188, v1065, v1187 * v1064));
        v1199 = asuint(mad(v1188, v1064, -(v1187 * v1065)));
    }
    float4 v1203 = material[33u + zero];
    SamplerState nearest = SamplerDescriptorHeap[66u];
    float v1209 = 16.0f * v1066.y;
    bool v1212 = (24.0f == v1203.w) && (24.0f == v1203.z);
    float v1355, v1356, v1357;
    [branch] if (v1212) {
        v1355 = 0.0f;
        v1356 = 0.0f;
        v1357 = 0.5f;
    } else {
        uint4 v1216 = asuint(material[34u + zero]);
        float v1219 = asfloat(v1216.x);
        float v1225 = mad((v1219 < 0.0f) ? 0.0f : 1.0f, v1219 - v1066.x, v1066.x);
        float v1254 = detailLayer(v1216.y, v1209, 37u + zero);
        float v1251 = (v1203.z * input.uv9) * asfloat(v1199);
        float v1253 = (v1203.w * input.uv9) * asfloat(v1198);
        float4 v1256 = material[34u + zero];
        Texture2DArray<float4> tex1337 = ResourceDescriptorHeap[textureSlot(v46)];
        float3 d1343 = layerDetail(tex1337, colors, noise, nearest, float2(v1251, v1253), v1254, v1256.z, false);
        float v1343 = d1343.x, v1344 = d1343.y, v1345 = d1343.z;
        float v1348 = v1203.y * v1225;
        v1355 = v1348 * mad(v1344, 2.0f, -1.0f);
        v1356 = v1348 * mad(v1343, 2.0f, -1.0f);
        v1357 = mad(-0.5f + v1345, v1225, 0.5f);
    }
    float v1361 = mad(v1087.y, 2.0f, -1.0f);
    float v1362 = mad(v1087.x, 2.0f, -1.0f);
    float v1363 = -0.5f + v1087.y;
    float v1364 = -0.5f + v1087.x;
    Texture2D<float4> tex1376 = ResourceDescriptorHeap[textureSlot(v58)];
    float4 v1377 = tex1376.Sample(surface, float2(v930, v931));
    Texture2D<float4> tex1385 = ResourceDescriptorHeap[textureSlot(v54)];
    float4 v1386 = tex1385.SampleLevel(colors, float2(v930, v931), 0.0f);
    Texture2D<float4> tex1398 = ResourceDescriptorHeap[textureSlot(v90)];
    float4 v1399 = tex1398.Sample(colors, float2(v930, v931));
    float4 v1402 = tex1385.Sample(colors, float2(v930, v931));
    float v1408 = asfloat(v113.y);
    bool v1411 = (v1408 < 1.0f) || (v1408 > 1.0f);
    float4 v1413 = material[35u + zero];
    float v1419 = 2.0f + mad(v1362, -v1356, -(v1361 * v1355));
    float v1420 = mad(v1363, v1419, v1355);
    float v1421 = mad(v1364, v1419, v1356);
    float4 v1429 = material[3u + zero];
    float v1439 = v1411 ? (v1408 * v1420) : v1420;
    float v1440 = v117 ? input.uv6.x : input.uv8.x;
    float v1442 = v117 ? input.uv6.y : input.uv8.y;
    float v1444 = v117 ? input.uv6.z : input.uv8.z;
    float v1446 = sqrt(max(0.0001f, mad(-v1421, v1421, mad(-v1420, v1420, 1.0f))));
    float v1447 = v1411 ? (v1408 * v1421) : v1421;
    float v1448 = v117 ? input.uv5.x : input.uv7.x;
    float v1450 = v117 ? input.uv5.y : input.uv7.y;
    float v1452 = v117 ? input.uv5.z : input.uv7.z;
    float v1455 = mad(v1446, input.uv4.y, mad(v1447, v1450, v1439 * v1442));
    float v1456 = mad(v1446, input.uv4.x, mad(v1447, v1448, v1439 * v1440));
    float v1457 = mad(v1446, input.uv4.z, mad(v1447, v1452, v1439 * v1444));
    float v1462 = rsqrt(max(mad(v1457, v1457, mad(v1456, v1456, v1455 * v1455)), 1.1754944e-38f));
    float v1463 = v1455 * v1462;
    float v1464 = v1456 * v1462;
    float v1465 = v1457 * v1462;
    float v1486 = saturate(mad(0.5f * saturate(mad(v1357, 2.0f, -1.0f)), v1413.z, mad(v1413.y, saturate((v1357 * (-2.0f)) + 1.0f), saturate(mad(asfloat(v113.x), 1.0f - v1078.w, v1094.y)))));
    float v1489 = saturate(1.0f - mad(-v1465, v147, mad(v1464, -v146, -(v1463 * v142))));
    float v1493 = v1489 * v1489;
    float v1494 = v1493 * v1493;
    float v1497 = mad(v1494 * v1494, v1493 * mad(v1486, v1429.w + 1.0f, -v1486), v1486);
    float4 v1557 = material[5u + zero];
    uint4 v1561 = asuint(material[39u + zero]);
    float2 r1589 = turned(float2(v930, v931), v1561.w);
    float v1589 = r1589.x, v1590 = r1589.y;
    float4 v1592 = material[38u + zero];
    float v1737, v1738, v1739;
    [branch] if ((24.0f == v1592.w) && (24.0f == v1592.z)) {
        v1737 = 0.5f;
        v1738 = 0.0f;
        v1739 = 0.0f;
    } else {
        float v1601 = asfloat(v1561.x);
        float v1607 = mad((v1601 < 0.0f) ? 0.0f : 1.0f, v1601 - v1377.x, v1377.x);
        float v1635 = detailLayer(v1561.y, 16.0f * v1377.y, 42u + zero);
        float v1633 = (v1592.z * input.uv9) * v1589;
        float v1634 = (v1592.w * input.uv9) * v1590;
        float4 v1637 = material[39u + zero];
        Texture2DArray<float4> tex1718 = ResourceDescriptorHeap[textureSlot(v46)];
        float3 d1724 = layerDetail(tex1718, colors, noise, nearest, float2(v1633, v1634), v1635, v1637.z, false);
        float v1724 = d1724.x, v1725 = d1724.y, v1726 = d1724.z;
        float v1729 = v1592.y * v1607;
        v1737 = mad(-0.5f + v1726, v1607, 0.5f);
        v1738 = v1729 * mad(v1725, 2.0f, -1.0f);
        v1739 = v1729 * mad(v1724, 2.0f, -1.0f);
    }
    float v1754 = 2.0f + mad(mad(v1399.x, 2.0f, -1.0f), -v1739, -(mad(v1399.y, 2.0f, -1.0f) * v1738));
    float v1756 = mad(-0.5f + v1399.y, v1754, v1738);
    float v1757 = mad(-0.5f + v1399.x, v1754, v1739);
    bool v1770 = (v1557.y < 1.0f) || (v1557.y > 1.0f);
    float v1772 = sqrt(max(0.0001f, mad(-v1757, v1757, mad(-v1756, v1756, 1.0f))));
    uint v1774 = (shifts >> 2u) & 12u;
    float4 v1785 = camera.Load<float4>(68u + v1774);
    float v1800 = v1770 ? (v1557.y * v1756) : v1756;
    uint4 v1804 = asuint(material[25u + zero]);
    float v1811 = v1770 ? (v1557.y * v1757) : v1757;
    float v1818 = mad(v1772, input.uv4.y, mad(v1811, v118 ? input.uv5.y : input.uv7.y, v1800 * (v118 ? input.uv6.y : input.uv8.y)));
    float v1825 = mad(v1772, input.uv4.x, mad(v1811, v118 ? input.uv5.x : input.uv7.x, v1800 * (v118 ? input.uv6.x : input.uv8.x)));
    float v1826 = mad(v1772, input.uv4.z, mad(v1811, v118 ? input.uv5.z : input.uv7.z, v1800 * (v118 ? input.uv6.z : input.uv8.z)));
    float v1830 = asfloat(v1804.w);
    float v1837 = rsqrt(max(mad(v1826, v1826, mad(v1825, v1825, v1818 * v1818)), 1.1754944e-38f));
    float v1838 = v1818 * v1837;
    float v1839 = v1825 * v1837;
    float v1840 = v1826 * v1837;
    bool v2818 = v1830 == 1.0f;
    bool second = 0.0f != ((v936.z != 0.0f) || (!v948)) ? v1402.w : v1078.w;
    bool dusty = second && (asfloat(v1804.y) == 1.0f) && v2818;
    uint v2841 = 0u;
    float4 v4364 = 0.0f;
    [branch] if (v2818) {
        float v2821 = asfloat(v1804.y);
        [branch] if ((v2821 < 1.0f) || (v2821 > 1.0f)) {
            v2841 = v1804.x;
        } else {
            bool v2826 = 0.15686f <= v1402.w;
            v2841 = asuint((((1.0f >= v1402.w) && v2826) ? saturate(exp2(0.45f * log2(1.1860427f * ((-0.15686f) + v1402.w)))) : (v2826 ? 1.0f : 0.0f)));
        }
        float4 v2882 = material[26u + zero];
        float4 v2885 = view[10u + zero];
        float v2904 = camera.Load<float>((shifts >> 2u) & 12u);
        float v2930 = 1.0f / v2882.y;
        float v2932 = mad(-input.uv3.z, v2885.z, mad(-input.uv3.x, v2885.x, -(v2885.y * input.uv3.y)));
        float v2944 = asfloat(v2841);
        float v2947 = mul0(v2944, v2930);
        float v2949 = max(0.0f, mad(-(input.uv3.z + input.uv3.z), v2885.z, mad(-(input.uv3.x + input.uv3.x), v2885.x, -(v2885.y * (input.uv3.y + input.uv3.y)))) - v2932);
        float v2950 = 1.0f / (128.0f * v2904);
        float v2971 = v2947 * v2947;
        float v2986 = mad(1e+01f, mad(saturate(9.999998f * mad(v2944, v2930, -0.8f)), mad(-v2947, v2947, v2947), v2971), log2(((v1785.x * (0.03141593f * v2947)) * max(0.33333334f * v2949, v2949 * v2949)) * (max(3.5f, v2932) * v2950)));
        [branch] if (dusty) {
            float v2993 = max(0.0f, min(v2986, (1e+01f) * v2971));
            Texture2D<float4> tex4363 = ResourceDescriptorHeap[textureSlot(v38)];
            v4364 = tex4363.SampleLevel(colors, float2(v1064, v1065), v2993);
        }
    }
    float v4715 = dusty ? v4364.w : v1078.w;
    float4 v1966 = material[23u + zero];
    float4 v2019 = view[12u + zero];
    float4 v4729 = material[13u + zero];
    float4 v4733 = material[14u + zero];
    Texture2D<float4> tex4740 = ResourceDescriptorHeap[textureSlot(v82)];
    float4 v4741 = tex4740.Sample(colors, float2(v1064, v1065));
    Texture2D<float4> tex4755 = ResourceDescriptorHeap[textureSlot(v74)];
    float4 v4756 = tex4755.Sample(colors, float2(v4733.x + mad(v4729.z, input.uv0.z, v211 ? mad(v1057, v988, v927) : 0.0f), v4733.y + mad(-v4729.w, 1.0f - input.uv0.w, 1.0f + (v211 ? mad(v1057, v1000, v926) : 0.0f))));
    uint v4971 = (shifts & 3u) << 2u;
    float4 v4982 = weather.Load<float4>(536u + v4971);
    float4 v5014 = ground.SampleLevel(nearest, float2(mad(v4982.x, input.uv3.x - v2019.x, 0.5f), mad(v4982.x, input.uv3.y - v2019.y, 0.5f)), 0.0f);
    bool v5154 = 0.0f < v4715;
    float v5505 = saturate(mad(v4715, 1.2438895f, 1.2438895f * -0.19607f));
    float v5506 = (0.02f <= (1.0f - v1386.w)) ? saturate(1.0f - v4715) : 0.0f;
    float v5511 = ((0.09803922f < v4715) && (0.1764706f > v4715)) ? (0.4f + v5505) : v5505;
    float v5527, v5528;
    [branch] if ((v1830 != 1.0f) || (asfloat(v1804.y) != 1.0f)) {
        v5527 = v5511;
        v5528 = v5506;
    } else {
        float v5514 = (-0.15686275f) + v1402.w;
        float v5516 = saturate(mad(v5514, -1.1860465f, 1.0f));
        v5527 = mad(saturate(1.1860465f * v5514) - v5511, v1047, v5511);
        v5528 = saturate((v5516 * v5516) * v5516) * v5506;
    }
    // The room comes into the picture times v5528 alone. It takes slopes and corner
    // values from the whole quad, so it is left out only where none of the quad's
    // four lanes sees through.
    uint sees = v5528 != 0.0f;
    sees |= QuadReadAcrossX(sees);
    sees |= QuadReadAcrossY(sees);
    float v5464 = 0.0f, v5465 = 0.0f, v5466 = 0.0f, v5467 = 0.0f, v5468 = 0.0f, v5469 = 0.0f;
    float wallX = 0.0f, wallY = 0.0f, wallZ = 0.0f, edgeX = 0.0f, edgeY = 0.0f, edgeZ = 0.0f, v5176 = 0.0f;
    [branch] if (sees != 0u) {
        uint v50 = ids.Load(min(v12.z + 16u, v35) + v34);
        uint v62 = ids.Load(min(v12.z + 28u, v35) + v34);
        uint v78 = ids.Load(min(v12.z + 44u, v35) + v34);
        float3 v1776 = camera.Load<float3>(40u + v1774);
        float3 v1791 = camera.Load<float3>(16u + v1774);
        float3 v1796 = camera.Load<float3>(28u + v1774);
        float v1858 = mad(input.pos.y + input.pos.y, v1785.w, -1.0f);
        float v1868 = mad(input.pos.x + input.pos.x, v1785.z, -1.0f);
        float v1951, v1952, v1953, v1954, v1955, v1956;
        [branch] if ((v1830 < 1.0f) || (v1830 > 1.0f)) {
            v1951 = input.uv3.z;
            v1952 = input.uv3.x;
            v1953 = input.uv3.y;
            v1954 = v1796.z + mad(v1868, v1796.x, -(v1796.y * v1858));
            v1955 = v1776.z + mad(v1868, v1776.x, -(v1776.y * v1858));
            v1956 = v1791.z + mad(v1868, v1791.x, -(v1791.y * v1858));
        } else {
            float v1892 = mad(v147, v1840, mad(v146, v1839, v142 * v1838));
            float4 v1896 = material[24u + zero];
            float v1898 = 1.0f / v1896.w;
            float v1902 = mad(-(v1898 * v1898), mad(-v1892, v1892, 1.0f), 1.0f);
            bool v1904 = 0.0f <= v1902;
            float v1905 = mad(v1892, v1898, sqrt(v1902));
            float v1915 = v1904 ? mad(v1898, v142, -(v1905 * v1838)) : 0.0f;
            float v1916 = v1904 ? mad(v1898, v146, -(v1905 * v1839)) : 0.0f;
            float v1917 = v1904 ? mad(v1898, v147, -(v1905 * v1840)) : 0.0f;
            float v1920 = mad(v1917, input.uv4.z, mad(v1916, input.uv4.x, v1915 * input.uv4.y));
            float v1924 = mad(-(v1896.w * v1896.w), mad(-v1920, v1920, 1.0f), 1.0f);
            bool v1926 = 0.0f <= v1924;
            float v1927 = mad(v1896.w, v1920, sqrt(v1924));
            float v1931 = v1926 ? mad(v1916, v1896.w, -(v1927 * input.uv4.x)) : 0.0f;
            float v1938 = v1926 ? mad(v1915, v1896.w, -(v1927 * input.uv4.y)) : 0.0f;
            float v1939 = v1926 ? mad(v1917, v1896.w, -(v1927 * input.uv4.z)) : 0.0f;
            bool v1944 = abs(mad(v1939, v1939, mad(v1931, v1931, v1938 * v1938))) > 0.0f;
            v1951 = input.uv3.z + input.uv3.z;
            v1952 = input.uv3.x + input.uv3.x;
            v1953 = input.uv3.y + input.uv3.y;
            v1954 = v1944 ? v1938 : v1915;
            v1955 = v1944 ? v1939 : v1917;
            v1956 = v1944 ? v1931 : v1916;
        }
        float v1960 = (2e+01f) * input.color3.w;
        float v1971 = round(v1966.w);
        uint v1984;
        [branch] if ((1.0f < v1971) || (1.0f > v1971)) {
            uint4 v1981 = asuint(material[22u + zero]);
            v1984 = v1981.y;
        } else {
            v1984 = asuint((1.0f - input.uv2.y));
        }
        bool v1985 = 1.0f == v1971;
        uint v1988 = asuint((5.0f * input.color3.y));
        float v2014, v2017;
        uint v2015, v2016;
        [branch] if (v1985) {
            float v2010 = 1.0f - input.uv2.y;
            v2014 = float(int((1u + uint(int(uint(int(round(255.0f * input.color3.x)))) >> 2u))));
            v2015 = asuint(v2010);
            v2016 = v1988;
            v2017 = v2010 * input.uv2.x;
        } else {
            uint4 v1993 = asuint(material[22u + zero]);
            v2014 = 1.0f + round(31.875f * input.color3.x);
            v2015 = v1993.y;
            v2016 = v1993.x;
            v2017 = asfloat(v1993.z) * asfloat(v1993.y);
        }
        uint v2023 = uint(int(((0.025f > (((-0.05f) * trunc(v1960)) + input.color3.w)) ? floor(v1960) : ceil(v1960))));
        float v2024 = v1951 - v2019.z;
        float v2025 = v1953 - v2019.y;
        float v2026 = v1952 - v2019.x;
        float v2027 = asfloat(v2016);
        float v2031 = float(int(v2023));
        float v2032 = float(int(uint(int(v2014))));
        float v2033 = (v2027 * asfloat(v1984)) * v2032;
        float v2034 = asfloat(v2015);
        float4 v2036 = material[21u + zero];
        float v2051 = round(v2036.w);
        float v2052 = v2051 * v2017;
        float v2054 = -input.uv23.x;
        float v2055 = v2052 * v2054;
        float v2058 = -input.uv23.y;
        float v2059 = v2052 * v2058;
        float v2062 = -input.uv23.z;
        float v2063 = v2052 * v2062;
        float v2065 = v2034 * (-0.5f + input.uv1.y);
        float v2067 = v2065 * input.uv23.x;
        float v2068 = v2065 * input.uv23.y;
        float v2069 = v2065 * input.uv23.z;
        float v2070 = (v2031 * (0.5f - input.uv1.x)) * v2034;
        float v2074 = v2034 * v2027;
        float v2075 = v2074 * 0.5f;
        float v2086 = mad(-(v2075 * input.uv4.x), v2032, (v2026 - v2067) + (v2070 * input.uv22.x));
        float v2088 = mad(-(v2075 * input.uv4.y), v2032, (v2025 - v2068) + (v2070 * input.uv22.y));
        float v2090 = mad(-(v2075 * input.uv4.z), v2032, (v2024 - v2069) + (v2070 * input.uv22.z));
        float v2093 = 1.0f - input.uv2.y;
        uint v2094 = asuint(v2093);
        float v2097 = rsqrt(max(mad(v1955, v1955, mad(v1956, v1956, v1954 * v1954)), 1.1754944e-38f));
        uint4 v2101 = asuint(material[22u + zero]);
        float v2109 = v2097 * v1954;
        float v2110 = v2097 * v1956;
        float v2111 = v2097 * v1955;
        float v2116 = -(asfloat(v2101.w) * v2074);
        float v2120 = asfloat((v1985 ? v1988 : v2101.x));
        float v2121 = asfloat((v1985 ? v2094 : v2101.y));
        float v2123 = v2025 + mad(v2116, input.uv4.y, mad(v2070, input.uv22.y, -v2068));
        float v2124 = v2026 + mad(v2116, input.uv4.x, mad(v2070, input.uv22.x, -v2067));
        float v2125 = v2024 + mad(v2116, input.uv4.z, mad(v2070, input.uv22.z, -v2069));
        float v2126 = v2093 * input.uv2.x;
        float v2128 = (-v2088) - v2019.y;
        float v2131 = 1.0f / (v2121 * v2031);
        float v2133 = (-v2090) - v2019.z;
        float v2134 = 1.0f / ((v2120 * v2121) * v2032);
        float v2137 = mul0(input.uv22.x, v2131);
        float v2139 = mul0(input.uv22.y, v2131);
        float v2141 = mul0(input.uv22.z, v2131);
        float v2143 = (-v2086) - v2019.x;
        float v2145 = mul0(input.uv4.z, v2134);
        float v2147 = mul0(input.uv4.y, v2134);
        float v2149 = mul0(input.uv4.x, v2134);
        float v2155 = mad(v2141, v2111, mad(v2139, v2109, v2137 * v2110));
        float v2160 = 1.0f / (v2051 * (v1985 ? v2126 : (asfloat(v2101.y) * asfloat(v2101.z))));
        float v2161 = mad(v2145, v2133, mad(v2147, v2128, v2149 * v2143));
        float v2163 = mul0(v2062, v2160);
        float v2165 = mul0(v2054, v2160);
        float v2167 = mul0(v2058, v2160);
        float v2172 = mad(v2137, v2143, mad(v2139, v2128, v2141 * v2133));
        float v2173 = mad(v2165, v2143, mad(v2167, v2128, v2163 * v2133));
        float v2176 = mad(v2163, v2111, mad(v2167, v2109, v2165 * v2110));
        float v2179 = mad(v2149, v2110, mad(v2147, v2109, v2145 * v2111));
        float v2184 = rsqrt(max(mad(v2176, v2176, mad(v2179, v2179, v2155 * v2155)), 1.1754944e-38f));
        float v2185 = v2184 * v2179;
        float v2186 = v2155 * v2184;
        float v2187 = v2176 * v2184;
        float v2188 = (-0.5f) - v2161;
        float v2189 = 1.0f / v2185;
        float v2192 = mul0(v2188, v2189);
        float v2193 = 0.5f - v2161;
        float v2194 = mad(v2192, v2186, v2172);
        float v2197 = mul0(v2193, v2189);
        float v2198 = 1.0f / v2187;
        float v2199 = 0.5f - v2173;
        float v2200 = mad(v2192, v2187, v2173);
        float v2203 = mad(v2197, v2186, v2172);
        float v2204 = mad(v2197, v2187, v2173);
        float v2205 = mad(v2192, v2185, v2161);
        float v2208 = mad(v2197, v2185, v2161);
        float v2213 = mul0(v2199, v2198);
        float v2214 = (-0.5f) - v2173;
        float v2217 = mad(v2213, v2185, v2161);
        float v2220 = mul0(v2214, v2198);
        float v2221 = 1.0f / v2186;
        float v2222 = 0.5f - v2172;
        float v2223 = mad(v2213, v2186, v2172);
        float v2226 = mad(v2220, v2185, v2161);
        float v2227 = mad(v2220, v2186, v2172);
        float v2234 = mul0(v2222, v2221);
        float v2235 = (-0.5f) - v2172;
        float v2238 = mad(v2234, v2185, v2161);
        float v2241 = mul0(v2235, v2221);
        float v2242 = mad(v2234, v2187, v2173);
        float v2245 = mad(v2241, v2185, v2161);
        float v2246 = mad(v2241, v2187, v2173);
        bool v2253 = (abs(v2200) < 0.5f) && (abs(v2194) < 0.5f);
        bool v2254 = (abs(v2204) < 0.5f) && (abs(v2203) < 0.5f);
        bool v2255 = (abs(v2223) < 0.5f) && (abs(v2217) < 0.5f);
        bool v2256 = (abs(v2227) < 0.5f) && (abs(v2226) < 0.5f);
        bool v2257 = (abs(v2242) < 0.5f) && (abs(v2238) < 0.5f);
        bool v2258 = (abs(v2246) < 0.5f) && (abs(v2245) < 0.5f);
        uint v2396;
        float v2397, v2398, v2399, v2400, v2401, v2402, v2403, v2404;
        [branch] if (v2258 || (v2257 || (v2256 || (v2255 || (v2254 || v2253))))) {
            float v2266 = v2034 * v2031;
            float v2267 = v2033 * input.uv4.x;
            float v2268 = v2033 * input.uv4.y;
            float v2269 = v2033 * input.uv4.z;
            float v2270 = v2266 * input.uv22.x;
            float v2271 = v2266 * input.uv22.y;
            float v2272 = v2266 * input.uv22.z;
            float v2273 = mad(v2213, v2187, v2173);
            float v2274 = mad(v2220, v2187, v2173);
            float v2275 = mad(v2234, v2186, v2172);
            float v2276 = mad(v2241, v2186, v2172);
            float v2280 = v2258 ? min(3.402823466e+38f, v2241) : (3.402823466e+38f);
            float v2282 = v2258 ? max(-3.402823466e+38f, v2241) : (-3.402823466e+38f);
            bool v2283 = v2258 && ((-3.402823466e+38f) < v2241);
            bool v2285 = v2258 && ((3.402823466e+38f) > v2241);
            float v2295 = v2257 ? min(v2234, v2280) : v2280;
            float v2297 = v2257 ? max(v2234, v2282) : v2282;
            bool v2298 = v2257 && (v2234 > v2282);
            bool v2300 = v2257 && (v2234 < v2280);
            float v2310 = v2256 ? min(v2220, v2295) : v2295;
            float v2312 = v2256 ? max(v2220, v2297) : v2297;
            bool v2313 = v2256 && (v2220 > v2297);
            bool v2315 = v2256 && (v2220 < v2295);
            float v2325 = v2255 ? min(v2213, v2310) : v2310;
            float v2327 = v2255 ? max(v2213, v2312) : v2312;
            bool v2328 = v2255 && (v2213 > v2312);
            bool v2330 = v2255 && (v2213 < v2310);
            bool v2343 = v2254 && (v2197 > v2327);
            bool v2345 = v2254 && (v2197 < v2325);
            bool v2354 = v2253 && (v2192 > (v2254 ? max(v2197, v2327) : v2327));
            bool v2356 = v2253 && (v2192 < (v2254 ? min(v2197, v2325) : v2325));
            float v2357 = v2356 ? v2205 : (v2345 ? v2208 : (v2330 ? v2217 : (v2315 ? v2226 : (v2300 ? v2238 : (v2285 ? v2245 : 0.0f)))));
            float v2358 = v2356 ? v2194 : (v2345 ? v2203 : (v2330 ? v2223 : (v2315 ? v2227 : (v2300 ? v2275 : (v2285 ? v2276 : 0.0f)))));
            float v2359 = v2356 ? v2200 : (v2345 ? v2204 : (v2330 ? v2273 : (v2315 ? v2274 : (v2300 ? v2242 : (v2285 ? v2246 : 0.0f)))));
            float v2360 = v2354 ? v2205 : (v2343 ? v2208 : (v2328 ? v2217 : (v2313 ? v2226 : (v2298 ? v2238 : (v2283 ? v2245 : 0.0f)))));
            float v2361 = v2354 ? v2194 : (v2343 ? v2203 : (v2328 ? v2223 : (v2313 ? v2227 : (v2298 ? v2275 : (v2283 ? v2276 : 0.0f)))));
            float v2362 = v2354 ? v2200 : (v2343 ? v2204 : (v2328 ? v2273 : (v2313 ? v2274 : (v2298 ? v2242 : (v2283 ? v2246 : 0.0f)))));
            float v2373 = mad(v2359, v2059, mad(v2358, v2271, mad(v2357, v2268, v2088)));
            float v2374 = mad(v2362, v2059, mad(v2361, v2271, mad(v2360, v2268, v2088)));
            float v2377 = mad(v2359, v2055, mad(v2358, v2270, mad(v2357, v2267, v2086)));
            float v2378 = v2019.y + v2373;
            float v2379 = v2019.y + v2374;
            float v2380 = mad(v2362, v2055, mad(v2361, v2270, mad(v2360, v2267, v2086)));
            float v2381 = mad(v2359, v2063, mad(v2358, v2272, mad(v2357, v2269, v2090)));
            float v2382 = mad(v2362, v2063, mad(v2361, v2272, mad(v2360, v2269, v2090)));
            float v2383 = v2019.x + v2377;
            float v2385 = v2019.x + v2380;
            float v2387 = v2019.z + v2381;
            float v2389 = v2019.z + v2382;
            v2396 = (v2354 ? 0u : (v2343 ? 1u : (v2328 ? 2u : (v2313 ? 3u : (v2298 ? 4u : (v2283 ? 5u : 6u))))));
            v2397 = v2381;
            v2398 = v2382;
            v2399 = v2377;
            v2400 = v2373;
            v2401 = v2380;
            v2402 = v2374;
            v2403 = sqrt(mad(v2387, v2387, mad(v2383, v2383, v2378 * v2378)));
            v2404 = sqrt(mad(v2389, v2389, mad(v2385, v2385, v2379 * v2379)));
        } else {
            v2396 = 6u;
            v2397 = 0.0f;
            v2398 = 0.0f;
            v2399 = 0.0f;
            v2400 = 0.0f;
            v2401 = 0.0f;
            v2402 = 0.0f;
            v2403 = 0.0f;
            v2404 = 0.0f;
        }
        float v2406 = -v2019.z;
        float v2407 = v2406 - v2125;
        float v2408 = v2401 - v2086;
        float v2412 = v2402 - v2088;
        float v2413 = v2398 - v2090;
        float v2414 = -v2019.y;
        float v2415 = v2414 - v2123;
        float v2417 = (-v2019.x) - v2124;
        float4 v2431 = material[21u + zero];
        float v2434 = mad(v2413, input.uv22.z, mad(v2412, input.uv22.y, v2408 * input.uv22.x));
        float v2435 = mad(v2413, input.uv4.z, mad(v2412, input.uv4.y, v2408 * input.uv4.x));
        float v2437 = mad(v2149, v2019.x, -mad(v2414, v2147, mad(v2406, v2145, mad(-v2124, v2149, mad(-v2123, v2147, -(v2125 * v2145))))));
        float v2439 = mad(-v2408, input.uv23.x, mad(-v2412, input.uv23.y, -(input.uv23.z * v2413)));
        float v2442 = mul0(v2437, v2189);
        uint v2450 = uint(int(round(v2431.z)));
        float v2451 = mad(v2137, v2417, mad(v2139, v2415, mad(v2141, v2407, v2186 * v2442)));
        float v2452 = mad(v2165, v2417, mad(v2167, v2415, mad(v2163, v2407, v2187 * v2442)));
        uint v2461;
        [branch] if (int(v2450) < int(1u)) {
            v2461 = uint(max(int(1u), int((v2450 + v2023) - 1u)));
        } else {
            v2461 = v2023 * v2450;
        }
        float v2464 = (0u != v2461) ? float(int(v2461)) : 1.0f;
        float v2466 = 1.0f / v2464;
        uint4 v2469 = asuint(material[22u + zero]);
        float v2473 = asfloat((v1985 ? v2094 : v2469.y));
        float v2475 = (v2031 * v2473) * 0.5f;
        float v2478 = mul0(v2475, v2466);
        float v2549;
        [branch] if (0.0f == mad(-2.0f, trunc(0.5f * v2464), v2464)) {
            float v2501 = v2478 + v2478;
            uint v2502 = asuint(v2501);
            float v2504 = 1.0f / v2501;
            uint v2505 = asuint(v2504);
            uint v2507 = (v2502 & 0x7fffffu) | 0x800000u;
            uint v2524 = v2505 - uint(int(round(float(int((v2507 * ((v2505 & 0x7fffffu) | 0x800000u)))) * ((asfloat(v2505 & 0x7fffffffu) * asfloat(v2502 & 0x7f800000u)) * (1.1920929e-07f)))));
            uint v2528 = (v2507 * ((v2524 & 0x7fffffu) | 0x800000u)) << 1u;
            float v2537 = asfloat((((((v2502 >> 23u) & 0xffu) - 1u) <= 250u) ? ((v2524 - ((int(v2528) > int(v2507)) ? 1u : 0u)) + ((int(v2528) < int((0u - v2507))) ? 1u : 0u)) : v2505));
            float v2541 = mad(-trunc(v2434 * v2537), v2501, v2434);
            v2549 = mad((0.0f > v2434) ? mad(v2541, v2537, 1.0f) : (mul0(v2541, v2537)), 2.0f, -1.0f);
        } else {
            float v2481 = 1.0f / v2478;
            float v2484 = mul0(v2434, v2481);
            v2549 = (v2484 - float(int(((((-1.0f) > v2484) ? uint(int(ceil((v2484 + (-1.0f)) * 0.5f))) : ((1.0f < v2484) ? uint(int(floor((v2484 + 1.0f) * 0.5f))) : 0u)) << 1u))));
        }
        float v2553 = (4u != v2396) ? ((5u != v2396) ? v2549 : (-1.0f)) : 1.0f;
        float v2566;
        [branch] if (v1985) {
            v2566 = float(int((1u + uint(int(uint(int(round(255.0f * input.color3.x)))) >> 2u))));
        } else {
            v2566 = 1.0f + round(31.875f * input.color3.x);
        }
        uint v2567 = uint(int(v2566));
        float v2570 = (0u != v2567) ? float(int(v2567)) : 1.0f;
        float v2646;
        [branch] if (0.0f == mad(-2.0f, trunc(0.5f * v2570), v2570)) {
            float v2598 = v2120 * v2473;
            uint v2599 = asuint(v2598);
            float v2601 = 1.0f / v2598;
            uint v2602 = asuint(v2601);
            uint v2604 = (v2599 & 0x7fffffu) | 0x800000u;
            uint v2621 = v2602 - uint(int(round(float(int((v2604 * ((v2602 & 0x7fffffu) | 0x800000u)))) * ((asfloat(v2602 & 0x7fffffffu) * asfloat(v2599 & 0x7f800000u)) * (1.1920929e-07f)))));
            uint v2625 = (v2604 * ((v2621 & 0x7fffffu) | 0x800000u)) << 1u;
            float v2634 = asfloat((((((v2599 >> 23u) & 0xffu) - 1u) <= 250u) ? ((v2621 - ((int(v2625) > int(v2604)) ? 1u : 0u)) + ((int(v2625) < int((0u - v2604))) ? 1u : 0u)) : v2602));
            float v2638 = mad(-trunc(v2435 * v2634), v2598, v2435);
            v2646 = mad((0.0f > v2435) ? mad(v2638, v2634, 1.0f) : (mul0(v2638, v2634)), 2.0f, -1.0f);
        } else {
            float v2578 = 1.0f / ((0.5f * v2473) * v2120);
            float v2581 = mul0(v2435, v2578);
            v2646 = (v2581 - float(int(((((-1.0f) > v2581) ? uint(int(ceil((v2581 + (-1.0f)) * 0.5f))) : ((1.0f < v2581) ? uint(int(floor((v2581 + 1.0f) * 0.5f))) : 0u)) << 1u))));
        }
        uint v2647 = uint(int(v2051));
        float v2648 = float(int(v2647));
        float v2651 = (0u != v2647) ? v2648 : 1.0f;
        float4 v2656 = material[22u + zero];
        float v2661 = (1u != v2396) ? ((0u != v2396) ? v2646 : (-1.0f)) : 1.0f;
        float v2664 = v2656.y * v2656.z;
        float v2736;
        [branch] if (abs(mad(-2.0f, trunc(0.5f * v2651), v2651)) > 0.0f) {
            float v2716 = 1.0f / (0.5f * (v1985 ? v2126 : v2664));
            float v2719 = mul0(v2439, v2716);
            v2736 = (v2719 - float(int(((((-1.0f) > v2719) ? uint(int(ceil((v2719 + (-1.0f)) * 0.5f))) : ((1.0f < v2719) ? uint(int(floor((v2719 + 1.0f) * 0.5f))) : 0u)) << 1u))));
        } else {
            float v2666 = v1985 ? v2126 : v2664;
            float v2667 = 1.0f / v2666;
            uint v2668 = asuint(v2666);
            uint v2669 = asuint(v2667);
            uint v2671 = (v2668 & 0x7fffffu) | 0x800000u;
            uint v2688 = v2669 - uint(int(round(float(int((v2671 * ((v2669 & 0x7fffffu) | 0x800000u)))) * ((asfloat(v2669 & 0x7fffffffu) * asfloat(v2668 & 0x7f800000u)) * (1.1920929e-07f)))));
            uint v2692 = (v2671 * ((v2688 & 0x7fffffu) | 0x800000u)) << 1u;
            float v2701 = asfloat((((((v2668 >> 23u) & 0xffu) - 1u) <= 250u) ? ((v2688 - ((int(v2692) > int(v2671)) ? 1u : 0u)) + ((int(v2692) < int((0u - v2671))) ? 1u : 0u)) : v2669));
            float v2706 = mad(-trunc(v2439 * v2701), v2666, v2439);
            v2736 = mad((0.0f > v2439) ? mad(v2706, v2701, 1.0f) : (mul0(v2706, v2701)), 2.0f, -1.0f);
        }
        float v2740 = (3u != v2396) ? ((2u != v2396) ? v2736 : 1.0f) : (-1.0f);
        float v2751;
        [branch] if (v1985) {
            v2751 = float((3u & uint(int(round(255.0f * input.color3.x)))));
        } else {
            v2751 = round(3.0f * input.color3.y);
        }
        uint v2755 = uint(int(v2751));
        float v2757 = v2648 * (0.5f - v2452);
        float v2758 = float(int(v2755));
        float v2759 = frac(float(int(v2461)) * (0.5f + v2451));
        float v2761 = belowOne(v2759);
        float v2765 = mad(0.25f, v2758, -trunc(0.25f * v2758));
        float v2768 = (v2765 - round(v2765)) * 6.2831855f;
        float v2769 = sin(v2768);
        float v2772 = frac(v2757);
        float v2775 = cos(v2768);
        uint v2778 = uint(int(round(255.0f * input.color3.z)));
        float v2783 = mad(v2775, v2661, -(v2769 * v2553));
        float v2784 = mad(v2769, v2661, v2775 * v2553);
        float v2786 = mad(v2775, v2435, -(v2769 * v2434));
        float v2787 = mad(v2769, v2435, v2775 * v2434);
        uint v2813, v2814, v2815;
        [branch] if (255u != v2778) {
            uint v2801 = uint(int(floor((int(151u) > int(v2778)) ? float(int(v2778) / 15) : 9.0f)));
            uint v2803 = v2801 + (v2801 >> 31u);
            v2813 = 0u;
            v2814 = uint(int((1.0f + float(int(uint(int(v2803) >> 1u))))));
            v2815 = (1u == (v2801 - (0xfffffffeu & v2803))) ? 1u : 0u;
        } else {
            v2813 = 0xffffffffu;
            v2814 = 0u;
            v2815 = 0u;
        }
        float v2994;
        [branch] if (v2818) {
            float4 v2885 = view[10u + zero];
            float v2950 = 1.0f / (128.0f * camera.Load<float>((shifts >> 2u) & 12u));
            float v2842 = asfloat(v1804.z);
            uint v2862;
            [branch] if ((v2842 < 1.0f) || (v2842 > 1.0f)) {
                v2862 = v2841;
            } else {
                bool v2847 = 0.0f <= v1497;
                v2862 = asuint(saturate((((1.0f >= v1497) && v2847) ? saturate(exp2(0.45f * log2(v1497))) : (v2847 ? 1.0f : 0.0f)) + asfloat(v2841)));
            }
            float v2867 = trunc(0.03125f * v2400);
            float v2868 = trunc(0.03125f * v2402);
            float v2869 = trunc(0.03125f * v2401);
            float v2870 = trunc(0.03125f * v2399);
            uint4 v2876 = asuint(view[13u + zero]);
            float v2891 = float(int(v2876.w) >> 16);
            float v2892 = asfloat(v2876.y);
            float v2895 = asfloat(v2876.x);
            float v2900 = float(int(v2876.w << 16u) >> 16);
            float v2921 = asfloat(v2876.z);
            float v2936 = mad(-(v2397 - v2921), v2885.z, mad(-mad(32.0f, v2870 - v2900, mad(-32.0f, v2870, v2399) - v2895), v2885.x, -(v2885.y * mad(32.0f, v2867 - v2891, mad(-32.0f, v2867, v2400) - v2892))));
            float v2938 = mad(-(v2398 - v2921), v2885.z, mad(-mad(32.0f, v2869 - v2900, mad(-32.0f, v2869, v2401) - v2895), v2885.x, -(v2885.y * mad(32.0f, v2868 - v2891, mad(-32.0f, v2868, v2402) - v2892))));
            float v2939 = asfloat(v2862);
            float v2951 = max(0.0f, v2938 - v2936);
            float v2973 = v2939 * v2939;
            float v2987 = mad(1e+01f, mad(saturate(9.999998f * ((-0.8f) + v2939)), mad(-v2939, v2939, v2939), v2973), log2(((v1785.x * (0.03141593f * v2939)) * max(0.33333334f * v2951, v2951 * v2951)) * (max(3.5f, v2936) * v2950)));
            v2994 = max(0.0f, min(v2987, (1e+01f) * v2973));
        } else {
            v2994 = 0.0f;
        }
        float v2997 = float(int(v2461)) * (0.5f + v2451);
        float v2998 = (belowOne(v2772)) * 0.5f;
        float v3005 = mad(float((1u ^ v2815)), v2761, float(v2815) * (1.0f - v2761)) * 0.5f;
        float v3006 = ddx_fine(v2997);
        float v3007 = QuadReadLaneAt(v3006, 0u);
        float v3008 = ddx_fine(v2757);
        float v3009 = QuadReadLaneAt(v3008, 0u);
        float v3010 = ddy_fine(v2997);
        float v3011 = QuadReadLaneAt(v3010, 0u);
        float v3012 = ddy_fine(v2757);
        float v3013 = QuadReadLaneAt(v3012, 0u);
        bool v3014 = 2u == v2814;
        float v3016 = v3014 ? (0.5f + v3005) : v3005;
        float v3028, v3029;
        [branch] if (v3014) {
            v3028 = v3016;
            v3029 = v2998;
        } else {
            bool v3018 = 3u == v2814;
            float v3019 = 0.5f + v2998;
            bool v3020 = int(3u) < int(v2814);
            v3028 = v3018 ? v3016 : (v3020 ? (0.5f + v3016) : v3016);
            v3029 = v3018 ? v3019 : (v3020 ? v3019 : v2998);
        }
        float v3051, v3052, v3053, v3054;
        [branch] if (v2818) {
            Texture2D<float4> tex3044 = ResourceDescriptorHeap[textureSlot(v62)];
            float4 v3045 = tex3044.SampleGrad(surface, float2(v3028, v3029), float2(v3007, v3009), float2(v3011, v3013), int2(0, 0), v2994);
            v3051 = v3045.x;
            v3052 = v3045.y;
            v3053 = v3045.z;
            v3054 = v3045.w;
        } else {
            Texture2D<float4> tex3034 = ResourceDescriptorHeap[textureSlot(v62)];
            float4 v3035 = tex3034.SampleGrad(surface, float2(v3028, v3029), float2(v3007, v3009), float2(v3011, v3013));
            v3051 = v3035.x;
            v3052 = v3035.y;
            v3053 = v3035.z;
            v3054 = v3035.w;
        }
        bool v3059 = (abs(v2452) < 0.5f) && (abs(v2451) < 0.5f);
        bool v3064 = (!v3059) || (0xffffffffu == v2813);
        float v3065 = v3064 ? 0.0f : v3054;
        TextureCube<float4> tex3069 = ResourceDescriptorHeap[textureSlot(v50)];
        float4 v3088 = tex3069.SampleLevel(corner, float3(-0.99f, -0.99f, -1.0f), 0.0f);
        uint v3146;
        [branch] if ((0.01f > abs((-0.4335f) + v3088.z)) && ((0.01f > abs((-0.4335f) + v3088.y)) && (0.01f > abs((-0.4335f) + v3088.x)))) {
            v3146 = 0u;
        } else {
            uint v3140;
            [branch] if ((0.01f > abs((-0.20898f) + v3088.z)) && ((0.01f > abs((-0.20898f) + v3088.y)) && (0.01f > abs((-0.20898f) + v3088.x)))) {
                v3140 = 0xffffffffu;
            } else {
                [branch] if ((0.01f > abs((-0.03f) + v3088.z)) && ((0.01f > abs((-0.03f) + v3088.y)) && (0.01f > abs((-0.03f) + v3088.x)))) {
                    v3140 = 0xfffffffeu;
                } else {
                    v3140 = ((0.01f > v3088.z) && ((0.01f > v3088.y) && (0.01f > v3088.x))) ? 0xfffffffdu : 0u;
                }
            }
            uint v3141 = WaveReadLaneFirst(v3140);
            bool v3142 = IsHelperLane();
            v3146 = v3142 ? v3140 : v3141;
        }
        float v3148 = abs(v2783);
        float v3149 = abs(v2784);
        float v3150 = abs(v2740);
        bool v3151 = v3150 >= v3148;
        bool v3152 = v3150 >= v3149;
        bool v3153 = v3151 && v3152;
        bool v3154 = v3149 >= v3148;
        bool v3158 = v2740 < 0.0f;
        bool v3159 = v2783 < 0.0f;
        float v3161 = -v2740;
        float v3162 = v3158 ? (-v2783) : v2783;
        float v3163 = v3159 ? v2740 : v3161;
        float v3165 = v3153 ? v3162 : (v3154 ? v2783 : v3163);
        bool v3166 = v2784 < 0.0f;
        float v3167 = -v2784;
        float v3168 = v3166 ? v3161 : v2740;
        float v3170 = v3153 ? v3167 : (v3154 ? v3168 : v3167);
        float v3171 = v3158 ? 5.0f : 4.0f;
        float v3172 = v3166 ? 3.0f : 2.0f;
        float v3173 = v3159 ? 1.0f : 0.0f;
        float v3175 = v3153 ? v3171 : (v3154 ? v3172 : v3173);
        float v3176 = ddx_fine(v2786);
        float v3177 = QuadReadLaneAt(v3176, 0u);
        float v3178 = ddx_fine(v2787);
        float v3179 = QuadReadLaneAt(v3178, 0u);
        float v3180 = ddx_fine(v2439);
        float v3181 = QuadReadLaneAt(v3180, 0u);
        float v3182 = ddy_fine(v2786);
        float v3183 = QuadReadLaneAt(v3182, 0u);
        float v3184 = ddy_fine(v2439);
        float v3185 = QuadReadLaneAt(v3184, 0u);
        float v3186 = ddy_fine(v2787);
        float v3187 = QuadReadLaneAt(v3186, 0u);
        float v3188 = abs((v3153 ? v2740 : (v3154 ? v2784 : v2783)) * 2.0f);
        float v3189 = v3188 * 0.5f;
        float v3190 = abs(v3177);
        float v3191 = abs(v3179);
        float v3192 = abs(v3181);
        bool v3195 = (v3192 >= v3190) && (v3192 >= v3191);
        bool v3196 = v3191 >= v3190;
        float v3200 = float(int(v3146)) + v2994;
        float v3201 = 1.0f / v3188;
        float v3202 = abs(v3183);
        float v3203 = abs(v3187);
        float v3204 = abs(v3185);
        bool v3207 = (v3204 >= v3202) && (v3204 >= v3203);
        bool v3208 = v3203 >= v3202;
        float v3213 = 0.5f * ((v3195 ? v3181 : (v3196 ? v3179 : v3177)) * 2.0f);
        float v3217 = -v3181;
        float v3221 = v3195 ? ((v3181 < 0.0f) ? (-v3177) : v3177) : (v3196 ? v3177 : ((v3177 < 0.0f) ? v3181 : v3217));
        float v3223 = -v3179;
        float v3226 = v3195 ? v3223 : (v3196 ? ((v3179 < 0.0f) ? v3217 : v3181) : v3223);
        float v3227 = 0.5f * ((v3207 ? v3185 : (v3208 ? v3187 : v3183)) * 2.0f);
        float v3231 = -v3185;
        float v3235 = v3207 ? ((v3185 < 0.0f) ? (-v3183) : v3183) : (v3208 ? v3183 : ((v3183 < 0.0f) ? v3185 : v3231));
        float v3239 = -v3187;
        float v3242 = v3207 ? v3239 : (v3208 ? ((v3187 < 0.0f) ? v3231 : v3185) : v3239);
        float v3245 = 1.0f / (v3189 * v3189);
        float v3255 = (v3165 * v3201) + 1.5f;
        float v3261 = (v3170 * v3201) + 1.5f;
        float v3262 = (0.5f * mad(v3189, v3221, -(v3165 * v3213))) * v3245;
        float v3263 = (0.5f * mad(v3189, v3226, -(v3170 * v3213))) * v3245;
        float v3264 = (0.5f * mad(v3189, v3235, -(v3165 * v3227))) * v3245;
        float v3265 = (0.5f * mad(v3189, v3242, -(v3170 * v3227))) * v3245;
        Ray ray;
        ray.v2461 = v2461;
        ray.v2473 = v2473;
        ray.v2740 = v2740;
        ray.v2755 = v2755;
        ray.v2783 = v2783;
        ray.v2784 = v2784;
        ray.v2786 = v2786;
        ray.v2787 = v2787;
        ray.v2818 = v2818;
        ray.v3148 = v3148;
        ray.v3149 = v3149;
        ray.v3150 = v3150;
        ray.v3151 = v3151;
        ray.v3152 = v3152;
        ray.v3158 = v3158;
        ray.v3162 = v3162;
        ray.v3163 = v3163;
        ray.v3168 = v3168;
        ray.v3171 = v3171;
        ray.v3172 = v3172;
        ray.v3173 = v3173;
        ray.v3175 = v3175;
        ray.v3200 = v3200;
        ray.v3213 = v3213;
        ray.v3221 = v3221;
        ray.v3226 = v3226;
        ray.v3227 = v3227;
        ray.v3235 = v3235;
        ray.v3242 = v3242;
        ray.v3255 = v3255;
        ray.v3261 = v3261;
        ray.v3262 = v3262;
        ray.v3263 = v3263;
        ray.v3264 = v3264;
        ray.v3265 = v3265;
        TextureCube<float4> walls = ResourceDescriptorHeap[textureSlot(v78)];
        TextureCube<float4> depths = ResourceDescriptorHeap[textureSlot(v50)];
        float3 wallColor = roomColor(walls, surface, ray), depthColor = roomColor(depths, surface, ray);
        float v3802 = wallColor.x, v3803 = wallColor.y, v3804 = wallColor.z;
        float v4339 = depthColor.x, v4340 = depthColor.y, v4341 = depthColor.z;
        float v5075 = 1.0f / v1966.y;
        uint4 v5093 = asuint(material[22u + zero]);
        float v5119 = saturate(mul0(v3065, unsignedInf(v5075)));
        float v5135 = 1.0f / v1966.z;
        float v5137 = 1.0f - v5119;
        float v5139 = v5119 * (v3064 ? 0.0f : v3051);
        float v5140 = v5119 * (v3064 ? 0.0f : v3052);
        float v5141 = v5119 * (v3064 ? 0.0f : v3053);
        float v5149 = weather.Load<float>(996u + v4971);
        float4 v5152 = material[24u + zero];
        float v5155 = unsignedInf(v5135);
        float v5158 = saturate(mad(-v5155, v2404 - v2403, 1.0f));
        float v5162 = v5152.y * (((v1966.y < v3065) ? mad(exp2(22.9598f * v3065), 1.156223e-05f, 0.9661614f) : 1.0f) * v5119);
        float v5163 = -(asfloat(v5093.w) * asfloat((v1985 ? v2094 : v5093.y)));
        float v5168 = saturate((mul0(v5163, v5155)) + 1.0f);
        float v5170 = (-0.025f) + v5149;
        float v5171 = mad(v5137, v3802, v5162);
        float v5172 = mad(v5137, v3803, v5162);
        float v5174 = mad(v5137, v3804, v5162);
        float v5175 = mad(v5158 * v5158, v5170, 0.025f);
        v5176 = mad(v5168 * v5168, v5170, 0.025f);
        float v5183 = mad(v5137, v4339, v5139);
        float v5184 = mad(v5137, v4340, v5140);
        float v5185 = mad(v5137, v4341, v5141);
        [branch] if (v5154 && v3059) {
            bool v5191 = 0.1f > (0.5f - v2452);
            bool v5192 = 0.1f > (0.5f + v2451);
            bool v5193 = v5192 && v5191;
            float v5225, v5226, v5227, v5228, v5229, v5230;
            [branch] if (v5193) {
                float v5198 = mad(-1e+01f, 0.5f + v2451, 1.0f);
                float v5202 = mad(-1e+01f, 0.5f - v2452, 1.0f);
                float v5203 = mad(v3802 - v5171, v5198, v5171);
                float v5204 = mad(v3803 - v5172, v5198, v5172);
                float v5207 = mad(v3804 - v5174, v5198, v5174);
                float v5210 = mad(v4339 - v5183, v5198, v5183);
                float v5211 = mad(v4340 - v5184, v5198, v5184);
                float v5213 = mad(v4341 - v5185, v5198, v5185);
                v5225 = mad(v4339 - v5210, v5202, v5210);
                v5226 = mad(v4340 - v5211, v5202, v5211);
                v5227 = mad(v4341 - v5213, v5202, v5213);
                v5228 = mad(v3802 - v5203, v5202, v5203);
                v5229 = mad(v3803 - v5204, v5202, v5204);
                v5230 = mad(v3804 - v5207, v5202, v5207);
            } else {
                v5225 = v5183;
                v5226 = v5184;
                v5227 = v5185;
                v5228 = v5171;
                v5229 = v5172;
                v5230 = v5174;
            }
            [branch] if (v5193) {
                v5464 = v5225;
                v5465 = v5226;
                v5466 = v5227;
                v5467 = v5228;
                v5468 = v5229;
                v5469 = v5230;
            } else {
                bool v5234 = 0.9f < (0.5f - v2452);
                bool v5235 = 0.9f < (0.5f + v2451);
                bool v5236 = v5235 && v5234;
                float v5268, v5269, v5270, v5271, v5272, v5273;
                [branch] if (v5236) {
                    float v5244 = mad(-1e+01f, 0.5f - v2451, 1.0f);
                    float v5248 = mad(-1e+01f, 0.5f + v2452, 1.0f);
                    float v5249 = mad(v3802 - v5228, v5244, v5228);
                    float v5250 = mad(v3803 - v5229, v5244, v5229);
                    float v5251 = mad(v3804 - v5230, v5244, v5230);
                    float v5252 = mad(v4339 - v5225, v5244, v5225);
                    float v5253 = mad(v4341 - v5227, v5244, v5227);
                    float v5255 = mad(v4340 - v5226, v5244, v5226);
                    v5268 = mad(v4339 - v5252, v5248, v5252);
                    v5269 = mad(v4340 - v5255, v5248, v5255);
                    v5270 = mad(v4341 - v5253, v5248, v5253);
                    v5271 = mad(v3802 - v5249, v5248, v5249);
                    v5272 = mad(v3803 - v5250, v5248, v5250);
                    v5273 = mad(v3804 - v5251, v5248, v5251);
                } else {
                    v5268 = v5225;
                    v5269 = v5226;
                    v5270 = v5227;
                    v5271 = v5228;
                    v5272 = v5229;
                    v5273 = v5230;
                }
                [branch] if (v5236) {
                    v5464 = v5268;
                    v5465 = v5269;
                    v5466 = v5270;
                    v5467 = v5271;
                    v5468 = v5272;
                    v5469 = v5273;
                } else {
                    bool v5276 = v5192 || (!v5191);
                    float v5310, v5311, v5312, v5313, v5314, v5315;
                    [branch] if (v5235 ? (v5234 || v5276) : true) {
                        v5310 = v5268;
                        v5311 = v5269;
                        v5312 = v5270;
                        v5313 = v5271;
                        v5314 = v5272;
                        v5315 = v5273;
                    } else {
                        float v5286 = mad(-1e+01f, 0.5f - v2451, 1.0f);
                        float v5289 = mad(-1e+01f, 0.5f - v2452, 1.0f);
                        float v5290 = mad(v3802 - v5271, v5286, v5271);
                        float v5291 = mad(v3803 - v5272, v5286, v5272);
                        float v5292 = mad(v3804 - v5273, v5286, v5273);
                        float v5293 = mad(v4339 - v5268, v5286, v5268);
                        float v5294 = mad(v4340 - v5269, v5286, v5269);
                        float v5295 = mad(v4341 - v5270, v5286, v5270);
                        v5310 = mad(v4339 - v5293, v5289, v5293);
                        v5311 = mad(v4340 - v5294, v5289, v5294);
                        v5312 = mad(v4341 - v5295, v5289, v5295);
                        v5313 = mad(v3802 - v5290, v5289, v5290);
                        v5314 = mad(v3803 - v5291, v5289, v5291);
                        v5315 = mad(v3804 - v5292, v5289, v5292);
                    }
                    bool v5316 = v5234 || v5191;
                    [branch] if (v5235 && v5316) {
                        v5464 = v5310;
                        v5465 = v5311;
                        v5466 = v5312;
                        v5467 = v5313;
                        v5468 = v5314;
                        v5469 = v5315;
                    } else {
                        bool v5319 = v5234 && v5192;
                        float v5353, v5354, v5355, v5356, v5357, v5358;
                        [branch] if (v5235 || (v5319 ? v5191 : true)) {
                            v5353 = v5310;
                            v5354 = v5311;
                            v5355 = v5312;
                            v5356 = v5313;
                            v5357 = v5314;
                            v5358 = v5315;
                        } else {
                            float v5324 = mad(-1e+01f, 0.5f + v2451, 1.0f);
                            float v5329 = mad(v3802 - v5313, v5324, v5313);
                            float v5330 = mad(v3803 - v5314, v5324, v5314);
                            float v5333 = mad(v3804 - v5315, v5324, v5315);
                            float v5335 = mad(-1e+01f, 0.5f + v2452, 1.0f);
                            float v5336 = mad(v4339 - v5310, v5324, v5310);
                            float v5337 = mad(v4340 - v5311, v5324, v5311);
                            float v5339 = mad(v4341 - v5312, v5324, v5312);
                            v5353 = mad(v4339 - v5336, v5335, v5336);
                            v5354 = mad(v4340 - v5337, v5335, v5337);
                            v5355 = mad(v4341 - v5339, v5335, v5339);
                            v5356 = mad(v3802 - v5329, v5335, v5329);
                            v5357 = mad(v3803 - v5330, v5335, v5330);
                            v5358 = mad(v3804 - v5333, v5335, v5333);
                        }
                        [branch] if (v5235 ? v5316 : v5319) {
                            v5464 = v5353;
                            v5465 = v5354;
                            v5466 = v5355;
                            v5467 = v5356;
                            v5468 = v5357;
                            v5469 = v5358;
                        } else {
                            float v5379, v5380, v5381, v5382, v5383, v5384;
                            [branch] if (v5235 || v5276) {
                                v5379 = v5353;
                                v5380 = v5354;
                                v5381 = v5355;
                                v5382 = v5356;
                                v5383 = v5357;
                                v5384 = v5358;
                            } else {
                                float v5364 = mad(-1e+01f, 0.5f - v2452, 1.0f);
                                v5379 = mad(v4339 - v5353, v5364, v5353);
                                v5380 = mad(v4340 - v5354, v5364, v5354);
                                v5381 = mad(v4341 - v5355, v5364, v5355);
                                v5382 = mad(v3802 - v5356, v5364, v5356);
                                v5383 = mad(v3803 - v5357, v5364, v5357);
                                v5384 = mad(v3804 - v5358, v5364, v5358);
                            }
                            [branch] if (v5191 || (v5235 ? v5234 : v5319)) {
                                v5464 = v5379;
                                v5465 = v5380;
                                v5466 = v5381;
                                v5467 = v5382;
                                v5468 = v5383;
                                v5469 = v5384;
                            } else {
                                float v5407, v5408, v5409, v5410, v5411, v5412;
                                [branch] if (v5234 || (!v5192)) {
                                    v5407 = v5379;
                                    v5408 = v5380;
                                    v5409 = v5381;
                                    v5410 = v5382;
                                    v5411 = v5383;
                                    v5412 = v5384;
                                } else {
                                    float v5392 = mad(-1e+01f, 0.5f + v2451, 1.0f);
                                    v5407 = mad(v4339 - v5379, v5392, v5379);
                                    v5408 = mad(v4340 - v5380, v5392, v5380);
                                    v5409 = mad(v4341 - v5381, v5392, v5381);
                                    v5410 = mad(v3802 - v5382, v5392, v5382);
                                    v5411 = mad(v3803 - v5383, v5392, v5383);
                                    v5412 = mad(v3804 - v5384, v5392, v5384);
                                }
                                [branch] if (v5192) {
                                    v5464 = v5407;
                                    v5465 = v5408;
                                    v5466 = v5409;
                                    v5467 = v5410;
                                    v5468 = v5411;
                                    v5469 = v5412;
                                } else {
                                    float v5433, v5434, v5435, v5436, v5437, v5438;
                                    [branch] if (v5235 || (!v5234)) {
                                        v5433 = v5407;
                                        v5434 = v5408;
                                        v5435 = v5409;
                                        v5436 = v5410;
                                        v5437 = v5411;
                                        v5438 = v5412;
                                    } else {
                                        float v5422 = mad(-1e+01f, 0.5f + v2452, 1.0f);
                                        v5433 = mad(v4339 - v5407, v5422, v5407);
                                        v5434 = mad(v4340 - v5408, v5422, v5408);
                                        v5435 = mad(v4341 - v5409, v5422, v5409);
                                        v5436 = mad(v3802 - v5410, v5422, v5410);
                                        v5437 = mad(v3803 - v5411, v5422, v5411);
                                        v5438 = mad(v3804 - v5412, v5422, v5412);
                                    }
                                    [branch] if (v5234) {
                                        v5464 = v5433;
                                        v5465 = v5434;
                                        v5466 = v5435;
                                        v5467 = v5436;
                                        v5468 = v5437;
                                        v5469 = v5438;
                                    } else {
                                        [branch] if (v5235) {
                                            float v5447 = mad(-1e+01f, 0.5f - v2451, 1.0f);
                                            v5464 = mad(v4339 - v5433, v5447, v5433);
                                            v5465 = mad(v4340 - v5434, v5447, v5434);
                                            v5466 = mad(v4341 - v5435, v5447, v5435);
                                            v5467 = mad(v3802 - v5436, v5447, v5436);
                                            v5468 = mad(v3803 - v5437, v5447, v5437);
                                            v5469 = mad(v3804 - v5438, v5447, v5438);
                                        } else {
                                            v5464 = v5433;
                                            v5465 = v5434;
                                            v5466 = v5435;
                                            v5467 = v5436;
                                            v5468 = v5437;
                                            v5469 = v5438;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else {
            v5464 = v5183;
            v5465 = v5184;
            v5466 = v5185;
            v5467 = v5171;
            v5468 = v5172;
            v5469 = v5174;
        }
        wallX = (v5137 * v4339) * v5175;
        edgeX = v5139;
        wallY = (v5137 * v4340) * v5175;
        edgeY = v5140;
        wallZ = (v5137 * v4341) * v5175;
        edgeZ = v5141;
    }
    float4 v1049 = material[16u + zero];
    uint4 v1051 = asuint(material[0u + zero]);
    float4 v1072 = material[4u + zero];
    float v1097 = asfloat(v1051.w);
    bool v1098 = v1097 == 0.0f;
    float v1099 = 1.0f - v1066.w;
    uint v1137;
    [branch] if (v1098) {
        v1137 = v1051.z;
    } else {
        float v1104 = asfloat(v1051.z);
        float v1105 = 1.0f - v1104;
        float2 v1109 = weather.Load<float2>(988u + ((shifts & 3u) << 2u));
        float v1113 = 1.0f / (-v1109.x);
        float v1114 = v1094.y - v1109.x;
        float v1115 = 1.0f / v1109.y;
        bool v1117 = v1114 == 0.0f;
        float v1119 = saturate(v1117 ? 0.0f : (v1114 * v1113));
        float v1122 = saturate(v1117 ? 0.0f : (v1114 * v1115));
        v1137 = asuint(mad(-max((v1119 * v1119) * mad(-2.0f, v1119, 3.0f), (v1122 * v1122) * mad(v1122, -2.0f, 3.0f)), v1097 * v1105, mad(v1097, v1105, v1104)));
    }
    float v1147 = input.color2.x - input.color0.x;
    float v1150 = input.color2.y - input.color0.y;
    float v1152 = asfloat(v113.z) * mad(-v1049.x, v1099, 1.0f);
    float v1155 = input.color2.z - input.color0.z;
    float v1159 = (0.1f > (v1072.y + (-1.0f))) ? 0.0f : 1.0f;
    float v1160 = mad(v1159, v1147, input.color0.x);
    float v1161 = mad(v1159, v1150, input.color0.y);
    float v1162 = mad(v1159, v1155, input.color0.z);
    float v1172 = mad(v1152, mad(v1078.y, v1161, -v1078.y), v1078.y);
    float v1173 = mad(v1152, mad(v1078.x, v1160, -v1078.x), v1078.x);
    float v1174 = mad(v1152, mad(v1078.z, v1162, -v1078.z), v1078.z);
    float v1365 = v1066.z + v1066.z;
    float v1371 = -v1066.z;
    Texture2D<float4> tex1391 = ResourceDescriptorHeap[textureSlot(v42)];
    float4 v1392 = tex1391.Sample(surface, float2(v930, v931));
    float4 v1426 = material[36u + zero];
    float v1472 = mad(1.0f - v1066.z, -2.0f, -0.0f);
    float v1479 = -0.49411765f + v1066.z;
    float v1480 = (0.5f > v1066.z) ? 0.0f : 1.0f;
    float v1498 = 1.0f - v1377.w;
    uint v1540;
    [branch] if (v1072.w == 0.0f) {
        uint4 v1537 = asuint(material[4u + zero]);
        v1540 = v1537.z;
    } else {
        float2 v1507 = weather.Load<float2>(988u + ((shifts & 3u) << 2u));
        float v1511 = 1.0f / v1507.y;
        float v1512 = v1392.y - v1507.x;
        float v1513 = 1.0f - v1072.z;
        float v1515 = 1.0f / (-v1507.x);
        bool v1517 = v1512 == 0.0f;
        float v1519 = saturate(v1517 ? 0.0f : (v1512 * v1511));
        float v1522 = saturate(v1517 ? 0.0f : (v1512 * v1515));
        v1540 = asuint(mad(-max((v1522 * v1522) * mad(-2.0f, v1522, 3.0f), (v1519 * v1519) * mad(v1519, -2.0f, 3.0f)), v1072.w * v1513, mad(v1072.w, v1513, v1072.z)));
    }
    float v1545 = 1.0f - v1402.w;
    float v1546 = (0.1f > (asfloat(v933.y) + (-1.0f))) ? 0.0f : 1.0f;
    float v1563 = v1557.z * mad(-v1049.x, v1498, 1.0f);
    float4 v1759 = material[40u + zero];
    float4 v1781 = material[7u + zero];
    float4 v1807 = material[41u + zero];
    float v1843 = v1377.z + v1377.z;
    float v1853 = saturate(mad(0.5f * saturate(mad(v1737, 2.0f, -1.0f)), v1759.z, mad(v1759.y, saturate(mad(v1737, -2.0f, 1.0f)), saturate(mad(v1545, v1557.x, v1392.y)))));
    float v1862 = saturate(1.0f - mad(-v147, v1840, mad(-v146, v1839, (-v142) * v1838)));
    float v1863 = v1862 * v1862;
    float v1872 = v1863 * v1863;
    float v1873 = mad(v1807.w, mad(mad(mad(1.0f - v1377.z, -2.0f, -0.0f), 1.0f - v1737, mad(-v1843, v1737, 1.0f)), (0.5f > v1377.z) ? 0.0f : 1.0f, mad(v1843, v1737, -v1377.z)), -0.49411765f + v1377.z);
    float v4343 = saturate(saturate(v1099 - v1049.x) + v1072.x);
    float v4344 = mad(mad(v1429.y, mad(v1426.w, mad(mad(v1472, 1.0f - v1357, mad(-v1365, v1357, 1.0f)), v1480, mad(v1365, v1357, v1371)), v1479), v1429.z), v174, 0.49411765f);
    uint v4712, v4713, v4714, v4719;
    float v4716, v4717, v4718, v4720, v4721, v4722, v4723;
    [branch] if (second) {
        float v4630, v4631, v4632, v4635, v4636, v4637, v4638, v4639;
        uint v4634;
        [branch] if (!dusty) {
            v4630 = v1463;
            v4631 = v1464;
            v4632 = v1465;
            v4634 = v1137;
            v4635 = v1174;
            v4636 = v1172;
            v4637 = v1173;
            v4638 = v4344;
            v4639 = v1357;
        } else {
            uint v4403;
            [branch] if (v1098) {
                v4403 = v1051.z;
            } else {
                float v4370 = asfloat(v1051.z);
                float v4371 = 1.0f - v4370;
                float2 v4375 = weather.Load<float2>(988u + ((shifts & 3u) << 2u));
                float v4379 = 1.0f / (-v4375.x);
                float v4380 = v1094.y - v4375.x;
                float v4381 = 1.0f / v4375.y;
                bool v4383 = v4380 == 0.0f;
                float v4385 = saturate(v4383 ? 0.0f : (v4380 * v4379));
                float v4388 = saturate(v4383 ? 0.0f : (v4380 * v4381));
                v4403 = asuint(mad(-max((v4385 * v4385) * mad(-2.0f, v4385, 3.0f), (v4388 * v4388) * mad(v4388, -2.0f, 3.0f)), v1097 * v4371, mad(v1097, v4371, v4370)));
            }
            uint v4435, v4436;
            [branch] if (v1175) {
                v4435 = v924;
                v4436 = v925;
            } else {
                float4 v4415 = material[34u + zero];
                float v4420 = mad(0.0027777776f, v4415.w, -trunc(0.0027777776f * v4415.w));
                float v4423 = (v4420 - round(v4420)) * 6.2831855f;
                float v4424 = sin(v4423);
                float v4425 = cos(v4423);
                v4435 = asuint(mad(v4425, v1065, v4424 * v1064));
                v4436 = asuint(mad(v4425, v1064, -(v4424 * v1065)));
            }
            float v4578, v4579, v4580;
            [branch] if (v1212) {
                v4578 = 0.0f;
                v4579 = 0.0f;
                v4580 = 0.5f;
            } else {
                uint4 v4441 = asuint(material[34u + zero]);
                float v4444 = asfloat(v4441.x);
                float v4450 = mad((v4444 < 0.0f) ? 0.0f : 1.0f, v4444 - v1066.x, v1066.x);
                float v4477 = detailLayer(v4441.y, v1209, 37u + zero);
                float v4474 = (v1203.z * input.uv9) * asfloat(v4436);
                float v4476 = (v1203.w * input.uv9) * asfloat(v4435);
                float4 v4479 = material[34u + zero];
                Texture2DArray<float4> tex4560 = ResourceDescriptorHeap[textureSlot(v46)];
                float3 d4566 = layerDetail(tex4560, colors, noise, nearest, float2(v4474, v4476), v4477, v4479.z, true);
                float v4566 = d4566.x, v4567 = d4566.y, v4568 = d4566.z;
                float v4571 = v1203.y * v4450;
                v4578 = v4571 * mad(v4567, 2.0f, -1.0f);
                v4579 = v4571 * mad(v4566, 2.0f, -1.0f);
                v4580 = mad(-0.5f + v4568, v4450, 0.5f);
            }
            float v4586 = 2.0f + mad(v1362, -v4579, -(v1361 * v4578));
            float v4587 = mad(v1363, v4586, v4578);
            float v4588 = mad(v1364, v4586, v4579);
            float4 v4594 = material[3u + zero];
            float v4600 = v1411 ? (v1408 * v4587) : v4587;
            float v4605 = sqrt(max(0.0001f, mad(-v4588, v4588, mad(-v4587, v4587, 1.0f))));
            float v4606 = v1411 ? (v1408 * v4588) : v4588;
            float v4612 = mad(v4605, input.uv4.y, mad(v4606, v1450, v4600 * v1442));
            float v4613 = mad(v4605, input.uv4.x, mad(v4606, v1448, v4600 * v1440));
            float v4615 = mad(v4605, input.uv4.z, mad(v4606, v1452, v4600 * v1444));
            float v4623 = rsqrt(max(mad(v4615, v4615, mad(v4613, v4613, v4612 * v4612)), 1.1754944e-38f));
            v4630 = v4612 * v4623;
            v4631 = v4613 * v4623;
            v4632 = v4615 * v4623;
            v4634 = v4403;
            v4635 = mad(v1152, mad(v4364.z, v1162, -v4364.z), v4364.z);
            v4636 = mad(v1152, mad(v4364.y, v1161, -v4364.y), v4364.y);
            v4637 = mad(v1152, mad(v4364.x, v1160, -v4364.x), v4364.x);
            v4638 = mad(mad(v4594.y, mad(v1426.w, mad(mad(v1472, 1.0f - v4580, mad(-v1365, v4580, 1.0f)), v1480, mad(v1365, v4580, v1371)), v1479), v4594.z), v174, 0.49411765f);
            v4639 = v4580;
        }
        float v4646 = mad(v1838 - v4630, v1057, v4630);
        float v4648 = mad(v1839 - v4631, v1057, v4631);
        float v4652 = mad(v1840 - v4632, v1057, v4632);
        float v4655 = asfloat(v4634);
        float4 v4659 = material[24u + zero];
        float4 v4662 = material[35u + zero];
        float v4664 = mad(saturate(v4639), 2.0f, -1.0f);
        float4 v4666 = material[7u + zero];
        float4 v4669 = material[40u + zero];
        float v4681 = rsqrt(max(mad(v4652, v4652, mad(v4648, v4648, v4646 * v4646)), 1.1754944e-38f));
        uint v4682 = uint(int(v4659.x));
        float v4699 = mad(mad(mad(saturate(v1737), 2.0f, -1.0f), v4669.x, -(v4662.x * v4664)), v1047, mad(v4664, v4662.x, 1.0f));
        float v4702 = mad(float(int((1u - v4682))), v1047, (v1056 || (0.0f > v1047)) ? float(int(v4682)) : 0.0f);
        v4712 = asuint(v4681 * v4646);
        v4713 = asuint(v4681 * v4648);
        v4714 = asuint(v4681 * v4652);
        v4716 = mad(v1872 * v1872, v1863 * mad(v1853, v1781.w + 1.0f, -v1853), v1853);
        v4717 = mad(saturate(saturate(v1498 - v1049.x) + v950.x) - v4343, v1047, v4343);
        v4718 = mad(v1392.x - v1094.x, v1047, v1094.x);
        v4719 = asuint(mad(asfloat(v1540) - v4655, v1047, v4655));
        v4720 = v4699 * mad(v4702, mad(v1563, mad(v1402.z, mad(v1546, v1155, input.color0.z), -v1402.z), v1402.z) - v4635, v4635);
        v4721 = v4699 * mad(v4702, mad(v1563, mad(v1402.y, mad(v1546, v1150, input.color0.y), -v1402.y), v1402.y) - v4636, v4636);
        v4722 = v4699 * mad(v4702, mad(v1563, mad(v1402.x, mad(v1546, v1147, input.color0.x), -v1402.x), v1402.x) - v4637, v4637);
        v4723 = mad(mad(mad(v1781.y, v1873, v4666.z), v174, 0.49411765f - v4638), (0.98f < v1402.w) ? 1.0f : 0.0f, v4638);
    } else {
        v4712 = asuint(v1463);
        v4713 = asuint(v1464);
        v4714 = asuint(v1465);
        v4716 = v1497;
        v4717 = v4343;
        v4718 = v1094.x;
        v4719 = v1137;
        v4720 = v1174;
        v4721 = v1172;
        v4722 = v1173;
        v4723 = v4344;
    }
    float v4761 = v936.w * v4741.x;
    float v4762 = v936.w * v4741.y;
    float v4763 = v936.w * v4741.z;
    float v4778;
    [branch] if (v4733.z < 0.0f) {
        float v4771 = 1.0f / v4733.z;
        float v4772 = (-1.0f) + v4723;
        v4778 = saturate(mul0(v4772, v4771));
    } else {
        float v4765 = 1.0f / v4733.z;
        v4778 = saturate(mul0(v4723, v4765));
    }
    float v4784 = 0.003921569f * float(((v967 >> 16u) & 0xffu));
    uint v4793;
    [branch] if (1.0f > v4784) {
        v4793 = asuint(v4784);
    } else {
        uint4 v4788 = asuint(material[11u + zero]);
        v4793 = v4788.y;
    }
    float v4796 = ((v4778 * v4778) * mad(-2.0f, v4778, 3.0f)) * (v4756.w * input.color0.w);
    float4 v4798 = material[11u + zero];
    float v4812;
    [branch] if (v4798.z == 0.0f) {
        v4812 = v4796 * asfloat(v4793);
    } else {
        v4812 = saturate(v4798.w * ((-1.0f + v4796) + asfloat(v4793)));
    }
    float v4885, v4886, v4887, v4888, v4889, v4890, v4891, v4892, v4893;
    [branch] if ((0.0f < v4812) || (0.0f > v4812)) {
        float4 v4819 = material[12u + zero];
        float v4823 = v4819.y * v4812;
        float v4860, v4861, v4862;
        [branch] if (v4819.x == 0.0f) {
            v4860 = v4756.x;
            v4861 = v4756.y;
            v4862 = v4756.z;
        } else {
            float v4831 = mad(0.0721f, v4720, mad(0.2125f, v4722, 0.7154f * v4721));
            float v4835 = mad(v4831 - v4722, v4823, v4722);
            float v4836 = mad(v4831 - v4721, v4823, v4721);
            float v4837 = mad(v4831 - v4720, v4823, v4720);
            v4860 = (0.5f > v4756.x) ? (v4756.x * (v4835 + v4835)) : mad(mad(1.0f - v4756.x, -2.0f, -0.0f), 1.0f - v4835, 1.0f);
            v4861 = (0.5f > v4756.y) ? (v4756.y * (v4836 + v4836)) : mad(mad(1.0f - v4756.y, -2.0f, -0.0f), 1.0f - v4836, 1.0f);
            v4862 = (0.5f > v4756.z) ? (v4756.z * (v4837 + v4837)) : mad(mad(1.0f - v4756.z, -2.0f, -0.0f), 1.0f - v4837, 1.0f);
        }
        float v4864 = 1.0f - v4812;
        v4885 = v4864 * v4762;
        v4886 = v4864 * v4761;
        v4887 = v4864 * v4763;
        v4888 = saturate(mad(v4819.z, v4812, v4716));
        v4889 = mad(-v4819.w, v4812, 1.0f) * v4717;
        v4890 = saturate(mad(-v4729.y, v4812, v4718));
        v4891 = mad(v4862 - v4720, v4823, v4720);
        v4892 = mad(v4861 - v4721, v4823, v4721);
        v4893 = mad(v4860 - v4722, v4823, v4722);
    } else {
        v4885 = v4762;
        v4886 = v4761;
        v4887 = v4763;
        v4888 = v4716;
        v4889 = v4717;
        v4890 = v4718;
        v4891 = v4720;
        v4892 = v4721;
        v4893 = v4722;
    }
    uint v4894 = shifts & 12u;
    float4 v4896 = frame.Load<float4>(304u + v4894);
    float2 v4902 = frame.Load<float2>(320u + v4894);
    uint v4906 = (shifts >> 4u) & 12u;
    float v4907 = instance.Load<float>(v4906);
    float v4958 = saturate(1.0f - v4890);
    float v4962 = saturate(mad(0.04f, asfloat(v4719), 0.04f));
    float v4973 = weather.Load<float>(232u + v4971);
    float v4976 = weather.Load<float>(352u + v4971);
    uint v4979 = weather.Load(504u + v4971);
    uint v4985 = asuint(v4982.w);
    uint v4987 = instance.Load(12u + v4906);
    float4 v4990 = material[19u + zero];
    float v4992 = v4958 * v4893;
    float v4993 = v4958 * v4892;
    float v4994 = v4958 * v4891;
    float v4998 = distanceScale(input.pos.w, v4896, v4902) * (-0.49411765f + v4723);
    float v5007 = 0.50392157f - f16tof32(v4979 >> 16u);
    float v5013 = f16tof32(v4985);
    float v5018 = mad(v4990.w, mad(v4958, v4891, -1.0f), 1.0f) * v4887;
    float v5022 = 0.003921569f * float(v4987 & 255u);
    bool v5025 = ((v4987 >> 11u) & 0x1u) == 1u;
    float v5026 = mad(v4990.w, mad(v4958, v4893, -1.0f), 1.0f) * v4886;
    float v5028 = mad(-v147, input.uv4.z, mad(-v146, input.uv4.x, (-v142) * input.uv4.y));
    float v5029 = mad(v4990.w, mad(v4958, v4892, -1.0f), 1.0f) * v4885;
    float v5040 = max(((max(min(v5014.x, v5013), min(max(v5014.x, v5013), f16tof32(v4985 >> 16u))) * (1.0f - v4907)) * saturate(1.5384616f * (input.uv4.z - v4973))) * v5007, v5025 ? 0.0f : (v5022 * v5007));
    float v5063, v5064, v5065;
    [branch] if (v1966.x <= 0.0f) {
        v5063 = v5029;
        v5064 = v5026;
        v5065 = v5018;
    } else {
        float v5051 = exp2(mul0(v1966.x, log2(saturate(v5028))));
        v5063 = mul0(v5029, v5051);
        v5064 = mul0(v5026, v5051);
        v5065 = mul0(v5018, v5051);
    }
    float v5066 = -v4990.w;
    float v5078 = max(0.0001f, abs(mad(input.uv4.z, v147, mad(input.uv4.x, v146, input.uv4.y * v142))));
    float4 v5083 = material[20u + zero];
    float4 v5089 = material[21u + zero];
    float v5096 = 1.0f / v5078;
    float v5103 = max(0.0f, mad(v5083.z, v4889, v5083.x));
    float v5110 = (v5089.y < 0.0f) ? v5103 : mad(v5103 - v5089.y, input.color0.w, v5089.y);
    float v5123 = max(0.0f, mad(abs(v5089.x), min(v5083.w, ((v5089.x > 0.0f) ? v5096 : v5078) * v5110) - v5110, v5110));
    float v5129 = v5083.y * v4889;
    bool v5471 = (0.15686275f > v4715) && v5154;
    float v5495;
    [branch] if ((0.05f < v4715) && (asfloat(v1804.z) == 1.0f)) {
        float4 v5491 = material[26u + zero];
        float v5493 = v5491.z * (((0.15686275f < v4715) && (!v5471)) ? mad(saturate(mad(v4715, 1.1860465f, 1.1860465f * -0.15686275f)), -0.1f, 0.1f) : (v5471 ? mad(-0.9f, saturate(6.375f * v4715), 1.0f) : 1.0f));
        v5495 = v5493;
    } else {
        v5495 = 1.0f;
    }
    float v5530 = exp2((((-1.442695f) * v4990.y) * mad(v5066, v4993, 1.0f)) * v5123);
    float v5531 = exp2((((-1.442695f) * v4990.x) * mad(v5066, v4992, 1.0f)) * v5123);
    float v5532 = exp2((((-1.442695f) * v4990.z) * mad(v5066, v4994, 1.0f)) * v5123);
    uint v5555 = frame.Load(1520u + v4894);
    float v5567 = ((((mul0(v5063, v5530)) * v5468) * v5495) * v5528) * mad(v5527, v4993 - v5465, v5465);
    float v5573 = float(((v5555 + 19u) & 63u));
    float v5576 = ((((mul0(v5064, v5531)) * v5467) * v5495) * v5528) * mad(v5527, v4992 - v5464, v5464);
    float v5586 = 1.0f / input.uv19.w;
    float v5587 = ((((mul0(v5065, v5532)) * v5469) * v5495) * v5528) * mad(v5527, v4994 - v5466, v5466);
    float v5597 = frac(mad(0.06711056f, mad(5.588238f, v5573, input.pos.x), 0.00583715f * mad(5.588238f, v5573, input.pos.y)));
    float v5609 = frac(52.982918f * (belowOne(v5597)));
    uint v5612 = QuadReadAcrossX(asuint(v5576));
    uint v5613 = QuadReadAcrossX(asuint(v5567));
    uint v5614 = QuadReadAcrossX(asuint(v5587));
    uint v5615 = QuadReadAcrossX(asuint(v5129));
    float v5617 = asfloat(v5612) + v5576;
    float v5620 = asfloat(v5613) + v5567;
    float v5623 = asfloat(v5614) + v5587;
    float v5626 = asfloat(v5615) + v5129;
    uint v5628 = QuadReadAcrossY(asuint(v5617));
    uint v5629 = QuadReadAcrossY(asuint(v5620));
    uint v5630 = QuadReadAcrossY(asuint(v5623));
    uint v5635 = QuadReadAcrossY(asuint(v5626));
    float v5686;
    [branch] if (v1049.w <= 0.0f) {
        v5686 = v4888;
    } else {
        uint v5642 = QuadReadLaneAt(v4712, 0u);
        uint v5643 = QuadReadLaneAt(v4712, 1u);
        uint v5644 = QuadReadLaneAt(v4712, 2u);
        uint v5645 = QuadReadLaneAt(v4713, 0u);
        uint v5646 = QuadReadLaneAt(v4713, 1u);
        uint v5647 = QuadReadLaneAt(v4713, 2u);
        uint v5648 = QuadReadLaneAt(v4714, 0u);
        uint v5649 = QuadReadLaneAt(v4714, 1u);
        uint v5650 = QuadReadLaneAt(v4714, 2u);
        float v5652 = asfloat(v5642);
        float v5653 = asfloat(v5643) - v5652;
        float v5655 = asfloat(v5644) - v5652;
        float v5657 = frame.Load<float>(1568u + v4894);
        float v5660 = asfloat(v5645);
        float v5661 = asfloat(v5646) - v5660;
        float v5664 = asfloat(v5647) - v5660;
        float v5667 = asfloat(v5648);
        float v5668 = asfloat(v5649) - v5667;
        float v5670 = asfloat(v5650) - v5667;
        float v5681 = sqrt(min(0.18f, ((v1049.w * 0.15915494f) * (mad(v5670, v5670, mad(v5664, v5664, v5655 * v5655)) + mad(v5668, v5668, mad(v5661, v5661, v5653 * v5653)))) * (v5657 + 1.0f)));
        v5686 = saturate(v5681 + v4888);
    }
    bool v5692 = 0.0f < (v5626 + asfloat(v5635));
    float v5693 = asfloat(v4712);
    float v5695 = asfloat(v4713);
    float v5698 = asfloat(v4714);
    float v5701 = 1.0f / ((abs(v5693) + abs(v5695)) + abs(v5698));
    uint v5713 = asuint(saturate(mul0(v5698, -v5701)));
    uint v5716 = v5713 ^ 0x80000000u;
    float v5790, v5791, v5792, v5793;
    uint v5794;
    [branch] if ((0.0f < (asfloat(v5630) + v5623)) || ((0.0f < (asfloat(v5629) + v5620)) || (0.0f < (asfloat(v5628) + v5617)))) {
        float v5734 = exposure.Load<float>(4u + ((shifts >> 6u) & 12u));
        float v5736 = v5734 * v5576;
        float v5737 = v5734 * v5567;
        float v5738 = v5734 * v5587;
        float v5745 = max(min(v5736, 0.0f), min(max(min(6.5e+04f, v5736), 0.0f), 65408.0f));
        float v5749 = max(min(v5737, 0.0f), min(max(min(6.5e+04f, v5737), 0.0f), 65408.0f));
        float v5753 = max(min(v5738, 0.0f), min(max(min(6.5e+04f, v5738), 0.0f), 65408.0f));
        uint v5759 = 0x7f800000u & (0x7804000u + asuint(max(max(max(1.5258789e-05f, v5745), v5749), v5753)));
        float v5760 = asfloat(v5759);
        uint v5775 = (510u & asuint((v5760 + v5745))) | (0xfffbfc00u & (((asuint((v5760 + v5753)) << 18u) | ((v5759 << 4u) + 0x10000000u)) | (asuint((v5760 + v5749)) << 9u)));
        v5790 = 0.003921569f * float(((v5775 | 1u) & 255u));
        v5791 = 0.003921569f * float(((v5775 >> 16u) & 0xffu));
        v5792 = 0.003921569f * float(((v5775 >> 8u) & 0xffu));
        v5793 = 0.003921569f * float(v5775 >> 24u);
        v5794 = 4u;
    } else {
        v5790 = 0.0f;
        v5791 = 0.0f;
        v5792 = 0.0f;
        v5793 = 0.0f;
        v5794 = v5692 ? 5u : 0u;
    }
    uint v5795 = uint(mad(2047.5f, mad(v5695, v5701, asfloat(((0.0f <= (mul0(v5695, v5701))) ? v5713 : v5716))), 2047.5f));
    uint v5798 = (uint(mad(2047.5f, mad(v5693, v5701, asfloat(((0.0f <= (mul0(v5693, v5701))) ? v5713 : v5716))), 2047.5f)) << 12u) | v5795;
    float v5815 = 1.0f - v4962;
    float v5823 = 1.0f / (v4896.y * (2.879521f * max(0.17364f, v5028)));
    float v5826 = mad(belowOne(v5609), 0.007843138f, -0.003921569f);
    float v5838 = mul0(v4998, v5823);
    output.rt0.x = mad(mad(v5531 * v5531, mad(v5528, mad(edgeX, v5176, wallX - v4992), v4992), -v4992), v1545, v4992);
    output.rt0.y = mad(mad(v5530 * v5530, mad(v5528, mad(edgeY, v5176, wallY - v4993), v4993), -v4993), v1545, v4993);
    output.rt0.z = mad(mad(v5532 * v5532, mad(v5528, mad(edgeZ, v5176, wallZ - v4994), v4994), -v4994), v1545, v4994);
    output.rt0.w = 0.003921569f * float(v5794);
    output.rt1.x = 1.0f - v5686;
    output.rt1.y = 0.003921569f * float(v5795 & 255u);
    output.rt1.z = 0.003921569f * float(((v5798 >> 8u) & 0xffu));
    output.rt1.w = 0.003921569f * float(((v5798 >> 16u) & 0xffu));
    output.rt2.x = sqrt(1.0f - sqrt(v5815 - ((v4893 - v4962) * v4890)));
    output.rt2.y = sqrt(1.0f - sqrt(v5815 - ((v4892 - v4962) * v4890)));
    output.rt2.z = sqrt(1.0f - sqrt(v5815 - ((v4891 - v4962) * v4890)));
    output.rt2.w = (0u != v5794) ? (v5692 ? v5129 : 0.0f) : 0.5f;
    output.rt3.x = saturate(saturate(mad(asfloat(((0x80000000u & asuint(v5838)) | (0x7fffffffu & asuint(sqrt(abs(v5838)))))), 0.5f, 0.5f)) + v5826);
    output.rt3.y = saturate(v5826 + min(max(mad(-saturate(mad(-1e+01f, v5040, 1.0f)), max(v4976, v5025 ? v5022 : 0.0f), v5040), -1.0f), 1.0f));
    output.rt3.z = 0.003921569f * float(v101 & 255u);
    output.rt3.w = 0.003921569f * float(((v101 >> 8u) & 0xffu));
    output.rt4.x = ((mul0(input.uv19.x, v5586)) - input.pos.x) + (v1785.x * 0.5f);
    output.rt4.y = ((mul0(input.uv19.y, v5586)) - input.pos.y) + (v1785.y * 0.5f);
    output.rt5.x = v5790;
    output.rt5.y = v5792;
    output.rt5.z = v5791;
    output.rt5.w = v5793;
    return output;
}
