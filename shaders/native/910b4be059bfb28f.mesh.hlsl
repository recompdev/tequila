// 910b4be059bfb28f, mesh: the shadows of the foliage of props with bones, whose leaves flutter, by a lamp: `foliage_shadows.hlsli` (behind pixel program bff8660bf8e29c26).
// BINDS: 379632a2bc252b5d
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 910b4be059bfb28f.mesh.dxil shaders/native/910b4be059bfb28f.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define SKINNED
#define FLUTTERS
#define LAMP
#define MESH_VIEW 8u
#include "foliage_shadows.hlsli"
