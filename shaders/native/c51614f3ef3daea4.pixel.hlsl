// c51614f3ef3daea4, pixel. Layered clothes with a direction of the threads, an angle for the fine normals.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo c51614f3ef3daea4.pixel.dxil shaders/native/c51614f3ef3daea4.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo c51614f3ef3daea4.quad-mask-pixel.dxil shaders/native/c51614f3ef3daea4.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 2cf3b31fa6f4fed9
#else
// BINDS: 75b7c53b1c5fcc45
#endif
#define PED_FLOW 1
#include "ped_layers.hlsli"
