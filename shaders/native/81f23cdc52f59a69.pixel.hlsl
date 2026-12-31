// 81f23cdc52f59a69, pixel. PS_VehicleLiveryOffOnlyDeferred.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 81f23cdc52f59a69.pixel.dxil shaders/native/81f23cdc52f59a69.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 81f23cdc52f59a69.quad-mask-pixel.dxil shaders/native/81f23cdc52f59a69.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 44c5b9e06e558a9f
#else
// BINDS: 01c45d3ee89e34af
#endif
#define DETAIL_MAPS 1
#include "vehicle_paint.hlsli"
