// 93b71ecaee341239, mesh: the shadows of props' foliage whose leaves flutter: `foliage_shadows.hlsli` (behind pixel program 41a3abc010f0e04d).
// BINDS: 614d04b8bd33d491
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 93b71ecaee341239.mesh.dxil shaders/native/93b71ecaee341239.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define LISTED
#define FLUTTERS
#define MESH_VIEW 8u
#include "foliage_shadows.hlsli"
