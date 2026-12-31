// eea21ef295437d8e, mesh. MS_VS_CascadeShadows_drawTexture: lists of rigid things in the cascades.
// BINDS: c9c61c60e1772afa
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo eea21ef295437d8e.mesh.dxil shaders/native/eea21ef295437d8e.mesh.hlsl
#define SHIFTS c[4].x
#define THINGS 3
#include "rigid_depth_many.hlsli"
