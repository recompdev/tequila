// 3847458f4cebb0ba, pixel. Layered clothes with holes by a threshold, finished axes.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3847458f4cebb0ba.pixel.dxil shaders/native/3847458f4cebb0ba.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 3847458f4cebb0ba.quad-mask-pixel.dxil shaders/native/3847458f4cebb0ba.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: e39e5ad8490859f9
#else
// BINDS: 15a6681f0eb1af39
#endif
#define PED_FRAMES 1
#define PED_CLIP 1
#define PED_BOUND 1
#include "ped_layers.hlsli"
