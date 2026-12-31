// 05393503e72397a3, mesh. MS_VS_CascadeShadows_draw: rigid things in the cascades.
// BINDS: ff6c15a14188b510
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 05393503e72397a3.mesh.dxil shaders/native/05393503e72397a3.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].z
#define CAMERA 3
#include "rigid_depth_one.hlsli"
