// 3c067b199b10fea2, mesh. Two layers, with the place in the frame before.
// BINDS: 57c21e5923ad785c
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3c067b199b10fea2.mesh.dxil shaders/native/3c067b199b10fea2.mesh.hlsl
#define PALETTE_AT 4
#define WITH_PREV
#include "rigid_layers.hlsli"
