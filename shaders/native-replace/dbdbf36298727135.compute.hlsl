// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LARP_SUN_BLOCK=1 -I shaders/native-replace -I shaders/replace -Fo dbdbf36298727135.compute.dxil shaders/native-replace/dbdbf36298727135.compute.hlsl
// CS_TraceShadowRays_FullAdaptive: the original work list, traced per pixel using Full.
#define LAMP_TILES 1
#include "07c93bfb77fecebb.compute.hlsl"
