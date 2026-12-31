// 94d281151ca58b4f, pixel. Layered clothes and skin, finished axes.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 94d281151ca58b4f.pixel.dxil shaders/native/94d281151ca58b4f.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 94d281151ca58b4f.quad-mask-pixel.dxil shaders/native/94d281151ca58b4f.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 8fcd60a1bda1886a
#else
// BINDS: 65f56a38d4efb1b6
#endif
#define PED_FRAMES 1
#include "ped_layers.hlsli"
