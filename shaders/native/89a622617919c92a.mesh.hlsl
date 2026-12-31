// 89a622617919c92a, mesh: the foliage of props with bones (behind pixel program 6539386abadf88c7).
// BINDS: 490668ecf489479e
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 89a622617919c92a.mesh.dxil shaders/native/89a622617919c92a.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
//
// As adc5c689b0552cc2.mesh.hlsl, with up to four bones a vertex.
#define SKINNED
#include "foliage_props.hlsli"
