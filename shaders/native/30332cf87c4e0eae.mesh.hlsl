// 30332cf87c4e0eae, mesh. MS_VS_Transform_PositionOnly: rigid things in the depth before the picture.
// BINDS: a2af628919d3acf1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 30332cf87c4e0eae.mesh.dxil shaders/native/30332cf87c4e0eae.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].z
#define CAMERA 5
#define WHOLE_WORLD
#include "rigid_depth_one.hlsli"
