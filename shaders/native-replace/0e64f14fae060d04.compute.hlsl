// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LARP_SUN_BLOCK=1 -I shaders/native-replace -I shaders/replace -Fo 0e64f14fae060d04.compute.dxil shaders/native-replace/0e64f14fae060d04.compute.hlsl
// CS_TraceShadowRays_Quarter: the original work list, traced per pixel using Full.
#define LAMP_TILES 2
#include "07c93bfb77fecebb.compute.hlsl"
