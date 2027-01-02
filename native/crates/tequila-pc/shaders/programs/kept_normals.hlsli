// How the programs of renewed/normals.rs read what is kept beside a structure: in the form of `positions` (rays.hlsl) or of `normals`
// (rays_normals.hlsl), as the highest bit of its first word says. Of the second form three corners are made that face the same way.

// The place of a triangle, or RT_NONE. Places are whole words: the lowest bit says that its normal is there.
uint kept_triangle(uint copy, uint geometry, uint primitive)
{
    if (copy == RT_NONE)
        return RT_NONE;
    uint head = rt_pool.Load(copy);
    uint geometries = head & 0x7fffffffu;
    if (geometry >= geometries)
        return RT_NONE;
    uint2 first = rt_pool.Load2(copy + 4u + 4u * geometry);
    if (primitive >= first.y - first.x)
        return RT_NONE;
    bool normals = (head >> 31u) != 0u;
    return copy + 4u * (geometries + 2u) + (normals ? 8u : 36u) * (first.x + primitive) + (normals ? 1u : 0u);
}

// Corner `which` of it. Of a normal: nought, and two unit vectors whose cross product it is (Duff et al., JCGT 2017).
float3 kept_corner(uint triangle_at, uint which)
{
    if ((triangle_at & 1u) == 0u)
        return asfloat(rt_pool.Load3(triangle_at + 12u * which));
    if (which == 0u)
        return float3(0.0f, 0.0f, 0.0f);
    float2 flat = asfloat(rt_pool.Load2(triangle_at - 1u));
    float3 n = float3(flat, 1.0f - abs(flat.x) - abs(flat.y));
    if (n.z < 0.0f)
        n.xy = (1.0f - abs(flat.yx)) * select(flat >= 0.0f, 1.0f, -1.0f);
    n = normalize(n);
    float side = n.z >= 0.0f ? 1.0f : -1.0f;
    float a = -1.0f / (side + n.z);
    float b = n.x * n.y * a;
    return which == 1u ? float3(1.0f + side * n.x * n.x * a, side * b, -side * n.x) : float3(b, side + n.y * n.y * a, -n.y);
}
