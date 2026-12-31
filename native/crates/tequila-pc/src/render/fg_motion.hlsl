// dxc -T cs_6_0 -E main -O3 -Qstrip_debug -Qstrip_reflect -Fo fg_motion.dxil fg_motion.hlsl
// Only the interpolation pass reads the result. Depth is reversed and the
// vectors are unjittered, current to previous, in render pixels after scaling.
cbuffer Params : register(b0) { uint2 size; float2 scale; };
Texture2D<float> depth : register(t0);
Texture2D<float2> mv : register(t1);
RWTexture2D<float2> outputMV : register(u0);

[RootSignature("RootConstants(num32BitConstants=4,b0),DescriptorTable(SRV(t0,numDescriptors=2),UAV(u0))")]
[numthreads(8,8,1)]
void main(uint2 p : SV_DispatchThreadID)
{
    if (any(p >= size)) return;
    float2 v = mv[p];
    float2 d = v * scale;
    float2 prev = float2(p) + 0.5 + d;
    float len2 = dot(d,d);
    // Ground motion towards the horizon is the special case. Avoid
    // widening the contact band into sky, poles or lateral camera pans.
    float ground = smoothstep(0.45, 0.62, (p.y + 0.5) / size.y)
                 * smoothstep(0.4, 0.8, -d.y * rsqrt(max(len2, 1.0)));
    float threshold = max(12.0, size.y * lerp(0.035, 0.022, ground));
    // Interior motion, slow movement and offscreen endpoints pass through.
    [branch] if (len2 > threshold*threshold && all(prev >= 0) && all(prev < size)) {
        uint2 q = uint2(prev);
        float z = depth[p];
        float2 atEnd = mv[q] * scale;
        // A tracking camera can leave the car moving slowly on screen, and
        // road and bumper depths converge at contact. Look for an abrupt
        // velocity drop, then verify the depth edge locally rather than
        // requiring a 15% depth jump between the two distant endpoints.
        float slow2 = len2 * lerp(0.09, 0.16, ground);
        float reach = 1.0;
        // A short road vector can end in the moving shadow itself.
        [branch] if (ground > 0 && d.y < -threshold && dot(atEnd,atEnd) >= slow2 && len2 < size.y*size.y*0.012) {
            reach = 1.0 + min(1.0, size.y * 0.045 * rsqrt(len2));
            float2 further = float2(p) + 0.5 + d * reach;
            if (any(further < 0) || any(further >= size)) { outputMV[p] = v; return; }
            q = uint2(further);
            atEnd = mv[q] * scale;
        }
        [branch] if (z > 0 && depth[q] > z * 0.78 && dot(atEnd,atEnd) < slow2) {
            float lo = 0, hi = reach;
            uint2 road = p, surface = q;
            [unroll] for (int i = 0; i < 9; ++i) {
                float t = (lo + hi) * 0.5;
                uint2 tap = uint2(float2(p) + 0.5 + d*t);
                float2 m = mv[tap] * scale;
                if (dot(m,m) < slow2) { hi = t; surface = tap; }
                else { lo = t; road = tap; }
            }
            float2 edge = mv[road] * scale;
            float2 across = mv[surface] * scale;
            float dz = depth[surface] - depth[road];
            // Work in the foreground's frame of reference. A tracked car
            // can still translate in the picture as it turns or bounces.
            float2 relative = d - across;
            float2 axis = normalize(relative);
            float approach = dot(d,axis);
            float gap = lo * approach;
            float speed = sqrt(len2);
            float contact = ground;
            // Only contract the relative displacement. The road retains
            // more motion as distance from the silhouette increases.
            float width = size.y * 0.045;
            float2 follow = across + axis * min(length(relative), max(0.0, gap - width));
            float2 stopped = d * saturate(lo - 2.0 / speed);
            float2 target = lerp(stopped, follow, contact);
            if (depth[road] > 0 && dz > depth[road]*lerp(0.008, 0.0001, contact) && dot(edge-across,edge-across) > len2*0.16) {
                float fade = smoothstep(threshold, 1.5 * threshold, sqrt(len2));
                v = lerp(v, target / scale, fade);
            }
        }
    }
    outputMV[p] = v;
}
