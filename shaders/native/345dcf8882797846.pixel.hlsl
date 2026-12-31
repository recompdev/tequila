// 345dcf8882797846, pixel. PS_VehicleLiveryOffOnlyDeferred.
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 345dcf8882797846.pixel.dxil shaders/native/345dcf8882797846.pixel.hlsl
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -D QUAD_MASK=1 -Fo 345dcf8882797846.quad-mask-pixel.dxil shaders/native/345dcf8882797846.pixel.hlsl
#ifndef QUAD_MASK
// BINDS: 10bbb2757d2a77ff
#else
// BINDS: 4bc2ef31227fc592
#endif
#define DETAIL_MAPS 1
#include "vehicle_paint.hlsli"
