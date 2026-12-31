// ee8a444586dfe30d, pixel. Layered clothes with holes by a threshold, finished axes: the same program under another hash.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo ee8a444586dfe30d.pixel.dxil shaders/native/ee8a444586dfe30d.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo ee8a444586dfe30d.quad-mask-pixel.dxil shaders/native/ee8a444586dfe30d.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: e39e5ad8490859f9
#else
// BINDS: 15a6681f0eb1af39
#endif
#define PED_FRAMES 1
#define PED_CLIP 1
#define PED_BOUND 1
#include "ped_layers.hlsli"
