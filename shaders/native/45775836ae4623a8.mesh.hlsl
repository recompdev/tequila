// 45775836ae4623a8, mesh. MS_VS_Transform_PositionOnly: as 30332cf87c4e0eae, with other table entries.
// BINDS: e2945e848282a3a1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 45775836ae4623a8.mesh.dxil shaders/native/45775836ae4623a8.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].z
#define CAMERA 4
#define WHOLE_WORLD
#include "rigid_depth_one.hlsli"
