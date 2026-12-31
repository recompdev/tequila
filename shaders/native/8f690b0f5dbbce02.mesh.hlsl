// 8f690b0f5dbbce02, mesh. Listed things with a palette and a texture.
// BINDS: 5bd869a12a0581e5
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 8f690b0f5dbbce02.mesh.dxil shaders/native/8f690b0f5dbbce02.mesh.hlsl
#define WITH_TINT
#define TINT_AT 8
#define WITH_SURFACE
#define SHIFT_AT 36
#include "rigid_fours.hlsli"
ByteAddressBuffer shifts : register(t3, space2);
ByteAddressBuffer draws : register(t4, space2);

uint drawWord(uint at) {
    const uint base = (c[4].z >> 20) & 12;
    return draws.Load(min(at, LIMIT - base) + base);
}
uint thingWord(uint word, uint which) {
    const Buf words = buf(word);
    return words.L(min(which << 2, LIMIT - words.base));
}
#include "rigid_things.hlsli"
