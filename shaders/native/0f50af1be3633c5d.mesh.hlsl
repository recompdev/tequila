// 0f50af1be3633c5d, mesh. MS_VS_CascadeShadows_drawTexture: as 8ded0d53f8c51e1f, with other table entries.
// BINDS: 0a596508fd97c301
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 0f50af1be3633c5d.mesh.dxil shaders/native/0f50af1be3633c5d.mesh.hlsl
#define SHIFTS c[4].y
#define THINGS 4
#define TEXTURED
#include "rigid_depth_many.hlsli"
