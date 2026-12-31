// 89a622617919c92a, mesh: skinned prop foliage G-buffer mesh shader (SM 6.6, Root-Promoted BUILTIN_NATIVE).
// Paired with pixel shader 6539386abadf88c7.
// BINDS: 490668ecf489479e
// larp-dxc: -Gis
// Build: dxc -nologo -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 89a622617919c92a.mesh.dxil 89a622617919c92a.mesh.hlsl
#define FOLIAGE_SKINNED 1
#include "foliage_mesh_root_promoted.hlsli"
