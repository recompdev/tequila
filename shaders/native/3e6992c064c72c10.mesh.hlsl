// BINDS: 57c21e5923ad785c
// Rigid palette mesh with three tangent frames and a distance fade: 792314eae4f7da77 with one output more.
// Use -Gis and restore explicit FMad as in build_gbuffer.py. The title's t255 is not read, and
// not named in the program.
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo 3e6992c064c72c10.mesh.dxil shaders/native/3e6992c064c72c10.mesh.hlsl
// Build step 2: restore_mad on the -dumpbin listing, then native/tools/meshes/asm.cpp (see BUILD.md).
#define DISTANCE_FADE
#include "792314eae4f7da77.mesh.hlsl"
