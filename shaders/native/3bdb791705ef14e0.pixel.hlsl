// 3bdb791705ef14e0, pixel. PS_VehicleLiveryOffDetailMapsOffDeferred.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 3bdb791705ef14e0.pixel.dxil shaders/native/3bdb791705ef14e0.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 3bdb791705ef14e0.quad-mask-pixel.dxil shaders/native/3bdb791705ef14e0.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: dc077488fde9f562
#else
// BINDS: c1e56bbd91b376de
#endif
#include "vehicle_paint.hlsli"
