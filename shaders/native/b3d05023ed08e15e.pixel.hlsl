// b3d05023ed08e15e, pixel. PS_VehicleLiveryOffOnlyDeferred_NoDeform.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo b3d05023ed08e15e.pixel.dxil shaders/native/b3d05023ed08e15e.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo b3d05023ed08e15e.quad-mask-pixel.dxil shaders/native/b3d05023ed08e15e.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 10bbb2757d2a77ff
#else
// BINDS: 4bc2ef31227fc592
#endif
#define DETAIL_MAPS 1
#include "vehicle_paint.hlsli"
