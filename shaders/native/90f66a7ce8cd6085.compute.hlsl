// 90f66a7ce8cd6085, CS_Gather_Classified_7: the fog march of tiles with local lights, cloud layers and the cloud map's sheet.
// BINDS: 3081b36ebcbbf37c
//
// The registers are those of the program in the pack (its .cbvs, .srvs, .tsrvs and .tuavs in shaders/replace), the march is
// native-replace/gather_classified.hlsli. The pack's program is the title's block by block, with its fetches one after the
// other. LARP_PC_NATIVE_SHADERS=0 gives it back.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 90f66a7ce8cd6085.compute.dxil shaders/native/90f66a7ce8cd6085.compute.hlsl

#define GATHER_CLASS 7

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };                   // [1].xy the title's tables, .w the first group
cbuffer Medium   : register(b128, space1) { float4 M[214]; };               // 0/101
cbuffer Shadow   : register(b129, space1) { float4 S[36]; };                // 1/19
cbuffer Atmo     : register(b130, space1) { float4 A[15]; };                // 0/99
cbuffer Cam      : register(b131, space1) { float4 C[30]; };                // 1/20
ByteAddressBuffer      sceneBuf      : register(t128, space1);              // 0/9
ByteAddressBuffer      skyBuf        : register(t129, space1);              // 0/8
ByteAddressBuffer      expBuf        : register(t130, space1);              // 0/6
ByteAddressBuffer      camBuf        : register(t131, space1);              // 1/2
ByteAddressBuffer      lightBuf      : register(t0, space2);                // 0/11
ByteAddressBuffer      sunBuf        : register(t1, space2);                // 1/0
Buffer<float4>         lightColours  : register(t2, space2);                // 0/5
Texture3D<float4>      cellNoise     : register(t3, space2);                // 0/43
Texture3D<float4>      warpNoise     : register(t4, space2);                // 0/24
Texture2D<float4>      shadowMap     : register(t5, space2);                // 0/20
Texture3D<float4>      coverage      : register(t6, space2);                // 0/26
Texture3D<uint4>       clusters      : register(t7, space2);                // 0/58
Texture2D<float4>      shadowColour  : register(t8, space2);                // 0/42
Texture2D<float4>      shadowDepth2  : register(t9, space2);                // 0/50
Texture2D<float4>      tileDepth     : register(t10, space2);               // 1/5
Texture2D<float4>      phaseLut      : register(t11, space2);               // 0/34
Texture2D<float4>      heightMap     : register(t12, space2);               // 0/25
Texture2DArray<float4> skyLightHigh  : register(t13, space2);               // 0/31
Texture2D<float4>      cloudMap      : register(t14, space2);               // 0/32
Texture3D<float4>      stepLimit     : register(t15, space2);               // 0/35
Texture2DArray<float4> skyLightLow   : register(t16, space2);               // 0/36
Texture3D<float4>      volumeMie     : register(t17, space2);               // 0/40
Texture3D<float4>      froxelDepth   : register(t18, space2);               // 0/53
Texture2D<float4>      cloudShadow   : register(t19, space2);               // 0/64
Texture2D<float4>      fogColour     : register(t20, space2);               // 0/66
Texture2D<float4>      shadowRange   : register(t21, space2);               // 0/67
Texture3D<float4>      ambientVolume : register(t22, space2);               // 0/79
Texture3D<float4>      volumeExt     : register(t23, space2);               // 0/80
Texture3D<float4>      volumeMulti   : register(t24, space2);               // 0/83
Texture3D<float4>      volumeRay     : register(t25, space2);               // 0/87
Texture1D<float4>      sunTint       : register(t26, space2);               // 0/89
Texture2D<float4>      cloudMapTop   : register(t27, space2);               // 0/90
Texture3D<float4>      volumeScat    : register(t28, space2);               // 0/92
Texture3D<float4>      cloudAmbient  : register(t29, space2);               // 0/97
Texture2D<float4>      waterColour   : register(t30, space2);               // 0/19
Texture2D<float4>      rayRange      : register(t31, space2);               // 0/54
Texture2D<uint4>       tileMask      : register(t32, space2);               // 0/71
Texture2DArray<float4> blueNoise     : register(t33, space2);               // 0/75
Buffer<float4>         tileList      : register(t34, space2);               // 1/1
Texture2D<float4>      fullDepth     : register(t35, space2);               // 1/4
Texture2D<float4>      nearDepth     : register(t36, space2);               // 1/6
Texture2D<float4>      halfDepth     : register(t37, space2);               // 1/8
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
#define CAMERA_FIELD   3u
#define LIGHT_FIELD    15u
#define SUN_FIELD      14u
#define LAST_TARGETS_ON_HEAP

#include "../native-replace/gather_classified.hlsli"
