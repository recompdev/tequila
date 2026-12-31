// addd640519009bb3, pixel. Layered clothes with holes by a threshold, finished axes, the material looked up.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo addd640519009bb3.pixel.dxil shaders/native/addd640519009bb3.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo addd640519009bb3.quad-mask-pixel.dxil shaders/native/addd640519009bb3.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: eeef9e8042d35ff3
#else
// BINDS: 447fe1aff4de6523
#endif
#define PED_FRAMES 1
#define PED_CLIP 1
#include "ped_layers.hlsli"
