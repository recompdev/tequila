// 9b330a4c15bc3e97, mesh: the shadows of the foliage of props with bones: `foliage_shadows.hlsli`.
// BINDS: 0c267d97231c6c06
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 9b330a4c15bc3e97.mesh.dxil shaders/native/9b330a4c15bc3e97.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define SKINNED
#define MESH_VIEW 8u
#include "foliage_shadows.hlsli"
