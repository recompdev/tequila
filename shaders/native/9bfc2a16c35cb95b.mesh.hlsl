// 9bfc2a16c35cb95b, mesh. Listed things with a palette, a texture and their own colour.
// BINDS: 02abe9c778d52cab
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 9bfc2a16c35cb95b.mesh.dxil shaders/native/9bfc2a16c35cb95b.mesh.hlsl
#define WITH_TINT
#define TINT_AT 8
#define WITH_SURFACE
#define SHIFT_AT 44
#define WITH_COLOUR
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
