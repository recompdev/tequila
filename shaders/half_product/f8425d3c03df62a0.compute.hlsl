// f8425d3c03df62a0, compute: C[rows][cols] += A[rows][inner] * B[inner][cols] on 16-bit floats,
// 64 x 64 results per group (4 x 4 per thread), `inner` in steps of 64 through LDS, 256 per dispatch.
//
// The console code is packed 16-bit arithmetic (v_pk_mul_f16, v_pk_fma_f16). The translation computes
// each of them in f32 and narrows the result in some twenty integer instructions; here they are
// native halves (SM 6.2, `-enable-16bit-types`: see `half_product()` in apps/larp/build.rs), in the
// console's order: t = fma(a0, b0, a1 * b1), u = fma(a2, b2, a3 * b3), sum = (t + u) + sum.
//
// Interface: b0 space0 (ud[1].x: the view table), t252 space1 (its list of host slots), b128 space1
// (entry 3 of the table, `.cbvs`). Entries 0, 1 and 2: B, C and A, typed views of four 16-bit
// integers per element.

cbuffer UserData : register(b0, space0)
{
    uint4 ud[2];
};

cbuffer Params : register(b128, space1)
{
    // [0]: first element of C, A, B, in units of 8; [1]: rows, inner, cols, step of 256
    uint4 par[2];
};

ByteAddressBuffer t_tables : register(t252, space1);

groupshared uint2 gB[1024];
groupshared uint2 gA[1024];

uint slot(uint entry)
{
    return min(t_tables.Load(((ud[1].x >> 5) << 2) + entry * 4) & 0x0FFFFFFF, 999999u);
}

uint2 packed(uint4 v)
{
    return (v.xz & 0xFFFF) | (v.yw << 16);
}

float16_t4 halves(uint2 v)
{
    return asfloat16(uint16_t4(uint16_t(v.x), uint16_t(v.x >> 16), uint16_t(v.y), uint16_t(v.y >> 16)));
}

static const uint LAST = 134217727u;

[numthreads(16, 16, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    const uint rows = par[1].x, inner = par[1].y, cols = par[1].z;
    const uint row = group.x * 64 + thread.y * 4;
    const uint col = group.y * 64 + thread.x * 4;
    const uint first = par[1].w << 8;
    const uint end = min(first + 256, inner);

    precise float16_t4 sum[4] = { (float16_t4)0, (float16_t4)0, (float16_t4)0, (float16_t4)0 };

    if (first < end)
    {
        globallycoherent RWBuffer<uint4> b = ResourceDescriptorHeap[slot(0)];
        globallycoherent RWBuffer<uint4> a = ResourceDescriptorHeap[slot(2)];
        const uint a0 = par[0].y << 3, b0 = par[0].z << 3;

        for (uint k = first; k < end; k += 64)
        {
            const uint ka = k + thread.x * 4;
            const uint kb = k + thread.y * 4;
            [unroll]
            for (uint i = 0; i < 4; ++i)
            {
                uint2 v = 0;
                if (row + i < rows && ka < inner)
                    v = packed(a[min((ka + inner * (row + i) + a0) >> 2, LAST)]);
                gA[thread.y * 64 + i * 16 + thread.x] = v;
            }
            [unroll]
            for (uint i = 0; i < 4; ++i)
            {
                uint2 v = 0;
                if (col < cols && (kb | i) < inner)
                    v = packed(b[min(((kb | i) * cols + col + b0) >> 2, LAST)]);
                gB[thread.y * 64 + i * 16 + thread.x] = v;
            }
            GroupMemoryBarrierWithGroupSync();

            for (uint j = 0; j < 16; ++j)
            {
                const float16_t4 r0 = halves(gB[j * 64 + thread.x]);
                const float16_t4 r1 = halves(gB[j * 64 + thread.x + 16]);
                const float16_t4 r2 = halves(gB[j * 64 + thread.x + 32]);
                const float16_t4 r3 = halves(gB[j * 64 + thread.x + 48]);
                [unroll]
                for (uint i = 0; i < 4; ++i)
                {
                    const float16_t4 l = halves(gA[thread.y * 64 + i * 16 + j]);
                    precise float16_t4 t = mad(l.xxxx, r0, l.yyyy * r1);
                    precise float16_t4 u = mad(l.zzzz, r2, l.wwww * r3);
                    sum[i] = (t + u) + sum[i];
                }
            }
            GroupMemoryBarrierWithGroupSync();
        }
    }

    globallycoherent RWBuffer<uint4> c = ResourceDescriptorHeap[slot(1)];
    [unroll]
    for (uint i = 0; i < 4; ++i)
    {
        if (row + i < rows && col < cols)
        {
            const uint at = min((((row + i) * cols + col) + (par[0].x << 3)) >> 2, LAST);
            const precise float16_t4 v = halves(packed(c[at])) + sum[i];
            c[at] = uint4(asuint16(v));
        }
    }
}
