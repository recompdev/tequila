// 8ded0d53f8c51e1f, mesh. MS_VS_CascadeShadows_drawTexture: lists of rigid things with cut-out pictures in the cascades.
// BINDS: d2c03cb9bede9f72
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 8ded0d53f8c51e1f.mesh.dxil shaders/native/8ded0d53f8c51e1f.mesh.hlsl
#define SHIFTS c[4].y
#define THINGS 3
#define TEXTURED
#include "rigid_depth_many.hlsli"
