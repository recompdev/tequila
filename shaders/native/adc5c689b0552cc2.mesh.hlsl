// adc5c689b0552cc2, mesh: the foliage of props that stand still (behind pixel program 64ea0f3428db6a24).
// BINDS: b974cd88f8f2504e
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo adc5c689b0552cc2.mesh.dxil shaders/native/adc5c689b0552cc2.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
//
// It stands in for the translated program and hands on the same bits. The wind is worked out once for an
// instance and frame, not by every lane: `foliage_wind.hlsli`.
#define LISTED
#include "foliage_props.hlsli"
