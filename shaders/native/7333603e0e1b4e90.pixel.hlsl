// 7333603e0e1b4e90, pixel. PS_VehicleLiveryOffDetailMapsOffDeferred.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 7333603e0e1b4e90.pixel.dxil shaders/native/7333603e0e1b4e90.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 7333603e0e1b4e90.quad-mask-pixel.dxil shaders/native/7333603e0e1b4e90.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 5236a473836447ca
#else
// BINDS: b3c49172d37b85a2
#endif
#include "vehicle_paint.hlsli"
