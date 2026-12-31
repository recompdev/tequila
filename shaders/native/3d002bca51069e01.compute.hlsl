// 3d002bca51069e01, compute: a 13-tap blur along x that holds bright texels back.
// BINDS: 036f5dd5ba8fcfed
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 3d002bca51069e01.compute.dxil shaders/native/3d002bca51069e01.compute.hlsl
#define ALONG x
#define ACROSS y
#define LINE 24u    // 20 texels of a line
#include "bright_blur.hlsli"
