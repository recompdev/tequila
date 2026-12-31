// 3a087a87f2a2ad3c, mesh. Listed things with their own colour and the vertex's.
// BINDS: c8882ec894a24136
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3a087a87f2a2ad3c.mesh.dxil shaders/native/3a087a87f2a2ad3c.mesh.hlsl
#define WITH_COLOUR
#define CAMERA_BOUND
#include "rigid_fours.hlsli"
cbuffer Camera : register(b128, space1) { float4 camera[4096]; }

uint drawWord(uint at) {
    const Buf draws = buf(tables.Load(((c[2].x >> 5) << 2) + 344));
    return draws.L(min(at, LIMIT - draws.base));
}
uint thingWord(uint word, uint which) {
    const Buf words = buf(word);
    return words.L(min(which << 2, LIMIT - words.base));
}
#include "rigid_things.hlsli"
