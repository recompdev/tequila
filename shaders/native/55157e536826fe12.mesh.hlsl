// 55157e536826fe12, mesh: the shadows of props' foliage: `foliage_shadows.hlsli`.
// BINDS: 97cb1effbddac30c
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 55157e536826fe12.mesh.dxil shaders/native/55157e536826fe12.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define LISTED
#define MESH_VIEW 4u
#include "foliage_shadows.hlsli"
