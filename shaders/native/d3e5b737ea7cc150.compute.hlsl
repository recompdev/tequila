// d3e5b737ea7cc150, compute: which lights reach each cell of the grids around the eye.
// BINDS: 589b635571d54a11
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo d3e5b737ea7cc150.compute.dxil shaders/native/d3e5b737ea7cc150.compute.hlsl
#include "cluster_lights.hlsli"
