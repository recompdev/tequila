// adc5c689b0552cc2, mesh: rigid prop foliage G-buffer mesh shader (SM 6.6, Root-Promoted BUILTIN_NATIVE).
// Paired with pixel shaders 64ea0f3428db6a24 and d3bf7d8dc468a3d7.
// BINDS: b974cd88f8f2504e
// larp-dxc: -Gis
// Build: dxc -nologo -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo adc5c689b0552cc2.mesh.dxil adc5c689b0552cc2.mesh.hlsl
#define FOLIAGE_SKINNED 0
#include "foliage_mesh_root_promoted.hlsli"
