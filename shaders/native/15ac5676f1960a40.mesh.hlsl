// 15ac5676f1960a40, mesh. MS_VS_CascadeShadows_draw: as 05393503e72397a3, with other bindings.
// BINDS: b394cea2e489b35c
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 15ac5676f1960a40.mesh.dxil shaders/native/15ac5676f1960a40.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].z
#define CAMERA 3
#include "rigid_depth_one.hlsli"
