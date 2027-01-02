// What is kept of a triangle beside a structure for rays (src/render/renewed/normals.rs), as VIPT wants it: its two edges from the first corner.
// `exact`: they are the edges. Else only the direction and the size were kept (shaders/rays_normals.hlsl), and these are two edges of a triangle that
// lies the same way and is as large: for whoever only wants those two.
bool keptEdges(uint off, uint part, uint prim, out float3 b, out float3 c, out bool exact)
{
    b = c = 0.0;
    uint head = triangles.Load(off), count = head & 0x7fffffffu;
    exact = head == count;
    if (part >= count) return false;
    uint2 bounds = triangles.Load2(off + 4u * (part + 1u));
    if (bounds.y <= bounds.x || prim >= bounds.y - bounds.x) return false;
    uint at = off + 4u * (count + 2u) + (exact ? 36u : 8u) * (bounds.x + prim);
    if (exact)
    {
        float3 a = asfloat(triangles.Load3(at));
        b = asfloat(triangles.Load3(at + 12u)) - a;
        c = asfloat(triangles.Load3(at + 24u)) - a;
        return true;
    }
    uint2 w = triangles.Load2(at);
    uint size = (w.x & 63u) | (w.y & 63u) << 6;
    if (size == 0u) return false;
    float2 flat = asfloat(w);
    float3 n = float3(flat, 1.0 - abs(flat.x) - abs(flat.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(flat.yx)) * select(flat >= 0.0, 1.0, -1.0);
    n = normalize(n);
    if (!all(isfinite(n))) return false;
    float side = n.z >= 0.0 ? 1.0 : -1.0, a = -1.0 / (side + n.z), k = n.x * n.y * a, edge = exp2((float(size) / 64.0 - 36.0) * 0.5);
    b = edge * float3(1.0 + side * n.x * n.x * a, side * k, -side * n.x);
    c = edge * float3(k, side + n.y * n.y * a, -n.y);
    return true;
}
