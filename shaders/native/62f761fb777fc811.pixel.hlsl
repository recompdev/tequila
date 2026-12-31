// 62f761fb777fc811, pixel. Layered clothes and skin, an angle for the fine normals.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 62f761fb777fc811.pixel.dxil shaders/native/62f761fb777fc811.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 62f761fb777fc811.quad-mask-pixel.dxil shaders/native/62f761fb777fc811.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: e8a59a624a5e5615
#else
// BINDS: d689bb90d49978ec
#endif
#include "ped_layers.hlsli"
