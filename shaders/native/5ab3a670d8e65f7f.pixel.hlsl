// 5ab3a670d8e65f7f, pixel. Layered clothes with a direction of the threads, finished axes: the same program, one view elsewhere.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 5ab3a670d8e65f7f.pixel.dxil shaders/native/5ab3a670d8e65f7f.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 5ab3a670d8e65f7f.quad-mask-pixel.dxil shaders/native/5ab3a670d8e65f7f.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 59a24b38b028cc6b
#else
// BINDS: 373c6e19cbf8d685
#endif
#define PED_FRAMES 1
#define PED_FLOW 1
#include "ped_layers.hlsli"
