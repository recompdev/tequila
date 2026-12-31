// 45ace4127ac61cfd, mesh. MS_VS_CascadeShadows_draw: rigid things in the cascades.
// BINDS: 6e4bb2471ceb1889
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 45ace4127ac61cfd.mesh.dxil shaders/native/45ace4127ac61cfd.mesh.hlsl
#define STREAM t2
#define COMMAND c[3].x
#define SHIFTS c[4].y
#define CAMERA 3
#include "rigid_depth_one.hlsli"
