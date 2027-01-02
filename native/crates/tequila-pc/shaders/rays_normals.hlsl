// `normals`: what `positions` of rays.hlsl keeps beside a structure, in 8 bytes a triangle in the place of 36 (src/render/renewed/normals.rs).
//
// The programs that look a triangle up want its corners for one thing only: the direction it faces. So that is kept, as two floats: the unit
// normal on an octahedron. It is worked out as those programs do it, from the same corners. In front stands what `positions` has there, with
// the highest bit of the first word set.
//
// The size of the triangle goes along, for VIPT (shaders/vipt/kept_triangle.hlsli): 12 bits of its logarithm, in the 6 lowest bits of each of the
// two floats. That turns the direction by less than a 2,000th of a degree.
//
// While VIPT is on, corners are kept instead. So this program writes both forms: the highest bit of `geometries` asks for directions.
//
//   dxc -T cs_6_6 -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -E normals -Fo rays_normals.dxil rays_normals.hlsl
#define RAYS_VECTOR
#include "rays.hlsl"

// (`precise`, here and below: the corners are rounded as they are when they are written down. Else the compiler takes the edges first, and a
// triangle of a few millimetres, metres away from the middle, faces another way than its corners say.)
precise float3 moved(uint n) {
    float4 p = float4(corner(n), 1);
    precise float3 to = float3(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
    return to;
}

float3 unit(float3 v) { return v * rsqrt(dot(v, v)); }

// Twice the area in square metres, from 2^-36 on in steps of 1.1 percent. Nought: there is none.
uint size_of(float twice) { return twice > 0 && isfinite(twice) ? uint(clamp((log2(twice) + 36) * 64 + 0.5, 1, 4095)) : 0; }

// The number nearest to `a` whose 6 lowest bits are `low`. (Below nought, of either sign, there is none.)
uint with_low(uint a, uint low) {
    uint b = (a & ~63u) | low;
    if (b > a + 32 && (b & 0x7fffffff) >= 64) return b - 64;
    return b + 32 < a ? b + 64 : b;
}

[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void normals(uint3 id : SV_DispatchThreadID) {
    bool directions = (geometries >> 31) != 0;
    uint geometries_all = geometries & 0x7fffffff, list = place + 4 * (geometries_all + 2);
    if (id.x == 0) {
        to.Store(place + 4 + 4 * geometry, first);
        if (geometry == 0) to.Store(place, geometries);
        if (geometry + 1 == geometries_all) to.Store(place + 4 + 4 * geometries_all, all_triangles);
    }
    if (id.x >= here) return;
    uint3 numbers = triangle_numbers(3 * id.x);
    precise float3 a = moved(numbers.x), second = moved(numbers.y), third = moved(numbers.z);
    if (!directions) {
        uint at = list + 36 * (first + id.x);
        to.Store3(at, asuint(a));
        to.Store3(at + 12, asuint(second));
        to.Store3(at + 24, asuint(third));
        return;
    }
    precise float3 b = second - a;
    precise float3 c = third - a;
    float3 n = unit(cross(unit(b), unit(c)));
    float2 flat = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if (n.z < 0) flat = (1 - abs(flat.yx)) * select(flat >= 0, 1.0, -1.0);
    uint size = size_of(length(cross(b, c)));
    to.Store2(list + 8 * (first + id.x), uint2(with_low(asuint(flat.x), size & 63), with_low(asuint(flat.y), size >> 6)));
}
