// e8468d7df5c4e670, mesh. MS_VS_CascadeShadows_draw: rigid things in the cascades, a list of them a draw.
// BINDS: ef9f5085cef93c42
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo e8468d7df5c4e670.mesh.dxil shaders/native/e8468d7df5c4e670.mesh.hlsl
#define STREAM t2
#define COMMAND c[3].x
#define SHIFTS c[4].y
#define CAMERA 5
#define LISTED 3
#include "rigid_depth_one.hlsli"
