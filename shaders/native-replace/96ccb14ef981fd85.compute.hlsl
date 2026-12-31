// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LARP_SUN_BLOCK=1 -I shaders/native-replace -I shaders/replace -Fo 96ccb14ef981fd85.compute.dxil shaders/native-replace/96ccb14ef981fd85.compute.hlsl
// CS_TraceShadowRays_Eighth: the original work list, traced per pixel using Full.
#define LAMP_TILES 4
#define LAMP_LISTS_SWAPPED
#include "07c93bfb77fecebb.compute.hlsl"
