// 55d2bce91ec9abcc, compute: which lights reach each cell of the grids around the eye.
// BINDS: 589b635571d54a11
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 55d2bce91ec9abcc.compute.dxil shaders/native/55d2bce91ec9abcc.compute.hlsl
#include "cluster_lights.hlsli"
