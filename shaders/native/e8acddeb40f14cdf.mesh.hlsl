// e8acddeb40f14cdf, mesh. MS_VS_CascadeShadows_drawTexture: as 8ded0d53f8c51e1f, with other table entries.
// BINDS: ba38ad5205dadc39
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo e8acddeb40f14cdf.mesh.dxil shaders/native/e8acddeb40f14cdf.mesh.hlsl
#define SHIFTS c[4].y
#define THINGS 2
#define TEXTURED
#include "rigid_depth_many.hlsli"
