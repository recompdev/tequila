// 87649fe3f22a8ade, pixel. Layered clothes and skin, an angle for the fine normals: the same program under another hash.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 87649fe3f22a8ade.pixel.dxil shaders/native/87649fe3f22a8ade.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 87649fe3f22a8ade.quad-mask-pixel.dxil shaders/native/87649fe3f22a8ade.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: e8a59a624a5e5615
#else
// BINDS: d689bb90d49978ec
#endif
#include "ped_layers.hlsli"
