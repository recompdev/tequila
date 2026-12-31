// e2bfb4680f41ceec, mesh. MS_VS_CascadeShadows_drawTexture: rigid things with cut-out pictures in the cascades.
// BINDS: e2945e848282a3a1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo e2bfb4680f41ceec.mesh.dxil shaders/native/e2bfb4680f41ceec.mesh.hlsl
#define STREAM t3
#define COMMAND c[3].y
#define SHIFTS c[4].z
#define CAMERA 4
#define TEXTURED
#include "rigid_depth_one.hlsli"
