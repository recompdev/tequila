// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LARP_SUN_BLOCK=1 -I shaders/native-replace -I shaders/replace -Fo 002e93a6cc2aa355.compute.dxil shaders/native-replace/002e93a6cc2aa355.compute.hlsl
// CS_TraceShadowRays_Half: the original work list, traced per pixel using Full.
#define LAMP_TILES 1
#define LAMP_LISTS_SWAPPED
#include "07c93bfb77fecebb.compute.hlsl"
