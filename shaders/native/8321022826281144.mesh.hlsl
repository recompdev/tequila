// 8321022826281144, mesh. Two layers, with the place in the frame before and the distance.
// BINDS: 57c21e5923ad785c
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 8321022826281144.mesh.dxil shaders/native/8321022826281144.mesh.hlsl
#define PALETTE_AT 4
#define WITH_PREV
#define WITH_FADE
#include "rigid_layers.hlsli"
