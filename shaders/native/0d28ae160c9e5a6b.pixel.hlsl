// 0d28ae160c9e5a6b, pixel. PS_VehicleLiveryOnDetailMapsOffDeferred.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 0d28ae160c9e5a6b.pixel.dxil shaders/native/0d28ae160c9e5a6b.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 0d28ae160c9e5a6b.quad-mask-pixel.dxil shaders/native/0d28ae160c9e5a6b.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 5236a473836447ca
#else
// BINDS: b3c49172d37b85a2
#endif
#include "vehicle_paint.hlsli"
