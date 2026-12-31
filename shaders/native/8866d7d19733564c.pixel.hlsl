// 8866d7d19733564c, pixel. PS_VehicleLiveryOffDetailMapsOffDeferred_NoDeform.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 8866d7d19733564c.pixel.dxil shaders/native/8866d7d19733564c.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 8866d7d19733564c.quad-mask-pixel.dxil shaders/native/8866d7d19733564c.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: dc077488fde9f562
#else
// BINDS: c1e56bbd91b376de
#endif
#include "vehicle_paint.hlsli"
