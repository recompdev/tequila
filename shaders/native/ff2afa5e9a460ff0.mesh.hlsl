// ff2afa5e9a460ff0, mesh: the shadows of the foliage of props with bones, whose leaves flutter: `foliage_shadows.hlsli` (behind pixel program 3084ebdc38f9b9ec).
// BINDS: f2857f0669194944
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo ff2afa5e9a460ff0.mesh.dxil shaders/native/ff2afa5e9a460ff0.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define SKINNED
#define FLUTTERS
#define MESH_VIEW 8u
#include "foliage_shadows.hlsli"
