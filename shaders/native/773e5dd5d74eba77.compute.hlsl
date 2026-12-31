// 773e5dd5d74eba77, compute: the median of the 5 x 5 texels around each pixel.
// BINDS: 1aeb09ba17c3cef1
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 773e5dd5d74eba77.compute.dxil shaders/native/773e5dd5d74eba77.compute.hlsl
//
// Form 0 loads 25 texels for every pixel. Here a group's 64 pixels share the 12 x 12 texels around them. The network of
// least and greatest is form 0's, step for step, so that a number that is none comes out where it did.
Texture2D<float4> source : register(t0, space2);
RWTexture2D<float4> middle : register(u0, space2);

// The group's 8 x 8 texels and two more on each side.
groupshared float texels[144];

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    const int2 corner = int2(group.xy * 8u) - 2;
    [unroll] for (uint n = 0u; n < 4u; ++n) {
        const uint2 to = local.xy + uint2(n & 1u, n >> 1) * 8u;
        if (all(to < 12u))
            texels[to.y * 12u + to.x] = source.Load(int3(corner + int2(to), 0)).x;
    }
    GroupMemoryBarrierWithGroupSync();

    const uint at = local.y * 12u + local.x;
    const float a00 = texels[at + 0u], a01 = texels[at + 1u], a02 = texels[at + 2u], a03 = texels[at + 3u], a04 = texels[at + 4u];
    const float a05 = texels[at + 12u], a06 = texels[at + 13u], a07 = texels[at + 14u], a08 = texels[at + 15u], a09 = texels[at + 16u];
    const float a10 = texels[at + 24u], a11 = texels[at + 25u], a12 = texels[at + 26u], a13 = texels[at + 27u], a14 = texels[at + 28u];
    const float a15 = texels[at + 36u], a16 = texels[at + 37u], a17 = texels[at + 38u], a18 = texels[at + 39u], a19 = texels[at + 40u];
    const float a20 = texels[at + 48u], a21 = texels[at + 49u], a22 = texels[at + 50u], a23 = texels[at + 51u], a24 = texels[at + 52u];

    const float m0 = min(a00, a05), m1 = max(a00, a05), m2 = max(a15, a20), m3 = min(a15, a20), m4 = min(m2, a10);
    const float m5 = max(m3, m4), m6 = max(a06, a11), m7 = max(a10, m2), m8 = min(a06, a11), m9 = max(a12, a17);
    const float m10 = min(m4, m3), m11 = min(a01, m6), m12 = max(a01, m6), m13 = max(m8, m11), m14 = min(a07, m9);
    const float m15 = min(a12, a17), m16 = max(a07, m9), m17 = min(a21, m12), m18 = max(a21, m12), m19 = max(m15, m14);
    const float m20 = max(a03, a08), m21 = min(m14, m15), m22 = min(m11, m8), m23 = min(m1, m18), m24 = max(m1, m18);
    const float m25 = min(a22, m20), m26 = min(a03, a08), m27 = max(a22, m20), m28 = max(m26, m25), m29 = min(m23, m7);
    const float m30 = max(m23, m7), m31 = max(a18, a23), m32 = min(m25, m26), m33 = min(a18, a23), m34 = min(m31, a13);
    const float m35 = max(m33, m34), m36 = min(m24, m7), m37 = max(m23, m36), m38 = max(m30, m24), m39 = max(a09, a14);
    const float m40 = max(a13, m31), m41 = min(m30, m24), m42 = min(m38, m29), m43 = max(m41, m42), m44 = min(m34, m33);
    const float m45 = min(a09, a14), m46 = min(a04, m39), m47 = max(a04, m39), m48 = max(m45, m46), m49 = min(a19, a24);
    const float m50 = max(a19, a24), m51 = min(m10, m22), m52 = max(m10, m22), m53 = min(m5, m13), m54 = max(m5, m13);
    const float m55 = min(m54, m0), m56 = max(m53, m55), m57 = max(m21, m32), m58 = min(m46, m45), m59 = max(m0, m54);
    const float m60 = min(m42, m37), m61 = min(a16, m57), m62 = min(m21, m32), m63 = max(a16, m57), m64 = max(m62, m61);
    const float m65 = min(m19, m28), m66 = max(m29, m38), m67 = min(m61, m62), m68 = max(m19, m28), m69 = min(m55, m53);
    const float m70 = min(m17, m68), m71 = max(m17, m68), m72 = max(m65, m70), m73 = max(m16, m27), m74 = min(m16, m27);
    const float m75 = min(m70, m65), m76 = min(a02, m73), m77 = max(a02, m73), m78 = max(m74, m76), m79 = min(m58, m49);
    const float m80 = min(m76, m74), m81 = max(m58, m49), m82 = min(m81, m44), m83 = max(m79, m82), m84 = max(m48, m50);
    const float m85 = max(m44, m81), m86 = min(m48, m50), m87 = min(m84, m35), m88 = max(m86, m87), m89 = min(m40, m47);
    const float m90 = min(m82, m79), m91 = max(m35, m84), m92 = max(m40, m47), m93 = min(m87, m86), m94 = max(m75, m93);
    const float m95 = max(m69, m94), m96 = min(m75, m93), m97 = min(m94, m69), m98 = max(m96, m97), m99 = max(m80, m89);
    const float m100 = min(m78, m92), m101 = max(m60, m99), m102 = min(m80, m89), m103 = min(m99, m60), m104 = max(m102, m103);
    const float m105 = max(m64, m83), m106 = min(m64, m83), m107 = min(m105, m51), m108 = max(m106, m107), m109 = max(m72, m88);
    const float m110 = min(m66, m77), m111 = min(m110, m101), m112 = max(m51, m105), m113 = min(m72, m88), m114 = min(m56, m109);
    const float m115 = max(m113, m114), m116 = max(m78, m92), m117 = min(m114, m113), m118 = min(m43, m116), m119 = min(m118, m100);
    const float m120 = max(m63, m85), m121 = min(m63, m85), m122 = min(m52, m120), m123 = max(m121, m122), m124 = max(m71, m91);
    const float m125 = min(m122, m121), m126 = min(m71, m91), m127 = min(m111, m123), m128 = max(m111, m123), m129 = max(m125, m67);
    const float m130 = max(m129, m90), m131 = min(m59, m124), m132 = min(m131, m126), m133 = max(m117, m108), m134 = max(m133, m130);
    const float m135 = min(m119, m104), m136 = max(m119, m104), m137 = min(m132, m115), m138 = max(m132, m115), m139 = min(m135, m137);
    const float m140 = max(m138, m128), m141 = min(m138, m128), m142 = min(m140, m136), m143 = max(m141, m142), m144 = max(m135, m137);
    const float m145 = max(m139, m127), m146 = min(m144, m127), m147 = max(m139, m146), m148 = max(m144, m145), m149 = min(m142, m141);
    const float m150 = min(m147, m149), m151 = max(m147, m149), m152 = max(m150, m98), m153 = max(m152, m134), m154 = min(m143, m153);
    const float m155 = max(m143, m153), m156 = max(m154, m95), m157 = min(m148, m155), m158 = min(m157, m151), m159 = max(m157, m151);
    const float m160 = min(m154, m95), m161 = max(m158, m160), m162 = min(m161, m112), m163 = max(m161, m112), m164 = min(m159, m156);
    const float m165 = min(m164, m163), m166 = max(m165, m162);
    middle[group.xy * 8u + local.xy] = m166;
}
