// 1b76b94a7050f184, pixel. Layered clothes with a direction of the threads, finished axes.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 1b76b94a7050f184.pixel.dxil shaders/native/1b76b94a7050f184.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 1b76b94a7050f184.quad-mask-pixel.dxil shaders/native/1b76b94a7050f184.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 2cf3b31fa6f4fed9
#else
// BINDS: 75b7c53b1c5fcc45
#endif
#define PED_FRAMES 1
#define PED_FLOW 1
#include "ped_layers.hlsli"
