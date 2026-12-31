// 06d8cea6aafd5613, pixel. Layered clothes with a direction of the threads, finished axes: the same program under another hash.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 06d8cea6aafd5613.pixel.dxil shaders/native/06d8cea6aafd5613.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 06d8cea6aafd5613.quad-mask-pixel.dxil shaders/native/06d8cea6aafd5613.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 2cf3b31fa6f4fed9
#else
// BINDS: 75b7c53b1c5fcc45
#endif
#define PED_FRAMES 1
#define PED_FLOW 1
#include "ped_layers.hlsli"
