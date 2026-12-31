// 8563c39d693b36d0, mesh. MS_VS_Transform_PositionOnly: rigid things in the depth before the picture.
// BINDS: 52ad60d2fe492cdc
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 8563c39d693b36d0.mesh.dxil shaders/native/8563c39d693b36d0.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].y
#define CAMERA 2
#include "rigid_depth_one.hlsli"
