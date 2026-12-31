// 776d835da5ffa646, CS_Gather_Classified_18: the fog march of tiles with cloud layers and nothing else.
// BINDS: 80194b5259187bcb
//
// The registers are those of the program in the pack (its .cbvs, .srvs, .tsrvs and .tuavs in shaders/replace), the march is
// native-replace/gather_classified.hlsli. The pack's program marks all its arithmetic precise. The card then rounds a
// step's height over the planet in another way than in the title's program, by up to half a metre, and in made-up clouds
// just over the ground that was up to 7 % of the light. LARP_PC_NATIVE_SHADERS=0 gives it back.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 776d835da5ffa646.compute.dxil shaders/native/776d835da5ffa646.compute.hlsl

#define GATHER_CLASS 18

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };                   // [1].xy the title's tables, .w the first group
cbuffer Medium   : register(b128, space1) { float4 M[214]; };               // 0/101
cbuffer Shadow   : register(b129, space1) { float4 S[36]; };                // 1/19
cbuffer Atmo     : register(b130, space1) { float4 A[15]; };                // 0/99
cbuffer Cam      : register(b131, space1) { float4 C[30]; };                // 1/20
cbuffer FrameCb  : register(b132, space1) { float4 frameCb[1]; };           // 0/100
ByteAddressBuffer      sceneBuf      : register(t128, space1);              // 0/9
ByteAddressBuffer      skyBuf        : register(t129, space1);              // 0/8
ByteAddressBuffer      expBuf        : register(t130, space1);              // 0/6
ByteAddressBuffer      lightBuf      : register(t131, space1);              // 0/11
ByteAddressBuffer      camBuf        : register(t132, space1);              // 1/2
ByteAddressBuffer      sunBuf        : register(t133, space1);              // 1/0
Texture3D<float4>      warpNoise     : register(t0, space2);                // 0/24
Texture2D<float4>      shadowMap     : register(t1, space2);                // 0/20
Texture3D<float4>      coverage      : register(t2, space2);                // 0/26
Texture2D<float4>      shadowColour  : register(t3, space2);                // 0/42
Texture3D<float4>      cellNoise     : register(t4, space2);                // 0/43
Texture2D<float4>      shadowDepth2  : register(t5, space2);                // 0/50
Texture2D<float4>      tileDepth     : register(t6, space2);                // 1/5
Texture2D<float4>      phaseLut      : register(t7, space2);                // 0/34
Texture2D<float4>      heightMap     : register(t8, space2);                // 0/25
Texture2DArray<float4> skyLightHigh  : register(t9, space2);                // 0/31
Texture3D<float4>      stepLimit     : register(t10, space2);               // 0/35
Texture2DArray<float4> skyLightLow   : register(t11, space2);               // 0/36
Texture3D<float4>      volumeMie     : register(t12, space2);               // 0/40
Texture3D<float4>      froxelDepth   : register(t13, space2);               // 0/53
Texture2D<float4>      cloudShadow   : register(t14, space2);               // 0/64
Texture2D<float4>      fogColour     : register(t15, space2);               // 0/66
Texture2D<float4>      shadowRange   : register(t16, space2);               // 0/67
Texture3D<float4>      ambientVolume : register(t17, space2);               // 0/79
Texture3D<float4>      volumeExt     : register(t18, space2);               // 0/80
Texture3D<float4>      volumeMulti   : register(t19, space2);               // 0/83
Texture3D<float4>      volumeRay     : register(t20, space2);               // 0/87
Texture1D<float4>      sunTint       : register(t21, space2);               // 0/89
Texture3D<float4>      volumeScat    : register(t22, space2);               // 0/92
Texture3D<float4>      cloudAmbient  : register(t23, space2);               // 0/97
Texture2D<float4>      waterColour   : register(t24, space2);               // 0/19
Texture2D<uint4>       tileMask      : register(t25, space2);               // 0/71
Texture2DArray<float4> blueNoise     : register(t26, space2);               // 0/75
Buffer<float4>         tileList      : register(t27, space2);               // 1/1
Texture2D<float4>      fullDepth     : register(t28, space2);               // 1/4
Texture2D<float4>      nearDepth     : register(t29, space2);               // 1/6
Texture2D<float4>      halfDepth     : register(t30, space2);               // 1/8
ByteAddressBuffer      slotTables    : register(t252, space1);              // the title's tables as slots of the view heap
RWTexture3D<float4>    sliceT        : register(u0, space2);                // 1/11
RWTexture3D<float4>    sliceL        : register(u1, space2);                // 1/12
RWTexture2D<float4>    rwBloom       : register(u2, space2);                // 1/13
RWTexture2D<float4>    rwDensity     : register(u3, space2);                // 1/18
RWTexture2D<float4>    rwHalfT       : register(u4, space2);                // 1/9
RWTexture2D<float4>    rwT           : register(u5, space2);                // 1/10
RWTexture2D<float4>    rwHalfL       : register(u6, space2);                // 1/14
RWTexture2D<float4>    rwMotion      : register(u7, space2);                // 1/15
SamplerState           sLinear       : register(s0, space0);
SamplerState           sVolume       : register(s1, space0);
SamplerState           sCover        : register(s2, space0);
SamplerState           sWarp         : register(s3, space0);
SamplerState           sNoise        : register(s4, space0);
SamplerState           sMap          : register(s5, space0);
SamplerState           sShadow       : register(s6, space0);
SamplerComparisonState sCmp          : register(s7, space0);

// Two bits for each raw view: how many dwords in front of its contents its address is rounded down.
#define RAW_BIASES ud[1].z
#define SCENE_FIELD    0u
#define SKY_FIELD      1u
#define EXPOSURE_FIELD 2u
#define CAMERA_FIELD   4u
#define LIGHT_FIELD    3u
#define SUN_FIELD      5u
#define LAST_TARGETS_ON_HEAP

#include "../native-replace/gather_classified.hlsli"
