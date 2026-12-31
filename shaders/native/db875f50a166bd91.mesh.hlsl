// db875f50a166bd91, mesh. MS_VS_CascadeShadows_draw: rigid things in the cascades, with camera and matrix as root views.
// BINDS: c75730385fe7f9c1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo db875f50a166bd91.mesh.dxil shaders/native/db875f50a166bd91.mesh.hlsl
#define STREAM t2
#define COMMAND c[3].x
#define SHIFTS c[3].w
#include "rigid_depth_one.hlsli"
