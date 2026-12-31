// f753697c1c03772b, compute: a 13-tap blur along y that holds bright texels back.
// BINDS: 036f5dd5ba8fcfed
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo f753697c1c03772b.compute.dxil shaders/native/f753697c1c03772b.compute.hlsl
#define ALONG y
#define ACROSS x
#define LINE 8u
#include "bright_blur.hlsli"
