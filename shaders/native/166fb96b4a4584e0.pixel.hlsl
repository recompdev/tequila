// 166fb96b4a4584e0, pixel. PS_VehicleLiveryOnDetailMapsOffDeferred_NoDeform.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 166fb96b4a4584e0.pixel.dxil shaders/native/166fb96b4a4584e0.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 166fb96b4a4584e0.quad-mask-pixel.dxil shaders/native/166fb96b4a4584e0.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: dc077488fde9f562
#else
// BINDS: c1e56bbd91b376de
#endif
#include "vehicle_paint.hlsli"
